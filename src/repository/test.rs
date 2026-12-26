use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use sqlx::AnyConnection;
use sqlx::Connection;

use super::UserVariable;
use super::delete_conversation;
use super::delete_conversations_before;
use super::delete_user_variable;
use super::get_conversation;
use super::get_conversation_summary;
use super::get_user_name;
use super::last_mcp_servers;
use super::list_conversations;
use super::list_step_summaries;
use super::list_user_variables;
use super::migrate_all;
use super::pin_conversation;
use super::rename_conversation;
use super::rename_conversation_from;
use super::save_conversation;
use super::save_step_summary;
use super::save_user_name;
use super::save_user_variable;
use super::search_conversations;
use super::set_mcp_servers;

const A: &str = "a@example.com";
const B: &str = "b@example.com";
const WIKI: &str = "wiki.example.com";

async fn db() -> AnyConnection {
  static NEXT: AtomicU32 = AtomicU32::new(0);
  sqlx::any::install_default_drivers();
  let url = format!(
    "sqlite:file:test-{}?mode=memory&cache=shared",
    NEXT.fetch_add(1, Ordering::Relaxed)
  );
  let mut first = AnyConnection::connect(&url).await.unwrap();
  migrate_all(&mut first).await.unwrap();
  // As after a restart: a connection caches the columns of a statement it ran before.
  let mut conn = AnyConnection::connect(&url).await.unwrap();
  migrate_all(&mut conn).await.unwrap();
  conn
}

async fn list(
  conn: &mut AnyConnection,
  owner: &str,
  since: i64,
) -> Vec<(String, String, String, i64)> {
  list_conversations(conn, owner, WIKI, since, 50, 0)
    .await
    .unwrap()
    .into_iter()
    .map(|c| (c.id, c.title, c.model, c.updated_at))
    .collect()
}

fn row(
  id: &str,
  title: &str,
  model: &str,
  updated_at: i64,
) -> (String, String, String, i64) {
  (
    id.to_owned(),
    title.to_owned(),
    model.to_owned(),
    updated_at,
  )
}

#[tokio::test]
async fn save_list_get() {
  let mut conn = db().await;
  save_conversation(
    &mut conn,
    A,
    WIKI,
    "c1",
    "First",
    "m1",
    "[1]",
    r#"["wiki"]"#,
    100,
  )
  .await
  .unwrap();
  save_conversation(&mut conn, A, WIKI, "c2", "Second", "m1", "[2]", "[]", 200)
    .await
    .unwrap();
  save_conversation(
    &mut conn, A, WIKI, "c1", "ignored", "m2", "[1,3]", "[]", 300,
  )
  .await
  .unwrap();

  assert_eq!(
    list(&mut conn, A, 0).await,
    vec![
      row("c1", "First", "m2", 300),
      row("c2", "Second", "m1", 200)
    ]
  );
  for (offset, expected) in [(0, vec!["c1"]), (1, vec!["c2"]), (2, vec![])] {
    let page = list_conversations(&mut conn, A, WIKI, 0, 1, offset)
      .await
      .unwrap();
    let ids: Vec<&str> = page.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, expected, "offset {offset}");
  }
  let stored = get_conversation(&mut conn, A, WIKI, "c1", 0)
    .await
    .unwrap()
    .unwrap();
  assert_eq!(
    (
      stored.title.as_str(),
      stored.messages.as_str(),
      stored.mcp_servers.as_str()
    ),
    ("First", "[1,3]", r#"["wiki"]"#)
  );

  let summary = get_conversation_summary(&mut conn, A, WIKI, "c1")
    .await
    .unwrap()
    .unwrap();
  assert_eq!((summary.title.as_str(), summary.updated_at), ("First", 300));
  assert_eq!(
    get_conversation_summary(&mut conn, B, WIKI, "c2")
      .await
      .unwrap(),
    None
  );
}

