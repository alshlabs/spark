use super::HandlerContext;
use crate::cmd::serve::middleware::CurrentUser;
use crate::cmd::serve::middleware::SESSION_COOKIE;
use crate::platform::repository;

/// Ends the current session, if the request came with one, and clears its cookie.
pub async fn api_logout_post(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(user) = req.extensions.get::<CurrentUser>() else {
    return res
      .status(401)
      .json(serde_json::json!({ "error": "sign in to continue" }));
  };
  if let Some(session) = &user.session {
    repository::delete_session(&db, session).await?;
  }
  res
    .status(204)
    .header(
      "Set-Cookie",
      format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
    )
    .empty()
}
