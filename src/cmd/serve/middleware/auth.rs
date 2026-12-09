use super::super::handlers::HandlerContext;
use crate::platform::repository;
use crate::platform::repository::Role;
use crate::platform::repository::SessionOwner;
use crate::platform::repository::User;

/// Name of the cookie holding the session token.
pub const SESSION_COOKIE: &str = "spark_session";

/// The signed-in user, put in the request's extensions by [`auth`].
#[derive(Clone)]
pub struct CurrentUser {
  /// `None` for root, which is not stored.
  pub id: Option<String>,
  pub username: String,
  pub role: Role,
  /// The token of the session the request came with.
  pub session: String,
}

/// Lets a request through only with a valid session cookie whose user has one of `roles` or is
/// root. Answers `401` without a valid session and `403` for any other role.
pub fn auth(roles: &'static [Role]) -> uhttp::RouterMiddlewareFunc<HandlerContext> {
  Box::new(move |mut req, res, ctx, next| {
    Box::pin(async move {
      let Some(session) = session_token(&req) else {
        return unauthorized(res);
      };
      let user = match repository::get_session(&ctx.db, &session).await? {
        None => return unauthorized(res),
        Some(SessionOwner::Root) => CurrentUser {
          id: None,
          username: ctx.root_username.to_string(),
          role: Role::Root,
          session,
        },
        Some(SessionOwner::User(User { id, username, role })) => CurrentUser {
          id: Some(id),
          username,
          role,
          session,
        },
      };
      if user.role != Role::Root && !roles.contains(&user.role) {
        return res
          .status(403)
          .json(serde_json::json!({ "error": "your role does not allow this" }));
      }
      req.extensions.insert(user);
      next.run(req, res, ctx).await
    })
  })
}

fn session_token(req: &uhttp::Request) -> Option<String> {
  for header in req.headers.get_all("cookie") {
    let Ok(header) = header.to_str() else {
      continue;
    };
    for cookie in header.split(';') {
      if let Some(token) = cookie
        .trim()
        .strip_prefix(SESSION_COOKIE)
        .and_then(|rest| rest.strip_prefix('='))
      {
        return Some(token.to_owned());
      }
    }
  }
  None
}

fn unauthorized(res: uhttp::Response) -> uhttp::HandlerResult {
  res
    .status(401)
    .json(serde_json::json!({ "error": "sign in to continue" }))
}
