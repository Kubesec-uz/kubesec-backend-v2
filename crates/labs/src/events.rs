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
//! Instances of core-api learn of changes through Redis pub/sub, channel `labs:session:{id}`
//! (payload: the event JSON); the database stays the source of truth.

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
