use std::collections::HashMap;
use std::path::PathBuf;

use sqlx::AnyPool;

use super::LogLevel;
use super::NewPromptRun;
use super::PromptRunSummary;
use super::RepositoryError;
use super::Role;
use super::SessionOwner;
use super::Task;
use super::TaskFilter;
use super::TaskKind;
use super::TaskPage;
use super::TaskStatus;
use super::User;
use super::UserChanges;
use super::WorkflowRun;
use super::WorkflowRunGraph;
use super::WorkflowRunLog;
use super::WorkflowRunNode;
use super::WorkflowRunStatus;
use super::append_workflow_run_log;
use super::append_workflow_run_node;
use super::clear_workflow_storage;
use super::create_api_token;
use super::create_session;
use super::delete_api_token;
use super::delete_prompt_run;
use super::delete_prompt_runs_finished_before;
use super::delete_session;
use super::delete_user;
use super::delete_user_sessions;
use super::delete_workflow_data;
use super::delete_workflow_run;
use super::delete_workflow_runs_finished_before;
use super::fail_interrupted_workflow_runs;
use super::finish_workflow_run;
use super::get_api_token_owner;
use super::get_or_create_webhook_token;
use super::get_prompt_run_events;
use super::get_prompt_run_workflow_run_id;
use super::get_session;
use super::get_user;
use super::get_user_by_credentials;
use super::get_webhook_trigger_by_token;
use super::get_workflow_run;
use super::get_workflow_storage_item;
use super::hash_password;
use super::insert_prompt_run;
use super::insert_user;
use super::insert_workflow_run;
use super::list_api_tokens;
use super::list_prompt_runs;
use super::list_tasks;
use super::list_users;
use super::list_workflow_run_nodes;
use super::list_workflow_runs;
use super::migrate_all;
use super::open;
use super::open_url;
use super::remove_workflow_storage_item;
use super::set_workflow_run_finalizing;
use super::set_workflow_run_node_prompt;
use super::set_workflow_run_node_started_run;
use super::set_workflow_run_title;
use super::set_workflow_storage_item;
use super::update_user;
use super::verify_password;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RecordedEvent;
use crate::platform::harness_event::RunStatus;
use crate::platform::prompt_stream::RunningPrompt;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowLink;

const EVENTS: &[RecordedEvent] = &[
  RecordedEvent {
    at: Some(1),
    event: HarnessEvent::RunStart,
  },
  RecordedEvent {
    at: Some(2),
    event: HarnessEvent::RunEnd {
      status: RunStatus::Completed,
    },
  },
];

struct TempDb {
  pool: AnyPool,
  location: Location,
}

/// Where a [`TempDb`] keeps its data.
enum Location {
  Sqlite(PathBuf),
  Postgres { url: String, schema: String },
}

impl Location {
  /// Opens a new SQLite file, or a new schema in the database at `SPARK_TEST_DATABASE_URL`.
  async fn open() -> (AnyPool, Self) {
    let id = uuid::Uuid::new_v4().simple();
    let Ok(url) = std::env::var("SPARK_TEST_DATABASE_URL") else {
      let path = std::env::temp_dir().join(format!("spark-test-{id}.db"));
      return (open(&path).await.unwrap(), Self::Sqlite(path));
    };
    let schema = format!("spark_test_{id}");
    execute(&url, format!("CREATE SCHEMA {schema}")).await;
    let separator = if url.contains('?') { '&' } else { '?' };
    let pool = open_url(&format!("{url}{separator}options[search_path]={schema}"))
      .await
      .unwrap();
    (pool, Self::Postgres { url, schema })
  }

  async fn remove(self) {
    match self {
      Self::Sqlite(path) => std::fs::remove_file(path).unwrap(),
      Self::Postgres { url, schema } => {
        execute(&url, format!("DROP SCHEMA {schema} CASCADE")).await;
      }
    }
  }
}

async fn execute(
  url: &str,
  sql: String,
) {
  let pool = open_url(url).await.unwrap();
  sqlx::query(sqlx::AssertSqlSafe(sql))
    .execute(&pool)
    .await
    .unwrap();
  pool.close().await;
}

impl TempDb {
  async fn open() -> Self {
    let db = Self::unmigrated().await;
    migrate_all(&db.pool).await.unwrap();
    migrate_all(&db.pool).await.unwrap();
    db
  }

  async fn unmigrated() -> Self {
    let (pool, location) = Location::open().await;
    Self { pool, location }
  }

  async fn remove(self) {
    self.pool.close().await;
    self.location.remove().await;
  }
}

#[tokio::test]
async fn opens_a_database_whose_path_has_characters_urls_reserve() {
  // Windows does not allow `?` in file names.
  let reserved = if cfg!(windows) { "a b%20#" } else { "a b%20#?" };
  let path = std::env::temp_dir().join(format!("spark-test-{reserved}{}.db", uuid::Uuid::new_v4()));
  let pool = open(&path).await.unwrap();
  migrate_all(&pool).await.unwrap();
  assert!(path.exists());
  pool.close().await;
  std::fs::remove_file(&path).unwrap();
}

#[tokio::test]
async fn deleting_a_prompt_run_deletes_its_metadata() {
  let db = TempDb::open().await;
  let metadata = HashMap::from([("source".to_owned(), "cron".to_owned())]);
  let run = NewPromptRun {
    metadata: Some(&metadata),
    ..run("a", RunStatus::Completed, 1)
  };
  insert_prompt_run(&db.pool, &run).await.unwrap();
  assert!(delete_prompt_run(&db.pool, "a").await.unwrap());
  // Metadata left behind would conflict with the same key.
  insert_prompt_run(&db.pool, &run).await.unwrap();
  db.remove().await;
}

