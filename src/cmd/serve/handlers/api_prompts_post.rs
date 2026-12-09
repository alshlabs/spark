use std::collections::BTreeMap;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;

use anyhow::Context;

use super::HandlerContext;
use crate::cmd::serve::config::HarnessConfig;
use crate::cmd::serve::config::HarnessKind;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RecordedEvent;
use crate::platform::harness_event::RunStatus;
use crate::platform::harnesses::acp::AcpEvents;
use crate::platform::harnesses::acp::AcpOptions;
use crate::platform::harnesses::acp::AcpProcess;
use crate::platform::harnesses::claude::ClaudeEffort;
use crate::platform::harnesses::claude::ClaudeEvents;
use crate::platform::harnesses::claude::ClaudeOptions;
use crate::platform::harnesses::claude::ClaudeProcess;
use crate::platform::harnesses::codex::CodexEffort;
use crate::platform::harnesses::codex::CodexEvents;
use crate::platform::harnesses::codex::CodexOptions;
use crate::platform::harnesses::codex::CodexProcess;
use crate::platform::harnesses::pi;
use crate::platform::harnesses::pi::PiEvents;
use crate::platform::harnesses::pi::PiOptions;
use crate::platform::harnesses::pi::PiProcess;
use crate::platform::prompt_stream::PromptCancellation;
use crate::platform::prompt_stream::PromptStream;
use crate::platform::prompt_stream::RunningPrompt;
use crate::platform::repository;
use crate::platform::repository::NewPromptRun;
use crate::platform::skill;
use crate::platform::skill::Skill;
use crate::platform::skill_files;
use crate::platform::system_prompt_files;

const PI_TIMEOUT: Duration = Duration::from_secs(30);
/// Generous, since an agent run through `npx` may first be downloaded.
const ACP_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a cancelled harness may take to stop on its own before it is killed.
const CANCEL_GRACE: Duration = Duration::from_secs(10);

#[derive(Debug, serde::Deserialize)]
pub(super) struct PromptRequest {
  /// Shown instead of `prompt` where runs are listed.
  pub(super) title: Option<String>,
  pub(super) system_prompt: Option<SystemPromptReference>,
  /// Replaces the harness's system prompt with `system_prompt` where the harness supports it,
  #[serde(default)]
  pub(super) system_prompt_try_replace: bool,
  pub(super) prompt: String,
  // Corresponds to the harness name in the config file.
  pub(super) harness: String,
  pub(super) model: Option<String>,
  pub(super) thinking_level: Option<ThinkingLevel>,
  #[serde(default)]
  pub(super) skills: Vec<SkillReference>,
  /// Kept with the run for querying; never sent to the harness.
  pub(super) metadata: Option<HashMap<String, String>>,
  /// Running prompts with the same key are cancelled when this one starts.
  pub(super) concurrency_key: Option<String>,
  /// The content of `system_prompt`, with a saved one looked up.
  #[serde(skip)]
  pub(super) system_prompt_content: Option<String>,
  /// The content of `skills`, with saved ones looked up.
  #[serde(skip)]
  pub(super) skill_contents: Vec<Skill>,
  /// A workspace the prompt shares with others, which outlives it. When unset, the prompt gets its
  /// own, removed when it ends.
  #[serde(skip)]
  pub(super) workspace: Option<PathBuf>,
}

/// A system prompt given inline as `{ "content": "..." }`, or a saved one as `{ "id": "..." }`.
#[derive(Debug, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum SystemPromptReference {
  Inline { content: String },
  Saved { id: String },
}

/// A skill given inline as `{ "name": "...", "files": { ... } }`, or a saved one as
/// `{ "id": "..." }`.
#[derive(Debug, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum SkillReference {
  Inline {
    name: String,
    files: BTreeMap<String, String>,
  },
  Saved {
    id: String,
  },
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ThinkingLevel {
  Off,
  Minimal,
  Low,
  Medium,
  High,
  Xhigh,
  Max,
}

impl From<ThinkingLevel> for pi::ThinkingLevel {
  fn from(level: ThinkingLevel) -> Self {
    match level {
      ThinkingLevel::Off => Self::Off,
      ThinkingLevel::Minimal => Self::Minimal,
      ThinkingLevel::Low => Self::Low,
      ThinkingLevel::Medium => Self::Medium,
      ThinkingLevel::High => Self::High,
      ThinkingLevel::Xhigh => Self::Xhigh,
      ThinkingLevel::Max => Self::Max,
    }
  }
}

