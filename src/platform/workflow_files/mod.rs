#[cfg(test)]
mod test;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;

/// Type of a node that starts a run when its webhook is called.
pub const TRIGGER_WEBHOOK: &str = "trigger_webhook";
/// Type of a node that starts a run each minute its `schedule` field matches.
pub const TRIGGER_CRON: &str = "trigger_cron";
/// Type of a node that starts a run only when triggered by hand, with the event it is given.
pub const TRIGGER_DEBUG: &str = "trigger_debug";
/// Type of a node that starts a run when a Start Workflow node sends to its `name` field.
pub const TRIGGER_PROGRAMMATIC: &str = "trigger_programmatic";
/// Type of a node that starts a hook run once a run ends `completed` or `cancelled`.
pub const HOOK_ON_FINISH: &str = "hook_on_finish";
/// Type of a node that starts a hook run once a run ends `failed`.
pub const HOOK_ON_ERROR: &str = "hook_on_error";
/// Type of a node that runs a prompt through an agent harness.
pub const AGENT_HARNESS: &str = "agent_harness";
/// Type of a node whose code runs once per input.
pub const TYPESCRIPT_SIMPLE: &str = "typescript_simple";
/// Type of a node whose code returns values for its named outputs.
pub const TYPESCRIPT: &str = "typescript";
/// Type of a node that renders its Handlebars template.
pub const TEXT_HANDLEBARS: &str = "text_handlebars";
/// Type of a node that outputs its text as written.
pub const TEXT: &str = "text";

const WORKFLOW_FILE: &str = "workflow.yaml";
const META_FILE: &str = "workflow.meta.yaml";
const TEXT_FIELD: &str = "text";
/// Each node type whose text is saved in a file of its own, with its folder and file extension.
const TEXT_FILES: [(&str, &str, &str); 4] = [
  (TYPESCRIPT, "typescript", "ts"),
  (TYPESCRIPT_SIMPLE, "typescript_simple", "ts"),
  (TEXT_HANDLEBARS, "handlebars", "hbs"),
  (TEXT, "text", "txt"),
];

/// A saved graph of nodes, started by its trigger. Saved as drafted; nothing checks it can run.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Workflow {
  pub id: String,
  pub name: String,
  pub nodes: Vec<WorkflowNode>,
  pub links: Vec<WorkflowLink>,
}

/// A node of a workflow. Any `type` and `fields` are saved; what they mean is up to whatever runs
/// the workflow.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowNode {
  /// Unique within its workflow.
  pub id: u64,
  #[serde(rename = "type")]
  pub kind: String,
  /// Set when the node was renamed in the editor.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  pub position: [f64; 2],
  /// Width and height as last shown. Without it, the node takes its type's default size.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub size: Option<[f64; 2]>,
  /// Title color as chosen in the editor.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub color: Option<String>,
  /// Body color as chosen in the editor.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub bgcolor: Option<String>,
  /// Whether the node is drawn collapsed to its title.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub collapsed: bool,
  #[serde(default)]
  pub fields: serde_json::Map<String, serde_json::Value>,
}

impl WorkflowNode {
  /// Whether this trigger node starts runs: false only when its `enabled` field is `false`.
  #[must_use]
  pub fn is_enabled(&self) -> bool {
    self.fields.get("enabled") != Some(&serde_json::Value::Bool(false))
  }
}

/// Connects a node's output to another node's input, both by name. A link into an input named
/// after one of the node's fields overrides that field.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowLink {
  pub from_node: u64,
  pub from_output: String,
  pub to_node: u64,
  pub to_input: String,
}

