//! Wiring: module state, routers and middleware.

use std::sync::Arc;

use axum::Router;
use platform::auth::Authenticator;
use platform::config::Config;
use platform::http::{
    HttpSettings, PostgresCheck, ReadinessCheck, RedisCheck, health_router, with_common_layers,
};
use sqlx::PgPool;
use utoipa_axum::router::OpenApiRouter;

/// Connections and settings shared by the modules.
#[derive(Clone)]
pub struct Deps {
    /// PostgreSQL pool (each module uses only its own schema).
    pub pool: PgPool,
    /// Redis connection.
    pub redis: redis::aio::ConnectionManager,
    /// Token verification.
    pub auth: Authenticator,
    /// Shared settings.
    pub config: Config,
    /// Keycloak Admin API settings; `None` turns user management off.
    pub keycloak: Option<accounts::identity::KeycloakConfig>,
    /// Payment provider settings.
    pub billing: billing::config::BillingConfig,
    /// Where live lessons are broadcast.
    pub live: live::provider::LiveProviders,
    /// Lab settings and their defaults.
    pub labs: labs::app::LabsConfig,
    /// Support address shown on the admin settings page (`KUBESEC_SUPPORT_EMAIL`).
    pub support_email: Option<String>,
    /// Whether the worker has SMTP settings (shown on the admin settings page).
    pub smtp_configured: bool,
    /// Since when sign-up is by invitation ([`start_invite_only`]); `None`: the closed beta is off.
    pub invite_only_since: Option<time::OffsetDateTime>,
    /// What the web app shows to vouch for a visitor's address (`KUBESEC_WEB_SECRET`).
    pub web_secret: Option<secrecy::SecretString>,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deps").finish_non_exhaustive()
    }
}

/// Every module's OpenAPI paths and schemas (no state needed).
pub fn module_docs() -> Vec<utoipa::openapi::OpenApi> {
    vec![
        accounts::router().split_for_parts().1,
        accounts::sign_up_router().split_for_parts().1,
        catalog::router().split_for_parts().1,
        catalog::pages_router().split_for_parts().1,
        catalog::docs_router().split_for_parts().1,
        catalog::visual_router().split_for_parts().1,
        learning::router().split_for_parts().1,
        assessment::router().split_for_parts().1,
        gamification::router().split_for_parts().1,
        certificates::router().split_for_parts().1,
        billing::router().split_for_parts().1,
        notifications::router().split_for_parts().1,
        community::router().split_for_parts().1,
        classroom::router().split_for_parts().1,
        live::router().split_for_parts().1,
        labs::api_doc(),
        ctf::router().split_for_parts().1,
        feedback::router().split_for_parts().1,
        admin::router().split_for_parts().1,
    ]
}

