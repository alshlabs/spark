use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderName;
use reqwest::header::HeaderValue;

use super::McpError;

const MAX_NAME: usize = 64;
const GATEWAY_KEY: &str = "user.gateway_user_api_key";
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
    "mcp_servers.{server}: {place} may only use ${{env.<NAME>}}, ${{user.gateway_user_api_key}}, ${{user.email}}, ${{needs.<NAME>}} with a name in needs, and the functions base64() and format()"
  )]
  Variable { server: String, place: String },
  #[error(
    "mcp_servers.{server}: {place} needs the environment variable {variable:?}, which is unset or empty"
  )]
  Environment {
    server: String,
    place: String,
    variable: String,
  },
  #[error("mcp_servers.{server}: the name {variable:?} in needs must match [A-Za-z0-9_]{{1,64}}")]
  NeedName { server: String, variable: String },
  #[error("mcp_servers.{server}: {variable:?} is in needs more than once")]
  DuplicateNeed { server: String, variable: String },
  #[error(
    "mcp_servers.{server}: the default of {variable:?} must not be empty, may only use ${{env.<NAME>}}, and must be a valid header value"
  )]
  NeedDefault { server: String, variable: String },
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
  needs: Vec<NeedConfig>,
  /// The emails of those who may use it; `None` for everyone.
  #[serde(default, deserialize_with = "present")]
  allowed_users: Option<Vec<String>>,
  #[serde(default)]
  session: SessionScope,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NeedConfig {
  key: String,
  /// The shared value, used until the user sets their own.
  default: Option<String>,
  /// Markdown that tells people how to get a value.
  description: Option<String>,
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
  /// The email of the signed-in user.
  pub email: &'a str,
  /// The variables the user has set.
  pub variables: &'a HashMap<String, String>,
}

/// A piece of a header's value.
#[derive(Clone)]
enum Part {
  Text(String),
  GatewayKey,
  Email,
  Need(String),
  Base64(Vec<Part>),
  /// The template with its arguments in place.
  Format(Vec<Part>),
}

pub(super) struct ConfiguredNeed {
  pub(super) default: Option<String>,
  pub(super) description: Option<String>,
}

