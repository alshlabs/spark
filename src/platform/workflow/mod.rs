mod concurrency_keys;
mod storage;
#[cfg(test)]
mod test;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::future::ready;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub use concurrency_keys::Claim;
pub use concurrency_keys::ConcurrencyKeys;
use parking_lot::Mutex;
pub use storage::LocalStorage;
pub use storage::SessionStorage;
use tokio_util::sync::CancellationToken;

use crate::platform::quickjs;
use crate::platform::quickjs::QuickJsError;
use crate::platform::quickjs::QuickjsBindings;
use crate::platform::repository;
use crate::platform::repository::LogLevel;
use crate::platform::repository::RepositoryError;
use crate::platform::workflow_files;
use crate::platform::workflow_files::AGENT_HARNESS;
use crate::platform::workflow_files::HOOK_ON_ERROR;
use crate::platform::workflow_files::HOOK_ON_FINISH;
use crate::platform::workflow_files::TEXT;
use crate::platform::workflow_files::TEXT_HANDLEBARS;
use crate::platform::workflow_files::TRIGGER_CRON;
use crate::platform::workflow_files::TRIGGER_DEBUG;
use crate::platform::workflow_files::TRIGGER_PROGRAMMATIC;
use crate::platform::workflow_files::TRIGGER_WEBHOOK;
use crate::platform::workflow_files::TYPESCRIPT;
use crate::platform::workflow_files::TYPESCRIPT_SIMPLE;
use crate::platform::workflow_files::Workflow;
use crate::platform::workflow_files::WorkflowLink;
use crate::platform::workflow_files::WorkflowNode;

const MODEL_API: &str = "model_api";
const DEBUG_LOG: &str = "debug_log";
const MERGE: &str = "merge";
const LOOP: &str = "loop";
const OR_DEFAULT: &str = "or_default";
const START_WORKFLOW: &str = "start_workflow";
/// The field holding the names of a TypeScript node's outputs.
const OUTPUTS_FIELD: &str = "outputs";
/// The field holding how many times a Loop passes its input on before it breaks.
const ITERATIONS_FIELD: &str = "iterations";
/// The Loop output that passes values on until the loop has counted enough.
const LOOP_OUTPUT: &str = "output";
/// The Loop output that passes the value on once the loop has counted enough.
const LOOP_BREAK: &str = "break";
/// The Agent Harness input whose value, when linked, is the prompt's text.
const PROMPT_INPUT: &str = "prompt";
/// A Agent Harness input that, when linked, replaces the node's title.
const TITLE_INPUT: &str = "title";
/// A Agent Harness input whose value, when linked, is the prompt's system prompt.
const SYSTEM_PROMPT_INPUT: &str = "system prompt";
/// A Agent Harness input that, when linked, replaces the node's harness.
const HARNESS_INPUT: &str = "harness";
/// A Agent Harness input that, when linked, replaces the node's model.
const MODEL_INPUT: &str = "model";
/// A Agent Harness input that, when linked, replaces the node's thinking level.
const THINKING_LEVEL_INPUT: &str = "thinking level";
/// A Agent Harness input that, when linked, replaces the node's `replace_system_prompt`.
const REPLACE_SYSTEM_PROMPT_INPUT: &str = "replace system prompt";
/// The input of Text (Handlebars), Debug/Log, Or Default and TypeScript nodes.
const VALUE_INPUT: &str = "input";
/// The Start Workflow input whose value the started run's trigger outputs.
const BODY_INPUT: &str = "body";
/// How long a TypeScript node may run before it is stopped.
const TYPESCRIPT_TIMEOUT: Duration = Duration::from_secs(30);
/// Most node runs a run may start; one more fails the run.
const MAX_NODE_RUNS: usize = 1000;

/// A workflow ready to run: the nodes the trigger leads to, and the nodes feeding those.
#[derive(Debug)]
pub struct Plan {
  nodes: BTreeMap<u64, Node>,
  /// The nodes with no linked inputs, which fire once when the run starts.
  seeds: Vec<u64>,
  /// Whether the plan starts from a hook node, whose scripts may not claim keys or cancel.
  hook: bool,
}

#[derive(Debug)]
struct Node {
  kind: Kind,
  links: Vec<Link>,
  /// The names of the inputs that have a link into them from a node that fires.
  inputs: BTreeSet<String>,
  /// The text of the Text nodes linked into inputs, which every run of the node gets.
  constants: BTreeMap<String, serde_json::Value>,
}

/// A link leaving a node from `output` into `to`'s `input`.
#[derive(Debug)]
struct Link {
  output: String,
  to: u64,
  input: String,
}

#[derive(Debug, Clone)]
enum Kind {
  Event,
  Template(String),
  Log,
  TypeScript(String),
  Branching {
    code: String,
    outputs: BTreeSet<String>,
  },
  Merge,
  Loop {
    iterations: u64,
  },
  /// Holds the text output in place of a null input.
  OrDefault(String),
  AgentHarness {
    prompt: AgentHarness,
    /// The prompt typed into the node, used when nothing is linked into it.
    text: Option<String>,
  },
  ModelApi {
    call: ModelApiCall,
    /// The prompt typed into the node, used when nothing is linked into it.
    text: Option<String>,
  },
  Text(String),
  StartWorkflow {
    /// The name of the programmatic trigger to start.
    name: String,
  },
}

/// What a node worked out: one value, or a value for each output a branch took.
enum Emitted {
  One(serde_json::Value),
  Branches(serde_json::Map<String, serde_json::Value>),
}

/// A line a node logs while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Log {
  pub node: u64,
  pub level: LogLevel,
  pub value: serde_json::Value,
}