/// A started harness run. Dropping it stops the harness.
enum HarnessRun {
  Pi {
    process: PiProcess,
    events: PiEvents,
  },
  Claude {
    process: ClaudeProcess,
    events: ClaudeEvents,
  },
  Acp {
    events: AcpEvents,
  },
  Codex {
    events: CodexEvents,
  },
}

impl HarnessRun {
  async fn next(&mut self) -> Option<HarnessEvent> {
    match self {
      Self::Pi { events, .. } => events.next().await,
      Self::Claude { events, .. } => events.next().await,
      Self::Acp { events } => events.next().await,
      Self::Codex { events } => events.next().await,
    }
  }

  /// Asks the harness to stop. Its events then end with `run_end` `aborted`.
  async fn cancel(&mut self) -> anyhow::Result<()> {
    match self {
      Self::Pi { process, .. } => process.abort().await?,
      Self::Claude { process, .. } => process.interrupt()?,
      Self::Acp { events } => events.cancel()?,
      Self::Codex { events } => events.cancel(),
    }
    Ok(())
  }
}

pub async fn api_prompts_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let request = match uhttp::body::json::<PromptRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => return bad_request(res, &format!("invalid request body: {error}")),
  };
  start_prompt(res, ctx, request).await
}

/// Starts the request with [`start`] and responds with the run's id.
pub(super) async fn start_prompt(
  res: uhttp::Response,
  ctx: HandlerContext,
  request: PromptRequest,
) -> uhttp::HandlerResult {
  match start(ctx, request, &BTreeMap::new()).await? {
    Ok(started) => res
      .status(200)
      .json(serde_json::json!({ "id": started.id })),
    Err(Rejection::Invalid(error)) => bad_request(res, &error),
    Err(Rejection::ShuttingDown) => res
      .status(503)
      .json(serde_json::json!({ "error": "server is shutting down" })),
  }
}

/// Why a prompt was not started.
pub(super) enum Rejection {
  /// The request does not fit its harness, or refers to something not saved.
  Invalid(String),
  ShuttingDown,
}

/// A prompt whose harness has started.
pub(super) struct StartedPrompt {
  pub(super) id: String,
  /// Ends with the run, giving how it ended, or `None` if recording it failed.
  pub(super) finished: tokio::task::JoinHandle<Option<RunStatus>>,
}

/// Checks the request against its harness, looks up the saved system prompt and skills it refers
/// to and starts it with `env` added to the harness's environment.
pub(super) async fn start(
  HandlerContext {
    home_dir,
    config,
    prompts,
    skills_dir: saved_skills_dir,
    system_prompts_dir,
    db,
    runs,
    ..
  }: HandlerContext,
  mut request: PromptRequest,
  env: &BTreeMap<String, String>,
) -> anyhow::Result<Result<StartedPrompt, Rejection>> {
  let loaded = Arc::clone(&config.read());
  let Some(harness) = loaded
    .config
    .harnesses
    .iter()
    .find(|harness| harness.name == request.harness)
  else {
    return Ok(Err(Rejection::Invalid(format!(
      "unknown harness {}",
      request.harness
    ))));
  };
  let (claude_effort, codex_effort) = match efforts(harness.kind, request.thinking_level) {
    Ok(efforts) => efforts,
    Err(error) => return Ok(Err(Rejection::Invalid(error.to_owned()))),
  };
  if matches!(harness.kind, HarnessKind::Acp | HarnessKind::Opencode)
    && (request.model.is_some()
      || request.thinking_level.is_some()
      || request.system_prompt.is_some())
  {
    return Ok(Err(Rejection::Invalid(
      "model, thinking_level and system_prompt are not supported by acp and opencode harnesses"
        .to_owned(),
    )));
  }
  if let Err(error) =
    resolve_references(&saved_skills_dir, &system_prompts_dir, &mut request).await?
  {
    return Ok(Err(Rejection::Invalid(error)));
  }

  if runs.is_closed() {
    return Ok(Err(Rejection::ShuttingDown));
  }

  let started_at = unix_millis()?;
  let id = uuid::Uuid::new_v4().to_string();
  let (workspace, shared) = prompt_workspace(&home_dir, &id, &mut request);

  // Created before the harness starts, which can take minutes, so the concurrency key goes to the
  // latest request rather than to whichever harness happens to start last. A cancel sent while the
  // harness starts waits in `cancellation` until recording begins.
  let cancellation = prompts
    .cancellation(&id)
    .await
    .context("watching for prompt cancellation")?;
  register_prompt(&prompts, &id, &request, started_at).await?;

  let mut skill_dirs = Vec::new();
  let started = async {
    let (workdir, tmp_dir) = create_workspace(&workspace).await?;
    skill_dirs = skill::write(&skills_dir(harness.kind, &workdir), &request.skill_contents)
      .await
      .context("writing skills")?;
    start_harness(
      harness,
      &request,
      claude_effort,
      codex_effort,
      &workdir,
      &skill_dirs,
      &harness_env(&tmp_dir, env),
    )
    .await
  }
  .await;
  let run = match started {
    Ok(run) => run,
    Err(error) => {
      cleanup(&workspace, shared, &skill_dirs).await;
      if let Err(error) = prompts.finish(&id).await {
        eprintln!("unable to finish prompt {id}: {error:#}");
      }
      if let Err(error) = prompts.remove(&id).await {
        eprintln!("unable to remove prompt {id}: {error:#}");
      }
      return Err(error);
    }
  };

  let finished = runs.spawn({
    let id = id.clone();
    async move {
      let status = match record_events(&prompts, &id, run, cancellation).await {
        Ok(status) => {
          if let Err(error) = save_run(&db, &prompts, &id, &request, started_at, status).await {
            eprintln!("unable to save prompt {id}: {error:#}");
          }
          Some(status)
        }
        Err(error) => {
          eprintln!("stopped recording prompt {id}: {error:#}");
          None
        }
      };
      if let Err(error) = prompts.finish(&id).await {
        eprintln!("unable to finish prompt {id}: {error:#}");
      }
      cleanup(&workspace, shared, &skill_dirs).await;
      status
    }
  });

  Ok(Ok(StartedPrompt { id, finished }))
}

