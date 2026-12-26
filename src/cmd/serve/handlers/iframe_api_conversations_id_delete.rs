use super::HandlerContext;
use super::conversation_host;
use super::conversation_key;
use super::session_email;
use super::text;
use crate::platform::chat;
use crate::repository;

pub async fn iframe_api_conversations_id_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let id = req.params.get("id").map_or("", String::as_str);
  if !chat::valid_conversation_id(id) {
    return text(res, uhttp::StatusCode::NOT_FOUND, "not found");
  }
  let host = match conversation_host(&req) {
    Ok(host) => host,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  match delete(&ctx, &email, &host, id).await {
    Ok(true) => res.status(uhttp::StatusCode::NO_CONTENT).empty(),
    Ok(false) => text(res, uhttp::StatusCode::NOT_FOUND, "not found"),
    Err(err) => {
      eprintln!("delete conversation {email} {id}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to delete the chat",
      )
    }
  }
}

async fn delete(
  ctx: &HandlerContext,
  email: &str,
  host: &str,
  id: &str,
) -> anyhow::Result<bool> {
  let mut tx = ctx.db.begin().await?;
  let deleted = repository::delete_conversation(&mut tx, email, host, id).await?;
  tx.commit().await?;
  ctx
    .conversations
    .forget(&conversation_key(email, host, id))?;
  Ok(deleted)
}
