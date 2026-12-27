use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use rig_core::completion::Message;

use super::ChatError;

type History = Arc<tokio::sync::Mutex<Vec<Message>>>;

/// In-memory conversation histories by key (`email history-key conversation`). Locking a
/// history serialises the turns of one conversation.
#[derive(Default)]
pub struct Conversations {
  entries: Mutex<HashMap<String, (History, Instant)>>,
}

impl Conversations {
  /// The history under `key`, created empty if missing; marks it used.
  pub fn get(
    &self,
    key: &str,
  ) -> Result<History, ChatError> {
    let mut entries = self
      .entries
      .lock()
      .map_err(|_| ChatError::Poisoned("conversations"))?;
    let entry = entries
      .entry(key.to_owned())
      .or_insert_with(|| (History::default(), Instant::now()));
    entry.1 = Instant::now();
    Ok(Arc::clone(&entry.0))
  }

  /// Drops the history under `key`, so the next turn starts from the database.
  pub fn forget(
    &self,
    key: &str,
  ) -> Result<(), ChatError> {
    self
      .entries
      .lock()
      .map_err(|_| ChatError::Poisoned("conversations"))?
      .remove(key);
    Ok(())
  }

  /// Drops conversations unused for longer than `ttl`.
  pub fn remove_idle(
    &self,
    ttl: Duration,
  ) -> Result<(), ChatError> {
    self
      .entries
      .lock()
      .map_err(|_| ChatError::Poisoned("conversations"))?
      .retain(|_, (_, used)| used.elapsed() <= ttl);
    Ok(())
  }
}
