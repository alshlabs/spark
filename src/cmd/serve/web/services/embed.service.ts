// Frame side of the integration (see integration.ts and docs/iframe-integration.md):
// handshake with the host page, theme and colour-scheme application, and
// events to/commands from the host.
//
// Only the parent window on this page's own origin is listened to: the
// chat must be proxied onto the host's site anyway (that is how sign-in
// works). Identity and keys are decided by the server; the host picks
// server tools at start from those the server allows.
import { rx } from "../libs/rx.ts";
import type { BackendService } from "./backend.service.ts";

const PROTOCOL = 1;

// Theme properties a host may set: the CSS variables in the first :root block
// of iframe.scss, without "--". Keep in step with iframe.scss (a Rust test checks).
export const TOKENS = [
  "bg",
  "panel",
  "raised",
  "code-bg",
  "border",
  "scrollbar",
  "text",
  "muted",
  "faint",
  "accent",
  "accent-soft",
  "on-accent",
  "link",
  "ok",
  "bad",
  "bad-text",
  "bad-bg",
  "sans",
  "mono",
  "font-size",
  "line-height",
  "font-size-small",
  "font-size-code",
  "line-height-code",
  "weight-strong",
  "weight-medium",
  "radius",
  "radius-small",
];

export type Model = {
  id: string;
  modelID: string;
  displayName: string;
  systemPrompt: string;
  reasoningLevels: string[];
  tools: string[] | null;
  temperature?: number;
  top_p?: number;
};

export type ToolDef = {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
  confirm: boolean;
};

export type Settings = {
  models: Model[];
  defaultModel: string;
  defaultReasoningLevel: string;
  showModelPicker: boolean;
  showReasoningLevelPicker: boolean;
  tools: ToolDef[];
  /** MCP servers sent with every message; fixed at start. */
  mcpServers: string[];
};

export type HostEvent = "signedIn" | "signedOut" | "error";
export type HostCommand = "newChat" | "setModel" | "setReasoningLevel";

type Scheme = "light" | "dark";
type Theme = Record<Scheme, Record<string, string>>;
type Message = Record<string, unknown>;