/// The workspace the prompt runs in, and whether it shares it with other prompts.
fn prompt_workspace(
  home_dir: &Path,
  id: &str,
  request: &mut PromptRequest,
) -> (PathBuf, bool) {
  match request.workspace.take() {
    Some(workspace) => (workspace, true),
    None => (home_dir.join("workspaces").join(id), false),
  }
}

/// Stores prompt `id` as running and cancels the running prompts it replaces through its
/// concurrency key.
async fn register_prompt(
  prompts: &PromptStream,
  id: &str,
  request: &PromptRequest,
  started_at: i64,
) -> anyhow::Result<()> {
  let running = RunningPrompt {
    id: id.to_owned(),
    title: request.title.clone(),
    harness: request.harness.clone(),
    model: request.model.clone(),
    thinking_level: request
      .thinking_level
      .map(|level| pi::ThinkingLevel::from(level).as_arg().to_owned()),
    system_prompt: request.system_prompt_content.clone(),
    system_prompt_try_replace: request.system_prompt_try_replace,
    prompt: request.prompt.clone(),
    metadata: request.metadata.clone(),
    concurrency_key: request.concurrency_key.clone(),
    started_at,
  };
  let replaced = prompts.create(&running).await.context("storing prompt")?;
  for replaced_id in replaced {
    if let Err(error) = prompts.cancel(&replaced_id).await {
      eprintln!("unable to cancel prompt {replaced_id}, replaced by {id}: {error:#}");
    }
  }
  Ok(())
}

/// Fills the request's system prompt and skill contents, looking up saved ones, then validates the
/// skills. The inner error says why the request is invalid.
async fn resolve_references(
  skills_dir: &Path,
  system_prompts_dir: &Path,
  request: &mut PromptRequest,
) -> anyhow::Result<Result<(), String>> {
  request.system_prompt_content = match request.system_prompt.take() {
    None => None,
    Some(SystemPromptReference::Inline { content }) => Some(content),
    Some(SystemPromptReference::Saved { id }) => {
      let Some(saved) = system_prompt_files::get(system_prompts_dir, &id).await? else {
        return Ok(Err(format!("unknown system prompt {id}")));
      };
      Some(saved.content)
    }
  };
  for reference in std::mem::take(&mut request.skills) {
    let skill = match reference {
      SkillReference::Inline { name, files } => Skill { name, files },
      SkillReference::Saved { id } => {
        let Some(saved) = skill_files::get(skills_dir, &id).await? else {
          return Ok(Err(format!("unknown skill {id}")));
        };
        Skill {
          name: saved.name,
          files: saved.files,
        }
      }
    };
    request.skill_contents.push(skill);
  }
  if let Err(error) = skill::validate(&request.skill_contents) {
    return Ok(Err(error.to_string()));
  }
  Ok(Ok(()))
}