/// Every module's router with its state.
fn module_routes(deps: &Deps) -> anyhow::Result<OpenApiRouter> {
    let accounts_db = accounts::PgAccounts::new(deps.pool.clone());
    let catalog_db =
        catalog::PgCatalog::new(deps.pool.clone()).with_visual_labs(visual_labs(deps)?);
    let learning_db = learning::PgLearning::new(deps.pool.clone());
    let certificates_db = certificates::PgCertificates::new(deps.pool.clone());
    let billing_db = billing::PgBilling::new(deps.pool.clone());
    let entitlements = Arc::new(crate::ports::BillingEntitlements(Arc::new(
        billing_db.clone(),
    )));
    let verification = accounts::EmailVerification::new(accounts_db.clone(), identity(deps)?);
    let learning_state = learning::LearningState::new(
        learning_db.clone(),
        Arc::new(catalog_db.clone()),
        entitlements.clone(),
        Arc::new(certificates_db.clone()),
        Arc::new(crate::ports::AccountsConfirmedEmail(verification.clone())),
    )
    .with_reader(Arc::new(content(deps)?));
    let gamification_db = gamification::PgGamification::new(deps.pool.clone());
    let classroom_db = classroom::PgClassroom::new(deps.pool.clone());
    let assessment_state = assessment::AssessmentState::new(
        assessment::PgAssessment::new(deps.pool.clone()),
        Arc::new(catalog_db.clone()),
        Arc::new(learning_db.clone()),
        Arc::new(learning_db.clone()),
        entitlements,
        Arc::new(gamification_db.clone()),
    );
    let gamification_state = gamification::GamificationState::new(
        gamification_db,
        gamification::Leaderboard::new(deps.redis.clone(), deps.config.redis_prefix.clone()),
        Arc::new(accounts_db.clone()),
        Arc::new(learning_db),
    );
    let pdf_store: Option<Arc<dyn certificates::app::PdfStore>> = match &deps.config.s3 {
        Some(s3) => Some(Arc::new(certificates::S3PdfStore::new(s3)?)),
        None => None,
    };
    let certificates_state = certificates::CertificatesState::new(
        certificates_db,
        pdf_store,
        deps.config.public_web_url.clone(),
    );
    Ok(OpenApiRouter::new()
        .merge(accounts::router().with_state(accounts::AccountsState::new(
            accounts_db.clone(),
            verification,
        )))
        .merge(accounts::sign_up_router().with_state(sign_up_state(deps)?))
        .merge(catalog::router().with_state(catalog::CatalogState::new(catalog_db)))
        .merge(catalog::pages_router().with_state(pages(deps)?))
        .merge(catalog::docs_router().with_state(content(deps)?))
        .merge(catalog::visual_router().with_state(visuals(deps)?))
        .merge(learning::router().with_state(learning_state))
        .merge(assessment::router().with_state(assessment_state))
        .merge(gamification::router().with_state(gamification_state))
        .merge(certificates::router().with_state(certificates_state))
        .merge(
            billing_routes(&deps.billing)
                .with_state(billing::BillingState::new(billing_db, deps.billing.clone())),
        )
        .merge(
            notifications::router().with_state(notifications::NotificationsState::new(
                notifications::PgNotifications::new(deps.pool.clone()),
            )),
        )
        .merge(
            community::router().with_state(community::CommunityState::new(
                community::PgCommunity::new(deps.pool.clone()),
                Arc::new(accounts_db.clone()),
                Arc::new(catalog::PgCatalog::new(deps.pool.clone())),
            )),
        )
        .merge(classroom::router().with_state(classroom_state(deps)))
        .merge(
            labs::router().with_state(
                labs_state(deps)?
                    .with_checks(
                        deps.pool.clone(),
                        deps.redis.clone(),
                        &deps.config.redis_prefix,
                    )
                    .with_terminal(labs::TerminalTickets::new(
                        deps.pool.clone(),
                        deps.redis.clone(),
                        &deps.config.redis_prefix,
                    )),
            ),
        )
        .merge(live::router().with_state(live_state(
            deps,
            Arc::new(accounts_db),
            Arc::new(classroom_db),
        )?))
        .merge(ctf::router().with_state(ctf_state(deps)?))
        .merge(feedback::router().with_state(feedback_state(deps)?))
        .merge(admin::router().with_state(admin_state(deps)?)))
}

/// Lessons and docs (step 21): their revisions, the docs routes and search, and what a block
/// may point at: lab templates, recordings of live lessons, and the hosts of
/// `KUBESEC_CONTENT_VIDEO_HOSTS` for a video by address, and the visual lessons of a `visual`
/// block.
pub fn content(deps: &Deps) -> anyhow::Result<catalog::Content> {
    let hosts = platform::config::var("KUBESEC_CONTENT_VIDEO_HOSTS")?;
    let links = crate::ports::ContentLinks {
        labs: Arc::new(labs::PgLabTemplates::new(deps.pool.clone())),
        live: Arc::new(live::PgLive::new(deps.pool.clone(), deps.live.clone())),
    };
    Ok(catalog::Content::new(
        deps.pool.clone(),
        deps.redis.clone(),
        deps.config.redis_prefix.clone(),
    )
    .with_refs(Arc::new(links))
    .with_visuals(Arc::new(catalog::Visuals::new(deps.pool.clone())))
    .with_video_hosts(catalog::Content::video_hosts_from(hosts.as_deref())))
}

