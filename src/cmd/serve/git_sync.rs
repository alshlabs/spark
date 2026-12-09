use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use tokio_util::sync::CancellationToken;

use super::handlers::HandlerContext;

const INTERVAL: Duration = Duration::from_secs(30);
const GIT_TIMEOUT: Duration = Duration::from_secs(60);

/// Every 30 seconds, and whenever `sync_git_home` is notified, until `stop`, commits local changes in the Spark home directory, then pulls
/// and pushes, when `auto_sync_git_home` is set and the directory is a git repository.
pub async fn run(
  ctx: HandlerContext,
  stop: CancellationToken,
) {
  loop {
    tokio::select! {
      () = tokio::time::sleep(INTERVAL) => {}
      () = ctx.sync_git_home.notified() => {}
      () = stop.cancelled() => return,
    }
    if !ctx.config().config.auto_sync_git_home {
      continue;
    }
    match tokio::fs::try_exists(ctx.home_dir.join(".git")).await {
      Ok(true) => {}
      Ok(false) => continue,
      Err(error) => {
        eprintln!("git sync: unable to check for a repository: {error}");
        continue;
      }
    }
    if let Err(error) = sync(&ctx.home_dir).await {
      eprintln!("git sync: {error:#}");
    }
  }
}

async fn sync(dir: &Path) -> anyhow::Result<()> {
  if !git(dir, &["status", "--porcelain"]).await?.is_empty() {
    git(dir, &["add", "--all"]).await?;
    git(dir, &["commit", "--message", "spark: sync"]).await?;
  }
  git(dir, &["pull", "--rebase", "--autostash"]).await?;
  git(dir, &["push"]).await?;
  Ok(())
}

async fn git(
  dir: &Path,
  args: &[&str],
) -> anyhow::Result<Vec<u8>> {
  let output = tokio::process::Command::new("git")
    .arg("-C")
    .arg(dir)
    .args(args)
    .env("GIT_TERMINAL_PROMPT", "0")
    .kill_on_drop(true)
    .output();
  let output = tokio::time::timeout(GIT_TIMEOUT, output)
    .await
    .with_context(|| format!("git {} timed out", args.join(" ")))?
    .with_context(|| format!("running git {}", args.join(" ")))?;
  if !output.status.success() {
    anyhow::bail!(
      "git {} failed: {}",
      args.join(" "),
      String::from_utf8_lossy(&output.stderr).trim()
    );
  }
  Ok(output.stdout)
}