fn efforts(
  kind: HarnessKind,
  thinking_level: Option<ThinkingLevel>,
) -> Result<(Option<ClaudeEffort>, Option<CodexEffort>), &'static str> {
  Ok((
    claude_effort(kind, thinking_level)?,
    codex_effort(kind, thinking_level)?,
  ))
}

fn claude_effort(
  kind: HarnessKind,
  thinking_level: Option<ThinkingLevel>,
) -> Result<Option<ClaudeEffort>, &'static str> {
  match (kind, thinking_level) {
    (HarnessKind::Pi | HarnessKind::Acp | HarnessKind::Opencode | HarnessKind::Codex, _)
    | (HarnessKind::Claude, None) => Ok(None),
    (HarnessKind::Claude, Some(ThinkingLevel::Off | ThinkingLevel::Minimal)) => {
      Err("thinking levels off and minimal are not supported by claude harnesses")
    }
    (HarnessKind::Claude, Some(ThinkingLevel::Low)) => Ok(Some(ClaudeEffort::Low)),
    (HarnessKind::Claude, Some(ThinkingLevel::Medium)) => Ok(Some(ClaudeEffort::Medium)),
    (HarnessKind::Claude, Some(ThinkingLevel::High)) => Ok(Some(ClaudeEffort::High)),
    (HarnessKind::Claude, Some(ThinkingLevel::Xhigh)) => Ok(Some(ClaudeEffort::Xhigh)),
    (HarnessKind::Claude, Some(ThinkingLevel::Max)) => Ok(Some(ClaudeEffort::Max)),
  }
}

fn codex_effort(
  kind: HarnessKind,
  thinking_level: Option<ThinkingLevel>,
) -> Result<Option<CodexEffort>, &'static str> {
  match (kind, thinking_level) {
    (HarnessKind::Pi | HarnessKind::Claude | HarnessKind::Acp | HarnessKind::Opencode, _)
    | (HarnessKind::Codex, None) => Ok(None),
    (HarnessKind::Codex, Some(ThinkingLevel::Off)) => {
      Err("thinking level off is not supported by codex harnesses")
    }
    (HarnessKind::Codex, Some(ThinkingLevel::Minimal)) => Ok(Some(CodexEffort::Minimal)),
    (HarnessKind::Codex, Some(ThinkingLevel::Low)) => Ok(Some(CodexEffort::Low)),
    (HarnessKind::Codex, Some(ThinkingLevel::Medium)) => Ok(Some(CodexEffort::Medium)),
    (HarnessKind::Codex, Some(ThinkingLevel::High)) => Ok(Some(CodexEffort::High)),
    (HarnessKind::Codex, Some(ThinkingLevel::Xhigh)) => Ok(Some(CodexEffort::Xhigh)),
    (HarnessKind::Codex, Some(ThinkingLevel::Max)) => Ok(Some(CodexEffort::Max)),
  }
}

/// Creates the working and temp directories under `workspace`, returning them in that order.
pub(super) async fn create_workspace(workspace: &Path) -> anyhow::Result<(PathBuf, PathBuf)> {
  let workdir = workspace.join("workdir");
  // Absolute, as a relative `TMPDIR` would resolve against the cwd of each process using it.
  let tmp_dir = std::path::absolute(workspace.join("tmp")).context("resolving temp directory")?;
  for dir in [&workdir, &tmp_dir] {
    tokio::fs::create_dir_all(dir)
      .await
      .with_context(|| format!("creating {}", dir.display()))?;
  }
  Ok((workdir, tmp_dir))
}

/// Points a harness, and the tools it runs, at `tmp_dir` for temporary files.
pub(super) fn tmp_env(tmp_dir: &Path) -> [(&'static str, &OsStr); 3] {
  let tmp_dir = tmp_dir.as_os_str();
  // Unix tools read `TMPDIR`, Windows tools `TMP` and then `TEMP`.
  [("TMPDIR", tmp_dir), ("TMP", tmp_dir), ("TEMP", tmp_dir)]
}

/// [`tmp_env`] followed by `env`.
fn harness_env<'a>(
  tmp_dir: &'a Path,
  env: &'a BTreeMap<String, String>,
) -> Vec<(&'a str, &'a OsStr)> {
  let mut harness_env = tmp_env(tmp_dir).to_vec();
  for (name, value) in env {
    harness_env.push((name.as_str(), OsStr::new(value)));
  }
  harness_env
}

