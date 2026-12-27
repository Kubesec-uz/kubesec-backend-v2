//! Shared fixtures: the admin router over every module, accounts, orders, the audit log.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use accounts::identity::{
    Identity, IdentityAdmin, IdentityError, IdentitySession, LinkPurpose, NewIdentity, Role,
};
use admin::{AdminPorts, AdminSettings, AdminState, PgAdmin};
use axum::http::Method;
use billing::app::{RefundError, RefundGateway, RefundRequest};
use live::domain::LiveProviderKind;
use live::fake::FakeLiveProvider;
use live::provider::LiveProviders;
use live::providers::youtube::YoutubeAccount;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

pub const ADMIN_ROLE: &str = "kubesec-admin";

/// An identity provider in memory. `down` makes every call fail, `mail_down` only the links.
#[derive(Debug, Default)]
pub struct FakeIdentity {
    pub accounts: Mutex<HashMap<Uuid, (String, Vec<Role>)>>,
    pub links: Mutex<Vec<(Uuid, LinkPurpose)>>,
    pub ended: Mutex<Vec<Uuid>>,
    pub down: Mutex<bool>,
    pub mail_down: Mutex<bool>,
    /// The `locale` attribute of each account, as created or changed.
    pub locales: Mutex<HashMap<Uuid, accounts::domain::Locale>>,
    /// When an account was made; the epoch for those not named here.
    pub made: Mutex<HashMap<Uuid, time::OffsetDateTime>>,
    /// Accounts with a password.
    pub passwords: Mutex<Vec<Uuid>>,
    /// The next account is refused with this reason.
    pub refuse: Mutex<Option<String>>,
}

impl FakeIdentity {
    pub fn add(&self, id: Uuid, email: &str, roles: &[Role]) {
        let account = (email.to_owned(), roles.to_vec());
        self.accounts.lock().unwrap().insert(id, account);
    }

    pub fn roles(&self, id: Uuid) -> Vec<Role> {
        self.accounts.lock().unwrap()[&id].1.clone()
    }

    fn up(&self) -> Result<(), IdentityError> {
        if *self.down.lock().unwrap() {
            return Err(outage());
        }
        Ok(())
    }

    fn known(&self, id: Uuid) -> Result<(), IdentityError> {
        self.up()?;
        if self.accounts.lock().unwrap().contains_key(&id) {
            return Ok(());
        }
        Err(IdentityError::NotFound)
    }
}

fn outage() -> IdentityError {
    IdentityError::Unavailable(std::io::Error::other("down").into())
}

