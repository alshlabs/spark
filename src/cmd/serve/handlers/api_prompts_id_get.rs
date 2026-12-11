use tokio::io::AsyncWriteExt;

use super::HandlerContext;
use crate::platform::prompt_stream::PromptSubscription;
use crate::platform::repository;

const STREAM_BUFFER_SIZE: usize = 64 * 1024;

/// Streams a prompt's events as NDJSON: every event so far, then new ones until the run is done.
/// Prompts no longer in memory, such as after a restart, are served from their saved run.
pub async fn api_prompts_id_get(
  req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { prompts, db, .. }: HandlerContext,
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

  let Some(subscription) = prompts.subscribe(id) else {
    let Some(events) = repository::get_prompt_run_events(&db, id).await? else {
      return res
        .status(404)
        .json(serde_json::json!({ "error": format!("unknown prompt {id}") }));
    };
    let mut body = Vec::new();
    for event in &events {
      serde_json::to_writer(&mut body, event)?;
      body.push(b'\n');
    }
    return res
      .header("Content-Type", "application/x-ndjson")
      .status(200)
      .body(body);
  };

  let (body, mut stream) = uhttp::ResponseBody::chunked(STREAM_BUFFER_SIZE);
  tokio::spawn(async move {
    if let Err(error) = stream_events(&mut stream, subscription).await {
      eprintln!("stopping prompt stream: {error:#}");
    }
  });

  res
    .header("Content-Type", "application/x-ndjson")
    .status(200)
    .body(body)
}

async fn stream_events(
  stream: &mut tokio::io::DuplexStream,
  mut subscription: PromptSubscription,
) -> anyhow::Result<()> {
  for event in subscription.history() {
    write_event(stream, event).await?;
  }
  if subscription.is_finished() {
    return Ok(());
  }
  write_event(
    stream,
    &serde_json::json!({ "type": "history_live_stream_start" }),
  )
  .await?;

  while let Some(event) = subscription.next_live().await {
    write_event(stream, &event).await?;
  }
  Ok(())
}

async fn write_event(
  stream: &mut tokio::io::DuplexStream,
  event: &impl serde::Serialize,
) -> anyhow::Result<()> {
  let mut line = serde_json::to_vec(event)?;
  line.push(b'\n');
  stream.write_all(&line).await?;
  Ok(())
}
