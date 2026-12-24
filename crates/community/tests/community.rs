//! Community: threads, comments, events, rate limits and moderation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use catalog::domain::ContentStatus;
use catalog::testing::{NewCourse, insert_course};
use community::app::{CommunityModeration as _, CommunityQueries as _};
use community::{CommunityState, PgCommunity};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    store: PgCommunity,
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &community::MIGRATOR,
    ])
    .await;
    let store = PgCommunity::new(db.pool.clone());
    let state = CommunityState::new(
        store.clone(),
        Arc::new(accounts::PgAccounts::new(db.pool.clone())),
        Arc::new(catalog::PgCatalog::new(db.pool.clone())),
    );
    let issuer = TestIssuer::default();
    let (router, _) = community::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        db,
        issuer,
        client,
        store,
    }
}

async fn profile(pool: &PgPool, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name) VALUES ($1, $2)")
        .bind(id)
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn article(pool: &PgPool, slug: &str, status: &str) {
    sqlx::query(
        "INSERT INTO catalog.articles (id, slug, tag, title, author_name, status, published_at) \
         VALUES ($1, $2, 'security', '[SARLAVHA]', '[MUALLIF]', $3, \
                 CASE WHEN $3 = 'draft' THEN NULL ELSE now() END)",
    )
    .bind(Uuid::now_v7())
    .bind(slug)
    .bind(status)
    .execute(pool)
    .await
    .unwrap();
}

async fn doc(pool: &PgPool, group: &str, slug: &str, status: &str) {
    let group_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog.doc_groups (id, slug, title, position) VALUES ($1, $2, '[GURUH]', 1)",
    )
    .bind(group_id)
    .bind(group)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO catalog.docs_pages (id, group_id, slug, label, title, position, status) \
         VALUES ($1, $2, $3, '[NOM]', '[SARLAVHA]', 1, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(group_id)
    .bind(slug)
    .bind(status)
    .execute(pool)
    .await
    .unwrap(); // Step 19 wrote these the old way; readers get them through the revisions (D-240).
    sqlx::query("SELECT catalog.migrate_legacy_content()")
        .execute(pool)
        .await
        .unwrap();
}

impl Ctx {
    async fn post(&self, uri: &str, user: Uuid, body: Value) -> platform::testing::TestResponse {
        let token = self.issuer.token(user, &[]);
        self.client
            .json(Method::POST, uri, Some(&token), Some(body))
            .await
    }