// Values may not load anything (url(), image-set(), …) or break out of the property.
const UNSAFE =
  /(url|image|image-set|cross-fade|element|src|expression)\s*\(|@import|\\|[;{}<>]/i;
const MODEL_ID = /^[A-Za-z0-9._:\/+-]{1,128}$/;
// Reasoning levels are passed to Bifrost as written (low, medium, high, max, …).
const LEVEL = /^[a-z]{1,20}$/;
const MODEL_KEYS = [
  "id",
  "modelID",
  "displayName",
  "systemPrompt",
  "reasoningLevels",
  "temperature",
  "top_p",
  "tools",
];
// No "-": server tool names always have one.
const TOOL_NAME = /^[A-Za-z0-9_]{1,64}$/;
const MAX_TOOLS = 32;
const MAX_MCP_SERVERS = 16;
const MAX_PROMPT = 32000;

const isObject = (v: unknown): v is Message =>
  v !== null && typeof v === "object" && !Array.isArray(v);

function defaultSettings(): Settings {
  return {
    models: [],
    defaultModel: "",
    defaultReasoningLevel: "",
    showModelPicker: false,
    showReasoningLevelPicker: false,
    tools: [],
    mcpServers: [],
  };
}

function validTheme(input: unknown, warnings: string[]): Theme {
  const out: Theme = { light: {}, dark: {} };
  if (!isObject(input)) return out;
  for (const [s, t] of Object.entries(input)) {
    if (s !== "light" && s !== "dark") {
      warnings.push(`unknown scheme "${s}" (use light or dark)`);
      continue;
    }
    if (!isObject(t)) continue;
    for (const [key, raw] of Object.entries(t)) {
      const name = key.replace(/^--/, "");
      if (!TOKENS.includes(name)) {
        warnings.push(`unknown property "${key}"`);
        continue;
      }
      const value = String(raw).trim();
      if (value === "" || value.length > 300 || UNSAFE.test(value)) {
        warnings.push(`rejected value for "${key}"`);
        continue;
      }
      out[s][name] = value;
    }
  }
  return out;
}

function validScheme(s: unknown, warnings: string[]): string {
  if (s === undefined) return "auto";
  if (s === "light" || s === "dark" || s === "auto") return s;
  warnings.push(`unknown colorScheme "${s}", using auto`);
  return "auto";
}

function validTools(list: unknown, warnings: string[]): ToolDef[] {
  if (list === undefined) return [];
  if (!Array.isArray(list)) {
    warnings.push("tools must be an array");
    return [];
  }
  const out: ToolDef[] = [];
  const seen = new Set<string>();
  list.forEach((t: unknown, i) => {
    const where = `tools[${i}]`;
    if (!isObject(t)) return warnings.push(`${where} is not an object`);
    const name = typeof t.name === "string" ? t.name : "";
    if (!TOOL_NAME.test(name))
      return warnings.push(
        `${where}.name must be letters, digits or _ (up to 64)`,
      );
    if (seen.has(name))
      return warnings.push(`${where}.name "${name}" is a duplicate`);
    const schema = t.inputSchema;
    if (!isObject(schema) || schema.type !== "object")
      return warnings.push(
        `${where} (${name}): inputSchema must be a JSON schema with type "object"`,
      );
    if (out.length >= MAX_TOOLS)
      return warnings.push(
        `${where} (${name}): more than ${MAX_TOOLS} tools; skipped`,
      );
    seen.add(name);
    out.push({
      name,
      description: String(t.description || "").slice(0, 4000),
      inputSchema: schema,
      confirm: t.confirm === true,
    });
  });
  return out;
}

// Unlike the rest of the configuration, a bad list fails start(): the host
// asked for tools the chat can't give it.
function checkMcpServers(list: unknown, allowed: string[]): string[] {
  if (list === undefined) return [];
  if (!Array.isArray(list)) throw new Error("mcpServers must be an array");
  if (list.length > MAX_MCP_SERVERS)
    throw new Error(`mcpServers: at most ${MAX_MCP_SERVERS} entries`);
  const names = list.map(String);
  const invalid = names.filter((n) => !TOOL_NAME.test(n));
  if (invalid.length)
    throw new Error(
      `mcpServers: invalid names: ${invalid.join(", ")} (letters, digits or _, up to 64)`,
    );
  if (new Set(names).size !== names.length)
    throw new Error("mcpServers: duplicate names");
  const missing = names.filter((n) => !allowed.includes(n));
  if (missing.length)
    throw new Error(
      `mcpServers: not available on this server: ${missing.join(", ")} (available: ${allowed.join(", ") || "none"})`,
    );
  return names;
}

function number(
  v: unknown,
  lo: number,
  hi: number,
  where: string,
  warnings: string[],
): number | undefined {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== "number" || !Number.isFinite(v) || v < lo || v > hi) {
    warnings.push(`${where} must be a number from ${lo} to ${hi}; ignored`);
    return undefined;
  }
  return v;
}

