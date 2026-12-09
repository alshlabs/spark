use std::num::NonZeroU32;

use ring::rand::SecureRandom;
use sqlx::SqlitePool;

use super::RepositoryError;

const PBKDF2_ITERATIONS: NonZeroU32 = match NonZeroU32::new(600_000) {
  Some(iterations) => iterations,
  None => NonZeroU32::MIN,
};
const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;

/// What a user may do, from least to most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Role {
  Read,
  Write,
  Admin,
  /// Only the user defined by the environment has it; it is never stored.
  Root,
}

impl Role {
  fn as_str(self) -> &'static str {
    match self {
      Role::Read => "Read",
      Role::Write => "Write",
      Role::Admin => "Admin",
      Role::Root => "Root",
    }
  }

  fn parse(role: &str) -> Option<Self> {
    match role {
      "Read" => Some(Role::Read),
      "Write" => Some(Role::Write),
      "Admin" => Some(Role::Admin),
      "Root" => Some(Role::Root),
      _ => None,
    }
  }
}

/// A stored user, without their password.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct User {
  pub id: String,
  pub username: String,
  pub role: Role,
}

/// The fields of a user to change. `None` leaves a field as it is.
#[derive(Default)]
pub struct UserChanges<'a> {
  pub username: Option<&'a str>,
  pub password: Option<&'a str>,
  pub role: Option<Role>,
}

pub(super) async fn migrate(pool: &SqlitePool) -> Result<(), RepositoryError> {
  sqlx::query(
    "CREATE TABLE IF NOT EXISTS users (
      id TEXT PRIMARY KEY NOT NULL,
      username TEXT NOT NULL UNIQUE,
      password_hash TEXT NOT NULL,
      role TEXT NOT NULL
    )",
  )
  .execute(pool)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

/// Hashes `password` with PBKDF2-HMAC-SHA256 and a random salt, for [`verify_password`].
pub async fn hash_password(password: &str) -> Result<String, RepositoryError> {
  let password = password.to_owned();
  tokio::task::spawn_blocking(move || {
    let mut salt = [0u8; SALT_LEN];
    ring::rand::SystemRandom::new()
      .fill(&mut salt)
      .map_err(|ring::error::Unspecified| RepositoryError::GenerateSalt)?;
    let mut hash = [0u8; HASH_LEN];
    ring::pbkdf2::derive(
      ring::pbkdf2::PBKDF2_HMAC_SHA256,
      PBKDF2_ITERATIONS,
      &salt,
      password.as_bytes(),
      &mut hash,
    );
    Ok(format!("{}${}", hex::encode(salt), hex::encode(hash)))
  })
  .await
  .map_err(RepositoryError::HashPassword)?
}

/// Whether `password` matches `hash` from [`hash_password`], compared in constant time.
pub async fn verify_password(
  hash: &str,
  password: &str,
) -> Result<bool, RepositoryError> {
  let (salt, hash) = hash
    .split_once('$')
    .ok_or(RepositoryError::InvalidPasswordHash)?;
  let salt = hex::decode(salt).map_err(|_| RepositoryError::InvalidPasswordHash)?;
  let hash = hex::decode(hash).map_err(|_| RepositoryError::InvalidPasswordHash)?;
  let password = password.to_owned();
  tokio::task::spawn_blocking(move || {
    ring::pbkdf2::verify(
      ring::pbkdf2::PBKDF2_HMAC_SHA256,
      PBKDF2_ITERATIONS,
      &salt,
      password.as_bytes(),
      &hash,
    )
    .is_ok()
  })
  .await
  .map_err(RepositoryError::HashPassword)
}

pub(super) fn user_from_row(
  (id, username, role): (String, String, String)
) -> Result<User, RepositoryError> {
  match Role::parse(&role) {
    Some(role) => Ok(User { id, username, role }),
    None => Err(RepositoryError::UnknownRole { id, role }),
  }
}

