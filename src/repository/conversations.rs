use futures::TryStreamExt;
use sqlx::AnyConnection;
use sqlx::Column;
use sqlx::Executor;
use sqlx::Row;
use sqlx::SqlStr;
use sqlx::Statement;
use sqlx::any::AnyRow;

use super::RepositoryError;

/// The share of a conversation: its public id and how many turns it shows.
#[derive(Debug, PartialEq, Eq)]
pub struct Share {
  pub share_id: String,
  pub shared_turns: i64,
}

/// A shared conversation, with the whole chat's messages. The caller must cut
/// `messages` to `shared_turns` before showing it to anyone.
#[derive(Debug, PartialEq, Eq)]
pub struct SharedConversation {
  pub owner: String,
  pub history_key: String,
  pub id: String,
  pub title: String,
  pub model: String,
  pub messages: String,
  pub shared_turns: i64,
}

/// A conversation as listed in the history: no messages.
#[derive(Debug, PartialEq, Eq)]
pub struct ConversationSummary {
  pub id: String,
  pub title: String,
  pub model: String,
  /// Unix seconds of the last saved turn.
  pub updated_at: i64,
  pub pinned: bool,
}

/// A conversation with its messages, as the JSON they were saved as.
#[derive(Debug, PartialEq, Eq)]
pub struct StoredConversation {
  pub title: String,
  pub messages: String,
  /// JSON array of the MCP clients the conversation uses.
  pub mcp_servers: String,
  /// Unix seconds of the last saved turn.
  pub updated_at: i64,
  pub pinned: bool,
}

pub(super) async fn migrate(conn: &mut AnyConnection) -> Result<(), RepositoryError> {
  for statement in [
    "CREATE TABLE IF NOT EXISTS host_conversations (
      owner_email TEXT NOT NULL,
      host TEXT NOT NULL,
      id TEXT NOT NULL,
      title TEXT NOT NULL,
      model TEXT NOT NULL,
      messages TEXT NOT NULL,
      created_at BIGINT NOT NULL,
      updated_at BIGINT NOT NULL,
      PRIMARY KEY (owner_email, host, id)
    )",
    "CREATE INDEX IF NOT EXISTS host_conversations_owner_updated ON host_conversations (owner_email, host, updated_at)",
    "CREATE INDEX IF NOT EXISTS host_conversations_updated ON host_conversations (updated_at)",
  ] {
    sqlx::query(statement)
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::Migrate)?;
  }

  // SQLite has no `ADD COLUMN IF NOT EXISTS`.
  let table = conn
    .prepare(SqlStr::from_static("SELECT * FROM host_conversations"))
    .await
    .map_err(RepositoryError::Migrate)?;
  if !table.columns().iter().any(|c| c.name() == "mcp_servers") {
    sqlx::query("ALTER TABLE host_conversations ADD COLUMN mcp_servers TEXT NOT NULL DEFAULT '[]'")
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::Migrate)?;
  }
  if !table.columns().iter().any(|c| c.name() == "pinned") {
    sqlx::query("ALTER TABLE host_conversations ADD COLUMN pinned BIGINT NOT NULL DEFAULT 0")
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::Migrate)?;
  }
  if !table.columns().iter().any(|c| c.name() == "unpinned_at") {
    sqlx::query("ALTER TABLE host_conversations ADD COLUMN unpinned_at BIGINT NOT NULL DEFAULT 0")
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::Migrate)?;
  }
  if !table.columns().iter().any(|c| c.name() == "share_id") {
    sqlx::query("ALTER TABLE host_conversations ADD COLUMN share_id TEXT")
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::Migrate)?;
  }
  if !table.columns().iter().any(|c| c.name() == "shared_turns") {
    sqlx::query("ALTER TABLE host_conversations ADD COLUMN shared_turns BIGINT NOT NULL DEFAULT 0")
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::Migrate)?;
  }
  sqlx::query(
    "CREATE UNIQUE INDEX IF NOT EXISTS host_conversations_share ON host_conversations (share_id)",
  )
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::Migrate)?;
  Ok(())
}

