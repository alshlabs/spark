use super::HandlerContext;
use crate::platform::repository;

pub async fn api_users_id_get(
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
  match repository::get_user(&db, id).await? {
    Some(user) => res.status(200).json(user),
    None => res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown user {id}") })),
  }
}
