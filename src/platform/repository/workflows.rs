use sqlx::SqlitePool;

use super::RepositoryError;
use crate::platform::workflow_files::Workflow;

/// Deletes the runs, their logs and nodes, the storage and the webhook token of workflow `id`.
pub async fn delete_workflow_data(
  pool: &SqlitePool,
  id: &str,
) -> Result<(), RepositoryError> {
  let mut transaction = pool
    .begin()
    .await
    .map_err(RepositoryError::DeleteWorkflow)?;
  for sql in [
    "DELETE FROM workflow_run_logs
    WHERE workflow_run_id IN (SELECT id FROM workflow_runs WHERE workflow_id = ?)",
    "DELETE FROM workflow_run_nodes
    WHERE workflow_run_id IN (SELECT id FROM workflow_runs WHERE workflow_id = ?)",
    "DELETE FROM workflow_run_starts
    WHERE workflow_run_id IN (SELECT id FROM workflow_runs WHERE workflow_id = ?)",
  ] {
    sqlx::query(sql)
      .bind(id)
      .execute(&mut *transaction)
      .await
      .map_err(RepositoryError::DeleteWorkflow)?;
  }
  sqlx::query("DELETE FROM workflow_storage WHERE workflow_id = ?")
    .bind(id)
    .execute(&mut *transaction)
    .await
    .map_err(RepositoryError::DeleteWorkflow)?;
  sqlx::query("DELETE FROM workflow_runs WHERE workflow_id = ?")
    .bind(id)
    .execute(&mut *transaction)
    .await
    .map_err(RepositoryError::DeleteWorkflow)?;
  sqlx::query("DELETE FROM workflow_webhook_triggers WHERE workflow_id = ?")
    .bind(id)
    .execute(&mut *transaction)
    .await
    .map_err(RepositoryError::DeleteWorkflow)?;
  transaction
    .commit()
    .await
    .map_err(RepositoryError::DeleteWorkflow)
}

/// The workflow's nodes and links as JSON.
pub(super) fn encode(workflow: &Workflow) -> Result<(String, String), RepositoryError> {
  let nodes = serde_json::to_string(&workflow.nodes).map_err(RepositoryError::EncodeWorkflow)?;
  let links = serde_json::to_string(&workflow.links).map_err(RepositoryError::EncodeWorkflow)?;
  Ok((nodes, links))
}
