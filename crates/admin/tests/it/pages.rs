//! Editable pages (step 20): who may edit, what content is refused, drafts, publishing, the
//! history, the fallback to Uzbek, the cache of the public answer, and the image upload. The
//! admin routes and the catalog's public routes run together, over real PostgreSQL and Redis.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use live::fake::FakeLiveProvider;
use platform::objects::{MemoryObjectStore, ObjectStore};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, redis, test_db};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, admin_state};

const PAGES: &str = "/api/v1/admin/pages";
const MEDIA: &str = "/api/v1/admin/media";
const ABOUT_UZ: &str = "/api/v1/admin/pages/about/uz";
const SEED_TITLE_UZ: &str = "Kubernetes xavfsizligini oʻzbek tilida oʻrgatamiz";
const SEED_TITLE_RU: &str = "Учим безопасности Kubernetes на узбекском языке";
const SEED_TITLE_EN: &str = "We teach Kubernetes security in Uzbek";
const MIB: usize = 1024 * 1024;

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    admin: Uuid,
    store: Arc<MemoryObjectStore>,
    redis: redis::aio::ConnectionManager,
    prefix: String,
}

/// The admin routes and the public page routes; `storage` says whether images have somewhere to
/// go.
async fn setup_with(storage: bool) -> Ctx {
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
    let store = Arc::new(MemoryObjectStore::new());
    let redis = redis().await;
    let prefix = format!("t{}", Uuid::new_v4().simple());
    let pages = catalog::Pages::new(
        db.pool.clone(),
        redis.clone(),
        prefix.clone(),
        storage.then(|| store.clone() as Arc<dyn ObjectStore>),
    );
    let state = admin_state(&db.pool, None, None, FakeLiveProvider::all(), None)
        .with_pages(Arc::new(pages.clone()))
        .with_upload_limit(admin::UploadLimit::new(redis.clone(), prefix.clone()));
    let issuer = TestIssuer::default();
    let (admin_routes, _) = admin::router().with_state(state).split_for_parts();
    let (public_routes, _) = catalog::pages_router().with_state(pages).split_for_parts();
    let router = admin_routes
        .merge(public_routes)
        .layer(platform::auth::layer(issuer.authenticator()));
    Ctx {
        db,
        issuer,
        client: TestClient::new(router),
        admin: Uuid::now_v7(),
        store,
        redis,
        prefix,
    }
}

async fn setup() -> Ctx {
    setup_with(true).await
}

impl Ctx {
    fn token(&self) -> String {
        self.issuer.token(self.admin, &[ADMIN_ROLE])
    }

    async fn get(&self, uri: &str) -> TestResponse {
        self.client.get(uri, Some(&self.token())).await
    }

    async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.client
            .json(method, uri, Some(&self.token()), body)
            .await
    }

    async fn save(&self, page: &str, content: Value) -> TestResponse {
        self.send(Method::PUT, &format!("{page}/draft"), Some(content))
            .await
    }

    async fn publish(&self, page: &str) -> TestResponse {
        self.send(Method::POST, &format!("{page}/publish"), Some(json!({})))
            .await
    }

    /// The public page as a reader asking for `language` gets it.
    async fn read(&self, slug: &str, language: &str) -> TestResponse {
        self.client
            .in_language(language)
            .get(&format!("/api/v1/pages/{slug}"), None)
            .await
    }

    async fn upload(&self, content_type: Option<&str>, bytes: Vec<u8>) -> TestResponse {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(MEDIA)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token()));
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }
        self.client
            .send(request.body(Body::from(bytes)).unwrap())
            .await
    }

    /// Action, target and details of every audit entry, oldest first.
    async fn audit(&self) -> Vec<(String, String, Value)> {
        sqlx::query_as("SELECT action, target, details FROM admin.audit_log ORDER BY id")
            .fetch_all(&self.db.pool)
            .await
            .unwrap()
    }

    async fn audit_actions(&self) -> Vec<String> {
        let entries = self.audit().await;
        entries.into_iter().map(|(action, _, _)| action).collect()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.pool)
            .await
            .unwrap()
    }

    /// How many of the three cached answers of `slug` are in Redis.
    async fn cached(&self, slug: &str) -> i64 {
        let keys: Vec<String> = ["uz", "ru", "en"]
            .iter()
            .map(|locale| format!("{}:pages:{slug}:{locale}", self.prefix))
            .collect();
        redis::cmd("EXISTS")
            .arg(&keys)
            .query_async(&mut self.redis.clone())
            .await
            .unwrap()
    }
}

fn content(title: &str, blocks: Value) -> Value {
    json!({"title": title, "description": "Tavsif", "blocks": blocks})
}

fn hero(title: &str) -> Value {
    json!([{"type": "hero", "title": title}])
}

