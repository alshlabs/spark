use super::HandlerContext;
use super::session_user;
use crate::platform::bifrost::Capability;

pub async fn iframe_api_me_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let res = res.header(uhttp::headers::CACHE_CONTROL, "no-store");
  match session_user(&ctx, &req.headers).await {
    Ok((email, _, created)) => res.status(uhttp::StatusCode::OK).json(serde_json::json!({
      "email": email,
      "key_created": created,
      "imageModels": ctx.keys.models_with(Capability::Image),
    })),
    Err(refusal) => res
      .status(refusal.status)
      .json(serde_json::json!({ "error": refusal.message })),
  }
}
