import { useRouteParams } from "@alshdavid/rx";
import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import {
  getEmbed,
  NotFoundError,
  type RunStatus,
  whenVisible,
} from "../api.ts";
import { formatDuration } from "../components/run-steps.tsx";
import { StatusBadge } from "../components/status-badge.tsx";

type Strip = {
  status: RunStatus | "running" | "finalizing";
  title: string;
  meta: string[];
  startedAt: number;
  finishedAt: number | null;
};

/** Status strip for prompt `id`, sized to fill an iframe. */
export function EmbedPromptPage() {
  const { id } = useRouteParams();
  return (
    <EmbedStrip href={`/prompt/${id}`} load={() => loadStrip("prompts", id)} />
  );
}

/** Status strip for workflow run `id`, sized to fill an iframe. */
export function EmbedWorkflowPage() {
  const { id } = useRouteParams();
  return (
    <EmbedStrip
      href={`/workflow-runs/${id}`}
      load={() => loadStrip("workflow-runs", id)}
    />
  );
}

async function loadStrip(
  kind: "prompts" | "workflow-runs",
  id: string,
): Promise<Strip> {
  const embed = await getEmbed(kind, id);
  return {
    status: embed.status === "cancelled" ? "aborted" : embed.status,
    title: embed.title,
    meta: embed.meta.map((meta) => meta ?? ""),
    startedAt: embed.started_at,
    finishedAt: embed.finished_at,
  };
}

/** Polls `load` every 3s until the run settles. */
function EmbedStrip({
  href,
  load,
}: {
  href: string;
  load: () => Promise<Strip>;
}) {
  const [strip, setStrip] = useState<Strip>();
  const [error, setError] = useState<string>();
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    let timer: number | undefined;
    let stopped = false;
    const pollLater = () =>
      (timer = setTimeout(
        () =>
          whenVisible().then(() => {
            if (!stopped) poll();
          }),
        3000,
      ));
    const poll = () =>
      load()
        .then((next) => {
          if (stopped) return;
          setStrip(next);
          setError(undefined);
          if (next.status === "running" || next.status === "finalizing") {
            pollLater();
          }
        })
        .catch((e: Error) => {
          if (stopped) return;
          setError(e instanceof NotFoundError ? "Not found" : e.message);
          if (!(e instanceof NotFoundError)) pollLater();
        });
    poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [href]);

  const running = strip?.status === "running" || strip?.status === "finalizing";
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
