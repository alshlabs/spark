use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::history_cutoff;
use super::session_email;
use super::text;
use crate::repository;

const MAX_LIMIT: u32 = 50;

#[derive(serde::Deserialize)]
#[serde(default)]
struct Page {
  offset: u32,
  limit: u32,
}

impl Default for Page {
  fn default() -> Self {
    Self {
      offset: 0,
      limit: MAX_LIMIT,
    }
  }
}

pub async fn api_conversations_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let page = if req.uri.query().is_some() {
    match req.query::<Page>() {
      Ok(page) => page,
      Err(err) => {
        return text(
          res,
          uhttp::StatusCode::BAD_REQUEST,
          &format!("bad request: {err}"),
        );
      }
    }
  } else {
    Page::default()
  };
  match list(&ctx, &email, &page).await {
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
  page: &Page,
) -> anyhow::Result<Vec<serde_json::Value>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let summaries = repository::list_conversations(
    &mut *ctx.db.acquire().await?,
    email,
    PAGE_HISTORY_KEY,
    since,
    i64::from(page.limit.min(MAX_LIMIT)),
    i64::from(page.offset),
  )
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
          "pinned": c.pinned,
        })
      })
      .collect(),
  )
}
