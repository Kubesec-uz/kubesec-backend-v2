//! The worker's job for the videos of lessons that are over (docs/decisions.md D-272): sets the
//! privacy that the lesson or the platform's setting asks for, and removes what cancelled lessons
//! left at the provider, again and again with longer waits until it works or is given up.

use std::sync::Arc;

use sqlx::PgPool;

use crate::adapters::db::PgLive;
use crate::app::LiveAudit;
use crate::provider::LiveProviders;

/// Makes the changes of videos that are due.
#[derive(Debug, Clone)]
pub struct VideoChanges {
    live: PgLive,
}

impl VideoChanges {
    /// The job over a pool, with the providers of this process and the audit log.
    pub fn new(pool: PgPool, providers: LiveProviders, audit: Arc<dyn LiveAudit>) -> Self {
        Self {
            live: PgLive::new(pool, providers).with_audit(audit),
        }
    }

    /// One round over at most `limit` videos. A provider that fails is logged and stored with the
    /// change; the round goes on. Returns how many changes it tried.
    pub async fn run(&self, limit: i64) -> anyhow::Result<usize> {
        self.live.make_changes(limit).await
    }
}
