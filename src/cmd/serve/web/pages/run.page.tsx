import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { useRouteParams } from "@alshdavid/rx";
import {
  cancelPrompt,
  deletePrompt,
  listPrompts,
  NotFoundError,
  getWorkflowRun,
  streamPromptEvents,
} from "../api.ts";
import type {
  PromptSummary,
  RecordedEvent,
  RunningPrompt,
  RunStatus,
} from "../api.ts";
import { AppLayout } from "../components/app-layout.tsx";
import {
  DownloadIcon,
  FilterIcon,
  SearchIcon,
  TerminalIcon,
} from "../components/icons.tsx";
import { formatDuration, StepList } from "../components/run-steps.tsx";
import type { Step, StepKind } from "../components/run-steps.tsx";
import { RunTimeline } from "../components/run-timeline.tsx";
import type { Span } from "../components/run-timeline.tsx";
import { StatusBadge } from "../components/status-badge.tsx";

export function RunPage() {
  const { id } = useRouteParams();
  return (
    <AppLayout>
      <RunView key={id} id={id} />
    </AppLayout>
  );
}

function addEvent(
  events: RecordedEvent[],
  event: RecordedEvent,
): RecordedEvent[] {
  const last = events.at(-1);
  if (event.type === "thinking_delta" && last?.type === "thinking_delta") {
    return [...events.slice(0, -1), { ...last, text: last.text + event.text }];
  }
  return [...events, event];
}

function toolSummary(input: unknown): string {
  const fields =
    input !== null && typeof input === "object"
      ? (input as Record<string, unknown>)
      : {};
  const text =
    fields.description ??
    Object.values(fields).find((value) => typeof value === "string");
  return typeof text === "string" ? text : JSON.stringify(input);
}

/** The first row of a run, with the settings it was started with. */
function runStep(run: PromptSummary | RunningPrompt): Step {
  const systemPrompt = run.system_prompt
    ? `${run.system_prompt}\n\n(${run.system_prompt_try_replace ? "Replaces" : "Appended to"} the harness system prompt)`
    : "None";
  return {
    key: "run",
    at: 0,
    kind: "run",
    label: "Run",
    summary: [run.harness, run.model, run.thinking_level]
      .filter(Boolean)
      .join(" · "),
    fields: [
      { label: "Started", value: new Date(run.started_at).toLocaleString() },
      { label: "Harness", value: run.harness },
      { label: "Model", value: run.model ?? "Harness default" },
      {
        label: "Thinking level",
        value: run.thinking_level ?? "Harness default",
      },
      { label: "System prompt", value: systemPrompt },
    ],
    markdown: run.prompt,
  };
}

