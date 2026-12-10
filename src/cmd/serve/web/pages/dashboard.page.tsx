import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import {
  cancelPrompt,
  cancelWorkflowRun,
  deletePrompt,
  deleteWorkflowRun,
  listTasks,
  whenVisible,
} from "../api.ts";
import type { PromptFilter, TaskSummary } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SearchIcon, TasksIcon, XIcon } from "../components/icons.tsx";
import { TaskList } from "../components/task-list.tsx";
import type { Task } from "../components/task-list.tsx";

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

/** How many tasks are shown at first, and how many more each "Show more" adds. */
const SHOWN_STEP = 50;

/** `shown` is `undefined` for every task, from `shown=all`, which only the address sets. */
type View = { search: string; shown: number | undefined };

/** The search and how many tasks are shown, from the address, or their defaults. */
function readView(): View {
  const params = new URLSearchParams(location.search);
  const shown = params.get("shown");
  const count = Number.parseInt(shown ?? "", 10);
  return {
    search: params.get("q") ?? "",
    shown: shown === "all" ? undefined : count > 0 ? count : SHOWN_STEP,
  };
}

/** Puts `view` in the address, leaving defaults out. */
function showView(view: View, history: "push" | "replace") {
  const params = new URLSearchParams();
  if (view.search) {
    params.set("q", view.search);
  }
  if (view.shown !== SHOWN_STEP) {
    params.set("shown", view.shown === undefined ? "all" : String(view.shown));
  }
  const query = params.toString();
  navigation.navigate(query ? `/?${query}` : "/", { history });
}

function toTask(task: TaskSummary): Task {
  return {
    id: task.id,
    href:
      task.kind === "workflow_run"
        ? `/workflow-runs/${task.id}`
        : `/prompt/${task.id}`,
    title: task.title ?? "Workflow run",
    state: task.status,
    startedAt: task.started_at,
    duration:
      task.finished_at === null
        ? undefined
        : task.finished_at - task.started_at,
    children: task.children.map(toTask),
  };
}

export function DashboardPage() {
  const { search: initialSearch, shown } = readView();
  const [list, setList] = useState<{ tasks: TaskSummary[]; total: number }>();
  const [error, setError] = useState<string>();
  const [search, setSearch] = useState(initialSearch);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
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
        const loaded = await listTasks(filter!, shown, 0);
        if (stopped) {
          return;
        }
        setList(loaded);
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
  }, [filterKey, shown]);

  function changeSearch(value: string) {
    setSearch(value);
    showView(
      { search: value, shown: shown === undefined ? undefined : SHOWN_STEP },
      "replace",
    );
  }

  const tasks = filter && list ? list.tasks.map(toTask) : undefined;
  const chosen =
    filter && list ? list.tasks.filter((task) => selected.has(task.id)) : [];
  const running = chosen.filter(
    (task) => task.status === "running" || task.status === "finalizing",
  );

  function select(id: string, checked: boolean) {
    const next = new Set(selected);
    if (checked) {
      next.add(id);
    } else {
      next.delete(id);
    }
    setSelected(next);
  }

  /** Runs `action` on each of `targets`, then reports the ones that failed. Returns the ids that
   * succeeded. */
  async function runOnEach(
    targets: TaskSummary[],
    action: (task: TaskSummary) => Promise<void>,
  ): Promise<Set<string>> {
    setBusy(true);
    const results = await Promise.allSettled(targets.map(action));
    setBusy(false);
    const done = new Set<string>();
    const failures: string[] = [];
    results.forEach((result, i) => {
      if (result.status === "fulfilled") {
        done.add(targets[i].id);
      } else {
        failures.push((result.reason as Error).message);
      }
    });
    setError(
      failures.length > 0
        ? `${failures.length} of ${targets.length} failed: ${failures[0]}`
        : undefined,
    );
    return done;
  }

  async function stopSelected() {
    await runOnEach(running, (task) =>
      task.kind === "workflow_run"
        ? cancelWorkflowRun(task.id)
        : cancelPrompt(task.id),
    );
  }

  async function deleteSelected() {
    const count = chosen.length;
    if (!confirm(`Delete ${count} ${count === 1 ? "task" : "tasks"}?`)) {
      return;
    }
    const deleted = await runOnEach(chosen, (task) =>
      task.kind === "workflow_run"
        ? deleteWorkflowRun(task.id)
        : deletePrompt(task.id),
    );
    setSelected(new Set([...selected].filter((id) => !deleted.has(id))));
    setList(
      list && {
        tasks: list.tasks.filter((task) => !deleted.has(task.id)),
        total: list.total - deleted.size,
      },
    );
  }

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
              onInput={(e) => changeSearch(e.currentTarget.value)}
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
        {tasks && (
          <TaskList tasks={tasks} selected={selected} onSelect={select} />
        )}
        {tasks && list && shown !== undefined && list.total > shown && (
          <button
            class="button dashboard-show-more"
            onClick={() =>
              showView({ search, shown: shown + SHOWN_STEP }, "push")
            }
          >
            Show more
          </button>
        )}
        {chosen.length > 0 && (
          <div class="bulk-actions write-only" role="toolbar">
            <span class="bulk-actions-count">{chosen.length} selected</span>
            <button
              disabled={busy || running.length === 0}
              onClick={stopSelected}
            >
              Stop{running.length > 0 && ` ${running.length}`}
            </button>
            <button class="danger" disabled={busy} onClick={deleteSelected}>
              Delete
            </button>
            <button
              aria-label="Clear selection"
              title="Clear selection"
              onClick={() => setSelected(new Set())}
            >
              <XIcon />
            </button>
          </div>
        )}
      </div>
    </AppLayout>
  );
}
