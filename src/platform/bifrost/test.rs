use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::SystemTime;

use super::BifrostError;
use super::BucketUnit;
use super::Capability;
use super::ModelCatalog;
use super::ModelCatalogError;
use super::VirtualKeys;

#[derive(Default)]
struct Fake {
  keys: Vec<serde_json::Value>,
  created: Vec<serde_json::Value>,
  /// IDs and names of the keys with usage.
  used_keys: Vec<(&'static str, &'static str)>,
  /// Tokens by provider and model.
  usage: Vec<(&'static str, &'static str, u64)>,
  /// The provider whose cost can't be read.
  broken_provider: &'static str,
  /// Of the histograms.
  queries: Vec<HashMap<String, String>>,
}

/// Tokens and cost of what passes the filters in `query`.
fn histogram(
  usage: &[(&str, &str, u64)],
  query: &HashMap<String, String>,
) -> serde_json::Value {
  let passes = |filter: &str, value: &str| {
    query
      .get(filter)
      .is_none_or(|allowed| allowed.split(',').any(|v| v == value))
  };
  let tokens: u64 = usage
    .iter()
    .filter(|(provider, model, _)| passes("providers", provider) && passes("models", model))
    .map(|(_, _, tokens)| tokens)
    .sum();
  let bucket = |timestamp: &str, tokens: u64| {
    serde_json::json!({
      "timestamp": timestamp,
      "prompt_tokens": tokens / 2,
      "total_tokens": tokens,
      "cached_read_tokens": tokens / 4,
      "total_cost": f64::from(u32::try_from(tokens).unwrap()) * 0.1,
    })
  };
  serde_json::json!({ "buckets": [
    bucket("2026-01-01T00:00:00Z", 5000),
    bucket("9998-01-01T00:00:00Z", tokens),
    bucket("9999-01-01T00:00:00Z", tokens * 2),
  ] })
}

async fn fake_bifrost(fake: Arc<Mutex<Fake>>) -> String {
  let server = uhttp::Server::builder()
    .handler(move |mut req: uhttp::Request, res: uhttp::Response| {
      let fake = Arc::clone(&fake);
      async move {
        // admin:pw
        if req
          .headers
          .get("authorization")
          .and_then(|v| v.to_str().ok())
          != Some("Basic YWRtaW46cHc=")
        {
          return res.status(401).body("unauthorized");
        }
        let body = uhttp::body::bytes(&mut req.body).await?;
        let path = req.uri.path().to_owned();
        let mut fake = fake.lock().unwrap();
        match (req.method.as_str(), path.as_str()) {
          ("GET", "/api/governance/virtual-keys") => {
            let query: HashMap<String, String> = req.query()?;
            let search = query
              .get("search")
              .cloned()
              .unwrap_or_default()
              .to_lowercase();
            let keys: Vec<_> = fake
              .keys
              .iter()
              .filter(|k| k["name"].as_str().unwrap().to_lowercase().contains(&search))
              .cloned()
              .collect();
            // Like Bifrost, which sends null instead of an empty list.
            let keys = (!keys.is_empty()).then_some(keys);
            res.json(serde_json::json!({ "virtual_keys": keys }))
          }
          ("GET", "/api/logs/rankings") => {
            let rankings: Vec<_> = fake
              .usage
              .iter()
              .map(|(provider, model, tokens)| {
                serde_json::json!({ "provider": provider, "model": model, "total_tokens": tokens })
              })
              .collect();
            res.json(serde_json::json!({ "rankings": rankings }))
          }
          ("GET", "/api/logs/rankings/by-dimension") => {
            let rankings: Vec<_> = fake
              .used_keys
              .iter()
              .map(|(id, name)| serde_json::json!({ "id": id, "name": name }))
              .collect();
            res.json(serde_json::json!({ "rankings": rankings }))
          }
          ("GET", "/api/logs/histogram/tokens" | "/api/logs/histogram/cost") => {
            let query: HashMap<String, String> = req.query()?;
            fake.queries.push(query.clone());
            if query["timezone"] == "Mars/Base" {
              return res.status(400).body("invalid timezone: Mars/Base");
            }
            if path.ends_with("cost")
              && query
                .get("providers")
                .is_some_and(|provider| provider == fake.broken_provider)
            {
              return res.status(500).body("broken");
            }
            res.json(histogram(&fake.usage, &query))
          }
          ("GET", "/api/providers") => {
            res.json(serde_json::json!({ "providers": [{ "name": "azure" }, { "name": "sail" }] }))
          }
          ("POST", "/api/governance/virtual-keys") => {
            let body: serde_json::Value = serde_json::from_slice(&body)?;
            let key = serde_json::json!({
              "id": "new", "name": body["name"], "value": "sk-bf-new", "is_active": true,
            });
            fake.created.push(body);
            fake.keys.push(key.clone());
            res.json(serde_json::json!({ "virtual_key": key }))
          }
          _ => res.status(404).empty(),
        }
      }
    })
    .bind(("127.0.0.1", 0))
    .await
    .unwrap();
  let url = format!("http://{}", server.local_addr());
  server.spawn();
  url
}

