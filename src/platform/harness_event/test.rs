use super::ContentBlock;
use super::HarnessEvent;
use super::RecordedEvent;
use super::RunStatus;
use super::response;

#[test]
fn a_recorded_event_is_the_event_with_its_time() {
  let event = RecordedEvent {
    at: Some(5),
    event: HarnessEvent::RunStart,
  };
  let json = serde_json::to_string(&event).unwrap();
  assert_eq!(json, r#"{"at":5,"type":"run_start"}"#);
  assert_eq!(serde_json::from_str::<RecordedEvent>(&json).unwrap(), event);
}

#[test]
fn an_event_saved_without_a_time_has_none() {
  assert_eq!(
    serde_json::from_str::<RecordedEvent>(r#"{"type":"error","message":"a"}"#).unwrap(),
    RecordedEvent {
      at: None,
      event: HarnessEvent::Error {
        message: "a".to_owned()
      },
    }
  );
}

fn message(content: Vec<ContentBlock>) -> RecordedEvent {
  RecordedEvent {
    at: None,
    event: HarnessEvent::MessageEnd {
      model: None,
      content,
    },
  }
}

fn text(text: &str) -> ContentBlock {
  ContentBlock::Text {
    text: text.to_owned(),
  }
}

#[test]
fn the_response_is_the_text_of_the_last_message_with_text() {
  let tool_call = ContentBlock::ToolCall {
    id: "call".to_owned(),
    name: "read".to_owned(),
    input: serde_json::json!({}),
  };
  let thinking = ContentBlock::Thinking {
    text: "hmm".to_owned(),
  };
  let events = [
    message(vec![text("first")]),
    message(vec![thinking, text("Hello "), text("World")]),
    message(vec![tool_call]),
    RecordedEvent {
      at: None,
      event: HarnessEvent::RunEnd {
        status: RunStatus::Completed,
      },
    },
  ];
  assert_eq!(response(&events), "Hello World");
}

#[test]
fn a_run_without_text_has_an_empty_response() {
  assert_eq!(response(&[message(vec![])]), "");
}
