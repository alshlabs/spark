use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::platform::bifrost::ModelCatalog;
use crate::platform::bifrost::ModelConfig;
use crate::platform::bifrost::ModelReportingMapping;
use crate::platform::mcp::McpServerConfig;
use crate::platform::mcp::McpServers;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
  app: Option<AppConfig>,
  naming_model: Option<String>,
  default_enabled_mcps: Option<Vec<String>>,
  model_config: Option<Vec<ModelConfig>>,
  model_reporting_mappings: Option<Vec<ModelReportingMapping>>,
  /// `None` when every entry is commented out.
  mcp_servers: Option<BTreeMap<String, McpServerConfig>>,
  iframe: Option<IframeConfig>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IframeConfig {
  allowed_origins: Vec<String>,
  name: Option<String>,
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AppConfig {
  title: Option<String>,
  icon_path: Option<PathBuf>,
}

const DEFAULT_TITLE: &str = "Spark";
const FRAME_ANCESTORS: &str = "frame-ancestors 'self'";

/// The settings in `--config-file`.
pub struct Config {
  /// The app's name.
  pub title: String,
  /// The embedded chat's name.
  pub iframe_name: String,
  /// The app's icon, relative to the config file; `None` for Spark's own.
  pub icon_path: Option<PathBuf>,
  /// The model that names new chats; `None` to leave them named after their first message.
  pub naming_model: Option<String>,
  pub models: ModelCatalog,
  pub mcp_servers: McpServers,
  /// The frame's `Content-Security-Policy`: the sites that may embed the chat.
  pub frame_ancestors: String,
}

impl Default for Config {
  fn default() -> Self {
    Self {
      title: DEFAULT_TITLE.to_owned(),
      iframe_name: DEFAULT_TITLE.to_owned(),
      icon_path: None,
      naming_model: None,
      models: ModelCatalog::default(),
      mcp_servers: McpServers::default(),
      frame_ancestors: FRAME_ANCESTORS.to_owned(),
    }
  }
}

impl Config {
  /// Reads the config file. Errors never quote it: it holds credentials.
  pub fn from_yaml(yaml: &str) -> anyhow::Result<Self> {
    let file: ConfigFile = serde_saphyr::from_str(yaml).map_err(|err| match err.location() {
      Some(location) => anyhow::anyhow!("not a valid config (line {})", location.line()),
      None => anyhow::anyhow!("not a valid config"),
    })?;
    let app = file.app.unwrap_or_default();
    let title = app
      .title
      .map(|title| title.trim().to_owned())
      .filter(|title| !title.is_empty())
      .unwrap_or_else(|| DEFAULT_TITLE.to_owned());
    let mut iframe_name = title.clone();
    let mut frame_ancestors = FRAME_ANCESTORS.to_owned();
    if let Some(iframe) = file.iframe {
      anyhow::ensure!(
        !iframe.allowed_origins.is_empty(),
        "iframe.allowed_origins is empty"
      );
      for (number, entry) in (1..).zip(&iframe.allowed_origins) {
        let Some(origin) = origin(entry) else {
          anyhow::bail!(
            "iframe.allowed_origins: entry {number} is not an origin such as https://wiki.example.com (http or https, a host and an optional port, nothing else)"
          );
        };
        frame_ancestors.push(' ');
        frame_ancestors.push_str(&origin);
      }
      if let Some(name) = iframe.name.as_deref().map(str::trim)
        && !name.is_empty()
      {
        name.clone_into(&mut iframe_name);
      }
    }
    Ok(Self {
      title,
      iframe_name,
      icon_path: app.icon_path,
      naming_model: file
        .naming_model
        .map(|model| model.trim().to_owned())
        .filter(|model| !model.is_empty()),
      models: ModelCatalog::new(
        file.model_config.unwrap_or_default(),
        file.model_reporting_mappings.unwrap_or_default(),
      )?,
      mcp_servers: McpServers::new(
        file.mcp_servers.unwrap_or_default(),
        file.default_enabled_mcps,
      )?,
      frame_ancestors,
    })
  }
}

/// `entry` in lowercase, if it is an origin and nothing else. It goes into a
/// response header, so anything more (a path, a wildcard, `;`) is refused.
fn origin(entry: &str) -> Option<String> {
  let origin = entry.to_ascii_lowercase();
  let authority = origin
    .strip_prefix("https://")
    .or_else(|| origin.strip_prefix("http://"))?;
  let (host, port) = match authority.split_once(':') {
    Some((host, port)) => (host, Some(port)),
    None => (authority, None),
  };
  let label = |label: &str| {
    !label.is_empty()
      && label
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
  };
  // `parse` alone would accept a `+`.
  let number = |port: &str| {
    port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port > 0)
  };
  (host.split('.').all(label) && port.is_none_or(number)).then_some(origin)
}
