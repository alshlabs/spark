use super::HandlerContext;
use super::session_email;
use super::text;

pub async fn api_models_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  match ctx.keys.models_for(&email).await {
    Ok(models) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(models),
    Err(err) => {
      eprintln!("models for {email}: {err}");
      text(res, uhttp::StatusCode::BAD_GATEWAY, &err.to_string())
    }
  }
}
