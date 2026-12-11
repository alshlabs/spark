use std::collections::VecDeque;

use super::types::AgentMessage;
use super::types::AssistantContent;
use super::types::RpcOutput;
use super::types::ToolResultContent;
use crate::platform::harness_event::ContentBlock;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RunStatus;
use crate::platform::process::ContainerReceiver;

/// A prompt run of `pi`, from [`PiProcess::prompt`](super::PiProcess::prompt), as [`HarnessEvent`]s.
pub struct PiEvents {
  stdout: ContainerReceiver,
  pending: VecDeque<HarnessEvent>,
  last_message_failed: bool,
  settled: bool,
}

impl PiEvents {
  pub(crate) fn new(stdout: ContainerReceiver) -> Self {
    Self {
      stdout,
      pending: VecDeque::new(),
      last_message_failed: false,
      settled: false,
    }
  }

  /// The next event. `None` after `run_end`, or once `pi` closes its stdout without one.
  pub async fn next(&mut self) -> Option<HarnessEvent> {
    loop {
      if let Some(event) = self.pending.pop_front() {
        return Some(event);
      }
      if self.settled {
        return None;
      }
      let line = self.stdout.recv().await?;
      match serde_json::from_slice(&line) {
        Ok(output) => self.translate(output),
        Err(error) => eprintln!("ignoring unreadable pi output: {error}"),
      }
    }
  }

  fn translate(
    &mut self,
    output: RpcOutput,
  ) {
    match output {
      RpcOutput::AgentStart => self.pending.push_back(HarnessEvent::RunStart),
      RpcOutput::MessageStart {
        message: AgentMessage::Assistant { .. },
      } => self.pending.push_back(HarnessEvent::MessageStart),
      RpcOutput::MessageEnd {
        message:
          AgentMessage::Assistant {
            content,
            model,
            stop_reason,
            error_message,
          },
      } => {
        self.pending.push_back(HarnessEvent::MessageEnd {
          model,
          content: content.into_iter().filter_map(content_block).collect(),
        });
        self.last_message_failed = stop_reason.as_deref() == Some("error");
        if self.last_message_failed {
          self.pending.push_back(HarnessEvent::Error {
            message: error_message.unwrap_or_else(|| "pi reported an error".to_owned()),
          });
        }
      }
      RpcOutput::MessageEnd {
        message:
          AgentMessage::ToolResult {
            tool_call_id,
            content,
            is_error,
          },
      } => self.pending.push_back(HarnessEvent::ToolResult {
        tool_call_id,
        output: text_of(content),
        is_error,
      }),
      RpcOutput::AgentSettled { aborted } => {
        self.settled = true;
        let status = if aborted {
          RunStatus::Aborted
        } else if self.last_message_failed {
          RunStatus::Failed
        } else {
          RunStatus::Completed
        };
        self.pending.push_back(HarnessEvent::RunEnd { status });
      }
      RpcOutput::Response { .. }
      | RpcOutput::MessageStart { .. }
      | RpcOutput::MessageEnd { .. }
      | RpcOutput::Other => {}
    }
  }
}

fn content_block(content: AssistantContent) -> Option<ContentBlock> {
  match content {
    AssistantContent::Text { text } => Some(ContentBlock::Text { text }),
    AssistantContent::Thinking { thinking } => Some(ContentBlock::Thinking { text: thinking }),
    AssistantContent::ToolCall {
      id,
      name,
      arguments,
    } => Some(ContentBlock::ToolCall {
      id,
      name,
      input: arguments,
    }),
    AssistantContent::Other => None,
  }
}

fn text_of(content: Vec<ToolResultContent>) -> String {
  let mut output = String::new();
  for block in content {
    match block {
      ToolResultContent::Text { text } => {
        if !output.is_empty() {
          output.push('\n');
        }
        output.push_str(&text);
      }
      ToolResultContent::Other => {}
    }
  }
  output
}
