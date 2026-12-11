use std::collections::BTreeMap;

use super::PromptCancellation;
use super::PromptSubscription;
use super::RunningPrompt;
use super::prompt_record::PromptRecord;
use super::prompt_record::PromptUpdate;
use crate::platform::harness_event::RecordedEvent;
use crate::platform::shared_map::SharedMap;

/// Failure to store or read a prompt's events.
#[derive(Debug, thiserror::Error)]
pub enum PromptStreamError {
  #[error("unable to open the prompt store")]
  Open(#[source] anyhow::Error),
  #[error("unable to write to the prompt store")]
  Write(#[source] anyhow::Error),
  #[error("unable to read from the prompt store")]
  Read(#[source] anyhow::Error),
}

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

const RUNNING_KEY: &str = "running";

/// The events of prompt runs by prompt id, kept so any number of readers can replay a run and then
/// follow it live. Clones share the same prompts.
#[derive(Clone)]
pub struct PromptStream {
  map: SharedMap,
  /// Holds the [`RunningPrompt`]s by id under [`RUNNING_KEY`], as `map` cannot list its keys.
  running: SharedMap,
}

impl PromptStream {
  /// Opens the prompt store called `name` in this process. Handles with the same name share it.
  pub async fn open(name: impl Into<String>) -> Result<Self, PromptStreamError> {
    let name = name.into();
    Ok(Self {
      running: SharedMap::open(format!("{name}:running"))
        .await
        .map_err(PromptStreamError::Open)?,
      map: SharedMap::open(name)
        .await
        .map_err(PromptStreamError::Open)?,
    })
  }

  /// Starts `prompt` with no events, replacing any prompt with its id. It is listed by
  /// [`running`](Self::running) until [`finish`](Self::finish).
  ///
  /// Returns the ids of the other running prompts with its concurrency key, for the caller to
  /// cancel. Claiming the key happens in one update, so of two prompts created with the same key,
  /// the later one always sees the earlier.
  pub async fn create(
    &self,
    prompt: &RunningPrompt,
  ) -> Result<Vec<String>, PromptStreamError> {
    self
      .map
      .insert(&prompt.id, &PromptRecord::default())
      .await
      .map_err(PromptStreamError::Write)?;
    let mut replaced = Vec::new();
    self
      .running
      .update(
        RUNNING_KEY,
        |running: Option<BTreeMap<String, RunningPrompt>>| {
          let mut running = running.unwrap_or_default();
          replaced.clear();
          if let Some(key) = &prompt.concurrency_key {
            for other in running.values() {
              if other.id != prompt.id && other.concurrency_key.as_ref() == Some(key) {
                replaced.push(other.id.clone());
              }
            }
          }
          running.insert(prompt.id.clone(), prompt.clone());
          running
        },
      )
      .await
      .map_err(PromptStreamError::Write)?;
    Ok(replaced)
  }

  /// The prompts created and not yet finished, most recently started first.
  pub async fn running(&self) -> Result<Vec<RunningPrompt>, PromptStreamError> {
    let running: Option<BTreeMap<String, RunningPrompt>> = self
      .running
      .get(RUNNING_KEY)
      .await
      .map_err(PromptStreamError::Read)?;
    let mut prompts: Vec<RunningPrompt> = running.unwrap_or_default().into_values().collect();
    prompts.sort_by_key(|p| std::cmp::Reverse(p.started_at));
    Ok(prompts)
  }

  /// Adds `event` to prompt `id` and sends it to its live subscribers.
  pub async fn append(
    &self,
    id: &str,
    event: RecordedEvent,
  ) -> Result<(), PromptStreamError> {
    let mut seq = 0;
    self
      .map
      .update(id, |record: Option<PromptRecord>| {
        let mut record = record.unwrap_or_default();
        seq = record.events.len();
        record.events.push(event.clone());
        record
      })
      .await
      .map_err(PromptStreamError::Write)?;
    self
      .map
      .publish(id, &PromptUpdate::Event { seq, event })
      .await
      .map_err(PromptStreamError::Write)?;
    Ok(())
  }

  /// Marks prompt `id` as complete, ending its subscriptions once they have caught up.
  pub async fn finish(
    &self,
    id: &str,
  ) -> Result<(), PromptStreamError> {
    self
      .map
      .update(id, |record: Option<PromptRecord>| {
        let mut record = record.unwrap_or_default();
        record.done = true;
        record
      })
      .await
      .map_err(PromptStreamError::Write)?;
    self
      .map
      .publish(id, &PromptUpdate::Done)
      .await
      .map_err(PromptStreamError::Write)?;
    self
      .running
      .update(
        RUNNING_KEY,
        |running: Option<BTreeMap<String, RunningPrompt>>| {
          let mut running = running.unwrap_or_default();
          running.remove(id);
          running
        },
      )
      .await
      .map_err(PromptStreamError::Write)?;
    Ok(())
  }

  /// Asks whoever is running prompt `id` to stop it, through its [`PromptCancellation`].
  pub async fn cancel(
    &self,
    id: &str,
  ) -> Result<CancelOutcome, PromptStreamError> {
    let record = self
      .map
      .get::<PromptRecord>(id)
      .await
      .map_err(PromptStreamError::Read)?;
    match record {
      None => Ok(CancelOutcome::NotFound),
      Some(record) if record.done => Ok(CancelOutcome::Finished),
      Some(_) => {
        self
          .map
          .publish(&cancel_topic(id), &())
          .await
          .map_err(PromptStreamError::Write)?;
        Ok(CancelOutcome::Requested)
      }
    }
  }

  /// Forgets finished prompt `id`. A running prompt is left alone.
  pub async fn remove(
    &self,
    id: &str,
  ) -> Result<RemoveOutcome, PromptStreamError> {
    let record = self
      .map
      .get::<PromptRecord>(id)
      .await
      .map_err(PromptStreamError::Read)?;
    match record {
      None => Ok(RemoveOutcome::NotFound),
      Some(record) if !record.done => Ok(RemoveOutcome::Running),
      Some(_) => {
        self
          .map
          .remove(id)
          .await
          .map_err(PromptStreamError::Write)?;
        Ok(RemoveOutcome::Removed)
      }
    }
  }

  /// Signals when prompt `id` is cancelled. Take it before [`create`](Self::create) so no cancel
  /// is missed.
  pub async fn cancellation(
    &self,
    id: &str,
  ) -> Result<PromptCancellation, PromptStreamError> {
    let requests = self
      .map
      .subscribe::<()>(&cancel_topic(id))
      .await
      .map_err(PromptStreamError::Read)?;
    Ok(PromptCancellation::new(requests))
  }

  /// Every event of prompt `id` so far, followed by its live events. `None` if there is no such
  /// prompt.
  pub async fn subscribe(
    &self,
    id: &str,
  ) -> Result<Option<PromptSubscription>, PromptStreamError> {
    // Subscribe before reading the record so no event falls between the two.
    let updates = self
      .map
      .subscribe::<PromptUpdate>(id)
      .await
      .map_err(PromptStreamError::Read)?;
    let record = self
      .map
      .get::<PromptRecord>(id)
      .await
      .map_err(PromptStreamError::Read)?;
    Ok(record.map(|record| PromptSubscription::new(record, updates)))
  }
}

fn cancel_topic(id: &str) -> String {
  format!("{id}/cancel")
}
