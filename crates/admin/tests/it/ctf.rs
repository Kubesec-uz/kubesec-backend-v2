//! CTF (step 20, contract section 3) end to end: an administrator builds challenges and events
//! through the admin routes and learners play them through the ctf module's own, over one
//! database and Redis. Covered: who may call what, every flag kind, the limits, both scorings,
//! hints, first blood, the freeze, the event states, access by class and invite, teams,
//! disqualification, the audit trail, YAML, attachments and an instance challenge whose lab
//! session goes through the labs module (the orchestrator's part is in its own tests).
//! Every response body, audit row and outbox row of a test is searched for flags at its end.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use learning::app::{ConfirmedEmail, Entitlements};
use platform::auth::AuthUser;
use platform::error::ApiResult;
use platform::objects::MemoryObjectStore;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::common::{self, ADMIN_ROLE};

/// The plan every learner of a test has.
struct PlanOf(Mutex<Plan>);

#[async_trait::async_trait]
impl Entitlements for PlanOf {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(*self.0.lock().unwrap())
    }
}

/// The token's claim decides (the identity provider is not part of these tests).
struct FromToken;

#[async_trait::async_trait]
impl ConfirmedEmail for FromToken {
    async fn confirmed(&self, user: &AuthUser) -> ApiResult<bool> {
        Ok(user.email_verified)
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    router: axum::Router,
    admin: Uuid,
    prefix: String,
    redis: redis::aio::ConnectionManager,
    objects: Arc<MemoryObjectStore>,
    plan: Arc<PlanOf>,
    /// Everything the server answered, for the search at the end.
    seen: Mutex<Vec<String>>,
}

struct Options {
    keys: Option<ctf::FlagKeys>,
    sealer: bool,
    objects: bool,
    /// Another instance's: its database and the prefix of its Redis keys.
    beside: Option<(TestDb, String)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            keys: Some(flag_key(7).into()),
            sealer: true,
            objects: true,
            beside: None,
        }
    }
}

fn flag_key(byte: u8) -> ctf::FlagKey {
    ctf::FlagKey::new(&[byte; 32])
}

async fn setup() -> Ctx {
    setup_with(Options::default()).await
}

async fn fresh_db() -> TestDb {
    test_db(&[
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
        &ctf::MIGRATOR,
        &admin::MIGRATOR,
    ])
    .await
}

async fn setup_with(options: Options) -> Ctx {
    let (db, prefix) = match options.beside {
        Some(beside) => beside,
        None => (fresh_db().await, format!("t{}", Uuid::new_v4().simple())),
    };
    let pool = db.pool.clone();
    let redis = platform::testing::redis().await;
    let url = secrecy::SecretString::from(platform::testing::redis_url().await);
    let plan = Arc::new(PlanOf(Mutex::new(Plan::Pro)));
    let labs_state = labs::LabsState::new(
        labs::app::LabsConfig::default(),
        pool.clone(),
        labs::LabsRedis::open(&url, redis.clone(), prefix.clone()).unwrap(),
        labs::LabsPorts {
            catalog: Arc::new(catalog::PgCatalog::new(pool.clone())),
            learning: Arc::new(learning::PgLearning::new(pool.clone())),
            entitlements: plan.clone(),
            email: Arc::new(FromToken),
        },
        ADMIN_ROLE,
    );
    let objects = Arc::new(MemoryObjectStore::new());
    let sealer: Option<Arc<dyn platform::sealer::SecretSealer>> = options
        .sealer
        .then(|| Arc::new(platform::sealer::LocalSealer::new(&[9; 32]).unwrap()) as _);
    let ctf_state = ctf::CtfState::new(
        pool.clone(),
        ctf::CtfRedis::open(&url, redis.clone(), prefix.clone()).unwrap(),
        options.keys,
        ctf::CtfPorts {
            profiles: Arc::new(accounts::PgAccounts::new(pool.clone())),
            classroom: Arc::new(classroom::PgClassroom::new(pool.clone())),
            email: Arc::new(FromToken),
            labs: Some(Arc::new(labs_state)),
            objects: options.objects.then(|| objects.clone() as _),
            sealer,
        },
    );
    let admin_state = common::admin_state(
        &pool,
        None,
        None,
        live::provider::LiveProviders::default(),
        None,
    )
    .with_ctf(Arc::new(ctf_state.clone()))
    .with_upload_limit(admin::UploadLimit::new(redis.clone(), prefix.clone()));
    let issuer = TestIssuer::default();
    let (admin_router, _) = admin::router().with_state(admin_state).split_for_parts();
    let (ctf_router, _) = ctf::router().with_state(ctf_state).split_for_parts();
    let router = admin_router
        .merge(ctf_router)
        .layer(platform::auth::layer(issuer.authenticator()));
    Ctx {
        db,
        issuer,
        client: TestClient::new(router.clone()),
        router,
        admin: Uuid::now_v7(),
        prefix,
        redis,
        objects,
        plan,
        seen: Mutex::new(Vec::new()),
    }
}

fn at(offset: Duration) -> String {
    (OffsetDateTime::now_utc() + offset)
        .format(&Rfc3339)
        .unwrap()
}

fn text(body: &str) -> Value {
    json!([{"kind": "p", "content": [body]}])
}

fn static_challenge(slug: &str, flag: &str) -> Value {
    json!({
        "slug": slug, "kind": "static", "category": "web", "difficulty": "easy",
        "title": format!("[SARLAVHA {slug}]"), "description": text("[TAVSIF]"),
        "scoring": "static", "points": 100,
        "flag": {"kind": "static", "value": flag},
    })
}

/// `<key id>:<hash>`, both hex.
fn is_stored_hash(text: &str) -> bool {
    text.split_once(':').is_some_and(|(id, hash)| {
        (id.len(), hash.len()) == (8, 64)
            && id
                .bytes()
                .chain(hash.bytes())
                .all(|b| b.is_ascii_hexdigit())
    })
}

fn code(response: &TestResponse) -> &str {
    response.json["code"].as_str().unwrap_or_default()
}

impl Ctx {
    /// Another core-api over the same database and Redis, with its own flag keys.
    async fn beside(&self, keys: ctf::FlagKeys) -> Ctx {
        setup_with(Options {
            keys: Some(keys),
            beside: Some((self.db.clone(), self.prefix.clone())),
            ..Options::default()
        })
        .await
    }

    /// The same account, signed in here.
    fn signed_in(&self, who: &Player) -> Player {
        Player {
            id: who.id,
            token: self.issuer.token(who.id, &["student"]),
        }
    }

    fn note(&self, response: &TestResponse) {
        // The YAML export is the one answer with a keyed hash or a sealed pattern, by the
        // contract (3.10, D-232); the YAML test reads it for plain flags itself.
        if response.json.get("fileName").is_some() {
            return;
        }
        self.seen
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(&response.body).into_owned());
    }

    fn admin_token(&self) -> String {
        self.issuer.token(self.admin, &[ADMIN_ROLE])
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> TestResponse {
        let response = self.client.json(method, uri, token, body).await;
        self.note(&response);
        response
    }

    /// As the administrator.
    async fn adm(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        let uri = format!("/api/v1/admin/ctf{uri}");
        self.send(method, &uri, Some(&self.admin_token()), body)
            .await
    }

    /// As the administrator, expecting success.
    async fn ok(&self, method: Method, uri: &str, body: Option<Value>) -> Value {
        let response = self.adm(method.clone(), uri, body).await;
        assert!(
            response.status.is_success(),
            "{method} {uri}: {} {}",
            response.status,
            response.json
        );
        response.json
    }

    /// A learner with a profile, and their token.
    async fn learner(&self, name: &str) -> Player {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO accounts.profiles (id, display_name, email, profile_public) \
             VALUES ($1, $2, $3, true)",
        )
        .bind(id)
        .bind(name)
        .bind(format!("{}@example.test", id.simple()))
        .execute(&self.db.pool)
        .await
        .unwrap();
        Player {
            id,
            token: self.issuer.token(id, &["student"]),
        }
    }

    /// As a learner, on the ctf routes.
    async fn play(
        &self,
        who: &Player,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        let uri = format!("/api/v1/ctf{uri}");
        self.send(method, &uri, Some(&who.token), body).await
    }

    async fn submit(&self, who: &Player, event: &str, challenge: &str, flag: &str) -> TestResponse {
        self.play(
            who,
            Method::POST,
            &format!("/events/{event}/challenges/{challenge}/submit"),
            Some(json!({ "flag": flag })),
        )
        .await
    }

    async fn join(&self, who: &Player, event: &str) -> TestResponse {
        self.play(
            who,
            Method::POST,
            &format!("/events/{event}/join"),
            Some(json!({})),
        )
        .await
    }

    async fn board(&self, who: &Player, event: &str) -> Value {
        let response = self
            .play(
                who,
                Method::GET,
                &format!("/events/{event}/scoreboard"),
                None,
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.json);
        response.json
    }

    /// A published challenge; its id.
    async fn challenge(&self, body: Value) -> String {
        let made = self.ok(Method::POST, "/challenges", Some(body)).await;
        let id = made["id"].as_str().unwrap().to_owned();
        self.ok(
            Method::POST,
            &format!("/challenges/{id}/status"),
            Some(json!({"status": "published"})),
        )
        .await;
        id
    }

    /// A published event with `challenges` that started ten minutes ago and ends in an hour.
    async fn running(&self, slug: &str, extra: Value, challenges: &[&str]) -> String {
        let id = self.event(slug, extra, challenges).await;
        self.times(&id, Duration::minutes(-10), Duration::hours(1), None)
            .await;
        id
    }

    /// A published event with `challenges` that starts in an hour.
    async fn event(&self, slug: &str, extra: Value, challenges: &[&str]) -> String {
        let mut body = json!({
            "slug": slug, "title": format!("[MUSOBAQA {slug}]"),
            "startsAt": at(Duration::hours(1)), "endsAt": at(Duration::hours(2)),
            "access": "everyone", "mode": "solo",
        });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        let made = self.ok(Method::POST, "/events", Some(body)).await;
        let id = made["id"].as_str().unwrap().to_owned();
        self.ok(
            Method::PUT,
            &format!("/events/{id}/challenges"),
            Some(json!({ "challengeIds": challenges })),
        )
        .await;
        if made["access"] != "invite" {
            self.ok(Method::POST, &format!("/events/{id}/publish"), None)
                .await;
        }
        id
    }

    /// Moves an event in time (the routes refuse a start in the past, as they should).
    async fn times(&self, id: &str, start: Duration, end: Duration, freeze: Option<Duration>) {
        let now = OffsetDateTime::now_utc();
        sqlx::query(
            "UPDATE ctf.events SET starts_at = $2, ends_at = $3, freeze_at = $4 WHERE id = $1",
        )
        .bind(Uuid::parse_str(id).unwrap())
        .bind(now + start)
        .bind(now + end)
        .bind(freeze.map(|freeze| now + freeze))
        .execute(&self.db.pool)
        .await
        .unwrap();
    }

    /// Forgets the submission rate limits (a test cannot wait a minute).
    async fn forget_submit_limits(&self) {
        let mut redis = self.redis.clone();
        let keys: Vec<String> = redis::cmd("KEYS")
            .arg(format!("{}:ctf:rl:*", self.prefix))
            .query_async(&mut redis)
            .await
            .unwrap();
        for key in keys {
            let _: i64 = redis::cmd("DEL")
                .arg(key)
                .query_async(&mut redis)
                .await
                .unwrap();
        }
    }

    async fn count(&self, query: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()))
            .fetch_one(&self.db.pool)
            .await
            .unwrap()
    }

    async fn audit(&self) -> Vec<(String, String, Value)> {
        sqlx::query_as("SELECT action, target, details FROM admin.audit_log ORDER BY id")
            .fetch_all(&self.db.pool)
            .await
            .unwrap()
    }

    /// No response, audit row or outbox row has any of `secrets`, nor a stored flag hash or
    /// sealed pattern.
    async fn assert_nothing_leaked(&self, secrets: &[&str]) {
        let mut needles: Vec<String> = secrets.iter().map(|s| (*s).to_owned()).collect();
        let hashes: Vec<Option<String>> =
            sqlx::query_scalar("SELECT flag_hash FROM ctf.challenges")
                .fetch_all(&self.db.pool)
                .await
                .unwrap();
        needles.extend(hashes.into_iter().flatten());
        let sealed: Vec<Option<Vec<u8>>> =
            sqlx::query_scalar("SELECT flag_regex_sealed FROM ctf.challenges")
                .fetch_all(&self.db.pool)
                .await
                .unwrap();
        needles.extend(
            sealed
                .into_iter()
                .flatten()
                .map(|bytes| String::from_utf8(bytes).unwrap()),
        );
        needles.extend(
            sqlx::query_scalar::<_, String>("SELECT submitted_hash FROM ctf.submissions")
                .fetch_all(&self.db.pool)
                .await
                .unwrap(),
        );
        needles.extend(
            sqlx::query_scalar::<_, String>("SELECT flag_hash FROM ctf.dynamic_flags")
                .fetch_all(&self.db.pool)
                .await
                .unwrap(),
        );
        assert!(!needles.is_empty());
        let mut haystack = self.seen.lock().unwrap().clone();
        haystack.extend(
            sqlx::query_scalar::<_, String>(
                "SELECT action || target || details::text FROM admin.audit_log",
            )
            .fetch_all(&self.db.pool)
            .await
            .unwrap(),
        );
        haystack.extend(
            sqlx::query_scalar::<_, String>("SELECT row_to_json(o)::text FROM ctf.outbox o")
                .fetch_all(&self.db.pool)
                .await
                .unwrap(),
        );
        for text in &haystack {
            for needle in &needles {
                assert!(
                    !text.to_lowercase().contains(&needle.to_lowercase()),
                    "{needle:?} leaked in {text}"
                );
            }
        }
    }
}

