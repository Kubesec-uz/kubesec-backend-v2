//! Worker wiring: which schemas the relay polls, which handlers consume which events, and the
//! periodic jobs. The binary is in `main.rs`.
#![forbid(unsafe_code)]

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use futures::future::BoxFuture;
use platform::outbox::{EventHandler, Schema};
use sqlx::PgPool;

/// Connections the handlers and jobs use.
#[derive(Clone)]
pub struct Deps {
    /// PostgreSQL pool.
    pub pool: PgPool,
    /// Redis connection.
    pub redis: redis::aio::ConnectionManager,
    /// Public web origin for links in emails and certificates.
    pub public_web_url: String,
    /// Prefix of Redis keys.
    pub redis_prefix: String,
    /// Where certificate PDFs go; `None` disables PDF rendering (certificates are still issued).
    pub pdf_store: Option<Arc<dyn certificates::app::PdfStore>>,
    /// Mail transport; `None` leaves e-mail queued (notifications are still created).
    pub mailer: Option<Arc<dyn notifications::app::Mailer>>,
    /// The identity provider's administration API; `None`: no "confirm your e-mail" message after
    /// registration.
    pub identity: Option<Arc<dyn accounts::identity::IdentityAdmin>>,
    /// The video providers; none: no recording poll.
    pub live: live::provider::LiveProviders,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deps").finish_non_exhaustive()
    }
}

/// Schemas whose outbox the relay polls (every module that produces events).
pub fn producer_schemas() -> Vec<Schema> {
    vec![
        accounts::SCHEMA,
        learning::SCHEMA,
        assessment::SCHEMA,
        certificates::SCHEMA,
        billing::SCHEMA,
        community::SCHEMA,
    ]
}

fn leaderboard(deps: &Deps) -> gamification::Leaderboard {
    gamification::Leaderboard::new(deps.redis.clone(), deps.redis_prefix.clone())
}

/// The typst renderer, with its fonts loaded once per process.
static RENDERER: LazyLock<Arc<certificates::Renderer>> =
    LazyLock::new(|| Arc::new(certificates::Renderer::new()));

fn pdf_consumer(deps: &Deps) -> Option<certificates::PdfConsumer> {
    deps.pdf_store.as_ref().map(|store| {
        certificates::PdfConsumer::new(
            certificates::PgCertificates::new(deps.pool.clone()),
            Arc::clone(&RENDERER),
            Arc::clone(store),
            deps.public_web_url.clone(),
        )
    })
}

/// Event consumers.
pub fn handlers(deps: &Deps) -> anyhow::Result<Vec<Arc<dyn EventHandler>>> {
    let pool = &deps.pool;
    let mut handlers: Vec<Arc<dyn EventHandler>> = vec![
        Arc::new(gamification::PointsConsumer::new(
            gamification::PgGamification::new(pool.clone()),
            leaderboard(deps),
        )),
        Arc::new(certificates::IssueConsumer::new(
            certificates::PgCertificates::new(pool.clone()),
            Arc::new(catalog::PgCatalog::new(pool.clone())),
            Arc::new(learning::PgLearning::new(pool.clone())),
            Arc::new(assessment::PgAssessment::new(pool.clone())),
            Arc::new(accounts::PgAccounts::new(pool.clone())),
        )),
        Arc::new(notifications::NotifyConsumer::new(
            notifications::PgNotifications::new(pool.clone()),
            Arc::new(accounts::PgAccounts::new(pool.clone())),
            Arc::new(catalog::PgCatalog::new(pool.clone())),
            Arc::new(community::PgCommunity::new(pool.clone())),
            deps.public_web_url.clone(),
        )),
    ];
    match pdf_consumer(deps) {
        Some(consumer) => handlers.push(Arc::new(consumer)),
        None => tracing::warn!("object storage is not configured: certificate PDFs are off"),
    }
    if deps.identity.is_none() {
        tracing::warn!("the identity provider is not configured: no e-mail confirmation messages");
    }
    let accounts = accounts::PgAccounts::new(pool.clone());
    handlers.push(Arc::new(accounts::VerifyEmailConsumer::new(
        accounts.clone(),
        accounts::EmailVerification::new(accounts, deps.identity.clone()),
    )));
    Ok(handlers)
}

/// A job that runs every `every`.
pub struct Job {
    /// Name for logs.
    pub name: &'static str,
    /// Interval.
    pub every: Duration,
    /// One run.
    pub run: Arc<dyn Fn() -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync>,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("name", &self.name)
            .field("every", &self.every)
            .finish()
    }
}

/// Periodic jobs.
pub fn jobs(deps: &Deps) -> anyhow::Result<Vec<Job>> {
    let board = leaderboard(deps);
    let pool = deps.pool.clone();
    let mut jobs = vec![Job {
        name: "leaderboard-rebuild",
        every: Duration::from_secs(600),
        run: Arc::new(move || {
            let board = board.clone();
            let pool = pool.clone();
            Box::pin(async move { board.rebuild(&pool).await })
        }),
    }];
    let accounts = Arc::new(accounts::PgAccounts::new(deps.pool.clone()));
    let exporter = admin::Exporter::new(
        admin::PgAdmin::new(deps.pool.clone()),
        Arc::clone(&accounts) as Arc<dyn accounts::app::AccountsAdmin>,
        accounts,
        Arc::new(billing::PgBilling::new(deps.pool.clone())),
    );
    let purger = exporter.clone();
    jobs.push(Job {
        name: "admin-export",
        every: Duration::from_secs(5),
        run: Arc::new(move || {
            let exporter = exporter.clone();
            Box::pin(async move { exporter.run_due().await.map(|_| ()) })
        }),
    });
    jobs.push(Job {
        name: "admin-export-purge",
        every: Duration::from_secs(600),
        run: Arc::new(move || {
            let purger = purger.clone();
            Box::pin(async move { purger.purge().await.map(|_| ()) })
        }),
    });
    if let Some(consumer) = pdf_consumer(deps) {
        jobs.push(Job {
            name: "certificate-pdf-backfill",
            every: Duration::from_secs(300),
            run: Arc::new(move || {
                let consumer = consumer.clone();
                Box::pin(async move { consumer.render_missing(50).await.map(|_| ()) })
            }),
        });
    }
    if deps.live.available().next().is_some() {
        let poll =
            live::providers::recordings::RecordingPoll::new(deps.pool.clone(), deps.live.clone());
        jobs.push(Job {
            name: "live-recording-poll",
            every: Duration::from_secs(300),
            run: Arc::new(move || {
                let poll = poll.clone();
                Box::pin(async move { poll.run(50).await.map(|_| ()) })
            }),
        });
    }
    match &deps.mailer {
        Some(mailer) => {
            let sender = notifications::EmailSender::new(
                notifications::PgNotifications::new(deps.pool.clone()),
                Arc::clone(mailer),
            );
            let purger = sender.clone();
            jobs.push(Job {
                name: "email-send",
                every: Duration::from_secs(15),
                run: Arc::new(move || {
                    let sender = sender.clone();
                    Box::pin(async move { sender.send_due(50).await.map(|_| ()) })
                }),
            });
            jobs.push(Job {
                name: "email-purge",
                every: Duration::from_secs(3600),
                run: Arc::new(move || {
                    let purger = purger.clone();
                    Box::pin(async move { purger.purge().await.map(|_| ()) })
                }),
            });
        }
        None => tracing::warn!("SMTP is not configured: e-mails stay queued"),
    }
    Ok(jobs)
}
