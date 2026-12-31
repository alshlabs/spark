use std::env::consts::ARCH;
use std::env::consts::OS;
use std::io::ErrorKind;
use std::path::Path;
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

  // Homebrew and Scoop run it through links, and the marker is next to the real file.
  let exe = std::env::current_exe()
    .and_then(|exe| exe.canonicalize())
    .context("unable to find the running executable")?;
  if let Some(command) = managed_by(&exe)? {
    anyhow::bail!("spark was installed by a package manager; to upgrade it, run: {command}");
  }

  match update.update()? {
    VersionStatus::Updated(version) => println!("Upgraded {CURRENT_VERSION} -> {version}"),
    _ => println!("Already on the latest version ({CURRENT_VERSION})"),
  }
  Ok(())
}

/// The command that upgrades this install, from the marker a package manager's package adds.
fn managed_by(exe: &Path) -> anyhow::Result<Option<String>> {
  let dir = exe.with_file_name("");
  let marker = if cfg!(windows) {
    dir.join("managed-by")
  } else {
    dir.join("../share").join("spark").join("managed-by")
  };

  match std::fs::read_to_string(&marker) {
    Ok(command) => Ok(Some(command.trim().to_owned())),
    Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
      Ok(None)
    }
    Err(error) => Err(error).with_context(|| format!("read {}", marker.display())),
  }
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn reads_the_upgrade_command_of_a_package_manager() {
    let root = std::env::temp_dir().join(format!("spark-managed-by-{}", std::process::id()));
    let (exe, marker) = if cfg!(windows) {
      (root.join("spark.exe"), root.join("managed-by"))
    } else {
      (root.join("bin/spark"), root.join("share/spark/managed-by"))
    };
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();

    assert_eq!(managed_by(&exe).unwrap(), None);
    std::fs::write(&marker, "brew upgrade spark\n").unwrap();
    assert_eq!(
      managed_by(&exe).unwrap().as_deref(),
      Some("brew upgrade spark")
    );
    std::fs::remove_dir_all(&root).unwrap();
  }
}
