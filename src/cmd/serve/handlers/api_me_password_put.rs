use super::HandlerContext;
use crate::cmd::serve::middleware::CurrentUser;
use crate::platform::repository;
use crate::platform::repository::UserChanges;

#[derive(serde::Deserialize)]
struct PasswordRequest {
  current_password: String,
  new_password: String,
}

/// Changes the signed-in user's password and ends their other sessions, or all of them when the
/// request came with an API token. Root's password comes from the environment, so root is refused.
pub async fn api_me_password_put(
  mut req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext { db, .. }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(user) = req.extensions.get::<CurrentUser>().cloned() else {
    return res
      .status(401)
      .json(serde_json::json!({ "error": "sign in to continue" }));
  };
  let Some(id) = &user.id else {
    return res.status(403).json(serde_json::json!({
      "error": "the root password is set by the SPARK_ROOT_PASSWORD environment variable"
    }));
  };
  let request = match uhttp::body::json::<PasswordRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
    }
  };
  if request.new_password.is_empty() {
    return res
      .status(400)
      .json(serde_json::json!({ "error": "the new password is empty" }));
  }

  if repository::get_user_by_credentials(&db, &user.username, &request.current_password)
    .await?
    .is_none()
  {
    return res
      .status(403)
      .json(serde_json::json!({ "error": "the current password is wrong" }));
  }
  let changes = UserChanges {
    password: Some(&request.new_password),
    ..UserChanges::default()
  };
  if repository::update_user(&db, id, changes).await?.is_none() {
    return res
      .status(404)
      .json(serde_json::json!({ "error": "your user no longer exists" }));
  }
  repository::delete_user_sessions(&db, id, user.session.as_deref()).await?;
  res.status(204).empty()
}