/// The fields of a Agent Harness node, unchecked against the configured harnesses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHarness {
  pub title: Option<String>,
  pub harness: String,
  pub model: Option<String>,
  pub thinking_level: Option<String>,
  /// The node's system prompt, or the text linked into its system prompt input.
  pub system_prompt: Option<String>,
  /// Whether the system prompt replaces the harness's own, where the harness supports it.
  pub replace_system_prompt: bool,
  /// IDs of the saved skills the prompt runs with, in the order the node lists them.
  pub skills: Vec<String>,
  /// Environment variables the harness runs with. Once the node runs, `${NAME}` in a value is
  /// replaced by the workflow env value `NAME`, as JSON when it is not text.
  pub env: BTreeMap<String, String>,
}

/// The fields of a Model API node, unchecked against the configured model APIs.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelApiCall {
  pub api: String,
  pub model: Option<String>,
  pub thinking_level: Option<String>,
  pub max_output_tokens: Option<u64>,
  pub temperature: Option<f64>,
  pub system_prompt: Option<String>,
}

/// What a run needs from outside this module. A trait so tests can run workflows without
/// harnesses or a database log.
pub trait Host: Clone + Send + Sync + 'static {
  /// Runs `prompt` with `text` for Agent Harness node `node`, and returns its response once it
  /// completes, or why it did not complete.
  fn run_prompt(
    &self,
    node: u64,
    prompt: AgentHarness,
    text: String,
  ) -> impl Future<Output = Result<String, String>> + Send;

  /// Sends `text` to model API `call` for Model API node `node`, and returns its response text,
  /// or why it did not arrive.
  fn call_model_api(
    &self,
    node: u64,
    call: ModelApiCall,
    text: String,
  ) -> impl Future<Output = Result<String, String>> + Send;

  /// Starts a run from the programmatic trigger named `name` with `body` as its event, for Start
  /// Workflow node `node`. Returns once that run has started, or why it did not.
  fn start_workflow(
    &self,
    node: u64,
    name: &str,
    body: serde_json::Value,
  ) -> impl Future<Output = Result<(), String>> + Send;

  /// A command that runs `program` for a TypeScript node's `$`: in the run's workspace, with an
  /// environment that holds nothing of the server's beyond what commands need to run. The run's
  /// `env` is added to it.
  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command;

  /// Where TypeScript nodes' `import`s may come from, with `dir` the workflow's folder. A node's
  /// own imports resolve from the folder its file is in, inside `dir`. With `None`, a node that
  /// imports fails.
  fn import_root(&self) -> Option<quickjs::ImportRoot<'_>>;

  /// The id of this run, which TypeScript nodes read as `session.workflow_run_id`.
  fn workflow_run_id(&self) -> &str;

  /// The id of the workflow this run belongs to, which TypeScript nodes read as
  /// `workflow.workflow_id`.
  fn workflow_id(&self) -> &str;

  /// The URL the server is reached at from outside, if configured, which TypeScript nodes read as
  /// `spark.public_url`.
  fn public_url(&self) -> Option<&str>;

  /// Asks the running workflow run `id` to stop, for a TypeScript node's
  /// `spark.cancelWorkflowRun`, and returns whether one was running.
  fn cancel_workflow_run(
    &self,
    id: &str,
  ) -> impl Future<Output = bool> + Send;

  /// Makes this run the holder of concurrency `key`, for a TypeScript node's
  /// `spark.concurrency.claim`: cancels the run that held it, and returns once that run has stopped
  /// or this one is cancelled. The run keeps the key until it ends.
  fn claim_concurrency_key(
    &self,
    key: &str,
  ) -> impl Future<Output = ()> + Send;

  /// Adds `line` to the run's log.
  fn log(
    &self,
    line: Log,
  ) -> impl Future<Output = ()> + Send;

  /// Called as node `node` starts, once per time it runs, in the order nodes run.
  fn node_started(
    &self,
    _node: u64,
  ) -> impl Future<Output = ()> + Send {
    async {}
  }
}

/// Why a workflow cannot run.
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
  #[error("node {0} is not a trigger")]
  NotATrigger(u64),
  #[error("more than one node has id {0}")]
  DuplicateNode(u64),
  #[error("a link refers to node {0}, which does not exist")]
  UnknownNode(u64),
  #[error("node {id} has type {kind}, which cannot run yet")]
  UnsupportedNode { id: u64, kind: String },
  #[error("node {node} has a link into its input {input:?}, which cannot take one yet")]
  UnsupportedInput { node: u64, input: String },
  #[error("node {node} has a field {field} of the wrong type")]
  InvalidField { node: u64, field: &'static str },
  #[error("node {0} has no harness")]
  MissingHarness(u64),
  #[error("node {0} has no model API")]
  MissingModelApi(u64),
  #[error("node {0} has no name of a trigger to start")]
  MissingTriggerName(u64),
  #[error("node {0} has outputs that are not a list of names")]
  InvalidOutputs(u64),
  #[error("a link leaves node {node} from its output {output:?}, which it does not have")]
  UnknownOutput { node: u64, output: String },
  #[error("node {node} has more than one value feeding its input {input:?}")]
  MultipleValues { node: u64, input: String },
}

/// Why a run failed.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
  #[error("node {node} has a template that does not render")]
  Template {
    node: u64,
    source: handlebars::RenderError,
  },
  #[error("node {node} failed")]
  TypeScript { node: u64, source: QuickJsError },
  #[error("node {node} returned a value for {output:?}, which is not one of its outputs")]
  UnknownBranch { node: u64, output: String },
  #[error("node {node} returned neither an object nor null")]
  BranchNotObject { node: u64 },
  #[error("{reason}")]
  Prompt { node: u64, reason: String },
  #[error("stopped after {MAX_NODE_RUNS} node runs")]
  TooManyRuns { node: u64 },
  #[error("cancelled before node {node}")]
  Cancelled { node: u64 },
  #[error("cancelled by node {node}")]
  /// `silent` when the node asked for the run to leave no record.
  CancelledByNode { node: u64, silent: bool },
  #[error("node {node} refers to `${{{name}}}`, which is not in the workflow env")]
  MissingEnv { node: u64, name: String },
  #[error("node {node} called session.cancel(), which cannot be used in a hook")]
  CancelledInHook { node: u64 },
}

