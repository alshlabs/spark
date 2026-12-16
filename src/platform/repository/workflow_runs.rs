use sqlx::AnyPool;
use sqlx::Row;
use sqlx::any::AnyRow;

use super::RepositoryError;
use super::decode_node_id;
use super::now_millis;
use super::workflows::encode;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowLink;
use crate::platform::workflow_files::WorkflowNode;

/// A run of a workflow, saved when it starts. Times are milliseconds since the Unix epoch.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct WorkflowRun {
  pub id: String,
  pub workflow_id: String,
  /// `None` for runs saved before the name was recorded.
  pub workflow_name: Option<String>,
  /// Set by the run's `session.setTitle`; `None` until then.
  pub title: Option<String>,
  pub status: WorkflowRunStatus,
  pub started_at: i64,
  pub finished_at: Option<i64>,
}

/// The nodes and links a workflow run started with.
#[derive(Debug, PartialEq)]
pub struct WorkflowRunGraph {
  pub nodes: Vec<WorkflowNode>,
  pub links: Vec<WorkflowLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
/// Whether a workflow run is going on, and how it ended. A run fails when any of its steps does,
/// and is cancelled when a later run of the same workflow with the same concurrency key replaced
/// it.
pub enum WorkflowRunStatus {
  Running,
  /// The run's nodes have stopped and its hooks are running. It ends with the status its nodes
  /// ended with.
  Finalizing,
  Completed,
  Failed,
  Cancelled,
}

/// A line of a workflow run's log. Lines are numbered from 1 by `seq` in the order they were
/// written. Times are milliseconds since the Unix epoch.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct WorkflowRunLog {
  pub seq: i64,
  /// The node the line is about, if any.
  pub node_id: Option<u64>,
  pub level: LogLevel,
  pub value: serde_json::Value,
  pub logged_at: i64,
}

