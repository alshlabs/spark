use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

/// The run holding each concurrency key, server-wide. Clones share the claims.
#[derive(Clone, Default)]
pub struct ConcurrencyKeys {
  claims: Arc<Mutex<HashMap<String, Entry>>>,
}

struct Entry {
  run_id: String,
  cancel: CancellationToken,
  stopped: CancellationToken,
}

impl ConcurrencyKeys {
  /// Gives `key` to run `run_id`, and cancels the run that held it through its `cancel`. A later
  /// claim on `key` cancels `cancel`. `None` when `run_id` already holds `key`.
  pub fn claim(
    &self,
    key: &str,
    run_id: &str,
    cancel: CancellationToken,
  ) -> Option<Claim> {
    let stopped = CancellationToken::new();
    let mut claims = self.claims.lock();
    if matches!(claims.get(key), Some(entry) if entry.run_id == run_id) {
      return None;
    }
    let previous = claims
      .insert(
        key.to_owned(),
        Entry {
          run_id: run_id.to_owned(),
          cancel,
          stopped: stopped.clone(),
        },
      )
      .map(|old| {
        old.cancel.cancel();
        (old.run_id, old.stopped)
      });
    drop(claims);
    Some(Claim {
      keys: self.clone(),
      key: key.to_owned(),
      run_id: run_id.to_owned(),
      stopped,
      previous,
    })
  }
}

/// A run's hold on a concurrency key. Dropping it releases the key, unless a later run has taken
/// it, and lets the run that replaced this one start.
pub struct Claim {
  keys: ConcurrencyKeys,
  key: String,
  run_id: String,
  stopped: CancellationToken,
  previous: Option<(String, CancellationToken)>,
}

impl Claim {
  /// The id of the run this claim replaced, if any.
  pub fn previous(&self) -> Option<&str> {
    self.previous.as_ref().map(|(run_id, _)| run_id.as_str())
  }

  /// Waits until the run this claim replaced has dropped its claim. Returns at once when there
  /// was none.
  pub async fn previous_stopped(&self) {
    if let Some((_, stopped)) = &self.previous {
      stopped.cancelled().await;
    }
  }
}

impl Drop for Claim {
  fn drop(&mut self) {
    let mut claims = self.keys.claims.lock();
    if matches!(claims.get(&self.key), Some(entry) if entry.run_id == self.run_id) {
      claims.remove(&self.key);
    }
    drop(claims);
    self.stopped.cancel();
  }
}
