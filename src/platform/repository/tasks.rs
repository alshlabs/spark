use std::collections::HashMap;
use std::collections::HashSet;

use sqlx::Any;
use sqlx::AnyPool;
use sqlx::AssertSqlSafe;
use sqlx::Row;
use sqlx::any::AnyArguments;
use sqlx::any::AnyRow;

use super::RepositoryError;
use crate::platform::prompt_stream::RunningPrompt;

/// How a task stands. A cancelled workflow run is `Aborted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
  Running,
  /// A workflow run whose hooks are running. A filter for `Running` also matches it.
  Finalizing,
  Completed,
  Failed,
  Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
  WorkflowRun,
  Prompt,
}

/// A workflow run or a prompt. Times are milliseconds since the Unix epoch.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Task {
  pub id: String,
  pub kind: TaskKind,
  /// For a workflow run, its title if set, else the workflow's name if recorded; for a prompt, the
  /// title, or else the prompt.
  pub title: Option<String>,
  pub status: TaskStatus,
  pub started_at: i64,
  /// `None` while it runs.
  pub finished_at: Option<i64>,
  /// For a workflow run, the prompts whose `workflow_run_id` metadata names it, oldest first.
  pub children: Vec<Task>,
}

/// Which top-level tasks [`list_tasks`] lists. Children are never filtered.
pub struct TaskFilter<'a> {
  /// Any of these; empty for any status.
  pub statuses: &'a [TaskStatus],
  /// Every one of these metadata key/value pairs. Only prompts have metadata.
  pub metadata: &'a [(&'a str, &'a str)],
}

/// A page of top-level tasks, and how many match the filter in all.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct TaskPage {
  pub tasks: Vec<Task>,
  pub total: u64,
}

/// Workflow runs, and prompts whose `workflow_run_id` metadata names no saved workflow run.
const TOP_LEVEL: &str = "WITH top AS (
    SELECT id, 1 AS workflow_run, COALESCE(title, workflow_name) AS title,
      CASE status WHEN 'cancelled' THEN 'aborted' ELSE status END AS status,
      started_at, finished_at
    FROM workflow_runs
    UNION ALL
    SELECT id, 0, COALESCE(title, prompt), status, started_at, finished_at
    FROM prompt_runs
    WHERE NOT EXISTS (
      SELECT 1 FROM prompt_run_metadata
      JOIN workflow_runs ON workflow_runs.id = prompt_run_metadata.value
      WHERE prompt_run_metadata.prompt_run_id = prompt_runs.id
        AND prompt_run_metadata.key = 'workflow_run_id'
    )
  ) ";

/// SQL with numbered placeholders and the text bound to them. `sqlx::QueryBuilder` writes `?` for
/// an `AnyPool`, which Postgres does not accept.
struct Sql<'a> {
  text: String,
  bound: Vec<&'a str>,
}

impl<'a> Sql<'a> {
  fn new(text: impl Into<String>) -> Self {
    Self {
      text: text.into(),
      bound: Vec::new(),
    }
  }

  fn push(
    &mut self,
    text: &str,
  ) -> &mut Self {
    self.text.push_str(text);
    self
  }

  fn push_bind(
    &mut self,
    value: &'a str,
  ) -> &mut Self {
    self.bound.push(value);
    self.text.push('$');
    self.text.push_str(&self.bound.len().to_string());
    self
  }

  /// Pushes `(` the values `)`, for `IN`.
  fn push_list<'b: 'a>(
    &mut self,
    values: impl IntoIterator<Item = &'b str>,
  ) -> &mut Self {
    let mut separator = "(";
    for value in values {
      self.push(separator).push_bind(value);
      separator = ", ";
    }
    self.push(")")
  }

  fn query(self) -> sqlx::query::Query<'a, Any, AnyArguments> {
    let mut query = sqlx::query(AssertSqlSafe(self.text));
    for value in self.bound {
      query = query.bind(value);
    }
    query
  }
}

