mod bindings;
mod deadline;
mod imports;
pub use imports::ImportRoot;
mod statics;
pub use statics::TS_CONFIG;
pub use statics::TS_TYPES;
#[cfg(test)]
mod test;
mod typescript;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use deadline::Deadline;
use parking_lot::Mutex;
use rquickjs::AsyncContext;
use rquickjs::AsyncRuntime;
use rquickjs::Coerced;
use rquickjs::Function;
use rquickjs::Module;
use rquickjs::promise::MaybePromise;

const STACK_LIMIT: usize = 256 * 1024;

/// Host functions a script calls, implemented by the caller. Cloned into each function bound into
/// the script's globals. Storage calls are async: the script gets a promise, rejected with the error
/// and its causes when the call fails.
pub trait QuickjsBindings: Clone + Send + Sync + 'static {
  /// Why a storage call failed.
  type Error: std::error::Error;

  /// Receives `console.log` and `console.info` output.
  fn console_log(
    &self,
    message: &str,
  );

  /// Receives `console.error` and `console.warn` output.
  fn console_error(
    &self,
    message: &str,
  );

  /// Backs `workflow.storage.getString`, `getInt`, `getFloat` and `getJSON`, which convert the
  /// text in the script. `None` is returned to the script as `null`.
  fn storage_workflow_get_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;

  /// Backs `workflow.storage.setString`, `setInt`, `setFloat` and `setJSON`, which check and
  /// convert the value to text in the script.
  fn storage_workflow_set_item(
    &self,
    key: String,
    value: String,
  ) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `workflow.storage.removeItem`.
  fn storage_workflow_remove_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `workflow.storage.clear`.
  fn storage_workflow_clear(&self) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `session.storage.getString`, `getInt`, `getFloat` and `getJSON`, which convert the
  /// text in the script. `None` is returned to the script as `null`.
  fn storage_session_get_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;

  /// Backs `session.storage.setString`, `setInt`, `setFloat` and `setJSON`, which check and
  /// convert the value to text in the script.
  fn storage_session_set_item(
    &self,
    key: String,
    value: String,
  ) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `session.storage.removeItem`.
  fn storage_session_remove_item(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `session.storage.clear`.
  fn storage_session_clear(&self) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `session.setTitle`: renames the script's run. The title is trimmed and not empty.
  fn set_session_title(
    &self,
    title: String,
  ) -> impl Future<Output = Result<(), Self::Error>> + Send;

  /// Backs `session.workflow_run_id`: the id of the workflow run the script runs in.
  fn workflow_run_id(&self) -> &str;

  /// Backs `workflow.workflow_id`: the id of the workflow the script runs in.
  fn workflow_id(&self) -> &str;

  /// Backs `spark.public_url`: the URL the server is reached at from outside. `None` is
  /// returned to the script as `null`.
  fn public_url(&self) -> Option<&str>;

  /// Backs `spark.cancelWorkflowRun`: asks the running workflow run `id` to stop, and returns
  /// whether one was running. Never called with the script's own run id.
  fn cancel_workflow_run(
    &self,
    id: String,
  ) -> impl Future<Output = bool> + Send;

  /// Backs `spark.concurrency.claim`: makes the script's run the holder of `key`, server-wide,
  /// and returns once the run that held it has stopped. An error is thrown in the script.
  fn claim_concurrency_key(
    &self,
    key: String,
  ) -> impl Future<Output = Result<(), String>> + Send;

  /// Backs `workflow.env.getString`, `getInt`, `getFloat` and `getJSON`, which convert the text in
  /// the script. `None` is returned to the script as `null`.
  fn workflow_env_get(
    &self,
    key: &str,
  ) -> Option<String>;

  /// Backs `$`: a command that runs `program`, with the directory it runs in unless the script
  /// names another, and its whole environment. The script adds arguments, stdin and environment
  /// variables of its own.
  fn shell_command(
    &self,
    program: &str,
  ) -> tokio::process::Command;

  /// Where the script's `import`s may come from. With `None`, a script that imports fails before
  /// it runs.
  fn import_root(&self) -> Option<ImportRoot<'_>>;
}