struct Player {
    id: Uuid,
    token: String,
}

// --- who may call what ------------------------------------------------------------------------

#[tokio::test]
async fn only_an_administrator_reaches_the_admin_routes() {
    let ctx = setup().await;
    let challenge = ctx
        .challenge(static_challenge("perm", "KUBESEC{perm}"))
        .await;
    let event = ctx.event("perm-event", json!({}), &[&challenge]).await;
    let other = Uuid::now_v7();
    let routes: Vec<(Method, String)> = vec![
        (Method::GET, "/challenges".into()),
        (Method::POST, "/challenges".into()),
        (Method::GET, format!("/challenges/{challenge}")),
        (Method::PATCH, format!("/challenges/{challenge}")),
        (
            Method::PUT,
            format!("/challenges/{challenge}/translations/ru"),
        ),
        (Method::PUT, format!("/challenges/{challenge}/hints")),
        (
            Method::POST,
            format!("/challenges/{challenge}/attachments?name=a.txt"),
        ),
        (
            Method::DELETE,
            format!("/challenges/{challenge}/attachments/{other}"),
        ),
        (Method::POST, format!("/challenges/{challenge}/status")),
        (Method::GET, format!("/challenges/{challenge}/preview")),
        (Method::POST, "/challenges/import".into()),
        (Method::POST, "/challenges/import/validate".into()),
        (Method::GET, format!("/challenges/{challenge}/export")),
        (Method::GET, "/challenge-schema".into()),
        (Method::GET, "/events".into()),
        (Method::POST, "/events".into()),
        (Method::GET, format!("/events/{event}")),
        (Method::PATCH, format!("/events/{event}")),
        (Method::PUT, format!("/events/{event}/challenges")),
        (Method::POST, format!("/events/{event}/publish")),
        (Method::POST, format!("/events/{event}/unpublish")),
        (Method::POST, format!("/events/{event}/invite-code")),
        (Method::GET, format!("/events/{event}/monitor")),
        (Method::GET, format!("/events/{event}/scoreboard")),
        (Method::GET, format!("/events/{event}/submissions")),
        (
            Method::POST,
            format!("/events/{event}/challenges/{challenge}/hide"),
        ),
        (
            Method::POST,
            format!("/events/{event}/challenges/{challenge}/hints"),
        ),
        (Method::POST, format!("/events/{event}/extend")),
        (Method::POST, format!("/events/{event}/disqualify")),
        (Method::POST, format!("/events/{event}/reinstate")),
        (Method::POST, format!("/events/{event}/writeups")),
    ];
    let audited = ctx.audit().await.len();
    let user = Uuid::now_v7();
    let roles: [&[&str]; 4] = [
        &["student"],
        &["student", "staff", "teacher"],
        &["student", "staff", "moderator"],
        &["student", "staff", "content-editor"],
    ];
    for (method, path) in &routes {
        let uri = format!("/api/v1/admin/ctf{path}");
        let body = (*method != Method::GET && *method != Method::DELETE).then(|| json!({}));
        let anonymous = ctx.send(method.clone(), &uri, None, body.clone()).await;
        assert_eq!(
            anonymous.status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
        for role in roles {
            let token = ctx.issuer.token(user, role);
            let refused = ctx
                .send(method.clone(), &uri, Some(&token), body.clone())
                .await;
            assert_eq!(
                refused.status,
                StatusCode::FORBIDDEN,
                "{method} {path} as {role:?}"
            );
        }
    }
    assert_eq!(
        ctx.audit().await.len(),
        audited,
        "a refusal changes nothing"
    );
    // The same routes exist for the administrator: none answers 404 or 405 for the route itself.
    for (method, path) in &routes {
        if *method == Method::GET {
            let response = ctx.adm(method.clone(), path, None).await;
            assert_eq!(response.status, StatusCode::OK, "{method} {path}");
        }
    }
    ctx.assert_nothing_leaked(&["KUBESEC{perm}"]).await;
}

#[tokio::test]
async fn the_learner_routes_need_a_token_and_a_place_in_the_event() {
    let ctx = setup().await;
    let challenge = ctx.challenge(static_challenge("nj", "KUBESEC{nj}")).await;
    ctx.running("nj-event", json!({}), &[&challenge]).await;
    for (method, path) in [
        (Method::GET, "/events".to_owned()),
        (Method::GET, "/events/nj-event".to_owned()),
        (Method::POST, "/events/nj-event/join".to_owned()),
        (Method::POST, "/events/nj-event/teams".to_owned()),
        (Method::POST, "/events/nj-event/teams/join".to_owned()),
        (
            Method::GET,
            format!("/events/nj-event/challenges/{challenge}"),
        ),
        (
            Method::POST,
            format!("/events/nj-event/challenges/{challenge}/submit"),
        ),
        (
            Method::POST,
            format!("/events/nj-event/challenges/{challenge}/instance"),
        ),
        (Method::GET, "/events/nj-event/scoreboard".to_owned()),
        (Method::GET, "/events/nj-event/stream".to_owned()),
    ] {
        let uri = format!("/api/v1/ctf{path}");
        let response = ctx.send(method.clone(), &uri, None, None).await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }

    let outsider = ctx.learner("Chetdagi").await;
    let detail = ctx
        .play(&outsider, Method::GET, "/events/nj-event", None)
        .await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(detail.json["me"]["joined"], false);
    assert!(
        detail.json["challenges"].is_null(),
        "challenges are for participants"
    );
    let read = ctx
        .play(
            &outsider,
            Method::GET,
            &format!("/events/nj-event/challenges/{challenge}"),
            None,
        )
        .await;
    assert_eq!(
        (read.status, code(&read)),
        (StatusCode::FORBIDDEN, "ctf-not-joined")
    );
    let tried = ctx
        .submit(&outsider, "nj-event", &challenge, "KUBESEC{nj}")
        .await;
    assert_eq!(
        (tried.status, code(&tried)),
        (StatusCode::FORBIDDEN, "ctf-not-joined")
    );
    let instance = ctx
        .play(
            &outsider,
            Method::POST,
            &format!("/events/nj-event/challenges/{challenge}/instance"),
            None,
        )
        .await;
    assert_eq!(
        (instance.status, code(&instance)),
        (StatusCode::FORBIDDEN, "ctf-not-joined")
    );
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.submissions").await, 0);

    // An address that is not confirmed does not join an open event.
    let mut claims = ctx.issuer.claims(outsider.id, &["student"]);
    claims["email_verified"] = json!(false);
    let unconfirmed = Player {
        id: outsider.id,
        token: ctx.issuer.sign(&claims),
    };
    let refused = ctx.join(&unconfirmed, "nj-event").await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::FORBIDDEN, "email-unverified")
    );
    assert_eq!(ctx.join(&outsider, "nj-event").await.status, StatusCode::OK);
    ctx.assert_nothing_leaked(&["KUBESEC{nj}"]).await;
}

// --- flags ------------------------------------------------------------------------------------

