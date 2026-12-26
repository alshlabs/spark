use std::collections::HashMap;

use rig_core::completion::Message;
use rig_core::completion::message::DocumentSourceKind;
use rig_core::completion::message::Image;
use rig_core::completion::message::ImageMediaType;
use rig_core::completion::message::UserContent;

use super::ChatError;

const MAX_SYSTEM_PROMPT: usize = 32_000;
const MAX_CLIENT_TOOLS: usize = 32;
const MAX_CLIENT_TOOL_BYTES: usize = 64 << 10;
const MAX_MCP_SERVERS: usize = 16;
/// The most images Sail accepts in one request to `DeepSeek`, earlier messages included.
pub(super) const MAX_IMAGES: usize = 6;
const MAX_FILES: usize = 5;
const MAX_FILE_NAME: usize = 255;
/// Of all files of a message together.
const MAX_FILE_BYTES: usize = 200_000;

/// A plain-text file attached to a message.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TextFile {
  pub name: String,
  pub text: String,
}

/// A tool defined by the host page and run in the browser.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ClientTool {
  #[serde(default)]
  pub name: String,
  #[serde(default)]
  pub description: String,
  /// A JSON schema object with `"type": "object"`.
  #[serde(default, rename = "inputSchema")]
  pub input_schema: serde_json::Value,
}

// Not `Debug`: `variables` holds credentials.
/// Body of `POST /iframe/api/chat`.
#[derive(Default, serde::Deserialize)]
pub struct ChatRequest {
  #[serde(default)]
  pub conversation: String,
  #[serde(default)]
  pub message: String,
  #[serde(default)]
  pub model: String,
  #[serde(default, rename = "systemPrompt")]
  pub system_prompt: String,
  /// Sent to Bifrost as `reasoning_effort`, as written.
  #[serde(default, rename = "reasoningLevel")]
  pub reasoning_level: String,
  #[serde(default)]
  pub temperature: Option<f64>,
  #[serde(default)]
  pub top_p: Option<f64>,
  #[serde(default)]
  pub tools: Vec<ClientTool>,
  /// MCP servers whose tools the model gets, in this order.
  #[serde(default, rename = "mcpServers")]
  pub mcp_servers: Vec<String>,
  /// To retry a message: how many of the chat's turns to keep before it. The
  /// rest are replaced once the new reply completes.
  #[serde(default, rename = "keepTurns")]
  pub keep_turns: Option<usize>,
  /// Images of the message, as base64 `data:` URLs.
  #[serde(default)]
  pub images: Vec<String>,
  /// Plain-text files of the message.
  #[serde(default)]
  pub files: Vec<TextFile>,
  /// Whether `model` reads images; set by the server, not the caller.
  #[serde(skip)]
  pub reads_images: bool,
  /// The variables the user has set for MCP servers; set by the server.
  #[serde(skip)]
  pub variables: HashMap<String, String>,
}

