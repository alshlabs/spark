import { h } from "preact";
import { useState } from "preact/hooks";
import type { RunStatus } from "../api.ts";
import { formatDuration } from "./run-steps.tsx";

/** Where a task is: waiting, running, or how it ended. */
export type TaskState = "todo" | "running" | RunStatus;

export type Task = {
  id: string;
  /** Where the row links to. */
  href: string;
  title: string;
  state: TaskState;
  /** Milliseconds since the epoch. */
  startedAt: number;
  /** How long a settled run took, in milliseconds. */
  duration?: number;
  /** Tasks spawned by this one, shown beneath it. */
  children?: Task[];
};

const TIME_FORMAT: Intl.DateTimeFormatOptions = {
  month: "short",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
};

/** Tasks one per row, each with a dot showing its state, linking to its run. */
export function TaskList({ tasks }: { tasks: Task[] }) {
  if (tasks.length === 0) {
    return <p class="task-list-empty">No tasks</p>;
  }
  return (
    <ul class="task-list">
      {tasks.map((task) => (
        <TaskItem key={task.id} task={task} />
      ))}
    </ul>
  );
}

/** A task's row, with a toggle on it that shows the tasks it spawned beneath it. They are shown
 * while it runs, until toggled. */
function TaskItem({ task }: { task: Task }) {
  const [toggled, setOpen] = useState<boolean>();
  const open = toggled ?? task.state === "running";
  const children = task.children ?? [];
  return (
    <li>
      <div class="task-line">
        <TaskRow task={task} />
        {children.length > 0 && (
          <button
            class="task-toggle"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? "▾" : "▸"} {children.length}{" "}
            {children.length === 1 ? "subtask" : "subtasks"}
          </button>
        )}
      </div>
      {open && (
        <ul class="task-children">
          {children.map((child) => (
            <li key={child.id}>
              <TaskRow task={child} />
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

function TaskRow({ task }: { task: Task }) {
  return (
    <a class="task-row" href={task.href}>
      <span class={`task-dot ${task.state}`} title={task.state} />
      <span class="task-time" title={new Date(task.startedAt).toLocaleString()}>
        {new Date(task.startedAt).toLocaleString(undefined, TIME_FORMAT)}
      </span>
      <span class="task-title">{task.title}</span>
      {task.duration !== undefined && (
        <span class="task-duration">{formatDuration(task.duration)}</span>
      )}
    </a>
  );
}
