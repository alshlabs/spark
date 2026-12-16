use std::collections::HashMap;

use sqlx::AnyPool;
use sqlx::Row;

use super::RepositoryError;
use crate::platform::harness_event::RecordedEvent;
use crate::platform::harness_event::RunStatus;

/// A finished prompt run to save with [`insert_prompt_run`]. Times are milliseconds since the
/// Unix epoch.
pub struct NewPromptRun<'a> {
  pub id: &'a str,
  pub title: Option<&'a str>,
  pub harness: &'a str,
  pub model: Option<&'a str>,
  pub thinking_level: Option<&'a str>,
  pub system_prompt: Option<&'a str>,
  pub system_prompt_try_replace: bool,
  pub prompt: &'a str,
  pub metadata: Option<&'a HashMap<String, String>>,
  pub concurrency_key: Option<&'a str>,
  pub status: RunStatus,
  pub started_at: i64,
  pub finished_at: i64,
  pub events: &'a [RecordedEvent],
}

/// A saved prompt run without its events. Times are milliseconds since the Unix epoch.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PromptRunSummary {
  pub id: String,
  pub title: Option<String>,
  pub harness: String,
  pub model: Option<String>,
  pub thinking_level: Option<String>,
  pub system_prompt: Option<String>,
  pub system_prompt_try_replace: bool,
  pub prompt: String,
  pub metadata: Option<HashMap<String, String>>,
  pub concurrency_key: Option<String>,
  pub status: RunStatus,
  pub started_at: i64,
  pub finished_at: i64,
}

