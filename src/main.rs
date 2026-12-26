mod cmd;
mod platform;
mod repository;

use clap::Parser;
use clap::Subcommand;

#[derive(Debug, Parser)]
#[command(version)]
struct Command {
  #[clap(subcommand)]
  command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
  /// Run the web server
  #[clap(name = "serve")]
  Serve(Box<cmd::serve::ServeCommand>),
  /// Update the binary to the latest release
  #[clap(name = "upgrade", visible_aliases = ["up", "u"])]
  Upgrade(cmd::upgrade::UpgradeCommand),
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
  match Command::parse().command {
    Commands::Serve(args) => cmd::serve::main(&args).await,
    Commands::Upgrade(args) => cmd::upgrade::main(&args).await,
  }
}
