//! Test helpers (feature `test-support`).

use std::sync::Mutex;

use crate::app::{Mailer, SendError};

/// How [`MemoryMailer`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MailerMode {
    /// Accept every message.
    #[default]
    Accept,
    /// Fail with a transient error.
    Transient,
    /// Fail with a permanent error.
    Permanent,
}

/// One accepted message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentMail {
    /// Recipient.
    pub to: String,
    /// Subject.
    pub subject: String,
    /// Body.
    pub body: String,
    /// The language it is written in.
    pub language: platform::i18n::Locale,
}

/// A mailer that keeps messages in memory.
#[derive(Debug, Default)]
pub struct MemoryMailer {
    sent: Mutex<Vec<SentMail>>,
    mode: Mutex<MailerMode>,
}

impl MemoryMailer {
    /// A mailer that accepts everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Accepted messages so far.
    pub fn sent(&self) -> Vec<SentMail> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Changes how the mailer answers.
    pub fn set_mode(&self, mode: MailerMode) {
        *self
            .mode
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = mode;
    }
}

#[async_trait::async_trait]
impl Mailer for MemoryMailer {
    async fn send(
        &self,
        to: &str,
        subject: &str,
        body: &str,
        language: platform::i18n::Locale,
    ) -> Result<(), SendError> {
        let mode = *self
            .mode
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match mode {
            MailerMode::Accept => {
                self.sent
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(SentMail {
                        to: to.to_owned(),
                        subject: subject.to_owned(),
                        body: body.to_owned(),
                        language,
                    });
                Ok(())
            }
            MailerMode::Transient => Err(SendError::Transient("relay unavailable".to_owned())),
            MailerMode::Permanent => Err(SendError::Permanent("mailbox unavailable".to_owned())),
        }
    }
}
