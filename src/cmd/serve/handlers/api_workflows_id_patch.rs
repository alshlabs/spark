use super::HandlerContext;
use super::WorkflowResponse;
use crate::platform::workflow_files;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowLink;
use crate::platform::workflow_files::WorkflowNode;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowRequest {
  name: String,
  nodes: Vec<WorkflowNode>,
  links: Vec<WorkflowLink>,
}

/// Replaces the name, nodes and links of the workflow and returns it with its webhook tokens.
pub async fn api_workflows_id_patch(
  mut req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db,
    workflows_dir,
    sync_git_home,
    ..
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
  let request = match uhttp::body::json::<WorkflowRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
    }
  };

  let unknown = || serde_json::json!({ "error": format!("unknown workflow {id}") });
  let workflow = Workflow {
    id: id.to_owned(),
    name: request.name,
    nodes: request.nodes,
    links: request.links,
  };
  if !workflow_files::update(&workflows_dir, &workflow).await? {
    return res.status(404).json(unknown());
  }
  sync_git_home.notify_one();
  res
    .status(200)
    .json(WorkflowResponse::new(&db, workflow).await?)
}
