use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use tokio_util::sync::CancellationToken;

use super::handlers::HandlerContext;
use super::handlers::start_workflow_run;
use crate::platform::cron::Schedule;
use crate::platform::workflow_files;
use crate::platform::workflow_files::TRIGGER_CRON;

/// The cron trigger nodes the schedules match at `secs`, as their workflow id and node id.
async fn due_triggers(
  workflows_dir: &std::path::Path,
  secs: u64,
) -> Vec<(String, u64)> {
  let listed = match workflow_files::list(workflows_dir).await {
    Ok(listed) => listed,
    Err(error) => {
      eprintln!(
        "cron: unable to list workflows: {:#}",
        anyhow::Error::from(error)
      );
      return Vec::new();
    }
  };
  let mut due = Vec::new();
  for entry in listed {
    let Ok(workflow) = entry else {
      continue;
    };
    for node in &workflow.nodes {
      if node.kind != TRIGGER_CRON || !node.is_enabled() {
        continue;
      }
      let schedule = node.fields.get("schedule");
      match schedule {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::String(text)) => {
          if text.trim().is_empty() {
            continue;
          }
          match Schedule::parse(text) {
            Ok(schedule) => {
              if schedule.matches(secs) {
                due.push((workflow.id.clone(), node.id));
              }
            }
            Err(error) => {
              eprintln!(
                "cron: workflow {} node {}: invalid schedule {text:?}: {error}",
                workflow.id, node.id
              );
            }
          }
        }
        Some(_) => {
          eprintln!(
            "cron: workflow {} node {}: schedule is not text",
            workflow.id, node.id
          );
        }
      }
    }
  }
  due
}

/// Starts a run of each cron trigger whose schedule matches, at every UTC minute, until `stop`.
pub async fn run(
  ctx: HandlerContext,
  stop: CancellationToken,
) {
  let mut last_minute: Option<u64> = None;
  loop {
    let wait = match SystemTime::now().duration_since(UNIX_EPOCH) {
      Ok(now) => Duration::from_secs(60 - now.as_secs() % 60),
      Err(error) => {
        eprintln!("cron: unable to read the clock: {error}");
        Duration::from_secs(60)
      }
    };
    tokio::select! {
      () = tokio::time::sleep(wait) => {}
      () = stop.cancelled() => return,
    }
    let secs = match SystemTime::now().duration_since(UNIX_EPOCH) {
      Ok(now) => now.as_secs(),
      Err(error) => {
        eprintln!("cron: unable to read the clock: {error}");
        continue;
      }
    };
    let minute = secs / 60;
    if last_minute == Some(minute) {
      continue;
    }
    last_minute = Some(minute);

    let due = due_triggers(&ctx.workflows_dir, secs).await;

    for (workflow_id, node) in due {
      let workflow = match workflow_files::get(&ctx.workflows_dir, &workflow_id).await {
        Ok(Some(workflow))
          if workflow
            .nodes
            .iter()
            .any(|candidate| candidate.id == node && candidate.kind == TRIGGER_CRON) =>
        {
          workflow
        }
        Ok(_) => continue,
        Err(error) => {
          eprintln!(
            "cron: unable to read workflow {workflow_id} for node {node}: {:#}",
            anyhow::Error::from(error)
          );
          continue;
        }
      };
      match start_workflow_run(
        ctx.clone(),
        workflow,
        node,
        serde_json::json!({}),
        None,
        None,
      )
      .await
      {
        Ok(Some(_)) => {}
        Ok(None) => return,
        Err(error) => {
          eprintln!(
            "cron: workflow {workflow_id} node {node}: unable to start a run: {:#}",
            anyhow::Error::from(error)
          );
        }
      }
    }
  }
}
