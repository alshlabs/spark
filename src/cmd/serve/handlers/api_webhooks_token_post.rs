use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::HandlerContext;
use super::api_prompts_post::PromptRequest;
use super::api_prompts_post::Rejection;
use super::api_prompts_post::SystemPromptReference;
use super::api_prompts_post::ThinkingLevel;
use super::api_prompts_post::create_workspace;
use super::api_prompts_post::remove_workspace;
use super::api_prompts_post::start;
use super::api_prompts_post::tmp_env;
use crate::cmd::serve::config::Config;
use crate::platform::harness_event;
use crate::platform::harness_event::RunStatus;
use crate::platform::model_api;
use crate::platform::quickjs;
use crate::platform::quickjs::QuickJsError;
use crate::platform::repository;
use crate::platform::repository::LogLevel;
use crate::platform::repository::RepositoryError;
use crate::platform::repository::WorkflowRunStatus;
use crate::platform::skill::Skill;
use crate::platform::skill_files;
use crate::platform::workflow;
use crate::platform::workflow::AgentHarness;
use crate::platform::workflow::Claim;
use crate::platform::workflow::Log;
use crate::platform::workflow::ModelApiCall;
use crate::platform::workflow::RunError;
use crate::platform::workflow_files;
use crate::platform::workflow_files::HOOK_ON_ERROR;
use crate::platform::workflow_files::HOOK_ON_FINISH;
use crate::platform::workflow_files::TRIGGER_WEBHOOK;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowFilesError;

/// Largest webhook body accepted, in bytes.
const MAX_BODY: u64 = 1024 * 1024;

/// What a run reaches its prompts and its log through.
#[derive(Clone)]
struct PromptHost {
  ctx: HandlerContext,
  workflow_id: String,
  workflow_run_id: String,
  public_url: Option<String>,
  workflow_dir: PathBuf,
  workspace: PathBuf,
  workdir: PathBuf,
  tmp_dir: PathBuf,
  cancel: CancellationToken,
  /// Keys the run's TypeScript nodes claimed, held until the run ends.
  claims: Arc<parking_lot::Mutex<Vec<Claim>>>,
}

