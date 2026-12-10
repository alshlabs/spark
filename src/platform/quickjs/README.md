# quickjs

Runs TypeScript in an embedded [QuickJS](https://bellard.org/quickjs/) engine via [`rquickjs`](https://docs.rs/rquickjs).
Types are stripped with [`oxc`](https://docs.rs/oxc) before the module runs; nothing type-checks it.

A script is an ES module whose default export is a function. The function receives a JSON input
and returns a JSON-serializable result, directly or as a promise.

## Usage

```rust
use std::time::Duration;

use crate::platform::quickjs;
use crate::platform::quickjs::QuickJsError;
use crate::platform::quickjs::QuickjsBindings;

#[derive(Clone)]
struct Bindings;

impl QuickjsBindings for Bindings {
  fn stdout(&self, message: &str) {
    println!("{message}");
  }

  fn stderr(&self, message: &str) {
    eprintln!("{message}");
  }
}

let code = r#"
  export default async (input: { items?: string[] }) => {
    console.log("got", input);
    if (!input.items) throw new Error("no items");
    return { count: input.items.length };
  }
"#;

let input = serde_json::json!({ "items": ["a", "b", "c"] });

match quickjs::execute(code, "count_items", &Bindings, &input, Some(Duration::from_secs(5)), 64 * 1024 * 1024).await {
  Ok(output) => println!("{output}"), // {"count":3}
  Err(QuickJsError::Exception { message, stack }) => eprintln!("{message}\n{stack}"),
  Err(QuickJsError::Timeout) => eprintln!("script ran longer than 5s"),
  Err(err) => return Err(err.into()),
}
```

## API

### `execute(code, name, bindings, input, timeout, heap_limit) -> Result<serde_json::Value, QuickJsError>`

Compiles the TypeScript `code`, then evaluates it as an ES module named `name` (shown in stack traces), calls its default export with `input`, and awaits the result if
it is a promise.

- `input` and the result cross the boundary as JSON (`JSON.parse` / `JSON.stringify`).
- A result with no JSON form (`undefined`, a function) is returned as `null`.
- Each call gets a fresh runtime: no state survives between calls.
- `timeout: Option<Duration>` bounds the whole call. Past it, the script is stopped and the call
  returns `QuickJsError::Timeout`. `None` means no limit.
- `heap_limit: usize` caps the script's memory in bytes. Past it, allocations throw.

The timeout must be passed here rather than applied by the caller: wrapping the call in
`tokio::time::timeout` cannot stop synchronous JavaScript such as `while (true) {}`, because the
engine never yields. `execute` sets a QuickJS interrupt handler for running code (the script cannot
catch it) and a tokio deadline for time spent waiting on promises.

### `QuickjsBindings`

The host functions a script calls, implemented by the caller. The value passed to `execute` is
cloned into each function bound into the script's globals, so it must be
`Clone + Send + Sync + 'static`; keep shared state behind an `Arc` or a channel sender.

| Method   | Receives                                          |
| -------- | ------------------------------------------------- |
| `stdout` | `console.log` and `console.info` output, formatted. |
| `stderr` | `console.error` and `console.warn` output, formatted. |
| `storage_workflow_get_item` | `await workflow.storage.getString(key)`, `getInt`, `getFloat` and `getJSON`; `None` becomes `null`. |
| `storage_workflow_set_item` | `await workflow.storage.setString(key, value)`, `setInt`, `setFloat` and `setJSON`, with the value as text. |
| `storage_workflow_remove_item` | `await workflow.storage.removeItem(key)`. |
| `storage_workflow_clear` | `await workflow.storage.clear()`. |
| `storage_session_get_item` | `await session.storage.getString(key)`, `getInt`, `getFloat` and `getJSON`; `None` becomes `null`. |
| `storage_session_set_item` | `await session.storage.setString(key, value)`, `setInt`, `setFloat` and `setJSON`, with the value as text. |
| `storage_session_remove_item` | `await session.storage.removeItem(key)`. |
| `storage_session_clear` | `await session.storage.clear()`. |
| `set_session_title` | `await session.setTitle(title)`, with the title trimmed and not empty. |
| `workflow_run_id` | `session.workflow_run_id`, read once when the script starts. |
| `workflow_id` | `workflow.workflow_id`, read once when the script starts. |
| `public_url` | `spark.public_url`, read once when the script starts; `None` becomes `null`. |
| `cancel_workflow_run` | `await spark.cancelWorkflowRun(id)`, except for the script's own run id, which the script rejects. Returns whether the run was running. |
| `claim_concurrency_key` | `await spark.concurrency.claim(key)`, with the key as text. Resolves once it returns, or throws its error. |
| `workflow_env_get` | `await workflow.env.getString(key)`, `getInt`, `getFloat` and `getJSON`; `None` becomes `null`. Synchronous and read-only. |
| `import_root` | Where `import`s resolve from; see [Imports](#imports). `None` makes any import fail. |
| `shell_command` | `$`: a `tokio::process::Command` for the program, with its default working directory and whole environment. The script adds arguments, `cwd`, `env` and stdin. Synchronous. |

The storage methods are async and return `Result<_, Self::Error>`. Each script call gets a promise
that resolves with the result, or rejects with an `Error` whose message is the error and its
causes.

Items are kept as text; the typed methods convert in the script. `getInt` and `getFloat` reject
with a `TypeError` when the item is not an integer or a finite number, and `getJSON` with a
`SyntaxError` when it is not JSON. The setters reject with a `TypeError`, without writing, when the
value is not of their type: `setString` takes a string, `setInt` an integer, `setFloat` a finite
number, and `setJSON` anything `JSON.stringify` turns into text. A missing item reads as `null`.

### `fetch`

Scripts get `fetch` and `Headers`, a subset of the web API without streams: a string URL, `method`,
`headers`, a string, `ArrayBuffer` or `Uint8Array` body, and `redirect`. The response body is read
whole, up to 64 MiB, and `text()`, `json()` or `arrayBuffer()` may read it once. It is made from
the engine with `reqwest`, not through `QuickjsBindings`, and is bounded by the `execute` timeout.
A network failure, an invalid request or a redirect with `redirect: "error"` rejects with a
`TypeError`.

### Timers

Scripts get `setTimeout(callback, ms, ...args)`, which calls `callback` once `ms` milliseconds
have passed, with `args`, and `setInterval(callback, ms, ...args)`, which calls it every `ms`
milliseconds. A negative, `NaN` or missing `ms` fires as soon as the script yields. A timer only
fires while the script is still running: timers pending after the default export returns are
dropped, so a script that waits on one must `await` a promise the timer resolves. The wait counts
against the `execute` timeout. Both return an id, and `clearTimeout(id)`/`clearInterval(id)`
(interchangeable) cancel it.

### `EventTarget`

Scripts get `Event`, `CustomEvent` and `EventTarget` from the web API, without a tree: a target has no parent, so
every dispatch happens at the target, `capture` only tells listeners apart on removal, and
`bubbles`, `composed`, `eventPhase` and `composedPath()` are there to read but change nothing.
`addEventListener(type, callback, { capture, once })` accepts a function or a `handleEvent` object,
skips a duplicate listener, and `{ once }` removes it before it runs. `dispatchEvent(event)` runs the
listeners in the order they were added with the target as `this`, then the target's `on<type>`
handler, and returns `!defaultPrevented`; a listener that throws is reported with `console.error`
and does not stop the others. `stopPropagation()` and `stopImmediatePropagation()` end the
dispatch, and an event that is already dispatching throws a `TypeError`.

### `AbortController`

Scripts get `AbortController` and `AbortSignal`, a real `EventTarget`, with `aborted`, `reason`,
`onabort`, `throwIfAborted()`, and the static `AbortSignal.abort(reason)` and
`AbortSignal.timeout(ms)`. `abort()` without a reason gives an `AbortError`, and
`AbortSignal.timeout` a `TimeoutError`; a later `abort()` does nothing. Nothing in the engine
consumes a signal yet: `fetch` ignores `init.signal`.

### `$`

Scripts get `$` and `ShellError`, a tagged template modeled on `zx` that runs a program without a
shell: literal text splits on whitespace and each interpolated value stays one argument, so values
need no quoting. Options from `$({ cwd, env, input, nothrow })` apply to the `$` it returns; a
relative `cwd` resolves against the command's default directory. stdout and stderr are read whole,
up to 64 MiB each, and the process is killed if the script stops waiting for it, e.g. on the
`execute` timeout. A non-zero exit rejects with a `ShellError` unless `nothrow` is set, and a
program that cannot start rejects with a `TypeError`.

### `QuickJsError`

| Variant                        | When                                                                      |
| ------------------------------ | ------------------------------------------------------------------------- |
| `TypeScript`                   | `code` is not valid TypeScript; holds the rendered diagnostics.           |
| `Exception { message, stack }` | The script threw or its returned promise rejected.                         |
| `Skipped`                      | The script called `node.skip()`, even if it caught what that threw.    |
| `Cancelled { silent }`         | The script called `session.cancel()`, even if it caught what that threw; `silent` is its `silent` option. |
| `Timeout`                      | The script ran or waited past its `timeout` and was stopped.              |
| `Import`                       | An import is not a relative path with a supported extension, leaves the import root, or cannot be read. |
| `Engine`                       | The engine failed outside script code, e.g. no default export function.   |
| `Job`                          | A queued job the script did not await (e.g. a promise callback) threw.    |
| `Encode`                       | `input` could not be encoded as JSON.                                     |
| `Decode`                       | The script's result could not be decoded from JSON.                       |

## Script globals

QuickJS provides the ECMAScript standard library. On top of it, scripts get:

| Global                            | Behavior                                                            |
| --------------------------------- | ------------------------------------------------------------------- |
| `console.log`, `console.info`     | Formats arguments (objects as indented JSON) and sends them to `QuickjsBindings::stdout`. |
| `console.error`, `console.warn`   | Same, sent to `QuickjsBindings::stderr`.                                         |
| `workflow.storage.getString`, `getInt`, `getFloat`, `getJSON`, `setString`, `setInt`, `setFloat`, `setJSON`, `removeItem`, `clear` | Async: each returns a promise. Sent to the `QuickjsBindings::storage_workflow_*` methods. |
| `session.workflow_run_id`        | The id of the workflow run the script runs in, from `QuickjsBindings::workflow_run_id`. |
| `session.setTitle(title)`         | Async. Trims `title`, rejects an empty one with a `TypeError`, and sends the rest to `QuickjsBindings::set_session_title`. |
| `workflow.workflow_id`            | From `QuickjsBindings::workflow_id`. |
| `spark.public_url`                | Frozen. From `QuickjsBindings::public_url`. |
| `spark.concurrency.claim(key)`    | Async. Sent to `QuickjsBindings::claim_concurrency_key`. |
| `spark.cancelWorkflowRun(id)`     | Async. Sent to `QuickjsBindings::cancel_workflow_run`; rejects for `session.workflow_run_id`. |
| `session.storage.getString` … `clear` | Async, as `workflow.storage`. Sent to the `QuickjsBindings::storage_session_*` methods. |
| `node.skip()`                     | Throws, and makes `execute` return `QuickJsError::Skipped`.          |
| `session.cancel({ silent })`      | Throws, and makes `execute` return `QuickJsError::Cancelled`, with `silent` false when omitted. |
| `fetch`, `Headers`                | See [`fetch`](#fetch).                                               |
| `Event`, `CustomEvent`, `EventTarget` | See [`EventTarget`](#eventtarget).                               |
| `AbortController`, `AbortSignal`  | See [`AbortController`](#abortcontroller).                           |
| `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` | See [Timers](#timers).                         |
| `$`, `ShellError`                 | See `$` under API.                                                  |

There is no filesystem access beyond [imports](#imports).

## Imports

A script imports other files by relative path, with the extension: `import { add } from "./math.ts"`.
`QuickjsBindings::import_root` names the directory the script's own imports resolve against and the
root no import may leave, after following symlinks. Imported files resolve against their own
directory. `.ts` and `.mts` files have their types stripped; `.js` and `.mjs` files run as they are.

Every file is read and compiled before the script runs, so only static `import` and
`export … from` declarations work; `import()` rejects. A path that is not relative, lacks one of
those extensions, leaves the root or cannot be read fails the call with `QuickJsError::Import`
before any code runs, as does any import when `import_root` is `None`. `import type` declarations
are removed and never read.

## Limits

| Limit  | Value                          |
| ------ | ------------------------------ |
| Heap   | The `heap_limit` passed to `execute` |
| Stack  | 256 KB                         |
| Time   | The `timeout` passed to `execute` |

With `timeout: None`, a script that never returns blocks the task running it.

## Adding a binding

Bindings live in [`bindings/`](./bindings/), one file per global. Follow
[`bindings/console.rs`](./bindings/console.rs): register host functions on `js.globals()` with
`rquickjs::Function::new`, capturing a clone of the `QuickjsBindings` value, and add a method to the trait for each host call. Re-export the function from
[`bindings/mod.rs`](./bindings/mod.rs) and call it from `run` in [`mod.rs`](./mod.rs) before the
module is evaluated.
