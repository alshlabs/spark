use std::time::Duration;

use super::CancelOutcome;
use super::PromptStream;
use super::RemoveOutcome;
use super::RunningPrompt;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RecordedEvent;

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
  let prompts = PromptStream::default();
  prompts.create(&prompt("p", 1));
  prompts.append("p", event("a"));

  let mut subscription = prompts.subscribe("p").unwrap();
  assert_eq!(subscription.history(), [event("a")]);
  assert!(!subscription.is_finished());

  prompts.append("p", event("b"));
  prompts.finish("p");

  assert_eq!(subscription.next_live().await.unwrap(), event("b"));
  assert!(subscription.next_live().await.is_none());
  assert!(subscription.is_finished());
}

#[tokio::test]
async fn a_finished_prompt_is_only_history() {
  let prompts = PromptStream::default();
  prompts.create(&prompt("p", 1));
  prompts.append("p", event("a"));
  prompts.finish("p");

  let mut subscription = prompts.subscribe("p").unwrap();
  assert_eq!(subscription.history(), [event("a")]);
  assert!(subscription.is_finished());
  assert!(subscription.next_live().await.is_none());
}

#[tokio::test]
async fn an_unknown_prompt_has_no_subscription() {
  assert!(PromptStream::default().subscribe("missing").is_none());
}

#[tokio::test]
async fn cancelling_a_running_prompt_signals_its_cancellation() {
  let prompts = PromptStream::default();
  let (_, cancellation) = prompts.create(&prompt("p", 1));

  assert_eq!(prompts.cancel("p"), CancelOutcome::Requested);
  tokio::time::timeout(Duration::from_secs(5), cancellation.requested())
    .await
    .unwrap();
}

#[tokio::test]
async fn only_running_prompts_can_be_cancelled() {
  let prompts = PromptStream::default();
  assert_eq!(prompts.cancel("missing"), CancelOutcome::NotFound);

  prompts.create(&prompt("p", 1));
  prompts.finish("p");
  assert_eq!(prompts.cancel("p"), CancelOutcome::Finished);
}

#[tokio::test]
async fn only_finished_prompts_can_be_removed() {
  let prompts = PromptStream::default();
  assert_eq!(prompts.remove("missing"), RemoveOutcome::NotFound);

  prompts.create(&prompt("p", 1));
  assert_eq!(prompts.remove("p"), RemoveOutcome::Running);
  assert!(prompts.subscribe("p").is_some());

  prompts.finish("p");
  assert_eq!(prompts.remove("p"), RemoveOutcome::Removed);
  assert!(prompts.subscribe("p").is_none());
}

#[tokio::test]
async fn lists_prompts_until_they_finish_most_recent_first() {
  let prompts = PromptStream::default();
  prompts.create(&prompt("a", 1));
  prompts.create(&prompt("b", 2));
  assert_eq!(prompts.running(), [prompt("b", 2), prompt("a", 1)]);

  prompts.finish("b");
  assert_eq!(prompts.running(), [prompt("a", 1)]);
}

#[tokio::test]
async fn creating_a_prompt_returns_the_running_prompts_with_its_concurrency_key() {
  let prompts = PromptStream::default();
  let keyed = |id: &str, key: &str| RunningPrompt {
    concurrency_key: Some(key.to_owned()),
    ..prompt(id, 1)
  };
  assert_eq!(prompts.create(&keyed("a", "k")).0, [""; 0]);
  prompts.create(&keyed("b", "k"));
  prompts.create(&keyed("c", "other"));
  prompts.create(&prompt("d", 1));
  prompts.create(&keyed("e", "k"));
  prompts.finish("e");

  assert_eq!(prompts.create(&keyed("f", "k")).0, ["a", "b"]);
  assert_eq!(prompts.create(&prompt("g", 1)).0, [""; 0]);
}
