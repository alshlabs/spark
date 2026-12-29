mod api_chat_post;
mod api_config_get;
mod api_conversations_get;
mod api_conversations_id_delete;
mod api_conversations_id_get;
mod api_conversations_id_patch;
mod api_conversations_id_share_delete;
mod api_conversations_id_share_get;
mod api_conversations_id_share_put;
mod api_events_get;
mod api_health_live_get;
mod api_me_get;
mod api_me_patch;
mod api_models_get;
mod api_search_post;
mod api_shared_share_id_fork_post;
mod api_shared_share_id_get;
mod api_tools_get;
mod api_usage_get;
mod api_variables_name_delete;
mod api_variables_name_put;
mod iframe_api_chat_post;
mod iframe_api_config_get;
mod iframe_api_conversations_get;
mod iframe_api_conversations_id_delete;
mod iframe_api_conversations_id_get;
mod iframe_api_me_get;
mod iframe_api_tool_result_post;
mod iframe_debug_get;
mod iframe_files_get;
mod iframe_get;

use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;

pub use api_chat_post::api_chat_post;
pub use api_config_get::api_config_get;
pub use api_conversations_get::api_conversations_get;
pub use api_conversations_id_delete::api_conversations_id_delete;
pub use api_conversations_id_get::api_conversations_id_get;
pub use api_conversations_id_patch::api_conversations_id_patch;
pub use api_conversations_id_share_delete::api_conversations_id_share_delete;
pub use api_conversations_id_share_get::api_conversations_id_share_get;
pub use api_conversations_id_share_put::api_conversations_id_share_put;
pub use api_events_get::api_events_get;
pub use api_health_live_get::api_health_live_get;
pub use api_me_get::api_me_get;
pub use api_me_patch::api_me_patch;
pub use api_models_get::api_models_get;
pub use api_search_post::api_search_post;
pub use api_shared_share_id_fork_post::api_shared_share_id_fork_post;
pub use api_shared_share_id_get::api_shared_share_id_get;
pub use api_tools_get::api_tools_get;
pub use api_usage_get::api_usage_get;
pub use api_variables_name_delete::api_variables_name_delete;
pub use api_variables_name_put::api_variables_name_put;
pub use iframe_api_chat_post::iframe_api_chat_post;
pub use iframe_api_config_get::iframe_api_config_get;
pub use iframe_api_conversations_get::iframe_api_conversations_get;
pub use iframe_api_conversations_id_delete::iframe_api_conversations_id_delete;
pub use iframe_api_conversations_id_get::iframe_api_conversations_id_get;
pub use iframe_api_me_get::iframe_api_me_get;
pub use iframe_api_tool_result_post::iframe_api_tool_result_post;
pub use iframe_debug_get::iframe_debug_get;
pub use iframe_files_get::iframe_files_get;
pub use iframe_get::iframe_get;
use reqwest::header::HeaderMap;
use sqlx::AnyConnection;
use sqlx::AnyPool;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;

use crate::platform::bifrost::VirtualKeys;
use crate::platform::chat;
use crate::platform::chat::ChatRequest;
use crate::platform::chat::Conversations;
use crate::platform::chat::LiveChats;
use crate::platform::chat::LiveEvent;
use crate::platform::chat::Message;
use crate::platform::chat::PendingToolCalls;
use crate::platform::chat::Steps;
use crate::platform::chat::TurnConfig;
use crate::platform::identity::IdentityError;
use crate::platform::identity::email_from;
use crate::platform::token_cipher::TokenCipher;
use crate::repository;
use crate::repository::UserVariable;

const NAMING_TIMEOUT: Duration = Duration::from_secs(30);

/// Simple object passed into handlers as state.
#[derive(Clone)]
pub struct HandlerContext {
  pub keys: Arc<VirtualKeys>,
  pub conversations: Arc<Conversations>,
  pub live: Arc<LiveChats>,
  pub pending: Arc<PendingToolCalls>,
  pub turn: Arc<TurnConfig>,
  /// Names new chats and summarizes tool calls; `None` leaves chats named after
  /// their first message.
  pub naming_model: Option<Arc<str>>,
  /// The app's name, shown in the browser tab and the sidebar at `/`.
  pub title: Arc<str>,
  /// The embedded chat's name, shown in the frame.
  pub iframe_name: Arc<str>,
  pub db: AnyPool,
  /// `None` when users can't save variables, for lack of a key.
  pub token_cipher: Option<Arc<TokenCipher>>,
  /// Saved conversations expire this long after their last turn.
  pub history_ttl: Duration,
  /// The `Content-Security-Policy` of the frame's files: who may embed it.
  pub frame_ancestors: reqwest::header::HeaderValue,
  /// Every request is this user, whatever the proxy says (local testing).
  pub debug_user_email: Option<Arc<str>>,
  pub files: Arc<uhttp::HandleFunc>,
}

/// A failure answered with a status and a plain-text message.
pub struct Refusal {
  pub status: uhttp::StatusCode,
  pub message: String,
}

