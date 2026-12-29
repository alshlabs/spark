use rig_core::completion::AssistantContent;
use rig_core::completion::Message;
use rig_core::completion::message::ToolResultContent;
use rig_core::completion::message::UserContent;

use super::request::TextFile;
use super::request::image_url;
use super::request::parse_file_part;

const MAX_TITLE_CHARS: usize = 80;

/// One turn of a saved conversation as the web UI shows it.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum DisplayTurn {
  User {
    text: String,
    /// As `data:` URLs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    images: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<TextFile>,
  },
  /// Everything the assistant did between two user messages.
  Assistant {
    items: Vec<DisplayItem>,
    /// What the steps before the answer were, in one line.
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
  },
}

/// A step of an assistant turn.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum DisplayItem {
  Text {
    text: String,
  },
  Tool {
    id: String,
    name: String,
    args: String,
    /// `None` when the history holds no result for the call.
    result: Option<String>,
    /// Run in the host page rather than through a Bifrost MCP client.
    client: bool,
  },
}

/// A conversation's title: `message` with whitespace collapsed, cut to 80 characters.
pub fn conversation_title(message: &str) -> String {
  let mut title = String::new();
  for word in message.split_whitespace() {
    if !title.is_empty() {
      title.push(' ');
    }
    title.push_str(word);
  }
  match title.char_indices().nth(MAX_TITLE_CHARS) {
    Some((end, _)) => format!("{}…", title.get(..end).unwrap_or_default().trim_end()),
    None => title,
  }
}

/// The number of turns in `messages`, each starting with a user's message.
pub fn count_turns(messages: &[Message]) -> usize {
  let mut turns: usize = 0;
  for message in messages {
    if starts_turn(message) {
      turns = turns.saturating_add(1);
    }
  }
  turns
}

/// Cuts `messages` to its first `turns` turns, each starting with a user's message.
pub fn keep_turns(
  messages: &mut Vec<Message>,
  turns: usize,
) {
  let mut seen: usize = 0;
  for (i, message) in messages.iter().enumerate() {
    if !starts_turn(message) {
      continue;
    }
    if seen == turns {
      messages.truncate(i);
      return;
    }
    seen = seen.saturating_add(1);
  }
}

fn starts_turn(message: &Message) -> bool {
  // Tool results are user messages too.
  matches!(message, Message::User { content }
    if content.iter().any(|part| matches!(part, UserContent::Text(_))))
}

/// Whether the user or the assistant wrote `text`, which must be lowercase, in
/// `messages`, ignoring case. Files, tool calls and their results don't count.
pub fn mentions(
  messages: &[Message],
  text: &str,
) -> bool {
  let found = |written: &str| written.to_lowercase().contains(text);
  messages.iter().any(|message| match message {
    Message::System { .. } => false,
    // The files come after the message.
    Message::User { content } => {
      matches!(content.first(), Some(UserContent::Text(t)) if found(&t.text))
    }
    Message::Assistant(reply) => reply
      .content
      .iter()
      .any(|part| matches!(part, AssistantContent::Text(t) if found(&t.text))),
  })
}

/// `messages` (a turn history) as the web UI shows it. MCP tools are named
/// `<client>-<tool>`; the name of a client tool never has a `-`.
pub fn display_turns(messages: &[Message]) -> Vec<DisplayTurn> {
  let mut turns = Vec::new();
  for message in messages {
    match message {
      Message::System { .. } => {}
      Message::User { content } => {
        for (i, part) in content.iter().enumerate() {
          match part {
            UserContent::Text(text) if i > 0 => {
              if let Some(DisplayTurn::User { files, .. }) = turns.last_mut() {
                files.extend(parse_file_part(&text.text));
              }
            }
            UserContent::Text(text) => turns.push(DisplayTurn::User {
              text: text.text.clone(),
              images: Vec::new(),
              files: Vec::new(),
            }),
            UserContent::Image(image) => {
              if let Some(DisplayTurn::User { images, .. }) = turns.last_mut() {
                images.extend(image_url(image));
              }
            }
            UserContent::ToolResult(result) => {
              let id = result.call.wire();
              if let Some(DisplayTurn::Assistant { items, .. }) = turns.last_mut()
                && let Some(DisplayItem::Tool { result: slot, .. }) = items
                  .iter_mut()
                  .rev()
                  .find(|item| matches!(item, DisplayItem::Tool { id: i, .. } if *i == id))
              {
                *slot = Some(result_text(&result.content));
              }
            }
            _ => {}
          }
        }
      }
      Message::Assistant(reply) => {
        if !matches!(turns.last(), Some(DisplayTurn::Assistant { .. })) {
          turns.push(DisplayTurn::Assistant {
            items: Vec::new(),
            summary: None,
          });
        }
        let Some(DisplayTurn::Assistant { items, .. }) = turns.last_mut() else {
          continue;
        };
        for part in &reply.content {
          match part {
            AssistantContent::Text(text) if !text.text.is_empty() => {
              items.push(DisplayItem::Text {
                text: text.text.clone(),
              });
            }
            AssistantContent::ToolCall(call) => {
              let name = call.function.name.as_str();
              items.push(DisplayItem::Tool {
                id: call.id.wire().into_owned(),
                name: name.to_owned(),
                args: call.function.raw_arguments(),
                result: None,
                client: !name.contains('-'),
              });
            }
            _ => {}
          }
        }
      }
    }
  }
  turns
}

fn result_text(content: &[ToolResultContent]) -> String {
  let mut text = String::new();
  for part in content {
    if let ToolResultContent::Text(part) = part {
      text.push_str(&part.text);
    }
  }
  text
}
