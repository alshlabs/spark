use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;

use super::ClaudeEffort;
use super::ClaudeOptions;
use super::ClaudeProcess;
use crate::platform::harness_event::ContentBlock;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RunStatus;

fn fake_claude(options: &ClaudeOptions<'_>) -> ClaudeProcess {
  let bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    .join("src/platform/harnesses/claude/testdata/fake-claude");
  ClaudeProcess::spawn(&bin, options).unwrap()
}

async fn run(
  claude: &ClaudeProcess,
  prompt: &str,
) -> Vec<HarnessEvent> {
  let mut events = claude.prompt(prompt).unwrap();
  let mut received = Vec::new();
  while let Some(event) = events.next().await {
    received.push(event);
  }
  received
}

#[tokio::test]
async fn prompt_translates_claude_output_into_harness_events() {
  let claude = fake_claude(&ClaudeOptions {
    cwd: Some(Path::new("/")),
    env: &[("TMPDIR", OsStr::new("/tmp/spark"))],
    model: Some("sonnet"),
    effort: Some(ClaudeEffort::High),
    system_prompt: Some("be brief"),
    append_system_prompt: Some("and kind"),
    skip_permissions: true,
  });

  assert_eq!(
    run(&claude, "hi").await,
    [
      HarnessEvent::RunStart,
      HarnessEvent::MessageStart,
      HarnessEvent::MessageEnd {
        model: Some("m".to_owned()),
        content: vec![
          ContentBlock::Thinking {
            text: "hmm".to_owned()
          },
          ContentBlock::Text {
            text: "-p --input-format stream-json --output-format stream-json --verbose \
               --include-partial-messages --model sonnet --effort high --system-prompt be brief \
               --append-system-prompt and kind --dangerously-skip-permissions|/|/tmp/spark"
              .to_owned()
          },
          ContentBlock::ToolCall {
            id: "t1".to_owned(),
            name: "Bash".to_owned(),
            input: serde_json::json!({ "command": "ls" }),
          },
        ],
      },
      HarnessEvent::ToolResult {
        tool_call_id: "t1".to_owned(),
        output: "a.txt".to_owned(),
        is_error: false,
      },
      HarnessEvent::ToolResult {
        tool_call_id: "t2".to_owned(),
        output: "b\nc".to_owned(),
        is_error: true,
      },
      HarnessEvent::RunEnd {
        status: RunStatus::Completed
      },
    ]
  );
}

#[tokio::test]
async fn an_error_result_fails_the_run() {
  let claude = fake_claude(&ClaudeOptions::default());

  assert_eq!(
    run(&claude, "fail").await,
    [
      HarnessEvent::RunStart,
      HarnessEvent::Error {
        message: "error_during_execution".to_owned()
      },
      HarnessEvent::RunEnd {
        status: RunStatus::Failed
      },
    ]
  );
}

#[tokio::test]
async fn interrupt_ends_the_run_as_aborted() {
  let claude = fake_claude(&ClaudeOptions::default());
  let mut events = claude.prompt("wait").unwrap();
  assert_eq!(events.next().await, Some(HarnessEvent::RunStart));

  claude.interrupt().unwrap();

  assert_eq!(
    events.next().await,
    Some(HarnessEvent::RunEnd {
      status: RunStatus::Aborted
    })
  );
  assert_eq!(events.next().await, None);
}
