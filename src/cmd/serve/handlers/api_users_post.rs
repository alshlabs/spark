use super::HandlerContext;
use super::invalid_user_field;
use crate::platform::repository;
use crate::platform::repository::RepositoryError;
use crate::platform::repository::Role;

#[derive(serde::Deserialize)]
struct UserRequest {
  username: String,
  password: String,
  role: Role,
}

/// Saves a new user and returns it.
pub async fn api_users_post(
  mut req: uhttp::Request,
  res: uhttp::Response,
  HandlerContext {
    db, root_username, ..
  }: HandlerContext,
) -> uhttp::HandlerResult {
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
    Some(&request.username),
    Some(&request.password),
    Some(request.role),
  ) {
    return res.status(400).json(serde_json::json!({ "error": error }));
  }

  match repository::insert_user(&db, &request.username, &request.password, request.role).await {
    Ok(user) => res.status(201).json(user),
    Err(error @ RepositoryError::UsernameTaken(_)) => res
      .status(409)
      .json(serde_json::json!({ "error": error.to_string() })),
    Err(error) => Err(error.into()),
  }
}
