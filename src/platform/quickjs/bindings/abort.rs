pub(crate) fn abort(js: &rquickjs::Ctx<'_>) -> rquickjs::Result<()> {
  js.eval(include_str!("abort.js"))
}