function validModels(list: unknown, warnings: string[]): Model[] {
  if (list === undefined) return [];
  if (!Array.isArray(list)) {
    warnings.push("availableModels must be an array");
    return [];
  }
  const models: Model[] = [];
  const seen = new Set<string>();
  list.forEach((m: unknown, i) => {
    const where = `availableModels[${i}]`;
    if (!isObject(m)) return warnings.push(`${where} is not an object`);
    const id = String(m.id ?? "");
    const modelID = String(m.modelID ?? "");
    if (!id || id.length > 128)
      return warnings.push(`${where}.id is missing or too long`);
    if (seen.has(id))
      return warnings.push(`${where}.id "${id}" is a duplicate`);
    if (!MODEL_ID.test(modelID))
      return warnings.push(`${where}.modelID is missing or invalid`);
    const prompt = m.systemPrompt == null ? "" : String(m.systemPrompt);
    if (prompt.length > MAX_PROMPT)
      return warnings.push(
        `${where}.systemPrompt is longer than ${MAX_PROMPT} characters`,
      );
    for (const k of Object.keys(m)) {
      if (!MODEL_KEYS.includes(k))
        warnings.push(`${where}: unknown property "${k}"`);
    }
    let levels: string[] = [];
    if (m.reasoningLevels !== undefined) {
      if (!Array.isArray(m.reasoningLevels))
        warnings.push(`${where}.reasoningLevels must be an array; ignored`);
      else {
        levels = [...new Set(m.reasoningLevels.map(String))].filter((l) => {
          if (LEVEL.test(l)) return true;
          warnings.push(
            `${where}.reasoningLevels: invalid level "${l}" skipped`,
          );
          return false;
        });
      }
    }
    const entry: Model = {
      id,
      modelID,
      displayName: String(m.displayName || modelID).slice(0, 80),
      systemPrompt: prompt,
      reasoningLevels: levels,
      tools: null,
    };
    if (m.tools !== undefined) {
      if (!Array.isArray(m.tools))
        warnings.push(`${where}.tools must be an array of tool names; ignored`);
      else entry.tools = m.tools.map(String);
    }
    const temperature = number(
      m.temperature,
      0,
      2,
      `${where}.temperature`,
      warnings,
    );
    const topP = number(m.top_p, 0, 1, `${where}.top_p`, warnings);
    if (temperature !== undefined) entry.temperature = temperature;
    if (topP !== undefined) entry.top_p = topP;
    seen.add(id);
    models.push(entry);
  });
  return models;
}

function validSettings(config: Message, warnings: string[]): Settings {
  const out = defaultSettings();
  out.models = validModels(config.availableModels, warnings);
  // The server has no default model: without one the chat can't send.
  if (!out.models.length)
    warnings.push("availableModels is required (at least one valid model)");
  out.defaultModel = out.models[0] ? out.models[0].id : "";
  if (config.defaultModel !== undefined) {
    if (out.models.some((m) => m.id === config.defaultModel))
      out.defaultModel = String(config.defaultModel);
    else
      warnings.push(
        `defaultModel "${config.defaultModel}" is not in availableModels; using "${out.defaultModel}"`,
      );
  }
  out.tools = validTools(config.tools, warnings);
  for (const m of out.models) {
    for (const name of m.tools || []) {
      if (!out.tools.some((t) => t.name === name))
        warnings.push(`model "${m.id}" lists unknown tool "${name}"`);
    }
  }
  if (config.showModelPicker !== undefined)
    out.showModelPicker = config.showModelPicker === true;
  if (config.showReasoningLevelPicker !== undefined)
    out.showReasoningLevelPicker = config.showReasoningLevelPicker === true;
  if (config.defaultReasoningLevel !== undefined) {
    const level = String(config.defaultReasoningLevel);
    if (!LEVEL.test(level))
      warnings.push(`defaultReasoningLevel "${level}" is invalid; ignored`);
    else {
      out.defaultReasoningLevel = level;
      for (const m of out.models) {
        if (m.reasoningLevels.length && !m.reasoningLevels.includes(level)) {
          warnings.push(
            `model "${m.id}" has no reasoning level "${level}"; it starts at "${m.reasoningLevels[0]}"`,
          );
        }
      }
    }
  }
  return out;
}

export class EmbedService {
  /** Model and tool settings from the host; defaults (no models) standalone. */
  @rx accessor settings: Settings = defaultSettings();

  /**
   * Resolves when the app may render: at once standalone; embedded, only
   * once the host's ctx.start() has delivered the configuration. Nothing is
   * drawn before that, so the default theme never flashes.
   */
  readonly whenConfigured: Promise<void>;