#[tokio::test]
async fn each_flag_kind_is_checked_by_its_rules() {
    let ctx = setup().await;
    let mut loose_body = static_challenge("loose", "KUBESEC{Alpha}");
    loose_body["flag"]["caseSensitive"] = json!(false);
    let loose = ctx.challenge(loose_body).await;
    let mut strict_body = static_challenge("strict", "KUBESEC{Beta}");
    strict_body["flag"] = json!({"kind": "static", "value": "KUBESEC{Beta}",
                                 "caseSensitive": true, "trim": false});
    let strict = ctx.challenge(strict_body).await;
    let mut regex_body = static_challenge("pattern", "");
    regex_body["flag"] = json!({"kind": "regex", "value": "KUBESEC\\{[0-9]{4}-ok\\}",
                                "caseSensitive": true});
    let regex = ctx.challenge(regex_body).await;
    ctx.running("flags", json!({}), &[&loose, &strict, &regex])
        .await;
    let player = ctx.learner("Aziza").await;
    assert_eq!(ctx.join(&player, "flags").await.status, StatusCode::OK);

    let detail = ctx
        .ok(Method::GET, &format!("/challenges/{loose}"), None)
        .await;
    assert_eq!(detail["flagSet"], true);
    assert_eq!(detail["flagKind"], "static");
    assert!(detail.get("flag").is_none() && detail.get("flagHash").is_none());

    // Case-insensitive and trimmed.
    let wrong = ctx
        .submit(&player, "flags", &loose, "KUBESEC{Alpha!}")
        .await;
    assert_eq!(wrong.status, StatusCode::OK);
    assert_eq!(wrong.json, json!({"correct": false}));
    let right = ctx
        .submit(&player, "flags", &loose, "  kubesec{ALPHA} \n")
        .await;
    assert_eq!(
        right.json,
        json!({"correct": true, "pointsAwarded": 100, "firstBlood": true})
    );
    let again = ctx.submit(&player, "flags", &loose, "KUBESEC{Alpha}").await;
    assert_eq!(
        (again.status, code(&again)),
        (StatusCode::CONFLICT, "ctf-already-solved")
    );

    // Case-sensitive and not trimmed.
    for near in ["kubesec{beta}", " KUBESEC{Beta}", "KUBESEC{Beta} "] {
        let response = ctx.submit(&player, "flags", &strict, near).await;
        assert_eq!(response.json, json!({"correct": false}), "{near:?}");
    }
    let right = ctx.submit(&player, "flags", &strict, "KUBESEC{Beta}").await;
    assert_eq!(right.json["correct"], true);

    // A pattern matches the whole flag only.
    ctx.forget_submit_limits().await;
    for near in [
        "xKUBESEC{1234-ok}",
        "KUBESEC{1234-ok}x",
        "KUBESEC{12345-ok}",
        "kubesec{1234-ok}",
    ] {
        let response = ctx.submit(&player, "flags", &regex, near).await;
        assert_eq!(response.json, json!({"correct": false}), "{near:?}");
    }
    let right = ctx
        .submit(&player, "flags", &regex, " KUBESEC{0042-ok} ")
        .await;
    assert_eq!(right.json["correct"], true, "trimmed by default");

    // An empty or endless flag is refused before anything is stored.
    ctx.forget_submit_limits().await;
    let other = ctx.learner("Bobur").await;
    ctx.join(&other, "flags").await;
    for bad in [String::new(), "x".repeat(513)] {
        let response = ctx.submit(&other, "flags", &loose, &bad).await;
        assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    // What is stored: keyed hashes and lengths, never the text.
    let stored: Vec<(String, i32)> = sqlx::query_as(
        "SELECT submitted_hash, submitted_len FROM ctf.submissions ORDER BY id LIMIT 2",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(stored[0].1, 15);
    assert!(is_stored_hash(&stored[0].0));
    let pattern: Vec<u8> =
        sqlx::query_scalar("SELECT flag_regex_sealed FROM ctf.challenges WHERE slug = 'pattern'")
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert!(!String::from_utf8_lossy(&pattern).contains("KUBESEC"));
    let dump: String =
        sqlx::query_scalar("SELECT string_agg(row_to_json(c)::text, ' ') FROM ctf.challenges c")
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert!(!dump.contains("Alpha") && !dump.contains("Beta") && !dump.contains("-ok"));

    // The log an administrator reads has who, what and whether, not the hash.
    let log = ctx
        .ok(
            Method::GET,
            &format!("/events/{}/submissions", event_id(&ctx, "flags").await),
            None,
        )
        .await;
    let first = &log["items"][0];
    assert!(first.get("submittedHash").is_none() && first.get("hash").is_none());
    assert_eq!(first["correct"], true);
    ctx.assert_nothing_leaked(&[
        "KUBESEC{Alpha}",
        "KUBESEC{Beta}",
        "[0-9]{4}-ok",
        "KUBESEC{0042-ok}",
    ])
    .await;
}

async fn event_id(ctx: &Ctx, slug: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM ctf.events WHERE slug = $1")
        .bind(slug)
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn flags_need_their_keys() {
    let ctx = setup_with(Options {
        sealer: false,
        ..Options::default()
    })
    .await;
    let mut regex = static_challenge("no-sealer", "");
    regex["flag"] = json!({"kind": "regex", "value": "KUBESEC\\{x+\\}"});
    let refused = ctx.adm(Method::POST, "/challenges", Some(regex)).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.json
    );
    // A dynamic flag belongs to an instance challenge.
    let mut dynamic = static_challenge("dyn-static", "");
    dynamic["flag"] = json!({"kind": "dynamic"});
    let refused = ctx.adm(Method::POST, "/challenges", Some(dynamic)).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    // A pattern that is not one, or one that is too costly to compile.
    let ctx = setup().await;
    for bad in ["KUBESEC{(", &"(a{1000}){1000}".repeat(3)] {
        let mut body = static_challenge("bad-pattern", "");
        body["flag"] = json!({"kind": "regex", "value": bad});
        let refused = ctx.adm(Method::POST, "/challenges", Some(body)).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    // A challenge without a flag is not published.
    let mut body = static_challenge("flagless", "");
    body.as_object_mut().unwrap().remove("flag");
    let made = ctx.ok(Method::POST, "/challenges", Some(body)).await;
    let refused = ctx
        .adm(
            Method::POST,
            &format!("/challenges/{}/status", made["id"].as_str().unwrap()),
            Some(json!({"status": "published"})),
        )
        .await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::UNPROCESSABLE_ENTITY, "ctf-flag-missing")
    );

    // Without the flag key nothing that touches a flag works, and nothing falls back to a
    // built-in key.
    let ctx = setup_with(Options {
        keys: None,
        ..Options::default()
    })
    .await;
    let refused = ctx
        .adm(
            Method::POST,
            "/challenges",
            Some(static_challenge("keyless", "KUBESEC{keyless}")),
        )
        .await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::SERVICE_UNAVAILABLE, "ctf-off")
    );
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.challenges").await, 0);
}

// --- limits -----------------------------------------------------------------------------------

#[tokio::test]
async fn tries_over_the_limit_are_not_evaluated() {
    let ctx = setup().await;
    let a = ctx
        .challenge(static_challenge("limit-a", "KUBESEC{a}"))
        .await;
    let b = ctx
        .challenge(static_challenge("limit-b", "KUBESEC{b}"))
        .await;
    let c = ctx
        .challenge(static_challenge("limit-c", "KUBESEC{c}"))
        .await;
    let event = ctx.running("limits", json!({}), &[&a, &b, &c]).await;
    let player = ctx.learner("Aziza").await;
    ctx.join(&player, "limits").await;

    // Five a minute for one challenge.
    for _ in 0..5 {
        let wrong = ctx.submit(&player, "limits", &a, "KUBESEC{no}").await;
        assert_eq!(wrong.json, json!({"correct": false}));
    }
    let limited = ctx.submit(&player, "limits", &a, "KUBESEC{a}").await;
    assert_eq!(
        (limited.status, code(&limited)),
        (StatusCode::TOO_MANY_REQUESTS, "rate-limited")
    );
    let wait: u64 = limited.headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait));
    assert_eq!(
        ctx.count("SELECT count(*) FROM ctf.submissions").await,
        5,
        "the right flag over the limit was not checked"
    );
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.solves").await, 0);

    // Ten a minute over all challenges.
    for _ in 0..5 {
        let wrong = ctx.submit(&player, "limits", &b, "KUBESEC{no}").await;
        assert_eq!(wrong.status, StatusCode::OK);
    }
    let limited = ctx.submit(&player, "limits", &c, "KUBESEC{c}").await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers.contains_key(header::RETRY_AFTER));
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.submissions").await, 10);
    // Another learner is not held back by this one.
    let other = ctx.learner("Bobur").await;
    ctx.join(&other, "limits").await;
    let right = ctx.submit(&other, "limits", &c, "KUBESEC{c}").await;
    assert_eq!(right.json["correct"], true);

    // Fifteen wrong flags in five minutes are an incident on the monitor (once).
    ctx.forget_submit_limits().await;
    for _ in 0..5 {
        ctx.submit(&player, "limits", &c, "KUBESEC{no}").await;
    }
    ctx.forget_submit_limits().await;
    ctx.submit(&player, "limits", &c, "KUBESEC{no}").await;
    let monitor = ctx
        .ok(Method::GET, &format!("/events/{event}/monitor"), None)
        .await;
    let incidents = monitor["incidents"].as_array().unwrap();
    assert_eq!(incidents.len(), 1, "{monitor}");
    assert_eq!(incidents[0]["kind"], "wrong_burst");
    assert_eq!(incidents[0]["userId"], json!(player.id));
    assert_eq!(monitor["participants"], 2);
    let row = monitor["challenges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(c))
        .unwrap();
    assert_eq!(
        (row["solves"].clone(), row["wrong"].clone()),
        (json!(1), json!(6))
    );
    assert_eq!(monitor["recentSubmissions"][0]["correct"], false);
    assert_eq!(monitor["recentSubmissions"][0]["user"], "Aziza");
    ctx.assert_nothing_leaked(&["KUBESEC{a}", "KUBESEC{b}", "KUBESEC{c}", "KUBESEC{no}"])
        .await;
}

fn retry_after(response: &TestResponse) -> u64 {
    assert_eq!(
        (response.status, code(response)),
        (StatusCode::TOO_MANY_REQUESTS, "rate-limited"),
        "{}",
        response.json
    );
    let seconds = response.headers[header::RETRY_AFTER].to_str().unwrap();
    seconds.parse().unwrap()
}

#[tokio::test]
async fn the_try_limits_are_the_accounts_in_every_session_and_in_a_team() {
    let ctx = setup().await;
    let mut ids = Vec::new();
    for slug in ["ses-a", "ses-b", "ses-c"] {
        ids.push(ctx.challenge(static_challenge(slug, "KUBESEC{ses}")).await);
    }
    let (a, b, c) = (&ids[0], &ids[1], &ids[2]);
    ctx.running(
        "sessions",
        json!({"mode": "teams", "maxTeamSize": 2}),
        &[a, b, c],
    )
    .await;
    // The same accounts signed in a second time, on another instance.
    let there = ctx.beside(flag_key(7).into()).await;
    let (one, mate) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    let one_there = there.signed_in(&one);
    for player in [&one, &mate] {
        ctx.join(player, "sessions").await;
    }
    let teams = "/events/sessions/teams";
    let made = ctx
        .play(
            &one,
            Method::POST,
            teams,
            Some(json!({"name": "Burgutlar"})),
        )
        .await;
    let join_code = made.json["me"]["team"]["joinCode"].clone();
    let joined = ctx
        .play(
            &mate,
            Method::POST,
            &format!("{teams}/join"),
            Some(json!({"code": join_code})),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.json);

    // Five for one challenge, wherever they come from.
    for n in 0..5 {
        let wrong = if n % 2 == 0 {
            ctx.submit(&one, "sessions", a, "KUBESEC{no}").await
        } else {
            there.submit(&one_there, "sessions", a, "KUBESEC{no}").await
        };
        assert_eq!(wrong.json, json!({"correct": false}));
    }
    let here = ctx.submit(&one, "sessions", a, "KUBESEC{ses}").await;
    assert!((1..=60).contains(&retry_after(&here)));
    let elsewhere = there
        .submit(&one_there, "sessions", a, "KUBESEC{ses}")
        .await;
    assert!((1..=60).contains(&retry_after(&elsewhere)));

    // Ten over all challenges.
    for n in 0..5 {
        let wrong = if n % 2 == 0 {
            there.submit(&one_there, "sessions", b, "KUBESEC{no}").await
        } else {
            ctx.submit(&one, "sessions", b, "KUBESEC{no}").await
        };
        assert_eq!(wrong.json, json!({"correct": false}));
    }
    let over = there
        .submit(&one_there, "sessions", c, "KUBESEC{ses}")
        .await;
    assert!((1..=60).contains(&retry_after(&over)));
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.submissions").await, 10);

    // The account is limited, not its team.
    let right = ctx.submit(&mate, "sessions", a, "KUBESEC{ses}").await;
    assert_eq!(right.json["correct"], true);
}

