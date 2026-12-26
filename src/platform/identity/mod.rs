//! Identity from the `X-Forwarded-Email` header, which the authenticating
//! reverse proxy in front of the server sets.

mod identity;
#[cfg(test)]
mod test;

pub use identity::IdentityError;
pub use identity::email_from;