/// Top-level tasks matching `filter`, most recently started first, skipping `offset` and then
/// taking `limit`, or all of the rest if `None`. The `running` prompts are listed with the saved
/// ones, except those already saved, as a prompt is saved just before it stops running.
pub async fn list_tasks(
  pool: &AnyPool,
  filter: &TaskFilter<'_>,
  running: Vec<RunningPrompt>,
  limit: Option<u64>,
  offset: u64,
) -> Result<TaskPage, RepositoryError> {
  let prompt_ids: Vec<&str> = running.iter().map(|prompt| prompt.id.as_str()).collect();
  let saved_ids = existing_ids(pool, "prompt_runs", &prompt_ids).await?;
  let parent_ids: Vec<&str> = running.iter().filter_map(workflow_run_id).collect();
  let parent_ids = existing_ids(pool, "workflow_runs", &parent_ids).await?;

  let mut running_top = Vec::new();
  let mut running_children: HashMap<String, Vec<Task>> = HashMap::new();
  for prompt in running {
    if saved_ids.contains(&prompt.id) {
      continue;
    }
    if let Some(parent) = workflow_run_id(&prompt).filter(|id| parent_ids.contains(*id)) {
      let parent = parent.to_owned();
      running_children
        .entry(parent)
        .or_default()
        .push(running_task(prompt));
    } else if matches(filter, &prompt) {
      running_top.push(running_task(prompt));
    }
  }

  let mut count = Sql::new(TOP_LEVEL);
  count.push("SELECT COUNT(*) FROM top ");
  push_filter(&mut count, filter);
  let saved_total: i64 = count
    .query()
    .fetch_one(pool)
    .await
    .and_then(|row| row.try_get(0))
    .map_err(RepositoryError::ListTasks)?;
  let saved_total = u64::try_from(saved_total).map_err(RepositoryError::CountTasks)?;
  let running_total = u64::try_from(running_top.len()).map_err(RepositoryError::CountTasks)?;
  let total = saved_total.saturating_add(running_total);

  // The first `offset + limit` of the saved tasks hold every saved task the page can show.
  let saved_limit = limit
    .and_then(|limit| limit.checked_add(offset))
    .and_then(|limit| i64::try_from(limit).ok())
    .unwrap_or(i64::MAX);
  let mut select = Sql::new(TOP_LEVEL);
  select.push("SELECT id, workflow_run, title, status, started_at, finished_at FROM top ");
  push_filter(&mut select, filter);
  select
    .push(" ORDER BY started_at DESC, id LIMIT ")
    .push(&saved_limit.to_string());
  let rows = select
    .query()
    .fetch_all(pool)
    .await
    .map_err(RepositoryError::ListTasks)?;
  let mut tasks = Vec::with_capacity(rows.len());
  for row in &rows {
    tasks.push(task_from_row(row)?);
  }
  tasks.extend(running_top);
  tasks.sort_by(|a, b| {
    b.started_at
      .cmp(&a.started_at)
      .then_with(|| a.id.cmp(&b.id))
  });
  let offset = usize::try_from(offset).unwrap_or(usize::MAX);
  let limit = limit.map_or(usize::MAX, |limit| {
    usize::try_from(limit).unwrap_or(usize::MAX)
  });
  let mut tasks: Vec<Task> = tasks.into_iter().skip(offset).take(limit).collect();

  let mut children = saved_children(pool, &tasks).await?;
  for (parent, running) in running_children {
    children.entry(parent).or_default().extend(running);
  }
  for task in &mut tasks {
    if let Some(mut found) = children.remove(&task.id) {
      found.sort_by(|a, b| {
        a.started_at
          .cmp(&b.started_at)
          .then_with(|| a.id.cmp(&b.id))
      });
      task.children = found;
    }
  }
  Ok(TaskPage { tasks, total })
}

/// The saved prompts started by the workflow runs among `tasks`, by workflow run id.
async fn saved_children(
  pool: &AnyPool,
  tasks: &[Task],
) -> Result<HashMap<String, Vec<Task>>, RepositoryError> {
  let mut children: HashMap<String, Vec<Task>> = HashMap::new();
  if !tasks.iter().any(|task| task.kind == TaskKind::WorkflowRun) {
    return Ok(children);
  }
  let mut query = Sql::new(
    "SELECT id, 0 AS workflow_run, COALESCE(title, prompt) AS title, status, started_at,
      finished_at, prompt_run_metadata.value AS parent
    FROM prompt_run_metadata JOIN prompt_runs ON prompt_runs.id = prompt_run_metadata.prompt_run_id
    WHERE prompt_run_metadata.key = 'workflow_run_id' AND prompt_run_metadata.value IN ",
  );
  query.push_list(
    tasks
      .iter()
      .filter(|task| task.kind == TaskKind::WorkflowRun)
      .map(|task| task.id.as_str()),
  );
  let rows = query
    .query()
    .fetch_all(pool)
    .await
    .map_err(RepositoryError::ListTasks)?;
  for row in &rows {
    let parent: String = row.try_get("parent").map_err(RepositoryError::ListTasks)?;
    children
      .entry(parent)
      .or_default()
      .push(task_from_row(row)?);
  }
  Ok(children)
}

