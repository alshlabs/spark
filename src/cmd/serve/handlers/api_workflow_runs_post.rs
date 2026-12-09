use tokio::io::AsyncReadExt;

use super::HandlerContext;
use super::error_chain;
use super::remove_ephemeral_workflow;
use super::start_workflow_run;
use crate::platform::workflow_archive;
use crate::platform::workflow_archive::Limits;
use crate::platform::workflow_archive::WorkflowArchiveError;
use crate::platform::workflow_files;
use crate::platform::workflow_files::TRIGGER_CRON;
use crate::platform::workflow_files::TRIGGER_WEBHOOK;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowFilesError;

/// Largest archive accepted, in bytes.
const MAX_ARCHIVE_BYTES: u64 = 16 * 1024 * 1024;

const LIMITS: Limits = Limits {
  max_unpacked_bytes: 64 * 1024 * 1024,
  max_entries: 2000,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
  node: Option<u64>,
}

/// Runs an unsaved workflow uploaded as a tar.gz of `event.json` and a `workflow/` folder, from
/// trigger `node` (or its only trigger), and responds with the run's id while it goes on in the
/// background. The workflow gets its own storage, and its files and storage are deleted when the
/// run ends.
pub async fn api_workflow_runs_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let node = if req.uri.query().is_some() {
    match req.query::<Query>() {
      Ok(query) => query.node,
      Err(error) => {
        return res
          .status(400)
          .json(serde_json::json!({ "error": format!("invalid query: {error}") }));
      }
    }
  } else {
    None
  };

  let mut archive = Vec::new();
  if let Err(error) = (&mut req.body)
    .take(MAX_ARCHIVE_BYTES + 1)
    .read_to_end(&mut archive)
    .await
  {
    return res
      .status(400)
      .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
  }
  if !matches!(u64::try_from(archive.len()), Ok(len) if len <= MAX_ARCHIVE_BYTES) {
    return res.status(413).json(serde_json::json!({
      "error": format!("request body is larger than {MAX_ARCHIVE_BYTES} bytes")
    }));
  }

  let workflow_run_id = uuid::Uuid::new_v4().to_string();
  let workflow_id = format!("test-{workflow_run_id}");
  let workspace = ctx.home_dir.join("workspaces").join(&workflow_run_id);
  let dest = workspace.join(&workflow_id);
  let unpacked =
    tokio::task::spawn_blocking(move || workflow_archive::unpack(&archive, &dest, LIMITS)).await;
  let event = match unpacked {
    Ok(Ok(event)) => event,
    Ok(Err(error @ WorkflowArchiveError::Write { .. })) => {
      return fail(&ctx, &workflow_id, &workflow_run_id, error.into()).await;
    }
    Ok(Err(error)) => {
      remove_ephemeral_workflow(&ctx, &workflow_id, &workflow_run_id).await;
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("{:#}", anyhow::Error::from(error)) }));
    }
    Err(error) => return fail(&ctx, &workflow_id, &workflow_run_id, error.into()).await,
  };

  let workflow = match workflow_files::get(&workspace, &workflow_id).await {
    Ok(Some(workflow)) => workflow,
    Ok(None) => {
      remove_ephemeral_workflow(&ctx, &workflow_id, &workflow_run_id).await;
      return res
        .status(400)
        .json(serde_json::json!({ "error": "archive has no workflow/workflow.yaml" }));
    }
    Err(error @ WorkflowFilesError::Decode { .. }) => {
      remove_ephemeral_workflow(&ctx, &workflow_id, &workflow_run_id).await;
      return res
        .status(422)
        .json(serde_json::json!({ "error": error_chain(error) }));
    }
    Err(error) => return fail(&ctx, &workflow_id, &workflow_run_id, error.into()).await,
  };

  let trigger = match trigger(&workflow, node) {
    Ok(trigger) => trigger,
    Err((status, error)) => {
      remove_ephemeral_workflow(&ctx, &workflow_id, &workflow_run_id).await;
      return res
        .status(status)
        .json(serde_json::json!({ "error": error }));
    }
  };

  match start_workflow_run(
    ctx.clone(),
    workflow,
    trigger,
    event,
    None,
    Some(workflow_run_id.clone()),
  )
  .await
  {
    Ok(Some(_)) => res
      .status(200)
      .json(serde_json::json!({ "workflow_run_id": workflow_run_id })),
    Ok(None) => {
      remove_ephemeral_workflow(&ctx, &workflow_id, &workflow_run_id).await;
      res
        .status(503)
        .json(serde_json::json!({ "error": "server is shutting down" }))
    }
    Err(error) => fail(&ctx, &workflow_id, &workflow_run_id, error.into()).await,
  }
}

/// Trigger `node`, or the workflow's only trigger when `node` is `None`; otherwise the status and
/// error to respond with.
fn trigger(
  workflow: &Workflow,
  node: Option<u64>,
) -> Result<u64, (u16, &'static str)> {
  let mut triggers = workflow
    .nodes
    .iter()
    .filter(|candidate| candidate.kind == TRIGGER_CRON || candidate.kind == TRIGGER_WEBHOOK)
    .map(|candidate| candidate.id);
  let trigger = match node {
    Some(node) => triggers.find(|id| *id == node),
    None => match (triggers.next(), triggers.next()) {
      (Some(only), None) => Some(only),
      (Some(_), Some(_)) => {
        return Err((400, "the workflow has several triggers: pass node"));
      }
      (None, _) => None,
    },
  };
  trigger.ok_or((404, "unknown trigger"))
}

/// Removes what a run that did not start left, then fails the request with `error`.
async fn fail(
  ctx: &HandlerContext,
  workflow_id: &str,
  workflow_run_id: &str,
  error: anyhow::Error,
) -> uhttp::HandlerResult {
  remove_ephemeral_workflow(ctx, workflow_id, workflow_run_id).await;
  Err(error)
}