fn run(
  id: &str,
  status: RunStatus,
  started_at: i64,
) -> NewPromptRun<'_> {
  NewPromptRun {
    id,
    title: Some("greeting"),
    harness: "claude",
    model: None,
    thinking_level: Some("high"),
    system_prompt: Some("be brief"),
    system_prompt_try_replace: true,
    prompt: "hi",
    metadata: None,
    concurrency_key: None,
    status,
    started_at,
    finished_at: started_at + 10,
    events: EVENTS,
  }
}

fn summary(
  id: &str,
  model: Option<&str>,
  status: RunStatus,
  started_at: i64,
) -> PromptRunSummary {
  PromptRunSummary {
    id: id.to_owned(),
    title: Some("greeting".to_owned()),
    harness: "claude".to_owned(),
    model: model.map(str::to_owned),
    thinking_level: Some("high".to_owned()),
    system_prompt: Some("be brief".to_owned()),
    system_prompt_try_replace: true,
    prompt: "hi".to_owned(),
    metadata: None,
    concurrency_key: None,
    status,
    started_at,
    finished_at: started_at + 10,
  }
}

#[tokio::test]
async fn lists_saved_runs_most_recently_started_first() {
  let db = TempDb::open().await;
  insert_prompt_run(&db.pool, &run("a", RunStatus::Completed, 1))
    .await
    .unwrap();
  insert_prompt_run(&db.pool, &run("c", RunStatus::Failed, 3))
    .await
    .unwrap();
  insert_prompt_run(
    &db.pool,
    &NewPromptRun {
      model: Some("sonnet"),
      ..run("b", RunStatus::Aborted, 2)
    },
  )
  .await
  .unwrap();

  assert_eq!(
    list_prompt_runs(&db.pool).await.unwrap(),
    [
      summary("c", None, RunStatus::Failed, 3),
      summary("b", Some("sonnet"), RunStatus::Aborted, 2),
      summary("a", None, RunStatus::Completed, 1),
    ]
  );
  db.remove().await;
}

#[tokio::test]
async fn lists_a_saved_run_with_its_metadata_and_concurrency_key() {
  let db = TempDb::open().await;
  let metadata = HashMap::from([("source".to_owned(), "cron".to_owned())]);
  insert_prompt_run(
    &db.pool,
    &NewPromptRun {
      metadata: Some(&metadata),
      concurrency_key: Some("thread-1"),
      ..run("a", RunStatus::Completed, 1)
    },
  )
  .await
  .unwrap();

  assert_eq!(
    list_prompt_runs(&db.pool).await.unwrap(),
    [PromptRunSummary {
      metadata: Some(metadata),
      concurrency_key: Some("thread-1".to_owned()),
      ..summary("a", None, RunStatus::Completed, 1)
    }]
  );
  db.remove().await;
}

#[tokio::test]
async fn saving_a_run_twice_fails() {
  let db = TempDb::open().await;
  insert_prompt_run(&db.pool, &run("a", RunStatus::Completed, 1))
    .await
    .unwrap();

  assert!(
    insert_prompt_run(&db.pool, &run("a", RunStatus::Completed, 1))
      .await
      .is_err()
  );
  db.remove().await;
}

#[tokio::test]
async fn deleting_a_run_removes_it_once() {
  let db = TempDb::open().await;
  insert_prompt_run(&db.pool, &run("a", RunStatus::Completed, 1))
    .await
    .unwrap();

  assert!(delete_prompt_run(&db.pool, "a").await.unwrap());
  assert!(!delete_prompt_run(&db.pool, "a").await.unwrap());
  assert_eq!(list_prompt_runs(&db.pool).await.unwrap(), []);
  db.remove().await;
}

#[tokio::test]
async fn returns_the_events_of_a_saved_run() {
  let db = TempDb::open().await;
  insert_prompt_run(&db.pool, &run("a", RunStatus::Completed, 1))
    .await
    .unwrap();

  assert_eq!(
    get_prompt_run_events(&db.pool, "a").await.unwrap().unwrap(),
    EVENTS
  );
  assert!(
    get_prompt_run_events(&db.pool, "missing")
      .await
      .unwrap()
      .is_none()
  );
  db.remove().await;
}

/// A webhook trigger linked to a Agent Harness node, and a node of a type nothing runs yet, decoded
/// from the format clients send.
fn workflow(
  id: &str,
  name: &str,
) -> Workflow {
  Workflow {
    id: id.to_owned(),
    name: name.to_owned(),
    nodes: serde_json::from_value(serde_json::json!([
      { "type": "trigger_webhook", "id": 1, "position": [40.0, 120.5] },
      {
        "type": "agent_harness",
        "id": 2,
        "position": [480.0, 100.0],
        "size": [320.0, 180.5],
        "fields": { "title": "Example", "harness": "pi", "model": null }
      },
      { "type": "not_yet_runnable", "id": 3, "position": [0.0, 0.0], "fields": { "on": true } }
    ]))
    .unwrap(),
    links: vec![WorkflowLink {
      from_node: 1,
      from_output: "on_event".to_owned(),
      to_node: 2,
      to_input: "prompt".to_owned(),
    }],
  }
}

#[tokio::test]
async fn a_webhook_trigger_keeps_its_token() {
  let db = TempDb::open().await;
  let token = get_or_create_webhook_token(&db.pool, "a", 1).await.unwrap();

  assert_eq!(token.len(), 64);
  assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
  assert_eq!(
    get_or_create_webhook_token(&db.pool, "a", 1).await.unwrap(),
    token
  );
  assert_eq!(
    get_webhook_trigger_by_token(&db.pool, &token)
      .await
      .unwrap(),
    Some(("a".to_owned(), 1))
  );
  assert_eq!(
    get_webhook_trigger_by_token(&db.pool, "missing")
      .await
      .unwrap(),
    None
  );
  db.remove().await;
}