/// The field and code of every problem in a 422 answer.
fn problems(response: &TestResponse) -> Vec<(String, String)> {
    assert_eq!(
        response.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        response.json
    );
    response.json["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = |key: &str| e[key].as_str().unwrap().to_owned();
            (text("field"), text("code"))
        })
        .collect()
}

fn problem(field: &str, code: &str) -> Vec<(String, String)> {
    vec![(field.to_owned(), code.to_owned())]
}

/// The start of a PNG file of the given size: enough for the server, which reads the header and
/// never decodes the picture.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn png_of_bytes(length: usize) -> Vec<u8> {
    let mut bytes = png(10, 10);
    bytes.resize(length, 0);
    bytes
}

#[tokio::test]
async fn only_administrators_reach_the_page_routes() {
    let ctx = setup().await;
    let revision = Uuid::now_v7();
    let routes = [
        (Method::GET, PAGES.to_owned()),
        (Method::GET, ABOUT_UZ.to_owned()),
        (Method::PUT, format!("{ABOUT_UZ}/draft")),
        (Method::DELETE, format!("{ABOUT_UZ}/draft")),
        (Method::POST, format!("{ABOUT_UZ}/publish")),
        (Method::GET, format!("{ABOUT_UZ}/revisions/{revision}")),
        (
            Method::POST,
            format!("{ABOUT_UZ}/revisions/{revision}/restore"),
        ),
        (Method::POST, MEDIA.to_owned()),
    ];
    let staff: [&[&str]; 5] = [
        &["student"],
        &["student", "staff", "teacher"],
        &["student", "staff", "moderator"],
        &["student", "staff", "content-editor"],
        &["student", "staff", "lab-operator", "support"],
    ];
    for (method, uri) in &routes {
        let body = Some(content("Yangi", hero("Yangi")));
        let anonymous = ctx.client.json(method.clone(), uri, None, body).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        for roles in staff {
            let token = ctx.issuer.token(Uuid::now_v7(), roles);
            let body = Some(content("Yangi", hero("Yangi")));
            let refused = ctx
                .client
                .json(method.clone(), uri, Some(&token), body)
                .await;
            assert_eq!(
                refused.status,
                StatusCode::FORBIDDEN,
                "{method} {uri} {roles:?}"
            );
        }
    }
    assert!(ctx.audit().await.is_empty());
    let drafts = "SELECT count(*) FROM catalog.page_revisions WHERE state = 'draft'";
    assert_eq!(ctx.count(drafts).await, 0);
    assert!(ctx.store.keys().is_empty());

    assert_eq!(ctx.get(PAGES).await.status, StatusCode::OK);
    assert_eq!(ctx.get(ABOUT_UZ).await.status, StatusCode::OK);
}

#[tokio::test]
async fn the_about_page_is_seeded_in_three_languages() {
    let ctx = setup().await;
    let list = ctx.get(PAGES).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json.as_array().unwrap().len(), 1);
    assert_eq!(list.json[0]["slug"], "about");
    for (language, title) in [
        ("uz", SEED_TITLE_UZ),
        ("ru", SEED_TITLE_RU),
        ("en", SEED_TITLE_EN),
    ] {
        let state = &list.json[0]["locales"][language];
        assert_eq!(state["state"], "published", "{language}");
        assert_eq!(state["hasDraft"], false, "{language}");
        assert_eq!(state["publishedNumber"], 1, "{language}");
        assert!(state["publishedAt"].is_string(), "{language}");

        let page = ctx.read("about", language).await;
        assert_eq!(page.status, StatusCode::OK, "{language}");
        assert_eq!(page.json["slug"], "about");
        assert_eq!(page.json["locale"], language);
        assert_eq!(page.json["localeFallback"], false);
        assert_eq!(page.json["title"], title);
        assert!(
            page.json["description"]
                .as_str()
                .unwrap()
                .starts_with("KubeSec.uz")
        );
        let blocks = page.json["blocks"].as_array().unwrap();
        let kinds: Vec<&str> = blocks.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            [
                "hero",
                "cards",
                "heading",
                "teamMember",
                "teamMember",
                "teamMember",
                "teamMember"
            ],
            "{language}"
        );
        assert_eq!(blocks[0]["title"], title);
        assert_eq!(blocks[0]["lead"], page.json["description"]);
        assert!(blocks[0]["eyebrow"].as_str().unwrap().starts_with("// "));
        assert_eq!(blocks[1]["items"].as_array().unwrap().len(), 3);
        assert_eq!(blocks[2]["level"], 2);
        // The team is not known yet: the placeholders of the page as it was.
        assert!(blocks[3]["name"].as_str().unwrap().starts_with('['));
        assert!(blocks[3]["role"].as_str().unwrap().starts_with('['));

        // The seed passes the check an administrator's page passes: it can be saved as it is.
        let detail = ctx.get(&format!("{PAGES}/about/{language}")).await;
        let published = &detail.json["published"];
        assert_eq!(published["number"], 1);
        assert_eq!(published["publishedBy"], Value::Null);
        assert_eq!(detail.json["draft"], Value::Null);
        let again = json!({"title": published["title"], "description": published["description"],
                           "blocks": published["blocks"]});
        let saved = ctx.save(&format!("{PAGES}/about/{language}"), again).await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
        assert_eq!(saved.json["blocks"], published["blocks"]);
    }
    assert_eq!(
        ctx.read("about", "uz").await.json["blocks"][0]["eyebrow"],
        "// biz haqimizda"
    );
    assert_eq!(
        ctx.read("about", "de-DE, fr;q=0.8").await.json["locale"],
        "uz"
    );
}

