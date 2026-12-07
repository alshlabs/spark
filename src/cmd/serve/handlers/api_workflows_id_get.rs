use super::HandlerContext;
use super::WorkflowResponse;
use super::error_chain;
use crate::platform::workflow_files;
use crate::platform::workflow_files::WorkflowFilesError;

pub async fn api_workflows_id_get(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db, workflows_dir, ..
  }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(id) = req
    .params
    .get("id")
    .filter(|id| workflow_files::is_valid_id(id))
  else {
    return res
      .status(400)
      .json(serde_json::json!({ "error": "invalid workflow id" }));
  };

  match workflow_files::get(&workflows_dir, id).await {
    Ok(Some(workflow)) => res
      .status(200)
      .json(WorkflowResponse::new(&db, workflow).await?),
    Ok(None) => res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown workflow {id}") })),
    Err(error @ WorkflowFilesError::Decode { .. }) => res
      .status(422)
      .json(serde_json::json!({ "error": error_chain(error) })),
    Err(error) => Err(error.into()),
  }
}