/// The editable pages (step 20): their cache in Redis and, with object storage configured, their
/// images in the bucket (without it uploads answer 503 and the rest works).
fn pages(deps: &Deps) -> anyhow::Result<catalog::Pages> {
    let store = match &deps.config.s3 {
        Some(s3) => Some(Arc::new(platform::objects::S3ObjectStore::new(s3)?)
            as Arc<dyn platform::objects::ObjectStore>),
        None => None,
    };
    Ok(catalog::Pages::new(
        deps.pool.clone(),
        deps.redis.clone(),
        deps.config.redis_prefix.clone(),
        store,
    ))
}

/// The lab templates as the catalog sees them: the lab a visual lesson offers (step 21).
fn visual_labs(deps: &Deps) -> anyhow::Result<Arc<dyn catalog::app::visual::VisualLabs>> {
    Ok(Arc::new(crate::ports::LabsForVisuals(Arc::new(
        labs_state(deps)?,
    ))))
}

/// Visual lessons (step 21): the public route and the admin module's editor.
fn visuals(deps: &Deps) -> anyhow::Result<catalog::Visuals> {
    Ok(catalog::Visuals::new(deps.pool.clone()).with_labs(Some(visual_labs(deps)?)))
}

/// Labs: sessions, limits and their event streams over the catalog, enrolments, plans and the
/// e-mail confirmation (step 13). The admin routes use the same state as `LabsAdmin`.
/// The classes, over the catalog, learning, assessment and labs (their ports).
fn classroom_state(deps: &Deps) -> classroom::ClassroomState {
    let pool = &deps.pool;
    let lab_work: Arc<dyn labs::app::LabWork> = Arc::new(labs::PgLabWork::new(pool.clone()));
    let work = crate::ports::ClassroomCompletions {
        learning: Arc::new(learning::PgLearning::new(pool.clone())),
        assessment: Arc::new(assessment::PgAssessment::new(pool.clone())),
        labs: Arc::clone(&lab_work),
    };
    classroom::ClassroomState::new(
        classroom::PgClassroom::new(pool.clone()),
        Arc::new(accounts::PgAccounts::new(pool.clone())),
        Arc::new(crate::ports::ClassroomCourses {
            catalog: Arc::new(catalog::PgCatalog::new(pool.clone())),
            labs: lab_work,
        }),
        Arc::new(work.clone()),
        Arc::new(work),
        deps.redis.clone(),
        classroom::ClassroomSettings {
            public_web_url: deps.config.public_web_url.clone(),
            redis_prefix: deps.config.redis_prefix.clone(),
            admin_role: deps.auth.admin_role().to_owned(),
        },
    )
}

fn labs_state(deps: &Deps) -> anyhow::Result<labs::LabsState> {
    let accounts = accounts::PgAccounts::new(deps.pool.clone());
    let billing = billing::PgBilling::new(deps.pool.clone());
    Ok(labs::LabsState::new(
        deps.labs.clone(),
        deps.pool.clone(),
        labs::LabsRedis::open(
            &deps.config.redis_url,
            deps.redis.clone(),
            deps.config.redis_prefix.clone(),
        )?,
        labs::LabsPorts {
            catalog: Arc::new(catalog::PgCatalog::new(deps.pool.clone())),
            learning: Arc::new(learning::PgLearning::new(deps.pool.clone())),
            entitlements: Arc::new(crate::ports::BillingEntitlements(Arc::new(billing))),
            email: Arc::new(crate::ports::AccountsConfirmedEmail(
                accounts::EmailVerification::new(accounts, identity(deps)?),
            )),
        },
        deps.auth.admin_role(),
    ))
}

/// CTF (step 20): challenges, events and their boards. Flags need `KUBESEC_CTF_FLAG_KEY` (without
/// it the routes that touch a flag answer 503 `ctf-off`), regex flags `KUBESEC_SEALER_KEY`,
/// attachments the object storage, and instance challenges go through the labs module, with its
/// plan check, quotas and limits. The admin routes use the same state as `CtfAdmin`.
fn ctf_state(deps: &Deps) -> anyhow::Result<ctf::CtfState> {
    let accounts = accounts::PgAccounts::new(deps.pool.clone());
    let objects = match &deps.config.s3 {
        Some(s3) => Some(Arc::new(platform::objects::S3ObjectStore::new(s3)?)
            as Arc<dyn platform::objects::ObjectStore>),
        None => None,
    };
    Ok(ctf::CtfState::new(
        deps.pool.clone(),
        ctf::CtfRedis::open(
            &deps.config.redis_url,
            deps.redis.clone(),
            deps.config.redis_prefix.clone(),
        )?,
        ctf::FlagKeys::from_env()?,
        ctf::CtfPorts {
            profiles: Arc::new(accounts.clone()),
            classroom: Arc::new(classroom::PgClassroom::new(deps.pool.clone())),
            email: Arc::new(crate::ports::AccountsConfirmedEmail(
                accounts::EmailVerification::new(accounts, identity(deps)?),
            )),
            labs: Some(Arc::new(labs_state(deps)?)),
            objects,
            sealer: platform::sealer::from_env()?,
        },
    ))
}

