use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::future::ready;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

use super::AgentHarness;
use super::Claim;
use super::ConcurrencyKeys;
use super::Host;
use super::LocalStorage;
use super::Log;
use super::ModelApiCall;
use super::PlanError;
use super::RunError;
use super::SessionStorage;
use super::plan;
use crate::platform::repository;
use crate::platform::repository::LogLevel;
use crate::platform::workflow_files::Workflow;

const HEAP_LIMIT: usize = 256 * 1024 * 1024;

fn workflow(
  nodes: serde_json::Value,
  links: serde_json::Value,
) -> Workflow {
  Workflow {
    id: "id".to_owned(),
    name: "name".to_owned(),
    nodes: serde_json::from_value(nodes).unwrap(),
    links: serde_json::from_value(links).unwrap(),
  }
}

fn node(
  id: u64,
  kind: &str,
) -> serde_json::Value {
  let fields = if kind == "agent_harness" {
    serde_json::json!({ "harness": format!("harness-{id}") })
  } else {
    serde_json::json!({})
  };
  serde_json::json!({ "id": id, "type": kind, "position": [0.0, 0.0], "fields": fields })
}

fn merge(id: u64) -> serde_json::Value {
  serde_json::json!({ "id": id, "type": "merge", "position": [0.0, 0.0], "fields": {} })
}

fn loop_node(
  id: u64,
  iterations: &serde_json::Value,
) -> serde_json::Value {
  serde_json::json!({ "id": id, "type": "loop", "position": [0.0, 0.0], "fields": { "iterations": iterations } })
}

fn link(
  from_node: u64,
  to_node: u64,
) -> serde_json::Value {
  let from_output = if from_node == 1 {
    "on_event"
  } else {
    "response"
  };
  serde_json::json!({
    "from_node": from_node,
    "from_output": from_output,
    "to_node": to_node,
    "to_input": "prompt",
  })
}

fn event() -> serde_json::Value {
  serde_json::json!({ "method": "POST", "body": "Hello World" })
}

/// A host that records what a run logs and prompts, without harnesses or a database log.
#[derive(Clone, Default)]
struct FakeHost {
  logs: Arc<Mutex<Vec<Log>>>,
  /// Each prompt run: the node, its fields and its text.
  prompts: Arc<Mutex<Vec<(u64, AgentHarness, String)>>>,
  /// Each model API call: the node, its fields and its text.
  model_api_calls: Arc<Mutex<Vec<(u64, ModelApiCall, String)>>>,
  /// The trigger name and body of each workflow started.
  workflow_starts: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
  /// Nodes whose prompt, model API call or workflow start fails.
  fail: BTreeSet<u64>,
  /// Agent Harness nodes whose prompt never finishes.
  hang: BTreeSet<u64>,
  /// Each node as it started.
  started: Arc<Mutex<Vec<u64>>>,
  /// The workflow's folder and the root imports may not leave.
  import_root: Option<(PathBuf, PathBuf)>,
}

impl Host for FakeHost {
  fn import_root(&self) -> Option<crate::platform::quickjs::ImportRoot<'_>> {
    self
      .import_root
      .as_ref()
      .map(|(dir, root)| crate::platform::quickjs::ImportRoot { dir, root })
  }

  fn workflow_run_id(&self) -> &'static str {
    "run-1"
  }

  fn workflow_id(&self) -> &'static str {
    "workflow-1"
  }

  fn public_url(&self) -> Option<&str> {
    None
  }

  fn cancel_workflow_run(
    &self,
    _id: &str,
  ) -> impl Future<Output = bool> + Send {
    std::future::ready(false)
  }

  fn claim_concurrency_key(
    &self,
    _key: &str,
  ) -> impl Future<Output = ()> + Send {
    std::future::ready(())
  }

  async fn run_prompt(
    &self,
    node: u64,
    prompt: AgentHarness,
    text: String,
  ) -> Result<String, String> {
    self.prompts.lock().push((node, prompt, text));
    if self.hang.contains(&node) {
      std::future::pending::<()>().await;
    }
    if self.fail.contains(&node) {
      return Err("prompt failed".to_owned());
    }
    Ok(format!("response-{node}"))
  }

  fn call_model_api(
    &self,
    node: u64,
    call: ModelApiCall,
    text: String,
  ) -> impl Future<Output = Result<String, String>> + Send {
    self.model_api_calls.lock().push((node, call, text));
    let result = if self.fail.contains(&node) {
      Err("model API call failed".to_owned())
    } else {
      Ok(format!("model-response-{node}"))
    };
    ready(result)
  }

  fn start_workflow(
    &self,
    node: u64,
    name: &str,
    body: serde_json::Value,
  ) -> impl Future<Output = Result<(), String>> + Send {
    self.workflow_starts.lock().push((name.to_owned(), body));
    ready(if self.fail.contains(&node) {
      Err("start failed".to_owned())
    } else {
      Ok(())
    })
  }

  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.env_clear();
    command
  }

  async fn log(
    &self,
    line: Log,
  ) {
    self.logs.lock().push(line);
  }

  async fn node_started(
    &self,
    node: u64,
  ) {
    self.started.lock().push(node);
  }
}

/// Runs `workflow` for [`event`] with `host`, in a temporary database.
async fn run<H: Host>(
  workflow: &Workflow,
  host: H,
) -> Result<(), RunError> {
  let db = TempDb::open().await;
  let result = plan(workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::default(),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host,
      CancellationToken::new(),
    )
    .await;
  db.remove().await;
  result
}

/// The prompts `host` got, by node.
fn prompts(host: &FakeHost) -> BTreeMap<u64, (AgentHarness, String)> {
  host
    .prompts
    .lock()
    .iter()
    .map(|(node, prompt, text)| (*node, (prompt.clone(), text.clone())))
    .collect()
}

/// The logs `host` got, by node.
fn logs(host: &FakeHost) -> Vec<Log> {
  let mut logs = host.logs.lock().clone();
  logs.sort_by_key(|log| log.node);
  logs
}

/// The values `host` logged for `node`, sorted so tests do not depend on parallel branch order.
fn logged(
  host: &FakeHost,
  node: u64,
) -> Vec<serde_json::Value> {
  let mut values: Vec<serde_json::Value> = host
    .logs
    .lock()
    .iter()
    .filter(|log| log.node == node)
    .map(|log| log.value.clone())
    .collect();
  values.sort_by_key(serde_json::Value::to_string);
  values
}

/// A migrated database that only one test uses.
struct TempDb {
  pool: sqlx::AnyPool,
  location: Location,
}

/// Where a [`TempDb`] keeps its data.
enum Location {
  Sqlite(PathBuf),
  Postgres { url: String, schema: String },
}

impl Location {
  /// Opens a new SQLite file, or a new schema in the database at `SPARK_TEST_DATABASE_URL`.
  async fn open() -> (sqlx::AnyPool, Self) {
    let id = uuid::Uuid::new_v4().simple();
    let Ok(url) = std::env::var("SPARK_TEST_DATABASE_URL") else {
      let path = std::env::temp_dir().join(format!("spark-test-{id}.db"));
      return (repository::open(&path).await.unwrap(), Self::Sqlite(path));
    };
    let schema = format!("spark_test_{id}");
    execute(&url, format!("CREATE SCHEMA {schema}")).await;
    let separator = if url.contains('?') { '&' } else { '?' };
    let pool = repository::open_url(&format!("{url}{separator}options[search_path]={schema}"))
      .await
      .unwrap();
    (pool, Self::Postgres { url, schema })
  }

  async fn remove(self) {
    match self {
      Self::Sqlite(path) => std::fs::remove_file(path).unwrap(),
      Self::Postgres { url, schema } => {
        execute(&url, format!("DROP SCHEMA {schema} CASCADE")).await;
      }
    }
  }
}

async fn execute(
  url: &str,
  sql: String,
) {
  let pool = repository::open_url(url).await.unwrap();
  sqlx::query(sqlx::AssertSqlSafe(sql))
    .execute(&pool)
    .await
    .unwrap();
  pool.close().await;
}

impl TempDb {
  async fn open() -> Self {
    let (pool, location) = Location::open().await;
    repository::migrate_all(&pool).await.unwrap();
    Self { pool, location }
  }

  fn local(&self) -> LocalStorage {
    LocalStorage::new(self.pool.clone(), "workflow".to_owned())
  }

  async fn item(
    &self,
    key: &str,
  ) -> Option<String> {
    repository::get_workflow_storage_item(&self.pool, "workflow", key)
      .await
      .unwrap()
  }

  async fn remove(self) {
    self.pool.close().await;
    self.location.remove().await;
  }
}