/// Starts `harness` in `workdir`, with its skills in `skills` and `env` added to its environment,
/// and sends it the request's prompt.
async fn start_harness(
  harness: &HarnessConfig,
  request: &PromptRequest,
  claude_effort: Option<ClaudeEffort>,
  codex_effort: Option<CodexEffort>,
  workdir: &Path,
  skills: &[PathBuf],
  env: &[(&str, &OsStr)],
) -> anyhow::Result<HarnessRun> {
  let system_prompt = request.system_prompt_content.as_deref();
  let (replace_system_prompt, append_system_prompt) = if request.system_prompt_try_replace {
    (system_prompt, None)
  } else {
    (None, system_prompt)
  };

  let run = match harness.kind {
    HarnessKind::Pi => {
      let pi = PiProcess::spawn(
        &harness.bin,
        &PiOptions {
          cwd: Some(workdir),
          env,
          model: request.model.as_deref(),
          thinking_level: request.thinking_level.map(pi::ThinkingLevel::from),
          system_prompt: replace_system_prompt,
          append_system_prompt,
          skills,
          approve: true,
        },
      )
      .with_context(|| format!("starting harness {}", harness.name))?;
      let events = tokio::time::timeout(PI_TIMEOUT, pi.prompt(&request.prompt))
        .await
        .with_context(|| format!("timed out prompting harness {}", harness.name))?
        .with_context(|| format!("prompting harness {}", harness.name))?;
      HarnessRun::Pi {
        process: pi,
        events,
      }
    }
    HarnessKind::Claude => {
      let claude = ClaudeProcess::spawn(
        &harness.bin,
        &ClaudeOptions {
          cwd: Some(workdir),
          env,
          model: request.model.as_deref(),
          effort: claude_effort,
          system_prompt: replace_system_prompt,
          append_system_prompt,
          skip_permissions: true,
        },
      )
      .with_context(|| format!("starting harness {}", harness.name))?;
      let events = claude
        .prompt(&request.prompt)
        .with_context(|| format!("prompting harness {}", harness.name))?;
      HarnessRun::Claude {
        process: claude,
        events,
      }
    }
    HarnessKind::Codex => {
      let events = CodexProcess::spawn(
        &harness.bin,
        &CodexOptions {
          cwd: Some(workdir),
          env,
          model: request.model.as_deref(),
          effort: codex_effort,
          // `codex` can only add to its instructions, so a replacement is added too.
          developer_instructions: system_prompt,
          skip_permissions: true,
        },
      )
      .and_then(|codex| codex.prompt(&request.prompt))
      .with_context(|| format!("starting harness {}", harness.name))?;
      HarnessRun::Codex { events }
    }
    HarnessKind::Acp => {
      let args = &harness.args;
      start_acp(harness, request, workdir, env, args).await?
    }
    HarnessKind::Opencode => {
      let args = [&["acp".to_owned()][..], &harness.args].concat();
      start_acp(harness, request, workdir, env, &args).await?
    }
  };
  Ok(run)
}

/// Where a harness of `kind` looks for the skills in `workdir`.
fn skills_dir(
  kind: HarnessKind,
  workdir: &Path,
) -> PathBuf {
  match kind {
    HarnessKind::Pi => workdir.join(".pi").join("skills"),
    HarnessKind::Claude => workdir.join(".claude").join("skills"),
    HarnessKind::Acp | HarnessKind::Codex => workdir.join(".agents").join("skills"),
    HarnessKind::Opencode => workdir.join(".opencode").join("skills"),
  }
}

/// Starts an ACP agent with `args`.
async fn start_acp(
  harness: &HarnessConfig,
  request: &PromptRequest,
  workdir: &Path,
  env: &[(&str, &OsStr)],
  args: &[String],
) -> anyhow::Result<HarnessRun> {
  let acp = AcpProcess::spawn(
    &harness.bin,
    &AcpOptions {
      cwd: workdir,
      env,
      args,
    },
  )
  .with_context(|| format!("starting harness {}", harness.name))?;
  let events = tokio::time::timeout(ACP_TIMEOUT, acp.prompt(&request.prompt))
    .await
    .with_context(|| format!("timed out prompting harness {}", harness.name))?
    .with_context(|| format!("prompting harness {}", harness.name))?;
  Ok(HarnessRun::Acp { events })
}

