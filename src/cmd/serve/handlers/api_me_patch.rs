use super::HandlerContext;
use super::read_body;
use super::session_email;
use super::text;
use super::unix_now;
use crate::repository;

const MAX_BODY: u64 = 4096;
const MAX_NAME_CHARS: usize = 100;

#[derive(serde::Deserialize)]
struct Body {
  name: String,
}

pub async fn api_me_patch(
  mut req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let body = read_body(&mut req.body, MAX_BODY).await?;
  let Some(body) = body.and_then(|b| serde_json::from_slice::<Body>(&b).ok()) else {
    return text(res, uhttp::StatusCode::BAD_REQUEST, "bad request");
  };
  let name = body.name.split_whitespace().collect::<Vec<_>>().join(" ");
  if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || name.contains(char::is_control) {
    return text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      &format!("the name must be 1 to {MAX_NAME_CHARS} characters"),
    );
  }
  match save(&ctx, &email, &name).await {
    Ok(()) => res
      .status(uhttp::StatusCode::OK)
      .json(serde_json::json!({ "name": name })),
    Err(err) => {
      eprintln!("saving the name of {email}: {err:#}");
      text(
        res,
        uhttp::StatusCode::INTERNAL_SERVER_ERROR,
        "unable to save your name",
      )
    }
  }
}

async fn save(
  ctx: &HandlerContext,
  email: &str,
  name: &str,
) -> anyhow::Result<()> {
  let mut tx = ctx.db.begin().await?;
  repository::save_user_name(&mut tx, email, name, unix_now()?).await?;
  tx.commit().await?;
  Ok(())
}