#[tokio::test]
async fn unsafe_content_is_refused_and_never_stored() {
    let ctx = setup().await;
    let save = |blocks: Value| ctx.save(ABOUT_UZ, content("Sarlavha", blocks));

    let script_link = save(json!([{"type": "cta", "title": "T", "buttonLabel": "B",
                                    "href": "javascript:alert(document.cookie)"}]))
    .await;
    assert_eq!(problems(&script_link), problem("/blocks/0/href", "href"));
    let inline_link = save(json!([{"type": "richText", "nodes": [
        {"kind": "p", "content": [{"text": "bos", "href": "JaVaScRiPt:alert(1)"}]}]}]))
    .await;
    assert_eq!(
        problems(&inline_link),
        problem("/blocks/0/nodes/0/content/0/href", "href")
    );
    let styled = save(json!([{"type": "hero", "title": "T", "style": "position:fixed"}])).await;
    assert_eq!(problems(&styled), problem("/blocks/0/style", "unknown"));
    let handler = save(json!([{"type": "richText", "nodes": [
        {"kind": "p", "content": [{"text": "x", "onclick": "alert(1)"}]}]}]))
    .await;
    assert_eq!(
        problems(&handler),
        problem("/blocks/0/nodes/0/content/0/onclick", "unknown")
    );
    let iframe = save(json!([{"type": "hero", "title": "T"},
                             {"type": "iframe", "src": "https://evil.example"}]))
    .await;
    assert_eq!(problems(&iframe), problem("/blocks/1/type", "unknown"));
    let html_block = save(json!([{"type": "html", "html": "<script>alert(1)</script>"}])).await;
    assert_eq!(problems(&html_block), problem("/blocks/0/type", "unknown"));

    let image = Uuid::now_v7();
    let no_alt = save(json!([{"type": "image", "mediaId": image}])).await;
    assert_eq!(problems(&no_alt), problem("/blocks/0/alt", "required"));
    let no_photo_alt = save(json!([{"type": "teamMember", "name": "N", "role": "R",
                                     "photoMediaId": image}]))
    .await;
    assert_eq!(
        problems(&no_photo_alt),
        problem("/blocks/0/photoAlt", "required")
    );
    let not_uploaded = save(json!([{"type": "image", "mediaId": image, "alt": "Tavsif"}])).await;
    assert_eq!(
        problems(&not_uploaded),
        problem("/blocks/0/mediaId", "media")
    );

    // A field the page itself does not have.
    let mut extra = content("Sarlavha", hero("T"));
    extra["html"] = json!("<b>x</b>");
    let refused = ctx.save(ABOUT_UZ, extra).await;
    assert_eq!(problems(&refused), problem("body", "type"));
    let untitled = ctx.save(ABOUT_UZ, content("  ", hero("T"))).await;
    assert_eq!(problems(&untitled), problem("/title", "length"));

    // The problems come in the reader's language, with the pointer unchanged.
    let russian = ctx
        .client
        .in_language("ru")
        .json(
            Method::PUT,
            &format!("{ABOUT_UZ}/draft"),
            Some(&ctx.token()),
            Some(content("T", json!([{"type": "iframe"}]))),
        )
        .await;
    assert_eq!(russian.json["errors"][0]["field"], "/blocks/0/type");

    let drafts = "SELECT count(*) FROM catalog.page_revisions WHERE state = 'draft'";
    assert_eq!(ctx.count(drafts).await, 0, "nothing refused was stored");
    assert!(ctx.audit().await.is_empty());
    assert_eq!(
        ctx.get(PAGES).await.json[0]["locales"]["uz"]["hasDraft"],
        false
    );
}

