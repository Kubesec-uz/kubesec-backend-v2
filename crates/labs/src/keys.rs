//! Redis names of the labs module (step 13 contract, D-119, D-123, D-124), all under the
//! configured prefix (`KUBESEC_REDIS_PREFIX`, `platform::config::Config::redis_prefix`). Every
//! service builds them here, so they cannot drift apart.

use sha2::{Digest as _, Sha256};
use uuid::Uuid;

/// The labs module's Redis names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedisKeys {
    prefix: String,
}

impl RedisKeys {
    /// Names under `prefix` (without a trailing colon).
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
        }
    }

    /// Pub/sub channel of one session's changes; messages are [`crate::events::LabNudge`] JSON.
    pub fn session(&self, session: Uuid) -> String {
        format!("{}:labs:session:{session}", self.prefix)
    }

    /// Pub/sub channel that wakes lab-orchestrator (a session was queued, stopped or extended);
    /// the message body is ignored.
    pub fn wake_orchestrator(&self) -> String {
        format!("{}:labs:wake:orchestrator", self.prefix)
    }

    /// Pub/sub channel that wakes lab-checker (a check run was queued); the body is ignored.
    pub fn wake_checker(&self) -> String {
        format!("{}:labs:wake:checker", self.prefix)
    }

    /// Key of a terminal ticket's claims: the ticket itself is never stored, only its SHA-256.
    pub fn terminal_ticket(&self, ticket: &str) -> String {
        format!(
            "{}:labs:terminal-ticket:{}",
            self.prefix,
            hex::encode(Sha256::digest(ticket.as_bytes()))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_under_the_prefix_and_tickets_are_hashed() {
        let keys = RedisKeys::new("kubesec");
        let id = Uuid::nil();
        assert_eq!(
            keys.session(id),
            "kubesec:labs:session:00000000-0000-0000-0000-000000000000"
        );
        assert_eq!(keys.wake_checker(), "kubesec:labs:wake:checker");
        let key = keys.terminal_ticket("secret-ticket");
        assert!(key.starts_with("kubesec:labs:terminal-ticket:") && !key.contains("secret"));
        assert_eq!(key.len(), "kubesec:labs:terminal-ticket:".len() + 64);
    }
}