impl RunError {
  /// The node that failed.
  #[must_use]
  pub fn node(&self) -> u64 {
    match self {
      Self::Template { node, .. }
      | Self::TypeScript { node, .. }
      | Self::UnknownBranch { node, .. }
      | Self::BranchNotObject { node }
      | Self::Prompt { node, .. }
      | Self::TooManyRuns { node }
      | Self::Cancelled { node }
      | Self::CancelledByNode { node, .. }
      | Self::MissingEnv { node, .. }
      | Self::CancelledInHook { node } => *node,
    }
  }
}

/// What every node run of a plan shares.
struct Shared<H> {
  event: serde_json::Value,
  env: Arc<serde_json::Map<String, serde_json::Value>>,
  heap_limit: usize,
  local: LocalStorage,
  session_storage: SessionStorage,
  host: H,
  hook: bool,
}

/// The run the workflow's trigger or hook node `trigger` starts: every node the trigger leads to,
/// and the nodes feeding those. Nodes with no linked inputs fire when the run starts; the rest fire
/// as values reach them.
pub fn plan(
  workflow: &Workflow,
  trigger: u64,
) -> Result<Plan, PlanError> {
  let (nodes, needed) = needed(workflow, trigger)?;
  let hook = nodes.get(&trigger).is_some_and(|node| is_hook(&node.kind));
  check_supported(workflow, &nodes, &needed)?;
  let mut planned = build(&needed, &nodes)?;
  attach(&workflow.links, &needed, &mut planned)?;
  let seeds = planned
    .iter()
    .filter(|(_, node)| node.inputs.is_empty() && !matches!(node.kind, Kind::Merge | Kind::Text(_)))
    .map(|(id, _)| *id)
    .collect();
  Ok(Plan {
    nodes: planned,
    seeds,
    hook,
  })
}

/// Whether nodes of `kind` start runs of their own, so links leaving them belong to those runs.
fn is_trigger(kind: &str) -> bool {
  kind == TRIGGER_WEBHOOK
    || kind == TRIGGER_CRON
    || kind == TRIGGER_DEBUG
    || kind == TRIGGER_PROGRAMMATIC
    || is_hook(kind)
}

fn is_hook(kind: &str) -> bool {
  kind == HOOK_ON_FINISH || kind == HOOK_ON_ERROR
}

/// The workflow's nodes by id, and the nodes `trigger` leads to together with the nodes feeding
/// those.
fn needed(
  workflow: &Workflow,
  trigger: u64,
) -> Result<(BTreeMap<u64, &WorkflowNode>, BTreeSet<u64>), PlanError> {
  let mut nodes = BTreeMap::new();
  for node in &workflow.nodes {
    if nodes.insert(node.id, node).is_some() {
      return Err(PlanError::DuplicateNode(node.id));
    }
  }
  if nodes
    .get(&trigger)
    .is_none_or(|node| !is_trigger(&node.kind))
  {
    return Err(PlanError::NotATrigger(trigger));
  }

  let mut edges_out = BTreeMap::<u64, Vec<u64>>::new();
  for link in &workflow.links {
    for id in [link.from_node, link.to_node] {
      if !nodes.contains_key(&id) {
        return Err(PlanError::UnknownNode(id));
      }
    }
    edges_out
      .entry(link.from_node)
      .or_default()
      .push(link.to_node);
  }

  let started = reachable([trigger], &edges_out);
  // Another trigger only fires on its own webhook or schedule, so the nodes it alone leads to
  // never receive their inputs in this run and must not start without them
  let others = reachable(
    workflow
      .nodes
      .iter()
      .filter(|node| node.id != trigger && is_trigger(&node.kind))
      .map(|node| node.id),
    &edges_out,
  );
  let mut edges_in = BTreeMap::<u64, Vec<u64>>::new();
  for link in &workflow.links {
    if others.contains(&link.from_node) && !started.contains(&link.from_node) {
      continue;
    }
    edges_in
      .entry(link.to_node)
      .or_default()
      .push(link.from_node);
  }
  let needed = reachable(started, &edges_in);
  Ok((nodes, needed))
}

fn check_supported(
  workflow: &Workflow,
  nodes: &BTreeMap<u64, &WorkflowNode>,
  needed: &BTreeSet<u64>,
) -> Result<(), PlanError> {
  for id in needed {
    if let Some(node) = nodes.get(id)
      && !is_trigger(&node.kind)
      && node.kind != AGENT_HARNESS
      && node.kind != MODEL_API
      && node.kind != TEXT_HANDLEBARS
      && node.kind != DEBUG_LOG
      && node.kind != TYPESCRIPT_SIMPLE
      && node.kind != TYPESCRIPT
      && node.kind != MERGE
      && node.kind != LOOP
      && node.kind != OR_DEFAULT
      && node.kind != TEXT
      && node.kind != START_WORKFLOW
    {
      return Err(PlanError::UnsupportedNode {
        id: *id,
        kind: node.kind.clone(),
      });
    }
  }
  for link in &workflow.links {
    let Some(to) = nodes.get(&link.to_node) else {
      return Err(PlanError::UnknownNode(link.to_node));
    };
    let supported = match to.kind.as_str() {
      MERGE => true,
      AGENT_HARNESS => [
        PROMPT_INPUT,
        TITLE_INPUT,
        HARNESS_INPUT,
        MODEL_INPUT,
        THINKING_LEVEL_INPUT,
        SYSTEM_PROMPT_INPUT,
        REPLACE_SYSTEM_PROMPT_INPUT,
      ]
      .contains(&link.to_input.as_str()),
      MODEL_API => [PROMPT_INPUT, SYSTEM_PROMPT_INPUT].contains(&link.to_input.as_str()),
      TEXT_HANDLEBARS | DEBUG_LOG | TYPESCRIPT_SIMPLE | TYPESCRIPT | LOOP | OR_DEFAULT => {
        link.to_input == VALUE_INPUT
      }
      START_WORKFLOW => link.to_input == BODY_INPUT,
      _ => false,
    };
    if needed.contains(&link.to_node) && !supported {
      return Err(PlanError::UnsupportedInput {
        node: link.to_node,
        input: link.to_input.clone(),
      });
    }
  }
  Ok(())
}

