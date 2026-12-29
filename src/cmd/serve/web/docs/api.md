# `/api`: the chat at `/`

Identity is the same as for [`/iframe`](iframe.md#identity). **Log out** in Settings → Account (`/(settings/account)`) opens `/oauth2/sign_out`, which the proxy must handle: it is oauth2-proxy's sign-out path, and Spark has no such route.

## `GET /api/config`

Settings for the page. Needs no identity. `Cache-Control: no-store`.

- `200` `{"title": "Spark"}`

`title` is the app's name, shown in the browser tab, at the top of the sidebar and as the installed app's name (`/manifest.json`): `app.title` in the [config file](iframe.md#mcp-servers), or `Spark` without it. Frames show `iframe.name` instead, which defaults to it.

## `GET /api/me`

The caller. Unlike [`/iframe/api/me`](iframe.md#get-iframeapime), it doesn't look up or create their Bifrost key. `Cache-Control: no-store`.

- `200` `{"email": "jane.doe@example.com", "name": null}`
- Errors are plain text: `401`/`403` as `/iframe/api/me`, `500 unable to read your profile`.

`name` is the full name the caller chose, or `null` if they haven't: the page then derives one from the email, "Jane Doe".

## `PATCH /api/me`

Sets the caller's full name, for the page's greeting, sidebar and initials. Body: `{"name": "…"}`; whitespace is collapsed. Names are kept in the table `users`.

- `200` `{"name": "Jane Doe"}`, as saved.
- Errors are plain text: `400` malformed, or a name that is empty, longer than 100 characters or has control characters, `401`/`403` as above, `500 unable to save your name`.

## `GET /api/models`

The models to offer the caller, from `model_config` in the [config file](iframe.md#models). `name` is the model name Bifrost accepts, `label` the name to show, `reasoningLevels` the reasoning levels to offer for it, in order (empty if it has none), `capabilities` what else it can do (`image`: it reads images, see [Chats](#chats)), and `settings` the `temperature` and `top_p` to send with each message to it (each omitted if not set). `Cache-Control: no-store`.

- `200` `[{"name": "deepseek-flash", "label": "DeepSeek Turbo", "reasoningLevels": ["low", "medium", "high", "max"], "capabilities": ["image"], "settings": {"temperature": 1.0, "top_p": 1.0}}]`
- Errors are plain text: `401`/`403` as [`/iframe/api/me`](iframe.md#get-iframeapime), `502` if a Bifrost request fails.

The list holds the models whose `access` names the caller's level: the name of the Bifrost team their virtual key belongs to, read on every request (admin API). No team, or no key yet, is `level-1`.

`access` only decides what is listed. Bifrost enforces access with its routing rules' CEL expressions, so keep the two in step.

## `GET /api/usage?since=<Unix time>&unit=<hour|day|week>&timeZone=<IANA name>`

Everything used on the caller's Bifrost key since `since` (seconds), by any app, per model. `Cache-Control: no-store`.

- `200` `{"buckets": ["2026-12-18T13:00:00Z"], "unit": "day", "models": [{"name": "DeepSeek Turbo", "tokens": [1200], "cost": [0.01], "inputTokens": 1100, "cachedTokens": 900}]}`
- Errors are plain text: `400` for a missing or invalid parameter, `401`/`403`/`502` as `GET /api/models`. If any Bifrost request fails, the whole request does.

`buckets` holds when each bucket starts: a whole hour, a midnight or a Monday's midnight in `timeZone`, by `unit`. The current one is last. Only buckets that start at or after `since` count, so make `since` the start of the first one. It can go back 2 days by hour, 31 by day and 91 by week; anything before that is left out. `tokens` and `cost` (US dollars) have one entry per bucket. `cachedTokens` is the part of `inputTokens` read from the provider's prompt cache. `buckets` and `models` are empty if the caller has had no usage in the last 90 days, which is how long Bifrost keeps it.

Read from Bifrost (admin API) on every request:

1. The caller's keys are all those named after their email (case-insensitive), deleted ones included.
2. A model is an entry of `model_reporting_mappings` in the [config file](iframe.md#models): its name is the `alias`, and its usage that of all its provider models. Names of provider models never reach the browser.
3. `models` has the 6 with the most tokens, in the order of the config file, including those without usage. The rest is `"Other"`, last, and only present if it has usage. It includes provider models that aren't in the config file, which the server logs.

## `GET /api/tools`

The tools to offer the caller, alphabetically by `name`: every server in the [config file](iframe.md#mcp-servers) except those whose `allowed_users` leaves the caller out. `server` is what to send in a chat's `mcpServers`. `Cache-Control: no-store`.

- `200` `[{"name": "Gitea", "server": "gitea", "enabled": true, "needs": [{"name": "GITEA_TOKEN", "hasDefault": true, "description": null, "account": null}]}, {"name": "Github", "server": "github", "enabled": false, "needs": [{"name": "GITHUB_TOKEN", "hasDefault": false, "description": "[Create a token](https://github.com/settings/tokens)", "account": null}]}, {"name": "Web Search", "server": "web_search", "enabled": true, "needs": []}]`
- Errors are plain text: `401`/`403` as `GET /api/models`, and `500 unable to read your settings`.

`name` is the server's `name` in the config file. Without one, it is `server` split on `_`, each word capitalized.

`enabled` is whether a new chat should start with the tool on: those in the `mcpServers` of the caller's most recently started saved chat at `/`. If that chat had none, every tool is off. Without such a chat, those in [`default_enabled_mcps`](iframe.md#mcp-servers). Servers the caller can't use, or no longer in the config file, are ignored, and a tool is off while some variable it needs has neither the caller's value nor a default.

`needs` holds the [variables](iframe.md#mcp-servers) the tool uses. `hasDefault` is `true` if the server has a shared value for it, used until the caller sets their own, so the tool can be on without one. `description` is the config file's Markdown on how to get a value, or `null`. `account` is the account the caller's value belongs to, an empty string if the service doesn't tell, or `null` if they haven't set one. Also `null` if the saved value can't be decrypted because the key changed. Turning on a tool in the page that has a `needs` entry with neither an `account` nor `hasDefault: true` opens Settings → Tools (`(settings/tools)`).

## `PUT /api/variables/<name>`

Saves the caller's own value for `<name>` (a `needs` name from `GET /api/tools`), replacing the one they had. Every tool that needs that name uses it. Body: `{"value": "…"}`, at most 1024 visible ASCII characters; surrounding whitespace is trimmed. The value is first tried out with every tool that needs it, except those that need another value the caller hasn't set and that has no default: by connecting to the server and, if it has a `get_me` tool (GitHub, Gitea), calling that.

- `200` `{"account": "jane"}`: saved.
- Errors are plain text: `400` malformed, `401`/`403`/`502` as [`/iframe/api/me`](iframe.md#get-iframeapime), `404` if no server the caller may use needs `<name>`, `422 Github refused this: <reason>`, `502 unable to check this with Github, try again later`, `500 unable to save it`.

Values are stored encrypted (AES-256-GCM, bound to the user and name) in the table `user_variables`, and no endpoint returns them. They are kept until removed.

## `DELETE /api/variables/<name>`

Removes the caller's value. `204`, also if there was none. A token stays valid in the service itself. `401`/`403` as above, `500 unable to remove it`.

## Chats

Like the iframe's endpoints, but with a history of their own: chats made here and in embedded frames never appear in each other's. No `X-Chat-History-Key` header is needed.

| Endpoint                         | Like                                                                                                                           |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `POST /api/chat`                 | [`POST /iframe/api/chat`](iframe.md#post-iframeapichat)                                                                        |
| `GET /api/conversations`         | [`GET /iframe/api/conversations`](iframe.md#get-iframeapiconversations)                                                        |
| `GET /api/conversations/<id>`    | [`GET /iframe/api/conversations/<id>`](iframe.md#get-iframeapiconversationsid)                                                 |
| `DELETE /api/conversations/<id>` | [`DELETE /iframe/api/conversations/<id>`](iframe.md#delete-iframeapiconversationsid), but `204` also if there was no such chat |

`mcpServers` may name any `server` from [`GET /api/tools`](#get-apitools); any other is ignored. A saved chat also has `mcpServers`: the list its first saved turn was sent with (`[]` for chats saved before it was recorded), or the one set since with `PATCH`. Later turns don't change it. It also has `updatedAt` and `pinned`, and so does each chat in the list, which has the pinned chats first, newest first, then the others.

Both `POST /api/chat` and [`POST /iframe/api/chat`](iframe.md#post-iframeapichat) take `images`: at most 6 base64 `data:` URLs of JPEG, PNG, WebP or GIF images, shown to the model after `message`, which is still required. Either body may be 16 MiB. `400` if the model doesn't have the capability `image` in [`model_config`](iframe.md#models).

- Images are saved in the chat's history, and a user turn in `GET /api/conversations/<id>` has them as `images`, left out if there are none.
- Every model call gets the newest 6 images of the chat (Sail's limit for DeepSeek); a note replaces older ones. A model without the capability gets a note instead of each image, so a chat can go on with one.
- In both chats, the page sends an image as it is if it is one of those types, at most 1 MiB and at most 2048 pixels on its longer side. Otherwise it is shrunk to that size and sent as a JPEG.

Both also take `files`, for any model: at most 5 plain-text files as `{"name": "notes.txt", "text": "…"}`, `name` 1 to 255 bytes without control characters, the texts at most 200,000 bytes together, else `400`.

- The model gets each as a text part after `message`: `<file name="notes.txt">`, the text and `</file>`, on lines of their own. Every later model call of the chat gets them again.
- They are saved in the chat's history, and a user turn in `GET /api/conversations/<id>` has them as `files`, left out if there are none.
- In both chats, the page reads UTF-8, UTF-16 (little-endian, with a byte order mark) and Windows-1252, whatever the file's extension, and refuses binary files such as PDF and Word. It cuts what doesn't fit, adds `[truncated]` and tells the user.

The naming model and the search use neither images nor files.

With a [naming model](iframe.md#chat-names), `POST /api/chat` also sends a `title` event with the generated name of a new chat. It can come after `done`: the stream then stays open for it, up to 30 s, and the next message can already be sent.

The naming model also writes one line, at most 80 characters, about what a reply with two or more tool calls did (`Searched the wiki for feature flag documents`), sent as a `summary` event. It gets the message, the model's remarks before tool calls, and the tools' names and arguments, each shortened, but no results and not the answer. It runs with the user's own key and starts with the answer, or at the end of the turn if the answer is short, so like `title` it can come up to 30 s after `done`. A `tool_call` after a `summary` voids it: another follows. If it fails, there is none and the log says why. In `GET /api/conversations/<id>` it is the assistant turn's `summary`, left out if there is none. Summaries are stored in the table `step_summaries` and deleted with the chat.

`PATCH /api/conversations/<id>` renames, pins or unpins a saved chat, or changes its `mcpServers`. Body: `{"title": "…", "pinned": true, "mcpServers": ["browser"]}`, with at least one of the three; whitespace in the title is collapsed and it is cut to 80 characters. `200` with the fields that were sent, as saved. Errors are plain text: `400` malformed, an empty title or an invalid `mcpServers`, `401`/`403` as above, `404` if there is no such saved chat, `500 unable to change the chat`. A pinned chat is kept until it is unpinned or deleted; unpinning it keeps it for another `--history-ttl-days`, without changing its `updatedAt`. Renaming doesn't change how long a chat is kept. `mcpServers` replaces the whole list: ≤ 16 unique names matching `[A-Za-z0-9_]{1,64}`, not checked against the caller's tools. It doesn't affect a reply in progress or change `updatedAt`.

Sharing a chat makes its first N turns readable by any signed-in user who has the link. `GET /api/conversations/<id>/share`, `PUT /api/conversations/<id>/share` and `DELETE /api/conversations/<id>/share` all answer `401`/`403` as above and use plain-text errors.

- `GET /api/conversations/<id>/share`: `200 {"shareId": "...", "turns": n, "total": m}`, or JSON `null` if the chat isn't shared; `Cache-Control: no-store`. `turns` is how many turns are shared, at most `total`, the turns the chat has. `404 this chat isn't saved: a new chat is saved after its first reply` if the chat isn't saved (the same message as `PUT`), `404 not found` if `<id>` is invalid, `500 unable to read the chat`.
- `PUT /api/conversations/<id>/share`, no body: shares every saved turn and keeps the existing `shareId` if the chat is already shared; a new v4 UUID otherwise. `200` with the same shape. `404 this chat isn't saved: a new chat is saved after its first reply` if the chat isn't saved (the same message as `PATCH`), `404 not found` if `<id>` is invalid, `500 unable to share the chat`. Reads, counts and writes in one transaction.
- `DELETE /api/conversations/<id>/share`: `204`, also if the chat wasn't shared or doesn't exist; `404 not found` if `<id>` is invalid, `500 unable to stop sharing the chat`.
- `GET /api/shared/<shareId>`: `200 {"title": "...", "turns": [...]}` with `no-store`, `turns` shaped as in `GET /api/conversations/<id>` for the shared turns, with their step summaries. `404 not found` if the share doesn't exist, was stopped, or its chat was deleted or expired; `500 unable to read the chat`. It never returns the owner's email or chat id.
- `POST /api/shared/<shareId>/fork`, body `{"id": "...", "turns": n, "mcpServers": [...]}` at most 4096 bytes: copies the first `min(n, shared turns)` turns into the caller's saved chat `id`, with the shared title and model, the caller's `mcpServers` and the shared step summaries, all in one transaction. `204`. `400 bad request` if the body is malformed or `turns` is `0`, `400` if `id` isn't a valid chat id or `mcpServers` is invalid, `404 not found` as for `GET /api/shared/<shareId>`, `409 this chat already exists` if the caller already has a chat `id` (expired but not yet deleted ones count too), `500 unable to fork the chat`.

The page `/shared/<shareId>` shows the shared turns read-only with a message box. Sending there forks into the caller's history with the caller's selected tools and opens `/chats/<new id>`. The chat's **Share** button opens the overlay `/share/<chat id>`, which shows Create link before sharing and the link with Update link and Stop sharing after; opening it creates or updates nothing. A link exposes the attachments, tool arguments and tool results of the shared turns, to any signed-in user who has it. Without an update, the link still shows a rename, a retry of the last shared reply, and turns rewritten by an API client sending a lower `keepTurns`. A link stops working with Stop sharing, when the chat is deleted or when it expires; sharing again creates a new link. Forks are independent and stay.

`GET /api/conversations` also takes `?offset=<n>&limit=<n>`: at most `limit` chats (default and maximum 50) after skipping the first `offset` (default 0). `400` if either is not a non-negative integer. The page `/chats` lists all saved chats this way, 30 at a time, and the sidebar 35 at a time.

`GET /api/events` tells a page what changes in the caller's chats, wherever the change was made. It is a `text/event-stream` of `data: <JSON>` events, each with a `type`; ignore types you don't know. `401`/`403` as above, `500 unable to follow your chats`.

| `type`    | Fields                               | Meaning                                                                                                                    |
| --------- | ------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `ready`   | `email`                              | Always first: changes from now on follow                                                                                   |
| `chat`    | `id`, `title`, `updatedAt`, `pinned` | A chat was saved, named, renamed, pinned or unpinned. All fields as in `GET /api/conversations`, whichever of them changed |
| `deleted` | `id`                                 | The user deleted a chat. Not sent for expired chats                                                                        |

Without events, a comment arrives every 15 s. The server ends the stream after 1 h, because it checks the login only when a stream opens, or when the client reads too slowly. Missed events are not sent again: after reconnecting, fetch the chats once `ready` arrives. The page keeps one stream open per tab, so serve it over HTTP/2: over HTTP/1.1 browsers allow about 6 connections per site across all tabs.

`POST /api/search` finds saved chats. Body: `{"text": "…"}`, at most 4096 bytes. `200` with the chats whose title, or a message by the user or the assistant, contains `text`, ignoring case and spaces around it; tool calls and their results are not searched. They look as in `GET /api/conversations`, but are at most 8 and the most recently updated first, pinned or not. Errors are plain text: `400` malformed, `401`/`403` as above, `500 unable to search the chats`.

The page picks a new chat's id (a UUID), opens `/chats/<id>` and streams the reply there. It sends the selected model's `name`, reasoning level and `settings`, and no system prompt. The server adds its instructions for [charts](iframe.md#charts) and [diagrams](iframe.md#diagrams). The tools are chosen before the first message, can be changed under the message box during the chat, and are sent as `mcpServers` with every message; servers the caller can no longer use are left out. A change is saved at once with `PATCH`, or for a new chat when its first reply completes. The chat is saved when its first reply completes; until then `GET /api/conversations/<id>` is `404`.
