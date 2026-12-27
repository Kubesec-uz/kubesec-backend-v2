//! The feedback button (step 22): sending signed in and signed out, what is kept of the page's
//! address, the screenshot's checks, the limits, who may read, and that a screenshot goes with its
//! message. The public route and the admin routes run together, over real PostgreSQL and Redis.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use feedback::{
    FeedbackLimits, FeedbackState, PER_ACCOUNT_HOUR, PER_VISITOR_HOUR, PgFeedback, SIGNED_OUT_HOUR,
    UNVOUCHED_HOUR,
};
use live::fake::FakeLiveProvider;
use platform::objects::{MemoryObjectStore, Object, ObjectError, ObjectStore};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, redis, test_db};
use platform::visitor::{VISITOR_HEADER, WEB_SECRET_HEADER};
use secrecy::SecretString;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, admin_state, profile};

const SEND: &str = "/api/v1/feedback";
const LIST: &str = "/api/v1/admin/feedback";
const WEB_SECRET: &str = "a-web-secret-for-the-tests-only-32";
const MIB: usize = 1024 * 1024;

/// A store that can be switched off.
#[derive(Default)]
struct Store {
    files: MemoryObjectStore,
    down: AtomicBool,
}

impl Store {
    fn answers(&self) -> Result<(), ObjectError> {
        if self.down.load(Ordering::SeqCst) {
            return Err(ObjectError::new(anyhow::anyhow!("the store is down")));
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl ObjectStore for Store {
    async fn put(&self, key: &str, content_type: &str, bytes: Bytes) -> Result<(), ObjectError> {
        self.answers()?;
        self.files.put(key, content_type, bytes).await
    }
    async fn get(&self, key: &str) -> Result<Option<Object>, ObjectError> {
        self.answers()?;
        self.files.get(key).await
    }
    async fn delete(&self, key: &str) -> Result<(), ObjectError> {
        self.answers()?;
        self.files.delete(key).await
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    admin: Uuid,
    store: Arc<Store>,
}

async fn setup() -> Ctx {
    setup_with(true, Some(WEB_SECRET)).await
}

async fn setup_with(storage: bool, web_secret: Option<&str>) -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &feedback::MIGRATOR,
        &admin::MIGRATOR,
    ])
    .await;
    let store = Arc::new(Store::default());
    let messages = PgFeedback::new(
        db.pool.clone(),
        storage.then(|| store.clone() as Arc<dyn ObjectStore>),
    );
    let limits = FeedbackLimits::new(
        redis().await,
        format!("t{}", Uuid::new_v4().simple()),
        web_secret.map(SecretString::from),
    );
    let public = FeedbackState::new(messages.clone(), limits, "https://kubesec.test").unwrap();
    let state = admin_state(&db.pool, None, None, FakeLiveProvider::all(), None)
        .with_feedback(Arc::new(messages));
    let issuer = TestIssuer::default();
    let (admin_routes, _) = admin::router().with_state(state).split_for_parts();
    let (public_routes, _) = feedback::router().with_state(public).split_for_parts();
    let router = admin_routes
        .merge(public_routes)
        .layer(platform::auth::layer(issuer.authenticator()));
    let admin = profile(&db.pool, "Admin Adminov", "admin@example.test").await;
    Ctx {
        db,
        issuer,
        client: TestClient::new(router),
        admin,
        store,
    }
}

impl Ctx {
    fn token(&self) -> String {
        self.issuer.token(self.admin, &[ADMIN_ROLE])
    }

    async fn send(&self, token: Option<&str>, body: Value) -> TestResponse {
        self.client
            .json(Method::POST, SEND, token, Some(body))
            .await
    }

    /// Sends signed out, with these headers.
    async fn visit(&self, headers: &[(&str, &str)]) -> StatusCode {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(SEND)
            .header(header::CONTENT_TYPE, "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = json!({"text": "x", "page": "/uz"}).to_string();
        let answer = self.client.send(request.body(Body::from(body)).unwrap());
        answer.await.status
    }

    /// Sends through the web app, which names this address.
    async fn visit_from(&self, address: &str) -> StatusCode {
        self.visit(&[(WEB_SECRET_HEADER, WEB_SECRET), (VISITOR_HEADER, address)])
            .await
    }

    async fn admin(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.client
            .json(method, uri, Some(&self.token()), body)
            .await
    }

    async fn list(&self, query: &str) -> Vec<Value> {
        let answer = self
            .admin(Method::GET, &format!("{LIST}{query}"), None)
            .await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.json);
        answer.json["items"].as_array().unwrap().clone()
    }

    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM feedback.messages")
            .fetch_one(&self.db.pool)
            .await
            .unwrap()
    }

