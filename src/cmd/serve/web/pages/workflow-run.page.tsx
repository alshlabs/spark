import { Fragment, h } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useRouteParams } from "@alshdavid/rx";
import {
  cancelWorkflowRun,
  deleteWorkflowRun,
  getWorkflow,
  getWorkflowRun,
  NotFoundError,
  whenVisible,
} from "../api.ts";
import type { WorkflowRun, WorkflowRunLog as LogLine } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { WorkflowIcon } from "../components/icons.tsx";
import { StatusBadge } from "../components/status-badge.tsx";
import { WorkflowGraph } from "../components/workflow-graph.tsx";
import type { WorkflowGraphContent } from "../components/workflow-graph.tsx";
import { WorkflowRunLog } from "../components/workflow-run-log.tsx";

export function WorkflowRunPage() {
  const { id } = useRouteParams();
  return (
    <AppLayout>
      <WorkflowRunView key={id} id={id} />
    </AppLayout>
  );
}

/** A workflow run's graph as it ran, its running nodes outlined, and its log. */
function WorkflowRunView({ id }: { id: string }) {
  const [graph, setGraph] = useState<WorkflowGraphContent>();
  const [name, setName] = useState<string>();
  const [run, setRun] = useState<{
    status: WorkflowRun["status"];
    logs: LogLine[];
    ranNodes: WorkflowRun["ran_nodes"];
  }>();
  const [active, setActive] = useState<ReadonlySet<number>>();
  const [error, setError] = useState<string>();
  const [graphMissing, setGraphMissing] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [cancelError, setCancelError] = useState<string>();
  const [, setLoaded] = useState(false);
  const [tab, setTab] = useState<"console" | "tasks">("console");
  const titles = useRef<(id: number) => string | undefined>(undefined);

  // Polls the run for its new log lines and running nodes until it finishes.
  useEffect(() => {
    let lastSeq = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    let first = true;
    const poll = async () => {
      let polled: WorkflowRun;
      try {
        polled = await getWorkflowRun(id, lastSeq);
      } catch (e) {
        if (!stopped) {
          setError((e as Error).message);
          setActive(undefined);
        }
        return;
      }
      if (stopped) return;
      lastSeq = polled.logs.at(-1)?.seq ?? lastSeq;
      setRun((previous) => ({
        status: polled.status,
        logs: [...(previous?.logs ?? []), ...polled.logs],
        ranNodes: polled.ran_nodes,
      }));
      const live =
        polled.status === "running" || polled.status === "finalizing";
      setActive(live ? new Set(polled.running_nodes) : undefined);
      const name = polled.title ?? polled.workflow_name;
      if (name !== null) setName(name);
      if (first) {
        first = false;
        if (polled.nodes !== null && polled.links !== null) {
          setGraph({ nodes: polled.nodes, links: polled.links });
        } else {
          try {
            const workflow = await getWorkflow(polled.workflow_id);
            if (stopped) return;
            setGraph({ nodes: workflow.nodes, links: workflow.links });
            if (name === null) setName(workflow.name);
          } catch (e) {
            if (stopped) return;
            if (e instanceof NotFoundError) {
              setGraphMissing(true);
            } else {
              setError((e as Error).message);
            }
          }
        }
      }
      if (live) {
        timer = setTimeout(
          () =>
            whenVisible().then(() => {
              if (!stopped) poll();
            }),
          1000,
        );
      }
    };
    poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [id]);

  async function cancel() {
    setCancelling(true);
    setCancelError(undefined);
    try {
      await cancelWorkflowRun(id);
    } catch (e) {
      setCancelError((e as Error).message);
    } finally {
      setCancelling(false);
    }
  }

  async function remove() {
    if (!confirm(`Delete this run of "${name ?? "the workflow"}"?`)) {
      return;
    }
    try {
      await deleteWorkflowRun(id);
      navigation.navigate("/");
    } catch (e) {
      setCancelError((e as Error).message);
    }
  }

  const status = run?.status;
  const live = status === "running" || status === "finalizing";

  return (
    <>
      <PageHeader icon={<WorkflowIcon />} title={name ?? "Workflow run"}>
        <div class="page-header-actions">
          {status && (
            <StatusBadge status={status === "cancelled" ? "aborted" : status} />
          )}
          {live && (
            <button
              class="button danger write-only"
              type="button"
              disabled={cancelling}
              onClick={cancel}
            >
              {cancelling ? "Cancelling…" : "Cancel"}
            </button>
          )}
          {status && !live && (
            <button
              class="button danger write-only"
              type="button"
              onClick={remove}
            >
              Delete
            </button>
          )}
        </div>
      </PageHeader>
      <div class="workflow-editor">
        <div class="workflow-main">
          {error && <p class="banner error">{error}</p>}
          {cancelError && <p class="banner error">{cancelError}</p>}
          {graph ? (
            <WorkflowGraph
              initial={graph}
              active={active}
              titles={titles}
              readOnly
              onLoad={() => setLoaded(true)}
            />
          ) : graphMissing ? (
            <p>The workflow of this run was deleted.</p>
          ) : (
            <div class="workflow-graph" />
          )}
          <div class="workflow-run-panel">
            <div class="workflow-run-tabs">
              <button
                class={`workflow-run-tab ${tab === "console" ? "active" : ""}`}
                type="button"
                onClick={() => setTab("console")}
              >
                Console
              </button>
              <button
                class={`workflow-run-tab ${tab === "tasks" ? "active" : ""}`}
                type="button"
                onClick={() => setTab("tasks")}
              >
                Tasks
              </button>
            </div>
            {tab === "console" && run && (
              <WorkflowRunLog status={run.status} logs={run.logs} />
            )}
            {tab === "tasks" && run && (
              <ol class="workflow-run-nodes">
                {run.ranNodes.map((ran, index) => {
                  const { node_id, prompt_id, started_run_id } = ran;
                  const link =
                    prompt_id !== null
                      ? { href: `/prompt/${prompt_id}`, label: "View task →" }
                      : started_run_id !== null
                        ? {
                            href: `/workflow-runs/${started_run_id}`,
                            label: "View run →",
                          }
                        : undefined;
                  const content = (
                    <>
                      <span class="workflow-run-node-step">{index + 1}</span>
                      <span class="workflow-run-node-title">
                        {titles.current?.(node_id) ?? "Node"}
                      </span>
                      <span class="workflow-run-node-id">#{node_id}</span>
                      {link && (
                        <span class="workflow-run-node-link">{link.label}</span>
                      )}
                    </>
                  );
                  return (
                    <li key={index}>
                      {link ? (
                        <a class="workflow-run-node linked" href={link.href}>
                          {content}
                        </a>
                      ) : (
                        <div class="workflow-run-node">{content}</div>
                      )}
                    </li>
                  );
                })}
              </ol>
            )}
          </div>
        </div>
      </div>
    </>
  );
}
