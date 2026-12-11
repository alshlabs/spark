use std::collections::VecDeque;

use super::types::ClaudeOutput;
use super::types::Content;
use super::types::StreamEvent;
use super::types::ToolResultContent;
use super::types::UserBlock;
use super::types::UserContent;
use super::types::tool_result_content::ToolResultBlock;
use crate::platform::harness_event::ContentBlock;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RunStatus;
use crate::platform::process::ContainerReceiver;

/// Starts the id of every interrupt spark sends, so its acknowledgement can be recognised.
pub(super) const INTERRUPT_REQUEST_PREFIX: &str = "spark-interrupt-";

/// A prompt run of `claude`, from [`ClaudeProcess::prompt`](super::ClaudeProcess::prompt), as
/// [`HarnessEvent`]s. Subagent activity is left out.
pub struct ClaudeEvents {
  stdout: ContainerReceiver,
  pending: VecDeque<HarnessEvent>,
  // `claude` sends each block of an assistant message as its own record; they are collected here
  // until the message stops.
  model: Option<String>,
  content: Vec<ContentBlock>,
  // `claude` reports an interrupted prompt as an error result.
  interrupted: bool,
  finished: bool,
}

impl ClaudeEvents {
  pub(crate) fn new(stdout: ContainerReceiver) -> Self {
    Self {
      stdout,
      pending: VecDeque::new(),
      model: None,
      content: Vec::new(),
      interrupted: false,
      finished: false,
    }
  }

  /// The next event. `None` after `run_end`, or once `claude` closes its stdout without one.
  pub async fn next(&mut self) -> Option<HarnessEvent> {
    loop {
      if let Some(event) = self.pending.pop_front() {
        return Some(event);
      }
      if self.finished {
        return None;
      }
      let line = self.stdout.recv().await?;
      match serde_json::from_slice(&line) {
        Ok(output) => self.translate(output),
        Err(error) => eprintln!("ignoring unreadable claude output: {error}"),
      }
    }
  }

  fn translate(
    &mut self,
    output: ClaudeOutput,
  ) {
    match output {
      ClaudeOutput::System { subtype } => {
        if subtype == "init" {
          self.pending.push_back(HarnessEvent::RunStart);
        }
      }
      ClaudeOutput::StreamEvent {
        event,
        parent_tool_use_id: None,
      } => self.translate_stream_event(&event),
      ClaudeOutput::Assistant {
        message,
        parent_tool_use_id: None,
      } => {
        if message.model.is_some() {
          self.model = message.model;
        }
        self
          .content
          .extend(message.content.into_iter().filter_map(content_block));
      }
      ClaudeOutput::User {
        message,
        parent_tool_use_id: None,
      } => {
        let UserContent::Blocks(blocks) = message.content else {
          return;
        };
        for block in blocks {
          match block {
            UserBlock::ToolResult {
              tool_use_id,
              content,
              is_error,
            } => self.pending.push_back(HarnessEvent::ToolResult {
              tool_call_id: tool_use_id,
              output: content.map_or_else(String::new, text_of),
              is_error,
            }),
            UserBlock::Other => {}
          }
        }
      }
      ClaudeOutput::ControlResponse { response } => {
        if response.subtype == "success"
          && response.request_id.starts_with(INTERRUPT_REQUEST_PREFIX)
        {
          self.interrupted = true;
        }
      }
      ClaudeOutput::Result {
        subtype,
        is_error,
        result,
      } => {
        self.finished = true;
        let status = if self.interrupted {
          RunStatus::Aborted
        } else if is_error {
          self.pending.push_back(HarnessEvent::Error {
            message: result.unwrap_or(subtype),
          });
          RunStatus::Failed
        } else {
          RunStatus::Completed
        };
        self.pending.push_back(HarnessEvent::RunEnd { status });
      }
      ClaudeOutput::StreamEvent { .. }
      | ClaudeOutput::Assistant { .. }
      | ClaudeOutput::User { .. }
      | ClaudeOutput::Other => {}
    }
  }

  fn translate_stream_event(
    &mut self,
    event: &StreamEvent,
  ) {
    match event {
      StreamEvent::MessageStart => self.pending.push_back(HarnessEvent::MessageStart),
      StreamEvent::MessageStop => self.pending.push_back(HarnessEvent::MessageEnd {
        model: self.model.take(),
        content: std::mem::take(&mut self.content),
      }),
      StreamEvent::Other => {}
    }
  }
}

fn content_block(content: Content) -> Option<ContentBlock> {
  match content {
    Content::Text { text } => Some(ContentBlock::Text { text }),
    Content::Thinking { thinking } => Some(ContentBlock::Thinking { text: thinking }),
    Content::ToolUse { id, name, input } => Some(ContentBlock::ToolCall { id, name, input }),
    Content::Other => None,
  }
}

fn text_of(content: ToolResultContent) -> String {
  match content {
    ToolResultContent::Text(text) => text,
    ToolResultContent::Blocks(blocks) => {
      let mut output = String::new();
      for block in blocks {
        match block {
          ToolResultBlock::Text { text } => {
            if !output.is_empty() {
              output.push('\n');
            }
            output.push_str(&text);
          }
          ToolResultBlock::Other => {}
        }
      }
      output
    }
  }
}
