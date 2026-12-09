use super::HandlerContext;
use crate::platform::repository;

/// Deletes a finished workflow run, its log and the prompts it started.
pub async fn api_workflow_runs_id_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db,
    workflow_runs,
    prompts,
    ..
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
  let Some(prompt_ids) = repository::delete_workflow_run(&db, id).await? else {
    return res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown workflow run {id}") }));
  };
  for prompt_id in &prompt_ids {
    prompts.remove(prompt_id).await?;
  }
  res.status(204).empty()
}
