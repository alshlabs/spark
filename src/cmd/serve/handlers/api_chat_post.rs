use std::time::Duration;

use futures::future::OptionFuture;
use tokio::io::AsyncWriteExt;
use tokio::io::DuplexStream;
use tokio::sync::mpsc;

use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::conversation_key;
use super::generate_summary;
use super::generate_title;
use super::history_cutoff;
use super::publish_chat;
use super::read_body;
use super::save_title;
use super::session_user;
use super::text;
use super::unix_now;
use super::user_variables;
use crate::platform::bifrost::Capability;
use crate::platform::chat;
use crate::platform::chat::ChatRequest;
use crate::platform::chat::Message;
use crate::platform::chat::Steps;
use crate::platform::chat::TurnEvent;
use crate::repository;

const MAX_BODY: u64 = 16 << 20;
const KEEP_ALIVE: Duration = Duration::from_secs(15);
const STREAM_BUFFER: usize = 64 << 10;

pub async fn api_chat_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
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
  let (email, key, _) = match session_user(&ctx, &req.headers).await {
    Ok(user) => user,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let accessible: Vec<String> = ctx
    .turn
    .mcp_servers
    .names()
    .filter(|server| ctx.turn.mcp_servers.allows(server, &email))
    .map(str::to_owned)
    .collect();
  // A server can be removed while a page that offers it is open.
  request
    .mcp_servers
    .retain(|server| accessible.contains(server));
  request.reads_images = ctx.keys.has_capability(&request.model, Capability::Image);
  if let Err(err) = request.validate(&accessible) {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      &format!("bad request: {err}"),
    );
  }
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
  tokio::spawn(stream_turn(ctx, email, key, request, out));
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
  key: String,
  request: ChatRequest,
  mut out: DuplexStream,
) {
  let history = match ctx.conversations.get(&conversation_key(
    &email,
    PAGE_HISTORY_KEY,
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
    match load(&ctx, &email, &request.conversation).await {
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
  let mut steps = Steps::new(&request.message);
  let summarize = |steps: Steps| {
    let (ctx, email, key, request) = (&ctx, &email, &key, &request);
    Box::pin(async move {
      let text = generate_summary(ctx, email, key, request, &steps).await?;
      Some((steps.id(), text))
    })
  };
  // Starts with the answer, and is dropped if more tool calls follow.
  let mut summarizing = None;
  // The steps' id and summary; `None` until summarizing has finished.
  let mut summary: Option<Option<(String, String)>> = None;
  let mut keep_alive =
    tokio::time::interval_at(tokio::time::Instant::now() + KEEP_ALIVE, KEEP_ALIVE);

  let result = loop {
    tokio::select! {
      Some(event) = received.recv() => {
        if steps.record(&event) {
          summarizing = None;
          summary = None;
        } else if summarizing.is_none()
          && summary.is_none()
          && steps.need_summary()
          && steps.answering()
        {
          summarizing = Some(summarize(steps.clone()));
        }
        if write_event(&mut out, &event).await.is_err() {
          return;
        }
        keep_alive.reset();
      }
      named = &mut naming, if title.is_none() => {
        if let Some(text) = &named {
          let event = TurnEvent::Title { text: text.clone() };
          if write_event(&mut out, &event).await.is_err() {
            return;
          }
        }
        title = Some(named);
      }
      Some(summarized) = OptionFuture::from(summarizing.as_mut()) => {
        summarizing = None;
        if let Some((_, text)) = &summarized {
          let event = TurnEvent::Summary { text: text.clone() };
          if write_event(&mut out, &event).await.is_err() {
            return;
          }
        }
        summary = Some(summarized);
      }
      result = &mut turn => break result,
      _ = keep_alive.tick() => {
        if out.write_all(b": keep-alive\n\n").await.is_err() {
          return;
        }
      }
    }
  };
  while let Ok(event) = received.try_recv() {
    if steps.record(&event) {
      summarizing = None;
      summary = None;
    }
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
  let mut connected = write_event(&mut out, &last).await.is_ok();
  // The next message must not wait for the name and the summary.
  drop(history);

  if completed {
    if summarizing.is_none() && summary.is_none() && steps.need_summary() {
      summarizing = Some(summarize(steps));
    }
    let (named, summarized) = tokio::join!(
      async { if title.is_none() { naming.await } else { None } },
      OptionFuture::from(summarizing),
    );
    if let Some(text) = named
      && save_title(&ctx, &email, PAGE_HISTORY_KEY, &request, &text).await
    {
      publish_chat(&ctx, &email, &request.conversation).await;
      connected = connected
        && write_event(&mut out, &TurnEvent::Title { text })
          .await
          .is_ok();
    }
    let sent = summary.is_some();
    if let Some((steps_id, text)) = summary.or(summarized).flatten() {
      if let Err(err) = save_summary(&ctx, &email, &request, &steps_id, &text).await {
        eprintln!(
          "chat {email} {}: saving a summary: {err:#}",
          request.conversation
        );
      }
      connected = connected
        && (sent
          || write_event(&mut out, &TurnEvent::Summary { text })
            .await
            .is_ok());
    }
  }
  if connected && let Err(err) = out.shutdown().await {
    eprintln!(
      "chat {email} {}: closing the stream: {err}",
      request.conversation
    );
  }
}

/// The saved history of `email`'s conversation `id`; empty if there is none.
async fn load(
  ctx: &HandlerContext,
  email: &str,
  id: &str,
) -> anyhow::Result<Vec<Message>> {
  let since = history_cutoff(ctx.history_ttl)?;
  match repository::get_conversation(
    &mut *ctx.db.acquire().await?,
    email,
    PAGE_HISTORY_KEY,
    id,
    since,
  )
  .await?
  {
    Some(stored) => Ok(serde_json::from_str(&stored.messages)?),
    None => Ok(Vec::new()),
  }
}

async fn save(
  ctx: &HandlerContext,
  email: &str,
  request: &ChatRequest,
  title: Option<&str>,
  messages: &[Message],
) -> anyhow::Result<()> {
  let json = serde_json::to_string(messages)?;
  let mcp_servers = serde_json::to_string(&request.mcp_servers)?;
  let first_message = chat::conversation_title(&request.message);
  let mut tx = ctx.db.begin().await?;
  repository::save_conversation(
    &mut tx,
    email,
    PAGE_HISTORY_KEY,
    &request.conversation,
    title.unwrap_or(&first_message),
    &request.model,
    &json,
    &mcp_servers,
    unix_now()?,
  )
  .await?;
  tx.commit().await?;
  publish_chat(ctx, email, &request.conversation).await;
  Ok(())
}

async fn save_summary(
  ctx: &HandlerContext,
  email: &str,
  request: &ChatRequest,
  steps_id: &str,
  summary: &str,
) -> anyhow::Result<()> {
  let mut tx = ctx.db.begin().await?;
  repository::save_step_summary(
    &mut tx,
    email,
    PAGE_HISTORY_KEY,
    &request.conversation,
    steps_id,
    summary,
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