impl workflow::Host for PromptHost {
  fn import_root(&self) -> Option<quickjs::ImportRoot<'_>> {
    Some(quickjs::ImportRoot {
      dir: &self.workflow_dir,
      root: &self.ctx.home_dir,
    })
  }

  fn workflow_run_id(&self) -> &str {
    &self.workflow_run_id
  }

  fn workflow_id(&self) -> &str {
    &self.workflow_id
  }

  fn public_url(&self) -> Option<&str> {
    self.public_url.as_deref()
  }

  async fn cancel_workflow_run(
    &self,
    id: &str,
  ) -> bool {
    let Some(token) = self.ctx.workflow_runs.lock().get(id).cloned() else {
      return false;
    };
    token.cancel();
    log(
      &self.ctx,
      id,
      None,
      LogLevel::Info,
      &format!("cancel requested by workflow run {}", self.workflow_run_id).into(),
    )
    .await;
    true
  }

  async fn claim_concurrency_key(
    &self,
    key: &str,
  ) {
    let Some(claim) =
      self
        .ctx
        .concurrency_keys
        .claim(key, &self.workflow_run_id, self.cancel.clone())
    else {
      return;
    };
    if let Some(previous) = claim.previous() {
      log(
        &self.ctx,
        previous,
        None,
        LogLevel::Info,
        &format!("replaced by run {}", self.workflow_run_id).into(),
      )
      .await;
      log(
        &self.ctx,
        &self.workflow_run_id,
        None,
        LogLevel::Info,
        &format!("waiting for run {previous} to stop").into(),
      )
      .await;
    }
    tokio::select! {
      () = claim.previous_stopped() => {}
      () = self.cancel.cancelled() => {}
    }
    self.claims.lock().push(claim);
  }

  async fn run_prompt(
    &self,
    node: u64,
    mut prompt: AgentHarness,
    text: String,
  ) -> Result<String, String> {
    let mut env = std::mem::take(&mut prompt.env);
    env.insert(
      "SPARK_WORKFLOW_RUN_ID".to_owned(),
      self.workflow_run_id.clone(),
    );
    env.insert("SPARK_WORKFLOW_ID".to_owned(), self.workflow_id.clone());
    if let Some(public_url) = &self.public_url {
      env.insert("SPARK_PUBLIC_URL".to_owned(), public_url.clone());
    }
    let mut skills = Vec::with_capacity(prompt.skills.len());
    for id in &prompt.skills {
      match skill_files::get(&self.ctx.skills_dir, id).await {
        Ok(Some(saved)) => skills.push(Skill {
          name: saved.name,
          files: saved.files,
        }),
        Ok(None) => return Err(format!("node {node} has unknown skill {id}")),
        Err(error) => {
          return Err(format!(
            "node {node} has an unusable skill {id}: {:#}",
            anyhow::Error::from(error)
          ));
        }
      }
    }
    let mut request = prompt_request(
      &self.ctx,
      node,
      prompt,
      text,
      &self.workflow_id,
      &self.workflow_run_id,
      &self.workspace,
    )?;
    request.skill_contents = skills;
    if self.cancel.is_cancelled() {
      return Err("not started, as the run was cancelled".to_owned());
    }
    let started = match start(self.ctx.clone(), request, &env).await {
      Ok(Ok(started)) => started,
      Ok(Err(Rejection::Invalid(error))) => return Err(format!("unable to start: {error}")),
      Ok(Err(Rejection::ShuttingDown)) => {
        return Err("not started, as the server is shutting down".to_owned());
      }
      Err(error) => return Err(format!("unable to start: {error:#}")),
    };
    if let Err(error) = repository::set_workflow_run_node_prompt(
      &self.ctx.db,
      &self.workflow_run_id,
      node,
      &started.id,
    )
    .await
    {
      eprintln!(
        "workflow run {}: unable to record prompt {} of node {node}: {error}",
        self.workflow_run_id, started.id
      );
    }
    let mut finished = started.finished;
    let status = tokio::select! {
      status = &mut finished => status,
      () = self.cancel.cancelled() => {
        self.ctx.prompts.cancel(&started.id);
        finished.await
      }
    };
    let result = match status {
      Ok(Some(RunStatus::Completed)) => Ok(()),
      Ok(Some(RunStatus::Failed)) => Err(format!("prompt {} failed", started.id)),
      Ok(Some(RunStatus::Aborted)) => {
        self.cancel.cancel();
        Err(format!("prompt {} was aborted", started.id))
      }
      Ok(None) => Err(format!("prompt {} stopped recording", started.id)),
      Err(error) => Err(format!("stopped recording prompt {}: {error}", started.id)),
    };
    result?;
    match repository::get_prompt_run_events(&self.ctx.db, &started.id).await {
      Ok(Some(events)) => Ok(harness_event::response(&events)),
      Ok(None) => Err(format!("prompt {} was not saved", started.id)),
      Err(error) => Err(format!("unable to read prompt {}: {error}", started.id)),
    }
  }

  async fn call_model_api(
    &self,
    node: u64,
    call: ModelApiCall,
    text: String,
  ) -> Result<String, String> {
    if self.cancel.is_cancelled() {
      return Err("not started, as the run was cancelled".to_owned());
    }
    let config = self.ctx.config();
    let (api, request) = model_api_request(&config.config, node, &call, &text)?;
    let key = (self.workflow_run_id.clone(), node);
    self.ctx.model_api_calls.lock().insert(key.clone());
    let result = tokio::select! {
      result = model_api::send(&api, &request) => result
        .map_err(|error| format!("{:#}", anyhow::Error::new(error))),
      () = self.cancel.cancelled() => {
        Err("cancelled, as the run was cancelled".to_owned())
      }
    };
    self.ctx.model_api_calls.lock().remove(&key);
    result
  }

  async fn start_workflow(
    &self,
    node: u64,
    name: &str,
    body: serde_json::Value,
  ) -> Result<(), String> {
    let (workflow, trigger) =
      match workflow_files::find_programmatic_trigger(&self.ctx.workflows_dir, name).await {
        Ok(Some(found)) => found,
        Ok(None) => {
          return Err(format!(
            "node {node}: no programmatic trigger is named {name:?}"
          ));
        }
        Err(error) => return Err(format!("node {node}: {}", error_chain(&error))),
      };
    let id = match start_workflow_run(self.ctx.clone(), workflow, trigger, body, None).await {
      Ok(Some(id)) => id,
      Ok(None) => {
        return Err(format!(
          "node {node}: {name:?} not started, as the server is shutting down"
        ));
      }
      Err(error) => {
        return Err(format!(
          "node {node}: unable to start {name:?}: {}",
          error_chain(&error)
        ));
      }
    };
    if let Err(error) =
      repository::set_workflow_run_node_started_run(&self.ctx.db, &self.workflow_run_id, node, &id)
        .await
    {
      eprintln!(
        "workflow run {}: unable to record workflow run {id} of node {node}: {error}",
        self.workflow_run_id
      );
    }
    log(
      &self.ctx,
      &self.workflow_run_id,
      Some(node),
      LogLevel::Info,
      &format!("started workflow run {id}").into(),
    )
    .await;
    Ok(())
  }

  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command
      .env_clear()
      .current_dir(&self.workdir)
      .envs(tmp_env(&self.tmp_dir));
    for name in ["PATH", "HOME"] {
      if let Some(value) = std::env::var_os(name) {
        command.env(name, value);
      }
    }
    command
  }

  async fn log(
    &self,
    line: Log,
  ) {
    log(
      &self.ctx,
      &self.workflow_run_id,
      Some(line.node),
      line.level,
      &line.value,
    )
    .await;
  }

  async fn node_started(
    &self,
    node: u64,
  ) {
    if let Err(error) =
      repository::append_workflow_run_node(&self.ctx.db, &self.workflow_run_id, node).await
    {
      eprintln!(
        "workflow run {}: unable to record that node {node} started: {error}",
        self.workflow_run_id
      );
    }
  }
}

