use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::mpsc;

use super::ChatRequest;
use super::LiveChats;
use super::LiveEvent;
use super::Message;
use super::PendingToolCalls;
use super::Steps;
use super::TurnConfig;
use super::TurnEvent;
use super::add_summaries;
use super::conversation_title;
use super::count_turns;
use super::display_turns;
use super::keep_turns;
use super::mentions;
use super::name_conversation;
use super::run_turn;
use super::summarize_steps;
use super::truncate_result;
use super::with_chart_instructions;
use crate::platform::mcp::McpServers;

#[derive(Default)]
struct Recorded {
  bodies: Vec<serde_json::Value>,
  headers: Vec<reqwest::header::HeaderMap>,
  tool_calls: Vec<serde_json::Value>,
}

const TEXT_REPLY: &str = "data: {\"id\":\"1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
const TOOL_REPLY: &str = "data: {\"id\":\"1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"add\",\"arguments\":\"{\\\"a\\\":2,\\\"b\\\":3}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n";
const MCP_REPLY: &str = "data: {\"id\":\"1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"type\":\"function\",\"function\":{\"name\":\"web_search-web_search_exa\",\"arguments\":\"{\\\"query\\\":\\\"x\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n";
const TWO_MCP_REPLY: &str = "data: {\"id\":\"1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"type\":\"function\",\"function\":{\"name\":\"web_search-web_search_exa\",\"arguments\":\"{\\\"query\\\":\\\"x\\\"}\"}},{\"index\":1,\"id\":\"c2\",\"type\":\"function\",\"function\":{\"name\":\"web_search-web_fetch_exa\",\"arguments\":\"{\\\"url\\\":\\\"https://e.x\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n";
const FIVE_REPLY: &str = "data: {\"id\":\"2\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"5\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";

/// A fake Bifrost: chat completions answer with `replies` in order (the last
/// one repeats). Every MCP server at `/mcp/` has two search tools, whose calls
/// return "42 results". Records the chat requests and tool calls.
async fn fake_model(replies: &'static [&'static str]) -> (String, Arc<Mutex<Recorded>>) {
  let recorded = Arc::new(Mutex::new(Recorded::default()));
  let shared = Arc::clone(&recorded);
  let server = uhttp::Server::builder()
    .handler(move |mut req: uhttp::Request, res: uhttp::Response| {
      let shared = Arc::clone(&shared);
      async move {
        let body = uhttp::body::bytes(&mut req.body).await?;
        if req.uri.path().starts_with("/mcp/") {
          assert!(matches!(
            req.headers["x-bf-vk"].to_str().unwrap(),
            "k" | "sk-bf-user"
          ));
          let message: serde_json::Value = serde_json::from_slice(&body)?;
          let result = match message["method"].as_str().unwrap() {
            "initialize" => serde_json::json!({ "protocolVersion": "v" }),
            "tools/list" => serde_json::json!({ "tools": [
              { "name": "web_search_exa", "inputSchema": { "type": "object" } },
              { "name": "web_fetch_exa", "inputSchema": { "type": "object" } },
            ] }),
            "tools/call" => {
              let call = message["params"].clone();
              shared.lock().unwrap().tool_calls.push(call);
              serde_json::json!({ "content": [{ "type": "text", "text": "42 results" }] })
            }
            _ => return res.status(202).empty(),
          };
          return res
            .json(serde_json::json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }));
        }
        let n = {
          let mut rec = shared.lock().unwrap();
          rec.bodies.push(serde_json::from_slice(&body)?);
          rec.headers.push(req.headers.clone());
          rec.bodies.len()
        };
        let reply = replies.get(n - 1).or(replies.last()).unwrap();
        res.header("content-type", "text/event-stream").body(*reply)
      }
    })
    .bind(("127.0.0.1", 0))
    .await
    .unwrap();
  let url = format!("http://{}", server.local_addr());
  server.spawn();
  (url, recorded)
}

fn config(url: String) -> TurnConfig {
  let servers = ["web_search", "gitea_read_only"]
    .iter()
    .map(|name| format!("{name}:\n  type: http\n  url: {url}/mcp/{name}\n  headers:\n    x-bf-vk: ${{user.gateway_user_api_key}}\n"))
    .collect::<Vec<_>>()
    .concat();
  TurnConfig {
    http: reqwest::Client::builder()
      .user_agent("Spark Chat")
      .build()
      .unwrap(),
    bifrost_url: url,
    mcp_servers: McpServers::new(serde_saphyr::from_str(&servers).unwrap(), None).unwrap(),
    max_tool_rounds: 3,
    max_result_chars: 1000,
  }
}

