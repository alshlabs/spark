import { h } from "preact";
import { useState } from "preact/hooks";
import type { RunStatus } from "../api.ts";
import { formatDuration } from "./run-steps.tsx";

/** Where a task is: waiting, running, or how it ended. */
export type TaskState = "todo" | "running" | "finalizing" | RunStatus;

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

/** Tasks one per row, each with a dot showing its state, linking to its run. Top-level rows have a
 * checkbox, checked when their id is in `selected`. While any is checked, clicking a row toggles
 * its checkbox instead of opening its run. */
export function TaskList({
  tasks,
  selected,
  onSelect,
}: {
  tasks: Task[];
  selected: Set<string>;
  onSelect: (id: string, checked: boolean) => void;
}) {
  if (tasks.length === 0) {
    return <p class="task-list-empty">No tasks</p>;
  }
  const selecting = tasks.some((task) => selected.has(task.id));
  return (
    <ul class="task-list">
      {tasks.map((task) => (
        <TaskItem
          key={task.id}
          task={task}
          checked={selected.has(task.id)}
          selecting={selecting}
          onSelect={onSelect}
        />
      ))}
    </ul>
  );
}

/** A task's row, with a toggle on it that shows the tasks it spawned beneath it. They are shown
 * while it runs, until toggled. */
function TaskItem({
  task,
  checked,
  selecting,
  onSelect,
}: {
  task: Task;
  checked: boolean;
  selecting: boolean;
  onSelect: (id: string, checked: boolean) => void;
}) {
  const [toggled, setOpen] = useState<boolean>();
  const open =
    toggled ?? (task.state === "running" || task.state === "finalizing");
  const children = task.children ?? [];
  return (
    <li>
      <div class={checked ? "task-line selected" : "task-line"}>
        <label class="task-check write-only">
          <input
            type="checkbox"
            aria-label={`Select ${task.title}`}
            checked={checked}
            onChange={(e) => onSelect(task.id, e.currentTarget.checked)}
          />
        </label>
        <TaskRow
          task={task}
          onClick={
            selecting
              ? (e) => {
                  e.preventDefault();
                  onSelect(task.id, !checked);
                }
              : undefined
          }
        />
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
              <TaskRow
                task={child}
                onClick={selecting ? (e) => e.preventDefault() : undefined}
              />
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

function TaskRow({
  task,
  onClick,
}: {
  task: Task;
  onClick?: (e: MouseEvent) => void;
}) {
  return (
    <a class="task-row" href={task.href} onClick={onClick}>
      <span class={`task-dot ${task.state}`} title={task.state} />
      <span class="task-title">{task.title}</span>
      <span class="task-time" title={new Date(task.startedAt).toLocaleString()}>
        {new Date(task.startedAt).toLocaleString(undefined, TIME_FORMAT)}
      </span>
      {task.duration !== undefined && (
        <span class="task-duration">{formatDuration(task.duration)}</span>
      )}
    </a>
  );
}