/// Starts a run of the workflow from the webhook trigger node the token addresses, with the request
/// as its event, and responds with the run's id while it goes on in the background.
///
/// A `concurrency_key` query parameter cancels the running run of this workflow with the same key,
/// and this run starts once that one has stopped.
pub async fn api_webhooks_token_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(token) = req
    .params
    .get("token")
    .filter(|token| token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()))
  else {
    return res
      .status(404)
      .json(serde_json::json!({ "error": "unknown webhook" }));
  };

  let concurrency_key = match concurrency_key(&req) {
    Ok(key) => key,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid query: {error}") }));
    }
  };

  let mut body = Vec::new();
  if let Err(error) = (&mut req.body)
    .take(MAX_BODY + 1)
    .read_to_end(&mut body)
    .await
  {
    return res
      .status(400)
      .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
  }
  if !matches!(u64::try_from(body.len()), Ok(len) if len <= MAX_BODY) {
    return res.status(413).json(
      serde_json::json!({ "error": format!("request body is larger than {MAX_BODY} bytes") }),
    );
  }

  let unknown = || serde_json::json!({ "error": "unknown webhook" });
  let Some((workflow_id, trigger)) =
    repository::get_webhook_trigger_by_token(&ctx.db, token).await?
  else {
    return res.status(404).json(unknown());
  };
  let workflow = match workflow_files::get(&ctx.workflows_dir, &workflow_id).await {
    Ok(Some(workflow)) => workflow,
    Ok(None) => return res.status(404).json(unknown()),
    Err(error @ WorkflowFilesError::Decode { .. }) => {
      return res
        .status(422)
        .json(serde_json::json!({ "error": error_chain(&error) }));
    }
    Err(error) => return Err(error.into()),
  };
  match workflow
    .nodes
    .iter()
    .find(|node| node.id == trigger && node.kind == TRIGGER_WEBHOOK)
  {
    None => return res.status(404).json(unknown()),
    Some(node) if !node.is_enabled() => {
      return res
        .status(409)
        .json(serde_json::json!({ "error": "trigger is disabled" }));
    }
    Some(_) => {}
  }
  let event = event(&req, &body);
  let Some(workflow_run_id) =
    start_workflow_run(ctx, workflow, trigger, event, concurrency_key).await?
  else {
    return res
      .status(503)
      .json(serde_json::json!({ "error": "server is shutting down" }));
  };
  res
    .status(200)
    .json(serde_json::json!({ "workflow_run_id": workflow_run_id }))
}