/// A script that could not be run, or that failed.
#[derive(Debug, thiserror::Error)]
pub enum QuickJsError {
  /// The TypeScript could not be compiled; holds the rendered diagnostics.
  #[error("unable to compile TypeScript:\n{0}")]
  TypeScript(String),
  /// The engine failed outside script code, e.g. the module has no default export function.
  #[error("quickjs engine error")]
  Engine(#[source] rquickjs::Error),
  /// The script threw, or the promise it returned rejected.
  #[error("script threw: {message}")]
  Exception { message: String, stack: String },
  /// The script called `node.skip()`, even if it then caught what that threw.
  #[error("script skipped")]
  Skipped,
  /// The script called `session.cancel()`, even if it then caught what that threw. `silent` is the
  /// `silent` option it passed.
  #[error("script cancelled the run")]
  Cancelled { silent: bool },
  /// The script ran past its timeout and was stopped.
  #[error("script timed out")]
  Timeout,
  /// A queued job (e.g. a promise callback the script did not await) threw.
  #[error("a queued script job threw")]
  Job(#[source] rquickjs::JobError),
  /// An imported file is not a relative path with a `.ts`, `.mts`, `.js` or `.mjs` extension, is
  /// outside the import root, or cannot be read.
  #[error("unable to import {specifier:?} from {importer}")]
  Import {
    importer: String,
    specifier: String,
    #[source]
    source: std::io::Error,
  },
  /// The input could not be encoded as JSON.
  #[error("unable to encode script input")]
  Encode(#[source] serde_json::Error),
  /// The script's result could not be decoded from JSON.
  #[error("unable to decode script result")]
  Decode(#[source] serde_json::Error),
}

/// Compiles the TypeScript `code`, and the files it imports by relative path from the bindings'
/// import root, and runs it as an ES module named `name` (shown in stack traces) and calls its default export
/// with `input`, awaiting the result if it is a promise. `input` and the result cross as JSON; a
/// result with no JSON form (e.g. `undefined`) is `null`.
///
/// With a `timeout`, a script still running or waiting once it elapses is stopped and the call
/// returns [`QuickJsError::Timeout`]. The timeout's clock stops while `spark.concurrency.claim`
/// waits for the previous run to stop. Without one, the script may run forever. The script's memory
/// is capped at `heap_limit` bytes; past it, allocations throw.
pub async fn execute(
  code: &str,
  name: &str,
  bindings: &impl QuickjsBindings,
  input: &serde_json::Value,
  timeout: Option<Duration>,
  heap_limit: usize,
) -> Result<serde_json::Value, QuickJsError> {
  let (code, resolver, loader) = imports::compile(code, name, bindings.import_root()).await?;
  let input = serde_json::to_string(input).map_err(QuickJsError::Encode)?;
  let deadline = timeout
    .and_then(|timeout| Instant::now().checked_add(timeout))
    .map(|at| Arc::new(Deadline::new(at)));

  let runtime = AsyncRuntime::new().map_err(QuickJsError::Engine)?;
  runtime.set_memory_limit(heap_limit).await;
  runtime.set_max_stack_size(STACK_LIMIT).await;
  runtime.set_loader(resolver, loader).await;

  // A tokio timeout cannot stop synchronous JS (e.g. `while (true) {}`), so the engine checks the
  // deadline itself. It throws an uncatchable exception once the handler returns true.
  let skipped = Arc::new(AtomicBool::new(false));
  let cancelled = Arc::new(Mutex::new(None));
  let interrupted = Arc::new(AtomicBool::new(false));
  if let Some(deadline) = &deadline {
    let interrupted = Arc::clone(&interrupted);
    let deadline = Arc::clone(deadline);
    runtime
      .set_interrupt_handler(Some(Box::new(move || {
        let expired = deadline.expired();
        interrupted.fetch_or(expired, Ordering::Relaxed);
        expired
      })))
      .await;
  }

  let context = AsyncContext::full(&runtime)
    .await
    .map_err(QuickJsError::Engine)?;

  let run = context.async_with(async |js| {
    run(
      &js,
      &code,
      name,
      bindings,
      deadline.as_ref(),
      &skipped,
      &cancelled,
      input,
    )
    .await
    .map_err(|err| exception(&js, err))
  });
  let output = match &deadline {
    Some(deadline) => {
      let mut run = std::pin::pin!(run);
      loop {
        tokio::select! {
          output = &mut run => break output,
          () = deadline.elapsed() => {
            if deadline.expired() {
              return Err(QuickJsError::Timeout);
            }
          }
        }
      }
    }
    None => run.await,
  };
  if interrupted.load(Ordering::Relaxed) {
    return Err(QuickJsError::Timeout);
  }
  if let Some(silent) = *cancelled.lock() {
    return Err(QuickJsError::Cancelled { silent });
  }
  if skipped.load(Ordering::Relaxed) {
    return Err(QuickJsError::Skipped);
  }
  let output = output.map_err(QuickJsError::Job)??;

  match output {
    Some(json) => serde_json::from_str(&json).map_err(QuickJsError::Decode),
    None => Ok(serde_json::Value::Null),
  }
}

#[allow(clippy::too_many_arguments)]
async fn run(
  js: &rquickjs::Ctx<'_>,
  code: &str,
  name: &str,
  bindings: &impl QuickjsBindings,
  deadline: Option<&Arc<Deadline>>,
  skipped: &Arc<AtomicBool>,
  cancelled: &Arc<Mutex<Option<bool>>>,
  input: String,
) -> rquickjs::Result<Option<String>> {
  bindings::console(js, bindings)?;
  bindings::event(js)?;
  bindings::abort(js)?;
  bindings::node(js, skipped, cancelled)?;
  bindings::storage(js, bindings, deadline)?;
  bindings::fetch(js)?;
  bindings::shell(js, bindings)?;
  bindings::timers(js)?;
  let (module, evaluated) = Module::declare(js.clone(), name, code)?.eval()?;
  evaluated.into_future::<()>().await?;
  let default: Function = module.get("default")?;
  let output: MaybePromise = default.call((js.json_parse(input)?,))?;
  let output: rquickjs::Value = output.into_future().await?;
  js.json_stringify(output)?
    .map(|json| json.to_string())
    .transpose()
}

fn exception(
  js: &rquickjs::Ctx<'_>,
  err: rquickjs::Error,
) -> QuickJsError {
  if !err.is_exception() {
    return QuickJsError::Engine(err);
  }
  let thrown = js.catch();
  if let Some(exception) = thrown.as_exception() {
    return QuickJsError::Exception {
      message: exception.message().unwrap_or_default(),
      stack: exception.stack().unwrap_or_default(),
    };
  }
  match thrown.get::<Coerced<String>>() {
    Ok(message) => QuickJsError::Exception {
      message: message.0,
      stack: String::new(),
    },
    Err(err) => QuickJsError::Engine(err),
  }
}