impl ChatRequest {
  /// Checks every field against its pattern and range, and that every
  /// `mcpServers` entry is one of `mcp_clients`.
  pub fn validate(
    &self,
    mcp_clients: &[String],
  ) -> Result<(), ChatError> {
    let bad = |reason: &str| Err(ChatError::BadRequest(reason.to_owned()));
    if !valid_conversation_id(&self.conversation) {
      return bad("conversation must match [A-Za-z0-9._:-]{1,128}");
    }
    if self.message.trim().is_empty() {
      return bad("message is required");
    }
    if self.model.is_empty() {
      return bad("model is required");
    }
    if !matches_charset(&self.model, 128, |c| {
      c.is_ascii_alphanumeric() || "._:/+-".contains(c)
    }) {
      return bad("model must match [A-Za-z0-9._:/+-]{1,128}");
    }
    if self.system_prompt.len() > MAX_SYSTEM_PROMPT {
      return bad("systemPrompt exceeds 32000 bytes");
    }
    if !self.reasoning_level.is_empty()
      && !matches_charset(&self.reasoning_level, 20, |c| c.is_ascii_lowercase())
    {
      return bad("reasoningLevel must match [a-z]{1,20}");
    }
    if self.temperature.is_some_and(|t| !(0.0..=2.0).contains(&t)) {
      return bad("temperature must be between 0 and 2");
    }
    if self.top_p.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
      return bad("top_p must be between 0 and 1");
    }
    if !self.images.is_empty() && !self.reads_images {
      return bad("this model can't read images");
    }
    if self.images.len() > MAX_IMAGES {
      return Err(ChatError::BadRequest(format!(
        "at most {MAX_IMAGES} images"
      )));
    }
    if self.images.iter().any(|url| parse_image(url).is_none()) {
      return bad("images must be base64 data URLs of JPEG, PNG, WebP or GIF images");
    }
    validate_files(&self.files)?;
    validate_client_tools(&self.tools)?;
    validate_mcp_servers(&self.mcp_servers)?;
    for server in &self.mcp_servers {
      if !mcp_clients.contains(server) {
        return Err(ChatError::BadRequest(format!(
          "mcpServers: {server:?} is not available on this server"
        )));
      }
    }
    Ok(())
  }

  /// The user's message as the history keeps it: the text, a text part per
  /// file, then the images.
  #[must_use]
  pub fn user_message(&self) -> Message {
    let mut content = vec![UserContent::text(&self.message)];
    content.extend(
      self
        .files
        .iter()
        .map(|file| UserContent::text(file_part(file))),
    );
    content.extend(
      self
        .images
        .iter()
        .filter_map(|url| parse_image(url))
        .map(UserContent::Image),
    );
    Message::User { content }
  }
}

fn validate_files(files: &[TextFile]) -> Result<(), ChatError> {
  if files.len() > MAX_FILES {
    return Err(ChatError::BadRequest(format!("at most {MAX_FILES} files")));
  }
  // `parse_file_part` relies on names having no line breaks.
  if files.iter().any(|file| {
    file.name.is_empty() || file.name.len() > MAX_FILE_NAME || file.name.contains(char::is_control)
  }) {
    return Err(ChatError::BadRequest(format!(
      "file names must have 1 to {MAX_FILE_NAME} bytes and no control characters"
    )));
  }
  if files.iter().map(|file| file.text.len()).sum::<usize>() > MAX_FILE_BYTES {
    return Err(ChatError::BadRequest(format!(
      "files exceed {MAX_FILE_BYTES} bytes together"
    )));
  }
  Ok(())
}

/// `file` as the model and the history get it.
fn file_part(file: &TextFile) -> String {
  format!("<file name=\"{}\">\n{}\n</file>", file.name, file.text)
}

/// The file [`file_part`] wrote as `part`.
pub(super) fn parse_file_part(part: &str) -> Option<TextFile> {
  let (first, rest) = part.split_once('\n')?;
  Some(TextFile {
    name: first
      .strip_prefix("<file name=\"")?
      .strip_suffix("\">")?
      .to_owned(),
    text: rest.strip_suffix("\n</file>")?.to_owned(),
  })
}