#[tokio::test]
async fn webhook_triggers_get_different_tokens() {
  let db = TempDb::open().await;
  let a1 = get_or_create_webhook_token(&db.pool, "a", 1).await.unwrap();
  let a2 = get_or_create_webhook_token(&db.pool, "a", 2).await.unwrap();
  let b1 = get_or_create_webhook_token(&db.pool, "b", 1).await.unwrap();

  assert_ne!(a1, a2);
  assert_ne!(a1, b1);
  assert_eq!(
    get_webhook_trigger_by_token(&db.pool, &a2).await.unwrap(),
    Some(("a".to_owned(), 2))
  );
  db.remove().await;
}

#[tokio::test]
async fn a_webhook_token_is_rejected_for_a_node_id_too_large_to_save() {
  let db = TempDb::open().await;

  assert!(matches!(
    get_or_create_webhook_token(&db.pool, "a", u64::MAX).await,
    Err(RepositoryError::NodeIdTooLarge(u64::MAX))
  ));
  db.remove().await;
}

#[tokio::test]
async fn deleting_a_workflow_removes_its_webhook_token() {
  let db = TempDb::open().await;
  let token = get_or_create_webhook_token(&db.pool, "a", 1).await.unwrap();

  delete_workflow_data(&db.pool, "a").await.unwrap();
  assert_eq!(
    get_webhook_trigger_by_token(&db.pool, &token)
      .await
      .unwrap(),
    None
  );
  db.remove().await;
}

/// Each line of run `id`'s log after `after_seq` without its time, and the run's status and whether
/// it finished.
async fn run_log(
  pool: &AnyPool,
  id: &str,
  after_seq: i64,
) -> (
  WorkflowRunStatus,
  bool,
  Vec<(i64, Option<u64>, LogLevel, serde_json::Value)>,
) {
  let (run, _, logs) = get_workflow_run(pool, id, after_seq)
    .await
    .unwrap()
    .unwrap();
  let lines = logs
    .into_iter()
    .map(
      |WorkflowRunLog {
         seq,
         node_id,
         level,
         value,
         ..
       }| (seq, node_id, level, value),
    )
    .collect();
  (run.status, run.finished_at.is_some(), lines)
}

#[tokio::test]
async fn reads_a_workflow_run_log_in_order_after_a_line() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run", &workflow("a", "triage"))
    .await
    .unwrap();
  insert_workflow_run(&db.pool, "other", &workflow("a", "triage"))
    .await
    .unwrap();
  let value = serde_json::json!({ "body": ["Hello", "World"] });
  append_workflow_run_log(&db.pool, "run", Some(2), LogLevel::Info, &value)
    .await
    .unwrap();
  append_workflow_run_log(&db.pool, "other", None, LogLevel::Info, &value)
    .await
    .unwrap();
  append_workflow_run_log(&db.pool, "run", None, LogLevel::Error, &"failed".into())
    .await
    .unwrap();

  assert_eq!(
    run_log(&db.pool, "run", 0).await,
    (
      WorkflowRunStatus::Running,
      false,
      vec![
        (1, Some(2), LogLevel::Info, value),
        (2, None, LogLevel::Error, "failed".into()),
      ]
    )
  );
  assert_eq!(
    run_log(&db.pool, "run", 1).await.2,
    [(2, None, LogLevel::Error, "failed".into())]
  );
  assert_eq!(
    get_workflow_run(&db.pool, "missing", 0).await.unwrap(),
    None
  );
  db.remove().await;
}

#[tokio::test]
async fn parallel_appends_to_a_run_are_all_saved_and_numbered_without_gaps() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run", &workflow("a", "triage"))
    .await
    .unwrap();
  let mut appends = tokio::task::JoinSet::new();
  for node in 0..50 {
    let pool = db.pool.clone();
    appends.spawn(async move {
      append_workflow_run_log(&pool, "run", Some(node), LogLevel::Info, &"hi".into()).await?;
      append_workflow_run_node(&pool, "run", node).await
    });
  }
  for result in appends.join_all().await {
    result.unwrap();
  }

  let numbers: Vec<i64> = run_log(&db.pool, "run", 0)
    .await
    .2
    .iter()
    .map(|line| line.0)
    .collect();
  assert_eq!(numbers, (1..=50).collect::<Vec<i64>>());
  let nodes = list_workflow_run_nodes(&db.pool, "run").await.unwrap();
  assert_eq!(nodes.len(), 50);
  db.remove().await;
}

#[tokio::test]
async fn finishing_a_workflow_run_sets_its_status() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run", &workflow("a", "triage"))
    .await
    .unwrap();
  finish_workflow_run(&db.pool, "run", WorkflowRunStatus::Completed)
    .await
    .unwrap();

  assert_eq!(
    run_log(&db.pool, "run", 0).await,
    (WorkflowRunStatus::Completed, true, Vec::new())
  );
  db.remove().await;
}

#[tokio::test]
async fn saves_the_graph_a_workflow_run_started_with() {
  let db = TempDb::open().await;
  let original = workflow("a", "triage");
  insert_workflow_run(&db.pool, "run", &original)
    .await
    .unwrap();

  let (run, graph, _) = get_workflow_run(&db.pool, "run", 0).await.unwrap().unwrap();
  assert_eq!(run.workflow_name, Some("triage".to_owned()));
  assert_eq!(
    graph,
    Some(WorkflowRunGraph {
      nodes: original.nodes,
      links: original.links,
    })
  );
  db.remove().await;
}

