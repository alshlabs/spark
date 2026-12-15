use std::path::Path;
use std::path::PathBuf;

use super::BrokenWorkflow;
use super::TEXT;
use super::TEXT_HANDLEBARS;
use super::TRIGGER_CRON;
use super::TRIGGER_PROGRAMMATIC;
use super::TYPESCRIPT;
use super::TYPESCRIPT_SIMPLE;
use super::Workflow;
use super::WorkflowFilesError;
use super::WorkflowLink;
use super::WorkflowNode;
use super::create;
use super::delete;
use super::find_programmatic_trigger;
use super::get;
use super::is_valid_id;
use super::list;
use super::update;

fn temp_dir() -> PathBuf {
  std::env::temp_dir().join(uuid::Uuid::new_v4().to_string())
}

fn node(
  id: u64,
  kind: &str,
  fields: serde_json::Value,
) -> WorkflowNode {
  WorkflowNode {
    id,
    kind: kind.to_owned(),
    name: None,
    position: [f64::from(u32::try_from(id).unwrap_or_default()), 10.0],
    size: None,
    color: None,
    bgcolor: None,
    collapsed: false,
    fields: serde_json::from_value(fields).unwrap(),
  }
}

fn workflow(
  id: &str,
  name: &str,
  nodes: Vec<WorkflowNode>,
) -> Workflow {
  Workflow {
    id: id.to_owned(),
    name: name.to_owned(),
    nodes,
    links: vec![WorkflowLink {
      from_node: 1,
      from_output: "on_event".to_owned(),
      to_node: 2,
      to_input: "input".to_owned(),
    }],
  }
}

fn typescript_workflow(
  id: &str,
  name: &str,
) -> Workflow {
  workflow(
    id,
    name,
    vec![
      node(1, "trigger_webhook", serde_json::json!({})),
      node(
        2,
        TYPESCRIPT,
        serde_json::json!({ "text": "return 1", "outputs": ["a"] }),
      ),
      node(
        3,
        TYPESCRIPT_SIMPLE,
        serde_json::json!({ "text": "return 2" }),
      ),
      node(4, TYPESCRIPT, serde_json::json!({ "outputs": ["b"] })),
      node(
        5,
        TEXT_HANDLEBARS,
        serde_json::json!({ "text": "hi {{x}}" }),
      ),
      node(6, TEXT, serde_json::json!({ "text": "plain" })),
    ],
  )
}

fn read_yaml(
  dir: &Path,
  id: &str,
  file_name: &str,
) -> serde_json::Value {
  let contents = std::fs::read_to_string(dir.join(id).join(file_name)).unwrap();
  serde_yaml_ng::from_str(&contents).unwrap()
}

fn read_text_file(
  dir: &Path,
  id: &str,
  path: &str,
) -> Option<String> {
  std::fs::read_to_string(dir.join(id).join(path)).ok()
}

fn field_text(
  workflow_json: &serde_json::Value,
  index: usize,
) -> Option<&serde_json::Value> {
  workflow_json
    .get("nodes")?
    .get(index)?
    .get("fields")?
    .get("text")
}