fn build(
  needed: &BTreeSet<u64>,
  nodes: &BTreeMap<u64, &WorkflowNode>,
) -> Result<BTreeMap<u64, Node>, PlanError> {
  let mut planned = BTreeMap::new();
  for id in needed {
    let Some(node) = nodes.get(id) else {
      return Err(PlanError::UnknownNode(*id));
    };
    let kind = match node.kind.as_str() {
      TRIGGER_WEBHOOK | TRIGGER_CRON | TRIGGER_DEBUG | TRIGGER_PROGRAMMATIC | HOOK_ON_FINISH
      | HOOK_ON_ERROR => Kind::Event,
      TEXT_HANDLEBARS => Kind::Template(text(node, "text")?.unwrap_or_default()),
      DEBUG_LOG => Kind::Log,
      TYPESCRIPT_SIMPLE => Kind::TypeScript(text(node, "text")?.unwrap_or_default()),
      TYPESCRIPT => Kind::Branching {
        code: text(node, "text")?.unwrap_or_default(),
        outputs: outputs(node)?,
      },
      MERGE => Kind::Merge,
      LOOP => Kind::Loop {
        iterations: number(node, ITERATIONS_FIELD, serde_json::Value::as_u64)?.ok_or(
          PlanError::InvalidField {
            node: node.id,
            field: ITERATIONS_FIELD,
          },
        )?,
      },
      OR_DEFAULT => Kind::OrDefault(text(node, "text")?.unwrap_or_default()),
      AGENT_HARNESS => Kind::AgentHarness {
        prompt: agent_harness(node)?,
        text: text(node, "prompt")?,
      },
      MODEL_API => Kind::ModelApi {
        call: model_api_call(node)?,
        text: text(node, "prompt")?,
      },
      TEXT => Kind::Text(text(node, "text")?.unwrap_or_default()),
      START_WORKFLOW => Kind::StartWorkflow {
        name: text(node, "name")?.ok_or(PlanError::MissingTriggerName(node.id))?,
      },
      kind => {
        return Err(PlanError::UnsupportedNode {
          id: *id,
          kind: kind.to_owned(),
        });
      }
    };
    planned.insert(
      *id,
      Node {
        kind,
        links: Vec::new(),
        inputs: BTreeSet::new(),
        constants: BTreeMap::new(),
      },
    );
  }
  Ok(planned)
}

fn attach(
  links: &[WorkflowLink],
  needed: &BTreeSet<u64>,
  planned: &mut BTreeMap<u64, Node>,
) -> Result<(), PlanError> {
  for link in links {
    if !needed.contains(&link.to_node) || !needed.contains(&link.from_node) {
      continue;
    }
    let Some(from) = planned.get(&link.from_node) else {
      return Err(PlanError::UnknownNode(link.from_node));
    };
    let known = match &from.kind {
      Kind::Branching { outputs, .. } => outputs.contains(&link.from_output),
      Kind::Loop { .. } => [LOOP_OUTPUT, LOOP_BREAK].contains(&link.from_output.as_str()),
      Kind::StartWorkflow { .. } => false,
      _ => true,
    };
    let constant = match &from.kind {
      Kind::Text(text) => Some(serde_json::Value::from(text.as_str())),
      _ => None,
    };
    if !known {
      return Err(PlanError::UnknownOutput {
        node: link.from_node,
        output: link.from_output.clone(),
      });
    }
    let Some(to) = planned.get_mut(&link.to_node) else {
      return Err(PlanError::UnknownNode(link.to_node));
    };
    let merge = matches!(to.kind, Kind::Merge);
    if let Some(constant) = constant {
      // A Merge passes on values as they arrive, and a constant never arrives
      if merge {
        return Err(PlanError::UnsupportedInput {
          node: link.to_node,
          input: link.to_input.clone(),
        });
      }
      if to.inputs.contains(&link.to_input)
        || to
          .constants
          .insert(link.to_input.clone(), constant)
          .is_some()
      {
        return Err(PlanError::MultipleValues {
          node: link.to_node,
          input: link.to_input.clone(),
        });
      }
      continue;
    }
    if (!to.inputs.insert(link.to_input.clone()) || to.constants.contains_key(&link.to_input))
      && !merge
    {
      return Err(PlanError::MultipleValues {
        node: link.to_node,
        input: link.to_input.clone(),
      });
    }
    let Some(from) = planned.get_mut(&link.from_node) else {
      return Err(PlanError::UnknownNode(link.from_node));
    };
    from.links.push(Link {
      output: link.from_output.clone(),
      to: link.to_node,
      input: link.to_input.clone(),
    });
  }
  Ok(())
}

impl Plan {
  /// The Agent Harness nodes of the plan, by node id.
  pub fn prompts(&self) -> impl Iterator<Item = (u64, &AgentHarness)> {
    self.nodes.iter().filter_map(|(id, node)| match &node.kind {
      Kind::AgentHarness { prompt, .. } => Some((*id, prompt)),
      _ => None,
    })
  }

  /// The Model API nodes of the plan, by node id.
  pub fn model_api_calls(&self) -> impl Iterator<Item = (u64, &ModelApiCall)> {
    self.nodes.iter().filter_map(|(id, node)| match &node.kind {
      Kind::ModelApi { call, .. } => Some((*id, call)),
      _ => None,
    })
  }

