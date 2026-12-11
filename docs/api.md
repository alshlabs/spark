# Spark HTTP API

Spark runs agent CLIs (called **harnesses**) on your behalf. You send it a prompt, it starts the agent in a fresh workspace, and you follow the agent's output as a stream of events in one format shared by every harness.

This document covers every endpoint served by `spark serve`.

- [Conventions](#conventions)
- [Typical flow](#typical-flow)
- [Health](#health)
- [Configuration](#configuration)
- [Harnesses](#harnesses)
- [Model APIs](#model-apis)
- [Prompts](#prompts)
- [Prompt events](#prompt-events)
- [System prompts](#system-prompts)
- [Skills](#skills)

## Conventions

**Base URL.** `http://<host>:8088` by default. Set it with `spark serve --address <ip> --port <port>`.

**Authentication.** None. Anyone who can reach the port can start agents, so expose it only on a network you trust.

**Bodies.** Requests and responses are JSON, except the prompt event stream, which is [NDJSON](#prompt-events). Unknown fields in a request body are ignored, except inside `system_prompt` and `skills` references on `POST /api/prompts`, which must match one of their documented shapes exactly.

**IDs.** Every resource ID is a UUID v4 string chosen by the server. A path `:id` that is not a valid UUID returns `400` with `{ "error": "id is not a UUID" }`.

**Timestamps.** Integers in milliseconds since the Unix epoch.

**Errors.**

| Status | Body | Meaning |
|---|---|---|
| `400` | `{ "error": "<message>" }` | Invalid request: malformed JSON, a missing or invalid field, or an ID that is not a UUID. |
| `404` | `{ "error": "<message>" }` | No resource with that ID. |
| `409` | `{ "error": "<message>" }` | The resource is in the wrong state for the request, such as deleting a running prompt. |
| `503` | `{ "error": "server is shutting down" }` | The server no longer accepts new prompts. |
| `500` | Plain text, not JSON | An unexpected failure, such as a harness that could not start. The text describes the failure. |

Error messages are meant for people. Branch on the status code, not the message.

## Typical flow

1. `GET /api/harnesses` to find a harness name and, optionally, a model and thinking level.
2. `POST /api/prompts` to start a run. Keep the returned `id`.
3. `GET /api/prompts/:id` to stream events until `run_end`.
4. Optionally `POST /api/prompts/:id/cancel` to stop the run early.

```bash
ID=$(curl -s -X POST http://localhost:8088/api/prompts \
  -H 'Content-Type: application/json' \
  -d '{ "harness": "default", "prompt": "Write hello world in Rust." }' | jq -r .id)

curl -sN http://localhost:8088/api/prompts/$ID
```

---

## Health

### `GET /api/healthy/live`

Reports that the server is up.

**Response `200`**

```json
{ "status": "healthy" }
```

---

## Configuration

### `GET /api/config`

Returns the server's `config.yml` exactly as it was read at startup.

**Response `200`**

```json
{ "yaml": "harnesses:\n  - name: \"default\"\n    kind: \"pi\"\n    bin: \"/usr/local/bin/pi\"\n" }
```

---

## Harnesses

A harness is an agent CLI configured on the server. You choose one by `name` when starting a prompt. Its `kind` decides which request options it accepts.

Unless `config.yml` sets `auto_detect_harnesses: false`, the server adds a harness named `pi` and one named `claude` at startup for each binary found on `PATH`, unless a configured harness already uses that name. An auto-detected `claude` harness lists no models.

| `kind` | Agent | `model` | `thinking_level` | `system_prompt` |
|---|---|---|---|---|
| `pi` | `pi` | Yes | Any level the model lists | Yes |
| `claude` | Claude Code | Yes | `low`, `medium`, `high`, `xhigh`, `max` | Yes |
| `codex` | Codex | Yes | `minimal`, `low`, `medium`, `high`, `xhigh`, `max` | Yes, always appended |
| `acp` | Any agent speaking the Agent Client Protocol | No | No | No |
| `opencode` | opencode, over ACP | No | No | No |

All kinds accept `skills`.

### `GET /api/harnesses`

Lists the configured harnesses and the models each offers.

For `pi` harnesses the server starts `pi` to ask for its models, which can take a few seconds. If that fails or takes more than 30 seconds, the whole request returns `500`. For `claude` and `codex` harnesses, models come from the server's config. `acp` and `opencode` harnesses always list no models.

**Response `200`**

```json
{
  "harnesses": [
    {
      "name": "default",
      "kind": "pi",
      "models": [
        {
          "id": "claude-sonnet-5-5",
          "name": "Claude Sonnet 5.5",
          "api": "anthropic-messages",
          "provider": "anthropic",
          "baseUrl": "https://api.anthropic.com",
          "reasoning": true,
          "input": ["text", "image"],
          "contextWindow": 200000,
          "maxTokens": 64000,
          "thinkingLevels": ["off", "minimal", "low", "medium", "high"]
        }
      ]
    },
    {
      "name": "claude",
      "kind": "claude",
      "models": [
        {
          "id": "opus",
          "name": "opus",
          "thinkingLevels": ["low", "medium", "high", "xhigh", "max"]
        }
      ]
    }
  ]
}
```

Harness fields:

| Field | Type | Description |
|---|---|---|
| `name` | string | Pass as `harness` when starting a prompt. |
| `kind` | string | One of `pi`, `claude`, `codex`, `acp`, `opencode`. |
| `models` | Model[] | Models the harness offers. May be empty. |

Model fields. Note these are **camelCase**, unlike the rest of the API.

| Field | Type | Description |
|---|---|---|
| `id` | string | Pass as `model` when starting a prompt. |
| `name` | string | Display name. |
| `thinkingLevels` | string[] | Values accepted as `thinking_level` for this model. |
| `api` | string | `pi` only. The provider API the model is called through. |
| `provider` | string | `pi` only. |
| `baseUrl` | string | `pi` only. |
| `reasoning` | boolean | `pi` only. Whether the model reasons. |
| `input` | string[] | `pi` only. Input types the model accepts, such as `text` and `image`. |
| `contextWindow` | integer | `pi` only. In tokens. |
| `maxTokens` | integer | `pi` only. Maximum output tokens. |

Fields marked `pi` only are omitted for other kinds.

---

## Model APIs

A model API is an HTTP API configured on the server that prompts can be sent to without a harness. The `api` decides the wire format: `chat-completions` for OpenAI Chat Completions, `responses` for OpenAI Responses, `messages` for Anthropic Messages.

### `GET /api/model-apis`

Lists the configured model APIs.

**Response `200`**

```json
{
  "model_apis": [
    {
      "name": "deepseek",
      "api": "chat-completions"
    }
  ]
}
```

| Field | Type | Description |
|---|---|---|
| `name` | string | The API's name in the config. |
| `api` | string | One of `chat-completions`, `responses`, `messages`. |

The config's `base_url` and `api_key` are never returned.

---

## Prompts

A prompt is one run of a harness. Each run gets its own empty working directory, which is deleted when the run ends; nothing the agent writes there survives the run. Agents run with tool permissions pre-approved.

A prompt is **running** from creation until its `run_end` event, then **finished**. Finished runs are saved and survive server restarts. On shutdown the server stops accepting new prompts but waits for running ones to finish.

### `POST /api/prompts`

Starts a run and returns as soon as the harness has accepted the prompt. The run continues in the background; follow it with [`GET /api/prompts/:id`](#get-apipromptsid).

**Request**

```json
{
  "harness": "default",
  "prompt": "List the files in this directory and summarise what the project does.",
  "title": "Summarise project",
  "model": "claude-sonnet-5-5",
  "thinking_level": "low",
  "system_prompt": { "content": "You are a concise coding assistant." },
  "system_prompt_try_replace": false,
  "skills": [
    { "id": "5b0f1f43-8a9e-4d4e-9a39-6f8c1b2a7e10" },
    { "name": "release-notes", "files": { "SKILL.md": "---\nname: release-notes\n---\n..." } }
  ]
}
```

| Field | Type | Required | Description |
|---|---|---|---|
| `harness` | string | Yes | A harness `name` from `GET /api/harnesses`. |
| `prompt` | string | Yes | The user message sent to the agent. |
| `title` | string | No | A label shown instead of `prompt` where runs are listed. Stored and returned, not sent to the agent. |
| `model` | string | No | A model `id` from the harness's `models`. Omit to use the harness default. Not allowed for `acp` and `opencode`. |
| `thinking_level` | string | No | One of `off`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`. See the [harness table](#harnesses) for what each kind accepts. Not allowed for `acp` and `opencode`. |
| `system_prompt` | object | No | Either `{ "content": "<text>" }` or `{ "id": "<saved system prompt id>" }`. Not allowed for `acp` and `opencode`. |
| `system_prompt_try_replace` | boolean | No | Default `false`, which appends `system_prompt` to the harness's own system prompt. `true` replaces it instead, for `pi` and `claude`. `codex` always appends. |
| `skills` | object[] | No | Skills made available to the agent. Each is either `{ "id": "<saved skill id>" }` or an inline skill `{ "name": "...", "files": { ... } }` with the same rules as [saved skills](#skills). Names must be unique across the list. |

**Response `200`**

```json
{ "id": "0c6f1b9e-6f43-4a3c-9a64-2d2b8d6f4c11" }
```

**Errors**

- `400` for a malformed body, an unknown `harness`, an unknown saved `system_prompt` or skill `id`, an invalid or duplicate skill, a `thinking_level` the harness kind does not accept, or `model`, `thinking_level` or `system_prompt` sent to an `acp` or `opencode` harness.
- `503` while the server is shutting down.
- `500` if the harness could not be started or did not accept the prompt in time (30 seconds for `pi`, 120 seconds for `acp` and `opencode`). No prompt is created.

### `GET /api/prompts`

Lists every prompt, split into finished and running runs, each most recently started first. Events are not included; stream them with `GET /api/prompts/:id`.

**Response `200`**

```json
{
  "prompts": [
    {
      "id": "0c6f1b9e-6f43-4a3c-9a64-2d2b8d6f4c11",
      "title": "Summarise project",
      "harness": "default",
      "model": "claude-sonnet-5-5",
      "thinking_level": "low",
      "system_prompt": "You are a concise coding assistant.",
      "system_prompt_try_replace": false,
      "prompt": "List the files in this directory and summarise what the project does.",
      "status": "completed",
      "started_at": 1764460800000,
      "finished_at": 1764460842000
    }
  ],
  "running": [
    {
      "id": "7a1d2e3f-4b5c-4d6e-8f90-a1b2c3d4e5f6",
      "title": null,
      "harness": "claude",
      "model": null,
      "thinking_level": null,
      "system_prompt": null,
      "system_prompt_try_replace": false,
      "prompt": "Write hello world in Rust.",
      "started_at": 1764460900000
    }
  ]
}
```

Both lists share these fields:

| Field | Type | Description |
|---|---|---|
| `id` | string | Prompt ID. |
| `title` | string \| null | As sent. |
| `harness` | string | Harness name. |
| `model` | string \| null | As sent. |
| `thinking_level` | string \| null | As sent. |
| `system_prompt` | string \| null | The system prompt text. A saved system prompt referenced by `id` is stored as its content at the time the run started. |
| `system_prompt_try_replace` | boolean | As sent. |
| `prompt` | string | As sent. |
| `started_at` | integer | When the run started. |

Entries in `prompts` also have:

| Field | Type | Description |
|---|---|---|
| `status` | string | `completed`, `failed` or `aborted`. |
| `finished_at` | integer | When the run ended. |

A prompt appears in exactly one list.

### `GET /api/prompts/:id`

Streams the run's [events](#prompt-events) as NDJSON (`Content-Type: application/x-ndjson`): one JSON object per line.

- **Running prompt:** every event so far, then a `{ "type": "history_live_stream_start" }` line, then new events as they happen. The response ends after `run_end`.
- **Finished prompt:** every event, then the response ends. There is no `history_live_stream_start` line.

You can call this any number of times, during or after the run; each call replays the full history from the start. To resume after a dropped connection, call it again and skip the events you already have; events are always replayed in the same order.

```bash
curl -sN http://localhost:8088/api/prompts/$ID
```

```
{"at":1764460800012,"type":"run_start"}
{"at":1764460800950,"type":"message_start"}
{"type":"history_live_stream_start"}
{"at":1764460801200,"type":"message_end","model":"claude-sonnet-5-5","content":[{"type":"text","text":"Here is the summary."}]}
{"at":1764460801210,"type":"run_end","status":"completed"}
```

**Errors:** `400` for an invalid ID, `404` for an unknown prompt.

### `POST /api/prompts/:id/cancel`

Asks the harness to stop the run. The request returns immediately; the run is not over until its stream ends with `{ "type": "run_end", "status": "aborted" }`. A harness that does not stop within 10 seconds is killed.

**Response `202`**

```json
{ "id": "0c6f1b9e-6f43-4a3c-9a64-2d2b8d6f4c11" }
```

**Errors:** `400` for an invalid ID, `404` for an unknown prompt, `409` if the run has already finished.

### `DELETE /api/prompts/:id`

Deletes a finished prompt and its events.

**Response `204`** with no body.

**Errors:** `400` for an invalid ID, `404` for an unknown prompt, `409` if the prompt is still running. Cancel it and wait for `run_end` first.

---

## Prompt events

Every harness's output is translated into these events. Each line of the stream is one event: an object with a `type` and, on recorded events, an `at` timestamp.

| Field | Type | Description |
|---|---|---|
| `type` | string | The event type, below. |
| `at` | integer | When Spark recorded the event. May be absent on old runs; treat it as optional. |

A run always has this shape:

```
run_start
( message_start  message_end
| tool_result
| error )*
run_end
```

`run_end` is always the last event. Handle unknown `type` values by ignoring them, so new event types do not break your client.

### `run_start`

The harness started working on the prompt.

```json
{ "type": "run_start" }
```

### `message_start`

An assistant message started.

```json
{ "type": "message_start" }
```

### `message_end`

The current message is complete, with its whole `content`.

```json
{
  "type": "message_end",
  "model": "claude-sonnet-5-5",
  "content": [
    { "type": "thinking", "text": "I should list the files first." },
    { "type": "text", "text": "Let me look at the files." },
    { "type": "tool_call", "id": "call_1", "name": "bash", "input": { "command": "ls" } }
  ]
}
```

| Field | Type | Description |
|---|---|---|
| `model` | string \| null | The model that wrote the message, when the harness reports it. |
| `content` | ContentBlock[] | The message, in order. |

Content blocks:

| `type` | Fields | Description |
|---|---|---|
| `text` | `text`: string | Reply text. |
| `thinking` | `text`: string | Reasoning. |
| `tool_call` | `id`: string, `name`: string, `input`: any JSON | A tool the agent is running. Tool names and input shapes depend on the harness. Its output arrives later as a `tool_result` with `tool_call_id` equal to `id`. |

### `tool_result`

The output of an earlier `tool_call`.

```json
{ "type": "tool_result", "tool_call_id": "call_1", "output": "Cargo.toml\nsrc\n", "is_error": false }
```

| Field | Type | Description |
|---|---|---|
| `tool_call_id` | string | The `id` of the `tool_call` this answers. |
| `output` | string | The tool's output as text. |
| `is_error` | boolean | Whether the tool failed. |

### `error`

The harness reported an error. The run may continue after it; only `run_end` ends the run.

```json
{ "type": "error", "message": "harness stopped before finishing the run" }
```

### `run_end`

The run is over. Nothing follows it.

```json
{ "type": "run_end", "status": "completed" }
```

| `status` | Meaning |
|---|---|
| `completed` | The agent finished. |
| `failed` | The agent or harness failed. A preceding `error` event usually says why. |
| `aborted` | The run was cancelled. |

### `history_live_stream_start`

Not part of the run. Sent only by `GET /api/prompts/:id` on a running prompt, to mark where replayed history ends and live events begin. It has no `at` field and is never stored.

```json
{ "type": "history_live_stream_start" }
```

---

## System prompts

Saved system prompts you can reference by `id` when starting a prompt instead of sending the text every time.

A system prompt object:

| Field | Type | Description |
|---|---|---|
| `id` | string | System prompt ID. |
| `name` | string | A label for people. Need not be unique. |
| `content` | string | The system prompt text. |

### `POST /api/system-prompts`

**Request**

```json
{ "name": "Concise", "content": "You are a concise coding assistant." }
```

Both fields are required.

**Response `201`:** the created system prompt.

```json
{ "id": "3e2a9c71-0f5d-4b8e-a1c2-7d6e5f4a3b21", "name": "Concise", "content": "You are a concise coding assistant." }
```

**Errors:** `400` for a malformed body or missing field.

### `GET /api/system-prompts`

Lists every saved system prompt, ordered by `name`.

**Response `200`**

```json
{ "system_prompts": [ { "id": "…", "name": "Concise", "content": "…" } ] }
```

### `GET /api/system-prompts/:id`

**Response `200`:** the system prompt.

**Errors:** `400` for an invalid ID, `404` for an unknown system prompt.

### `PATCH /api/system-prompts/:id`

Replaces the fields present in the body and leaves the others unchanged.

**Request**

```json
{ "content": "You are a terse coding assistant." }
```

| Field | Type | Required |
|---|---|---|
| `name` | string | No |
| `content` | string | No |

**Response `200`:** the updated system prompt.

**Errors:** `400` for an invalid ID or malformed body, `404` for an unknown system prompt.

Runs that already used the system prompt keep the text they started with.

### `DELETE /api/system-prompts/:id`

**Response `204`** with no body.

**Errors:** `400` for an invalid ID, `404` for an unknown system prompt.

---

## Skills

A skill is a named directory of files, with a `SKILL.md` at its root, that Spark places where the chosen harness looks for skills before the run starts. Save skills here to reference them by `id`, or send them inline on `POST /api/prompts`.

A skill object:

| Field | Type | Description |
|---|---|---|
| `id` | string | Skill ID. Absent on inline skills. |
| `name` | string | The skill directory name. |
| `files` | object | File contents keyed by path relative to the skill directory, e.g. `{ "SKILL.md": "…", "scripts/run.sh": "…" }`. |

Validation rules, applied on create, update and to inline skills:

- `name` is 1 to 64 characters of lowercase ASCII letters, digits or `-`.
- `files` contains a `SKILL.md` key.
- Every file path is relative and contains no empty, `.` or `..` segments, so `docs/guide.md` is valid and `/etc/x`, `./a` and `../a` are not.
- File contents are text.

Saved skill names need not be unique, but a single prompt cannot use two skills with the same name.

### `POST /api/skills`

**Request**

```json
{
  "name": "release-notes",
  "files": {
    "SKILL.md": "---\nname: release-notes\ndescription: Write release notes from a git log.\n---\n\nRead the log and…",
    "template.md": "## Changes\n"
  }
}
```

Both fields are required.

**Response `201`:** the created skill, with its `id`.

**Errors:** `400` for a malformed body or a skill that breaks the validation rules.

### `GET /api/skills`

Lists every saved skill with its files, ordered by `name`.

**Response `200`**

```json
{ "skills": [ { "id": "…", "name": "release-notes", "files": { "SKILL.md": "…" } } ] }
```

### `GET /api/skills/:id`

**Response `200`:** the skill.

**Errors:** `400` for an invalid ID, `404` for an unknown skill.

### `PATCH /api/skills/:id`

Replaces the fields present in the body and leaves the others unchanged. `files` replaces the whole file set; it is not merged with the existing files. The result must pass validation.

**Request**

```json
{ "files": { "SKILL.md": "…updated…" } }
```

| Field | Type | Required |
|---|---|---|
| `name` | string | No |
| `files` | object | No |

**Response `200`:** the updated skill.

**Errors:** `400` for an invalid ID, malformed body or a result that breaks the validation rules, `404` for an unknown skill.

### `DELETE /api/skills/:id`

**Response `204`** with no body.

**Errors:** `400` for an invalid ID, `404` for an unknown skill.
