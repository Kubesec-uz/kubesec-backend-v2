//! PostgreSQL access to the `notifications` schema, the event consumer and the e-mail sender.

use std::sync::Arc;

use accounts::app::{AccountsQueries, UserRegistered};
use accounts::domain::AccountStatus;
use assessment::app::ExamPassed;
use billing::app::{PaymentRefunded, PaymentSucceeded};
use catalog::app::CatalogQueries;
use certificates::app::CertificateIssued;
use classroom::app::{AnnouncementPosted, AssignmentCreated, DeadlineSoon};
use community::app::{CommunityQueries, ThreadReplied};
use futures::future::BoxFuture;
use live::app::ReminderDue;
use platform::i18n::Locale;
use platform::outbox::{DomainEvent as _, EventEnvelope, EventHandler, backoff, claim};
use platform::text::StoredMsg;
use platform::vocab::decode;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::SCHEMA;
use crate::app::{Mailer, SendError};
use crate::domain::{Channels, Message, NotificationKind, PrefKey, email_body};
use crate::texts;

/// A stored notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRow {
    /// Id (UUIDv7, so ordering by id is ordering by time).
    pub id: Uuid,
    /// NotificationKind.
    pub kind: NotificationKind,
    /// Title, in the language asked for.
    pub title: String,
    /// Body, in the language asked for.
    pub body: String,
    /// Creation time.
    pub created_at: OffsetDateTime,
    /// When the user read it.
    pub read_at: Option<OffsetDateTime>,
    /// Web path it leads to (`/classes/<id>`).
    pub link: Option<String>,
}

/// Storage of the notifications module.
#[derive(Debug, Clone)]
pub struct PgNotifications {
    pub(crate) pool: PgPool,
}