#[tokio::test]
async fn lists_workflow_runs_most_recently_started_first() {
  let db = TempDb::open().await;
  for (id, started_at) in [("a", 1), ("c", 3), ("b", 2)] {
    insert_workflow_run(&db.pool, id, &workflow("a", "triage"))
      .await
      .unwrap();
    sqlx::query("UPDATE workflow_runs SET started_at = $1 WHERE id = $2")
      .bind(started_at)
      .bind(id)
      .execute(&db.pool)
      .await
      .unwrap();
  }
  finish_workflow_run(&db.pool, "b", WorkflowRunStatus::Failed)
    .await
    .unwrap();

  let mut runs = list_workflow_runs(&db.pool).await.unwrap();
  assert_eq!(
    runs.iter().map(|run| run.id.as_str()).collect::<Vec<_>>(),
    ["c", "b", "a"]
  );
  let finished = runs.remove(1);
  assert_eq!(finished.status, WorkflowRunStatus::Failed);
  assert_eq!(finished.workflow_id, "a");
  assert_eq!(finished.workflow_name, Some("triage".to_owned()));
  assert_eq!(finished.started_at, 2);
  assert!(finished.finished_at.is_some());
  assert_eq!(
    runs,
    [
      WorkflowRun {
        id: "c".to_owned(),
        workflow_id: "a".to_owned(),
        workflow_name: Some("triage".to_owned()),
        title: None,
        status: WorkflowRunStatus::Running,
        started_at: 3,
        finished_at: None,
      },
      WorkflowRun {
        id: "a".to_owned(),
        workflow_id: "a".to_owned(),
        workflow_name: Some("triage".to_owned()),
        title: None,
        status: WorkflowRunStatus::Running,
        started_at: 1,
        finished_at: None,
      },
    ]
  );
  db.remove().await;
}

#[tokio::test]
async fn fails_workflow_runs_interrupted_by_a_restart() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "interrupted", &workflow("a", "triage"))
    .await
    .unwrap();
  insert_workflow_run(&db.pool, "finished", &workflow("a", "triage"))
    .await
    .unwrap();
  insert_workflow_run(&db.pool, "finalizing", &workflow("a", "triage"))
    .await
    .unwrap();
  set_workflow_run_finalizing(&db.pool, "finalizing")
    .await
    .unwrap();
  append_workflow_run_log(
    &db.pool,
    "interrupted",
    Some(2),
    LogLevel::Info,
    &"hi".into(),
  )
  .await
  .unwrap();
  finish_workflow_run(&db.pool, "finished", WorkflowRunStatus::Completed)
    .await
    .unwrap();

  fail_interrupted_workflow_runs(&db.pool).await.unwrap();

  assert_eq!(
    run_log(&db.pool, "interrupted", 0).await,
    (
      WorkflowRunStatus::Failed,
      true,
      vec![
        (1, Some(2), LogLevel::Info, "hi".into()),
        (
          2,
          None,
          LogLevel::Error,
          "the server stopped during the run".into()
        ),
      ]
    )
  );
  assert_eq!(
    run_log(&db.pool, "finalizing", 0).await,
    (
      WorkflowRunStatus::Failed,
      true,
      vec![(
        1,
        None,
        LogLevel::Error,
        "the server stopped while finalizing".into()
      )]
    )
  );
  assert_eq!(
    run_log(&db.pool, "finished", 0).await,
    (WorkflowRunStatus::Completed, true, Vec::new())
  );
  db.remove().await;
}

#[tokio::test]
async fn deleting_a_workflow_removes_its_runs_and_their_logs() {
  let db = TempDb::open().await;
  for (run, id) in [("run-a", "a"), ("run-b", "b")] {
    insert_workflow_run(&db.pool, run, &workflow(id, "triage"))
      .await
      .unwrap();
    append_workflow_run_log(&db.pool, run, None, LogLevel::Info, &"hi".into())
      .await
      .unwrap();
  }

  delete_workflow_data(&db.pool, "a").await.unwrap();
  assert_eq!(get_workflow_run(&db.pool, "run-a", 0).await.unwrap(), None);
  assert_eq!(run_log(&db.pool, "run-b", 0).await.2.len(), 1);
  // A run saved again under a deleted run's id starts a fresh log.
  insert_workflow_run(&db.pool, "run-a", &workflow("a", "triage"))
    .await
    .unwrap();
  assert_eq!(run_log(&db.pool, "run-a", 0).await.2, []);
  db.remove().await;
}

#[tokio::test]
async fn lists_the_nodes_a_workflow_run_started_with_their_prompts_and_runs() {
  let db = TempDb::open().await;
  for (run, node) in [("run", 1), ("run", 3), ("other", 1), ("run", 3), ("run", 4)] {
    append_workflow_run_node(&db.pool, run, node).await.unwrap();
    if node == 3 {
      set_workflow_run_node_prompt(&db.pool, run, node, &format!("prompt-{node}-{run}"))
        .await
        .unwrap();
    }
  }
  set_workflow_run_node_prompt(&db.pool, "run", 3, "prompt-latest")
    .await
    .unwrap();

  set_workflow_run_node_started_run(&db.pool, "run", 4, "started-1")
    .await
    .unwrap();
  append_workflow_run_node(&db.pool, "run", 4).await.unwrap();
  set_workflow_run_node_started_run(&db.pool, "run", 4, "started-2")
    .await
    .unwrap();

  let node = |node_id, prompt_id: Option<&str>, started_run_id: Option<&str>| WorkflowRunNode {
    node_id,
    prompt_id: prompt_id.map(str::to_owned),
    started_run_id: started_run_id.map(str::to_owned),
  };
  assert_eq!(
    list_workflow_run_nodes(&db.pool, "run").await.unwrap(),
    [
      node(1, None, None),
      node(3, Some("prompt-3-run"), None),
      node(3, Some("prompt-latest"), None),
      node(4, None, Some("started-1")),
      node(4, None, Some("started-2")),
    ]
  );
  assert_eq!(
    list_workflow_run_nodes(&db.pool, "missing").await.unwrap(),
    []
  );
  db.remove().await;
}

