# API reference

The HTTP API served by `spark serve`. The web UI at `/` uses `/api/*`, and the embedded chat uses `/iframe/api/*`.

To put a chat in a web page, use the script in [EMBEDDING.md](./EMBEDDING.md) rather than this API.

## Contents

- [Conventions](#conventions)
- [Authentication](#authentication)
- [Endpoint index](#endpoint-index)
- [Send a message](#send-a-message)
- [Reply events](#reply-events)
- [Client tools](#client-tools)
- [Charts and diagrams](#charts-and-diagrams)
- [Chats](#chats)
- [Live changes](#live-changes)
- [Models](#models)
- [Tools and variables](#tools-and-variables)
- [Usage](#usage)
- [Profile](#profile)
- [Embedded chat](#embedded-chat)
- [Public endpoints](#public-endpoints)

---

## Conventions

- **Base URL:** `http://127.0.0.1:8080` by default, or the address of the proxy in front of it.
- **Bodies:** requests are JSON. Responses are JSON, except the two event streams, which are server-sent events.
- **Chat ids:** the client chooses them. They are 1 to 128 letters, digits or `.`, `_`, `:`, `-`. The web UI uses UUIDs.
- **Timestamps:** integers, seconds since the Unix epoch.
- **Unknown paths:** a `GET` of an unknown path returns the web UI with `200`, not `404`. Check the `Content-Type` if you are unsure of a path.
- **Errors:** plain text, not JSON. The one exception is [`GET /iframe/api/me`](#get-iframeapime).

  | Status | Meaning |
  | --- | --- |
  | `400` | Malformed body, or a missing or invalid field. Often `bad request: <reason>`. |
  | `401` | `not signed in`: the request has no `X-Forwarded-Email`. |
  | `403` | The header isn't one email address, or was sent more than once. |
  | `404` | Nothing with that id belongs to the caller. |
  | `422` | A tool's server refused the value the user gave. |
  | `500` | The server couldn't read or write its data. |
  | `502` | Bifrost or a tool's server failed, or the caller's Bifrost key can't be used. |

  Branch on the status code. Error messages are written for people and may change.

---

## Authentication

There are no API tokens and no login endpoint. The caller is the email in the `X-Forwarded-Email` header, which the reverse proxy in front of the server sets after it has signed the user in. See [Sign-in in CONFIGURATION.md](./CONFIGURATION.md#3-sign-in).

- **Through the proxy:** authenticate as the proxy requires, for example with its session cookie. A header you send yourself must have no effect.
- **On the server's own machine, or in a local test:** send the header yourself.

```bash
SPARK=http://127.0.0.1:8080
curl -s -H 'X-Forwarded-Email: you@example.com' $SPARK/api/me
```

There are no roles. Every caller can use every endpoint, and only ever sees their own data, except for a chat another user shared, through its link.

---

## Endpoint index

| Method and path | Signed in | Section |
| --- | --- | --- |
| `GET /api/healthy/live` | no | [Public endpoints](#public-endpoints) |
| `GET /api/config` | no | [Public endpoints](#public-endpoints) |
| `POST /api/chat` | yes | [Send a message](#send-a-message) |
| `GET /api/conversations`, `GET /api/conversations/:id`, `PATCH /api/conversations/:id`, `DELETE /api/conversations/:id` | yes | [Chats](#chats) |
| `GET /api/conversations/:id/share`, `PUT /api/conversations/:id/share`, `DELETE /api/conversations/:id/share`, `GET /api/shared/:shareId`, `POST /api/shared/:shareId/fork` | yes | [Sharing a chat](#sharing-a-chat) |
| `POST /api/search` | yes | [Chats](#chats) |
| `GET /api/events` | yes | [Live changes](#live-changes) |
| `GET /api/models` | yes | [Models](#models) |
| `GET /api/tools`, `PUT /api/variables/:name`, `DELETE /api/variables/:name` | yes | [Tools and variables](#tools-and-variables) |
| `GET /api/usage` | yes | [Usage](#usage) |
| `GET /api/me`, `PATCH /api/me` | yes | [Profile](#profile) |
| `GET /iframe/api/config` | no | [Embedded chat](#embedded-chat) |
| `GET /iframe/api/me` | yes | [Embedded chat](#embedded-chat) |
| `POST /iframe/api/chat` | yes | [Embedded chat](#embedded-chat) |
| `POST /iframe/api/tool-result` | yes | [Client tools](#client-tools) |
| `GET /iframe/api/conversations`, `GET /iframe/api/conversations/:id`, `DELETE /iframe/api/conversations/:id` | yes | [Embedded chat](#embedded-chat) |

---

## Send a message

### `POST /api/chat`

Sends a message in a chat and streams the reply. A new `conversation` id starts a new chat. The server keeps the history, so send only the new message.

```json
{
  "conversation": "0c6f1b9e-5b0f-4d4e-9a39-6f8c1b2a7e10",
  "message": "What changed in the last Rust release?",
  "model": "deepseek-flash",
  "reasoningLevel": "low",
  "mcpServers": ["web_search"]
}
```

| Field | Required | Description |
| --- | --- | --- |
| `conversation` | yes | The chat id. |
| `message` | yes | The user's message. Not blank. |
| `model` | yes | A model name in Bifrost: 1 to 128 letters, digits or `.`, `_`, `:`, `/`, `+`, `-`. [`GET /api/models`](#get-apimodels) lists those offered to the caller. |
| `systemPrompt` | no | At most 32,000 bytes. Not saved, so send it with every message. |
| `reasoningLevel` | no | 1 to 20 lowercase letters, sent to the model as `reasoning_effort`. |
| `temperature` | no | 0 to 2. |
| `top_p` | no | 0 to 1. |
| `mcpServers` | no | At most 16 unique `server` names from [`GET /api/tools`](#get-apitools). Unknown ones are ignored. Without it, the model gets no MCP tools. |
| `tools` | no | [Client tools](#client-tools). |
| `images` | no | At most 6 base64 `data:` URLs of JPEG, PNG, WebP or GIF images. The model must have the capability `image`. |
| `files` | no | At most 5 text files as `{ "name", "text" }`, 200,000 bytes of text together. |
| `keepTurns` | no | To retry a message: how many of the chat's turns to keep before it. The rest are replaced once the new reply completes. |

The body may be at most 16 MiB.

Response `200`: `Content-Type: text/event-stream`, with the [reply events](#reply-events).

```bash
curl -sN -X POST $SPARK/api/chat \
  -H 'X-Forwarded-Email: you@example.com' \
  -H 'Content-Type: application/json' \
  -d '{"conversation":"test-1","message":"Hello","model":"deepseek-flash"}'
```

Errors before the stream starts:

- `400`: a malformed body, or a field that breaks its rule.
- `401`, `403`: see [Conventions](#conventions).
- `500`: the caller's saved variables can't be read.
- `502`: the caller's Bifrost key can't be found, created or used.

How a reply runs:

- **Tool rounds.** If the model calls tools, the server runs them and calls the model again, 10 rounds at most by default. A tool that fails gives the model an `error: …` result; the reply goes on.
- **One reply at a time.** A second message to the same chat waits until the first reply has ended.
- **Stopping.** Close the connection. The reply is dropped and the chat stays as it was.
- **Saving.** The chat is saved when the reply completes. Failed and stopped replies aren't saved.

---

## Reply events

Each event is one line, `data: <JSON>`, followed by a blank line. Lines that start with `:` are comments that keep the connection open.

| `type` | Fields | Meaning |
| --- | --- | --- |
| `delta` | `text` | The next piece of the reply. |
| `tool_call` | `id`, `name`, `arguments` | The server is running an MCP tool. `name` is `<server>-<tool>`, and `arguments` is a string of JSON. |
| `client_tool_call` | `id`, `name`, `arguments` | You must run this [client tool](#client-tools) and send its result. |
| `tool_result` | `id`, `name`, `text` | A tool's result, cut to 20,000 bytes by default. |
| `title` | `text` | The generated name of a new chat. |
| `summary` | `text` | One line about what the reply's tool calls did. A later `tool_call` makes it out of date, and another follows. |
| `done` | | The reply is complete. |
| `error` | `text` | The reply failed, and the chat is unchanged. |

- Ignore types you don't know. Empty fields are left out.
- `title` and `summary` need a `naming_model` in the config file. They can arrive up to 30 seconds after `done`, and the stream stays open for them. You can send the next message as soon as `done` arrives.

```
data: {"type":"tool_call","id":"call_1","name":"web_search-search","arguments":"{\"query\":\"rust release\"}"}

data: {"type":"tool_result","id":"call_1","name":"web_search-search","text":"..."}

data: {"type":"delta","text":"The last release "}

data: {"type":"delta","text":"adds..."}

data: {"type":"done"}
```

To get the whole reply, join the `text` of every `delta`.

---

## Client tools

A client tool is defined in the request and run by the caller. Send its definition in `tools`, with every message:

```json
{
  "name": "add",
  "description": "Adds two numbers.",
  "inputSchema": {
    "type": "object",
    "properties": { "a": { "type": "number" }, "b": { "type": "number" } },
    "required": ["a", "b"]
  }
}
```

- At most 32 tools, with unique names of 1 to 64 letters, digits or `_`.
- `inputSchema` must have `"type": "object"`.
- Descriptions and schemas are at most 64 KiB together.

When a `client_tool_call` event arrives, keep the stream open, run the tool and post its result.

### `POST /iframe/api/tool-result`

Takes the results for `/api/chat` and `/iframe/api/chat` alike.

Request: `{ "conversation": "...", "id": "<id of the client_tool_call>", "content": "<result>" }`. `content` is a string.

Response: `204`. The reply goes on.

Errors: `400` for a malformed body, `404` if no reply of the caller waits for this result. A reply waits 10 minutes, then the model gets an error as the result.

---

## Charts and diagrams

The server tells every model that it can draw in its replies. Both are fenced code blocks in the reply's text, and the web UI draws them. Other clients can show the block as it is, or draw it too.

A block with the language `chart` holds one JSON object:

```json
{
  "type": "bar",
  "title": "Requests per day",
  "unit": "requests",
  "labels": ["Mon", "Tue"],
  "series": [{ "name": "glm", "values": [12, 19] }]
}
```

| Field | Rule |
| --- | --- |
| `type` | `bar`, `line`, `area`, `pie` or `scatter`. |
| `title` | Not blank. |
| `unit` | Optional. |
| `stacked` | Optional, for `bar` and `area`. |
| `labels` | 1 to 200, or 8 for `pie`. Not used by `scatter`. |
| `series` | 1 to 8, or exactly 1 for `pie`. |
| `values` | A number or `null` for each label. For `pie`, no `null` or negative number. For `scatter`, 1 to 200 `[x, y]` pairs. |
| `xLabel`, `yLabel` | Optional, for `scatter`. |

A block with the language `mermaid` holds a [Mermaid](https://mermaid.js.org) diagram.

---

## Chats

The caller's saved chats at `/`. Chats made in embedded frames are [kept apart](#embedded-chat). A chat expires 30 days after its last completed reply by default. Pinned chats don't expire.

### `GET /api/conversations`

Lists saved chats: pinned ones first, then the others, each newest first.

Query: `offset` (default `0`) and `limit` (default and maximum `50`).

```json
[
  {
    "id": "0c6f1b9e-...",
    "title": "Rust release notes",
    "model": "deepseek-flash",
    "updatedAt": 1798329600,
    "pinned": false
  }
]
```

Errors: `400` if `offset` or `limit` isn't a non-negative integer.

### `GET /api/conversations/:id`

Response `200`: the chat.

```json
{
  "id": "0c6f1b9e-...",
  "title": "Rust release notes",
  "updatedAt": 1798329600,
  "pinned": false,
  "mcpServers": ["web_search"],
  "turns": [
    { "role": "user", "text": "What changed in the last Rust release?" },
    {
      "role": "assistant",
      "summary": "Searched the web for the last Rust release",
      "items": [
        {
          "type": "tool",
          "id": "call_1",
          "name": "web_search-search",
          "args": "{\"query\":\"rust release\"}",
          "result": "...",
          "client": false
        },
        { "type": "text", "text": "The last release adds..." }
      ]
    }
  ]
}
```

- A user turn also has `images` and `files` if the message had any.
- `summary` is left out if there is none.
- In a `tool` item, `args` is a string of JSON, `result` may be `null`, and `client` is `true` for a [client tool](#client-tools).

Errors: `404` for an unknown or expired chat, or one whose first reply hasn't completed.

### `PATCH /api/conversations/:id`

Request: at least one of these fields.

| Field | Description |
| --- | --- |
| `title` | The new name. Not blank, and cut to 80 characters. |
| `pinned` | `true` or `false`. |
| `mcpServers` | The servers whose tools the chat uses: at most 16 unique names. Replaces the list. |

Response `200`: the fields you sent, as saved.

Errors: `400` for an invalid field or none at all, `404` for a chat that isn't saved.

### `DELETE /api/conversations/:id`

Response: `204`, also if there was no such chat.

### Sharing a chat

A share shows the first turns of a saved chat to any signed-in user who has the link. The link includes the attachments, tool arguments and tool results of the shared turns. Later turns stay private until the next `PUT`. Without one, a rename, a retry of the last shared reply, and turns rewritten by a lower `keepTurns` still show. The link uses a server-made share id (a v4 UUID) and stops at `DELETE /api/conversations/:id/share`, when the chat is deleted, or when it expires; sharing again makes a new link. Forks stay after the link stops.

#### `GET /api/conversations/:id/share`

Response `200`: `{ "shareId": "...", "turns": 4, "total": 10 }`, or JSON `null` if the chat isn't shared. `turns` is how many turns are shared (at most `total`, the turns the chat has).

Errors: `404` if the id is invalid or there is no such chat.

#### `PUT /api/conversations/:id/share`

Takes no body. Shares every saved turn, keeping the existing `shareId` if the chat is already shared.

Response `200`: as `GET /api/conversations/:id/share`.

Errors: `404` if the chat isn't saved yet, or the id is invalid.

```bash
curl -s -X PUT -H 'X-Forwarded-Email: you@example.com' \
  $SPARK/api/conversations/test-1/share
```

#### `DELETE /api/conversations/:id/share`

Response: `204`, also if the chat wasn't shared or doesn't exist. Errors: `404` if the id is invalid.

#### `GET /api/shared/:shareId`

Response `200`: `{ "title": "Rust release notes", "turns": [...] }`, with `turns` as in [`GET /api/conversations/:id`](#get-apiconversationsid), limited to the shared turns and including their step summaries. It doesn't include the owner's email or chat id.

Errors: `404` if the link was stopped, or its chat was deleted or expired.

#### `POST /api/shared/:shareId/fork`

Copies the shared turns into the caller's own saved chat. The body may be at most 4096 bytes.

Request: `{ "id": "<new chat id>", "turns": 4, "mcpServers": ["web_search"] }`. `turns` is how many turns the caller saw; the fork takes at most that many and at most the shared turns. The fork gets the shared title and model, the caller's `mcpServers`, and copies of the shared step summaries.

Response `204`.

Errors: `400` if the body is malformed, `turns` is `0`, `id` is invalid or `mcpServers` is invalid; `404` as for `GET /api/shared/:shareId`; `409 this chat already exists` if the caller already has a chat with `id`.

### `POST /api/search`

Finds chats whose title or messages contain a text, ignoring case. Tool calls, their results and attached files aren't searched.

Request: `{ "text": "rust" }`.

Response `200`: at most 8 chats, as in `GET /api/conversations`, the most recently updated first.

---

## Live changes

### `GET /api/events`

Streams changes to the caller's chats at `/`, wherever they were made, as server-sent events.

| `type` | Fields | Meaning |
| --- | --- | --- |
| `ready` | `email` | Always first. Later changes follow. |
| `chat` | `id`, `title`, `updatedAt`, `pinned` | A chat was saved, renamed, pinned or unpinned. |
| `deleted` | `id` | The user deleted a chat. Not sent for chats that expire. |

The server ends the stream after an hour, or if you read it too slowly. Reconnect, and fetch the chats again once `ready` arrives, because missed events aren't repeated.

---

## Models

### `GET /api/models`

Lists the models the config file offers to the caller's level, in menu order.

```json
[
  {
    "name": "deepseek-flash",
    "label": "DeepSeek Turbo",
    "reasoningLevels": ["low", "medium", "high", "max"],
    "capabilities": ["image"],
    "settings": { "temperature": 1.0, "top_p": 1.0 }
  }
]
```

- Send `name` as `model` in [`POST /api/chat`](#post-apichat), and one of `reasoningLevels` as `reasoningLevel`.
- The server doesn't apply `settings` for you. Send them with each message.

Errors: `502` if Bifrost fails.

---

## Tools and variables

### `GET /api/tools`

Lists the [MCP servers](./CONFIGURATION.md#8-mcp-servers) the caller can use.

```json
[
  {
    "name": "Github",
    "server": "github",
    "enabled": false,
    "needs": [{ "name": "GITHUB_TOKEN", "hasDefault": false, "account": null }]
  },
  { "name": "Web Search", "server": "web_search", "enabled": true, "needs": [] }
]
```

| Field | Description |
| --- | --- |
| `name` | The name to show. |
| `server` | The name to send in `mcpServers`. |
| `enabled` | Whether a new chat in the web UI starts with it: whether the caller's last chat used it, or else the config file's default. |
| `needs` | Variables the tool uses. `hasDefault` is whether the server has a shared value to use until the caller sets their own. `account` is the account the caller's value belongs to, an empty string if that isn't known, or `null` if no value is set. |

### `PUT /api/variables/:name`

Saves the caller's value for a name in `needs`. The server first tries it with the tools that need it, but not with a tool that needs another name the caller hasn't set and that has no `default`.

Request: `{ "value": "..." }`, 1 to 1024 visible ASCII characters without spaces.

Response `200`: `{ "account": "jane" }`. No endpoint returns the value.

Errors:

- `400`: a malformed body or value.
- `404`: no server the caller can use needs this name.
- `422`: the tool's server refused the value.
- `502`: the tool's server couldn't be reached, or the caller's Bifrost key can't be used.

### `DELETE /api/variables/:name`

Removes the caller's value. Response: `204`, also if there was none. The token itself stays valid at its service.

---

## Usage

### `GET /api/usage`

What the caller's Bifrost key has used, by any app, for each model.

| Parameter | Description |
| --- | --- |
| `since` | Unix time in seconds. Only buckets that start at or after it count. |
| `unit` | The size of a bucket: `hour`, `day` or `week`. |
| `timeZone` | An IANA time zone, such as `Australia/Sydney`. |

All three are required. The report goes back 2 days by hour, 31 days by day and 91 days by week.

```json
{
  "unit": "day",
  "buckets": ["2026-12-25T13:00:00Z", "2026-12-26T13:00:00Z"],
  "models": [
    {
      "name": "DeepSeek Turbo",
      "tokens": [1200, 800],
      "cost": [0.01, 0.007],
      "inputTokens": 1500,
      "cachedTokens": 900
    }
  ]
}
```

- `tokens` and `cost` (US dollars) have one number for each bucket.
- `cachedTokens` is the part of `inputTokens` that was read from the provider's cache.
- `models` has at most 6 models with the most tokens, then `Other` for the rest.
- `buckets` and `models` are empty if there was no usage in the last 90 days.

Errors: `400` for a missing or invalid parameter, `502` if Bifrost fails.

---

## Profile

### `GET /api/me`

Response `200`: `{ "email": "jane.doe@example.com", "name": null }`. `name` is the name the caller chose, or `null`.

### `PATCH /api/me`

Request: `{ "name": "Jane Doe" }`, 1 to 100 characters. Response `200`: `{ "name": "Jane Doe" }`. Errors: `400` for an invalid name.

---

## Embedded chat

The API behind the frame that [EMBEDDING.md](./EMBEDDING.md) describes.

`POST /iframe/api/chat` and every `/iframe/api/conversations` endpoint need the header `X-Chat-History-Key`, which chooses the history: 1 to 260 visible ASCII characters without spaces. Without a valid one they return `400`. Chats under one key never appear under another, or at `/`.

### `GET /iframe/api/config`

Public. Response `200`: `{ "name": "Spark", "mcpServers": ["web_search"] }`, the name the chat shows (`iframe.name`) and the names of all MCP servers in the config file.

### `GET /iframe/api/me`

Finds the caller's Bifrost key, or creates it.

Response `200`: `{ "email": "jane.doe@example.com", "key_created": false, "imageModels": ["deepseek-flash"] }`. `imageModels` lists the names of all models in `model_config` with the capability `image`, in menu order, whatever the caller's level; `[]` if there are none.

Errors are JSON, `{ "error": "..." }`: `401`, `403`, or `502` if the key can't be found, created or used.

### `POST /iframe/api/chat`

Like [`POST /api/chat`](#post-apichat), with one difference: the stream has no `title` or `summary` events, and ends after `done`.

### Saved chats

| Endpoint | Response |
| --- | --- |
| `GET /iframe/api/conversations` | `200`, at most 50 chats, newest first: `[{ "id", "title", "model", "updatedAt" }]` |
| `GET /iframe/api/conversations/:id` | `200`, `{ "id", "title", "turns" }`, with `turns` as in [`GET /api/conversations/:id`](#get-apiconversationsid) but without `summary` |
| `DELETE /iframe/api/conversations/:id` | `204` |

An unknown id returns `404`, also for `DELETE`.

---

## Public endpoints

These need no sign-in from the server. The proxy in front of it may still ask for one.

| Endpoint | Response `200` |
| --- | --- |
| `GET /api/healthy/live` | `{ "status": "healthy" }` |
| `GET /api/config` | `{ "title": "Spark" }`, the app's name |
| `GET /iframe/api/config` | `{ "name": "Spark", "mcpServers": [...] }`; see [Embedded chat](#embedded-chat) |
| `GET /iframe/integration.js` | The [embedding script](./EMBEDDING.md) |
| `GET /docs/README.md` | Index of the agent docs that match the server's version |
