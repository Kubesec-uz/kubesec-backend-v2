//! What other modules may use.
//!
//! Gamification has no events of its own in Phase 1. It consumes `lesson.completed`,
//! `lab.passed` and `exam.passed`, and implements `assessment::app::PointsLookup` (see the adapters).

use uuid::Uuid;

/// Gamification reads for other modules.
#[async_trait::async_trait]
pub trait GamificationQueries: Send + Sync + 'static {
    /// Total KUBE points of a user.
    async fn total_points(&self, user: Uuid) -> anyhow::Result<i64>;
}