#[tokio::test]
async fn create_then_get_returns_the_workflow_with_text_kept_in_text_files() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  let saved = typescript_workflow(&id, "triage");

  create(&dir, &saved).await.unwrap();

  assert_eq!(get(&dir, &id).await.unwrap(), Some(saved));
  assert_eq!(
    read_text_file(&dir, &id, "typescript/2.ts").as_deref(),
    Some("return 1")
  );
  assert_eq!(
    read_text_file(&dir, &id, "typescript_simple/3.ts").as_deref(),
    Some("return 2")
  );
  assert_eq!(
    read_text_file(&dir, &id, "handlebars/5.hbs").as_deref(),
    Some("hi {{x}}")
  );
  assert_eq!(
    read_text_file(&dir, &id, "text/6.txt").as_deref(),
    Some("plain")
  );
  assert_eq!(read_text_file(&dir, &id, "typescript/4.ts"), None);
  assert_eq!(read_text_file(&dir, &id, "functions/2.ts"), None);
  assert_eq!(read_text_file(&dir, &id, "typescript/3.ts"), None);
  let json = read_yaml(&dir, &id, "workflow.yaml");
  assert_eq!(json.get("id"), None);
  assert_eq!(field_text(&json, 1), None);
  assert_eq!(field_text(&json, 2), None);
  assert_eq!(field_text(&json, 4), None);
  assert_eq!(field_text(&json, 5), None);
  for node in json.get("nodes").unwrap().as_array().unwrap() {
    assert_eq!(node.get("position"), None);
    assert_eq!(node.get("size"), None);
  }
  let meta = read_yaml(&dir, &id, "workflow.meta.yaml");
  let layout = meta.get("nodes").unwrap().get("2").unwrap();
  assert_eq!(layout.get("x"), Some(&serde_json::json!(2.0)));
  assert_eq!(layout.get("y"), Some(&serde_json::json!(10.0)));
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn get_reads_text_files_edited_by_hand() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  let saved = typescript_workflow(&id, "triage");
  create(&dir, &saved).await.unwrap();

  let workflow_dir = dir.join(&id);
  std::fs::write(workflow_dir.join("typescript").join("2.ts"), "return 42").unwrap();
  std::fs::write(workflow_dir.join("handlebars").join("5.hbs"), "bye {{y}}").unwrap();
  std::fs::write(workflow_dir.join("text").join("6.txt"), "edited").unwrap();

  let read = get(&dir, &id).await.unwrap().unwrap();
  let text_of = |node_id: u64| {
    read
      .nodes
      .iter()
      .find(|node| node.id == node_id)
      .and_then(|node| node.fields.get("text"))
      .cloned()
  };
  assert_eq!(text_of(2), Some(serde_json::json!("return 42")));
  assert_eq!(text_of(5), Some(serde_json::json!("bye {{y}}")));
  assert_eq!(text_of(6), Some(serde_json::json!("edited")));
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn update_replaces_the_workflow_and_removes_text_files_of_removed_nodes() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  create(&dir, &typescript_workflow(&id, "triage"))
    .await
    .unwrap();
  let workflow_dir = dir.join(&id);
  std::fs::write(workflow_dir.join("typescript").join("notes.txt"), "keep me").unwrap();
  std::fs::write(workflow_dir.join("text").join("notes.txt"), "keep me too").unwrap();

  let mut updated = typescript_workflow(&id, "summary");
  updated.nodes.retain(|node| node.id != 3 && node.id != 6);
  assert!(update(&dir, &updated).await.unwrap());

  assert_eq!(get(&dir, &id).await.unwrap(), Some(updated));
  assert_eq!(read_text_file(&dir, &id, "typescript_simple/3.ts"), None);
  assert_eq!(read_text_file(&dir, &id, "text/6.txt"), None);
  assert_eq!(
    read_text_file(&dir, &id, "typescript/2.ts").as_deref(),
    Some("return 1")
  );
  assert_eq!(
    read_text_file(&dir, &id, "typescript/notes.txt").as_deref(),
    Some("keep me")
  );
  assert_eq!(
    read_text_file(&dir, &id, "text/notes.txt").as_deref(),
    Some("keep me too")
  );
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn list_returns_workflows_by_name_then_broken_folders() {
  let dir = temp_dir();
  let first = workflow(&uuid::Uuid::new_v4().to_string(), "b", vec![]);
  let second = workflow(&uuid::Uuid::new_v4().to_string(), "a", vec![]);
  create(&dir, &first).await.unwrap();
  create(&dir, &second).await.unwrap();
  std::fs::create_dir_all(dir.join(".git")).unwrap();
  let broken_id = uuid::Uuid::new_v4().to_string();
  std::fs::create_dir_all(dir.join(&broken_id)).unwrap();
  std::fs::write(
    dir.join(&broken_id).join("workflow.yaml"),
    "name: [unclosed",
  )
  .unwrap();
  std::fs::create_dir_all(dir.join(uuid::Uuid::new_v4().to_string())).unwrap();

  let listed = list(&dir).await.unwrap();

  let mut saved = Vec::new();
  let mut broken = Vec::new();
  for entry in listed {
    match entry {
      Ok(workflow) => saved.push(workflow),
      Err(BrokenWorkflow { id, error }) => {
        assert!(matches!(error, WorkflowFilesError::Decode { .. }));
        broken.push(id);
      }
    }
  }
  assert_eq!(saved, [second, first]);
  assert_eq!(broken, [broken_id]);
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn list_of_a_missing_directory_is_empty() {
  let dir = temp_dir();

  assert!(list(&dir).await.unwrap().is_empty());
}

#[tokio::test]
async fn missing_workflows_are_reported_as_absent() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();

  assert_eq!(get(&dir, &id).await.unwrap(), None);
  assert!(
    !update(&dir, &workflow(&id, "triage", vec![]))
      .await
      .unwrap()
  );
  assert!(!delete(&dir, &id).await.unwrap());
}

