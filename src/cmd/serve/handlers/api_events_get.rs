use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::io::DuplexStream;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use super::HandlerContext;
use super::session_email;
use super::text;
use crate::platform::chat::LiveEvent;

const KEEP_ALIVE: Duration = Duration::from_secs(15);
const STREAM_BUFFER: usize = 64 << 10;
/// The login is only checked when a stream opens, so the page must reopen it.
const MAX_AGE: Duration = Duration::from_hours(1);

pub async fn api_events_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let events = match ctx.live.subscribe(&email) {
    Ok(events) => events,
    Err(err) => {
      eprintln!("events {email}: {err}");
      return text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to follow your chats",
      );
    }
  };
  let (body, out) = uhttp::ResponseBody::chunked(STREAM_BUFFER);
  tokio::spawn(async move {
    match tokio::time::timeout(MAX_AGE, stream_events(email.clone(), events, out)).await {
      // The browser is gone, or will reconnect.
      Ok(Ok(())) | Err(_) => {}
      Ok(Err(err)) if err.kind() == std::io::ErrorKind::BrokenPipe => {}
      Ok(Err(err)) => eprintln!("events {email}: {err}"),
    }
  });
  res
    .status(uhttp::StatusCode::OK)
    .header(uhttp::headers::CONTENT_TYPE, "text/event-stream")
    .header(uhttp::headers::CACHE_CONTROL, "no-cache")
    .header("X-Accel-Buffering", "no")
    .body(body)
}

/// Writes `events` until the browser is gone or has missed some: it catches up
/// by reconnecting.
async fn stream_events(
  email: String,
  mut events: broadcast::Receiver<LiveEvent>,
  mut out: DuplexStream,
) -> std::io::Result<()> {
  write_event(&mut out, &LiveEvent::Ready { email }).await?;
  loop {
    match tokio::time::timeout(KEEP_ALIVE, events.recv()).await {
      Ok(Ok(event)) => write_event(&mut out, &event).await?,
      Ok(Err(RecvError::Lagged(_) | RecvError::Closed)) => return Ok(()),
      Err(_) => out.write_all(b": keep-alive\n\n").await?,
    }
  }
}

async fn write_event(
  out: &mut DuplexStream,
  event: &LiveEvent,
) -> std::io::Result<()> {
  let json = serde_json::to_string(event)?;
  out.write_all(format!("data: {json}\n\n").as_bytes()).await
}
