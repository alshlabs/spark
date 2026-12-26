use std::collections::HashMap;
use std::sync::Mutex;

use tokio::sync::oneshot;

use super::ChatError;

/// Client tool calls waiting for the browser's result, by user, conversation
/// and call id, so only the user whose turn waits can deliver.
#[derive(Default)]
pub struct PendingToolCalls {
  calls: Mutex<HashMap<String, oneshot::Sender<String>>>,
}

/// Removes its entry when the waiting turn ends, however it ends.
pub(super) struct Waiting<'a> {
  calls: &'a PendingToolCalls,
  key: String,
  pub(super) result: oneshot::Receiver<String>,
}

impl Drop for Waiting<'_> {
  fn drop(&mut self) {
    match self.calls.calls.lock() {
      Ok(mut calls) => {
        calls.remove(&self.key);
      }
      Err(_) => eprintln!(
        "pending tool calls lock poisoned; entry {} left behind",
        self.key
      ),
    }
  }
}

fn key(
  email: &str,
  conversation: &str,
  id: &str,
) -> String {
  format!("{email}/{conversation}/{id}")
}

impl PendingToolCalls {
  pub(super) fn wait(
    &self,
    email: &str,
    conversation: &str,
    id: &str,
  ) -> Result<Waiting<'_>, ChatError> {
    let (tx, rx) = oneshot::channel();
    let key = key(email, conversation, id);
    self
      .calls
      .lock()
      .map_err(|_| ChatError::Poisoned("pending tool calls"))?
      .insert(key.clone(), tx);
    Ok(Waiting {
      calls: self,
      key,
      result: rx,
    })
  }

  /// Hands `content` to the turn waiting for this call; `false` if none is.
  pub fn deliver(
    &self,
    email: &str,
    conversation: &str,
    id: &str,
    content: String,
  ) -> Result<bool, ChatError> {
    let sender = self
      .calls
      .lock()
      .map_err(|_| ChatError::Poisoned("pending tool calls"))?
      .remove(&key(email, conversation, id));
    Ok(sender.is_some_and(|tx| tx.send(content).is_ok()))
  }
}
