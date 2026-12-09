use super::HandlerContext;
use crate::platform::repository;

/// Every stored user, ordered by username. Root is not stored, so it is not listed.
pub async fn api_users_get(
  _req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let users = repository::list_users(&db).await?;
  res.status(200).json(serde_json::json!({ "users": users }))
}
