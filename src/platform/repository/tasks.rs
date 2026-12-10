use std::collections::HashMap;
use std::collections::HashSet;

use sqlx::QueryBuilder;
use sqlx::Row;
use sqlx::Sqlite;
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteRow;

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
      started_at, finished_at, NULL AS metadata
    FROM workflow_runs
    UNION ALL
    SELECT id, 0, COALESCE(title, prompt), status, started_at, finished_at, metadata
    FROM prompt_runs
    WHERE NOT EXISTS (
      SELECT 1 FROM workflow_runs
      WHERE workflow_runs.id = json_extract(prompt_runs.metadata, '$.workflow_run_id')
    )
  ) ";

/// Top-level tasks matching `filter`, most recently started first, skipping `offset` and then
/// taking `limit`, or all of the rest if `None`. The `running` prompts are listed with the saved
/// ones, except those already saved, as a prompt is saved just before it stops running.
pub async fn list_tasks(
  pool: &SqlitePool,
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

  let mut count = QueryBuilder::<Sqlite>::new(TOP_LEVEL);
  count.push("SELECT COUNT(*) FROM top ");
  push_filter(&mut count, filter);
  let saved_total: i64 = count
    .build_query_scalar()
    .fetch_one(pool)
    .await
    .map_err(RepositoryError::ListTasks)?;
  let saved_total = u64::try_from(saved_total).map_err(RepositoryError::CountTasks)?;
  let running_total = u64::try_from(running_top.len()).map_err(RepositoryError::CountTasks)?;
  let total = saved_total.saturating_add(running_total);

  // The first `offset + limit` of the saved tasks hold every saved task the page can show.
  let saved_limit = limit
    .and_then(|limit| limit.checked_add(offset))
    .map_or(-1, |limit| i64::try_from(limit).unwrap_or(i64::MAX));
  let mut select = QueryBuilder::<Sqlite>::new(TOP_LEVEL);
  select.push("SELECT id, workflow_run, title, status, started_at, finished_at FROM top ");
  push_filter(&mut select, filter);
  select
    .push(" ORDER BY started_at DESC, id LIMIT ")
    .push_bind(saved_limit);
  let rows = select
    .build()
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
  pool: &SqlitePool,
  tasks: &[Task],
) -> Result<HashMap<String, Vec<Task>>, RepositoryError> {
  let mut children: HashMap<String, Vec<Task>> = HashMap::new();
  if !tasks.iter().any(|task| task.kind == TaskKind::WorkflowRun) {
    return Ok(children);
  }
  let mut query = QueryBuilder::<Sqlite>::new(
    "SELECT id, 0 AS workflow_run, COALESCE(title, prompt) AS title, status, started_at,
      finished_at, json_extract(metadata, '$.workflow_run_id') AS parent
    FROM prompt_runs
    WHERE json_extract(metadata, '$.workflow_run_id') IN (",
  );
  let mut ids = query.separated(", ");
  for task in tasks {
    if task.kind == TaskKind::WorkflowRun {
      ids.push_bind(task.id.as_str());
    }
  }
  query.push(")");
  let rows = query
    .build()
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
  pool: &SqlitePool,
  table: &'static str,
  ids: &[&str],
) -> Result<HashSet<String>, RepositoryError> {
  if ids.is_empty() {
    return Ok(HashSet::new());
  }
  let mut query = QueryBuilder::<Sqlite>::new(format!("SELECT id FROM {table} WHERE id IN ("));
  let mut separated = query.separated(", ");
  for id in ids {
    separated.push_bind(*id);
  }
  query.push(")");
  let found: Vec<String> = query
    .build_query_scalar()
    .fetch_all(pool)
    .await
    .map_err(RepositoryError::ListTasks)?;
  Ok(found.into_iter().collect())
}

fn push_filter(
  query: &mut QueryBuilder<Sqlite>,
  filter: &TaskFilter<'_>,
) {
  query.push("WHERE 1 = 1");
  if !filter.statuses.is_empty() {
    query.push(" AND status IN (");
    let mut statuses = query.separated(", ");
    for status in filter.statuses {
      statuses.push_bind(status_as_str(*status));
      if *status == TaskStatus::Running {
        statuses.push_bind(status_as_str(TaskStatus::Finalizing));
      }
    }
    query.push(")");
  }
  for (key, value) in filter.metadata {
    query
      .push(" AND EXISTS (SELECT 1 FROM json_each(top.metadata) WHERE json_each.key = ")
      .push_bind(*key)
      .push(" AND json_each.value = ")
      .push_bind(*value)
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

fn task_from_row(row: &SqliteRow) -> Result<Task, RepositoryError> {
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
  let workflow_run: bool = row
    .try_get("workflow_run")
    .map_err(RepositoryError::ListTasks)?;
  Ok(Task {
    id,
    kind: if workflow_run {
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