// --- rotation of the flag key (D-264) ----------------------------------------------------------

#[tokio::test]
async fn flags_and_codes_survive_a_rotation_of_the_key() {
    let ctx = setup().await;
    let named = ctx
        .challenge(static_challenge("rot-named", "KUBESEC{named}"))
        .await;
    let legacy = ctx
        .challenge(static_challenge("rot-legacy", "KUBESEC{legacy}"))
        .await;
    // As it was stored before a hash had its key's id.
    sqlx::query(
        "UPDATE ctf.challenges SET flag_hash = split_part(flag_hash, ':', 2) \
         WHERE slug = 'rot-legacy'",
    )
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    lab_template(&ctx, "rot-box", "published", true).await;
    let dynamic = ctx
        .challenge(instance_challenge("rot-dynamic", "rot-box"))
        .await;
    let all = [named.as_str(), legacy.as_str(), dynamic.as_str()];
    ctx.running("rotation", json!({}), &all).await;
    let invite = ctx
        .event("rot-invite", json!({"access": "invite"}), &[&named])
        .await;
    let shown = ctx
        .ok(Method::POST, &format!("/events/{invite}/invite-code"), None)
        .await;
    ctx.ok(Method::POST, &format!("/events/{invite}/publish"), None)
        .await;
    let (one, two) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    for player in [&one, &two] {
        ctx.join(player, "rotation").await;
        let started = ctx
            .play(
                player,
                Method::POST,
                &format!("/events/rotation/challenges/{dynamic}/instance"),
                None,
            )
            .await;
        assert_eq!(started.status, StatusCode::CREATED, "{}", started.json);
    }
    // The flag in the environment that was started before the rotation.
    let issued: String = sqlx::query_scalar(
        "SELECT d.seed->>'flag' FROM labs.session_seeds d \
         JOIN labs.sessions s ON s.id = d.session_id WHERE s.user_id = $1",
    )
    .bind(one.id)
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();

    // Without the earlier key nothing it made counts.
    let lost = ctx.beside(flag_key(8).into()).await;
    let one_lost = lost.signed_in(&one);
    for (challenge, flag) in [
        (&named, "KUBESEC{named}"),
        (&legacy, "KUBESEC{legacy}"),
        (&dynamic, &issued),
    ] {
        let wrong = lost.submit(&one_lost, "rotation", challenge, flag).await;
        assert_eq!(wrong.json, json!({"correct": false}), "{flag}");
    }
    let code_of = || Some(json!({"inviteCode": shown["inviteCode"]}));
    let refused = lost
        .play(
            &one_lost,
            Method::POST,
            "/events/rot-invite/join",
            code_of(),
        )
        .await;
    assert_eq!(code(&refused), "ctf-invite-wrong");

    // With it, everything does.
    let rotated = ctx
        .beside(ctf::FlagKeys::new(flag_key(8), vec![flag_key(7)]))
        .await;
    let (one, two) = (rotated.signed_in(&one), rotated.signed_in(&two));
    // Another learner's flag of before the rotation is wrong, and recorded as shared.
    let shared = rotated.submit(&two, "rotation", &dynamic, &issued).await;
    assert_eq!(shared.json, json!({"correct": false}));
    let owner: Uuid = sqlx::query_scalar(
        "SELECT other_user_id FROM ctf.incidents WHERE kind = 'shared_flag' AND user_id = $1",
    )
    .bind(two.id)
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(owner, one.id);
    for (challenge, flag) in [
        (&named, "KUBESEC{named}"),
        (&legacy, "KUBESEC{legacy}"),
        (&dynamic, &issued),
    ] {
        let right = rotated.submit(&one, "rotation", challenge, flag).await;
        assert_eq!(right.json["correct"], true, "{flag}: {}", right.json);
    }
    let joined = rotated
        .play(&one, Method::POST, "/events/rot-invite/join", code_of())
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.json);

    // New hashes name the new key.
    let new = rotated
        .challenge(static_challenge("rot-new", "KUBESEC{new}"))
        .await;
    let prefixes: Vec<String> = sqlx::query_scalar(
        "SELECT split_part(flag_hash, ':', 1) FROM ctf.challenges \
         WHERE id = ANY($1) ORDER BY slug",
    )
    .bind([&named, &new].map(|id| Uuid::parse_str(id).unwrap()))
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_ne!(prefixes[0], prefixes[1]);
    rotated
        .assert_nothing_leaked(&["KUBESEC{named}", "KUBESEC{legacy}", "KUBESEC{new}", &issued])
        .await;
}

// --- scoring ----------------------------------------------------------------------------------

#[tokio::test]
async fn static_and_dynamic_scoring_hints_and_first_blood() {
    let ctx = setup().await;
    let fixed = ctx
        .challenge(static_challenge("fixed", "KUBESEC{fixed}"))
        .await;
    let mut falling_body = static_challenge("falling", "KUBESEC{falling}");
    falling_body["scoring"] = json!("dynamic");
    falling_body["points"] = json!(500);
    falling_body["minPoints"] = json!(100);
    falling_body["decay"] = json!(2);
    let falling = ctx.challenge(falling_body).await;
    ctx.ok(
        Method::PUT,
        &format!("/challenges/{fixed}/hints"),
        Some(json!({"hints": [
            {"cost": 30, "body": "[MASLAHAT 1]", "bodyEn": "[HINT 1]"},
            {"cost": 0, "unlockAfterMinutes": 600, "body": "[MASLAHAT 2]"},
        ]})),
    )
    .await;
    let event = ctx.running("scores", json!({}), &[&fixed, &falling]).await;
    let (a, b, c) = (
        ctx.learner("Aziza").await,
        ctx.learner("Bobur").await,
        ctx.learner("Charos").await,
    );
    for player in [&a, &b, &c] {
        ctx.join(player, "scores").await;
    }

    // A hint is locked until taken; taking it costs once; a later one is not there yet.
    let detail = ctx
        .play(
            &a,
            Method::GET,
            &format!("/events/scores/challenges/{fixed}"),
            None,
        )
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.json);
    let hints = detail.json["hints"].as_array().unwrap();
    assert_eq!(hints.len(), 2);
    assert_eq!(hints[0]["locked"], true);
    assert!(hints[0].get("body").is_none_or(Value::is_null));
    assert!(hints[1]["availableAt"].is_string());
    let (cheap, late) = (
        hints[0]["id"].as_str().unwrap(),
        hints[1]["id"].as_str().unwrap(),
    );
    let unlock = format!("/events/scores/challenges/{fixed}/hints");
    let taken = ctx
        .play(&a, Method::POST, &format!("{unlock}/{cheap}/unlock"), None)
        .await;
    assert_eq!(
        taken.json,
        json!({"id": cheap, "cost": 30, "body": "[MASLAHAT 1]"})
    );
    let english = ctx
        .send(
            Method::POST,
            &format!("/api/v1/ctf{unlock}/{cheap}/unlock"),
            Some(&a.token),
            None,
        )
        .await;
    assert_eq!(english.status, StatusCode::OK, "taking it again is free");
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.hint_unlocks").await, 1);
    let early = ctx
        .play(&a, Method::POST, &format!("{unlock}/{late}/unlock"), None)
        .await;
    assert_eq!(
        (early.status, code(&early)),
        (StatusCode::CONFLICT, "ctf-hint-not-yet")
    );
    let detail = ctx
        .play(
            &a,
            Method::GET,
            &format!("/events/scores/challenges/{fixed}"),
            None,
        )
        .await;
    assert_eq!(detail.json["hints"][0]["locked"], false);
    assert_eq!(detail.json["hints"][0]["body"], "[MASLAHAT 1]");
    // Another learner's view of the same hint is still locked.
    let detail = ctx
        .play(
            &b,
            Method::GET,
            &format!("/events/scores/challenges/{fixed}"),
            None,
        )
        .await;
    assert_eq!(detail.json["hints"][0]["locked"], true);

    // Static: everyone gets the points; the first solver has the first blood.
    let first = ctx.submit(&a, "scores", &fixed, "KUBESEC{fixed}").await;
    assert_eq!(
        first.json,
        json!({"correct": true, "pointsAwarded": 100, "firstBlood": true})
    );
    let second = ctx.submit(&b, "scores", &fixed, "KUBESEC{fixed}").await;
    assert_eq!(
        second.json,
        json!({"correct": true, "pointsAwarded": 100, "firstBlood": false})
    );

    // Dynamic: 500 falling to 100 by the second solve after the first (decay 2).
    let first = ctx.submit(&b, "scores", &falling, "KUBESEC{falling}").await;
    assert_eq!(first.json["pointsAwarded"], 500);
    assert_eq!(first.json["firstBlood"], true);
    let board = ctx.board(&c, "scores").await;
    assert_eq!(board["frozen"], false);
    let rows = board["rows"].as_array().unwrap();
    assert_eq!(rows[0]["name"], "Bobur");
    assert_eq!(
        (rows[0]["rank"].clone(), rows[0]["points"].clone()),
        (json!(1), json!(600))
    );
    assert_eq!(rows[0]["firstBloods"], 1);
    assert_eq!(rows[1]["name"], "Aziza");
    assert_eq!(rows[1]["points"], 70, "100 less the hint");
    assert_eq!(rows[1]["firstBloods"], 1);
    assert_eq!(rows[1]["isMe"], false);

    let second = ctx.submit(&a, "scores", &falling, "KUBESEC{falling}").await;
    assert_eq!(second.json["pointsAwarded"], 400);
    let third = ctx.submit(&c, "scores", &falling, "KUBESEC{falling}").await;
    assert_eq!(third.json["pointsAwarded"], 100);
    // Every solver of a dynamic challenge has its current value.
    let board = ctx.board(&c, "scores").await;
    let points: Vec<(String, i64)> = board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap().to_owned(),
                row["points"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        points,
        [
            ("Bobur".to_owned(), 200),
            ("Aziza".to_owned(), 170),
            ("Charos".to_owned(), 100)
        ]
    );
    assert_eq!(board["rows"][2]["isMe"], true);
    let admin_board = ctx
        .ok(Method::GET, &format!("/events/{event}/scoreboard"), None)
        .await;
    let aziza = admin_board["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Aziza")
        .unwrap();
    assert_eq!(aziza["hintCost"], 30);

    // What goes to gamification: one event per solve, with the points of that solve.
    let events: Vec<(String, Value)> =
        sqlx::query_as("SELECT type, payload FROM ctf.outbox ORDER BY id")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(events.len(), 5);
    assert!(events.iter().all(|(kind, _)| kind == "ctf.solved"));
    let data = events[2].1.get("data").unwrap_or(&events[2].1);
    assert_eq!(data["points"], 500);
    assert_eq!(data["userId"], json!(b.id));
    assert_eq!(data["challengeId"], json!(falling));
    ctx.assert_nothing_leaked(&["KUBESEC{fixed}", "KUBESEC{falling}"])
        .await;
}

