use super::HandlerContext;
use super::api_workflow_runs_id_get::running_nodes;
use crate::platform::repository;
use crate::platform::repository::WorkflowRunStatus;

/// The little of a workflow run its public embed shows: status, workflow name, how many nodes are
/// running, and times.
pub async fn api_embed_workflow_runs_id_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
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

  let Some((run, _, _)) = repository::get_workflow_run(&ctx.db, id, i64::MAX).await? else {
    return res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown workflow run {id}") }));
  };
  let meta = match run.status {
    WorkflowRunStatus::Running | WorkflowRunStatus::Finalizing => {
      vec![format!(
        "{} running",
        running_nodes(&ctx, &run.id).await?.len()
      )]
    }
    WorkflowRunStatus::Completed | WorkflowRunStatus::Failed | WorkflowRunStatus::Cancelled => {
      Vec::new()
    }
  };
  res.status(200).json(serde_json::json!({
    "status": run.status,
    "title": run.title.or(run.workflow_name).unwrap_or_else(|| "Workflow".to_owned()),
    "meta": meta,
    "started_at": run.started_at,
    "finished_at": run.finished_at,
  }))
}
