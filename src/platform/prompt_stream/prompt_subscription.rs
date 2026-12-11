use tokio::sync::mpsc::UnboundedReceiver;

use crate::platform::harness_event::RecordedEvent;

/// A reader of one prompt, from [`PromptStream::subscribe`](super::PromptStream::subscribe): its
/// history, then its live events.
pub struct PromptSubscription {
  history: Vec<RecordedEvent>,
  live: UnboundedReceiver<RecordedEvent>,
  finished: bool,
}

impl PromptSubscription {
  pub(super) fn new(
    history: Vec<RecordedEvent>,
    live: UnboundedReceiver<RecordedEvent>,
    finished: bool,
  ) -> Self {
    Self {
      history,
      live,
      finished,
    }
  }

  /// The events recorded before subscribing, in order.
  pub fn history(&self) -> &[RecordedEvent] {
    &self.history
  }

  /// Whether the prompt is complete, so no live events will follow.
  pub fn is_finished(&self) -> bool {
    self.finished
  }

  /// The next event after the history. `None` once the prompt is complete.
  pub async fn next_live(&mut self) -> Option<RecordedEvent> {
    if self.finished {
      return None;
    }
    let event = self.live.recv().await;
    if event.is_none() {
      self.finished = true;
    }
    event
  }
}