#[tokio::test]
async fn the_board_freezes_for_learners_and_not_for_the_administrator() {
    let ctx = setup().await;
    let one = ctx
        .challenge(static_challenge("fr-one", "KUBESEC{one}"))
        .await;
    let two = ctx
        .challenge(static_challenge("fr-two", "KUBESEC{two}"))
        .await;
    let event = ctx.running("freeze", json!({}), &[&one, &two]).await;
    let (a, b) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    ctx.join(&a, "freeze").await;
    ctx.join(&b, "freeze").await;
    ctx.submit(&a, "freeze", &one, "KUBESEC{one}").await;

    // The freeze starts now.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    ctx.times(
        &event,
        Duration::minutes(-10),
        Duration::hours(1),
        Some(Duration::ZERO),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let detail = ctx.play(&b, Method::GET, "/events/freeze", None).await;
    assert_eq!(detail.json["state"], "frozen");
    let solved = ctx.submit(&b, "freeze", &one, "KUBESEC{one}").await;
    assert_eq!(
        solved.json["correct"], true,
        "flags still count in the freeze"
    );
    ctx.submit(&b, "freeze", &two, "KUBESEC{two}").await;

    let board = ctx.board(&b, "freeze").await;
    assert_eq!(board["frozen"], true);
    assert!(board["frozenAt"].is_string());
    let rows = board["rows"].as_array().unwrap();
    assert_eq!(rows[0]["name"], "Aziza");
    assert_eq!(rows[0]["points"], 100);
    assert!(
        rows.iter()
            .all(|row| row["name"] != "Bobur" || row["points"] == 0),
        "what happened after the freeze is not shown: {board}"
    );
    let full = ctx
        .ok(Method::GET, &format!("/events/{event}/scoreboard"), None)
        .await;
    assert_eq!(full["state"], "frozen");
    assert_eq!(full["rows"][0]["name"], "Bobur");
    assert_eq!(full["rows"][0]["points"], 200);
    assert_eq!(full["rows"][1]["points"], 100);

    // After the end the learners' board stays as it was until the final one is revealed.
    ctx.times(
        &event,
        Duration::minutes(-10),
        Duration::seconds(-1),
        Some(Duration::seconds(-2)),
    )
    .await;
    sqlx::query("UPDATE ctf.solves SET solved_at = now() - interval '1 second' WHERE user_id = $1")
        .bind(b.id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let board = ctx.board(&a, "freeze").await;
    assert_eq!(board["frozen"], true);
    assert_eq!(board["rows"][0]["name"], "Aziza");
    let late = ctx.submit(&a, "freeze", &two, "KUBESEC{two}").await;
    assert_eq!(
        (late.status, code(&late)),
        (StatusCode::CONFLICT, "ctf-not-running")
    );
    ctx.ok(
        Method::PATCH,
        &format!("/events/{event}"),
        Some(json!({"scoreboardRevealed": true})),
    )
    .await;
    let board = ctx.board(&a, "freeze").await;
    assert_eq!(board["frozen"], false);
    assert_eq!(board["rows"][0]["name"], "Bobur");
    assert_eq!(board["rows"][0]["points"], 200);
    ctx.assert_nothing_leaked(&["KUBESEC{one}", "KUBESEC{two}"])
        .await;
}

// --- states -----------------------------------------------------------------------------------

#[tokio::test]
async fn an_event_shows_and_takes_what_its_state_allows() {
    let ctx = setup().await;
    let challenge = ctx.challenge(static_challenge("st", "KUBESEC{st}")).await;
    let player = ctx.learner("Aziza").await;

    // A draft is not there for learners.
    let made = ctx
        .ok(
            Method::POST,
            "/events",
            Some(json!({
                "slug": "states", "title": "[MUSOBAQA]", "titleEn": "[EVENT]",
                "startsAt": at(Duration::hours(1)), "endsAt": at(Duration::hours(2)),
                "access": "everyone", "mode": "solo",
            })),
        )
        .await;
    let event = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["state"], "draft");
    let hidden = ctx.play(&player, Method::GET, "/events/states", None).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    let list = ctx.play(&player, Method::GET, "/events", None).await;
    assert_eq!(list.json, json!([]));
    // An event without challenges is not published.
    let empty = ctx
        .adm(Method::POST, &format!("/events/{event}/publish"), None)
        .await;
    assert_eq!(
        (empty.status, code(&empty)),
        (StatusCode::UNPROCESSABLE_ENTITY, "ctf-event-empty")
    );
    ctx.ok(
        Method::PUT,
        &format!("/events/{event}/challenges"),
        Some(json!({"challengeIds": [challenge]})),
    )
    .await;
    let published = ctx
        .ok(Method::POST, &format!("/events/{event}/publish"), None)
        .await;
    assert_eq!(published["state"], "scheduled");

    // Scheduled: seen and joined, but no challenge, flag or board row yet.
    let list = ctx
        .client
        .in_language("en")
        .get("/api/v1/ctf/events", Some(&player.token))
        .await;
    assert_eq!(list.json[0]["title"], "[EVENT]");
    assert_eq!(list.json[0]["state"], "scheduled");
    let joined = ctx.join(&player, "states").await;
    assert_eq!(joined.json["me"]["joined"], true);
    assert!(joined.json["challenges"].is_null(), "{}", joined.json);
    let early = ctx
        .play(
            &player,
            Method::GET,
            &format!("/events/states/challenges/{challenge}"),
            None,
        )
        .await;
    assert_eq!(early.status, StatusCode::NOT_FOUND);
    let early = ctx
        .submit(&player, "states", &challenge, "KUBESEC{st}")
        .await;
    assert_eq!(
        (early.status, code(&early)),
        (StatusCode::CONFLICT, "ctf-not-running")
    );
    assert_eq!(ctx.board(&player, "states").await["rows"], json!([]));
    // Before the start it can be a draft again.
    let draft = ctx
        .ok(Method::POST, &format!("/events/{event}/unpublish"), None)
        .await;
    assert_eq!(draft["state"], "draft");
    ctx.ok(Method::POST, &format!("/events/{event}/publish"), None)
        .await;

    // Running.
    ctx.times(&event, Duration::minutes(-10), Duration::hours(1), None)
        .await;
    let detail = ctx.play(&player, Method::GET, "/events/states", None).await;
    assert_eq!(detail.json["state"], "running");
    assert_eq!(detail.json["challenges"][0]["id"], json!(challenge));
    assert_eq!(detail.json["challenges"][0]["value"], 100);
    assert_eq!(detail.json["challenges"][0]["solvedByMe"], false);
    let refused = ctx
        .adm(Method::POST, &format!("/events/{event}/unpublish"), None)
        .await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::CONFLICT, "ctf-event-started")
    );
    let refused = ctx
        .adm(
            Method::PUT,
            &format!("/events/{event}/challenges"),
            Some(json!({"challengeIds": []})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.json);

    // The actions of a running event: hide, an extra hint, more time.
    ctx.ok(
        Method::POST,
        &format!("/events/{event}/challenges/{challenge}/hide"),
        Some(json!({"hidden": true})),
    )
    .await;
    let gone = ctx
        .play(
            &player,
            Method::GET,
            &format!("/events/states/challenges/{challenge}"),
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let refused = ctx
        .submit(&player, "states", &challenge, "KUBESEC{st}")
        .await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::CONFLICT, "ctf-challenge-hidden")
    );
    ctx.ok(
        Method::POST,
        &format!("/events/{event}/challenges/{challenge}/hide"),
        Some(json!({"hidden": false})),
    )
    .await;
    let hint = ctx
        .ok(
            Method::POST,
            &format!("/events/{event}/challenges/{challenge}/hints"),
            Some(json!({"cost": 0, "body": "[QO'SHIMCHA MASLAHAT]"})),
        )
        .await;
    let read = ctx
        .play(
            &player,
            Method::GET,
            &format!("/events/states/challenges/{challenge}"),
            None,
        )
        .await;
    assert_eq!(read.json["hints"][0]["id"], hint["id"]);
    assert_eq!(read.json["solves"], 0);
    let longer = at(Duration::hours(3));
    let extended = ctx
        .ok(
            Method::POST,
            &format!("/events/{event}/extend"),
            Some(json!({"endsAt": longer})),
        )
        .await;
    assert_eq!(extended["state"], "running");
    let shorter = ctx
        .adm(
            Method::POST,
            &format!("/events/{event}/extend"),
            Some(json!({"endsAt": at(Duration::minutes(5))})),
        )
        .await;
    assert_eq!(shorter.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Finished: read, not played; nobody joins any more.
    ctx.times(&event, Duration::hours(-2), Duration::seconds(-1), None)
        .await;
    let detail = ctx.play(&player, Method::GET, "/events/states", None).await;
    assert_eq!(detail.json["state"], "finished");
    let late = ctx
        .submit(&player, "states", &challenge, "KUBESEC{st}")
        .await;
    assert_eq!(
        (late.status, code(&late)),
        (StatusCode::CONFLICT, "ctf-not-running")
    );
    let late = ctx
        .play(
            &player,
            Method::POST,
            &format!(
                "/events/states/challenges/{challenge}/hints/{}/unlock",
                hint["id"].as_str().unwrap()
            ),
            None,
        )
        .await;
    assert_eq!(
        (late.status, code(&late)),
        (StatusCode::CONFLICT, "ctf-not-running")
    );
    let newcomer = ctx.learner("Bobur").await;
    let late = ctx.join(&newcomer, "states").await;
    assert_eq!(
        (late.status, code(&late)),
        (StatusCode::CONFLICT, "ctf-finished")
    );
    let writeups = ctx
        .ok(
            Method::POST,
            &format!("/events/{event}/writeups"),
            Some(json!({"open": true})),
        )
        .await;
    assert_eq!(writeups["writeupsOpen"], true);
    let detail = ctx.play(&player, Method::GET, "/events/states", None).await;
    assert_eq!(detail.json["writeupsOpen"], true);

    // Every change above is in the audit log, in order, and none of it carries a flag.
    let actions: Vec<String> = ctx.audit().await.into_iter().map(|row| row.0).collect();
    assert_eq!(
        actions,
        [
            "ctf.challenge_create",
            "ctf.challenge_status",
            "ctf.event_create",
            "ctf.event_update",
            "ctf.event_publish",
            "ctf.event_unpublish",
            "ctf.event_publish",
            "ctf.challenge_hide",
            "ctf.challenge_hide",
            "ctf.hint_add",
            "ctf.event_extend",
            "ctf.writeups",
        ]
    );
    let targets: Vec<String> = ctx.audit().await.into_iter().map(|row| row.1).collect();
    assert_eq!(targets[0], format!("ctf-challenge:{challenge}"));
    assert_eq!(targets[2], format!("ctf-event:{event}"));
    ctx.assert_nothing_leaked(&["KUBESEC{st}"]).await;
}

// --- access -----------------------------------------------------------------------------------