fn map_save_error(
  error: sqlx::Error,
  username: &str,
) -> RepositoryError {
  if error
    .as_database_error()
    .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
  {
    RepositoryError::UsernameTaken(username.to_owned())
  } else {
    RepositoryError::SaveUser(error)
  }
}

/// Saves a new user. Fails with [`RepositoryError::UsernameTaken`] if `username` is in use.
pub async fn insert_user(
  pool: &SqlitePool,
  username: &str,
  password: &str,
  role: Role,
) -> Result<User, RepositoryError> {
  let id = uuid::Uuid::new_v4().to_string();
  sqlx::query("INSERT INTO users (id, username, password_hash, role) VALUES (?, ?, ?, ?)")
    .bind(&id)
    .bind(username)
    .bind(hash_password(password).await?)
    .bind(role.as_str())
    .execute(pool)
    .await
    .map_err(|error| map_save_error(error, username))?;
  Ok(User {
    id,
    username: username.to_owned(),
    role,
  })
}

/// Every stored user, ordered by username.
pub async fn list_users(pool: &SqlitePool) -> Result<Vec<User>, RepositoryError> {
  let rows: Vec<(String, String, String)> =
    sqlx::query_as("SELECT id, username, role FROM users ORDER BY username")
      .fetch_all(pool)
      .await
      .map_err(RepositoryError::GetUser)?;
  rows.into_iter().map(user_from_row).collect()
}

pub async fn get_user(
  pool: &SqlitePool,
  id: &str,
) -> Result<Option<User>, RepositoryError> {
  let row: Option<(String, String, String)> =
    sqlx::query_as("SELECT id, username, role FROM users WHERE id = ?")
      .bind(id)
      .fetch_optional(pool)
      .await
      .map_err(RepositoryError::GetUser)?;
  row.map(user_from_row).transpose()
}

/// The user named `username`, if `password` is theirs.
pub async fn get_user_by_credentials(
  pool: &SqlitePool,
  username: &str,
  password: &str,
) -> Result<Option<User>, RepositoryError> {
  let row: Option<(String, String, String, String)> =
    sqlx::query_as("SELECT id, username, role, password_hash FROM users WHERE username = ?")
      .bind(username)
      .fetch_optional(pool)
      .await
      .map_err(RepositoryError::GetUser)?;
  let Some((id, username, role, password_hash)) = row else {
    return Ok(None);
  };
  if !verify_password(&password_hash, password).await? {
    return Ok(None);
  }
  user_from_row((id, username, role)).map(Some)
}

/// Applies `changes` to user `id` and returns it, or `None` if there is no such user. Fails with
/// [`RepositoryError::UsernameTaken`] if the new username is in use.
pub async fn update_user(
  pool: &SqlitePool,
  id: &str,
  changes: UserChanges<'_>,
) -> Result<Option<User>, RepositoryError> {
  let password_hash = match changes.password {
    Some(password) => Some(hash_password(password).await?),
    None => None,
  };
  sqlx::query(
    "UPDATE users SET
      username = COALESCE(?, username),
      password_hash = COALESCE(?, password_hash),
      role = COALESCE(?, role)
    WHERE id = ?",
  )
  .bind(changes.username)
  .bind(password_hash)
  .bind(changes.role.map(Role::as_str))
  .bind(id)
  .execute(pool)
  .await
  .map_err(|error| map_save_error(error, changes.username.unwrap_or_default()))?;
  get_user(pool, id).await
}

/// Deletes user `id` with their sessions and API tokens, returning whether it existed.
pub async fn delete_user(
  pool: &SqlitePool,
  id: &str,
) -> Result<bool, RepositoryError> {
  let result = sqlx::query("DELETE FROM users WHERE id = ?")
    .bind(id)
    .execute(pool)
    .await
    .map_err(RepositoryError::DeleteUser)?;
  Ok(result.rows_affected() > 0)
}