/// `owner`'s conversations under `history_key` that are pinned, or were updated or unpinned
/// at or after `since`: pinned ones first, then newest first, at most `limit` after skipping `offset`.
pub async fn list_conversations(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  since: i64,
  limit: i64,
  offset: i64,
) -> Result<Vec<ConversationSummary>, RepositoryError> {
  let rows = sqlx::query(
    "SELECT id, title, model, updated_at, pinned FROM host_conversations
     WHERE owner_email = $1 AND host = $2 AND (pinned = 1 OR updated_at >= $3 OR unpinned_at >= $3)
     ORDER BY pinned DESC, updated_at DESC, id LIMIT $4 OFFSET $5",
  )
  .bind(owner)
  .bind(history_key)
  .bind(since)
  .bind(limit)
  .bind(offset)
  .fetch_all(&mut *conn)
  .await
  .map_err(RepositoryError::ListConversations)?;
  rows.iter().map(summary).collect()
}

/// The newest `limit` of `owner`'s conversations under `history_key` whose title and messages
/// (as saved) satisfy `matches`, of those pinned, or updated or unpinned at or after `since`.
/// `matches` is only asked about conversations that may contain `text`, ignoring case.
#[allow(clippy::too_many_arguments)]
pub async fn search_conversations(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  since: i64,
  text: &str,
  limit: usize,
  matches: impl Fn(&str, &str) -> bool,
) -> Result<Vec<ConversationSummary>, RepositoryError> {
  // Wildcards for what JSON escapes, `LIKE` treats specially or SQLite's `LOWER` leaves alone.
  let mut pattern = String::from("%");
  for c in text.chars() {
    pattern.push(if c.is_ascii_alphanumeric() {
      c.to_ascii_lowercase()
    } else {
      '%'
    });
  }
  pattern.push('%');
  let mut rows = sqlx::query(
    "SELECT id, title, model, messages, updated_at, pinned FROM host_conversations
     WHERE owner_email = $1 AND host = $2 AND (pinned = 1 OR updated_at >= $3 OR unpinned_at >= $3)
     AND (LOWER(title) LIKE $4 OR LOWER(messages) LIKE $4)
     ORDER BY updated_at DESC, id",
  )
  .bind(owner)
  .bind(history_key)
  .bind(since)
  .bind(pattern)
  .fetch(&mut *conn);
  let mut found = Vec::new();
  while found.len() < limit {
    let Some(row) = rows
      .try_next()
      .await
      .map_err(RepositoryError::ListConversations)?
    else {
      break;
    };
    let messages: String = row
      .try_get("messages")
      .map_err(RepositoryError::ListConversations)?;
    let conversation = summary(&row)?;
    if matches(&conversation.title, &messages) {
      found.push(conversation);
    }
  }
  Ok(found)
}

fn summary(row: &AnyRow) -> Result<ConversationSummary, RepositoryError> {
  Ok(ConversationSummary {
    id: row
      .try_get("id")
      .map_err(RepositoryError::ListConversations)?,
    title: row
      .try_get("title")
      .map_err(RepositoryError::ListConversations)?,
    model: row
      .try_get("model")
      .map_err(RepositoryError::ListConversations)?,
    updated_at: row
      .try_get("updated_at")
      .map_err(RepositoryError::ListConversations)?,
    pinned: row
      .try_get::<i64, _>("pinned")
      .map_err(RepositoryError::ListConversations)?
      != 0,
  })
}

/// `owner`'s conversation `id` under `history_key`, if it is pinned, or was updated or
/// unpinned at or after `since`.
pub async fn get_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  since: i64,
) -> Result<Option<StoredConversation>, RepositoryError> {
  let Some(row) = sqlx::query(
    "SELECT title, messages, mcp_servers, updated_at, pinned FROM host_conversations
     WHERE owner_email = $1 AND host = $2 AND id = $3
     AND (pinned = 1 OR updated_at >= $4 OR unpinned_at >= $4)",
  )
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .bind(since)
  .fetch_optional(&mut *conn)
  .await
  .map_err(RepositoryError::GetConversation)?
  else {
    return Ok(None);
  };
  Ok(Some(StoredConversation {
    title: row
      .try_get("title")
      .map_err(RepositoryError::GetConversation)?,
    messages: row
      .try_get("messages")
      .map_err(RepositoryError::GetConversation)?,
    mcp_servers: row
      .try_get("mcp_servers")
      .map_err(RepositoryError::GetConversation)?,
    updated_at: row
      .try_get("updated_at")
      .map_err(RepositoryError::GetConversation)?,
    pinned: row
      .try_get::<i64, _>("pinned")
      .map_err(RepositoryError::GetConversation)?
      != 0,
  }))
}