fn request(json: serde_json::Value) -> ChatRequest {
  serde_json::from_value(json).unwrap()
}

fn add_tool() -> serde_json::Value {
  serde_json::json!({
    "name": "add",
    "description": "Add two numbers.",
    "inputSchema": {
      "type": "object",
      "properties": { "a": { "type": "number" }, "b": { "type": "number" } },
      "required": ["a", "b"],
    },
  })
}

#[tokio::test]
async fn outgoing_request() {
  let (url, recorded) = fake_model(&[TEXT_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "conv-123", "message": "x", "model": "sail/glm-latest",
    "systemPrompt": "Be brief.", "reasoningLevel": "max", "temperature": 0.3, "top_p": 0.9,
    "mcpServers": ["web_search"],
  }));
  let (tx, mut rx) = mpsc::unbounded_channel();
  let history = run_turn(
    &config(url),
    &PendingToolCalls::default(),
    &req,
    "sk-bf-user",
    "u@example.com",
    vec![Message::user("x")],
    &tx,
  )
  .await
  .unwrap();
  assert_eq!(history.len(), 2);
  assert!(history.iter().all(|m| !matches!(m, Message::System { .. })));
  assert!(matches!(rx.try_recv(), Ok(TurnEvent::Delta { text }) if text == "hi"));

  let rec = recorded.lock().unwrap();
  let body = &rec.bodies[0];
  assert_eq!(body["model"], "sail/glm-latest");
  assert_eq!(body["messages"][0]["role"], "system");
  assert!(body["messages"][0].to_string().contains("Be brief."));
  assert_eq!(body["messages"][1]["role"], "user");
  assert_eq!(body["reasoning_effort"], "max");
  assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);
  assert!((body["top_p"].as_f64().unwrap() - 0.9).abs() < 1e-6);

  let headers = &rec.headers[0];
  for (name, want) in [
    ("user-agent", "Spark Chat"),
    ("x-session-id", "conv-123"),
    ("x-bf-session-id", "conv-123"),
    ("authorization", "Bearer sk-bf-user"),
  ] {
    assert_eq!(headers.get(name).unwrap(), want, "{name}");
  }
}

fn text_reply(text: &str) -> &'static [&'static str] {
  let chunk = serde_json::json!({
    "id": "1", "object": "chat.completion.chunk",
    "choices": [{ "index": 0, "delta": { "role": "assistant", "content": text }, "finish_reason": "stop" }],
  });
  let reply: &'static str = format!("data: {chunk}\n\ndata: [DONE]\n\n").leak();
  vec![reply].leak()
}

#[tokio::test]
async fn names_conversation() {
  let req = request(serde_json::json!({
    "conversation": "c", "message": "é".repeat(5000), "model": "namer",
    "reasoningLevel": "low", "temperature": 0.5,
  }));
  for (reply, expected) in [
    ("Fix the login page", Some("Fix the login page")),
    (" \"Fix the\nlogin page\" ", Some("Fix the login page")),
    ("Fix \"login\"", Some("Fix \"login\"")),
    ("\"\"", None),
    (" ", None),
  ] {
    let (url, recorded) = fake_model(text_reply(reply)).await;
    let title = name_conversation(&config(url), "sk-bf-user", &req).await;
    assert_eq!(title.ok().as_deref(), expected, "{reply}");

    let rec = recorded.lock().unwrap();
    let body = &rec.bodies[0];
    assert_eq!(body["model"], "namer");
    assert_eq!(body["reasoning_effort"], "low");
    assert!(body.get("tools").is_none());
    assert!(!body["messages"][0].to_string().contains("```chart"));
    let sent = body["messages"][1].to_string();
    assert!(sent.contains("[truncated]") && sent.len() < 4200, "{sent}");
  }
}

fn delta(text: &str) -> TurnEvent {
  TurnEvent::Delta {
    text: text.to_owned(),
  }
}

fn tool_call(arguments: &str) -> TurnEvent {
  TurnEvent::ToolCall {
    id: "c".to_owned(),
    name: "wiki-fetch".to_owned(),
    arguments: arguments.to_owned(),
  }
}

