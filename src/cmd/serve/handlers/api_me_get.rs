use super::HandlerContext;
use super::session_email;
use super::text;
use crate::repository;

pub async fn api_me_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  match saved_name(&ctx, &email).await {
    Ok(name) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(serde_json::json!({ "email": email, "name": name })),
    Err(err) => {
      eprintln!("reading the name of {email}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to read your profile",
      )
    }
  }
}

async fn saved_name(
  ctx: &HandlerContext,
  email: &str,
) -> anyhow::Result<Option<String>> {
  Ok(repository::get_user_name(&mut *ctx.db.acquire().await?, email).await?)
}
