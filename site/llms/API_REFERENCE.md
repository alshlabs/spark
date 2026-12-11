# API reference

The HTTP API served by `spark serve`. Use it to run agents, follow their output, and manage workflows, workflow runs, skills, system prompts, users and the config. The web UI uses the same API.

To write workflows as files in `$SPARK_HOME` instead, read [WORKFLOWS.md](./WORKFLOWS.md).

## Contents

- [Conventions](#conventions)
- [Authentication](#authentication)
- [Endpoint index](#endpoint-index)
- [Harnesses and model APIs](#harnesses-and-model-apis)
- [Prompts](#prompts)
- [Prompt events](#prompt-events)
- [System prompts](#system-prompts)
- [Skills](#skills)
- [Workflows](#workflows)
- [Workflow runs](#workflow-runs)
- [Tasks](#tasks)
- [Webhooks](#webhooks)
- [Config](#config)
- [Users](#users)
- [Public endpoints](#public-endpoints)

---

## Conventions

- **Base URL:** `http://<host>:8088` by default. `spark serve --address <ip> --port <port>` changes it.
- **Bodies:** requests and responses are JSON. The one exception is the prompt event stream, which is NDJSON.
- **IDs:**
  - Prompt, workflow run and user ids are UUID v4 strings. A path id that is not a UUID returns `400` `{ "error": "id is not a UUID" }`.
  - Workflow, skill and system prompt ids are folder names in `$SPARK_HOME`. They are 1 to 64 characters of lowercase letters, digits and `-`, they don't start with `-`, and they aren't `new`. The server creates them as UUIDs, but a folder made by hand can have any valid name. An invalid one returns `400` (`invalid workflow id`, `invalid skill id` or `invalid system prompt id`).
- **Timestamps:** integers, milliseconds since the Unix epoch.
- **Errors:**

  | Status | Body | Meaning |
  | --- | --- | --- |
  | `400` | `{ "error": "..." }` | Malformed JSON, a missing or invalid field, an unknown query parameter, or an invalid id. |
  | `401` | `{ "error": "sign in to continue" }` | No valid API token or session. |
  | `403` | `{ "error": "your role does not allow this" }` | Your role can't use this endpoint. |
  | `404` | `{ "error": "..." }` | No resource with that id. |
  | `409` | `{ "error": "..." }` | The resource is in the wrong state, such as deleting a running prompt, or a name is taken. |
  | `422` | `{ "error": "..." }` | A workflow's files exist but can't be read as a workflow. |
  | `503` | `{ "error": "server is shutting down" }` | The server no longer starts new runs. |
  | `500` | Plain text, not JSON | An unexpected failure, such as a harness that couldn't start. |

  Branch on the status code. Error messages are written for people and may change.

---

## Authentication

Every endpoint except the [public ones](#public-endpoints) needs a credential: an API token or a session cookie.

For programs, use an API token. Create one on the web UI's Account page or with [`POST /api/me/tokens`](#post-apimetokens), then send it in the `Authorization` header:

```bash
SPARK=http://localhost:8088
curl -s -H "Authorization: Bearer $SPARK_TOKEN" $SPARK/api/me
```

When a request has an `Authorization` header, only the token is checked: a missing, malformed or unknown token returns `401`, even if a session cookie is also sent.

Without a token, sign in for a session cookie, `spark_session`, and send the cookie with every request. With curl, use a cookie jar:

```bash
curl -s -c /tmp/spark.cookies -X POST $SPARK/api/login \
  -H 'Content-Type: application/json' \
  -d "{\"username\": \"root\", \"password\": \"$SPARK_ROOT_PASSWORD\"}"

curl -s -b /tmp/spark.cookies $SPARK/api/me
```

- **API tokens** act as the user who created them, with that user's current role. They don't expire. They end when deleted, or when their user is deleted. Changing a password doesn't end them.
- **Sessions** last 24 hours. After that, requests return `401`; sign in again.
- **Root** is the user named by `SPARK_ROOT_USERNAME` (default `root`), with the password in `SPARK_ROOT_PASSWORD`. Root isn't stored in the database and can do everything.
- **Roles** of stored users, from least to most access: `Read`, `Write`, `Admin`. The [endpoint index](#endpoint-index) gives the least role each endpoint needs.

### `POST /api/login`

Request: `{ "username": "...", "password": "..." }`.

Response: `204`, with a `Set-Cookie` header carrying the session. A wrong username or password returns `401` `{ "error": "invalid username or password" }`.

### `POST /api/logout`

Ends the current session. With an API token there is no session to end. Response: `204`.

### `GET /api/me`

Response `200`: `{ "username": "root", "role": "Root" }`. `role` is `Read`, `Write`, `Admin` or `Root`.

### `PUT /api/me/password`

Request: `{ "current_password": "...", "new_password": "..." }`.

Response: `204`. The user's other sessions end; the current one stays. With an API token, every session ends. API tokens keep working.

Errors:
- `400`: the new password is empty.
- `403`: the current password is wrong, or you are root. Root's password comes from `SPARK_ROOT_PASSWORD`.

### `GET /api/me/tokens`

Response `200`: your API tokens, newest first. The secrets aren't returned.

```json
[{ "id": "7c1e...", "name": "CI pipeline", "created_at": 1765238400000 }]
```

### `POST /api/me/tokens`

Request: `{ "name": "CI pipeline" }`. The name is trimmed and must be 1 to 100 characters, otherwise `400`.

Response `201`: the token, with its secret in `token`. This is the only time the secret is returned; store it.

```json
{ "id": "7c1e...", "name": "CI pipeline", "created_at": 1765238400000, "token": "spark_9f2c...64 hex characters" }
```

### `DELETE /api/me/tokens/:id`

Deletes one of your API tokens. Requests using it return `401` from then on. Response: `204`. Errors: `404` for an unknown id or another user's token.

---

## Endpoint index

| Method and path | Least role | Section |
| --- | --- | --- |
| `GET /api/healthy/live` | none | [Public endpoints](#public-endpoints) |
| `POST /api/login` | none | [Authentication](#authentication) |
| `POST /api/webhooks/:token` | none | [Webhooks](#webhooks) |
| `GET /api/embed/prompts/:id` | none | [Public endpoints](#public-endpoints) |
| `GET /api/embed/workflow-runs/:id` | none | [Public endpoints](#public-endpoints) |
| `GET /api/me`, `POST /api/logout`, `PUT /api/me/password` | Read | [Authentication](#authentication) |
| `GET /api/me/tokens`, `POST /api/me/tokens`, `DELETE /api/me/tokens/:id` | Read | [Authentication](#authentication) |
| `GET /api/harnesses`, `GET /api/model-apis` | Read | [Harnesses and model APIs](#harnesses-and-model-apis) |
| `POST /api/prompts`, `GET /api/prompts`, `GET /api/prompts/:id`, `POST /api/prompts/:id/cancel` | Read | [Prompts](#prompts) |
| `DELETE /api/prompts/:id` | Write | [Prompts](#prompts) |
| `GET /api/system-prompts`, `GET /api/system-prompts/:id` | Read | [System prompts](#system-prompts) |
| `POST /api/system-prompts`, `PATCH /api/system-prompts/:id`, `DELETE /api/system-prompts/:id` | Write | [System prompts](#system-prompts) |
| `GET /api/skills`, `GET /api/skills/:id` | Read | [Skills](#skills) |
| `POST /api/skills`, `PATCH /api/skills/:id`, `DELETE /api/skills/:id` | Write | [Skills](#skills) |
| `GET /api/workflows`, `GET /api/workflows/:id` | Read | [Workflows](#workflows) |
| `POST /api/workflows`, `PATCH /api/workflows/:id`, `DELETE /api/workflows/:id`, `POST /api/workflows/:id/run` | Write | [Workflows](#workflows) |
| `GET /api/workflow-runs`, `GET /api/workflow-runs/:id` | Read | [Workflow runs](#workflow-runs) |
| `POST /api/workflow-runs/:id/cancel`, `DELETE /api/workflow-runs/:id` | Write | [Workflow runs](#workflow-runs) |
| `GET /api/tasks` | Read | [Tasks](#tasks) |
| `GET /api/config`, `PUT /api/config` | Admin | [Config](#config) |
| `GET /api/users`, `POST /api/users`, `GET /api/users/:id`, `PATCH /api/users/:id`, `DELETE /api/users/:id` | Admin | [Users](#users) |

---

## Harnesses and model APIs

A harness is an agent CLI configured in `config.yml`. Its `kind` decides which prompt options it accepts; see [Harnesses in WORKFLOWS.md](./WORKFLOWS.md#6-harnesses).

| `kind` | `model` | `thinking_level` | `system_prompt` |
| --- | --- | --- | --- |
| `pi` | yes | any level the model lists | yes |
| `claude` | yes | `low`, `medium`, `high`, `xhigh`, `max` | yes |
| `codex` | yes | `minimal`, `low`, `medium`, `high`, `xhigh`, `max` | yes, always appended |
| `acp` | no | no | no |
| `opencode` | no | no | no |

### `GET /api/harnesses`

Lists each harness and its models.

- `pi`: the server starts `pi` to ask for its models. This can take seconds. If it fails or takes over 30 seconds, the whole request returns `500`.
- `claude` and `codex`: the models listed in the harness's `models` in `config.yml`.
- `acp` and `opencode`: no models.

```json
{
  "harnesses": [
    {
      "name": "claude",
      "kind": "claude",
      "models": [
        { "id": "opus", "name": "opus", "thinkingLevels": ["low", "medium", "high", "xhigh", "max"] }
      ]
    }
  ]
}
```

Model fields are **camelCase**, unlike the rest of the API:

- Every model has `id` (pass it as `model`), `name` and `thinkingLevels`.
- `pi` models also have `api`, `provider`, `baseUrl`, `reasoning`, `input`, `contextWindow` and `maxTokens`.

### `GET /api/model-apis`

Lists the model APIs that workflow `model_api` nodes call. The base URL and key are never returned.

```json
{ "model_apis": [ { "name": "deepseek", "api": "chat-completions" } ] }
```

`api` is `chat-completions`, `responses` or `messages`.

---

## Prompts

A prompt is one run of a harness. It is also called a *task* in the web UI (`/prompt/<id>`).

- Each run gets an empty working directory, deleted when the run ends. Nothing the agent writes there survives the run.
- Agents run with tool permissions pre-approved.
- A prompt is *running* until its `run_end` event, then *finished*. Finished runs are saved and survive restarts.

### `POST /api/prompts`

Starts a run. Returns once the harness has accepted the prompt; the run continues in the background.

```json
{
  "harness": "claude",
  "prompt": "List the files in this directory and summarise the project.",
  "title": "Summarise project",
  "model": "opus",
  "thinking_level": "low",
  "system_prompt": { "content": "You are a concise coding assistant." },
  "system_prompt_try_replace": false,
  "skills": [
    { "id": "5b0f1f43-8a9e-4d4e-9a39-6f8c1b2a7e10" },
    { "name": "release-notes", "files": { "SKILL.md": "---\nname: release-notes\n---\n..." } }
  ],
  "metadata": { "ticket": "ENG-42" },
  "concurrency_key": "ENG-42"
}
```

| Field | Required | Description |
| --- | --- | --- |
| `harness` | yes | A harness `name` from `GET /api/harnesses`. |
| `prompt` | yes | The user message sent to the agent. |
| `title` | no | Shown instead of `prompt` where runs are listed. Not sent to the agent. |
| `model` | no | A model `id` of the harness. Omit for the harness default. |
| `thinking_level` | no | `off`, `minimal`, `low`, `medium`, `high`, `xhigh` or `max`, as the harness kind allows. |
| `system_prompt` | no | `{ "content": "<text>" }`, or `{ "id": "<saved system prompt id>" }`. |
| `system_prompt_try_replace` | no | Default `false`, which appends to the harness's own system prompt. `true` replaces it for `pi` and `claude`; `codex` always appends. |
| `skills` | no | Each is `{ "id": "<saved skill id>" }` or an inline `{ "name": "...", "files": { ... } }`, checked as in [Skills](#skills). Names must be unique in the list. |
| `metadata` | no | String keys and string values, kept with the run for filtering `GET /api/prompts`. Not sent to the agent. |
| `concurrency_key` | no | Running prompts with the same key are cancelled when this one starts. |

Unknown fields are ignored. However, `system_prompt` and each entry in `skills` must match one of the shapes above exactly.

Response `200`: `{ "id": "0c6f1b9e-..." }`.

Errors:

- `400`:
  - a malformed body, or an unknown `harness`;
  - an unknown saved system prompt or skill, or an invalid or duplicate skill;
  - a `thinking_level` the harness kind doesn't accept;
  - `model`, `thinking_level` or `system_prompt` sent to an `acp` or `opencode` harness.
- `503`: the server is shutting down.
- `500`: the harness couldn't start, or didn't accept the prompt in time. The limit is 30 s for `pi` and 120 s for `acp` and `opencode`. No prompt is created.

### `GET /api/prompts`

Lists prompts: finished ones in `prompts` and running ones in `running`, each newest first. Events aren't included.

Query parameters, all optional:

| Parameter | Meaning |
| --- | --- |
| `status` | `running`, `completed`, `failed` or `aborted`. Repeat it to match any of several. |
| `metadata.<key>=<value>` | Only prompts whose `metadata` has this value. Repeat it, and every one must match. |

Any other parameter returns `400`.

```json
{
  "prompts": [
    {
      "id": "0c6f1b9e-...",
      "title": "Summarise project",
      "harness": "claude",
      "model": "opus",
      "thinking_level": "low",
      "system_prompt": "You are a concise coding assistant.",
      "system_prompt_try_replace": false,
      "prompt": "List the files in this directory and summarise the project.",
      "metadata": { "ticket": "ENG-42" },
      "concurrency_key": "ENG-42",
      "status": "completed",
      "started_at": 1764460800000,
      "finished_at": 1764460842000
    }
  ],
  "running": []
}
```

- Entries in `running` have the same fields without `status` and `finished_at`.
- `system_prompt` is the text that was used. A saved system prompt is stored as its content when the run started.
- Prompts started by workflow `agent_harness` nodes have `metadata` with `workflow_id`, `workflow_run_id` and `workflow_node_id`.

### `GET /api/prompts/:id`

Streams the run's [events](#prompt-events) as NDJSON (`Content-Type: application/x-ndjson`), one JSON object per line.

- **Running:** every event so far, then `{ "type": "history_live_stream_start" }`, then new events as they happen. The response ends after `run_end`.
- **Finished:** every event, then the response ends.

Every call replays the full history. To resume after a dropped connection, call again and skip the events you already have; the order never changes.

```bash
curl -sN -b /tmp/spark.cookies $SPARK/api/prompts/$ID
```

Errors: `404` for an unknown prompt.

### `POST /api/prompts/:id/cancel`

Asks the harness to stop. Returns at once with `202` `{ "id": "..." }`. The run is over when its stream ends with `run_end` `aborted`. A harness that hasn't stopped after 10 s is killed.

Errors: `404` for an unknown prompt, `409` if it has already finished.

### `DELETE /api/prompts/:id`

Deletes a finished prompt and its events. Response: `204`.

Errors: `404` for an unknown prompt, `409` if it is still running (cancel it and wait for `run_end` first) or if its `workflow_run_id` metadata names a saved workflow run. Such a prompt is deleted with its workflow run.

---

## Prompt events

Every harness's output is translated into these events. Each event has a `type`, and every stored event also has `at`, the time Spark recorded it.

```
run_start
( message_start (text_delta | thinking_delta)* message_end
| tool_result
| error )*
run_end
```

Ignore unknown `type` values; new types may be added.

| `type` | Fields | Meaning |
| --- | --- | --- |
| `run_start` | | The harness started working. |
| `message_start` | | An assistant message started. Deltas up to the next `message_end` belong to it. |
| `text_delta` | `text` | More reply text. Append it. |
| `thinking_delta` | `text` | More reasoning. |
| `message_end` | `model` (string or null), `content` | The message is complete. `content` is authoritative: replace what you built from the deltas. A harness that doesn't stream sends no deltas before it. |
| `tool_result` | `tool_call_id`, `output` (string), `is_error` (bool) | The output of an earlier `tool_call` with that `id`. |
| `error` | `message` | The harness reported an error. The run may go on; only `run_end` ends it. |
| `run_end` | `status` | The run is over: `completed`, `failed` or `aborted`. Always the last event. |
| `history_live_stream_start` | | Only in `GET /api/prompts/:id` of a running prompt: replayed history ends here. Has no `at` and isn't stored. |

`content` blocks of `message_end`:

| `type` | Fields |
| --- | --- |
| `text` | `text` |
| `thinking` | `text` |
| `tool_call` | `id`, `name`, `input` (any JSON). Tool names and inputs depend on the harness. |

```
{"at":1764460800012,"type":"run_start"}
{"at":1764460800950,"type":"message_start"}
{"type":"history_live_stream_start"}
{"at":1764460801010,"type":"text_delta","text":"Here is"}
{"at":1764460801200,"type":"message_end","model":"opus","content":[{"type":"text","text":"Here is the summary."}]}
{"at":1764460801210,"type":"run_end","status":"completed"}
```

To get just the final reply, take the `text` blocks of the last `message_end`.

---

## System prompts

Saved system prompts are stored in `$SPARK_HOME/system_prompts/`. A prompt or an `agent_harness` node can use one by `id`.

The object: `{ "id": "...", "name": "...", "content": "..." }`. Names don't need to be unique.

| Endpoint | Body | Response |
| --- | --- | --- |
| `POST /api/system-prompts` | `{ "name", "content" }`, both required | `201`, the system prompt |
| `GET /api/system-prompts` | | `200`, `{ "system_prompts": [...] }`, ordered by name |
| `GET /api/system-prompts/:id` | | `200`, the system prompt |
| `PATCH /api/system-prompts/:id` | `{ "name"?, "content"? }`: fields given replace the old ones | `200`, the system prompt |
| `DELETE /api/system-prompts/:id` | | `204` |

An unknown id returns `404`. Runs that already used a system prompt keep the text they started with.

---

## Skills

A skill is a directory of text files with a `SKILL.md` at its root. Spark writes it where the harness looks for skills before the run starts. Saved skills are stored in `$SPARK_HOME/skills/`.

The object: `{ "id": "...", "name": "release-notes", "files": { "SKILL.md": "...", "scripts/run.sh": "..." } }`. `files` maps paths relative to the skill directory to their contents.

Rules, checked on create, on update and for inline skills:

- `name` is 1 to 64 lowercase letters, digits or `-`.
- `files` has a `SKILL.md`.
- Paths are relative and have no empty, `.` or `..` segments.

| Endpoint | Body | Response |
| --- | --- | --- |
| `POST /api/skills` | `{ "name", "files" }`, both required | `201`, the skill |
| `GET /api/skills` | | `200`, `{ "skills": [...] }` with files, ordered by name |
| `GET /api/skills/:id` | | `200`, the skill |
| `PATCH /api/skills/:id` | `{ "name"?, "files"? }`. `files` replaces the whole set; it isn't merged. | `200`, the skill |
| `DELETE /api/skills/:id` | | `204` |

A skill that breaks the rules returns `400`, and an unknown id returns `404`.

---

## Workflows

A workflow is stored as a folder in `$SPARK_HOME/workflows/<id>/`. [WORKFLOWS.md](./WORKFLOWS.md) explains node types, fields and how runs execute. Through the API a workflow is one JSON object:

```json
{
  "id": "issue-mention-bot",
  "name": "Issue mention bot",
  "nodes": [
    {
      "id": 1,
      "type": "trigger_webhook",
      "name": "On issue comment",
      "position": [100, 200],
      "size": [200, 60],
      "fields": { "enabled": true }
    },
    {
      "id": 2,
      "type": "typescript_simple",
      "position": [400, 200],
      "fields": { "text": "export default function(input) { return input.body }" }
    }
  ],
  "links": [ { "from_node": 1, "from_output": "on_event", "to_node": 2, "to_input": "input" } ],
  "webhook_tokens": { "1": "9f2c...64 hex characters" }
}
```

How this maps onto the files:

- **Text files:** the code or text of `typescript_simple`, `typescript`, `text_handlebars` and `text` nodes is in `fields.text`. On save it's written to the node's text file.
- **Layout:** `position`, `size`, `color`, `bgcolor` and `collapsed` come from `workflow.meta.yaml`. `position` is required; the others are optional.
- **Unknown keys** in a node or link return `400`. Inside `fields`, anything is accepted.
- **Responses only:** `webhook_tokens` maps each `trigger_webhook` node id to its token. A token is created the first time it is read. The webhook URL is `<server>/api/webhooks/<token>`.

Saving doesn't check that the workflow can run.

### `GET /api/workflows`

Response `200`: `{ "workflows": [...] }`. Readable workflows come first, ordered by name. Folders that can't be read follow, as `{ "id": "...", "error": "..." }`.

### `GET /api/workflows/:id`

Response `200`: the workflow.

Errors: `404` for an unknown workflow, `422` if its files are broken. The error says why.

### `POST /api/workflows`

Request: `{ "name", "nodes", "links" }`. Response `201`: the workflow, with a new UUID `id`.

### `PATCH /api/workflows/:id`

Replaces the whole workflow. The request is the same as `POST`, and all three fields are required. Response `200`: the workflow.

Errors: `404` for an unknown workflow.

Saving through the API rewrites `workflow.yaml`, `workflow.meta.yaml` and the text files. It also deletes stray `<digits>.<ext>` files in the text folders, the same as saving in the editor; see [Editor round-trips in WORKFLOWS.md](./WORKFLOWS.md#editor-round-trips). A save also starts a git sync of `$SPARK_HOME` early.

### `DELETE /api/workflows/:id`

Deletes the folder and the workflow's webhook tokens and stored data. Response: `204`. Errors: `404` for an unknown workflow.

### `POST /api/workflows/:id/run`

Runs the workflow from one trigger. The run uses the graph sent in the request, not the saved files, so you can test a draft without saving it. The workflow must still exist on disk.

```json
{
  "name": "Issue mention bot",
  "nodes": [ ... ],
  "links": [ ... ],
  "node": 1,
  "event": { "method": "POST", "headers": {}, "query": null, "body": { "hello": "world" } }
}
```

- `node` is the id of a `trigger_webhook` or `trigger_cron` node in `nodes`.
- `event` is what that trigger outputs. For the shape a real webhook or cron event has, see [the trigger nodes in WORKFLOWS.md](./WORKFLOWS.md#trigger_webhook-trigger-webhook).

To run the saved version, `GET` the workflow and send its `name`, `nodes` and `links`.

Response `200`: `{ "workflow_run_id": "..." }`. The run continues in the background.

Errors:
- `404`: unknown workflow, or `node` isn't a trigger in `nodes` (`unknown trigger`).
- `422`: the saved files are broken.
- `503`: the server is shutting down.

---

## Workflow runs

A workflow run is saved when it starts. `status` is `running`, `finalizing` (its hooks are running), `completed`, `failed` or `cancelled`.

### `GET /api/workflow-runs`

Response `200`, newest first:

```json
{
  "workflow_runs": [
    {
      "id": "b1e0...",
      "workflow_id": "issue-mention-bot",
      "workflow_name": "Issue mention bot",
      "title": null,
      "status": "completed",
      "started_at": 1764460800000,
      "finished_at": 1764460842000
    }
  ]
}
```

`workflow_name` may be `null` on old runs. `title` is what the run's `session.setTitle` last set, or `null`; the web UI shows it in place of `workflow_name`. and `finished_at` is `null` while a run is going. The endpoint takes no query parameters.

### `GET /api/workflow-runs/:id`

The run, with its graph and log.

Query: `after=<seq>` returns only log lines with a higher `seq`. Poll with the last `seq` you saw to follow a run.

```json
{
  "id": "b1e0...",
  "workflow_id": "issue-mention-bot",
  "workflow_name": "Issue mention bot",
  "title": "Issue #42",
  "status": "running",
  "started_at": 1764460800000,
  "finished_at": null,
  "nodes": [ ... ],
  "links": [ ... ],
  "running_nodes": [4],
  "ran_nodes": [
    { "node_id": 1, "prompt_id": null },
    { "node_id": 4, "prompt_id": "0c6f1b9e-..." }
  ],
  "logs": [
    { "seq": 1, "node_id": 3, "level": "info", "value": { "hello": "world" }, "logged_at": 1764460800100 }
  ]
}
```

| Field | Description |
| --- | --- |
| `nodes`, `links` | The graph the run started with. `null` on old runs. |
| `running_nodes` | Nodes whose prompt or model API call is in progress. |
| `ran_nodes` | Every node the run started, in order. `prompt_id` is set for `agent_harness` nodes that started a prompt; stream it with `GET /api/prompts/:id`. |
| `logs` | Log lines. `level` is `info` (from `debug_log` nodes and console output) or `error`. `node_id` is the node the line is about, or `null`. `value` is any JSON. |

Errors: `404` for an unknown run.

### `POST /api/workflow-runs/:id/cancel`

Asks the run to stop. Response: `202` `{ "id": "..." }`. The run then ends with status `cancelled`. For a `finalizing` run, this stops its hooks, and the run keeps the status its nodes ended with.

Errors: `404` for an unknown run, `409` if it has already finished.

### `DELETE /api/workflow-runs/:id`

Deletes a finished run, its log and every saved prompt whose `workflow_run_id` metadata names it. Response: `204`.

Errors: `404` for an unknown run, `409` if it is still running or finalizing.

---

## Tasks

### `GET /api/tasks`

Lists top-level tasks, newest first, a page at a time. A top-level task is a workflow run, with the prompts it started as its `children`, or a prompt whose `workflow_run_id` metadata names no saved workflow run. This is the list the web UI's Tasks page shows. A workflow run's `title` is the title its `session.setTitle` set, or else the workflow's name.

Query parameters, all optional:

| Parameter | Meaning |
| --- | --- |
| `status` | `running`, `finalizing`, `completed`, `failed` or `aborted`. Repeat it to match any of several. A cancelled workflow run counts as `aborted`. `running` also matches `finalizing` workflow runs. |
| `metadata.<key>=<value>` | Only prompts whose `metadata` has this value. Workflow runs have no metadata, so they never match. Repeat it, and every one must match. |
| `limit` | At most this many tasks. All of them when absent. |
| `offset` | Skip this many tasks first. `0` when absent. |

The filters apply to top-level tasks only: a matching workflow run lists all of its prompts as `children`. Any other parameter, or a `limit` or `offset` that is not a non-negative integer, returns `400`.

```json
{
  "tasks": [
    {
      "id": "b1e0...",
      "kind": "workflow_run",
      "title": "Triage issues",
      "status": "completed",
      "started_at": 1764460800000,
      "finished_at": 1764460842000,
      "children": [
        {
          "id": "0c6f1b9e-...",
          "kind": "prompt",
          "title": "Summarise project",
          "status": "completed",
          "started_at": 1764460801000,
          "finished_at": 1764460840000,
          "children": []
        }
      ]
    }
  ],
  "total": 1
}
```

- `kind` is `workflow_run` or `prompt`. `status` is `running`, `finalizing` (a workflow run whose hooks are running), `completed`, `failed` or `aborted`.
- `title` is the workflow's name for a workflow run, or `null` if the run predates names being recorded. For a prompt, it is its title, or else its prompt text.
- `finished_at` is `null` while the task runs. `children` are oldest first.
- `total` counts every top-level task that matches, so `ceil(total / limit)` is the number of pages. Tasks start and finish between requests, so a page's contents can shift.

---

## Webhooks

### `POST /api/webhooks/:token`

Starts a run of the workflow that owns the `trigger_webhook` node with this token. It needs no session; the token is the credential. Get the token from `webhook_tokens` on the workflow.

- The body is passed to the workflow as the event's `body`: parsed JSON, or the raw string if it isn't JSON. It may be at most 1 MiB.
- `?concurrency_key=<key>` cancels the running run of the same workflow that has the same key. The new run starts once the old one has stopped. The key is held as `<workflow id>::<key>`, which TypeScript's `spark.concurrency.claim` shares.

[The `trigger_webhook` node in WORKFLOWS.md](./WORKFLOWS.md#trigger_webhook-trigger-webhook) describes the event and which headers are removed.

| Status | Body or meaning |
| --- | --- |
| `200` | `{ "workflow_run_id": "..." }` |
| `400` | Unreadable body or query |
| `404` | `{ "error": "unknown webhook" }` |
| `409` | The trigger's `enabled` field is `false` |
| `413` | Body larger than 1 MiB |
| `422` | The workflow's files are broken |
| `503` | Server shutting down |

---

## Config

### `GET /api/config`

Response `200`: `{ "yaml": "<config.yml as saved>" }`. Secrets written literally in the file are returned, which is why keys should use `${env.NAME}`.

### `PUT /api/config`

Request: `{ "yaml": "<new config.yml>" }`. The server validates the YAML, writes it to `$SPARK_HOME/config.yml` and reloads it without restarting.

Response `200`: `{ "yaml": "..." }`.

Errors: `400` if the YAML is invalid or references an unset `${env.NAME}`.

[config.yml in WORKFLOWS.md](./WORKFLOWS.md#5-configyml-and-how-nodes-use-it) lists the keys.

---

## Users

Stored users. Root isn't stored and isn't listed. A user object is `{ "id": "...", "username": "...", "role": "Read" }`, and passwords are never returned.

| Endpoint | Body | Response |
| --- | --- | --- |
| `GET /api/users` | | `200`, `{ "users": [...] }`, ordered by username |
| `POST /api/users` | `{ "username", "password", "role" }`, all required | `201`, the user |
| `GET /api/users/:id` | | `200`, the user |
| `PATCH /api/users/:id` | `{ "username"?, "password"?, "role"? }` | `200`, the user. A new password ends the user's sessions. |
| `DELETE /api/users/:id` | | `204`. The user's sessions and API tokens end. |

`role` is `Read`, `Write` or `Admin`.

Errors:
- `400`:
  - an empty username or password;
  - the root username;
  - the role `Root`.
- `404`: an unknown user.
- `409`: the username is taken.

---

## Public endpoints

These need no API token or session.

| Endpoint | Response `200` |
| --- | --- |
| `GET /api/healthy/live` | `{ "status": "healthy" }` |
| `GET /api/embed/prompts/:id` | `{ "status", "title", "meta", "started_at", "finished_at" }` for a prompt. `status` is `running`, `completed`, `failed` or `aborted`. `title` falls back to the prompt text. `meta` is `[harness, model]`. |
| `GET /api/embed/workflow-runs/:id` | The same shape for a workflow run. `title` is the workflow name. `meta` is `["<n> running"]` while the run is going or finalizing, otherwise `[]`. `status` may also be `finalizing`. |

The embed endpoints back the `/embed/...` status pages. They reveal a title and a status to anyone who has the id.