#[tokio::test]
async fn summarizes_steps_without_results_or_answer() {
  let mut steps = Steps::new("Where are flags described?");
  assert!(!steps.record(&delta("I'll search.")));
  assert!(steps.record(&tool_call("{\"id\":1}")));
  assert!(!steps.need_summary());
  assert!(!steps.record(&TurnEvent::ToolResult {
    id: "c".to_owned(),
    name: "wiki-fetch".to_owned(),
    text: "secret result".to_owned(),
  }));
  steps.record(&tool_call(&"x".repeat(9000)));
  assert!(steps.need_summary());
  let id = steps.id();
  for (text, answering) in [(" Short remark\n", false), ("then more\nlines", true)] {
    steps.record(&delta(text));
    assert_eq!(steps.answering(), answering, "{text}");
  }
  assert_eq!(steps.id(), id, "the answer isn't a step");

  let (url, recorded) = fake_model(text_reply("\"Searched the wiki\"")).await;
  let req = request(serde_json::json!({ "conversation": "c", "message": "", "model": "namer" }));
  let summary = summarize_steps(&config(url), "k", &req, &steps)
    .await
    .unwrap();
  assert_eq!(summary, "Searched the wiki");
  let rec = recorded.lock().unwrap();
  let sent = rec.bodies[0]["messages"][1].to_string();
  for part in [
    "Where are flags",
    "I'll search.",
    "wiki-fetch",
    "[truncated]",
  ] {
    assert!(sent.contains(part), "{part}: {sent}");
  }
  for part in ["secret result", "Short remark"] {
    assert!(!sent.contains(part), "{part}: {sent}");
  }
  assert!(sent.len() < 1500, "{}", sent.len());
}

#[tokio::test]
async fn saved_reply_gets_the_summary_of_its_steps() {
  let (url, _) = fake_model(&[TWO_MCP_REPLY, TEXT_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "c", "message": "one", "model": "m", "mcpServers": ["web_search"],
  }));
  let (tx, mut rx) = mpsc::unbounded_channel();
  let history = run_turn(
    &config(url),
    &PendingToolCalls::default(),
    &req,
    "k",
    "u@example.com",
    vec![Message::user("one")],
    &tx,
  )
  .await
  .unwrap();
  let mut steps = Steps::new("one");
  while let Ok(event) = rx.try_recv() {
    steps.record(&event);
  }
  assert!(steps.need_summary());

  let mut saved: Vec<Message> =
    serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
  // The same message with the same steps again.
  saved.extend(saved.clone());
  for (question, expected) in [("one", Some("Searched")), ("other", None)] {
    let mut other = Steps::new(question);
    other.record(&tool_call("{}"));
    let id = if question == "one" {
      steps.id()
    } else {
      other.id()
    };
    let mut turns = display_turns(&saved);
    add_summaries(
      &mut turns,
      &std::iter::once((id, "Searched".to_owned())).collect(),
    );
    let turns = serde_json::to_value(turns).unwrap();
    for reply in [1, 3] {
      assert_eq!(turns[reply]["summary"].as_str(), expected, "{question}");
    }
  }
}

#[test]
fn chart_instructions_follow_system_prompt() {
  let alone = with_chart_instructions("");
  assert!(alone.contains("```chart\n{"));
  assert!(alone.contains("```mermaid\n"));
  assert_eq!(
    with_chart_instructions("Be brief."),
    format!("Be brief.\n\n{alone}")
  );
}

#[tokio::test]
async fn no_sampling_by_default() {
  let (url, recorded) = fake_model(&[TEXT_REPLY]).await;
  let req = request(serde_json::json!({ "conversation": "c", "message": "x", "model": "m" }));
  let (tx, _rx) = mpsc::unbounded_channel();
  run_turn(
    &config(url),
    &PendingToolCalls::default(),
    &req,
    "k",
    "u@example.com",
    vec![Message::user("x")],
    &tx,
  )
  .await
  .unwrap();
  let rec = recorded.lock().unwrap();
  for field in ["reasoning_effort", "temperature", "top_p", "tools"] {
    assert!(rec.bodies[0].get(field).is_none(), "{field} sent");
  }
}

#[tokio::test]
async fn mcp_servers_in_request_order() {
  let (url, recorded) = fake_model(&[TEXT_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "c", "message": "x", "model": "m",
    "mcpServers": ["gitea_read_only", "web_search"],
  }));
  turn(url, &req, vec![Message::user("x")]).await;
  let rec = recorded.lock().unwrap();
  let tools = rec.bodies[0]["tools"].as_array().unwrap();
  let names: Vec<_> = tools
    .iter()
    .map(|tool| tool["function"]["name"].as_str().unwrap())
    .collect();
  assert_eq!(
    names,
    [
      "gitea_read_only-web_search_exa",
      "gitea_read_only-web_fetch_exa",
      "web_search-web_search_exa",
      "web_search-web_fetch_exa",
    ]
  );
}

