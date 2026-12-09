use super::HandlerContext;
use crate::cmd::serve::middleware::CurrentUser;
use crate::platform::repository;

const MAX_NAME_CHARS: usize = 100;

#[derive(serde::Deserialize)]
struct TokenRequest {
  name: String,
}

/// Creates an API token for the signed-in user and returns it with its secret, which is never
/// shown again.
pub async fn api_me_tokens_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(user) = req.extensions.get::<CurrentUser>().cloned() else {
    return res
      .status(401)
      .json(serde_json::json!({ "error": "sign in to continue" }));
  };
  let request = match uhttp::body::json::<TokenRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
    }
  };
  let name = request.name.trim();
  if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
    return res.status(400).json(serde_json::json!({
      "error": format!("the name must be 1 to {MAX_NAME_CHARS} characters")
    }));
  }

  let (token, secret) = repository::create_api_token(&db, user.id.as_deref(), name).await?;
  res.status(201).json(serde_json::json!({
    "id": token.id,
    "name": token.name,
    "created_at": token.created_at,
    "token": secret,
  }))
}
