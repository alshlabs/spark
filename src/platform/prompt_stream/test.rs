use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::CancelOutcome;
use super::PromptStream;
use super::RemoveOutcome;
use super::RunningPrompt;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RecordedEvent;

async fn open() -> PromptStream {
  static COUNTER: AtomicU64 = AtomicU64::new(0);
  PromptStream::open(format!(
    "test:prompt_stream:{}",
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ))
  .await
  .expect("open")
}

fn prompt(
  id: &str,
  started_at: i64,
) -> RunningPrompt {
  RunningPrompt {
    id: id.to_owned(),
    title: None,
    harness: "pi".to_owned(),
    model: None,
    thinking_level: None,
    system_prompt: None,
    system_prompt_try_replace: false,
    prompt: "hi".to_owned(),
    metadata: None,
    concurrency_key: None,
    started_at,
  }
}

fn event(message: &str) -> RecordedEvent {
  RecordedEvent {
    at: Some(1),
    event: HarnessEvent::Error {
      message: message.to_owned(),
    },
  }
}

#[tokio::test]
async fn replays_history_then_follows_live_events_until_finished() {
  let prompts = open().await;
  prompts.create(&prompt("p", 1)).await.unwrap();
  prompts.append("p", event("a")).await.unwrap();

  let mut subscription = prompts.subscribe("p").await.unwrap().unwrap();
  assert_eq!(subscription.history(), [event("a")]);
  assert!(!subscription.is_finished());

  prompts.append("p", event("b")).await.unwrap();
  prompts.finish("p").await.unwrap();

  assert_eq!(subscription.next_live().await.unwrap().unwrap(), event("b"));
  assert!(subscription.next_live().await.is_none());
  assert!(subscription.is_finished());
}

#[tokio::test]
async fn a_finished_prompt_is_only_history() {
  let prompts = open().await;
  prompts.create(&prompt("p", 1)).await.unwrap();
  prompts.append("p", event("a")).await.unwrap();
  prompts.finish("p").await.unwrap();

  let mut subscription = prompts.subscribe("p").await.unwrap().unwrap();
  assert_eq!(subscription.history(), [event("a")]);
  assert!(subscription.is_finished());
  assert!(subscription.next_live().await.is_none());
}

#[tokio::test]
async fn an_unknown_prompt_has_no_subscription() {
  assert!(open().await.subscribe("missing").await.unwrap().is_none());
}

#[tokio::test]
async fn cancelling_a_running_prompt_signals_its_cancellation() {
  let prompts = open().await;
  let mut cancellation = prompts.cancellation("p").await.unwrap();
  prompts.create(&prompt("p", 1)).await.unwrap();

  assert_eq!(prompts.cancel("p").await.unwrap(), CancelOutcome::Requested);
  tokio::time::timeout(Duration::from_secs(5), cancellation.requested())
    .await
    .unwrap();
}

#[tokio::test]
async fn only_running_prompts_can_be_cancelled() {
  let prompts = open().await;
  assert_eq!(
    prompts.cancel("missing").await.unwrap(),
    CancelOutcome::NotFound
  );

  prompts.create(&prompt("p", 1)).await.unwrap();
  prompts.finish("p").await.unwrap();
  assert_eq!(prompts.cancel("p").await.unwrap(), CancelOutcome::Finished);
}

#[tokio::test]
async fn only_finished_prompts_can_be_removed() {
  let prompts = open().await;
  assert_eq!(
    prompts.remove("missing").await.unwrap(),
    RemoveOutcome::NotFound
  );

  prompts.create(&prompt("p", 1)).await.unwrap();
  assert_eq!(prompts.remove("p").await.unwrap(), RemoveOutcome::Running);
  assert!(prompts.subscribe("p").await.unwrap().is_some());

  prompts.finish("p").await.unwrap();
  assert_eq!(prompts.remove("p").await.unwrap(), RemoveOutcome::Removed);
  assert!(prompts.subscribe("p").await.unwrap().is_none());
}

#[tokio::test]
async fn lists_prompts_until_they_finish_most_recent_first() {
  let prompts = open().await;
  prompts.create(&prompt("a", 1)).await.unwrap();
  prompts.create(&prompt("b", 2)).await.unwrap();
  assert_eq!(
    prompts.running().await.unwrap(),
    [prompt("b", 2), prompt("a", 1)]
  );

  prompts.finish("b").await.unwrap();
  assert_eq!(prompts.running().await.unwrap(), [prompt("a", 1)]);
}

#[tokio::test]
async fn creating_a_prompt_returns_the_running_prompts_with_its_concurrency_key() {
  let prompts = open().await;
  let keyed = |id: &str, key: &str| RunningPrompt {
    concurrency_key: Some(key.to_owned()),
    ..prompt(id, 1)
  };
  assert_eq!(prompts.create(&keyed("a", "k")).await.unwrap(), [""; 0]);
  prompts.create(&keyed("b", "k")).await.unwrap();
  prompts.create(&keyed("c", "other")).await.unwrap();
  prompts.create(&prompt("d", 1)).await.unwrap();
  prompts.create(&keyed("e", "k")).await.unwrap();
  prompts.finish("e").await.unwrap();

  assert_eq!(prompts.create(&keyed("f", "k")).await.unwrap(), ["a", "b"]);
  assert_eq!(prompts.create(&prompt("g", 1)).await.unwrap(), [""; 0]);
}
