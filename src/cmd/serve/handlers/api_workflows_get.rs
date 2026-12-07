use super::HandlerContext;
use super::WorkflowResponse;
use super::error_chain;
use crate::platform::workflow_files;
use crate::platform::workflow_files::BrokenWorkflow;

/// Lists saved workflows, ordered by name, then the folders that cannot be read as workflows.
pub async fn api_workflows_get(
  _req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db, workflows_dir, ..
  }: HandlerContext,
) -> uhttp::HandlerResult {
  let mut workflows = Vec::new();
  for listed in workflow_files::list(&workflows_dir).await? {
    let workflow = match listed {
      Ok(workflow) => workflow,
      Err(BrokenWorkflow { id, error }) => {
        workflows.push(serde_json::json!({ "id": id, "error": error_chain(error) }));
        continue;
      }
    };
    workflows.push(serde_json::to_value(
      WorkflowResponse::new(&db, workflow).await?,
    )?);
  }
  res
    .status(200)
    .json(serde_json::json!({ "workflows": workflows }))
}
