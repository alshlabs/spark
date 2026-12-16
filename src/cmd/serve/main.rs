use std::sync::Arc;

use anyhow::Context;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use uhttp::file_server::FileServer;
use uhttp::file_server::TranspileOptions;

use super::config;
use super::cron_scheduler;
use super::git_sync;
use super::handlers;
use super::log_expiry;
use super::middleware::auth;
use crate::platform::prompt_stream::PromptStream;
use crate::platform::quickjs;
use crate::platform::repository;
use crate::platform::repository::Role;
use crate::platform::workflow::ConcurrencyKeys;

#[derive(Debug, clap::Parser)]
pub struct ServeCommand {
  /// Address to bind the HTTP server to
  #[clap(long, default_value = "0.0.0.0")]
  pub address: std::net::IpAddr,
  /// Port to bind the HTTP server to
  #[clap(long, default_value_t = 8088)]
  pub port: u16,
  /// Spark home directory, containing `config.yml` [default: $HOME/.spark]
  #[clap(long, env = "SPARK_HOME")]
  pub spark_home_dir: Option<std::path::PathBuf>,
  /// Username of root, the user with every permission
  #[clap(long, env = "SPARK_ROOT_USERNAME", default_value = "root")]
  pub root_username: String,
  /// Password of root
  #[clap(long, env = "SPARK_ROOT_PASSWORD", hide_env_values = true)]
  pub root_password: String,
  /// Postgres database URL [default: SQLite at `data.db` in the Spark home directory]
  #[clap(long, env = "SPARK_DATABASE_URL", hide_env_values = true)]
  pub database_url: Option<String>,
}

