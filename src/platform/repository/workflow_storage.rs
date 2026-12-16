use sqlx::AnyPool;

use super::RepositoryError;

pub(super) async fn migrate(pool: &AnyPool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS workflow_storage (
      workflow_id TEXT NOT NULL,
      key TEXT NOT NULL,
      value TEXT NOT NULL,
      PRIMARY KEY (workflow_id, key)
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

/// The value saved under `key` for workflow `workflow_id`, if any.
pub async fn get_workflow_storage_item(
  pool: &AnyPool,
  workflow_id: &str,
  key: &str,
) -> Result<Option<String>, RepositoryError> {
  sqlx::query_scalar("SELECT value FROM workflow_storage WHERE workflow_id = $1 AND key = $2")
    .bind(workflow_id)
    .bind(key)
    .fetch_optional(pool)
    .await
    .map_err(RepositoryError::GetWorkflowStorage)
}

/// Saves `value` under `key` for workflow `workflow_id`, replacing what was there.
pub async fn set_workflow_storage_item(
  pool: &AnyPool,
  workflow_id: &str,
  key: &str,
  value: &str,
) -> Result<(), RepositoryError> {
  sqlx::query(
    "INSERT INTO workflow_storage (workflow_id, key, value) VALUES ($1, $2, $3)
    ON CONFLICT (workflow_id, key) DO UPDATE SET value = excluded.value",
  )
  .bind(workflow_id)
  .bind(key)
  .bind(value)
  .execute(pool)
  .await
  .map_err(RepositoryError::SaveWorkflowStorage)?;
  Ok(())
}

/// Removes what is saved under `key` for workflow `workflow_id`.
pub async fn remove_workflow_storage_item(
  pool: &AnyPool,
  workflow_id: &str,
  key: &str,
) -> Result<(), RepositoryError> {
  sqlx::query("DELETE FROM workflow_storage WHERE workflow_id = $1 AND key = $2")
    .bind(workflow_id)
    .bind(key)
    .execute(pool)
    .await
    .map_err(RepositoryError::SaveWorkflowStorage)?;
  Ok(())
}

/// Removes every item saved for workflow `workflow_id`.
pub async fn clear_workflow_storage(
  pool: &AnyPool,
  workflow_id: &str,
) -> Result<(), RepositoryError> {
  sqlx::query("DELETE FROM workflow_storage WHERE workflow_id = $1")
    .bind(workflow_id)
    .execute(pool)
    .await
    .map_err(RepositoryError::SaveWorkflowStorage)?;
  Ok(())
}
