use tokio_util::sync::CancellationToken;

/// Cancel requests for one prompt, from [`PromptStream::create`](super::PromptStream::create).
pub struct PromptCancellation {
  token: CancellationToken,
}

impl PromptCancellation {
  pub(super) fn new(token: CancellationToken) -> Self {
    Self { token }
  }

  /// Resolves once the prompt is cancelled, including by a cancel sent before this was awaited.
  pub async fn requested(&self) {
    self.token.cancelled().await;
  }
}
