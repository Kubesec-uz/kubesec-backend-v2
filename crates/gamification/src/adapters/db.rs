//! PostgreSQL access to the `gamification` schema, and the event consumer.

use futures::future::BoxFuture;
use platform::outbox::{EventEnvelope, EventHandler, claim};
use sqlx::{PgConnection, PgPool};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use assessment::app::{ExamPassed, PointsLookup};
use catalog::domain::LessonKind;
use ctf::app::CtfSolved;
use labs::app::LabPassed;
use learning::app::LessonCompleted;

use super::leaderboard::Leaderboard;
use crate::SCHEMA;
use crate::app::GamificationQueries;
use crate::domain::{COURSE_BONUS, EXAM_POINTS, STREAK_DAYS, lesson_points, streak_ending};

/// Gamification storage.
#[derive(Debug, Clone)]
pub struct PgGamification {
    pool: PgPool,
}

/// An achievement with the time the user earned it.
#[derive(Debug, Clone)]
pub(crate) struct AchievementRow {
    pub code: String,
    pub title: String,
    pub description: String,
    pub earned_at: Option<OffsetDateTime>,
}

impl PgGamification {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Catalogue labs the user passed: one `lab.passed` credit per learner and lab, as labs emits
    /// the event once for the first pass (D-192, D-193). Every difficulty earns points, so every
    /// such pass has its ledger row.
    pub(crate) async fn catalogue_lab_passes(&self, user: Uuid) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*)::bigint FROM gamification.points_ledger \
             WHERE user_id = $1 AND reason = 'lab.passed'",
        )
        .bind(user)
        .fetch_one(&self.pool)
        .await?)
    }

    pub(crate) async fn achievements(&self, user: Uuid) -> anyhow::Result<Vec<AchievementRow>> {
        Ok(sqlx::query_as!(
            AchievementRow,
            r#"
            SELECT a.code, a.title, a.description, u.earned_at AS "earned_at?"
            FROM gamification.achievements a
            LEFT JOIN gamification.user_achievements u ON u.code = a.code AND u.user_id = $1
            ORDER BY a.position
            "#,
            user
        )
        .fetch_all(&self.pool)
        .await?)
    }
}

#[async_trait::async_trait]
impl GamificationQueries for PgGamification {
    async fn total_points(&self, user: Uuid) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT coalesce(sum(amount), 0)::bigint AS "total!" FROM gamification.points_ledger WHERE user_id = $1"#,
            user
        )
        .fetch_one(&self.pool)
        .await?)
    }
}

