use aws_lc_rs::aead::AES_256_GCM;
use aws_lc_rs::aead::Aad;
use aws_lc_rs::aead::NONCE_LEN;
use aws_lc_rs::aead::Nonce;
use aws_lc_rs::aead::RandomizedNonceKey;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

const KEY_LEN: usize = 32;

/// Failure to encrypt or decrypt a token. Messages never contain the token or the key.
#[derive(Debug, thiserror::Error)]
pub enum TokenCipherError {
  #[error("the token key must be 32 bytes in base64")]
  InvalidKey,
  #[error("unable to generate a token key")]
  Generate,
  #[error("unable to encrypt the token")]
  Seal,
  #[error("unable to decrypt the token: it was changed, or saved with another key")]
  Open,
}

/// Encrypts tokens with AES-256-GCM. Each is bound to its owner and service,
/// so one copied to another database row doesn't decrypt.
pub struct TokenCipher(RandomizedNonceKey);

impl TokenCipher {
  /// `key` is 32 bytes in base64, as `openssl rand -base64 32` prints them.
  pub fn from_base64(key: &str) -> Result<Self, TokenCipherError> {
    let key = STANDARD
      .decode(key.trim())
      .map_err(|_| TokenCipherError::InvalidKey)?;
    Self::new(&key)
  }

  /// A cipher whose key is lost when it is dropped.
  pub fn random() -> Result<Self, TokenCipherError> {
    let mut key = [0; KEY_LEN];
    aws_lc_rs::rand::fill(&mut key).map_err(|_| TokenCipherError::Generate)?;
    Self::new(&key)
  }

  fn new(key: &[u8]) -> Result<Self, TokenCipherError> {
    RandomizedNonceKey::new(&AES_256_GCM, key)
      .map(Self)
      .map_err(|_| TokenCipherError::InvalidKey)
  }

  /// `token` encrypted, as base64 text.
  pub fn seal(
    &self,
    owner: &str,
    service: &str,
    token: &str,
  ) -> Result<String, TokenCipherError> {
    let mut encrypted = token.as_bytes().to_vec();
    let nonce = self
      .0
      .seal_in_place_append_tag(binding(owner, service), &mut encrypted)
      .map_err(|_| TokenCipherError::Seal)?;
    let mut sealed = nonce.as_ref().to_vec();
    sealed.append(&mut encrypted);
    Ok(STANDARD.encode(sealed))
  }

  /// The token that [`TokenCipher::seal`] encrypted for the same `owner` and `service`.
  pub fn open(
    &self,
    owner: &str,
    service: &str,
    sealed: &str,
  ) -> Result<String, TokenCipherError> {
    let mut sealed = STANDARD
      .decode(sealed)
      .map_err(|_| TokenCipherError::Open)?;
    let (nonce, encrypted) = sealed
      .split_at_mut_checked(NONCE_LEN)
      .ok_or(TokenCipherError::Open)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| TokenCipherError::Open)?;
    let token = self
      .0
      .open_in_place(nonce, binding(owner, service), encrypted)
      .map_err(|_| TokenCipherError::Open)?;
    String::from_utf8(token.to_vec()).map_err(|_| TokenCipherError::Open)
  }
}

fn binding(
  owner: &str,
  service: &str,
) -> Aad<String> {
  Aad::from(format!("{owner}\0{service}"))
}