#[async_trait::async_trait]
impl IdentityAdmin for FakeIdentity {
    async fn create(&self, new: &NewIdentity) -> Result<Uuid, IdentityError> {
        if let Some(reason) = self.refuse.lock().unwrap().take() {
            return Err(IdentityError::Rejected(reason));
        }
        if self.find_by_email(&new.email).await?.is_some() {
            return Err(IdentityError::EmailTaken);
        }
        let id = Uuid::now_v7();
        self.add(id, &new.email, &[]);
        self.locales.lock().unwrap().insert(id, new.locale);
        Ok(id)
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<Uuid>, IdentityError> {
        self.up()?;
        let accounts = self.accounts.lock().unwrap();
        Ok(accounts
            .iter()
            .find(|(_, (e, _))| e == email)
            .map(|(id, _)| *id))
    }

    async fn has_credentials(&self, id: Uuid) -> Result<bool, IdentityError> {
        self.known(id)?;
        Ok(self.passwords.lock().unwrap().contains(&id))
    }

    async fn identity(&self, id: Uuid) -> Result<Identity, IdentityError> {
        self.known(id)?;
        let now = time::OffsetDateTime::UNIX_EPOCH;
        Ok(Identity {
            id,
            email_verified: true,
            enabled: true,
            two_factor: false,
            roles: self.roles(id),
            sessions: vec![IdentitySession {
                ip_address: Some("192.0.2.1".to_owned()),
                started_at: now,
                last_access_at: now,
                clients: vec!["kubesec-web".to_owned()],
            }],
            created_at: Some(self.made.lock().unwrap().get(&id).copied().unwrap_or(now)),
        })
    }

    async fn set_roles(&self, id: Uuid, roles: &[Role]) -> Result<(), IdentityError> {
        self.known(id)?;
        self.accounts.lock().unwrap().get_mut(&id).unwrap().1 = roles.to_vec();
        Ok(())
    }

    async fn end_sessions(&self, id: Uuid) -> Result<(), IdentityError> {
        self.known(id)?;
        self.ended.lock().unwrap().push(id);
        Ok(())
    }

    async fn send_link(&self, id: Uuid, purpose: LinkPurpose) -> Result<(), IdentityError> {
        self.known(id)?;
        if *self.mail_down.lock().unwrap() {
            return Err(outage());
        }
        self.links.lock().unwrap().push((id, purpose));
        Ok(())
    }

    async fn set_locale(
        &self,
        id: Uuid,
        locale: accounts::domain::Locale,
    ) -> Result<(), IdentityError> {
        self.known(id)?;
        self.locales.lock().unwrap().insert(id, locale);
        Ok(())
    }
}

/// A refund gateway that remembers the calls and answers with `next` once (default: success).
#[derive(Debug, Default)]
pub struct FakeRefunds {
    pub calls: Mutex<Vec<RefundRequest>>,
    pub next: Mutex<Option<RefundError>>,
}

#[async_trait::async_trait]
impl RefundGateway for FakeRefunds {
    async fn refund(&self, request: &RefundRequest) -> Result<(), RefundError> {
        self.calls.lock().unwrap().push(request.clone());
        match self.next.lock().unwrap().take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

pub struct Ctx {
    pub db: TestDb,
    pub issuer: TestIssuer,
    pub client: TestClient,
    pub admin: Uuid,
    pub identity: Arc<FakeIdentity>,
    pub refunds: Arc<FakeRefunds>,
    /// The BigBlueButton of the server; it has no YouTube.
    pub bbb: Arc<FakeLiveProvider>,
}

/// The admin router over every module on `pool`, with the issuer it trusts.
pub fn app(
    pool: &PgPool,
    identity: Option<Arc<dyn IdentityAdmin>>,
    refunds: Option<Arc<dyn RefundGateway>>,
) -> (TestIssuer, TestClient) {
    app_with_live(pool, identity, refunds, FakeLiveProvider::all(), None, None)
}

/// Lab administration for tests that do not use it: every call fails.
struct NoLabs;

#[async_trait::async_trait]
impl ::labs::app::LabsAdmin for NoLabs {
    async fn overview(&self) -> anyhow::Result<::labs::app::LabsOverview> {
        anyhow::bail!("labs are not part of this test")
    }
    async fn test_run(
        &self,
        _id: &str,
        _version: u32,
        _by: Uuid,
        _locale: platform::i18n::Locale,
    ) -> anyhow::Result<::labs::session::LabSession> {
        anyhow::bail!("labs are not part of this test")
    }
    async fn sessions(
        &self,
        _state: Option<::labs::session::SessionState>,
    ) -> anyhow::Result<Vec<::labs::app::AdminSessionItem>> {
        anyhow::bail!("labs are not part of this test")
    }
    async fn stop(
        &self,
        _session: Uuid,
        _locale: platform::i18n::Locale,
    ) -> anyhow::Result<Option<::labs::session::LabSession>> {
        anyhow::bail!("labs are not part of this test")
    }
    async fn settings(&self) -> anyhow::Result<::labs::app::LabSettings> {
        anyhow::bail!("labs are not part of this test")
    }
    async fn update_settings(
        &self,
        _settings: ::labs::app::LabSettings,
    ) -> anyhow::Result<::labs::app::LabSettings> {
        anyhow::bail!("labs are not part of this test")
    }
}

/// The admin router with the lab administration `labs` (W1's tests).
pub fn app_with_labs(
    pool: &PgPool,
    labs: Arc<dyn ::labs::app::LabsAdmin>,
) -> (TestIssuer, TestClient) {
    app_with_live(pool, None, None, FakeLiveProvider::all(), None, Some(labs))
}

fn app_with_live(
    pool: &PgPool,
    identity: Option<Arc<dyn IdentityAdmin>>,
    refunds: Option<Arc<dyn RefundGateway>>,
    providers: LiveProviders,
    youtube: Option<YoutubeAccount>,
    labs: Option<Arc<dyn ::labs::app::LabsAdmin>>,
) -> (TestIssuer, TestClient) {
    let state = admin_state(pool, identity, refunds, providers, labs).with_youtube(youtube);
    let issuer = TestIssuer::default();
    let (router, _) = admin::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    (issuer, client)
}

/// The state of the admin routes over every module on `pool`.
pub fn admin_state(
    pool: &PgPool,
    identity: Option<Arc<dyn IdentityAdmin>>,
    refunds: Option<Arc<dyn RefundGateway>>,
    providers: LiveProviders,
    labs: Option<Arc<dyn ::labs::app::LabsAdmin>>,
) -> AdminState {
    let accounts = accounts::PgAccounts::new(pool.clone());
    let catalog = catalog::PgCatalog::new(pool.clone());
    let learning = learning::PgLearning::new(pool.clone());
    let ports = AdminPorts {
        identity,
        accounts: Arc::new(accounts.clone()),
        profiles: Arc::new(accounts),
        billing: Arc::new(billing::PgBilling::new(pool.clone())),
        refunds,
        catalog: Arc::new(catalog.clone()),
        courses: Arc::new(catalog.clone()),
        course_editor: Arc::new(catalog.clone()),
        article_editor: Arc::new(catalog),
        learning: Arc::new(learning.clone()),
        verification: Arc::new(learning),
        assessment: Arc::new(assessment::PgAssessment::new(pool.clone())),
        assessment_editor: Arc::new(assessment::PgAssessment::new(pool.clone())),
        certificates: Arc::new(certificates::PgCertificates::new(pool.clone())),
        community: Arc::new(community::PgCommunity::new(pool.clone())),
        classroom: Arc::new(classroom::PgClassroom::new(pool.clone())),
        live: Arc::new(
            live::PgLive::new(pool.clone(), providers)
                .with_audit(Arc::new(PgAdmin::new(pool.clone()))),
        ),
        labs: labs.unwrap_or_else(|| Arc::new(NoLabs)),
    };
    let settings = AdminSettings::from_flags(None, true, false, true, false);
    AdminState::new(PgAdmin::new(pool.clone()), ports, settings)
        .with_lab_templates(Arc::new(labs::PgLabTemplates::new(pool.clone())))
        .with_invites(Arc::new(accounts::PgAccounts::new(pool.clone())))
}

pub async fn setup() -> Ctx {
    setup_with(LiveProviders::default(), |_| None).await
}

/// [`setup`] with the platform's YouTube channel, which `youtube` builds over the test database.
pub async fn setup_with_youtube(youtube: impl FnOnce(&PgPool) -> Option<YoutubeAccount>) -> Ctx {
    setup_with(LiveProviders::default(), youtube).await
}

/// [`setup`] on a server that also has `providers`, and the channel of [`setup_with_youtube`].
pub async fn setup_with(
    providers: LiveProviders,
    youtube: impl FnOnce(&PgPool) -> Option<YoutubeAccount>,
) -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &learning::MIGRATOR,
        &assessment::MIGRATOR,
        &billing::MIGRATOR,
        &certificates::MIGRATOR,
        &community::MIGRATOR,
        &classroom::MIGRATOR,
        &live::MIGRATOR,
        &labs::MIGRATOR,
        &admin::MIGRATOR,
    ])
    .await;
    let identity = Arc::new(FakeIdentity::default());
    let refunds = Arc::new(FakeRefunds::default());
    let bbb = Arc::new(FakeLiveProvider::new(LiveProviderKind::Bbb));
    let providers = providers.with(LiveProviderKind::Bbb, bbb.clone());
    let (issuer, client) = app_with_live(
        &db.pool,
        Some(identity.clone()),
        Some(refunds.clone()),
        providers,
        youtube(&db.pool),
        None,
    );
    let admin = Uuid::now_v7();
    Ctx {
        db,
        issuer,
        client,
        admin,
        identity,
        refunds,
        bbb,
    }
}

