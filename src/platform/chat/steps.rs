use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::Digest;
use sha2::Sha256;

use super::TurnEvent;
use super::history::DisplayItem;
use super::history::DisplayTurn;
use super::request::truncate_result;

const MAX_QUESTION: usize = 1000;
const MAX_STEP: usize = 300;
const MAX_STEPS: usize = 6000;
/// The web UI also takes longer text for the answer.
const MAX_REMARK_CHARS: usize = 200;

/// What the model did to answer one message: its remarks and tool calls,
/// without the tools' results or the answer.
#[derive(Debug, Clone)]
pub struct Steps {
  question: String,
  entries: Vec<String>,
  tool_calls: usize,
  /// Text since the last tool call: a remark if another call follows, else the answer.
  text: String,
}

impl Steps {
  /// No steps yet, in answer to `question`.
  pub fn new(question: &str) -> Self {
    Self {
      question: question.to_owned(),
      entries: Vec::new(),
      tool_calls: 0,
      text: String::new(),
    }
  }

  /// Adds what `event` says the model did; whether it was a tool call.
  pub fn record(
    &mut self,
    event: &TurnEvent,
  ) -> bool {
    match event {
      TurnEvent::Delta { text } => {
        self.text.push_str(text);
        false
      }
      TurnEvent::ToolCall {
        name, arguments, ..
      }
      | TurnEvent::ClientToolCall {
        name, arguments, ..
      } => {
        self.tool_call(name, arguments);
        true
      }
      TurnEvent::ToolResult { .. }
      | TurnEvent::Title { .. }
      | TurnEvent::Summary { .. }
      | TurnEvent::Done
      | TurnEvent::Error { .. } => false,
    }
  }

  fn tool_call(
    &mut self,
    name: &str,
    arguments: &str,
  ) {
    let remark = self.text.trim();
    if !remark.is_empty() {
      self.entries.push(remark.to_owned());
    }
    self.text.clear();
    self.entries.push(format!("{name} {arguments}"));
    self.tool_calls = self.tool_calls.saturating_add(1);
  }

  /// Whether there are enough tool calls to be worth a summary.
  #[must_use]
  pub fn need_summary(&self) -> bool {
    self.tool_calls > 1
  }

  /// Whether the text after the last tool call looks like the answer rather
  /// than a remark before another one.
  #[must_use]
  pub fn answering(&self) -> bool {
    let text = self.text.trim();
    text.contains('\n') || text.chars().nth(MAX_REMARK_CHARS).is_some()
  }

  /// Identifies the steps, so that a summary is never shown for others: not
  /// for those of a later reply to the same message, either.
  #[must_use]
  pub fn id(&self) -> String {
    let mut hash = Sha256::new();
    for part in std::iter::once(&self.question).chain(&self.entries) {
      hash.update(part);
      hash.update([0]);
    }
    URL_SAFE_NO_PAD.encode(hash.finalize())
  }

  /// The steps as the model that summarizes them gets them.
  pub(super) fn describe(&self) -> String {
    let mut steps = String::new();
    for step in &self.entries {
      steps.push_str("- ");
      steps.push_str(&truncate_result(step, MAX_STEP));
      steps.push('\n');
    }
    format!(
      "<question>\n{}\n</question>\n<steps>\n{}\n</steps>",
      truncate_result(&self.question, MAX_QUESTION),
      truncate_result(&steps, MAX_STEPS)
    )
  }
}

/// Gives each reply in `turns` its summary from `summaries`, which has them by [`Steps::id`].
pub fn add_summaries(
  turns: &mut [DisplayTurn],
  summaries: &HashMap<String, String>,
) {
  let mut question = "";
  for turn in turns {
    match turn {
      DisplayTurn::User { text, .. } => question = text,
      DisplayTurn::Assistant { items, summary } => {
        let mut steps = Steps::new(question);
        for item in items {
          match item {
            DisplayItem::Text { text } => steps.text.push_str(text),
            DisplayItem::Tool { name, args, .. } => steps.tool_call(name, args),
          }
        }
        *summary = summaries.get(&steps.id()).cloned();
      }
    }
  }
}
