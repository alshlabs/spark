use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use parking_lot::Mutex;
use rquickjs::Ctx;
use rquickjs::Exception;
use rquickjs::Function;
use rquickjs::Object;
use rquickjs::function::Opt;

pub(crate) fn node(
  js: &Ctx<'_>,
  skipped: &Arc<AtomicBool>,
  cancelled: &Arc<Mutex<Option<bool>>>,
) -> rquickjs::Result<()> {
  js.globals().set(
    "__session_cancel__",
    Function::new(js.clone(), {
      let cancelled = Arc::clone(cancelled);
      move |js: Ctx<'_>, options: Opt<Object<'_>>| -> rquickjs::Result<()> {
        let silent = match options.0 {
          Some(options) => options.get::<_, Option<bool>>("silent")?,
          None => None,
        };
        *cancelled.lock() = Some(silent.unwrap_or(false));
        Err(Exception::throw_message(&js, "session.cancel()"))
      }
    })?
    .with_name("cancel")?,
  )?;
  let node = Object::new(js.clone())?;
  node.set(
    "skip",
    Function::new(js.clone(), {
      let skipped = Arc::clone(skipped);
      move |js: Ctx<'_>| -> rquickjs::Result<()> {
        skipped.store(true, Ordering::Relaxed);
        Err(Exception::throw_message(&js, "node.skip()"))
      }
    })?
    .with_name("skip")?,
  )?;
  js.globals().set("node", node)
}
