use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::publish_chat;
use super::read_body;
use super::session_email;
use super::text;
use super::unix_now;
use crate::platform::chat;
use crate::repository;

const MAX_BODY: u64 = 4096;

#[derive(serde::Deserialize, serde::Serialize)]
struct Changes {
  #[serde(skip_serializing_if = "Option::is_none")]
  title: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pinned: Option<bool>,
  #[serde(rename = "mcpServers", skip_serializing_if = "Option::is_none")]
  mcp_servers: Option<Vec<String>>,
}

pub async fn api_conversations_id_patch(
  mut req: uhttp::Request,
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
  let body = read_body(&mut req.body, MAX_BODY).await?;
  let Some(mut changes) = body.and_then(|b| serde_json::from_slice::<Changes>(&b).ok()) else {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  };
  if changes.title.is_none() && changes.pinned.is_none() && changes.mcp_servers.is_none() {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  }
  if let Some(title) = &mut changes.title {
    *title = chat::conversation_title(title);
    if title.is_empty() {
      return text(
        res,
        uhttp::StatusCode::BAD_REQUEST,
        "the name can't be empty",
      );
    }
  }
  if let Some(servers) = &changes.mcp_servers
    && let Err(err) = chat::validate_mcp_servers(servers)
  {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      &format!("bad request: {err}"),
    );
  }
  match update(&ctx, &email, id, &changes).await {
    Ok(true) => {
      publish_chat(&ctx, &email, id).await;
      res.status(uhttp::StatusCode::OK).json(changes)
    }
    Ok(false) => text(
      res,
      uhttp::StatusCode::NOT_FOUND,
      "this chat isn't saved: a new chat is saved after its first reply",
    ),
    Err(err) => {
      eprintln!("update conversation {email} {id}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to change the chat",
      )
    }
  }
}

async fn update(
  ctx: &HandlerContext,
  email: &str,
  id: &str,
  changes: &Changes,
) -> anyhow::Result<bool> {
  let mut tx = ctx.db.begin().await?;
  let mut found = false;
  if let Some(title) = &changes.title {
    found = repository::rename_conversation(&mut tx, email, PAGE_HISTORY_KEY, id, title).await?;
  }
  if let Some(pinned) = changes.pinned {
    found = repository::pin_conversation(&mut tx, email, PAGE_HISTORY_KEY, id, pinned, unix_now()?)
      .await?;
  }
  if let Some(servers) = &changes.mcp_servers {
    let servers = serde_json::to_string(servers)?;
    found = repository::set_mcp_servers(&mut tx, email, PAGE_HISTORY_KEY, id, &servers).await?;
  }
  tx.commit().await?;
  Ok(found)
}
