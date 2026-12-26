use super::HandlerContext;

/// Serves `web/` under `/iframe/`: the page at `/iframe/`, the host-side
/// integration script at `/iframe/integration.js`, everything else by path.
pub async fn iframe_files_get(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let path = req.uri.path();
  let file = match path {
    "/iframe/" => "/iframe.html",
    "/iframe/integration.js" => "/integration.ts",
    _ => path.strip_prefix("/iframe").unwrap_or(path),
  };
  let public = matches!(
    path,
    "/iframe/integration.js" | "/iframe/docs/iframe-integration.md"
  );
  let uri = match req.uri.query() {
    Some(query) => format!("{file}?{query}"),
    None => file.to_owned(),
  };
  req.uri = uri.parse()?;

  let mut resp = (ctx.files)(req, res).await?;
  if public {
    resp.headers_mut().insert(
      reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN,
      reqwest::header::HeaderValue::from_static("*"),
    );
  }
  Ok(resp)
}
