//! What other modules and the binaries use: the mail transport port.

/// Why sending failed.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// Retrying will not help (bad address, mailbox rejected the message).
    #[error("permanent: {0}")]
    Permanent(String),
    /// Retry later (connection refused, timeout, 4xx reply).
    #[error("transient: {0}")]
    Transient(String),
}

/// Sends one plain-text e-mail.
#[async_trait::async_trait]
pub trait Mailer: Send + Sync + 'static {
    /// Sends `body` to `to` with `subject`.
    async fn send(&self, to: &str, subject: &str, body: &str) -> Result<(), SendError>;
}
