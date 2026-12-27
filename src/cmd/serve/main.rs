use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use sqlx::AnyPool;
use sqlx::any::AnyPoolOptions;
use uhttp::file_server::FileServer;
use uhttp::file_server::TranspileOptions;

use super::app_icon;
use super::app_icon::AppIcon;
use super::config::Config;
use super::handlers;
use crate::platform::bifrost::VirtualKeys;
use crate::platform::chat::Conversations;
use crate::platform::chat::LiveChats;
use crate::platform::chat::PendingToolCalls;
use crate::platform::chat::TurnConfig;
use crate::platform::token_cipher::TokenCipher;
use crate::repository;

/// Sent as `User-Agent` on every outgoing request (Bifrost, MCP servers).
const USER_AGENT: &str = "Spark Chat";

#[derive(Debug, clap::Parser)]
pub struct ServeCommand {
  /// Address to bind the HTTP server to. Only the authenticating proxy may reach it: `X-Forwarded-Email` is trusted from anyone who can
  #[clap(long, default_value = "127.0.0.1")]
  pub address: std::net::IpAddr,
  /// Port to bind the HTTP server to
  #[clap(long, default_value_t = 8080)]
  pub port: u16,
  /// Bifrost base URL (inference and the admin API)
  #[clap(
    long,
    env = "SPARK_BIFROST_URL",
    default_value = "http://localhost:5050"
  )]
  pub bifrost_url: String,
  /// Bifrost admin username, to find and create users' virtual keys
  #[clap(long, env = "SPARK_BIFROST_ADMIN_USERNAME")]
  pub bifrost_admin_username: String,
  /// Bifrost admin password
  #[clap(long, env = "SPARK_BIFROST_ADMIN_PASSWORD", hide_env_values = true)]
  pub bifrost_admin_password: String,
  /// YAML file with the app's name and icon (`app`), the models to offer (`model_config`; none without it), the names to report usage under (`model_reporting_mappings`), the MCP servers (`mcp_servers`; none without it), those on by default (`default_enabled_mcps`), the model that names new chats and summarizes tool calls (`naming_model`), and the embedded chat's name and the sites that may embed it (`iframe`)
  #[clap(long, env = "SPARK_CONFIG_FILE")]
  pub config_file: Option<PathBuf>,
  /// MCP servers host pages may request: names in the config file (comma-separated)
  #[clap(long, env = "SPARK_MCP_CLIENTS", default_value = "")]
  pub mcp_clients: String,
  /// Most tool rounds per turn
  #[clap(long, env = "SPARK_MAX_TOOL_ROUNDS", default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..))]
  pub max_tool_rounds: u32,
  /// Tool results longer than this many bytes are truncated
  #[clap(long, env = "SPARK_MAX_TOOL_RESULT_CHARS", default_value_t = 20000, value_parser = clap::value_parser!(u32).range(1..))]
  pub max_tool_result_chars: u32,
  /// Database for saved conversations (`postgres://…` or `sqlite:…`); the default keeps them in memory until exit
  #[clap(
    long,
    env = "SPARK_DATABASE_URL",
    default_value = IN_MEMORY_DATABASE
  )]
  pub database_url: String,
  /// File holding the database password, used in place of one in the URL
  #[clap(long, env = "SPARK_DATABASE_PASSWORD_FILE")]
  pub database_password_file: Option<PathBuf>,
  /// File holding the key that encrypts the values users save for MCP servers that need them (32 bytes in base64). Required if a server does, except with the default in-memory database
  #[clap(long, env = "SPARK_TOKEN_KEY_FILE")]
  pub token_key_file: Option<PathBuf>,
  /// Days a saved conversation is kept after its last message, or after it was unpinned if later; pinned ones don't expire
  #[clap(long, env = "SPARK_HISTORY_TTL_DAYS", default_value_t = 30, value_parser = clap::value_parser!(u16).range(1..))]
  pub history_ttl_days: u16,
  /// Treat every request as this user whatever the proxy says (local testing only)
  #[clap(long, env = "SPARK_DEBUG_USER_EMAIL")]
  pub debug_user_email: Option<String>,
}

