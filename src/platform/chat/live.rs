use std::collections::HashMap;
use std::sync::Mutex;

use tokio::sync::broadcast;

use super::ChatError;

/// How far a tab may fall behind before it loses events.
const CAPACITY: usize = 256;

/// One event for every open tab of a user.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveEvent {
  /// The stream is live: later changes follow.
  Ready {
    email: String,
  },
  /// A saved chat is new or changed.
  Chat {
    id: String,
    title: String,
    /// Unix seconds of the last saved turn.
    #[serde(rename = "updatedAt")]
    updated_at: i64,
    pinned: bool,
  },
  Deleted {
    id: String,
  },
}

/// Tells each user's open tabs what changed.
#[derive(Default)]
pub struct LiveChats {
  users: Mutex<HashMap<String, broadcast::Sender<LiveEvent>>>,
}

impl LiveChats {
  /// The events published for `email` from now on. A receiver that falls too
  /// far behind gets `RecvError::Lagged`.
  pub fn subscribe(
    &self,
    email: &str,
  ) -> Result<broadcast::Receiver<LiveEvent>, ChatError> {
    let mut users = self
      .users
      .lock()
      .map_err(|_| ChatError::Poisoned("live chats"))?;
    users.retain(|_, sender| sender.receiver_count() > 0);
    Ok(
      users
        .entry(email.to_owned())
        .or_insert_with(|| broadcast::Sender::new(CAPACITY))
        .subscribe(),
    )
  }

  /// Sends `event` to `email`'s open tabs, if there are any.
  pub fn publish(
    &self,
    email: &str,
    event: LiveEvent,
  ) -> Result<(), ChatError> {
    let mut users = self
      .users
      .lock()
      .map_err(|_| ChatError::Poisoned("live chats"))?;
    if let Some(sender) = users.get(email)
      && sender.send(event).is_err()
    {
      users.remove(email);
    }
    Ok(())
  }
}