#[async_trait::async_trait]
impl PointsLookup for PgGamification {
    async fn awarded_for(&self, event_id: Uuid) -> anyhow::Result<Option<i64>> {
        let amount = sqlx::query_scalar!(
            "SELECT amount FROM gamification.points_ledger WHERE source_event_id = $1",
            event_id
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(amount.map(i64::from))
    }
}

async fn credit(
    conn: &mut PgConnection,
    user: Uuid,
    amount: i32,
    reason: &str,
    event: Uuid,
) -> anyhow::Result<()> {
    sqlx::query!(
        r#"
        INSERT INTO gamification.points_ledger (id, user_id, amount, reason, source_event_id)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (source_event_id) DO NOTHING
        "#,
        Uuid::now_v7(),
        user,
        amount,
        reason,
        event
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn award(conn: &mut PgConnection, user: Uuid, code: &str, event: Uuid) -> anyhow::Result<()> {
    sqlx::query!(
        r#"
        INSERT INTO gamification.user_achievements (user_id, code, source_event_id)
        VALUES ($1, $2, $3) ON CONFLICT DO NOTHING
        "#,
        user,
        code,
        event
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn streak_after(conn: &mut PgConnection, user: Uuid, day: Date) -> anyhow::Result<usize> {
    sqlx::query!(
        "INSERT INTO gamification.learning_days (user_id, day) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        user,
        day
    )
    .execute(&mut *conn)
    .await?;
    let days = sqlx::query_scalar!(
        r#"
        SELECT day FROM gamification.learning_days
        WHERE user_id = $1 AND day BETWEEN $2 AND $3 ORDER BY day
        "#,
        user,
        day.saturating_sub(time::Duration::days(60)),
        day
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(streak_ending(&days, day))
}

/// Grants points and achievements for `lesson.completed`, `lab.passed` (D-192) and `exam.passed`,
/// then updates the leaderboard. Idempotent: the inbox claim and `source_event_id UNIQUE` make
/// replays no-ops; the leaderboard write sets totals (it does not add).
#[derive(Debug, Clone)]
pub struct PointsConsumer {
    db: PgGamification,
    leaderboard: Leaderboard,
}

impl PointsConsumer {
    /// Consumer over storage and the leaderboard.
    pub fn new(db: PgGamification, leaderboard: Leaderboard) -> Self {
        Self { db, leaderboard }
    }

    async fn apply(&self, event: &EventEnvelope) -> anyhow::Result<()> {
        let mut tx = self.db.pool.begin().await?;
        let user = if event.kind == LessonCompleted::TYPE {
            let e: LessonCompleted = event.decode()?;
            if claim(&mut tx, SCHEMA, self.name(), event.id).await? {
                let mut amount = lesson_points(e.lesson_kind);
                let mut reason = "lesson.completed";
                if e.course_completed {
                    amount += COURSE_BONUS;
                    reason = "course.completed";
                    award(&mut tx, e.user_id, "first-course", event.id).await?;
                }
                credit(&mut tx, e.user_id, amount, reason, event.id).await?;
                if e.lesson_kind == LessonKind::Lab {
                    award(&mut tx, e.user_id, "first-lab", event.id).await?;
                }
                let day = event.occurred_at.date();
                if streak_after(&mut tx, e.user_id, day).await? >= STREAK_DAYS {
                    award(&mut tx, e.user_id, "streak-7", event.id).await?;
                }
            }
            e.user_id
        } else if event.kind == LabPassed::TYPE {
            let e: LabPassed = event.decode()?;
            if claim(&mut tx, SCHEMA, self.name(), event.id).await? {
                // A pass with no points (a future difficulty without them) credits nothing.
                if let Ok(amount @ 1..) = i32::try_from(e.points) {
                    credit(&mut tx, e.user_id, amount, "lab.passed", event.id).await?;
                }
                award(&mut tx, e.user_id, "first-lab", event.id).await?;
                let day = event.occurred_at.date();
                if streak_after(&mut tx, e.user_id, day).await? >= STREAK_DAYS {
                    award(&mut tx, e.user_id, "streak-7", event.id).await?;
                }
            }
            e.user_id
        } else if event.kind == CtfSolved::TYPE {
            // A CTF solve (step 20): the points the solve earned on the event's board go to the
            // learner who submitted the flag, and the first one earns `first-flag`.
            let e: CtfSolved = event.decode()?;
            if claim(&mut tx, SCHEMA, self.name(), event.id).await? {
                if let Ok(amount @ 1..) = i32::try_from(e.points) {
                    credit(&mut tx, e.user_id, amount, "ctf.solved", event.id).await?;
                }
                award(&mut tx, e.user_id, "first-flag", event.id).await?;
            }
            e.user_id
        } else if event.kind == ExamPassed::TYPE {
            let e: ExamPassed = event.decode()?;
            if claim(&mut tx, SCHEMA, self.name(), event.id).await? {
                credit(&mut tx, e.user_id, EXAM_POINTS, "exam.passed", event.id).await?;
                award(&mut tx, e.user_id, "first-exam", event.id).await?;
            }
            e.user_id
        } else {
            return Ok(());
        };
        tx.commit().await?;
        self.leaderboard.sync_user(&self.db.pool, user).await
    }
}

use platform::outbox::DomainEvent as _;

impl EventHandler for PointsConsumer {
    fn name(&self) -> &'static str {
        "gamification.points"
    }

    fn event_types(&self) -> &'static [&'static str] {
        &[
            LessonCompleted::TYPE,
            LabPassed::TYPE,
            CtfSolved::TYPE,
            ExamPassed::TYPE,
        ]
    }

    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.apply(event))
    }
}