/// Messages of the feedback button (step 22): their screenshots go to the bucket (without object
/// storage a message with one answers 503 and the rest works).
fn feedback(deps: &Deps) -> anyhow::Result<feedback::PgFeedback> {
    let store = match &deps.config.s3 {
        Some(s3) => Some(Arc::new(platform::objects::S3ObjectStore::new(s3)?)
            as Arc<dyn platform::objects::ObjectStore>),
        None => None,
    };
    Ok(feedback::PgFeedback::new(deps.pool.clone(), store))
}

fn feedback_state(deps: &Deps) -> anyhow::Result<feedback::FeedbackState> {
    feedback::FeedbackState::new(
        feedback(deps)?,
        feedback::FeedbackLimits::new(
            deps.redis.clone(),
            deps.config.redis_prefix.clone(),
            deps.web_secret.clone(),
        ),
        &deps.config.public_web_url,
    )
}

/// Shortest `KUBESEC_WEB_SECRET` that counts.
const WEB_SECRET_MIN: usize = 32;

/// `KUBESEC_WEB_SECRET`. A short value (or a placeholder) is as good as none: anybody could guess
/// it, and then name any address.
pub fn web_secret() -> anyhow::Result<Option<secrecy::SecretString>> {
    use secrecy::ExposeSecret as _;
    let secret = platform::config::optional_secret("KUBESEC_WEB_SECRET")?;
    if secret
        .as_ref()
        .is_some_and(|secret| secret.expose_secret().len() < WEB_SECRET_MIN)
    {
        tracing::warn!(
            "KUBESEC_WEB_SECRET is shorter than {WEB_SECRET_MIN} characters and is not used: \
             signed-out visitors share one limit"
        );
        return Ok(None);
    }
    Ok(secret)
}

/// Live lessons with their chat: a hub per instance over Redis (pub/sub, tickets, counts).
fn live_state(
    deps: &Deps,
    accounts: Arc<dyn accounts::app::AccountsQueries>,
    classroom: Arc<dyn classroom::app::ClassroomQueries>,
) -> anyhow::Result<live::LiveState> {
    let db = live::PgLive::new(deps.pool.clone(), deps.live.clone())
        .with_audit(Arc::new(admin::PgAdmin::new(deps.pool.clone())));
    let chat = live::ChatHub::open(
        &deps.config.redis_url,
        deps.redis.clone(),
        db.clone(),
        live::ChatSettings::from_env(&deps.config)?,
    )?;
    Ok(live::LiveState::new(db, accounts, classroom, chat))
}

/// The identity provider's administration API, when it is configured.
fn identity(deps: &Deps) -> anyhow::Result<Option<Arc<dyn accounts::identity::IdentityAdmin>>> {
    Ok(match &deps.keycloak {
        Some(config) => {
            let keycloak = accounts::identity::KeycloakAdmin::new(config.clone())?;
            Some(Arc::new(keycloak) as Arc<dyn accounts::identity::IdentityAdmin>)
        }
        None => None,
    })
}

/// Signing up with an invite code (the closed beta, D-289).
fn sign_up_state(deps: &Deps) -> anyhow::Result<accounts::SignUpState> {
    Ok(accounts::SignUpState::new(
        accounts::PgAccounts::new(deps.pool.clone()),
        identity(deps)?,
        Arc::new(admin::PgAdmin::new(deps.pool.clone())),
        accounts::SignUpLimits::new(
            deps.redis.clone(),
            deps.config.redis_prefix.clone(),
            deps.web_secret.clone(),
        ),
        deps.invite_only_since.is_some(),
    ))
}