#[tokio::test]
async fn markup_in_a_text_stays_text() {
    let ctx = setup().await;
    let markup = "<script>alert(1)</script><img src=x onerror=alert(2)> & <b>qalin</b>";
    let blocks = json!([
        {"type": "hero", "title": markup, "lead": markup},
        {"type": "richText", "nodes": [{"kind": "p", "content": [markup, {"text": markup, "bold": true}]}]}
    ]);
    let saved = ctx.save(ABOUT_UZ, content(markup, blocks.clone())).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    assert_eq!(saved.json["title"], markup);
    assert_eq!(saved.json["blocks"], blocks);
    assert_eq!(ctx.publish(ABOUT_UZ).await.status, StatusCode::OK);

    let page = ctx.read("about", "uz").await;
    assert_eq!(page.json["blocks"], blocks, "the same characters, as text");
    let content_type = page.headers[header::CONTENT_TYPE].to_str().unwrap();
    assert_eq!(content_type, "application/json", "never served as HTML");
    let stored: Value = sqlx::query_scalar(
        "SELECT blocks FROM catalog.page_revisions \
         WHERE slug = 'about' AND locale = 'uz' AND state = 'published'",
    )
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(stored, blocks);
}

#[tokio::test]
async fn a_page_is_drafted_published_and_restored_with_numbered_revisions() {
    let ctx = setup().await;
    let seeded = ctx.get(ABOUT_UZ).await.json["published"].clone();

    // A draft changes nothing for readers.
    let draft = ctx
        .save(ABOUT_UZ, content("  Ikkinchi  ", hero("Ikkinchi")))
        .await;
    assert_eq!(draft.status, StatusCode::OK, "{}", draft.json);
    assert_eq!(draft.json["state"], "draft");
    assert_eq!(draft.json["number"], Value::Null);
    assert_eq!(draft.json["title"], "Ikkinchi");
    assert_eq!(draft.json["publishedAt"], Value::Null);
    assert_eq!(ctx.read("about", "uz").await.json["title"], SEED_TITLE_UZ);
    // Saving again replaces the draft: there is one.
    let again = ctx
        .save(ABOUT_UZ, content("Ikkinchi", hero("Ikkinchi sarlavha")))
        .await;
    assert_eq!(again.json["id"], draft.json["id"]);
    let detail = ctx.get(ABOUT_UZ).await;
    assert_eq!(detail.json["draft"], again.json);
    assert_eq!(detail.json["published"], seeded);
    assert_eq!(detail.json["revisions"].as_array().unwrap().len(), 1);
    let summary = ctx.get(PAGES).await.json[0]["locales"]["uz"].clone();
    assert_eq!(
        (&summary["state"], &summary["hasDraft"]),
        (&json!("published"), &json!(true))
    );

    // Publishing numbers it and readers get it.
    let second = ctx.publish(ABOUT_UZ).await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.json);
    assert_eq!(second.json["id"], draft.json["id"]);
    assert_eq!(second.json["state"], "published");
    assert_eq!(second.json["number"], 2);
    assert_eq!(second.json["publishedBy"], ctx.admin.to_string());
    assert!(second.json["publishedAt"].is_string());
    let page = ctx.read("about", "uz").await;
    assert_eq!(page.json["title"], "Ikkinchi");
    assert_eq!(page.json["blocks"][0]["title"], "Ikkinchi sarlavha");
    assert_eq!(page.json["publishedAt"], second.json["publishedAt"]);
    let detail = ctx.get(ABOUT_UZ).await;
    assert_eq!(detail.json["draft"], Value::Null);
    assert_eq!(detail.json["published"], second.json);
    let history = detail.json["revisions"].as_array().unwrap();
    let states: Vec<(i64, &str)> = history
        .iter()
        .map(|r| (r["number"].as_i64().unwrap(), r["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        states,
        [(2, "published"), (1, "superseded")],
        "newest first"
    );
    assert_eq!(history[0]["publishedBy"], ctx.admin.to_string());
    assert_eq!(history[1]["publishedBy"], Value::Null, "the seed");
    assert_eq!(history[1]["id"], seeded["id"]);

    // Nothing to publish, nothing to discard.
    let nothing = ctx.publish(ABOUT_UZ).await;
    assert_eq!(nothing.status, StatusCode::CONFLICT);
    assert_eq!(nothing.json["code"], "no-draft");
    let draft_uri = format!("{ABOUT_UZ}/draft");
    let nothing = ctx.send(Method::DELETE, &draft_uri, None).await;
    assert_eq!(nothing.status, StatusCode::CONFLICT);
    assert_eq!(nothing.json["code"], "no-draft");

    // An empty page can be a draft, never a published page.
    let empty = ctx.save(ABOUT_UZ, content("Boʻsh", json!([]))).await;
    assert_eq!(empty.status, StatusCode::OK);
    assert_eq!(
        ctx.publish(ABOUT_UZ).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(ctx.read("about", "uz").await.json["title"], "Ikkinchi");
    let discarded = ctx.send(Method::DELETE, &draft_uri, None).await;
    assert_eq!(discarded.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.get(ABOUT_UZ).await.json["draft"], Value::Null);

    // An old revision is read and copied into the draft; publishing stays a step of its own.
    let first_uri = format!("{ABOUT_UZ}/revisions/{}", seeded["id"].as_str().unwrap());
    let first = ctx.get(&first_uri).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.json["state"], "superseded");
    assert_eq!(first.json["title"], SEED_TITLE_UZ);
    assert_eq!(first.json["blocks"], seeded["blocks"]);
    let restored = ctx
        .send(Method::POST, &format!("{first_uri}/restore"), None)
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.json);
    assert_eq!(restored.json["state"], "draft");
    assert_eq!(restored.json["number"], Value::Null);
    assert_eq!(restored.json["title"], SEED_TITLE_UZ);
    assert_eq!(restored.json["blocks"], seeded["blocks"]);
    assert_ne!(restored.json["id"], seeded["id"]);
    assert_eq!(ctx.read("about", "uz").await.json["title"], "Ikkinchi");
    let third = ctx.publish(ABOUT_UZ).await;
    assert_eq!(third.json["number"], 3);
    assert_eq!(ctx.read("about", "uz").await.json["title"], SEED_TITLE_UZ);
    let history = ctx.get(ABOUT_UZ).await.json["revisions"].clone();
    let numbers: Vec<i64> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, [3, 2, 1], "the first revision is still there");

    // What cannot be restored: a draft, another language's revision, another page's, nothing.
    let draft = ctx.save(ABOUT_UZ, content("Qoralama", hero("Q"))).await;
    let russian = ctx.get(&format!("{PAGES}/about/ru")).await.json["published"]["id"].clone();
    for id in [
        draft.json["id"].as_str().unwrap().to_owned(),
        russian.as_str().unwrap().to_owned(),
        Uuid::now_v7().to_string(),
    ] {
        let uri = format!("{ABOUT_UZ}/revisions/{id}/restore");
        let refused = ctx.send(Method::POST, &uri, None).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{id}");
    }
    let foreign = format!("{ABOUT_UZ}/revisions/{}", russian.as_str().unwrap());
    assert_eq!(ctx.get(&foreign).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        ctx.get(&format!("{ABOUT_UZ}/revisions/not-an-id"))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    for uri in [format!("{PAGES}/nowhere/uz"), format!("{PAGES}/about/de")] {
        let status = ctx.get(&uri).await.status;
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::BAD_REQUEST,
            "{uri}: {status}"
        );
    }
    let nowhere = format!("{PAGES}/nowhere/uz");
    assert_eq!(
        ctx.save(&nowhere, content("T", hero("T"))).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(ctx.publish(&nowhere).await.status, StatusCode::NOT_FOUND);

    // Every write is in the audit log, with the page, the language, the revision and its number;
    // nothing that was refused is.
    let entries = ctx.audit().await;
    let actions: Vec<&str> = entries
        .iter()
        .map(|(action, _, _)| action.as_str())
        .collect();
    assert_eq!(
        actions,
        [
            "page.draft_save",
            "page.draft_save",
            "page.publish",
            "page.draft_save",
            "page.draft_discard",
            "page.restore",
            "page.publish",
            "page.draft_save"
        ]
    );
    assert!(
        entries
            .iter()
            .all(|(_, target, _)| target == "page:about:uz")
    );
    assert_eq!(
        entries[0].2,
        json!({"revision": second.json["id"], "number": null})
    );
    assert_eq!(
        entries[2].2,
        json!({"revision": second.json["id"], "number": 2})
    );
    assert_eq!(
        entries[5].2,
        json!({"revision": seeded["id"], "number": 1, "draft": restored.json["id"]})
    );
    assert_eq!(
        entries[6].2,
        json!({"revision": restored.json["id"], "number": 3})
    );
    let actor: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT actor_id FROM admin.audit_log")
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(actor, [ctx.admin]);
}

