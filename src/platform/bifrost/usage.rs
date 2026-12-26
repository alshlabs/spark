use std::collections::BTreeMap;
use std::collections::HashMap;
use std::time::Duration;
use std::time::SystemTime;

use futures::StreamExt;
use futures::TryStreamExt;

use super::BifrostError;
use super::VirtualKeys;

const MAX_MODELS: usize = 6;
/// Each one queries tokens and cost, so twice as many requests.
const PARALLEL_QUERIES: usize = 3;
const DAY: Duration = Duration::from_hours(24);
/// How long Bifrost keeps logs.
const RETENTION: Duration = DAY.saturating_mul(90);
/// Differences in cost below this are floating-point noise.
const MIN_COST: f64 = 1e-9;

/// The length of a usage bucket.
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BucketUnit {
  Hour,
  Day,
  Week,
}

impl BucketUnit {
  /// The shortest and longest time range Bifrost splits into this unit: it has
  /// no parameter for it.
  const fn range(self) -> (Duration, Duration) {
    match self {
      Self::Hour => (DAY, DAY.saturating_mul(2)),
      Self::Day => (DAY.saturating_mul(7), DAY.saturating_mul(31)),
      Self::Week => (DAY.saturating_mul(90), DAY.saturating_mul(91)),
    }
  }
}

/// A user's usage over time.
#[derive(Debug, serde::Serialize)]
pub struct Usage {
  /// When each bucket starts (RFC 3339), oldest first.
  pub buckets: Vec<String>,
  pub unit: BucketUnit,
  /// In the order of the server config, then "Other" if it has any usage.
  pub models: Vec<ModelUsage>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
  pub name: String,
  /// One per bucket.
  pub tokens: Vec<u64>,
  /// US dollars, one per bucket.
  pub cost: Vec<f64>,
  pub input_tokens: u64,
  /// The part of `input_tokens` read from the provider's prompt cache.
  pub cached_tokens: u64,
}

#[derive(serde::Deserialize)]
struct Rankings<T> {
  rankings: Vec<T>,
}

#[derive(serde::Deserialize)]
struct RankedKey {
  #[serde(default)]
  id: String,
  #[serde(default)]
  name: String,
}

#[derive(serde::Deserialize)]
struct RankedModel {
  provider: String,
  model: String,
  total_tokens: u64,
}

#[derive(serde::Deserialize)]
struct Histogram<T> {
  buckets: Vec<T>,
}

#[derive(serde::Deserialize)]
struct TokenBucket {
  timestamp: String,
  prompt_tokens: u64,
  total_tokens: u64,
  cached_read_tokens: u64,
}

#[derive(serde::Deserialize)]
struct CostBucket {
  timestamp: String,
  total_cost: f64,
}

struct Window<'a> {
  start: &'a str,
  end: &'a str,
  time_zone: &'a str,
  key_ids: &'a str,
}