const IN_MEMORY_DATABASE: &str = "sqlite::memory:";
const CONVERSATION_TTL: Duration = Duration::from_hours(6);
const REAP_INTERVAL: Duration = Duration::from_mins(10);
const DB_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

// Initialization and orchestration stay inline so the whole startup reads in one place.
#[allow(clippy::too_many_lines)]
pub async fn main(args: &ServeCommand) -> anyhow::Result<()> {
  let bifrost_url = args.bifrost_url.trim_end_matches('/').to_owned();
  let mcp_clients: Vec<String> = args
    .mcp_clients
    .split(',')
    .map(str::trim)
    .filter(|c| !c.is_empty())
    .map(str::to_owned)
    .collect();
  let debug_user_email = args
    .debug_user_email
    .as_deref()
    .map(|e| e.trim().to_lowercase())
    .filter(|e| !e.is_empty());

  let short_http = reqwest::Client::builder()
    .user_agent(USER_AGENT)
    .timeout(Duration::from_secs(30))
    .build()?;
  let long_http = reqwest::Client::builder()
    .user_agent(USER_AGENT)
    .timeout(Duration::from_mins(10))
    .build()?;

  let history_ttl = Duration::from_hours(u64::from(args.history_ttl_days).saturating_mul(24));
  let db = connect_database(&args.database_url, args.database_password_file.as_deref()).await?;

  let config = match &args.config_file {
    Some(path) => {
      let yaml = tokio::fs::read_to_string(path)
        .await
        .with_context(|| format!("reading {}", path.display()))?;
      Config::from_yaml(&yaml).with_context(|| path.display().to_string())?
    }
    None => Config::default(),
  };
  for name in &mcp_clients {
    anyhow::ensure!(
      config.mcp_servers.contains(name),
      "--mcp-clients: {name} is not in the config file"
    );
  }
  let token_cipher = match &args.token_key_file {
    Some(path) => {
      let key = tokio::fs::read_to_string(path)
        .await
        .with_context(|| format!("reading {}", path.display()))?;
      Some(TokenCipher::from_base64(&key).with_context(|| path.display().to_string())?)
    }
    None if args.database_url == IN_MEMORY_DATABASE => Some(TokenCipher::random()?),
    None => None,
  };

  for tool in config.mcp_servers.tools() {
    anyhow::ensure!(
      !tool.restricted || !mcp_clients.iter().any(|name| name == tool.server),
      "--mcp-clients: {} has `allowed_users`, which isn't supported for host pages",
      tool.server
    );
    if !tool.needs.is_empty() {
      anyhow::ensure!(
        token_cipher.is_some(),
        "{} has `needs` in the config file, so --token-key-file is required",
        tool.server
      );
      anyhow::ensure!(
        !mcp_clients.iter().any(|name| name == tool.server),
        "--mcp-clients: {} has `needs`, which host pages can't ask for",
        tool.server
      );
    }
  }

  let icon = match (&args.config_file, &config.icon_path) {
    (Some(config_file), Some(path)) => {
      let path = config_file.with_file_name("").join(path);
      let bytes = tokio::fs::read(&path)
        .await
        .with_context(|| format!("reading the app icon {}", path.display()))?;
      Some(AppIcon::new(bytes).with_context(|| format!("the app icon {}", path.display()))?)
    }
    _ => None,
  };
  let manifest = app_icon::manifest(&config.title, icon.as_ref())?;

  let conversations = Arc::new(Conversations::default());
  let ctx = handlers::HandlerContext {
    keys: Arc::new(VirtualKeys::new(
      short_http,
      bifrost_url.clone(),
      args.bifrost_admin_username.clone(),
      args.bifrost_admin_password.clone(),
      config.models,
    )),
    conversations: Arc::clone(&conversations),
    live: Arc::new(LiveChats::default()),
    pending: Arc::new(PendingToolCalls::default()),
    turn: Arc::new(TurnConfig {
      http: long_http,
      bifrost_url,
      mcp_clients: mcp_clients.clone(),
      mcp_servers: config.mcp_servers,
      max_tool_rounds: args.max_tool_rounds,
      max_result_chars: usize::try_from(args.max_tool_result_chars)?,
    }),
    naming_model: config.naming_model.map(Arc::from),
    title: Arc::from(config.title),
    iframe_name: Arc::from(config.iframe_name),
    frame_ancestors: reqwest::header::HeaderValue::from_str(&config.frame_ancestors)?,
    db: db.clone(),
    token_cipher: token_cipher.map(Arc::new),
    history_ttl,
    debug_user_email: debug_user_email.as_deref().map(Arc::from),
    files: Arc::new(web_files()?),
  };

  let mut app = uhttp::Router::new(ctx).with(uhttp::middleware::logger_default);

  app.get("/api/healthy/live", handlers::api_health_live_get);
  app.get("/api/config", handlers::api_config_get);
  app.get("/api/me", handlers::api_me_get);
  app.patch("/api/me", handlers::api_me_patch);
  app.get("/api/models", handlers::api_models_get);
  app.get("/api/tools", handlers::api_tools_get);
  app.get("/api/usage", handlers::api_usage_get);
  app.put("/api/variables/:name", handlers::api_variables_name_put);
  app.delete("/api/variables/:name", handlers::api_variables_name_delete);
  app.post("/api/chat", handlers::api_chat_post);
  app.get("/api/events", handlers::api_events_get);
  app.get("/api/conversations", handlers::api_conversations_get);
  app.get("/api/conversations/:id", handlers::api_conversations_id_get);
  app.patch(
    "/api/conversations/:id",
    handlers::api_conversations_id_patch,
  );
  app.delete(
    "/api/conversations/:id",
    handlers::api_conversations_id_delete,
  );
  app.post("/api/search", handlers::api_search_post);
  app.get("/iframe", handlers::iframe_get);
  app.get("/iframe/", handlers::iframe_files_get);
  app.get("/iframe/debug", handlers::iframe_debug_get);
  app.get("/iframe/api/config", handlers::iframe_api_config_get);
  app.get("/iframe/api/me", handlers::iframe_api_me_get);
  app.post("/iframe/api/chat", handlers::iframe_api_chat_post);
  app.post(
    "/iframe/api/tool-result",
    handlers::iframe_api_tool_result_post,
  );
  app.get(
    "/iframe/api/conversations",
    handlers::iframe_api_conversations_get,
  );
  app.get(
    "/iframe/api/conversations/:id",
    handlers::iframe_api_conversations_id_get,
  );
  app.delete(
    "/iframe/api/conversations/:id",
    handlers::iframe_api_conversations_id_delete,
  );
  if let Some(icon) = icon {
    for path in ["/favicon.ico", "/iframe/favicon.ico"] {
      app.get(
        path,
        uhttp::without_context(fixed_file(icon.content_type, icon.bytes.clone())),
      );
    }
  }
  app.get(
    "/manifest.json",
    uhttp::without_context(fixed_file("application/manifest+json", manifest)),
  );
  app.get("/iframe/*", handlers::iframe_files_get);
  app.get("/*", uhttp::without_context(web_files()?));

  let server = uhttp::Server::builder()
    .handler(app.handler())
    .bind((args.address, args.port))
    .await?;

  println!(
    "Serving on http://{} (mcp clients {:?}, identity from X-Forwarded-Email)",
    server.local_addr(),
    mcp_clients
  );
  if let Some(email) = &debug_user_email {
    eprintln!(
      "WARNING: --debug-user-email is set: every request is treated as {email} whatever the proxy says. Never use this in production."
    );
  }

  tokio::select! {
    result = server.serve() => result?,
    () = remove_old_conversations(&conversations, &db, history_ttl) => {}
  }

  Ok(())
}