// Initialization and orchestration stay inline so the whole startup reads in one place.
#[allow(clippy::too_many_lines)]
pub async fn main(args: &ServeCommand) -> anyhow::Result<()> {
  let home_dir = match &args.spark_home_dir {
    Some(dir) => dir.clone(),
    None => std::env::home_dir()
      .context("Cannot resolve home directory, set SPARK_HOME")?
      .join(".spark"),
  };

  let workflows_dir = home_dir.join("workflows");
  tokio::fs::create_dir_all(&workflows_dir)
    .await
    .with_context(|| format!("creating workflows directory {}", workflows_dir.display()))?;

  write_typescript_statics(&home_dir).await?;

  let config_path = home_dir.join("config.yml");
  let config_yaml = tokio::fs::read_to_string(&config_path)
    .await
    .with_context(|| format!("reading config {}", config_path.display()))?;
  let config = config::load(config_yaml)
    .await
    .with_context(|| format!("parsing config {}", config_path.display()))?;

  let db = if let Some(url) = &args.database_url {
    // Not the URL, which contains a password.
    repository::open_url(url)
      .await
      .context("opening the database at the configured URL")?
  } else {
    let db_path = home_dir.join("data.db");
    repository::open(&db_path)
      .await
      .with_context(|| format!("opening database {}", db_path.display()))?
  };
  repository::migrate_all(&db)
    .await
    .context("migrating database")?;
  repository::fail_interrupted_workflow_runs(&db)
    .await
    .context("failing workflow runs the last shutdown interrupted")?;

  let root_password_hash = repository::hash_password(&args.root_password)
    .await
    .context("hashing the root password")?;

  let runs = TaskTracker::new();
  let ctx = handlers::HandlerContext {
    skills_dir: Arc::new(home_dir.join("skills")),
    system_prompts_dir: Arc::new(home_dir.join("system_prompts")),
    home_dir: Arc::new(home_dir),
    workflows_dir: Arc::new(workflows_dir),
    config: Arc::new(parking_lot::RwLock::new(Arc::new(config))),
    prompts: PromptStream::default(),
    db,
    runs: runs.clone(),
    concurrency_keys: ConcurrencyKeys::default(),
    model_api_calls: Arc::default(),
    workflow_runs: Arc::default(),
    sync_git_home: Arc::default(),
    root_username: Arc::from(args.root_username.as_str()),
    root_password_hash: Arc::from(root_password_hash),
  };
  let scheduler_ctx = ctx.clone();
  let git_sync_ctx = ctx.clone();
  let log_expiry_ctx = ctx.clone();

  let mut app = uhttp::Router::new(ctx).with(uhttp::middleware::logger_default);

  app.get("/api/healthy/live", handlers::api_health_live_get);
  app.post("/api/login", handlers::api_login_post);
  app.post("/api/webhooks/:token", handlers::api_webhooks_token_post);
  app.get("/api/embed/prompts/:id", handlers::api_embed_prompts_id_get);
  app.get(
    "/api/embed/workflow-runs/:id",
    handlers::api_embed_workflow_runs_id_get,
  );
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/me", handlers::api_me_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .post("/api/logout", handlers::api_logout_post);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .put("/api/me/password", handlers::api_me_password_put);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/me/tokens", handlers::api_me_tokens_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .post("/api/me/tokens", handlers::api_me_tokens_post);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .delete("/api/me/tokens/:id", handlers::api_me_tokens_id_delete);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .post("/api/prompts", handlers::api_prompts_post);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/prompts", handlers::api_prompts_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/prompts/:id", handlers::api_prompts_id_get);
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .delete("/api/prompts/:id", handlers::api_prompts_id_delete);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .post(
      "/api/prompts/:id/cancel",
      handlers::api_prompts_id_cancel_post,
    );
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .post("/api/system-prompts", handlers::api_system_prompts_post);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/system-prompts", handlers::api_system_prompts_get);
  app.with(auth(&[Role::Read, Role::Write, Role::Admin])).get(
    "/api/system-prompts/:id",
    handlers::api_system_prompts_id_get,
  );
  app.with(auth(&[Role::Write, Role::Admin])).patch(
    "/api/system-prompts/:id",
    handlers::api_system_prompts_id_patch,
  );
  app.with(auth(&[Role::Write, Role::Admin])).delete(
    "/api/system-prompts/:id",
    handlers::api_system_prompts_id_delete,
  );
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .post("/api/skills", handlers::api_skills_post);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/skills", handlers::api_skills_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/skills/:id", handlers::api_skills_id_get);
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .patch("/api/skills/:id", handlers::api_skills_id_patch);
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .delete("/api/skills/:id", handlers::api_skills_id_delete);
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .post("/api/workflows", handlers::api_workflows_post);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/workflows", handlers::api_workflows_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/workflows/:id", handlers::api_workflows_id_get);
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .patch("/api/workflows/:id", handlers::api_workflows_id_patch);
  app
    .with(auth(&[Role::Write, Role::Admin]))
    .delete("/api/workflows/:id", handlers::api_workflows_id_delete);
  app.with(auth(&[Role::Write, Role::Admin])).post(
    "/api/workflows/:id/run",
    handlers::api_workflows_id_run_post,
  );
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/workflow-runs", handlers::api_workflow_runs_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/tasks", handlers::api_tasks_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/workflow-runs/:id", handlers::api_workflow_runs_id_get);
  app.with(auth(&[Role::Write, Role::Admin])).delete(
    "/api/workflow-runs/:id",
    handlers::api_workflow_runs_id_delete,
  );
  app.with(auth(&[Role::Write, Role::Admin])).post(
    "/api/workflow-runs/:id/cancel",
    handlers::api_workflow_runs_id_cancel_post,
  );
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/harnesses", handlers::api_harnesses_get);
  app
    .with(auth(&[Role::Read, Role::Write, Role::Admin]))
    .get("/api/model-apis", handlers::api_model_apis_get);
  app
    .with(auth(&[Role::Admin]))
    .get("/api/config", handlers::api_config_get);
  app
    .with(auth(&[Role::Admin]))
    .put("/api/config", handlers::api_config_put);
  app
    .with(auth(&[Role::Admin]))
    .get("/api/users", handlers::api_users_get);
  app
    .with(auth(&[Role::Admin]))
    .post("/api/users", handlers::api_users_post);
  app
    .with(auth(&[Role::Admin]))
    .get("/api/users/:id", handlers::api_users_id_get);
  app
    .with(auth(&[Role::Admin]))
    .patch("/api/users/:id", handlers::api_users_id_patch);
  app
    .with(auth(&[Role::Admin]))
    .delete("/api/users/:id", handlers::api_users_id_delete);
  app.get("/*", uhttp::without_context(file_server()?));

  let stop_serving = CancellationToken::new();
  let stop_scheduling = CancellationToken::new();

  let server = uhttp::Server::builder()
    .cancellation_token(stop_serving.clone())
    .handler(app.handler())
    .bind((args.address, args.port))
    .await?;

  println!("Serving on http://{}", server.local_addr());

  // The server keeps running until the remaining runs finish, so clients can follow and cancel them.
  let shutdown = async {
    shutdown_signal()
      .await
      .context("listening for shutdown signals")?;
    runs.close();
    stop_scheduling.cancel();
    eprintln!("Shutting down once {} running prompt(s) finish", runs.len());
    runs.wait().await;
    stop_serving.cancel();
    anyhow::Ok(())
  };

  let scheduling = async {
    cron_scheduler::run(scheduler_ctx, stop_scheduling.clone()).await;
    anyhow::Ok(())
  };

  let syncing = async {
    git_sync::run(git_sync_ctx, stop_scheduling.clone()).await;
    anyhow::Ok(())
  };

  let expiring = async {
    log_expiry::run(log_expiry_ctx, stop_scheduling.clone()).await;
    anyhow::Ok(())
  };

  tokio::try_join!(server.serve(), shutdown, scheduling, syncing, expiring)?;
  Ok(())
}