#[tokio::test]
async fn search() {
  let mut conn = db().await;
  for (owner, host, id, title, messages, now) in [
    (A, WIKI, "c1", "Élan report", "[]", 100),
    (A, WIKI, "c2", "t", r#"["say \"Hello\" twice"]"#, 200),
    (A, WIKI, "c3", "HELLO", "[]", 300),
    (A, WIKI, "c4", "100% sure", "[]", 400),
    (A, "", "c5", "hello", "[]", 500),
    (B, WIKI, "c6", "hello", "[]", 500),
  ] {
    save_conversation(&mut conn, owner, host, id, title, "m", messages, "[]", now)
      .await
      .unwrap();
  }
  pin_conversation(&mut conn, A, WIKI, "c2", true, 200)
    .await
    .unwrap();
  for (text, since, limit, expected) in [
    ("hello", 0, 8, vec!["c3", "c2"]),
    ("hello", 0, 1, vec!["c3"]),
    ("hello", 301, 8, vec!["c2"]),
    (r#"say "hello" twice"#, 0, 8, vec!["c2"]),
    ("élan", 0, 8, vec!["c1"]),
    ("100%", 0, 8, vec!["c4"]),
    ("absent", 0, 8, vec![]),
  ] {
    let found = search_conversations(&mut conn, A, WIKI, since, text, limit, |_, _| true)
      .await
      .unwrap();
    let ids: Vec<&str> = found.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, expected, "{text} since {since}, limit {limit}");
  }
  let found = search_conversations(&mut conn, A, WIKI, 0, "hello", 1, |title, _| title == "t")
    .await
    .unwrap();
  assert_eq!(found.first().map(|c| c.id.as_str()), Some("c2"));
}

#[tokio::test]
async fn last_mcp_servers_are_those_of_the_newest_chat() {
  let mut conn = db().await;
  for (owner, host, id, servers, now) in [
    (A, "", "c1", r#"["wiki"]"#, 100),
    (A, "", "c2", r#"["gitea"]"#, 200),
    (A, "", "c1", r#"["wiki"]"#, 300),
    (A, WIKI, "c3", r#"["other_host"]"#, 400),
    (B, "", "c4", r#"["other_owner"]"#, 400),
  ] {
    save_conversation(&mut conn, owner, host, id, "t", "m", "[]", servers, now)
      .await
      .unwrap();
  }
  for (since, expected) in [
    (0, Some(r#"["gitea"]"#)),
    (250, Some(r#"["wiki"]"#)),
    (301, None),
  ] {
    let servers = last_mcp_servers(&mut conn, A, "", since).await.unwrap();
    assert_eq!(servers.as_deref(), expected, "since {since}");
  }
}

#[tokio::test]
async fn changed_mcp_servers_survive_later_turns() {
  let mut conn = db().await;
  save_conversation(&mut conn, A, "", "c1", "t", "m", "[]", r#"["wiki"]"#, 100)
    .await
    .unwrap();
  for (owner, host, id, found) in [
    (A, "", "c1", true),
    (A, "", "c2", false),
    (A, WIKI, "c1", false),
    (B, "", "c1", false),
  ] {
    let servers = if found { r#"["browser"]"# } else { "[]" };
    assert_eq!(
      set_mcp_servers(&mut conn, owner, host, id, servers)
        .await
        .unwrap(),
      found,
      "{owner} {host} {id}"
    );
  }
  save_conversation(&mut conn, A, "", "c1", "t", "m", "[1]", r#"["wiki"]"#, 200)
    .await
    .unwrap();
  let stored = get_conversation(&mut conn, A, "", "c1", 0)
    .await
    .unwrap()
    .unwrap();
  assert_eq!(stored.mcp_servers, r#"["browser"]"#);
  assert_eq!(
    last_mcp_servers(&mut conn, A, "", 0)
      .await
      .unwrap()
      .as_deref(),
    Some(r#"["browser"]"#)
  );
}

#[tokio::test]
async fn other_owner_sees_nothing() {
  let mut conn = db().await;
  save_conversation(&mut conn, A, WIKI, "c1", "t", "m", "[]", "[]", 100)
    .await
    .unwrap();
  assert_eq!(list(&mut conn, B, 0).await, vec![]);
  assert!(
    get_conversation(&mut conn, B, WIKI, "c1", 0)
      .await
      .unwrap()
      .is_none()
  );
  assert!(!delete_conversation(&mut conn, B, WIKI, "c1").await.unwrap());
  assert!(
    get_conversation(&mut conn, A, WIKI, "c1", 0)
      .await
      .unwrap()
      .is_some()
  );

  save_conversation(&mut conn, B, WIKI, "c1", "b's", "m", "[9]", "[]", 100)
    .await
    .unwrap();
  assert_eq!(
    get_conversation(&mut conn, A, WIKI, "c1", 0)
      .await
      .unwrap()
      .unwrap()
      .messages,
    "[]"
  );
}

#[tokio::test]
async fn expiry() {
  let mut conn = db().await;
  save_conversation(&mut conn, A, WIKI, "old", "t", "m", "[]", "[]", 100)
    .await
    .unwrap();
  save_conversation(&mut conn, A, WIKI, "new", "t", "m", "[]", "[]", 200)
    .await
    .unwrap();
  assert_eq!(
    list(&mut conn, A, 150).await,
    vec![row("new", "t", "m", 200)]
  );
  assert!(
    get_conversation(&mut conn, A, WIKI, "old", 150)
      .await
      .unwrap()
      .is_none()
  );
  assert_eq!(
    delete_conversations_before(&mut conn, 150).await.unwrap(),
    1
  );
  assert!(
    get_conversation(&mut conn, A, WIKI, "old", 0)
      .await
      .unwrap()
      .is_none()
  );
  assert!(
    get_conversation(&mut conn, A, WIKI, "new", 0)
      .await
      .unwrap()
      .is_some()
  );
}

#[tokio::test]
async fn delete() {
  let mut conn = db().await;
  save_conversation(&mut conn, A, WIKI, "c1", "t", "m", "[]", "[]", 100)
    .await
    .unwrap();
  assert!(delete_conversation(&mut conn, A, WIKI, "c1").await.unwrap());
  assert!(!delete_conversation(&mut conn, A, WIKI, "c1").await.unwrap());
  assert_eq!(list(&mut conn, A, 0).await, vec![]);
}

#[tokio::test]
async fn step_summaries_live_as_long_as_their_chat() {
  let mut conn = db().await;
  save_step_summary(&mut conn, A, WIKI, "c1", "s1", "no chat")
    .await
    .unwrap();
  for (id, now) in [("c1", 100), ("c2", 200)] {
    save_conversation(&mut conn, A, WIKI, id, "t", "m", "[]", "[]", now)
      .await
      .unwrap();
    for (steps, summary) in [("s1", "old"), ("s1", "new"), ("s2", "two")] {
      save_step_summary(&mut conn, A, WIKI, id, steps, summary)
        .await
        .unwrap();
    }
    // Saving the next turn keeps them.
    save_conversation(&mut conn, A, WIKI, id, "t", "m", "[1]", "[]", now)
      .await
      .unwrap();
    let summaries = list_step_summaries(&mut conn, A, WIKI, id).await.unwrap();
    assert_eq!(summaries.len(), 2);
    assert_eq!(summaries["s1"], "new");
  }
  assert!(
    list_step_summaries(&mut conn, B, WIKI, "c1")
      .await
      .unwrap()
      .is_empty()
  );

  delete_conversations_before(&mut conn, 150).await.unwrap();
  delete_conversation(&mut conn, A, WIKI, "c2").await.unwrap();
  for id in ["c1", "c2"] {
    let summaries = list_step_summaries(&mut conn, A, WIKI, id).await.unwrap();
    assert!(summaries.is_empty(), "{id}");
  }
}

#[tokio::test]
async fn rename_only_from_the_expected_title() {
  let mut conn = db().await;
  save_conversation(&mut conn, A, WIKI, "c1", "first", "m", "[]", "[]", 100)
    .await
    .unwrap();
  for (owner, host, id, from, renamed) in [
    (B, WIKI, "c1", "first", false),
    (A, "", "c1", "first", false),
    (A, WIKI, "c2", "first", false),
    (A, WIKI, "c1", "first", true),
    (A, WIKI, "c1", "first", false),
  ] {
    assert_eq!(
      rename_conversation_from(&mut conn, owner, host, id, from, "named")
        .await
        .unwrap(),
      renamed,
      "{owner} {host} {id}"
    );
  }
  assert_eq!(
    list(&mut conn, A, 0).await,
    vec![row("c1", "named", "m", 100)]
  );
}

#[tokio::test]
async fn rename() {
  let mut conn = db().await;
  for (owner, host) in [(A, WIKI), (A, ""), (B, WIKI)] {
    save_conversation(&mut conn, owner, host, "c1", "t", "m", "[]", "[]", 100)
      .await
      .unwrap();
  }
  assert!(
    rename_conversation(&mut conn, A, WIKI, "c1", "new")
      .await
      .unwrap()
  );
  assert!(
    !rename_conversation(&mut conn, A, WIKI, "c2", "new")
      .await
      .unwrap()
  );
  assert_eq!(
    list(&mut conn, A, 0).await,
    vec![row("c1", "new", "m", 100)]
  );
  for (owner, host) in [(A, ""), (B, WIKI)] {
    let other = get_conversation(&mut conn, owner, host, "c1", 0)
      .await
      .unwrap()
      .unwrap();
    assert_eq!(other.title, "t", "{owner} {host}");
  }

  save_conversation(&mut conn, A, WIKI, "c1", "t", "m", "[1]", "[]", 200)
    .await
    .unwrap();
  assert_eq!(
    list(&mut conn, A, 0).await,
    vec![row("c1", "new", "m", 200)]
  );
}

#[tokio::test]
async fn pinned_are_listed_first() {
  let mut conn = db().await;
  for (owner, host, id, now) in [
    (A, WIKI, "c1", 100),
    (A, WIKI, "c2", 200),
    (A, WIKI, "c3", 300),
    (A, "", "c1", 100),
    (B, WIKI, "c1", 100),
  ] {
    save_conversation(&mut conn, owner, host, id, "t", "m", "[]", "[]", now)
      .await
      .unwrap();
  }
  for (id, pinned, exists, expected) in [
    ("c1", true, true, ["c1", "c3", "c2"]),
    ("c2", true, true, ["c2", "c1", "c3"]),
    ("c4", true, false, ["c2", "c1", "c3"]),
    ("c2", false, true, ["c1", "c3", "c2"]),
  ] {
    let found = pin_conversation(&mut conn, A, WIKI, id, pinned, 0)
      .await
      .unwrap();
    assert_eq!(found, exists, "{id} {pinned}");
    let ids: Vec<String> = list(&mut conn, A, 0)
      .await
      .into_iter()
      .map(|c| c.0)
      .collect();
    assert_eq!(ids, expected, "{id} {pinned}");
  }

  // A later turn keeps the pin.
  save_conversation(&mut conn, A, WIKI, "c1", "t", "m", "[1]", "[]", 400)
    .await
    .unwrap();
  for (owner, host, pinned) in [(A, WIKI, true), (A, "", false), (B, WIKI, false)] {
    let stored = get_conversation(&mut conn, owner, host, "c1", 0)
      .await
      .unwrap()
      .unwrap();
    assert_eq!(stored.pinned, pinned, "{owner} {host}");
    let listed = list_conversations(&mut conn, owner, host, 0, 1, 0)
      .await
      .unwrap();
    assert_eq!(listed.first().map(|c| c.pinned), Some(pinned));
  }
}

#[tokio::test]
async fn pinned_are_kept_and_unpinning_restarts_the_expiry() {
  let mut conn = db().await;
  for id in ["c1", "c2"] {
    save_conversation(&mut conn, A, WIKI, id, "t", "m", "[]", r#"["wiki"]"#, 100)
      .await
      .unwrap();
  }
  pin_conversation(&mut conn, A, WIKI, "c1", true, 150)
    .await
    .unwrap();
  // It isn't pinned, so this doesn't restart anything.
  pin_conversation(&mut conn, A, WIKI, "c2", false, 900)
    .await
    .unwrap();
  assert_eq!(
    delete_conversations_before(&mut conn, 500).await.unwrap(),
    1
  );

  for (unpin_at, since, kept) in [
    (None, 500, true),
    (Some(1000), 1000, true),
    (Some(2000), 1001, false),
  ] {
    if let Some(now) = unpin_at {
      pin_conversation(&mut conn, A, WIKI, "c1", false, now)
        .await
        .unwrap();
    }
    let expected = if kept {
      vec![row("c1", "t", "m", 100)]
    } else {
      vec![]
    };
    assert_eq!(list(&mut conn, A, since).await, expected, "{since}");
    let stored = get_conversation(&mut conn, A, WIKI, "c1", since)
      .await
      .unwrap();
    assert_eq!(stored.is_some(), kept, "{since}");
    let servers = last_mcp_servers(&mut conn, A, WIKI, since).await.unwrap();
    assert_eq!(servers.is_some(), kept, "{since}");
    let deleted = delete_conversations_before(&mut conn, since).await.unwrap();
    assert_eq!(deleted, u64::from(!kept), "{since}");
  }
}

#[tokio::test]
async fn hosts_are_isolated() {
  let mut conn = db().await;
  for (host, messages) in [(WIKI, "[1]"), ("", "[2]")] {
    save_conversation(&mut conn, A, host, "c1", host, "m", messages, "[]", 100)
      .await
      .unwrap();
  }
  assert_eq!(list(&mut conn, A, 0).await, vec![row("c1", WIKI, "m", 100)]);
  assert!(delete_conversation(&mut conn, A, "", "c1").await.unwrap());
  assert_eq!(
    get_conversation(&mut conn, A, WIKI, "c1", 0)
      .await
      .unwrap()
      .unwrap()
      .messages,
    "[1]"
  );
}

async fn variables(
  conn: &mut AnyConnection,
  owner: &str,
) -> Vec<(String, String, String)> {
  list_user_variables(conn, owner)
    .await
    .unwrap()
    .into_iter()
    .map(|v| (v.name, v.value, v.account))
    .collect()
}

#[tokio::test]
async fn user_variables() {
  let mut conn = db().await;
  for (owner, value, account) in [(A, "old", "a1"), (A, "new", "a2"), (B, "b", "b1")] {
    let variable = UserVariable {
      name: "GITEA_TOKEN".to_owned(),
      value: value.to_owned(),
      account: account.to_owned(),
    };
    save_user_variable(&mut conn, owner, &variable, 100)
      .await
      .unwrap();
  }
  assert_eq!(
    variables(&mut conn, A).await,
    vec![("GITEA_TOKEN".to_owned(), "new".to_owned(), "a2".to_owned())]
  );

  delete_user_variable(&mut conn, A, "OTHER").await.unwrap();
  assert_eq!(variables(&mut conn, A).await.len(), 1);
  delete_user_variable(&mut conn, A, "GITEA_TOKEN")
    .await
    .unwrap();
  assert_eq!(variables(&mut conn, A).await, vec![]);
  assert_eq!(variables(&mut conn, B).await.len(), 1);
}

#[tokio::test]
async fn user_names() {
  let mut conn = db().await;
  assert_eq!(get_user_name(&mut conn, A).await.unwrap(), None);
  for name in ["Old", "Zoë O'Neil"] {
    save_user_name(&mut conn, A, name, 100).await.unwrap();
  }
  assert_eq!(
    get_user_name(&mut conn, A).await.unwrap().as_deref(),
    Some("Zoë O'Neil")
  );
  assert_eq!(get_user_name(&mut conn, B).await.unwrap(), None);
}