fn info(
  node: u64,
  value: serde_json::Value,
) -> Log {
  Log {
    node,
    level: LogLevel::Info,
    value,
  }
}

#[tokio::test]
async fn plans_a_prompt_with_its_fields() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "agent_harness",
        "position": [0.0, 0.0],
        "fields": {
          "harness": "pi",
          "model": null,
          "thinking_level": "high",
          "system_prompt": "Be brief",
          "replace_system_prompt": true,
          "prompt": "Summarise",
          "skills": ["a", "b"],
        },
      },
    ]),
    serde_json::json!([value_link(1, 2, "title")]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host),
    BTreeMap::from([(
      2,
      (
        AgentHarness {
          title: Some(event().to_string()),
          harness: "pi".to_owned(),
          model: None,
          thinking_level: Some("high".to_owned()),
          system_prompt: Some("Be brief".to_owned()),
          replace_system_prompt: true,
          skills: vec!["a".to_owned(), "b".to_owned()],
          env: BTreeMap::new(),
        },
        "Summarise".to_owned(),
      )
    )])
  );
}

#[tokio::test]
async fn chains_prompts_through_their_responses() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([link(1, 2), link(2, 3)]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([(2, event().to_string()), (3, "response-2".to_owned()),])
  );
}

#[tokio::test]
async fn runs_a_model_api_node_and_logs_its_response() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "model_api",
        "position": [0.0, 0.0],
        "fields": {
          "prompt": null,
          "api": "deepseek",
          "model": "deepseek-v4.1-flash",
          "thinking_level": "medium",
          "max_output_tokens": 2048,
          "temperature": 0.2,
          "system_prompt": "Be brief",
        },
      },
      node(3, "debug_log"),
    ]),
    serde_json::json!([link(1, 2), branch_link(2, "response", 3, "input"),]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    *host.model_api_calls.lock(),
    vec![(
      2,
      ModelApiCall {
        api: "deepseek".to_owned(),
        model: Some("deepseek-v4.1-flash".to_owned()),
        thinking_level: Some("medium".to_owned()),
        max_output_tokens: Some(2048),
        temperature: Some(0.2),
        system_prompt: Some("Be brief".to_owned()),
      },
      event().to_string(),
    )]
  );
  assert_eq!(
    logged(&host, 3),
    vec![serde_json::json!("model-response-2")]
  );
}

#[test]
fn rejects_a_model_api_node_without_an_api() {
  let cases = [
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        {
          "id": 2,
          "type": "model_api",
          "position": [0.0, 0.0],
          "fields": { "model": "m" },
        },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::MissingModelApi(2),
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        {
          "id": 2,
          "type": "model_api",
          "position": [0.0, 0.0],
          "fields": { "api": "deepseek", "temperature": "hot" },
        },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::InvalidField {
        node: 2,
        field: "temperature",
      },
    ),
  ];

  assert_rejects(cases);
}

#[test]
fn runs_only_the_nodes_the_given_trigger_leads_to() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "trigger_webhook"),
      node(4, "agent_harness"),
    ]),
    serde_json::json!([link(1, 2), link(3, 4)]),
  );

  for (trigger, prompt) in [(1, 2), (3, 4)] {
    assert_eq!(
      plan(&workflow, trigger)
        .unwrap()
        .prompts()
        .map(|(id, _)| id)
        .collect::<Vec<_>>(),
      vec![prompt]
    );
  }
}

#[test]
fn ignores_nodes_the_trigger_does_not_lead_to() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "trigger_cron"),
      node(4, "agent_harness"),
      node(5, "text"),
    ]),
    serde_json::json!([link(1, 2), link(3, 4)]),
  );

  assert_eq!(
    plan(&workflow, 1)
      .unwrap()
      .prompts()
      .map(|(id, _)| id)
      .collect::<Vec<_>>(),
    vec![2]
  );
}

fn template(
  id: u64,
  text: &str,
) -> serde_json::Value {
  serde_json::json!({
    "id": id,
    "type": "text_handlebars",
    "position": [0.0, 0.0],
    "fields": { "text": text },
  })
}

#[tokio::test]
async fn templates_name_text_input_as_input() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      text_node(2, "World"),
      template(3, "Hello {{input}}"),
      node(4, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(2, 3, "input"),
      value_link(3, 4, "prompt"),
      value_link(1, 4, "title"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<Vec<_>>(),
    vec![(4, "Hello World".to_owned())]
  );
}

fn template_link(
  from_node: u64,
  to_node: u64,
) -> serde_json::Value {
  let (from_output, to_input) = if from_node == 1 {
    ("on_event", "input")
  } else {
    ("output", "prompt")
  };
  serde_json::json!({
    "from_node": from_node,
    "from_output": from_output,
    "to_node": to_node,
    "to_input": to_input,
  })
}

#[tokio::test]
async fn prompts_with_the_text_of_templates_feeding_them() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      template(2, "{{body}} & {{method}}"),
      node(3, "agent_harness"),
      template(4, "fixed {{body}}"),
      node(5, "agent_harness"),
    ]),
    serde_json::json!([
      template_link(1, 2),
      template_link(2, 3),
      template_link(4, 5),
      value_link(1, 5, "title"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([
      (3, "Hello World & POST".to_owned()),
      (5, "fixed ".to_owned()),
    ])
  );
}

#[tokio::test]
async fn fails_templates_that_do_not_render() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      template(2, "{{#if body}}"),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([template_link(1, 2), template_link(2, 3)]),
  );

  assert!(matches!(
    run(&workflow, FakeHost::default()).await,
    Err(RunError::Template { node: 2, .. })
  ));
}

#[test]
fn rejects_workflows_that_cannot_run() {
  let cases = [
    (
      serde_json::json!([node(2, "agent_harness")]),
      serde_json::json!([]),
      PlanError::NotATrigger(1),
    ),
    (
      serde_json::json!([node(1, "agent_harness")]),
      serde_json::json!([]),
      PlanError::NotATrigger(1),
    ),
    (
      serde_json::json!([node(1, "trigger_webhook"), node(1, "agent_harness")]),
      serde_json::json!([]),
      PlanError::DuplicateNode(1),
    ),
    (
      serde_json::json!([node(1, "trigger_webhook")]),
      serde_json::json!([link(1, 2)]),
      PlanError::UnknownNode(2),
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        node(2, "agent_harness"),
        node(3, "system_prompt_loader"),
      ]),
      serde_json::json!([
        link(1, 2),
        {
          "from_node": 3,
          "from_output": "system prompt",
          "to_node": 2,
          "to_input": "system prompt",
        },
      ]),
      PlanError::UnsupportedNode {
        id: 3,
        kind: "system_prompt_loader".to_owned(),
      },
    ),
    (
      serde_json::json!([node(1, "trigger_webhook"), node(2, "agent_harness")]),
      serde_json::json!([{
        "from_node": 1,
        "from_output": "on_event",
        "to_node": 2,
        "to_input": "skills",
      }]),
      PlanError::UnsupportedInput {
        node: 2,
        input: "skills".to_owned(),
      },
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        { "id": 2, "type": "agent_harness", "position": [0.0, 0.0], "fields": { "model": "m" } },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::MissingHarness(2),
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        { "id": 2, "type": "agent_harness", "position": [0.0, 0.0], "fields": { "harness": 1 } },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::InvalidField {
        node: 2,
        field: "harness",
      },
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        {
          "id": 2,
          "type": "agent_harness",
          "position": [0.0, 0.0],
          "fields": { "harness": "pi", "replace_system_prompt": "yes" },
        },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::InvalidField {
        node: 2,
        field: "replace_system_prompt",
      },
    ),
  ];

  assert_rejects(cases);
}

#[test]
fn rejects_skills_that_are_not_a_list_of_ids() {
  let cases = [
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        {
          "id": 2,
          "type": "agent_harness",
          "position": [0.0, 0.0],
          "fields": { "harness": "pi", "skills": "a" },
        },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::InvalidField {
        node: 2,
        field: "skills",
      },
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        {
          "id": 2,
          "type": "agent_harness",
          "position": [0.0, 0.0],
          "fields": { "harness": "pi", "skills": ["a", 1] },
        },
      ]),
      serde_json::json!([link(1, 2)]),
      PlanError::InvalidField {
        node: 2,
        field: "skills",
      },
    ),
  ];

  assert_rejects(cases);
}

