use super::TokenCipher;

const A: &str = "a@example.com";
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[test]
fn opens_only_for_the_same_owner_service_and_key() {
  let cipher = TokenCipher::from_base64(&format!("{KEY}\n")).unwrap();
  let sealed = cipher.seal(A, "gitea", "secret").unwrap();
  assert_ne!(sealed, cipher.seal(A, "gitea", "secret").unwrap());

  let reloaded = TokenCipher::from_base64(KEY).unwrap();
  assert_eq!(reloaded.open(A, "gitea", &sealed).unwrap(), "secret");
  assert!(cipher.open("b@example.com", "gitea", &sealed).is_err());
  assert!(cipher.open(A, "wiki", &sealed).is_err());
  let other = TokenCipher::random().unwrap();
  assert!(other.open(A, "gitea", &sealed).is_err());
}

#[test]
fn refuses_malformed_input() {
  let cipher = TokenCipher::from_base64(KEY).unwrap();
  for sealed in ["", "AAAA", "not base64!", KEY] {
    assert!(cipher.open(A, "gitea", sealed).is_err(), "{sealed}");
  }
  for key in ["", "AAAA", "not base64!"] {
    assert!(TokenCipher::from_base64(key).is_err(), "{key}");
  }
}