fn key(
  id: &str,
  name: &str,
  value: &str,
  active: bool,
) -> serde_json::Value {
  serde_json::json!({ "id": id, "name": name, "value": value, "is_active": active })
}

fn catalog(
  models: serde_json::Value,
  mappings: serde_json::Value,
) -> Result<ModelCatalog, ModelCatalogError> {
  ModelCatalog::new(
    serde_json::from_value(models).unwrap(),
    serde_json::from_value(mappings).unwrap(),
  )
}

async fn keys_with(existing: Vec<serde_json::Value>) -> (VirtualKeys, Arc<Mutex<Fake>>) {
  let models = serde_json::json!([
    { "alias": "Flash", "model_id": "flash", "access": ["level-1", "level-3"] },
    { "alias": "Covert", "model_id": "secret", "access": ["level-3"] },
    { "alias": "Second", "model_id": "second", "access": ["level-3"], "sort": 1 },
    { "alias": "Top", "model_id": "top", "access": ["level-3"], "sort": 0,
      "reasoning_levels": ["low", "high"], "capabilities": ["image"], "settings": { "temperature": 0.5 } },
  ]);
  let fake = Fake {
    keys: existing,
    ..Fake::default()
  };
  start(fake, catalog(models, serde_json::json!([])).unwrap()).await
}

async fn start(
  fake: Fake,
  catalog: ModelCatalog,
) -> (VirtualKeys, Arc<Mutex<Fake>>) {
  let fake = Arc::new(Mutex::new(fake));
  let url = fake_bifrost(Arc::clone(&fake)).await;
  (
    VirtualKeys::new(reqwest::Client::new(), url, "admin", "pw", catalog),
    fake,
  )
}

#[tokio::test]
async fn key_existing() {
  let (keys, fake) = keys_with(vec![
    key("1", "Jane.Doe@example.com", "sk-bf-jane", true),
    key("2", "jane.doe@example.com.old", "sk-bf-other", true),
  ])
  .await;
  let (value, created) = keys.key_for("jane.doe@example.com").await.unwrap();
  assert_eq!(value, "sk-bf-jane");
  assert!(!created);
  assert_eq!(fake.lock().unwrap().created.len(), 0);
}