#[tokio::test]
async fn unselected_mcp_tool_not_run() {
  let (url, recorded) = fake_model(&[MCP_REPLY, TEXT_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "c", "message": "one", "model": "m", "mcpServers": ["gitea_read_only"],
  }));
  let (_, events) = turn(url, &req, vec![Message::user("one")]).await;
  assert_eq!(
    recorded.lock().unwrap().tool_calls,
    Vec::<serde_json::Value>::new()
  );
  assert!(
    events
      .iter()
      .any(|e| e["type"] == "tool_call" && e["id"] == "c1")
  );
  assert!(events.iter().any(|e| e["type"] == "tool_result"
    && e["text"] == "error: tool web_search-web_search_exa is not available"));
}

#[tokio::test]
async fn client_tool_round_trip() {
  let (url, recorded) = fake_model(&[TOOL_REPLY, FIVE_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "conv", "message": "2+3?", "model": "m", "tools": [add_tool()],
  }));
  let pending = Arc::new(PendingToolCalls::default());
  let other = Arc::clone(&pending);
  let delivered = tokio::spawn(async move {
    for _ in 0..200 {
      assert!(
        !other
          .deliver("bob@example.com", "conv", "call_1", "6".to_owned())
          .unwrap(),
        "another user delivered a result"
      );
      if other
        .deliver("u@example.com", "conv", "call_1", "5".to_owned())
        .unwrap()
      {
        return true;
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
  });
  let (tx, mut rx) = mpsc::unbounded_channel();
  let history = run_turn(
    &config(url),
    &pending,
    &req,
    "k",
    "u@example.com",
    vec![Message::user("2+3?")],
    &tx,
  )
  .await
  .unwrap();
  assert!(delivered.await.unwrap());

  let rec = recorded.lock().unwrap();
  let tools = rec.bodies[0]["tools"].as_array().unwrap();
  assert_eq!(tools.len(), 1);
  assert_eq!(tools[0]["function"]["name"], "add");
  assert_eq!(
    tools[0]["function"]["parameters"],
    add_tool()["inputSchema"]
  );
  let second = rec.bodies[1]["messages"].as_array().unwrap();
  assert!(
    second
      .iter()
      .any(|m| m["role"] == "tool" && m.to_string().contains('5'))
  );

  let mut events = Vec::new();
  while let Ok(event) = rx.try_recv() {
    events.push(serde_json::to_value(event).unwrap());
  }
  assert!(
    events
      .iter()
      .any(|e| e["type"] == "client_tool_call" && e["id"] == "call_1")
  );
  assert!(
    events
      .iter()
      .any(|e| e["type"] == "tool_result" && e["text"] == "5")
  );
  let last = serde_json::to_value(history.last().unwrap()).unwrap();
  assert!(last.to_string().contains("\"5\""), "{last}");
}

#[tokio::test]
async fn client_tool_stopped() {
  let (url, _) = fake_model(&[TOOL_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "c", "message": "x", "model": "m", "tools": [add_tool()],
  }));
  let pending = PendingToolCalls::default();
  let (tx, mut rx) = mpsc::unbounded_channel();
  let config = config(url);
  let turn = run_turn(
    &config,
    &pending,
    &req,
    "k",
    "u@x",
    vec![Message::user("x")],
    &tx,
  );
  tokio::select! {
    _ = turn => panic!("turn finished without a result"),
    () = async {
      while let Some(event) = rx.recv().await {
        if matches!(event, TurnEvent::ClientToolCall { .. }) {
          return;
        }
      }
    } => {}
  }
  assert!(
    !pending
      .deliver("u@x", "c", "call_1", "5".to_owned())
      .unwrap()
  );
}

async fn turn(
  url: String,
  req: &ChatRequest,
  history: Vec<Message>,
) -> (Vec<Message>, Vec<serde_json::Value>) {
  let (tx, mut rx) = mpsc::unbounded_channel();
  let history = run_turn(
    &config(url),
    &PendingToolCalls::default(),
    req,
    "k",
    "u@example.com",
    history,
    &tx,
  )
  .await
  .unwrap();
  let mut events = Vec::new();
  while let Ok(event) = rx.try_recv() {
    events.push(serde_json::to_value(event).unwrap());
  }
  (history, events)
}

