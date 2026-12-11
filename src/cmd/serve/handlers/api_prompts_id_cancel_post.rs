use super::HandlerContext;
use crate::platform::prompt_stream::CancelOutcome;

/// Asks the harness running a prompt to stop. Its stream then ends with `run_end` `aborted`.
pub async fn api_prompts_id_cancel_post(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { prompts, .. }: HandlerContext,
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

  match prompts.cancel(id) {
    CancelOutcome::Requested => res.status(202).json(serde_json::json!({ "id": id })),
    CancelOutcome::NotFound => res
      .status(404)
      .json(serde_json::json!({ "error": format!("unknown prompt {id}") })),
    CancelOutcome::Finished => res
      .status(409)
      .json(serde_json::json!({ "error": format!("prompt {id} has already finished") })),
  }
}