/// Starts a run of `workflow` from trigger node `trigger` with `event` in the background, and
/// returns its id, or `None` when the server is shutting down.
///
/// A `concurrency_key` cancels the running run of this workflow with the same key, and this run
/// starts once that one has stopped.
// Not an `async fn`, as a run can start another: without the declared `Send`, inferring it is a cycle
#[allow(clippy::manual_async_fn)]
pub(crate) fn start_workflow_run(
  ctx: HandlerContext,
  workflow: Workflow,
  trigger: u64,
  event: serde_json::Value,
  concurrency_key: Option<String>,
) -> impl Future<Output = Result<Option<String>, RepositoryError>> + Send {
  async move {
    if ctx.runs.is_closed() {
      return Ok(None);
    }
    let workflow_run_id = uuid::Uuid::new_v4().to_string();
    repository::insert_workflow_run(&ctx.db, &workflow_run_id, &workflow).await?;
    let cancel = CancellationToken::new();
    let claim = concurrency_key.and_then(|key| {
      ctx.concurrency_keys.claim(
        &format!("{}::{key}", workflow.id),
        &workflow_run_id,
        cancel.clone(),
      )
    });
    if let Some(previous) = claim.as_ref().and_then(Claim::previous) {
      log(
        &ctx,
        previous,
        None,
        LogLevel::Info,
        &format!("replaced by run {workflow_run_id}").into(),
      )
      .await;
    }
    ctx
      .workflow_runs
      .lock()
      .insert(workflow_run_id.clone(), cancel.clone());
    let workflow_runs = Arc::clone(&ctx.workflow_runs);
    let id = workflow_run_id.clone();
    ctx.runs.clone().spawn(async move {
      execute(ctx, workflow, trigger, id.clone(), event, claim, cancel).await;
      workflow_runs.lock().remove(&id);
    });
    Ok(Some(workflow_run_id))
  }
}

/// The last `concurrency_key` of the request's query, or why the query cannot be read.
fn concurrency_key(req: &uhttp::Request) -> anyhow::Result<Option<String>> {
  let params: Vec<(String, String)> = match req.uri.query() {
    Some(_) => req.query()?,
    None => Vec::new(),
  };
  Ok(
    params
      .into_iter()
      .rfind(|(name, _)| name == "concurrency_key")
      .map(|(_, value)| value)
      .filter(|value| !value.is_empty()),
  )
}

/// The request that runs Agent Harness node `node` with `text`, or why it cannot run.
fn prompt_request(
  ctx: &HandlerContext,
  node: u64,
  prompt: AgentHarness,
  text: String,
  workflow_id: &str,
  workflow_run_id: &str,
  workspace: &Path,
) -> Result<PromptRequest, String> {
  let AgentHarness {
    title,
    harness,
    model,
    thinking_level,
    system_prompt,
    replace_system_prompt,
    skills: _,
    env: _,
  } = prompt;
  if !ctx
    .config()
    .config
    .harnesses
    .iter()
    .any(|known| known.name == harness)
  {
    return Err(format!("node {node} has unknown harness {harness}"));
  }
  let thinking_level = thinking_level
    .map(|level| serde_json::from_value::<ThinkingLevel>(serde_json::Value::String(level)))
    .transpose()
    .map_err(|error| format!("node {node} has an unsupported thinking level: {error}"))?;
  Ok(PromptRequest {
    title,
    system_prompt: system_prompt.map(|content| SystemPromptReference::Inline { content }),
    system_prompt_try_replace: replace_system_prompt,
    prompt: text,
    harness,
    model,
    thinking_level,
    skills: Vec::new(),
    metadata: Some(HashMap::from([
      ("workflow_id".to_owned(), workflow_id.to_owned()),
      ("workflow_run_id".to_owned(), workflow_run_id.to_owned()),
      ("workflow_node_id".to_owned(), node.to_string()),
    ])),
    concurrency_key: None,
    system_prompt_content: None,
    skill_contents: Vec::new(),
    workspace: Some(workspace.to_owned()),
  })
}

/// The model API `call` names and the request to send it, or why `node` cannot send it.
fn model_api_request<'a>(
  config: &'a Config,
  node: u64,
  call: &'a ModelApiCall,
  text: &'a str,
) -> Result<(model_api::ModelApi<'a>, model_api::Request<'a>), String> {
  let Some(configured) = config.model_apis.iter().find(|api| api.name == call.api) else {
    return Err(format!("node {node} has unknown model API {}", call.api));
  };
  let Some(model) = &call.model else {
    return Err(format!("node {node} has no model"));
  };
  let thinking_level = match call.thinking_level.as_deref() {
    None | Some("off") => model_api::ThinkingLevel::Off,
    Some("low") => model_api::ThinkingLevel::Low,
    Some("medium") => model_api::ThinkingLevel::Medium,
    Some("high") => model_api::ThinkingLevel::High,
    Some(level) => {
      return Err(format!(
        "node {node} has an unsupported thinking level {level}"
      ));
    }
  };
  let api = model_api::ModelApi {
    api: configured.api,
    base_url: &configured.base_url,
    api_key: configured.api_key.as_deref(),
  };
  let request = model_api::Request {
    model,
    prompt: text,
    system_prompt: call.system_prompt.as_deref(),
    max_output_tokens: call.max_output_tokens.unwrap_or(4096),
    temperature: call.temperature,
    thinking_level,
  };
  Ok((api, request))
}