/// A workflow that cannot be read, written or deleted, or a failed read, write or delete.
#[derive(Debug, thiserror::Error)]
pub enum WorkflowFilesError {
  /// The id is not usable as a workflow directory name.
  #[error("invalid workflow id {0:?}")]
  InvalidId(String),
  /// A workflow with this id is already saved.
  #[error("workflow {0} already exists")]
  Exists(String),
  /// A file or directory could not be read.
  #[error("unable to read {}", .path.display())]
  Read {
    path: PathBuf,
    #[source]
    source: std::io::Error,
  },
  /// A file or directory could not be written.
  #[error("unable to write {}", .path.display())]
  Write {
    path: PathBuf,
    #[source]
    source: std::io::Error,
  },
  /// A workflow's files could not be deleted.
  #[error("unable to delete {}", .path.display())]
  Delete {
    path: PathBuf,
    #[source]
    source: std::io::Error,
  },
  /// A `workflow.yaml` or `workflow.meta.yaml` is not valid.
  #[error("unable to decode {}", .path.display())]
  Decode {
    path: PathBuf,
    #[source]
    source: serde_yaml_ng::Error,
  },
  /// A workflow could not be encoded.
  #[error("unable to encode workflow")]
  Encode(#[source] serde_yaml_ng::Error),
  /// More than one programmatic trigger has the same name. `first` and `second` are the ids of the
  /// workflows holding them, which may be the same one.
  #[error(
    "more than one programmatic trigger is named {name:?}, in workflow {first} and workflow {second}"
  )]
  DuplicateTrigger {
    name: String,
    first: String,
    second: String,
  },
}

/// A workflow folder whose files cannot be read as a workflow.
#[derive(Debug)]
pub struct BrokenWorkflow {
  pub id: String,
  pub error: WorkflowFilesError,
}

/// Every workflow folder in `dir`: the workflows that can be read, ordered by name and then id,
/// followed by the folders that cannot, ordered by id.
pub async fn list(dir: &Path) -> Result<Vec<Result<Workflow, BrokenWorkflow>>, WorkflowFilesError> {
  let mut entries = match tokio::fs::read_dir(dir).await {
    Ok(entries) => entries,
    Err(source) if source.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
    Err(source) => {
      return Err(WorkflowFilesError::Read {
        path: dir.to_owned(),
        source,
      });
    }
  };
  let mut workflows: Vec<Workflow> = Vec::new();
  let mut broken: Vec<BrokenWorkflow> = Vec::new();
  loop {
    let entry = match entries.next_entry().await {
      Ok(Some(entry)) => entry,
      Ok(None) => break,
      Err(source) => {
        return Err(WorkflowFilesError::Read {
          path: dir.to_owned(),
          source,
        });
      }
    };
    let Ok(id) = entry.file_name().into_string() else {
      continue;
    };
    if !is_valid_id(&id) {
      continue;
    }
    match entry.file_type().await {
      Ok(file_kind) if file_kind.is_dir() => {}
      Ok(_) => continue,
      Err(source) => {
        broken.push(BrokenWorkflow {
          id,
          error: WorkflowFilesError::Read {
            path: entry.path(),
            source,
          },
        });
        continue;
      }
    }
    match read(dir, &id).await {
      Ok(Some(workflow)) => workflows.push(workflow),
      Ok(None) => {}
      Err(error) => broken.push(BrokenWorkflow { id, error }),
    }
  }
  workflows.sort_by(|left, right| {
    left
      .name
      .cmp(&right.name)
      .then_with(|| left.id.cmp(&right.id))
  });
  broken.sort_by(|left, right| left.id.cmp(&right.id));
  Ok(
    workflows
      .into_iter()
      .map(Ok)
      .chain(broken.into_iter().map(Err))
      .collect(),
  )
}

/// The workflow in `dir` holding the programmatic trigger node named `name`, with the node's id, or
/// `None` if there is none. Workflows that cannot be read are skipped.
pub async fn find_programmatic_trigger(
  dir: &Path,
  name: &str,
) -> Result<Option<(Workflow, u64)>, WorkflowFilesError> {
  let mut found: Option<(Workflow, u64)> = None;
  for workflow in list(dir).await?.into_iter().flatten() {
    let triggers: Vec<u64> = workflow
      .nodes
      .iter()
      .filter(|node| {
        node.kind == TRIGGER_PROGRAMMATIC
          && node.fields.get("name").and_then(serde_json::Value::as_str) == Some(name)
      })
      .map(|node| node.id)
      .collect();
    match (triggers.as_slice(), &found) {
      ([], _) => {}
      ([trigger], None) => found = Some((workflow, *trigger)),
      (_, first) => {
        return Err(WorkflowFilesError::DuplicateTrigger {
          name: name.to_owned(),
          first: first
            .as_ref()
            .map_or(&workflow.id, |(first, _)| &first.id)
            .clone(),
          second: workflow.id.clone(),
        });
      }
    }
  }
  Ok(found)
}