    /// One message with a screenshot; its address in the admin API.
    async fn with_screenshot(&self) -> String {
        let answer = self
            .send(None, message(Some(("image/png", png(1200, 800, 0)))))
            .await;
        assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.json);
        let id = self.list("").await[0]["id"].as_str().unwrap().to_owned();
        format!("{LIST}/{id}")
    }
}

fn png(width: u32, height: u32, padding: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes.resize(bytes.len() + padding, 0);
    bytes
}

fn message(screenshot: Option<(&str, Vec<u8>)>) -> Value {
    json!({
        "text": "Tugma ishlamayapti",
        "page": "/uz/docs",
        "screenshot": screenshot.map(|(content_type, bytes)| json!({
            "contentType": content_type,
            "data": STANDARD.encode(bytes),
        })),
    })
}

#[tokio::test]
async fn a_message_keeps_its_sender_and_a_clean_page() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, "Ali Valiyev", "ali@example.test").await;
    let token = ctx.issuer.token(user, &["student"]);
    let html = "<img src=x onerror=alert(1)>\n<b>salom</b>";
    let sent = ctx
        .send(
            Some(&token),
            json!({
                "text": format!("  {html}\0 "),
                "page": "https://kubesec.test/ru/login?code=s3cret&state=1#token=s3cret",
            }),
        )
        .await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.json);
    let sent = ctx
        .send(None, json!({"text": "kod", "page": "/uz/join/ABC234?x=1"}))
        .await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.json);

    let items = ctx.list("").await;
    assert_eq!(items.len(), 2);
    // Newest first; signed out, nothing names the sender.
    assert_eq!(items[0]["user"], Value::Null);
    assert_eq!(items[0]["page"], "/uz/join/…");
    assert_eq!(items[1]["user"]["displayName"], "Ali Valiyev");
    assert_eq!(items[1]["user"]["email"], "ali@example.test");
    assert_eq!(items[1]["page"], "/ru/login");
    // The text as it was typed, for the admin app to show as text.
    assert_eq!(items[1]["text"], html);
    assert_eq!(items[1]["status"], "open");
    assert_eq!(items[1]["screenshot"], Value::Null);
    let secrets: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM feedback.messages m WHERE m::text LIKE '%s3cret%' OR m::text LIKE '%ABC234%'",
    )
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(secrets, 0);
}

