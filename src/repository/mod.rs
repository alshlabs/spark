//! All persistence: SQL through `sqlx::AnyConnection`, so one build runs on
//! Postgres and SQLite.

mod conversations;
mod step_summaries;
#[cfg(test)]
mod test;
mod user_variables;
mod users;

pub use conversations::delete_conversation;
pub use conversations::delete_conversations_before;
pub use conversations::get_conversation;
pub use conversations::get_conversation_summary;
pub use conversations::get_share;
pub use conversations::get_shared_conversation;
pub use conversations::last_mcp_servers;
pub use conversations::list_conversations;
pub use conversations::pin_conversation;
pub use conversations::rename_conversation;
pub use conversations::rename_conversation_from;
pub use conversations::save_conversation;
pub use conversations::search_conversations;
pub use conversations::set_mcp_servers;
pub use conversations::share_conversation;
pub use conversations::unshare_conversation;
use sqlx::AnyConnection;
pub use step_summaries::copy_step_summaries;
pub use step_summaries::list_step_summaries;
pub use step_summaries::save_step_summary;
pub use user_variables::UserVariable;
pub use user_variables::delete_user_variable;
pub use user_variables::list_user_variables;
pub use user_variables::save_user_variable;
pub use users::get_user_name;
pub use users::save_user_name;

/// Failure to read or write the database.
#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
  #[error("unable to migrate the database")]
  Migrate(#[source] sqlx::Error),
  #[error("unable to list conversations")]
  ListConversations(#[source] sqlx::Error),
  #[error("unable to read conversation")]
  GetConversation(#[source] sqlx::Error),
  #[error("unable to save conversation")]
  SaveConversation(#[source] sqlx::Error),
  #[error("unable to delete conversation")]
  DeleteConversation(#[source] sqlx::Error),
  #[error("unable to read step summaries")]
  ListStepSummaries(#[source] sqlx::Error),
  #[error("unable to save step summary")]
  SaveStepSummary(#[source] sqlx::Error),
  #[error("unable to read user variables")]
  ListUserVariables(#[source] sqlx::Error),
  #[error("unable to save user variable")]
  SaveUserVariable(#[source] sqlx::Error),
  #[error("unable to delete user variable")]
  DeleteUserVariable(#[source] sqlx::Error),
  #[error("unable to read user name")]
  GetUserName(#[source] sqlx::Error),
  #[error("unable to save user name")]
  SaveUserName(#[source] sqlx::Error),
}

/// Creates or upgrades every table the repository owns.
pub async fn migrate_all(conn: &mut AnyConnection) -> Result<(), RepositoryError> {
  conversations::migrate(&mut *conn).await?;
  step_summaries::migrate(&mut *conn).await?;
  user_variables::migrate(&mut *conn).await?;
  users::migrate(&mut *conn).await
}
