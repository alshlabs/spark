# `/iframe`: Spark Chat

A chat panel embedded in host pages (e.g. a wiki). A host page loads it in an iframe straight from the chat server, `https://chat.example.com/iframe/`, where it uses the browser's sign-in with the chat; the host app isn't asked who the user is. The host page and the chat must be on the same site (the same registrable domain, both over https), or the browser doesn't send the chat's cookie into the frame. Every URL the frame uses is relative. Embedding: [iframe-integration.md](iframe-integration.md).

## Identity

- The server doesn't sign anyone in. A reverse proxy in front of it does (oauth2-proxy with Entra ID, Google, Keycloak…) and sends the user's email in `X-Forwarded-Email` (trimmed, lowercased).
- **The header is trusted as is.** Only the proxy may reach the server, and it must replace any `X-Forwarded-Email` the client sent, on every path. Otherwise anyone can be anyone.
- Missing, empty or unreadable header → no session (`401`). More than one, or a value that isn't a single email address → `403`.
- Any email domain is accepted, and a Bifrost key is created for a new user: the proxy must restrict who can sign in.
- `--debug-user-email` ignores the header: every request is that user (local testing only; a warning is printed at startup).
- The frame's files and `/iframe/api/config` must load without a session, so that the frame can offer to sign in. The proxy must require one at `/iframe/signed-in.html`: the frame's **Sign in** button opens it in a new tab, the proxy sends that tab to its login page, and the page then closes the tab. The frame calls `./api/me` again when it becomes visible or gets focus. `DEPLOY.md` in the repository has the nginx locations.
- The chat account is independent of the host app's. The two can differ; chats and costs belong to the chat account.

## Embedding sites

Every response for the frame's files (`/iframe/`, `/iframe/<path>`) has `Content-Security-Policy: frame-ancestors 'self' <iframe.allowed_origins>`, so browsers show the chat only on the listed sites and its own. Without the [config file](#mcp-servers) key it is only `'self'`.

```yaml
iframe:
  allowed_origins:
    - https://wiki.example.com
    - https://example.com
  name: Acme Helper # optional, default: app.title
```

`name` is shown in the frame's header and message box. It needs `allowed_origins` beside it.

Each entry is `http` (local testing) or `https`, a host and an optional port; it is lowercased. An empty list, or an entry with anything else (a path, a trailing `/`, a wildcard, whitespace, `;`, `,`, an IPv6 address), stops the startup.

## History key

The host page chooses which chat history the frame shows (`historyKey`). `POST /iframe/api/chat` and every `/iframe/api/conversations` endpoint need it in the header `X-Chat-History-Key`: 1 to 260 visible ASCII characters without spaces (e.g. `https://wiki.example.com/handbook`), compared exactly, including case. Missing or invalid: `400` (plain text). Pages that send the same key share one history, also across sites. It only sorts a user's own chats and protects nothing: users only ever reach their own, but any listed site can use another site's key.

Chats saved before the key existed have their page's bare host as the key (e.g. `wiki.example.com`).

## Virtual keys

Each user chats with the Bifrost virtual key whose name equals their email (case-insensitive, trimmed), via the admin API with HTTP Basic auth:

1. `GET /api/governance/virtual-keys?search=<email>&limit=100`; exact name matches only. More than one → error, nothing created.
2. None → `GET /api/providers`, then `POST /api/governance/virtual-keys` with `{"name": <email>, "description": "Created by spark on first use", "provider_configs": [{"provider": <each>, "allowed_models": ["*"], "key_ids": ["*"]}], "is_active": true}`. Creation is serialised, so concurrent first requests create one key. If the response has no `virtual_key.value`, the key is looked up again.
3. Disabled key or empty value → error. Keys are cached 5 min.

## Routes

