use sqlx::AnyConnection;
use sqlx::Row;

use super::RepositoryError;

/// A user's own value for a variable that MCP servers need.
pub struct UserVariable {
  pub name: String,
  /// Encrypted by the caller.
  pub value: String,
  /// The account in the service that the value belongs to; empty if unknown.
  pub account: String,
}

pub(super) async fn migrate(conn: &mut AnyConnection) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS user_variables (
      owner_email TEXT NOT NULL,
      name TEXT NOT NULL,
      value TEXT NOT NULL,
      account TEXT NOT NULL,
      updated_at BIGINT NOT NULL,
      PRIMARY KEY (owner_email, name)
    )",
  )
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::Migrate)?;
  // Tokens for one server each, which chats never used.
  sqlx::query("DROP TABLE IF EXISTS user_tokens")
    .execute(&mut *conn)
    .await
    .map_err(RepositoryError::Migrate)?;
  Ok(())
}

pub async fn list_user_variables(
  conn: &mut AnyConnection,
  owner: &str,
) -> Result<Vec<UserVariable>, RepositoryError> {
  let rows = sqlx::query("SELECT name, value, account FROM user_variables WHERE owner_email = $1")
    .bind(owner)
    .fetch_all(&mut *conn)
    .await
    .map_err(RepositoryError::ListUserVariables)?;
  let mut variables = Vec::with_capacity(rows.len());
  for row in rows {
    variables.push(UserVariable {
      name: row
        .try_get("name")
        .map_err(RepositoryError::ListUserVariables)?,
      value: row
        .try_get("value")
        .map_err(RepositoryError::ListUserVariables)?,
      account: row
        .try_get("account")
        .map_err(RepositoryError::ListUserVariables)?,
    });
  }
  Ok(variables)
}

/// Saves `owner`'s variable, replacing the value it had.
pub async fn save_user_variable(
  conn: &mut AnyConnection,
  owner: &str,
  variable: &UserVariable,
  now: i64,
) -> Result<(), RepositoryError> {
  sqlx::query(
    "INSERT INTO user_variables (owner_email, name, value, account, updated_at)
     VALUES ($1, $2, $3, $4, $5)
     ON CONFLICT (owner_email, name) DO UPDATE
     SET value = excluded.value, account = excluded.account, updated_at = excluded.updated_at",
  )
  .bind(owner)
  .bind(variable.name.as_str())
  .bind(variable.value.as_str())
  .bind(variable.account.as_str())
  .bind(now)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveUserVariable)?;
  Ok(())
}

/// Deletes `owner`'s variable `name`, if they have it.
pub async fn delete_user_variable(
  conn: &mut AnyConnection,
  owner: &str,
  name: &str,
) -> Result<(), RepositoryError> {
  sqlx::query("DELETE FROM user_variables WHERE owner_email = $1 AND name = $2")
    .bind(owner)
    .bind(name)
    .execute(&mut *conn)
    .await
    .map_err(RepositoryError::DeleteUserVariable)?;
  Ok(())
}