/// A node a workflow run started, in the order it started them.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[allow(clippy::struct_field_names)]
pub struct WorkflowRunNode {
  pub node_id: u64,
  /// The prompt the node started, for Agent Harness nodes that got as far as starting one.
  pub prompt_id: Option<String>,
  /// The workflow run the node started, for Start Workflow nodes that got as far as starting one.
  pub started_run_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
/// `Info` lines come from Debug/Log nodes, `Error` lines from what went wrong in the run.
pub enum LogLevel {
  Info,
  Error,
}

pub(super) async fn migrate(pool: &AnyPool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS workflow_runs (
      id TEXT PRIMARY KEY NOT NULL,
      workflow_id TEXT NOT NULL,
      status TEXT NOT NULL,
      started_at BIGINT NOT NULL,
      finished_at BIGINT,
      workflow_name TEXT,
      nodes TEXT,
      links TEXT,
      title TEXT
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;

  sqlx::query(
    "CREATE TABLE IF NOT EXISTS workflow_run_logs (
      workflow_run_id TEXT NOT NULL,
      seq BIGINT NOT NULL,
      node_id BIGINT,
      level TEXT NOT NULL,
      value TEXT NOT NULL,
      logged_at BIGINT NOT NULL,
      PRIMARY KEY (workflow_run_id, seq)
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;

  sqlx::query(
    "CREATE TABLE IF NOT EXISTS workflow_run_nodes (
      workflow_run_id TEXT NOT NULL,
      seq BIGINT NOT NULL,
      node_id BIGINT NOT NULL,
      prompt_id TEXT,
      PRIMARY KEY (workflow_run_id, seq)
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;

  sqlx::query(
    "CREATE TABLE IF NOT EXISTS workflow_run_starts (
      workflow_run_id TEXT NOT NULL,
      seq BIGINT NOT NULL,
      started_run_id TEXT NOT NULL,
      PRIMARY KEY (workflow_run_id, seq)
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

/// Saves run `id` of `workflow` as running, started now, with the name, nodes and links it ran.
pub async fn insert_workflow_run(
  pool: &AnyPool,
  id: &str,
  workflow: &Workflow,
) -> Result<(), RepositoryError> {
  let (nodes, links) = encode(workflow)?;
  sqlx::query(
    "INSERT INTO workflow_runs (id, workflow_id, workflow_name, nodes, links, status, started_at)
    VALUES ($1, $2, $3, $4, $5, 'running', $6)",
  )
  .bind(id)
  .bind(&workflow.id)
  .bind(&workflow.name)
  .bind(nodes)
  .bind(links)
  .bind(now_millis()?)
  .execute(pool)
  .await
  .map_err(RepositoryError::InsertWorkflowRun)?;
  Ok(())
}

/// Makes appends to run `id` wait for each other until `transaction` ends, so that no two of them
/// read the same last `seq`.
async fn lock_run(
  transaction: &mut sqlx::AnyConnection,
  id: &str,
) -> Result<(), sqlx::Error> {
  // Changes nothing, but holds the row's lock. `SELECT ... FOR UPDATE` is not valid in SQLite.
  sqlx::query("UPDATE workflow_runs SET status = status WHERE id = $1")
    .bind(id)
    .execute(transaction)
    .await?;
  Ok(())
}

/// Adds a line after the last one of run `workflow_run_id`'s log.
pub async fn append_workflow_run_log(
  pool: &AnyPool,
  workflow_run_id: &str,
  node_id: Option<u64>,
  level: LogLevel,
  value: &serde_json::Value,
) -> Result<(), RepositoryError> {
  let node_id = node_id
    .map(|id| i64::try_from(id).map_err(|_| RepositoryError::NodeIdTooLarge(id)))
    .transpose()?;
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::AppendWorkflowRunLog)?;
  lock_run(&mut transaction, workflow_run_id)
    .await
    .map_err(RepositoryError::AppendWorkflowRunLog)?;
  sqlx::query(
    "INSERT INTO workflow_run_logs (workflow_run_id, seq, node_id, level, value, logged_at)
    SELECT $1, COALESCE(MAX(seq), 0) + 1, $2, $3, $4, $5
    FROM workflow_run_logs WHERE workflow_run_id = $1",
  )
  .bind(workflow_run_id)
  .bind(node_id)
  .bind(level_as_str(level))
  .bind(value.to_string())
  .bind(now_millis()?)
  .execute(&mut *transaction)
  .await
  .map_err(RepositoryError::AppendWorkflowRunLog)?;
  transaction
    .commit()
    .await
    .map_err(RepositoryError::AppendWorkflowRunLog)
}

/// Records that run `workflow_run_id` started node `node_id`, after the nodes it started before.
pub async fn append_workflow_run_node(
  pool: &AnyPool,
  workflow_run_id: &str,
  node_id: u64,
) -> Result<(), RepositoryError> {
  let node_id = i64::try_from(node_id).map_err(|_| RepositoryError::NodeIdTooLarge(node_id))?;
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::SaveWorkflowRunNode)?;
  lock_run(&mut transaction, workflow_run_id)
    .await
    .map_err(RepositoryError::SaveWorkflowRunNode)?;
  sqlx::query(
    "INSERT INTO workflow_run_nodes (workflow_run_id, seq, node_id)
    SELECT $1, COALESCE(MAX(seq), 0) + 1, $2 FROM workflow_run_nodes WHERE workflow_run_id = $1",
  )
  .bind(workflow_run_id)
  .bind(node_id)
  .execute(&mut *transaction)
  .await
  .map_err(RepositoryError::SaveWorkflowRunNode)?;
  transaction
    .commit()
    .await
    .map_err(RepositoryError::SaveWorkflowRunNode)
}

/// Records that the latest start of node `node_id` in run `workflow_run_id` started prompt
/// `prompt_id`.
pub async fn set_workflow_run_node_prompt(
  pool: &AnyPool,
  workflow_run_id: &str,
  node_id: u64,
  prompt_id: &str,
) -> Result<(), RepositoryError> {
  let node_id = i64::try_from(node_id).map_err(|_| RepositoryError::NodeIdTooLarge(node_id))?;
  sqlx::query(
    "UPDATE workflow_run_nodes SET prompt_id = $1
    WHERE workflow_run_id = $2 AND seq = (
      SELECT MAX(seq) FROM workflow_run_nodes WHERE workflow_run_id = $2 AND node_id = $3
    )",
  )
  .bind(prompt_id)
  .bind(workflow_run_id)
  .bind(node_id)
  .execute(pool)
  .await
  .map_err(RepositoryError::SaveWorkflowRunNode)?;
  Ok(())
}

/// Records that the latest start of node `node_id` in run `workflow_run_id` started workflow run
/// `started_run_id`.
pub async fn set_workflow_run_node_started_run(
  pool: &AnyPool,
  workflow_run_id: &str,
  node_id: u64,
  started_run_id: &str,
) -> Result<(), RepositoryError> {
  let node_id = i64::try_from(node_id).map_err(|_| RepositoryError::NodeIdTooLarge(node_id))?;
  sqlx::query(
    "INSERT INTO workflow_run_starts (workflow_run_id, seq, started_run_id)
    SELECT workflow_run_id, seq, $1 FROM workflow_run_nodes
    WHERE workflow_run_id = $2 AND node_id = $3 ORDER BY seq DESC LIMIT 1",
  )
  .bind(started_run_id)
  .bind(workflow_run_id)
  .bind(node_id)
  .execute(pool)
  .await
  .map_err(RepositoryError::SaveWorkflowRunNode)?;
  Ok(())
}

/// The nodes run `workflow_run_id` started, in the order it started them.
pub async fn list_workflow_run_nodes(
  pool: &AnyPool,
  workflow_run_id: &str,
) -> Result<Vec<WorkflowRunNode>, RepositoryError> {
  let rows = sqlx::query(
    "SELECT node_id, prompt_id, started_run_id FROM workflow_run_nodes
    LEFT JOIN workflow_run_starts USING (workflow_run_id, seq)
    WHERE workflow_run_id = $1 ORDER BY seq",
  )
  .bind(workflow_run_id)
  .fetch_all(pool)
  .await
  .map_err(RepositoryError::ListWorkflowRunNodes)?;
  let mut nodes = Vec::with_capacity(rows.len());
  for row in &rows {
    let node_id = row
      .try_get("node_id")
      .map_err(RepositoryError::ListWorkflowRunNodes)?;
    nodes.push(WorkflowRunNode {
      node_id: decode_node_id(node_id)?,
      prompt_id: row
        .try_get("prompt_id")
        .map_err(RepositoryError::ListWorkflowRunNodes)?,
      started_run_id: row
        .try_get("started_run_id")
        .map_err(RepositoryError::ListWorkflowRunNodes)?,
    });
  }
  Ok(nodes)
}

/// Sets run `id`'s status and finishes it now.
pub async fn finish_workflow_run(
  pool: &AnyPool,
  id: &str,
  status: WorkflowRunStatus,
) -> Result<(), RepositoryError> {
  sqlx::query("UPDATE workflow_runs SET status = $1, finished_at = $2 WHERE id = $3")
    .bind(status_as_str(status))
    .bind(now_millis()?)
    .bind(id)
    .execute(pool)
    .await
    .map_err(RepositoryError::FinishWorkflowRun)?;
  Ok(())
}

/// Marks run `id` as finalizing, while its hooks run.
pub async fn set_workflow_run_finalizing(
  pool: &AnyPool,
  id: &str,
) -> Result<(), RepositoryError> {
  sqlx::query("UPDATE workflow_runs SET status = 'finalizing' WHERE id = $1")
    .bind(id)
    .execute(pool)
    .await
    .map_err(RepositoryError::FinishWorkflowRun)?;
  Ok(())
}

/// Sets run `id`'s title, which replaces the workflow's name where the run is listed.
pub async fn set_workflow_run_title(
  pool: &AnyPool,
  id: &str,
  title: &str,
) -> Result<(), RepositoryError> {
  sqlx::query("UPDATE workflow_runs SET title = $1 WHERE id = $2")
    .bind(title)
    .bind(id)
    .execute(pool)
    .await
    .map_err(RepositoryError::SetWorkflowRunTitle)?;
  Ok(())
}

/// Deletes run `id`, its log, its nodes and the saved prompt runs whose `workflow_run_id` metadata
/// names it. Returns the ids of those prompt runs, or `None` if the run was not saved.
pub async fn delete_workflow_run(
  pool: &AnyPool,
  id: &str,
) -> Result<Option<Vec<String>>, RepositoryError> {
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::DeleteWorkflowRun)?;
  let prompt_run_ids: Vec<String> = sqlx::query_scalar(
    "DELETE FROM prompt_runs WHERE id IN (
      SELECT prompt_run_id FROM prompt_run_metadata WHERE key = 'workflow_run_id' AND value = $1
    ) RETURNING id",
  )
  .bind(id)
  .fetch_all(&mut *transaction)
  .await
  .map_err(RepositoryError::DeleteWorkflowRun)?;
  for sql in [
    "DELETE FROM workflow_run_logs WHERE workflow_run_id = $1",
    "DELETE FROM workflow_run_nodes WHERE workflow_run_id = $1",
    "DELETE FROM workflow_run_starts WHERE workflow_run_id = $1",
  ] {
    sqlx::query(sql)
      .bind(id)
      .execute(&mut *transaction)
      .await
      .map_err(RepositoryError::DeleteWorkflowRun)?;
  }
  let result = sqlx::query("DELETE FROM workflow_runs WHERE id = $1")
    .bind(id)
    .execute(&mut *transaction)
    .await
    .map_err(RepositoryError::DeleteWorkflowRun)?;
  transaction
    .commit()
    .await
    .map_err(RepositoryError::DeleteWorkflowRun)?;
  Ok((result.rows_affected() > 0).then_some(prompt_run_ids))
}

/// Deletes every run that finished before `before`, in milliseconds since the Unix epoch, and
/// their logs. Returns how many runs were deleted.
pub async fn delete_workflow_runs_finished_before(
  pool: &AnyPool,
  before: i64,
) -> Result<u64, RepositoryError> {
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::ExpireWorkflowRuns)?;
  for sql in [
    "DELETE FROM workflow_run_logs WHERE workflow_run_id IN
    (SELECT id FROM workflow_runs WHERE finished_at < $1)",
    "DELETE FROM workflow_run_nodes WHERE workflow_run_id IN
    (SELECT id FROM workflow_runs WHERE finished_at < $1)",
    "DELETE FROM workflow_run_starts WHERE workflow_run_id IN
    (SELECT id FROM workflow_runs WHERE finished_at < $1)",
  ] {
    sqlx::query(sql)
      .bind(before)
      .execute(&mut *transaction)
      .await
      .map_err(RepositoryError::ExpireWorkflowRuns)?;
  }
  let result = sqlx::query("DELETE FROM workflow_runs WHERE finished_at < $1")
    .bind(before)
    .execute(&mut *transaction)
    .await
    .map_err(RepositoryError::ExpireWorkflowRuns)?;
  transaction
    .commit()
    .await
    .map_err(RepositoryError::ExpireWorkflowRuns)?;
  Ok(result.rows_affected())
}

/// Run `id` with the graph it started with and the lines of its log after `after_seq`, in order, or
/// `None` if it is not saved.
pub async fn get_workflow_run(
  pool: &AnyPool,
  id: &str,
  after_seq: i64,
) -> Result<Option<(WorkflowRun, Option<WorkflowRunGraph>, Vec<WorkflowRunLog>)>, RepositoryError> {
  let Some(row) = sqlx::query(
    "SELECT id, workflow_id, workflow_name, title, nodes, links, status, started_at, finished_at
    FROM workflow_runs WHERE id = $1",
  )
  .bind(id)
  .fetch_optional(pool)
  .await
  .map_err(RepositoryError::GetWorkflowRun)?
  else {
    return Ok(None);
  };
  let run = run_from_row(&row, RepositoryError::GetWorkflowRun)?;
  let nodes: Option<String> = row
    .try_get("nodes")
    .map_err(RepositoryError::GetWorkflowRun)?;
  let links: Option<String> = row
    .try_get("links")
    .map_err(RepositoryError::GetWorkflowRun)?;
  let graph = match (nodes, links) {
    (Some(nodes), Some(links)) => Some(WorkflowRunGraph {
      nodes: serde_json::from_str(&nodes).map_err(RepositoryError::DecodeWorkflow)?,
      links: serde_json::from_str(&links).map_err(RepositoryError::DecodeWorkflow)?,
    }),
    _ => None,
  };

  let rows = sqlx::query(
    "SELECT seq, node_id, level, value, logged_at FROM workflow_run_logs
    WHERE workflow_run_id = $1 AND seq > $2 ORDER BY seq",
  )
  .bind(id)
  .bind(after_seq)
  .fetch_all(pool)
  .await
  .map_err(RepositoryError::GetWorkflowRun)?;
  let mut logs = Vec::with_capacity(rows.len());
  for row in &rows {
    logs.push(log_from_row(id, row)?);
  }
  Ok(Some((run, graph, logs)))
}

/// Every saved workflow run, most recently started first.
pub async fn list_workflow_runs(pool: &AnyPool) -> Result<Vec<WorkflowRun>, RepositoryError> {
  let rows = sqlx::query(
    "SELECT id, workflow_id, workflow_name, title, status, started_at, finished_at FROM workflow_runs
    ORDER BY started_at DESC, id",
  )
  .fetch_all(pool)
  .await
  .map_err(RepositoryError::ListWorkflowRuns)?;
  let mut runs = Vec::with_capacity(rows.len());
  for row in &rows {
    runs.push(run_from_row(row, RepositoryError::ListWorkflowRuns)?);
  }
  Ok(runs)
}

/// Fails every run still saved as running or finalizing, adding a line to its log saying why. Their progress is
/// held in memory, so none of them goes on once the server restarts.
pub async fn fail_interrupted_workflow_runs(pool: &AnyPool) -> Result<(), RepositoryError> {
  let now = now_millis()?;
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::FailInterruptedWorkflowRuns)?;
  sqlx::query(
    "INSERT INTO workflow_run_logs (workflow_run_id, seq, node_id, level, value, logged_at)
    SELECT id,
      COALESCE((SELECT MAX(seq) FROM workflow_run_logs WHERE workflow_run_id = workflow_runs.id), 0) + 1,
      NULL, 'error',
      CASE status WHEN 'finalizing' THEN '\"the server stopped while finalizing\"'
        ELSE '\"the server stopped during the run\"' END,
      $1
    FROM workflow_runs WHERE status IN ('running', 'finalizing')",
  )
  .bind(now)
  .execute(&mut *transaction)
  .await
  .map_err(RepositoryError::FailInterruptedWorkflowRuns)?;
  sqlx::query(
    "UPDATE workflow_runs
    SET status = 'failed', finished_at = $1
    WHERE status IN ('running', 'finalizing')",
  )
  .bind(now)
  .execute(&mut *transaction)
  .await
  .map_err(RepositoryError::FailInterruptedWorkflowRuns)?;
  transaction
    .commit()
    .await
    .map_err(RepositoryError::FailInterruptedWorkflowRuns)
}