/// Turns the closed beta on or off as `KUBESEC_BETA_INVITE_ONLY` says, when core-api starts to
/// serve. On, it needs the database: a server that cannot tell since when the beta runs does not
/// start. Off, a failure (migrations not run yet) is only logged.
pub async fn start_invite_only(deps: &mut Deps, on: bool) -> anyhow::Result<()> {
    match accounts::record_invite_only(&deps.pool, on).await {
        Ok(since) => {
            if let Some(since) = since {
                tracing::info!(%since, "closed beta: sign-up is by invitation only");
            }
            deps.invite_only_since = since;
            Ok(())
        }
        Err(error) if on => Err(error.context("closed beta: cannot record that it is on")),
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "closed beta: cannot record that it is off");
            Ok(())
        }
    }
}

/// Makes an invite code from the server's own shell (`core-api invite-code`, D-291); the audit
/// entry names no person.
pub async fn invite_code(
    pool: &PgPool,
    uses: i32,
    days: i32,
    note: &str,
) -> anyhow::Result<String> {
    let wanted = admin::CreateInviteCode {
        note: note.to_owned(),
        max_uses: uses,
        expires_in_days: days,
    };
    let (_, code) = admin::create_invite_code_as(
        &admin::PgAdmin::new(pool.clone()),
        &accounts::PgAccounts::new(pool.clone()),
        admin::bootstrap::SYSTEM_ACTOR,
        &wanted,
    )
    .await?;
    Ok(code)
}

/// The first administrator (admin module, D-116), over the Keycloak and accounts of the admin
/// routes.
pub fn bootstrap(deps: &Deps) -> anyhow::Result<admin::Bootstrap> {
    let accounts = accounts::PgAccounts::new(deps.pool.clone());
    Ok(admin::Bootstrap::new(
        deps.pool.clone(),
        Arc::new(accounts),
        identity(deps)?,
    ))
}

/// Attempts of [`bootstrap_admin`], 2 s apart at first, then up to a minute: about ten minutes in
/// all, for a Keycloak that starts after core-api.
const BOOTSTRAP_ATTEMPTS: u32 = 14;

