# Workflows

A workflow is a graph of nodes saved as files under `$SPARK_HOME/workflows/<workflow id>/`. A trigger node (a webhook, a cron schedule, another workflow, or a debug trigger run by hand) starts a **run**. Values then flow along links from node to node.

You can build and edit workflows without the web UI by writing these files directly. The server reads them from disk every time a run starts, so a change takes effect on the next run with no restart.

## Contents

1. [The Spark home directory](#1-the-spark-home-directory)
2. [Workflow files](#2-workflow-files)
3. [How a run executes](#3-how-a-run-executes)
4. [Node reference](#4-node-reference)
5. [config.yml and how nodes use it](#5-configyml-and-how-nodes-use-it)
6. [Harnesses](#6-harnesses)
7. [The TypeScript runtime](#7-the-typescript-runtime)
8. [Testing and debugging](#8-testing-and-debugging)
9. [Complete example](#9-complete-example)
10. [Checklist for a new workflow](#10-checklist-for-a-new-workflow)

---

## 1. The Spark home directory

```text
$SPARK_HOME/                      # default ~/.spark
├── config.yml                    # server configuration (required)
├── tsconfig.json                 # written by the server: type-checks workflow TypeScript
├── tstypes.d.ts                  # written by the server: types of the runtime's globals
├── workflows/
│   └── <workflow id>/
│       ├── workflow.yaml         # nodes, their fields, and links (required)
│       ├── workflow.meta.yaml    # editor layout: positions, sizes, colors (optional)
│       ├── typescript_simple/<node id>.ts
│       ├── typescript/<node id>.ts
│       ├── handlebars/<node id>.hbs
│       ├── text/<node id>.txt
│       └── <any other folder>/   # your own shared code, e.g. typescript_library/*.ts
├── skills/<skill id>/            # saved skills: meta.yaml + contents/SKILL.md, …
├── system_prompts/<id>/          # saved system prompts (not used by workflow nodes)
├── data.db                       # runtime database: runs, logs, storage, webhook tokens (absent when Postgres is used)
└── workspaces/                   # per-run working directories, deleted when the run ends
```

- The server rewrites `tsconfig.json` and `tstypes.d.ts` on every start. Don't edit them.
- `data.db`, `workspaces/` and `tmp/` are runtime state. When the home directory is a git repository, put them in `.gitignore`:

  ```gitignore
  /data.db
  /workspaces
  /tmp
  ```

  Also ignore `node_modules` if you install TypeScript there to type-check.

### Git sync

When `auto_sync_git_home: true` is set in `config.yml` and `$SPARK_HOME/.git` exists, the server syncs the directory with git every 30 seconds:

1. If anything changed, it runs `git add --all` and then `git commit -m "spark: sync"`.
2. It runs `git pull --rebase --autostash`.
3. It runs `git push`.

What this means when you edit from another clone:

- **Getting changes in.** Push to the shared remote. The server pulls them within about 30 seconds.
- **Edits made in the web UI** come back to you as `spark: sync` commits. Pull before editing.
- **If a sync fails**, for example on a rebase conflict, the server prints the error on its stderr and tries again 30 seconds later. Keep commits small and avoid editing a workflow in the UI while you edit the same files elsewhere.
- **Ignore runtime state.** `git add --all` commits everything that is not ignored, so the `.gitignore` above is required.

---

## 2. Workflow files

### Workflow id

The folder name is the workflow's id:

- 1 to 64 characters, each a lowercase ASCII letter, a digit or `-`
- must not start with `-`
- must not be `new`

The web UI uses lowercase UUIDs, such as `5262df99-8f36-40fa-afdd-e6d7b6fbcd41`. A readable slug such as `issue-mention-bot` works equally well. Folders with invalid names are ignored.

### workflow.yaml

```yaml
name: issue-mention-bot           # required: display name
nodes:                            # required
  - id: 1                         # required: unsigned integer, unique in this workflow
    type: trigger_webhook         # required: see Node reference
    name: On issue comment        # optional: title shown in the editor
    fields:                       # optional: settings for this type of node
      enabled: true
links:                            # required (may be [])
  - from_node: 1
    from_output: on_event         # an output name of from_node
    to_node: 2
    to_input: input               # an input name of to_node
```

Unknown keys are rejected at every level except inside `fields`. A file that does not parse makes the workflow *broken*:

- it shows as an error in the web UI;
- webhook calls to it return HTTP 422;
- cron never fires it.

Field values are plain YAML or JSON values. A field set to `null`, or to an empty string, counts as not set.

### Code and text files

Four node types keep their main text in a file instead of in `fields.text`:

| Node type | File |
| --- | --- |
| `typescript_simple` | `typescript_simple/<node id>.ts` |
| `typescript` | `typescript/<node id>.ts` |
| `text_handlebars` | `handlebars/<node id>.hbs` |
| `text` | `text/<node id>.txt` |

A missing file means the text is empty. If both the file and `fields.text` exist, the file wins. Always use the file.

> **Saving from the web UI deletes stray files.** Each of these four folders is cleaned when the workflow is saved in the editor. Any file named `<digits>.<extension>` (for example `typescript_simple/12.ts`) is deleted unless a node of that type has that id.
>
> Put shared code in a folder of your own, such as `typescript_library/`. Name files in it with something other than a bare number. Other folders are never touched.

### workflow.meta.yaml (layout)

This file is optional. It only affects how the editor draws the graph. Nodes missing from it are drawn at `(0, 0)` on top of each other, so add an entry for every node you create:

```yaml
nodes:
  1: { x: 100, y: 200, width: 200, height: 60 }
  2: { x: 400, y: 200, width: 450, height: 300 }
```

- Each entry needs `x` and `y`.
- `width` and `height` are optional and must be given together. Without them a node takes its default size.
- `color` (the title bar) and `bgcolor` (the body) are optional CSS color strings.
- `collapsed: true` draws the node collapsed to its title. It defaults to `false`.
- Lay nodes out left to right in the order data flows, about 300–500 px apart.

### Editor round-trips

The editor rewrites `workflow.yaml` and `workflow.meta.yaml` whenever someone saves the workflow in the UI:

- Fields the editor does not know are dropped.
- Missing optional fields are written out explicitly. For example, `agent_harness` nodes gain `prompt: null` and `skills: []`.

An editor tab that was opened before you changed the files overwrites your change if it saves.

---

## 3. How a run executes

### What runs

A run starts from one trigger node. Only these nodes take part:

- every node reachable downstream from that trigger;
- every node that feeds into one of those, unless it is downstream of another trigger.

Links leaving *other* trigger nodes, and links leaving hook nodes, are ignored, so one workflow can hold several triggers that share nodes. For example, with two triggers merged into one Merge node, a filter node between the other trigger and the Merge does not run. Nodes connected to neither are not part of the run.

### Planning

Before any node runs, the server checks the whole run. Any of these problems fails the run immediately, with a log line naming the node:

- a link that uses an input or output the node does not have;
- a required field that is missing or has the wrong type;
- a harness or model API that is not in `config.yml`;
- an unsupported thinking level;
- two links into one input.

### Firing rules

- **Values are JSON.** Every output carries one JSON value: an object, array, string, number, boolean or `null`.
- **Starting nodes.** The trigger fires once with the run's *event*. Any node in the run with no linked inputs also fires once at the start, with `null` as its input. `text` and `merge` nodes are exceptions.
- **Waiting for inputs.** A node fires when every one of its linked inputs has a value waiting.
  - Values queue on each input in order.
  - If a node's inputs receive several values, it fires once per complete set.
  - An input whose upstream never produces a value blocks the node forever. That is not an error: the run just ends without running it.
- **Fan-out.** One output may link to any number of inputs, and each receives the value.
- **One link per input.** An input may have at most one link into it, except on a `merge` node.
- **One node at a time.** Nodes run sequentially, in the order they become ready. There is no parallelism within a run. Separate runs do run concurrently.
- **Ending.** A run ends when nothing is left to fire. Its status is then `completed`. It ends early on the first error (`failed`) or on cancellation (`cancelled`). If the workflow has hooks for that outcome, the run is `finalizing` while they run, then takes that status. See [Hooks](#hooks).
- **Limit.** A run may start at most 1000 node runs. One more fails it, which stops runaway loops.

### Stopping a branch or a run

| Mechanism | Effect |
| --- | --- |
| `node.skip()` in TypeScript | This node outputs nothing, so the nodes after it on this path don't fire. The run continues and can still end `completed`. |
| `session.cancel()` in TypeScript | The run ends as `cancelled` once this node stops. |
| `session.cancel({ silent: true })` | As above, and the run and its logs are deleted, leaving no record. Use it to ignore webhook events that are not for this workflow. |
| A `typescript` node returning `null` or `{}` | No output fires. |
| Cancel in the UI, `POST /api/workflow-runs/<id>/cancel` or `spark.cancelWorkflowRun(id)` from another run | The current node finishes, but a running agent task is cancelled. No further node starts. |
| `?concurrency_key=<key>` on a webhook call | Cancels the running run of the same workflow that has the same key. The new run starts once the old one has stopped. This claims the key `<workflow id>::<key>`, shared with `spark.concurrency.claim`. |
| `await spark.concurrency.claim(key)` in TypeScript | Cancels the running run, of any workflow, that holds `key`, and resolves once it has stopped. The wait does not count toward the node's 30 s limit. This run then holds `key` until it ends. Keys are server-wide: write `` `${workflow.workflow_id}::${id}` `` to keep one to this workflow. Nodes before the claim can overlap with the old run, so claim in the first node. |

### Hooks

Hook nodes run cleanup once a run's other nodes have stopped. Use them for work that must happen however the run ends, such as deleting a branch or a container the run created.

- `hook_on_finish` fires when the run ends `completed` or `cancelled`, with the event `{}`.
- `hook_on_error` fires when the run ends `failed`, with the event `{ "message": "<the error>", "node_id": <the node that failed> }`.

How hooks run:

- **What runs.** Each hook is planned like a trigger: the nodes it leads to, and the nodes feeding those. A normal run ignores links leaving hook nodes. If a workflow has several hooks of the firing kind, they run one after another, in the order `workflow.yaml` lists them.
- **When.** Hooks start once the run's nodes have stopped. They don't run when the run never started a node, for example when it was cancelled while waiting for a concurrency key or its plan was broken. They also don't run after `session.cancel({ silent: true })`.
- **Without blocking.** Before the hooks start, the run gives up its concurrency keys, so a run that replaced it starts right away.
- **Status.** The run is `finalizing` while its hooks run. It then ends with the status its nodes ended with.
- **Shared state.** Hooks see the run's workspace and its `session.storage`. The workspace is deleted after the hooks finish.
- **Failure.** A hook that fails is logged as an error. It doesn't change the run's status and never fires `hook_on_error`. The remaining hooks still run.
- **Cancelling.** Cancelling a `finalizing` run, from the UI, the API or `spark.cancelWorkflowRun`, stops its hooks. Claims on concurrency keys can't cancel hooks.
- **Restrictions.** In a hook, `spark.concurrency.claim()` throws, and `session.cancel()` fails the node.

### Run workspace

Each run gets a fresh directory, `$SPARK_HOME/workspaces/<run id>/workdir`. Every `agent_harness` node and every TypeScript `$` command in the run works in it. Agents can therefore leave files, such as a cloned repository, for later nodes.

The whole workspace is deleted when the run ends. Anything you need afterwards must go somewhere else, for example a push, an API call or `workflow.storage`.

---

## 4. Node reference

Each entry lists the node's inputs, its outputs, and its `fields` in `workflow.yaml`. Input and output names are exact strings, so watch the spaces, as in `system prompt`.

### `trigger_webhook`: Trigger (Webhook)

Starts a run when its webhook URL receives a `POST`.

| | |
| --- | --- |
| Inputs | none |
| Outputs | `on_event`: the event |
| Fields | `enabled` (bool, default `true`): when `false`, calls return HTTP 409 |

The event:

```jsonc
{
  "method": "POST",
  "headers": { "content-type": "application/json", "x-gitea-event": "issue_comment" },
  "query": "concurrency_key=abc",  // raw query string, or null
  "body": { }                      // parsed JSON, or the body as a string if it is not JSON
}
```

- Header names are lowercase. Repeated headers are joined with `, `.
- Some headers are removed before the workflow sees them:
  - `authorization`, `proxy-authorization` and `cookie`;
  - any header whose name contains `token`, `secret`, `signature` or `key`.

  This means a workflow cannot verify webhook signatures.
- `query` is the raw string, not an object.
- The body may be at most 1 MiB.

**Webhook URL.** The URL is `POST <server>/api/webhooks/<token>`. The token is 64 hex characters.

- The server creates the token and stores it in the database, not in the workflow files. It does so the first time the workflow is read through the API, for example when someone opens it in the web UI. Copy the URL from the trigger's settings in the editor sidebar.
- Tokens don't travel with the git repository. A server with a different database gives the same trigger a different URL.
- Responses:

  | Status | Body or meaning |
  | --- | --- |
  | 200 | `{"workflow_run_id": "<id>"}`. The run continues in the background. |
  | 404 | unknown token |
  | 409 | trigger disabled |
  | 413 | body too large |
  | 422 | `workflow.yaml` is broken |
  | 503 | server shutting down |

### `trigger_cron`: Trigger (Cron)

Starts a run each minute its schedule matches.

| | |
| --- | --- |
| Inputs | none |
| Outputs | `on_event`: always `{}` |
| Fields | `schedule` (string): a 5-field cron expression, `minute hour day-of-month month day-of-week`, evaluated in **UTC**. <br>`enabled` (bool, default `true`). |

- Each field accepts `*`, numbers, ranges (`1-5`), lists (`1,15`) and steps (`*/10`, `0-30/5`).
- Months accept `JAN`–`DEC`. Weekdays accept `SUN`–`SAT`, and both `0` and `7` mean Sunday.
- If both day-of-month and day-of-week are restricted, a day matches when either one matches.
- A blank schedule never fires. An invalid schedule is reported on the server's stderr and never fires.

Example: `0 9 * * MON-FRI` runs at 09:00 UTC on weekdays.

### `trigger_debug`: Trigger (Debug)

Starts a run only when triggered by hand from the editor sidebar. It has no URL and no schedule.

| | |
| --- | --- |
| Inputs | none |
| Outputs | `on_event`: the body typed in the sidebar, as parsed JSON, or as a string if it is not JSON |
| Fields | none |

The body is not saved with the workflow.

### `trigger_programmatic`: Trigger (Programmatic)

Starts a run when a [`start_workflow`](#start_workflow-start-workflow) node, in this or any other workflow, names it. It can also be triggered by hand from the editor sidebar, with or without a name.

| | |
| --- | --- |
| Inputs | none |
| Outputs | `body`: the body it was sent, as JSON or as a string |
| Fields | `name` (string): what `start_workflow` nodes refer to it by. Must be unique across all workflows. Without one, no `start_workflow` node can start it. |

This `name` is inside `fields`. It is not the node's own `name`, which is only its title in the editor.

### `hook_on_finish`: Hook (On Finish)

Starts the hook run once the run ends `completed` or `cancelled`. See [Hooks](#hooks).

| | |
| --- | --- |
| Inputs | none |
| Outputs | `event`: always `{}` |
| Fields | none |

### `hook_on_error`: Hook (On Error)

Starts the hook run once the run ends `failed`. See [Hooks](#hooks).

| | |
| --- | --- |
| Inputs | none |
| Outputs | `event`: `{ "message": string, "node_id": number }`, the error and the node that failed |
| Fields | none |

### `text`: Text

A constant string, such as a system prompt.

| | |
| --- | --- |
| Inputs | none |
| Outputs | `text`: the file's contents |
| File | `text/<id>.txt` |

A Text node never fires on its own. Instead, its text is handed to every firing of the node it links to. Its link fills that input, so no other link may enter the same input. A Text node cannot link into a `merge` node.

### `text_handlebars`: Text (Handlebars)

Renders a [Handlebars](https://handlebarsjs.com/guide/) template.

| | |
| --- | --- |
| Inputs | `input` |
| Outputs | `output`: the rendered string |
| File | `handlebars/<id>.hbs` |

- If the input is an object, its keys are the template's variables. If the input is a string, the template sees it as `{{input}}`.
- Output is **not** HTML-escaped.
- `{{#if}}`, `{{#each}}`, `{{#with}}` and the other built-in helpers work. There are no custom helpers.
- A template that fails to render fails the run.

### `typescript_simple`: TypeScript (Simple)

Runs a TypeScript function once for each value it receives.

| | |
| --- | --- |
| Inputs | `input` |
| Outputs | `output`: the function's return value |
| File | `typescript_simple/<id>.ts` |

```ts
export default async function (input: { body: { action: string } }) {
  if (input.body.action !== "created") node.skip()
  return { action: input.body.action }
}
```

- `undefined` and anything else with no JSON form becomes `null`.
- A thrown error fails the run.

See [the TypeScript runtime](#7-the-typescript-runtime).

### `typescript`: TypeScript (branching)

Like `typescript_simple`, but with any number of named outputs. The returned object decides which outputs fire.

| | |
| --- | --- |
| Inputs | `input` |
| Outputs | the names listed in `fields.outputs` |
| Fields | `outputs` (list of strings, **required**). The editor defaults to `[a, b]`. |
| File | `typescript/<id>.ts` |

```yaml
- id: 5
  type: typescript
  name: Route by event
  fields:
    outputs: [issue, comment]
```

```ts
export default function (event: { headers: Record<string, string>; body: unknown }) {
  switch (event.headers["x-gitea-event"]) {
    case "issues": return { issue: event.body }
    case "issue_comment": return { comment: event.body }
    default: return null             // nothing fires
  }
}
```

- Each key of the returned object fires the output of that name with the key's value, even if the value is `null`.
- Outputs whose names are missing from the object don't fire.
- Returning `null`, `undefined` or `{}` fires nothing.
- Returning a key that is not in `outputs` fails the run, as does returning a non-object such as a string, number or array.

### `agent_harness`: Agent Harness

Runs an agent CLI as a task in the run's workspace and outputs its final answer.

| | |
| --- | --- |
| Inputs | `prompt`, `title`, `harness`, `model`, `thinking level`, `system prompt`, `replace system prompt` (with spaces, not underscores). When linked, each one replaces the field of the same name. |
| Outputs | `response`: the text of the agent's last assistant message, or `""` |
| Fields | see below |

| Field | Type | Meaning |
| --- | --- | --- |
| `harness` | string, **required** | Name of a harness in `config.yml`. See [Harnesses](#6-harnesses). |
| `model` | string | Model id. For `pi`, use `provider/model-id`, e.g. `prospecta/deepseek-flash`. Unset means the harness default. |
| `thinking_level` | string | One of `off`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`. Unset means the harness default. |
| `prompt` | string | Prompt text, used when nothing is linked into `prompt`. If neither is set, the prompt is the run's event as JSON. |
| `title` | string | Task title shown in the UI. |
| `system_prompt` | string | Added to the harness's own system prompt. |
| `replace_system_prompt` | bool | Replace the harness's system prompt instead of adding to it, where the harness supports that. |
| `skills` | list of strings | Ids of saved skills, from `$SPARK_HOME/skills/<id>/`, to install for this task. |
| `env` | map of string → string | Extra environment variables. `${NAME}` in a value is replaced by `workflows.env.NAME` from `config.yml`. If `NAME` is not there, the run fails. |

- **Linked values.** A linked string is used as it is. Any other JSON value is serialized to text.
  - `null` or `""` linked into `model` or `thinking level` means the harness default.
  - `replace system prompt` takes `true` or `false`, as a boolean or a string. Anything else fails the run.
  - Linked values are checked when the node runs, not before the run starts. An unknown harness or unsupported thinking level fails the run then.
  - The `harness` field is required even when `harness` is linked.
- **Tasks.** Each firing creates a task, visible at `/prompt/<task id>` and in the run's **Tasks** tab. If the task fails, the run fails. If it is aborted, the run ends as `cancelled`.
- **Environment.** The agent process inherits the server's environment. It also gets:
  - `TMPDIR`, `TMP` and `TEMP`, pointing into the run's workspace;
  - the node's `env`;
  - `SPARK_WORKFLOW_RUN_ID` and `SPARK_WORKFLOW_ID`;
  - `SPARK_PUBLIC_URL`, when `public_url` is set.
- **Permissions.** The agent runs with permission prompts turned off, so treat it as having full shell access to the server user's account.

Example from a working workflow:

```yaml
- id: 10
  type: agent_harness
  fields:
    harness: pi
    model: prospecta/deepseek-flash
    thinking_level: low
    env:
      GITEA_TOKEN: ${GITEA_TOKEN}     # from workflows.env in config.yml
```

### `model_api`: Model API

Sends one prompt directly to a model HTTP API. It is cheaper and faster than an agent, but has no tools.

| | |
| --- | --- |
| Inputs | `prompt`, `system prompt` |
| Outputs | `response`: the response text |

| Field | Type | Meaning |
| --- | --- | --- |
| `api` | string, **required** | Name of an entry in `model_apis` in `config.yml`. |
| `model` | string, required at run time | Model id, as the API expects it. |
| `thinking_level` | string | One of `off` (the default), `low`, `medium`, `high`. |
| `max_output_tokens` | integer | Default `4096`. |
| `temperature` | number | Unset means the API default. |
| `prompt` | string | Used when nothing is linked into `prompt`. If neither is set, the prompt is the event as JSON. |
| `system_prompt` | string | |

### `start_workflow`: Start Workflow

Starts a run from the [`trigger_programmatic`](#trigger_programmatic-trigger-programmatic) node with the same `name`, then goes on without waiting for it.

| | |
| --- | --- |
| Inputs | `body`: what the trigger outputs. The node only runs when this is linked to a node downstream of a trigger or hook; a `text` node alone does not start it. |
| Outputs | none |
| Fields | `name` (string, **required**): the `name` field of the trigger to start, matched exactly |

```yaml
# In the calling workflow
- id: 4
  type: start_workflow
  fields:
    name: deploy

# In the workflow it starts
- id: 1
  type: trigger_programmatic
  fields:
    name: deploy
```

- **Body.** A string that is valid JSON arrives parsed, so `"{\"a\":1}"` arrives as an object and `"42"` as a number. Any other string arrives as text.
- **Lookup.** The name is looked up each time the node fires, in the saved workflows. Broken workflows are skipped. If no trigger has the name, or more than one does, the node fails the run.
- **Separate runs.** The started run has its own workspace, log and status. Cancelling or failing either run does not affect the other. The calling run logs the id of the run it started, and links to it in its **Tasks** tab.
- **Hooks.** It can be used in a [hook](#hooks), for example to start an alert workflow when a run fails.
- **No loop protection.** Workflows that start each other, or themselves, go on forever. The 1000-node-run limit applies to each run separately.

### `debug_log`: Log

Writes its input to the run's log. Use it to inspect values while building a workflow.

| | |
| --- | --- |
| Inputs | `input` |
| Outputs | none in the editor |

### `merge`: Merge

Passes on every value that reaches any of its inputs, one firing per value. Use it to join branches into one path.

| | |
| --- | --- |
| Inputs | any names. The editor uses `a`, `b`, `c`, … and keeps one free input. |
| Outputs | `output` |
| Fields | `inputs` (list of strings): the editor's input names. Write it so the editor shows the inputs you link. |

```yaml
- id: 8
  type: merge
  fields:
    inputs: [a, b, c]       # one more than the links in use, as the editor keeps a free one
```

Unlike other nodes, a Merge does not wait for all of its inputs, and several links may enter one input. A `text` node cannot link into it.

### `loop`: Loop

Counts the values it receives in this run, which lets you build bounded cycles such as retries.

| | |
| --- | --- |
| Inputs | `input` |
| Outputs | `output`, `break` |
| Fields | `iterations` (non-negative integer, **required**) |

- Values 1 through `iterations` are passed on to `output`.
- Value `iterations + 1` is passed on to `break`.
- Any later value is dropped.

To retry, link a node downstream of `output` back into the Loop's `input`. For example, a `typescript` node can route a failed result back to the Loop and a successful one onward. The 1000-node-run limit still applies.

### `or_default`: Or Default

Passes its input on, or outputs a fixed text when the input is `null`.

| | |
| --- | --- |
| Inputs | `input` |
| Outputs | `output`: the input, or `text` if the input is `null` |
| Fields | `text` (string): the default. Empty if missing. |

```yaml
- id: 9
  type: or_default
  fields:
    text: "No description"
```

- A TypeScript node that returns `undefined` outputs `null`, so it gets the default too.
- `""`, `0`, `false` and empty objects are passed on unchanged.
- The default is always output as a string, even if it holds JSON.
- An upstream node that outputs nothing, such as one that called `node.skip()`, does not trigger the default: this node never fires.

---

## 5. config.yml and how nodes use it

`$SPARK_HOME/config.yml` is read once, at startup. After editing it on disk, restart the server. Saving it from the **Settings** page instead takes effect immediately.

```yaml
auto_detect_harnesses: true        # add `pi` and `claude` harnesses found on PATH (default true)
auto_sync_git_home: true           # git commit/pull/push $SPARK_HOME every 30 s (default false)
public_url: "https://agents.example.com"   # how the server is reached from outside
log_retention_days: 30             # delete finished runs and tasks after N days (default: keep)

harnesses:                         # see Harnesses
  - name: claude/sonnet
    kind: claude
    bin: /usr/local/bin/claude
    models: [sonnet]

model_apis:                        # used by model_api nodes
  - name: deepseek
    api: chat-completions          # chat-completions | responses | messages
    base_url: https://api.deepseek.com/v1
    api_key: "${env.DEEPSEEK_TOKEN}"

workflows:
  heap_limit: 256                  # MiB of memory each TypeScript node may use (default 256)
  env:                             # read-only values shared by every workflow
    GITEA_TOKEN: "${env.GITEA_TOKEN}"
    GITEA_SERVICE_ACCOUNT_ID: 152
```

**`${env.NAME}`** in any string value is replaced, when the config loads, by the server process's environment variable `NAME`. If the variable is not set, the server fails to start. Use it for every secret, so that `config.yml` can be committed safely.

### How workflow nodes see the config

| Config | Seen as |
| --- | --- |
| `workflows.env.NAME` | In TypeScript: `await workflow.env.getString("NAME")`, or `getInt`, `getFloat`, `getJSON`. Non-string values read as JSON text. |
| `workflows.env.NAME` | In `$` shell commands: the environment variable `NAME` |
| `workflows.env.NAME` | In an `agent_harness` node's `env` field: `${NAME}` (no `env.` prefix) |
| `public_url` | In TypeScript: `spark.public_url`, or `null` when unset. In agent tasks: `$SPARK_PUBLIC_URL`. |
| `harnesses[].name` | The `harness` field of `agent_harness` |
| `model_apis[].name` | The `api` field of `model_api` |
| `workflows.heap_limit` | The memory limit of every TypeScript node |

`workflows.env` is shared by **all** workflows. Prefix keys per integration, for example `GITEA_TOKEN` or `SLACK_WEBHOOK_URL`. To add a secret a workflow needs:

1. Add the variable to the server's environment.
2. Reference it in `workflows.env` as `"${env.NAME}"`.
3. Restart the server.
4. Read it with `workflow.env`, or pass it to an agent through its node's `env` field.

---

## 6. Harnesses

A harness is an agent CLI that Spark can start. An `agent_harness` node chooses one by the `name` it has in `config.yml`.

```yaml
harnesses:
  - name: claude            # what agent_harness.harness refers to
    kind: claude            # pi | claude | codex | opencode | acp
    bin: /usr/local/bin/claude
    models: [sonnet, opus]  # optional: models offered in the editor, for CLIs that can't list their own
    args: []                # optional: extra arguments, e.g. the flag that makes an ACP agent speak ACP
  - name: gemini
    kind: acp
    bin: /usr/local/bin/gemini
    args: [--experimental-acp]
```

With `auto_detect_harnesses: true`, harnesses named `pi` and `claude` are added automatically when those binaries are on the server's `PATH`. A configured harness with the same name takes precedence. `GET /api/harnesses` lists the configured harnesses and their models.

What each kind supports:

| Kind | `model` | `thinking_level` | `system_prompt` | `replace_system_prompt` | Skills folder in the workspace |
| --- | --- | --- | --- | --- | --- |
| `pi` | yes, as `provider/model-id` | all levels | yes | yes | `.pi/skills/` |
| `claude` | yes | `low` to `max`. `off` and `minimal` fail. | yes | yes | `.claude/skills/` |
| `codex` | yes | `minimal` to `max`. `off` fails. | yes | always appended | `.agents/skills/` |
| `opencode` | no, setting it fails the node | no | no | — | `.opencode/skills/` |
| `acp` | no, setting it fails the node | no | no | — | `.agents/skills/` |

Every harness runs in the run's workspace (`workspaces/<run id>/workdir`), with permission prompts skipped. Each `agent_harness` firing is a separate agent session: the agent does not remember earlier nodes. Pass context forward in the prompt, or through files in the workspace.

**Skills.** A saved skill lives in `$SPARK_HOME/skills/<id>/`:

- `meta.yaml` holds `name: <skill-name>`;
- `contents/` holds the skill's files, which must include `SKILL.md`.

List the skill's `<id>` in a node's `skills` field. The skill is then copied to `<skills folder>/<skill-name>/` in the workspace before the agent starts.

---

## 7. The TypeScript runtime

`typescript` and `typescript_simple` nodes run in an embedded QuickJS engine, not in Node.js or Deno.

### Module shape

```ts
// typescript_simple/4.ts
export default async function (input: MyInput): Promise<MyOutput> { … }
```

- The file is an ES module whose **default export** is a function. The function may be sync or async.
- It receives the node's `input` value, already parsed from JSON. An unlinked input is `null`.
- Its return value crosses back as JSON.
- Types are stripped before running, and **nothing type-checks at run time**. A type error only shows up if you run `tsc`, as described in [Type-checking](#type-checking).
- Each firing gets a fresh engine. Module-level variables do not survive between firings. Use storage instead.

### Limits

| Limit | Value |
| --- | --- |
| Time | 30 s for each node firing, including time spent awaiting `fetch`, `$` or timers, but not time `spark.concurrency.claim` spends waiting for the old run to stop |
| Memory | `workflows.heap_limit` MiB (default 256). `fetch` bodies and `$` output count against it. |
| Stack | 256 KB |

When a node passes a limit, it is stopped and the run fails. Hand long-running work to an `agent_harness` node.

### Globals

Only the ECMAScript standard library and the globals below exist. There is no `process`, `require`, `Buffer`, filesystem or Node or DOM API beyond what is listed. `$SPARK_HOME/tstypes.d.ts` declares all of them exactly.

| Global | Use |
| --- | --- |
| `console.log` / `info` | Writes to the run log. Objects are printed as indented JSON. |
| `console.error` / `warn` | Writes to the run log as an error. This does not fail the run. |
| `fetch(url, init)` | HTTP requests. `init` takes `method`, `headers`, `body` (string, `ArrayBuffer` or `Uint8Array`) and `redirect`. The response body is read whole, up to 64 MiB. `text()`, `json()` and `arrayBuffer()` can each be called once. A network failure rejects with a `TypeError`. An HTTP error status still resolves, so check `response.ok`. There are no streams, and `signal` is ignored. |
| `Headers` | Standard, case-insensitive. |
| `` $`cmd ${arg}` `` | Runs a program. See [Shell](#shell-) below. |
| `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` | Timers fire only while the function is still running, so `await` a promise that the timer resolves. |
| `Event`, `CustomEvent`, `EventTarget`, `AbortController`, `AbortSignal` | Web-standard, without a DOM tree. |
| `node.skip()` | Ends this node with no output. Throws, and takes effect even if the throw is caught. |
| `session.workflow_run_id` | The id of this run. |
| `session.storage` | Key/value store shared by all nodes of **this run**, which ends with the run. |
| `session.cancel({ silent? })` | Ends the run as cancelled. With `silent: true`, also deletes the run. Throws, and takes effect even if caught. In a [hook](#hooks), fails the node instead. |
| `session.setTitle(title)` | Async. Renames this run in the Tasks list and on its page, in place of the workflow's name. Rejects an empty title with a `TypeError`. A later call replaces the title. |
| `workflow.storage` | Key/value store for **this workflow**, kept across runs in the database (not in git). |
| `workflow.env` | Read-only `workflows.env` from `config.yml`. |
| `workflow.workflow_id` | This workflow's id. |
| `spark.public_url` | `public_url` from `config.yml`, or `null` |
| `spark.concurrency.claim(key)` | Async. Makes this run the holder of `key`. See [Stopping a branch or a run](#stopping-a-branch-or-a-run). Throws in a [hook](#hooks). |
| `spark.cancelWorkflowRun(id)` | Async. Cancels another running workflow run, of any workflow, as the UI's cancel does. Resolves `true` when it was running, otherwise `false` (also for an agent task's id). Rejects for this node's own run: use `session.cancel()`. |

### Storage API

`workflow.storage` and `session.storage` have the same methods, and all of them are async:

```ts
await workflow.storage.setString("last_seen", "42")
await workflow.storage.setInt("count", 3)          // rejects with TypeError if not an integer
await workflow.storage.setFloat("ratio", 0.5)
await workflow.storage.setJSON("state", { a: 1 })
await workflow.storage.getString("last_seen")      // string | null
await workflow.storage.getInt("count")             // number | null; TypeError if not an integer
await workflow.storage.getJSON<{ a: number }>("state")
await workflow.storage.removeItem("state")
await workflow.storage.clear()
```

Items are stored as text, and a missing key reads as `null`. `workflow.env` has only the getters.

Use `session.storage` to pass values between nodes that aren't linked. For example, one node stores the id of a progress comment, and a node at the end of the run deletes the comment.

### Shell (`$`)

```ts
const out = await $`git clone ${url} repo`
const log = await $({ cwd: "repo" })`git log --oneline -5`
const res = await $({ nothrow: true, env: { FOO: "1" }, input: "stdin text" })`some-tool --flag`
res.exitCode; res.stdout; res.stderr; res.lines(); res.json()
```

- **No shell.** Pipes, globs, redirects and `&&` do not work. Run `` $`sh -c ${script}` `` if you need them.
- **Arguments.** Literal text is split on whitespace. Each `${value}` stays one argument, so values never need quoting. An array becomes one argument per item.
- **Working directory.** Commands run in the run's workspace `workdir`. A relative `cwd` resolves against it.
- **Environment.** Commands get `PATH`, `HOME`, `TMPDIR`/`TMP`/`TEMP` and every `workflows.env` value, plus any `env` you pass. Nothing else of the server's environment is inherited.
- **Exit status.** A non-zero exit rejects with a `ShellError`, whose `.output` holds the result, unless `nothrow: true` is set. A program that cannot start rejects with a `TypeError`.
- **Output size.** stdout and stderr are read whole, up to 64 MiB each.

### Imports

A node can import other files, including shared code kept in the workflow folder:

```ts
import type { GiteaWebhookEvent } from "../typescript_library/gitea.ts"   // type-only: removed before running
import { parseMention } from "../lib/mentions.ts"                         // a real import
```

- Only static imports work, by a relative path that starts with `./` or `../` and includes the extension (`.ts`, `.mts`, `.js` or `.mjs`). Package names and dynamic `import()` don't work.
- An imported file must be inside `$SPARK_HOME`, after following symlinks.
- `import type` declarations are removed before running and never read. They are always safe to use.
- A relative import resolves from the folder of the file it is written in, both at run time and under `tsc`. For a node, that is its node-type folder (`workflows/<id>/typescript_simple/` or `workflows/<id>/typescript/`), so `../../../` reaches `$SPARK_HOME`.

### Type-checking

The server writes `tsconfig.json` and `tstypes.d.ts` to `$SPARK_HOME`. They cover `workflows/**/*.ts` with `strict` mode and the runtime's globals. Run this from `$SPARK_HOME`:

```sh
npx -p typescript tsc -p .
```

Type-check before committing TypeScript changes. Because types are stripped at run time, `tsc` is the only check you get.

### Errors

If a node throws or rejects, the run fails. The error message and stack trace are written to the run log, under the name `node-<id>.ts`. A syntax error fails the run with the compiler's diagnostics.

---

## 8. Testing and debugging

- **Run from the editor.** Open `/workflows/<id>` and use the trigger's **Run** button in the sidebar.
  - It runs the editor's current, *unsaved* graph.
  - A webhook trigger runs with a body you type, giving the event `{method: "POST", headers: {}, query: null, body}`.
  - A cron trigger runs with `{}`.
  - A debug or programmatic trigger runs with the body you type as its output.
- **Call the webhook directly**, for example `curl -X POST -H 'content-type: application/json' -d @event.json <server>/api/webhooks/<token>`. The response contains `workflow_run_id`.
- **Watch the run** at `/workflow-runs/<run id>`:
  - the graph highlights the running node;
  - the **Console** tab shows log lines;
  - the **Tasks** tab lists, in order, the nodes that ran, with a link to each agent task.
- **Inspect values** by linking any output into a `debug_log` node, or by calling `console.log` in TypeScript.
- **Read failures.** A run that fails before any node runs has a planning error, such as a bad link, field, harness or model API. Its log line names the node and the problem.
- **Embed status elsewhere.** `<public_url>/embed/workflows/<run id>` is a compact, embeddable status view. The example below posts it on the issue as a progress indicator.

---

## 9. Complete example

This workflow answers mentions in Gitea issue comments:

1. A webhook receives the comment event.
2. TypeScript filters the event and reshapes it.
3. A Handlebars template builds the prompt.
4. A Text node holds the system prompt.
5. An agent runs.
6. The result is logged.

`workflows/issue-mention-bot/workflow.yaml`:

```yaml
name: issue-mention-bot
nodes:
- id: 1
  type: trigger_webhook
  fields:
    enabled: true
- id: 2
  type: typescript_simple
  name: Filter and shape event
- id: 3
  type: text_handlebars
  name: User Prompt
- id: 4
  type: text
  name: System Prompt
- id: 5
  type: agent_harness
  fields:
    harness: pi
    model: prospecta/deepseek-flash
    thinking_level: low
    env:
      GITEA_TOKEN: ${GITEA_TOKEN}
- id: 6
  type: debug_log
links:
- { from_node: 1, from_output: on_event, to_node: 2, to_input: input }
- { from_node: 2, from_output: output,   to_node: 3, to_input: input }
- { from_node: 3, from_output: output,   to_node: 5, to_input: prompt }
- { from_node: 4, from_output: text,     to_node: 5, to_input: system prompt }
- { from_node: 5, from_output: response, to_node: 6, to_input: input }
```

`workflows/issue-mention-bot/workflow.meta.yaml`:

```yaml
nodes:
  1: { x: 100,  y: 200, width: 200, height: 60 }
  2: { x: 400,  y: 200, width: 500, height: 400 }
  3: { x: 1000, y: 400, width: 450, height: 300 }
  4: { x: 1000, y: 100, width: 450, height: 250 }
  5: { x: 1550, y: 200, width: 320, height: 430 }
  6: { x: 1950, y: 200 }
```

`workflows/issue-mention-bot/typescript_simple/2.ts`:

```ts
import type { WebhookEvent } from "../typescript_library/webhook_event.ts"

type CommentEvent = {
  action: string
  repository: { full_name: string }
  issue: { number: number; title: string; body: string }
  comment: { id: number; body: string; user: { login: string } }
}

export default async function (event: WebhookEvent<CommentEvent>) {
  // Not a new comment: drop the run without leaving a record
  if (event.headers["x-gitea-event"] !== "issue_comment" || event.body.action !== "created") {
    session.cancel({ silent: true })
  }
  if (!/(^|\s)@spark-bot\b/i.test(event.body.comment.body)) {
    session.cancel({ silent: true })
  }
  return {
    repo: event.body.repository.full_name,
    issue: event.body.issue.number,
    issue_title: event.body.issue.title,
    comment_author: event.body.comment.user.login,
    comment_body: event.body.comment.body,
  }
}
```

`workflows/issue-mention-bot/typescript_library/webhook_event.ts` is a shared type, never run:

```ts
export type WebhookEvent<TBody = unknown> = {
  method: string
  headers: Record<string, string>
  query: string | null
  body: TBody
}
```

`workflows/issue-mention-bot/handlebars/3.hbs`:

```handlebars
<context>
  <repo>{{repo}}</repo>
  <issue>{{issue}}</issue>
  <issue_title>{{issue_title}}</issue_title>
  <comment_author>{{comment_author}}</comment_author>
  <comment_body>
{{comment_body}}
  </comment_body>
</context>
```

`workflows/issue-mention-bot/text/4.txt`:

```markdown
You are a bot on Gitea. Someone mentioned you in an issue comment. Do what they ask, then reply on
the issue using the Gitea API with the token in $GITEA_TOKEN. Never print the token.
```

`config.yml` needs a `pi` harness, which `auto_detect_harnesses` provides when `pi` is on `PATH`. It also needs this entry:

```yaml
workflows:
  env:
    GITEA_TOKEN: "${env.GITEA_TOKEN}"
```

---

## 10. Checklist for a new workflow

1. Choose an id and create `workflows/<id>/`.
2. Write `workflow.yaml`.
   - Give every node an id that is unique in the workflow.
   - Every link must use an output and an input that the node types have. See the [node reference](#4-node-reference).
   - Give `typescript` nodes their `outputs` and `loop` nodes their `iterations`.
3. Write a code or text file for each `typescript_simple`, `typescript`, `text_handlebars` and `text` node, named `<folder>/<node id>.<ext>`.
4. Write `workflow.meta.yaml` with a position for every node.
5. Check that every `harness`, `api` and `${NAME}` you reference exists in `config.yml`. Add missing secrets to `workflows.env` and to the server's environment, and restart the server.
6. Type-check by running `npx -p typescript tsc -p .` in `$SPARK_HOME`.
7. Commit and push. With git sync on, the server picks the change up within about 30 seconds.
8. Open the workflow in the web UI to get the webhook URL, then trigger a test run and read its log.
