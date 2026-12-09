use super::HandlerContext;
use crate::platform::repository;
use crate::platform::repository::WorkflowRun;
use crate::platform::repository::WorkflowRunGraph;
use crate::platform::repository::WorkflowRunLog;
use crate::platform::repository::WorkflowRunNode;
use crate::platform::workflow_files::WorkflowLink;
use crate::platform::workflow_files::WorkflowNode;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
  after: Option<i64>,
}

#[derive(serde::Serialize)]
struct Response {
  #[serde(flatten)]
  run: WorkflowRun,
  nodes: Option<Vec<WorkflowNode>>,
  links: Option<Vec<WorkflowLink>>,
  running_nodes: Vec<u64>,
  /// The nodes the run started, in order.
  ran_nodes: Vec<WorkflowRunNode>,
  logs: Vec<WorkflowRunLog>,
}

/// A workflow run with the lines of its log after `after` (or every line) and the nodes whose
/// prompts or model API calls are running.
pub async fn api_workflow_runs_id_get(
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
  let after = if req.uri.query().is_some() {
    match req.query::<Query>() {
      Ok(query) => query.after.unwrap_or(0),
      Err(error) => {
        return res
          .status(400)
          .json(serde_json::json!({ "error": format!("invalid query: {error}") }));
      }
    }
  } else {
    0
  };

  let Some((run, graph, logs)) = repository::get_workflow_run(&ctx.db, id, after).await? else {
    return res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown workflow run {id}") }));
  };
  let running_nodes = running_nodes(&ctx, &run.id).await?;
  let ran_nodes = repository::list_workflow_run_nodes(&ctx.db, &run.id).await?;

  let (nodes, links) = match graph {
    Some(WorkflowRunGraph { nodes, links }) => (Some(nodes), Some(links)),
    None => (None, None),
  };
  res.status(200).json(Response {
    run,
    nodes,
    links,
    running_nodes,
    ran_nodes,
    logs,
  })
}

/// The nodes of workflow run `run_id` whose prompts or model API calls are running.
pub(super) async fn running_nodes(
  ctx: &HandlerContext,
  run_id: &str,
) -> anyhow::Result<Vec<u64>> {
  let mut running_nodes = Vec::new();
  for prompt in ctx.prompts.running().await? {
    let Some(metadata) = prompt.metadata else {
      continue;
    };
    if metadata.get("workflow_run_id").map(String::as_str) != Some(run_id) {
      continue;
    }
    match metadata.get("workflow_node_id").map(|node| node.parse()) {
      Some(Ok(node)) => running_nodes.push(node),
      Some(Err(error)) => eprintln!(
        "prompt {} has an invalid workflow node id: {error}",
        prompt.id
      ),
      None => {}
    }
  }

  for (workflow_run_id, node) in ctx.model_api_calls.lock().iter() {
    if workflow_run_id == run_id {
      running_nodes.push(*node);
    }
  }
  Ok(running_nodes)
}
