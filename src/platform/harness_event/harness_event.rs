use super::ContentBlock;
use super::RunStatus;

/// One step of a harness run, in spark's format shared by every harness.
///
/// A run is `run_start`, then any number of messages and tool results, then `run_end`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HarnessEvent {
  /// The harness started working on the prompt.
  RunStart,
  /// An assistant message started.
  MessageStart,
  /// The current assistant message is complete.
  MessageEnd {
    model: Option<String>,
    content: Vec<ContentBlock>,
  },
  /// The output of the tool call `tool_call_id` from an earlier `message_end`.
  ToolResult {
    tool_call_id: String,
    output: String,
    is_error: bool,
  },
  /// The harness reported an error.
  Error { message: String },
  /// The run is over. Nothing follows it.
  RunEnd { status: RunStatus },
}