/// `owner`'s conversation `id` under `history_key` as listed in the history.
pub async fn get_conversation_summary(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
) -> Result<Option<ConversationSummary>, RepositoryError> {
  sqlx::query(
    "SELECT id, title, model, updated_at, pinned FROM host_conversations
     WHERE owner_email = $1 AND host = $2 AND id = $3",
  )
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .fetch_optional(&mut *conn)
  .await
  .map_err(RepositoryError::GetConversation)?
  .as_ref()
  .map(summary)
  .transpose()
}

/// The `mcp_servers` of `owner`'s most recently started conversation under `history_key`,
/// of those pinned, or updated or unpinned at or after `since`.
pub async fn last_mcp_servers(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  since: i64,
) -> Result<Option<String>, RepositoryError> {
  sqlx::query_scalar(
    "SELECT mcp_servers FROM host_conversations
     WHERE owner_email = $1 AND host = $2 AND (pinned = 1 OR updated_at >= $3 OR unpinned_at >= $3)
     ORDER BY created_at DESC, id LIMIT 1",
  )
  .bind(owner)
  .bind(history_key)
  .bind(since)
  .fetch_optional(&mut *conn)
  .await
  .map_err(RepositoryError::GetConversation)
}

/// Creates or replaces `owner`'s conversation `id` under `history_key` with `messages`,
/// updated at `now`. `title` and `mcp_servers` are only used when the
/// conversation is new.
#[allow(clippy::too_many_arguments)]
pub async fn save_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  title: &str,
  model: &str,
  messages: &str,
  mcp_servers: &str,
  now: i64,
) -> Result<(), RepositoryError> {
  sqlx::query(
    "INSERT INTO host_conversations (owner_email, host, id, title, model, messages, mcp_servers, created_at, updated_at)
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
     ON CONFLICT (owner_email, host, id) DO UPDATE
     SET model = excluded.model, messages = excluded.messages, updated_at = excluded.updated_at",
  )
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .bind(title)
  .bind(model)
  .bind(messages)
  .bind(mcp_servers)
  .bind(now)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)?;
  Ok(())
}

/// Changes the title of `owner`'s conversation `id` under `history_key`; whether it existed.
pub async fn rename_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  title: &str,
) -> Result<bool, RepositoryError> {
  let result = sqlx::query(
    "UPDATE host_conversations SET title = $1 WHERE owner_email = $2 AND host = $3 AND id = $4",
  )
  .bind(title)
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)?;
  Ok(result.rows_affected() > 0)
}

/// Changes the title of `owner`'s conversation `id` under `history_key` if it is still `from`; whether it was.
pub async fn rename_conversation_from(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  from: &str,
  title: &str,
) -> Result<bool, RepositoryError> {
  let result = sqlx::query(
    "UPDATE host_conversations SET title = $1
     WHERE owner_email = $2 AND host = $3 AND id = $4 AND title = $5",
  )
  .bind(title)
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .bind(from)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)?;
  Ok(result.rows_affected() > 0)
}

/// Changes the `mcp_servers` of `owner`'s conversation `id` under `history_key`; whether it existed.
pub async fn set_mcp_servers(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  mcp_servers: &str,
) -> Result<bool, RepositoryError> {
  let result = sqlx::query(
    "UPDATE host_conversations SET mcp_servers = $1
     WHERE owner_email = $2 AND host = $3 AND id = $4",
  )
  .bind(mcp_servers)
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)?;
  Ok(result.rows_affected() > 0)
}

/// Pins `owner`'s conversation `id` under `history_key`, or unpins it at `now`; whether it existed.
pub async fn pin_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  pinned: bool,
  now: i64,
) -> Result<bool, RepositoryError> {
  let result = sqlx::query(
    "UPDATE host_conversations
     SET pinned = $1, unpinned_at = CASE WHEN pinned > $1 THEN $2 ELSE unpinned_at END
     WHERE owner_email = $3 AND host = $4 AND id = $5",
  )
  .bind(i64::from(pinned))
  .bind(now)
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)?;
  Ok(result.rows_affected() > 0)
}