/// Asserts `messages` (system prompt excluded) is "one", then one assistant
/// message with `calls` as structured tool calls, then a `tool` message per
/// call answering it with "42 results".
fn assert_structured(
  messages: &[serde_json::Value],
  calls: &[(&str, &str, serde_json::Value)],
) {
  let text = serde_json::Value::Array(messages.to_vec()).to_string();
  assert!(
    !text.contains("[called tool") && !text.contains("[tool "),
    "{text}"
  );
  assert_eq!(messages[0]["role"], "user");
  assert!(messages[0].to_string().contains("one"));
  let assistant = &messages[1];
  assert_eq!(assistant["role"], "assistant", "{text}");
  let tool_calls = assistant["tool_calls"].as_array().unwrap();
  assert_eq!(tool_calls.len(), calls.len(), "{text}");
  for (i, (id, name, arguments)) in calls.iter().enumerate() {
    let call = &tool_calls[i];
    assert_eq!(call["id"], *id);
    assert_eq!(call["type"], "function");
    assert_eq!(call["function"]["name"], *name);
    let sent: serde_json::Value =
      serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(&sent, arguments);
    let result = &messages[2 + i];
    assert_eq!(result["role"], "tool", "{text}");
    assert_eq!(result["tool_call_id"], *id);
    assert!(result["content"].to_string().contains("42 results"));
  }
}

fn search_call() -> (&'static str, &'static str, serde_json::Value) {
  (
    "c1",
    "web_search-web_search_exa",
    serde_json::json!({ "query": "x" }),
  )
}

#[tokio::test]
async fn mcp_call_structured_without_client_tools() {
  let (url, recorded) = fake_model(&[MCP_REPLY, TEXT_REPLY]).await;
  let req = request(
    serde_json::json!({ "conversation": "c", "message": "one", "model": "m", "mcpServers": ["web_search"] }),
  );
  let (_, events) = turn(url, &req, vec![Message::user("one")]).await;

  let rec = recorded.lock().unwrap();
  let second = &rec.bodies[1];
  assert_eq!(second["messages"].as_array().unwrap().len(), 3);
  assert_structured(second["messages"].as_array().unwrap(), &[search_call()]);
  assert_eq!(rec.tool_calls[0]["name"], "web_search_exa");
  assert!(
    events
      .iter()
      .any(|e| e["type"] == "tool_call" && e["id"] == "c1")
  );
  assert!(
    events
      .iter()
      .any(|e| e["type"] == "tool_result" && e["id"] == "c1" && e["text"] == "42 results")
  );
}

#[tokio::test]
async fn mcp_call_structured_with_client_tools() {
  let (url, recorded) = fake_model(&[MCP_REPLY, TEXT_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "c", "message": "one", "model": "m", "tools": [add_tool()],
    "mcpServers": ["web_search"],
  }));
  turn(url, &req, vec![Message::user("one")]).await;

  let rec = recorded.lock().unwrap();
  assert_structured(
    rec.bodies[1]["messages"].as_array().unwrap(),
    &[search_call()],
  );
}

#[tokio::test]
async fn two_mcp_calls_in_one_reply() {
  let (url, recorded) = fake_model(&[TWO_MCP_REPLY, TEXT_REPLY]).await;
  let req = request(
    serde_json::json!({ "conversation": "c", "message": "one", "model": "m", "mcpServers": ["web_search"] }),
  );
  turn(url, &req, vec![Message::user("one")]).await;

  let rec = recorded.lock().unwrap();
  let messages = rec.bodies[1]["messages"].as_array().unwrap();
  assert_eq!(messages.len(), 4);
  assert_structured(
    messages,
    &[
      search_call(),
      (
        "c2",
        "web_search-web_fetch_exa",
        serde_json::json!({ "url": "https://e.x" }),
      ),
    ],
  );
  let names: Vec<_> = rec.tool_calls.iter().map(|c| c["name"].clone()).collect();
  assert_eq!(names, ["web_search_exa", "web_fetch_exa"]);
}

