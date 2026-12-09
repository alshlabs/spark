export type RunStatus = "completed" | "failed" | "aborted";

export type ThinkingLevel =
  "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max";

export const THINKING_LEVELS: ThinkingLevel[] = [
  "off",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
];

export type PromptSummary = {
  id: string;
  title: string | null;
  harness: string;
  model: string | null;
  thinking_level: string | null;
  system_prompt: string | null;
  system_prompt_try_replace: boolean;
  prompt: string;
  metadata: Record<string, string> | null;
  status: RunStatus;
  started_at: number;
  finished_at: number;
};

export type RunningPrompt = {
  id: string;
  title: string | null;
  metadata: Record<string, string> | null;
  harness: string;
  model: string | null;
  thinking_level: string | null;
  system_prompt: string | null;
  system_prompt_try_replace: boolean;
  prompt: string;
  started_at: number;
};

/** Finished runs and the ones still going, each most recently started first. */
export type PromptList = {
  prompts: PromptSummary[];
  running: RunningPrompt[];
};

export type Model = {
  id: string;
  name: string;
  provider?: string;
  thinkingLevels: ThinkingLevel[];
};

export type Harness = {
  name: string;
  kind: "pi" | "claude" | "codex" | "opencode" | "acp";
  models: Model[];
};

export type ModelApi = {
  name: string;
  api: "chat-completions" | "responses" | "messages";
};

export type SystemPrompt = {
  id: string;
  name: string;
  content: string;
};

export type Skill = {
  id: string;
  name: string;
  /** File contents keyed by path relative to the skill directory, including `SKILL.md`. */
  files: Record<string, string>;
};

export type NewPrompt = {
  title?: string;
  harness: string;
  prompt: string;
  model?: string;
  thinking_level?: ThinkingLevel;
  system_prompt?: { content: string } | { id: string };
  system_prompt_try_replace: boolean;
  skills?: { id: string }[];
  /** Kept with the run for querying; never sent to the model. */
  metadata?: Record<string, string>;
  /** Running prompts with the same key are cancelled when this one starts. */
  concurrency_key?: string;
};

/** A node of a workflow. Any `type` and `fields` are saved; running the workflow checks them. */
export type WorkflowNode = {
  type: string;
  id: number;
  /** Set when the node was renamed in the editor. */
  name?: string;
  position: [number, number];
  /** Width and height as last shown. Without it, the node takes its type's default size. */
  size?: [number, number];
  /** Title color as chosen in the editor. */
  color?: string;
  /** Body color as chosen in the editor. */
  bgcolor?: string;
  fields: Record<string, unknown>;
};

/** Connects a node's output to another node's input, both by name. */
export type WorkflowLink = {
  from_node: number;
  from_output: string;
  to_node: number;
  to_input: string;
};

export type NewWorkflow = {
  name: string;
  nodes: WorkflowNode[];
  links: WorkflowLink[];
};

export type Workflow = NewWorkflow & {
  id: string;
  /** Secret addressing each webhook trigger node's webhook, by node id; distinct from `id`. */
  webhook_tokens: Record<number, string>;
};

export type ContentBlock =
  | { type: "text"; text: string }
  | { type: "thinking"; text: string }
  | { type: "tool_call"; id: string; name: string; input: unknown };

export type HarnessEvent =
  | { type: "run_start" }
  | { type: "message_start" }
  | { type: "text_delta"; text: string }
  | { type: "thinking_delta"; text: string }
  | { type: "message_end"; model: string | null; content: ContentBlock[] }
  | {
      type: "tool_result";
      tool_call_id: string;
      output: string;
      is_error: boolean;
    }
  | { type: "error"; message: string }
  | { type: "run_end"; status: RunStatus }
  | { type: "history_live_stream_start" };

/** A run event with when the server recorded it, in milliseconds since the Unix epoch. */
export type RecordedEvent = HarnessEvent & { at?: number };

export class NotFoundError extends Error {}