fn parse_image(url: &str) -> Option<Image> {
  let (media_type, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
  let media_type = match media_type {
    "image/jpeg" => ImageMediaType::JPEG,
    "image/png" => ImageMediaType::PNG,
    "image/webp" => ImageMediaType::WEBP,
    "image/gif" => ImageMediaType::GIF,
    _ => return None,
  };
  let is_base64 = !data.is_empty()
    && data
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
  is_base64.then(|| Image {
    data: DocumentSourceKind::base64(data),
    media_type: Some(media_type),
    ..Image::default()
  })
}

/// The `data:` URL [`parse_image`] reads as `image`; `None` for other images.
pub(super) fn image_url(image: &Image) -> Option<String> {
  let media_type = match image.media_type.as_ref()? {
    ImageMediaType::JPEG => "image/jpeg",
    ImageMediaType::PNG => "image/png",
    ImageMediaType::WEBP => "image/webp",
    ImageMediaType::GIF => "image/gif",
    ImageMediaType::HEIC | ImageMediaType::HEIF | ImageMediaType::SVG => return None,
  };
  match &image.data {
    DocumentSourceKind::Base64(data) => Some(format!("data:{media_type};base64,{data}")),
    _ => None,
  }
}

/// Whether `id` is a valid conversation id (`[A-Za-z0-9._:-]{1,128}`, the
/// charset Bifrost and nginx accept for session ids).
pub fn valid_conversation_id(id: &str) -> bool {
  matches_charset(id, 128, |c| c.is_ascii_alphanumeric() || "._:-".contains(c))
}

// Client tools: at most 32, names `[A-Za-z0-9_]{1,64}` and unique
// (never a `-`, so they can't clash with Bifrost's MCP tool names), schemas
// of `type: object`, descriptions and schemas together at most 64 KiB.
fn validate_client_tools(tools: &[ClientTool]) -> Result<(), ChatError> {
  if tools.len() > MAX_CLIENT_TOOLS {
    return Err(ChatError::BadRequest(format!(
      "at most {MAX_CLIENT_TOOLS} tools"
    )));
  }
  let mut seen = std::collections::HashSet::new();
  let mut size: usize = 0;
  for tool in tools {
    if !matches_charset(&tool.name, 64, |c| c.is_ascii_alphanumeric() || c == '_') {
      return Err(ChatError::BadRequest(format!(
        "invalid tool name {:?}",
        tool.name
      )));
    }
    if !seen.insert(tool.name.as_str()) {
      return Err(ChatError::BadRequest(format!(
        "duplicate tool name {:?}",
        tool.name
      )));
    }
    if tool
      .input_schema
      .get("type")
      .and_then(serde_json::Value::as_str)
      != Some("object")
    {
      return Err(ChatError::BadRequest(format!(
        "tool {:?}: inputSchema must be a JSON schema with type object",
        tool.name
      )));
    }
    size = size
      .saturating_add(tool.description.len())
      .saturating_add(tool.input_schema.to_string().len());
  }
  if size > MAX_CLIENT_TOOL_BYTES {
    return Err(ChatError::BadRequest(format!(
      "tool definitions exceed {MAX_CLIENT_TOOL_BYTES} bytes"
    )));
  }
  Ok(())
}

/// Checks that `servers` is a valid `mcpServers` list: at most 16 unique names
/// matching `[A-Za-z0-9_]{1,64}`. Not whether they exist.
pub fn validate_mcp_servers(servers: &[String]) -> Result<(), ChatError> {
  if servers.len() > MAX_MCP_SERVERS {
    return Err(ChatError::BadRequest(format!(
      "mcpServers: at most {MAX_MCP_SERVERS} entries"
    )));
  }
  let mut seen = std::collections::HashSet::new();
  for server in servers {
    if !matches_charset(server, 64, |c| c.is_ascii_alphanumeric() || c == '_') {
      return Err(ChatError::BadRequest(format!(
        "mcpServers: invalid name {server:?}"
      )));
    }
    if !seen.insert(server.as_str()) {
      return Err(ChatError::BadRequest(format!(
        "mcpServers: duplicate name {server:?}"
      )));
    }
  }
  Ok(())
}

/// `text` cut to at most `max` bytes on a character boundary, with
/// `\n[truncated]` appended when anything was cut.
pub fn truncate_result(
  text: &str,
  max: usize,
) -> String {
  if text.len() <= max {
    return text.to_owned();
  }
  let mut end = max;
  while !text.is_char_boundary(end) {
    end = end.saturating_sub(1);
  }
  format!("{}\n[truncated]", text.get(..end).unwrap_or_default())
}

fn matches_charset(
  s: &str,
  max_len: usize,
  allowed: impl Fn(char) -> bool,
) -> bool {
  !s.is_empty() && s.len() <= max_len && s.chars().all(allowed)
}
