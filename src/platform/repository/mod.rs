mod api_tokens;
mod prompt_runs;
mod sessions;
mod tasks;
#[cfg(test)]
mod test;
mod users;
mod workflow_runs;
mod workflow_storage;
mod workflow_webhooks;
mod workflows;

use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
use std::time::SystemTimeError;

pub use api_tokens::create_api_token;
pub use api_tokens::delete_api_token;
pub use api_tokens::get_api_token_owner;
pub use api_tokens::list_api_tokens;
pub use prompt_runs::NewPromptRun;
pub use prompt_runs::PromptRunSummary;
pub use prompt_runs::delete_prompt_run;
pub use prompt_runs::delete_prompt_runs_finished_before;
pub use prompt_runs::get_prompt_run_events;
pub use prompt_runs::get_prompt_run_workflow_run_id;
pub use prompt_runs::insert_prompt_run;
pub use prompt_runs::list_prompt_runs;
pub use sessions::SESSION_SECONDS;
pub use sessions::SessionOwner;
pub use sessions::create_session;
pub use sessions::delete_session;
pub use sessions::delete_user_sessions;
pub use sessions::get_session;
use sqlx::AnyPool;
#[allow(unused_imports, reason = "only tests name them")]
pub use tasks::Task;
pub use tasks::TaskFilter;
#[allow(unused_imports, reason = "only tests name them")]
pub use tasks::TaskKind;
#[allow(unused_imports, reason = "only tests name them")]
pub use tasks::TaskPage;
pub use tasks::TaskStatus;
pub use tasks::list_tasks;
pub use users::Role;
pub use users::User;
pub use users::UserChanges;
pub use users::delete_user;
pub use users::get_user;
pub use users::get_user_by_credentials;
pub use users::hash_password;
pub use users::insert_user;
pub use users::list_users;
pub use users::update_user;
pub use users::verify_password;
pub use workflow_runs::LogLevel;
pub use workflow_runs::WorkflowRun;
pub use workflow_runs::WorkflowRunGraph;
pub use workflow_runs::WorkflowRunLog;
pub use workflow_runs::WorkflowRunNode;
pub use workflow_runs::WorkflowRunStatus;
pub use workflow_runs::append_workflow_run_log;
pub use workflow_runs::append_workflow_run_node;
pub use workflow_runs::delete_workflow_run;
pub use workflow_runs::delete_workflow_runs_finished_before;
pub use workflow_runs::fail_interrupted_workflow_runs;
pub use workflow_runs::finish_workflow_run;
pub use workflow_runs::get_workflow_run;
pub use workflow_runs::insert_workflow_run;
pub use workflow_runs::list_workflow_run_nodes;
pub use workflow_runs::list_workflow_runs;
pub use workflow_runs::set_workflow_run_finalizing;
pub use workflow_runs::set_workflow_run_node_prompt;
pub use workflow_runs::set_workflow_run_node_started_run;
pub use workflow_runs::set_workflow_run_title;
pub use workflow_storage::clear_workflow_storage;
pub use workflow_storage::get_workflow_storage_item;
pub use workflow_storage::remove_workflow_storage_item;
pub use workflow_storage::set_workflow_storage_item;
pub use workflow_webhooks::get_or_create_webhook_token;
pub use workflow_webhooks::get_webhook_trigger_by_token;
pub use workflows::delete_workflow_data;

