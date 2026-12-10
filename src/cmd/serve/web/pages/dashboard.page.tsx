import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { listTasks, whenVisible } from "../api.ts";
import type { PromptFilter, TaskSummary } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { SearchIcon, TasksIcon } from "../components/icons.tsx";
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
        {tasks && <TaskList tasks={tasks} />}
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
      </div>
    </AppLayout>
  );
}
