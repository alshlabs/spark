use super::HandlerContext;
use super::session_email;
use super::text;
use crate::repository;

pub async fn api_variables_name_delete(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let name = req.params.get("name").map_or("", String::as_str);
  if let Err(err) = delete(&ctx, &email, name).await {
    eprintln!("removing {name} of {email}: {err:#}");
    return text(
      res,
      uhttp::StatusCode::INTERNAL_SERVER_ERROR,
      "unable to remove it",
    );
  }
  res.status(uhttp::StatusCode::NO_CONTENT).empty()
}

async fn delete(
  ctx: &HandlerContext,
  email: &str,
  name: &str,
) -> anyhow::Result<()> {
  let mut tx = ctx.db.begin().await?;
  repository::delete_user_variable(&mut tx, email, name).await?;
  tx.commit().await?;
  Ok(())
}
