use sqlx::AnyPool;

use super::RepositoryError;
use super::now_millis;
use super::users::User;
use super::users::user_from_row;
use super::workflow_webhooks::new_token;

/// How long a session lasts after sign-in.
pub const SESSION_SECONDS: i64 = 24 * 60 * 60;

/// Who a session belongs to.
#[derive(Debug, PartialEq)]
pub enum SessionOwner {
  /// The user defined by the environment, who is not stored.
  Root,
  User(User),
}

pub(super) async fn migrate(pool: &AnyPool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS sessions (
      token TEXT PRIMARY KEY NOT NULL,
      user_id TEXT REFERENCES users(id) ON DELETE CASCADE,
      expires_at BIGINT NOT NULL
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

fn now_seconds() -> Result<i64, RepositoryError> {
  Ok(now_millis()? / 1000)
}

/// Starts a session for user `user_id` (`None` for root) lasting [`SESSION_SECONDS`] and returns
/// its token. Removes expired sessions.
pub async fn create_session(
  pool: &AnyPool,
  user_id: Option<&str>,
) -> Result<String, RepositoryError> {
  let now = now_seconds()?;
  sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
    .bind(now)
    .execute(pool)
    .await
    .map_err(RepositoryError::SaveSession)?;
  let token = new_token()?;
  sqlx::query("INSERT INTO sessions (token, user_id, expires_at) VALUES ($1, $2, $3)")
    .bind(&token)
    .bind(user_id)
    .bind(now.saturating_add(SESSION_SECONDS))
    .execute(pool)
    .await
    .map_err(RepositoryError::SaveSession)?;
  Ok(token)
}

/// The owner of session `token`, or `None` if there is no such session or it has expired.
pub async fn get_session(
  pool: &AnyPool,
  token: &str,
) -> Result<Option<SessionOwner>, RepositoryError> {
  let row: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
    "SELECT sessions.user_id, users.username, users.role
    FROM sessions LEFT JOIN users ON users.id = sessions.user_id
    WHERE sessions.token = $1 AND sessions.expires_at > $2",
  )
  .bind(token)
  .bind(now_seconds()?)
  .fetch_optional(pool)
  .await
  .map_err(RepositoryError::GetSession)?;
  match row {
    Some((None, _, _)) => Ok(Some(SessionOwner::Root)),
    Some((Some(id), Some(username), Some(role))) => {
      user_from_row((id, username, role)).map(|user| Some(SessionOwner::User(user)))
    }
    None | Some((Some(_), _, _)) => Ok(None),
  }
}

/// Ends session `token`.
pub async fn delete_session(
  pool: &AnyPool,
  token: &str,
) -> Result<(), RepositoryError> {
  sqlx::query("DELETE FROM sessions WHERE token = $1")
    .bind(token)
    .execute(pool)
    .await
    .map_err(RepositoryError::DeleteSessions)?;
  Ok(())
}

/// Ends every session of user `user_id` except `keep_token`.
pub async fn delete_user_sessions(
  pool: &AnyPool,
  user_id: &str,
  keep_token: Option<&str>,
) -> Result<(), RepositoryError> {
  sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token IS DISTINCT FROM $2")
    .bind(user_id)
    .bind(keep_token)
    .execute(pool)
    .await
    .map_err(RepositoryError::DeleteSessions)?;
  Ok(())
}