#[tokio::test]
async fn published_revisions_cannot_be_changed_or_deleted() {
    let ctx = setup().await;
    ctx.save(ABOUT_UZ, content("Ikkinchi", hero("Ikkinchi")))
        .await;
    ctx.publish(ABOUT_UZ).await;
    for sql in [
        "UPDATE catalog.page_revisions SET title = 'x' WHERE state = 'published'",
        "UPDATE catalog.page_revisions SET blocks = '[]' WHERE state = 'superseded'",
        "UPDATE catalog.page_revisions SET state = 'draft', number = NULL, published_at = NULL \
         WHERE state = 'superseded'",
        "DELETE FROM catalog.page_revisions WHERE state = 'published'",
        "DELETE FROM catalog.page_revisions WHERE state = 'superseded'",
    ] {
        let refused = sqlx::query(sql).execute(&ctx.db.pool).await;
        assert!(refused.is_err(), "{sql}");
    }
    assert_eq!(
        ctx.count("SELECT count(*) FROM catalog.page_revisions WHERE locale = 'uz'")
            .await,
        2
    );
    // Two drafts or two published revisions of one language cannot exist either.
    let second_published = sqlx::query(
        "INSERT INTO catalog.page_revisions (id, slug, locale, state, number, title, published_at) \
         VALUES (uuidv7(), 'about', 'uz', 'published', 9, 'x', now())",
    )
    .execute(&ctx.db.pool)
    .await;
    assert!(second_published.is_err());
}

