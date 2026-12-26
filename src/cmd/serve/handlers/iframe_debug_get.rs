use super::HandlerContext;

pub async fn iframe_debug_get(
  _req: uhttp::Request,
  res: uhttp::Response,
  _: HandlerContext,
) -> uhttp::HandlerResult {
  res
    .status(uhttp::StatusCode::OK)
    .header(uhttp::headers::CONTENT_TYPE, "text/html; charset=utf-8")
    .header(uhttp::headers::CACHE_CONTROL, "no-store")
    .body(include_str!("iframe_debug_get.html"))
}