#[tokio::test]
async fn what_is_not_feedback_is_refused() {
    let ctx = setup().await;
    let field = |answer: &TestResponse| {
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
        answer.json["errors"][0]["field"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for (text, page, wrong) in [
        ("", "/uz", "text"),
        (" \n\0 ", "/uz", "text"),
        (&*"x".repeat(2001), "/uz", "text"),
        ("x", "https://evil.test/uz", "page"),
        ("x", "//evil.test/uz", "page"),
        ("x", "javascript:alert(1)", "page"),
    ] {
        let answer = ctx.send(None, json!({"text": text, "page": page})).await;
        assert_eq!(field(&answer), wrong, "{page}");
    }
    let invalid = ctx
        .send(Some("not-a-token"), json!({"text": "x", "page": "/uz"}))
        .await;
    assert_eq!(invalid.status, StatusCode::UNAUTHORIZED);

    for (content_type, bytes, status) in [
        // Not an image, an image under another name, and one of a type that can run.
        ("image/png", b"<svg onload=alert(1)>".to_vec(), 415),
        ("image/jpeg", png(10, 10, 0), 415),
        (
            "image/svg+xml",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
            415,
        ),
        ("text/html", png(10, 10, 0), 415),
        ("image/png", png(4001, 10, 0), 422),
        ("image/png", png(10, 10, 2 * MIB), 413),
    ] {
        let answer = ctx.send(None, message(Some((content_type, bytes)))).await;
        assert_eq!(
            answer.status.as_u16(),
            status,
            "{content_type}: {}",
            answer.json
        );
    }
    let not_base64 = json!({"text": "x", "page": "/uz", "screenshot": {"contentType": "image/png", "data": "%%"}});
    assert_eq!(field(&ctx.send(None, not_base64).await), "screenshot.data");
    assert_eq!(ctx.rows().await, 0);
    assert!(ctx.store.files.keys().is_empty());
}

#[tokio::test]
async fn only_administrators_read_and_change() {
    let ctx = setup().await;
    let one = ctx.with_screenshot().await;
    let routes = [
        (Method::GET, LIST.to_owned(), None),
        (Method::GET, one.clone(), None),
        (Method::GET, format!("{one}/screenshot"), None),
        (Method::PATCH, one.clone(), Some(json!({"status": "done"}))),
        (Method::DELETE, one.clone(), None),
    ];
    for (method, uri, body) in routes {
        let nobody = ctx
            .client
            .json(method.clone(), &uri, None, body.clone())
            .await;
        assert_eq!(nobody.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        for role in ["student", "teacher", "moderator", "content-editor"] {
            let token = ctx.issuer.token(Uuid::now_v7(), &[role]);
            let answer = ctx
                .client
                .json(method.clone(), &uri, Some(&token), body.clone())
                .await;
            assert_eq!(
                answer.status,
                StatusCode::FORBIDDEN,
                "{role} {method} {uri}"
            );
        }
    }
    assert_eq!(ctx.list("").await[0]["status"], "open");

    let image = ctx
        .admin(Method::GET, &format!("{one}/screenshot"), None)
        .await;
    assert_eq!(image.status, StatusCode::OK);
    assert_eq!(image.body, png(1200, 800, 0));
    for (name, value) in [
        (header::CONTENT_TYPE, "image/png"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, no-store"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
    ] {
        assert_eq!(image.headers[&name], value, "{name}");
    }
}

#[tokio::test]
async fn the_list_is_filtered_and_paged() {
    let ctx = setup().await;
    let token = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    for (token, text, page) in [
        (Some(&token), "birinchi", "/uz/docs"),
        (None, "ikkinchi 100%", "/ru/courses"),
        (None, "uchinchi", "/uz/docs"),
    ] {
        let body = json!({"text": text, "page": page});
        let answer = ctx.send(token.map(String::as_str), body).await;
        assert_eq!(answer.status, StatusCode::NO_CONTENT);
    }
    let texts = |items: Vec<Value>| -> Vec<String> {
        let text = |item: &Value| item["text"].as_str().unwrap().to_owned();
        items.iter().map(text).collect()
    };
    let third = ctx.list("").await[0]["id"].as_str().unwrap().to_owned();
    let uri = format!("{LIST}/{third}");
    let done = ctx
        .admin(Method::PATCH, &uri, Some(json!({"status": "done"})))
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json);
    assert_eq!(done.json["status"], "done");
    assert_eq!(done.json["doneBy"], "Admin Adminov");

    for (query, found) in [
        ("?status=open", vec!["ikkinchi 100%", "birinchi"]),
        ("?status=done", vec!["uchinchi"]),
        ("?sender=account", vec!["birinchi"]),
        ("?sender=visitor", vec!["uchinchi", "ikkinchi 100%"]),
        ("?q=DOCS", vec!["uchinchi", "birinchi"]),
        ("?q=0%25", vec!["ikkinchi 100%"]),
        ("?q=_kk", vec![]),
        ("?q=docs&status=open", vec!["birinchi"]),
    ] {
        assert_eq!(texts(ctx.list(query).await), found, "{query}");
    }
    let first = ctx
        .admin(Method::GET, &format!("{LIST}?limit=2"), None)
        .await;
    let cursor = first.json["nextCursor"].as_str().unwrap();
    let rest = ctx.list(&format!("?limit=2&cursor={cursor}")).await;
    assert_eq!(texts(rest), ["birinchi"]);

    let open = ctx
        .admin(Method::PATCH, &uri, Some(json!({"status": "open"})))
        .await;
    assert_eq!(open.json["status"], "open");
    assert_eq!(open.json["doneAt"], Value::Null);
    let audit: Vec<(String, String, Value)> =
        sqlx::query_as("SELECT action, target, details FROM admin.audit_log ORDER BY id")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    let target = format!("feedback:{third}");
    assert_eq!(
        audit,
        [
            ("feedback.done".to_owned(), target.clone(), json!({})),
            ("feedback.reopen".to_owned(), target, json!({})),
        ]
    );
    let gone = format!("{LIST}/{}", Uuid::now_v7());
    for (method, body) in [
        (Method::GET, None),
        (Method::PATCH, Some(json!({"status": "done"}))),
        (Method::DELETE, None),
    ] {
        let answer = ctx.admin(method, &gone, body).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_screenshot_goes_with_its_message() {
    let ctx = setup().await;
    let one = ctx.with_screenshot().await;
    assert_eq!(ctx.store.files.keys().len(), 1);
    assert!(ctx.store.files.keys()[0].starts_with("feedback/"));

    // The storage does not answer: nothing is deleted, and the administrator is told.
    ctx.store.down.store(true, Ordering::SeqCst);
    let refused = ctx.admin(Method::DELETE, &one, None).await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.json["code"], "screenshot-not-deleted");
    assert_eq!(ctx.rows().await, 1);
    let image = ctx
        .admin(Method::GET, &format!("{one}/screenshot"), None)
        .await;
    assert_eq!(image.json["code"], "storage-unavailable");

    ctx.store.down.store(false, Ordering::SeqCst);
    let deleted = ctx.admin(Method::DELETE, &one, None).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.rows().await, 0);
    assert!(ctx.store.files.keys().is_empty());
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM admin.audit_log")
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(actions, ["feedback.delete"]);
}

#[tokio::test]
async fn a_screenshot_that_was_not_stored_is_not_promised() {
    let ctx = setup().await;
    ctx.store.down.store(true, Ordering::SeqCst);
    let answer = ctx
        .send(None, message(Some(("image/png", png(10, 10, 0)))))
        .await;
    assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(answer.json["code"], "storage-unavailable");
    // The store may have the file all the same, so the message that names it stays.
    let left = ctx.list("").await;
    assert_eq!(left[0]["screenshot"]["available"], false);
    // Without a screenshot the store is not needed.
    let answer = ctx.send(None, message(None)).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);

    let ctx = setup_with(false, None).await;
    let answer = ctx
        .send(None, message(Some(("image/png", png(10, 10, 0)))))
        .await;
    assert_eq!(answer.json["code"], "storage-off");
    assert_eq!(ctx.rows().await, 0);
}

#[tokio::test]
async fn an_account_has_its_own_limit() {
    let ctx = setup().await;
    let token = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    for _ in 0..PER_ACCOUNT_HOUR {
        let answer = ctx.send(Some(&token), message(None)).await;
        assert_eq!(answer.status, StatusCode::NO_CONTENT);
    }
    let over = ctx.send(Some(&token), message(None)).await;
    assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(over.json["code"], "rate-limited");
    let wait: u64 = over.headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=3600).contains(&wait), "{wait}");
    // Another account, and somebody signed out, are not in it.
    let other = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let answer = ctx.send(Some(&other), message(None)).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.visit(&[]).await, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn visitors_are_limited_by_address_and_in_total_and_a_forged_address_gains_nothing() {
    let ctx = setup().await;
    // Whatever a caller of core-api itself writes, it shares one small count.
    for n in 0..UNVOUCHED_HOUR {
        let address = format!("198.51.100.{n}");
        let status = ctx
            .visit(&[
                ("x-forwarded-for", &address),
                (VISITOR_HEADER, &address),
                (WEB_SECRET_HEADER, "a guess"),
            ])
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    for headers in [
        vec![(VISITOR_HEADER, "203.0.113.1")],
        vec![("x-forwarded-for", "203.0.113.2")],
        vec![(VISITOR_HEADER, "203.0.113.3"), (WEB_SECRET_HEADER, "")],
        vec![],
    ] {
        let status = ctx.visit(&headers).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{headers:?}");
    }
    // The web app's visitors still get through: ten an hour from one address…
    for _ in 0..PER_VISITOR_HOUR {
        assert_eq!(ctx.visit_from("192.0.2.1").await, StatusCode::NO_CONTENT);
    }
    assert_eq!(
        ctx.visit_from("192.0.2.1").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // …and all of them together up to the total.
    for n in UNVOUCHED_HOUR + PER_VISITOR_HOUR..SIGNED_OUT_HOUR {
        let status = ctx.visit_from(&format!("192.0.2.{}", 100 + n)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{n}");
    }
    assert_eq!(
        ctx.visit_from("192.0.2.250").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(ctx.rows().await, i64::from(SIGNED_OUT_HOUR));
    // Accounts do not wait for visitors.
    let token = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let answer = ctx.send(Some(&token), message(None)).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn without_the_web_apps_secret_all_visitors_share_one_count() {
    let ctx = setup_with(true, None).await;
    for n in 0..UNVOUCHED_HOUR {
        assert_eq!(
            ctx.visit_from(&format!("192.0.2.{n}")).await,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        ctx.visit_from("192.0.2.200").await,
        StatusCode::TOO_MANY_REQUESTS
    );
}
