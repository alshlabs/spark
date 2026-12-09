use std::time::Duration;
use std::time::SystemTime;

use anyhow::Context;
use tokio_util::sync::CancellationToken;

use super::handlers::HandlerContext;
use crate::platform::repository;

const INTERVAL: Duration = Duration::from_hours(1);
const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// At startup and then every hour until `stop`, deletes the runs that finished more than
/// `log_retention_days` ago, when it is set.
pub async fn run(
  ctx: HandlerContext,
  stop: CancellationToken,
) {
  let mut interval = tokio::time::interval(INTERVAL);
  loop {
    tokio::select! {
      _ = interval.tick() => {}
      () = stop.cancelled() => return,
    }
    let Some(days) = ctx.config().config.log_retention_days else {
      continue;
    };
    if let Err(error) = expire(&ctx, i64::from(days.get())).await {
      eprintln!("log expiry: {error:#}");
    }
  }
}

async fn expire(
  ctx: &HandlerContext,
  days: i64,
) -> anyhow::Result<()> {
  let now = SystemTime::now()
    .duration_since(SystemTime::UNIX_EPOCH)
    .context("system clock is before 1970")?;
  let now = i64::try_from(now.as_millis()).context("system clock is too far in the future")?;
  let before = days
    .checked_mul(DAY_MILLIS)
    .and_then(|retention| now.checked_sub(retention))
    .context("log_retention_days is too large")?;
  repository::delete_workflow_runs_finished_before(&ctx.db, before).await?;
  repository::delete_prompt_runs_finished_before(&ctx.db, before).await?;
  Ok(())
}
