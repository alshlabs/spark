// Globals available to TypeScript workflow nodes, on top of the ECMAScript standard library.
// No other DOM or Node.js globals exist: `fetch`, `$` and the timer functions are the only ones, and there is no filesystem or module loader.

interface Console {
  /** Formats the arguments (objects as indented JSON) and writes them to the run's log. */
  log(...data: unknown[]): void;
  /** Same as `log`. */
  info(...data: unknown[]): void;
  /** Formats the arguments and writes them to the run's log as an error. */
  error(...data: unknown[]): void;
  /** Same as `error`. */
  warn(...data: unknown[]): void;
}

/** Items are kept as text; the typed methods convert them. A missing item reads as `null`. */
interface SparkStore {
  getString(key: string): Promise<string | null>;
  /** Rejects with a `TypeError` when the item is not an integer. */
  getInt(key: string): Promise<number | null>;
  /** Rejects with a `TypeError` when the item is not a finite number. */
  getFloat(key: string): Promise<number | null>;
  /** Rejects with a `SyntaxError` when the item is not JSON. */
  getJSON<T = unknown>(key: string): Promise<T | null>;
  /** Rejects with a `TypeError`, without writing, when `value` is not a string. */
  setString(key: string, value: string): Promise<void>;
  /** Rejects with a `TypeError`, without writing, when `value` is not an integer. */
  setInt(key: string, value: number): Promise<void>;
  /** Rejects with a `TypeError`, without writing, when `value` is not a finite number. */
  setFloat(key: string, value: number): Promise<void>;
  /** Rejects with a `TypeError`, without writing, when `JSON.stringify(value)` is `undefined`. */
  setJSON(key: string, value: unknown): Promise<void>;
  removeItem(key: string): Promise<void>;
  clear(): Promise<void>;
}

interface SparkEnv{
  getString(key: string): Promise<string | null>;
  /** Rejects with a `TypeError` when the item is not an integer. */
  getInt(key: string): Promise<number | null>;
  /** Rejects with a `TypeError` when the item is not a finite number. */
  getFloat(key: string): Promise<number | null>;
  /** Rejects with a `SyntaxError` when the item is not JSON. */
  getJSON<T = unknown>(key: string): Promise<T | null>;
}

interface SparkNode {
  /** Ends the node without output, so nothing after it runs. Takes effect even if the throw is caught. */
  skip(): never;
}

interface SparkSession {
  /** The id of this workflow run, e.g. for linking to it. */
  readonly workflow_run_id: string;
  /** Ends the run as cancelled once this node stops, so no other node runs. Takes effect even if the throw is caught. In a hook, fails the node instead. */
  cancel(options?: {
    /** Deletes the run and its logs once it ends, leaving no record of it. */
    silent?: boolean;
  }): never;
  /** Renames this run where it is listed and shown, in place of the workflow's name. Rejects an empty title. */
  setTitle(title: string): Promise<void>;
  /** Kept for the duration of one workflow run. */
  storage: SparkStore;
}

interface SparkWorkflow {
  readonly workflow_id: string;
  /** Kept across every run of the workflow. */
  storage: SparkStore;
  /** Read-only `workflows.env` from `config.yml`, shared by every workflow. Non-string values read as JSON text. */
  env: SparkEnv;
}

interface SparkConcurrency {
  /**
   * Makes this run the holder of `key`, which is shared by every workflow: prefix it, e.g. with
   * `workflow.workflow_id`, to keep it to one. The run that held it is cancelled, as
   * `cancelWorkflowRun` does, and the promise resolves once that run has stopped. The run keeps the
   * key until it ends. Claiming a key the run already holds does nothing. Rejects in a hook.
   */
  claim(key: string): Promise<void>;
}

interface SparkGlobal {
  /** `public_url` from `config.yml`; `null` when it is not set. */
  readonly public_url: string | null;
  /**
   * Asks the workflow run with this id to stop, as cancelling it from the UI does: its running agent
   * task is cancelled and no further node starts. Resolves `false` when no run with this id is
   * running. Rejects for this node's own run; use `session.cancel()` for that.
   */
  cancelWorkflowRun(id: string): Promise<boolean>;
  readonly concurrency: SparkConcurrency;
}

type HeadersInit = Headers | Record<string, string> | [string, string][];

/** Header names are case-insensitive; repeated headers read as one value joined by `, `. */
declare class Headers {
  constructor(init?: HeadersInit);
  get(name: string): string | null;
  has(name: string): boolean;
  set(name: string, value: string): void;
  append(name: string, value: string): void;
  delete(name: string): void;
  forEach(callback: (value: string, name: string, headers: Headers) => void): void;
  entries(): IterableIterator<[string, string]>;
  keys(): IterableIterator<string>;
  values(): IterableIterator<string>;
  [Symbol.iterator](): IterableIterator<[string, string]>;
}

interface RequestInit {
  /** Defaults to `GET`. */
  method?: string;
  headers?: HeadersInit;
  /** The whole body, sent at once. */
  body?: string | ArrayBuffer | Uint8Array | null;
  /** Defaults to `follow`. */
  redirect?: "follow" | "error" | "manual";
}

/** The body is read whole; each body method may be called once. */
interface Response {
  readonly ok: boolean;
  readonly status: number;
  readonly statusText: string;
  readonly url: string;
  readonly redirected: boolean;
  readonly headers: Headers;
  readonly bodyUsed: boolean;
  text(): Promise<string>;
  /** Rejects with a `SyntaxError` when the body is not JSON. */
  json<T = unknown>(): Promise<T>;
  arrayBuffer(): Promise<ArrayBuffer>;
}