#[test]
fn rejects_inputs_with_more_than_one_link() {
  let cases = [
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        node(2, "agent_harness"),
        node(3, "agent_harness"),
        node(4, "agent_harness"),
      ]),
      serde_json::json!([link(1, 2), link(1, 3), link(2, 4), link(3, 4)]),
      PlanError::MultipleValues {
        node: 4,
        input: "prompt".to_owned(),
      },
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        node(2, "debug_log"),
        node(3, "debug_log"),
        node(4, "debug_log"),
      ]),
      serde_json::json!([
        value_link(1, 2, "input"),
        value_link(1, 4, "input"),
        value_link(2, 4, "input"),
      ]),
      PlanError::MultipleValues {
        node: 4,
        input: "input".to_owned(),
      },
    ),
  ];

  assert_rejects(cases);
}

#[test]
fn rejects_template_workflows_that_cannot_run() {
  let cases = [(
    serde_json::json!([
      node(1, "trigger_webhook"),
      template(2, ""),
      template(3, ""),
      node(4, "agent_harness"),
    ]),
    serde_json::json!([
      template_link(1, 2),
      template_link(2, 4),
      template_link(3, 4),
    ]),
    PlanError::MultipleValues {
      node: 4,
      input: "prompt".to_owned(),
    },
  )];

  assert_rejects(cases);
}

fn value_link(
  from_node: u64,
  to_node: u64,
  to_input: &str,
) -> serde_json::Value {
  let from_output = if from_node == 1 { "on_event" } else { "output" };
  serde_json::json!({
    "from_node": from_node,
    "from_output": from_output,
    "to_node": to_node,
    "to_input": to_input,
  })
}

#[tokio::test]
async fn logs_the_event_and_passes_it_through() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "debug_log"),
      node(3, "agent_harness"),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      value_link(2, 3, "prompt"),
      value_link(1, 4, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([(3, event().to_string())])
  );
  assert_eq!(logs(&host), vec![info(2, event()), info(4, event())]);
}

#[tokio::test]
async fn reports_each_node_as_it_starts_in_order() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "debug_log"),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "prompt")]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(*host.started.lock(), [1, 2, 3]);
}

#[tokio::test]
async fn logs_values_on_their_way_through_templates() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "debug_log"),
      template(3, "{{body}}"),
      node(4, "debug_log"),
      node(5, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      value_link(2, 3, "input"),
      value_link(3, 4, "input"),
      value_link(4, 5, "prompt"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([(5, "Hello World".to_owned())])
  );
  assert_eq!(
    logs(&host),
    vec![info(2, event()), info(4, "Hello World".into())]
  );
}

fn typescript(
  id: u64,
  code: &str,
) -> serde_json::Value {
  serde_json::json!({
    "id": id,
    "type": "typescript_simple",
    "position": [0.0, 0.0],
    "fields": { "text": code },
  })
}

#[tokio::test]
async fn typescript_imports_resolve_from_the_node_files_folder() {
  let root = std::env::temp_dir().join(format!("spark-test-{}", uuid::Uuid::new_v4()));
  let workflow_dir = root.join("workflows/id");
  std::fs::create_dir_all(workflow_dir.join("typescript_simple")).unwrap();
  std::fs::write(root.join("lib.ts"), "export const greeting = 'hi'").unwrap();
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "import { greeting } from '../../../lib.ts'
        export default () => greeting",
      ),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "prompt")]),
  );
  let host = FakeHost {
    import_root: Some((workflow_dir, root.clone())),
    ..FakeHost::default()
  };

  let result = run(&workflow, host.clone()).await;
  std::fs::remove_dir_all(&root).unwrap();

  assert!(result.is_ok(), "{result:?}");
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<Vec<_>>(),
    vec![(3, "hi".to_owned())]
  );
}

#[tokio::test]
async fn prompts_with_what_typescript_returns_and_logs_its_console() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default function(event) {
          console.log(event.body)
          console.error('careful')
          return { greeting: event.body }
        }",
      ),
      typescript(3, "export default async (value) => value.greeting + '!'"),
      node(4, "agent_harness"),
      node(5, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      value_link(2, 3, "input"),
      value_link(3, 4, "prompt"),
      value_link(2, 5, "prompt"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([
      (4, "Hello World!".to_owned()),
      (5, r#"{"greeting":"Hello World"}"#.to_owned()),
    ])
  );
  assert_eq!(
    logs(&host),
    vec![
      info(2, "Hello World".into()),
      Log {
        node: 2,
        level: LogLevel::Error,
        value: "careful".into(),
      },
    ]
  );
}

#[tokio::test]
async fn fails_typescript_that_throws_and_keeps_its_console() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default function() { console.log('before'); throw new Error('boom') }",
      ),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "prompt")]),
  );
  let host = FakeHost::default();

  assert!(matches!(
    run(&workflow, host.clone()).await,
    Err(RunError::TypeScript { node: 2, .. })
  ));
  assert_eq!(logs(&host), vec![info(2, "before".into())]);
}

#[tokio::test]
async fn titles_prompts_with_the_value_linked_into_their_title() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      template(2, "Triage {{body}}"),
      {
        "id": 3,
        "type": "agent_harness",
        "position": [0.0, 0.0],
        "fields": { "title": "Fixed", "harness": "pi" },
      },
      template(4, "Prompt"),
    ]),
    serde_json::json!([
      template_link(1, 2),
      value_link(2, 3, "title"),
      value_link(4, 3, "prompt"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .get(&3)
      .map(|(prompt, text)| (prompt.title.clone(), text.clone())),
    Some((Some("Triage Hello World".to_owned()), "Prompt".to_owned()))
  );
}

fn assert_rejects(
  cases: impl IntoIterator<Item = (serde_json::Value, serde_json::Value, PlanError)>
) {
  for (nodes, links, error) in cases {
    assert_eq!(
      plan(&workflow(nodes, links), 1).unwrap_err().to_string(),
      error.to_string()
    );
  }
}

#[test]
fn session_storage_reads_what_was_written() {
  let storage = SessionStorage::default();
  storage.set_item("a".to_owned(), "1".to_owned());
  storage.clone().set_item("b".to_owned(), "2".to_owned());
  assert_eq!(storage.get_item("a").as_deref(), Some("1"));
  assert_eq!(storage.get_item("c"), None);

  storage.set_item("a".to_owned(), "3".to_owned());
  storage.remove_item("b");
  assert_eq!(storage.get_item("a").as_deref(), Some("3"));
  assert_eq!(storage.get_item("b"), None);

  storage.clear();
  assert_eq!(storage.get_item("a"), None);
}

#[tokio::test]
async fn typescript_shares_the_workflow_and_session_storage() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default async function() {
          const count = await workflow.storage.getInt('count')
          await workflow.storage.setInt('count', count + 1)
          await workflow.storage.removeItem('old')
          await session.storage.setString('seen', 'yes')
        }",
      ),
      typescript(
        3,
        "export default async function() {
          return [
            await workflow.storage.getString('count'),
            await workflow.storage.getString('old'),
            await session.storage.getString('seen'),
          ].join(',')
        }",
      ),
      node(4, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      value_link(2, 3, "input"),
      value_link(3, 4, "prompt"),
    ]),
  );
  let db = TempDb::open().await;
  for (key, value) in [("count", "1"), ("old", "x")] {
    repository::set_workflow_storage_item(&db.pool, "workflow", key, value)
      .await
      .unwrap();
  }
  let host = FakeHost::default();
  for _ in 0..2 {
    assert!(
      plan(&workflow, 1)
        .unwrap()
        .run(
          event(),
          Arc::default(),
          HEAP_LIMIT,
          db.local(),
          SessionStorage::default(),
          host.clone(),
          CancellationToken::new()
        )
        .await
        .is_ok()
    );
  }
  let texts: Vec<String> = host
    .prompts
    .lock()
    .iter()
    .filter(|(node, _, _)| *node == 4)
    .map(|(_, _, text)| text.clone())
    .collect();
  assert_eq!(texts, vec!["2,,yes", "3,,yes"]);
  assert_eq!(db.item("count").await.as_deref(), Some("3"));
  assert_eq!(db.item("old").await, None);
  db.remove().await;
}

#[tokio::test]
async fn typescript_sets_the_title_of_its_run() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default async function() { await session.setTitle('Issue #42') }",
      ),
    ]),
    serde_json::json!([value_link(1, 2, "input")]),
  );
  let db = TempDb::open().await;
  repository::insert_workflow_run(&db.pool, "run-1", &workflow)
    .await
    .unwrap();
  assert!(
    plan(&workflow, 1)
      .unwrap()
      .run(
        event(),
        Arc::default(),
        HEAP_LIMIT,
        db.local(),
        SessionStorage::default(),
        FakeHost::default(),
        CancellationToken::new()
      )
      .await
      .is_ok()
  );
  let (run, _, _) = repository::get_workflow_run(&db.pool, "run-1", 0)
    .await
    .unwrap()
    .unwrap();
  assert_eq!(run.title.as_deref(), Some("Issue #42"));
  db.remove().await;
}

