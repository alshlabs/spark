use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::history_cutoff;
use super::read_body;
use super::session_email;
use super::text;
use crate::platform::chat;
use crate::platform::chat::Message;
use crate::repository;

const MAX_BODY: u64 = 4096;
const LIMIT: usize = 8;

#[derive(serde::Deserialize)]
struct Search {
  text: String,
}

pub async fn api_search_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  // Not a query parameter: the access log would record what people search for.
  let body = read_body(&mut req.body, MAX_BODY).await?;
  let Some(search) = body.and_then(|b| serde_json::from_slice::<Search>(&b).ok()) else {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  };
  match find(&ctx, &email, &search.text.trim().to_lowercase()).await {
    Ok(list) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(list),
    Err(err) => {
      eprintln!("search {email}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to search the chats",
      )
    }
  }
}

async fn find(
  ctx: &HandlerContext,
  email: &str,
  query: &str,
) -> anyhow::Result<Vec<serde_json::Value>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let found = repository::search_conversations(
    &mut *ctx.db.acquire().await?,
    email,
    PAGE_HISTORY_KEY,
    since,
    query,
    LIMIT,
    |title, messages| {
      title.to_lowercase().contains(query)
        || match serde_json::from_str::<Vec<Message>>(messages) {
          Ok(messages) => chat::mentions(&messages, query),
          Err(err) => {
            eprintln!("search {email}: skipping an unreadable chat: {err}");
            false
          }
        }
    },
  )
  .await?;
  Ok(
    found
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