/** Rejects with a `TypeError` on a network failure; an HTTP error status still resolves. */
declare function fetch(url: string, init?: RequestInit): Promise<Response>;

/** Calls `callback` once `ms` milliseconds have passed, with `args`. Returns an id for `clearTimeout`. */
declare function setTimeout<A extends unknown[]>(callback: (...args: A) => void, ms?: number, ...args: A): number;

/** Cancels a pending `setTimeout`, so its `callback` is not called. */
declare function clearTimeout(id?: number): void;

/** Calls `callback` with `args` every `ms` milliseconds. Returns an id for `clearInterval`. */
declare function setInterval<A extends unknown[]>(callback: (...args: A) => void, ms?: number, ...args: A): number;

/** Cancels a `setInterval`. */
declare function clearInterval(id?: number): void;

interface EventInit {
  bubbles?: boolean;
  cancelable?: boolean;
  composed?: boolean;
}

declare class Event {
  constructor(type: string, init?: EventInit);
  readonly type: string;
  readonly bubbles: boolean;
  readonly cancelable: boolean;
  readonly composed: boolean;
  /** Set only while the event is being dispatched. */
  readonly target: EventTarget | null;
  readonly currentTarget: EventTarget | null;
  readonly eventPhase: number;
  readonly defaultPrevented: boolean;
  readonly timeStamp: number;
  readonly isTrusted: boolean;
  readonly NONE: 0;
  readonly CAPTURING_PHASE: 1;
  readonly AT_TARGET: 2;
  readonly BUBBLING_PHASE: 3;
  /** Only marks a cancelable event, so `dispatchEvent` returns false. */
  preventDefault(): void;
  stopPropagation(): void;
  /** Also skips the rest of the listeners on the target. */
  stopImmediatePropagation(): void;
  /** The target while dispatching, otherwise empty. */
  composedPath(): EventTarget[];
}

interface CustomEventInit<T = any> extends EventInit {
  /** Defaults to `null`. */
  detail?: T;
}

declare class CustomEvent<T = any> extends Event {
  constructor(type: string, init?: CustomEventInit<T>);
  readonly detail: T;
}

interface EventListenerObject {
  handleEvent(event: Event): void;
}

type EventListener = ((event: Event) => void) | EventListenerObject;

interface AddEventListenerOptions {
  /** Only this value is used, to tell listeners apart on removal. */
  capture?: boolean;
  once?: boolean;
}

/**
 * Listeners run in the order they were added, once per dispatch, with the target as `this`. There
 * is no tree above the target, so every dispatch is at the target and `capture` never changes the
 * order. A listener that throws is reported with `console.error` and does not stop the others.
 */
declare class EventTarget {
  addEventListener(type: string, callback: EventListener | null, options?: boolean | AddEventListenerOptions): void;
  removeEventListener(type: string, callback: EventListener | null, options?: boolean | AddEventListenerOptions): void;
  /** Runs the `on<type>` handler, then `on<type>` as a function if set. Returns `!defaultPrevented`. */
  dispatchEvent(event: Event): boolean;
}

/** Aborted once by its controller, after which `aborted` stays true and `reason` keeps its value. */
declare class AbortSignal extends EventTarget {
  readonly aborted: boolean;
  /** `AbortError` when aborted without one. */
  readonly reason: any;
  onabort: ((event: Event) => void) | null;
  /** Throws `reason` when aborted. */
  throwIfAborted(): void;
  /** A signal that is already aborted with `reason`. */
  static abort(reason?: any): AbortSignal;
  /** A signal aborted with a `TimeoutError` after `ms` milliseconds, unless the script stops first. */
  static timeout(ms: number): AbortSignal;
}

declare class AbortController {
  readonly signal: AbortSignal;
  /** Aborts `signal`; later calls do nothing. */
  abort(reason?: any): void;
}

type ShellArg = string | number | (string | number)[];

interface ShellOptions {
  /** Relative to the run's workspace, where commands run by default. */
  cwd?: string;
  /**
   * Added to the command's environment: `PATH`, `HOME`, a temp directory in the workspace, and
   * `workflows.env` from `config.yml`. The server's own environment is not inherited.
   */
  env?: Record<string, string>;
  /** Written to stdin, then stdin is closed. Without it, stdin is empty. */
  input?: string;
  /** Resolve on a non-zero exit instead of rejecting. */
  nothrow?: boolean;
}

/** stdout and stderr are read whole, up to 64 MiB each. */
interface ShellOutput {
  /** `null` when the process was killed by a signal. */
  readonly exitCode: number | null;
  readonly stdout: string;
  readonly stderr: string;
  /** Throws a `SyntaxError` when stdout is not JSON. */
  json<T = unknown>(): T;
  /** stdout split on newlines, without the trailing empty line. */
  lines(): string[];
}

/** What `$` rejects with when a command does not exit with 0, unless `nothrow` is set. */
declare class ShellError extends Error {
  readonly output: ShellOutput;
}

interface Shell {
  /**
   * Runs the program directly, without a shell, so pipes, globs and redirects do not work.
   * Literal text is split on whitespace and quotes in it are not special. An interpolated value
   * joins the text it touches into one argument, and an array becomes one argument per item, so
   * values never need quoting. Rejects with a `TypeError` when the program cannot be started.
   */
  (strings: TemplateStringsArray, ...values: ShellArg[]): Promise<ShellOutput>;
  /** A `$` with these options merged into its own. */
  (options: ShellOptions): Shell;
}

declare var $: Shell;
declare var console: Console;
declare var node: SparkNode;
declare var session: SparkSession;
declare var workflow: SparkWorkflow;
declare var spark: SparkGlobal;
