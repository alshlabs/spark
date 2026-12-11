//! Map tests for the in-memory backend.
//!
//! These are the Redis backend's map tests, asserting the same things without
//! a server, which is most of the point of this backend existing.

use super::SharedMap;
use super::subscriber_test::open;

#[tokio::test]
async fn stores_reads_and_removes_entries() {
  let map = open("map").await;

  assert_eq!(map.get::<u64>("missing").await.expect("get"), None);
  assert!(!map.contains_key("missing").await.expect("contains_key"));

  map.insert("count", &7_u64).await.expect("insert");
  assert_eq!(map.get::<u64>("count").await.expect("get"), Some(7));
  assert!(map.contains_key("count").await.expect("contains_key"));

  map.insert("count", &8_u64).await.expect("insert");
  assert_eq!(map.get::<u64>("count").await.expect("get"), Some(8));

  assert!(map.remove("count").await.expect("remove"));
  assert!(!map.remove("count").await.expect("remove"));

  map.clear().await.expect("clear");
}

#[tokio::test]
async fn claims_a_key_for_exactly_one_writer() {
  let map = open("claim").await;

  assert!(map.insert_if_absent("owner", "a").await.expect("first"));
  assert!(!map.insert_if_absent("owner", "b").await.expect("second"));
  assert_eq!(
    map.get::<String>("owner").await.expect("get").as_deref(),
    Some("a")
  );

  map.clear().await.expect("clear");
}

#[tokio::test]
async fn updates_an_entry_in_place() {
  let map = open("update").await;

  map
    .update("hits", |current: Option<u64>| current.unwrap_or(0) + 1)
    .await
    .expect("update");
  assert_eq!(
    map.get::<u64>("hits").await.expect("get"),
    Some(1),
    "an absent key starts the counter"
  );

  map
    .update("hits", |current: Option<u64>| current.unwrap_or(0) + 1)
    .await
    .expect("update");
  assert_eq!(map.get::<u64>("hits").await.expect("get"), Some(2));

  map.clear().await.expect("clear");
}

#[tokio::test]
async fn two_handles_on_one_name_see_the_same_map() {
  let mine = open("shared").await;
  let theirs = SharedMap::open(mine.name()).await.expect("open");

  mine.insert("key", "value").await.expect("insert");
  assert_eq!(
    theirs.get::<String>("key").await.expect("get").as_deref(),
    Some("value")
  );

  mine.clear().await.expect("clear");
}

#[tokio::test]
async fn maps_with_different_names_do_not_share_entries() {
  let mine = open("names-a").await;
  let theirs = open("names-b").await;

  mine.insert("key", "mine").await.expect("insert");
  assert_eq!(theirs.get::<String>("key").await.expect("get"), None);
}

#[tokio::test]
async fn a_value_of_the_wrong_shape_is_an_error_not_a_miss() {
  let map = open("mistyped").await;

  map.insert("key", "a string").await.expect("insert");
  assert!(
    map.get::<u64>("key").await.is_err(),
    "a string should not read back as a number"
  );
}

#[tokio::test]
async fn dropping_every_handle_forgets_the_map() {
  let name = {
    let map = open("lifetime").await;
    map.insert("key", "value").await.expect("insert");
    map.name().to_owned()
  };

  // Reopening the name gets a fresh map, not the entries of the old one: an
  // in-memory map lives exactly as long as the handles to it.
  let reopened = SharedMap::open(&name).await.expect("open");
  assert_eq!(reopened.get::<String>("key").await.expect("get"), None);
}