  /// Runs the workflow for `event` until no node is running, until a node fails, or until `cancel`
  /// fires before the next node starts. TypeScript nodes share the workflow's `local` storage and
  /// `session_storage`, which a run passes on to its hooks, and read `env`, which their shell commands also get. Each
  /// TypeScript node may use `heap_limit` bytes of memory. Logs go through `host` as nodes finish. Nodes run one
  /// at a time, in the order they become ready, so none is running once this returns. A node that
  /// is already running is not interrupted. A script calling `session.cancel()` fires `cancel` and
  /// ends the run. In a hook plan, `session.cancel()` fails the node and `spark.concurrency.claim`
  /// throws.
  #[allow(clippy::too_many_arguments)]
  pub async fn run<H: Host>(
    self,
    event: serde_json::Value,
    env: Arc<serde_json::Map<String, serde_json::Value>>,
    heap_limit: usize,
    local: LocalStorage,
    session_storage: SessionStorage,
    host: H,
    cancel: CancellationToken,
  ) -> Result<(), RunError> {
    let shared = Arc::new(Shared {
      event,
      env,
      heap_limit,
      local,
      session_storage,
      host,
      hook: self.hook,
    });
    let nodes = &self.nodes;
    let mut waiting = BTreeMap::<(u64, &str), VecDeque<serde_json::Value>>::new();
    let mut calls = BTreeMap::<u64, u64>::new();
    let mut ready = VecDeque::new();
    let mut runs = 0;
    for id in &self.seeds {
      let Some(node) = nodes.get(id) else {
        continue;
      };
      start(*id, node, BTreeMap::new(), &mut ready, &mut runs)?;
    }
    while let Some((id, mut inputs)) = ready.pop_front() {
      if cancel.is_cancelled() {
        return Err(RunError::Cancelled { node: id });
      }
      let Some(node) = nodes.get(&id) else {
        continue;
      };
      shared.host.node_started(id).await;
      let emitted = match node.kind.clone() {
        Kind::Loop { iterations } => {
          let count = calls
            .get(&id)
            .copied()
            .unwrap_or_default()
            .checked_add(1)
            .ok_or(RunError::TooManyRuns { node: id })?;
          calls.insert(id, count);
          let value = take_input(&mut inputs);
          loop_step(iterations, count, value)
        }
        kind => match run_node(id, kind, inputs, Arc::clone(&shared)).await.1 {
          Err(error @ RunError::CancelledByNode { .. }) => {
            cancel.cancel();
            return Err(error);
          }
          emitted => emitted?,
        },
      };
      for link in &node.links {
        let value = match &emitted {
          Emitted::One(value) => Some(value),
          Emitted::Branches(branches) => branches.get(&link.output),
        };
        let Some(value) = value else {
          continue;
        };
        waiting
          .entry((link.to, link.input.as_str()))
          .or_default()
          .push_back(value.clone());
      }
      for link in &node.links {
        fire(link.to, nodes, &mut waiting, &mut ready, &mut runs)?;
      }
    }
    Ok(())
  }
}

fn fire<'a>(
  to: u64,
  nodes: &'a BTreeMap<u64, Node>,
  waiting: &mut BTreeMap<(u64, &'a str), VecDeque<serde_json::Value>>,
  ready: &mut VecDeque<(u64, BTreeMap<String, serde_json::Value>)>,
  runs: &mut usize,
) -> Result<(), RunError> {
  let Some(node) = nodes.get(&to) else {
    return Ok(());
  };
  while let Some(inputs) = next_inputs(node, to, waiting) {
    start(to, node, inputs, ready, runs)?;
  }
  Ok(())
}

fn next_inputs<'a>(
  node: &'a Node,
  to: u64,
  waiting: &mut BTreeMap<(u64, &'a str), VecDeque<serde_json::Value>>,
) -> Option<BTreeMap<String, serde_json::Value>> {
  if matches!(node.kind, Kind::Merge) {
    for input in &node.inputs {
      if let Some(value) = waiting
        .get_mut(&(to, input.as_str()))
        .and_then(VecDeque::pop_front)
      {
        return Some(BTreeMap::from([(input.clone(), value)]));
      }
    }
    return None;
  }
  if node.inputs.iter().any(|input| {
    waiting
      .get(&(to, input.as_str()))
      .is_none_or(VecDeque::is_empty)
  }) {
    return None;
  }
  let mut inputs = BTreeMap::new();
  for input in &node.inputs {
    let value = waiting
      .get_mut(&(to, input.as_str()))
      .and_then(VecDeque::pop_front)?;
    inputs.insert(input.clone(), value);
  }
  Some(inputs)
}

fn start(
  id: u64,
  node: &Node,
  mut inputs: BTreeMap<String, serde_json::Value>,
  ready: &mut VecDeque<(u64, BTreeMap<String, serde_json::Value>)>,
  runs: &mut usize,
) -> Result<(), RunError> {
  let next = runs
    .checked_add(1)
    .ok_or(RunError::TooManyRuns { node: id })?;
  if next > MAX_NODE_RUNS {
    return Err(RunError::TooManyRuns { node: id });
  }
  *runs = next;
  for (input, value) in &node.constants {
    inputs.insert(input.clone(), value.clone());
  }
  ready.push_back((id, inputs));
  Ok(())
}

