//! The terminal ticket route (step 13, W3; D-124, D-154): who gets a ticket, what Redis holds,
//! and the per-user rate limit.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::http::{Method, StatusCode};
use labs::keys::RedisKeys;
use labs::terminal::TicketClaims;
use labs::{TICKETS_PER_MINUTE, TerminalTickets};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use uuid::Uuid;

const ADMIN_ROLE: &str = "kubesec-admin";
const PUBLIC_URL: &str = "wss://terminal.kubesec.test";

/// Every caller is on the free plan (the ticket route does not ask).
struct Free;

#[async_trait::async_trait]
impl learning::app::Entitlements for Free {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<platform::vocab::Plan> {
        Ok(platform::vocab::Plan::Free)
    }
}

/// The token's claim decides (the identity provider is not part of these tests).
struct FromToken;

#[async_trait::async_trait]
impl learning::app::ConfirmedEmail for FromToken {
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool> {
        Ok(user.email_verified)
    }
}

/// The lab routes' state over the test database and Redis.
async fn lab_state(
    config: labs::app::LabsConfig,
    pool: &sqlx::PgPool,
    prefix: &str,
) -> labs::LabsState {
    labs::LabsState::new(
        config,
        pool.clone(),
        labs::LabsRedis {
            connection: platform::testing::redis().await,
            client: redis::Client::open(platform::testing::redis_url().await).unwrap(),
            prefix: prefix.to_owned(),
        },
        labs::LabsPorts {
            catalog: std::sync::Arc::new(catalog::PgCatalog::new(pool.clone())),
            learning: std::sync::Arc::new(learning::PgLearning::new(pool.clone())),
            entitlements: std::sync::Arc::new(Free),
            email: std::sync::Arc::new(FromToken),
        },
        "kubesec-admin",
    )
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    prefix: String,
}

async fn setup() -> Ctx {
    let db = test_db(&[&labs::MIGRATOR]).await;
    let prefix = format!("t{}", Uuid::now_v7().simple());
    let config = labs::app::LabsConfig {
        terminal_public_url: PUBLIC_URL.to_owned(),
        ..labs::app::LabsConfig::default()
    };
    let state = lab_state(config, &db.pool, &prefix)
        .await
        .with_terminal(TerminalTickets::new(
            db.pool.clone(),
            platform::testing::redis().await,
            &prefix,
        ));
    let issuer = TestIssuer::default();
    let (router, _) = labs::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, source, spec)
         VALUES ('netpol-default-deny', 1, 'published', 'k8s', 'Netpol', 'id: x', '{}')",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    Ctx {
        db,
        issuer,
        client,
        prefix,
    }
}

impl Ctx {
    async fn session(&self, user: Uuid, purpose: &str, state: &str) -> Uuid {
        let id = Uuid::now_v7();
        let ended = matches!(state, "expired" | "stopped" | "error");
        sqlx::query(
            "INSERT INTO labs.sessions (id, user_id, template_id, template_version, purpose, kind,
                                        state, ended_at)
             VALUES ($1, $2, 'netpol-default-deny', 1, $3, 'k8s', $4,
                     CASE WHEN $5 THEN now() END)",
        )
        .bind(id)
        .bind(user)
        .bind(purpose)
        .bind(state)
        .bind(ended)
        .execute(&self.db.pool)
        .await
        .unwrap();
        id
    }

    async fn ticket(&self, user: Uuid, roles: &[&str], session: Uuid) -> (StatusCode, String) {
        let token = self.issuer.token(user, roles);
        let response = self
            .client
            .json(
                Method::POST,
                &format!("/api/v1/labs/sessions/{session}/terminal"),
                Some(&token),
                None,
            )
            .await;
        let url = response.json["url"].as_str().unwrap_or_default().to_owned();
        (response.status, url)
    }

    /// A refused ticket request's status and problem code (D-165).
    async fn refusal(&self, user: Uuid, session: Uuid) -> (StatusCode, String) {
        let response = self
            .client
            .json(
                Method::POST,
                &format!("/api/v1/labs/sessions/{session}/terminal"),
                Some(&self.issuer.token(user, &["student"])),
                None,
            )
            .await;
        let code = response.json["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        (response.status, code)
    }

    async fn claims(&self, url: &str) -> Option<TicketClaims> {
        let ticket = url.split("ticket=").nth(1)?;
        let stored: Option<String> = redis::cmd("GET")
            .arg(RedisKeys::new(&self.prefix).terminal_ticket(ticket))
            .query_async(&mut platform::testing::redis().await)
            .await
            .unwrap();
        stored.map(|s| serde_json::from_str(&s).unwrap())
    }
}