#[tokio::test]
async fn typescript_reads_the_env() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default async function() {
          return [
            await workflow.env.getString('token'),
            await workflow.env.getInt('id'),
            (await workflow.env.getJSON('ids'))[0],
            await workflow.env.getString('missing'),
          ].join(',')
        }",
      ),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "prompt")]),
  );
  let serde_json::Value::Object(env) =
    serde_json::json!({ "token": "secret", "id": 7, "ids": [12, 34] })
  else {
    unreachable!()
  };
  let db = TempDb::open().await;
  let host = FakeHost::default();
  let result = plan(&workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::new(env),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host.clone(),
      CancellationToken::new(),
    )
    .await;
  db.remove().await;
  assert!(result.is_ok());
  assert_eq!(prompts(&host)[&3].1, "secret,7,12,");
}

#[tokio::test]
async fn interpolates_the_env_into_a_prompt_env() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "agent_harness",
        "position": [0.0, 0.0],
        "fields": {
          "harness": "pi",
          "env": {
            "TOKEN": "${token}",
            "IDS": "${ids}",
            "URL": "https://${host}:${port}/api",
            "PLAIN": "plain",
            "OPEN": "a ${b",
          },
        },
      },
    ]),
    serde_json::json!([link(1, 2)]),
  );
  let serde_json::Value::Object(env) = serde_json::json!({
    "token": "secret",
    "ids": [12, 34],
    "host": "example.com",
    "port": 8080,
  }) else {
    unreachable!()
  };
  let db = TempDb::open().await;
  let host = FakeHost::default();
  let result = plan(&workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::new(env),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host.clone(),
      CancellationToken::new(),
    )
    .await;
  db.remove().await;
  assert!(result.is_ok());
  assert_eq!(
    prompts(&host)[&2].0.env,
    BTreeMap::from([
      ("TOKEN".to_owned(), "secret".to_owned()),
      ("IDS".to_owned(), "[12,34]".to_owned()),
      ("URL".to_owned(), "https://example.com:8080/api".to_owned()),
      ("PLAIN".to_owned(), "plain".to_owned()),
      ("OPEN".to_owned(), "a ${b".to_owned()),
    ])
  );
}

#[tokio::test]
async fn fails_a_prompt_whose_env_refers_to_a_missing_value() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "agent_harness",
        "position": [0.0, 0.0],
        "fields": { "harness": "pi", "env": { "TOKEN": "${missing}" } },
      },
    ]),
    serde_json::json!([link(1, 2)]),
  );
  let host = FakeHost::default();

  let result = run(&workflow, host.clone()).await;

  assert!(
    matches!(result, Err(RunError::MissingEnv { node: 2, ref name }) if name == "missing"),
    "{result:?}"
  );
  assert!(prompts(&host).is_empty());
}

#[test]
fn rejects_an_env_name_a_process_cannot_hold() {
  for env in [
    serde_json::json!({ "A=B": "x" }),
    serde_json::json!({ "": "x" }),
    serde_json::json!({ "A": 1 }),
    serde_json::json!(["A"]),
  ] {
    let workflow = workflow(
      serde_json::json!([
        node(1, "trigger_webhook"),
        {
          "id": 2,
          "type": "agent_harness",
          "position": [0.0, 0.0],
          "fields": { "harness": "pi", "env": env },
        },
      ]),
      serde_json::json!([link(1, 2)]),
    );

    assert!(
      matches!(
        plan(&workflow, 1),
        Err(PlanError::InvalidField {
          node: 2,
          field: "env"
        })
      ),
      "{env}"
    );
  }
}

#[tokio::test]
async fn typescript_shell_commands_get_the_env() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default async function() {
          return (await $`printenv token id`).stdout
        }",
      ),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "prompt")]),
  );
  let serde_json::Value::Object(env) = serde_json::json!({ "token": "secret", "id": 7 }) else {
    unreachable!()
  };
  let db = TempDb::open().await;
  let host = FakeHost::default();
  let result = plan(&workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::new(env),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host.clone(),
      CancellationToken::new(),
    )
    .await;
  db.remove().await;
  assert!(result.is_ok());
  assert_eq!(prompts(&host)[&3].1, "secret\n7\n");
}

#[tokio::test]
async fn keeps_storage_written_before_typescript_throws() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default async function() {
          await workflow.storage.clear()
          await workflow.storage.setString('k', 'v')
          await session.storage.setString('k', 'v')
          throw new Error('boom')
        }",
      ),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "prompt")]),
  );
  let db = TempDb::open().await;
  repository::set_workflow_storage_item(&db.pool, "workflow", "old", "x")
    .await
    .unwrap();

  assert!(matches!(
    plan(&workflow, 1)
      .unwrap()
      .run(
        event(),
        Arc::default(),
        HEAP_LIMIT,
        db.local(),
        SessionStorage::default(),
        FakeHost::default(),
        CancellationToken::new()
      )
      .await,
    Err(RunError::TypeScript { node: 2, .. })
  ));
  assert_eq!(db.item("old").await, None);
  assert_eq!(db.item("k").await.as_deref(), Some("v"));
  db.remove().await;
}

fn branching(
  id: u64,
  outputs: &[&str],
  code: &str,
) -> serde_json::Value {
  serde_json::json!({
    "id": id,
    "type": "typescript",
    "position": [0.0, 0.0],
    "fields": { "text": code, "outputs": outputs },
  })
}

fn branch_link(
  from_node: u64,
  from_output: &str,
  to_node: u64,
  to_input: &str,
) -> serde_json::Value {
  serde_json::json!({
    "from_node": from_node,
    "from_output": from_output,
    "to_node": to_node,
    "to_input": to_input,
  })
}

#[tokio::test]
async fn branches_emit_on_every_output_their_script_returns() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      branching(
        2,
        &["a", "b", "c"],
        "export default (event) => ({ a: event.body, b: event.method })",
      ),
      node(3, "agent_harness"),
      node(4, "debug_log"),
      node(5, "agent_harness"),
      node(6, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      branch_link(2, "a", 3, "prompt"),
      branch_link(2, "b", 4, "input"),
      value_link(4, 5, "prompt"),
      branch_link(2, "c", 6, "prompt"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([(3, "Hello World".to_owned()), (5, "POST".to_owned())])
  );
  assert_eq!(logs(&host), vec![info(4, "POST".into())]);
}

#[tokio::test]
async fn branches_that_return_null_end_their_circuit() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      branching(2, &["a"], "export default () => null"),
      node(3, "debug_log"),
      node(4, "agent_harness"),
      node(5, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      branch_link(2, "a", 3, "input"),
      value_link(3, 4, "prompt"),
      link(1, 5),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .into_iter()
      .map(|(node, (_, text))| (node, text))
      .collect::<BTreeMap<_, _>>(),
    BTreeMap::from([(5, event().to_string())])
  );
  assert_eq!(logs(&host), Vec::new());
}

#[tokio::test]
async fn skipped_nodes_end_their_circuit() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(2, "export default () => node.skip()"),
      branching(3, &["a"], "export default () => node.skip()"),
      node(4, "debug_log"),
      node(5, "debug_log"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      value_link(1, 3, "input"),
      value_link(2, 4, "input"),
      branch_link(3, "a", 5, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logs(&host), Vec::new());
}

#[tokio::test]
async fn a_node_cancelling_the_session_fires_cancel_and_ends_the_run() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(2, "export default () => session.cancel()"),
      node(3, "debug_log"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "input")]),
  );
  let host = FakeHost::default();
  let cancel = CancellationToken::new();
  let db = TempDb::open().await;

  let result = plan(&workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::default(),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host.clone(),
      cancel.clone(),
    )
    .await;
  db.remove().await;

  assert!(matches!(
    result,
    Err(RunError::CancelledByNode {
      node: 2,
      silent: false
    })
  ));
  assert!(cancel.is_cancelled());
  assert_eq!(logs(&host), Vec::new());
}

#[tokio::test]
async fn a_silent_cancel_is_reported_as_silent() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(2, "export default () => session.cancel({ silent: true })"),
      node(3, "debug_log"),
    ]),
    serde_json::json!([value_link(1, 2, "input"), value_link(2, 3, "input")]),
  );
  let host = FakeHost::default();
  let cancel = CancellationToken::new();
  let db = TempDb::open().await;

  let result = plan(&workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::default(),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host.clone(),
      cancel.clone(),
    )
    .await;
  db.remove().await;

  assert!(matches!(
    result,
    Err(RunError::CancelledByNode {
      node: 2,
      silent: true
    })
  ));
  assert!(cancel.is_cancelled());
  assert_eq!(logs(&host), Vec::new());
}

