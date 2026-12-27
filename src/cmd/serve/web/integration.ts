// Spark Chat integration script (ES module), served as /iframe/integration.js.
// Docs: docs/iframe-integration.md.
//
//   import { createSparkFrame } from 'https://chat.example.com/iframe/integration.js'
//   const { iframe, ctx } = createSparkFrame({
//     baseUrl: 'https://chat.example.com/iframe',
//     historyKey: location.origin,
//     availableModels: [...],
//   })
//   container.appendChild(iframe)
//   await ctx.start()
//
// Handshake (protocol v1): the frame posts {type:"spark:ready", v:1} to its
// parent; ctx.start() answers with {type:"spark:init", v:1, config} and a
// MessagePort. All later traffic uses that private port.
//
// No imports: host pages load this file without the frame's importmap.

const PROTOCOL = 1;
const SCHEMES = ["light", "dark", "auto"];

type ColorScheme = "light" | "dark" | "auto";
type ThemeInput = {
  light?: Record<string, unknown>;
  dark?: Record<string, unknown>;
};
type Theme = { light?: Record<string, string>; dark?: Record<string, string> };

/** A model the chat offers; modelID is the Bifrost model name. */
export type SparkModel = {
  id: string;
  modelID: string;
  displayName?: string;
  systemPrompt?: string;
  reasoningLevels?: string[];
  temperature?: number;
  top_p?: number;
  tools?: string[];
};

/** A function in the host page the model may call. Treat args as untrusted. */
export type SparkTool = {
  name: string;
  description: string;
  inputSchema: object;
  execute: (args: any, opts: { signal: AbortSignal }) => unknown;
  /** Ask the user to Allow/Deny each call first, unless they switched the chat to Auto. */
  confirm?: boolean;
  timeout?: number;
};

export type SparkFrameOptions = {
  /** The chat's address, such as https://chat.example.com/iframe (required). */
  baseUrl: string;
  /**
   * Which chat history to show (required): pages with the same key share one.
   * 1 to 260 visible ASCII characters without spaces; start it with your origin.
   */
  historyKey: string;
  /** Theme overrides per scheme (CSS variable names without "--"). */
  theme?: ThemeInput;
  colorScheme?: ColorScheme;
  /** Accessible title of the iframe. */
  title?: string;
  /** Models offered (required: the server has no default model). */
  availableModels?: SparkModel[];
  /** The id (not modelID) of the model selected at start; defaults to the first. */
  defaultModel?: string;
  /** Reasoning level selected at start (per model: falls back to its first level). */
  defaultReasoningLevel?: string;
  showModelPicker?: boolean;
  showReasoningLevelPicker?: boolean;
  tools?: SparkTool[];
  /**
   * Server tool sets (MCP servers, e.g. "web_search") the model may
   * use; fixed at start. start() rejects if one isn't available on the server.
   */
  mcpServers?: string[];
};

type SparkEvent = "signedIn" | "signedOut" | "error";
type Listener = (detail: any) => void;
type Pending = {
  resolve: () => void;
  reject: (err: Error) => void;
  timer: ReturnType<typeof setTimeout>;
};
type Data = Record<string, any>;

/**
 * Creates the chat iframe and a controller for it. Synchronous: nothing is
 * awaited until ctx.start(). The iframe stays invisible (it still takes up
 * its space) until ctx.start() resolves.
 */