async function send(
  method: string,
  path: string,
  body?: unknown,
  signal?: AbortSignal,
): Promise<Response> {
  const res = await fetch(path, {
    method,
    signal,
    headers:
      body === undefined ? undefined : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (res.ok) {
    return res;
  }
  const message = await res
    .json()
    .then((json: { error?: string }) => json.error)
    .catch(() => undefined);
  const error = message ?? `${method} ${path} failed with ${res.status}`;
  throw res.status === 404 ? new NotFoundError(error) : new Error(error);
}

/** Filters runs to those with any of `statuses` and every one of the `metadata` key/value pairs. */
export type PromptFilter = {
  statuses: (RunStatus | "running")[];
  metadata: [key: string, value: string][];
};

export async function listPrompts(
  filter: PromptFilter = { statuses: [], metadata: [] },
): Promise<PromptList> {
  const params = new URLSearchParams();
  for (const status of filter.statuses) {
    params.append("status", status);
  }
  for (const [key, value] of filter.metadata) {
    params.append(`metadata.${key}`, value);
  }
  const query = params.toString();
  const res = await send(
    "GET",
    query ? `/api/prompts?${query}` : "/api/prompts",
  );
  return res.json();
}

export async function listHarnesses(): Promise<Harness[]> {
  const res = await send("GET", "/api/harnesses");
  const json: { harnesses: Harness[] } = await res.json();
  return json.harnesses;
}

export async function listModelApis(): Promise<ModelApi[]> {
  const res = await send("GET", "/api/model-apis");
  const json: { model_apis: ModelApi[] } = await res.json();
  return json.model_apis;
}

/** The server's config file, as last saved. */
export async function getConfig(): Promise<string> {
  const res = await send("GET", "/api/config");
  const json: { yaml: string } = await res.json();
  return json.yaml;
}

/** Saves the server's config file and reloads it, returning it as saved. */
export async function saveConfig(yaml: string): Promise<string> {
  const res = await send("PUT", "/api/config", { yaml });
  const json: { yaml: string } = await res.json();
  return json.yaml;
}

/** Saved system prompts, ordered by name. */
export async function listSystemPrompts(): Promise<SystemPrompt[]> {
  const res = await send("GET", "/api/system-prompts");
  const json: { system_prompts: SystemPrompt[] } = await res.json();
  return json.system_prompts;
}

/** Saved skills with their files, ordered by name. */
export async function listSkills(): Promise<Skill[]> {
  const res = await send("GET", "/api/skills");
  const json: { skills: Skill[] } = await res.json();
  return json.skills;
}

/** Saves a new system prompt and returns it. */
export async function createSystemPrompt(prompt: {
  name: string;
  content: string;
}): Promise<SystemPrompt> {
  const res = await send("POST", "/api/system-prompts", prompt);
  return res.json();
}

export async function getSystemPrompt(id: string): Promise<SystemPrompt> {
  const res = await send("GET", `/api/system-prompts/${id}`);
  return res.json();
}

/** Replaces the name and content of system prompt `id` and returns it. */
export async function updateSystemPrompt(
  id: string,
  prompt: { name: string; content: string },
): Promise<SystemPrompt> {
  const res = await send("PATCH", `/api/system-prompts/${id}`, prompt);
  return res.json();
}

export async function deleteSystemPrompt(id: string): Promise<void> {
  await send("DELETE", `/api/system-prompts/${id}`);
}

export async function createPrompt(prompt: NewPrompt): Promise<string> {
  const res = await send("POST", "/api/prompts", prompt);
  const json: { id: string } = await res.json();
  return json.id;
}

export async function cancelPrompt(id: string): Promise<void> {
  await send("POST", `/api/prompts/${id}/cancel`);
}

export async function deletePrompt(id: string): Promise<void> {
  await send("DELETE", `/api/prompts/${id}`);
}

/** Calls `onEvent` for every event of prompt `id`, then for live ones until the run is over. */
export async function streamPromptEvents(
  id: string,
  onEvent: (event: RecordedEvent) => void,
  signal: AbortSignal,
): Promise<void> {
  const res = await send("GET", `/api/prompts/${id}`, undefined, signal);
  if (!res.body) {
    return;
  }
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) {
      return;
    }
    buffer += value;
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";
    for (const line of lines) {
      if (line) {
        onEvent(JSON.parse(line));
      }
    }
  }
}

/** Saves a new skill and returns it. */
export async function createSkill(skill: {
  name: string;
  files: Record<string, string>;
}): Promise<Skill> {
  const res = await send("POST", "/api/skills", skill);
  return res.json();
}

export async function getSkill(id: string): Promise<Skill> {
  const res = await send("GET", `/api/skills/${id}`);
  return res.json();
}

/** Replaces the name and every file of skill `id` and returns it. */
export async function updateSkill(
  id: string,
  skill: { name: string; files: Record<string, string> },
): Promise<Skill> {
  const res = await send("PATCH", `/api/skills/${id}`, skill);
  return res.json();
}