/** Turns the run's events into rows and timeline spans, timed from its first event. */
function buildRun(events: RecordedEvent[]) {
  const origin = events.find((e) => e.at !== undefined)?.at;
  const steps: Step[] = [];
  const spans: Span[] = [];
  const toolSteps = new Map<string, Step>();
  let elapsed = 0;
  let messageStart: number | undefined;
  let waitStart: number | undefined;
  let waiting: Span | undefined;
  let turnSpan: Span | undefined;
  let thinking: Step | undefined;
  let status: RunStatus | undefined;
  for (const [index, event] of events.entries()) {
    const at =
      event.at === undefined || origin === undefined
        ? undefined
        : event.at - origin;
    elapsed = at ?? elapsed;
    switch (event.type) {
      case "run_start":
        waitStart = at;
        break;
      case "message_start":
        if (at !== undefined) {
          turnSpan = {
            lane: "turns",
            start: waitStart ?? at,
            end: at,
            kind: "turn",
          };
          spans.push(turnSpan);
        }
        if (waitStart !== undefined && at !== undefined) {
          waiting = {
            lane: "model",
            start: waitStart,
            end: at,
            kind: "waiting",
          };
          spans.push(waiting);
        }
        waitStart = undefined;
        messageStart = at;
        break;
      case "thinking_delta":
        thinking ??= {
          key: "live-thinking",
          at,
          kind: "thinking",
          label: "Thinking",
          summary: "",
        };
        thinking.summary += event.text;
        break;
      case "message_end": {
        thinking = undefined;
        const kind = event.content.some((block) => block.type === "text")
          ? "text"
          : "tool";
        const step = event.content.length === 0 ? undefined : `${index}-0`;
        if (waiting) {
          waiting.step = step;
        }
        if (turnSpan) {
          turnSpan.step = step;
        }
        waiting = undefined;
        const turn =
          messageStart !== undefined && at !== undefined
            ? at - messageStart
            : undefined;
        if (messageStart !== undefined && at !== undefined) {
          spans.push({
            lane: "model",
            start: messageStart,
            end: at,
            kind,
            step,
          });
        }
        messageStart = undefined;
        for (const [blockIndex, block] of event.content.entries()) {
          const key = `${index}-${blockIndex}`;
          const duration = blockIndex === 0 ? turn : undefined;
          if (block.type === "text") {
            steps.push({
              key,
              at,
              kind: "message",
              summary: block.text,
              duration,
            });
          } else if (block.type === "thinking") {
            steps.push({
              key,
              at,
              kind: "thinking",
              label: "Thinking",
              summary: block.text,
              duration,
            });
          } else {
            const step: Step = {
              key,
              at,
              kind: "tool",
              label: block.name,
              summary: toolSummary(block.input),
              detail: JSON.stringify(block.input, null, 2),
            };
            steps.push(step);
            toolSteps.set(block.id, step);
          }
        }
        break;
      }
      case "tool_result": {
        waitStart = at;
        const step = toolSteps.get(event.tool_call_id);
        if (!step) {
          const label = event.is_error ? "Tool error" : "Tool result";
          steps.push({
            key: `${index}`,
            at,
            kind: "tool",
            label,
            summary: event.output,
            error: event.is_error,
          });
          break;
        }
        step.output = event.output;
        step.error = event.is_error;
        if (step.at !== undefined && at !== undefined) {
          step.duration = at - step.at;
          spans.push({
            lane: "tools",
            start: step.at,
            end: at,
            kind: "tool",
            step: step.key,
          });
        }
        break;
      }
      case "error":
        steps.push({
          key: `${index}`,
          at,
          kind: "error",
          label: "Error",
          summary: event.message,
        });
        break;
      case "run_end":
        status = event.status;
        break;
      case "text_delta":
      case "history_live_stream_start":
        break;
    }
    if (turnSpan && at !== undefined) {
      turnSpan.end = at;
    }
  }
  if (thinking) {
    steps.push(thinking);
  }
  return {
    steps,
    spans,
    elapsed,
    status,
    timed: origin !== undefined,
    toolCalls: toolSteps.size,
  };
}

