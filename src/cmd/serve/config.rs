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
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AppConfig {
  title: Option<String>,
  icon_path: Option<PathBuf>,
}

const DEFAULT_TITLE: &str = "Spark";

/// The settings in `--config-file`.
pub struct Config {
  /// The app's name.
  pub title: String,
  /// The app's icon, relative to the config file; `None` for Spark's own.
  pub icon_path: Option<PathBuf>,
  /// The model that names new chats; `None` to leave them named after their first message.
  pub naming_model: Option<String>,
  pub models: ModelCatalog,
  pub mcp_servers: McpServers,
}

impl Default for Config {
  fn default() -> Self {
    Self {
      title: DEFAULT_TITLE.to_owned(),
      icon_path: None,
      naming_model: None,
      models: ModelCatalog::default(),
      mcp_servers: McpServers::default(),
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
    Ok(Self {
      title: app
        .title
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| DEFAULT_TITLE.to_owned()),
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
    })
  }
}