#[tokio::test]
async fn titles_from_a_branch_not_taken_leave_the_prompt_unrun() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      branching(2, &["a", "b"], "export default () => ({ a: 'Taken' })"),
      node(3, "agent_harness"),
      node(4, "agent_harness"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      link(1, 3),
      branch_link(2, "b", 3, "title"),
      link(1, 4),
      branch_link(2, "a", 4, "title"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .get(&4)
      .map(|(prompt, text)| (prompt.title.clone(), text.clone())),
    Some((Some("Taken".to_owned()), event().to_string()))
  );
  assert!(!prompts(&host).contains_key(&3));
}

#[tokio::test]
async fn fails_branches_that_return_unknown_outputs_or_non_objects() {
  let branch = |code: &str| {
    workflow(
      serde_json::json!([node(1, "trigger_webhook"), branching(2, &["a"], code)]),
      serde_json::json!([value_link(1, 2, "input")]),
    )
  };

  let host = FakeHost::default();
  assert!(matches!(
    run(
      &branch("export default () => { console.log('before'); return { a: 1, z: 2 } }"),
      host.clone()
    )
    .await,
    Err(RunError::UnknownBranch { node: 2, output }) if output == "z"
  ));
  assert_eq!(logs(&host), vec![info(2, "before".into())]);

  assert!(matches!(
    run(&branch("export default () => 'a'"), FakeHost::default()).await,
    Err(RunError::BranchNotObject { node: 2 })
  ));
}

#[test]
fn rejects_branching_workflows_that_cannot_run() {
  let with_outputs = |outputs: serde_json::Value| {
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "typescript",
        "position": [0.0, 0.0],
        "fields": { "text": "", "outputs": outputs },
      },
    ])
  };
  let cases = [
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        branching(2, &["a"], ""),
        node(3, "agent_harness"),
      ]),
      serde_json::json!([value_link(1, 2, "input"), branch_link(2, "z", 3, "prompt")]),
      PlanError::UnknownOutput {
        node: 2,
        output: "z".to_owned(),
      },
    ),
    (
      with_outputs(serde_json::json!("a")),
      serde_json::json!([value_link(1, 2, "input")]),
      PlanError::InvalidOutputs(2),
    ),
    (
      with_outputs(serde_json::json!(["a", 1])),
      serde_json::json!([value_link(1, 2, "input")]),
      PlanError::InvalidOutputs(2),
    ),
    (
      serde_json::json!([node(1, "trigger_webhook"), branching(2, &["a"], "")]),
      serde_json::json!([value_link(1, 2, "title")]),
      PlanError::UnsupportedInput {
        node: 2,
        input: "title".to_owned(),
      },
    ),
  ];

  assert_rejects(cases);
}

#[tokio::test]
async fn other_webhook_triggers_into_a_merge_do_not_fire() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "trigger_webhook"),
      merge(3),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 3, "a"),
      branch_link(2, "on_event", 3, "b"),
      branch_link(3, "output", 4, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logged(&host, 4), vec![event()]);
}

#[tokio::test]
async fn nodes_another_trigger_leads_into_a_merge_do_not_fire() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "trigger_webhook"),
      node(3, "debug_log"),
      merge(4),
      node(5, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(2, "on_event", 3, "input"),
      branch_link(3, "output", 4, "a"),
      branch_link(1, "on_event", 4, "b"),
      branch_link(4, "output", 5, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logged(&host, 3), Vec::<serde_json::Value>::new());
  assert_eq!(logged(&host, 5), vec![event()]);
}

#[tokio::test]
async fn cron_triggers_start_runs() {
  let workflow = workflow(
    serde_json::json!([node(1, "trigger_cron"), node(2, "debug_log")]),
    serde_json::json!([branch_link(1, "on_event", 2, "input")]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logged(&host, 2), vec![event()]);
}

#[tokio::test]
async fn webhook_triggers_into_a_merge_do_not_fire_from_a_cron_trigger() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_cron"),
      node(2, "trigger_webhook"),
      merge(3),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 3, "a"),
      branch_link(2, "on_event", 3, "b"),
      branch_link(3, "output", 4, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logged(&host, 4), vec![event()]);
}

#[tokio::test]
async fn debug_and_programmatic_triggers_start_runs_but_do_not_fire_from_other_triggers() {
  let nodes = |first: &str, second: &str| {
    workflow(
      serde_json::json!([
        node(1, first),
        node(2, second),
        merge(3),
        node(4, "debug_log")
      ]),
      serde_json::json!([
        branch_link(1, "on_event", 3, "a"),
        branch_link(2, "on_event", 3, "b"),
        branch_link(3, "output", 4, "input"),
      ]),
    )
  };

  for workflow in [
    nodes("trigger_debug", "trigger_webhook"),
    nodes("trigger_webhook", "trigger_debug"),
    nodes("trigger_programmatic", "trigger_webhook"),
    nodes("trigger_webhook", "trigger_programmatic"),
  ] {
    let host = FakeHost::default();
    assert!(run(&workflow, host.clone()).await.is_ok());
    assert_eq!(logged(&host, 4), vec![event()]);
  }
}

#[tokio::test]
async fn merges_pass_on_every_value_they_get() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      branching(2, &["a", "b"], "export default () => ({ a: 1, b: 2 })"),
      merge(3),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      branch_link(2, "a", 3, "a"),
      branch_link(2, "b", 3, "b"),
      branch_link(3, "output", 4, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    logged(&host, 4),
    vec![serde_json::json!(1), serde_json::json!(2)]
  );
}

const LOOP_SCRIPT: &str = "export default function(input) {
  const n = input.n ?? 0
  if (n < 3) {
    return { again: { n: n + 1 } }
  }
  return { done: input }
}";

#[tokio::test]
async fn merges_pass_on_a_value_named_like_the_input_field() {
  let workflow = workflow(
    serde_json::json!([node(1, "trigger_webhook"), merge(2), node(3, "debug_log"),]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "input"),
      branch_link(2, "output", 3, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logs(&host), vec![info(3, event())]);
}

#[tokio::test]
async fn loops_run_until_a_branch_leaves_them() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      branching(2, &["again", "done"], LOOP_SCRIPT),
      merge(3),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 3, "a"),
      branch_link(3, "output", 2, "input"),
      branch_link(2, "again", 3, "b"),
      branch_link(2, "done", 4, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logs(&host), vec![info(4, serde_json::json!({ "n": 3 }))]);
  assert!(prompts(&host).is_empty());
}

#[tokio::test]
async fn stops_runs_that_loop_too_many_times() {
  let workflow = workflow(
    serde_json::json!([node(1, "trigger_webhook"), node(2, "debug_log"), merge(3),]),
    serde_json::json!([
      branch_link(1, "on_event", 3, "a"),
      branch_link(3, "output", 2, "input"),
      branch_link(2, "output", 3, "b"),
    ]),
  );

  let error = run(&workflow, FakeHost::default()).await.unwrap_err();
  assert!(matches!(error, RunError::TooManyRuns { .. }));
  assert_eq!(error.to_string(), "stopped after 1000 node runs");
}

#[tokio::test]
async fn loops_pass_values_on_n_times_then_break_with_the_last() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      merge(2),
      loop_node(3, &serde_json::json!(3)),
      typescript(
        4,
        "export default (n) => typeof n === \"number\" ? n + 1 : 1"
      ),
      node(5, "debug_log"),
      node(6, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "a"),
      branch_link(2, "output", 3, "input"),
      branch_link(4, "output", 2, "b"),
      branch_link(3, "output", 4, "input"),
      branch_link(4, "output", 5, "input"),
      branch_link(3, "break", 6, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    logged(&host, 5),
    vec![
      serde_json::json!(1),
      serde_json::json!(2),
      serde_json::json!(3)
    ]
  );
  assert_eq!(logged(&host, 6), vec![serde_json::json!(3)]);
}

#[tokio::test]
async fn loops_with_no_iterations_break_on_the_first_value() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      loop_node(2, &serde_json::json!(0)),
      node(3, "debug_log"),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "input"),
      branch_link(2, "output", 3, "input"),
      branch_link(2, "break", 4, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logged(&host, 3), Vec::<serde_json::Value>::new());
  assert_eq!(logged(&host, 4), vec![event()]);
}

