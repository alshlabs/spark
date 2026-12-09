use super::HandlerContext;
use crate::platform::repository;

/// Deletes a user and ends their sessions.
pub async fn api_users_id_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(id) = req
    .params
    .get("id")
    .filter(|id| uuid::Uuid::parse_str(id).is_ok())
  else {
    return res
      .status(400)
      .json(serde_json::json!({ "error": "id is not a UUID" }));
  };
  if repository::delete_user(&db, id).await? {
    res.status(204).empty()
  } else {
    res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown user {id}") }))
  }
}