| Method | Path                             | Auth             | Response                                                                                               |
| ------ | -------------------------------- | ---------------- | ------------------------------------------------------------------------------------------------------ |
| GET    | `/iframe`                        | none             | `301` → `/iframe/`                                                                                     |
| GET    | `/iframe/`                       | none             | The page (`web/iframe.html`); blank until a host page configures it                                    |
| GET    | `/iframe/debug`                  | none             | A host page with an editor for the options of `createSparkFrame`                                       |
| GET    | `/iframe/api/config`             | none             | JSON: the chat's name and the MCP servers host pages may select                                        |
| GET    | `/iframe/api/me`                 | session          | JSON identity                                                                                          |
| POST   | `/iframe/api/chat`               | session          | SSE stream                                                                                             |
| POST   | `/iframe/api/tool-result`        | session          | `204`                                                                                                  |
| GET    | `/iframe/api/conversations`      | session          | JSON: the caller's saved chats, newest first                                                           |
| GET    | `/iframe/api/conversations/<id>` | session          | JSON: one saved chat in display form                                                                   |
| DELETE | `/iframe/api/conversations/<id>` | session          | `204`                                                                                                  |
| GET    | `/iframe/integration.js`         | none, any origin | Host-side ES module (`web/integration.ts`, transpiled), `Access-Control-Allow-Origin: *`               |
| GET    | `/iframe/signed-in.html`         | by the proxy     | The page the **Sign in** button opens; closes its tab. `Cache-Control: no-store`                       |
| GET    | `/iframe/<path>`                 | none             | `web/<path>` (TSX/TS/SCSS transpiled on serve). Unknown paths fall back to `web/index.html` with `200` |

### `GET /iframe/api/config`