/// The request as the workflow's prompts see it. Leaves out the path, which holds the webhook
/// token, and headers that commonly carry credentials.
fn event(
  req: &uhttp::Request,
  body: &[u8],
) -> serde_json::Value {
  let mut headers = serde_json::Map::new();
  for name in req.headers.keys() {
    let name = name.as_str();
    let secret = matches!(name, "authorization" | "proxy-authorization" | "cookie")
      || ["token", "secret", "signature", "key"]
        .iter()
        .any(|word| name.contains(word));
    if secret {
      continue;
    }
    let values: Vec<String> = req
      .headers
      .get_all(name)
      .iter()
      .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
      .collect();
    headers.insert(name.to_owned(), values.join(", ").into());
  }
  let body = serde_json::from_slice(body)
    .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(body).into_owned()));
  serde_json::json!({
    "method": req.method.as_str(),
    "headers": headers,
    "query": req.uri.query(),
    "body": body,
  })
}

/// Waits for the run this one replaced to stop, then plans the workflow from `trigger`, checks every
/// Agent Harness against the configured harnesses, and runs it until no node is running, a node
/// fails, or the run is cancelled. Logs what goes wrong, cancels the prompt still going when the run is cancelled, and
/// finishes the run. Once its nodes have run, the run gives up its concurrency keys and runs its
/// hooks while `finalizing`, which a cancel then stops.
async fn execute(
  ctx: HandlerContext,
  workflow: Workflow,
  trigger: u64,
  workflow_run_id: String,
  event: serde_json::Value,
  claim: Option<Claim>,
  cancel: CancellationToken,
) {
  if !waited_for_previous(&ctx, &workflow_run_id, claim.as_ref(), &cancel).await {
    finish(&ctx, &workflow_run_id, WorkflowRunStatus::Cancelled).await;
    return;
  }
  let plan = match workflow::plan(&workflow, trigger) {
    Ok(plan) => plan,
    Err(error) => {
      end(
        &ctx,
        &workflow_run_id,
        None,
        LogLevel::Error,
        &error.to_string(),
        WorkflowRunStatus::Failed,
      )
      .await;
      return;
    }
  };
  let workspace = ctx.home_dir.join("workspaces").join(&workflow_run_id);
  if let Some((node, error)) =
    unsupported_node(&ctx, &plan, &workflow, &workflow_run_id, &workspace)
  {
    end(
      &ctx,
      &workflow_run_id,
      Some(node),
      LogLevel::Error,
      &error,
      WorkflowRunStatus::Failed,
    )
    .await;
    return;
  }
  let (workdir, tmp_dir) = match create_workspace(&workspace).await {
    Ok(dirs) => dirs,
    Err(error) => {
      end(
        &ctx,
        &workflow_run_id,
        None,
        LogLevel::Error,
        &format!("{error:#}"),
        WorkflowRunStatus::Failed,
      )
      .await;
      return;
    }
  };
  let host = PromptHost {
    ctx: ctx.clone(),
    workflow_id: workflow.id.clone(),
    workflow_run_id: workflow_run_id.clone(),
    public_url: ctx.config().config.public_url.clone(),
    workflow_dir: ctx.workflows_dir.join(&workflow.id),
    workspace,
    workdir,
    tmp_dir,
    cancel: cancel.clone(),
    claims: Arc::default(),
  };
  let workflows = &ctx.config().config.workflows;
  let session_storage = workflow::SessionStorage::default();
  let result = plan
    .run(
      event,
      std::sync::Arc::clone(&workflows.env),
      // Saturating, as a limit too large to count in bytes means no limit.
      workflows.heap_limit.saturating_mul(1024 * 1024),
      workflow::LocalStorage::new(ctx.db.clone(), workflow.id.clone()),
      session_storage.clone(),
      host.clone(),
      cancel.clone(),
    )
    .await;
  // Hooks and removing the workspace can take minutes, and the run replacing this one need not
  // wait for them.
  drop(claim);
  host.claims.lock().clear();
  let Some((status, hook_kind, hook_event)) =
    outcome(&ctx, &workflow_run_id, result, &cancel).await
  else {
    remove_workspace(&host.workspace).await;
    delete_run(&ctx, &workflow_run_id).await;
    return;
  };
  run_hooks(
    &ctx,
    &workflow,
    hook_kind,
    &hook_event,
    &session_storage,
    &host,
  )
  .await;
  remove_workspace(&host.workspace).await;
  finish(&ctx, &workflow_run_id, status).await;
}