/// Records the run's events until it ends and returns how it ended. On cancellation, asks the
/// harness to stop and gives it [`CANCEL_GRACE`] to do so. Takes `run` so the harness stops once
/// recording does.
async fn record_events(
  prompts: &PromptStream,
  id: &str,
  mut run: HarnessRun,
  mut cancellation: PromptCancellation,
) -> anyhow::Result<RunStatus> {
  let mut cancel_deadline = None;
  let mut end_status = None;
  loop {
    let next = if let Some(deadline) = cancel_deadline {
      let Ok(next) = tokio::time::timeout_at(deadline, run.next()).await else {
        eprintln!("prompt {id}: harness did not stop within {CANCEL_GRACE:?} of cancelling");
        break;
      };
      next
    } else {
      tokio::select! {
        next = run.next() => next,
        () = cancellation.requested() => {
          let now = tokio::time::Instant::now();
          cancel_deadline = Some(now.checked_add(CANCEL_GRACE).unwrap_or(now));
          match tokio::time::timeout(CANCEL_GRACE, run.cancel()).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("prompt {id}: unable to stop harness: {error:#}"),
            Err(_) => eprintln!("prompt {id}: harness did not acknowledge cancelling"),
          }
          continue;
        }
      }
    };
    let Some(event) = next else {
      break;
    };
    end_status = match &event {
      HarnessEvent::RunEnd { status } => Some(*status),
      _ => None,
    };
    record(prompts, id, event).await?;
  }

  if let Some(status) = end_status {
    return Ok(status);
  }
  if cancel_deadline.is_none() {
    let message = "harness stopped before finishing the run".to_owned();
    record(prompts, id, HarnessEvent::Error { message }).await?;
  }
  let status = if cancel_deadline.is_some() {
    RunStatus::Aborted
  } else {
    RunStatus::Failed
  };
  record(prompts, id, HarnessEvent::RunEnd { status }).await?;
  Ok(status)
}

async fn record(
  prompts: &PromptStream,
  id: &str,
  event: HarnessEvent,
) -> anyhow::Result<()> {
  let at = Some(unix_millis()?);
  prompts.append(id, RecordedEvent { at, event }).await?;
  Ok(())
}

/// Saves the ended run of prompt `id` to the history. Runs before the prompt is finished so a
/// delete cannot slip between the two.
async fn save_run(
  db: &sqlx::SqlitePool,
  prompts: &PromptStream,
  id: &str,
  request: &PromptRequest,
  started_at: i64,
  status: RunStatus,
) -> anyhow::Result<()> {
  let subscription = prompts
    .subscribe(id)
    .await?
    .context("prompt is no longer stored")?;
  repository::insert_prompt_run(
    db,
    &NewPromptRun {
      id,
      title: request.title.as_deref(),
      harness: &request.harness,
      model: request.model.as_deref(),
      thinking_level: request
        .thinking_level
        .map(|level| pi::ThinkingLevel::from(level).as_arg()),
      system_prompt: request.system_prompt_content.as_deref(),
      system_prompt_try_replace: request.system_prompt_try_replace,
      prompt: &request.prompt,
      metadata: request.metadata.as_ref(),
      concurrency_key: request.concurrency_key.as_deref(),
      status,
      started_at,
      finished_at: unix_millis()?,
      events: subscription.history(),
    },
  )
  .await?;
  Ok(())
}

fn unix_millis() -> anyhow::Result<i64> {
  let elapsed = SystemTime::now()
    .duration_since(SystemTime::UNIX_EPOCH)
    .context("system clock is before 1970")?;
  i64::try_from(elapsed.as_millis()).context("system clock is too far in the future")
}

pub(super) async fn remove_workspace(workspace: &Path) {
  if let Err(error) = tokio::fs::remove_dir_all(workspace).await {
    eprintln!(
      "unable to remove workspace {}: {error}",
      workspace.display()
    );
  }
}

/// Removes the workspace a prompt had to itself, or for a shared workspace only the skill
/// directories it wrote into it.
async fn cleanup(
  workspace: &Path,
  shared: bool,
  skill_dirs: &[PathBuf],
) {
  if !shared {
    remove_workspace(workspace).await;
    return;
  }
  for dir in skill_dirs {
    if let Err(error) = tokio::fs::remove_dir_all(dir).await {
      eprintln!(
        "unable to remove skill directory {}: {error}",
        dir.display()
      );
    }
  }
}

fn bad_request(
  res: uhttp::Response,
  error: &str,
) -> uhttp::HandlerResult {
  res.status(400).json(serde_json::json!({ "error": error }))
}