#[tokio::test]
async fn later_turn_keeps_tool_round_structured() {
  let (url, _) = fake_model(&[MCP_REPLY, TEXT_REPLY]).await;
  let req = request(
    serde_json::json!({ "conversation": "c", "message": "one", "model": "m", "mcpServers": ["web_search"] }),
  );
  let (mut history, _) = turn(url, &req, vec![Message::user("one")]).await;

  history.push(Message::user("two"));
  let (url, recorded) = fake_model(&[TEXT_REPLY]).await;
  let req = request(
    serde_json::json!({ "conversation": "c", "message": "two", "model": "m", "mcpServers": ["web_search"] }),
  );
  turn(url, &req, history).await;

  let rec = recorded.lock().unwrap();
  let messages = rec.bodies[0]["messages"].as_array().unwrap();
  assert_structured(messages, &[search_call()]);
  assert_eq!(messages[3]["role"], "assistant");
  assert_eq!(messages[4]["role"], "user");
  assert!(messages[4].to_string().contains("two"));
}

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn image_request(images: usize) -> ChatRequest {
  let mut req = request(serde_json::json!({
    "conversation": "c", "message": "look", "model": "m", "images": vec![PNG; images],
  }));
  req.reads_images = true;
  req
}

#[tokio::test]
async fn images_sent_to_models_that_read_them() {
  let (url, recorded) = fake_model(&[TEXT_REPLY]).await;
  let mut req = image_request(4);
  let (mut history, _) = turn(url.clone(), &req, vec![req.user_message()]).await;
  history.push(req.user_message());
  let (history, _) = turn(url.clone(), &req, history).await;
  req.reads_images = false;
  turn(url, &req, history.clone()).await;

  let rec = recorded.lock().unwrap();
  let sent: Vec<usize> = rec
    .bodies
    .iter()
    .map(|body| body["messages"].to_string().matches(PNG).count())
    .collect();
  assert_eq!(sent, [4, 6, 0]);
  let part = &rec.bodies[0]["messages"][0]["content"][1];
  assert_eq!(part["type"], "image_url");
  assert_eq!(part["image_url"]["url"], PNG);

  let saved: Vec<Message> =
    serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
  let turns = serde_json::to_value(display_turns(&saved)).unwrap();
  assert_eq!(turns.as_array().unwrap().len(), 4);
  assert_eq!(
    turns[2],
    serde_json::json!({ "role": "user", "text": "look", "images": vec![PNG; 4] })
  );
  let mut kept = saved.clone();
  keep_turns(&mut kept, 1);
  assert_eq!(kept, saved[..2]);
}

fn file_request(files: &serde_json::Value) -> ChatRequest {
  request(serde_json::json!({
    "conversation": "c", "message": "read", "model": "m", "files": files,
  }))
}

#[tokio::test]
async fn files_sent_and_shown() {
  let files = serde_json::json!([
    { "name": "a \"b\">.txt", "text": "one\n</file>\n" },
    { "name": "empty.csv", "text": "" },
  ]);
  let mut req = file_request(&files);
  assert!(req.validate().is_ok());
  req.images = vec![PNG.to_owned()];
  req.reads_images = true;
  let (url, recorded) = fake_model(&[TEXT_REPLY]).await;
  let (history, _) = turn(url, &req, vec![req.user_message()]).await;

  let rec = recorded.lock().unwrap();
  let content = &rec.bodies[0]["messages"][0]["content"];
  assert_eq!(content[0]["text"], "read");
  assert_eq!(
    content[1]["text"],
    "<file name=\"a \"b\">.txt\">\none\n</file>\n\n</file>"
  );
  assert_eq!(content[3]["type"], "image_url");

  let turns = serde_json::to_value(display_turns(&history)).unwrap();
  assert_eq!(turns.as_array().unwrap().len(), 2);
  assert_eq!(
    turns[0],
    serde_json::json!({ "role": "user", "text": "read", "images": [PNG], "files": files })
  );
  assert!(mentions(&history, "read"));
  assert!(!mentions(&history, "empty.csv"));
}

#[test]
fn validate_files() {
  let file =
    |name: &str, bytes: usize| serde_json::json!({ "name": name, "text": "x".repeat(bytes) });
  for (files, ok) in [
    (vec![file("a", 40_000); 5], true),
    (vec![file("a", 1); 6], false),
    (vec![file("a", 200_000), file("b", 1)], false),
    (vec![file("", 1)], false),
    (vec![file("a\nb", 1)], false),
    (vec![file(&"a".repeat(256), 1)], false),
  ] {
    let req = file_request(&files.into());
    assert_eq!(req.validate().is_ok(), ok);
  }
}

#[test]
fn validate_images() {
  assert!(image_request(6).validate().is_ok());
  assert!(image_request(7).validate().is_err());
  let mut unread = image_request(1);
  unread.reads_images = false;
  assert!(unread.validate().is_err());
  for url in [
    "https://example.com/a.png",
    "data:image/svg+xml;base64,AAAA",
    "data:image/png;base64,",
    "data:image/png;base64,\"><",
    "data:image/png,AAAA",
  ] {
    let mut req = image_request(1);
    req.images = vec![url.to_owned()];
    assert!(req.validate().is_err(), "{url}");
  }
  let claimed = serde_json::json!({
    "conversation": "c", "message": "look", "model": "m", "images": [PNG], "reads_images": true,
  });
  assert!(request(claimed).validate().is_err());
}

