/// Failure of a chat operation. Messages are safe to show to the user.
#[derive(Debug, thiserror::Error)]
pub enum ChatError {
  #[error("{0}")]
  BadRequest(String),
  #[error("model: {0}")]
  Model(#[source] Box<rig_core::ProviderError>),
  #[error("stream: {0}")]
  Stream(#[source] Box<rig_core::ProviderError>),
  #[error("model returned an empty response")]
  EmptyResponse,
  #[error("gave up after {0} tool rounds")]
  TooManyRounds(u32),
  #[error("invalid header value: {0}")]
  Header(#[source] reqwest::header::InvalidHeaderValue),
  #[error("the event stream was closed")]
  Closed,
  #[error("{0} lock poisoned")]
  Poisoned(&'static str),
}
