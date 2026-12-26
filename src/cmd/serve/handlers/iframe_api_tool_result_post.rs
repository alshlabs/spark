use super::HandlerContext;
use super::read_body;
use super::session_email;
use super::text;
use crate::platform::chat;

const MAX_BODY: u64 = (1 << 20) + 4096;

#[derive(serde::Deserialize)]
struct ToolResult {
  #[serde(default)]
  conversation: String,
  #[serde(default)]
  id: String,
  #[serde(default)]
  content: String,
}

pub async fn iframe_api_tool_result_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let body = read_body(&mut req.body, MAX_BODY).await?;
  let parsed = body.and_then(|b| serde_json::from_slice::<ToolResult>(&b).ok());
  let Some(result) = parsed.filter(|r| {
    chat::valid_conversation_id(&r.conversation) && !r.id.is_empty() && r.id.len() <= 128
  }) else {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  };

  let content = chat::truncate_result(&result.content, ctx.turn.max_result_chars);
  let content = if content.trim().is_empty() {
    "(no result)".to_owned()
  } else {
    content
  };
  if ctx
    .pending
    .deliver(&email, &result.conversation, &result.id, content)?
  {
    res.status(uhttp::StatusCode::NO_CONTENT).empty()
  } else {
    text(
      res,
      uhttp::StatusCode::NOT_FOUND,
      "no tool call is waiting for this result",
    )
  }
}