#[tokio::test]
async fn deleting_a_workflow_run_deletes_its_prompt_runs() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run-a", &workflow("a", "triage"))
    .await
    .unwrap();
  let of_run_a = HashMap::from([("workflow_run_id".to_owned(), "run-a".to_owned())]);
  let of_run_b = HashMap::from([("workflow_run_id".to_owned(), "run-b".to_owned())]);
  for (id, metadata) in [("a", Some(&of_run_a)), ("b", Some(&of_run_b)), ("c", None)] {
    insert_prompt_run(
      &db.pool,
      &NewPromptRun {
        metadata,
        ..run(id, RunStatus::Completed, 1)
      },
    )
    .await
    .unwrap();
  }

  assert_eq!(
    get_prompt_run_workflow_run_id(&db.pool, "a").await.unwrap(),
    Some("run-a".to_owned())
  );
  assert_eq!(
    get_prompt_run_workflow_run_id(&db.pool, "c").await.unwrap(),
    None
  );
  assert_eq!(
    get_prompt_run_workflow_run_id(&db.pool, "b").await.unwrap(),
    None
  );
  assert_eq!(
    delete_workflow_run(&db.pool, "run-a").await.unwrap(),
    Some(vec!["a".to_owned()])
  );
  let left: Vec<String> = list_prompt_runs(&db.pool)
    .await
    .unwrap()
    .into_iter()
    .map(|run| run.id)
    .collect();
  assert_eq!(left, ["b", "c"]);
  db.remove().await;
}

#[tokio::test]
async fn deleting_a_workflow_run_removes_it_and_its_log_once() {
  let db = TempDb::open().await;
  for run in ["run-a", "run-b"] {
    insert_workflow_run(&db.pool, run, &workflow("a", "triage"))
      .await
      .unwrap();
    append_workflow_run_log(&db.pool, run, None, LogLevel::Info, &"hi".into())
      .await
      .unwrap();
    append_workflow_run_node(&db.pool, run, 1).await.unwrap();
  }

  assert_eq!(
    delete_workflow_run(&db.pool, "run-a").await.unwrap(),
    Some(vec![])
  );
  assert_eq!(
    list_workflow_run_nodes(&db.pool, "run-a").await.unwrap(),
    []
  );
  assert_eq!(
    list_workflow_run_nodes(&db.pool, "run-b")
      .await
      .unwrap()
      .len(),
    1
  );
  assert_eq!(delete_workflow_run(&db.pool, "run-a").await.unwrap(), None);
  assert_eq!(get_workflow_run(&db.pool, "run-a", 0).await.unwrap(), None);
  assert_eq!(run_log(&db.pool, "run-b", 0).await.2.len(), 1);
  insert_workflow_run(&db.pool, "run-a", &workflow("a", "triage"))
    .await
    .unwrap();
  assert_eq!(run_log(&db.pool, "run-a", 0).await.2, []);
  db.remove().await;
}

#[tokio::test]
async fn reads_and_writes_workflow_storage_items() {
  let db = TempDb::open().await;
  let item = async |db: &TempDb, workflow: &str, key: &str| {
    get_workflow_storage_item(&db.pool, workflow, key)
      .await
      .unwrap()
  };
  assert_eq!(item(&db, "a", "k").await, None);

  set_workflow_storage_item(&db.pool, "a", "k", "1")
    .await
    .unwrap();
  set_workflow_storage_item(&db.pool, "a", "k", "2")
    .await
    .unwrap();
  set_workflow_storage_item(&db.pool, "a", "j", "3")
    .await
    .unwrap();
  set_workflow_storage_item(&db.pool, "b", "k", "4")
    .await
    .unwrap();
  assert_eq!(item(&db, "a", "k").await.as_deref(), Some("2"));

  remove_workflow_storage_item(&db.pool, "a", "k")
    .await
    .unwrap();
  assert_eq!(item(&db, "a", "k").await, None);
  assert_eq!(item(&db, "a", "j").await.as_deref(), Some("3"));

  clear_workflow_storage(&db.pool, "a").await.unwrap();
  assert_eq!(item(&db, "a", "j").await, None);
  assert_eq!(item(&db, "b", "k").await.as_deref(), Some("4"));
  db.remove().await;
}

#[tokio::test]
async fn deleting_a_workflow_removes_only_its_storage() {
  let db = TempDb::open().await;
  for workflow in ["a", "b"] {
    set_workflow_storage_item(&db.pool, workflow, "key", workflow)
      .await
      .unwrap();
  }

  delete_workflow_data(&db.pool, "a").await.unwrap();
  assert_eq!(
    get_workflow_storage_item(&db.pool, "a", "key")
      .await
      .unwrap(),
    None
  );
  assert_eq!(
    get_workflow_storage_item(&db.pool, "b", "key")
      .await
      .unwrap()
      .as_deref(),
    Some("b")
  );
  db.remove().await;
}

