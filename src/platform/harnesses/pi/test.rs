use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;

use super::PiError;
use super::PiOptions;
use super::PiProcess;
use super::ThinkingLevel;
use crate::platform::harness_event::ContentBlock;
use crate::platform::harness_event::HarnessEvent;
use crate::platform::harness_event::RunStatus;

fn fake_pi_with(options: &PiOptions<'_>) -> PiProcess {
  let bin =
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/platform/harnesses/pi/testdata/fake-pi");
  PiProcess::spawn(&bin, options).unwrap()
}

fn fake_pi() -> PiProcess {
  fake_pi_with(&PiOptions::default())
}

#[tokio::test]
async fn returns_matching_response_and_skips_other_output() {
  let levels = fake_pi().get_available_thinking_levels().await.unwrap();
  assert_eq!(levels, [ThinkingLevel::Off, ThinkingLevel::High]);
}

#[tokio::test]
async fn set_model_sends_provider_and_model_id() {
  let model = fake_pi().set_model("p", "m").await.unwrap();
  assert_eq!((model.provider.as_str(), model.id.as_str()), ("p", "m"));
}

#[tokio::test]
async fn rejected_command_returns_error() {
  let error = fake_pi().get_available_models().await.unwrap_err();
  assert!(matches!(error, PiError::Rejected(message) if message == "rejected"));
}

#[tokio::test]
async fn prompt_translates_pi_output_into_harness_events() {
  let pi = fake_pi_with(&PiOptions {
    cwd: Some(Path::new("/")),
    env: &[("TMPDIR", OsStr::new("/tmp/spark"))],
    model: Some("p/m"),
    thinking_level: Some(ThinkingLevel::High),
    system_prompt: Some("be brief"),
    append_system_prompt: Some("and kind"),
    skills: &[PathBuf::from("/s/a"), PathBuf::from("/s/b")],
    approve: true,
  });
  let mut events = pi.prompt("hi").await.unwrap();

  let mut received = Vec::new();
  while let Some(event) = events.next().await {
    received.push(event);
  }

  assert_eq!(
    received,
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
            text: "--mode rpc --model p/m --thinking high --system-prompt be brief \
               --append-system-prompt and kind --skill /s/a --skill /s/b --approve|/|/tmp/spark"
              .to_owned()
          },
          ContentBlock::ToolCall {
            id: "t1".to_owned(),
            name: "bash".to_owned(),
            input: serde_json::json!({ "command": "ls" }),
          },
        ],
      },
      HarnessEvent::ToolResult {
        tool_call_id: "t1".to_owned(),
        output: "a.txt\nb.txt".to_owned(),
        is_error: false,
      },
      HarnessEvent::MessageEnd {
        model: Some("m".to_owned()),
        content: vec![],
      },
      HarnessEvent::Error {
        message: "boom".to_owned()
      },
      HarnessEvent::RunEnd {
        status: RunStatus::Failed
      },
    ]
  );
}

#[tokio::test]
async fn abort_ends_the_run_as_aborted() {
  let pi = fake_pi();
  let mut events = pi.prompt("wait").await.unwrap();
  assert_eq!(events.next().await, Some(HarnessEvent::RunStart));

  pi.abort().await.unwrap();

  assert_eq!(
    events.next().await,
    Some(HarnessEvent::MessageEnd {
      model: Some("m".to_owned()),
      content: vec![],
    })
  );
  assert_eq!(
    events.next().await,
    Some(HarnessEvent::RunEnd {
      status: RunStatus::Aborted
    })
  );
  assert_eq!(events.next().await, None);
}