#[tokio::test]
async fn a_language_that_is_not_published_falls_back_to_uzbek() {
    let ctx = setup().await;
    sqlx::query("INSERT INTO catalog.pages (slug) VALUES ('terms')")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let terms = |locale: &str| format!("{PAGES}/terms/{locale}");

    // Nothing published: no page, in any language.
    assert_eq!(ctx.read("terms", "uz").await.status, StatusCode::NOT_FOUND);
    ctx.save(&terms("ru"), content("Условия", hero("Условия")))
        .await;
    assert_eq!(ctx.publish(&terms("ru")).await.status, StatusCode::OK);
    assert_eq!(ctx.read("terms", "ru").await.json["locale"], "ru");
    let missing = ctx.read("terms", "uz").await;
    assert_eq!(
        missing.status,
        StatusCode::NOT_FOUND,
        "Russian is no fallback"
    );
    assert_eq!(ctx.read("terms", "en").await.status, StatusCode::NOT_FOUND);

    let uzbek = content(
        "Shartlar",
        json!([{"type": "hero", "title": "Shartlar", "lead": "Matn"}]),
    );
    ctx.save(&terms("uz"), uzbek).await;
    assert_eq!(ctx.publish(&terms("uz")).await.json["number"], 1);
    let list = ctx.get(PAGES).await;
    let summary = list
        .json
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["slug"] == "terms");
    let locales = &summary.unwrap()["locales"];
    assert_eq!(locales["uz"]["state"], "published");
    assert_eq!(locales["ru"]["state"], "published");
    assert_eq!(
        locales["en"],
        json!({"state": "missing", "hasDraft": false, "publishedNumber": null, "publishedAt": null})
    );

    // English is missing: the whole Uzbek page, marked as a fallback.
    let english = ctx.read("terms", "en-US,en;q=0.9").await;
    assert_eq!(english.status, StatusCode::OK);
    assert_eq!(english.json["locale"], "uz");
    assert_eq!(english.json["localeFallback"], true);
    assert_eq!(english.json["title"], "Shartlar");
    assert_eq!(english.json["blocks"][0]["lead"], "Matn");
    let uzbek = ctx.read("terms", "uz").await;
    assert_eq!(uzbek.json["localeFallback"], false);
    assert_eq!(ctx.read("terms", "ru").await.json["title"], "Условия");

    // A draft is still the fallback for readers, and visible as a draft to the administrator.
    let draft = content("Terms", json!([{"type": "hero", "title": "Terms"}]));
    ctx.save(&terms("en"), draft).await;
    let summary = ctx.get(PAGES).await.json[1]["locales"]["en"].clone();
    assert_eq!(summary["state"], "draft");
    assert_eq!(summary["hasDraft"], true);
    let english = ctx.read("terms", "en").await;
    assert_eq!(
        (&english.json["locale"], &english.json["localeFallback"]),
        (&json!("uz"), &json!(true))
    );

    // Published: the English page as a whole; a field it lacks is not filled in from Uzbek.
    assert_eq!(ctx.publish(&terms("en")).await.json["number"], 1);
    let english = ctx.read("terms", "en").await;
    assert_eq!(english.json["locale"], "en");
    assert_eq!(english.json["localeFallback"], false);
    assert_eq!(english.json["title"], "Terms");
    assert_eq!(english.json["blocks"][0].get("lead"), None);

    for slug in ["nowhere", "About", "a", "x:y", "about%2Fuz"] {
        let status = ctx.read(slug, "uz").await.status;
        assert_eq!(status, StatusCode::NOT_FOUND, "{slug}");
    }
}

