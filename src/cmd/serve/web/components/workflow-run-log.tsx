import { h } from "preact";
import type { WorkflowRun, WorkflowRunLog as LogLine } from "../api.ts";

/** A workflow run's status line and log, each line labelled with the time it was written. */
export function WorkflowRunLog({
  status,
  logs,
}: {
  status: WorkflowRun["status"];
  logs: LogLine[];
}) {
  return (
    <div class="workflow-log">
      <p class="workflow-log-status">Run {status}</p>
      {logs.map((line) => (
        <div key={line.seq} class={`workflow-log-line ${line.level}`}>
          <span class="workflow-log-meta">
            {new Date(line.logged_at).toLocaleTimeString()}
          </span>
          <pre class="workflow-log-value">
            {typeof line.value === "string"
              ? line.value
              : JSON.stringify(line.value, null, 2)}
          </pre>
        </div>
      ))}
    </div>
  );
}