pub(super) struct ConfiguredServer {
  /// `None` to make one from the key.
  pub(super) display_name: Option<String>,
  url: reqwest::Url,
  headers: Vec<(HeaderName, Vec<Part>)>,
  pub(super) needs: BTreeMap<String, ConfiguredNeed>,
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
      let mut needs = BTreeMap::new();
      for need in server.needs {
        if !valid_name(&need.key) {
          return Err(McpServersError::NeedName {
            server: name,
            variable: need.key,
          });
        }
        let default = match need.default {
          Some(value) => Some(resolve_default(&name, &need.key, &value)?),
          None => None,
        };
        let configured = ConfiguredNeed {
          default,
          description: need.description,
        };
        if needs.insert(need.key.clone(), configured).is_some() {
          return Err(McpServersError::DuplicateNeed {
            server: name,
            variable: need.key,
          });
        }
      }
      let url = reqwest::Url::parse(&server.url)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or_else(|| McpServersError::Url(name.clone()))?;
      let mut headers = Vec::with_capacity(server.headers.len());
      for (header, value) in server.headers {
        let place = format!("header {header:?}");
        let parts = split_value(&name, &place, &value, &needs)?;
        let sample = render(&parts, &needs, None).map(HeaderValue::try_from);
        let (Ok(key), Ok(Ok(_))) = (HeaderName::try_from(header.as_str()), sample) else {
          return Err(McpServersError::Header {
            server: name,
            header,
          });
        };
        headers.push((key, parts));
      }
      let used = |need: &str| headers.iter().any(|(_, parts)| uses(parts, need));
      if let Some(variable) = needs.keys().find(|need| !used(need)) {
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
          needs,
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
      let value = render(parts, &server.needs, Some(values))?;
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

fn uses(
  parts: &[Part],
  need: &str,
) -> bool {
  for part in parts {
    let found = match part {
      Part::Need(name) => name == need,
      Part::Base64(inner) | Part::Format(inner) => uses(inner, need),
      Part::Text(_) | Part::GatewayKey | Part::Email => false,
    };
    if found {
      return true;
    }
  }
  false
}

/// The value of `parts`. Without a `user`, what depends on the user is `x`,
/// which only checks that the value is well formed.
fn render(
  parts: &[Part],
  needs: &BTreeMap<String, ConfiguredNeed>,
  user: Option<UserValues<'_>>,
) -> Result<String, McpError> {
  let mut value = String::new();
  for part in parts {
    match part {
      Part::Text(text) => value.push_str(text),
      Part::GatewayKey => value.push_str(user.map_or("x", |user| user.gateway_key)),
      Part::Email => value.push_str(user.map_or("x", |user| user.email)),
      Part::Need(name) => match user {
        None => value.push('x'),
        Some(user) => match user.variables.get(name) {
          Some(own) => value.push_str(own),
          None => value.push_str(
            needs
              .get(name)
              .and_then(|need| need.default.as_deref())
              .ok_or_else(|| McpError::Missing(name.clone()))?,
          ),
        },
      },
      Part::Base64(inner) => value.push_str(&STANDARD.encode(render(inner, needs, user)?)),
      Part::Format(inner) => value.push_str(&render(inner, needs, user)?),
    }
  }
  Ok(value)
}

/// The resolved default of `variable`: not empty, only text and `${env.<NAME>}`, and a valid header value.
fn resolve_default(
  server: &str,
  variable: &str,
  value: &str,
) -> Result<String, McpServersError> {
  let invalid = || McpServersError::NeedDefault {
    server: server.to_owned(),
    variable: variable.to_owned(),
  };
  let place = format!("the default of {variable:?}");
  let parts = split_value(server, &place, value, &BTreeMap::new()).map_err(|err| match err {
    McpServersError::Variable { .. } => invalid(),
    err => err,
  })?;
  let mut resolved = String::new();
  for part in &parts {
    match part {
      Part::Text(text) => resolved.push_str(text),
      Part::GatewayKey | Part::Email | Part::Need(_) | Part::Base64(_) | Part::Format(_) => {
        return Err(invalid());
      }
    }
  }
  if resolved.is_empty() || HeaderValue::try_from(resolved.as_str()).is_err() {
    return Err(invalid());
  }
  Ok(resolved)
}

/// Where a value is, for its errors.
struct Scope<'a> {
  server: &'a str,
  place: &'a str,
  needs: &'a BTreeMap<String, ConfiguredNeed>,
}

impl Scope<'_> {
  fn invalid(&self) -> McpServersError {
    McpServersError::Variable {
      server: self.server.to_owned(),
      place: self.place.to_owned(),
    }
  }
}

/// Splits a value at its variables, and fills in the `${env.<NAME>}`. `place` names
/// where the value is, for the errors.
fn split_value(
  server: &str,
  place: &str,
  value: &str,
  needs: &BTreeMap<String, ConfiguredNeed>,
) -> Result<Vec<Part>, McpServersError> {
  let scope = Scope {
    server,
    place,
    needs,
  };
  let mut parts = Vec::new();
  let mut rest = value;
  while let Some((text, after)) = rest.split_once("${") {
    parts.push(Part::Text(text.to_owned()));
    let (part, after) = term(&scope, after)?;
    parts.push(part);
    rest = after
      .trim_start()
      .strip_prefix('}')
      .ok_or_else(|| scope.invalid())?;
  }
  parts.push(Part::Text(rest.to_owned()));
  Ok(parts)
}

fn term<'a>(
  scope: &Scope<'_>,
  input: &'a str,
) -> Result<(Part, &'a str), McpServersError> {
  let input = input.trim_start();
  if input.starts_with('\'') {
    let (text, rest) = literal(scope, input)?;
    return Ok((Part::Text(text), rest));
  }
  let end = input
    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
    .unwrap_or(input.len());
  let (name, rest) = input.split_at_checked(end).ok_or_else(|| scope.invalid())?;
  let rest = rest.trim_start();
  if let Some(args) = rest.strip_prefix('(') {
    return call(scope, name, args);
  }
  if !rest.starts_with(['}', ',', ')']) {
    return Err(scope.invalid());
  }
  Ok((variable(scope, name)?, rest))
}

