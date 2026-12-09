use super::HandlerContext;
use super::invalid_user_field;
use crate::platform::repository;
use crate::platform::repository::RepositoryError;
use crate::platform::repository::Role;
use crate::platform::repository::UserChanges;

#[derive(serde::Deserialize)]
struct UserRequest {
  username: Option<String>,
  password: Option<String>,
  role: Option<Role>,
}

/// Changes the fields given of a user and returns it. A new password ends the user's sessions.
pub async fn api_users_id_patch(
  mut req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db, root_username, ..
  }: HandlerContext,
) -> uhttp::HandlerResult {
  let Some(id) = req
    .params
    .get("id")
    .filter(|id| uuid::Uuid::parse_str(id).is_ok())
    .cloned()
  else {
    return res
      .status(400)
      .json(serde_json::json!({ "error": "id is not a UUID" }));
  };
  let request = match uhttp::body::json::<UserRequest>(&mut req.body).await {
    Ok(request) => request,
    Err(error) => {
      return res
        .status(400)
        .json(serde_json::json!({ "error": format!("invalid request body: {error}") }));
    }
  };
  if let Some(error) = invalid_user_field(
    &root_username,
    request.username.as_deref(),
    request.password.as_deref(),
    request.role,
  ) {
    return res.status(400).json(serde_json::json!({ "error": error }));
  }

  let changes = UserChanges {
    username: request.username.as_deref(),
    password: request.password.as_deref(),
    role: request.role,
  };
  let user = match repository::update_user(&db, &id, changes).await {
    Ok(Some(user)) => user,
    Ok(None) => {
      return res
        .status(404)
        .json(serde_json::json!({ "error": format!("unknown user {id}") }));
    }
    Err(error @ RepositoryError::UsernameTaken(_)) => {
      return res
        .status(409)
        .json(serde_json::json!({ "error": error.to_string() }));
    }
    Err(error) => return Err(error.into()),
  };
  if request.password.is_some() {
    repository::delete_user_sessions(&db, &id, None).await?;
  }
  res.status(200).json(user)
}
