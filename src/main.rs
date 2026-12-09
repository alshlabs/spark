mod cmd;
mod platform;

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
  /// Run the agent runtime
  #[clap(name = "serve")]
  Serve(cmd::serve::ServeCommand),
  /// Update the binary to the latest release
  #[clap(name = "upgrade", visible_aliases = ["up", "u"])]
  Upgrade(cmd::upgrade::UpgradeCommand),
  /// Run a local workflow folder on a Spark server
  #[clap(name = "test")]
  Test(cmd::test::TestCommand),
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
  match Command::parse().command {
    Commands::Serve(args) => cmd::serve::main(&args).await,
    Commands::Upgrade(args) => cmd::upgrade::main(&args),
    Commands::Test(args) => cmd::test::main(&args).await,
  }
}
