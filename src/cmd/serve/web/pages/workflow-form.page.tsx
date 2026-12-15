import { h } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useRouteParams } from "@alshdavid/rx";
import {
  createWorkflow,
  deleteWorkflow,
  getMe,
  getWorkflow,
  getWorkflowRun,
  runWorkflow,
  updateWorkflow,
  whenVisible,
} from "../api.ts";
import type {
  NewWorkflow,
  Workflow,
  WorkflowRun,
  WorkflowRunLog as LogLine,
} from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import { WorkflowIcon } from "../components/icons.tsx";
import { WorkflowGraph } from "../components/workflow-graph.tsx";
import type {
  CronTrigger,
  DebugTrigger,
  WebhookTrigger,
  WorkflowGraphContent,
} from "../components/workflow-graph.tsx";
import { WorkflowRunLog } from "../components/workflow-run-log.tsx";

export function WorkflowNewPage() {
  return (
    <WorkflowForm
      title="New Workflow"
      save={async (workflow) => {
        const created = await createWorkflow(workflow);
        navigation.navigate(`/workflows/${created.id}`);
      }}
    />
  );
}

export function WorkflowPage() {
  const { id } = useRouteParams();
  const [workflow, setWorkflow] = useState<Workflow>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    getWorkflow(id)
      .then(setWorkflow)
      .catch((e: Error) => setError(e.message));
  }, [id]);

  async function remove() {
    if (!confirm(`Delete the workflow "${workflow?.name ?? id}"?`)) {
      return;
    }
    try {
      await deleteWorkflow(id);
      navigation.navigate("/workflows");
    } catch (e) {
      setError((e as Error).message);
    }
  }

  return (
    <WorkflowForm
      key={workflow?.id}
      title={workflow?.name ?? "Workflow"}
      initial={workflow}
      ready={workflow !== undefined}
      loadError={error}
      remove={remove}
      save={async (fields) => setWorkflow(await updateWorkflow(id, fields))}
    />
  );
}

/**
 * The workflow's graph and name, filled from `initial`, with Delete (given `remove`), Cancel and
 * Save (calling `save`) in the header.
 */
