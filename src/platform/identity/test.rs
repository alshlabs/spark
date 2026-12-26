use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;

use super::IdentityError;
use super::email_from;

fn identify(values: &[&'static str]) -> Result<String, IdentityError> {
  let mut headers = HeaderMap::new();
  for value in values {
    headers.append("X-Forwarded-Email", HeaderValue::from_static(value));
  }
  email_from(&headers)
}

#[test]
fn identity() {
  assert_eq!(
    identify(&[" Jane.Doe@Example.com "]).unwrap(),
    "jane.doe@example.com"
  );
  assert_eq!(identify(&["x@example.org"]).unwrap(), "x@example.org");
  assert_eq!(identify(&[]), Err(IdentityError::NoSession));
  assert_eq!(identify(&[" "]), Err(IdentityError::NoSession));
  for values in [
    ["forged@example.com", "jane@example.com"],
    ["", "jane@example.com"],
  ] {
    assert_eq!(identify(&values), Err(IdentityError::Ambiguous));
  }
  for value in [
    "@example.com",
    "example.com",
    "jane@",
    "jane@example.com@example.org",
    "jane doe@example.com",
    "forged,jane@example.com",
    "forged@example.com, jane@example.com",
  ] {
    assert!(
      matches!(identify(&[value]), Err(IdentityError::Malformed(_))),
      "{value}"
    );
  }
}