/// Those of `ids` saved in `table`.
async fn existing_ids(
  pool: &AnyPool,
  table: &'static str,
  ids: &[&str],
) -> Result<HashSet<String>, RepositoryError> {
  if ids.is_empty() {
    return Ok(HashSet::new());
  }
  let mut query = Sql::new(format!("SELECT id FROM {table} WHERE id IN "));
  query.push_list(ids.iter().copied());
  let rows = query
    .query()
    .fetch_all(pool)
    .await
    .map_err(RepositoryError::ListTasks)?;
  rows
    .iter()
    .map(|row| row.try_get("id").map_err(RepositoryError::ListTasks))
    .collect()
}

fn push_filter<'a>(
  query: &mut Sql<'a>,
  filter: &TaskFilter<'a>,
) {
  query.push("WHERE 1 = 1");
  if !filter.statuses.is_empty() {
    let finalizing = filter
      .statuses
      .contains(&TaskStatus::Running)
      .then_some(TaskStatus::Finalizing);
    query.push(" AND status IN ").push_list(
      filter
        .statuses
        .iter()
        .copied()
        .chain(finalizing)
        .map(status_as_str),
    );
  }
  for (key, value) in filter.metadata {
    query
      .push(
        " AND EXISTS (SELECT 1 FROM prompt_run_metadata WHERE prompt_run_id = top.id AND key = ",
      )
      .push_bind(key)
      .push(" AND value = ")
      .push_bind(value)
      .push(")");
  }
}

fn workflow_run_id(prompt: &RunningPrompt) -> Option<&str> {
  prompt
    .metadata
    .as_ref()?
    .get("workflow_run_id")
    .map(String::as_str)
}

fn matches(
  filter: &TaskFilter<'_>,
  prompt: &RunningPrompt,
) -> bool {
  (filter.statuses.is_empty() || filter.statuses.contains(&TaskStatus::Running))
    && filter.metadata.iter().all(|(key, value)| {
      prompt
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get(*key))
        .is_some_and(|found| found == value)
    })
}

fn running_task(prompt: RunningPrompt) -> Task {
  Task {
    id: prompt.id,
    kind: TaskKind::Prompt,
    title: Some(prompt.title.unwrap_or(prompt.prompt)),
    status: TaskStatus::Running,
    started_at: prompt.started_at,
    finished_at: None,
    children: Vec::new(),
  }
}

fn task_from_row(row: &AnyRow) -> Result<Task, RepositoryError> {
  let id: String = row.try_get("id").map_err(RepositoryError::ListTasks)?;
  let status: String = row.try_get("status").map_err(RepositoryError::ListTasks)?;
  let status = match status.as_str() {
    "running" => TaskStatus::Running,
    "finalizing" => TaskStatus::Finalizing,
    "completed" => TaskStatus::Completed,
    "failed" => TaskStatus::Failed,
    "aborted" => TaskStatus::Aborted,
    _ => return Err(RepositoryError::UnknownTaskStatus { id, status }),
  };
  let workflow_run: i64 = row
    .try_get("workflow_run")
    .map_err(RepositoryError::ListTasks)?;
  Ok(Task {
    id,
    kind: if workflow_run != 0 {
      TaskKind::WorkflowRun
    } else {
      TaskKind::Prompt
    },
    title: row.try_get("title").map_err(RepositoryError::ListTasks)?,
    status,
    started_at: row
      .try_get("started_at")
      .map_err(RepositoryError::ListTasks)?,
    finished_at: row
      .try_get("finished_at")
      .map_err(RepositoryError::ListTasks)?,
    children: Vec::new(),
  })
}

fn status_as_str(status: TaskStatus) -> &'static str {
  match status {
    TaskStatus::Running => "running",
    TaskStatus::Finalizing => "finalizing",
    TaskStatus::Completed => "completed",
    TaskStatus::Failed => "failed",
    TaskStatus::Aborted => "aborted",
  }
}
