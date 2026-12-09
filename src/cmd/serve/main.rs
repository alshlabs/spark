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
use crate::platform::prompt_stream::PromptStream;
use crate::platform::quickjs;
use crate::platform::repository;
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
}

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

  let db_path = home_dir.join("data.db");
  let db = repository::open(&db_path)
    .await
    .with_context(|| format!("opening database {}", db_path.display()))?;
  repository::migrate_all(&db)
    .await
    .context("migrating database")?;
  repository::fail_interrupted_workflow_runs(&db)
    .await
    .context("failing workflow runs the last shutdown interrupted")?;

  let runs = TaskTracker::new();
  let ctx = handlers::HandlerContext {
    skills_dir: Arc::new(home_dir.join("skills")),
    system_prompts_dir: Arc::new(home_dir.join("system_prompts")),
    home_dir: Arc::new(home_dir),
    workflows_dir: Arc::new(workflows_dir),
    config: Arc::new(parking_lot::RwLock::new(Arc::new(config))),
    prompts: PromptStream::open("prompts"),
    db,
    runs: runs.clone(),
    concurrency_keys: ConcurrencyKeys::default(),
    model_api_calls: Arc::default(),
    workflow_runs: Arc::default(),
    sync_git_home: Arc::default(),
  };
  let scheduler_ctx = ctx.clone();
  let git_sync_ctx = ctx.clone();
  let log_expiry_ctx = ctx.clone();

  let stop_serving = CancellationToken::new();
  let stop_scheduling = CancellationToken::new();

  let server = uhttp::Server::builder()
    .cancellation_token(stop_serving.clone())
    .handler(routes(ctx)?)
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

/// Registers the HTTP API and web UI routes.
fn routes(ctx: handlers::HandlerContext) -> anyhow::Result<uhttp::HandleFunc> {
  let mut app = uhttp::Router::new(ctx).with(uhttp::middleware::logger_default);

  app.get("/api/healthy/live", handlers::api_health_live_get);
  app.post("/api/prompts", handlers::api_prompts_post);
  app.get("/api/prompts", handlers::api_prompts_get);
  app.get("/api/prompts/:id", handlers::api_prompts_id_get);
  app.delete("/api/prompts/:id", handlers::api_prompts_id_delete);
  app.post(
    "/api/prompts/:id/cancel",
    handlers::api_prompts_id_cancel_post,
  );
  app.post("/api/system-prompts", handlers::api_system_prompts_post);
  app.get("/api/system-prompts", handlers::api_system_prompts_get);
  app.get(
    "/api/system-prompts/:id",
    handlers::api_system_prompts_id_get,
  );
  app.patch(
    "/api/system-prompts/:id",
    handlers::api_system_prompts_id_patch,
  );
  app.delete(
    "/api/system-prompts/:id",
    handlers::api_system_prompts_id_delete,
  );
  app.post("/api/skills", handlers::api_skills_post);
  app.get("/api/skills", handlers::api_skills_get);
  app.get("/api/skills/:id", handlers::api_skills_id_get);
  app.patch("/api/skills/:id", handlers::api_skills_id_patch);
  app.delete("/api/skills/:id", handlers::api_skills_id_delete);
  app.post("/api/workflows", handlers::api_workflows_post);
  app.get("/api/workflows", handlers::api_workflows_get);
  app.get("/api/workflows/:id", handlers::api_workflows_id_get);
  app.patch("/api/workflows/:id", handlers::api_workflows_id_patch);
  app.delete("/api/workflows/:id", handlers::api_workflows_id_delete);
  app.post(
    "/api/workflows/:id/run",
    handlers::api_workflows_id_run_post,
  );
  app.post("/api/webhooks/:token", handlers::api_webhooks_token_post);
  app.get("/api/workflow-runs", handlers::api_workflow_runs_get);
  app.get("/api/workflow-runs/:id", handlers::api_workflow_runs_id_get);
  app.delete(
    "/api/workflow-runs/:id",
    handlers::api_workflow_runs_id_delete,
  );
  app.post(
    "/api/workflow-runs/:id/cancel",
    handlers::api_workflow_runs_id_cancel_post,
  );
  app.get("/api/harnesses", handlers::api_harnesses_get);
  app.get("/api/model-apis", handlers::api_model_apis_get);
  app.get("/api/config", handlers::api_config_get);
  app.put("/api/config", handlers::api_config_put);
  app.get("/*", uhttp::without_context(file_server()?));
  Ok(app.handler())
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
