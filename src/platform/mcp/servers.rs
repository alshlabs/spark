use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

use reqwest::header::HeaderMap;
use reqwest::header::HeaderName;
use reqwest::header::HeaderValue;

use super::McpError;

const MAX_NAME: usize = 64;
const GATEWAY_KEY: &str = "req.gateway_user_api_key";
const ENABLED_BY_DEFAULT: [&str; 2] = ["web_search", "wiki_read_only"];

/// An invalid server config. Messages never quote it: it holds credentials.
#[derive(Debug, thiserror::Error)]
pub enum McpServersError {
  #[error("mcp_servers: the name {0:?} must match [A-Za-z0-9_]{{1,64}}")]
  Name(String),
  #[error("mcp_servers.{0}: url must be an http or https URL")]
  Url(String),
  #[error("mcp_servers.{server}: invalid header {header:?}")]
  Header { server: String, header: String },
  #[error(
    "mcp_servers.{server}: header {header:?} may only use ${{env.<NAME>}}, ${{req.gateway_user_api_key}} and ${{needs.<NAME>}} with a name in needs"
  )]
  Variable { server: String, header: String },
  #[error(
    "mcp_servers.{server}: header {header:?} needs the environment variable {variable:?}, which is unset or empty"
  )]
  Environment {
    server: String,
    header: String,
    variable: String,
  },
  #[error("mcp_servers.{server}: the name {variable:?} in needs must match [A-Za-z0-9_]{{1,64}}")]
  NeedName { server: String, variable: String },
  #[error("mcp_servers.{server}: no header uses {variable:?}, which is in needs")]
  UnusedNeed { server: String, variable: String },
}

/// One server as written in the server config.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerConfig {
  #[serde(rename = "type")]
  _transport: Transport,
  /// What people see instead of the name made from the key.
  name: Option<String>,
  url: String,
  #[serde(default)]
  headers: BTreeMap<String, String>,
  /// Variables that each user sets for themselves.
  #[serde(default)]
  needs: BTreeSet<String>,
  /// The emails of those who may use it; `None` for everyone.
  #[serde(default, deserialize_with = "present")]
  allowed_users: Option<Vec<String>>,
  #[serde(default)]
  session: SessionScope,
}

/// Keeps `allowed_users:` without a value from meaning everyone.
fn present<'de, D: serde::Deserializer<'de>>(
  deserializer: D
) -> Result<Option<Vec<String>>, D::Error> {
  serde::Deserialize::deserialize(deserializer).map(Some)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Transport {
  Http,
}

/// How long a session with an MCP server lives.
#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SessionScope {
  /// One session for all the tool calls of a turn.
  #[default]
  Turn,
  /// A new session for each tool call, so no state carries over.
  Call,
}

/// Where an MCP server is, and the headers to send it for one user.
pub struct McpServer {
  pub(super) url: reqwest::Url,
  pub(super) headers: HeaderMap,
  pub(super) session: SessionScope,
}

/// What the headers of a server can hold that differs per user.
#[derive(Clone, Copy)]
pub struct UserValues<'a> {
  pub gateway_key: &'a str,
  /// The variables the user has set.
  pub variables: &'a HashMap<String, String>,
}

/// A piece of a header's value.
enum Part {
  Text(String),
  GatewayKey,
  Need(String),
}

pub(super) struct ConfiguredServer {
  /// `None` to make one from the key.
  pub(super) display_name: Option<String>,
  url: reqwest::Url,
  headers: Vec<(HeaderName, Vec<Part>)>,
  pub(super) needs: BTreeSet<String>,
  /// Lowercase emails; `None` for everyone.
  pub(super) allowed_users: Option<BTreeSet<String>>,
  session: SessionScope,
}

/// The MCP servers in the server config, by name.
#[derive(Default)]
pub struct McpServers {
  pub(super) servers: BTreeMap<String, ConfiguredServer>,
  /// `None` when the server config doesn't say.
  enabled_by_default: Option<Vec<String>>,
}

