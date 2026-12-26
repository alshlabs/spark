use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use rig_core::Model;
use rig_core::completion::AssistantContent;
use rig_core::completion::CompletionRequest;
use rig_core::completion::Message;
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::AssistantMessage;
use rig_core::completion::message::ToolCall;
use rig_core::completion::message::UserContent;
use rig_core::http_client::DynHttpClient;
use rig_core::http_client::Exchange;
use rig_core::http_client::HttpMiddleware;
use rig_core::providers::openai::OpenAIConfig;
use rig_core::streaming::Item;
use rig_core::streaming::StreamEvent;
use rig_core::wasm_compat::WasmBoxedFuture;
use tokio::sync::mpsc::UnboundedSender;

use super::ChatError;
use super::ChatRequest;
use super::PendingToolCalls;
use super::request::MAX_IMAGES;
use super::request::truncate_result;
use super::wire::BifrostChat;
use crate::platform::mcp::McpServers;
use crate::platform::mcp::McpSession;
use crate::platform::mcp::UserValues;

const CLIENT_TOOL_WAIT: Duration = Duration::from_mins(10);
// rig's default (5 min) counts only frames, not SSE comments, and slow
// providers (Sail Flex) send nothing but keep-alive comments for longer.
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_mins(10);

/// Server-wide settings of every turn.
pub struct TurnConfig {
  /// Client for inference and tool calls; carries the timeout and User-Agent.
  pub http: reqwest::Client,
  /// Bifrost base URL without a trailing `/`.
  pub bifrost_url: String,
  /// The MCP servers a host page may select in `mcpServers`.
  pub mcp_clients: Vec<String>,
  /// The MCP servers in the server config.
  pub mcp_servers: McpServers,
  pub max_tool_rounds: u32,
  /// Tool results longer than this many bytes are truncated.
  pub max_result_chars: usize,
}

/// One server-sent event of a chat response. Empty fields are omitted.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TurnEvent {
  Delta {
    text: String,
  },
  ToolCall {
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    arguments: String,
  },
  ClientToolCall {
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    arguments: String,
  },
  ToolResult {
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    text: String,
  },
  /// The chat's generated name; sent by the caller of [`run_turn`].
  Title {
    text: String,
  },
  /// One line that says what the tool calls before the answer did; sent by the
  /// caller of [`run_turn`].
  Summary {
    text: String,
  },
  /// The turn finished; sent by the caller of [`run_turn`].
  Done,
  /// The turn failed; sent by the caller of [`run_turn`].
  Error {
    text: String,
  },
}

struct TurnHeaders(HeaderMap);

impl HttpMiddleware for TurnHeaders {
  fn before_request_headers<'a>(
    &'a self,
    _exchange: Exchange<'a>,
    headers: &'a mut HeaderMap,
  ) -> WasmBoxedFuture<'a, rig_core::http_client::Result<()>> {
    for (name, value) in &self.0 {
      headers.insert(name.clone(), value.clone());
    }
    Box::pin(async { Ok(()) })
  }
}

/// Splits a model reply into the content kept in the history and its tool
/// calls. Reasoning is not replayed: the history keeps what the user saw and
/// the tool calls, as the Go version did.
fn split_reply(
  choice: impl IntoIterator<Item = AssistantContent>
) -> (Vec<AssistantContent>, Vec<ToolCall>) {
  let mut content = Vec::new();
  let mut calls = Vec::new();
  for part in choice {
    match part {
      AssistantContent::Text(text) => content.push(AssistantContent::Text(text)),
      AssistantContent::ToolCall(call) => {
        calls.push(call.clone());
        content.push(AssistantContent::ToolCall(call));
      }
      _ => {}
    }
  }
  (content, calls)
}

