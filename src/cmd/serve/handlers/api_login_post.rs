use super::HandlerContext;
use crate::cmd::serve::middleware::SESSION_COOKIE;
use crate::platform::repository;

#[derive(serde::Deserialize)]
struct LoginRequest {
  username: String,
  password: String,
}

/// Checks a username and password and, if they match, starts a session in a cookie.
pub async fn api_login_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db,
    root_username,
    root_password_hash,
    ..
  }: HandlerContext,
) -> uhttp::HandlerResult {
  let request = match uhttp::body::json::<LoginRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
    }
  };

  let session = if request.username == *root_username {
    if !repository::verify_password(&root_password_hash, &request.password).await? {
      return invalid_credentials(res);
    }
    repository::create_session(&db, None).await?
  } else {
    let Some(user) =
      repository::get_user_by_credentials(&db, &request.username, &request.password).await?
    else {
      return invalid_credentials(res);
    };
    repository::create_session(&db, Some(&user.id)).await?
  };

  // Behind a TLS-terminating proxy the request itself arrives over plain HTTP.
  let secure = req
    .headers
    .get("x-forwarded-proto")
    .is_some_and(|proto| proto.as_bytes() == b"https");
  res
    .status(204)
    .header(
      "Set-Cookie",
      format!(
        "{SESSION_COOKIE}={session}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{}",
        repository::SESSION_SECONDS,
        if secure { "; Secure" } else { "" }
      ),
    )
    .empty()
}

fn invalid_credentials(res: uhttp::Response) -> uhttp::HandlerResult {
  res
    .status(401)
    .json(serde_json::json!({ "error": "invalid username or password" }))
}
