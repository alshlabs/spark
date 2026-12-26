use std::time::Duration;

use super::HandlerContext;
use super::session_email;
use super::text;
use crate::platform::bifrost::BifrostError;
use crate::platform::bifrost::BucketUnit;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
  /// Unix time in seconds.
  since: u64,
  unit: BucketUnit,
  time_zone: String,
}

pub async fn api_usage_get(
  req: uhttp::Request,
  res: uhttp::Response,
  ctx: HandlerContext,
) -> uhttp::HandlerResult {
  let email = match session_email(&ctx, &req.headers) {
    Ok(email) => email,
    Err(refusal) => return text(res, refusal.status, &refusal.message),
  };
  let params = match req.query::<Params>() {
    Ok(params) if !params.time_zone.is_empty() => params,
    _ => {
      return text(
        res,
        uhttp::StatusCode::BAD_REQUEST,
        "bad request: since must be a Unix time in seconds, unit hour, day or week, and timeZone an IANA time zone",
      );
    }
  };
  match ctx
    .keys
    .usage_for(
      &email,
      Duration::from_secs(params.since),
      params.unit,
      &params.time_zone,
    )
    .await
  {
    Ok(usage) => res
      .status(uhttp::StatusCode::OK)
      .header(uhttp::headers::CACHE_CONTROL, "no-store")
      .json(usage),
    Err(err @ BifrostError::InvalidTimeZone(_)) => text(
      res,
      uhttp::StatusCode::BAD_REQUEST,
      &format!("bad request: {err}"),
    ),
    Err(err) => {
      eprintln!("usage for {email}: {err}");
      text(res, uhttp::StatusCode::BAD_GATEWAY, &err.to_string())
    }
  }
}