#[tokio::test]
async fn key_created_once() {
  let (keys, fake) = keys_with(Vec::new()).await;
  let keys = Arc::new(keys);
  let mut tasks = Vec::new();
  for _ in 0..5 {
    let keys = Arc::clone(&keys);
    tasks.push(tokio::spawn(async move {
      keys.key_for("new.user@example.com").await.unwrap()
    }));
  }
  let mut created_count = 0;
  for task in tasks {
    let (value, created) = task.await.unwrap();
    assert_eq!(value, "sk-bf-new");
    created_count += usize::from(created);
  }
  assert_eq!(created_count, 1);

  let fake = fake.lock().unwrap();
  assert_eq!(fake.created.len(), 1);
  let body = &fake.created[0];
  assert_eq!(body["name"], "new.user@example.com");
  assert_eq!(body["provider_configs"].as_array().unwrap().len(), 2);
  assert_eq!(body["provider_configs"][0]["key_ids"][0], "*");
  assert_eq!(body["provider_configs"][0]["allowed_models"][0], "*");
}

#[tokio::test]
async fn key_disabled() {
  let (keys, _) = keys_with(vec![key("1", "off@example.com", "x", false)]).await;
  let err = keys.key_for("off@example.com").await.unwrap_err();
  assert!(err.to_string().contains("disabled"), "{err}");
}

#[tokio::test]
async fn key_duplicate() {
  let (keys, fake) = keys_with(vec![
    key("1", "dup@example.com", "a", true),
    key("2", "DUP@example.com", "b", true),
  ])
  .await;
  let err = keys.key_for("dup@example.com").await.unwrap_err();
  assert!(err.to_string().starts_with("2 Bifrost keys"), "{err}");
  assert_eq!(fake.lock().unwrap().created.len(), 0);
}

#[tokio::test]
async fn models_by_team() {
  let mut level_3 = key("1", "three@example.com", "a", true);
  level_3["team"] = serde_json::json!({ "id": "t3", "name": "level-3" });
  let mut no_team = key("2", "none@example.com", "b", true);
  no_team["team"] = serde_json::Value::Null;
  let (keys, fake) = keys_with(vec![level_3, no_team]).await;

  let models = keys.models_for("three@example.com").await.unwrap();
  let names: Vec<_> = models.iter().map(|m| m.name.as_str()).collect();
  assert_eq!(names, ["top", "second", "secret", "flash"]);
  assert_eq!(models[2].label, "Covert");
  assert_eq!(models[3].label, "Flash");
  assert_eq!(models[0].reasoning_levels, ["low", "high"]);
  assert_eq!(models[1].reasoning_levels, [""; 0]);
  assert_eq!(models[0].capabilities, [Capability::Image]);
  assert_eq!(models[1].capabilities, []);
  for (model, expected) in [("top", true), ("second", false), ("unknown", false)] {
    assert_eq!(
      keys.has_capability(model, Capability::Image),
      expected,
      "{model}"
    );
  }
  assert_eq!(keys.models_with(Capability::Image), ["top"]);
  assert_eq!(models[0].settings.temperature, Some(0.5));
  assert_eq!(models[0].settings.top_p, None);
  assert_eq!(models[1].settings.temperature, None);
  for email in ["none@example.com", "no.key@example.com"] {
    let models = keys.models_for(email).await.unwrap();
    assert_eq!(models.len(), 1, "{email}");
    assert_eq!(models[0].name, "flash", "{email}");
  }
  assert_eq!(fake.lock().unwrap().created.len(), 0);
}

#[test]
fn invalid_catalog() {
  let model = serde_json::json!({ "alias": "A", "model_id": "a", "access": [] });
  let err = catalog(serde_json::json!([model, model]), serde_json::json!([])).unwrap_err();
  assert!(matches!(err, ModelCatalogError::DuplicateModel(_)), "{err}");

  let mappings_error = |mappings| catalog(serde_json::json!([]), mappings).unwrap_err();
  let err = mappings_error(serde_json::json!([
    { "alias": "A", "models": ["x/a"] },
    { "alias": "B", "models": ["x/a"] },
  ]));
  assert!(
    matches!(err, ModelCatalogError::DuplicateMapping(_)),
    "{err}"
  );
  let err = mappings_error(serde_json::json!([
    { "alias": "A", "models": [] },
    { "alias": "A", "models": [] },
  ]));
  assert!(matches!(err, ModelCatalogError::DuplicateAlias(_)), "{err}");
  let err = mappings_error(serde_json::json!([{ "alias": "A", "models": ["a"] }]));
  assert!(matches!(err, ModelCatalogError::NoProvider(_)), "{err}");
}