/// Logs how the run ended and returns its status, the kind of hook to run and the hook's event, or
/// `None` when a node cancelled the run silently.
async fn outcome(
  ctx: &HandlerContext,
  workflow_run_id: &str,
  result: Result<(), RunError>,
  cancel: &CancellationToken,
) -> Option<(WorkflowRunStatus, &'static str, serde_json::Value)> {
  let error = match result {
    Ok(()) => {
      return Some((
        WorkflowRunStatus::Completed,
        HOOK_ON_FINISH,
        serde_json::json!({}),
      ));
    }
    Err(RunError::CancelledByNode { silent: true, .. }) => return None,
    Err(error) => error,
  };
  let message = run_error_message(&error);
  let (level, status, hook_kind) = if cancel.is_cancelled() {
    (LogLevel::Info, WorkflowRunStatus::Cancelled, HOOK_ON_FINISH)
  } else {
    (LogLevel::Error, WorkflowRunStatus::Failed, HOOK_ON_ERROR)
  };
  log(
    ctx,
    workflow_run_id,
    Some(error.node()),
    level,
    &message.as_str().into(),
  )
  .await;
  let event = serde_json::json!({ "message": message, "node_id": error.node() });
  Some((status, hook_kind, event))
}

/// Runs each node of the workflow of `hook_kind` in turn for `event` while the run is
/// `finalizing`, sharing the run's `session_storage`, until one is cancelled. A hook that cannot
/// run or fails is logged and does not change how the run ended.
async fn run_hooks(
  ctx: &HandlerContext,
  workflow: &Workflow,
  hook_kind: &str,
  event: &serde_json::Value,
  session_storage: &workflow::SessionStorage,
  host: &PromptHost,
) {
  let hooks: Vec<u64> = workflow
    .nodes
    .iter()
    .filter(|node| node.kind == hook_kind)
    .map(|node| node.id)
    .collect();
  if hooks.is_empty() {
    return;
  }
  let workflow_run_id = &host.workflow_run_id;
  if let Err(error) = repository::set_workflow_run_finalizing(&ctx.db, workflow_run_id).await {
    eprintln!("workflow run {workflow_run_id}: unable to mark as finalizing: {error}");
  }
  let hook_cancel = CancellationToken::new();
  ctx
    .workflow_runs
    .lock()
    .insert(workflow_run_id.clone(), hook_cancel.clone());
  let host = &PromptHost {
    cancel: hook_cancel,
    claims: Arc::default(),
    ..host.clone()
  };
  for hook in &hooks {
    if host.cancel.is_cancelled() {
      return;
    }
    let plan = match workflow::plan(workflow, *hook) {
      Ok(plan) => plan,
      Err(error) => {
        log(
          ctx,
          workflow_run_id,
          Some(*hook),
          LogLevel::Error,
          &error.to_string().into(),
        )
        .await;
        continue;
      }
    };
    if let Some((node, error)) =
      unsupported_node(ctx, &plan, workflow, workflow_run_id, &host.workspace)
    {
      log(
        ctx,
        workflow_run_id,
        Some(node),
        LogLevel::Error,
        &error.into(),
      )
      .await;
      continue;
    }
    let workflows = &ctx.config().config.workflows;
    let result = plan
      .run(
        event.clone(),
        Arc::clone(&workflows.env),
        workflows.heap_limit.saturating_mul(1024 * 1024),
        workflow::LocalStorage::new(ctx.db.clone(), workflow.id.clone()),
        session_storage.clone(),
        host.clone(),
        host.cancel.clone(),
      )
      .await;
    if let Err(error) = result {
      let level = if host.cancel.is_cancelled() {
        LogLevel::Info
      } else {
        LogLevel::Error
      };
      log(
        ctx,
        workflow_run_id,
        Some(error.node()),
        level,
        &run_error_message(&error).into(),
      )
      .await;
    }
  }
}

