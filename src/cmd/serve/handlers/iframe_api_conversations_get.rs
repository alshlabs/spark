use super::HandlerContext;
use super::conversation_host;
use super::history_cutoff;
use super::session_email;
use super::text;
use crate::repository;

const LIMIT: i64 = 50;

pub async fn iframe_api_conversations_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let host = match conversation_host(&req) {
    Ok(host) => host,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  match list(&ctx, &email, &host).await {
    Ok(list) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(list),
    Err(err) => {
      eprintln!("conversations {email}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to read the chat history",
      )
    }
  }
}

async fn list(
  ctx: &HandlerContext,
  email: &str,
  host: &str,
) -> anyhow::Result<Vec<serde_json::Value>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let summaries =
    repository::list_conversations(&mut *ctx.db.acquire().await?, email, host, since, LIMIT, 0)
      .await?;
  Ok(
    summaries
      .into_iter()
      .map(|c| {
        serde_json::json!({
          "id": c.id,
          "title": c.title,
          "model": c.model,
          "updatedAt": c.updated_at,
        })
      })
      .collect(),
  )
}
