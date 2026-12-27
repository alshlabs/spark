use super::HandlerContext;
use super::PAGE_HISTORY_KEY;
use super::history_cutoff;
use super::session_email;
use super::text;
use super::user_variables;
use crate::repository;

#[derive(serde::Serialize)]
struct Tool<'a> {
  name: String,
  server: &'a str,
  /// Whether a new chat starts with it.
  enabled: bool,
  needs: Vec<Need<'a>>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Need<'a> {
  name: &'a str,
  /// Whether the server has a shared value to use until the user sets their own.
  has_default: bool,
  /// Markdown that tells people how to get a value.
  description: Option<&'a str>,
  /// The account that the user's value belongs to, empty if it isn't known;
  /// `None` until they set one.
  account: Option<&'a str>,
}

pub async fn api_tools_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let saved = match user_variables(&ctx, &email).await {
    Ok(saved) => saved,
    Err(err) => {
      eprintln!("variables of {email}: {err:#}");
      return text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to read your settings",
      );
    }
  };

  let last = match last_mcp_servers(&ctx, &email).await {
    Ok(servers) => servers,
    Err(err) => {
      eprintln!("last tools of {email}: {err:#}");
      None
    }
  };

  let mut tools = Vec::new();
  for tool in ctx.turn.mcp_servers.tools() {
    if !ctx.turn.mcp_servers.allows(tool.server, &email) {
      continue;
    }
    let needs: Vec<_> = tool
      .needs
      .iter()
      .map(|need| Need {
        name: need.name,
        has_default: need.has_default,
        description: need.description,
        account: saved
          .iter()
          .find(|variable| variable.name == need.name)
          .map(|variable| variable.account.as_str()),
      })
      .collect();
    let wanted = match &last {
      Some(servers) => servers.iter().any(|server| server == tool.server),
      None => ctx.turn.mcp_servers.enabled_by_default(tool.server),
    };
    tools.push(Tool {
      name: tool.name,
      server: tool.server,
      enabled: wanted
        && needs
          .iter()
          .all(|need| need.account.is_some() || need.has_default),
      needs,
    });
  }
  res
    .status(uhttp::StatusCode::OK)
    .header(uhttp::headers::CACHE_CONTROL, "no-store")
    .json(tools)
}

/// The MCP servers of `email`'s last chat, if they have one.
async fn last_mcp_servers(
  ctx: &HandlerContext,
  email: &str,
) -> anyhow::Result<Option<Vec<String>>> {
  let since = history_cutoff(ctx.history_ttl)?;
  match repository::last_mcp_servers(
    &mut *ctx.db.acquire().await?,
    email,
    PAGE_HISTORY_KEY,
    since,
  )
  .await?
  {
    Some(servers) => Ok(Some(serde_json::from_str(&servers)?)),
    None => Ok(None),
  }
}