/// Creates the first administrator in the background while core-api serves, trying again while
/// Keycloak or the database do not answer.
pub async fn bootstrap_admin(bootstrap: admin::Bootstrap, wanted: admin::BootstrapAdmin) {
    let mut delay = std::time::Duration::from_secs(2);
    for attempt in 1..=BOOTSTRAP_ATTEMPTS {
        match bootstrap.run(Some(&wanted)).await {
            Ok(_) => return,
            Err(error) => tracing::warn!(
                attempt,
                error = %format!("{error:#}"),
                "bootstrap administrator: attempt failed"
            ),
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(std::time::Duration::from_secs(60));
    }
    tracing::error!("bootstrap administrator: gave up; core-api tries again at its next start");
}

/// The admin module over the other modules' admin traits.
fn admin_state(deps: &Deps) -> anyhow::Result<admin::AdminState> {
    let pool = &deps.pool;
    let accounts = accounts::PgAccounts::new(pool.clone());
    let catalog = catalog::PgCatalog::new(pool.clone());
    let learning = learning::PgLearning::new(pool.clone());
    let assessment = assessment::PgAssessment::new(pool.clone());
    let identity = identity(deps)?;
    let ports = admin::AdminPorts {
        identity,
        accounts: Arc::new(accounts.clone()),
        profiles: Arc::new(accounts),
        billing: Arc::new(billing::PgBilling::new(pool.clone())),
        refunds: deps.billing.sandbox.then(|| {
            Arc::new(billing::app::SandboxRefunds) as Arc<dyn billing::app::RefundGateway>
        }),
        catalog: Arc::new(catalog.clone()),
        courses: Arc::new(catalog.clone()),
        course_editor: Arc::new(catalog.clone()),
        article_editor: Arc::new(catalog),
        learning: Arc::new(learning.clone()),
        verification: Arc::new(learning),
        assessment: Arc::new(assessment.clone()),
        assessment_editor: Arc::new(assessment),
        certificates: Arc::new(certificates::PgCertificates::new(pool.clone())),
        community: Arc::new(community::PgCommunity::new(pool.clone())),
        classroom: Arc::new(classroom::PgClassroom::new(pool.clone())),
        live: Arc::new(
            live::PgLive::new(pool.clone(), deps.live.clone())
                .with_classroom(Arc::new(classroom::PgClassroom::new(pool.clone())))
                .with_audit(Arc::new(admin::PgAdmin::new(pool.clone()))),
        ),
        labs: Arc::new(labs_state(deps)?),
    };
    let settings = admin::AdminSettings::from_flags(
        deps.support_email.clone(),
        deps.billing.enabled && deps.billing.payme.is_some(),
        deps.billing.enabled && deps.billing.click.is_some(),
        deps.smtp_configured,
        deps.config.s3.is_some(),
    )
    .with_invite_only(deps.invite_only_since.is_some());
    Ok(
        admin::AdminState::new(admin::PgAdmin::new(pool.clone()), ports, settings)
            .with_youtube(deps.live.youtube_account().cloned())
            .with_lab_templates(Arc::new(labs::PgLabTemplates::new(pool.clone())))
            .with_pages(Arc::new(pages(deps)?))
            .with_content(Arc::new(content(deps)?), Arc::new(content(deps)?))
            .with_teaching(
                Arc::new(classroom_state(deps)),
                Arc::new(accounts::PgTeacherProfiles::new(pool.clone())),
            )
            .with_ctf(Arc::new(ctf_state(deps)?))
            .with_upload_limit(admin::UploadLimit::new(
                deps.redis.clone(),
                deps.config.redis_prefix.clone(),
            ))
            .with_visuals(Arc::new(visuals(deps)?))
            .with_feedback(Arc::new(feedback(deps)?))
            .with_invites(Arc::new(accounts::PgAccounts::new(pool.clone()))),
    )
}

/// Imports the seed labs (`labs/*.yaml`) whose version is missing: as drafts, or, on the dev stack
/// (`KUBESEC_DEV_AUTOPUBLISH_LABS`, D-127), the `ready` ones as published (D-188). Existing rows are never changed. A
/// failure (such as migrations not run yet) is logged and core-api serves anyway.
pub async fn import_seed_labs(deps: &Deps) {
    match labs::import_seed_labs(&deps.pool, deps.labs.dev_autopublish_labs).await {
        Ok(inserted) => tracing::info!(inserted, "seed labs checked"),
        Err(error) => tracing::error!(error = %format!("{error:#}"), "seed labs: import failed"),
    }
}

/// Without billing, checkout and the provider webhooks are not routed: they answer 404 like any
/// unknown path (D-118).
fn billing_routes(config: &billing::config::BillingConfig) -> OpenApiRouter<billing::BillingState> {
    if config.enabled {
        billing::router()
    } else {
        billing::read_router()
    }
}

/// The token verifier plus what every authenticated request passes through: the profile is
/// created at the first request (during the closed beta, for those who may have one), blocked
/// accounts are rejected.
fn authenticator(deps: &Deps) -> anyhow::Result<Authenticator> {
    let accounts = accounts::PgAccounts::new(deps.pool.clone());
    let invite_only = match deps.invite_only_since {
        Some(since) => Some(accounts::InviteOnly::new(since, identity(deps)?)),
        None => None,
    };
    let gate = accounts::AccountGate::new(accounts, invite_only);
    Ok(deps.auth.clone().with_gate(Arc::new(gate)))
}

/// The complete HTTP application.
pub fn router(deps: &Deps) -> anyhow::Result<Router> {
    let (api, _doc) = module_routes(deps)?.split_for_parts();
    let checks: Vec<Arc<dyn ReadinessCheck>> = vec![
        Arc::new(PostgresCheck(deps.pool.clone())),
        Arc::new(RedisCheck(deps.redis.clone())),
    ];
    let app = Router::new()
        .merge(health_router(checks))
        .merge(api)
        .layer(platform::auth::layer(authenticator(deps)?));
    let settings = HttpSettings {
        cors_allowed_origins: deps.config.cors_allowed_origins.clone(),
        body_limits: vec![
            admin::MEDIA_BODY_LIMIT,
            admin::TEACH_MEDIA_BODY_LIMIT,
            admin::CTF_ATTACHMENT_BODY_LIMIT,
            feedback::FEEDBACK_BODY_LIMIT,
        ],
        ..HttpSettings::default()
    };
    Ok(with_common_layers(app, &settings))
}

/// Runs every module's migrations (each module has its own schema and migrations table).
pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    for (name, migrator) in migrators() {
        tracing::info!(module = name, "running migrations");
        migrator.run(pool).await?;
    }
    keep_migration_records(pool).await
}