#[tokio::test]
async fn deletes_prompt_runs_finished_before_a_time() {
  let db = TempDb::open().await;
  insert_prompt_run(&db.pool, &run("old", RunStatus::Completed, 100))
    .await
    .unwrap();
  insert_prompt_run(&db.pool, &run("new", RunStatus::Completed, 200))
    .await
    .unwrap();

  assert_eq!(
    delete_prompt_runs_finished_before(&db.pool, 150)
      .await
      .unwrap(),
    1
  );
  assert_eq!(
    list_prompt_runs(&db.pool).await.unwrap(),
    [summary("new", None, RunStatus::Completed, 200)]
  );
  db.remove().await;
}

#[tokio::test]
async fn deletes_workflow_runs_finished_before_a_time_with_their_logs() {
  let db = TempDb::open().await;
  for (id, finished_at) in [("old", Some(100)), ("new", Some(200)), ("running", None)] {
    insert_workflow_run(&db.pool, id, &workflow("a", "triage"))
      .await
      .unwrap();
    append_workflow_run_log(&db.pool, id, None, LogLevel::Info, &"hi".into())
      .await
      .unwrap();
    sqlx::query("UPDATE workflow_runs SET finished_at = $1 WHERE id = $2")
      .bind(finished_at)
      .bind(id)
      .execute(&db.pool)
      .await
      .unwrap();
  }

  assert_eq!(
    delete_workflow_runs_finished_before(&db.pool, 150)
      .await
      .unwrap(),
    1
  );
  assert_eq!(get_workflow_run(&db.pool, "old", 0).await.unwrap(), None);
  assert_eq!(run_log(&db.pool, "new", 0).await.2.len(), 1);
  assert_eq!(run_log(&db.pool, "running", 0).await.2.len(), 1);
  insert_workflow_run(&db.pool, "old", &workflow("a", "triage"))
    .await
    .unwrap();
  assert_eq!(run_log(&db.pool, "old", 0).await.2, []);
  db.remove().await;
}

#[tokio::test]
async fn verifies_only_the_hashed_password() {
  let hash = hash_password("secret").await.unwrap();
  assert!(verify_password(&hash, "secret").await.unwrap());
  assert!(!verify_password(&hash, "Secret").await.unwrap());
  assert!(matches!(
    verify_password("not a hash", "secret").await,
    Err(RepositoryError::InvalidPasswordHash)
  ));
}

#[tokio::test]
async fn saves_changes_and_deletes_users() {
  let db = TempDb::open().await;
  let alice = insert_user(&db.pool, "alice", "a-pass", Role::Read)
    .await
    .unwrap();
  let bob = insert_user(&db.pool, "bob", "b-pass", Role::Admin)
    .await
    .unwrap();
  assert!(matches!(
    insert_user(&db.pool, "alice", "other", Role::Write).await,
    Err(RepositoryError::UsernameTaken(name)) if name == "alice"
  ));
  assert_eq!(
    list_users(&db.pool).await.unwrap(),
    vec![alice.clone(), bob.clone()]
  );

  assert_eq!(
    get_user_by_credentials(&db.pool, "alice", "a-pass")
      .await
      .unwrap(),
    Some(alice.clone())
  );
  assert_eq!(
    get_user_by_credentials(&db.pool, "alice", "b-pass")
      .await
      .unwrap(),
    None
  );
  assert_eq!(
    get_user_by_credentials(&db.pool, "carol", "a-pass")
      .await
      .unwrap(),
    None
  );

  let changes = UserChanges {
    username: Some("alicia"),
    password: Some("new-pass"),
    role: Some(Role::Write),
  };
  let alicia = User {
    id: alice.id.clone(),
    username: "alicia".to_owned(),
    role: Role::Write,
  };
  assert_eq!(
    update_user(&db.pool, &alice.id, changes).await.unwrap(),
    Some(alicia.clone())
  );
  assert_eq!(
    get_user_by_credentials(&db.pool, "alicia", "new-pass")
      .await
      .unwrap(),
    Some(alicia)
  );
  let rename = UserChanges {
    username: Some("bob"),
    ..UserChanges::default()
  };
  assert!(matches!(
    update_user(&db.pool, &alice.id, rename).await,
    Err(RepositoryError::UsernameTaken(name)) if name == "bob"
  ));
  assert_eq!(
    update_user(&db.pool, "missing", UserChanges::default())
      .await
      .unwrap(),
    None
  );

  assert!(delete_user(&db.pool, &alice.id).await.unwrap());
  assert!(!delete_user(&db.pool, &alice.id).await.unwrap());
  assert_eq!(get_user(&db.pool, &alice.id).await.unwrap(), None);
  assert_eq!(list_users(&db.pool).await.unwrap(), vec![bob]);
  db.remove().await;
}

#[tokio::test]
async fn resolves_sessions_to_their_owner_until_they_are_ended() {
  let db = TempDb::open().await;
  let alice = insert_user(&db.pool, "alice", "a-pass", Role::Read)
    .await
    .unwrap();
  let root = create_session(&db.pool, None).await.unwrap();
  let first = create_session(&db.pool, Some(&alice.id)).await.unwrap();
  let second = create_session(&db.pool, Some(&alice.id)).await.unwrap();

  assert_eq!(
    get_session(&db.pool, &root).await.unwrap(),
    Some(SessionOwner::Root)
  );
  assert_eq!(
    get_session(&db.pool, &first).await.unwrap(),
    Some(SessionOwner::User(alice.clone()))
  );
  assert_eq!(get_session(&db.pool, "unknown").await.unwrap(), None);

  delete_user_sessions(&db.pool, &alice.id, Some(&first))
    .await
    .unwrap();
  assert!(get_session(&db.pool, &first).await.unwrap().is_some());
  assert_eq!(get_session(&db.pool, &second).await.unwrap(), None);

  delete_user(&db.pool, &alice.id).await.unwrap();
  assert_eq!(get_session(&db.pool, &first).await.unwrap(), None);
  assert_eq!(
    get_session(&db.pool, &root).await.unwrap(),
    Some(SessionOwner::Root)
  );

  delete_session(&db.pool, &root).await.unwrap();
  assert_eq!(get_session(&db.pool, &root).await.unwrap(), None);
  db.remove().await;
}