#[tokio::test]
async fn the_owner_gets_a_single_use_ticket_of_32_random_bytes() {
    let ctx = setup().await;
    let learner = Uuid::now_v7();
    let session = ctx.session(learner, "playground", "ready").await;

    let (status, url) = ctx.ticket(learner, &["student"], session).await;
    assert_eq!(status, StatusCode::OK);
    let prefix = format!("{PUBLIC_URL}/terminal/v1/sessions/{session}?ticket=");
    let ticket = url.strip_prefix(&prefix).expect("the socket address");
    assert_eq!(ticket.len(), 64, "32 bytes in hex");
    assert!(ticket.bytes().all(|b| b.is_ascii_hexdigit()));

    let claims = ctx.claims(&url).await.expect("claims stored");
    assert_eq!(claims.session_id, session);
    assert_eq!(claims.user_id, learner);
    assert!(!claims.read_only);
    let left = claims.expires_at - time::OffsetDateTime::now_utc().unix_timestamp();
    assert!((55..=60).contains(&left), "{left} s left");

    let key = RedisKeys::new(&ctx.prefix).terminal_ticket(ticket);
    let ttl: i64 = redis::cmd("TTL")
        .arg(&key)
        .query_async(&mut platform::testing::redis().await)
        .await
        .unwrap();
    assert!((55..=60).contains(&ttl), "Redis keeps it {ttl} s");
    assert!(!key.contains(ticket), "only the hash is stored");

    let (_, again) = ctx.ticket(learner, &["student"], session).await;
    assert_ne!(again, url, "every ticket is new");
}

#[tokio::test]
async fn another_learner_sees_no_session_and_administrators_watch_read_only() {
    let ctx = setup().await;
    let learner = Uuid::now_v7();
    let session = ctx.session(learner, "playground", "checking").await;

    let (status, _) = ctx.ticket(Uuid::now_v7(), &["student"], session).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = ctx.ticket(learner, &["student"], Uuid::now_v7()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let admin = Uuid::now_v7();
    let (status, url) = ctx.ticket(admin, &[ADMIN_ROLE], session).await;
    assert_eq!(status, StatusCode::OK);
    let claims = ctx.claims(&url).await.unwrap();
    assert!(claims.read_only, "an administrator watches");
    assert_eq!(claims.user_id, admin);

    let own_test_run = ctx.session(admin, "test_run", "failed").await;
    let (status, url) = ctx.ticket(admin, &[ADMIN_ROLE], own_test_run).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !ctx.claims(&url).await.unwrap().read_only,
        "their own test run"
    );
}

#[tokio::test]
async fn only_usable_sessions_get_tickets() {
    let ctx = setup().await;
    let learner = Uuid::now_v7();
    for state in ["ready", "checking", "passed", "failed"] {
        let session = ctx.session(learner, "playground", state).await;
        assert_eq!(
            ctx.ticket(learner, &["student"], session).await.0,
            StatusCode::OK,
            "{state}"
        );
    }
    for state in ["queued", "provisioning", "expired", "stopped", "error"] {
        let session = ctx.session(learner, "playground", state).await;
        assert_eq!(
            ctx.refusal(learner, session).await,
            (StatusCode::CONFLICT, "lab-not-usable".to_owned()),
            "{state}"
        );
    }
    let anonymous = ctx
        .client
        .json(
            Method::POST,
            &format!("/api/v1/labs/sessions/{}/terminal", Uuid::now_v7()),
            None,
            None,
        )
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tickets_are_limited_per_user_and_minute() {
    let ctx = setup().await;
    let learner = Uuid::now_v7();
    let session = ctx.session(learner, "playground", "ready").await;
    // A fixed window per minute: near the minute's end the window can roll over mid-test.
    let second = time::OffsetDateTime::now_utc().second();
    if second > 50 {
        tokio::time::sleep(std::time::Duration::from_secs(u64::from(61 - second))).await;
    }
    for n in 1..=TICKETS_PER_MINUTE {
        assert_eq!(
            ctx.ticket(learner, &["student"], session).await.0,
            StatusCode::OK,
            "ticket {n}"
        );
    }
    assert_eq!(
        ctx.refusal(learner, session).await,
        (
            StatusCode::TOO_MANY_REQUESTS,
            "lab-terminal-rate-limit".to_owned()
        )
    );

    let other = Uuid::now_v7();
    let theirs = ctx.session(other, "playground", "ready").await;
    assert_eq!(
        ctx.ticket(other, &["student"], theirs).await.0,
        StatusCode::OK,
        "per user"
    );
}