/// Workflow `id` in `dir`, or `None` if it is not saved.
pub async fn get(
  dir: &Path,
  id: &str,
) -> Result<Option<Workflow>, WorkflowFilesError> {
  if !is_valid_id(id) {
    return Err(WorkflowFilesError::InvalidId(id.to_owned()));
  }
  read(dir, id).await
}

/// Saves `workflow` under its id, which must not be taken already.
pub async fn create(
  dir: &Path,
  workflow: &Workflow,
) -> Result<(), WorkflowFilesError> {
  if !is_valid_id(&workflow.id) {
    return Err(WorkflowFilesError::InvalidId(workflow.id.clone()));
  }
  tokio::fs::create_dir_all(dir)
    .await
    .map_err(|source| WorkflowFilesError::Write {
      path: dir.to_owned(),
      source,
    })?;
  match tokio::fs::create_dir(dir.join(&workflow.id)).await {
    Ok(()) => {}
    Err(source) if source.kind() == ErrorKind::AlreadyExists => {
      return Err(WorkflowFilesError::Exists(workflow.id.clone()));
    }
    Err(source) => {
      return Err(WorkflowFilesError::Write {
        path: dir.join(&workflow.id),
        source,
      });
    }
  }
  write(dir, workflow).await
}

/// Replaces the saved workflow with the same id. Returns whether it was saved.
pub async fn update(
  dir: &Path,
  workflow: &Workflow,
) -> Result<bool, WorkflowFilesError> {
  if !is_valid_id(&workflow.id) {
    return Err(WorkflowFilesError::InvalidId(workflow.id.clone()));
  }
  let workflow_dir = dir.join(&workflow.id);
  if !exists(&workflow_dir.join(WORKFLOW_FILE)).await? {
    return Ok(false);
  }
  write(dir, workflow).await?;
  Ok(true)
}