#[tokio::test]
async fn resolves_api_tokens_to_their_owner_until_they_are_deleted() {
  let db = TempDb::open().await;
  let alice = insert_user(&db.pool, "alice", "a-pass", Role::Read)
    .await
    .unwrap();
  let (root_token, root_secret) = create_api_token(&db.pool, None, "root ci").await.unwrap();
  let (first, first_secret) = create_api_token(&db.pool, Some(&alice.id), "first")
    .await
    .unwrap();
  let (mut second, second_secret) = create_api_token(&db.pool, Some(&alice.id), "second")
    .await
    .unwrap();
  second.created_at = first.created_at + 1;
  sqlx::query("UPDATE api_tokens SET created_at = $1 WHERE id = $2")
    .bind(second.created_at)
    .bind(&second.id)
    .execute(&db.pool)
    .await
    .unwrap();

  assert!(first_secret.starts_with("spark_"));
  assert_ne!(first_secret, second_secret);
  assert_eq!(
    get_api_token_owner(&db.pool, &root_secret).await.unwrap(),
    Some(SessionOwner::Root)
  );
  assert_eq!(
    get_api_token_owner(&db.pool, &first_secret).await.unwrap(),
    Some(SessionOwner::User(alice.clone()))
  );
  assert_eq!(
    get_api_token_owner(&db.pool, "unknown").await.unwrap(),
    None
  );

  assert_eq!(
    list_api_tokens(&db.pool, Some(&alice.id)).await.unwrap(),
    vec![second, first.clone()]
  );
  assert_eq!(
    list_api_tokens(&db.pool, None).await.unwrap(),
    vec![root_token.clone()]
  );
  assert_eq!(first.name, "first");

  assert!(!delete_api_token(&db.pool, None, &first.id).await.unwrap());
  assert!(
    delete_api_token(&db.pool, Some(&alice.id), &first.id)
      .await
      .unwrap()
  );
  assert_eq!(
    get_api_token_owner(&db.pool, &first_secret).await.unwrap(),
    None
  );
  assert!(
    !delete_api_token(&db.pool, Some(&alice.id), &first.id)
      .await
      .unwrap()
  );

  delete_user(&db.pool, &alice.id).await.unwrap();
  assert_eq!(
    get_api_token_owner(&db.pool, &second_secret).await.unwrap(),
    None
  );
  assert_eq!(
    list_api_tokens(&db.pool, None).await.unwrap(),
    vec![root_token]
  );
  db.remove().await;
}

/// Later than any workflow run inserted while the tests run.
const FUTURE: i64 = 4_000_000_000_000;

const ANY: TaskFilter<'static> = TaskFilter {
  statuses: &[],
  metadata: &[],
};

async fn insert_prompt(
  db: &TempDb,
  id: &str,
  status: RunStatus,
  started_at: i64,
  metadata: Option<&HashMap<String, String>>,
) {
  insert_prompt_run(
    &db.pool,
    &NewPromptRun {
      metadata,
      ..run(id, status, started_at)
    },
  )
  .await
  .unwrap();
}

fn of_run(workflow_run_id: &str) -> HashMap<String, String> {
  HashMap::from([("workflow_run_id".to_owned(), workflow_run_id.to_owned())])
}

fn running_prompt(
  id: &str,
  started_at: i64,
  metadata: Option<HashMap<String, String>>,
) -> RunningPrompt {
  RunningPrompt {
    id: id.to_owned(),
    title: None,
    harness: "claude".to_owned(),
    model: None,
    thinking_level: None,
    system_prompt: None,
    system_prompt_try_replace: false,
    prompt: "hi".to_owned(),
    metadata,
    concurrency_key: None,
    started_at,
  }
}

fn ids(page: &TaskPage) -> Vec<&str> {
  page.tasks.iter().map(|task| task.id.as_str()).collect()
}

#[tokio::test]
async fn pages_tasks_with_running_prompts_merged_in() {
  let db = TempDb::open().await;
  for (id, started_at) in [("a", FUTURE + 5), ("c", FUTURE + 3), ("e", FUTURE + 1)] {
    insert_prompt(&db, id, RunStatus::Completed, started_at, None).await;
  }
  let running = || {
    vec![
      running_prompt("b", FUTURE + 4, None),
      running_prompt("d", FUTURE + 2, None),
    ]
  };

  let page = list_tasks(&db.pool, &ANY, running(), Some(2), 1)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["b", "c"]);
  assert_eq!(page.total, 5);
  let page = list_tasks(&db.pool, &ANY, running(), Some(2), 3)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["d", "e"]);
  let page = list_tasks(&db.pool, &ANY, running(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["a", "b", "c", "d", "e"]);
  let page = list_tasks(&db.pool, &ANY, running(), Some(2), 9)
    .await
    .unwrap();
  assert_eq!(ids(&page), Vec::<&str>::new());
  assert_eq!(page.total, 5);
  db.remove().await;
}