impl VirtualKeys {
  /// Everything used on keys named `email`, deleted ones included, in buckets
  /// that start at or after `since` (Unix time), on whole hours, midnights or
  /// Mondays in `time_zone` (IANA). Goes back 2 days by hour, 31 by day and 91
  /// by week at most.
  /// Models are named by the catalog's reporting mappings; unmapped ones, and
  /// usage outside the six names with most tokens, are "Other".
  pub async fn usage_for(
    &self,
    email: &str,
    since: Duration,
    unit: BucketUnit,
    time_zone: &str,
  ) -> Result<Usage, BifrostError> {
    let now = SystemTime::now()
      .duration_since(SystemTime::UNIX_EPOCH)
      .map_err(BifrostError::Clock)?;
    let first_bucket = since.min(now);
    let (shortest, longest) = unit.range();
    let end = rfc3339(now);
    let start = rfc3339(
      first_bucket
        .min(now.saturating_sub(shortest))
        .max(now.saturating_sub(longest)),
    );
    let first_bucket = rfc3339(first_bucket);
    let retained = rfc3339(now.saturating_sub(RETENTION));

    let key_ids = self.key_ids(email, &retained, &end).await?;
    // Bifrost ignores an empty filter, and would return everyone's usage.
    if key_ids.is_empty() {
      return Ok(Usage {
        buckets: Vec::new(),
        unit,
        models: Vec::new(),
      });
    }

    let window = Window {
      start: &start,
      end: &end,
      time_zone,
      key_ids: &key_ids,
    };
    let ranked: Rankings<RankedModel> = self
      .call(
        reqwest::Method::GET,
        "/api/logs/rankings",
        &[
          ("start_time", &start),
          ("end_time", &end),
          ("virtual_key_ids", &key_ids),
        ],
        None,
      )
      .await?;
    // By provider: Bifrost filters providers and models separately, so a query
    // for several providers would also count one's model under another.
    let mut used: BTreeMap<(usize, &str), Vec<&str>> = BTreeMap::new();
    for RankedModel {
      provider,
      model,
      total_tokens,
    } in &ranked.rankings
    {
      if let Some(position) = self.catalog.reported_as(provider, model) {
        used.entry((position, provider)).or_default().push(model);
      } else if *total_tokens > 0 {
        eprintln!("usage of {provider}/{model} is \"Other\": not in model_reporting_mappings");
      }
    }
    let (positions, filters): (Vec<_>, Vec<_>) = used
      .into_iter()
      .map(|((position, provider), models)| (position, (provider.to_owned(), models.join(","))))
      .unzip();
    let ((all_tokens, all_cost), parts) = tokio::try_join!(
      self.histograms(&window, None),
      futures::stream::iter(filters)
        .map(|filter| self.histograms(&window, Some(filter)))
        .buffered(PARALLEL_QUERIES)
        .try_collect::<Vec<_>>(),
    )?;

    let buckets: Vec<String> = all_tokens
      .iter()
      .filter(|bucket| bucket.timestamp >= first_bucket)
      .map(|bucket| bucket.timestamp.clone())
      .collect();
    let mut other = ModelUsage::new("Other", buckets.len());
    other.add(&buckets, all_tokens, all_cost);
    let mut models: Vec<(usize, ModelUsage)> = self
      .catalog
      .reported_names
      .iter()
      .map(|name| ModelUsage::new(name, buckets.len()))
      .enumerate()
      .collect();
    for (position, (tokens, cost)) in positions.into_iter().zip(parts) {
      if let Some((_, model)) = models.get_mut(position) {
        model.add(&buckets, tokens, cost);
      }
    }
    models.sort_by_key(|(_, model)| std::cmp::Reverse(model.tokens.iter().sum::<u64>()));
    models.truncate(MAX_MODELS);
    models.sort_by_key(|(position, _)| *position);
    let mut models: Vec<ModelUsage> = models.into_iter().map(|(_, model)| model).collect();

    for model in &models {
      other.subtract(model);
    }
    if other.tokens.iter().any(|tokens| *tokens > 0) || other.cost.iter().any(|cost| *cost > 0.0) {
      models.push(other);
    }
    Ok(Usage {
      buckets,
      unit,
      models,
    })
  }

  /// The IDs of the keys named `email` that were used, comma-separated.
  async fn key_ids(
    &self,
    email: &str,
    start: &str,
    end: &str,
  ) -> Result<String, BifrostError> {
    let ranked: Rankings<RankedKey> = self
      .call(
        reqwest::Method::GET,
        "/api/logs/rankings/by-dimension",
        &[
          ("dimension", "virtual_key"),
          ("all", "true"),
          ("start_time", start),
          ("end_time", end),
        ],
        None,
      )
      .await?;
    let ids: Vec<String> = ranked
      .rankings
      .into_iter()
      .filter(|key| !key.id.is_empty() && key.name.trim().eq_ignore_ascii_case(email))
      .map(|key| key.id)
      .collect();
    Ok(ids.join(","))
  }