/// Deletes workflow `id` with its files. Returns whether it was saved.
pub async fn delete(
  dir: &Path,
  id: &str,
) -> Result<bool, WorkflowFilesError> {
  if !is_valid_id(id) {
    return Err(WorkflowFilesError::InvalidId(id.to_owned()));
  }
  let workflow_dir = dir.join(id);
  match tokio::fs::remove_dir_all(&workflow_dir).await {
    Ok(()) => Ok(true),
    Err(source) if source.kind() == ErrorKind::NotFound => Ok(false),
    Err(source) => Err(WorkflowFilesError::Delete {
      path: workflow_dir,
      source,
    }),
  }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowFile {
  name: String,
  nodes: Vec<NodeFile>,
  links: Vec<WorkflowLink>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeFile {
  id: u64,
  #[serde(rename = "type")]
  kind: String,
  #[serde(default)]
  name: Option<String>,
  #[serde(default)]
  fields: serde_json::Map<String, serde_json::Value>,
}

#[derive(serde::Serialize)]
struct WorkflowFileRef<'a> {
  name: &'a str,
  nodes: Vec<NodeFileRef<'a>>,
  links: &'a [WorkflowLink],
}

#[derive(serde::Serialize)]
struct NodeFileRef<'a> {
  id: u64,
  #[serde(rename = "type")]
  kind: &'a str,
  #[serde(skip_serializing_if = "Option::is_none")]
  name: Option<&'a str>,
  #[serde(skip_serializing_if = "serde_json::Map::is_empty")]
  fields: Cow<'a, serde_json::Map<String, serde_json::Value>>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct MetaFile {
  nodes: BTreeMap<u64, NodeLayout>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct NodeLayout {
  x: f64,
  y: f64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  width: Option<f64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  height: Option<f64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  color: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  bgcolor: Option<String>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  collapsed: bool,
}

/// Whether `id` can name a workflow folder: 1 to 64 lowercase ASCII letters, digits or `-`, not
/// starting with `-`, and not a name reserved by the web UI.
pub fn is_valid_id(id: &str) -> bool {
  (1..=64).contains(&id.len())
    && !id.starts_with('-')
    && id != "new"
    && id
      .bytes()
      .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The folder, inside its workflow's folder, that holds the file of a node of type `kind`.
#[must_use]
pub fn text_folder(kind: &str) -> Option<&'static str> {
  text_file(kind).map(|(folder, _)| folder)
}

/// `path` below `root` with its components joined by `/`.
fn text_file(kind: &str) -> Option<(&'static str, &'static str)> {
  TEXT_FILES
    .iter()
    .find(|(file_kind, _, _)| *file_kind == kind)
    .map(|(_, folder, extension)| (*folder, *extension))
}

async fn exists(path: &Path) -> Result<bool, WorkflowFilesError> {
  match tokio::fs::try_exists(path).await {
    Ok(exists) => Ok(exists),
    Err(source) => Err(WorkflowFilesError::Read {
      path: path.to_owned(),
      source,
    }),
  }
}

async fn read(
  dir: &Path,
  id: &str,
) -> Result<Option<Workflow>, WorkflowFilesError> {
  let workflow_dir = dir.join(id);
  let file = workflow_dir.join(WORKFLOW_FILE);
  let contents = match tokio::fs::read(&file).await {
    Ok(contents) => contents,
    Err(source) if source.kind() == ErrorKind::NotFound => return Ok(None),
    Err(source) => {
      return Err(WorkflowFilesError::Read { path: file, source });
    }
  };
  let decoded: WorkflowFile =
    serde_yaml_ng::from_slice(&contents).map_err(|source| WorkflowFilesError::Decode {
      path: file.clone(),
      source,
    })?;
  let meta_path = workflow_dir.join(META_FILE);
  let mut meta = match tokio::fs::read(&meta_path).await {
    Ok(contents) => serde_yaml_ng::from_slice::<MetaFile>(&contents).map_err(|source| {
      WorkflowFilesError::Decode {
        path: meta_path,
        source,
      }
    })?,
    Err(source) if source.kind() == ErrorKind::NotFound => MetaFile {
      nodes: BTreeMap::new(),
    },
    Err(source) => {
      return Err(WorkflowFilesError::Read {
        path: meta_path,
        source,
      });
    }
  };
  let mut nodes = Vec::with_capacity(decoded.nodes.len());
  for node in decoded.nodes {
    let (position, size, color, bgcolor, collapsed) = match meta.nodes.remove(&node.id) {
      Some(layout) => (
        [layout.x, layout.y],
        layout
          .width
          .zip(layout.height)
          .map(|(width, height)| [width, height]),
        layout.color,
        layout.bgcolor,
        layout.collapsed,
      ),
      None => ([0.0, 0.0], None, None, None, false),
    };
    let mut fields = node.fields;
    if let Some((folder, extension)) = text_file(&node.kind) {
      let text_path = workflow_dir
        .join(folder)
        .join(format!("{}.{extension}", node.id));
      match tokio::fs::read_to_string(&text_path).await {
        Ok(text) => {
          fields.insert(TEXT_FIELD.to_owned(), serde_json::Value::String(text));
        }
        Err(source) if source.kind() == ErrorKind::NotFound => {}
        Err(source) => {
          return Err(WorkflowFilesError::Read {
            path: text_path,
            source,
          });
        }
      }
    }
    nodes.push(WorkflowNode {
      id: node.id,
      kind: node.kind,
      name: node.name,
      position,
      size,
      color,
      bgcolor,
      collapsed,
      fields,
    });
  }
  Ok(Some(Workflow {
    id: id.to_owned(),
    name: decoded.name,
    nodes,
    links: decoded.links,
  }))
}

async fn write(
  dir: &Path,
  workflow: &Workflow,
) -> Result<(), WorkflowFilesError> {
  let workflow_dir = dir.join(&workflow.id);
  let mut texts: Vec<(&'static str, u64, String)> = Vec::new();
  let mut nodes = Vec::with_capacity(workflow.nodes.len());
  let mut meta = MetaFile {
    nodes: BTreeMap::new(),
  };
  for node in &workflow.nodes {
    let mut fields = Cow::Borrowed(&node.fields);
    if let Some((folder, _)) = text_file(&node.kind)
      && let Some(serde_json::Value::String(text)) = node.fields.get(TEXT_FIELD)
    {
      texts.push((folder, node.id, text.clone()));
      fields.to_mut().remove(TEXT_FIELD);
    }
    nodes.push(NodeFileRef {
      id: node.id,
      kind: &node.kind,
      name: node.name.as_deref(),
      fields,
    });
    let [x, y] = node.position;
    let [width, height] = node
      .size
      .map_or([None, None], |[width, height]| [Some(width), Some(height)]);
    meta.nodes.insert(
      node.id,
      NodeLayout {
        x,
        y,
        width,
        height,
        color: node.color.clone(),
        bgcolor: node.bgcolor.clone(),
        collapsed: node.collapsed,
      },
    );
  }
  let encoded = serde_yaml_ng::to_string(&WorkflowFileRef {
    name: &workflow.name,
    nodes,
    links: &workflow.links,
  })
  .map_err(WorkflowFilesError::Encode)?;
  atomic_write(&workflow_dir.join(WORKFLOW_FILE), encoded.as_bytes()).await?;
  let encoded = serde_yaml_ng::to_string(&meta).map_err(WorkflowFilesError::Encode)?;
  atomic_write(&workflow_dir.join(META_FILE), encoded.as_bytes()).await?;

  for (_, folder, extension) in TEXT_FILES {
    let folder_dir = workflow_dir.join(folder);
    let mut names = Vec::new();
    for (text_folder, id, text) in &texts {
      if *text_folder != folder {
        continue;
      }
      if names.is_empty() {
        tokio::fs::create_dir_all(&folder_dir)
          .await
          .map_err(|source| WorkflowFilesError::Write {
            path: folder_dir.clone(),
            source,
          })?;
      }
      let name = format!("{id}.{extension}");
      atomic_write(&folder_dir.join(&name), text.as_bytes()).await?;
      names.push(name);
    }
    remove_stale_files(&folder_dir, extension, &names).await?;
  }
  Ok(())
}

async fn atomic_write(
  path: &Path,
  contents: &[u8],
) -> Result<(), WorkflowFilesError> {
  let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
  tokio::fs::write(&temp, contents)
    .await
    .map_err(|source| WorkflowFilesError::Write {
      path: temp.clone(),
      source,
    })?;
  tokio::fs::rename(&temp, path)
    .await
    .map_err(|source| WorkflowFilesError::Write {
      path: path.to_owned(),
      source,
    })
}

async fn remove_stale_files(
  dir: &Path,
  extension: &str,
  names: &[String],
) -> Result<(), WorkflowFilesError> {
  let mut entries = match tokio::fs::read_dir(dir).await {
    Ok(entries) => entries,
    Err(source) if source.kind() == ErrorKind::NotFound => return Ok(()),
    Err(source) => {
      return Err(WorkflowFilesError::Read {
        path: dir.to_owned(),
        source,
      });
    }
  };
  loop {
    let entry = match entries.next_entry().await {
      Ok(Some(entry)) => entry,
      Ok(None) => return Ok(()),
      Err(source) => {
        return Err(WorkflowFilesError::Read {
          path: dir.to_owned(),
          source,
        });
      }
    };
    let Ok(name) = entry.file_name().into_string() else {
      continue;
    };
    let is_stale_candidate = name
      .strip_suffix(extension)
      .and_then(|rest| rest.strip_suffix('.'))
      .is_some_and(|stem| !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()));
    if !is_stale_candidate || names.contains(&name) {
      continue;
    }
    let path = entry.path();
    tokio::fs::remove_file(&path)
      .await
      .map_err(|source| WorkflowFilesError::Delete { path, source })?;
  }
}
