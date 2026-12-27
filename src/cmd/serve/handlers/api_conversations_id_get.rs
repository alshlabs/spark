use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::history_cutoff;
use super::session_email;
use super::text;
use crate::platform::chat;
use crate::platform::chat::Message;
use crate::repository;

pub async fn api_conversations_id_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let id = req.params.get("id").map_or("", String::as_str);
  if !chat::valid_conversation_id(id) {
    return text(res, uhttp::StatusCode::NOT_FOUND, "not found");
  }
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  match load(&ctx, &email, id).await {
    Ok(Some(conversation)) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(conversation),
    Ok(None) => text(res, uhttp::StatusCode::NOT_FOUND, "not found"),
    Err(err) => {
      eprintln!("conversation {email} {id}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to read the chat",
      )
    }
  }
}

async fn load(
  ctx: &HandlerContext,
  email: &str,
  id: &str,
) -> anyhow::Result<Option<serde_json::Value>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let mut conn = ctx.db.acquire().await?;
  let Some(stored) =
    repository::get_conversation(&mut conn, email, PAGE_HISTORY_KEY, id, since).await?
  else {
    return Ok(None);
  };
  let summaries = repository::list_step_summaries(&mut conn, email, PAGE_HISTORY_KEY, id).await?;
  let messages: Vec<Message> = serde_json::from_str(&stored.messages)?;
  let mcp_servers: Vec<String> = serde_json::from_str(&stored.mcp_servers)?;
  let mut turns = chat::display_turns(&messages);
  chat::add_summaries(&mut turns, &summaries);
  Ok(Some(serde_json::json!({
    "id": id,
    "title": stored.title,
    "turns": turns,
    "mcpServers": mcp_servers,
    "updatedAt": stored.updated_at,
    "pinned": stored.pinned,
  })))
}
