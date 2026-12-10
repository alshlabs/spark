import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { listPrompts, listWorkflowRuns, whenVisible } from "../api.ts";
import type { PromptFilter, PromptList, WorkflowRunSummary } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SearchIcon, TasksIcon } from "../components/icons.tsx";
import { TaskList } from "../components/task-list.tsx";
import type { Task, TaskState } from "../components/task-list.tsx";

const POLL_INTERVAL_MS = 3000;

const STATUSES: PromptFilter["statuses"] = [
  "running",
  "completed",
  "failed",
  "aborted",
];

/** The `status:<status>` and `meta:<key>=<value>` terms of `search`, or `undefined` if a term is
 * neither. */
function parseSearch(search: string): PromptFilter | undefined {
  const filter: PromptFilter = { statuses: [], metadata: [] };
  for (const term of search.split(/\s+/).filter(Boolean)) {
    const status = STATUSES.find((status) => term === `status:${status}`);
    if (status) {
      filter.statuses.push(status);
      continue;
    }
    if (!term.startsWith("meta:")) {
      return undefined;
    }
    const pair = term.slice("meta:".length);
    const separator = pair.indexOf("=");
    if (separator < 1) {
      return undefined;
    }
    filter.metadata.push([pair.slice(0, separator), pair.slice(separator + 1)]);
  }
  return filter;
}

/** A workflow run's status as a task state; a cancelled run shows as aborted. */
function workflowRunState(status: WorkflowRunSummary["status"]): TaskState {
  return status === "cancelled" ? "aborted" : status;
}

function matchesFilter(run: WorkflowRunSummary, filter: PromptFilter): boolean {
  if (filter.metadata.length > 0) {
    return false;
  }
  if (filter.statuses.length === 0) {
    return true;
  }
  return filter.statuses.some(
    (status) => status === workflowRunState(run.status),
  );
}

/** Nests each prompt under the listed workflow run that spawned it, oldest first; the rest are
 * listed alongside the runs, most recently started first. */
function groupTasks(
  runs: Task[],
  prompts: [Task, string | undefined][],
): Task[] {
  const runsById = new Map(runs.map((run) => [run.id, run]));
  const tasks = [...runs];
  for (const [prompt, runId] of prompts) {
    const run = runId === undefined ? undefined : runsById.get(runId);
    if (run?.children) {
      run.children.push(prompt);
    } else {
      tasks.push(prompt);
    }
  }
  for (const run of runs) {
    run.children?.sort((a, b) => a.startedAt - b.startedAt);
  }
  return tasks.sort((a, b) => b.startedAt - a.startedAt);
}

export function DashboardPage() {
  const [list, setList] = useState<PromptList>();
  const [workflowRuns, setWorkflowRuns] = useState<WorkflowRunSummary[]>();
  const [error, setError] = useState<string>();
  const [search, setSearch] = useState("");
  const filter = parseSearch(search);
  const filterKey = JSON.stringify(filter);

  useEffect(() => {
    if (!filter) {
      return;
    }
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    async function poll() {
      try {
        const [loaded, runs] = await Promise.all([
          listPrompts(filter),
          listWorkflowRuns(),
        ]);
        if (stopped) {
          return;
        }
        setList(loaded);
        setWorkflowRuns(runs);
        setError(undefined);
      } catch (e) {
        if (stopped) {
          return;
        }
        setError((e as Error).message);
      }
      if (!stopped) {
        timer = setTimeout(
          () =>
            whenVisible().then(() => {
              if (!stopped) poll();
            }),
          POLL_INTERVAL_MS,
        );
      }
    }
    poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [filterKey]);

  const tasks =
    filter && list && workflowRuns
      ? groupTasks(
          workflowRuns
            .filter((run) => matchesFilter(run, filter))
            .map((run): Task => ({
              id: run.id,
              href: `/workflow-runs/${run.id}`,
              title: run.workflow_name ?? "Workflow run",
              state: workflowRunState(run.status),
              startedAt: run.started_at,
              duration:
                run.finished_at === null
                  ? undefined
                  : run.finished_at - run.started_at,
              children: [],
            })),
          [
            ...list.running.map((p): [Task, string | undefined] => [
              {
                id: p.id,
                href: `/prompt/${p.id}`,
                title: p.title ?? p.prompt,
                state: "running",
                startedAt: p.started_at,
              },
              p.metadata?.workflow_run_id,
            ]),
            ...list.prompts.map((p): [Task, string | undefined] => [
              {
                id: p.id,
                href: `/prompt/${p.id}`,
                title: p.title ?? p.prompt,
                state: p.status,
                startedAt: p.started_at,
                duration: p.finished_at - p.started_at,
              },
              p.metadata?.workflow_run_id,
            ]),
          ],
        )
      : undefined;

  return (
    <AppLayout>
      <PageHeader icon={<TasksIcon />} title="Tasks">
        <div class="page-header-actions">
          <label class="dashboard-search">
            <SearchIcon />
            <input
              type="search"
              aria-label="Search tasks"
              placeholder="status:running meta:key=value"
              value={search}
              onInput={(e) => setSearch(e.currentTarget.value)}
            />
          </label>
          <a class="button" href="/new">
            Create
          </a>
        </div>
      </PageHeader>
      <div class="page-dashboard">
        {error && <p class="banner error">{error}</p>}
        {!filter && (
          <p class="dashboard-search-hint">
            Search with status:running, status:completed, status:failed,
            status:aborted and meta:key=value, separated by spaces.
          </p>
        )}
        {tasks && <TaskList tasks={tasks} />}
      </div>
    </AppLayout>
  );
}
