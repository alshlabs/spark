import { useRouteParams } from "@alshdavid/rx";
import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import {
  getWorkflowRun,
  listPrompts,
  NotFoundError,
  type RunStatus,
} from "../api.ts";
import { formatDuration } from "../components/run-steps.tsx";
import { StatusBadge } from "../components/status-badge.tsx";

type Strip = {
  status: RunStatus | "running";
  title: string;
  meta: string[];
  startedAt: number;
  finishedAt: number | null;
};

/** Status strip for prompt `id`, sized to fill an iframe. */
export function EmbedPromptPage() {
  const { id } = useRouteParams();
  return (
    <EmbedStrip
      href={`/prompt/${id}`}
      load={async () => {
        const list = await listPrompts();
        const done = list.prompts.find((p) => p.id === id);
        const prompt = done ?? list.running.find((p) => p.id === id);
        if (!prompt) {
          return undefined;
        }
        return {
          status: done ? done.status : "running",
          title: prompt.title ?? prompt.prompt,
          meta: [prompt.harness, prompt.model ?? ""],
          startedAt: prompt.started_at,
          finishedAt: done ? done.finished_at : null,
        };
      }}
    />
  );
}

/** Status strip for workflow run `id`, sized to fill an iframe. */
export function EmbedWorkflowPage() {
  const { id } = useRouteParams();
  return (
    <EmbedStrip
      href={`/workflow-runs/${id}`}
      load={async () => {
        const run = await getWorkflowRun(id, Number.MAX_SAFE_INTEGER);
        return {
          status: run.status === "cancelled" ? "aborted" : run.status,
          title: run.workflow_name ?? "Workflow",
          meta:
            run.status === "running"
              ? [`${run.running_nodes.length} running`]
              : [],
          startedAt: run.started_at,
          finishedAt: run.finished_at,
        };
      }}
    />
  );
}

/** Polls `load` every 3s until the run settles. `undefined` means the run does not exist. */
function EmbedStrip({
  href,
  load,
}: {
  href: string;
  load: () => Promise<Strip | undefined>;
}) {
  const [strip, setStrip] = useState<Strip>();
  const [error, setError] = useState<string>();
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    let timer: number | undefined;
    let stopped = false;
    const poll = () =>
      load()
        .then((next) => {
          if (stopped) return;
          if (!next) {
            setError("Not found");
            return;
          }
          setStrip(next);
          setError(undefined);
          if (next.status === "running") timer = setTimeout(poll, 3000);
        })
        .catch((e: Error) => {
          if (stopped) return;
          setError(e instanceof NotFoundError ? "Not found" : e.message);
          if (!(e instanceof NotFoundError)) timer = setTimeout(poll, 3000);
        });
    poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [href]);

  const running = strip?.status === "running";
  useEffect(() => {
    if (!running) return;
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  }, [running]);

  return (
    <div class="embed">
      {strip && <StatusBadge status={strip.status} />}
      <span class="embed-title">{strip?.title ?? error ?? "Loading…"}</span>
      {strip && (
        <span class="embed-meta">
          {[
            ...strip.meta,
            formatDuration((strip.finishedAt ?? now) - strip.startedAt),
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
      )}
      <a class="button embed-open" href={href} target="_blank" rel="noopener">
        Open
      </a>
    </div>
  );
}