impl PgNotifications {
    /// Storage over a pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Up to `fetch` notifications of `user`, newest first, older than `before` if given, with
    /// their titles and texts in `locale`.
    pub async fn page(
        &self,
        user: Uuid,
        before: Option<Uuid>,
        fetch: i64,
        locale: Locale,
    ) -> anyhow::Result<Vec<NotificationRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT id, kind, title, body, title_text, body_text, created_at, read_at, link
            FROM notifications.notifications
            WHERE user_id = $1 AND ($2::uuid IS NULL OR id < $2)
            ORDER BY id DESC
            LIMIT $3
            "#,
            user,
            before,
            fetch
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(NotificationRow {
                    id: r.id,
                    kind: decode(&r.kind)?,
                    title: rendered(r.title_text, locale).unwrap_or(r.title),
                    body: rendered(r.body_text, locale).unwrap_or(r.body),
                    created_at: r.created_at,
                    read_at: r.read_at,
                    link: r.link,
                })
            })
            .collect()
    }

    /// Number of unread notifications of `user`.
    pub async fn unread_count(&self, user: Uuid) -> anyhow::Result<i64> {
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM notifications.notifications
               WHERE user_id = $1 AND read_at IS NULL"#,
            user
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }

    /// Marks notifications of `user` read: the given ids (others' ids are ignored), or all when
    /// `ids` is `None`. Returns how many changed.
    pub async fn mark_read(&self, user: Uuid, ids: Option<&[Uuid]>) -> anyhow::Result<u64> {
        let result = match ids {
            None => {
                sqlx::query!(
                    "UPDATE notifications.notifications SET read_at = now()
                     WHERE user_id = $1 AND read_at IS NULL",
                    user
                )
                .execute(&self.pool)
                .await?
            }
            Some(ids) => {
                sqlx::query!(
                    "UPDATE notifications.notifications SET read_at = now()
                     WHERE user_id = $1 AND read_at IS NULL AND id = ANY($2)",
                    user,
                    ids
                )
                .execute(&self.pool)
                .await?
            }
        };
        Ok(result.rows_affected())
    }

    /// Every preference key of `user`, with defaults for keys never changed.
    pub async fn preferences(&self, user: Uuid) -> anyhow::Result<Vec<(PrefKey, Channels)>> {
        let rows = sqlx::query!(
            "SELECT key, email, telegram FROM notifications.preferences WHERE user_id = $1",
            user
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(PrefKey::ALL.len());
        for key in PrefKey::ALL {
            let stored = rows.iter().find(|r| r.key == key.as_str());
            let channels = stored.map_or_else(
                || key.default_channels(),
                |r| Channels {
                    email: r.email,
                    telegram: r.telegram,
                },
            );
            out.push((*key, channels));
        }
        Ok(out)
    }

    /// Stores the given keys; keys not given keep their value.
    pub async fn set_preferences(
        &self,
        user: Uuid,
        prefs: &[(PrefKey, Channels)],
    ) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        for (key, channels) in prefs {
            sqlx::query!(
                r#"
                INSERT INTO notifications.preferences (user_id, key, email, telegram)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (user_id, key)
                DO UPDATE SET email = EXCLUDED.email, telegram = EXCLUDED.telegram,
                              updated_at = now()
                "#,
                user,
                key.as_str(),
                channels.email,
                channels.telegram
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Whether `user` gets e-mail for `kind`.
/// A stored text in `locale`; `None` for rows written before step 19, or a text renamed since
/// (the caller shows the Uzbek it stored).
fn rendered(stored: Option<serde_json::Value>, locale: Locale) -> Option<String> {
    let stored: StoredMsg = serde_json::from_value(stored?)
        .inspect_err(|error| tracing::warn!(%error, "stored notification text is malformed"))
        .ok()?;
    let msg = stored.resolve(&texts::stored());
    if msg.is_none() {
        tracing::warn!(key = stored.key, "stored notification text is unknown");
    }
    Some(msg?.render(locale))
}

async fn wants_email(
    conn: &mut PgConnection,
    user: Uuid,
    kind: NotificationKind,
) -> anyhow::Result<bool> {
    let Some(key) = kind.pref_key() else {
        return Ok(true);
    };
    let stored = sqlx::query_scalar!(
        "SELECT email FROM notifications.preferences WHERE user_id = $1 AND key = $2",
        user,
        key.as_str()
    )
    .fetch_optional(conn)
    .await?;
    Ok(stored.unwrap_or(key.default_channels().email))
}

/// Turns events into in-app notifications and queues e-mail (`notifications.events`).
/// Idempotent: the inbox claim and `UNIQUE (source_event_id, user_id)` make replays no-ops.
#[derive(Clone)]
pub struct NotifyConsumer {
    db: PgNotifications,
    accounts: Arc<dyn AccountsQueries>,
    catalog: Arc<dyn CatalogQueries>,
    community: Arc<dyn CommunityQueries>,
    public_web_url: String,
}

impl std::fmt::Debug for NotifyConsumer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifyConsumer").finish_non_exhaustive()
    }
}

impl NotifyConsumer {
    /// Consumer over storage, profile reads (name and address), course and thread titles, and
    /// the public web origin for links in e-mails.
    pub fn new(
        db: PgNotifications,
        accounts: Arc<dyn AccountsQueries>,
        catalog: Arc<dyn CatalogQueries>,
        community: Arc<dyn CommunityQueries>,
        public_web_url: impl Into<String>,
    ) -> Self {
        Self {
            db,
            accounts,
            catalog,
            community,
            public_web_url: public_web_url.into(),
        }
    }

    async fn course_title(&self, course: Uuid) -> anyhow::Result<Option<String>> {
        Ok(self.catalog.course_by_id(course).await?.map(|c| c.title))
    }

    async fn message(&self, event: &EventEnvelope) -> anyhow::Result<Option<(Uuid, Message)>> {
        let out = match event.kind.as_str() {
            UserRegistered::TYPE => {
                let e: UserRegistered = event.decode()?;
                (e.user_id, Message::Welcome)
            }
            CertificateIssued::TYPE => {
                let e: CertificateIssued = event.decode()?;
                let course = self.course_title(e.course_id).await?;
                (
                    e.user_id,
                    Message::CertificateIssued {
                        course,
                        code: e.code,
                    },
                )
            }
            ExamPassed::TYPE => {
                let e: ExamPassed = event.decode()?;
                let course = self.course_title(e.course_id).await?;
                (
                    e.user_id,
                    Message::ExamPassed {
                        course,
                        score_percent: e.score_percent,
                    },
                )
            }
            PaymentSucceeded::TYPE => {
                let e: PaymentSucceeded = event.decode()?;
                (
                    e.user_id,
                    Message::PaymentSucceeded {
                        plan: e.plan,
                        period: e.period,
                        amount_tiyin: e.amount_tiyin,
                    },
                )
            }
            PaymentRefunded::TYPE => {
                let e: PaymentRefunded = event.decode()?;
                (
                    e.user_id,
                    Message::PaymentRefunded {
                        amount_tiyin: e.amount_tiyin,
                    },
                )
            }
            ThreadReplied::TYPE => {
                let e: ThreadReplied = event.decode()?;
                let replier = self
                    .accounts
                    .profile(e.replier_id)
                    .await?
                    .map(|p| p.display_name);
                let thread = self.community.thread_title(e.thread_id).await?;
                (
                    e.thread_author_id,
                    Message::ForumReply {
                        thread_id: e.thread_id,
                        replier,
                        thread,
                    },
                )
            }
            AssignmentCreated::TYPE => {
                let e: AssignmentCreated = event.decode()?;
                (
                    e.user_id,
                    Message::ClassAssignment {
                        class_id: e.class_id,
                        class: e.class_name,
                        title: e.title,
                        due_at: e.due_at,
                    },
                )
            }
            AnnouncementPosted::TYPE => {
                let e: AnnouncementPosted = event.decode()?;
                (
                    e.user_id,
                    Message::ClassAnnouncement {
                        class_id: e.class_id,
                        class: e.class_name,
                    },
                )
            }
            DeadlineSoon::TYPE => {
                let e: DeadlineSoon = event.decode()?;
                (
                    e.user_id,
                    Message::ClassDeadline {
                        class_id: e.class_id,
                        class: e.class_name,
                        title: e.title,
                        due_at: e.due_at,
                    },
                )
            }
            ReminderDue::TYPE => {
                let e: ReminderDue = event.decode()?;
                let message = Message::LiveStarting {
                    lecture: e.lecture_id,
                    title: e.title,
                };
                (e.user_id, message)
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }

    async fn apply(&self, event: &EventEnvelope) -> anyhow::Result<()> {
        let Some((user, message)) = self.message(event).await? else {
            return Ok(());
        };
        // The profile is created by `GET /me`; a user who never called it still gets the in-app
        // notification, only without e-mail.
        let profile = self.accounts.profile(user).await?;
        let kind = message.kind();
        let (title, body) = (message.title(), message.body());
        let link = message.link();

        let mut tx = self.db.pool.begin().await?;
        if !claim(&mut tx, SCHEMA, self.name(), event.id).await? {
            return Ok(());
        }
        let inserted = sqlx::query_scalar!(
            r#"
            INSERT INTO notifications.notifications
                (id, user_id, kind, title, body, title_text, body_text, source_event_id, link)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (source_event_id, user_id) DO NOTHING
            RETURNING id
            "#,
            Uuid::now_v7(),
            user,
            kind.as_str(),
            title.render(Locale::Uz),
            body.render(Locale::Uz),
            serde_json::to_value(title.to_stored())?,
            serde_json::to_value(body.to_stored())?,
            event.id,
            link
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(notification_id) = inserted
            && let Some(profile) = &profile
            && profile.status != AccountStatus::Blocked
            && let Some(to) = profile.email.as_deref().filter(|a| a.contains('@'))
            && wants_email(&mut tx, user, kind).await?
        {
            // Written now, in the language the recipient chose (their profile's).
            let locale = profile.locale;
            sqlx::query!(
                r#"
                INSERT INTO notifications.emails
                    (id, user_id, notification_id, to_address, subject, body, locale)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
                Uuid::now_v7(),
                user,
                notification_id,
                to,
                title.render(locale),
                email_body(&profile.display_name, &body, &self.public_web_url, locale),
                locale.as_str()
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

impl EventHandler for NotifyConsumer {
    fn name(&self) -> &'static str {
        "notifications.events"
    }

    fn event_types(&self) -> &'static [&'static str] {
        &[
            UserRegistered::TYPE,
            CertificateIssued::TYPE,
            ExamPassed::TYPE,
            PaymentSucceeded::TYPE,
            PaymentRefunded::TYPE,
            ThreadReplied::TYPE,
            AssignmentCreated::TYPE,
            AnnouncementPosted::TYPE,
            DeadlineSoon::TYPE,
            ReminderDue::TYPE,
        ]
    }

    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.apply(event))
    }
}

/// Attempts after which a transiently failing e-mail is given up.
pub const MAX_EMAIL_ATTEMPTS: i32 = 8;
/// How long a leased e-mail stays invisible to other senders.
const LEASE_SECS: f64 = 600.0;
/// Sent and failed e-mails are deleted after this many days.
const RETENTION_DAYS: i32 = 30;

/// Result of one sending pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SendStats {
    /// Sent.
    pub sent: usize,
    /// Will be retried.
    pub retried: usize,
    /// Given up.
    pub failed: usize,
}

/// Sends queued e-mail (the worker's `email-send` job). Delivery is at-least-once: a crash
/// between sending and recording sends the message again after the lease ends.
#[derive(Clone)]
pub struct EmailSender {
    pool: PgPool,
    mailer: Arc<dyn Mailer>,
}

impl std::fmt::Debug for EmailSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmailSender").finish_non_exhaustive()
    }
}

fn short_error(error: &str) -> String {
    error.chars().take(500).collect()
}

impl EmailSender {
    /// A sender over storage and a mail transport.
    pub fn new(db: PgNotifications, mailer: Arc<dyn Mailer>) -> Self {
        Self {
            pool: db.pool,
            mailer,
        }
    }

    /// Sends up to `limit` due e-mails.
    pub async fn send_due(&self, limit: i64) -> anyhow::Result<SendStats> {
        let due = sqlx::query!(
            r#"
            UPDATE notifications.emails AS e
            SET attempts = e.attempts + 1,
                next_attempt_at = now() + make_interval(secs => $2)
            WHERE e.id IN (
                SELECT id FROM notifications.emails
                WHERE sent_at IS NULL AND failed_at IS NULL AND next_attempt_at <= now()
                ORDER BY next_attempt_at
                LIMIT $1
                FOR UPDATE SKIP LOCKED)
            RETURNING e.id, e.to_address, e.subject, e.body, e.locale, e.attempts
            "#,
            limit,
            LEASE_SECS
        )
        .fetch_all(&self.pool)
        .await?;

        let mut stats = SendStats::default();
        for email in due {
            let locale: Locale = decode(&email.locale).unwrap_or_default();
            match self
                .mailer
                .send(&email.to_address, &email.subject, &email.body, locale)
                .await
            {
                Ok(()) => {
                    sqlx::query!(
                        "UPDATE notifications.emails SET sent_at = now(), last_error = NULL
                         WHERE id = $1",
                        email.id
                    )
                    .execute(&self.pool)
                    .await?;
                    stats.sent += 1;
                }
                Err(error) => {
                    let give_up = matches!(error, SendError::Permanent(_))
                        || email.attempts >= MAX_EMAIL_ATTEMPTS;
                    tracing::warn!(email = %email.id, attempts = email.attempts, give_up,
                        error = %error, "e-mail not sent");
                    let message = short_error(&error.to_string());
                    if give_up {
                        sqlx::query!(
                            "UPDATE notifications.emails SET failed_at = now(), last_error = $2
                             WHERE id = $1",
                            email.id,
                            message
                        )
                        .execute(&self.pool)
                        .await?;
                        stats.failed += 1;
                    } else {
                        let next = OffsetDateTime::now_utc() + backoff(email.attempts);
                        sqlx::query!(
                            "UPDATE notifications.emails SET next_attempt_at = $2, last_error = $3
                             WHERE id = $1",
                            email.id,
                            next,
                            message
                        )
                        .execute(&self.pool)
                        .await?;
                        stats.retried += 1;
                    }
                }
            }
        }
        Ok(stats)
    }

    /// Deletes sent and failed e-mails older than the retention period. Returns how many.
    pub async fn purge(&self) -> anyhow::Result<u64> {
        let result = sqlx::query!(
            r#"
            DELETE FROM notifications.emails
            WHERE (sent_at IS NOT NULL OR failed_at IS NOT NULL)
              AND created_at < now() - make_interval(days => $1)
            "#,
            RETENTION_DAYS
        )
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }
}
