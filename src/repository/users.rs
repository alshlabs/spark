use sqlx::AnyConnection;
use sqlx::Row;

use super::RepositoryError;

pub(super) async fn migrate(conn: &mut AnyConnection) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS users (
      email TEXT NOT NULL PRIMARY KEY,
      name TEXT NOT NULL,
      updated_at BIGINT NOT NULL
    )",
  )
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

/// The full name the user chose; `None` if they haven't.
pub async fn get_user_name(
  conn: &mut AnyConnection,
  email: &str,
) -> Result<Option<String>, RepositoryError> {
  sqlx::query("SELECT name FROM users WHERE email = $1")
    .bind(email)
    .fetch_optional(&mut *conn)
    .await
    .and_then(|row| row.map(|row| row.try_get("name")).transpose())
    .map_err(RepositoryError::GetUserName)
}

/// Saves the user's full name, replacing the one they had.
pub async fn save_user_name(
  conn: &mut AnyConnection,
  email: &str,
  name: &str,
  now: i64,
) -> Result<(), RepositoryError> {
  sqlx::query(
    "INSERT INTO users (email, name, updated_at)
     VALUES ($1, $2, $3)
     ON CONFLICT (email) DO UPDATE
     SET name = excluded.name, updated_at = excluded.updated_at",
  )
  .bind(email)
  .bind(name)
  .bind(now)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveUserName)?;
  Ok(())
}