  /// `filter` is a provider and its models, comma-separated.
  async fn histograms(
    &self,
    window: &Window<'_>,
    filter: Option<(String, String)>,
  ) -> Result<(Vec<TokenBucket>, Vec<CostBucket>), BifrostError> {
    let mut query = vec![
      ("start_time", window.start),
      ("end_time", window.end),
      ("timezone", window.time_zone),
      ("virtual_key_ids", window.key_ids),
    ];
    if let Some((provider, models)) = &filter {
      query.push(("providers", provider));
      query.push(("models", models));
    }
    let (tokens, cost) = tokio::try_join!(
      self.call::<Histogram<TokenBucket>>(
        reqwest::Method::GET,
        "/api/logs/histogram/tokens",
        &query,
        None,
      ),
      self.call::<Histogram<CostBucket>>(
        reqwest::Method::GET,
        "/api/logs/histogram/cost",
        &query,
        None,
      ),
    )
    .map_err(|err| match err {
      BifrostError::Status {
        status: 400, body, ..
      } if body.contains("invalid timezone") => {
        BifrostError::InvalidTimeZone(window.time_zone.to_owned())
      }
      err => err,
    })?;
    Ok((tokens.buckets, cost.buckets))
  }
}

impl ModelUsage {
  fn new(
    name: &str,
    buckets: usize,
  ) -> Self {
    Self {
      name: name.to_owned(),
      tokens: vec![0; buckets],
      cost: vec![0.0; buckets],
      input_tokens: 0,
      cached_tokens: 0,
    }
  }

  fn add(
    &mut self,
    buckets: &[String],
    tokens: Vec<TokenBucket>,
    cost: Vec<CostBucket>,
  ) {
    let positions: HashMap<&str, usize> = buckets
      .iter()
      .enumerate()
      .map(|(position, start)| (start.as_str(), position))
      .collect();
    for bucket in tokens {
      let position = positions.get(bucket.timestamp.as_str());
      if let Some(total) = position.and_then(|p| self.tokens.get_mut(*p)) {
        *total = total.saturating_add(bucket.total_tokens);
        self.input_tokens = self.input_tokens.saturating_add(bucket.prompt_tokens);
        self.cached_tokens = self.cached_tokens.saturating_add(bucket.cached_read_tokens);
      }
    }
    for bucket in cost {
      let position = positions.get(bucket.timestamp.as_str());
      if let Some(total) = position.and_then(|p| self.cost.get_mut(*p)) {
        *total += bucket.total_cost;
      }
    }
  }

  fn subtract(
    &mut self,
    model: &ModelUsage,
  ) {
    for (tokens, part) in self.tokens.iter_mut().zip(&model.tokens) {
      *tokens = tokens.saturating_sub(*part);
    }
    for (cost, part) in self.cost.iter_mut().zip(&model.cost) {
      let rest = *cost - part;
      *cost = if rest < MIN_COST { 0.0 } else { rest };
    }
    self.input_tokens = self.input_tokens.saturating_sub(model.input_tokens);
    self.cached_tokens = self.cached_tokens.saturating_sub(model.cached_tokens);
  }
}

/// Formats the time `since_epoch` in UTC, to the second.
fn rfc3339(since_epoch: Duration) -> String {
  let seconds = since_epoch.as_secs();
  let (mut days, time) = (seconds / 86_400, seconds % 86_400);
  let mut year = 1970_u64;
  let leap =
    |year: u64| year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
  while days >= 365 + u64::from(leap(year)) {
    days -= 365 + u64::from(leap(year));
    year += 1;
  }
  let february = 28 + u64::from(leap(year));
  let mut month = 1;
  for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30] {
    if days < length {
      break;
    }
    days -= length;
    month += 1;
  }
  format!(
    "{year}-{month:02}-{:02}T{:02}:{:02}:{:02}Z",
    days + 1,
    time / 3600,
    time / 60 % 60,
    time % 60
  )
}

#[cfg(test)]
mod test {
  use super::*;

  #[test]
  fn rfc3339_dates() {
    for (seconds, expected) in [
      (0, "1970-01-01T00:00:00Z"),
      (951_782_400, "2000-02-29T00:00:00Z"),
      (1_798_675_199, "2026-12-30T23:59:59Z"),
      (1_830_297_600, "2028-01-01T00:00:00Z"),
      (1_861_919_999, "2028-12-31T23:59:59Z"),
    ] {
      assert_eq!(rfc3339(Duration::from_secs(seconds)), expected);
    }
  }
}
