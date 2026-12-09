use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;

use crate::platform::workflow_archive;

#[derive(Debug, clap::Parser)]
pub struct TestCommand {
  /// Workflow folder, holding `workflow.yaml`
  pub dir: PathBuf,
  /// URL of the Spark server, e.g. `https://spark.example.com`
  #[clap(long, env = "SPARK_SERVER")]
  pub server: String,
  /// API token, created on the server's Account page
  #[clap(long, env = "SPARK_TOKEN", hide_env_values = true)]
  pub token: String,
  /// Id of the trigger node to run from [default: the workflow's only trigger]
  #[clap(long)]
  pub node: Option<u64>,
  /// JSON file holding the event the trigger outputs [default: {}]
  #[clap(long)]
  pub event: Option<PathBuf>,
}

#[derive(serde::Deserialize)]
struct Started {
  workflow_run_id: String,
}

#[derive(serde::Deserialize)]
struct Run {
  status: String,
  logs: Vec<Log>,
}

#[derive(serde::Deserialize)]
struct Log {
  seq: i64,
  node_id: Option<u64>,
  level: String,
  value: serde_json::Value,
}

pub async fn main(args: &TestCommand) -> anyhow::Result<()> {
  let server = args.server.trim_end_matches('/');
  let event = match &args.event {
    Some(path) => {
      let text = tokio::fs::read_to_string(path)
        .await
        .with_context(|| format!("reading {}", path.display()))?;
      serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?
    }
    None => serde_json::json!({}),
  };
  let dir = args.dir.clone();
  let archive = tokio::task::spawn_blocking(move || workflow_archive::pack(&dir, &event))
    .await
    .context("packing the workflow")??;

  let client = reqwest::Client::builder()
    .timeout(Duration::from_secs(60))
    .build()
    .context("creating the HTTP client")?;
  let url = match args.node {
    Some(node) => format!("{server}/api/workflow-runs?node={node}"),
    None => format!("{server}/api/workflow-runs"),
  };
  let response = client
    .post(&url)
    .bearer_auth(&args.token)
    .header(reqwest::header::CONTENT_TYPE, "application/gzip")
    .body(archive)
    .send()
    .await
    .with_context(|| format!("sending the workflow to {url}"))?;
  let Started { workflow_run_id } = read(response).await?;
  println!("{server}/workflow-runs/{workflow_run_id}");

  let ctrl_c = tokio::signal::ctrl_c();
  tokio::pin!(ctrl_c);
  let mut cancelled = false;
  let mut after = 0;
  loop {
    let url = format!("{server}/api/workflow-runs/{workflow_run_id}?after={after}");
    let response = client
      .get(&url)
      .bearer_auth(&args.token)
      .send()
      .await
      .with_context(|| format!("reading the run from {url}"))?;
    let run: Run = read(response).await?;
    for log in run.logs {
      after = log.seq;
      let source = log
        .node_id
        .map_or_else(|| "run".to_owned(), |node| format!("node {node}"));
      match log.value {
        serde_json::Value::String(text) => println!("[{source}] {}: {text}", log.level),
        value => println!("[{source}] {}: {value}", log.level),
      }
    }
    match run.status.as_str() {
      "running" => {}
      "completed" => return Ok(()),
      status => anyhow::bail!("run {workflow_run_id} {status}"),
    }
    tokio::select! {
      result = &mut ctrl_c, if !cancelled => {
        result.context("listening for Ctrl-C")?;
        cancelled = true;
        eprintln!("cancelling run {workflow_run_id}");
        let url = format!("{server}/api/workflow-runs/{workflow_run_id}/cancel");
        let response = client
          .post(&url)
          .bearer_auth(&args.token)
          .send()
          .await
          .with_context(|| format!("cancelling the run at {url}"))?;
        if !response.status().is_success() {
          eprintln!("unable to cancel run {workflow_run_id}: {}", error_text(response).await);
        }
      }
      () = tokio::time::sleep(Duration::from_secs(1)) => {}
    }
  }
}

/// The JSON body of a successful response, or the server's error.
async fn read<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> anyhow::Result<T> {
  if !response.status().is_success() {
    anyhow::bail!("{}", error_text(response).await);
  }
  response
    .json()
    .await
    .context("reading the server's response")
}

/// The `error` the server sent with a failed response, prefixed with the status.
async fn error_text(response: reqwest::Response) -> String {
  let status = response.status();
  match response.json::<serde_json::Value>().await {
    Ok(body) => match body.get("error").and_then(serde_json::Value::as_str) {
      Some(error) => format!("{status}: {error}"),
      None => format!("{status}: {body}"),
    },
    Err(error) => format!("{status}: unreadable response: {error}"),
  }
}
