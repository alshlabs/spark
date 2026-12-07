use std::time::Duration;

use rquickjs::Ctx;
use rquickjs::Function;
use rquickjs::prelude::Async;

pub(crate) fn timers(js: &Ctx<'_>) -> rquickjs::Result<()> {
  js.globals().set(
    "__sleep__",
    Function::new(
      js.clone(),
      Async(|ms: f64| async move {
        // Like browsers, a negative, NaN or overflowing delay fires immediately.
        let delay = Duration::try_from_secs_f64(ms / 1000.0).unwrap_or_default();
        tokio::time::sleep(delay).await;
      }),
    )?
    .with_name("__sleep__")?,
  )?;
  js.eval(include_str!("timers.js"))
}