#[tokio::test]
async fn class_and_invite_events_are_for_their_people() {
    let ctx = setup().await;
    let challenge = ctx.challenge(static_challenge("acc", "KUBESEC{acc}")).await;
    let (member, stranger) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    let class = Uuid::now_v7();
    sqlx::query("INSERT INTO classroom.classes (id, name, owner_id) VALUES ($1, '[SINF]', $2)")
        .bind(class)
        .bind(ctx.admin)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, 'student')",
    )
    .bind(class)
    .bind(member.id)
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    // A class event needs its class.
    let classless = ctx
        .adm(
            Method::POST,
            "/events",
            Some(json!({
                "slug": "classless", "title": "[MUSOBAQA]", "startsAt": at(Duration::hours(1)),
                "endsAt": at(Duration::hours(2)), "access": "class", "mode": "solo",
            })),
        )
        .await;
    assert_eq!(classless.status, StatusCode::UNPROCESSABLE_ENTITY);
    ctx.running(
        "by-class",
        json!({"access": "class", "classId": class}),
        &[&challenge],
    )
    .await;
    let refused = ctx.join(&stranger, "by-class").await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::FORBIDDEN, "ctf-not-in-class")
    );
    let board = ctx
        .play(&stranger, Method::GET, "/events/by-class/scoreboard", None)
        .await;
    assert_eq!(
        (board.status, code(&board)),
        (StatusCode::FORBIDDEN, "ctf-not-joined")
    );
    let stream = ctx
        .play(&stranger, Method::GET, "/events/by-class/stream", None)
        .await;
    assert_eq!(stream.status, StatusCode::FORBIDDEN);
    assert_eq!(ctx.join(&member, "by-class").await.status, StatusCode::OK);
    let solved = ctx
        .submit(&member, "by-class", &challenge, "KUBESEC{acc}")
        .await;
    assert_eq!(solved.json["correct"], true);

    // An invite event needs a code before it is published; the code is shown once.
    let invite = ctx
        .event("by-invite", json!({"access": "invite"}), &[&challenge])
        .await;
    let codeless = ctx
        .adm(Method::POST, &format!("/events/{invite}/publish"), None)
        .await;
    assert_eq!(
        (codeless.status, code(&codeless)),
        (StatusCode::UNPROCESSABLE_ENTITY, "ctf-invite-missing")
    );
    let shown = ctx
        .ok(Method::POST, &format!("/events/{invite}/invite-code"), None)
        .await;
    let invite_code = shown["inviteCode"].as_str().unwrap().to_owned();
    assert!(invite_code.len() >= 10, "{invite_code}");
    ctx.ok(Method::POST, &format!("/events/{invite}/publish"), None)
        .await;
    let detail = ctx
        .ok(Method::GET, &format!("/events/{invite}"), None)
        .await;
    assert_eq!(detail["inviteCodeSet"], true);
    assert!(!detail.to_string().contains(&invite_code));
    let stored: String =
        sqlx::query_scalar("SELECT invite_code_hash FROM ctf.events WHERE slug = 'by-invite'")
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert!(is_stored_hash(&stored) && stored != invite_code);
    assert!(
        ctx.audit()
            .await
            .iter()
            .all(|row| !row.2.to_string().contains(&invite_code)),
        "the code is not in the audit log"
    );

    let join = |who, body| ctx.play(who, Method::POST, "/events/by-invite/join", Some(body));
    let missing = join(&stranger, json!({})).await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    let wrong = join(&stranger, json!({"inviteCode": "AAAAAAAAAA"})).await;
    assert_eq!(
        (wrong.status, code(&wrong)),
        (StatusCode::FORBIDDEN, "ctf-invite-wrong")
    );
    let right = join(
        &stranger,
        json!({"inviteCode": format!(" {} ", invite_code.to_lowercase())}),
    )
    .await;
    assert_eq!(right.status, StatusCode::OK, "{}", right.json);
    assert_eq!(right.json["me"]["joined"], true);

    // Wrong codes are limited like class codes: ten, then a wait.
    for _ in 0..10 {
        let wrong = join(&member, json!({"inviteCode": "AAAAAAAAAA"})).await;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    }
    let limited = join(&member, json!({"inviteCode": invite_code})).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers.contains_key(header::RETRY_AFTER));
    ctx.assert_nothing_leaked(&["KUBESEC{acc}"]).await;
}

// --- teams and disqualification ---------------------------------------------------------------

