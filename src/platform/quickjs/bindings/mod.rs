mod abort;
mod console;
mod event;
mod fetch;
mod node;
mod shell;
mod storage;
mod timers;

pub(crate) use abort::abort;
pub(crate) use console::console;
pub(crate) use event::event;
pub(crate) use fetch::fetch;
pub(crate) use node::node;
pub(crate) use shell::shell;
pub(crate) use storage::storage;
pub(crate) use timers::timers;

/// Throws `error` and its causes, joined by `: `, as a JavaScript `Error`.
fn throw(
  js: &rquickjs::Ctx<'_>,
  error: &dyn std::error::Error,
) -> rquickjs::Error {
  rquickjs::Exception::throw_message(js, &chain(error))
}

/// `error` and its causes, joined by `: `.
fn chain(error: &dyn std::error::Error) -> String {
  let mut message = error.to_string();
  let mut source = error.source();
  while let Some(cause) = source {
    message.push_str(": ");
    message.push_str(&cause.to_string());
    source = cause.source();
  }
  message
}
