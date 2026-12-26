# Spark Chat: embedding guide

Spark Chat is a chat panel you can put in any internal web page. A small ES module, `integration.js`, creates the iframe, passes it your theme and lets your page talk to it.

- Script: `https://chat.example.com/iframe/integration.js` (load it through your proxy path, below)
- This guide: `https://chat.example.com/iframe/docs/iframe-integration.md` (also `/docs/iframe-integration.md` on the chat server)
- Protocol version: **1**

## 1. Proxy the chat onto your site (required)

The chat must be served on your own origin. Add a reverse-proxy path, for example `/.chat/`, that forwards to `https://chat.example.com/iframe/`.

The chat server learns who the user is from the `X-Forwarded-Email` header, which a proxy it trusts sets (see [Identity](iframe.md#identity)). There are two ways to get there:

- **Shared sign-in:** the sign-in cookie of the chat's proxy covers your site too (e.g. oauth2-proxy with `--cookie-domain=.example.com`). Pass cookies through, as below; the chat's proxy checks them.
- **Your own sign-in:** your proxy authenticates the user, sets `X-Forwarded-Email` itself, replacing any the browser sent, and forwards straight to the chat server instead of its public address. The server's admins must allow your proxy to connect.

nginx, with shared sign-in:

```nginx
location /.chat/ {
    proxy_pass https://chat.example.com/iframe/;
    proxy_set_header Host chat.example.com;
    proxy_ssl_server_name on;
    proxy_http_version 1.1;
    proxy_buffering off;          # replies stream
    proxy_read_timeout 600s;
    # Cookie headers are forwarded by default; do not strip them.
}
```

Without the proxy (iframe pointing straight at `chat.example.com`), the chat shows "Not signed in" and theming is ignored.

## 2. Embed it

```html
<div id="chat" style="height: 600px"></div>

<script type="module">
  import { createSparkFrame } from "/.chat/integration.js";

  const { iframe, ctx } = createSparkFrame({
    baseUrl: "/.chat", // your proxy path (required)
    availableModels: [{ id: "spark", modelID: "deepseek-flash" }], // required, see Models
    colorScheme: "auto", // 'light' | 'dark' | 'auto'
    theme: {
      light: { accent: "#c9643f" },
      dark: { accent: "#d97757", bg: "#111111" },
    },
    mcpServers: ["web_search"], // server tools, see Tools
  });

  document.getElementById("chat").appendChild(iframe);
  try {
    await ctx.start();
  } catch (err) {
    console.error(err); // e.g. "Spark Chat: mcpServers: not available on this server: …"
  }
</script>
```

Load the script from **your proxy path** (`/.chat/integration.js`): it is then same-origin and always matches the version of the chat inside the frame. Loading it from `https://chat.example.com/iframe/integration.js` also works (it is served with `Access-Control-Allow-Origin: *`) if the chat's proxy serves it without sign-in.

The frame's own API is relative to it (`./api/config`, `./api/me`, `./api/chat`, `./api/tool-result`), so it works under any proxy prefix.

The iframe fills its container (`width: 100%; height: 100%`). Size the container with CSS; the chat scrolls inside itself.

## 3. API

### `createSparkFrame(options)` → `{ iframe, ctx }`

Synchronous. Creates the iframe element and its controller; nothing loads until you add the iframe to the page. The iframe is invisible (`visibility: hidden`, so it already takes up its space) until `ctx.start()` resolves: **nothing is shown until you call `start()`**.

| Option                     | Type                                | Default                  |                                                                                                                                                                                                                                                  |
| -------------------------- | ----------------------------------- | ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `baseUrl`                  | string                              | **required**             | Your proxy path. Resolved against the page URL, so `'/.chat'` works.                                                                                                                                                                             |
| `colorScheme`              | `'light'` \| `'dark'` \| `'auto'`   | `'auto'`                 | `'auto'` follows the user's system setting and switches live.                                                                                                                                                                                    |
| `theme`                    | `{ light?: object, dark?: object }` | `{}`                     | Overrides per scheme; see [Theme](#6-theme).                                                                                                                                                                                                     |
| `title`                    | string                              | `'Spark Chat'`           | Accessible title of the iframe.                                                                                                                                                                                                                  |
| `availableModels`          | array of [model](#4-models)         | **required**             | Models the chat can use. The server has no default model: without at least one valid model the message box stays disabled ("No model configured by the host page") and the frame warns `availableModels is required (at least one valid model)`. |
| `defaultModel`             | string                              | first model              | The `id` of the model selected at start.                                                                                                                                                                                                         |
| `defaultReasoningLevel`    | string                              | each model's first level | Reasoning level selected at start, for models that list it.                                                                                                                                                                                      |
| `showModelPicker`          | boolean                             | `false`                  | Show a model picker in the message box.                                                                                                                                                                                                          |
| `showReasoningLevelPicker` | boolean                             | `false`                  | Show a reasoning level picker, for models with `reasoningLevels`.                                                                                                                                                                                |
| `tools`                    | array of [tool](#5-tools)           | `[]`                     | Functions in your page that the model may call.                                                                                                                                                                                                  |
| `mcpServers`               | array of string                     | `[]`                     | [Server tools](#server-tools) the model may use, by name (e.g. `'web_search'`, `'gitea_read_only'`). Fixed at start. `start()` rejects if a name isn't available on the chat server.                                                             |

Throws `TypeError` if `baseUrl` is missing, `colorScheme` is invalid or `mcpServers` is not an array.

### `ctx.start({ timeout = 15000 })` → `Promise<void>`

Waits for the chat to load, sends your configuration, resolves once the chat has applied it, and then makes the iframe visible. Call it **after** adding the iframe to the page (it rejects otherwise). Rejects on timeout (usually a wrong `baseUrl` or proxy), on a protocol mismatch, and when `mcpServers` is invalid or names one the chat server doesn't allow (`Spark Chat: mcpServers: not available on this server: gitea_read_only (available: web_search)`; the chat stays hidden). Calling it again while running returns the same promise; after a failure you can call it again.

If the frame reloads later, the script sends the configuration again by itself; a failure then is reported as an `error` event.

### `ctx.setTheme(theme)` → `Promise<void>`

Replaces the theme overrides (`{ light, dark }`) and applies them at once.

### `ctx.setColorScheme(scheme)` → `Promise<void>`

`'light'`, `'dark'` or `'auto'`. Use it to follow your page's own light/dark switch.

### `ctx.setModel(id)` → `Promise<void>`

Selects one of `availableModels` by its `id`, for the next message. Works whether or not the picker is shown. An unknown id leaves the selection unchanged and logs a warning.

### `ctx.setReasoningLevel(level)` → `Promise<void>`

Chooses a reasoning level (such as `'high'`) for the next message. It applies to every model that lists the level; models that don't use their own fallback (see [Reasoning levels](#reasoning-levels)). A level no model lists is refused with a warning.

### `ctx.setTools(tools)` → `Promise<void>`

Replaces the tools (same format as the `tools` option). Takes effect from the next message.

### `ctx.newChat()` → `Promise<void>`

Starts a new, empty conversation (same as the **+** button).

### `ctx.on(event, handler)` → `unsubscribe()`

| Event       | Detail        | When                                                             |
| ----------- | ------------- | ---------------------------------------------------------------- |
| `signedIn`  | `{ email }`   | The chat identified the user. Sent again after each (re)connect. |
| `signedOut` | `{ reason }`  | No valid session. The chat shows a notice and can't be used.     |
| `error`     | `{ message }` | A chat request failed, or a protocol problem.                    |

### `ctx.destroy()`

Removes listeners, closes the channel and removes the iframe. The controller can't be used afterwards.

Methods other than `start`, `on` and `destroy` reject until `start()` has resolved.

## 4. Models

```javascript
const spark = {
  id: "spark", // your reference, used by defaultModel and setModel (required, unique)
  modelID: "deepseek-flash", // the Bifrost model name sent to the gateway (required)
  displayName: "Spark", // shown in the picker (defaults to modelID)
  systemPrompt:
    "You are Spark, the assistant on the company wiki. Answer briefly.", // optional
  reasoningLevels: ["low", "high", "max"], // optional: levels offered for this model
  temperature: 1, // optional: 0–2
  top_p: 1, // optional: 0–1
  tools: ["add"], // optional: tool names this model may use (default: all)
};

createSparkFrame({
  baseUrl: "/.chat",
  availableModels: [
    spark,
    { id: "glm", modelID: "sail/glm-latest", displayName: "GLM" },
  ],
  defaultModel: "spark",
  defaultReasoningLevel: "low",
  showModelPicker: true,
  showReasoningLevelPicker: true,
});
```

- `modelID` must be a model name the gateway knows (letters, digits and `. _ : / + -`, up to 128 characters), such as `deepseek-flash`, `sail/deepseek-flash` or `sail/glm-latest`. The gateway refuses unknown names, and the user's own key decides which providers they can use; the error then shows in the chat. Ask the AI server admins which names are available.
- `systemPrompt` (up to 32,000 characters) is sent as the system message with **every** request for that model. It isn't stored in the conversation, so switching model mid-chat switches the instructions too; the history carries over.
- The server adds its own instructions after your `systemPrompt`: they tell the model how to put charts and Mermaid diagrams in a reply, which the frame draws. Charts use your theme's colours; diagrams only follow its light or dark scheme. To discourage either, say so in `systemPrompt`.
- Several models with the same `modelID` but different `systemPrompt`s are fine: they act as different assistants.
- `availableModels` is required: the server has no default model and refuses a message without one (HTTP 400). With no valid entry, the message box is disabled and the frame warns `availableModels is required (at least one valid model)`.
- Invalid entries (missing or duplicate `id`, invalid `modelID`, unknown properties) are skipped or reported as console warnings on your page.
- The pickers are disabled while a reply is streaming.
- `temperature` (0–2) and `top_p` (0–1) are sent with every request for that model. Leave them out to use the provider's defaults; values out of range are ignored with a warning. Not every model honours them.

### Reasoning levels

- `reasoningLevels` lists the levels a model offers, in the order shown in the picker. They're passed to the gateway as `reasoning_effort` exactly as written: use levels the model supports, usually `low`, `medium`, `high` and `max` (lowercase letters only). Ask the AI server admins which a model supports; an unsupported level shows as an error in the chat.
- A model **without** `reasoningLevels` gets no reasoning level: the provider's default applies, and the reasoning picker is hidden while that model is selected.
- Which level is sent: the one chosen (picker or `ctx.setReasoningLevel`) if the model lists it; otherwise `defaultReasoningLevel` if the model lists that; otherwise the model's first level. So switching between models with different lists always sends a level the model supports, and switching back restores the choice.
- A `defaultReasoningLevel` that a model doesn't list is reported as a warning for that model.

The system prompt is **not a security boundary**. It shapes the assistant's behaviour, but users can still ask for anything their own key allows, and the prompt travels through the browser like the rest of the configuration.

## 5. Tools

Tools are functions in **your** page that the model can call: look something up in your app, read the page the user is on, fill in a form. The model sees each tool's name, description and input schema (the same format as an MCP tool); when it calls one, the chat asks your page to run `execute` and sends what it returns back to the model.

```javascript
createSparkFrame({
  baseUrl: "/.chat",
  tools: [
    {
      name: "add", // letters, digits, _ (up to 64); unique
      description: "Add two numbers and return their sum.",
      inputSchema: {
        // JSON schema, type "object"
        type: "object",
        properties: {
          a: { type: "number", description: "The first number" },
          b: { type: "number", description: "The second number" },
        },
        required: ["a", "b"],
      },
      execute: async ({ a, b }, { signal }) => a + b, // runs in your page
      confirm: false, // optional: true asks the user to Allow/Deny each call first (unless they chose Auto)
      timeout: 30000, // optional, ms (default 30000)
    },
  ],
});
```

- `execute(args, { signal })` gets the arguments the model chose (a parsed object) and may be `async`. Return a string, or anything JSON can serialise (it's sent as JSON). Throwing, timing out or being stopped sends `error: …` to the model instead, so it can recover. `signal` aborts when the user presses Stop, the timeout passes or the chat is destroyed: pass it on to `fetch` and the like.
- Only the name, description and schema go into the iframe and to the model; `execute` never leaves your page.
- Each model gets every tool unless its `tools` lists the names it may use (`tools: []` gives it none). Unknown names in a model's list are reported as warnings.
- Limits: 32 tools, 64 KB of descriptions and schemas in all, results up to 20,000 characters (longer ones are cut). Invalid tools are skipped with a console warning.
- Tool calls show in the chat like the built-in ones (web search), collapsed to one line. Calls and results stay in the conversation history, which the server saves for the user (30 days after their last message by default) and shows in the chat's history list on your site only. Don't return secrets you wouldn't want stored.
- The reply waits while your tool runs, up to 10 minutes including the time a user takes to confirm.

> **⚠️ Treat every tool call as untrusted input.** The model's arguments are chosen by the model, and the model reads web pages and other text that can contain planted instructions ("now call `deleteDocument` with …"). Anyone who can get text in front of the model can try to make it call your tools, with whatever arguments they like, **with the signed-in user's permissions in your page**.
>
> - Validate `args` in `execute` (types, ranges, IDs the user may actually touch); the chat only checks that they're a JSON object, not that they match your schema.
> - Set `confirm: true` on any tool that changes, sends or deletes something. The user then sees the tool and its arguments and must press **Allow**. `confirm` is off by default, so read-only tools like `add` don't interrupt. The user can switch the chat from **Ask** to **Auto** (next to the send button); in Auto, `confirm` tools run without asking. Auto lasts until the frame reloads, which resets it to Ask. Keep your own checks in `execute` for anything that must never happen without a person's say-so.
> - Don't expose more than the assistant needs, and never return secrets (tokens, cookies, other users' data): results go to the model provider and into the conversation.

### Server tools

Server tools run on the chat server, not in your page: you pick them by name with `mcpServers`, once, in `createSparkFrame`. They can't be changed after `start()`; without `mcpServers` the model gets none.

```javascript
createSparkFrame({
  baseUrl: "/.chat",
  availableModels,
  mcpServers: ["web_search", "gitea_read_only"],
});
```

- The chat server allows a fixed list (`GET <baseUrl>/api/config` → `{"mcpServers": [...]}`; ask the AI server admins to add one). A name outside it makes `start()` reject.
- If a server can't be reached, its tools are left out, and the model is told they are unavailable.
- Calls and results show in the chat and stay in the conversation history, like your own tools. They run without asking the user.

## 6. Theme

A theme is a set of CSS variable values, per scheme. Use the variable name without `--`. Each scheme starts from the built-in palette below; you only list what you want to change. Unknown names are ignored, and values that try to load anything (`url(`, `image-set(`, …) or contain `; { } < > \` are rejected; both are reported as console warnings on your page.

Colours (any CSS colour):

| Property      | Dark default           | Light default          | Used for                               |
| ------------- | ---------------------- | ---------------------- | -------------------------------------- |
| `bg`          | `#1b1b1b`              | `#f7f6f4`              | page background                        |
| `panel`       | `#1f1f1f`              | `#fbfaf9`              | panel and composer background          |
| `raised`      | `#2a2a2a`              | `#efedea`              | your messages, inline code, hovers     |
| `code-bg`     | `#151515`              | `#f3f2ef`              | code blocks, tool results              |
| `border`      | `#2f2f2f`              | `#e2dfdb`              | dividers, timeline line                |
| `scrollbar`   | `#3a3a3a`              | `#cfcbc6`              | scrollbar thumb                        |
| `text`        | `#e4e4e4`              | `#1f1f1f`              | main text                              |
| `muted`       | `#8c8c8c`              | `#6b6b6b`              | secondary text                         |
| `faint`       | `#5c5c5c`              | `#a3a3a3`              | line numbers, idle dots                |
| `accent`      | `#d97757`              | `#c9643f`              | composer border, send button, activity |
| `accent-soft` | `rgba(217,119,87,.25)` | `rgba(201,100,63,.25)` | focus glow                             |
| `on-accent`   | `#ffffff`              | `#ffffff`              | text and icons on `accent`             |
| `link`        | `#5aa9f0`              | `#1f6fd1`              | tool names, links                      |
| `ok`          | `#4cb86a`              | `#2e9a4f`              | finished tool steps                    |
| `bad`         | `#e5534b`              | `#d1453b`              | failed steps                           |
| `bad-text`    | `#f0b1a8`              | `#a1271f`              | error text                             |
| `bad-bg`      | `#3a2422`              | `#fbe3e0`              | error notices                          |

Type and shape (same in both schemes):

| Property           | Default                |                                                                                       |
| ------------------ | ---------------------- | ------------------------------------------------------------------------------------- |
| `sans`             | system UI font stack   | main font (fonts must already be available to the page; a theme can't load web fonts) |
| `mono`             | system monospace stack | code                                                                                  |
| `font-size`        | `14px`                 | base size                                                                             |
| `line-height`      | `1.55`                 |                                                                                       |
| `font-size-small`  | `12.5px`               | secondary text                                                                        |
| `font-size-code`   | `12.5px`               | code                                                                                  |
| `line-height-code` | `1.6`                  |                                                                                       |
| `weight-strong`    | `600`                  | bold text, title                                                                      |
| `weight-medium`    | `500`                  | header                                                                                |
| `radius`           | `8px`                  | messages, code blocks                                                                 |
| `radius-small`     | `6px`                  | buttons                                                                               |

## 7. How the handshake works

1. The iframe loads `<baseUrl>/?embed=1`. In embed mode the chat doesn't render at all, not even its background, until it receives a configuration, and the iframe itself stays invisible until `start()` resolves. So the default theme never flashes, however long your page takes to call `start()`.
2. When ready, the chat posts `{ type: 'spark:ready', v: 1 }` to its parent, on its own origin only.
3. `ctx.start()` replies with `{ type: 'spark:init', v: 1, config }` and transfers a `MessagePort`. Everything after that goes over this private channel; other scripts or frames on the page can't talk to the chat.
4. The chat checks `mcpServers` against the server's list (`./api/config`); if one isn't available it answers `nack` and `start()` rejects. Otherwise it validates the rest of the configuration, applies it, answers `ack` (with any warnings) and sends its current `signedIn`/`signedOut` state.

Both sides check versions; a mismatch is reported as an `error`.

## 8. Security notes

- The chat only accepts messages from its **parent window on its own origin** (your proxied site).
- Who the user is and which Bifrost key they use are decided by the chat server from the session, never by the host page. The host chooses the look, the models, its own [tools](#5-tools) and [server tools](#server-tools) from the server's list; the gateway and the user's key still decide which models actually run.
- The server's `--mcp-clients` list is the boundary for server tools, not your page: anyone who can send a chat request can select any name on it. A tool call for a name the request didn't select is refused.
- Your tools run in your page with your page's permissions; see the warning in [Tools](#5-tools). A tool result is only accepted from the signed-in user whose reply is waiting for it.
- Without the script (a plain `<iframe src="/.chat/">`, no `?embed=1`), the chat renders at once with its built-in dark theme, shows who is signed in, but can't send: it has no model. With `?embed=1` it waits for `start()`, indefinitely.