#[tokio::test]
async fn lists_a_prompt_both_saved_and_running_once() {
  let db = TempDb::open().await;
  insert_prompt(&db, "a", RunStatus::Completed, 1, None).await;

  let page = list_tasks(&db.pool, &ANY, vec![running_prompt("a", 1, None)], None, 0)
    .await
    .unwrap();
  assert_eq!(page.tasks.len(), 1);
  assert_eq!(page.tasks[0].status, TaskStatus::Completed);
  assert_eq!(page.total, 1);
  db.remove().await;
}

#[tokio::test]
async fn titles_a_workflow_run_with_its_title_over_the_workflow_name() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run", &workflow("a", "triage"))
    .await
    .unwrap();
  let page = list_tasks(&db.pool, &ANY, Vec::new(), None, 0)
    .await
    .unwrap();
  assert_eq!(page.tasks[0].title.as_deref(), Some("triage"));

  set_workflow_run_title(&db.pool, "run", "Issue #42")
    .await
    .unwrap();

  let page = list_tasks(&db.pool, &ANY, Vec::new(), None, 0)
    .await
    .unwrap();
  assert_eq!(page.tasks[0].title.as_deref(), Some("Issue #42"));
  let (run, _, _) = get_workflow_run(&db.pool, "run", 0).await.unwrap().unwrap();
  assert_eq!(run.title.as_deref(), Some("Issue #42"));
  assert_eq!(run.workflow_name.as_deref(), Some("triage"));
  db.remove().await;
}

#[tokio::test]
async fn nests_prompts_under_their_workflow_run_and_filters_top_level_tasks_only() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run", &workflow("a", "triage"))
    .await
    .unwrap();
  finish_workflow_run(&db.pool, "run", WorkflowRunStatus::Cancelled)
    .await
    .unwrap();
  insert_prompt(
    &db,
    "child-2",
    RunStatus::Completed,
    2,
    Some(&of_run("run")),
  )
  .await;
  insert_prompt(&db, "child-1", RunStatus::Failed, 1, Some(&of_run("run"))).await;
  insert_prompt(
    &db,
    "orphan",
    RunStatus::Failed,
    1,
    Some(&of_run("deleted")),
  )
  .await;
  let running = || vec![running_prompt("child-3", 3, Some(of_run("run")))];

  let page = list_tasks(&db.pool, &ANY, running(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["run", "orphan"]);
  let run = &page.tasks[0];
  assert_eq!(run.kind, TaskKind::WorkflowRun);
  assert_eq!(run.title.as_deref(), Some("triage"));
  assert_eq!(run.status, TaskStatus::Aborted);
  let children: Vec<&str> = run.children.iter().map(|task| task.id.as_str()).collect();
  assert_eq!(children, ["child-1", "child-2", "child-3"]);

  let aborted = TaskFilter {
    statuses: &[TaskStatus::Aborted],
    metadata: &[],
  };
  let page = list_tasks(&db.pool, &aborted, running(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["run"]);
  assert_eq!(page.tasks[0].children.len(), 3);

  let failed = TaskFilter {
    statuses: &[TaskStatus::Failed],
    metadata: &[],
  };
  let page = list_tasks(&db.pool, &failed, running(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["orphan"]);
  assert_eq!(page.total, 1);
  db.remove().await;
}

#[tokio::test]
async fn lists_finalizing_runs_as_finalizing_under_the_running_filter() {
  let db = TempDb::open().await;
  for id in ["finalizing", "done"] {
    insert_workflow_run(&db.pool, id, &workflow("a", "triage"))
      .await
      .unwrap();
  }
  set_workflow_run_finalizing(&db.pool, "finalizing")
    .await
    .unwrap();
  finish_workflow_run(&db.pool, "done", WorkflowRunStatus::Completed)
    .await
    .unwrap();

  let in_progress = TaskFilter {
    statuses: &[TaskStatus::Running],
    metadata: &[],
  };
  let page = list_tasks(&db.pool, &in_progress, Vec::new(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["finalizing"]);
  assert_eq!(page.tasks[0].status, TaskStatus::Finalizing);
  db.remove().await;
}

#[tokio::test]
async fn filters_by_metadata_and_running_status() {
  let db = TempDb::open().await;
  insert_workflow_run(&db.pool, "run", &workflow("a", "triage"))
    .await
    .unwrap();
  let cron = HashMap::from([("source".to_owned(), "cron".to_owned())]);
  insert_prompt(
    &db,
    "saved-cron",
    RunStatus::Completed,
    FUTURE + 2,
    Some(&cron),
  )
  .await;
  insert_prompt(&db, "saved", RunStatus::Completed, FUTURE + 1, None).await;
  let running = || {
    vec![
      running_prompt("running-cron", FUTURE + 3, Some(cron.clone())),
      running_prompt("running", FUTURE + 4, None),
    ]
  };

  let by_source = TaskFilter {
    statuses: &[],
    metadata: &[("source", "cron")],
  };
  let page = list_tasks(&db.pool, &by_source, running(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["running-cron", "saved-cron"]);
  assert_eq!(page.total, 2);

  let in_progress = TaskFilter {
    statuses: &[TaskStatus::Running],
    metadata: &[],
  };
  let page = list_tasks(&db.pool, &in_progress, running(), None, 0)
    .await
    .unwrap();
  assert_eq!(ids(&page), ["running", "running-cron", "run"]);
  assert_eq!(
    page.tasks[0],
    Task {
      id: "running".to_owned(),
      kind: TaskKind::Prompt,
      title: Some("hi".to_owned()),
      status: TaskStatus::Running,
      started_at: FUTURE + 4,
      finished_at: None,
      children: Vec::new(),
    }
  );
  db.remove().await;
}
