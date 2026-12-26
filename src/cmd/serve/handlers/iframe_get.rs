use super::HandlerContext;

pub async fn iframe_get(
  _req: uhttp::Request,
  res: uhttp::Response,
  _: HandlerContext,
) -> uhttp::HandlerResult {
  res
    .status(uhttp::StatusCode::MOVED_PERMANENTLY)
    .header(uhttp::headers::LOCATION, "/iframe/")
    .empty()
}