  readonly #backend: BackendService;
  readonly #root = document.documentElement;
  readonly #embedded =
    new URLSearchParams(location.search).get("embed") === "1" &&
    window.parent !== window;
  readonly #prefersLight = matchMedia("(prefers-color-scheme: light)");
  readonly #commands = new EventTarget();
  // Tool calls the host is running: callId -> resolve(content).
  readonly #hostCalls = new Map<string, (content: string) => void>();
  // Replayed to a new host connection (e.g. signedIn).
  readonly #lastEvents = new Map<HostEvent, unknown>();
  #theme: Theme = { light: {}, dark: {} };
  #scheme = "dark"; // standalone default
  #applied: string[] = [];
  #port: MessagePort | null = null;
  #configured: () => void = () => {};
  // The MCP clients the server allows (GET ./api/config); retried after a failure.
  #allowed: Promise<string[]> | null = null;
  #inits = 0;

  constructor(backend: BackendService) {
    this.#backend = backend;
    this.whenConfigured = new Promise(
      (resolve) => (this.#configured = resolve),
    );
    this.#prefersLight.addEventListener(
      "change",
      () => this.#scheme === "auto" && this.#apply(),
    );
    if (this.#embedded) {
      this.#root.classList.add("spark-pending");
      this.#allowedServers().catch(() => {}); // fetched early; reported at init
      window.addEventListener("message", (e) => void this.#onInit(e));
      window.parent.postMessage(
        { type: "spark:ready", v: PROTOCOL },
        location.origin,
      );
    } else {
      this.#apply();
      this.#reveal();
    }
  }

  /** The tool definitions a model may use: its own list, or all tools. */
  toolsFor(model: Model | undefined): ToolDef[] {
    const tools = this.settings.tools;
    if (!model || !model.tools) return tools;
    const allowed = model.tools;
    return tools.filter((t) => allowed.includes(t.name));
  }

  /**
   * The reasoning level to send for a model: the chosen one if the model
   * supports it, else defaultReasoningLevel if supported, else the model's
   * first level. Undefined for models without reasoningLevels (nothing sent).
   */
  levelFor(model: Model | undefined, chosen: string): string | undefined {
    const levels = model ? model.reasoningLevels : [];
    if (!levels.length) return undefined;
    if (levels.includes(chosen)) return chosen;
    if (levels.includes(this.settings.defaultReasoningLevel))
      return this.settings.defaultReasoningLevel;
    return levels[0];
  }

  /** Asks the host page to run a tool; resolves with the text result for the model. */
  callHostTool(callId: string, name: string, args: object): Promise<string> {
    const port = this.#port;
    if (!port) return Promise.resolve("error: the host page is not connected");
    return new Promise((resolve) => {
      this.#hostCalls.set(callId, resolve);
      port.postMessage({ type: "toolCall", callId, name, args });
    });
  }

  /** Tells the host to abort a running tool (its AbortSignal fires). */
  cancelHostTool(callId: string): void {
    if (this.#port && this.#hostCalls.has(callId))
      this.#port.postMessage({ type: "toolCancel", callId });
  }

  /** Sends an event to the host page, if embedded. */
  notifyHost(name: HostEvent, detail: unknown): void {
    if (name === "signedIn" || name === "signedOut") {
      this.#lastEvents.delete("signedIn");
      this.#lastEvents.delete("signedOut");
      this.#lastEvents.set(name, detail);
    }
    this.#port?.postMessage({ type: "event", name, detail });
  }

  /** Subscribes to a command from the host. Returns an unsubscribe function. */
  onHostCommand(name: HostCommand, fn: (detail: string) => void): () => void {
    const h = (e: Event) => fn(String((e as CustomEvent).detail ?? ""));
    this.#commands.addEventListener(name, h);
    return () => this.#commands.removeEventListener(name, h);
  }

  #command(name: HostCommand, detail?: string): void {
    this.#commands.dispatchEvent(new CustomEvent(name, { detail }));
  }

  #effectiveScheme(): Scheme {
    if (this.#scheme === "auto")
      return this.#prefersLight.matches ? "light" : "dark";
    return this.#scheme === "light" ? "light" : "dark";
  }

  #apply(): void {
    for (const name of this.#applied)
      this.#root.style.removeProperty("--" + name);
    this.#applied = [];
    const s = this.#effectiveScheme();
    this.#root.dataset.scheme = s;
    for (const [name, value] of Object.entries(this.#theme[s])) {
      this.#root.style.setProperty("--" + name, value);
      this.#applied.push(name);
    }
  }

  #reveal(): void {
    this.#root.classList.remove("spark-pending");
    this.#configured();
  }

  #settleHostCalls(content: string): void {
    for (const resolve of this.#hostCalls.values()) resolve(content);
    this.#hostCalls.clear();
  }

  #allowedServers(): Promise<string[]> {
    this.#allowed ??= this.#backend.allowedMcpServers().catch((err) => {
      this.#allowed = null;
      throw err;
    });
    return this.#allowed;
  }

  async #onInit(e: MessageEvent): Promise<void> {
    if (e.source !== window.parent || e.origin !== location.origin) return;
    const d: unknown = e.data;
    const p = e.ports[0];
    if (!isObject(d) || d.type !== "spark:init" || !p) return;
    if (d.v !== PROTOCOL) {
      p.postMessage({
        type: "nack",
        message: `unsupported protocol v${d.v} (this chat speaks v${PROTOCOL})`,
      });
      return;
    }
    const config = isObject(d.config) ? d.config : {};
    const init = ++this.#inits;
    let mcpServers: string[];
    try {
      let allowed: string[];
      try {
        allowed = await this.#allowedServers();
      } catch (err) {
        throw new Error(
          `could not load the chat server's configuration (${err instanceof Error ? err.message : err})`,
        );
      }
      mcpServers = checkMcpServers(config.mcpServers, allowed);
    } catch (err) {
      p.postMessage({
        type: "nack",
        message: err instanceof Error ? err.message : String(err),
      });
      return;
    }
    if (init !== this.#inits) return; // a newer spark:init arrived meanwhile
    const warnings: string[] = [];
    this.#theme = validTheme(config.theme, warnings);
    this.#scheme = validScheme(config.colorScheme, warnings);
    this.#apply();
    this.settings = { ...validSettings(config, warnings), mcpServers };
    this.#port?.close();
    this.#settleHostCalls(
      "error: the host page reconnected while the tool was running",
    );
    this.#port = p;
    p.onmessage = (ev) => this.#handle(p, isObject(ev.data) ? ev.data : {});
    p.postMessage({ type: "ack", warnings });
    for (const [name, detail] of this.#lastEvents)
      p.postMessage({ type: "event", name, detail });
    this.#reveal();
  }

  #handle(port: MessagePort, d: Message): void {
    if (d.type === "toolResult") {
      const callId = String(d.callId);
      const resolve = this.#hostCalls.get(callId);
      this.#hostCalls.delete(callId);
      if (resolve)
        resolve(
          typeof d.content === "string" ? d.content : String(d.content ?? ""),
        );
      return;
    }
    const warnings: string[] = [];
    const settings = this.settings;
    if (d.type === "setTheme") {
      this.#theme = validTheme(d.theme, warnings);
      this.#apply();
    } else if (d.type === "setColorScheme") {
      this.#scheme = validScheme(d.colorScheme, warnings);
      this.#apply();
    } else if (d.type === "newChat") {
      this.#command("newChat");
    } else if (d.type === "setModel") {
      if (settings.models.some((m) => m.id === d.model))
        this.#command("setModel", String(d.model));
      else warnings.push(`unknown model "${d.model}"`);
    } else if (d.type === "setTools") {
      this.settings = { ...settings, tools: validTools(d.tools, warnings) };
    } else if (d.type === "setReasoningLevel") {
      const level = String(d.level);
      if (settings.models.some((m) => m.reasoningLevels.includes(level)))
        this.#command("setReasoningLevel", level);
      else warnings.push(`no model has reasoning level "${level}"`);
    } else {
      warnings.push(`unknown command "${d.type}"`);
    }
    if (d.id != null) port.postMessage({ type: "reply", id: d.id, warnings });
  }
}