/// The caller's email, from the `X-Forwarded-Email` header the proxy sets.
pub fn session_email(
  ctx: &HandlerContext,
  headers: &HeaderMap,
) -> Result<String, Refusal> {
  if let Some(email) = &ctx.debug_user_email {
    return Ok(email.to_string());
  }
  email_from(headers).map_err(|err| {
    println!("identity: {err}");
    Refusal {
      status: match err {
        IdentityError::NoSession => uhttp::StatusCode::UNAUTHORIZED,
        IdentityError::Ambiguous | IdentityError::Malformed(_) => uhttp::StatusCode::FORBIDDEN,
      },
      message: err.to_string(),
    }
  })
}

/// The caller's email, Bifrost key, and whether the key was just created.
pub async fn session_user(
  ctx: &HandlerContext,
  headers: &HeaderMap,
) -> Result<(String, String, bool), Refusal> {
  let email = session_email(ctx, headers)?;
  match ctx.keys.key_for(&email).await {
    Ok((key, created)) => Ok((email, key, created)),
    Err(err) => {
      println!("key for {email}: {err}");
      Err(Refusal {
        status: uhttp::StatusCode::BAD_GATEWAY,
        message: err.to_string(),
      })
    }
  }
}

/// The variables `email` has set, decrypted. Those saved with another key are
/// left out, so that the user sets them again.
pub async fn user_variables(
  ctx: &HandlerContext,
  email: &str,
) -> anyhow::Result<Vec<UserVariable>> {
  let Some(cipher) = &ctx.token_cipher else {
    return Ok(Vec::new());
  };
  let mut variables = Vec::new();
  for saved in repository::list_user_variables(&mut *ctx.db.acquire().await?, email).await? {
    match cipher.open(email, &saved.name, &saved.value) {
      Ok(value) => variables.push(UserVariable { value, ..saved }),
      Err(err) => eprintln!("{} of {email}: {err}", saved.name),
    }
  }
  Ok(variables)
}

/// Reads at most `limit` bytes of a request body; `None` if it is longer.
pub async fn read_body(
  body: &mut (impl AsyncRead + Unpin),
  limit: u64,
) -> std::io::Result<Option<Vec<u8>>> {
  let mut buf = Vec::new();
  body
    .take(limit.saturating_add(1))
    .read_to_end(&mut buf)
    .await?;
  if u64::try_from(buf.len()).map_or(true, |len| len > limit) {
    return Ok(None);
  }
  Ok(Some(buf))
}

/// A plain-text response.
pub fn text(
  res: uhttp::Response,
  status: uhttp::StatusCode,
  message: &str,
) -> uhttp::HandlerResult {
  res
    .status(status)
    .header(uhttp::headers::CONTENT_TYPE, "text/plain; charset=utf-8")
    .body(format!("{message}\n"))
}

/// Unix seconds before which a conversation last updated and unpinned has expired.
pub fn history_cutoff(ttl: Duration) -> anyhow::Result<i64> {
  let now = unix_now()?;
  now
    .checked_sub(i64::try_from(ttl.as_secs())?)
    .ok_or_else(|| anyhow::anyhow!("history ttl out of range"))
}

/// The current time in Unix seconds.
pub fn unix_now() -> anyhow::Result<i64> {
  Ok(i64::try_from(
    SystemTime::now()
      .duration_since(SystemTime::UNIX_EPOCH)?
      .as_secs(),
  )?)
}

/// The history key that chats at `/` are saved under.
pub const PAGE_HISTORY_KEY: &str = "";

/// Which history an `/iframe` request is about: the key the host page chose,
/// compared exactly.
pub fn history_key(req: &uhttp::Request) -> Result<String, Refusal> {
  req
    .headers
    .get("x-chat-history-key")
    .and_then(|v| v.to_str().ok())
    .filter(|key| valid_history_key(key))
    .map(str::to_owned)
    .ok_or_else(|| Refusal {
      status: uhttp::StatusCode::BAD_REQUEST,
      message: "bad request: X-Chat-History-Key must be 1 to 260 visible ASCII characters"
        .to_owned(),
    })
}

