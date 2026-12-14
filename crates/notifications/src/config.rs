//! E-mail settings. Without `KUBESEC_SMTP_URL` e-mails are queued but not sent.

use platform::config::{ConfigError, required, secret, var};
use secrecy::{ExposeSecret as _, SecretString};

/// SMTP settings.
#[derive(Debug, Clone)]
pub struct EmailConfig {
    /// Connection URL (`KUBESEC_SMTP_URL`), lettre format: `smtps://user:pass@host:465`,
    /// `smtp://user:pass@host:587?tls=required`, or plain `smtp://host:1025` for a local catcher.
    /// May hold a password, so it is a secret.
    pub smtp_url: SecretString,
    /// Sender (`KUBESEC_EMAIL_FROM`), e.g. `KubeSec <no-reply@example.uz>`.
    pub from: String,
}

impl EmailConfig {
    /// `None` when `KUBESEC_SMTP_URL` is unset.
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        if var("KUBESEC_SMTP_URL")?.is_none() {
            return Ok(None);
        }
        let config = Self {
            smtp_url: secret("KUBESEC_SMTP_URL")?,
            from: required("KUBESEC_EMAIL_FROM")?,
        };
        config
            .from
            .parse::<lettre::message::Mailbox>()
            .map_err(|e| ConfigError::Invalid {
                name: "KUBESEC_EMAIL_FROM".to_owned(),
                reason: e.to_string(),
            })?;
        Ok(Some(config))
    }

    /// True when the URL sends without TLS (`smtp://` without `tls=required`).
    pub fn is_plaintext(&self) -> bool {
        let url = self.smtp_url.expose_secret();
        url.starts_with("smtp://") && !url.contains("tls=required")
    }
}