#[tokio::test]
async fn teams_score_together_and_have_a_size() {
    let ctx = setup().await;
    let one = ctx
        .challenge(static_challenge("tm-one", "KUBESEC{one}"))
        .await;
    let two = ctx
        .challenge(static_challenge("tm-two", "KUBESEC{two}"))
        .await;
    let teamless = ctx
        .adm(
            Method::POST,
            "/events",
            Some(json!({
                "slug": "sizeless", "title": "[MUSOBAQA]", "startsAt": at(Duration::hours(1)),
                "endsAt": at(Duration::hours(2)), "access": "everyone", "mode": "teams",
            })),
        )
        .await;
    assert_eq!(
        teamless.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a team event has a size"
    );
    let event = ctx
        .running(
            "teams",
            json!({"mode": "teams", "maxTeamSize": 2}),
            &[&one, &two],
        )
        .await;
    let (a, b, c, d) = (
        ctx.learner("Aziza").await,
        ctx.learner("Bobur").await,
        ctx.learner("Charos").await,
        ctx.learner("Dilshod").await,
    );
    for player in [&a, &b, &c, &d] {
        assert_eq!(ctx.join(player, "teams").await.status, StatusCode::OK);
    }
    let alone = ctx.submit(&a, "teams", &one, "KUBESEC{one}").await;
    assert_eq!(
        (alone.status, code(&alone)),
        (StatusCode::CONFLICT, "ctf-team-required")
    );

    let team = |who, name: &str| {
        ctx.play(
            who,
            Method::POST,
            "/events/teams/teams",
            Some(json!({"name": name})),
        )
    };
    let enter = |who, code: &str| {
        ctx.play(
            who,
            Method::POST,
            "/events/teams/teams/join",
            Some(json!({"code": code})),
        )
    };
    let made = team(&a, "Burgutlar").await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.json);
    let mine = &made.json["me"]["team"];
    assert_eq!(mine["name"], "Burgutlar");
    assert_eq!(mine["members"][0]["captain"], true);
    let join_code = mine["joinCode"].as_str().unwrap().to_owned();
    let taken = team(&d, "burgutlar").await;
    assert_eq!(
        (taken.status, code(&taken)),
        (StatusCode::CONFLICT, "ctf-team-name-taken")
    );
    let twice = team(&a, "Lochinlar").await;
    assert_eq!(
        (twice.status, code(&twice)),
        (StatusCode::CONFLICT, "ctf-in-team")
    );
    let unknown = enter(&b, "ZZZZZZZZ").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let joined = enter(&b, &join_code.to_lowercase()).await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.json);
    assert_eq!(
        joined.json["me"]["team"]["members"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let full = enter(&c, &join_code).await;
    assert_eq!(
        (full.status, code(&full)),
        (StatusCode::CONFLICT, "ctf-team-full")
    );

    // One solve for the team, whoever typed it.
    let solved = ctx.submit(&a, "teams", &one, "KUBESEC{one}").await;
    assert_eq!(solved.json["correct"], true);
    let mate = ctx.submit(&b, "teams", &one, "KUBESEC{one}").await;
    assert_eq!(
        (mate.status, code(&mate)),
        (StatusCode::CONFLICT, "ctf-already-solved")
    );
    let detail = ctx.play(&b, Method::GET, "/events/teams", None).await;
    assert_eq!(detail.json["challenges"][0]["solvedByMe"], true);
    assert_eq!(detail.json["me"]["team"]["locked"], true);

    // A team that has solved something takes nobody new.
    let other = team(&d, "Lochinlar").await;
    let other_code = other.json["me"]["team"]["joinCode"]
        .as_str()
        .unwrap()
        .to_owned();
    ctx.submit(&d, "teams", &two, "KUBESEC{two}").await;
    let locked = enter(&c, &other_code).await;
    assert_eq!(
        (locked.status, code(&locked)),
        (StatusCode::CONFLICT, "ctf-team-locked")
    );

    let board = ctx.board(&c, "teams").await;
    let rows = board["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["kind"], "team");
    assert_eq!(
        (rows[0]["name"].clone(), rows[0]["points"].clone()),
        (json!("Burgutlar"), json!(100))
    );
    assert_eq!(rows[1]["name"], "Lochinlar");

    // A disqualified team leaves the learners' board and plays no more; the administrator still
    // sees it, with the reason.
    let burgutlar = mine["id"].clone();
    let refused = ctx
        .adm(
            Method::POST,
            &format!("/events/{event}/disqualify"),
            Some(json!({"reason": "x"})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let response = ctx
        .adm(
            Method::POST,
            &format!("/events/{event}/disqualify"),
            Some(json!({"teamId": burgutlar, "reason": "[SABAB]"})),
        )
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT, "{}", response.json);
    let board = ctx.board(&c, "teams").await;
    assert_eq!(board["rows"].as_array().unwrap().len(), 1);
    assert_eq!(board["rows"][0]["name"], "Lochinlar");
    let refused = ctx.submit(&b, "teams", &two, "KUBESEC{two}").await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::CONFLICT, "ctf-disqualified")
    );
    let detail = ctx.play(&b, Method::GET, "/events/teams", None).await;
    assert_eq!(detail.json["me"]["disqualified"], true);
    let full = ctx
        .ok(Method::GET, &format!("/events/{event}/scoreboard"), None)
        .await;
    let row = full["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Burgutlar")
        .unwrap();
    assert_eq!(row["disqualified"], true);
    assert_eq!(row["disqualifiedReason"], "[SABAB]");
    assert!(row["rank"].is_null());

    let response = ctx
        .adm(
            Method::POST,
            &format!("/events/{event}/reinstate"),
            Some(json!({"teamId": burgutlar})),
        )
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert_eq!(
        ctx.board(&c, "teams").await["rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let back = ctx.submit(&b, "teams", &two, "KUBESEC{two}").await;
    assert_eq!(back.json["correct"], true);

    let audit = ctx.audit().await;
    let disqualified = audit.iter().find(|row| row.0 == "ctf.disqualify").unwrap();
    assert_eq!(disqualified.1, format!("ctf-event:{event}"));
    assert_eq!(disqualified.2["reason"], "[SABAB]");
    assert!(audit.iter().any(|row| row.0 == "ctf.reinstate"));
    ctx.assert_nothing_leaked(&["KUBESEC{one}", "KUBESEC{two}"])
        .await;
}

#[tokio::test]
async fn a_disqualified_learner_is_off_the_board_of_a_solo_event() {
    let ctx = setup().await;
    let challenge = ctx.challenge(static_challenge("dq", "KUBESEC{dq}")).await;
    let second = ctx
        .challenge(static_challenge("dq-two", "KUBESEC{dq2}"))
        .await;
    let event = ctx
        .running("dq-event", json!({}), &[&challenge, &second])
        .await;
    let (a, b) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    ctx.join(&a, "dq-event").await;
    ctx.join(&b, "dq-event").await;
    ctx.submit(&a, "dq-event", &challenge, "KUBESEC{dq}").await;
    ctx.submit(&b, "dq-event", &challenge, "KUBESEC{dq}").await;
    let unknown = ctx
        .adm(
            Method::POST,
            &format!("/events/{event}/disqualify"),
            Some(json!({"userId": Uuid::now_v7(), "reason": "[SABAB]"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let done = ctx
        .adm(
            Method::POST,
            &format!("/events/{event}/disqualify"),
            Some(json!({"userId": a.id, "reason": "[SABAB]"})),
        )
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    let board = ctx.board(&b, "dq-event").await;
    assert_eq!(board["rows"].as_array().unwrap().len(), 1);
    assert_eq!(board["rows"][0]["name"], "Bobur");
    assert_eq!(board["rows"][0]["rank"], 1);
    let detail = ctx
        .play(
            &b,
            Method::GET,
            &format!("/events/dq-event/challenges/{challenge}"),
            None,
        )
        .await;
    assert_eq!(
        detail.json["solves"], 1,
        "a disqualified solve is not counted"
    );
    let refused = ctx.submit(&a, "dq-event", &second, "KUBESEC{dq2}").await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::CONFLICT, "ctf-disqualified")
    );
    ctx.assert_nothing_leaked(&["KUBESEC{dq}", "KUBESEC{dq2}"])
        .await;
}

// --- YAML -------------------------------------------------------------------------------------

#[tokio::test]
async fn a_challenge_goes_out_as_yaml_and_comes_back_the_same() {
    let ctx = setup().await;
    let mut body = static_challenge("round-trip", "KUBESEC{round}");
    body["tags"] = json!(["jwt", "auth"]);
    body["author"] = json!("[MUALLIF]");
    body["scoring"] = json!("dynamic");
    body["points"] = json!(400);
    body["minPoints"] = json!(50);
    body["decay"] = json!(7);
    body["description"] = json!([
        {"kind": "p", "content": ["[TAVSIF] ", {"text": "kod", "code": true},
                                  {"text": "havola", "href": "https://example.test/a"}]},
        {"kind": "ul", "items": [["[BIR]"], ["[IKKI]"]]},
    ]);
    let id = ctx.challenge(body).await;
    ctx.ok(
        Method::PUT,
        &format!("/challenges/{id}/translations/ru"),
        Some(json!({"title": "[ЗАГОЛОВОК]", "description": text("[ОПИСАНИЕ]")})),
    )
    .await;
    ctx.ok(
        Method::PUT,
        &format!("/challenges/{id}/hints"),
        Some(
            json!({"hints": [{"cost": 25, "unlockAfterMinutes": 15, "body": "[MASLAHAT]",
                               "bodyRu": "[ПОДСКАЗКА]"}]}),
        ),
    )
    .await;
    let before = ctx
        .ok(Method::GET, &format!("/challenges/{id}"), None)
        .await;

    let schema = ctx.ok(Method::GET, "/challenge-schema", None).await;
    assert_eq!(schema["$schema"], "http://json-schema.org/draft-07/schema#");
    let committed: Value =
        serde_json::from_str(include_str!("../../../../api/ctf-challenge.schema.json")).unwrap();
    assert_eq!(schema, committed);

    let export = ctx
        .ok(Method::GET, &format!("/challenges/{id}/export"), None)
        .await;
    assert_eq!(export["fileName"], "round-trip.yaml");
    let source = export["source"].as_str().unwrap().to_owned();
    assert!(source.contains("slug: round-trip"), "{source}");
    assert!(!source.contains("KUBESEC{round}"), "an export has no flag");
    let valid = ctx
        .ok(
            Method::POST,
            "/challenges/import/validate",
            Some(json!({"source": source})),
        )
        .await;
    assert_eq!(valid["valid"], true, "the export fits the schema: {valid}");

    // Changed by hand in between, then imported back: the file wins, the flag still works.
    ctx.ok(
        Method::PATCH,
        &format!("/challenges/{id}"),
        Some(json!({"title": "[BOSHQA]", "points": 10, "tags": []})),
    )
    .await;
    let imported = ctx
        .adm(
            Method::POST,
            "/challenges/import",
            Some(json!({"source": source})),
        )
        .await;
    assert_eq!(imported.status, StatusCode::OK, "{}", imported.json);
    let after = ctx
        .ok(Method::GET, &format!("/challenges/{id}"), None)
        .await;
    let comparable = |mut value: Value| {
        let fields = value.as_object_mut().unwrap();
        fields.remove("updatedAt");
        for translation in fields["translations"].as_array_mut().unwrap() {
            translation.as_object_mut().unwrap().remove("updatedAt");
        }
        value
    };
    assert_eq!(comparable(after), comparable(before));
    ctx.running("yaml-event", json!({}), &[&id]).await;
    let player = ctx.learner("Aziza").await;
    ctx.join(&player, "yaml-event").await;
    let solved = ctx
        .submit(&player, "yaml-event", &id, "KUBESEC{round}")
        .await;
    assert_eq!(solved.json["correct"], true);

    // A new challenge from a file with a plain flag; the audit says created.
    let fresh = "slug: from-file\nkind: static\ncategory: crypto\ndifficulty: hard\n\
                 title: '[SARLAVHA]'\ndescription:\n  - kind: p\n    content: ['[TAVSIF]']\n\
                 scoring: static\npoints: 250\nflag:\n  kind: static\n  value: KUBESEC{file}\n";
    let created = ctx
        .adm(
            Method::POST,
            "/challenges/import",
            Some(json!({"source": fresh})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.json);
    assert_eq!(created.json["flagSet"], true);
    assert_eq!(created.json["status"], "draft");
    let exported = ctx
        .ok(
            Method::GET,
            &format!(
                "/challenges/{}/export",
                created.json["id"].as_str().unwrap()
            ),
            None,
        )
        .await;
    assert!(
        !exported["source"]
            .as_str()
            .unwrap()
            .contains("KUBESEC{file}")
    );

    // Errors come with their place, from both routes, and nothing is saved.
    let broken = "slug: Bad Slug\nkind: static\ncategory: nonsense\npoints: many\n";
    let report = ctx
        .ok(
            Method::POST,
            "/challenges/import/validate",
            Some(json!({"source": broken})),
        )
        .await;
    assert_eq!(report["valid"], false);
    let errors = report["errors"].as_array().unwrap();
    assert!(errors.len() >= 3, "{report}");
    assert!(
        errors
            .iter()
            .any(|error| error["line"] == 3 && error["path"] == "/category"),
        "{report}"
    );
    let refused = ctx
        .adm(
            Method::POST,
            "/challenges/import",
            Some(json!({"source": broken})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        refused.json["errors"].as_array().unwrap().len() >= 3,
        "{}",
        refused.json
    );
    let unparsable = ctx
        .ok(
            Method::POST,
            "/challenges/import/validate",
            Some(json!({"source": "a: [1"})),
        )
        .await;
    assert_eq!(unparsable["valid"], false);
    assert_eq!(ctx.count("SELECT count(*) FROM ctf.challenges").await, 2);

    let audit = ctx.audit().await;
    let imports: Vec<&Value> = audit
        .iter()
        .filter(|row| row.0 == "ctf.challenge_import")
        .map(|row| &row.2)
        .collect();
    assert_eq!(imports.len(), 2);
    assert_eq!(imports[0]["created"], false);
    assert_eq!(imports[1]["created"], true);
    ctx.assert_nothing_leaked(&["KUBESEC{round}", "KUBESEC{file}"])
        .await;
}

// --- attachments ------------------------------------------------------------------------------

async fn upload(ctx: &Ctx, challenge: &str, name: &str, bytes: Vec<u8>) -> TestResponse {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!(
            "/api/v1/admin/ctf/challenges/{challenge}/attachments?name={name}"
        ))
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", ctx.admin_token()),
        )
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(bytes))
        .unwrap();
    let response = ctx.client.send(request).await;
    ctx.note(&response);
    response
}

#[tokio::test]
async fn attachments_are_stored_downloaded_and_removed() {
    let ctx = setup().await;
    let challenge = ctx
        .challenge(static_challenge("files", "KUBESEC{files}"))
        .await;
    let stored = upload(&ctx, &challenge, "dump.pcap", b"\x00pcap bytes".to_vec()).await;
    assert_eq!(stored.status, StatusCode::CREATED, "{}", stored.json);
    assert_eq!(stored.json["name"], "dump.pcap");
    assert_eq!(stored.json["sizeBytes"], 11);
    let attachment = stored.json["id"].as_str().unwrap().to_owned();
    assert_eq!(
        ctx.objects.keys(),
        [format!("ctf/{challenge}/{attachment}")]
    );

    let twice = upload(&ctx, &challenge, "dump.pcap", b"other".to_vec()).await;
    assert_eq!(
        (twice.status, code(&twice)),
        (StatusCode::CONFLICT, "ctf-attachment-exists")
    );
    for bad in ["..%2Fetc%2Fpasswd", "a%2Fb", "", ".."] {
        let refused = upload(&ctx, &challenge, bad, b"x".to_vec()).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}");
    }
    let empty = upload(&ctx, &challenge, "empty.bin", Vec::new()).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    // The whole 20 MiB fit; one byte more does not.
    let largest = upload(
        &ctx,
        &challenge,
        "big.bin",
        vec![7; ctf::MAX_ATTACHMENT_BYTES],
    )
    .await;
    assert_eq!(largest.status, StatusCode::CREATED, "{}", largest.json);
    let larger = upload(
        &ctx,
        &challenge,
        "bigger.bin",
        vec![7; ctf::MAX_ATTACHMENT_BYTES + 1],
    )
    .await;
    assert_eq!(larger.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        ctx.objects.keys().len(),
        2,
        "what was refused is not stored"
    );

    // A participant downloads it once the event runs; nobody else does.
    ctx.running("files-event", json!({}), &[&challenge]).await;
    let (player, outsider) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    ctx.join(&player, "files-event").await;
    let detail = ctx
        .play(
            &player,
            Method::GET,
            &format!("/events/files-event/challenges/{challenge}"),
            None,
        )
        .await;
    let listed = detail.json["attachments"].as_array().unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .any(|file| file == &json!({"id": attachment, "name": "dump.pcap", "sizeBytes": 11}))
    );
    let path = format!("/events/files-event/challenges/{challenge}/attachments/{attachment}");
    let file = ctx.play(&player, Method::GET, &path, None).await;
    assert_eq!(file.status, StatusCode::OK);
    assert_eq!(file.body, b"\x00pcap bytes");
    assert_eq!(
        file.headers[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    assert_eq!(
        file.headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"dump.pcap\""
    );
    assert_eq!(file.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let refused = ctx.play(&outsider, Method::GET, &path, None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let removed = ctx
        .adm(
            Method::DELETE,
            &format!("/challenges/{challenge}/attachments/{attachment}"),
            None,
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.objects.keys().len(), 1);
    assert_eq!(
        ctx.play(&player, Method::GET, &path, None).await.status,
        StatusCode::NOT_FOUND
    );
    let actions: Vec<String> = ctx.audit().await.into_iter().map(|row| row.0).collect();
    assert_eq!(
        actions
            .iter()
            .filter(|a| *a == "ctf.attachment_add")
            .count(),
        2
    );
    assert_eq!(
        actions
            .iter()
            .filter(|a| *a == "ctf.attachment_remove")
            .count(),
        1
    );

    // Without object storage the uploads answer 503 and the rest works.
    let ctx = setup_with(Options {
        objects: false,
        ..Options::default()
    })
    .await;
    let challenge = ctx
        .challenge(static_challenge("no-store", "KUBESEC{ns}"))
        .await;
    let off = upload(&ctx, &challenge, "a.txt", b"x".to_vec()).await;
    assert_eq!(
        (off.status, code(&off)),
        (StatusCode::SERVICE_UNAVAILABLE, "storage-off")
    );
    assert_eq!(
        ctx.audit().await.len(),
        2,
        "a refused upload leaves no audit row"
    );
}

/// Every upload route counts for the account together: here a challenge's files.
#[tokio::test]
async fn attachments_use_up_the_accounts_uploads() {
    let ctx = setup().await;
    let challenge = ctx
        .challenge(static_challenge("many", "KUBESEC{many}"))
        .await;
    for n in 0..admin::UPLOADS_PER_MINUTE {
        // A challenge takes few files; a refused one was an upload all the same.
        let answer = upload(&ctx, &challenge, &format!("{n}.txt"), b"x".to_vec()).await;
        assert_ne!(answer.status, StatusCode::TOO_MANY_REQUESTS, "{n}");
    }
    let stored = ctx.objects.keys().len();
    let over = upload(&ctx, &challenge, "over.txt", b"x".to_vec()).await;
    assert!((1..=60).contains(&retry_after(&over)));
    assert_eq!(ctx.objects.keys().len(), stored);
}

// --- instance challenges ----------------------------------------------------------------------

async fn lab_template(ctx: &Ctx, id: &str, status: &str, with_flag: bool) {
    let mut spec = json!({
        "id": id, "version": 1, "title": "[LAB]", "kind": "linux", "description": "[TAVSIF]",
        "access": {"plan": "pro"},
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 45, "extend_minutes": 15,
                      "max_extends": 2},
        "seed": {"noise": "N-{rand:5}"},
        "setup": [{"write_file": {"path": "/root/note.txt", "content": "{noise}"}}],
        "tasks": [{"id": "t1", "text": "[VAZIFA]", "checks": ["c1"]}],
        "checks": [{"id": "c1", "type": "answer", "prompt": "[SAVOL]", "expect": "{noise}",
                    "points": 100}],
        "pass_points": 100
    });
    if with_flag {
        spec["seed"]["flag"] = json!("{rand:8}");
        spec["setup"] = json!([{"write_file": {"path": "/root/flag.txt", "content": "{flag}"}}]);
    }
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, playground, source, spec, \
         published_at) VALUES ($1, 1, $2, 'linux', '[LAB]', false, '', $3, now())",
    )
    .bind(id)
    .bind(status)
    .bind(&spec)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
}

fn instance_challenge(slug: &str, template: &str) -> Value {
    json!({
        "slug": slug, "kind": "instance", "category": "linux", "difficulty": "medium",
        "title": "[SARLAVHA]", "description": text("[TAVSIF]"), "scoring": "static",
        "points": 300, "flag": {"kind": "dynamic"}, "templateId": template,
    })
}

#[tokio::test]
async fn an_instance_challenge_is_a_lab_session_with_its_own_flag() {
    let ctx = setup().await;
    lab_template(&ctx, "ctf-box", "published", true).await;
    lab_template(&ctx, "ctf-flagless", "published", false).await;
    lab_template(&ctx, "ctf-draft", "draft", true).await;

    // The template must exist, take the flag and be published.
    let refuse = |body: Value| async {
        let response = ctx.adm(Method::POST, "/challenges", Some(body)).await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            response.json
        );
    };
    let mut body = instance_challenge("no-template", "ctf-box");
    body.as_object_mut().unwrap().remove("templateId");
    refuse(body).await;
    refuse(instance_challenge("unknown-template", "ctf-nowhere")).await;
    refuse(instance_challenge("flagless-template", "ctf-flagless")).await;
    let draft = ctx
        .ok(
            Method::POST,
            "/challenges",
            Some(instance_challenge("draft-template", "ctf-draft")),
        )
        .await;
    let unpublished = ctx
        .adm(
            Method::POST,
            &format!("/challenges/{}/status", draft["id"].as_str().unwrap()),
            Some(json!({"status": "published"})),
        )
        .await;
    assert_eq!(unpublished.status, StatusCode::UNPROCESSABLE_ENTITY);

    let challenge = ctx.challenge(instance_challenge("box", "ctf-box")).await;
    let event = ctx.running("boxes", json!({}), &[&challenge]).await;
    let (a, b) = (ctx.learner("Aziza").await, ctx.learner("Bobur").await);
    ctx.join(&a, "boxes").await;
    ctx.join(&b, "boxes").await;
    let start = format!("/events/boxes/challenges/{challenge}/instance");

    // The labs module's own rules decide: the plan, the confirmed address, one live session.
    *ctx.plan.0.lock().unwrap() = Plan::Free;
    let unpaid = ctx.play(&a, Method::POST, &start, None).await;
    assert_eq!(
        unpaid.status,
        StatusCode::PAYMENT_REQUIRED,
        "{}",
        unpaid.json
    );
    *ctx.plan.0.lock().unwrap() = Plan::Pro;
    let mut claims = ctx.issuer.claims(a.id, &["student"]);
    claims["email_verified"] = json!(false);
    let unconfirmed = Player {
        id: a.id,
        token: ctx.issuer.sign(&claims),
    };
    let refused = ctx.play(&unconfirmed, Method::POST, &start, None).await;
    assert_eq!(
        (refused.status, code(&refused)),
        (StatusCode::FORBIDDEN, "email-unverified")
    );
    assert_eq!(ctx.count("SELECT count(*) FROM labs.sessions").await, 0);

    let started = ctx.play(&a, Method::POST, &start, None).await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.json);
    let session = Uuid::parse_str(started.json["sessionId"].as_str().unwrap()).unwrap();
    let (state, purpose, user, template): (String, String, Uuid, String) = sqlx::query_as(
        "SELECT state, purpose, user_id, template_id FROM labs.sessions WHERE id = $1",
    )
    .bind(session)
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        (state.as_str(), purpose.as_str(), user, template.as_str()),
        ("queued", "ctf", a.id, "ctf-box")
    );
    let again = ctx.play(&a, Method::POST, &start, None).await;
    assert_eq!(
        (again.status, code(&again)),
        (StatusCode::CONFLICT, "lab-active-exists"),
        "{}",
        again.json
    );
    let detail = ctx
        .play(
            &a,
            Method::GET,
            &format!("/events/boxes/challenges/{challenge}"),
            None,
        )
        .await;
    assert_eq!(detail.json["instance"]["sessionId"], json!(session));
    assert_eq!(detail.json["instance"]["state"], "queued");
    let started_b = ctx.play(&b, Method::POST, &start, None).await;
    assert_eq!(started_b.status, StatusCode::CREATED);

    // Each learner's flag is their own, waits for the orchestrator with the session, and is
    // recorded as a keyed hash only.
    let seeds: Vec<(Uuid, Value)> = sqlx::query_as(
        "SELECT s.user_id, d.seed FROM labs.session_seeds d JOIN labs.sessions s \
         ON s.id = d.session_id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    let flag_of = |user: Uuid| {
        let seed = &seeds.iter().find(|row| row.0 == user).unwrap().1;
        assert_eq!(
            seed.as_object().unwrap().len(),
            1,
            "only the flag is given: {seed}"
        );
        seed["flag"].as_str().unwrap().to_owned()
    };
    let (flag_a, flag_b) = (flag_of(a.id), flag_of(b.id));
    assert_ne!(flag_a, flag_b);
    for flag in [&flag_a, &flag_b] {
        assert!(flag.starts_with("KUBESEC{") && flag.len() == 41, "{flag}");
    }
    let recorded: Vec<String> = sqlx::query_scalar("SELECT flag_hash FROM ctf.dynamic_flags")
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(recorded.len(), 2);
    assert!(
        recorded
            .iter()
            .all(|hash| is_stored_hash(hash) && !hash.contains("KUBESEC"))
    );

    // Somebody else's flag is wrong, and an incident; one's own solves.
    let shared = ctx.submit(&b, "boxes", &challenge, &flag_a).await;
    assert_eq!(
        shared.json,
        json!({"correct": false}),
        "answered like any wrong flag"
    );
    let solved = ctx.submit(&a, "boxes", &challenge, &flag_a).await;
    assert_eq!(
        solved.json,
        json!({"correct": true, "pointsAwarded": 300, "firstBlood": true})
    );
    let solved = ctx
        .submit(&b, "boxes", &challenge, &format!(" {flag_b}\n"))
        .await;
    assert_eq!(solved.json["correct"], true);
    let monitor = ctx
        .ok(Method::GET, &format!("/events/{event}/monitor"), None)
        .await;
    assert_eq!(monitor["instancesStarted"], 2);
    let incidents = monitor["incidents"].as_array().unwrap();
    assert_eq!(incidents.len(), 1, "{monitor}");
    assert_eq!(incidents[0]["kind"], "shared_flag");
    assert_eq!(incidents[0]["user"], "Bobur");
    assert_eq!(incidents[0]["otherUser"], "Aziza");
    assert_eq!(incidents[0]["challengeId"], json!(challenge));

    // The preview an administrator gets has no instance and no flag.
    let preview = ctx
        .ok(
            Method::GET,
            &format!("/challenges/{challenge}/preview?locale=en"),
            None,
        )
        .await;
    assert_eq!(preview["kind"], "instance");
    assert_eq!(preview["localeFallback"], true);
    ctx.assert_nothing_leaked(&[&flag_a, &flag_b]).await;
}

