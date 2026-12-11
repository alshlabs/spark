use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::unbounded_channel;
use tokio_util::sync::CancellationToken;

use super::PromptCancellation;
use super::PromptSubscription;
use super::RunningPrompt;
use crate::platform::harness_event::RecordedEvent;

/// What [`PromptStream::cancel`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
  /// The prompt's [`PromptCancellation`] was signalled.
  Requested,
  NotFound,
  /// The prompt had already finished, so there was nothing to cancel.
  Finished,
}

/// What [`PromptStream::remove`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveOutcome {
  Removed,
  NotFound,
  /// The prompt is still running, so it was kept.
  Running,
}

struct Prompt {
  info: RunningPrompt,
  events: Vec<RecordedEvent>,
  /// Set once no more events will be added.
  done: bool,
  listeners: Vec<UnboundedSender<RecordedEvent>>,
  cancel: CancellationToken,
}

/// The events of prompt runs by prompt id, kept so any number of readers can replay a run and then
/// follow it live. Clones share the same prompts.
#[derive(Clone, Default)]
pub struct PromptStream {
  prompts: Arc<Mutex<BTreeMap<String, Prompt>>>,
}

impl PromptStream {
  /// Starts `prompt` with no events, replacing any prompt with its id. It is listed by
  /// [`running`](Self::running) until [`finish`](Self::finish).
  ///
  /// Returns the ids of the other running prompts with its concurrency key, for the caller to
  /// cancel, and the cancellation of the new prompt. Claiming the key happens under one lock, so of
  /// two prompts created with the same key, the later one always sees the earlier.
  pub fn create(
    &self,
    prompt: &RunningPrompt,
  ) -> (Vec<String>, PromptCancellation) {
    let cancel = CancellationToken::new();
    let mut replaced = Vec::new();
    let mut prompts = self.prompts.lock();
    if let Some(key) = &prompt.concurrency_key {
      for (id, other) in prompts.iter() {
        if !other.done && *id != prompt.id && other.info.concurrency_key.as_ref() == Some(key) {
          replaced.push(id.clone());
        }
      }
    }
    prompts.insert(
      prompt.id.clone(),
      Prompt {
        info: prompt.clone(),
        events: Vec::new(),
        done: false,
        listeners: Vec::new(),
        cancel: cancel.clone(),
      },
    );
    (replaced, PromptCancellation::new(cancel))
  }

  /// The prompts created and not yet finished, most recently started first.
  pub fn running(&self) -> Vec<RunningPrompt> {
    let mut running: Vec<RunningPrompt> = self
      .prompts
      .lock()
      .values()
      .filter(|prompt| !prompt.done)
      .map(|prompt| prompt.info.clone())
      .collect();
    running.sort_by_key(|prompt| std::cmp::Reverse(prompt.started_at));
    running
  }

  /// Adds `event` to prompt `id` and sends it to its live subscribers. Does nothing if there is no
  /// such prompt.
  pub fn append(
    &self,
    id: &str,
    event: RecordedEvent,
  ) {
    let mut prompts = self.prompts.lock();
    let Some(prompt) = prompts.get_mut(id) else {
      return;
    };
    // A failed send means that subscriber has gone, so it is dropped rather than reported.
    prompt
      .listeners
      .retain(|listener| listener.send(event.clone()).is_ok());
    prompt.events.push(event);
  }

  /// Marks prompt `id` as complete, ending its subscriptions once they have caught up.
  pub fn finish(
    &self,
    id: &str,
  ) {
    if let Some(prompt) = self.prompts.lock().get_mut(id) {
      prompt.done = true;
      prompt.listeners.clear();
    }
  }

  /// Asks whoever is running prompt `id` to stop it, through its [`PromptCancellation`].
  pub fn cancel(
    &self,
    id: &str,
  ) -> CancelOutcome {
    match self.prompts.lock().get(id) {
      None => CancelOutcome::NotFound,
      Some(prompt) if prompt.done => CancelOutcome::Finished,
      Some(prompt) => {
        prompt.cancel.cancel();
        CancelOutcome::Requested
      }
    }
  }

  /// Forgets finished prompt `id`. A running prompt is left alone.
  pub fn remove(
    &self,
    id: &str,
  ) -> RemoveOutcome {
    let mut prompts = self.prompts.lock();
    match prompts.get(id) {
      None => RemoveOutcome::NotFound,
      Some(prompt) if !prompt.done => RemoveOutcome::Running,
      Some(_) => {
        prompts.remove(id);
        RemoveOutcome::Removed
      }
    }
  }

  /// Every event of prompt `id` so far, followed by its live events. `None` if there is no such
  /// prompt.
  pub fn subscribe(
    &self,
    id: &str,
  ) -> Option<PromptSubscription> {
    let mut prompts = self.prompts.lock();
    let prompt = prompts.get_mut(id)?;
    // A finished prompt keeps no sender, so the subscription's live feed is already closed.
    let (sender, live) = unbounded_channel();
    if !prompt.done {
      prompt.listeners.push(sender);
    }
    Some(PromptSubscription::new(
      prompt.events.clone(),
      live,
      prompt.done,
    ))
  }
}