/// Failure to open or query the Spark database.
#[derive(Debug, thiserror::Error)]
pub enum RepositoryError {
  #[error("unable to open the database")]
  Open(#[source] sqlx::Error),
  #[error("database path {} is not UTF-8", .0.display())]
  PathNotUtf8(PathBuf),
  #[error("system clock is before 1970")]
  Clock(#[source] SystemTimeError),
  /// A table could not be created or upgraded.
  #[error("unable to migrate the database")]
  Migrate(#[source] sqlx::Error),
  /// A prompt run's events could not be encoded as JSON.
  #[error("unable to encode prompt run events")]
  EncodeEvents(#[source] serde_json::Error),
  /// A prompt run's metadata could not be encoded as JSON.
  #[error("unable to encode prompt run metadata")]
  EncodeMetadata(#[source] serde_json::Error),
  #[error("unable to save prompt run")]
  InsertPromptRun(#[source] sqlx::Error),
  #[error("unable to list prompt runs")]
  ListPromptRuns(#[source] sqlx::Error),
  /// A stored prompt run has a status this version does not know.
  #[error("prompt run {id} has unknown status {status:?}")]
  UnknownRunStatus { id: String, status: String },
  #[error("unable to delete prompt run")]
  DeletePromptRun(#[source] sqlx::Error),
  #[error("unable to delete expired prompt runs")]
  ExpirePromptRuns(#[source] sqlx::Error),
  #[error("unable to read prompt run events")]
  GetPromptRunEvents(#[source] sqlx::Error),
  #[error("unable to read the workflow run of a prompt run")]
  GetPromptRunWorkflowRun(#[source] sqlx::Error),
  #[error("unable to list tasks")]
  ListTasks(#[source] sqlx::Error),
  #[error("unable to count tasks")]
  CountTasks(#[source] std::num::TryFromIntError),
  /// A stored task has a status this version does not know.
  #[error("task {id} has unknown status {status:?}")]
  UnknownTaskStatus { id: String, status: String },
  /// A stored prompt run's events are not valid JSON for this version.
  #[error("unable to decode prompt run events")]
  DecodeEvents(#[source] serde_json::Error),
  /// A stored prompt run's metadata is not a JSON object of strings.
  #[error("unable to decode prompt run metadata")]
  DecodeMetadata(#[source] serde_json::Error),
  /// A workflow's nodes or links could not be encoded as JSON.
  #[error("unable to encode workflow")]
  EncodeWorkflow(#[source] serde_json::Error),
  /// A stored workflow's nodes or links are not valid JSON for this version.
  #[error("unable to decode workflow")]
  DecodeWorkflow(#[source] serde_json::Error),
  #[error("unable to delete workflow")]
  DeleteWorkflow(#[source] sqlx::Error),
  #[error("unable to save workflow run")]
  InsertWorkflowRun(#[source] sqlx::Error),
  #[error("unable to add to workflow run log")]
  AppendWorkflowRunLog(#[source] sqlx::Error),
  /// Database integers are signed, so ids above `i64::MAX` cannot be saved.
  #[error("node id {0} is too large to save")]
  NodeIdTooLarge(u64),
  #[error("saved node id {0} is negative")]
  NegativeNodeId(i64),
  #[error("unable to save a node of workflow run")]
  SaveWorkflowRunNode(#[source] sqlx::Error),
  #[error("unable to list the nodes of workflow run")]
  ListWorkflowRunNodes(#[source] sqlx::Error),
  #[error("unable to finish workflow run")]
  FinishWorkflowRun(#[source] sqlx::Error),
  #[error("unable to set the title of workflow run")]
  SetWorkflowRunTitle(#[source] sqlx::Error),
  #[error("unable to delete workflow run")]
  DeleteWorkflowRun(#[source] sqlx::Error),
  #[error("unable to delete expired workflow runs")]
  ExpireWorkflowRuns(#[source] sqlx::Error),
  #[error("unable to read workflow run")]
  GetWorkflowRun(#[source] sqlx::Error),
  #[error("unable to list workflow runs")]
  ListWorkflowRuns(#[source] sqlx::Error),
  /// A stored workflow run has a status this version does not know.
  #[error("workflow run {id} has unknown status {status:?}")]
  UnknownWorkflowRunStatus { id: String, status: String },
  /// A stored line of a workflow run's log has a level this version does not know.
  #[error("workflow run {id} has a log line with unknown level {level:?}")]
  UnknownLogLevel { id: String, level: String },
  /// A stored line of a workflow run's log is not valid JSON.
  #[error("unable to decode workflow run log")]
  DecodeLogValue(#[source] serde_json::Error),
  #[error("unable to fail interrupted workflow runs")]
  FailInterruptedWorkflowRuns(#[source] sqlx::Error),
  #[error("unable to read workflow storage")]
  GetWorkflowStorage(#[source] sqlx::Error),
  #[error("unable to save workflow storage")]
  SaveWorkflowStorage(#[source] sqlx::Error),
  #[error("unable to generate a token")]
  GenerateToken,
  #[error("unable to save webhook token")]
  SaveWebhookToken(#[source] sqlx::Error),
  #[error("unable to read webhook token")]
  GetWebhookToken(#[source] sqlx::Error),
  #[error("unable to generate a password salt")]
  GenerateSalt,
  #[error("unable to hash password")]
  HashPassword(#[source] tokio::task::JoinError),
  /// A stored password hash is not a hex salt and hash separated by `$`.
  #[error("stored password hash is malformed")]
  InvalidPasswordHash,
  #[error("username {0:?} is taken")]
  UsernameTaken(String),
  #[error("unable to save user")]
  SaveUser(#[source] sqlx::Error),
  #[error("unable to read user")]
  GetUser(#[source] sqlx::Error),
  #[error("unable to delete user")]
  DeleteUser(#[source] sqlx::Error),
  /// A stored user has a role this version does not know.
  #[error("user {id} has unknown role {role:?}")]
  UnknownRole { id: String, role: String },
  #[error("unable to save session")]
  SaveSession(#[source] sqlx::Error),
  #[error("unable to read session")]
  GetSession(#[source] sqlx::Error),
  #[error("unable to delete sessions")]
  DeleteSessions(#[source] sqlx::Error),
  #[error("unable to save API token")]
  SaveApiToken(#[source] sqlx::Error),
  #[error("unable to read API token")]
  GetApiToken(#[source] sqlx::Error),
  #[error("unable to delete API token")]
  DeleteApiToken(#[source] sqlx::Error),
}

/// Opens the SQLite database at `path`, creating the file if it does not exist.
pub async fn open(path: &Path) -> Result<AnyPool, RepositoryError> {
  let encoded = path
    .to_str()
    .ok_or_else(|| RepositoryError::PathNotUtf8(path.to_owned()))?
    .replace('%', "%25")
    .replace('?', "%3F")
    .replace('#', "%23");
  // Not `SqliteConnectOptions::to_url_lossy`, which panics on Windows paths, nor `sqlite://`, which
  // reads a drive letter as a host.
  open_url(&format!("sqlite:{encoded}?mode=rwc")).await
}

/// Opens the database at `url`, such as `postgres://user:password@host/database`.
pub async fn open_url(url: &str) -> Result<AnyPool, RepositoryError> {
  sqlx::any::install_default_drivers();
  AnyPool::connect(url).await.map_err(RepositoryError::Open)
}

/// The time in milliseconds since the Unix epoch.
fn now_millis() -> Result<i64, RepositoryError> {
  let elapsed = SystemTime::UNIX_EPOCH
    .elapsed()
    .map_err(RepositoryError::Clock)?;
  Ok(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
}

fn decode_node_id(id: i64) -> Result<u64, RepositoryError> {
  u64::try_from(id).map_err(|_| RepositoryError::NegativeNodeId(id))
}

/// Creates or upgrades every table the repository owns.
pub async fn migrate_all(pool: &AnyPool) -> Result<(), RepositoryError> {
  prompt_runs::migrate(pool).await?;
  users::migrate(pool).await?;
  sessions::migrate(pool).await?;
  api_tokens::migrate(pool).await?;
  workflow_webhooks::migrate(pool).await?;
  workflow_runs::migrate(pool).await?;
  workflow_storage::migrate(pool).await
}
