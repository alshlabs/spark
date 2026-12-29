use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::session_email;
use super::text;
use crate::platform::chat;
use crate::repository;

pub async fn api_conversations_id_share_delete(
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
  match unshare(&ctx, &email, id).await {
    Ok(()) => res.status(uhttp::StatusCode::NO_CONTENT).empty(),
    Err(err) => {
      eprintln!("stop sharing conversation {email} {id}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to stop sharing the chat",
      )
    }
  }
}

async fn unshare(
  ctx: &HandlerContext,
  email: &str,
  id: &str,
) -> anyhow::Result<()> {
  let mut tx = ctx.db.begin().await?;
  repository::unshare_conversation(&mut tx, email, PAGE_HISTORY_KEY, id).await?;
  tx.commit().await?;
  Ok(())
}
