use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::history_cutoff;
use super::load_shared;
use super::publish_chat;
use super::read_body;
use super::session_email;
use super::text;
use super::unix_now;
use crate::platform::chat;
use crate::repository;

const MAX_BODY: u64 = 4096;

#[derive(serde::Deserialize)]
struct Fork {
  id: String,
  turns: usize,
  #[serde(rename = "mcpServers")]
  mcp_servers: Vec<String>,
}

pub async fn api_shared_share_id_fork_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let share_id = req.params.get("shareId").map_or("", String::as_str);
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let body = read_body(&mut req.body, MAX_BODY).await?;
  let Some(fork) = body.and_then(|b| serde_json::from_slice::<Fork>(&b).ok()) else {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  };
  if fork.turns == 0 {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  }
  if !chat::valid_conversation_id(&fork.id) {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      "bad request: id must match [A-Za-z0-9._:-]{1,128}",
    );
  }
  if let Err(err) = chat::validate_mcp_servers(&fork.mcp_servers) {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      &format!("bad request: {err}"),
    );
  }
  match fork_chat(&ctx, &email, share_id, &fork).await {
    Ok(Some(true)) => {
      publish_chat(&ctx, &email, &fork.id).await;
      res.status(uhttp::StatusCode::NO_CONTENT).empty()
    }
    Ok(Some(false)) => text(res, uhttp::StatusCode::CONFLICT, "this chat already exists"),
    Ok(None) => text(res, uhttp::StatusCode::NOT_FOUND, "not found"),
    Err(err) => {
      eprintln!("fork shared chat {email} {share_id}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to fork the chat",
      )
    }
  }
}

async fn fork_chat(
  ctx: &HandlerContext,
  email: &str,
  share_id: &str,
  fork: &Fork,
) -> anyhow::Result<Option<bool>> {
  let since = history_cutoff(ctx.history_ttl)?;
  let mut tx = ctx.db.begin().await?;
  let Some(shared) = load_shared(&mut tx, share_id, since).await? else {
    return Ok(None);
  };
  if repository::get_conversation_summary(&mut tx, email, PAGE_HISTORY_KEY, &fork.id)
    .await?
    .is_some()
  {
    return Ok(Some(false));
  }
  let mut messages = shared.messages;
  chat::keep_turns(&mut messages, fork.turns);
  let messages = serde_json::to_string(&messages)?;
  let mcp_servers = serde_json::to_string(&fork.mcp_servers)?;
  repository::save_conversation(
    &mut tx,
    email,
    PAGE_HISTORY_KEY,
    &fork.id,
    &shared.title,
    &shared.model,
    &messages,
    &mcp_servers,
    unix_now()?,
  )
  .await?;
  repository::copy_step_summaries(
    &mut tx,
    (&shared.owner, &shared.history_key, &shared.id),
    (email, PAGE_HISTORY_KEY, &fork.id),
  )
  .await?;
  tx.commit().await?;
  Ok(Some(true))
}
