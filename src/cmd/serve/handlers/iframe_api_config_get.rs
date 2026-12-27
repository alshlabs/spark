use super::HandlerContext;

pub async fn iframe_api_config_get(
  _req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  res
    .status(uhttp::StatusCode::OK)
    .header(uhttp::headers::CACHE_CONTROL, "no-store")
    .json(serde_json::json!({
      "name": &*ctx.iframe_name,
      "mcpServers": ctx.turn.mcp_servers.names().collect::<Vec<_>>(),
    }))
}
