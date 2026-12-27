use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::io::DuplexStream;
use tokio::sync::mpsc;

use super::HandlerContext;
use super::conversation_key;
use super::generate_title;
use super::history_cutoff;
use super::history_key;
use super::read_body;
use super::save_title;
use super::session_user;
use super::text;
use super::unix_now;
use super::user_variables;
use crate::platform::chat;
use crate::platform::chat::ChatRequest;
use crate::platform::chat::Message;
use crate::platform::chat::TurnEvent;
use crate::repository;

const MAX_BODY: u64 = 1 << 20;
const KEEP_ALIVE: Duration = Duration::from_secs(15);
const STREAM_BUFFER: usize = 64 << 10;

pub async fn iframe_api_chat_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let history_key = match history_key(&req) {
    Ok(history_key) => history_key,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let Some(body) = read_body(&mut req.body, MAX_BODY).await? else {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      "bad request: body too large",
    );
  };
  let mut request: ChatRequest = match serde_json::from_slice(&body) {
    Ok(request) => request,
    Err(err) => {
      return text(
        res,
        uhttp::StatusCode::BAD_REQUEST,
        &format!("bad request: {err}"),
      );
    }
  };
  if !request.files.is_empty() {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      "bad request: files are not supported here",
    );
  }
  if let Err(err) = request.validate() {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      &format!("bad request: {err}"),
    );
  }
  let (email, key, _) = match session_user(&ctx, &req.headers).await {
    Ok(user) => user,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  request
    .mcp_servers
    .retain(|server| ctx.turn.mcp_servers.allows(server, &email));
  if !request.mcp_servers.is_empty() {
    request.variables = match user_variables(&ctx, &email).await {
      Ok(saved) => saved.into_iter().map(|v| (v.name, v.value)).collect(),
      Err(err) => {
        eprintln!("variables of {email}: {err:#}");
        return text(
          res,
          uhttp::StatusCode::INTERNAL_SERVER_ERROR,
          "unable to read your settings",
        );
      }
    };
  }
  request.system_prompt = chat::with_chart_instructions(&request.system_prompt);

  let (body, out) = uhttp::ResponseBody::chunked(STREAM_BUFFER);
  tokio::spawn(stream_turn(ctx, email, history_key, key, request, out));
  res
    .status(uhttp::StatusCode::OK)
    .header(uhttp::headers::CONTENT_TYPE, "text/event-stream")
    .header(uhttp::headers::CACHE_CONTROL, "no-cache")
    .header("X-Accel-Buffering", "no")
    .body(body)
}

/// Runs the turn and writes its events. A failed write means the browser is
/// gone: returning drops the turn (aborting model and tool calls) and leaves
/// the history as it was.
#[allow(clippy::too_many_lines)]
async fn stream_turn(
  ctx: HandlerContext,
  email: String,
  history_key: String,
  key: String,
  request: ChatRequest,
  mut out: DuplexStream,
) {
  let history = match ctx.conversations.get(&conversation_key(
    &email,
    &history_key,
    &request.conversation,
  )) {
    Ok(history) => history,
    Err(err) => {
      eprintln!("chat {email} {}: {err}", request.conversation);
      return;
    }
  };
  let mut history = history.lock().await;
  if history.is_empty() {
    match load(&ctx, &email, &history_key, &request.conversation).await {
      Ok(saved) => *history = saved,
      Err(err) => {
        eprintln!("chat {email} {}: loading: {err:#}", request.conversation);
        let event = TurnEvent::Error {
          text: "unable to load this chat".to_owned(),
        };
        if write_event(&mut out, &event).await.is_ok()
          && let Err(err) = out.shutdown().await
        {
          eprintln!(
            "chat {email} {}: closing the stream: {err}",
            request.conversation
          );
        }
        return;
      }
    }
  }
  let is_new = history.is_empty();
  let mut messages = history.clone();
  if let Some(turns) = request.keep_turns {
    chat::keep_turns(&mut messages, turns);
  }
  messages.push(request.user_message());

  let (events, mut received) = mpsc::unbounded_channel();
  let turn = chat::run_turn(
    &ctx.turn,
    &ctx.pending,
    &request,
    &key,
    &email,
    messages,
    &events,
  );
  tokio::pin!(turn);
  let naming = async {
    if is_new {
      generate_title(&ctx, &email, &key, &request).await
    } else {
      None
    }
  };
  tokio::pin!(naming);
  // `None` until naming has finished.
  let mut title: Option<Option<String>> = None;
  let mut keep_alive =
    tokio::time::interval_at(tokio::time::Instant::now() + KEEP_ALIVE, KEEP_ALIVE);

  let result = loop {
    tokio::select! {
      Some(event) = received.recv() => {
        if write_event(&mut out, &event).await.is_err() {
          return;
        }
        keep_alive.reset();
      }
      named = &mut naming, if title.is_none() => title = Some(named),
      result = &mut turn => break result,
      _ = keep_alive.tick() => {
        if out.write_all(b": keep-alive\n\n").await.is_err() {
          return;
        }
      }
    }
  };
  while let Ok(event) = received.try_recv() {
    if write_event(&mut out, &event).await.is_err() {
      return;
    }
  }

  let completed = result.is_ok();
  let last = match result {
    Ok(messages) => {
      if let Err(err) = save(
        &ctx,
        &email,
        &history_key,
        &request,
        title.as_ref().and_then(Option::as_deref),
        &messages,
      )
      .await
      {
        eprintln!("chat {email} {}: saving: {err:#}", request.conversation);
      }
      *history = messages;
      TurnEvent::Done
    }
    Err(err) => {
      println!("chat {email} {}: {err}", request.conversation);
      TurnEvent::Error {
        text: err.to_string(),
      }
    }
  };
  if write_event(&mut out, &last).await.is_ok()
    && let Err(err) = out.shutdown().await
  {
    eprintln!(
      "chat {email} {}: closing the stream: {err}",
      request.conversation
    );
  }
  // The next message must not wait for the name.
  drop(history);

  if completed
    && title.is_none()
    && let Some(title) = naming.await
  {
    save_title(&ctx, &email, &history_key, &request, &title).await;
  }
}

/// The saved history of `email`'s conversation `id` under `history_key`; empty if there is none.
async fn load(
  ctx: &HandlerContext,
  email: &str,
  history_key: &str,
  id: &str,
) -> anyhow::Result<Vec<Message>> {
  let since = history_cutoff(ctx.history_ttl)?;
  match repository::get_conversation(&mut *ctx.db.acquire().await?, email, history_key, id, since)
    .await?
  {
    Some(stored) => Ok(serde_json::from_str(&stored.messages)?),
    None => Ok(Vec::new()),
  }
}

async fn save(
  ctx: &HandlerContext,
  email: &str,
  history_key: &str,
  request: &ChatRequest,
  title: Option<&str>,
  messages: &[Message],
) -> anyhow::Result<()> {
  let json = serde_json::to_string(messages)?;
  let first_message = chat::conversation_title(&request.message);
  let mut tx = ctx.db.begin().await?;
  repository::save_conversation(
    &mut tx,
    email,
    history_key,
    &request.conversation,
    title.unwrap_or(&first_message),
    &request.model,
    &json,
    "[]",
    unix_now()?,
  )
  .await?;
  tx.commit().await?;
  Ok(())
}

async fn write_event(
  out: &mut DuplexStream,
  event: &TurnEvent,
) -> std::io::Result<()> {
  let json = serde_json::to_string(event)?;
  out.write_all(format!("data: {json}\n\n").as_bytes()).await
}
