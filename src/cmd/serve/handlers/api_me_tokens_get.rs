use super::HandlerContext;
use crate::cmd::serve::middleware::CurrentUser;
use crate::platform::repository;

/// The signed-in user's API tokens, newest first, without their secrets.
pub async fn api_me_tokens_get(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(user) = req.extensions.get::<CurrentUser>() else {
    return res
      .status(401)
      .json(serde_json::json!({ "error": "sign in to continue" }));
  };
  let tokens = repository::list_api_tokens(&db, user.id.as_deref()).await?;
  res.status(200).json(tokens)
}
