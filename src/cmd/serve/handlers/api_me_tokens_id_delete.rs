use super::HandlerContext;
use crate::cmd::serve::middleware::CurrentUser;
use crate::platform::repository;

/// Deletes one of the signed-in user's API tokens. Another user's token is answered as unknown.
pub async fn api_me_tokens_id_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(user) = req.extensions.get::<CurrentUser>() else {
    return res
      .status(401)
      .json(serde_json::json!({ "error": "sign in to continue" }));
  };
  let Some(id) = req
    .params
    .get("id")
    .filter(|id| uuid::Uuid::parse_str(id).is_ok())
  else {
    return res
      .status(400)
      .json(serde_json::json!({ "error": "id is not a UUID" }));
  };
  if repository::delete_api_token(&db, user.id.as_deref(), id).await? {
    res.status(204).empty()
  } else {
    res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown API token {id}") }))
  }
}
