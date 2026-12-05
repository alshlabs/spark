use super::HandlerContext;
use crate::platform::repository;

/// Deletes a finished workflow run and its log.
pub async fn api_workflow_runs_id_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db, workflow_runs, ..
  }: HandlerContext,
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

  if workflow_runs.lock().contains_key(id) {
    return res
      .status(409)
      .json(serde_json::json!({ "error": format!("workflow run {id} is still running") }));
  }
  if repository::delete_workflow_run(&db, id).await? {
    res.status(204).empty()
  } else {
    res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown workflow run {id}") }))
  }
}
