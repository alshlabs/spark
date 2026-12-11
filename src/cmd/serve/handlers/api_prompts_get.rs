use std::collections::HashMap;
use std::collections::HashSet;

use super::HandlerContext;
use crate::platform::harness_event::RunStatus;
use crate::platform::prompt_stream::RunningPrompt;
use crate::platform::repository;
use crate::platform::repository::PromptRunSummary;

/// Lists finished prompt runs as `prompts` and the ones still going as `running`, each most recently
/// started first.
///
/// Filters by query parameters: `status` (`running`, `completed`, `failed` or `aborted`), where
/// repeats mean any of them, and `metadata.<key>=<value>`, where repeats must all match.
pub async fn api_prompts_get(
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
  let mut include_running = false;
  let mut statuses = Vec::new();
  let mut metadata = Vec::new();
  for (name, value) in &params {
    if name == "status" {
      match value.as_str() {
        "running" => include_running = true,
        "completed" => statuses.push(RunStatus::Completed),
        "failed" => statuses.push(RunStatus::Failed),
        "aborted" => statuses.push(RunStatus::Aborted),
        _ => return bad_request(res, &format!("unknown status {value}")),
      }
    } else if let Some(key) = name.strip_prefix("metadata.") {
      metadata.push((key, value.as_str()));
    } else {
      return bad_request(res, &format!("unknown query parameter {name}"));
    }
  }
  let any_status = !include_running && statuses.is_empty();
  let matches = |run_metadata: &Option<HashMap<String, String>>| {
    metadata.iter().all(|(key, value)| {
      run_metadata
        .as_ref()
        .and_then(|run_metadata| run_metadata.get(*key))
        .is_some_and(|run_value| run_value == value)
    })
  };

  let all_saved: Vec<PromptRunSummary> = if any_status || !statuses.is_empty() {
    repository::list_prompt_runs(&db).await?
  } else {
    Vec::new()
  };
  // A run is saved just before it finishes, so it can briefly be in both lists.
  let saved_ids: HashSet<&str> = all_saved.iter().map(|run| run.id.as_str()).collect();
  let saved: Vec<&PromptRunSummary> = all_saved
    .iter()
    .filter(|run| (any_status || statuses.contains(&run.status)) && matches(&run.metadata))
    .collect();
  let running: Vec<RunningPrompt> = if any_status || include_running {
    prompts
      .running()
      .into_iter()
      .filter(|prompt| !saved_ids.contains(prompt.id.as_str()) && matches(&prompt.metadata))
      .collect()
  } else {
    Vec::new()
  };
  res
    .status(200)
    .json(serde_json::json!({ "prompts": saved, "running": running }))
}

fn bad_request(
  res: uhttp::Response,
  error: &str,
) -> uhttp::HandlerResult {
  res.status(400).json(serde_json::json!({ "error": error }))
}