async fn run_node<H: Host>(
  id: u64,
  kind: Kind,
  mut inputs: BTreeMap<String, serde_json::Value>,
  shared: Arc<Shared<H>>,
) -> (u64, Result<Emitted, RunError>) {
  let result = match kind {
    Kind::Event => Ok(Emitted::One(shared.event.clone())),
    Kind::Merge => Ok(Emitted::One(
      inputs
        .into_values()
        .next()
        .unwrap_or(serde_json::Value::Null),
    )),
    // Loop nodes are stepped in `Plan::run` so their count survives between calls
    Kind::Loop { .. } => Ok(Emitted::Branches(serde_json::Map::new())),
    Kind::OrDefault(default) => Ok(Emitted::One(match take_input(&mut inputs) {
      serde_json::Value::Null => default.into(),
      input => input,
    })),
    Kind::Text(text) => Ok(Emitted::One(text.into())),
    Kind::Template(text) => {
      let input = match take_input(&mut inputs) {
        serde_json::Value::String(text) => serde_json::json!({ VALUE_INPUT: text }),
        input => input,
      };
      render(id, &text, &input).map(|text| Emitted::One(text.into()))
    }
    Kind::Log => {
      let input = take_input(&mut inputs);
      shared
        .host
        .log(Log {
          node: id,
          level: LogLevel::Info,
          value: input.clone(),
        })
        .await;
      Ok(Emitted::One(input))
    }
    Kind::TypeScript(code) => {
      let input = take_input(&mut inputs);
      typescript(id, TYPESCRIPT_SIMPLE, &code, &input, &shared)
        .await
        .map(|value| match value {
          Some(value) => Emitted::One(value),
          None => Emitted::Branches(serde_json::Map::new()),
        })
    }
    Kind::Branching { code, outputs } => {
      let input = take_input(&mut inputs);
      branch(
        id,
        typescript(id, TYPESCRIPT, &code, &input, &shared).await,
        &outputs,
      )
    }
    Kind::AgentHarness { mut prompt, text } => {
      let text = match inputs.remove(PROMPT_INPUT) {
        Some(value) => as_text(&value),
        None => text.unwrap_or_else(|| shared.event.to_string()),
      };
      if let Err(error) = override_fields(id, &mut prompt, &mut inputs) {
        return (id, Err(error));
      }
      for value in prompt.env.values_mut() {
        *value = match interpolate_env(id, value, &shared.env) {
          Ok(value) => value,
          Err(error) => return (id, Err(error)),
        };
      }
      let result = shared.host.run_prompt(id, prompt, text).await;
      match result {
        Ok(response) => Ok(Emitted::One(response.into())),
        Err(reason) => Err(RunError::Prompt { node: id, reason }),
      }
    }
    Kind::ModelApi { mut call, text } => {
      let text = match inputs.remove(PROMPT_INPUT) {
        Some(value) => as_text(&value),
        None => text.unwrap_or_else(|| shared.event.to_string()),
      };
      if let Some(value) = inputs.remove(SYSTEM_PROMPT_INPUT) {
        call.system_prompt = Some(as_text(&value));
      }
      let result = shared.host.call_model_api(id, call, text).await;
      match result {
        Ok(response) => Ok(Emitted::One(response.into())),
        Err(reason) => Err(RunError::Prompt { node: id, reason }),
      }
    }
    Kind::StartWorkflow { name } => {
      let body = take_body(&mut inputs);
      match shared.host.start_workflow(id, &name, body).await {
        Ok(()) => Ok(Emitted::Branches(serde_json::Map::new())),
        Err(reason) => Err(RunError::Prompt { node: id, reason }),
      }
    }
  };
  (id, result)
}

/// What a Loop emits on its `count`th call: the value on `output` until it has counted
/// `iterations` of them, then on `break` once, and nothing after that.
fn loop_step(
  iterations: u64,
  count: u64,
  value: serde_json::Value,
) -> Emitted {
  let mut branches = serde_json::Map::new();
  if count <= iterations {
    branches.insert(LOOP_OUTPUT.to_owned(), value);
  } else if Some(count) == iterations.checked_add(1) {
    branches.insert(LOOP_BREAK.to_owned(), value);
  }
  Emitted::Branches(branches)
}

fn take_input(inputs: &mut BTreeMap<String, serde_json::Value>) -> serde_json::Value {
  inputs
    .remove(VALUE_INPUT)
    .unwrap_or(serde_json::Value::Null)
}

fn take_body(inputs: &mut BTreeMap<String, serde_json::Value>) -> serde_json::Value {
  match inputs.remove(BODY_INPUT) {
    Some(serde_json::Value::String(text)) => {
      serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text))
    }
    Some(body) => body,
    None => serde_json::Value::Null,
  }
}

/// Replaces the fields of `prompt` that have a value linked into them.
fn override_fields(
  node: u64,
  prompt: &mut AgentHarness,
  inputs: &mut BTreeMap<String, serde_json::Value>,
) -> Result<(), RunError> {
  if let Some(value) = inputs.remove(TITLE_INPUT) {
    prompt.title = Some(as_text(&value));
  }
  if let Some(value) = inputs.remove(HARNESS_INPUT) {
    prompt.harness = as_text(&value);
  }
  if let Some(value) = inputs.remove(MODEL_INPUT) {
    prompt.model = as_optional_text(&value);
  }
  if let Some(value) = inputs.remove(THINKING_LEVEL_INPUT) {
    prompt.thinking_level = as_optional_text(&value);
  }
  if let Some(value) = inputs.remove(SYSTEM_PROMPT_INPUT) {
    prompt.system_prompt = Some(as_text(&value));
  }
  if let Some(value) = inputs.remove(REPLACE_SYSTEM_PROMPT_INPUT) {
    // Parsed from text, as a Text node can only give `true` as a string
    prompt.replace_system_prompt = as_text(&value).parse().map_err(|_| RunError::Prompt {
      node,
      reason: format!(
        "node {node} got {value} for its input {REPLACE_SYSTEM_PROMPT_INPUT:?}, which takes true or false"
      ),
    })?;
  }
  Ok(())
}

fn branch(
  node: u64,
  value: Result<Option<serde_json::Value>, RunError>,
  outputs: &BTreeSet<String>,
) -> Result<Emitted, RunError> {
  match value? {
    None | Some(serde_json::Value::Null) => Ok(Emitted::Branches(serde_json::Map::new())),
    Some(serde_json::Value::Object(branches)) => {
      match branches.keys().find(|output| !outputs.contains(*output)) {
        Some(output) => Err(RunError::UnknownBranch {
          node,
          output: output.clone(),
        }),
        None => Ok(Emitted::Branches(branches)),
      }
    }
    Some(_) => Err(RunError::BranchNotObject { node }),
  }
}