/// Connects to `url` (with the password in `password_file`, if given) and
/// migrates the schema.
async fn connect_database(
  url: &str,
  password_file: Option<&Path>,
) -> anyhow::Result<AnyPool> {
  sqlx::any::install_default_drivers();
  let mut url = url.to_owned();
  if let Some(path) = password_file {
    let password = tokio::fs::read_to_string(path)
      .await
      .with_context(|| format!("reading {}", path.display()))?;
    let mut parsed = reqwest::Url::parse(&url).context("parsing --database-url")?;
    parsed
      .set_password(Some(password.trim_end()))
      .map_err(|()| anyhow::anyhow!("--database-url cannot carry a password"))?;
    url = parsed.into();
  }
  // An in-memory SQLite database lives as long as its connection, so keep exactly one open.
  let options = if url.starts_with("sqlite:") {
    AnyPoolOptions::new()
      .max_connections(1)
      .min_connections(1)
      .idle_timeout(None)
      .max_lifetime(None)
  } else {
    AnyPoolOptions::new().max_connections(5)
  };
  let db = options
    .acquire_timeout(DB_ACQUIRE_TIMEOUT)
    .connect(&url)
    .await
    .context("connecting to the database")?;
  let mut tx = db.begin().await?;
  repository::migrate_all(&mut tx).await?;
  tx.commit().await?;
  Ok(db)
}