#[tokio::test]
async fn loops_drop_values_that_arrive_after_the_break() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      merge(2),
      loop_node(3, &serde_json::json!(0)),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "a"),
      branch_link(2, "output", 3, "input"),
      branch_link(3, "break", 4, "input"),
      branch_link(3, "break", 2, "b"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(logged(&host, 4), vec![event()]);
}

#[tokio::test]
async fn or_default_replaces_only_null_and_undefined() {
  let cases = [
    ("null", serde_json::json!("fallback")),
    ("undefined", serde_json::json!("fallback")),
    ("\"\"", serde_json::json!("")),
    ("false", serde_json::json!(false)),
    ("({ a: null })", serde_json::json!({ "a": null })),
  ];
  for (returned, expected) in cases {
    let workflow = workflow(
      serde_json::json!([
        node(1, "trigger_webhook"),
        typescript(2, &format!("export default () => {returned}")),
        {
          "id": 3,
          "type": "or_default",
          "position": [0.0, 0.0],
          "fields": { "text": "fallback" },
        },
        node(4, "debug_log"),
      ]),
      serde_json::json!([
        value_link(1, 2, "input"),
        value_link(2, 3, "input"),
        value_link(3, 4, "input"),
      ]),
    );
    let host = FakeHost::default();

    assert!(run(&workflow, host.clone()).await.is_ok());
    assert_eq!(logged(&host, 4), vec![expected], "{returned}");
  }
}

#[test]
fn rejects_loop_workflows_that_cannot_run() {
  let with_iterations = |iterations: serde_json::Value| {
    serde_json::json!([
      node(1, "trigger_webhook"),
      loop_node(2, &iterations),
      node(3, "debug_log"),
    ])
  };
  let cases = [
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        loop_node(2, &serde_json::json!(3)),
        node(3, "debug_log"),
      ]),
      serde_json::json!([
        branch_link(1, "on_event", 2, "input"),
        branch_link(2, "z", 3, "input"),
      ]),
      PlanError::UnknownOutput {
        node: 2,
        output: "z".to_owned(),
      },
    ),
    (
      serde_json::json!([node(1, "trigger_webhook"), node(2, "loop")]),
      serde_json::json!([branch_link(1, "on_event", 2, "input")]),
      PlanError::InvalidField {
        node: 2,
        field: "iterations",
      },
    ),
    (
      with_iterations(serde_json::json!(null)),
      serde_json::json!([branch_link(1, "on_event", 2, "input")]),
      PlanError::InvalidField {
        node: 2,
        field: "iterations",
      },
    ),
    (
      with_iterations(serde_json::json!("3")),
      serde_json::json!([branch_link(1, "on_event", 2, "input")]),
      PlanError::InvalidField {
        node: 2,
        field: "iterations",
      },
    ),
    (
      with_iterations(serde_json::json!(-1)),
      serde_json::json!([branch_link(1, "on_event", 2, "input")]),
      PlanError::InvalidField {
        node: 2,
        field: "iterations",
      },
    ),
    (
      with_iterations(serde_json::json!(1.5)),
      serde_json::json!([branch_link(1, "on_event", 2, "input")]),
      PlanError::InvalidField {
        node: 2,
        field: "iterations",
      },
    ),
    (
      with_iterations(serde_json::json!(3)),
      serde_json::json!([branch_link(1, "on_event", 2, "title")]),
      PlanError::UnsupportedInput {
        node: 2,
        input: "title".to_owned(),
      },
    ),
  ];

  assert_rejects(cases);
}

#[tokio::test]
async fn agent_harness_emits_when_its_prompt_completes() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "debug_log"),
    ]),
    serde_json::json!([link(1, 2), branch_link(2, "response", 3, "input"),]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host).get(&2).map(|(_, text)| text.as_str()),
    Some(event().to_string().as_str())
  );
  assert_eq!(logs(&host), vec![info(3, serde_json::json!("response-2"))]);
}

const PROMPT_LOOP_SCRIPT: &str = "export default async () => {
  const n = (await session.storage.getInt(\"n\")) ?? 0
  await session.storage.setInt(\"n\", n + 1)
  return n < 3 ? { again: n } : { done: n }
}";

#[tokio::test]
async fn loops_through_prompts() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      merge(2),
      branching(3, &["again", "done"], PROMPT_LOOP_SCRIPT),
      node(4, "agent_harness"),
      node(5, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "a"),
      branch_link(2, "output", 3, "input"),
      branch_link(3, "again", 4, "prompt"),
      branch_link(4, "response", 2, "b"),
      branch_link(3, "done", 5, "input"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  let texts: Vec<String> = host
    .prompts
    .lock()
    .iter()
    .map(|(node, _, text)| format!("{node}:{text}"))
    .collect();
  assert_eq!(texts, vec!["4:0", "4:1", "4:2"]);
  assert_eq!(logs(&host), vec![info(5, 3.into())]);
}

/// A host that records how many of its prompts run at once.
#[derive(Clone, Default)]
struct CountingHost {
  in_flight: Arc<std::sync::atomic::AtomicUsize>,
  most_in_flight: Arc<std::sync::atomic::AtomicUsize>,
  prompts: Arc<Mutex<Vec<u64>>>,
}

impl Host for CountingHost {
  fn import_root(&self) -> Option<crate::platform::quickjs::ImportRoot<'_>> {
    None
  }

  fn workflow_run_id(&self) -> &'static str {
    "run-1"
  }

  fn workflow_id(&self) -> &'static str {
    "workflow-1"
  }

  fn public_url(&self) -> Option<&str> {
    None
  }

  fn cancel_workflow_run(
    &self,
    _id: &str,
  ) -> impl Future<Output = bool> + Send {
    std::future::ready(false)
  }

  fn claim_concurrency_key(
    &self,
    _key: &str,
  ) -> impl Future<Output = ()> + Send {
    std::future::ready(())
  }

  async fn run_prompt(
    &self,
    node: u64,
    _prompt: AgentHarness,
    _text: String,
  ) -> Result<String, String> {
    use std::sync::atomic::Ordering;
    let in_flight = self
      .in_flight
      .fetch_add(1, Ordering::SeqCst)
      .saturating_add(1);
    self.most_in_flight.fetch_max(in_flight, Ordering::SeqCst);
    tokio::task::yield_now().await;
    self.prompts.lock().push(node);
    self.in_flight.fetch_sub(1, Ordering::SeqCst);
    Ok(format!("response-{node}"))
  }

  fn call_model_api(
    &self,
    _node: u64,
    _call: ModelApiCall,
    _text: String,
  ) -> impl Future<Output = Result<String, String>> + Send {
    ready(Err("unexpected model API call".to_owned()))
  }

  fn start_workflow(
    &self,
    _node: u64,
    _name: &str,
    _body: serde_json::Value,
  ) -> impl Future<Output = Result<(), String>> + Send {
    ready(Err("unexpected workflow start".to_owned()))
  }

  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.env_clear();
    command
  }

  async fn log(
    &self,
    _line: Log,
  ) {
  }
}

#[tokio::test]
async fn runs_one_node_at_a_time() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([link(1, 2), link(1, 3)]),
  );
  let host = CountingHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  let mut prompted = host.prompts.lock().clone();
  prompted.sort_unstable();
  assert_eq!(prompted, vec![2, 3]);
  assert_eq!(
    host
      .most_in_flight
      .load(std::sync::atomic::Ordering::SeqCst),
    1
  );
}

#[tokio::test]
async fn failed_prompts_end_the_run() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "debug_log"),
    ]),
    serde_json::json!([link(1, 2), branch_link(2, "response", 3, "input"),]),
  );
  let host = FakeHost {
    fail: BTreeSet::from([2]),
    ..FakeHost::default()
  };

  assert!(matches!(
    run(&workflow, host.clone()).await,
    Err(RunError::Prompt { node: 2, .. })
  ));
  assert!(!logs(&host).iter().any(|log| log.node == 3));
}

#[tokio::test]
async fn failures_end_the_run_on_every_branch() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(2, "export default () => { throw new Error('boom') }"),
      node(3, "agent_harness"),
      node(4, "debug_log"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      link(1, 3),
      branch_link(3, "response", 4, "input"),
    ]),
  );
  let host = FakeHost {
    hang: BTreeSet::from([3]),
    ..FakeHost::default()
  };

  assert!(matches!(
    run(&workflow, host.clone()).await,
    Err(RunError::TypeScript { node: 2, .. })
  ));
  assert!(!logs(&host).iter().any(|log| log.node == 4));
}

