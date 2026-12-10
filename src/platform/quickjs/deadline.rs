use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use tokio::sync::Notify;

/// When a script's timeout elapses. Its clock stops while any [`Pause`] is held.
pub(crate) struct Deadline {
  state: Mutex<State>,
  resumed: Notify,
}

struct State {
  at: Instant,
  pauses: usize,
  paused_at: Instant,
}

impl Deadline {
  pub(crate) fn new(at: Instant) -> Self {
    Self {
      state: Mutex::new(State {
        at,
        pauses: 0,
        paused_at: at,
      }),
      resumed: Notify::new(),
    }
  }

  /// Whether the timeout has elapsed. Never while paused.
  pub(crate) fn expired(&self) -> bool {
    let state = self.state.lock();
    state.pauses == 0 && Instant::now() >= state.at
  }

  /// Waits until the timeout elapses, returning early when the clock resumes so the caller can
  /// wait again for the later deadline.
  pub(crate) async fn elapsed(&self) {
    let at = {
      let state = self.state.lock();
      (state.pauses == 0).then_some(state.at)
    };
    match at {
      Some(at) => tokio::select! {
        () = tokio::time::sleep_until(at.into()) => {}
        () = self.resumed.notified() => {}
      },
      None => self.resumed.notified().await,
    }
  }

  /// Stops the clock until the returned guard is dropped.
  pub(crate) fn pause(self: &Arc<Self>) -> Pause {
    let mut state = self.state.lock();
    if state.pauses == 0 {
      state.paused_at = Instant::now();
    }
    state.pauses = state.pauses.saturating_add(1);
    Pause {
      deadline: Arc::clone(self),
    }
  }
}

pub(crate) struct Pause {
  deadline: Arc<Deadline>,
}

impl Drop for Pause {
  fn drop(&mut self) {
    let mut state = self.deadline.state.lock();
    state.pauses = state.pauses.saturating_sub(1);
    if state.pauses == 0 {
      let paused = Instant::now().saturating_duration_since(state.paused_at);
      // Only a pause of centuries overflows; keeping the old deadline then is harmless.
      if let Some(at) = state.at.checked_add(paused) {
        state.at = at;
      }
      drop(state);
      self.deadline.resumed.notify_one();
    }
  }
}
