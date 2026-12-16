use sqlx::AnyPool;

use super::RepositoryError;
use super::now_millis;
use super::sessions::SessionOwner;
use super::users::user_from_row;
use super::workflow_webhooks::new_token;

/// A stored API token, without its secret.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ApiToken {
  pub id: String,
  pub name: String,
  /// Milliseconds since the Unix epoch.
  pub created_at: i64,
}

pub(super) async fn migrate(pool: &AnyPool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS api_tokens (
      id TEXT PRIMARY KEY NOT NULL,
      user_id TEXT REFERENCES users(id) ON DELETE CASCADE,
      name TEXT NOT NULL,
      token_hash TEXT NOT NULL UNIQUE,
      created_at BIGINT NOT NULL
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

// The secret is 256 random bits, so a fast hash is enough; a slow password hash would only add
// latency to every request.
fn hash_token(token: &str) -> String {
  hex::encode(ring::digest::digest(
    &ring::digest::SHA256,
    token.as_bytes(),
  ))
}

/// Saves a new token named `name` for user `user_id` (`None` for root) and returns it with its
/// secret. Only a hash of the secret is stored, so it cannot be read again.
pub async fn create_api_token(
  pool: &AnyPool,
  user_id: Option<&str>,
  name: &str,
) -> Result<(ApiToken, String), RepositoryError> {
  let id = uuid::Uuid::new_v4().to_string();
  let secret = format!("spark_{}", new_token()?);
  let created_at = now_millis()?;
  sqlx::query(
    "INSERT INTO api_tokens (id, user_id, name, token_hash, created_at)
    VALUES ($1, $2, $3, $4, $5)",
  )
  .bind(&id)
  .bind(user_id)
  .bind(name)
  .bind(hash_token(&secret))
  .bind(created_at)
  .execute(pool)
  .await
  .map_err(RepositoryError::SaveApiToken)?;
  let token = ApiToken {
    id,
    name: name.to_owned(),
    created_at,
  };
  Ok((token, secret))
}

/// The tokens of user `user_id` (`None` for root), newest first.
pub async fn list_api_tokens(
  pool: &AnyPool,
  user_id: Option<&str>,
) -> Result<Vec<ApiToken>, RepositoryError> {
  let rows: Vec<(String, String, i64)> = sqlx::query_as(
    "SELECT id, name, created_at FROM api_tokens WHERE user_id IS NOT DISTINCT FROM $1
    ORDER BY created_at DESC, id",
  )
  .bind(user_id)
  .fetch_all(pool)
  .await
  .map_err(RepositoryError::GetApiToken)?;
  Ok(
    rows
      .into_iter()
      .map(|(id, name, created_at)| ApiToken {
        id,
        name,
        created_at,
      })
      .collect(),
  )
}

/// Deletes token `id` if user `user_id` (`None` for root) owns it, returning whether it did.
pub async fn delete_api_token(
  pool: &AnyPool,
  user_id: Option<&str>,
  id: &str,
) -> Result<bool, RepositoryError> {
  let result =
    sqlx::query("DELETE FROM api_tokens WHERE id = $1 AND user_id IS NOT DISTINCT FROM $2")
      .bind(id)
      .bind(user_id)
      .execute(pool)
      .await
      .map_err(RepositoryError::DeleteApiToken)?;
  Ok(result.rows_affected() > 0)
}

/// The owner of the token with secret `token`, or `None` if there is no such token.
pub async fn get_api_token_owner(
  pool: &AnyPool,
  token: &str,
) -> Result<Option<SessionOwner>, RepositoryError> {
  let row: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
    "SELECT api_tokens.user_id, users.username, users.role
    FROM api_tokens LEFT JOIN users ON users.id = api_tokens.user_id
    WHERE api_tokens.token_hash = $1",
  )
  .bind(hash_token(token))
  .fetch_optional(pool)
  .await
  .map_err(RepositoryError::GetApiToken)?;
  match row {
    Some((None, _, _)) => Ok(Some(SessionOwner::Root)),
    Some((Some(id), Some(username), Some(role))) => {
      user_from_row((id, username, role)).map(|user| Some(SessionOwner::User(user)))
    }
    None | Some((Some(_), _, _)) => Ok(None),
  }
}
