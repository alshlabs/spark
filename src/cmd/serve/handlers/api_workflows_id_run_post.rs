use super::HandlerContext;
use super::error_chain;
use super::start_workflow_run;
use crate::platform::workflow_files;
use crate::platform::workflow_files::TRIGGER_CRON;
use crate::platform::workflow_files::TRIGGER_DEBUG;
use crate::platform::workflow_files::TRIGGER_PROGRAMMATIC;
use crate::platform::workflow_files::TRIGGER_WEBHOOK;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowFilesError;
use crate::platform::workflow_files::WorkflowLink;
use crate::platform::workflow_files::WorkflowNode;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RunRequest {
  name: String,
  nodes: Vec<WorkflowNode>,
  links: Vec<WorkflowLink>,
  /// The trigger node the run starts from.
  node: u64,
  event: serde_json::Value,
}

/// Starts a run of saved workflow `id` as drafted in the request, unsaved, from its trigger node
/// `node` with `event`, and responds with the run's id while it goes on in the background.
pub async fn api_workflows_id_run_post(
  mut req: uhttp::Request,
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
  let request = match uhttp::body::json::<RunRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
    }
  };

  if !request.nodes.iter().any(|candidate| {
    candidate.id == request.node
      && (candidate.kind == TRIGGER_CRON
        || candidate.kind == TRIGGER_WEBHOOK
        || candidate.kind == TRIGGER_DEBUG
        || candidate.kind == TRIGGER_PROGRAMMATIC)
  }) {
    return res
      .status(404)
      .json(serde_json::json!({ "error": "unknown trigger" }));
  }

  match workflow_files::get(&ctx.workflows_dir, &id).await {
    Ok(Some(_)) => {}
    Ok(None) => {
      return res
        .status(404)
        .json(serde_json::json!({ "error": format!("unknown workflow {id}") }));
    }
    Err(error @ WorkflowFilesError::Decode { .. }) => {
      return res
        .status(422)
        .json(serde_json::json!({ "error": error_chain(error) }));
    }
    Err(error) => return Err(error.into()),
  }

  let workflow = Workflow {
    id,
    name: request.name,
    nodes: request.nodes,
    links: request.links,
  };
  let Some(workflow_run_id) =
    start_workflow_run(ctx, workflow, request.node, request.event, None).await?
  else {
    return res
      .status(503)
      .json(serde_json::json!({ "error": "server is shutting down" }));
  };
  res
    .status(200)
    .json(serde_json::json!({ "workflow_run_id": workflow_run_id }))
}