/// Every 10 minutes: drops idle conversations from memory and deletes saved
/// ones older than `history_ttl`.
async fn remove_old_conversations(
  conversations: &Conversations,
  db: &AnyPool,
  history_ttl: Duration,
) {
  let mut interval = tokio::time::interval(REAP_INTERVAL);
  loop {
    interval.tick().await;
    if let Err(err) = conversations.remove_idle(CONVERSATION_TTL) {
      eprintln!("removing idle conversations: {err}");
    }
    match delete_expired(db, history_ttl).await {
      Ok(0) => {}
      Ok(n) => println!("deleted {n} expired conversations"),
      Err(err) => eprintln!("deleting expired conversations: {err:#}"),
    }
  }
}

async fn delete_expired(
  db: &AnyPool,
  history_ttl: Duration,
) -> anyhow::Result<u64> {
  let before = handlers::history_cutoff(history_ttl)?;
  let mut tx = db.begin().await?;
  let n = repository::delete_conversations_before(&mut tx, before).await?;
  tx.commit().await?;
  Ok(n)
}

/// Serves `bytes`, which only change when the server restarts.
fn fixed_file(
  content_type: &'static str,
  bytes: Vec<u8>,
) -> uhttp::HandleFunc {
  Box::new(move |_req, res| {
    let bytes = bytes.clone();
    Box::pin(async move {
      res
        .status(uhttp::StatusCode::OK)
        .header(uhttp::headers::CONTENT_TYPE, content_type)
        .header(uhttp::headers::CACHE_CONTROL, "no-cache")
        .body(bytes)
    })
  })
}

/// The files of `web/`. Browsers keep vendored ones for good: their names
/// change with their content.
fn web_files() -> anyhow::Result<uhttp::HandleFunc> {
  let files = file_server()?;
  Ok(Box::new(move |req, res| {
    let path = req.uri.path();
    // Licences have no extension, and no hash.
    let hashed = path.starts_with("/vendor/") && Path::new(path).extension().is_some();
    let response = files(req, res);
    Box::pin(async move {
      let mut response = response.await?;
      // Unknown paths get index.html.
      let found = !response
        .headers()
        .get(uhttp::headers::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
      if hashed && found {
        response.headers_mut().insert(
          reqwest::header::CACHE_CONTROL,
          reqwest::header::HeaderValue::from_static("max-age=31536000, immutable"),
        );
      }
      Ok(response)
    })
  }))
}

#[cfg(not(debug_assertions))]
fn file_server() -> anyhow::Result<uhttp::HandleFunc> {
  use uhttp::file_server::AsyncIncludeDirFileSystem;
  use uhttp::file_server::ETagStrategy;
  use uhttp::file_server::SourceMapMode;

  static STATIC_DIR: include_dir::Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/src/cmd/serve/web");

  FileServer::builder()
    .file_system(AsyncIncludeDirFileSystem::new(STATIC_DIR.clone()))
    .root_dir("")
    // Embedded files have no modification time.
    .etag(ETagStrategy::Hash)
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