fn call<'a>(
  scope: &Scope<'_>,
  name: &str,
  input: &'a str,
) -> Result<(Part, &'a str), McpServersError> {
  match name {
    "base64" => {
      let (arg, rest) = term(scope, input)?;
      let rest = rest
        .trim_start()
        .strip_prefix(')')
        .ok_or_else(|| scope.invalid())?;
      Ok((Part::Base64(vec![arg]), rest))
    }
    "format" => {
      let (template, mut rest) = literal(scope, input)?;
      let mut args = Vec::new();
      loop {
        let after = rest.trim_start();
        if let Some(after) = after.strip_prefix(')') {
          return Ok((Part::Format(expand(scope, &template, &args)?), after));
        }
        let (arg, after) = term(
          scope,
          after.strip_prefix(',').ok_or_else(|| scope.invalid())?,
        )?;
        args.push(arg);
        rest = after;
      }
    }
    _ => Err(scope.invalid()),
  }
}

/// The text of the single-quoted string at the start of `input`, where `''` is a quote.
fn literal<'a>(
  scope: &Scope<'_>,
  input: &'a str,
) -> Result<(String, &'a str), McpServersError> {
  let mut text = String::new();
  let mut rest = input
    .trim_start()
    .strip_prefix('\'')
    .ok_or_else(|| scope.invalid())?;
  loop {
    let (chunk, after) = rest.split_once('\'').ok_or_else(|| scope.invalid())?;
    text.push_str(chunk);
    let Some(more) = after.strip_prefix('\'') else {
      return Ok((text, after));
    };
    text.push('\'');
    rest = more;
  }
}

fn variable(
  scope: &Scope<'_>,
  name: &str,
) -> Result<Part, McpServersError> {
  if name == "user.email" {
    Ok(Part::Email)
  } else if name == GATEWAY_KEY {
    Ok(Part::GatewayKey)
  } else if let Some(need) = name.strip_prefix("needs.") {
    if scope.needs.contains_key(need) {
      Ok(Part::Need(need.to_owned()))
    } else {
      Err(scope.invalid())
    }
  } else {
    let key = name
      .strip_prefix("env.")
      .filter(|key| valid_name(key))
      .ok_or_else(|| scope.invalid())?;
    match std::env::var(key) {
      Ok(value) if !value.is_empty() => Ok(Part::Text(value)),
      _ => Err(McpServersError::Environment {
        server: scope.server.to_owned(),
        place: scope.place.to_owned(),
        variable: key.to_owned(),
      }),
    }
  }
}

/// The parts of a `format` template, with each `{n}` replaced by the n-th argument.
fn expand(
  scope: &Scope<'_>,
  template: &str,
  args: &[Part],
) -> Result<Vec<Part>, McpServersError> {
  let mut parts = Vec::new();
  let mut text = String::new();
  let mut chars = template.chars();
  while let Some(c) = chars.next() {
    match c {
      '{' if chars.as_str().starts_with('{') => {
        text.push('{');
        chars.next();
      }
      '}' if chars.as_str().starts_with('}') => {
        text.push('}');
        chars.next();
      }
      '{' => {
        let (index, after) = chars
          .as_str()
          .split_once('}')
          .ok_or_else(|| scope.invalid())?;
        let arg = Some(index)
          .filter(|i| i.bytes().all(|b| b.is_ascii_digit()))
          .and_then(|i| i.parse::<usize>().ok())
          .and_then(|n| args.get(n))
          .ok_or_else(|| scope.invalid())?;
        parts.push(Part::Text(std::mem::take(&mut text)));
        parts.push(arg.clone());
        chars = after.chars();
      }
      '}' => return Err(scope.invalid()),
      c => text.push(c),
    }
  }
  parts.push(Part::Text(text));
  Ok(parts)
}