#[tokio::test]
async fn nodes_with_two_inputs_wait_for_both() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      template(2, "{{body}}"),
      template(3, "Triage"),
      node(4, "agent_harness"),
    ]),
    serde_json::json!([
      template_link(1, 2),
      branch_link(2, "output", 4, "prompt"),
      branch_link(3, "output", 4, "title"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .get(&4)
      .map(|(prompt, text)| (prompt.title.clone(), text.clone())),
    Some((Some("Triage".to_owned()), "Hello World".to_owned()))
  );
  assert_eq!(host.prompts.lock().len(), 1);
}

fn text_node(
  id: u64,
  text: &str,
) -> serde_json::Value {
  serde_json::json!({ "id": id, "type": "text", "position": [0.0, 0.0], "fields": { "text": text } })
}

#[tokio::test]
async fn text_nodes_give_their_text_to_every_run() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      merge(2),
      branching(3, &["again", "done"], PROMPT_LOOP_SCRIPT),
      node(4, "agent_harness"),
      text_node(5, "Summarise"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "a"),
      branch_link(2, "output", 3, "input"),
      branch_link(3, "again", 4, "title"),
      branch_link(5, "text", 4, "prompt"),
      branch_link(4, "response", 2, "b"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  let runs: Vec<(Option<String>, String)> = host
    .prompts
    .lock()
    .iter()
    .map(|(_, prompt, text)| (prompt.title.clone(), text.clone()))
    .collect();
  assert_eq!(
    runs,
    ["0", "1", "2"]
      .map(|title| (Some(title.to_owned()), "Summarise".to_owned()))
      .to_vec()
  );
}

#[test]
fn rejects_text_nodes_that_cannot_feed_their_input() {
  let into_prompt = branch_link(3, "text", 2, "prompt");
  assert_rejects([
    (
      serde_json::json!([node(1, "trigger_webhook"), merge(2), text_node(3, "a")]),
      serde_json::json!([
        branch_link(1, "on_event", 2, "a"),
        branch_link(3, "text", 2, "b"),
      ]),
      PlanError::UnsupportedInput {
        node: 2,
        input: "b".to_owned(),
      },
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        node(2, "agent_harness"),
        text_node(3, "a")
      ]),
      serde_json::json!([link(1, 2), into_prompt.clone()]),
      PlanError::MultipleValues {
        node: 2,
        input: "prompt".to_owned(),
      },
    ),
    (
      serde_json::json!([
        node(1, "trigger_webhook"),
        node(2, "agent_harness"),
        text_node(3, "a")
      ]),
      serde_json::json!([into_prompt, link(1, 2)]),
      PlanError::MultipleValues {
        node: 2,
        input: "prompt".to_owned(),
      },
    ),
  ]);
}

#[tokio::test]
async fn prompts_with_the_system_prompt_linked_into_them() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "agent_harness",
        "position": [0.0, 0.0],
        "fields": { "harness": "pi", "system_prompt": "Typed" },
      },
      text_node(3, "Answer TRUE or FALSE"),
    ]),
    serde_json::json!([link(1, 2), branch_link(3, "text", 2, "system prompt")]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .get(&2)
      .map(|(prompt, _)| prompt.system_prompt.as_deref()),
    Some(Some("Answer TRUE or FALSE"))
  );
}

fn configured_harness(linked: &[(&str, serde_json::Value)]) -> Workflow {
  let mut nodes = vec![
    node(1, "trigger_webhook"),
    serde_json::json!({
      "id": 2,
      "type": "agent_harness",
      "position": [0.0, 0.0],
      "fields": { "harness": "pi", "model": "typed", "thinking_level": "low" },
    }),
  ];
  let mut links = vec![link(1, 2)];
  for (id, (input, value)) in (3..).zip(linked) {
    nodes.push(typescript(id, &format!("export default () => ({value})")));
    links.push(value_link(id, 2, input));
  }
  workflow(nodes.into(), links.into())
}

#[tokio::test]
async fn prompts_with_the_configuration_linked_into_them() {
  let null = serde_json::Value::Null;
  let cases = [
    (
      ["claude".into(), "opus".into(), "high".into(), true.into()],
      ("claude", Some("opus"), Some("high"), true),
    ),
    (
      ["claude".into(), null, "".into(), "true".into()],
      ("claude", None, None, true),
    ),
  ];
  for ([harness, model, thinking_level, replace], expected) in cases {
    let workflow = configured_harness(&[
      ("harness", harness),
      ("model", model),
      ("thinking level", thinking_level),
      ("replace system prompt", replace),
    ]);
    let host = FakeHost::default();

    assert!(run(&workflow, host.clone()).await.is_ok());
    let prompts = prompts(&host);
    let (prompt, _) = prompts.get(&2).unwrap();
    assert_eq!(
      (
        prompt.harness.as_str(),
        prompt.model.as_deref(),
        prompt.thinking_level.as_deref(),
        prompt.replace_system_prompt,
      ),
      expected
    );
  }
}

#[tokio::test]
async fn fails_a_prompt_whose_linked_replace_system_prompt_is_not_a_boolean() {
  let workflow = configured_harness(&[("replace system prompt", "yes".into())]);
  let host = FakeHost::default();

  let error = run(&workflow, host.clone()).await.unwrap_err();
  assert_eq!(error.node(), 2);
  assert!(prompts(&host).is_empty());
}

#[tokio::test]
async fn prompts_with_the_value_linked_over_the_typed_prompt() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      {
        "id": 2,
        "type": "agent_harness",
        "position": [0.0, 0.0],
        "fields": { "harness": "pi", "prompt": "Typed", "title": "Triage" },
      },
    ]),
    serde_json::json!([link(1, 2)]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    prompts(&host)
      .get(&2)
      .map(|(prompt, text)| (prompt.title.clone(), text.clone())),
    Some((Some("Triage".to_owned()), event().to_string()))
  );
}

/// A host that cancels the run once it has run a prompt, and records the prompt nodes it ran.
#[derive(Clone)]
struct CancellingHost {
  cancel: CancellationToken,
  prompts: Arc<Mutex<Vec<u64>>>,
}

impl Host for CancellingHost {
  fn import_root(&self) -> Option<crate::platform::quickjs::ImportRoot<'_>> {
    None
  }

  fn workflow_run_id(&self) -> &'static str {
    "run-1"
  }

  fn workflow_id(&self) -> &'static str {
    "workflow-1"
  }

  fn public_url(&self) -> Option<&str> {
    None
  }

  fn cancel_workflow_run(
    &self,
    _id: &str,
  ) -> impl Future<Output = bool> + Send {
    std::future::ready(false)
  }

  fn claim_concurrency_key(
    &self,
    _key: &str,
  ) -> impl Future<Output = ()> + Send {
    std::future::ready(())
  }

  async fn run_prompt(
    &self,
    node: u64,
    _prompt: AgentHarness,
    _text: String,
  ) -> Result<String, String> {
    tokio::task::yield_now().await;
    self.prompts.lock().push(node);
    self.cancel.cancel();
    Ok(format!("response-{node}"))
  }

  fn call_model_api(
    &self,
    _node: u64,
    _call: ModelApiCall,
    _text: String,
  ) -> impl Future<Output = Result<String, String>> + Send {
    ready(Err("unexpected model API call".to_owned()))
  }

  fn start_workflow(
    &self,
    _node: u64,
    _name: &str,
    _body: serde_json::Value,
  ) -> impl Future<Output = Result<(), String>> + Send {
    ready(Err("unexpected workflow start".to_owned()))
  }

  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.env_clear();
    command
  }

  async fn log(
    &self,
    _line: Log,
  ) {
  }
}

#[tokio::test]
async fn stops_the_run_before_the_next_node_once_cancelled() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      node(2, "agent_harness"),
      node(3, "agent_harness"),
    ]),
    serde_json::json!([link(1, 2), link(2, 3)]),
  );
  let host = CancellingHost {
    cancel: CancellationToken::new(),
    prompts: Arc::default(),
  };
  let db = TempDb::open().await;

  let result = plan(&workflow, 1)
    .unwrap()
    .run(
      event(),
      Arc::default(),
      HEAP_LIMIT,
      db.local(),
      SessionStorage::default(),
      host.clone(),
      host.cancel.clone(),
    )
    .await;
  db.remove().await;

  assert!(matches!(result, Err(RunError::Cancelled { node: 3 })));
  assert_eq!(*host.prompts.lock(), vec![2]);
}

