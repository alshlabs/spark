use std::collections::HashMap;

use sqlx::AnyConnection;
use sqlx::Row;

use super::RepositoryError;

/// Must run after the migration of `host_conversations`. A summary is deleted with its conversation.
pub(super) async fn migrate(conn: &mut AnyConnection) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS step_summaries (
      owner_email TEXT NOT NULL,
      host TEXT NOT NULL,
      conversation_id TEXT NOT NULL,
      steps_id TEXT NOT NULL,
      summary TEXT NOT NULL,
      PRIMARY KEY (owner_email, host, conversation_id, steps_id),
      FOREIGN KEY (owner_email, host, conversation_id)
        REFERENCES host_conversations (owner_email, host, id) ON DELETE CASCADE
    )",
  )
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

/// The summaries in `owner`'s conversation `id` under `history_key`, by the id of the steps they describe.
pub async fn list_step_summaries(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
) -> Result<HashMap<String, String>, RepositoryError> {
  let rows = sqlx::query(
    "SELECT steps_id, summary FROM step_summaries
     WHERE owner_email = $1 AND host = $2 AND conversation_id = $3",
  )
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .fetch_all(&mut *conn)
  .await
  .map_err(RepositoryError::ListStepSummaries)?;
  let mut summaries = HashMap::with_capacity(rows.len());
  for row in rows {
    summaries.insert(
      row
        .try_get("steps_id")
        .map_err(RepositoryError::ListStepSummaries)?,
      row
        .try_get("summary")
        .map_err(RepositoryError::ListStepSummaries)?,
    );
  }
  Ok(summaries)
}

/// Saves the `summary` of the steps `steps_id` in `owner`'s conversation `id`
/// under `history_key`. Does nothing if the conversation was deleted.
pub async fn save_step_summary(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  steps_id: &str,
  summary: &str,
) -> Result<(), RepositoryError> {
  sqlx::query(
    "INSERT INTO step_summaries (owner_email, host, conversation_id, steps_id, summary)
     SELECT owner_email, host, id, $1, $2 FROM host_conversations
     WHERE owner_email = $3 AND host = $4 AND id = $5
     ON CONFLICT (owner_email, host, conversation_id, steps_id) DO UPDATE
     SET summary = excluded.summary",
  )
  .bind(steps_id)
  .bind(summary)
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveStepSummary)?;
  Ok(())
}