fn run_from_row(
  row: &AnyRow,
  query_error: fn(sqlx::Error) -> RepositoryError,
) -> Result<WorkflowRun, RepositoryError> {
  let id: String = row.try_get("id").map_err(query_error)?;
  let status: String = row.try_get("status").map_err(query_error)?;
  let Some(status) = parse_status(&status) else {
    return Err(RepositoryError::UnknownWorkflowRunStatus { id, status });
  };
  Ok(WorkflowRun {
    id,
    workflow_id: row.try_get("workflow_id").map_err(query_error)?,
    workflow_name: row.try_get("workflow_name").map_err(query_error)?,
    title: row.try_get("title").map_err(query_error)?,
    status,
    started_at: row.try_get("started_at").map_err(query_error)?,
    finished_at: row.try_get("finished_at").map_err(query_error)?,
  })
}

fn log_from_row(
  workflow_run_id: &str,
  row: &AnyRow,
) -> Result<WorkflowRunLog, RepositoryError> {
  let level: String = row
    .try_get("level")
    .map_err(RepositoryError::GetWorkflowRun)?;
  let level = match level.as_str() {
    "info" => LogLevel::Info,
    "error" => LogLevel::Error,
    _ => {
      return Err(RepositoryError::UnknownLogLevel {
        id: workflow_run_id.to_owned(),
        level,
      });
    }
  };
  let value: String = row
    .try_get("value")
    .map_err(RepositoryError::GetWorkflowRun)?;
  let node_id: Option<i64> = row
    .try_get("node_id")
    .map_err(RepositoryError::GetWorkflowRun)?;
  Ok(WorkflowRunLog {
    seq: row
      .try_get("seq")
      .map_err(RepositoryError::GetWorkflowRun)?,
    node_id: node_id.map(decode_node_id).transpose()?,
    level,
    value: serde_json::from_str(&value).map_err(RepositoryError::DecodeLogValue)?,
    logged_at: row
      .try_get("logged_at")
      .map_err(RepositoryError::GetWorkflowRun)?,
  })
}

fn level_as_str(level: LogLevel) -> &'static str {
  match level {
    LogLevel::Info => "info",
    LogLevel::Error => "error",
  }
}

fn status_as_str(status: WorkflowRunStatus) -> &'static str {
  match status {
    WorkflowRunStatus::Running => "running",
    WorkflowRunStatus::Finalizing => "finalizing",
    WorkflowRunStatus::Completed => "completed",
    WorkflowRunStatus::Failed => "failed",
    WorkflowRunStatus::Cancelled => "cancelled",
  }
}

fn parse_status(status: &str) -> Option<WorkflowRunStatus> {
  match status {
    "running" => Some(WorkflowRunStatus::Running),
    "finalizing" => Some(WorkflowRunStatus::Finalizing),
    "completed" => Some(WorkflowRunStatus::Completed),
    "failed" => Some(WorkflowRunStatus::Failed),
    "cancelled" => Some(WorkflowRunStatus::Cancelled),
    _ => None,
  }
}
