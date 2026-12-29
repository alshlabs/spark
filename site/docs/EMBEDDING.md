# Embedding

Spark Chat is a chat panel for other web pages. A small ES module, `integration.js`, creates the iframe, passes it your configuration and lets your page talk to it.

The examples use `https://chat.example.com` for the Spark server. Each server also serves an embedding guide that matches its version, at `/iframe/docs/iframe-integration.md`.

## Contents

1. [Requirements](#1-requirements)
2. [Quick start](#2-quick-start)
3. [Options](#3-options)
4. [The controller](#4-the-controller)
5. [Models](#5-models)
6. [Tools in your page](#6-tools-in-your-page)
7. [Server tools](#7-server-tools)
8. [Theme](#8-theme)
9. [Security](#9-security)
10. [Troubleshooting](#10-troubleshooting)

---

## 1. Requirements

- **Same site.** Your page and the chat must share a registrable domain, both over https. A chat on `chat.example.com` works on `wiki.example.com`, but not on `wiki.example.org`, because the browser doesn't send the chat's cookie there.
- **An allowed origin.** The chat server's config file must list your page's origin in [`iframe.allowed_origins`](./CONFIGURATION.md#6-the-config-file).
- **Content-Security-Policy.** If your page sends one, allow the chat's origin in `script-src` and `frame-src`.

Your app needs no proxy and isn't asked who the user is. The chat uses the user's own sign-in with the chat server, and shows a **Sign in** button if there is none.

---

## 2. Quick start

```html
<div id="chat" style="height: 600px"></div>

<script type="module">
  import { createSparkFrame } from "https://chat.example.com/iframe/integration.js";

  const { iframe, ctx } = createSparkFrame({
    baseUrl: "https://chat.example.com/iframe",
    historyKey: location.origin,
    availableModels: [{ id: "spark", modelID: "deepseek-flash" }],
  });

  document.getElementById("chat").appendChild(iframe);
  await ctx.start();
</script>
```

- Add the iframe to the page **before** you call `ctx.start()`.
- The iframe is invisible until `start()` resolves.
- It fills its container, so give the container a height.

---

## 3. Options

`createSparkFrame(options)` returns `{ iframe, ctx }`. It throws a `TypeError` if `baseUrl` or `historyKey` is missing or invalid, `colorScheme` is invalid, or `mcpServers` isn't an array.

| Option | Required | Default | Description |
| --- | --- | --- | --- |
| `baseUrl` | yes | | The chat's address, ending in `/iframe`. |
| `historyKey` | yes | | Which chat history to show. See [below](#history-key). |
| `availableModels` | yes | | The [models](#5-models) to offer. Without a valid one, the message box is disabled. |
| `defaultModel` | no | the first model | The `id` of the model selected at start. |
| `defaultReasoningLevel` | no | each model's first level | The reasoning level selected at start. |
| `showModelPicker` | no | `false` | Lets the user change the model. |
| `showReasoningLevelPicker` | no | `false` | Lets the user change the reasoning level. |
| `tools` | no | `[]` | [Functions in your page](#6-tools-in-your-page) that the model may call. |
| `mcpServers` | no | `[]` | Names of [server tools](#7-server-tools) the model may use. Fixed at start. |
| `colorScheme` | no | `"auto"` | `"light"`, `"dark"` or `"auto"`, which follows the user's system. |
| `theme` | no | `{}` | [Theme](#8-theme) overrides, as `{ light, dark }`. |
| `title` | no | `"Spark Chat"` | Accessible title of the iframe. |

### History key

Pages that pass the same `historyKey` show the user the same saved chats, also across sites.

- It is 1 to 260 visible ASCII characters without spaces, compared exactly.
- Start it with your origin: `location.origin`, or `` `${location.origin}/handbook` `` for one part of a site.
- To switch it, destroy the frame and create a new one.
- It sorts a user's chats but doesn't protect them. Another allowed site can use your key and show the same user those chats.

---

## 4. The controller

All methods except `on` and `destroy` return a promise. Those other than `start`, `on` and `destroy` reject until `start()` has connected to the chat.

| Method | Effect |
| --- | --- |
| `ctx.start({ timeout })` | Waits for the chat, sends the configuration and shows the iframe. `timeout` is in milliseconds, `15000` by default. After a failure you can call it again. |
| `ctx.setTheme(theme)` | Replaces the theme overrides. |
| `ctx.setColorScheme(scheme)` | Switches between `"light"`, `"dark"` and `"auto"`. |
| `ctx.setModel(id)` | Selects a model by its `id`, for the next message. |
| `ctx.setReasoningLevel(level)` | Selects a reasoning level, for the next message. |
| `ctx.setTools(tools)` | Replaces the page's tools, from the next message. |
| `ctx.newChat()` | Starts an empty chat. |
| `ctx.on(event, handler)` | Listens to an event. Returns a function that stops listening. |
| `ctx.destroy()` | Removes the iframe and its listeners. The controller can't be used afterwards. |

| Event | Detail | When |
| --- | --- | --- |
| `signedIn` | `{ email }` | The chat knows who the user is. |
| `signedOut` | `{ reason }` | There is no valid session. |
| `error` | `{ message }` | A chat request failed, or the page and the chat can't talk to each other. |

---

## 5. Models

```javascript
{
  id: "handbook",
  modelID: "deepseek-flash",
  displayName: "Handbook assistant",
  systemPrompt: "Answer questions about the company handbook. Be brief.",
  reasoningLevels: ["low", "high"],
  temperature: 1,
  top_p: 1,
  tools: ["current_page"],
}
```

| Field | Required | Description |
| --- | --- | --- |
| `id` | yes | Your name for it, unique in the list. |
| `modelID` | yes | The model name in Bifrost. The user's key must be allowed to use it. |
| `displayName` | no | Shown in the picker. Defaults to `modelID`. |
| `systemPrompt` | no | Up to 32,000 characters, sent with every message. |
| `reasoningLevels` | no | Levels to offer, in order, in lowercase letters. Without them, no level is sent. |
| `temperature`, `top_p` | no | 0–2 and 0–1. Without them, the provider's defaults apply. |
| `tools` | no | Names of the page's tools this model may use. Without it, all of them. |

Several entries may share a `modelID` with different system prompts, to act as different assistants. Invalid entries are skipped or reported as warnings in the browser console.

Spark adds its own instructions after `systemPrompt`, which let the model draw charts and [Mermaid](https://mermaid.js.org) diagrams in replies.

People attach images and plain-text files with the **+** button or by pasting into the message box. Text files work with any model. Images need the entry's `modelID` to be in the chat server's [`model_config`](./CONFIGURATION.md#7-models) with the capability `image`; for any other model only text files can be attached. `createSparkFrame` has no option for attachments.

---

## 6. Tools in your page

A tool is a function in your page that the model can call. Only its name, description and schema leave the page.

```javascript
{
  name: "current_page",
  description: "Returns the title and text of the page the user is reading.",
  inputSchema: { type: "object", properties: {} },
  execute: async (args, { signal }) => ({
    title: document.title,
    text: document.querySelector("main").innerText,
  }),
}
```

| Field | Required | Description |
| --- | --- | --- |
| `name` | yes | 1 to 64 letters, digits or `_`, unique. |
| `description` | yes | Tells the model what the tool does. |
| `inputSchema` | yes | A JSON schema with `type: "object"`. |
| `execute(args, { signal })` | yes | Returns a string or a JSON value, or a promise of one. An exception is sent to the model as `error: …`. `signal` aborts when the user presses Stop or the timeout passes. |
| `confirm` | no | `true` asks the user before each call, unless they switched the chat to **Auto**. Default `false`. |
| `timeout` | no | Milliseconds, `30000` by default. |

Limits: 32 tools, 64 KiB of descriptions and schemas together, and results of 20,000 bytes unless the server sets another limit. Longer results are cut.

> **Treat `args` as untrusted input.** The model chooses them, and text it has read can contain planted instructions. Tools run with the user's permissions in your page.
>
> - Validate `args` in `execute`. The chat doesn't check them against your schema.
> - Set `confirm: true` on tools that change, send or delete something. Users can turn the question off, so also check in `execute` whatever must never happen.
> - Don't return secrets. Results go to the model provider and are saved with the chat.

---

## 7. Server tools

`mcpServers` names [MCP servers](./CONFIGURATION.md#8-mcp-servers) whose tools the model may use. They run on the chat server, without asking the user.

```javascript
createSparkFrame({ ...options, mcpServers: ["web_search"] });
```

You can use every server in the chat server's config file. List them:

```sh
curl https://chat.example.com/iframe/api/config   # {"mcpServers":["web_search"],"name":"Spark"}
```

`ctx.start()` rejects if you name another one.

The chat works without a server's tools for users who [aren't allowed to use it](./CONFIGURATION.md#who-can-use-a-server), or who haven't set a [value it needs](./CONFIGURATION.md#values-that-users-set). They set values at `/`, in Settings → Tools, not in the frame.

---

## 8. Theme

A theme sets CSS variables for each colour scheme. Use their names without `--`, and list only what you change:

```javascript
theme: {
  light: { accent: "#0969da", radius: "4px" },
  dark: { accent: "#4493f8", bg: "#0d1117" },
}
```

| Group | Names |
| --- | --- |
| Surfaces | `bg`, `panel`, `raised`, `code-bg`, `border`, `scrollbar` |
| Text | `text`, `muted`, `faint`, `link` |
| Accent | `accent`, `accent-soft`, `on-accent` |
| Status | `ok`, `bad`, `bad-text`, `bad-bg` |
| Type | `sans`, `mono`, `font-size`, `line-height`, `font-size-small`, `font-size-code`, `line-height-code`, `weight-strong`, `weight-medium` |
| Shape | `radius`, `radius-small` |

Unknown names, and values that load something (such as `url(`), are ignored with a console warning. A theme can't load web fonts.

---

## 9. Security

- Only sites in `iframe.allowed_origins` can show the chat. Such a site learns the user's email, can offer tools to the model and can use every MCP server the user can, with the values they saved, so admins should list only sites they trust.
- Your page can't read the conversation. Your tools see the arguments the model sends them.
- The chat server decides who the user is. Your page can't.
- A system prompt is not a security boundary. It passes through the browser, and users can ask for anything their key allows.

---

## 10. Troubleshooting

| Symptom | Cause |
| --- | --- |
| `start()` rejects with `the chat did not load` | `baseUrl` is wrong, or your origin isn't in `iframe.allowed_origins`. |
| `start()` rejects with `mcpServers: not available on this server` | A name isn't in `mcp_servers` in the server's config file. |
| `start()` rejects with `add the iframe to the page before calling start()` | The iframe wasn't in the document yet. |
| The message box is disabled with "No model configured by the host page" | `availableModels` has no valid entry. See the console. |
| The user has signed in, but the chat still asks them to | The page and the chat are not on the same site. |
| The iframe stays blank | `start()` wasn't called, or it failed. |