/// Shares `owner`'s conversation `id` under `history_key` as `share_id` showing `turns`,
/// keeping the existing share id if it is already shared; the share id in effect, or `None`
/// if the conversation does not exist.
pub async fn share_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
  share_id: &str,
  turns: i64,
) -> Result<Option<String>, RepositoryError> {
  sqlx::query_scalar(
    "UPDATE host_conversations SET share_id = COALESCE(share_id, CAST($1 AS TEXT)), shared_turns = $2
     WHERE owner_email = $3 AND host = $4 AND id = $5
     RETURNING share_id",
  )
  .bind(share_id)
  .bind(turns)
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .fetch_optional(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)
}

/// The share of `owner`'s conversation `id` under `history_key`, if it is shared.
pub async fn get_share(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
) -> Result<Option<Share>, RepositoryError> {
  let Some(row) = sqlx::query(
    "SELECT share_id, shared_turns FROM host_conversations
     WHERE owner_email = $1 AND host = $2 AND id = $3 AND share_id IS NOT NULL",
  )
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .fetch_optional(&mut *conn)
  .await
  .map_err(RepositoryError::GetConversation)?
  else {
    return Ok(None);
  };
  Ok(Some(Share {
    share_id: row
      .try_get("share_id")
      .map_err(RepositoryError::GetConversation)?,
    shared_turns: row
      .try_get("shared_turns")
      .map_err(RepositoryError::GetConversation)?,
  }))
}

/// Stops sharing `owner`'s conversation `id` under `history_key`.
pub async fn unshare_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
) -> Result<(), RepositoryError> {
  sqlx::query(
    "UPDATE host_conversations SET share_id = NULL
     WHERE owner_email = $1 AND host = $2 AND id = $3",
  )
  .bind(owner)
  .bind(history_key)
  .bind(id)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::SaveConversation)?;
  Ok(())
}

/// The conversation shared as `share_id`, if it exists and is pinned, or was updated or
/// unpinned at or after `since`. `messages` is the whole chat; cut it to `shared_turns`
/// before showing it to anyone.
pub async fn get_shared_conversation(
  conn: &mut AnyConnection,
  share_id: &str,
  since: i64,
) -> Result<Option<SharedConversation>, RepositoryError> {
  let Some(row) = sqlx::query(
    "SELECT owner_email, host, id, title, model, messages, shared_turns FROM host_conversations
     WHERE share_id = $1 AND (pinned = 1 OR updated_at >= $2 OR unpinned_at >= $2)",
  )
  .bind(share_id)
  .bind(since)
  .fetch_optional(&mut *conn)
  .await
  .map_err(RepositoryError::GetConversation)?
  else {
    return Ok(None);
  };
  Ok(Some(SharedConversation {
    owner: row
      .try_get("owner_email")
      .map_err(RepositoryError::GetConversation)?,
    history_key: row
      .try_get("host")
      .map_err(RepositoryError::GetConversation)?,
    id: row
      .try_get("id")
      .map_err(RepositoryError::GetConversation)?,
    title: row
      .try_get("title")
      .map_err(RepositoryError::GetConversation)?,
    model: row
      .try_get("model")
      .map_err(RepositoryError::GetConversation)?,
    messages: row
      .try_get("messages")
      .map_err(RepositoryError::GetConversation)?,
    shared_turns: row
      .try_get("shared_turns")
      .map_err(RepositoryError::GetConversation)?,
  }))
}

/// Deletes `owner`'s conversation `id` under `history_key`; whether it existed.
pub async fn delete_conversation(
  conn: &mut AnyConnection,
  owner: &str,
  history_key: &str,
  id: &str,
) -> Result<bool, RepositoryError> {
  let result =
    sqlx::query("DELETE FROM host_conversations WHERE owner_email = $1 AND host = $2 AND id = $3")
      .bind(owner)
      .bind(history_key)
      .bind(id)
      .execute(&mut *conn)
      .await
      .map_err(RepositoryError::DeleteConversation)?;
  Ok(result.rows_affected() > 0)
}

/// Deletes every conversation that isn't pinned and was last updated and unpinned
/// before `before`; how many.
pub async fn delete_conversations_before(
  conn: &mut AnyConnection,
  before: i64,
) -> Result<u64, RepositoryError> {
  let result = sqlx::query(
    "DELETE FROM host_conversations WHERE pinned = 0 AND updated_at < $1 AND unpinned_at < $1",
  )
  .bind(before)
  .execute(&mut *conn)
  .await
  .map_err(RepositoryError::DeleteConversation)?;
  Ok(result.rows_affected())
}