    async fn thread(&self, user: Uuid, title: &str, tag: &str) -> Uuid {
        let res = self
            .post(
                "/api/v1/threads",
                user,
                json!({"title": title, "body": "[MATN]", "tag": tag}),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
        Uuid::parse_str(res.json["id"].as_str().unwrap()).unwrap()
    }
}

async fn outbox_types(pool: &PgPool) -> Vec<(String, Value)> {
    sqlx::query_as::<_, (String, Value)>("SELECT type, payload FROM community.outbox ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn threads_are_created_listed_and_filtered_by_tag() {
    let ctx = setup().await;
    let author = profile(&ctx.db.pool, "[ISM]").await;

    let res = ctx
        .post(
            "/api/v1/threads",
            author,
            json!({"title": "  NetworkPolicy ishlamayapti  ", "body": " [MATN] ", "tag": "#NetworkPolicy"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json["title"], "NetworkPolicy ishlamayapti");
    assert_eq!(res.json["body"], "[MATN]");
    assert_eq!(res.json["tag"], "networkpolicy");
    assert_eq!(res.json["authorName"], "[ISM]");
    assert_eq!(res.json["replies"], 0);
    let first = res.json["id"].as_str().unwrap().to_owned();
    ctx.thread(author, "CKS tayyorgarlik", "cks").await;
    let third = ctx
        .thread(author, "Trivy va GitLab CI", "supply-chain")
        .await;

    let all = ctx.client.get("/api/v1/threads?limit=2", None).await;
    assert_eq!(all.status, StatusCode::OK);
    let items = all.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], third.to_string());
    let cursor = all.json["nextCursor"].as_str().unwrap();
    let rest = ctx
        .client
        .get(&format!("/api/v1/threads?limit=2&cursor={cursor}"), None)
        .await;
    assert_eq!(rest.json["items"][0]["id"], first.as_str());
    assert_eq!(rest.json["nextCursor"], Value::Null);

    for query in ["tag=cks", "tag=%23CKS"] {
        let tagged = ctx
            .client
            .get(&format!("/api/v1/threads?{query}"), None)
            .await;
        assert_eq!(tagged.json["items"].as_array().unwrap().len(), 1, "{query}");
        assert_eq!(tagged.json["items"][0]["tag"], "cks");
    }
    let bad = ctx.client.get("/api/v1/threads?tag=a%20b", None).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let one = ctx
        .client
        .get(&format!("/api/v1/threads/{first}"), None)
        .await;
    assert_eq!(one.status, StatusCode::OK);
    assert_eq!(one.json["body"], "[MATN]");
    let missing = ctx
        .client
        .get(&format!("/api/v1/threads/{}", Uuid::now_v7()), None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn thread_input_is_validated() {
    let ctx = setup().await;
    let author = profile(&ctx.db.pool, "[ISM]").await;
    for body in [
        json!({"title": "abcd", "body": "x", "tag": "cks"}),
        json!({"title": "x".repeat(201), "body": "x", "tag": "cks"}),
        json!({"title": "Sarlavha", "body": "   ", "tag": "cks"}),
        json!({"title": "Sarlavha", "body": "x".repeat(10_001), "tag": "cks"}),
        json!({"title": "Sarlavha", "body": "x", "tag": "#"}),
        json!({"title": "Sarlavha", "body": "x", "tag": "no spaces"}),
        json!({"title": "Sarlavha", "body": "x"}),
    ] {
        let res = ctx.post("/api/v1/threads", author, body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let unknown = ctx
        .post(
            "/api/v1/threads",
            author,
            json!({"title": "Sarlavha", "body": "x", "tag": "cks", "pinned": true}),
        )
        .await;
    assert!(unknown.status.is_client_error());
    let anonymous = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/threads",
            None,
            Some(json!({"title": "Sarlavha", "body": "x", "tag": "cks"})),
        )
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn posting_is_rate_limited_per_user() {
    let ctx = setup().await;
    let author = profile(&ctx.db.pool, "[ISM]").await;
    let other = profile(&ctx.db.pool, "[BOSHQA]").await;
    for i in 0..5 {
        ctx.thread(author, &format!("Mavzu raqami {i}"), "cks")
            .await;
    }
    let refused = ctx
        .post(
            "/api/v1/threads",
            author,
            json!({"title": "Oltinchi mavzu", "body": "x", "tag": "cks"}),
        )
        .await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.json["code"], "rate-limited");
    // Another user is not affected.
    ctx.thread(other, "Boshqa mavzu", "cks").await;
    // An hour later the author may post again.
    sqlx::query(
        "UPDATE community.threads SET created_at = now() - interval '61 minutes' WHERE author_id = $1",
    )
    .bind(author)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    ctx.thread(author, "Yana bir mavzu", "cks").await;

    let thread = ctx.thread(other, "Izohlar uchun", "cks").await;
    let target = format!("thread:{thread}");
    for _ in 0..30 {
        let res = ctx
            .post(
                "/api/v1/comments",
                author,
                json!({"target": target, "text": "izoh"}),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED);
    }
    let refused = ctx
        .post(
            "/api/v1/comments",
            author,
            json!({"target": target, "text": "izoh"}),
        )
        .await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn comments_need_a_visible_target() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, "[ISM]").await;
    article(&ctx.db.pool, "rbac-eng-kam-huquq", "published").await;
    article(&ctx.db.pool, "qoralama", "draft").await;
    doc(&ctx.db.pool, "asoslar", "pod", "published").await;
    doc(&ctx.db.pool, "ichki", "reja", "draft").await;
    let thread = ctx.thread(user, "Mavzu sarlavhasi", "cks").await;
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("ochiq")).await;
    let draft = insert_course(
        &ctx.db.pool,
        &NewCourse::sample("yopiq").status(ContentStatus::Draft),
    )
    .await;

    for target in [
        "article:rbac-eng-kam-huquq".to_owned(),
        "doc:asoslar/pod".to_owned(),
        format!("thread:{thread}"),
        format!("lesson:{}", course.lesson_ids[0]),
    ] {
        let res = ctx
            .post(
                "/api/v1/comments",
                user,
                json!({"target": target, "text": "  [Izoh matni]  "}),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{target}: {}", res.json);
        assert_eq!(res.json["text"], "[Izoh matni]");
        assert_eq!(res.json["authorName"], "[ISM]");
    }
    for target in [
        "article:qoralama".to_owned(),
        "article:yoq".to_owned(),
        "doc:ichki/reja".to_owned(),
        "doc:asoslar/yoq".to_owned(),
        format!("thread:{}", Uuid::now_v7()),
        format!("lesson:{}", draft.lesson_ids[0]),
        format!("lesson:{}", Uuid::now_v7()),
    ] {
        let res = ctx
            .post(
                "/api/v1/comments",
                user,
                json!({"target": target, "text": "x"}),
            )
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{target}");
    }
    for body in [
        json!({"target": "course:k8s", "text": "x"}),
        json!({"target": "lesson:intro", "text": "x"}),
        json!({"target": "article:rbac-eng-kam-huquq", "text": " "}),
        json!({"target": "article:rbac-eng-kam-huquq", "text": "x".repeat(5001)}),
    ] {
        let res = ctx.post("/api/v1/comments", user, body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    let list = ctx
        .client
        .get("/api/v1/comments?target=article:rbac-eng-kam-huquq", None)
        .await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json["items"].as_array().unwrap().len(), 1);
    let empty = ctx
        .client
        .get("/api/v1/comments?target=article:yoq", None)
        .await;
    assert_eq!(empty.json["items"], json!([]));
    let bad = ctx.client.get("/api/v1/comments?target=nope", None).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let missing = ctx.client.get("/api/v1/comments", None).await;
    assert!(missing.status.is_client_error());

    let detail = ctx
        .client
        .get(&format!("/api/v1/threads/{thread}"), None)
        .await;
    assert_eq!(detail.json["replies"], 1);
}

#[tokio::test]
async fn replies_page_oldest_first_and_notify_the_thread_author_only() {
    let ctx = setup().await;
    let author = profile(&ctx.db.pool, "[MUALLIF]").await;
    let replier = profile(&ctx.db.pool, "[JAVOB]").await;
    let thread = ctx.thread(author, "Savol sarlavhasi", "rbac").await;
    let target = format!("thread:{thread}");

    // The author's own comment emits nothing.
    ctx.post(
        "/api/v1/comments",
        author,
        json!({"target": target, "text": "birinchi"}),
    )
    .await;
    assert!(outbox_types(&ctx.db.pool).await.is_empty());
    for text in ["ikkinchi", "uchinchi"] {
        ctx.post(
            "/api/v1/comments",
            replier,
            json!({"target": target, "text": text}),
        )
        .await;
    }
    let events = outbox_types(&ctx.db.pool).await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].0, "thread.replied");
    assert_eq!(events[0].1["data"]["threadAuthorId"], author.to_string());
    assert_eq!(events[0].1["data"]["replierId"], replier.to_string());

    let first = ctx
        .client
        .get(&format!("/api/v1/comments?target={target}&limit=2"), None)
        .await;
    let texts: Vec<&str> = first.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["birinchi", "ikkinchi"]);
    let cursor = first.json["nextCursor"].as_str().unwrap();
    let rest = ctx
        .client
        .get(
            &format!("/api/v1/comments?target={target}&limit=2&cursor={cursor}"),
            None,
        )
        .await;
    assert_eq!(rest.json["items"][0]["text"], "uchinchi");
    assert_eq!(rest.json["items"][0]["authorName"], "[JAVOB]");

    assert_eq!(
        ctx.store.thread_title(thread).await.unwrap().as_deref(),
        Some("Savol sarlavhasi")
    );
}

#[tokio::test]
async fn hidden_content_disappears() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, "[ISM]").await;
    let admin = Uuid::now_v7();
    let thread = ctx.thread(user, "Yashiriladigan mavzu", "cks").await;
    let target = format!("thread:{thread}");
    let comment = ctx
        .post(
            "/api/v1/comments",
            user,
            json!({"target": target, "text": "spam"}),
        )
        .await;
    let comment = Uuid::parse_str(comment.json["id"].as_str().unwrap()).unwrap();