const JANE: &str = "jane@example.com";

fn days_ago(days: u32) -> Duration {
  let now = SystemTime::now()
    .duration_since(SystemTime::UNIX_EPOCH)
    .unwrap();
  now.checked_sub(Duration::from_hours(24) * days).unwrap()
}

async fn usage_with(
  mappings: serde_json::Value,
  fake: Fake,
) -> (VirtualKeys, Arc<Mutex<Fake>>) {
  start(fake, catalog(serde_json::json!([]), mappings).unwrap()).await
}

#[tokio::test]
async fn usage_without_key() {
  let (keys, fake) = usage_with(
    serde_json::json!([{ "alias": "A", "models": ["x/a"] }]),
    Fake {
      used_keys: vec![("1", "not.jane@example.com"), ("", JANE)],
      usage: vec![("x", "a", 10)],
      ..Fake::default()
    },
  )
  .await;
  let usage = keys
    .usage_for(JANE, days_ago(1), BucketUnit::Day, "UTC")
    .await
    .unwrap();
  assert_eq!(usage.buckets.len(), 0);
  assert_eq!(usage.models.len(), 0);
  assert_eq!(fake.lock().unwrap().queries.len(), 0);
}

#[tokio::test]
async fn usage_by_key_name() {
  let (keys, fake) = usage_with(
    serde_json::json!([{ "alias": "A", "models": ["x/a"] }]),
    Fake {
      used_keys: vec![
        ("1", "Jane@example.com"),
        ("2", "not.jane@example.com"),
        ("3", JANE),
      ],
      usage: vec![("x", "a", 8)],
      ..Fake::default()
    },
  )
  .await;
  let usage = keys
    .usage_for(JANE, days_ago(1), BucketUnit::Week, "Australia/Sydney")
    .await
    .unwrap();
  assert_eq!(
    usage.buckets,
    ["9998-01-01T00:00:00Z", "9999-01-01T00:00:00Z"]
  );
  assert_eq!(usage.models.len(), 1);
  assert_eq!(usage.models[0].tokens, [8, 16]);
  assert_eq!(usage.models[0].input_tokens, 12);
  assert_eq!(usage.models[0].cached_tokens, 6);
  let fake = fake.lock().unwrap();
  assert_eq!(fake.queries.len(), 4);
  for query in &fake.queries {
    assert_eq!(query["virtual_key_ids"], "1,3");
    assert_eq!(query["timezone"], "Australia/Sydney");
  }
}

fn first_tokens(usage: &super::usage::Usage) -> Vec<(&str, u64)> {
  usage
    .models
    .iter()
    .map(|model| (model.name.as_str(), model.tokens[0]))
    .collect()
}

#[tokio::test]
async fn usage_top_models_and_other() {
  let mappings: Vec<_> = ["g", "a", "b", "c", "d", "e", "f"]
    .iter()
    .map(|model| serde_json::json!({ "alias": model, "models": [format!("x/{model}")] }))
    .collect();
  let (keys, _) = usage_with(
    mappings.into(),
    Fake {
      used_keys: vec![("1", JANE)],
      usage: vec![
        ("x", "a", 10),
        ("x", "b", 1),
        ("x", "c", 20),
        ("x", "d", 30),
        ("x", "e", 40),
        ("x", "f", 50),
        ("x", "g", 60),
        ("x", "unmapped", 7),
      ],
      ..Fake::default()
    },
  )
  .await;
  let usage = keys
    .usage_for(JANE, days_ago(1), BucketUnit::Day, "UTC")
    .await
    .unwrap();
  assert_eq!(
    first_tokens(&usage),
    [
      ("g", 60),
      ("a", 10),
      ("c", 20),
      ("d", 30),
      ("e", 40),
      ("f", 50),
      ("Other", 8),
    ]
  );
  let cost: f64 = usage.models.iter().map(|model| model.cost[0]).sum();
  assert!((cost - 21.8).abs() < 1e-6, "{cost}");
}

