use super::HandlerContext;
use crate::cmd::serve::middleware::CurrentUser;

/// The signed-in user's username and role.
pub async fn api_me_get(
  req: uhttp::Request,
  res: uhttp::Response,
  _: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(user) = req.extensions.get::<CurrentUser>() else {
    return res
      .status(401)
      .json(serde_json::json!({ "error": "sign in to continue" }));
  };
  res
    .status(200)
    .json(serde_json::json!({ "username": user.username, "role": user.role }))
}