/// Deletes a run a node cancelled silently, so it leaves no trace.
async fn delete_run(
  ctx: &HandlerContext,
  workflow_run_id: &str,
) {
  let prompt_ids = match repository::delete_workflow_run(&ctx.db, workflow_run_id).await {
    Ok(prompt_ids) => prompt_ids.unwrap_or_default(),
    Err(error) => {
      eprintln!(
        "workflow run {workflow_run_id}: unable to delete after a silent cancel: {:#}",
        anyhow::Error::from(error)
      );
      return;
    }
  };
  for prompt_id in &prompt_ids {
    ctx.prompts.remove(prompt_id);
  }
}

/// The cause chain of `error`, followed by the script's stack trace when it threw.
fn run_error_message(error: &RunError) -> String {
  let mut message = error_chain(error);
  if let RunError::TypeScript {
    source: QuickJsError::Exception { stack, .. },
    ..
  } = error
    && !stack.is_empty()
  {
    message.push('\n');
    message.push_str(stack);
  }
  message
}

/// The first node of `plan` the configuration cannot run, and why.
fn unsupported_node(
  ctx: &HandlerContext,
  plan: &workflow::Plan,
  workflow: &Workflow,
  workflow_run_id: &str,
  workspace: &Path,
) -> Option<(u64, String)> {
  let config = ctx.config();
  for (node, prompt) in plan.prompts() {
    let request = prompt_request(
      ctx,
      node,
      prompt.clone(),
      String::new(),
      &workflow.id,
      workflow_run_id,
      workspace,
    );
    if let Err(error) = request {
      return Some((node, error));
    }
  }
  for (node, call) in plan.model_api_calls() {
    if let Err(error) = model_api_request(&config.config, node, call, "") {
      return Some((node, error));
    }
  }
  None
}

/// `error` followed by each of its causes, joined by `: `.
fn error_chain(error: &dyn std::error::Error) -> String {
  let mut message = error.to_string();
  let mut source = error.source();
  while let Some(cause) = source {
    message.push_str(": ");
    message.push_str(&cause.to_string());
    source = cause.source();
  }
  message
}

/// Waits for the run `claim` replaced to stop, and whether this run may go on rather than end
/// cancelled.
async fn waited_for_previous(
  ctx: &HandlerContext,
  workflow_run_id: &str,
  claim: Option<&Claim>,
  cancel: &CancellationToken,
) -> bool {
  let Some(claim) = claim else {
    return true;
  };
  if let Some(previous) = claim.previous() {
    log(
      ctx,
      workflow_run_id,
      None,
      LogLevel::Info,
      &format!("waiting for run {previous} to stop").into(),
    )
    .await;
  }
  claim.previous_stopped().await;
  !cancel.is_cancelled()
}

/// Adds a line to the run's log, then records how it ended.
async fn end(
  ctx: &HandlerContext,
  workflow_run_id: &str,
  node: Option<u64>,
  level: LogLevel,
  message: &str,
  status: WorkflowRunStatus,
) {
  log(ctx, workflow_run_id, node, level, &message.into()).await;
  finish(ctx, workflow_run_id, status).await;
}

/// Records the run's `status`, or reports it on stderr when it cannot be saved.
async fn finish(
  ctx: &HandlerContext,
  workflow_run_id: &str,
  status: WorkflowRunStatus,
) {
  if let Err(error) = repository::finish_workflow_run(&ctx.db, workflow_run_id, status).await {
    eprintln!("workflow run {workflow_run_id}: unable to finish as {status:?}: {error}");
  }
}

/// Adds a line to the run's log, or reports it on stderr when it cannot be saved.
async fn log(
  ctx: &HandlerContext,
  workflow_run_id: &str,
  node: Option<u64>,
  level: LogLevel,
  value: &serde_json::Value,
) {
  if let Err(error) =
    repository::append_workflow_run_log(&ctx.db, workflow_run_id, node, level, value).await
  {
    eprintln!("workflow run {workflow_run_id}: unable to log {value} for node {node:?}: {error}");
  }
}