#[tokio::test]
async fn usage_across_providers() {
  let (keys, _) = usage_with(
    serde_json::json!([
      { "alias": "Turbo", "models": ["x/a", "x/org/b", "y/c"] },
      { "alias": "Saver", "models": ["y/a"] },
      { "alias": "Unused", "models": ["z/a"] },
    ]),
    Fake {
      used_keys: vec![("1", JANE)],
      usage: vec![
        ("x", "a", 1),
        ("x", "org/b", 2),
        ("y", "c", 4),
        ("y", "a", 8),
      ],
      ..Fake::default()
    },
  )
  .await;
  let usage = keys
    .usage_for(JANE, days_ago(1), BucketUnit::Day, "UTC")
    .await
    .unwrap();
  assert_eq!(
    first_tokens(&usage),
    [("Turbo", 7), ("Saver", 8), ("Unused", 0)]
  );
  assert_eq!(usage.models[0].tokens, [7, 14]);
}

#[tokio::test]
async fn usage_failures() {
  let (keys, _) = usage_with(
    serde_json::json!([{ "alias": "A", "models": ["x/a", "y/a"] }]),
    Fake {
      used_keys: vec![("1", JANE)],
      usage: vec![("x", "a", 1), ("y", "a", 1)],
      broken_provider: "y",
      ..Fake::default()
    },
  )
  .await;
  let err = keys
    .usage_for(JANE, days_ago(1), BucketUnit::Day, "UTC")
    .await
    .unwrap_err();
  assert!(
    matches!(err, BifrostError::Status { status: 500, .. }),
    "{err}"
  );
  let err = keys
    .usage_for(JANE, days_ago(1), BucketUnit::Day, "Mars/Base")
    .await
    .unwrap_err();
  assert!(matches!(err, BifrostError::InvalidTimeZone(_)), "{err}");
}

#[tokio::test]
async fn usage_range() {
  let (keys, fake) = usage_with(
    serde_json::json!([]),
    Fake {
      used_keys: vec![("1", JANE)],
      ..Fake::default()
    },
  )
  .await;
  // Bifrost picks the bucket size by the length of the range.
  for (since, unit, expected_days) in [
    (days_ago(0), BucketUnit::Hour, 1),
    (days_ago(5), BucketUnit::Hour, 2),
    (days_ago(1), BucketUnit::Day, 7),
    (days_ago(20), BucketUnit::Day, 20),
    (days_ago(40), BucketUnit::Day, 31),
    (days_ago(84), BucketUnit::Week, 90),
    (days_ago(100), BucketUnit::Week, 91),
    (Duration::MAX, BucketUnit::Hour, 1),
  ] {
    let usage = keys.usage_for(JANE, since, unit, "UTC").await.unwrap();
    assert_eq!(usage.buckets.len(), 2);
    let query = fake.lock().unwrap().queries.pop().unwrap();
    let [start, end] = ["start_time", "end_time"].map(|name| day_number(&query[name]));
    assert_eq!(end - start, expected_days, "{unit:?}");
  }
}

/// Days since some fixed day (Howard Hinnant's `days_from_civil`).
fn day_number(rfc3339: &str) -> i64 {
  let part = |range: std::ops::Range<usize>| rfc3339[range].parse::<i64>().unwrap();
  let (year, month, day) = (part(0..4), part(5..7), part(8..10));
  let year = if month <= 2 { year - 1 } else { year };
  let month = (month + 9) % 12;
  year * 365 + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day
}