export async function deleteSkill(id: string): Promise<void> {
  await send("DELETE", `/api/skills/${id}`);
}

/** A workflow folder whose files cannot be read as a workflow. */
export type BrokenWorkflow = { id: string; error: string };

/** Saved workflows ordered by name, followed by folders that cannot be read as workflows. */
export async function listWorkflows(): Promise<(Workflow | BrokenWorkflow)[]> {
  const res = await send("GET", "/api/workflows");
  const json: { workflows: (Workflow | BrokenWorkflow)[] } = await res.json();
  return json.workflows;
}

/** Saves a new workflow, draft or not, and returns it with its webhook tokens. */
export async function createWorkflow(workflow: NewWorkflow): Promise<Workflow> {
  const res = await send("POST", "/api/workflows", workflow);
  return res.json();
}

export async function getWorkflow(id: string): Promise<Workflow> {
  const res = await send("GET", `/api/workflows/${id}`);
  return res.json();
}

/** Replaces the name, nodes and links of workflow `id` and returns it. */
export async function updateWorkflow(
  id: string,
  workflow: NewWorkflow,
): Promise<Workflow> {
  const res = await send("PATCH", `/api/workflows/${id}`, workflow);
  return res.json();
}

export async function deleteWorkflow(id: string): Promise<void> {
  await send("DELETE", `/api/workflows/${id}`);
}

/** Sends `body` unchanged to the webhook `token` addresses, returning the workflow run's id. */
export async function triggerWebhook(
  token: string,
  body: string,
): Promise<string> {
  const res = await fetch(`/api/webhooks/${token}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body,
  });
  const json = (await res.json().catch(() => ({}))) as {
    workflow_run_id?: string;
    error?: string;
  };
  if (!res.ok || json.workflow_run_id === undefined) {
    throw new Error(json.error ?? `webhook failed with ${res.status}`);
  }
  return json.workflow_run_id;
}

/** Starts a run of saved workflow `workflowId` from its cron trigger `node` now, returning the run's id. */
export async function runCronTrigger(
  workflowId: string,
  node: number,
): Promise<string> {
  const res = await fetch(`/api/workflows/${workflowId}/cron/${node}`, {
    method: "POST",
  });
  const json = (await res.json().catch(() => ({}))) as {
    workflow_run_id?: string;
    error?: string;
  };
  if (!res.ok || json.workflow_run_id === undefined) {
    throw new Error(json.error ?? `cron trigger failed with ${res.status}`);
  }
  return json.workflow_run_id;
}

export type WorkflowRunLog = {
  /** Numbers the run's lines from 1, in the order they were written. */
  seq: number;
  node_id: number | null;
  level: "info" | "error";
  value: unknown;
  logged_at: number;
};

export type WorkflowRun = {
  id: string;
  workflow_id: string;
  workflow_name: string | null;
  status: "running" | "completed" | "failed" | "cancelled";
  started_at: number;
  finished_at: number | null;
  /** Nodes whose prompts or model API calls are running. */
  running_nodes: number[];
  logs: WorkflowRunLog[];
  /** Null for runs saved before graphs were recorded. */
  nodes: WorkflowNode[] | null;
  /** Null for runs saved before graphs were recorded. */
  links: WorkflowLink[] | null;
};

export type WorkflowRunSummary = Omit<
  WorkflowRun,
  "running_nodes" | "logs" | "nodes" | "links"
>;

/** Every saved workflow run, most recently started first. */
export async function listWorkflowRuns(): Promise<WorkflowRunSummary[]> {
  const res = await send("GET", "/api/workflow-runs");
  const json: { workflow_runs: WorkflowRunSummary[] } = await res.json();
  return json.workflow_runs;
}

/** Asks workflow run `id` to stop. It then ends with status `cancelled`. */
export async function cancelWorkflowRun(id: string): Promise<void> {
  await send("POST", `/api/workflow-runs/${id}/cancel`);
}

export async function deleteWorkflowRun(id: string): Promise<void> {
  await send("DELETE", `/api/workflow-runs/${id}`);
}

/** Workflow run `id` with the lines of its log after line `after`. */
export async function getWorkflowRun(
  id: string,
  after = 0,
): Promise<WorkflowRun> {
  const res = await send("GET", `/api/workflow-runs/${id}?after=${after}`);
  return res.json();
}