#[test]
fn validate_requests() {
  let ok =
    serde_json::json!({ "conversation": "c-1", "message": "hi", "model": "sail/glm-latest" });
  assert!(request(ok.clone()).validate().is_ok());
  for (field, value) in [
    ("model", serde_json::json!("")),
    ("model", serde_json::json!("bad model")),
    ("conversation", serde_json::json!("")),
    ("conversation", serde_json::json!("a/b")),
    ("message", serde_json::json!("  ")),
    ("systemPrompt", serde_json::json!("x".repeat(32_001))),
    ("reasoningLevel", serde_json::json!("High")),
    ("temperature", serde_json::json!(2.5)),
    ("top_p", serde_json::json!(-0.1)),
    ("mcpServers", serde_json::json!(["a-b"])),
    (
      "mcpServers",
      serde_json::json!(["web_search", "web_search"]),
    ),
    ("mcpServers", serde_json::json!(vec!["web_search"; 17])),
  ] {
    let mut json = ok.clone();
    json[field] = value;
    assert!(request(json).validate().is_err(), "{field} accepted");
  }
  let mut selected = ok.clone();
  selected["mcpServers"] = serde_json::json!(["web_search", "gitea_read_only"]);
  assert!(request(selected).validate().is_ok());
  let mut missing = ok;
  missing.as_object_mut().unwrap().remove("model");
  assert!(request(missing).validate().is_err());
}

#[test]
fn validate_tools() {
  let with_tools = |tools: serde_json::Value| {
    request(
      serde_json::json!({ "conversation": "c", "message": "hi", "model": "m", "tools": tools }),
    )
    .validate()
  };
  let object = serde_json::json!({ "type": "object" });
  let many: Vec<_> = (0..33)
    .map(|i| serde_json::json!({ "name": format!("t{i}"), "inputSchema": object }))
    .collect();
  let bad = [
    serde_json::json!([{ "name": "web_search-x", "inputSchema": object }]),
    serde_json::json!([add_tool(), add_tool()]),
    serde_json::json!([{ "name": "a", "inputSchema": { "type": "string" } }]),
    serde_json::json!([{ "name": "a" }]),
    serde_json::Value::Array(many),
    serde_json::json!([{ "name": "a", "description": "x".repeat(70_000), "inputSchema": object }]),
  ];
  for tools in bad {
    assert!(with_tools(tools.clone()).is_err(), "{tools:.80}");
  }
  assert!(with_tools(serde_json::json!([add_tool()])).is_ok());
}

#[test]
fn truncation() {
  assert_eq!(truncate_result("short", 10), "short");
  assert_eq!(truncate_result("abcdef", 3), "abc\n[truncated]");
  // "é" is two bytes: a cut inside it moves back to the boundary.
  assert_eq!(truncate_result("aé", 2), "a\n[truncated]");
}

#[test]
fn conversation_titles() {
  assert_eq!(
    conversation_title("  What is\n\n the   time? "),
    "What is the time?"
  );
  assert_eq!(
    conversation_title(&"word ".repeat(30)),
    format!("{}…", ["word"; 16].join(" "))
  );
  assert_eq!(
    conversation_title(&"é".repeat(100)),
    format!("{}…", "é".repeat(80))
  );
}

