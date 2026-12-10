use super::HandlerContext;
use crate::platform::repository;
use crate::platform::repository::TaskFilter;
use crate::platform::repository::TaskStatus;

/// Lists a page of top-level tasks, most recently started first, with `total`, how many match.
/// A top-level task is a workflow run, with the prompts it started as its children, or a prompt
/// that no saved workflow run started.
///
/// Query parameters: `status` (`running`, `finalizing`, `completed`, `failed` or `aborted`, where
/// `running` also matches `finalizing`), where repeats mean any of them; `metadata.<key>=<value>`,
/// where repeats must all match; `limit`, all if absent; and `offset`, 0 if absent. The filters apply to top-level tasks only.
pub async fn api_tasks_get(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, prompts, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let params: Vec<(String, String)> = if req.uri.query().is_some() {
    match req.query() {
      Ok(params) => params,
      Err(error) => return bad_request(res, &format!("invalid query: {error}")),
    }
  } else {
    Vec::new()
  };
  let mut statuses = Vec::new();
  let mut metadata = Vec::new();
  let mut limit = None;
  let mut offset = 0;
  for (name, value) in &params {
    match name.as_str() {
      "status" => statuses.push(match value.as_str() {
        "running" => TaskStatus::Running,
        "finalizing" => TaskStatus::Finalizing,
        "completed" => TaskStatus::Completed,
        "failed" => TaskStatus::Failed,
        "aborted" => TaskStatus::Aborted,
        _ => return bad_request(res, &format!("unknown status {value}")),
      }),
      "limit" => match value.parse() {
        Ok(value) => limit = Some(value),
        Err(error) => return bad_request(res, &format!("invalid limit: {error}")),
      },
      "offset" => match value.parse() {
        Ok(value) => offset = value,
        Err(error) => return bad_request(res, &format!("invalid offset: {error}")),
      },
      _ => match name.strip_prefix("metadata.") {
        Some(key) => metadata.push((key, value.as_str())),
        None => return bad_request(res, &format!("unknown query parameter {name}")),
      },
    }
  }

  let page = repository::list_tasks(
    &db,
    &TaskFilter {
      statuses: &statuses,
      metadata: &metadata,
    },
    prompts.running().await?,
    limit,
    offset,
  )
  .await?;
  res.status(200).json(page)
}

fn bad_request(
  res: uhttp::Response,
  error: &str,
) -> uhttp::HandlerResult {
  res.status(400).json(serde_json::json!({ "error": error }))
}