    let mut conn = ctx.db.pool.acquire().await.unwrap();
    assert!(
        ctx.store
            .hide_comment(&mut conn, comment, admin)
            .await
            .unwrap()
    );
    assert!(
        !ctx.store
            .hide_comment(&mut conn, comment, admin)
            .await
            .unwrap()
    );
    let list = ctx
        .client
        .get(&format!("/api/v1/comments?target={target}"), None)
        .await;
    assert_eq!(list.json["items"], json!([]));
    let detail = ctx
        .client
        .get(&format!("/api/v1/threads/{thread}"), None)
        .await;
    assert_eq!(detail.json["replies"], 0);

    assert!(
        ctx.store
            .hide_thread(&mut conn, thread, admin)
            .await
            .unwrap()
    );
    assert!(
        !ctx.store
            .hide_thread(&mut conn, Uuid::now_v7(), admin)
            .await
            .unwrap()
    );
    let gone = ctx
        .client
        .get(&format!("/api/v1/threads/{thread}"), None)
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let list = ctx.client.get("/api/v1/threads", None).await;
    assert_eq!(list.json["items"], json!([]));
    // No replies to a hidden thread.
    let refused = ctx
        .post(
            "/api/v1/comments",
            user,
            json!({"target": target, "text": "yana"}),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
}

/// Hidden content stays readable for its author, marked hidden, and for nobody else.
#[tokio::test]
async fn authors_still_see_what_a_moderator_hid() {
    let ctx = setup().await;
    let author = profile(&ctx.db.pool, "[MUALLIF]").await;
    let replier = profile(&ctx.db.pool, "[JAVOB]").await;
    let moderator = Uuid::now_v7();
    let thread = ctx.thread(author, "Savol sarlavhasi", "cks").await;
    let target = format!("thread:{thread}");
    let mut ids = Vec::new();
    for text in ["birinchi", "ikkinchi"] {
        let res = ctx
            .post(
                "/api/v1/comments",
                replier,
                json!({"target": target, "text": text}),
            )
            .await;
        assert_eq!(res.json["hidden"], false);
        ids.push(Uuid::parse_str(res.json["id"].as_str().unwrap()).unwrap());
    }
    let mut conn = ctx.db.pool.acquire().await.unwrap();
    assert!(
        ctx.store
            .hide_comment(&mut conn, ids[0], moderator)
            .await
            .unwrap()
    );

    let list = |who: Option<Uuid>| {
        let token = who.map(|id| ctx.issuer.token(id, &[]));
        let uri = format!("/api/v1/comments?target={target}");
        let client = &ctx.client;
        async move { client.get(&uri, token.as_deref()).await.json }
    };
    let texts = |page: &Value| -> Vec<(String, bool)> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["text"].as_str().unwrap().to_owned(),
                    c["hidden"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    let mine = list(Some(replier)).await;
    assert_eq!(
        texts(&mine),
        [
            ("birinchi".to_owned(), true),
            ("ikkinchi".to_owned(), false)
        ]
    );
    for other in [None, Some(author)] {
        assert_eq!(
            texts(&list(other).await),
            [("ikkinchi".to_owned(), false)],
            "{other:?}"
        );
    }
    // The count of replies stays the visible one, for the author too.
    let token = ctx.issuer.token(replier, &[]);
    let detail = ctx
        .client
        .get(&format!("/api/v1/threads/{thread}"), Some(&token))
        .await;
    assert_eq!(detail.json["replies"], 1);
    assert_eq!(detail.json["hidden"], false);

    assert!(
        ctx.store
            .hide_thread(&mut conn, thread, moderator)
            .await
            .unwrap()
    );
    let own = ctx.issuer.token(author, &[]);
    let seen = ctx
        .client
        .get(&format!("/api/v1/threads/{thread}"), Some(&own))
        .await;
    assert_eq!(seen.status, StatusCode::OK);
    assert_eq!(seen.json["hidden"], true);
    assert_eq!(seen.json["title"], "Savol sarlavhasi");
    for other in [None, Some(ctx.issuer.token(replier, &[]))] {
        let gone = ctx
            .client
            .get(&format!("/api/v1/threads/{thread}"), other.as_deref())
            .await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND);
    }
    let forum = ctx.client.get("/api/v1/threads", Some(&own)).await;
    assert_eq!(forum.json["items"], json!([]));
    // Nobody replies to a hidden thread, its author neither.
    let refused = ctx
        .post(
            "/api/v1/comments",
            author,
            json!({"target": target, "text": "yana"}),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
    // A broken token is refused, not taken for a visitor.
    let broken = ctx
        .client
        .get(&format!("/api/v1/threads/{thread}"), Some("x.y.z"))
        .await;
    assert_eq!(broken.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn events_list_upcoming_soonest_first() {
    let ctx = setup().await;
    let now = OffsetDateTime::now_utc();
    community::testing::insert_event(&ctx.db.pool, "ctf", "[CTF]", now + Duration::days(10)).await;
    community::testing::insert_event(
        &ctx.db.pool,
        "meetup",
        "[UCHRASHUV]",
        now + Duration::days(2),
    )
    .await;
    community::testing::insert_event(&ctx.db.pool, "workshop", "[OLD]", now - Duration::days(2))
        .await;

    let upcoming = ctx.client.get("/api/v1/events", None).await;
    assert_eq!(upcoming.status, StatusCode::OK);
    let titles: Vec<&str> = upcoming
        .json
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["[UCHRASHUV]", "[CTF]"]);
    assert_eq!(upcoming.json[0]["kind"], "meetup");
    assert_eq!(upcoming.json[0]["place"], "[JOY]");

    let all = ctx
        .client
        .get("/api/v1/events?from=2000-01-01T00:00:00Z", None)
        .await;
    assert_eq!(all.json.as_array().unwrap().len(), 3);
    let bad = ctx.client.get("/api/v1/events?from=tomorrow", None).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}
