use super::HandlerContext;

/// Serves `web/` under `/iframe/`: the page at `/iframe/`, the host-side
/// integration script at `/iframe/integration.js`, everything else by path.
/// Only the configured sites may embed any of it.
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
  // Loading it is what signs the user in, so it must never come from a cache.
  let no_store = path == "/iframe/signed-in.html";
  let uri = match req.uri.query() {
    Some(query) => format!("{file}?{query}"),
    None => file.to_owned(),
  };

  let served = async {
    req.uri = uri.parse()?;
    (ctx.files)(req, res).await
  };
  // Answered here, so that a failure carries the headers too.
  let mut resp = match served.await {
    Ok(resp) => resp,
    Err(err) => {
      eprintln!("serving {uri}: {err:#}");
      let mut resp = uhttp::HandlerResponse::default();
      *resp.status_mut() = uhttp::StatusCode::INTERNAL_SERVER_ERROR;
      resp
    }
  };
  let headers = resp.headers_mut();
  headers.insert(
    reqwest::header::CONTENT_SECURITY_POLICY,
    ctx.frame_ancestors.clone(),
  );
  if no_store {
    headers.insert(
      reqwest::header::CACHE_CONTROL,
      reqwest::header::HeaderValue::from_static("no-store"),
    );
  }
  if public {
    headers.insert(
      reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN,
      reqwest::header::HeaderValue::from_static("*"),
    );
  }
  Ok(resp)
}
