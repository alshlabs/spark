use ring::rand::SecureRandom;
use sqlx::SqlitePool;

use super::RepositoryError;

pub(super) async fn migrate(pool: &SqlitePool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS workflow_webhook_triggers (
      workflow_id TEXT NOT NULL,
      node_id INTEGER NOT NULL,
      token TEXT NOT NULL UNIQUE,
      PRIMARY KEY (workflow_id, node_id)
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

pub(super) fn new_token() -> Result<String, RepositoryError> {
  let mut bytes = [0u8; 32];
  ring::rand::SystemRandom::new()
    .fill(&mut bytes)
    .map_err(|ring::error::Unspecified| RepositoryError::GenerateWebhookToken)?;
  Ok(hex::encode(bytes))
}

/// The token of the workflow's webhook trigger node `node_id`, creating one the first time it is
/// asked for.
pub async fn get_or_create_webhook_token(
  pool: &SqlitePool,
  workflow_id: &str,
  node_id: u64,
) -> Result<String, RepositoryError> {
  let node_id = i64::try_from(node_id).map_err(|_| RepositoryError::NodeIdTooLarge(node_id))?;
  sqlx::query(
    "INSERT OR IGNORE INTO workflow_webhook_triggers (workflow_id, node_id, token) VALUES (?, ?, ?)",
  )
  .bind(workflow_id)
  .bind(node_id)
  .bind(new_token()?)
  .execute(pool)
  .await
  .map_err(RepositoryError::SaveWebhookToken)?;
  sqlx::query_scalar(
    "SELECT token FROM workflow_webhook_triggers WHERE workflow_id = ? AND node_id = ?",
  )
  .bind(workflow_id)
  .bind(node_id)
  .fetch_one(pool)
  .await
  .map_err(RepositoryError::GetWebhookToken)
}

/// The id of the workflow and of the trigger node `token` addresses, or `None` if no trigger has
/// it.
pub async fn get_webhook_trigger_by_token(
  pool: &SqlitePool,
  token: &str,
) -> Result<Option<(String, u64)>, RepositoryError> {
  sqlx::query_as("SELECT workflow_id, node_id FROM workflow_webhook_triggers WHERE token = ?")
    .bind(token)
    .fetch_optional(pool)
    .await
    .map_err(RepositoryError::GetWebhookToken)
}