No session needed. `Cache-Control: no-store`. `200` `{"name": "Spark", "mcpServers": ["web_search", "gitea_read_only"]}`. `name` is the name the frame shows: `iframe.name` in the config file, else `app.title`, else `Spark`. `mcpServers` is the name of every [MCP server](#mcp-servers) in the config file, alphabetically, including those whose `allowed_users` leaves some users out. The frame reads it to check the host's `mcpServers` at `start()`.

### `GET /iframe/api/me`

Finds (or creates) the user's key. `Cache-Control: no-store`.

- `200` `{"email": "jane.doe@example.com", "key_created": false, "imageModels": ["deepseek-flash"]}`; `key_created` is `true` only on the request that created the key. `imageModels` is the name of every model in [`model_config`](#models) with the capability `image`, in menu order, whatever the caller's level; `[]` if there are none. The frame uses it to decide whether the selected model accepts images.
- Errors, JSON `{"error": "<message safe to show>"}`:

| Status | When                               | Example                                                                                                                                                                         |
| ------ | ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 401    | No session                         | `not signed in`                                                                                                                                                                 |
| 403    | Malformed, or more than one header | `"example.com" is not an email address`, `more than one X-Forwarded-Email header`                                                                                               |
| 502    | Key lookup/creation failed         | `your Bifrost key (jane.doe@example.com) is disabled`, `2 Bifrost keys are named …; ask an admin to remove the extras`, `bifrost GET /api/governance/virtual-keys: HTTP 401: …` |

### `POST /iframe/api/chat`

Body (JSON, ≤ 16 MiB):

```json
{
  "conversation": "6f1c0e4e-…",
  "message": "What's new in Rust?",
  "model": "sail/glm-latest",
  "systemPrompt": "Be brief.",
  "reasoningLevel": "high",
  "temperature": 0.3,
  "top_p": 0.9,
  "mcpServers": ["web_search"],
  "tools": [
    {
      "name": "add",
      "description": "Adds two numbers",
      "inputSchema": {
        "type": "object",
        "properties": { "a": { "type": "number" } }
      }
    }
  ]
}
```

| Field            | Required | Rule                                                                                                                                                                                                                                      |
| ---------------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `conversation`   | yes      | `[A-Za-z0-9._:-]{1,128}`                                                                                                                                                                                                                  |
| `message`        | yes      | Not blank                                                                                                                                                                                                                                 |
| `model`          | yes      | `[A-Za-z0-9._:/+-]{1,128}`. There is no server default: the host page picks it. Bifrost's routing rules and the user's key decide whether it exists                                                                                       |
| `systemPrompt`   | no       | ≤ 32000 bytes. Sent as the first (system) message of every model call, followed by the server's [chart](#charts) and [diagram](#diagrams) instructions; never stored                                                                      |
| `reasoningLevel` | no       | `[a-z]{1,20}`, sent as `reasoning_effort` as written                                                                                                                                                                                      |
| `temperature`    | no       | 0–2                                                                                                                                                                                                                                       |
| `top_p`          | no       | 0–1                                                                                                                                                                                                                                       |
| `tools`          | no       | Client tools run in the browser: ≤ 32, `name` `[A-Za-z0-9_]{1,64}` and unique, `inputSchema` an object with `"type": "object"`, descriptions + schemas ≤ 64 KiB                                                                           |
| `mcpServers`     | no       | MCP servers whose tools the model gets: ≤ 16, `[A-Za-z0-9_]{1,64}`, unique (else `400 bad request: …`). Names that aren't in the config file, or whose `allowed_users` leaves the caller out, are ignored. Omitted or empty: no MCP tools |
| `keepTurns`      | no       | To retry a message: the number of turns to keep before it, ≥ 0. Later ones are replaced when the new reply completes; if it fails, the history is unchanged                                                                               |

`images` and `files` work as at [`/api/chat`](api.md#chats), which holds the rules.

Unset optional fields are not sent to the model.

Errors before the stream are plain text: `400 bad request: <reason>` (e.g. `bad request: model is required`), then the `401`/`403`/`502` cases of `/iframe/api/me` with the message as the body, then `500 unable to read your settings`.

Otherwise `200`, `Content-Type: text/event-stream`, `Cache-Control: no-cache`, `X-Accel-Buffering: no`. Each event is `data: <json>\n\n`; empty fields are omitted. `: keep-alive` comments are sent every 15 s while idle.

| `type`             | Fields                                  | Meaning                                                                                                                                      |
| ------------------ | --------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `delta`            | `text`                                  | Reply text fragment                                                                                                                          |
| `tool_call`        | `id`, `name`, `arguments` (JSON string) | The server is running an MCP tool                                                                                                            |
| `client_tool_call` | `id`, `name`, `arguments`               | The browser must run this client tool and post the result to `./api/tool-result`                                                             |
| `tool_result`      | `id`, `name`, `text`                    | A tool's result (≤ `--max-tool-result-chars` bytes, cut on a character boundary + `\n[truncated]`)                                           |
| `title`            | `text`                                  | The new chat's generated name. Only from [`/api/chat`](api.md#chats)                                                                         |
| `summary`          | `text`                                  | One line that says what the turn's tool calls did. Only from [`/api/chat`](api.md#chats)                                                     |
| `done`             |                                         | The turn finished; the conversation history was updated                                                                                      |
| `error`            | `text`                                  | The turn failed (e.g. `model: …`, `stream: …`, `model returned an empty response`, `gave up after 10 tool rounds`); the history is unchanged |

The turn loop: call the model (`POST <bifrost>/v1/chat/completions`, streaming) with the system prompt, the history and the client tools; stream text as `delta`; if the reply has tool calls, run each in order (client tools by name; tools of a server in the request's `mcpServers`, i.e. named `<server>-<tool>`, on that server; any other name gets `error: tool <name> is not available`), append the results and call the model again, up to `--max-tool-rounds` rounds. Tool failures become `error: …` results the model sees. A client tool waits up to 10 min (`error: the tool did not return a result in time`). Reasoning is not kept in the history.

Each conversation is keyed by email, history key and conversation id (see [History key](#history-key)) and runs one turn at a time. After each completed turn the whole history (messages, tool calls and tool results as the model saw them; no reasoning, no system prompt) is saved to the database (`--database-url`), so a conversation continues after a restart or on another device: the first turn on a conversation not in memory loads it from the database (`error` event `unable to load this chat` if that fails). A save failure is only logged; the turn still ends with `done`. Failed and abandoned turns are not saved. If the browser disconnects, the turn is dropped on the next failed write (≤ 15 s) and the history stays as it was. Memory keeps a conversation for 6 h after its last use; the database keeps it for `--history-ttl-days` after its last completed turn (checked on every read, rows deleted every 10 min).

#### Charts

Both this endpoint and [`/api/chat`](api.md#chats) append instructions to the system prompt that tell the model it can put charts in a reply. A chart is a fenced code block with the language `chart`, holding one JSON object. It is part of the reply's text: in `delta` events, saved chats, search and the copy button it is that block. The web UI draws it.

````
```chart
{"type":"bar","title":"Requests per day","unit":"requests","labels":["Mon","Tue"],"series":[{"name":"glm","values":[12,19]}]}
```
````

| Field              | Rule                                                                                                                          |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| `type`             | `bar`, `line`, `area`, `pie` or `scatter`                                                                                     |
| `title`            | Not blank                                                                                                                     |
| `unit`             | Optional, for the value axis and tooltips                                                                                     |
| `stacked`          | Optional; `true` stacks a `bar` or `area` chart                                                                               |
| `labels`           | 1–200 strings or numbers (`pie`: at most 8). Not used by `scatter`                                                            |
| `series`           | 1–8 of `{"name", "values"}` (`pie`: exactly 1)                                                                                |
| `values`           | One number or `null` (no data) per label. `pie`: no `null` or negative number, and not all 0. `scatter`: 1–200 `[x, y]` pairs |
| `xLabel`, `yLabel` | Optional axis names, `scatter` only                                                                                           |

Unknown fields are ignored. A block that breaks a rule, is longer than 32768 characters, or is inside a list or quote is shown as a code block.

#### Diagrams

The same instructions tell the model it can put diagrams in a reply: a fenced code block with the language `mermaid`, holding the text of a [Mermaid](https://mermaid.js.org) 13 diagram. Like a chart, it is part of the reply's text, and the web UI draws it.

- It is drawn as an image: links and click actions in it don't work, and it loads nothing from other addresses. "View source" shows its text.
- The page sets the theme and font; a diagram's own `theme`, `themeVariables`, `themeCSS`, `darkMode` and `fontFamily` are ignored.
- A block that isn't valid Mermaid, has no closing fence, or is inside a list or quote is shown as a code block. So is one over Mermaid's limits (50,000 characters by default).

### `GET /iframe/api/conversations`

The caller's unexpired saved chats under this [history key](#history-key), newest first, at most 50: `[{"id": "…", "title": "…", "model": "…", "updatedAt": <unix seconds>}]`. `title` is the chat's [generated name](#chat-names), or else the first message with whitespace collapsed, cut to 80 characters (+ `…`); `model` is the last turn's. `500 unable to read the chat history` on a database error; `401`/`403` as `/iframe/api/me` (plain text).

### `GET /iframe/api/conversations/<id>`

One of the caller's chats: `{"id", "title", "turns"}`, where `turns` is

```json
[
  { "role": "user", "text": "…" },
  {
    "role": "assistant",
    "items": [
      {
        "type": "tool",
        "id": "…",
        "name": "web_search-web_search_exa",
        "args": "{…}",
        "result": "…",
        "client": false
      },
      { "type": "text", "text": "…" }
    ]
  }
]
```

A user turn has `images` and `files` as at [`/api/conversations/<id>`](api.md#chats), left out if there are none. One assistant turn holds everything between two user messages. `args` is the JSON arguments string, `result` is `null` if the history has none, `client` is true for a host page's tool, whose name never has a `-`. `404 not found` if the id is invalid, missing, expired, another user's or under another history key; `500 unable to read the chat`.

### `DELETE /iframe/api/conversations/<id>`

Deletes one of the caller's chats from the database and from memory. `204`; `404 not found` as above; `500 unable to delete the chat`.

### `POST /iframe/api/tool-result`

Body (JSON, ≤ 1 MiB + 4 KiB): `{"conversation": "…", "id": "<tool call id>", "content": "<result text>"}`. `id` 1–128 bytes. Content is truncated like tool results; blank becomes `(no result)`.

- `204`: delivered to the waiting turn.
- `400 bad request`, `401`/`403` (identity, plain text).
- `404 no tool call is waiting for this result`: nothing waits for this user, conversation and id (only the user whose turn waits can deliver).

## Upstream requests

Every outgoing request has `User-Agent: Spark Chat`.

- Model calls: `Authorization: Bearer <user's key>`, `x-session-id` and `x-bf-session-id` = the conversation id. Body: `model`, `messages`, `stream`, `tools` (client tools and those of the request's `mcpServers`), and `temperature`, `top_p`, `reasoning_effort` only when set. Tool rounds in `messages`, MCP and client tools alike, are an assistant message with `tool_calls` followed by one `role: "tool"` message per call (`tool_call_id` = the call's `id`, the same id as in the SSE events).
- [MCP servers](#mcp-servers): JSON-RPC over streamable HTTP (`initialize`, `notifications/initialized`, `tools/list`, once per turn; then `tools/call`; `DELETE` ends a session the server gave an `Mcp-Session-Id`, also if the turn is cancelled), with the configured headers. Timeouts: 10 s, `tools/call` 30 s.
- Timeouts: 30 s for the admin API; 10 min for model and tool calls; a model stream fails after 10 min without an event.

## MCP servers

All MCP servers are in `mcp_servers` in `--config-file`; without it there are none. Bifrost's own aren't used, unless one is added there by its URL.

The config file is read at startup. It holds credentials: keep it readable by the service only. An invalid file stops the startup with the line number.

```yaml
app: # optional
  title: Spark # optional, this is the default; see GET /api/config
  icon_path: icon.svg # optional, see below; default: Spark's own icon
naming_model: deepseek-flash # optional, see Chat names
model_config: [] # see Models
model_reporting_mappings: [] # see Models
iframe: # optional, see Embedding sites
  allowed_origins: [https://wiki.example.com]
  name: Spark # optional, default: app.title
default_enabled_mcps: [web_search, wiki_read_only] # optional, this is the default
mcp_servers:
  wiki_read_only: # [A-Za-z0-9_]{1,64}
    type: http # streamable HTTP, the only type
    name: Wiki # optional, default: Wiki Read Only (from the key)
    url: https://wiki.example.com/mcp
    headers: # optional, sent with every request
      Authorization: Bearer ${env.WIKI_API_KEY}
    session: turn # optional: turn (default) or call
    allowed_users: [jane@example.com] # optional, default: everyone
  github:
    type: http
    url: https://api.githubcopilot.com/mcp/readonly
    needs: # optional: variables that each user sets for themselves
      - key: GITHUB_TOKEN
        description: "[Create a token](https://github.com/settings/tokens)" # optional: Markdown shown with it in Settings → Tools
    headers:
      Authorization: Bearer ${needs.GITHUB_TOKEN}
  gitea:
    type: http
    url: https://gitea.example.com/mcp
    needs:
      - key: GITEA_TOKEN
        default: ${env.GITEA_TOKEN} # optional: shared value, used until the user sets their own
    headers:
      Authorization: Bearer ${needs.GITEA_TOKEN}
```

- `app.icon_path` is an SVG or a square PNG (use at least 512x512), relative to the config file's folder. It replaces `/favicon.ico`, `/iframe/favicon.ico` and the icons in `/manifest.json`. A missing or invalid file stops the startup.
- Tools are called `<server>-<tool>`. They run without asking the user, so prefer servers or addresses that can only read.
- `session: turn` uses one MCP session for all the tool calls of a turn. `session: call` opens a new one for each tool call and ends it afterwards, so nothing carries over between calls. A browser needs `turn`: with `call`, the page is gone after `goto`.
- `default_enabled_mcps` names the servers that are on at `/` for a user without a saved chat; later chats start with the tools of their last one. Use the `server` names of [`GET /api/tools`](api.md#get-apitools). Names that aren't in the file are ignored; `[]` turns all off. Host pages are not affected.
- Header values may contain variables. Any other `${…}` stops the startup:
  - `${env.<NAME>}`: an environment variable of the server, read at startup. An unset or empty one stops the startup.
  - `${user.gateway_user_api_key}`: the Bifrost virtual key of the user the request is for. The server that gets it can spend as that user, so only send it to servers you trust as much as Bifrost.
  - `${needs.<NAME>}`: the user's own value for a name in the server's `needs`, which they set in Settings → Tools ([`PUT /api/variables/<name>`](api.md#put-apivariablesname)). Without one, the name's `default`, if it has one. Servers that need the same name share its value, so only repeat a name for servers that may all see it.
  - `${user.email}`: the email the user signs in to Spark with. If the server knows the user by another address, use a name in `needs` instead.
  - `${base64(x)}`: `x` in standard base64, with padding, over its UTF-8 bytes. Spark's own function.
  - `${format('template', x, …)}`: `template` with `{n}` replaced by the n-th argument, counted from 0. `{{` and `}}` are literal braces, and surplus arguments are allowed. The template must be a quoted string, not a variable.
  - Functions go inside `${…}`, in GitHub Actions' call style. Arguments are variables, quoted strings or calls. A string is in single quotes, and `''` is a quote. Names are case-sensitive, and there is no `+`. Jira's basic auth: `Authorization: Basic ${base64(format('{0}:{1}', user.email, needs.JIRA_TOKEN))}`.
- `needs` is a list of `- key: <NAME>` entries, each with an optional `default` and `description`. The key must match `[A-Za-z0-9_]{1,64}` and be used in a header, and may be listed once per server, or the startup stops. So does a server with `needs` without `--token-key-file`. Frames use the values the user set at `/`, and can't ask for them: if one is missing and has no `default`, the turn goes on without the server's tools.
- `default` is a shared value that everyone uses until they set their own, which then replaces it. The user's value always wins, and a rejected one is not retried with the default. It holds text and `${env.<NAME>}` only, read at startup. It must not be empty and must be a valid header value. An unset or empty environment variable stops the startup, and so does any other `${…}`, such as `${needs.…}`, `${user.email}`, `${user.gateway_user_api_key}` or a function. Errors name the server and key, never the value. The shared token must be read-only and see only what every user may see.
- `description` is Markdown that tells people how to get a value, such as a link to where they create the token. Settings → Tools shows it below the name; links open in a new tab. It is shown as written: `${…}` has no meaning in it. If several servers need the same name, the first description is shown, by tool name.
- A tool can be turned on only when each of its `needs` has the user's value or a `default`; `hasDefault` in [`GET /api/tools`](api.md#get-apitools) says which needs have one.
- `name` is what people see at `/`, on the tool's toggle and in Settings → Tools. Without it, or with a blank one, it is made from the key. Everything else uses the key: `mcpServers`, `default_enabled_mcps` and the names of tools.
- `allowed_users` lists the emails (case-insensitive) of those who may use the server, at `/` and in frames; `[]` is nobody. For anyone else it is left out of `GET /api/tools`, ignored in a chat's `mcpServers`, and its `needs` don't count for `PUT /api/variables/<name>`. Without the key everyone may use it. `GET /iframe/api/config` still names the server.
- Host pages may use every server, with the configured headers and the user's own values: only list sites you trust with that in `iframe.allowed_origins`.
- If a server can't be reached or refuses the headers, the turn goes on without its tools, the model is told in the system prompt, and the log says why.

## Models

Two lists in the [config file](#mcp-servers), read at startup. Unknown keys and duplicates stop the startup.

```yaml
model_config: # the models offered at `/`; none without it
  - alias: DeepSeek Turbo # the name to show
    model_id: deepseek-flash # the name sent to Bifrost
    sort: 0 # optional: menu position, lowest first; those without come last, by alias
    access: [level-1, level-2] # the levels that see it
    reasoning_levels: [low, high] # optional, lowest first
    capabilities: [image] # optional; image: the model reads images in messages
    settings: { temperature: 1.0, top_p: 1.0 } # optional
model_reporting_mappings: # the names in GET /api/usage
  - alias: DeepSeek Turbo
    models: [mistral/deepseek-v4-1-flash-1017] # <provider>/<model> as in Bifrost's logs, case-sensitive
```

- `model_config` isn't used for usage, nor `model_reporting_mappings` for chatting. See [`GET /api/models`](api.md#get-apimodels) and [`GET /api/usage`](api.md#get-apiusagesinceunix-timeunithourdayweektimezoneiana-name).
- When a routing rule gets a new target, add that provider model to the mappings and keep the old one for past usage. Until then its usage is `"Other"`.
- `capabilities` decides whether people can attach images in the chat at `/` and in embedded chats, and must match what every provider model behind the routing rule accepts. `image` is the only one; any other stops the startup.
- Host pages choose their own models (`availableModels`); `model_config` doesn't limit them, but only models listed there with `image` take images.

## Chat names

With `naming_model` in the [config file](#mcp-servers), that model names each new chat from its first message, at `/` and in frames. Without it, or with an empty one, naming is off and a chat's title stays its first message. At `/` it also [summarizes tool calls](api.md#chats).

- It runs while the first reply is written, with the user's own key, so it should be a model everyone may use. `temperature`, `top_p` and the reasoning level (the first of `reasoning_levels`) come from its [`model_config`](#models) entry; a model the user isn't offered gets none of them.
- Only the first 4000 bytes of the message are sent, in a request with the chat's `x-bf-session-id`.
- If it fails or takes over 30 s, the title stays the first message and the log says why. A chat is only named on its first completed turn, and never after the user renamed it.
- A chat whose first reply ends sooner is saved under its first message and renamed when the name arrives.

## `serve` flags

| Flag                       | Environment variable           | Default                                                                                                                                                                                                                                                                       |
| -------------------------- | ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--address`, `--port`      |                                | `127.0.0.1`, `8080`. Only the [proxy](#identity) may reach the server                                                                                                                                                                                                         |
| `--bifrost-url`            | `SPARK_BIFROST_URL`            | `http://localhost:5050`. Inference and the admin API                                                                                                                                                                                                                          |
| `--bifrost-admin-username` | `SPARK_BIFROST_ADMIN_USERNAME` | required                                                                                                                                                                                                                                                                      |
| `--bifrost-admin-password` | `SPARK_BIFROST_ADMIN_PASSWORD` | required                                                                                                                                                                                                                                                                      |
| `--config-file`            | `SPARK_CONFIG_FILE`            | unset. YAML file with the [app's name and icon](api.md#get-apiconfig), the [models](#models) to offer and report usage under, the [MCP servers](#mcp-servers), those on by default, the [naming model](#chat-names) and the [sites that may embed the chat](#embedding-sites) |
| `--max-tool-rounds`        | `SPARK_MAX_TOOL_ROUNDS`        | `10` (≥ 1)                                                                                                                                                                                                                                                                    |
| `--max-tool-result-chars`  | `SPARK_MAX_TOOL_RESULT_CHARS`  | `20000` bytes (≥ 1)                                                                                                                                                                                                                                                           |
| `--database-url`           | `SPARK_DATABASE_URL`           | `sqlite::memory:` (saved chats last until exit). `postgres://user@host/db` or `sqlite://<file>?mode=rwc`; the schema is created at startup, and startup fails if the database can't be reached                                                                                |
| `--database-password-file` | `SPARK_DATABASE_PASSWORD_FILE` | unset. File whose content (trailing whitespace trimmed) is used as the password in `--database-url`                                                                                                                                                                           |
| `--token-key-file`         | `SPARK_TOKEN_KEY_FILE`         | unset. File holding the key that encrypts the [values](api.md#put-apivariablesname) users save: 32 bytes in base64 (`openssl rand -base64 32`). Required if a server in the config file has `needs`, except with the default in-memory database, which gets a random key      |
| `--history-ttl-days`       | `SPARK_HISTORY_TTL_DAYS`       | `30` (1–65535): days a saved chat is kept after its last completed turn, or after it was unpinned if later; pinned chats don't expire ([`/api`](api.md#chats) only)                                                                                                           |
| `--debug-user-email`       | `SPARK_DEBUG_USER_EMAIL`       | unset. Local testing only                                                                                                                                                                                                                                                     |
