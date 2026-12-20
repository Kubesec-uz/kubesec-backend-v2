//! The session event stream (step 13 contract, D-123): `GET /api/v1/labs/sessions/{id}/events`,
//! `text/event-stream`. Every event carries the whole session, so a client only renders the latest
//! one and never merges. On connect the server sends `snapshot`; afterwards one event per change.
//!
//! Wire format per event: `id: <seq>` (per session, increasing), `event: <kind>`,
//! `data: <LabEvent as JSON>`. A comment line (`: keep-alive`) every 15 s. A client that reconnects
//! gets a fresh `snapshot`; `Last-Event-ID` is accepted and ignored. The stream ends after an event
//! whose session `isEnded`. Browsers reach it through the web app's server (core-api needs the
//! bearer token, which only the web server has).
//!
//! How a change reaches the stream: the service that changed a session (core-api, lab-orchestrator,
//! lab-checker) commits, then publishes a [`LabNudge`] with [`publish`] on the session's channel
//! ([`crate::keys::RedisKeys::session`]). The core-api instance holding the stream reads the
//! session (and the check run) from the database and sends the whole [`LabEvent`]. The database
//! stays the source of truth: a lost nudge only delays an event, and only core-api builds the
//! browser's view.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::check::CheckRun;
use crate::session::LabSession;

platform::string_enum! {
    /// Why an event was sent.
    pub enum LabEventKind {
        /// The state on connect.
        Snapshot = "snapshot",
        /// The state changed (`session.state`).
        State = "state",
        /// `queued`: the place in the queue changed.
        Queue = "queue",
        /// `provisioning`: a step started or finished.
        Provisioning = "provisioning",
        /// `checking`: one check finished (`checkRun.results` grew).
        CheckProgress = "check_progress",
        /// A check run finished (`checkRun.state` is `done` or `error`).
        CheckDone = "check_done",
        /// The session was extended (`session.expiresAt` moved).
        Extended = "extended",
        /// Few minutes are left (`minutesLeft`); sent at 10, 5 and 1 minutes.
        Expiring = "expiring",
        /// The session ended; the stream closes after it.
        Ended = "ended",
    }
}

/// One event of the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabEvent {
    /// Why it was sent.
    pub kind: LabEventKind,
    /// The whole session after the change.
    pub session: LabSession,
    /// `check_progress`, `check_done`: the run.
    pub check_run: Option<CheckRun>,
    /// `expiring`: minutes left.
    pub minutes_left: Option<u32>,
}

/// What a service publishes after committing a change to a session: what happened, never the
/// session itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabNudge {
    /// What happened (`snapshot` is never published).
    pub kind: LabEventKind,
    /// The session.
    pub session_id: uuid::Uuid,
    /// `check_progress`, `check_done`: the run to read.
    pub check_run_id: Option<uuid::Uuid>,
    /// `expiring`: minutes left.
    pub minutes_left: Option<u32>,
}

/// Publishes a nudge on the session's channel. Call it after the change has committed; a failure
/// only delays the browser's update, so callers log it and go on.
pub async fn publish(
    redis: &mut redis::aio::ConnectionManager,
    keys: &crate::keys::RedisKeys,
    nudge: &LabNudge,
) -> anyhow::Result<()> {
    use redis::AsyncCommands as _;
    let _receivers: i64 = redis
        .publish(
            keys.session(nudge.session_id),
            serde_json::to_string(nudge)?,
        )
        .await?;
    Ok(())
}
