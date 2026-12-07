use super::HandlerContext;
use super::error_chain;
use super::start_workflow_run;
use crate::platform::workflow_files;
use crate::platform::workflow_files::TRIGGER_CRON;
use crate::platform::workflow_files::WorkflowFilesError;

/// Starts a run of saved workflow `id` from its cron trigger node `node` with the event `{}`, as the
/// schedule would, and responds with the run's id while it goes on in the background.
pub async fn api_workflows_id_cron_node_post(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(id) = req
    .params
    .get("id")
    .filter(|id| workflow_files::is_valid_id(id))
    .cloned()
  else {
    return res
      .status(400)
      .json(serde_json::json!({ "error": "invalid workflow id" }));
  };

  let unknown = || serde_json::json!({ "error": "unknown cron trigger" });
  let Some(node) = req
    .params
    .get("node")
    .and_then(|node| node.parse::<u64>().ok())
  else {
    return res.status(404).json(unknown());
  };

  let workflow = match workflow_files::get(&ctx.workflows_dir, &id).await {
    Ok(Some(workflow))
      if workflow
        .nodes
        .iter()
        .any(|candidate| candidate.id == node && candidate.kind == TRIGGER_CRON) =>
    {
      workflow
    }
    Ok(_) => return res.status(404).json(unknown()),
    Err(error @ WorkflowFilesError::Decode { .. }) => {
      return res
        .status(422)
        .json(serde_json::json!({ "error": error_chain(error) }));
    }
    Err(error) => return Err(error.into()),
  };

  let Some(workflow_run_id) =
    start_workflow_run(ctx, workflow, node, serde_json::json!({}), None).await?
  else {
    return res
      .status(503)
      .json(serde_json::json!({ "error": "server is shutting down" }));
  };
  res
    .status(200)
    .json(serde_json::json!({ "workflow_run_id": workflow_run_id }))
}