fn interpolate_env(
  node: u64,
  text: &str,
  env: &serde_json::Map<String, serde_json::Value>,
) -> Result<String, RunError> {
  let mut interpolated = String::with_capacity(text.len());
  let mut rest = text;
  while let Some((before, after_prefix)) = rest.split_once("${") {
    let Some((name, after)) = after_prefix.split_once('}') else {
      break;
    };
    let value = env.get(name).ok_or_else(|| RunError::MissingEnv {
      node,
      name: name.to_owned(),
    })?;
    interpolated.push_str(before);
    interpolated.push_str(&as_text(value));
    rest = after;
  }
  interpolated.push_str(rest);
  Ok(interpolated)
}

/// `value` as is when it is text, and otherwise as JSON.
fn as_text(value: &serde_json::Value) -> String {
  match value {
    serde_json::Value::String(text) => text.clone(),
    value => value.to_string(),
  }
}

/// `value` as text, or `None` when it is null or empty, as for a field left unset.
fn as_optional_text(value: &serde_json::Value) -> Option<String> {
  if value.is_null() {
    return None;
  }
  Some(as_text(value)).filter(|text| !text.is_empty())
}

/// Sends a TypeScript node's console output to the run's log.
#[derive(Clone)]
struct Console<H> {
  node: u64,
  host: H,
  /// The folder of the node's file, which its own imports resolve from.
  import_dir: Option<PathBuf>,
  lines: Arc<Mutex<Vec<Log>>>,
  env: Arc<serde_json::Map<String, serde_json::Value>>,
  local: LocalStorage,
  session_storage: SessionStorage,
  hook: bool,
}

impl<H> Console<H> {
  fn log(
    &self,
    level: LogLevel,
    message: &str,
  ) {
    self.lines.lock().push(Log {
      node: self.node,
      level,
      value: message.into(),
    });
  }
}

impl<H: Host> QuickjsBindings for Console<H> {
  type Error = RepositoryError;

  fn console_log(
    &self,
    message: &str,
  ) {
    self.log(LogLevel::Info, message);
  }

  fn console_error(
    &self,
    message: &str,
  ) {
    self.log(LogLevel::Error, message);
  }

  async fn storage_workflow_get_item(
    &self,
    key: String,
  ) -> Result<Option<String>, RepositoryError> {
    repository::get_workflow_storage_item(&self.local.db, &self.local.workflow_id, &key).await
  }

  async fn storage_workflow_set_item(
    &self,
    key: String,
    value: String,
  ) -> Result<(), RepositoryError> {
    repository::set_workflow_storage_item(&self.local.db, &self.local.workflow_id, &key, &value)
      .await
  }

  async fn storage_workflow_remove_item(
    &self,
    key: String,
  ) -> Result<(), RepositoryError> {
    repository::remove_workflow_storage_item(&self.local.db, &self.local.workflow_id, &key).await
  }

  async fn storage_workflow_clear(&self) -> Result<(), RepositoryError> {
    repository::clear_workflow_storage(&self.local.db, &self.local.workflow_id).await
  }

  fn storage_session_get_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<Option<String>, RepositoryError>> + Send {
    ready(Ok(self.session_storage.get_item(&key)))
  }

  fn storage_session_set_item(
    &self,
    key: String,
    value: String,
  ) -> impl Future<Output = Result<(), RepositoryError>> + Send {
    self.session_storage.set_item(key, value);
    ready(Ok(()))
  }

  fn storage_session_remove_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), RepositoryError>> + Send {
    self.session_storage.remove_item(&key);
    ready(Ok(()))
  }

  fn storage_session_clear(&self) -> impl Future<Output = Result<(), RepositoryError>> + Send {
    self.session_storage.clear();
    ready(Ok(()))
  }

  async fn set_session_title(
    &self,
    title: String,
  ) -> Result<(), RepositoryError> {
    repository::set_workflow_run_title(&self.local.db, self.host.workflow_run_id(), &title).await
  }

  fn workflow_run_id(&self) -> &str {
    self.host.workflow_run_id()
  }

  fn workflow_id(&self) -> &str {
    self.host.workflow_id()
  }

  fn public_url(&self) -> Option<&str> {
    self.host.public_url()
  }

  async fn cancel_workflow_run(
    &self,
    id: String,
  ) -> bool {
    self.host.cancel_workflow_run(&id).await
  }

  async fn claim_concurrency_key(
    &self,
    key: String,
  ) -> Result<(), String> {
    if self.hook {
      return Err("spark.concurrency.claim() cannot be used in a hook".to_owned());
    }
    self.host.claim_concurrency_key(&key).await;
    Ok(())
  }

  fn workflow_env_get(
    &self,
    key: &str,
  ) -> Option<String> {
    self.env.get(key).map(as_text)
  }

  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command {
    let mut command = self.host.shell_command(program);
    for (name, value) in self.env.iter() {
      command.env(name, as_text(value));
    }
    command
  }

  fn import_root(&self) -> Option<quickjs::ImportRoot<'_>> {
    Some(quickjs::ImportRoot {
      dir: self.import_dir.as_deref()?,
      root: self.host.import_root()?.root,
    })
  }
}

