use anyhow::Context;

use crate::platform::model_api::ModelApiKind;

/// Runtime configuration, as loaded from `config.default.yml`.
#[derive(Debug, serde::Deserialize)]
pub struct Config {
  /// Adds a `pi` and a `claude` harness found on `PATH`, see [`Config::with_detected_harnesses`].
  #[serde(default = "default_true")]
  pub auto_detect_harnesses: bool,
  /// Commits, pulls and pushes the Spark home directory every 30 seconds when it is a git
  /// repository.
  #[serde(default)]
  pub auto_sync_git_home: bool,
  /// The URL the server is reached at from outside, which workflows use to link to it.
  #[serde(default)]
  pub public_url: Option<String>,
  /// Deletes workflow runs, their logs and prompt runs this many days after they finish. `None`
  /// keeps them forever.
  #[serde(default)]
  pub log_retention_days: Option<std::num::NonZeroU32>,
  #[serde(default)]
  pub harnesses: Vec<HarnessConfig>,
  /// Model HTTP APIs that prompts can be sent to without a harness.
  #[serde(default)]
  pub model_apis: Vec<ModelApiConfig>,
  #[serde(default)]
  pub workflows: WorkflowsConfig,
}

/// Settings shared by every workflow.
#[derive(Debug, serde::Deserialize)]
pub struct WorkflowsConfig {
  /// Read-only values TypeScript nodes read through `workflow.env`.
  #[serde(default)]
  pub env: std::sync::Arc<serde_json::Map<String, serde_json::Value>>,
  /// Most memory one TypeScript node may use, in MiB. `fetch` bodies and `$` output, up to 64 MiB
  /// each, count against it.
  #[serde(default = "default_heap_limit")]
  pub heap_limit: usize,
}

impl Default for WorkflowsConfig {
  fn default() -> Self {
    Self {
      env: std::sync::Arc::default(),
      heap_limit: default_heap_limit(),
    }
  }
}

fn default_heap_limit() -> usize {
  256
}

impl Config {
  /// Parses `content`, replacing `${env.NAME}` in every string value with that variable's value.
  pub fn from_yaml(content: &str) -> anyhow::Result<Self> {
    let mut value = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(content)?;
    interpolate_values(&mut value, &|name: &str| std::env::var(name))?;
    Ok(serde_yaml_ng::from_value::<Config>(value)?)
  }

  /// When `auto_detect_harnesses` is set, adds a harness named `pi` or `claude` for each of those
  /// binaries found on `PATH`, unless a configured harness already has that name.
  pub fn with_detected_harnesses(mut self) -> Self {
    if !self.auto_detect_harnesses {
      return self;
    }
    for (name, kind) in [("pi", HarnessKind::Pi), ("claude", HarnessKind::Claude)] {
      if self.harnesses.iter().any(|harness| harness.name == name) {
        continue;
      }
      match which::which(name) {
        Ok(bin) => self.harnesses.push(HarnessConfig {
          name: name.to_string(),
          kind,
          bin,
          models: Vec::new(),
          args: Vec::new(),
        }),
        Err(which::Error::CannotFindBinaryPath) => {}
        Err(error) => eprintln!("Cannot auto-detect harness `{name}`: {error}"),
      }
    }
    self
  }
}

/// `config.yml` as written and as parsed.
pub struct LoadedConfig {
  pub config: Config,
  pub yaml: String,
}

/// Parses `yaml` and adds the detected harnesses, see [`Config::with_detected_harnesses`].
pub async fn load(yaml: String) -> anyhow::Result<LoadedConfig> {
  let config = Config::from_yaml(&yaml)?;
  let config = tokio::task::spawn_blocking(move || config.with_detected_harnesses())
    .await
    .context("detecting harnesses")?;
  Ok(LoadedConfig { config, yaml })
}

fn default_true() -> bool {
  true
}

/// An agent harness the runtime can launch.
#[derive(Debug, serde::Deserialize)]
pub struct HarnessConfig {
  pub name: String,
  pub kind: HarnessKind,
  pub bin: std::path::PathBuf,
  /// Models to offer for harnesses that cannot list their own, such as `claude` and `codex`.
  #[serde(default)]
  pub models: Vec<String>,
  /// Arguments for `bin`, such as the flag that makes an `acp` agent speak ACP over stdio.
  #[serde(default)]
  pub args: Vec<String>,
}

/// Which agent CLI a harness runs.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HarnessKind {
  Pi,
  Claude,
  /// Any agent speaking the Agent Client Protocol over stdio.
  Acp,
  /// `opencode`, run as an ACP agent with `opencode acp`.
  Opencode,
  /// `codex`, run non-interactively with `codex exec`.
  Codex,
}

/// A model HTTP API prompts can be sent to without a harness.
#[derive(Debug, serde::Deserialize)]
pub struct ModelApiConfig {
  pub name: String,
  pub api: ModelApiKind,
  pub base_url: String,
  #[serde(default)]
  pub api_key: Option<String>,
}

const ENV_PREFIX: &str = "${env.";

fn interpolate_values(
  value: &mut serde_yaml_ng::Value,
  var: &impl Fn(&str) -> Result<String, std::env::VarError>,
) -> anyhow::Result<()> {
  match value {
    serde_yaml_ng::Value::String(text) => *text = interpolate_env(text, var)?,
    serde_yaml_ng::Value::Sequence(items) => {
      for item in items {
        interpolate_values(item, var)?;
      }
    }
    serde_yaml_ng::Value::Mapping(entries) => {
      for value in entries.values_mut() {
        interpolate_values(value, var)?;
      }
    }
    serde_yaml_ng::Value::Tagged(tagged) => interpolate_values(&mut tagged.value, var)?,
    serde_yaml_ng::Value::Null
    | serde_yaml_ng::Value::Bool(_)
    | serde_yaml_ng::Value::Number(_) => {}
  }
  Ok(())
}

fn interpolate_env(
  text: &str,
  var: &impl Fn(&str) -> Result<String, std::env::VarError>,
) -> anyhow::Result<String> {
  let mut interpolated = String::with_capacity(text.len());
  let mut rest = text;
  while let Some((before, after_prefix)) = rest.split_once(ENV_PREFIX) {
    let Some((name, after)) = after_prefix.split_once('}') else {
      break;
    };
    let value = var(name).map_err(|error| {
      anyhow::Error::new(error).context(format!(
        "Environment variable `{name}` referenced in config is not set"
      ))
    })?;
    interpolated.push_str(before);
    interpolated.push_str(&value);
    rest = after;
  }
  interpolated.push_str(rest);
  Ok(interpolated)
}

#[cfg(test)]
mod test;