/// Runs one turn: streams the model's reply as [`TurnEvent::Delta`]s, runs
/// its tool calls (MCP tools on their server, client tools in the browser
/// via `pending`) and calls the model again until it answers without tool
/// calls. `history` ends with the user's message; the returned history adds
/// the turn's messages. The system prompt is sent with every model call and
/// never stored. `email` identifies who may deliver client tool results.
pub async fn run_turn(
  config: &TurnConfig,
  pending: &PendingToolCalls,
  request: &ChatRequest,
  key: &str,
  email: &str,
  mut history: Vec<Message>,
  events: &UnboundedSender<TurnEvent>,
) -> Result<Vec<Message>, ChatError> {
  let headers = turn_headers(&request.conversation)?;
  let http = DynHttpClient::new(rig_reqwest::ReqwestClient::from(config.http.clone()))
    .with_middleware(TurnHeaders(headers));
  let chat = OpenAIConfig::new(key)
    .with_base_url(format!("{}/v1", config.bifrost_url))
    .chat(&request.model);
  let wire = BifrostChat {
    chat,
    mcp_tools: !request.mcp_servers.is_empty(),
    images: request.reads_images,
  };
  let model = Model::new(wire, http).with_idle_timeout(Some(STREAM_IDLE_TIMEOUT));

  let mut tools = tool_definitions(request)?;
  let mut system = request.system_prompt.clone();
  let connections = connect(config, request, key, &mut tools, &mut system).await;
  let params = extra_params(request);

  let mut round: u32 = 0;
  loop {
    let mut input = Vec::with_capacity(history.len().saturating_add(1));
    if !system.is_empty() {
      input.push(Message::system(&system));
    }
    input.extend(history.iter().cloned());
    omit_older_images(&mut input);
    let mut completion = CompletionRequest::from(input);
    completion.tools.clone_from(&tools);
    completion.temperature = request.temperature;
    completion.additional_params =
      (!params.is_empty()).then(|| serde_json::Value::Object(params.clone()));

    let mut stream = model
      .stream(completion)
      .map_err(|err| ChatError::Model(Box::new(err)))?;
    let mut started = false;
    while let Some(item) = stream.next().await {
      let item = item.map_err(|err| {
        if started {
          ChatError::Stream(Box::new(err))
        } else {
          ChatError::Model(Box::new(err))
        }
      })?;
      started = true;
      if let Item::Event(StreamEvent::Text { text, .. }) = item
        && !text.is_empty()
      {
        events
          .send(TurnEvent::Delta { text })
          .map_err(|_| ChatError::Closed)?;
      }
    }
    let response = stream
      .finish()
      .await
      .map_err(|err| ChatError::Stream(Box::new(err)))?;

    let (content, calls) = split_reply(response.choice);
    if content.is_empty() {
      return Err(ChatError::EmptyResponse);
    }
    history.push(Message::Assistant(AssistantMessage::new(content)));

    if calls.is_empty() {
      return Ok(history);
    }
    if round >= config.max_tool_rounds {
      return Err(ChatError::TooManyRounds(config.max_tool_rounds));
    }
    round = round.saturating_add(1);

    for call in calls {
      let id = call.id.wire().into_owned();
      let name = call.function.name.as_str().to_owned();
      let arguments = call.function.raw_arguments();
      let result = call_tool(
        pending,
        request,
        &connections,
        email,
        (&id, &name, arguments),
        events,
      )
      .await?;
      let result = truncate_result(&result, config.max_result_chars);
      events
        .send(TurnEvent::ToolResult {
          id,
          name,
          text: result.clone(),
        })
        .map_err(|_| ChatError::Closed)?;
      history.push(Message::tool_result(
        call.id.clone(),
        call.function.name.clone(),
        result,
      ));
    }
  }
}

/// Replaces all but the newest [`MAX_IMAGES`] images in `messages` with a note.
fn omit_older_images(messages: &mut [Message]) {
  let mut newer: usize = 0;
  for message in messages.iter_mut().rev() {
    let Message::User { content } = message else {
      continue;
    };
    for part in content.iter_mut().rev() {
      if !matches!(part, UserContent::Image(_)) {
        continue;
      }
      if newer == MAX_IMAGES {
        *part = UserContent::text("(older image omitted)");
      } else {
        newer = newer.saturating_add(1);
      }
    }
  }
}

