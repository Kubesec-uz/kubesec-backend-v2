//! What `GET /admin/settings` reports: facts read from the server's configuration.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// An on/off fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Toggle {
    /// Key, e.g. `payme`.
    pub key: String,
    /// Whether it is on.
    pub enabled: bool,
}

/// Read-only platform settings (Phase 1: from configuration, D-44).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminSettings {
    /// Platform name.
    pub name: String,
    /// Support address (`KUBESEC_SUPPORT_EMAIL`), if set.
    pub support_email: Option<String>,
    /// Integrations the server has settings for.
    pub integrations: Vec<Toggle>,
    /// Security features the server enforces itself.
    pub security: Vec<Toggle>,
}

impl AdminSettings {
    /// Adds whether sign-up is by invitation (the closed beta, D-289).
    #[must_use]
    pub fn with_invite_only(mut self, on: bool) -> Self {
        self.security.push(Toggle {
            key: "inviteOnly".to_owned(),
            enabled: on,
        });
        self
    }

    /// Settings from what is configured.
    pub fn from_flags(
        support_email: Option<String>,
        payme: bool,
        click: bool,
        smtp: bool,
        object_storage: bool,
    ) -> Self {
        let toggle = |key: &str, enabled: bool| Toggle {
            key: key.to_owned(),
            enabled,
        };
        Self {
            name: "KubeSec.uz".to_owned(),
            support_email,
            integrations: vec![
                toggle("payme", payme),
                toggle("click", click),
                toggle("smtp", smtp),
                toggle("objectStorage", object_storage),
                toggle("telegram", false),
            ],
            // `auditLog` is always on. Admin 2FA and sign-in rules live in Keycloak and are not
            // visible to the API, so they are not reported here.
            security: vec![toggle("auditLog", true), toggle("ipAllowlist", false)],
        }
    }
}
