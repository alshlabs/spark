use std::collections::VecDeque;

use serde_json::Value;
use serde_json::json;

use super::AcpError;
use super::protocol;
use super::protocol::ContentChunk;
use super::protocol::Incoming;
use super::protocol::PromptResponse;
use super::protocol::SessionNotification;
use super::protocol::SessionUpdate;
use super::protocol::ToolCallContent;
use crate::platform::harness_event::ContentBlock;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RunStatus;
use crate::platform::process::ContainerReceiver;
use crate::platform::process::ProcessInstance;

/// A prompt run of an ACP agent, from [`AcpProcess::prompt`](super::AcpProcess::prompt), as
/// [`HarnessEvent`]s. Owns the agent, which is killed when this is dropped.
///
/// ACP streams message chunks without marking where a message ends, so a message is ended at
/// its first tool call and when the prompt is answered.
pub struct AcpEvents {
  process: ProcessInstance,
  stdout: ContainerReceiver,
  session_id: String,
  prompt_id: String,
  pending: VecDeque<HarnessEvent>,
  message: Option<Vec<ContentBlock>>,
  ended: bool,
}

impl AcpEvents {
  pub(super) fn new(
    process: ProcessInstance,
    stdout: ContainerReceiver,
    session_id: String,
    prompt_id: String,
  ) -> Self {
    Self {
      process,
      stdout,
      session_id,
      prompt_id,
      pending: VecDeque::from([HarnessEvent::RunStart]),
      message: None,
      ended: false,
    }
  }

  /// The next event. `None` after `run_end`, or once the agent closes its stdout without one.
  pub async fn next(&mut self) -> Option<HarnessEvent> {
    loop {
      if let Some(event) = self.pending.pop_front() {
        return Some(event);
      }
      if self.ended {
        return None;
      }
      let line = self.stdout.recv().await?;
      match serde_json::from_slice(&line) {
        Ok(message) => self.handle(message),
        Err(error) => eprintln!("ignoring unreadable acp output: {error}"),
      }
    }
  }

  /// Asks the agent to stop the prompt. Its events then end with `run_end` `aborted`.
  pub fn cancel(&self) -> Result<(), AcpError> {
    let params = json!({ "sessionId": self.session_id });
    self
      .process
      .write_stdin(protocol::notification("session/cancel", &params))
      .map_err(AcpError::Process)
  }

  fn handle(
    &mut self,
    message: Incoming,
  ) {
    if message.method.as_deref() == Some("session/update") {
      match serde_json::from_value::<SessionNotification>(message.params) {
        Ok(notification) => self.translate(notification.update),
        Err(error) => eprintln!("ignoring unreadable acp session update: {error}"),
      }
    } else if message.is_response_to(&self.prompt_id) {
      self.end(message);
    } else if let Some(reply) = protocol::answer(message)
      && let Err(error) = self.process.write_stdin(reply)
    {
      eprintln!("unable to answer acp agent request: {error}");
    }
  }

  fn translate(
    &mut self,
    update: SessionUpdate,
  ) {
    match update {
      SessionUpdate::AgentMessageChunk {
        content: ContentChunk::Text { text },
      } => self.chunk(text, false),
      SessionUpdate::AgentThoughtChunk {
        content: ContentChunk::Text { text },
      } => self.chunk(text, true),
      SessionUpdate::ToolCall {
        tool_call_id,
        title,
        raw_input,
        status,
        content,
        raw_output,
      } => {
        self.open_message().push(ContentBlock::ToolCall {
          id: tool_call_id.clone(),
          name: title,
          input: raw_input,
        });
        self.end_message();
        self.tool_result(tool_call_id, status.as_deref(), content, raw_output);
      }
      SessionUpdate::ToolCallUpdate {
        tool_call_id,
        status,
        content,
        raw_output,
      } => self.tool_result(tool_call_id, status.as_deref(), content, raw_output),
      SessionUpdate::AgentMessageChunk {
        content: ContentChunk::Other,
      }
      | SessionUpdate::AgentThoughtChunk {
        content: ContentChunk::Other,
      }
      | SessionUpdate::Other => {}
    }
  }

  fn chunk(
    &mut self,
    text: String,
    thinking: bool,
  ) {
    let blocks = self.open_message();
    match (blocks.last_mut(), thinking) {
      (Some(ContentBlock::Text { text: last }), false)
      | (Some(ContentBlock::Thinking { text: last }), true) => last.push_str(&text),
      _ if thinking => blocks.push(ContentBlock::Thinking { text }),
      _ => blocks.push(ContentBlock::Text { text }),
    }
  }

  /// Only finished tool calls produce a result.
  fn tool_result(
    &mut self,
    tool_call_id: String,
    status: Option<&str>,
    content: Vec<ToolCallContent>,
    raw_output: Option<Value>,
  ) {
    let is_error = match status {
      Some("completed") => false,
      Some("failed") => true,
      _ => return,
    };
    self.end_message();
    self.pending.push_back(HarnessEvent::ToolResult {
      tool_call_id,
      output: output_of(content, raw_output),
      is_error,
    });
  }

  fn end(
    &mut self,
    message: Incoming,
  ) {
    self.end_message();
    self.ended = true;
    let status = if let Some(error) = message.error {
      self.pending.push_back(HarnessEvent::Error {
        message: error.into_message(),
      });
      RunStatus::Failed
    } else {
      match serde_json::from_value::<PromptResponse>(message.result) {
        Ok(response) if response.stop_reason == "end_turn" => RunStatus::Completed,
        Ok(response) if response.stop_reason == "cancelled" => RunStatus::Aborted,
        Ok(response) => {
          self.pending.push_back(HarnessEvent::Error {
            message: format!("agent stopped: {}", response.stop_reason),
          });
          RunStatus::Failed
        }
        Err(error) => {
          self.pending.push_back(HarnessEvent::Error {
            message: format!("unreadable prompt response: {error}"),
          });
          RunStatus::Failed
        }
      }
    };
    self.pending.push_back(HarnessEvent::RunEnd { status });
  }

  fn open_message(&mut self) -> &mut Vec<ContentBlock> {
    if self.message.is_none() {
      self.pending.push_back(HarnessEvent::MessageStart);
    }
    self.message.get_or_insert_with(Vec::new)
  }

  fn end_message(&mut self) {
    if let Some(content) = self.message.take() {
      self.pending.push_back(HarnessEvent::MessageEnd {
        model: None,
        content,
      });
    }
  }
}

fn output_of(
  content: Vec<ToolCallContent>,
  raw_output: Option<Value>,
) -> String {
  let mut output = String::new();
  for item in content {
    let text = match item {
      ToolCallContent::Content {
        content: ContentChunk::Text { text },
      } => text,
      ToolCallContent::Diff { path } => format!("edited {path}"),
      ToolCallContent::Content {
        content: ContentChunk::Other,
      }
      | ToolCallContent::Other => continue,
    };
    if !output.is_empty() {
      output.push('\n');
    }
    output.push_str(&text);
  }
  match raw_output {
    Some(Value::String(raw)) if output.is_empty() => raw,
    Some(raw) if output.is_empty() => raw.to_string(),
    _ => output,
  }
}