function RunView({ id }: { id: string }) {
  const [started, setStarted] = useState<RunningPrompt>();
  const [summary, setSummary] = useState<PromptSummary>();
  const [events, setEvents] = useState<RecordedEvent[]>([]);
  const [streaming, setStreaming] = useState(true);
  const [missing, setMissing] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<string>();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<StepKind | "">("");
  const [selected, setSelected] = useState<string>();

  function loadSummary() {
    listPrompts()
      .then((list) => {
        setSummary(list.prompts.find((p) => p.id === id));
        setStarted(list.running.find((p) => p.id === id));
      })
      .catch((e: Error) => setError(e.message));
  }

  useEffect(() => {
    loadSummary();
    const controller = new AbortController();
    streamPromptEvents(
      id,
      (event) => {
        if (
          event.type !== "text_delta" &&
          event.type !== "history_live_stream_start"
        ) {
          setEvents((current) => addEvent(current, event));
        }
      },
      controller.signal,
    )
      .then(loadSummary)
      .catch((e: Error) => {
        if (controller.signal.aborted) {
          return;
        }
        if (e instanceof NotFoundError) {
          setMissing(true);
        } else {
          setError(e.message);
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setStreaming(false);
        }
      });
    return () => controller.abort();
  }, [id]);

  const parentId = (summary ?? started)?.metadata?.workflow_run_id;
  const [parentMissing, setParentMissing] = useState(false);
  useEffect(() => {
    if (!parentId) {
      return;
    }
    // Skips the log, which is not needed to tell whether the run is still saved.
    getWorkflowRun(parentId, Number.MAX_SAFE_INTEGER)
      .then(() => setParentMissing(false))
      .catch((e: Error) => {
        if (e instanceof NotFoundError) {
          setParentMissing(true);
        } else {
          setError(e.message);
        }
      });
  }, [parentId]);

  const run = buildRun(events);
  const status =
    run.status ?? summary?.status ?? (streaming ? "running" : undefined);
  const running = status === "running" && !missing;
  const search = query.toLowerCase();
  const details = summary ?? started;
  const steps = details ? [runStep(details), ...run.steps] : run.steps;
  const visible = steps.filter(
    (step) =>
      (filter === "" || step.kind === filter) &&
      `${step.label ?? ""} ${step.summary} ${step.output ?? ""}`
        .toLowerCase()
        .includes(search),
  );
  const harness = summary?.harness ?? started?.harness;
  const model = summary?.model ?? started?.model;

  function select(step: string) {
    setSelected(step);
    document
      .getElementById(`step-${step}`)
      ?.scrollIntoView({ block: "center", behavior: "smooth" });
  }

  async function stop() {
    setStopping(true);
    try {
      await cancelPrompt(id);
    } catch (e) {
      setError((e as Error).message);
      setStopping(false);
    }
  }

  async function remove() {
    try {
      await deletePrompt(id);
      navigation.navigate("/new");
    } catch (e) {
      setError((e as Error).message);
    }
  }

  function exportRun() {
    const blob = new Blob(
      events.map((event) => `${JSON.stringify(event)}\n`),
      { type: "application/x-ndjson" },
    );
    const link = document.createElement("a");
    link.href = URL.createObjectURL(blob);
    link.download = `${id}.ndjson`;
    link.click();
    URL.revokeObjectURL(link.href);
  }

  return (
    <div class="page-run">
      <header class="run-header">
        {status && <StatusBadge status={status} />}
        <h1>{details?.title ?? details?.prompt ?? id}</h1>
        <span class="run-meta">
          {[
            harness,
            model,
            run.elapsed > 0 && `Took ${formatDuration(run.elapsed)}`,
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
        <div class="run-controls">
          <button class="button" disabled={!running || stopping} onClick={stop}>
            {stopping && running ? "Stopping…" : "Stop"}
          </button>
          {parentId && !parentMissing ? (
            <a class="button" href={`/workflow-runs/${parentId}`}>
              Parent
            </a>
          ) : (
            <button
              class="button danger write-only"
              disabled={running || (missing && !summary)}
              onClick={remove}
            >
              Delete
            </button>
          )}
        </div>
      </header>
      <div class="run-produced">
        <span>Produced</span>
        <span class="run-chip">
          <TerminalIcon />
          {run.toolCalls} tool calls
        </span>
      </div>
      {run.timed && (
        <RunTimeline spans={run.spans} total={run.elapsed} onSelect={select} />
      )}
      <div class="run-toolbar">
        <label class="run-search">
          <SearchIcon />
          <input
            type="search"
            placeholder="Search this run…"
            value={query}
            onInput={(e) => setQuery(e.currentTarget.value)}
          />
        </label>
        <span class="run-step-count">{visible.length} steps</span>
        <label class="run-tool-button">
          <FilterIcon />
          <select
            value={filter}
            onChange={(e) => setFilter(e.currentTarget.value as StepKind | "")}
          >
            <option value="">All steps</option>
            <option value="message">Messages</option>
            <option value="thinking">Thinking</option>
            <option value="tool">Tool calls</option>
            <option value="error">Errors</option>
          </select>
        </label>
        <button
          class="run-tool-button"
          disabled={events.length === 0}
          onClick={exportRun}
        >
          <DownloadIcon />
          Export
        </button>
      </div>
      <div class="run-body">
        {error && <p class="banner error run-banner">{error}</p>}
        {missing && (
          <p class="run-empty">
            {summary
              ? "The events of this run are no longer available."
              : `Prompt ${id} not found.`}
          </p>
        )}
        <StepList steps={visible} running={running} selected={selected} />
      </div>
    </div>
  );
}