export function createSparkFrame(options: SparkFrameOptions) {
  const {
    baseUrl,
    historyKey,
    theme = {},
    colorScheme = "auto",
    title = "Spark Chat",
    availableModels,
    defaultModel,
    defaultReasoningLevel,
    showModelPicker = false,
    showReasoningLevelPicker = false,
    tools = [],
    mcpServers = [],
  } = options || ({} as SparkFrameOptions);
  if (!baseUrl) {
    throw new TypeError(
      "createSparkFrame: baseUrl is required: the chat's address, such as https://chat.example.com/iframe",
    );
  }
  // The server has the same rule: the key travels in a header.
  if (typeof historyKey !== "string" || !/^[!-~]{1,260}$/.test(historyKey)) {
    throw new TypeError(
      "createSparkFrame: historyKey is required: 1 to 260 visible ASCII characters without spaces, such as location.origin",
    );
  }
  checkScheme(colorScheme);
  if (!Array.isArray(mcpServers))
    throw new TypeError(
      "createSparkFrame: mcpServers must be an array of names",
    );
  if (availableModels === undefined) {
    console.warn(
      "Spark Chat: availableModels is required: the chat can't send messages without a model.",
    );
  }

  const base = new URL(String(baseUrl).replace(/\/*$/, "/"), document.baseURI);
  const origin = base.origin;

  const iframe = document.createElement("iframe");
  iframe.src = new URL("./", base).href;
  iframe.title = title;
  iframe.setAttribute("allow", "clipboard-write");
  // Hidden until ctx.start() has delivered the configuration and the chat has applied it.
  Object.assign(iframe.style, {
    border: "0",
    width: "100%",
    height: "100%",
    display: "block",
    visibility: "hidden",
  });

  const config: Data = {
    historyKey,
    theme: copyTheme(theme),
    colorScheme,
    showModelPicker: showModelPicker === true,
    showReasoningLevelPicker: showReasoningLevelPicker === true,
    mcpServers: mcpServers.map(String),
  };
  if (defaultReasoningLevel !== undefined)
    config.defaultReasoningLevel = String(defaultReasoningLevel);

  // Tools: the execute functions stay here, in the host page; only the
  // definitions go into the frame.
  let handlers = new Map<
    string,
    { execute: SparkTool["execute"]; timeout: number }
  >();
  const running = new Map<string, AbortController>();
  function setToolConfig(list: unknown) {
    const defs = [];
    handlers = new Map();
    for (const t of Array.isArray(list) ? list : []) {
      if (!t || typeof t.name !== "string" || typeof t.execute !== "function") {
        console.warn(
          "Spark Chat: tool skipped: it needs a name and an execute function",
          t,
        );
        continue;
      }
      handlers.set(t.name, {
        execute: t.execute,
        timeout: Number(t.timeout) > 0 ? Number(t.timeout) : 30000,
      });
      defs.push({
        name: t.name,
        description: String(t.description ?? ""),
        inputSchema: t.inputSchema,
        confirm: t.confirm === true,
      });
    }
    config.tools = defs;
  }
  setToolConfig(tools);

  // The frame asks us to run a tool; the reply is always a string for the model.
  async function runTool(d: Data) {
    const h = handlers.get(d.name);
    const reply = (content: string) =>
      port &&
      port.postMessage({ type: "toolResult", callId: d.callId, content });
    if (!h) return reply(`error: unknown tool "${d.name}"`);
    const ac = new AbortController();
    running.set(d.callId, ac);
    const timer = setTimeout(
      () => ac.abort(new Error(`timed out after ${h.timeout} ms`)),
      h.timeout,
    );
    try {
      const aborted = new Promise((_, reject) =>
        ac.signal.addEventListener(
          "abort",
          () => reject(ac.signal.reason || new Error("stopped")),
          { once: true },
        ),
      );
      const result = await Promise.race([
        Promise.resolve().then(() => h.execute(d.args, { signal: ac.signal })),
        aborted,
      ]);
      reply(stringify(result));
    } catch (err) {
      reply(
        "error: " +
          (err instanceof Error && err.message ? err.message : String(err)),
      );
    } finally {
      clearTimeout(timer);
      running.delete(d.callId);
    }
  }
  if (availableModels !== undefined)
    config.availableModels = copyModels(availableModels);
  if (defaultModel !== undefined) config.defaultModel = String(defaultModel);
  const listeners = new Map<string, Set<Listener>>();
  const pending = new Map<number, Pending>();
  let nextId = 1;
  let port: MessagePort | null = null;
  let ready = false;
  const readyWaiters: Array<() => void> = [];
  let started = false;
  let startPromise: Promise<void> | null = null;
  let destroyed = false;

  const emit = (name: string, detail: unknown) => {
    for (const fn of listeners.get(name) || []) {
      try {
        fn(detail);
      } catch (err) {
        console.error(err);
      }
    }
  };

  // Installed now, so a "ready" sent before start() is not missed.
  function onWindowMessage(e: MessageEvent) {
    if (e.source !== iframe.contentWindow || e.origin !== origin) return;
    const d = e.data;
    if (!d || d.type !== "spark:ready") return;
    if (d.v !== PROTOCOL) {
      emit("error", {
        message: `Spark Chat: the frame speaks protocol v${d.v}, this script v${PROTOCOL}`,
      });
      return;
    }
    ready = true;
    readyWaiters.splice(0).forEach((fn) => fn());
    // The frame reloaded after start(): send the configuration again.
    if (started && port && !destroyed)
      connect(10000).catch((err) => emit("error", { message: err.message }));
  }
  window.addEventListener("message", onWindowMessage);

  function onPortMessage(e: MessageEvent) {
    const d: Data = e.data || {};
    const p = pending.get(d.id);
    if (d.type === "reply" && p) {
      pending.delete(d.id);
      clearTimeout(p.timer);
      warn(d.warnings);
      p.resolve();
    } else if (d.type === "event") {
      emit(d.name, d.detail);
    } else if (d.type === "toolCall") {
      void runTool(d);
    } else if (d.type === "toolCancel") {
      running.get(d.callId)?.abort(new Error("stopped"));
    }
  }

  function connect(timeout: number): Promise<void> {
    return new Promise((resolve, reject) => {
      if (port) port.close();
      const channel = new MessageChannel();
      const p = channel.port1;
      port = p;
      const timer = setTimeout(
        () =>
          reject(
            new Error("Spark Chat: the frame did not answer the init message"),
          ),
        timeout,
      );
      p.onmessage = (e) => {
        const d: Data = e.data || {};
        if (d.type === "ack") {
          clearTimeout(timer);
          warn(d.warnings);
          p.onmessage = onPortMessage;
          resolve();
        } else if (d.type === "nack") {
          clearTimeout(timer);
          reject(new Error("Spark Chat: " + d.message));
        } else {
          onPortMessage(e);
        }
      };
      iframe.contentWindow?.postMessage(
        { type: "spark:init", v: PROTOCOL, config },
        origin,
        [channel.port2],
      );
    });
  }

  function request(
    type: string,
    payload: Data,
    timeout = 10000,
  ): Promise<void> {
    if (destroyed) return Promise.reject(new Error("Spark Chat: destroyed"));
    const p = port;
    if (!p) return Promise.reject(new Error("Spark Chat: call start() first"));
    const id = nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`Spark Chat: no reply to ${type}`));
      }, timeout);
      pending.set(id, { resolve, reject, timer });
      p.postMessage({ ...payload, type, id });
    });
  }

  const ctx = {
    /** Waits for the frame, sends the configuration, resolves when the chat has applied it. */
    start({ timeout = 15000 }: { timeout?: number } = {}): Promise<void> {
      if (destroyed) return Promise.reject(new Error("Spark Chat: destroyed"));
      if (!iframe.isConnected)
        return Promise.reject(
          new Error(
            "Spark Chat: add the iframe to the page before calling start()",
          ),
        );
      if (startPromise) return startPromise;
      started = true;
      const deadline = Date.now() + timeout;
      const promise = (async () => {
        if (!ready) {
          await new Promise<void>((resolve, reject) => {
            readyWaiters.push(resolve);
            setTimeout(
              () =>
                reject(
                  new Error(
                    "Spark Chat: the chat did not load. Check baseUrl, and that the chat server's iframe.allowed_origins lists this site",
                  ),
                ),
              timeout,
            );
          });
        }
        await connect(Math.max(1000, deadline - Date.now()));
        iframe.style.visibility = "visible";
      })();
      startPromise = promise;
      promise.catch(() => {
        started = false; // allow another start()
        startPromise = null;
      });
      return promise;
    },

    /** Replaces the theme overrides ({light, dark}). */
    setTheme(theme: ThemeInput) {
      config.theme = copyTheme(theme);
      return request("setTheme", { theme: config.theme });
    },

    /** "light", "dark" or "auto" (follows the user's system setting). */
    setColorScheme(colorScheme: ColorScheme) {
      checkScheme(colorScheme);
      config.colorScheme = colorScheme;
      return request("setColorScheme", { colorScheme });
    },

    /** Selects one of availableModels by its id (for the next message). */
    setModel(id: string) {
      return request("setModel", { model: String(id) });
    },

    /** Chooses a reasoning level (e.g. "high"), for models that list it in reasoningLevels. */
    setReasoningLevel(level: string) {
      return request("setReasoningLevel", { level: String(level) });
    },

    /** Replaces the tools (same format as the tools option). */
    setTools(list: SparkTool[]) {
      setToolConfig(list);
      return request("setTools", { tools: config.tools });
    },

    /** Starts a new, empty conversation. */
    newChat() {
      return request("newChat", {});
    },

    /** Subscribes to "signedIn" ({email}), "signedOut" ({reason}) or "error" ({message}). Returns an unsubscribe function. */
    on(name: SparkEvent, fn: Listener) {
      let set = listeners.get(name);
      if (!set) listeners.set(name, (set = new Set()));
      set.add(fn);
      return () => listeners.get(name)?.delete(fn);
    },

    /** Removes listeners, closes the channel and removes the iframe. */
    destroy() {
      if (destroyed) return;
      destroyed = true;
      window.removeEventListener("message", onWindowMessage);
      for (const p of pending.values()) {
        clearTimeout(p.timer);
        p.reject(new Error("Spark Chat: destroyed"));
      }
      pending.clear();
      for (const ac of running.values()) ac.abort(new Error("destroyed"));
      running.clear();
      if (port) port.close();
      port = null;
      listeners.clear();
      iframe.remove();
    },
  };

  return { iframe, ctx };
}

function checkScheme(s: unknown) {
  if (typeof s !== "string" || !SCHEMES.includes(s))
    throw new TypeError(
      `Spark Chat: colorScheme must be one of ${SCHEMES.join(", ")}`,
    );
}

// Plain-data copy (postMessage can't carry functions anyway); validation happens in the frame.
function copyTheme(theme: ThemeInput): Theme {
  const out: Theme = {};
  for (const s of ["light", "dark"] as const) {
    const t = theme && theme[s];
    if (t && typeof t === "object") {
      out[s] = Object.fromEntries(
        Object.entries(t).map(([k, v]) => [k, String(v)]),
      );
    }
  }
  return out;
}

function warn(warnings: unknown) {
  for (const w of Array.isArray(warnings) ? warnings : [])
    console.warn("Spark Chat: " + w);
}

// Tool results go to the model as text.
function stringify(v: unknown): string {
  if (v === undefined || v === null) return "";
  if (typeof v === "string") return v;
  try {
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}

// Plain-data copy; validation happens in the frame.
function copyModels(models: unknown) {
  if (!Array.isArray(models)) return models;
  return models.map((m) => (m && typeof m === "object" ? { ...m } : m));
}
