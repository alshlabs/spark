//! Encryption of users' service tokens for storage.

#[cfg(test)]
mod test;
mod token_cipher;

pub use token_cipher::TokenCipher;