/// Connects to the request's MCP servers and adds their tools to `tools`,
/// named `<server>-<tool>`. The turn goes on without a server that fails, and
/// `system` tells the model.
async fn connect<'a>(
  config: &TurnConfig,
  request: &'a ChatRequest,
  key: &str,
  tools: &mut Vec<Arc<ToolDefinition>>,
  system: &mut String,
) -> Vec<(&'a str, McpSession)> {
  let opening = request.mcp_servers.iter().map(|name| async move {
    let opened = async {
      let values = UserValues {
        gateway_key: key,
        variables: &request.variables,
      };
      let server = config.mcp_servers.server(name, values)?;
      McpSession::open(&config.http, server).await
    };
    (name.as_str(), opened.await)
  });
  let mut connections = Vec::new();
  for (name, opened) in futures::future::join_all(opening).await {
    match opened {
      Ok((connection, listed)) => {
        for tool in listed {
          if let Ok(tool_name) = format!("{name}-{}", tool.name).as_str().try_into() {
            tools.push(Arc::new(ToolDefinition::new(
              tool_name,
              tool.description,
              tool.input_schema,
            )));
          }
        }
        connections.push((name, connection));
      }
      Err(err) => {
        eprintln!("MCP server {name}: {err}");
        if !system.is_empty() {
          system.push_str("\n\n");
        }
        system.push_str("The tools of \"");
        system.push_str(name);
        system.push_str("\" are unavailable right now. If they are needed, say so.");
      }
    }
  }
  connections
}

fn tool_definitions(request: &ChatRequest) -> Result<Vec<Arc<ToolDefinition>>, ChatError> {
  let mut tools = Vec::with_capacity(request.tools.len());
  for tool in &request.tools {
    let name = tool
      .name
      .as_str()
      .try_into()
      .map_err(|_| ChatError::BadRequest("empty tool name".to_owned()))?;
    tools.push(Arc::new(ToolDefinition::new(
      name,
      tool.description.clone(),
      tool.input_schema.clone(),
    )));
  }
  Ok(tools)
}

fn extra_params(request: &ChatRequest) -> serde_json::Map<String, serde_json::Value> {
  let mut params = serde_json::Map::new();
  if !request.reasoning_level.is_empty() {
    params.insert(
      "reasoning_effort".to_owned(),
      request.reasoning_level.clone().into(),
    );
  }
  if let Some(top_p) = request.top_p {
    params.insert("top_p".to_owned(), top_p.into());
  }
  params
}

/// Runs one tool call: a client tool in the browser (waiting for its result),
/// a tool of the request's `mcpServers` on its server, anything else not.
async fn call_tool(
  pending: &PendingToolCalls,
  request: &ChatRequest,
  connections: &[(&str, McpSession)],
  email: &str,
  (id, name, arguments): (&str, &str, String),
  events: &UnboundedSender<TurnEvent>,
) -> Result<String, ChatError> {
  let session = &request.conversation;
  if request.tools.iter().any(|t| t.name == name) {
    let mut waiting = pending.wait(email, session, id)?;
    events
      .send(TurnEvent::ClientToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
      })
      .map_err(|_| ChatError::Closed)?;
    return Ok(
      match tokio::time::timeout(CLIENT_TOOL_WAIT, &mut waiting.result).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => "error: stopped".to_owned(),
        Err(_) => "error: the tool did not return a result in time".to_owned(),
      },
    );
  }
  events
    .send(TurnEvent::ToolCall {
      id: id.to_owned(),
      name: name.to_owned(),
      arguments: arguments.clone(),
    })
    .map_err(|_| ChatError::Closed)?;
  if let Some((client, tool)) = name.split_once('-')
    && let Some((_, connection)) = connections.iter().find(|(server, _)| *server == client)
  {
    return Ok(connection.call_tool(tool, &arguments).await);
  }
  Ok(format!("error: tool {name} is not available"))
}

fn turn_headers(session: &str) -> Result<HeaderMap, ChatError> {
  let mut headers = HeaderMap::new();
  let session = HeaderValue::from_str(session).map_err(ChatError::Header)?;
  headers.insert("x-session-id", session.clone());
  headers.insert("x-bf-session-id", session);
  Ok(headers)
}