/// Writes the TypeScript editor files into `home_dir` when missing or different.
async fn write_typescript_statics(home_dir: &std::path::Path) -> anyhow::Result<()> {
  for (name, contents) in [
    ("tsconfig.json", quickjs::TS_CONFIG),
    ("tstypes.d.ts", quickjs::TS_TYPES),
  ] {
    let path = home_dir.join(name);
    match tokio::fs::read_to_string(&path).await {
      Ok(existing) if existing == contents => continue,
      Ok(_) => {}
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
      Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    }
    tokio::fs::write(&path, contents)
      .await
      .with_context(|| format!("writing {}", path.display()))?;
  }
  Ok(())
}

/// Resolves on Ctrl-C or, on Unix, `SIGTERM`.
async fn shutdown_signal() -> std::io::Result<()> {
  #[cfg(unix)]
  {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
      result = tokio::signal::ctrl_c() => result,
      _ = terminate.recv() => Ok(()),
    }
  }
  #[cfg(not(unix))]
  tokio::signal::ctrl_c().await
}

#[cfg(not(debug_assertions))]
fn file_server() -> anyhow::Result<uhttp::HandleFunc> {
  use uhttp::file_server::AsyncIncludeDirFileSystem;
  use uhttp::file_server::SourceMapMode;

  static STATIC_DIR: include_dir::Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/src/cmd/serve/web");

  FileServer::builder()
    .file_system(AsyncIncludeDirFileSystem::new(STATIC_DIR.clone()))
    .root_dir("")
    .compress(true)
    .implicit_extensions(true)
    .fallback_route("index.html")
    .fallback_status(uhttp::StatusCode::OK)
    .cache(Arc::default())
    .transpile(
      TranspileOptions::builder()
        .source_maps(SourceMapMode::Linked)
        .minify(true)
        .build(),
    )
    .build()
}

#[cfg(debug_assertions)]
fn file_server() -> anyhow::Result<uhttp::HandleFunc> {
  FileServer::builder()
    .root_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/cmd/serve/web"))
    .implicit_extensions(true)
    .fallback_route("index.html")
    .fallback_status(uhttp::StatusCode::OK)
    .transpile(TranspileOptions::builder().build())
    .build()
}