#[tokio::test]
async fn the_stream_says_what_to_read_again() {
    use futures::StreamExt as _;
    let ctx = setup().await;
    let challenge = ctx.challenge(static_challenge("sse", "KUBESEC{sse}")).await;
    ctx.running("sse-event", json!({}), &[&challenge]).await;
    let player = ctx.learner("Aziza").await;
    ctx.join(&player, "sse-event").await;
    let request = Request::builder()
        .uri("/api/v1/ctf/events/sse-event/stream")
        .header(header::AUTHORIZATION, format!("Bearer {}", player.token))
        .body(Body::empty())
        .unwrap();
    let response = tower::ServiceExt::oneshot(ctx.router.clone(), request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    let mut body = response.into_body().into_data_stream();
    let mut next = async || {
        let chunk = tokio::time::timeout(std::time::Duration::from_secs(5), body.next())
            .await
            .expect("a message in time")
            .unwrap()
            .unwrap();
        String::from_utf8(chunk.to_vec()).unwrap()
    };
    assert!(next().await.contains("\"kind\":\"event\""));
    // The subscription is up once the first message is out; a solve nudges the board.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    ctx.submit(&player, "sse-event", &challenge, "KUBESEC{sse}")
        .await;
    let nudge = next().await;
    assert!(nudge.contains("\"kind\":\"scoreboard\""), "{nudge}");
    assert!(
        !nudge.contains("points") && !nudge.contains("Aziza"),
        "a nudge has no data"
    );
}
