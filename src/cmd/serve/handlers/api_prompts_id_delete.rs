use super::HandlerContext;
use crate::platform::prompt_stream::RemoveOutcome;
use crate::platform::repository;

/// Deletes a finished prompt from the history and from memory. A running prompt is refused, as is
/// one a workflow run started: it is deleted with its workflow run.
pub async fn api_prompts_id_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { prompts, db, .. }: HandlerContext,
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

  if let Some(workflow_run_id) = repository::get_prompt_run_workflow_run_id(&db, id).await? {
    return res.status(409).json(serde_json::json!({
      "error": format!("prompt {id} belongs to workflow run {workflow_run_id}; delete the workflow run instead")
    }));
  }

  let removed = match prompts.remove(id).await? {
    RemoveOutcome::Running => {
      return res
        .status(409)
        .json(serde_json::json!({ "error": format!("prompt {id} is still running") }));
    }
    RemoveOutcome::Removed => true,
    RemoveOutcome::NotFound => false,
  };
  let deleted = repository::delete_prompt_run(&db, id).await?;

  if removed || deleted {
    res.status(204).empty()
  } else {
    res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown prompt {id}") }))
  }
}
