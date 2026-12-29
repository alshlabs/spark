use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use serde::de::DeserializeOwned;

use super::Capability;
use super::ModelCatalog;
use super::model_catalog::Model;

const KEY_TTL: Duration = Duration::from_mins(5);
/// Users whose key has no team.
const DEFAULT_TEAM: &str = "level-1";
const MAX_BODY: usize = 8 << 20;
const MAX_ERROR_BODY: usize = 300;

/// Failure of a call to Bifrost. Messages are safe to show to the user: they
/// never contain key values or credentials.
#[derive(Debug, thiserror::Error)]
pub enum BifrostError {
  #[error("bifrost: {0}")]
  Request(#[source] reqwest::Error),
  #[error("bifrost {method} {path}: HTTP {status}: {body}")]
  Status {
    method: reqwest::Method,
    path: String,
    status: u16,
    body: String,
  },
  #[error("bifrost {method} {path}: {source}")]
  Decode {
    method: reqwest::Method,
    path: String,
    #[source]
    source: serde_json::Error,
  },
  #[error("{count} Bifrost keys are named {email}; ask an admin to remove the extras")]
  Duplicate { count: usize, email: String },
  #[error("bifrost has no providers")]
  NoProviders,
  #[error("key for {0} not found after creating it")]
  MissingAfterCreate(String),
  #[error("your Bifrost key ({0}) is disabled")]
  Disabled(String),
  #[error("Bifrost returned key {0} without a value")]
  NoValue(String),
  #[error("virtual key cache lock poisoned")]
  Poisoned,
  #[error("unknown time zone {0}")]
  InvalidTimeZone(String),
  #[error("the server's clock is before 1970")]
  Clock(#[source] std::time::SystemTimeError),
}

/// Finds the Bifrost virtual key named after a user's email
/// (case-insensitive), creating one with every provider if there is none.
/// Keys are cached for five minutes.
pub struct VirtualKeys {
  http: reqwest::Client,
  base_url: String,
  user: String,
  password: String,
  pub(super) catalog: ModelCatalog,
  cache: Mutex<HashMap<String, (String, Instant)>>,
  create: tokio::sync::Mutex<()>,
}

#[derive(serde::Deserialize, Default)]
struct KeyInfo {
  #[serde(default)]
  id: String,
  #[serde(default)]
  name: String,
  #[serde(default)]
  value: String,
  #[serde(default)]
  is_active: bool,
  team: Option<Team>,
}

#[derive(serde::Deserialize)]
struct Team {
  name: String,
}

#[derive(serde::Deserialize)]
struct KeyList {
  /// `null` when no key matches.
  virtual_keys: Option<Vec<KeyInfo>>,
}

#[derive(serde::Deserialize)]
struct Created {
  #[serde(default)]
  virtual_key: KeyInfo,
}

#[derive(serde::Deserialize)]
struct ProviderList {
  #[serde(default)]
  providers: Vec<Provider>,
}

#[derive(serde::Deserialize)]
struct Provider {
  name: String,
}

impl VirtualKeys {
  /// `base_url` without a trailing `/`; `user`/`password` are Bifrost's admin
  /// credentials (HTTP Basic).
  pub fn new(
    http: reqwest::Client,
    base_url: impl Into<String>,
    user: impl Into<String>,
    password: impl Into<String>,
    catalog: ModelCatalog,
  ) -> Self {
    Self {
      http,
      base_url: base_url.into(),
      user: user.into(),
      password: password.into(),
      catalog,
      cache: Mutex::default(),
      create: tokio::sync::Mutex::new(()),
    }
  }

  /// The user's key value, and whether it was created by this call.
  pub async fn key_for(
    &self,
    email: &str,
  ) -> Result<(String, bool), BifrostError> {
    if let Some(key) = self.cached(email)? {
      return Ok((key, false));
    }

    let _creating = self.create.lock().await;
    if let Some(key) = self.cached(email)? {
      return Ok((key, false));
    }

    let (key, created) = if let Some(key) = self.find(email).await? {
      (key, false)
    } else {
      let key = self.create_key(email).await?;
      println!("created virtual key {} for {}", key.id, email);
      (key, true)
    };
    if !key.is_active {
      return Err(BifrostError::Disabled(email.to_owned()));
    }
    if key.value.is_empty() {
      return Err(BifrostError::NoValue(key.id));
    }

    if let Some(expires) = Instant::now().checked_add(KEY_TTL) {
      self
        .cache
        .lock()
        .map_err(|_| BifrostError::Poisoned)?
        .insert(email.to_owned(), (key.value.clone(), expires));
    }
    Ok((key.value, created))
  }

  /// The models the user's team may use, in menu order.
  pub async fn models_for(
    &self,
    email: &str,
  ) -> Result<Vec<Model>, BifrostError> {
    let team = self.find(email).await?.and_then(|key| key.team);
    let level = team.as_ref().map_or(DEFAULT_TEAM, |team| &team.name);
    Ok(self.catalog.models_for_level(level))
  }

  /// Whether the config lists `capability` for `model`; `false` for a model it doesn't have.
  pub fn has_capability(
    &self,
    model: &str,
    capability: Capability,
  ) -> bool {
    self.catalog.has_capability(model, capability)
  }

  /// The configured models that have `capability`, in menu order.
  pub fn models_with(
    &self,
    capability: Capability,
  ) -> Vec<&str> {
    self.catalog.models_with(capability)
  }

  fn cached(
    &self,
    email: &str,
  ) -> Result<Option<String>, BifrostError> {
    let cache = self.cache.lock().map_err(|_| BifrostError::Poisoned)?;
    Ok(
      cache
        .get(email)
        .filter(|(_, expires)| Instant::now() < *expires)
        .map(|(key, _)| key.clone()),
    )
  }

  async fn find(
    &self,
    email: &str,
  ) -> Result<Option<KeyInfo>, BifrostError> {
    let list: KeyList = self
      .call(
        reqwest::Method::GET,
        "/api/governance/virtual-keys",
        &[("search", email), ("limit", "100")],
        None,
      )
      .await?;
    let mut matches = list
      .virtual_keys
      .unwrap_or_default()
      .into_iter()
      .filter(|k| k.name.trim().eq_ignore_ascii_case(email));
    let first = matches.next();
    let extra = matches.count();
    if extra > 0 {
      return Err(BifrostError::Duplicate {
        count: extra.saturating_add(1),
        email: email.to_owned(),
      });
    }
    Ok(first)
  }

  async fn create_key(
    &self,
    email: &str,
  ) -> Result<KeyInfo, BifrostError> {
    let providers: ProviderList = self
      .call(reqwest::Method::GET, "/api/providers", &[], None)
      .await?;
    if providers.providers.is_empty() {
      return Err(BifrostError::NoProviders);
    }
    let configs: Vec<serde_json::Value> = providers
      .providers
      .iter()
      .map(|p| serde_json::json!({ "provider": p.name, "allowed_models": ["*"], "key_ids": ["*"] }))
      .collect();
    let body = serde_json::json!({
      "name": email,
      "description": "Created by spark on first use",
      "provider_configs": configs,
      "is_active": true,
    });
    let created: Created = self
      .call(
        reqwest::Method::POST,
        "/api/governance/virtual-keys",
        &[],
        Some(&body),
      )
      .await?;
    if !created.virtual_key.value.is_empty() {
      return Ok(created.virtual_key);
    }
    self
      .find(email)
      .await?
      .ok_or_else(|| BifrostError::MissingAfterCreate(email.to_owned()))
  }

  pub(super) async fn call<T: DeserializeOwned>(
    &self,
    method: reqwest::Method,
    path: &str,
    query: &[(&str, &str)],
    body: Option<&serde_json::Value>,
  ) -> Result<T, BifrostError> {
    let mut req = self
      .http
      .request(method.clone(), format!("{}{}", self.base_url, path))
      .basic_auth(&self.user, Some(&self.password))
      .query(query);
    if let Some(body) = body {
      req = req.json(body);
    }
    let resp = req.send().await.map_err(BifrostError::Request)?;
    let status = resp.status();
    let raw = read_limited(resp, MAX_BODY)
      .await
      .map_err(BifrostError::Request)?;
    if !status.is_success() {
      let shown = raw.get(..MAX_ERROR_BODY.min(raw.len())).unwrap_or_default();
      return Err(BifrostError::Status {
        method,
        path: path.to_owned(),
        status: status.as_u16(),
        body: String::from_utf8_lossy(shown).into_owned(),
      });
    }
    serde_json::from_slice(&raw).map_err(|source| BifrostError::Decode {
      method,
      path: path.to_owned(),
      source,
    })
  }
}

async fn read_limited(
  mut resp: reqwest::Response,
  limit: usize,
) -> Result<Vec<u8>, reqwest::Error> {
  let mut buf = Vec::new();
  while let Some(chunk) = resp.chunk().await? {
    let room = limit.saturating_sub(buf.len());
    if let Some(part) = chunk.get(..room.min(chunk.len())) {
      buf.extend_from_slice(part);
    }
    if buf.len() >= limit {
      break;
    }
  }
  Ok(buf)
}