#[tokio::test]
async fn delete_removes_the_workflow_folder() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  create(&dir, &typescript_workflow(&id, "triage"))
    .await
    .unwrap();

  assert!(delete(&dir, &id).await.unwrap());
  assert!(!dir.join(&id).exists());
  assert_eq!(get(&dir, &id).await.unwrap(), None);
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn creating_a_workflow_twice_fails() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  create(&dir, &workflow(&id, "triage", vec![]))
    .await
    .unwrap();

  assert!(matches!(
    create(&dir, &workflow(&id, "release", vec![])).await,
    Err(WorkflowFilesError::Exists(_))
  ));
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn invalid_ids_are_rejected() {
  let dir = temp_dir();

  for id in [
    "..",
    "../x",
    "a/b",
    "",
    "new",
    "-flow",
    "My-Flow",
    "flow_1",
    "flow.json",
    &"a".repeat(65),
  ] {
    assert!(
      matches!(get(&dir, id).await, Err(WorkflowFilesError::InvalidId(_))),
      "get accepted {id:?}"
    );
  }
}

#[test]
fn readable_ids_are_valid() {
  for id in ["skills", "my-flow", "a", "flow-2", &"a".repeat(64)] {
    assert!(is_valid_id(id), "rejected {id:?}");
  }
  assert!(is_valid_id(&uuid::Uuid::new_v4().to_string()));

  for id in ["new", "-x"] {
    assert!(!is_valid_id(id), "accepted {id:?}");
  }
}

#[test]
fn a_trigger_is_disabled_only_by_enabled_false() {
  for (fields, enabled) in [
    (serde_json::json!({}), true),
    (serde_json::json!({ "enabled": true }), true),
    (serde_json::json!({ "enabled": false }), false),
  ] {
    assert_eq!(
      node(1, TRIGGER_CRON, fields.clone()).is_enabled(),
      enabled,
      "{fields}"
    );
  }
}