#[tokio::test]
async fn a_second_claim_on_a_key_replaces_the_first() {
  let keys = ConcurrencyKeys::default();
  let (first_cancel, second_cancel) = (CancellationToken::new(), CancellationToken::new());
  let first: Claim = keys.claim("k", "a", first_cancel.clone()).unwrap();
  let second: Claim = keys.claim("k", "b", second_cancel.clone()).unwrap();

  assert!(first_cancel.is_cancelled());
  assert!(!second_cancel.is_cancelled());
  assert_eq!(first.previous(), None);
  assert_eq!(second.previous(), Some("a"));
}

#[tokio::test]
async fn previous_stopped_waits_for_the_earlier_claim_to_drop() {
  let keys = ConcurrencyKeys::default();
  let first = keys.claim("k", "a", CancellationToken::new());
  let second = keys.claim("k", "b", CancellationToken::new()).unwrap();

  assert!(
    tokio::time::timeout(
      std::time::Duration::from_millis(50),
      second.previous_stopped()
    )
    .await
    .is_err()
  );
  drop(first);
  tokio::time::timeout(
    std::time::Duration::from_millis(50),
    second.previous_stopped(),
  )
  .await
  .unwrap();
}

#[tokio::test]
async fn dropping_a_replaced_claim_keeps_the_newer_one() {
  let keys = ConcurrencyKeys::default();
  let first = keys.claim("k", "a", CancellationToken::new());
  let second_cancel = CancellationToken::new();
  let _second = keys.claim("k", "b", second_cancel.clone());
  drop(first);
  let third = keys.claim("k", "c", CancellationToken::new()).unwrap();

  assert_eq!(third.previous(), Some("b"));
  assert!(second_cancel.is_cancelled());
}

#[tokio::test]
async fn different_keys_do_not_interact() {
  let keys = ConcurrencyKeys::default();
  let (first_cancel, second_cancel) = (CancellationToken::new(), CancellationToken::new());
  let first = keys.claim("k1", "a", first_cancel.clone()).unwrap();
  let second = keys.claim("k2", "b", second_cancel.clone()).unwrap();

  assert!(!first_cancel.is_cancelled());
  assert!(!second_cancel.is_cancelled());
  assert_eq!(first.previous(), None);
  assert_eq!(second.previous(), None);
}

#[tokio::test]
async fn claiming_a_key_the_run_holds_changes_nothing() {
  let keys = ConcurrencyKeys::default();
  let cancel = CancellationToken::new();
  let first = keys.claim("k", "a", cancel.clone());

  assert!(first.is_some());
  assert!(keys.claim("k", "a", cancel.clone()).is_none());
  assert!(!cancel.is_cancelled());
}

/// Runs `workflow` from node `root` for `event` with `session_storage` and `host`, in a temporary
/// database, and returns the result with whether the run's cancel token fired.
async fn run_from<H: Host>(
  workflow: &Workflow,
  root: u64,
  event: serde_json::Value,
  session_storage: SessionStorage,
  host: H,
) -> (Result<(), RunError>, bool) {
  let db = TempDb::open().await;
  let cancel = CancellationToken::new();
  let result = plan(workflow, root)
    .unwrap()
    .run(
      event,
      Arc::default(),
      HEAP_LIMIT,
      db.local(),
      session_storage,
      host,
      cancel.clone(),
    )
    .await;
  db.remove().await;
  (result, cancel.is_cancelled())
}

#[tokio::test]
async fn hooks_run_their_own_nodes_and_are_left_out_of_trigger_runs() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      typescript(
        2,
        "export default async () => { await session.storage.setString('id', 'x') }"
      ),
      node(3, "hook_on_finish"),
      typescript(
        4,
        "export default async () => session.storage.getString('id')"
      ),
      node(5, "debug_log"),
      node(6, "hook_on_error"),
      node(7, "debug_log"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      branch_link(3, "event", 4, "input"),
      branch_link(4, "output", 5, "input"),
      branch_link(6, "event", 7, "input"),
    ]),
  );
  let host = FakeHost::default();
  let session_storage = SessionStorage::default();

  let (result, _) = run_from(&workflow, 1, event(), session_storage.clone(), host.clone()).await;
  assert!(result.is_ok());
  assert_eq!(*host.started.lock(), vec![1, 2]);

  let (result, _) = run_from(
    &workflow,
    3,
    serde_json::json!({}),
    session_storage,
    host.clone(),
  )
  .await;
  assert!(result.is_ok());
  assert_eq!(*host.started.lock(), vec![1, 2, 3, 4, 5]);
  assert_eq!(logged(&host, 5), vec![serde_json::json!("x")]);
}

#[tokio::test]
async fn hooks_cannot_claim_keys_but_can_cancel_other_runs() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "hook_on_error"),
      typescript(
        2,
        "export default async () => {
          let claim
          try { await spark.concurrency.claim('k') } catch (error) { claim = error.message }
          return [claim, await spark.cancelWorkflowRun('other')]
        }",
      ),
      node(3, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "event", 2, "input"),
      branch_link(2, "output", 3, "input"),
    ]),
  );
  let host = FakeHost::default();

  let (result, _) = run_from(
    &workflow,
    1,
    serde_json::json!({}),
    SessionStorage::default(),
    host.clone(),
  )
  .await;
  assert!(result.is_ok());
  assert_eq!(
    logged(&host, 3),
    vec![serde_json::json!([
      "spark.concurrency.claim() cannot be used in a hook",
      false
    ])]
  );
}

#[tokio::test]
async fn hooks_that_cancel_the_session_fail_without_cancelling() {
  for code in [
    "export default () => session.cancel()",
    "export default () => { try { session.cancel({ silent: true }) } catch {} return 1 }",
  ] {
    let workflow = workflow(
      serde_json::json!([node(1, "hook_on_finish"), typescript(2, code)]),
      serde_json::json!([branch_link(1, "event", 2, "input")]),
    );

    let (result, cancelled) = run_from(
      &workflow,
      1,
      serde_json::json!({}),
      SessionStorage::default(),
      FakeHost::default(),
    )
    .await;
    assert!(matches!(result, Err(RunError::CancelledInHook { node: 2 })));
    assert!(!cancelled);
  }
}

fn start_workflow_node(
  id: u64,
  name: &str,
) -> serde_json::Value {
  serde_json::json!({ "id": id, "type": "start_workflow", "position": [0.0, 0.0], "fields": { "name": name } })
}

#[tokio::test]
async fn start_workflow_sends_its_body_and_reads_text_holding_json_as_json() {
  let workflow = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      branching(
        2,
        &["object", "json", "text"],
        r#"export default () => ({ object: { a: 1 }, json: '{"b":2}', text: "{plain" })"#
      ),
      start_workflow_node(3, "object"),
      start_workflow_node(4, "json"),
      start_workflow_node(5, "text"),
    ]),
    serde_json::json!([
      value_link(1, 2, "input"),
      branch_link(2, "object", 3, "body"),
      branch_link(2, "json", 4, "body"),
      branch_link(2, "text", 5, "body"),
    ]),
  );
  let host = FakeHost::default();

  assert!(run(&workflow, host.clone()).await.is_ok());
  assert_eq!(
    *host.workflow_starts.lock(),
    vec![
      ("object".to_owned(), serde_json::json!({ "a": 1 })),
      ("json".to_owned(), serde_json::json!({ "b": 2 })),
      ("text".to_owned(), serde_json::json!("{plain")),
    ]
  );
}

#[tokio::test]
async fn a_workflow_that_does_not_start_fails_the_run() {
  let workflow = workflow(
    serde_json::json!([node(1, "trigger_webhook"), start_workflow_node(2, "other")]),
    serde_json::json!([branch_link(1, "on_event", 2, "body")]),
  );
  let host = FakeHost {
    fail: BTreeSet::from([2]),
    ..FakeHost::default()
  };

  let error = run(&workflow, host).await.unwrap_err();
  assert_eq!(error.node(), 2);
  assert_eq!(error.to_string(), "start failed");
}

#[test]
fn start_workflow_needs_a_name_and_has_no_outputs() {
  let unnamed = workflow(
    serde_json::json!([node(1, "trigger_webhook"), start_workflow_node(2, "")]),
    serde_json::json!([branch_link(1, "on_event", 2, "body")]),
  );
  assert!(matches!(
    plan(&unnamed, 1),
    Err(PlanError::MissingTriggerName(2))
  ));

  let linked = workflow(
    serde_json::json!([
      node(1, "trigger_webhook"),
      start_workflow_node(2, "other"),
      node(3, "debug_log"),
    ]),
    serde_json::json!([
      branch_link(1, "on_event", 2, "body"),
      branch_link(2, "body", 3, "input"),
    ]),
  );
  assert!(matches!(
    plan(&linked, 1),
    Err(PlanError::UnknownOutput { node: 2, .. })
  ));
}