/// Whether `key` may name a history. An empty one is `PAGE_HISTORY_KEY`, which
/// no frame may use. `integration.ts` has the same rule.
pub fn valid_history_key(key: &str) -> bool {
  (1..=260).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

/// The in-memory key of `email`'s conversation `id` under `history_key`. Spaces
/// separate the parts, as none of them can contain one.
pub fn conversation_key(
  email: &str,
  history_key: &str,
  id: &str,
) -> String {
  format!("{email} {history_key} {id}")
}

/// A name for the new chat that `request` starts; `None` without a naming
/// model or if it fails.
pub async fn generate_title(
  ctx: &HandlerContext,
  email: &str,
  key: &str,
  request: &ChatRequest,
) -> Option<String> {
  let model = ctx.naming_model.as_deref()?;
  let naming = async {
    let naming = naming_request(ctx, email, request, model).await;
    chat::name_conversation(&ctx.turn, key, &naming).await
  };
  match tokio::time::timeout(NAMING_TIMEOUT, naming).await {
    Ok(Ok(title)) => Some(title),
    Ok(Err(err)) => {
      eprintln!("naming chat {email} {}: {err}", request.conversation);
      None
    }
    Err(_) => {
      eprintln!("naming chat {email} {}: timed out", request.conversation);
      None
    }
  }
}

/// One line that says what `steps` of the reply to `request` did; `None`
/// without a naming model or if it fails.
pub async fn generate_summary(
  ctx: &HandlerContext,
  email: &str,
  key: &str,
  request: &ChatRequest,
  steps: &Steps,
) -> Option<String> {
  let model = ctx.naming_model.as_deref()?;
  let summarizing = async {
    let naming = naming_request(ctx, email, request, model).await;
    chat::summarize_steps(&ctx.turn, key, &naming, steps).await
  };
  match tokio::time::timeout(NAMING_TIMEOUT, summarizing).await {
    Ok(Ok(summary)) => Some(summary),
    Ok(Err(err)) => {
      eprintln!("summarizing steps {email} {}: {err}", request.conversation);
      None
    }
    Err(_) => {
      eprintln!(
        "summarizing steps {email} {}: timed out",
        request.conversation
      );
      None
    }
  }
}

/// A request to the naming `model` about the chat of `request`, with the model's settings.
async fn naming_request(
  ctx: &HandlerContext,
  email: &str,
  request: &ChatRequest,
  model: &str,
) -> ChatRequest {
  let mut naming = ChatRequest {
    conversation: request.conversation.clone(),
    message: request.message.clone(),
    model: model.to_owned(),
    ..ChatRequest::default()
  };
  match ctx.keys.models_for(email).await {
    Ok(models) => {
      if let Some(listed) = models.into_iter().find(|m| m.name == model) {
        naming.temperature = listed.settings.temperature;
        naming.top_p = listed.settings.top_p;
        // The config lists the lowest level first, and one line needs no more.
        naming.reasoning_level = listed
          .reasoning_levels
          .into_iter()
          .next()
          .unwrap_or_default();
      }
    }
    Err(err) => eprintln!("naming model settings for {email}: {err}"),
  }
  naming
}

/// Gives the saved chat that `request` started its generated `title`, unless
/// the user renamed or deleted it; whether it did.
pub async fn save_title(
  ctx: &HandlerContext,
  email: &str,
  history_key: &str,
  request: &ChatRequest,
  title: &str,
) -> bool {
  let renamed = async {
    let mut tx = ctx.db.begin().await?;
    let renamed = repository::rename_conversation_from(
      &mut tx,
      email,
      history_key,
      &request.conversation,
      &chat::conversation_title(&request.message),
      title,
    )
    .await?;
    tx.commit().await?;
    anyhow::Ok(renamed)
  };
  match renamed.await {
    Ok(renamed) => renamed,
    Err(err) => {
      eprintln!(
        "chat {email} {}: saving its name: {err:#}",
        request.conversation
      );
      false
    }
  }
}

/// Tells `email`'s open tabs that their saved chat `id` at `/` is new or changed.
pub async fn publish_chat(
  ctx: &HandlerContext,
  email: &str,
  id: &str,
) {
  let publish = async {
    let mut conn = ctx.db.acquire().await?;
    if let Some(chat) =
      repository::get_conversation_summary(&mut conn, email, PAGE_HISTORY_KEY, id).await?
    {
      ctx.live.publish(
        email,
        LiveEvent::Chat {
          id: chat.id,
          title: chat.title,
          updated_at: chat.updated_at,
          pinned: chat.pinned,
        },
      )?;
    }
    anyhow::Ok(())
  };
  if let Err(err) = publish.await {
    eprintln!("chat {email} {id}: telling open tabs: {err:#}");
  }
}

/// A shared chat cut to its shared turns.
pub struct SharedChat {
  pub owner: String,
  pub history_key: String,
  pub id: String,
  pub title: String,
  pub model: String,
  pub messages: Vec<Message>,
}

/// Reads the chat shared as `share_id`, cut to its shared turns; `None` if it
/// is not shared or has expired.
pub async fn load_shared(
  conn: &mut AnyConnection,
  share_id: &str,
  since: i64,
) -> anyhow::Result<Option<SharedChat>> {
  let Some(shared) = repository::get_shared_conversation(conn, share_id, since).await? else {
    return Ok(None);
  };
  let shared_turns = usize::try_from(shared.shared_turns)
    .map_err(|err| anyhow::anyhow!("shared turns out of range: {err}"))?;
  let mut messages: Vec<Message> = serde_json::from_str(&shared.messages)?;
  chat::keep_turns(&mut messages, shared_turns);
  Ok(Some(SharedChat {
    owner: shared.owner,
    history_key: shared.history_key,
    id: shared.id,
    title: shared.title,
    model: shared.model,
    messages,
  }))
}
