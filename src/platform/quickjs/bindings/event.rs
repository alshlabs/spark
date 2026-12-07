pub(crate) fn event(js: &rquickjs::Ctx<'_>) -> rquickjs::Result<()> {
  js.eval(include_str!("event.js"))
}