pub(super) async fn migrate(pool: &AnyPool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS prompt_runs (
      id TEXT PRIMARY KEY NOT NULL,
      title TEXT,
      harness TEXT NOT NULL,
      model TEXT,
      thinking_level TEXT,
      system_prompt TEXT,
      system_prompt_try_replace BIGINT NOT NULL,
      prompt TEXT NOT NULL,
      metadata TEXT,
      concurrency_key TEXT,
      status TEXT NOT NULL,
      started_at BIGINT NOT NULL,
      finished_at BIGINT NOT NULL,
      events TEXT NOT NULL
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;

  sqlx::query(
    "CREATE TABLE IF NOT EXISTS prompt_run_metadata (
      prompt_run_id TEXT NOT NULL REFERENCES prompt_runs(id) ON DELETE CASCADE,
      key TEXT NOT NULL,
      value TEXT NOT NULL,
      PRIMARY KEY (prompt_run_id, key)
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;

  Ok(())
}

/// Saves `run`. Fails if a run with its id is already saved.
pub async fn insert_prompt_run(
  pool: &AnyPool,
  run: &NewPromptRun<'_>,
) -> Result<(), RepositoryError> {
  let events = serde_json::to_string(run.events).map_err(RepositoryError::EncodeEvents)?;
  let metadata = run
    .metadata
    .map(serde_json::to_string)
    .transpose()
    .map_err(RepositoryError::EncodeMetadata)?;
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::InsertPromptRun)?;
  sqlx::query(
    "INSERT INTO prompt_runs (
      id, title, harness, model, thinking_level, system_prompt, system_prompt_try_replace, prompt,
      metadata, concurrency_key, status, started_at, finished_at, events
    ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
  )
  .bind(run.id)
  .bind(run.title)
  .bind(run.harness)
  .bind(run.model)
  .bind(run.thinking_level)
  .bind(run.system_prompt)
  .bind(i64::from(run.system_prompt_try_replace))
  .bind(run.prompt)
  .bind(metadata)
  .bind(run.concurrency_key)
  .bind(status_as_str(run.status))
  .bind(run.started_at)
  .bind(run.finished_at)
  .bind(events)
  .execute(&mut *transaction)
  .await
  .map_err(RepositoryError::InsertPromptRun)?;
  for (key, value) in run.metadata.into_iter().flatten() {
    sqlx::query("INSERT INTO prompt_run_metadata (prompt_run_id, key, value) VALUES ($1, $2, $3)")
      .bind(run.id)
      .bind(key)
      .bind(value)
      .execute(&mut *transaction)
      .await
      .map_err(RepositoryError::InsertPromptRun)?;
  }
  transaction
    .commit()
    .await
    .map_err(RepositoryError::InsertPromptRun)
}

/// Every saved prompt run, most recently started first.
pub async fn list_prompt_runs(pool: &AnyPool) -> Result<Vec<PromptRunSummary>, RepositoryError> {
  let rows = sqlx::query(
    "SELECT id, title, harness, model, thinking_level, system_prompt, system_prompt_try_replace, prompt,
      metadata, concurrency_key, status, started_at, finished_at
    FROM prompt_runs
    ORDER BY started_at DESC, id",
  )
  .fetch_all(pool)
  .await
  .map_err(RepositoryError::ListPromptRuns)?;

  let mut runs = Vec::with_capacity(rows.len());
  for row in rows {
    let id: String = row.try_get("id").map_err(RepositoryError::ListPromptRuns)?;
    let status: String = row
      .try_get("status")
      .map_err(RepositoryError::ListPromptRuns)?;
    let Some(status) = parse_status(&status) else {
      return Err(RepositoryError::UnknownRunStatus { id, status });
    };
    let metadata: Option<String> = row
      .try_get("metadata")
      .map_err(RepositoryError::ListPromptRuns)?;
    runs.push(PromptRunSummary {
      id,
      title: row
        .try_get("title")
        .map_err(RepositoryError::ListPromptRuns)?,
      harness: row
        .try_get("harness")
        .map_err(RepositoryError::ListPromptRuns)?,
      model: row
        .try_get("model")
        .map_err(RepositoryError::ListPromptRuns)?,
      thinking_level: row
        .try_get("thinking_level")
        .map_err(RepositoryError::ListPromptRuns)?,
      system_prompt: row
        .try_get("system_prompt")
        .map_err(RepositoryError::ListPromptRuns)?,
      system_prompt_try_replace: row
        .try_get::<i64, _>("system_prompt_try_replace")
        .map_err(RepositoryError::ListPromptRuns)?
        != 0,
      prompt: row
        .try_get("prompt")
        .map_err(RepositoryError::ListPromptRuns)?,
      metadata: metadata
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(RepositoryError::DecodeMetadata)?,
      concurrency_key: row
        .try_get("concurrency_key")
        .map_err(RepositoryError::ListPromptRuns)?,
      status,
      started_at: row
        .try_get("started_at")
        .map_err(RepositoryError::ListPromptRuns)?,
      finished_at: row
        .try_get("finished_at")
        .map_err(RepositoryError::ListPromptRuns)?,
    });
  }
  Ok(runs)
}

/// Deletes prompt run `id`. Returns whether it was saved.
pub async fn delete_prompt_run(
  pool: &AnyPool,
  id: &str,
) -> Result<bool, RepositoryError> {
  let result = sqlx::query("DELETE FROM prompt_runs WHERE id = $1")
    .bind(id)
    .execute(pool)
    .await
    .map_err(RepositoryError::DeletePromptRun)?;
  Ok(result.rows_affected() > 0)
}

/// Deletes every prompt run that finished before `before`, in milliseconds since the Unix epoch.
/// Returns how many were deleted.
pub async fn delete_prompt_runs_finished_before(
  pool: &AnyPool,
  before: i64,
) -> Result<u64, RepositoryError> {
  let result = sqlx::query("DELETE FROM prompt_runs WHERE finished_at < $1")
    .bind(before)
    .execute(pool)
    .await
    .map_err(RepositoryError::ExpirePromptRuns)?;
  Ok(result.rows_affected())
}

/// The saved workflow run that saved prompt run `id` belongs to, named by its `workflow_run_id`
/// metadata. `None` if either is not saved, or the metadata names no workflow run.
pub async fn get_prompt_run_workflow_run_id(
  pool: &AnyPool,
  id: &str,
) -> Result<Option<String>, RepositoryError> {
  sqlx::query_scalar(
    "SELECT workflow_runs.id FROM prompt_run_metadata
    JOIN workflow_runs ON workflow_runs.id = prompt_run_metadata.value
    WHERE prompt_run_metadata.prompt_run_id = $1 AND prompt_run_metadata.key = 'workflow_run_id'",
  )
  .bind(id)
  .fetch_optional(pool)
  .await
  .map_err(RepositoryError::GetPromptRunWorkflowRun)
}

/// The events of saved prompt run `id`, or `None` if it is not saved.
pub async fn get_prompt_run_events(
  pool: &AnyPool,
  id: &str,
) -> Result<Option<Vec<RecordedEvent>>, RepositoryError> {
  let row = sqlx::query("SELECT events FROM prompt_runs WHERE id = $1")
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(RepositoryError::GetPromptRunEvents)?;
  let Some(row) = row else {
    return Ok(None);
  };
  let events: String = row
    .try_get("events")
    .map_err(RepositoryError::GetPromptRunEvents)?;
  serde_json::from_str(&events)
    .map(Some)
    .map_err(RepositoryError::DecodeEvents)
}

fn status_as_str(status: RunStatus) -> &'static str {
  match status {
    RunStatus::Completed => "completed",
    RunStatus::Failed => "failed",
    RunStatus::Aborted => "aborted",
  }
}

fn parse_status(status: &str) -> Option<RunStatus> {
  match status {
    "completed" => Some(RunStatus::Completed),
    "failed" => Some(RunStatus::Failed),
    "aborted" => Some(RunStatus::Aborted),
    _ => None,
  }
}
