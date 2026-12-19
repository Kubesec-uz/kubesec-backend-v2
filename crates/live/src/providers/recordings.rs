//! The worker's recording poll (step 12 contract): lessons that ended with recording on get their
//! recording address once the provider has it. BigBlueButton also says so itself (the callback);
//! YouTube does not, so for YouTube this poll is the only way.

use sqlx::PgPool;

use crate::adapters::db::PgLive;
use crate::provider::LiveProviders;

/// Asks the providers about ended lessons that wait for their recording.
#[derive(Debug, Clone)]
pub struct RecordingPoll {
    live: PgLive,
}

impl RecordingPoll {
    /// The poll over a pool, with the providers of this process.
    pub fn new(pool: PgPool, providers: LiveProviders) -> Self {
        Self {
            live: PgLive::new(pool, providers),
        }
    }

    /// One round over at most `limit` lessons, the most recently ended first. Only lessons that
    /// ended in the last two days are asked about: a recording that is not there by then is not
    /// coming, and each question to YouTube costs quota (decision D-107). A provider error is
    /// logged and the round goes on with the next lesson. Returns how many recordings it found.
    pub async fn run(&self, limit: i64) -> anyhow::Result<usize> {
        self.live.poll_recordings(limit).await
    }
}
