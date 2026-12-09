mod api_config_get;
mod api_config_put;
mod api_embed_prompts_id_get;
mod api_embed_workflow_runs_id_get;
mod api_harnesses_get;
mod api_health_live_get;
mod api_login_post;
mod api_logout_post;
mod api_me_get;
mod api_me_password_put;
mod api_me_tokens_get;
mod api_me_tokens_id_delete;
mod api_me_tokens_post;
mod api_model_apis_get;
mod api_prompts_get;
mod api_prompts_id_cancel_post;
mod api_prompts_id_delete;
mod api_prompts_id_get;
mod api_prompts_post;
mod api_skills_get;
mod api_skills_id_delete;
mod api_skills_id_get;
mod api_skills_id_patch;
mod api_skills_post;
mod api_system_prompts_get;
mod api_system_prompts_id_delete;
mod api_system_prompts_id_get;
mod api_system_prompts_id_patch;
mod api_system_prompts_post;
mod api_users_get;
mod api_users_id_delete;
mod api_users_id_get;
mod api_users_id_patch;
mod api_users_post;
mod api_webhooks_token_post;
mod api_workflow_runs_get;
mod api_workflow_runs_id_cancel_post;
mod api_workflow_runs_id_delete;
mod api_workflow_runs_id_get;
mod api_workflow_runs_post;
mod api_workflows_get;
mod api_workflows_id_delete;
mod api_workflows_id_get;
mod api_workflows_id_patch;
mod api_workflows_id_run_post;
mod api_workflows_post;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub use api_config_get::api_config_get;
pub use api_config_put::api_config_put;
pub use api_embed_prompts_id_get::api_embed_prompts_id_get;
pub use api_embed_workflow_runs_id_get::api_embed_workflow_runs_id_get;
pub use api_harnesses_get::api_harnesses_get;
pub use api_health_live_get::api_health_live_get;
pub use api_login_post::api_login_post;
pub use api_logout_post::api_logout_post;
pub use api_me_get::api_me_get;
pub use api_me_password_put::api_me_password_put;
pub use api_me_tokens_get::api_me_tokens_get;
pub use api_me_tokens_id_delete::api_me_tokens_id_delete;
pub use api_me_tokens_post::api_me_tokens_post;
pub use api_model_apis_get::api_model_apis_get;
pub use api_prompts_get::api_prompts_get;
pub use api_prompts_id_cancel_post::api_prompts_id_cancel_post;
pub use api_prompts_id_delete::api_prompts_id_delete;
pub use api_prompts_id_get::api_prompts_id_get;
pub use api_prompts_post::api_prompts_post;
pub use api_skills_get::api_skills_get;
pub use api_skills_id_delete::api_skills_id_delete;
pub use api_skills_id_get::api_skills_id_get;
pub use api_skills_id_patch::api_skills_id_patch;
pub use api_skills_post::api_skills_post;
pub use api_system_prompts_get::api_system_prompts_get;
pub use api_system_prompts_id_delete::api_system_prompts_id_delete;
pub use api_system_prompts_id_get::api_system_prompts_id_get;
pub use api_system_prompts_id_patch::api_system_prompts_id_patch;
pub use api_system_prompts_post::api_system_prompts_post;
pub use api_users_get::api_users_get;
pub use api_users_id_delete::api_users_id_delete;
pub use api_users_id_get::api_users_id_get;
pub use api_users_id_patch::api_users_id_patch;
pub use api_users_post::api_users_post;
pub use api_webhooks_token_post::api_webhooks_token_post;
pub(crate) use api_webhooks_token_post::remove_ephemeral_workflow;
pub(crate) use api_webhooks_token_post::start_workflow_run;
pub use api_workflow_runs_get::api_workflow_runs_get;
pub use api_workflow_runs_id_cancel_post::api_workflow_runs_id_cancel_post;
pub use api_workflow_runs_id_delete::api_workflow_runs_id_delete;
pub use api_workflow_runs_id_get::api_workflow_runs_id_get;
pub use api_workflow_runs_post::api_workflow_runs_post;
pub use api_workflows_get::api_workflows_get;
pub use api_workflows_id_delete::api_workflows_id_delete;
pub use api_workflows_id_get::api_workflows_id_get;
pub use api_workflows_id_patch::api_workflows_id_patch;
pub use api_workflows_id_run_post::api_workflows_id_run_post;
pub use api_workflows_post::api_workflows_post;
use tokio_util::sync::CancellationToken;

