use super::HandlerContext;
use super::history_cutoff;
use super::load_shared;
use super::session_email;
use super::text;
use crate::platform::chat;
use crate::repository;

pub async fn api_shared_share_id_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let share_id = req.params.get("shareId").map_or("", String::as_str);
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  match load(&ctx, share_id).await {
    Ok(Some(chat)) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(chat),
    Ok(None) => text(res, uhttp::StatusCode::NOT_FOUND, "not found"),
    Err(err) => {
      eprintln!("shared chat {email} {share_id}: {err:#}");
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
  share_id: &str,
) -> anyhow::Result<Option<serde_json::Value>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let mut conn = ctx.db.acquire().await?;
  let Some(shared) = load_shared(&mut conn, share_id, since).await? else {
    return Ok(None);
  };
  let summaries =
    repository::list_step_summaries(&mut conn, &shared.owner, &shared.history_key, &shared.id)
      .await?;
  let mut turns = chat::display_turns(&shared.messages);
  chat::add_summaries(&mut turns, &summaries);
  Ok(Some(serde_json::json!({
    "title": shared.title,
    "turns": turns,
  })))
}