impl McpServers {
  /// `enabled_by_default` is `None` when the server config doesn't say.
  pub fn new(
    configs: BTreeMap<String, McpServerConfig>,
    enabled_by_default: Option<Vec<String>>,
  ) -> Result<Self, McpServersError> {
    let mut servers = BTreeMap::new();
    for (name, server) in configs {
      if !valid_name(&name) {
        return Err(McpServersError::Name(name));
      }
      if let Some(variable) = server.needs.iter().find(|need| !valid_name(need)) {
        return Err(McpServersError::NeedName {
          server: name,
          variable: variable.clone(),
        });
      }
      let url = reqwest::Url::parse(&server.url)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or_else(|| McpServersError::Url(name.clone()))?;
      let mut headers = Vec::with_capacity(server.headers.len());
      for (header, value) in server.headers {
        let parts = split_value(&name, &header, &value, &server.needs)?;
        let (Ok(key), Ok(_)) = (
          HeaderName::try_from(header.as_str()),
          HeaderValue::try_from(sample(&parts)),
        ) else {
          return Err(McpServersError::Header {
            server: name,
            header,
          });
        };
        headers.push((key, parts));
      }
      let used = |need: &str| {
        headers
          .iter()
          .flat_map(|(_, parts)| parts)
          .any(|part| matches!(part, Part::Need(name) if name == need))
      };
      if let Some(variable) = server.needs.iter().find(|need| !used(need)) {
        return Err(McpServersError::UnusedNeed {
          server: name,
          variable: variable.clone(),
        });
      }
      servers.insert(
        name,
        ConfiguredServer {
          display_name: server
            .name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty()),
          url,
          headers,
          needs: server.needs,
          allowed_users: server.allowed_users.map(|emails| {
            emails
              .iter()
              .map(|email| email.trim().to_lowercase())
              .collect()
          }),
          session: server.session,
        },
      );
    }
    Ok(Self {
      servers,
      enabled_by_default,
    })
  }

  /// The server called `name`, for the user with `values`.
  pub fn server(
    &self,
    name: &str,
    values: UserValues<'_>,
  ) -> Result<McpServer, McpError> {
    let server = self.servers.get(name).ok_or(McpError::NotConfigured)?;
    let mut headers = HeaderMap::with_capacity(server.headers.len());
    for (header, parts) in &server.headers {
      let value: String = parts
        .iter()
        .map(|part| match part {
          Part::Text(text) => Ok(text.as_str()),
          Part::GatewayKey => Ok(values.gateway_key),
          Part::Need(name) => values
            .variables
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| McpError::Missing(name.clone())),
        })
        .collect::<Result<_, _>>()?;
      let mut value = HeaderValue::try_from(value).map_err(McpError::Token)?;
      value.set_sensitive(true);
      headers.insert(header, value);
    }
    Ok(McpServer {
      url: server.url.clone(),
      headers,
      session: server.session,
    })
  }

  pub fn contains(
    &self,
    name: &str,
  ) -> bool {
    self.servers.contains_key(name)
  }

  /// Whether the user with the lowercase `email` may use the server called `name`.
  pub fn allows(
    &self,
    name: &str,
    email: &str,
  ) -> bool {
    self.servers.get(name).is_some_and(|server| {
      server
        .allowed_users
        .as_ref()
        .is_none_or(|emails| emails.contains(email))
    })
  }

  pub fn names(&self) -> impl Iterator<Item = &str> {
    self.servers.keys().map(String::as_str)
  }

  /// Whether `name` is on for a user who hasn't chosen their tools yet.
  pub fn enabled_by_default(
    &self,
    name: &str,
  ) -> bool {
    match &self.enabled_by_default {
      Some(names) => names.iter().any(|n| n == name),
      None => ENABLED_BY_DEFAULT.contains(&name),
    }
  }
}

fn valid_name(name: &str) -> bool {
  (1..=MAX_NAME).contains(&name.len())
    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The value with `x` for what isn't known until there is a user.
fn sample(parts: &[Part]) -> String {
  parts
    .iter()
    .map(|part| match part {
      Part::Text(text) => text,
      Part::GatewayKey | Part::Need(_) => "x",
    })
    .collect()
}

/// Splits a header's value at its variables, and fills in the `${env.<NAME>}`.
fn split_value(
  server: &str,
  header: &str,
  value: &str,
  needs: &BTreeSet<String>,
) -> Result<Vec<Part>, McpServersError> {
  let invalid = || McpServersError::Variable {
    server: server.to_owned(),
    header: header.to_owned(),
  };
  let mut parts = Vec::new();
  let mut rest = value;
  while let Some((text, after)) = rest.split_once("${") {
    parts.push(Part::Text(text.to_owned()));
    let (variable, after) = after.split_once('}').ok_or_else(invalid)?;
    if variable == GATEWAY_KEY {
      parts.push(Part::GatewayKey);
    } else if let Some(name) = variable.strip_prefix("needs.") {
      parts.push(Part::Need(needs.get(name).ok_or_else(invalid)?.clone()));
    } else {
      let name = variable
        .strip_prefix("env.")
        .filter(|name| valid_name(name))
        .ok_or_else(invalid)?;
      match std::env::var(name) {
        Ok(value) if !value.is_empty() => parts.push(Part::Text(value)),
        _ => {
          return Err(McpServersError::Environment {
            server: server.to_owned(),
            header: header.to_owned(),
            variable: name.to_owned(),
          });
        }
      }
    }
    rest = after;
  }
  parts.push(Part::Text(rest.to_owned()));
  Ok(parts)
}