#[tokio::test]
async fn a_workflow_can_be_saved_under_a_readable_id() {
  let dir = temp_dir();
  let saved = typescript_workflow("my-flow", "triage");
  create(&dir, &saved).await.unwrap();

  assert_eq!(get(&dir, "my-flow").await.unwrap().as_ref(), Some(&saved));
  let listed = list(&dir).await.unwrap();
  assert!(
    listed
      .iter()
      .any(|entry| matches!(entry, Ok(w) if *w == saved))
  );
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn get_reports_an_invalid_workflow_yaml() {
  let dir = temp_dir();
  std::fs::create_dir_all(dir.join("broken")).unwrap();
  std::fs::write(
    dir.join("broken").join("workflow.yaml"),
    "name: x\nnodes: 1\nlinks: []\n",
  )
  .unwrap();

  assert!(matches!(
    get(&dir, "broken").await,
    Err(WorkflowFilesError::Decode { .. })
  ));
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_workflow_without_a_meta_file_opens_with_nodes_at_the_origin() {
  let dir = temp_dir();
  std::fs::create_dir_all(dir.join("plain")).unwrap();
  std::fs::write(
    dir.join("plain").join("workflow.yaml"),
    "name: Plain\nnodes:\n- id: 1\n  type: trigger_webhook\n- id: 2\n  type: agent_harness\n  fields:\n    harness: claude\nlinks:\n- from_node: 1\n  from_output: on_event\n  to_node: 2\n  to_input: input\n",
  )
  .unwrap();

  let read = get(&dir, "plain").await.unwrap().unwrap();

  assert_eq!(
    read,
    Workflow {
      id: "plain".to_owned(),
      name: "Plain".to_owned(),
      nodes: vec![
        WorkflowNode {
          id: 1,
          kind: "trigger_webhook".to_owned(),
          name: None,
          position: [0.0, 0.0],
          size: None,
          color: None,
          bgcolor: None,
          collapsed: false,
          fields: serde_json::Map::new(),
        },
        WorkflowNode {
          id: 2,
          kind: "agent_harness".to_owned(),
          name: None,
          position: [0.0, 0.0],
          size: None,
          color: None,
          bgcolor: None,
          collapsed: false,
          fields: serde_json::from_value(serde_json::json!({ "harness": "claude" })).unwrap(),
        },
      ],
      links: vec![WorkflowLink {
        from_node: 1,
        from_output: "on_event".to_owned(),
        to_node: 2,
        to_input: "input".to_owned(),
      }],
    }
  );
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn an_invalid_meta_file_makes_the_workflow_broken() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  create(&dir, &typescript_workflow(&id, "triage"))
    .await
    .unwrap();
  std::fs::write(dir.join(&id).join("workflow.meta.yaml"), "nodes: [").unwrap();

  let listed = list(&dir).await.unwrap();

  assert_eq!(listed.len(), 1);
  let entry = listed.into_iter().next().unwrap();
  assert!(matches!(
    entry,
    Err(BrokenWorkflow {
      error: WorkflowFilesError::Decode { .. },
      ..
    })
  ));
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn multi_line_fields_sizes_colors_and_collapsed_round_trip() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  let mut harness = node(
    34,
    "agent_harness",
    serde_json::json!({ "prompt": "line one\nline two\n" }),
  );
  harness.size = Some([200.0, 60.0]);
  harness.color = Some("#232".to_owned());
  harness.bgcolor = Some("#353".to_owned());
  harness.collapsed = true;
  let saved = Workflow {
    id: id.clone(),
    name: "Triage".to_owned(),
    nodes: vec![node(1, "trigger_webhook", serde_json::json!({})), harness],
    links: vec![WorkflowLink {
      from_node: 1,
      from_output: "on_event".to_owned(),
      to_node: 34,
      to_input: "input".to_owned(),
    }],
  };
  create(&dir, &saved).await.unwrap();

  assert_eq!(get(&dir, &id).await.unwrap(), Some(saved));
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn node_names_round_trip_and_are_saved_in_workflow_yaml() {
  let dir = temp_dir();
  let id = uuid::Uuid::new_v4().to_string();
  let mut named = node(1, "trigger_webhook", serde_json::json!({}));
  named.name = Some("Summarise".to_owned());
  let saved = workflow(
    &id,
    "triage",
    vec![named, node(2, "trigger_webhook", serde_json::json!({}))],
  );

  create(&dir, &saved).await.unwrap();

  assert_eq!(get(&dir, &id).await.unwrap(), Some(saved));
  let json = read_yaml(&dir, &id, "workflow.yaml");
  let nodes = json.get("nodes").unwrap().as_array().unwrap();
  assert_eq!(
    nodes.first().unwrap().get("name"),
    Some(&serde_json::json!("Summarise"))
  );
  assert_eq!(nodes.get(1).unwrap().get("name"), None);
  std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn programmatic_triggers_are_found_by_their_unique_name() {
  let dir = temp_dir();
  let trigger = |id, name: &str| {
    node(
      id,
      TRIGGER_PROGRAMMATIC,
      serde_json::json!({ "name": name }),
    )
  };
  let first = workflow(
    "first",
    "first",
    vec![
      node(1, TRIGGER_CRON, serde_json::json!({ "name": "deploy" })),
      trigger(2, "deploy"),
      trigger(3, "shared"),
      trigger(4, "twice"),
      trigger(5, "twice"),
    ],
  );
  let second = workflow("second", "second", vec![trigger(1, "shared")]);
  create(&dir, &first).await.unwrap();
  create(&dir, &second).await.unwrap();
  std::fs::create_dir_all(dir.join("broken")).unwrap();
  std::fs::write(dir.join("broken/workflow.yaml"), "name: [unclosed").unwrap();

  assert_eq!(
    find_programmatic_trigger(&dir, "deploy").await.unwrap(),
    Some((first, 2))
  );
  assert_eq!(
    find_programmatic_trigger(&dir, "Deploy").await.unwrap(),
    None
  );
  for (name, other) in [("shared", "second"), ("twice", "first")] {
    assert!(matches!(
      find_programmatic_trigger(&dir, name).await,
      Err(WorkflowFilesError::DuplicateTrigger { first, second, .. })
        if first == "first" && second == other
    ));
  }
  std::fs::remove_dir_all(&dir).unwrap();
}
