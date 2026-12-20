//! The terminal socket (step 13 contract, D-124), served by `terminal-gateway`.
//!
//! 1. The browser asks core-api for a ticket: `POST /api/v1/labs/sessions/{id}/terminal`. core-api
//!    checks that the caller owns the session (or administers it) and that it `isUsable`, then
//!    stores [`TicketClaims`] in Redis for 60 s under [`crate::keys::RedisKeys::terminal_ticket`]
//!    (`<prefix>:labs:terminal-ticket:<sha256 of the ticket>`).
//! 2. The browser opens `GET /terminal/v1/sessions/{id}?ticket=…` (WebSocket) on the gateway. The
//!    gateway takes the claims with `GETDEL` (single use), checks the session id and expiry,
//!    checks the session is still usable, and attaches through `EnvironmentDriver::attach_terminal`.
//!
//! Frames: binary frames are terminal bytes in both directions (UTF-8 is the shell's business).
//! Text frames are JSON control messages: [`TerminalClientMessage`] from the browser,
//! [`TerminalServerMessage`] from the gateway.
//!
//! Close codes: 4401 bad, used or expired ticket; 4403 not the ticket's session; 4404 no such
//! session; 4408 idle timeout (no input for the configured time); 4409 replaced (the same user
//! opened another terminal beyond the per-user limit; the oldest closes, so a reload or a new tab
//! always works; how fast tickets are issued is limited by core-api's 429); 4410 the session ended;
//! 1001 gateway shutting down (get a new ticket); 1011 attach failed. A closed terminal never ends
//! the session.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// What a ticket stands for (stored in Redis, never sent to the browser).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketClaims {
    /// The session to attach to.
    pub session_id: Uuid,
    /// Who asked (the learner, or an administrator watching).
    pub user_id: Uuid,
    /// Read-only: an administrator's view; input frames are dropped.
    pub read_only: bool,
    /// Unix seconds after which the ticket is refused even if still stored.
    pub expires_at: i64,
}

/// A control message from the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalClientMessage {
    /// The terminal's size changed (also sent once after `ready`).
    Resize {
        /// Columns, 10–500.
        cols: u16,
        /// Rows, 5–200.
        rows: u16,
    },
    /// Keeps an idle connection open through proxies; the gateway answers `pong`. Does not count
    /// as input for the idle timeout.
    Ping,
}

/// A control message from the gateway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalServerMessage {
    /// Attached; terminal bytes follow.
    Ready {
        /// Seconds without input before 4408.
        #[serde(rename = "idleTimeoutSeconds")]
        idle_timeout_seconds: u32,
        /// Input is ignored (an administrator's view).
        #[serde(rename = "readOnly")]
        read_only: bool,
    },
    /// Answer to `ping`.
    Pong,
    /// The connection will close soon for `reason` (sent before 4408 and 4410).
    Closing {
        /// `idle`, `session_ended` or `shutdown`.
        reason: String,
        /// Seconds until it closes.
        #[serde(rename = "inSeconds")]
        in_seconds: u32,
    },
}
