use super::HandlerContext;
use crate::platform::repository;

/// The little of a prompt its public embed shows: status, title, harness and model, and times.
pub async fn api_embed_prompts_id_get(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, prompts, .. }: HandlerContext,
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

  let saved = repository::list_prompt_runs(&db).await?;
  if let Some(run) = saved.into_iter().find(|run| run.id == *id) {
    return res.status(200).json(serde_json::json!({
      "status": run.status,
      "title": run.title.unwrap_or(run.prompt),
      "meta": [run.harness, run.model],
      "started_at": run.started_at,
      "finished_at": run.finished_at,
    }));
  }
  if let Some(prompt) = prompts
    .running()
    .await?
    .into_iter()
    .find(|prompt| prompt.id == *id)
  {
    return res.status(200).json(serde_json::json!({
      "status": "running",
      "title": prompt.title.unwrap_or(prompt.prompt),
      "meta": [prompt.harness, prompt.model],
      "started_at": prompt.started_at,
      "finished_at": null,
    }));
  }
  res
    .status(404)
    .json(serde_json::json!({ "error": format!("unknown prompt {id}") }))
}
