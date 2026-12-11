use super::AgentMessage;

/// A record `pi` writes to stdout. Records nothing in spark reads are `Other`.
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum RpcOutput {
  Response {
    id: Option<String>,
    success: bool,
    #[serde(default)]
    data: serde_json::Value,
    error: Option<String>,
  },
  AgentStart,
  MessageStart {
    message: AgentMessage,
  },
  MessageEnd {
    message: AgentMessage,
  },
  AgentSettled {
    #[serde(default)]
    aborted: bool,
  },
  #[serde(other)]
  Other,
}
