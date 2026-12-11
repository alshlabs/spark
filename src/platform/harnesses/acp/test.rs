use std::path::Path;
use std::path::PathBuf;

use super::AcpOptions;
use super::AcpProcess;
use crate::platform::harness_event::ContentBlock;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RunStatus;

fn fake_acp() -> AcpProcess {
  let bin =
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/platform/harnesses/acp/testdata/fake-acp");
  AcpProcess::spawn(
    &bin,
    &AcpOptions {
      cwd: Path::new("."),
      env: &[],
      args: &["--acp".to_owned()],
    },
  )
  .unwrap()
}

async fn run(text: &str) -> Vec<HarnessEvent> {
  let mut events = fake_acp().prompt(text).await.unwrap();
  let mut received = Vec::new();
  while let Some(event) = events.next().await {
    received.push(event);
  }
  received
}

#[tokio::test]
async fn prompt_translates_session_updates_into_harness_events() {
  assert_eq!(
    run("hi").await,
    [
      HarnessEvent::RunStart,
      HarnessEvent::MessageStart,
      HarnessEvent::MessageEnd {
        model: None,
        content: vec![
          ContentBlock::Thinking {
            text: "hmm".to_owned()
          },
          ContentBlock::Text {
            text: "let me look".to_owned()
          },
          ContentBlock::ToolCall {
            id: "t1".to_owned(),
            name: "ls".to_owned(),
            input: serde_json::json!({ "command": "ls" }),
          },
        ],
      },
      HarnessEvent::ToolResult {
        tool_call_id: "t1".to_owned(),
        output: "a.txt\nedited /w/b.txt".to_owned(),
        is_error: false,
      },
      HarnessEvent::MessageStart,
      HarnessEvent::MessageEnd {
        model: None,
        content: vec![ContentBlock::Text {
          text: "done".to_owned()
        }],
      },
      HarnessEvent::RunEnd {
        status: RunStatus::Completed
      },
    ]
  );
}

#[tokio::test]
async fn cancel_ends_the_run_as_aborted() {
  let mut events = fake_acp().prompt("wait").await.unwrap();
  assert_eq!(events.next().await, Some(HarnessEvent::RunStart));

  events.cancel().unwrap();

  assert_eq!(
    events.next().await,
    Some(HarnessEvent::RunEnd {
      status: RunStatus::Aborted
    })
  );
  assert_eq!(events.next().await, None);
}

#[tokio::test]
async fn other_stop_reasons_fail_the_run() {
  assert_eq!(
    run("refuse").await,
    [
      HarnessEvent::RunStart,
      HarnessEvent::Error {
        message: "agent stopped: refusal".to_owned()
      },
      HarnessEvent::RunEnd {
        status: RunStatus::Failed
      },
    ]
  );
}

#[tokio::test]
async fn an_error_response_fails_the_run() {
  assert_eq!(
    run("fail").await,
    [
      HarnessEvent::RunStart,
      HarnessEvent::Error {
        message: "Internal error: boom".to_owned()
      },
      HarnessEvent::RunEnd {
        status: RunStatus::Failed
      },
    ]
  );
}
