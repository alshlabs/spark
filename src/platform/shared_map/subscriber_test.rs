//! Pub/sub tests for the in-memory backend.
//!
//! These mirror the Redis backend's pub/sub tests case for case, which is how
//! the two are held to the same behaviour.

use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;

use super::MemorySubscriber;
use super::SharedMap;

/// How long a message is allowed to take before a test calls it lost.
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(5);

/// A map name no other test is using.
fn unique_name(prefix: &str) -> String {
  static COUNTER: AtomicU64 = AtomicU64::new(0);
  let n = COUNTER.fetch_add(1, Ordering::Relaxed);
  format!("test:{prefix}:{n}")
}

pub(super) async fn open(prefix: &str) -> SharedMap {
  SharedMap::open(unique_name(prefix)).await.expect("open")
}

/// The next message, failing the test rather than hanging if none arrives.
async fn next<M: serde::de::DeserializeOwned>(sub: &mut MemorySubscriber<M>) -> M {
  tokio::time::timeout(DELIVERY_TIMEOUT, sub.recv())
    .await
    .expect("timed out waiting for a message")
    .expect("feed ended")
    .expect("message did not decode")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Event {
  kind: String,
  seq: u64,
}

fn event(seq: u64) -> Event {
  Event {
    kind: "delta".to_owned(),
    seq,
  }
}

#[tokio::test]
async fn publishes_and_receives() {
  let map = open("round-trip").await;
  let mut sub = map.subscribe::<Event>("topic").await.expect("subscribe");

  assert_eq!(sub.topic(), "topic");

  let received = map.publish("topic", &event(1)).await.expect("publish");
  assert_eq!(received, 1, "the only subscriber should have been reached");

  assert_eq!(next(&mut sub).await, event(1));
}

#[tokio::test]
async fn fans_out_to_every_subscriber_on_the_topic() {
  let map = open("fan-out").await;

  let mut one = map.subscribe::<Event>("topic").await.expect("subscribe");
  let mut two = map.subscribe::<Event>("topic").await.expect("subscribe");
  let mut elsewhere = map.subscribe::<Event>("other").await.expect("subscribe");

  map.publish("topic", &event(1)).await.expect("publish");
  map.publish("other", &event(2)).await.expect("publish");

  assert_eq!(next(&mut one).await, event(1));
  assert_eq!(next(&mut two).await, event(1));

  // If "other" had also been given the "topic" message it would arrive first,
  // so receiving event(2) here is what proves the topics stayed separate.
  assert_eq!(next(&mut elsewhere).await, event(2));
}

#[tokio::test]
async fn maps_with_different_names_do_not_cross_talk() {
  let mine = open("namespace-a").await;
  let theirs = open("namespace-b").await;

  let mut sub = mine.subscribe::<Event>("topic").await.expect("subscribe");

  let received = theirs.publish("topic", &event(1)).await.expect("publish");
  assert_eq!(
    received, 0,
    "a different map must not reach this subscriber"
  );

  mine.publish("topic", &event(2)).await.expect("publish");
  assert_eq!(next(&mut sub).await, event(2));
}

#[tokio::test]
async fn reaches_subscribers_on_another_handle() {
  // Two handles on one name: the same thing two parts of a service have,
  // standing in for the Redis backend's two connections.
  let handle_a = open("cross-handle").await;
  let handle_b = SharedMap::open(handle_a.name()).await.expect("open");

  let mut sub = handle_b
    .subscribe::<Event>("topic")
    .await
    .expect("subscribe");

  handle_a.publish("topic", &event(1)).await.expect("publish");
  assert_eq!(next(&mut sub).await, event(1));
}

#[tokio::test]
async fn dropping_the_last_subscriber_unsubscribes() {
  let map = open("drop").await;

  let sub = map.subscribe::<Event>("topic").await.expect("subscribe");
  drop(sub);

  assert_eq!(
    map.publish("topic", &event(0)).await.expect("publish"),
    0,
    "nothing should be listening once the subscriber is dropped"
  );

  // A fresh subscriber starts empty: nothing published in the gap is replayed.
  let mut sub = map.subscribe::<Event>("topic").await.expect("subscribe");
  map.publish("topic", &event(9)).await.expect("publish");
  assert_eq!(next(&mut sub).await, event(9));
}

#[tokio::test]
async fn one_subscriber_dropping_leaves_the_others_listening() {
  let map = open("drop-one").await;

  let one = map.subscribe::<Event>("topic").await.expect("subscribe");
  let mut two = map.subscribe::<Event>("topic").await.expect("subscribe");
  drop(one);

  map.publish("topic", &event(1)).await.expect("publish");
  assert_eq!(next(&mut two).await, event(1));
}

#[tokio::test]
async fn a_payload_of_the_wrong_shape_does_not_end_the_feed() {
  let map = open("bad-payload").await;
  let mut sub = map.subscribe::<Event>("topic").await.expect("subscribe");

  map.publish("topic", "not an event").await.expect("publish");
  map.publish("topic", &event(1)).await.expect("publish");

  let failed = tokio::time::timeout(DELIVERY_TIMEOUT, sub.recv())
    .await
    .expect("timed out")
    .expect("feed ended");
  assert!(failed.is_err(), "a string should not decode into an Event");

  assert_eq!(next(&mut sub).await, event(1));
}

#[tokio::test]
async fn a_publish_after_subscribe_returns_is_always_delivered() {
  let map = open("ordering").await;

  for seq in 0..50 {
    let mut sub = map.subscribe::<Event>("topic").await.expect("subscribe");

    let received = map.publish("topic", &event(seq)).await.expect("publish");
    assert_eq!(received, 1, "subscription was not live on iteration {seq}");

    assert_eq!(next(&mut sub).await, event(seq));
  }
}

#[tokio::test]
async fn the_feed_ends_when_the_map_is_dropped() {
  let map = open("closed").await;
  let mut sub = map.subscribe::<Event>("topic").await.expect("subscribe");

  drop(map);

  assert!(
    sub.recv().await.is_none(),
    "the feed should end once nothing holds the map"
  );
}