#[tokio::test]
async fn publishing_drops_the_cached_answers_of_the_page() {
    let ctx = setup().await;
    assert_eq!(ctx.cached("about").await, 0);
    for language in ["uz", "ru", "en"] {
        assert_eq!(ctx.read("about", language).await.status, StatusCode::OK);
    }
    assert_eq!(ctx.cached("about").await, 3);
    let key = format!("{}:pages:about:uz", ctx.prefix);
    let ttl: i64 = redis::cmd("TTL")
        .arg(&key)
        .query_async(&mut ctx.redis.clone())
        .await
        .unwrap();
    assert!((1..=60).contains(&ttl), "{ttl}");

    // The answer really comes from the cache: what is put there is what readers get.
    let marked = json!({"slug": "about", "title": "from the cache"}).to_string();
    let _: () = redis::cmd("SET")
        .arg(&key)
        .arg(&marked)
        .arg("EX")
        .arg(60)
        .query_async(&mut ctx.redis.clone())
        .await
        .unwrap();
    assert_eq!(
        ctx.read("about", "uz").await.json["title"],
        "from the cache"
    );

    // A draft is not a change for readers: the cache stays.
    ctx.save(ABOUT_UZ, content("Yangi sahifa", hero("Yangi")))
        .await;
    assert_eq!(ctx.cached("about").await, 3);
    assert_eq!(
        ctx.read("about", "uz").await.json["title"],
        "from the cache"
    );

    // Publishing drops all three languages (the other two may be showing the Uzbek page), and
    // the very next request gets the new page.
    assert_eq!(ctx.publish(ABOUT_UZ).await.status, StatusCode::OK);
    assert_eq!(ctx.cached("about").await, 0);
    let fresh = ctx.read("about", "uz").await;
    assert_eq!(fresh.json["title"], "Yangi sahifa");
    assert_eq!(fresh.json["blocks"][0]["title"], "Yangi");
    assert_eq!(ctx.cached("about").await, 1);

    // A page that does not exist is not cached.
    assert_eq!(
        ctx.read("nowhere", "uz").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(ctx.cached("nowhere").await, 0);
}

#[tokio::test]
async fn an_image_is_uploaded_served_and_used_in_a_page() {
    let ctx = setup().await;
    let file = png(640, 480);
    let uploaded = ctx.upload(Some("image/png"), file.clone()).await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.json);
    let id = uploaded.json["id"].as_str().unwrap().to_owned();
    assert_eq!(
        uploaded.json,
        json!({"id": id, "url": format!("/api/v1/media/{id}"), "contentType": "image/png",
               "sizeBytes": file.len(), "width": 640, "height": 480})
    );
    assert_eq!(ctx.store.keys(), [format!("media/{id}")]);

    // Anybody reads it, with headers that keep a browser from guessing another type.
    let served = ctx.client.get(&format!("/api/v1/media/{id}"), None).await;
    assert_eq!(served.status, StatusCode::OK);
    assert_eq!(served.body, file);
    let value_of = |name: header::HeaderName| served.headers[name].to_str().unwrap().to_owned();
    assert_eq!(value_of(header::CONTENT_TYPE), "image/png");
    assert_eq!(
        value_of(header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(value_of(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
    let unknown = format!("/api/v1/media/{}", Uuid::now_v7());
    assert_eq!(
        ctx.client.get(&unknown, None).await.status,
        StatusCode::NOT_FOUND
    );

    // In a page: the id is stored, the address is the server's.
    let blocks = json!([
        {"type": "image", "mediaId": id, "alt": "Jamoa surati", "mediaUrl": "https://evil.example/x"},
        {"type": "teamMember", "name": "[ISM]", "role": "[LAVOZIM]", "photoMediaId": id,
         "photoAlt": "Surat"}
    ]);
    let saved = ctx.save(ABOUT_UZ, content("Rasmli", blocks)).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    assert_eq!(
        saved.json["blocks"][0]["mediaUrl"],
        format!("/api/v1/media/{id}")
    );
    ctx.publish(ABOUT_UZ).await;
    let page = ctx.read("about", "uz").await;
    assert_eq!(
        page.json["blocks"],
        json!([
            {"type": "image", "mediaId": id, "mediaUrl": format!("/api/v1/media/{id}"),
             "alt": "Jamoa surati"},
            {"type": "teamMember", "name": "[ISM]", "role": "[LAVOZIM]", "photoMediaId": id,
             "photoUrl": format!("/api/v1/media/{id}"), "photoAlt": "Surat"}
        ])
    );
    let stored: Value = sqlx::query_scalar(
        "SELECT blocks FROM catalog.page_revisions WHERE state = 'published' AND number = 2",
    )
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(stored[0].get("mediaUrl"), None, "{stored}");

    let entries = ctx.audit().await;
    assert_eq!(entries[0].0, "media.upload");
    assert_eq!(entries[0].1, format!("media:{id}"));
    assert_eq!(entries[0].2["contentType"], "image/png");
    assert_eq!(entries[0].2["sizeBytes"], file.len());
    assert_eq!(entries[0].2["sha256"].as_str().unwrap().len(), 64);
}

#[tokio::test]
async fn uploads_are_checked_by_their_bytes_size_and_pixels() {
    let ctx = setup().await;
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>".to_vec();
    let jpeg = vec![
        0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 17, 8, 1, 0x2c, 1, 0xf4, 3,
    ];
    let mut webp = b"RIFF\x00\x00\x00\x00WEBPVP8X\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
    webp.extend([0x1f, 0x03, 0x00, 0x57, 0x02, 0x00]);

    // The file says what it is; the header has to agree.
    let wrong_type = [
        (Some("image/png"), svg.clone(), "an SVG called PNG"),
        (Some("image/svg+xml"), svg, "an SVG"),
        (
            Some("image/gif"),
            b"GIF89a\x01\x00\x01\x00".to_vec(),
            "a GIF",
        ),
        (
            Some("image/png"),
            b"GIF89a\x01\x00\x01\x00".to_vec(),
            "a GIF called PNG",
        ),
        (Some("image/jpeg"), png(10, 10), "a PNG called JPEG"),
        (Some("image/png"), jpeg.clone(), "a JPEG called PNG"),
        (
            Some("application/octet-stream"),
            png(10, 10),
            "no image type",
        ),
        (None, png(10, 10), "no type at all"),
        (
            Some("image/png"),
            b"<html><script>alert(1)</script>".to_vec(),
            "HTML",
        ),
        (Some("image/png"), Vec::new(), "nothing"),
    ];
    for (declared, bytes, what) in wrong_type {
        let refused = ctx.upload(declared, bytes).await;
        assert_eq!(refused.status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{what}");
        assert_eq!(refused.json["code"], "unsupported-media-type", "{what}");
    }

    // Pixels: 4000 a side at most, and a size that can be read.
    for (bytes, what) in [
        (png(4001, 10), "too wide"),
        (png(10, 4001), "too tall"),
        (png(0, 10), "no width"),
        (png(10, 10)[..12].to_vec(), "no header"),
    ] {
        let refused = ctx.upload(Some("image/png"), bytes).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{what}");
    }

    // Bytes: 2 MiB at most.
    for length in [2 * MIB + 1, 2 * MIB + 2, 3 * MIB] {
        let refused = ctx.upload(Some("image/png"), png_of_bytes(length)).await;
        assert_eq!(refused.status, StatusCode::PAYLOAD_TOO_LARGE, "{length}");
        assert_eq!(refused.json["code"], "payload-too-large", "{length}");
    }
    assert!(ctx.store.keys().is_empty(), "nothing refused was stored");
    assert_eq!(ctx.count("SELECT count(*) FROM catalog.media").await, 0);
    assert!(ctx.audit().await.is_empty());

    // The limits themselves pass, in each of the three types.
    let largest = ctx.upload(Some("image/png"), png_of_bytes(2 * MIB)).await;
    assert_eq!(largest.status, StatusCode::CREATED, "{}", largest.json);
    assert_eq!(largest.json["sizeBytes"], 2 * MIB);
    let widest = ctx.upload(Some("image/png"), png(4000, 4000)).await;
    assert_eq!(widest.status, StatusCode::CREATED);
    let as_jpeg = ctx.upload(Some("image/jpeg"), jpeg).await;
    assert_eq!(as_jpeg.status, StatusCode::CREATED, "{}", as_jpeg.json);
    assert_eq!(
        (&as_jpeg.json["width"], &as_jpeg.json["height"]),
        (&json!(500), &json!(300))
    );
    let as_webp = ctx.upload(Some("IMAGE/WebP; q=1"), webp.clone()).await;
    assert_eq!(as_webp.status, StatusCode::CREATED, "{}", as_webp.json);
    assert_eq!(as_webp.json["contentType"], "image/webp");
    assert_eq!(
        (&as_webp.json["width"], &as_webp.json["height"]),
        (&json!(800), &json!(600))
    );
    let served = ctx
        .client
        .get(as_webp.json["url"].as_str().unwrap(), None)
        .await;
    assert_eq!(served.headers[header::CONTENT_TYPE], "image/webp");
    assert_eq!(served.body, webp);
    assert_eq!(ctx.store.keys().len(), 4);
    assert_eq!(ctx.audit_actions().await, ["media.upload"; 4]);
}

#[tokio::test]
async fn without_object_storage_uploads_are_off_and_pages_still_work() {
    let ctx = setup_with(false).await;
    let refused = ctx.upload(Some("image/png"), png(10, 10)).await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.json["code"], "storage-off");
    assert!(ctx.audit().await.is_empty());

    let saved = ctx
        .save(ABOUT_UZ, content("Rasmsiz", hero("Rasmsiz")))
        .await;
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(ctx.publish(ABOUT_UZ).await.status, StatusCode::OK);
    assert_eq!(ctx.read("about", "uz").await.json["title"], "Rasmsiz");

    // An image recorded while storage was on is not served without it.
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog.media (id, content_type, size_bytes, width, height, object_key, \
         sha256, created_by) VALUES ($1, 'image/png', 29, 10, 10, $2, $3, $4)",
    )
    .bind(id)
    .bind(format!("media/{id}"))
    .bind("0".repeat(64))
    .bind(ctx.admin)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let served = ctx.client.get(&format!("/api/v1/media/{id}"), None).await;
    assert_eq!(served.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(served.json["code"], "storage-off");
}
