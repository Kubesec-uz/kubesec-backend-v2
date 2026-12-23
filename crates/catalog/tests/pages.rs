//! Editable pages (step 20) on the catalog's own routes and port, against a real PostgreSQL and
//! Redis. The admin module's tests cover the editor's routes, the audit trail and the upload.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::http::StatusCode;
use catalog::Pages;
use catalog::app::pages::{PageContent, PageEditor, PageRevisionState};
use platform::error::ApiError;
use platform::i18n::Locale;
use platform::testing::{TestClient, TestDb, redis, test_db};
use serde_json::json;
use uuid::Uuid;

async fn setup() -> (TestDb, Pages, TestClient) {
    let db = test_db(&[&catalog::MIGRATOR]).await;
    let prefix = format!("t{}", Uuid::new_v4().simple());
    let pages = Pages::new(db.pool.clone(), redis().await, prefix, None);
    let (router, _) = catalog::pages_router()
        .with_state(pages.clone())
        .split_for_parts();
    (db, pages, TestClient::new(router))
}

fn content(title: &str) -> PageContent {
    PageContent {
        title: title.to_owned(),
        description: String::new(),
        blocks: vec![json!({"type": "hero", "title": title})],
    }
}

#[tokio::test]
async fn the_seeded_about_page_is_served_in_each_language() {
    let (_db, _pages, client) = setup().await;
    for (language, eyebrow, team) in [
        ("uz", "// biz haqimizda", "Jamoa"),
        ("ru", "// о нас", "Команда"),
        ("en", "// about us", "Team"),
    ] {
        let page = client
            .in_language(language)
            .get("/api/v1/pages/about", None)
            .await;
        assert_eq!(page.status, StatusCode::OK, "{language}");
        assert_eq!(page.json["locale"], language);
        assert_eq!(page.json["localeFallback"], false);
        assert_eq!(page.json["blocks"][0]["eyebrow"], eyebrow);
        assert_eq!(page.json["blocks"][2]["text"], team);
        assert_eq!(page.json["blocks"].as_array().unwrap().len(), 7);
        assert!(page.json["publishedAt"].is_string());
    }
    let unknown = client.get("/api/v1/pages/terms", None).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.json["code"], "not-found");
}

#[tokio::test]
async fn the_port_saves_publishes_and_forgets_the_cached_answer() {
    let (db, pages, client) = setup().await;
    let by = Uuid::now_v7();
    let english = client.in_language("en");
    let title = async || english.get("/api/v1/pages/about", None).await.json["title"].clone();
    let seeded = title().await;

    let mut tx = db.pool.begin().await.unwrap();
    let draft = pages
        .save_draft(&mut tx, "about", Locale::En, &content("About us"), by)
        .await
        .unwrap();
    assert_eq!(draft.state, PageRevisionState::Draft);
    let published = pages
        .publish(&mut tx, "about", Locale::En, by)
        .await
        .unwrap();
    assert_eq!((published.id, published.number), (draft.id, Some(2)));
    assert_eq!(published.published_by, Some(by));
    // Not committed: readers still get the seed (and it is now cached).
    assert_eq!(title().await, seeded);
    tx.commit().await.unwrap();
    assert_eq!(title().await, seeded, "the cached answer");
    pages.forget_published("about").await;
    assert_eq!(title().await, "About us");

    // A change that is rolled back leaves nothing.
    let mut tx = db.pool.begin().await.unwrap();
    pages
        .save_draft(&mut tx, "about", Locale::En, &content("Dropped"), by)
        .await
        .unwrap();
    drop(tx);
    let detail = pages.page("about", Locale::En).await.unwrap();
    assert_eq!(detail.draft, None);
    assert_eq!(detail.revisions.len(), 2);

    let mut conn = db.pool.acquire().await.unwrap();
    let nothing = pages.publish(&mut conn, "about", Locale::En, by).await;
    assert!(matches!(
        nothing,
        Err(ApiError::Coded {
            code: "no-draft",
            ..
        })
    ));
    let nowhere = pages
        .save_draft(&mut conn, "nowhere", Locale::Uz, &content("T"), by)
        .await;
    assert!(matches!(nowhere, Err(ApiError::NotFound(_))));
}
