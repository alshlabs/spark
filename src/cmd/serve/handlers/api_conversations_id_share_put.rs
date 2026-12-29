use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::history_cutoff;
use super::session_email;
use super::text;
use crate::platform::chat;
use crate::platform::chat::Message;
use crate::repository;

pub async fn api_conversations_id_share_put(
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
  match share(&ctx, &email, id).await {
    Ok(Some(share)) => res.status(uhttp::StatusCode::OK).json(share),
    Ok(None) => text(
      res,
      uhttp::StatusCode::NOT_FOUND,
      "this chat isn't saved: a new chat is saved after its first reply",
    ),
    Err(err) => {
      eprintln!("share conversation {email} {id}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to share the chat",
      )
    }
  }
}

async fn share(
  ctx: &HandlerContext,
  email: &str,
  id: &str,
) -> anyhow::Result<Option<serde_json::Value>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let mut tx = ctx.db.begin().await?;
  let Some(stored) =
    repository::get_conversation(&mut tx, email, PAGE_HISTORY_KEY, id, since).await?
  else {
    return Ok(None);
  };
  let messages: Vec<Message> = serde_json::from_str(&stored.messages)?;
  let total = chat::count_turns(&messages);
  let turns = i64::try_from(total)?;
  let share_id = uuid::Uuid::new_v4().to_string();
  let Some(share_id) =
    repository::share_conversation(&mut tx, email, PAGE_HISTORY_KEY, id, &share_id, turns).await?
  else {
    return Ok(None);
  };
  tx.commit().await?;
  Ok(Some(serde_json::json!({
    "shareId": share_id,
    "turns": total,
    "total": total,
  })))
}