/// `None` when the script called `node.skip()`.
async fn typescript<H: Host>(
  node: u64,
  kind: &str,
  code: &str,
  input: &serde_json::Value,
  shared: &Shared<H>,
) -> Result<Option<serde_json::Value>, RunError> {
  let import_dir = shared
    .host
    .import_root()
    .zip(workflow_files::text_folder(kind))
    .map(|(root, folder)| root.dir.join(folder));
  let console = Console {
    node,
    host: shared.host.clone(),
    import_dir,
    lines: Arc::default(),
    env: Arc::clone(&shared.env),
    local: shared.local.clone(),
    session_storage: shared.session_storage.clone(),
    hook: shared.hook,
  };
  let name = format!("node-{node}.ts");
  let value = quickjs::execute(
    code,
    &name,
    &console,
    input,
    Some(TYPESCRIPT_TIMEOUT),
    shared.heap_limit,
  )
  .await;
  let lines = std::mem::take(&mut *console.lines.lock());
  for line in lines {
    shared.host.log(line).await;
  }
  match value {
    Ok(value) => Ok(Some(value)),
    Err(QuickJsError::Skipped) => Ok(None),
    Err(QuickJsError::Cancelled { .. }) if shared.hook => Err(RunError::CancelledInHook { node }),
    Err(QuickJsError::Cancelled { silent }) => Err(RunError::CancelledByNode { node, silent }),
    Err(source) => Err(RunError::TypeScript { node, source }),
  }
}

/// `from` and every node reached from it through `edges`.
fn reachable(
  from: impl IntoIterator<Item = u64>,
  edges: &BTreeMap<u64, Vec<u64>>,
) -> BTreeSet<u64> {
  let mut reached = BTreeSet::new();
  let mut queue: Vec<u64> = from.into_iter().collect();
  while let Some(id) = queue.pop() {
    if reached.insert(id) {
      queue.extend(edges.get(&id).into_iter().flatten());
    }
  }
  reached
}

fn agent_harness(node: &WorkflowNode) -> Result<AgentHarness, PlanError> {
  Ok(AgentHarness {
    title: text(node, "title")?,
    harness: text(node, "harness")?.ok_or(PlanError::MissingHarness(node.id))?,
    model: text(node, "model")?,
    thinking_level: text(node, "thinking_level")?,
    system_prompt: text(node, "system_prompt")?,
    replace_system_prompt: flag(node, "replace_system_prompt")?,
    skills: skills(node)?,
    env: env(node)?,
  })
}

/// Rejects names a process environment cannot hold.
fn env(node: &WorkflowNode) -> Result<BTreeMap<String, String>, PlanError> {
  let invalid = PlanError::InvalidField {
    node: node.id,
    field: "env",
  };
  let mut env = BTreeMap::new();
  match node.fields.get("env") {
    None | Some(serde_json::Value::Null) => {}
    Some(serde_json::Value::Object(entries)) => {
      for (name, value) in entries {
        let serde_json::Value::String(value) = value else {
          return Err(invalid);
        };
        if name.is_empty() || name.contains(['=', '\0']) {
          return Err(invalid);
        }
        env.insert(name.clone(), value.clone());
      }
    }
    Some(_) => return Err(invalid),
  }
  Ok(env)
}

fn model_api_call(node: &WorkflowNode) -> Result<ModelApiCall, PlanError> {
  Ok(ModelApiCall {
    api: text(node, "api")?.ok_or(PlanError::MissingModelApi(node.id))?,
    model: text(node, "model")?,
    thinking_level: text(node, "thinking_level")?,
    max_output_tokens: number(node, "max_output_tokens", serde_json::Value::as_u64)?,
    temperature: number(node, "temperature", serde_json::Value::as_f64)?,
    system_prompt: text(node, "system_prompt")?,
  })
}

fn number<T>(
  node: &WorkflowNode,
  field: &'static str,
  convert: impl Fn(&serde_json::Value) -> Option<T>,
) -> Result<Option<T>, PlanError> {
  match node.fields.get(field) {
    None | Some(serde_json::Value::Null) => Ok(None),
    Some(value) => convert(value).map(Some).ok_or(PlanError::InvalidField {
      node: node.id,
      field,
    }),
  }
}

fn outputs(node: &WorkflowNode) -> Result<BTreeSet<String>, PlanError> {
  let Some(serde_json::Value::Array(names)) = node.fields.get(OUTPUTS_FIELD) else {
    return Err(PlanError::InvalidOutputs(node.id));
  };
  let mut outputs = BTreeSet::new();
  for name in names {
    let serde_json::Value::String(name) = name else {
      return Err(PlanError::InvalidOutputs(node.id));
    };
    outputs.insert(name.clone());
  }
  Ok(outputs)
}

fn render(
  node: u64,
  template: &str,
  context: &serde_json::Value,
) -> Result<String, RunError> {
  let mut handlebars = handlebars::Handlebars::new();
  handlebars.register_escape_fn(handlebars::no_escape);
  handlebars
    .render_template(template, context)
    .map_err(|source| RunError::Template { node, source })
}

fn flag(
  node: &WorkflowNode,
  field: &'static str,
) -> Result<bool, PlanError> {
  match node.fields.get(field) {
    None | Some(serde_json::Value::Null) => Ok(false),
    Some(serde_json::Value::Bool(value)) => Ok(*value),
    Some(_) => Err(PlanError::InvalidField {
      node: node.id,
      field,
    }),
  }
}

fn skills(node: &WorkflowNode) -> Result<Vec<String>, PlanError> {
  let mut skills = Vec::new();
  match node.fields.get("skills") {
    None | Some(serde_json::Value::Null) => {}
    Some(serde_json::Value::Array(values)) => {
      for value in values {
        let serde_json::Value::String(id) = value else {
          return Err(PlanError::InvalidField {
            node: node.id,
            field: "skills",
          });
        };
        skills.push(id.clone());
      }
    }
    Some(_) => {
      return Err(PlanError::InvalidField {
        node: node.id,
        field: "skills",
      });
    }
  }
  Ok(skills)
}

fn text(
  node: &WorkflowNode,
  field: &'static str,
) -> Result<Option<String>, PlanError> {
  match node.fields.get(field) {
    None | Some(serde_json::Value::Null) => Ok(None),
    Some(serde_json::Value::String(value)) if value.is_empty() => Ok(None),
    Some(serde_json::Value::String(value)) => Ok(Some(value.clone())),
    Some(_) => Err(PlanError::InvalidField {
      node: node.id,
      field,
    }),
  }
}
