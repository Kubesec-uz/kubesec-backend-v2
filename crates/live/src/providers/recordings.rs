//! The worker's recording poll (step 12 contract): lessons that ended with recording on get their
//! recording address once the provider has it. BigBlueButton also says so itself (the callback);
//! YouTube does not, so for YouTube this poll is the only way.

use sqlx::PgPool;
use uuid::Uuid;

use crate::adapters::db::PgLive;
use crate::domain::LiveProviderKind;
use crate::provider::{LiveProviderError, LiveProviders};

/// Asks the providers about ended lessons that wait for their recording.
#[derive(Debug, Clone)]
pub struct RecordingPoll {
    pool: PgPool,
    live: PgLive,
}

impl RecordingPoll {
    /// The poll over a pool, with the providers of this process.
    pub fn new(pool: PgPool, providers: LiveProviders) -> Self {
        Self {
            live: PgLive::new(pool.clone(), providers),
            pool,
        }
    }

    /// One round over at most `limit` lessons, the most recently ended first. Only lessons that
    /// ended in the last two days are asked about: a recording that is not there by then is not
    /// coming, and each question to YouTube costs quota (decision D-107). A provider error is
    /// logged and the round goes on with the next lesson. Returns how many recordings it found.
    pub async fn run(&self, limit: i64) -> anyhow::Result<usize> {
        let waiting: Vec<(Uuid, String, String)> = sqlx::query_as(
            "SELECT id, provider, provider_session_id FROM live.lectures
             WHERE state = 'ended' AND record AND ended_at > now() - interval '2 days'
             ORDER BY ended_at DESC
             LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut found = 0;
        for (lecture, provider, session) in waiting {
            let Ok(kind) = provider.parse::<LiveProviderKind>() else {
                tracing::warn!(%lecture, provider, "unknown video provider");
                continue;
            };
            let Some(adapter) = self.live.providers().get(kind) else {
                tracing::debug!(%lecture, provider, "video provider not configured here");
                continue;
            };
            match adapter.recording(&session).await {
                Ok(Some(url)) => {
                    if self.live.recording_ready(lecture, &url).await? {
                        tracing::info!(%lecture, provider, "recording ready");
                        found += 1;
                    }
                }
                Ok(None) => {}
                Err(LiveProviderError::NotFound) => {
                    tracing::debug!(%lecture, provider, "the provider does not know the session");
                }
                Err(error) => {
                    tracing::warn!(%lecture, provider, error = %error, "recording poll failed");
                }
            }
        }
        Ok(found)
    }
}
