use reqwest::header::HeaderMap;

const EMAIL_HEADER: &str = "x-forwarded-email";

/// Failure to tell who sent a request.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
  /// The proxy named nobody.
  #[error("not signed in")]
  NoSession,
  /// The proxy appended to a header the client sent instead of replacing it.
  #[error("more than one X-Forwarded-Email header")]
  Ambiguous,
  #[error("{email} is not an @{domain} account")]
  Domain { email: String, domain: String },
}

/// The lowercase email the proxy put in `headers`; `domain` is lowercase without `@`.
pub fn email_from(
  headers: &HeaderMap,
  domain: &str,
) -> Result<String, IdentityError> {
  let mut values = headers.get_all(EMAIL_HEADER).iter();
  let email = values
    .next()
    .and_then(|v| v.to_str().ok())
    .map(|v| v.trim().to_lowercase())
    .filter(|v| !v.is_empty());
  if values.next().is_some() {
    return Err(IdentityError::Ambiguous);
  }
  let email = email.ok_or(IdentityError::NoSession)?;
  match email.split_once('@') {
    Some((name, d)) if !name.is_empty() && d == domain => Ok(email),
    _ => Err(IdentityError::Domain {
      email,
      domain: domain.to_owned(),
    }),
  }
}