use crate::cmd::serve::config::LoadedConfig;
use crate::platform::prompt_stream::PromptStream;
use crate::platform::repository;
use crate::platform::repository::RepositoryError;
use crate::platform::repository::Role;
use crate::platform::workflow::ConcurrencyKeys;
use crate::platform::workflow_files::TRIGGER_WEBHOOK;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowFilesError;

#[derive(Clone)]
pub struct HandlerContext {
  pub home_dir: Arc<PathBuf>,
  /// Directory the workflows are read from and written to.
  pub workflows_dir: Arc<PathBuf>,
  /// Directory the saved skills are read from and written to.
  pub skills_dir: Arc<PathBuf>,
  /// Directory the saved system prompts are read from and written to.
  pub system_prompts_dir: Arc<PathBuf>,
  /// Replaced whenever the config is saved.
  pub config: Arc<parking_lot::RwLock<Arc<LoadedConfig>>>,
  pub prompts: PromptStream,
  pub db: sqlx::SqlitePool,
  pub runs: tokio_util::task::TaskTracker,
  pub concurrency_keys: ConcurrencyKeys,
  /// The workflow run id and node id of each model API call in flight.
  pub model_api_calls: Arc<parking_lot::Mutex<BTreeSet<(String, u64)>>>,
  /// The cancel token of each workflow run in progress, by run id.
  pub workflow_runs: Arc<parking_lot::Mutex<HashMap<String, CancellationToken>>>,
  /// Wakes the git sync of the Spark home directory ahead of its next scheduled run.
  pub sync_git_home: Arc<tokio::sync::Notify>,
  /// Username of root, the user defined by the environment.
  pub root_username: Arc<str>,
  /// Root's password, hashed for `repository::verify_password`.
  pub root_password_hash: Arc<str>,
}

impl HandlerContext {
  /// The config as last loaded.
  pub fn config(&self) -> Arc<LoadedConfig> {
    Arc::clone(&self.config.read())
  }
}

/// `error` and its causes, for telling a client why a workflow folder cannot be read.
fn error_chain(error: WorkflowFilesError) -> String {
  format!("{:#}", anyhow::Error::from(error))
}

/// A workflow as the API returns it: with the token of each webhook trigger node by node id, which
/// are stored apart from it.
#[derive(serde::Serialize)]
struct WorkflowResponse {
  #[serde(flatten)]
  workflow: Workflow,
  webhook_tokens: BTreeMap<u64, String>,
}

impl WorkflowResponse {
  async fn new(
    db: &sqlx::SqlitePool,
    workflow: Workflow,
  ) -> Result<Self, RepositoryError> {
    let mut webhook_tokens = BTreeMap::new();
    for node in &workflow.nodes {
      if node.kind == TRIGGER_WEBHOOK {
        let token = repository::get_or_create_webhook_token(db, &workflow.id, node.id).await?;
        webhook_tokens.insert(node.id, token);
      }
    }
    Ok(Self {
      workflow,
      webhook_tokens,
    })
  }
}

/// Why a stored user cannot have `username`, `password` or `role`, if they cannot. Fields that are
/// `None` are not checked.
fn invalid_user_field(
  root_username: &str,
  username: Option<&str>,
  password: Option<&str>,
  role: Option<Role>,
) -> Option<String> {
  match username {
    Some("") => return Some("the username is empty".to_owned()),
    Some(username) if username == root_username => {
      return Some(format!("username {username:?} is reserved for root"));
    }
    _ => {}
  }
  if password == Some("") {
    return Some("the password is empty".to_owned());
  }
  if role == Some(Role::Root) {
    return Some("only the user defined by the environment can be root".to_owned());
  }
  None
}