#[tokio::test]
async fn saved_history_displays_as_turns() {
  let (url, _) = fake_model(&[MCP_REPLY, TEXT_REPLY, TOOL_REPLY, FIVE_REPLY]).await;
  let req = request(serde_json::json!({
    "conversation": "c", "message": "one", "model": "m", "mcpServers": ["web_search"],
  }));
  let (mut history, _) = turn(url.clone(), &req, vec![Message::user("one")]).await;
  history.push(Message::user("two"));
  let (history, _) = turn(url, &req, history).await;

  let saved: Vec<Message> =
    serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
  assert_eq!(saved, history);
  assert_eq!(
    serde_json::to_value(display_turns(&saved)).unwrap(),
    serde_json::json!([
      { "role": "user", "text": "one" },
      { "role": "assistant", "items": [
        { "type": "tool", "id": "c1", "name": "web_search-web_search_exa",
          "args": "{\"query\":\"x\"}", "result": "42 results", "client": false },
        { "type": "text", "text": "hi" },
      ] },
      { "role": "user", "text": "two" },
      { "role": "assistant", "items": [
        { "type": "tool", "id": "call_1", "name": "add", "args": "{\"a\":2,\"b\":3}",
          "result": "error: tool add is not available", "client": true },
        { "type": "text", "text": "5" },
      ] },
    ])
  );

  for (text, expected) in [
    ("one", true),
    ("hi", true),
    ("one two", false),
    ("42 results", false),
    ("web_search", false),
    ("role", false),
  ] {
    assert_eq!(mentions(&saved, text), expected, "{text}");
  }
  assert!(mentions(&[Message::user("Ünïcode Text")], "ünïcode t"));

  let mut kept = saved.clone();
  keep_turns(&mut kept, 2);
  assert_eq!(kept, saved);
  keep_turns(&mut kept, 1);
  assert_eq!(
    serde_json::to_value(display_turns(&kept)).unwrap(),
    serde_json::json!([
      { "role": "user", "text": "one" },
      { "role": "assistant", "items": [
        { "type": "tool", "id": "c1", "name": "web_search-web_search_exa",
          "args": "{\"query\":\"x\"}", "result": "42 results", "client": false },
        { "type": "text", "text": "hi" },
      ] },
    ])
  );
  keep_turns(&mut kept, 0);
  assert_eq!(kept, [] as [Message; 0]);
}

fn deleted(id: &str) -> LiveEvent {
  LiveEvent::Deleted { id: id.to_owned() }
}

#[tokio::test]
async fn live_events_reach_every_tab_of_their_user_only() {
  let live = LiveChats::default();
  let mut a1 = live.subscribe("a").unwrap();
  let mut a2 = live.subscribe("a").unwrap();
  let mut b = live.subscribe("b").unwrap();

  live.publish("a", deleted("1")).unwrap();
  live.publish("nobody", deleted("2")).unwrap();

  assert_eq!(a1.recv().await.unwrap(), deleted("1"));
  assert_eq!(a2.recv().await.unwrap(), deleted("1"));
  assert!(b.try_recv().is_err());

  drop((a1, a2));
  live.publish("a", deleted("3")).unwrap();
  let mut back = live.subscribe("a").unwrap();
  live.publish("a", deleted("4")).unwrap();
  assert_eq!(back.recv().await.unwrap(), deleted("4"));
}

#[tokio::test]
async fn a_slow_tab_is_told_it_missed_events() {
  let live = LiveChats::default();
  let mut slow = live.subscribe("a").unwrap();
  for id in 0..1000 {
    live.publish("a", deleted(&id.to_string())).unwrap();
  }
  assert!(matches!(
    slow.recv().await,
    Err(tokio::sync::broadcast::error::RecvError::Lagged(_))
  ));
}

#[test]
fn live_events_have_the_documented_shape() {
  let chat = LiveEvent::Chat {
    id: "1".to_owned(),
    title: "t".to_owned(),
    updated_at: 5,
    pinned: true,
  };
  assert_eq!(
    serde_json::to_value(chat).unwrap(),
    serde_json::json!({"type": "chat", "id": "1", "title": "t", "updatedAt": 5, "pinned": true})
  );
}

#[tokio::test]
async fn keep_turns_counts_user_turns_with_tools_and_files() {
  let (url, _) = fake_model(&[MCP_REPLY, TEXT_REPLY]).await;
  let mut req = file_request(&serde_json::json!([
    { "name": "a.txt", "text": "hello" },
  ]));
  req.mcp_servers = vec!["web_search".to_owned()];
  assert!(req.validate().is_ok());
  let (mut history, _) = turn(url.clone(), &req, vec![req.user_message()]).await;
  req.message = "two".to_owned();
  history.push(req.user_message());
  let (history, _) = turn(url, &req, history).await;

  let user_turns = count_turns(&history);
  assert_eq!(user_turns, 2);
  let turns = serde_json::to_value(display_turns(&history)).unwrap();
  assert_eq!(
    turns
      .as_array()
      .unwrap()
      .iter()
      .filter(|turn| turn["role"] == "user")
      .count(),
    user_turns
  );
  let mut kept = history.clone();
  keep_turns(&mut kept, user_turns);
  assert_eq!(kept, history);
  keep_turns(&mut kept, user_turns - 1);
  assert_eq!(kept, history[..history.len() - 2]);
  assert_eq!(count_turns(&kept), 1);
}
