use std::collections::HashMap;

use super::HandlerContext;
use super::Refusal;
use super::read_body;
use super::session_user;
use super::text;
use super::unix_now;
use super::user_variables;
use crate::platform::mcp::McpConnection;
use crate::platform::mcp::McpError;
use crate::platform::mcp::Tool;
use crate::platform::mcp::UserValues;
use crate::platform::token_cipher::TokenCipher;
use crate::repository;
use crate::repository::UserVariable;

const MAX_BODY: u64 = 4096;
const MAX_VALUE: usize = 1024;

#[derive(serde::Deserialize)]
struct Body {
  value: String,
}

pub async fn api_variables_name_put(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let (email, key, _) = match session_user(&ctx, &req.headers).await {
    Ok(user) => user,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let body = read_body(&mut req.body, MAX_BODY).await?;
  let Some(body) = body.and_then(|b| serde_json::from_slice::<Body>(&b).ok()) else {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  };
  let value = body.value.trim();
  if !(1..=MAX_VALUE).contains(&value.len()) || !value.bytes().all(|b| b.is_ascii_graphic()) {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      "that doesn't look right: it can't contain spaces",
    );
  }

  let name = req.params.get("name").map_or("", String::as_str);
  let mut tools = ctx.turn.mcp_servers.tools();
  tools.retain(|tool| {
    tool.needs.iter().any(|need| need.name == name)
      && ctx.turn.mcp_servers.allows(tool.server, &email)
  });
  let (false, Some(cipher)) = (tools.is_empty(), &ctx.token_cipher) else {
    return text(res, uhttp::StatusCode::NOT_FOUND, "not found");
  };

  let mut variables: HashMap<String, String> = match user_variables(&ctx, &email).await {
    Ok(saved) => saved.into_iter().map(|v| (v.name, v.value)).collect(),
    Err(err) => {
      eprintln!("variables of {email}: {err:#}");
      return text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to read your settings",
      );
    }
  };
  variables.insert(name.to_owned(), value.to_owned());
  // A tool that needs more than this is checked with the last of them.
  tools.retain(|tool| {
    tool
      .needs
      .iter()
      .all(|need| need.has_default || variables.contains_key(need.name))
  });
  let mut account = String::new();
  for tool in tools {
    let values = UserValues {
      gateway_key: &key,
      email: &email,
      variables: &variables,
    };
    match check(&ctx, &tool, values).await {
      Ok(found) if account.is_empty() => account = found,
      Ok(_) => {}
      Err(refusal) => return text(res, refusal.status, &refusal.message),
    }
  }

  if let Err(err) = save(&ctx, cipher, &email, name, value, &account).await {
    eprintln!("saving {name} for {email}: {err:#}");
    return text(
      res,
      uhttp::StatusCode::INTERNAL_SERVER_ERROR,
      "unable to save it",
    );
  }
  res
    .status(uhttp::StatusCode::OK)
    .json(serde_json::json!({ "account": account }))
}

/// The account that `values` belong to, or an empty string if `tool` accepts
/// them but can't say.
async fn check(
  ctx: &HandlerContext,
  tool: &Tool<'_>,
  values: UserValues<'_>,
) -> Result<String, Refusal> {
  let refused = |reason: &str| Refusal {
    status: uhttp::StatusCode::UNPROCESSABLE_ENTITY,
    message: format!("{} refused this: {reason}", tool.name),
  };
  let checked = async {
    let target = ctx.turn.mcp_servers.server(tool.server, values)?;
    McpConnection::open(&ctx.turn.http, &target)
      .await?
      .account()
      .await
  };
  match checked.await {
    Ok(account) => Ok(account),
    // GitHub answers 400 to a token that isn't in its format.
    Err(McpError::Unauthorized | McpError::Status(400)) => {
      Err(refused("it is wrong or has expired"))
    }
    Err(McpError::Refused(reason)) => Err(refused(&reason)),
    Err(err) => {
      eprintln!("checking the credentials for {}: {err}", tool.server);
      Err(Refusal {
        status: uhttp::StatusCode::BAD_GATEWAY,
        message: format!("unable to check this with {}, try again later", tool.name),
      })
    }
  }
}

async fn save(
  ctx: &HandlerContext,
  cipher: &TokenCipher,
  email: &str,
  name: &str,
  value: &str,
  account: &str,
) -> anyhow::Result<()> {
  let variable = UserVariable {
    name: name.to_owned(),
    value: cipher.seal(email, name, value)?,
    account: account.to_owned(),
  };
  let mut tx = ctx.db.begin().await?;
  repository::save_user_variable(&mut tx, email, &variable, unix_now()?).await?;
  tx.commit().await?;
  Ok(())
}