function WorkflowForm({
  title,
  initial,
  ready = true,
  loadError,
  remove,
  save,
}: {
  title: string;
  initial?: Workflow;
  ready?: boolean;
  loadError?: string;
  remove?: () => Promise<void>;
  save: (workflow: NewWorkflow) => Promise<void>;
}) {
  const [name, setName] = useState(initial?.name ?? "");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string>();
  const reader = useRef<() => WorkflowGraphContent>(undefined);
  // What the form held when it loaded or last saved; undefined turns off the unsaved changes warning
  const baseline = useRef<string>(undefined);
  const snapshot = () =>
    reader.current && JSON.stringify({ name, ...reader.current() });
  const unsavedRef = useRef((): boolean => false);
  unsavedRef.current = () =>
    baseline.current !== undefined && snapshot() !== baseline.current;
  const titles = useRef<(id: number) => string | undefined>(undefined);
  const [webhookTriggers, setWebhookTriggers] = useState<WebhookTrigger[]>([]);
  const [cronTriggers, setCronTriggers] = useState<CronTrigger[]>([]);
  const [debugTriggers, setDebugTriggers] = useState<DebugTrigger[]>([]);
  const triggerField =
    useRef<
      (id: number, field: { schedule?: string; enabled?: boolean }) => void
    >(undefined);
  const [bodies, setBodies] = useState<Record<number, string>>({});
  const [triggering, setTriggering] = useState<number>();
  const [readOnly, setReadOnly] = useState(false);
  useEffect(() => {
    getMe()
      .then((me) => setReadOnly(me.role === "Read"))
      .catch((e: Error) => setError(e.message));
  }, []);
  const [triggered, setTriggered] = useState<
    { node: number } & ({ runId: string } | { error: string })
  >();
  const [activeNodes, setActiveNodes] = useState<ReadonlySet<number>>();
  const [run, setRun] = useState<{
    status: WorkflowRun["status"];
    logs: LogLine[];
  }>();
  const watchedRunId =
    triggered && "runId" in triggered ? triggered.runId : undefined;

  // Polls the run for its new log lines and running nodes until it finishes.
  useEffect(() => {
    const runId = watchedRunId;
    if (!runId) return;
    let lastSeq = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    const poll = async () => {
      try {
        const polled = await getWorkflowRun(runId, lastSeq);
        if (stopped) return;
        lastSeq = polled.logs.at(-1)?.seq ?? lastSeq;
        setRun((previous) => ({
          status: polled.status,
          logs: [...(previous?.logs ?? []), ...polled.logs],
        }));
        setActiveNodes(new Set(polled.running_nodes));
        if (polled.status === "running" || polled.status === "finalizing") {
          timer = setTimeout(
            () =>
              whenVisible().then(() => {
                if (!stopped) poll();
              }),
            1000,
          );
        }
      } catch (e) {
        console.error("Unable to read the workflow run", e);
        if (!stopped) setActiveNodes(undefined);
      }
    };
    poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
      setActiveNodes(undefined);
      setRun(undefined);
    };
  }, [watchedRunId]);

  // Runs the graph as drafted, so unsaved changes take part without being saved
  async function trigger(node: number, event: unknown) {
    if (!initial || !reader.current) return;
    setTriggering(node);
    setTriggered(undefined);
    try {
      const runId = await runWorkflow(
        initial.id,
        { name, ...reader.current() },
        node,
        event,
      );
      setTriggered({ node, runId });
    } catch (e) {
      setTriggered({ node, error: (e as Error).message });
    } finally {
      setTriggering(undefined);
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    await saveNow();
  }

  async function saveNow() {
    if (!reader.current || submitting) return;
    setSubmitting(true);
    setError(undefined);
    const workflow = { name, ...reader.current() };
    const previous = baseline.current;
    // Set before saving, as saving a new workflow navigates to it
    baseline.current = JSON.stringify(workflow);
    try {
      await save(workflow);
    } catch (e) {
      baseline.current = previous;
      setError((e as Error).message);
    } finally {
      setSubmitting(false);
    }
  }

  // Saves on Ctrl+S and Cmd+S, which the browser would otherwise treat as a page save
  const saveRef = useRef(saveNow);
  saveRef.current = saveNow;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (
        !(event.ctrlKey || event.metaKey) ||
        event.key.toLowerCase() !== "s"
      ) {
        return;
      }
      event.preventDefault();
      saveRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const onNavigate = (event: NavigateEvent) => {
      if (!event.cancelable || !unsavedRef.current()) return;
      if (!confirm("Discard unsaved changes?")) {
        event.preventDefault();
        return;
      }
      // Already confirmed, so a navigation that leaves the app does not ask again on unload
      baseline.current = undefined;
    };
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      if (unsavedRef.current()) event.preventDefault();
    };
    navigation.addEventListener("navigate", onNavigate);
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => {
      navigation.removeEventListener("navigate", onNavigate);
      window.removeEventListener("beforeunload", onBeforeUnload);
    };
  }, []);

  // A deleted workflow has nothing left to save
  async function removeNow() {
    if (!remove) return;
    const previous = baseline.current;
    baseline.current = undefined;
    try {
      await remove();
    } finally {
      baseline.current = previous;
    }
  }

  return (
    <AppLayout>
      <PageHeader icon={<WorkflowIcon />} title={title}>
        <div class="page-header-actions">
          {remove && (
            <button
              class="button danger write-only"
              type="button"
              disabled={!ready}
              onClick={removeNow}
            >
              Delete
            </button>
          )}
          <a class="button" href="/workflows">
            Cancel
          </a>
          <button
            class="button primary write-only"
            type="submit"
            form="workflow-form"
            disabled={submitting || !ready}
          >
            {submitting ? "Saving…" : "Save"}
          </button>
        </div>
      </PageHeader>
      <div class="workflow-editor">
        <div class="workflow-main">
          {ready ? (
            <WorkflowGraph
              initial={initial}
              active={activeNodes}
              reader={reader}
              onLoad={() => {
                baseline.current = snapshot();
              }}
              titles={titles}
              onWebhookTriggers={setWebhookTriggers}
              onCronTriggers={setCronTriggers}
              onDebugTriggers={setDebugTriggers}
              triggerField={triggerField}
            />
          ) : (
            <div class="workflow-graph" />
          )}
          {run && <WorkflowRunLog status={run.status} logs={run.logs} />}
        </div>
        <form id="workflow-form" class="workflow-sidebar" onSubmit={submit}>
          {(error ?? loadError) && (
            <p class="banner error">{error ?? loadError}</p>
          )}
          <label class="workflow-sidebar-label" for="workflow-name">
            Name
          </label>
          <input
            id="workflow-name"
            required
            placeholder="my-workflow"
            value={name}
            onInput={(e) => setName(e.currentTarget.value)}
          />
          {webhookTriggers.map(({ id, title, enabled }) => {
            const token = initial?.webhook_tokens[id];
            const result = triggered?.node === id ? triggered : undefined;
            return (
              <section key={id} class="workflow-sidebar-section">
                <h3 class="workflow-sidebar-heading">{title}</h3>
                <label class="workflow-sidebar-checkbox">
                  <input
                    type="checkbox"
                    checked={enabled}
                    disabled={readOnly}
                    onChange={(e) =>
                      triggerField.current?.(id, {
                        enabled: e.currentTarget.checked,
                      })
                    }
                  />
                  <span>Enabled</span>
                </label>
                <label
                  class="workflow-sidebar-label"
                  for={`workflow-webhook-${id}`}
                >
                  Webhook URL
                </label>
                <input
                  id={`workflow-webhook-${id}`}
                  readOnly
                  placeholder="Save to get a URL"
                  value={
                    token ? `${location.origin}/api/webhooks/${token}` : ""
                  }
                  onFocus={(e) => e.currentTarget.select()}
                />
                <label
                  class="workflow-sidebar-label write-only"
                  for={`workflow-webhook-body-${id}`}
                >
                  Webhook body
                </label>
                <textarea
                  id={`workflow-webhook-body-${id}`}
                  class="workflow-webhook-body write-only"
                  rows={8}
                  spellcheck={false}
                  placeholder='{ "hello": "world" }'
                  value={bodies[id] ?? ""}
                  onInput={(e) => {
                    const body = e.currentTarget.value;
                    setBodies((previous) => ({ ...previous, [id]: body }));
                  }}
                />
                <button
                  class="button write-only"
                  type="button"
                  disabled={!initial || triggering !== undefined}
                  onClick={() => trigger(id, webhookEvent(bodies[id]))}
                >
                  {triggering === id ? "Triggering…" : "Trigger webhook"}
                </button>
                {result &&
                  ("runId" in result ? (
                    <p class="workflow-webhook-result">
                      Started workflow run {result.runId}
                    </p>
                  ) : (
                    <p class="banner error">{result.error}</p>
                  ))}
              </section>
            );
          })}
          {cronTriggers.map(({ id, title, schedule, enabled }) => {
            const result = triggered?.node === id ? triggered : undefined;
            return (
              <section key={id} class="workflow-sidebar-section">
                <h3 class="workflow-sidebar-heading">{title}</h3>
                <label class="workflow-sidebar-checkbox">
                  <input
                    type="checkbox"
                    checked={enabled}
                    disabled={readOnly}
                    onChange={(e) =>
                      triggerField.current?.(id, {
                        enabled: e.currentTarget.checked,
                      })
                    }
                  />
                  <span>Enabled</span>
                </label>
                <label
                  class="workflow-sidebar-label"
                  for={`workflow-cron-${id}`}
                >
                  Schedule (UTC)
                </label>
                <input
                  id={`workflow-cron-${id}`}
                  spellcheck={false}
                  readOnly={readOnly}
                  placeholder="*/5 * * * *"
                  value={schedule}
                  onInput={(e) =>
                    triggerField.current?.(id, {
                      schedule: e.currentTarget.value,
                    })
                  }
                />
                <button
                  class="button write-only"
                  type="button"
                  disabled={!initial || triggering !== undefined}
                  onClick={() => trigger(id, {})}
                >
                  {triggering === id ? "Running…" : "Run trigger"}
                </button>
                {result &&
                  ("runId" in result ? (
                    <p class="workflow-webhook-result">
                      Started workflow run {result.runId}
                    </p>
                  ) : (
                    <p class="banner error">{result.error}</p>
                  ))}
              </section>
            );
          })}
          {debugTriggers.map(({ id, title }) => {
            const result = triggered?.node === id ? triggered : undefined;
            return (
              <section key={id} class="workflow-sidebar-section">
                <h3 class="workflow-sidebar-heading">{title}</h3>
                <label
                  class="workflow-sidebar-label write-only"
                  for={`workflow-debug-body-${id}`}
                >
                  Debug body
                </label>
                <textarea
                  id={`workflow-debug-body-${id}`}
                  class="workflow-webhook-body write-only"
                  rows={8}
                  spellcheck={false}
                  placeholder='{ "hello": "world" }'
                  value={bodies[id] ?? ""}
                  onInput={(e) => {
                    const body = e.currentTarget.value;
                    setBodies((previous) => ({ ...previous, [id]: body }));
                  }}
                />
                <button
                  class="button write-only"
                  type="button"
                  disabled={!initial || triggering !== undefined}
                  onClick={() => trigger(id, parseBody(bodies[id]))}
                >
                  {triggering === id ? "Triggering…" : "Trigger"}
                </button>
                {result &&
                  ("runId" in result ? (
                    <p class="workflow-webhook-result">
                      Started workflow run {result.runId}
                    </p>
                  ) : (
                    <p class="banner error">{result.error}</p>
                  ))}
              </section>
            );
          })}
        </form>
      </div>
    </AppLayout>
  );
}

/** The event a webhook call with `body` would start a run with, less the request's headers and query. */
function webhookEvent(body?: string) {
  return { method: "POST", headers: {}, query: null, body: parseBody(body) };
}

/** `body` parsed as JSON, or as text when it is not JSON. */
function parseBody(body = ""): unknown {
  try {
    return JSON.parse(body);
  } catch {
    return body;
  }
}
