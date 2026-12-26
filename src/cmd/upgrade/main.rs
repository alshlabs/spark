use std::env::consts::ARCH;
use std::env::consts::OS;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Context;
use self_update::UpdateStrategy;
use self_update::VersionStatus;
use self_update::backends::github;

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, clap::Parser)]
pub struct UpgradeCommand {
  /// Check whether a newer version is available without installing it
  #[clap(long)]
  pub check: bool,
}

/// Replaces the running executable with the latest GitHub release.
pub async fn main(args: &UpgradeCommand) -> anyhow::Result<()> {
  // Release builds have a plain x.y.z version; a local build has a suffix.
  if CURRENT_VERSION.contains('-') {
    println!("This is a development build ({CURRENT_VERSION}), so it can't be upgraded");
    return Ok(());
  }

  let check = args.check;
  // self_update uses reqwest's blocking client, which panics on an async thread.
  tokio::task::spawn_blocking(move || upgrade(check))
    .await?
    .context("upgrade failed")
}

fn upgrade(check: bool) -> anyhow::Result<()> {
  let arch = match ARCH {
    "x86_64" => "amd64",
    "aarch64" => "arm64",
    other => other,
  };
  let asset_name = format!("spark-{OS}-{arch}.tar.gz");

  let update = github::Update::configure()
    .repo_owner("alshlabs")
    .repo_name("spark")
    .bin_name("spark")
    .current_version(CURRENT_VERSION)
    .update_strategy(UpdateStrategy::Latest)
    .asset_matcher(move |assets| {
      assets
        .iter()
        .find(|asset| asset.name() == asset_name)
        .cloned()
    })
    .timeout(Duration::from_mins(10))
    .progress_callback(progress())
    .unattended()
    .build()?;

  if check {
    match update.is_update_available()? {
      Some(release) => println!(
        "Update available: {CURRENT_VERSION} -> {}",
        release.version()
      ),
      None => println!("Already on the latest version ({CURRENT_VERSION})"),
    }
    return Ok(());
  }

  match update.update()? {
    VersionStatus::Updated(version) => println!("Upgraded {CURRENT_VERSION} -> {version}"),
    _ => println!("Already on the latest version ({CURRENT_VERSION})"),
  }
  Ok(())
}

fn progress() -> impl Fn(u64, Option<u64>) + Send + Sync + 'static {
  let reported = AtomicU64::new(0);

  move |downloaded, total| {
    let quarter = total
      .and_then(|total| downloaded.saturating_mul(4).checked_div(total))
      .unwrap_or(0);
    if reported.fetch_max(quarter, Ordering::Relaxed) < quarter {
      println!("Downloaded {}%", quarter.saturating_mul(25));
    }
  }
}