impl Ctx {
    pub fn token(&self) -> String {
        self.issuer.token(self.admin, &[ADMIN_ROLE])
    }

    pub async fn get(&self, uri: &str) -> TestResponse {
        self.client.get(uri, Some(&self.token())).await
    }

    pub async fn post(&self, uri: &str, body: Option<Value>) -> TestResponse {
        self.client
            .json(Method::POST, uri, Some(&self.token()), body)
            .await
    }

    pub async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.client
            .json(method, uri, Some(&self.token()), body)
            .await
    }
}

pub async fn profile(pool: &PgPool, name: &str, email: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name, email) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(name)
        .bind(email)
        .execute(pool)
        .await
        .unwrap();
    id
}

/// A paid order plus the subscription it creates.
pub async fn paid_order(pool: &PgPool, user: Uuid, plan: &str, amount: i64) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO billing.orders (id, user_id, plan, period, provider, amount_tiyin, status, \
         idempotency_key, paid_at) VALUES ($1, $2, $3, 'monthly', 'payme', $4, 'paid', $5, now())",
    )
    .bind(id)
    .bind(user)
    .bind(plan)
    .bind(amount)
    .bind(id.to_string())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO billing.payment_transactions (id, provider, provider_txn_id, order_id, \
         amount_tiyin, state, create_time, perform_time) \
         VALUES ($1, 'payme', $2, $3, $4, 'performed', now(), now())",
    )
    .bind(Uuid::now_v7())
    .bind(format!("payme-{id}"))
    .bind(id)
    .bind(amount)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO billing.subscriptions (user_id, plan, period, current_period_end, last_order_id) \
         VALUES ($1, $2, 'monthly', now() + interval '30 days', $3)",
    )
    .bind(user)
    .bind(plan)
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
    id
}

pub async fn cancelled_order(pool: &PgPool, user: Uuid) {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO billing.orders (id, user_id, plan, period, provider, amount_tiyin, status, \
         idempotency_key, cancelled_at) \
         VALUES ($1, $2, 'pro', 'yearly', 'click', 500, 'cancelled', $3, now())",
    )
    .bind(id)
    .bind(user)
    .bind(id.to_string())
    .execute(pool)
    .await
    .unwrap();
}

pub async fn audit_actions(pool: &PgPool) -> Vec<(String, String)> {
    sqlx::query_as::<_, (String, String)>("SELECT action, target FROM admin.audit_log ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// Action, target and outcome of every audit entry.
pub async fn audit_outcomes(pool: &PgPool) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT action, target, outcome FROM admin.audit_log ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}
