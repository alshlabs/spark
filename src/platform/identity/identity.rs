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
  #[error("{0:?} is not an email address")]
  Malformed(String),
}

/// The lowercase email the proxy put in `headers`.
pub fn email_from(headers: &HeaderMap) -> Result<String, IdentityError> {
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
    Some((name, domain))
      if !name.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !email.contains(|c: char| c == ',' || c.is_whitespace()) =>
    {
      Ok(email)
    }
    _ => Err(IdentityError::Malformed(email)),
  }
}
