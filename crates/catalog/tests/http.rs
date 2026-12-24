//! Catalog endpoints and `CatalogQueries` against a real PostgreSQL.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::http::StatusCode;
use catalog::app::CatalogQueries;
use catalog::domain::{ContentStatus, LessonKind};
use catalog::testing::{NewCourse, NewLesson, insert_course, migrate_legacy_content};
use catalog::{CatalogState, Content, PgCatalog};
use platform::testing::{TestClient, TestDb, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

async fn setup() -> (TestDb, TestClient) {
    let db = test_db(&[&catalog::MIGRATOR]).await;
    let content = Content::new(
        db.pool.clone(),
        platform::testing::redis().await,
        format!("test-{}", Uuid::now_v7().simple()),
    );
    let (router, _) = catalog::router()
        .with_state(CatalogState::new(PgCatalog::new(db.pool.clone())))
        .merge(catalog::docs_router().with_state(content))
        .split_for_parts();
    (db, TestClient::new(router))
}

fn slugs(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["slug"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn course_list_shows_published_featured_first_and_pages() {
    let (db, client) = setup().await;
    insert_course(&db.pool, &NewCourse::sample("course-a")).await;
    insert_course(&db.pool, &NewCourse::sample("course-b").featured(2)).await;
    insert_course(&db.pool, &NewCourse::sample("course-c").featured(1)).await;
    insert_course(&db.pool, &NewCourse::sample("course-d")).await;
    insert_course(
        &db.pool,
        &NewCourse::sample("draft").status(ContentStatus::Draft),
    )
    .await;
    insert_course(
        &db.pool,
        &NewCourse::sample("review").status(ContentStatus::Review),
    )
    .await;

    let all = client.get("/api/v1/courses", None).await;
    for card in all.json["items"].as_array().unwrap() {
        assert_eq!(card["author"], "[MUALLIF]");
        assert!(card["videoSeconds"].as_i64().unwrap() > 0);
    }
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(
        slugs(&all.json),
        ["course-c", "course-b", "course-a", "course-d"]
    );
    assert_eq!(all.json["nextCursor"], Value::Null);
    let card = &all.json["items"][0];
    for key in [
        "id",
        "slug",
        "code",
        "title",
        "level",
        "tag",
        "cover",
        "description",
        "plan",
    ] {
        assert!(card.get(key).is_some(), "card has {key}");
    }

    // Walk the list one item at a time.
    let mut seen = Vec::new();
    let mut uri = "/api/v1/courses?limit=1".to_owned();
    loop {
        let page = client.get(&uri, None).await;
        assert_eq!(page.status, StatusCode::OK);
        seen.extend(slugs(&page.json));
        match page.json["nextCursor"].as_str() {
            Some(cursor) => uri = format!("/api/v1/courses?limit=1&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(seen, ["course-c", "course-b", "course-a", "course-d"]);

    let featured = client.get("/api/v1/courses?featured=true", None).await;
    assert_eq!(slugs(&featured.json), ["course-c", "course-b"]);
}

#[tokio::test]
async fn course_list_filters() {
    let (db, client) = setup().await;
    let a = insert_course(&db.pool, &NewCourse::sample("alpha").level(1)).await;
    insert_course(
        &db.pool,
        &NewCourse::sample("beta").level(2).plan(Plan::Pro),
    )
    .await;
    insert_course(
        &db.pool,
        &NewCourse::sample("gamma").level(3).plan(Plan::Team),
    )
    .await;
    // Titles for the wildcard check: `_` in a query must match only a literal underscore.
    sqlx::query("UPDATE catalog.courses SET title = CASE slug WHEN 'gamma' THEN '[KURS] a_x' ELSE '[KURS] aYx ' || slug END WHERE slug <> 'alpha'")
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO catalog.course_tags VALUES ($1, 'track', 'devsecops'), ($1, 'cert', 'cks')",
    )
    .bind(a.id)
    .execute(&db.pool)
    .await
    .unwrap();

    let get = |q: &'static str| {
        let client = client.clone();
        async move { slugs(&client.get(&format!("/api/v1/courses?{q}"), None).await.json) }
    };
    assert_eq!(get("level=2").await, ["beta"]);
    assert_eq!(get("plan=team").await, ["gamma"]);
    assert_eq!(get("tag=practical").await.len(), 3);
    assert_eq!(get("tag=new").await, Vec::<String>::new());
    assert_eq!(get("track=devsecops").await, ["alpha"]);
    assert_eq!(get("cert=cks").await, ["alpha"]);
    assert_eq!(get("q=BETA").await, ["beta"]);
    // `_` is a literal, not a wildcard.
    assert_eq!(get("q=a_x").await, ["gamma"]);
    assert_eq!(get("q=%25").await, Vec::<String>::new());
}

#[tokio::test]
async fn course_list_rejects_bad_input() {
    let (_db, client) = setup().await;
    for (uri, status, field) in [
        (
            "/api/v1/courses?limit=0",
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("limit"),
        ),
        (
            "/api/v1/courses?limit=101",
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("limit"),
        ),
        (
            "/api/v1/courses?level=4",
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("level"),
        ),
        (
            "/api/v1/courses?cursor=bm9wZQ",
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("cursor"),
        ),
        ("/api/v1/courses?tag=bogus", StatusCode::BAD_REQUEST, None),
        ("/api/v1/courses?plan=gold", StatusCode::BAD_REQUEST, None),
        (
            "/api/v1/courses?featured=maybe",
            StatusCode::BAD_REQUEST,
            None,
        ),
    ] {
        let res = client.get(uri, None).await;
        assert_eq!(res.status, status, "{uri}");
        assert_eq!(
            res.headers["content-type"], "application/problem+json",
            "{uri}"
        );
        if let Some(field) = field {
            assert_eq!(res.json["errors"][0]["field"], field, "{uri}");
        }
    }
    let long = "x".repeat(101);
    let res = client.get(&format!("/api/v1/courses?q={long}"), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn course_detail_has_outline_and_stats() {
    let (db, client) = setup().await;
    let created = insert_course(&db.pool, &NewCourse::sample("course-a")).await;
    insert_course(
        &db.pool,
        &NewCourse::sample("hidden").status(ContentStatus::Draft),
    )
    .await;

    let res = client.get("/api/v1/courses/course-a", None).await;
    assert_eq!(res.status, StatusCode::OK);
    let c = &res.json;
    assert_eq!(c["id"], created.id.to_string());
    assert_eq!(c["plan"], "free");
    assert_eq!(
        c["authors"],
        json!([{"name": "[MUALLIF]", "role": "[LAVOZIM]"}])
    );
    assert_eq!(c["topics"], json!(["[MAVZU]"]));
    assert_eq!(c["hasCertificate"], true);
    assert_eq!(
        c["stats"],
        json!({"modules": 2, "lessons": 4, "videoSeconds": 300, "labs": 1, "quizzes": 1})
    );
    let modules = c["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 2);
    let kinds: Vec<&str> = modules
        .iter()
        .flat_map(|m| m["lessons"].as_array().unwrap())
        .map(|l| l["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["video", "text", "lab", "quiz"]);
    assert_eq!(modules[0]["lessons"][0]["durationSeconds"], 300);
    assert_eq!(modules[1]["lessons"][1]["questionCount"], 10);
    assert_eq!(modules[0]["lessons"][0]["short"], Value::Null);

    for slug in ["hidden", "missing"] {
        let res = client.get(&format!("/api/v1/courses/{slug}"), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{slug}");
        assert_eq!(res.json["code"], "not-found");
    }
}

#[tokio::test]
async fn paths_by_kind_link_their_first_published_course() {
    let (db, client) = setup().await;
    let draft = insert_course(
        &db.pool,
        &NewCourse::sample("draft").status(ContentStatus::Draft),
    )
    .await;
    let live = insert_course(&db.pool, &NewCourse::sample("live")).await;
    let career = Uuid::now_v7();
    let cert = Uuid::now_v7();
    let hidden = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog.paths (id, slug, kind, title, level, description, position, status) VALUES \
         ($1, 'career-a', 'career', '[YOʻL]', 2, '[TAVSIF]', 1, 'published'), \
         ($2, 'cert-a', 'cert', '[YOʻL]', 3, '[TAVSIF]', 2, 'published'), \
         ($3, 'hidden', 'path', '[YOʻL]', 1, '', 3, 'draft')",
    )
    .bind(career)
    .bind(cert)
    .bind(hidden)
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO catalog.path_items VALUES ($1, 1, $2), ($1, 2, $3)")
        .bind(career)
        .bind(draft.id)
        .bind(live.id)
        .execute(&db.pool)
        .await
        .unwrap();

    let all = client.get("/api/v1/paths", None).await;
    assert_eq!(all.status, StatusCode::OK);
    let items = all.json.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["slug"], "career-a");
    assert_eq!(items[0]["courseSlug"], "live");
    assert_eq!(items[1]["courseSlug"], Value::Null);

    let certs = client.get("/api/v1/paths?kind=cert", None).await;
    assert_eq!(certs.json.as_array().unwrap().len(), 1);
    assert_eq!(certs.json[0]["kind"], "cert");
    assert_eq!(
        client.get("/api/v1/paths?kind=other", None).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn docs_group_pages_and_link_neighbours_across_groups() {
    let (db, client) = setup().await;
    let g1 = Uuid::now_v7();
    let g2 = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog.doc_groups (id, slug, title, position) VALUES \
         ($1, 'basics', '[GURUH]', 1), ($2, 'security', '[GURUH]', 2)",
    )
    .bind(g1)
    .bind(g2)
    .execute(&db.pool)
    .await
    .unwrap();
    let blocks = json!([{"type": "h2", "id": "a", "text": "[S]"}, {"type": "p", "content": ["[M]", {"code": "kubectl"}]}]);
    for (group, slug, position, status) in [
        (g1, "one", 1, "published"),
        (g1, "two", 2, "published"),
        (g1, "secret", 3, "draft"),
        (g2, "three", 1, "published"),
    ] {
        sqlx::query(
            "INSERT INTO catalog.docs_pages (id, group_id, slug, label, title, lead, blocks, position, status) \
             VALUES ($1, $2, $3, $3, '[SARLAVHA]', '[LID]', $4, $5, $6)",
        )
        .bind(Uuid::now_v7())
        .bind(group)
        .bind(slug)
        .bind(&blocks)
        .bind(position)
        .bind(status)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    // What step 19 stored is read through the revisions of step 21 (D-240): the sidebar keeps
    // the fields the web app reads, next to the tree.
    migrate_legacy_content(&db.pool).await;
    let index = client.get("/api/v1/docs", None).await;
    let old: Vec<Value> = index
        .json
        .as_array()
        .unwrap()
        .iter()
        .map(|g| json!({"slug": g["slug"], "title": g["title"], "items": g["items"]}))
        .collect();
    assert_eq!(
        json!(old),
        json!([
            {"slug": "basics", "title": "[GURUH]", "items": [{"slug": "one", "label": "one"}, {"slug": "two", "label": "two"}]},
            {"slug": "security", "title": "[GURUH]", "items": [{"slug": "three", "label": "three"}]}
        ])
    );
    assert_eq!(index.json[0]["id"], json!(g1));
    assert_eq!(index.json[0]["kind"], "section");
    assert_eq!(index.json[0]["children"][1]["path"], "basics/two");

    let page = client.get("/api/v1/docs/basics/two", None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.json["blocks"], blocks);
    assert_eq!(page.json["title"], "[SARLAVHA]");
    assert_eq!(page.json["lead"], "[LID]");
    assert_eq!(page.json["page"]["commentKey"], "basics/two");
    assert_eq!(page.json["page"]["canonicalPath"], "basics/two");
    assert_eq!(page.json["page"]["redirectTo"], Value::Null);
    assert_eq!(
        page.json["page"]["blocks"][0],
        json!({"type": "heading", "level": 2, "text": "[S]", "id": "a"})
    );
    assert_eq!(
        page.json["prev"],
        json!({"group": "basics", "slug": "one", "label": "one"})
    );
    assert_eq!(
        page.json["next"],
        json!({"group": "security", "slug": "three", "label": "three"})
    );

    let first = client.get("/api/v1/docs/basics/one", None).await;
    assert_eq!(first.json["prev"], Value::Null);
    assert_eq!(
        client.get("/api/v1/docs/basics/secret", None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn articles_hide_drafts_and_future_posts_newest_first() {
    let (db, client) = setup().await;
    for (slug, tag, status, days_ago) in [
        ("old", "security", "published", 10),
        ("new", "kubernetes", "published", 1),
        ("mid", "security", "scheduled", 5),
        ("future", "security", "scheduled", -2),
        ("draft", "security", "draft", 3),
    ] {
        sqlx::query(
            "INSERT INTO catalog.articles (id, slug, tag, title, excerpt, author_name, read_minutes, blocks, status, published_at) \
             VALUES ($1, $2, $3, '[SARLAVHA]', '[QISQA]', '[MUALLIF]', 5, $4, $5, now() - make_interval(days => $6))",
        )
        .bind(Uuid::now_v7())
        .bind(slug)
        .bind(tag)
        .bind(json!([{"type": "h2", "text": "[S]"}, {"type": "code", "text": "kubectl"}]))
        .bind(status)
        .bind(days_ago)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    let list = client.get("/api/v1/articles", None).await;
    assert_eq!(slugs(&list.json), ["new", "mid", "old"]);
    assert!(
        list.json["items"][0]["publishedAt"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );

    let first = client.get("/api/v1/articles?limit=2", None).await;
    assert_eq!(slugs(&first.json), ["new", "mid"]);
    let cursor = first.json["nextCursor"].as_str().unwrap();
    let second = client
        .get(&format!("/api/v1/articles?limit=2&cursor={cursor}"), None)
        .await;
    assert_eq!(slugs(&second.json), ["old"]);
    assert_eq!(second.json["nextCursor"], Value::Null);

    let security = client.get("/api/v1/articles?tag=security", None).await;
    assert_eq!(slugs(&security.json), ["mid", "old"]);

    let article = client.get("/api/v1/articles/old", None).await;
    assert_eq!(article.status, StatusCode::OK);
    assert_eq!(article.json["readMinutes"], 5);
    assert_eq!(
        article.json["blocks"][1],
        json!({"type": "code", "text": "kubectl"})
    );
    for hidden in ["draft", "future", "missing"] {
        assert_eq!(
            client
                .get(&format!("/api/v1/articles/{hidden}"), None)
                .await
                .status,
            StatusCode::NOT_FOUND,
            "{hidden}"
        );
    }
}

#[tokio::test]
async fn queries_for_other_modules() {
    let db = test_db(&[&catalog::MIGRATOR]).await;
    let catalog = PgCatalog::new(db.pool.clone());
    let a = insert_course(&db.pool, &NewCourse::sample("course-a").plan(Plan::Pro)).await;
    let mut only_video = NewCourse::sample("course-b").status(ContentStatus::Draft);
    only_video.modules = vec![vec![NewLesson::new("v", LessonKind::Video)]];
    let b = insert_course(&db.pool, &only_video).await;

    let outline = catalog.course_by_slug("course-a").await.unwrap().unwrap();
    assert_eq!(outline.id, a.id);
    assert_eq!(outline.plan, Plan::Pro);
    assert_eq!(outline.lesson_count(), 4);
    assert_eq!(
        outline.lessons().map(|(_, l)| l.id).collect::<Vec<_>>(),
        a.lesson_ids
    );
    assert!(catalog.course_by_id(b.id).await.unwrap().is_some());
    assert!(catalog.course_by_slug("nope").await.unwrap().is_none());

    let summaries = catalog
        .course_summaries(&[a.id, b.id, Uuid::now_v7()])
        .await
        .unwrap();
    assert_eq!(summaries.len(), 2);
    let published = catalog.published_courses(10).await.unwrap();
    assert_eq!(published.iter().map(|c| c.id).collect::<Vec<_>>(), [a.id]);

    let lab = catalog.lab("course-a", "lab-01").await.unwrap().unwrap();
    assert_eq!(lab.lesson_id, a.lesson_ids[2]);
    assert_eq!(lab.steps[0].command, "kubectl get pods");
    assert_eq!(lab.files[0].name, "pod.yaml");
    assert_eq!(lab.template.as_deref(), Some("pod-security"));
    assert!(
        catalog.lab("course-a", "intro").await.unwrap().is_none(),
        "video is not a lab"
    );
    assert!(catalog.lab("course-x", "lab-01").await.unwrap().is_none());

    let text = catalog.lesson_body(a.lesson_ids[1]).await.unwrap();
    assert_eq!(text.blocks.len(), 2);
    assert!(
        catalog
            .lesson_body(a.lesson_ids[0])
            .await
            .unwrap()
            .blocks
            .is_empty()
    );
    assert_eq!(
        catalog.course_of_lesson(a.lesson_ids[3]).await.unwrap(),
        Some(a.id)
    );
    assert_eq!(
        catalog.course_of_lesson(Uuid::now_v7()).await.unwrap(),
        None
    );
}

/// What `0004_content.sql` does with the content of step 19 (D-240): the states are kept, the
/// old addresses and comment keys too, and running it again adds nothing.
#[tokio::test]
async fn the_migration_keeps_states_addresses_and_comment_keys() {
    use catalog::app::CatalogAdmin;
    let (db, client) = setup().await;
    let pool = &db.pool;
    let course = insert_course(pool, &NewCourse::sample("course-a")).await;
    for (lesson, locale, status) in [
        (course.lesson_ids[1], "ru", "reviewed"),
        (course.lesson_ids[1], "en", "draft"),
        (course.lesson_ids[0], "ru", "draft"),
    ] {
        sqlx::query(
            "INSERT INTO catalog.lesson_translations (lesson_id, locale, status, title, short_title, body) \
             VALUES ($1, $2, $3, '[T]', '[Q]', $4)",
        )
        .bind(lesson)
        .bind(locale)
        .bind(status)
        .bind(json!({"blocks": [{"type": "callout", "content": ["[C]"]}, {"type": "code", "text": "a\n  b"}]}))
        .execute(pool)
        .await
        .unwrap();
    }
    let group = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog.doc_groups (id, slug, title, position) VALUES ($1, 'g', '[G]', 1)",
    )
    .bind(group)
    .execute(pool)
    .await
    .unwrap();
    let (shown, hidden) = (Uuid::now_v7(), Uuid::now_v7());
    for (id, slug, status) in [(shown, "p", "published"), (hidden, "d", "draft")] {
        sqlx::query(
            "INSERT INTO catalog.docs_pages (id, group_id, slug, label, title, lead, blocks, position, status) \
             VALUES ($1, $2, $3, '[NOM]', '[S]', '[L]', '[]', 1, $4)",
        )
        .bind(id)
        .bind(group)
        .bind(slug)
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
    }
    let states = || async {
        sqlx::query_as::<_, (String, String, String, i64)>(
            "SELECT owner_kind, locale, state, count(*) FROM catalog.content_revisions \
             GROUP BY 1, 2, 3 ORDER BY 1, 2, 3",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    };
    migrate_legacy_content(pool).await;
    let first = states().await;
    let row = |kind: &str, locale: &str, state: &str, n: i64| {
        (kind.to_owned(), locale.to_owned(), state.to_owned(), n)
    };
    assert_eq!(
        first,
        [
            row("doc", "uz", "draft", 1),
            row("doc", "uz", "published", 1),
            row("lesson", "en", "draft", 1),
            row("lesson", "ru", "draft", 1),
            row("lesson", "ru", "published", 1),
            row("lesson", "uz", "published", 4),
        ]
    );
    migrate_legacy_content(pool).await;
    assert_eq!(states().await, first);

    // The page keeps its id, its address in every language and its comment key.
    let paths: Vec<(String, String, Uuid)> = sqlx::query_as(
        "SELECT locale, path, node_id FROM catalog.doc_paths WHERE current ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        paths,
        ["en", "ru", "uz"].map(|locale| (locale.to_owned(), "g/p".to_owned(), shown))
    );
    let catalog = PgCatalog::new(pool.clone());
    assert!(catalog.doc_visible("g", "p").await.unwrap());
    assert!(catalog.doc_key_visible("g/p").await.unwrap());
    assert!(!catalog.doc_visible("g", "d").await.unwrap());
    let page = client.get("/api/v1/docs/page?path=g/p", None).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.json);
    assert_eq!(page.json["commentKey"], "g/p");
    assert_eq!(page.json["summary"], "[L]");
    assert_eq!(
        client.get("/api/v1/docs/g/d", None).await.status,
        StatusCode::NOT_FOUND
    );
    // The reviewed translation is what a Russian reader gets, with its blocks converted.
    let body = catalog
        .lesson_body_in(course.lesson_ids[1], platform::i18n::Locale::Ru)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&body.blocks).unwrap(),
        json!([{"type": "callout", "content": ["[C]"]}, {"type": "code", "text": "a\n  b"}])
    );
    let english = catalog
        .lesson_body_in(course.lesson_ids[1], platform::i18n::Locale::En)
        .await
        .unwrap();
    assert!(english.text.fallback);
    let outline = catalog
        .course_by_id_in(course.id, platform::i18n::Locale::Ru)
        .await
        .unwrap()
        .unwrap();
    let lessons: Vec<_> = outline.lessons().map(|(_, l)| l.clone()).collect();
    assert_eq!(
        (lessons[1].title.as_str(), lessons[1].short.as_deref()),
        ("[T]", Some("[Q]"))
    );
    assert!(lessons[0].locale_fallback);
    // The translation counters read the revisions.
    let counts = catalog.translation_counts().await.unwrap();
    let lessons = counts
        .iter()
        .find(|c| c.kind == catalog::domain::TranslatableKind::Lesson)
        .unwrap();
    assert_eq!(
        (
            lessons.total,
            lessons.locales.ru.reviewed,
            lessons.locales.ru.draft
        ),
        (4, 1, 1)
    );
    assert_eq!(
        (
            lessons.locales.en.reviewed,
            lessons.locales.en.draft,
            lessons.locales.en.missing
        ),
        (0, 1, 3)
    );
}