/// Takes every right on the `_sqlx_migrations` tables from all roles but their owner. The default
/// privileges that give the services' roles their rights on new tables (kubesec-deploy
/// `postgres/roles.sh`, D-261) cover these too when sqlx creates them.
async fn keep_migration_records(pool: &PgPool) -> anyhow::Result<()> {
    let statements: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT format('REVOKE ALL ON %s FROM %I', c.oid::regclass, r.rolname)
         FROM pg_class c, aclexplode(c.relacl) a JOIN pg_roles r ON r.oid = a.grantee
         WHERE c.relname = '_sqlx_migrations' AND a.grantee <> c.relowner",
    )
    .fetch_all(pool)
    .await?;
    for statement in statements {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Module migrators in a stable order.
pub fn migrators() -> Vec<(&'static str, &'static sqlx::migrate::Migrator)> {
    vec![
        ("accounts", &accounts::MIGRATOR),
        ("catalog", &catalog::MIGRATOR),
        ("learning", &learning::MIGRATOR),
        ("assessment", &assessment::MIGRATOR),
        ("gamification", &gamification::MIGRATOR),
        ("certificates", &certificates::MIGRATOR),
        ("billing", &billing::MIGRATOR),
        ("community", &community::MIGRATOR),
        ("classroom", &classroom::MIGRATOR),
        ("live", &live::MIGRATOR),
        ("labs", &labs::MIGRATOR),
        ("ctf", &ctf::MIGRATOR),
        ("notifications", &notifications::MIGRATOR),
        ("feedback", &feedback::MIGRATOR),
        ("admin", &admin::MIGRATOR),
    ]
}

/// The actor of the audit entries the `content import` command writes: no user, the server
/// itself.
pub const IMPORT_ACTOR: uuid::Uuid = uuid::Uuid::nil();

/// `core-api content import <dir> [--dry-run]` (D-248): saves every file of the directory as a
/// draft working copy, in one transaction with an audit entry (`content.import`) per draft. A
/// dry run does the same and rolls back.
pub async fn import_content(
    deps: &Deps,
    dir: &std::path::Path,
    dry_run: bool,
) -> anyhow::Result<catalog::ImportReport> {
    anyhow::ensure!(dir.is_dir(), "{} is not a directory", dir.display());
    let content = content(deps)?;
    let mut tx = deps.pool.begin().await?;
    let report = content.import_dir(&mut tx, dir).await?;
    for line in &report.lines {
        if let Some(target) = &line.target {
            let details = serde_json::json!({
                "revision": line.revision,
                "file": line.file,
                "as": "command",
            });
            admin::audit_entry(&mut tx, IMPORT_ACTOR, "content.import", target, details).await?;
        }
    }
    if dry_run {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(report)
}

/// The report of an import, one line per file and a total.
pub fn import_summary(report: &catalog::ImportReport, dry_run: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for line in &report.lines {
        let _ = write!(out, "{:<13} {}", line.outcome.as_str(), line.file);
        if !line.detail.is_empty() {
            let _ = write!(out, "  ({})", line.detail);
        }
        out.push('\n');
    }
    let count = |outcome| report.count(outcome);
    let _ = writeln!(
        out,
        "{}created {}, updated {}, unchanged {}, edited-since {}, failed {}",
        if dry_run { "dry run: " } else { "" },
        count(catalog::ImportOutcome::Created),
        count(catalog::ImportOutcome::Updated),
        count(catalog::ImportOutcome::Unchanged),
        count(catalog::ImportOutcome::EditedSince),
        count(catalog::ImportOutcome::Failed),
    );
    out
}
