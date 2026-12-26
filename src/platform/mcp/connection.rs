use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use reqwest::header::ACCEPT;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::McpServer;
use super::servers::SessionScope;

const PROTOCOL_VERSION: &str = "2025-06-18";
const SESSION_ID: &str = "mcp-session-id";
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: usize = 4 << 20;
const MAX_PAGES: usize = 20;
/// The tool that says whose token it is called with (Gitea).
const ACCOUNT_TOOL: &str = "get_me";

/// Failure of a call to an MCP server. Messages never contain credentials.
#[derive(Debug, thiserror::Error)]
pub enum McpError {
  #[error("the server refused the credentials")]
  Unauthorized,
  #[error("the credentials can't be sent as a header")]
  Token(#[source] reqwest::header::InvalidHeaderValue),
  #[error("{0}")]
  Request(#[source] reqwest::Error),
  #[error("HTTP {0}")]
  Status(u16),
  #[error("the reply is too large")]
  TooLarge,
  #[error("the server closed the connection without replying")]
  NoReply,
  #[error("unexpected reply: {0}")]
  Decode(#[source] serde_json::Error),
  #[error("{0}")]
  Server(String),
  /// Why the service did not accept the credentials.
  #[error("{0}")]
  Refused(String),
  #[error("not in the server config")]
  NotConfigured,
  #[error("the user has not set {0}, which it needs")]
  Missing(String),
}

#[derive(Debug, serde::Deserialize)]
pub struct McpTool {
  pub name: String,
  #[serde(default)]
  pub description: String,
  #[serde(rename = "inputSchema")]
  pub input_schema: Value,
}

#[derive(serde::Deserialize)]
struct Reply {
  id: Option<Value>,
  result: Option<Value>,
  error: Option<ReplyError>,
}

#[derive(serde::Deserialize)]
struct ReplyError {
  message: String,
}

#[derive(serde::Deserialize)]
struct Initialized {
  #[serde(rename = "protocolVersion")]
  protocol_version: String,
}

#[derive(serde::Deserialize)]
struct ToolPage {
  tools: Vec<McpTool>,
  #[serde(rename = "nextCursor")]
  next_cursor: Option<String>,
}

#[derive(serde::Deserialize)]
struct CallResult {
  #[serde(default)]
  content: Vec<Value>,
  #[serde(default, rename = "isError")]
  is_error: bool,
}

impl CallResult {
  fn text(self) -> String {
    let texts: Vec<&str> = self
      .content
      .iter()
      .filter_map(|part| part.get("text").and_then(Value::as_str))
      .collect();
    if texts.is_empty() && !self.content.is_empty() {
      Value::Array(self.content).to_string()
    } else {
      texts.join("\n")
    }
  }
}

#[derive(serde::Deserialize)]
struct Account {
  login: String,
}

/// Calls a server's tools during a turn, in sessions as long as its config says.
pub enum McpSession {
  Turn(McpConnection),
  Call {
    http: reqwest::Client,
    server: McpServer,
  },
}

impl McpSession {
  /// Connects to `server` and lists its tools.
  pub async fn open(
    http: &reqwest::Client,
    server: McpServer,
  ) -> Result<(Self, Vec<McpTool>), McpError> {
    let connection = McpConnection::open(http, &server).await?;
    let tools = connection.list_tools().await?;
    let session = match server.session {
      SessionScope::Turn => Self::Turn(connection),
      SessionScope::Call => Self::Call {
        http: http.clone(),
        server,
      },
    };
    Ok((session, tools))
  }

  /// See [`McpConnection::call_tool`].
  pub async fn call_tool(
    &self,
    name: &str,
    arguments: &str,
  ) -> String {
    match self {
      Self::Turn(connection) => connection.call_tool(name, arguments).await,
      Self::Call { http, server } => match McpConnection::open(http, server).await {
        Ok(connection) => connection.call_tool(name, arguments).await,
        Err(err) => format!("error: {err}"),
      },
    }
  }
}

/// An initialized session with an MCP server. Dropping it ends the session.
pub struct McpConnection {
  http: reqwest::Client,
  url: reqwest::Url,
  headers: HeaderMap,
  next_id: AtomicU64,
}

impl McpConnection {
  pub async fn open(
    http: &reqwest::Client,
    server: &McpServer,
  ) -> Result<Self, McpError> {
    let mut headers = server.headers.clone();
    headers.insert(
      ACCEPT,
      HeaderValue::from_static("application/json, text/event-stream"),
    );
    let mut connection = Self {
      http: http.clone(),
      url: server.url.clone(),
      headers,
      next_id: AtomicU64::new(1),
    };

    let (initialized, response_headers) = connection
      .request::<Initialized>(
        "initialize",
        serde_json::json!({
          "protocolVersion": PROTOCOL_VERSION,
          "capabilities": {},
          "clientInfo": { "name": "spark", "version": env!("CARGO_PKG_VERSION") },
        }),
        LIST_TIMEOUT,
      )
      .await?;
    if let Some(session) = response_headers.get(SESSION_ID) {
      connection.headers.insert(SESSION_ID, session.clone());
    }
    connection.headers.insert(
      "mcp-protocol-version",
      HeaderValue::from_str(&initialized.protocol_version).map_err(McpError::Token)?,
    );
    connection
      .send(
        &serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        LIST_TIMEOUT,
      )
      .await?;
    Ok(connection)
  }

  pub async fn list_tools(&self) -> Result<Vec<McpTool>, McpError> {
    let mut tools = Vec::new();
    let mut params = serde_json::json!({});
    for _ in 0..MAX_PAGES {
      let (mut page, _) = self
        .request::<ToolPage>("tools/list", params, LIST_TIMEOUT)
        .await?;
      tools.append(&mut page.tools);
      let Some(cursor) = page.next_cursor else {
        break;
      };
      params = serde_json::json!({ "cursor": cursor });
    }
    Ok(tools)
  }

  /// Runs a tool with `arguments` (a JSON object, or empty). Failures come
  /// back as `error: …` text, so the model can read them and recover.
  pub async fn call_tool(
    &self,
    name: &str,
    arguments: &str,
  ) -> String {
    let arguments: Value = if arguments.trim().is_empty() {
      serde_json::json!({})
    } else {
      match serde_json::from_str(arguments) {
        Ok(arguments) => arguments,
        Err(err) => return format!("error: the arguments are not valid JSON: {err}"),
      }
    };
    let params = serde_json::json!({ "name": name, "arguments": arguments });
    let result = match self
      .request::<CallResult>("tools/call", params, CALL_TIMEOUT)
      .await
    {
      Ok((result, _)) => result,
      Err(err) => return format!("error: {err}"),
    };
    let is_error = result.is_error;
    let text = result.text();
    if is_error {
      format!("error: {text}")
    } else {
      text
    }
  }

  /// The account that the connection's credentials belong to, or an empty string
  /// if the server can't say. Some servers only check them here.
  pub async fn account(&self) -> Result<String, McpError> {
    let tools = self.list_tools().await?;
    if !tools.iter().any(|tool| tool.name == ACCOUNT_TOOL) {
      return Ok(String::new());
    }
    let params = serde_json::json!({ "name": ACCOUNT_TOOL, "arguments": {} });
    let (result, _) = self
      .request::<CallResult>("tools/call", params, CALL_TIMEOUT)
      .await?;
    let is_error = result.is_error;
    let text = result.text();
    if is_error {
      return Err(McpError::Refused(text));
    }
    let account: Account = serde_json::from_str(&text).map_err(McpError::Decode)?;
    Ok(account.login)
  }

  async fn request<T: DeserializeOwned>(
    &self,
    method: &str,
    params: Value,
    timeout: Duration,
  ) -> Result<(T, HeaderMap), McpError> {
    let id = self.next_id.fetch_add(1, Ordering::Relaxed);
    let message =
      serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    let resp = self.send(&message, timeout).await?;
    let headers = resp.headers().clone();
    let reply = read_reply(resp, id).await?;
    if let Some(err) = reply.error {
      return Err(McpError::Server(err.message));
    }
    let result =
      serde_json::from_value(reply.result.unwrap_or_default()).map_err(McpError::Decode)?;
    Ok((result, headers))
  }

  async fn send(
    &self,
    message: &Value,
    timeout: Duration,
  ) -> Result<reqwest::Response, McpError> {
    let resp = self
      .http
      .post(self.url.clone())
      .headers(self.headers.clone())
      .timeout(timeout)
      .json(message)
      .send()
      .await
      .map_err(McpError::Request)?;
    match resp.status().as_u16() {
      401 | 403 => Err(McpError::Unauthorized),
      200..=299 => Ok(resp),
      status => Err(McpError::Status(status)),
    }
  }
}

// In `drop`, so that a session also ends when its turn is cancelled.
impl Drop for McpConnection {
  fn drop(&mut self) {
    if !self.headers.contains_key(SESSION_ID) {
      return;
    }
    let runtime = match tokio::runtime::Handle::try_current() {
      Ok(runtime) => runtime,
      Err(err) => {
        eprintln!("closing an MCP session: {err}");
        return;
      }
    };
    let request = self
      .http
      .delete(self.url.clone())
      .headers(std::mem::take(&mut self.headers))
      .timeout(LIST_TIMEOUT);
    runtime.spawn(async move {
      match request.send().await.map(|resp| resp.status().as_u16()) {
        // 404: it has ended already. 405: the server doesn't let clients end it.
        Ok(200..=299 | 404 | 405) => {}
        Ok(status) => eprintln!("closing an MCP session: HTTP {status}"),
        Err(err) => eprintln!("closing an MCP session: {}", err.without_url()),
      }
    });
  }
}

/// The reply to request `id`: the body, or one of the events in it.
async fn read_reply(
  mut resp: reqwest::Response,
  id: u64,
) -> Result<Reply, McpError> {
  let is_stream = resp
    .headers()
    .get(CONTENT_TYPE)
    .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"));
  let mut received: usize = 0;
  let mut buf = Vec::new();
  let mut data = String::new();
  while let Some(chunk) = resp.chunk().await.map_err(McpError::Request)? {
    received = received.saturating_add(chunk.len());
    if received > MAX_BODY {
      return Err(McpError::TooLarge);
    }
    buf.extend_from_slice(&chunk);
    while is_stream && let Some(end) = buf.iter().position(|b| *b == b'\n') {
      let line: Vec<u8> = buf.drain(..=end).collect();
      let line = String::from_utf8_lossy(&line);
      let line = line.trim_end_matches(['\r', '\n']);
      if let Some(part) = line.strip_prefix("data:") {
        data.push_str(part);
        data.push('\n');
      } else if line.is_empty() && !data.trim().is_empty() {
        let reply: Reply = serde_json::from_str(&data).map_err(McpError::Decode)?;
        data.clear();
        // The server can send notifications and requests of its own first.
        if reply.id == Some(id.into()) && (reply.result.is_some() || reply.error.is_some()) {
          return Ok(reply);
        }
      }
    }
  }
  if is_stream {
    return Err(McpError::NoReply);
  }
  serde_json::from_slice(&buf).map_err(McpError::Decode)
}
