//! The article editor: draft, schedule, publish, unpublish.

use axum::http::{Method, StatusCode};
use catalog::app::CatalogQueries as _;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{audit_actions, setup};

const ARTICLES: &str = "/api/v1/admin/articles";

fn new_article() -> Value {
    json!({"title": "Falco qoidalarini yozish", "tag": "security", "authorName": "[MUALLIF]"})
}

fn blocks(words: usize) -> Value {
    json!([{"type": "h2", "text": "Kirish"}, {"type": "p", "text": "soʻz ".repeat(words - 1)}])
}

#[tokio::test]
async fn an_article_goes_from_draft_to_readers_and_back() {
    let ctx = setup().await;
    let catalog = catalog::PgCatalog::new(ctx.db.pool.clone());
    let visible = async || {
        let slug = "falco-qoidalarini-yozish";
        catalog.article_visible(slug).await.unwrap()
    };
    let made = ctx.post(ARTICLES, Some(new_article())).await;
    assert_eq!(made.status, StatusCode::CREATED);
    assert_eq!(made.json["article"]["slug"], "falco-qoidalarini-yozish");
    assert_eq!(made.json["article"]["status"], "draft");
    let uri = format!(
        "{ARTICLES}/{}",
        made.json["article"]["id"].as_str().unwrap()
    );
    let patch = |body: Value| ctx.send(Method::PATCH, &uri, Some(body));

    let empty = patch(json!({"status": "published"})).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    for at in [json!("2020-01-01T00:00:00Z"), Value::Null] {
        let body = json!({"status": "scheduled", "publishedAt": at, "blocks": blocks(10)});
        assert_eq!(patch(body).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let body = json!({"status": "scheduled", "publishedAt": "2100-01-01T00:00:00Z",
                      "blocks": blocks(450), "excerpt": "[QISQA]"});
    let scheduled = patch(body).await;
    assert_eq!(scheduled.status, StatusCode::OK);
    assert_eq!(scheduled.json["article"]["status"], "scheduled");
    assert_eq!(
        scheduled.json["article"]["publishedAt"],
        "2100-01-01T00:00:00Z"
    );
    assert_eq!(scheduled.json["readMinutes"], 3);
    assert!(!visible().await);

    let published = patch(json!({"status": "published", "slug": "falco-qoidalarini-yozish"})).await;
    assert_eq!(published.status, StatusCode::OK);
    assert_eq!(published.json["article"]["status"], "published");
    assert!(visible().await);
    let date = published.json["article"]["publishedAt"].clone();
    let moved = patch(json!({"slug": "boshqa"})).await;
    assert_eq!(
        moved.status,
        StatusCode::CONFLICT,
        "readers have the address"
    );
    let emptied = patch(json!({"blocks": []})).await;
    assert_eq!(emptied.status, StatusCode::UNPROCESSABLE_ENTITY);

    assert_eq!(
        patch(json!({"status": "draft"})).await.status,
        StatusCode::OK
    );
    assert!(!visible().await);
    let again = patch(json!({"status": "published", "title": "Yangi nom"})).await;
    assert_eq!(
        again.json["article"]["publishedAt"], date,
        "the first date stays"
    );
    let shown = ctx.get(&uri).await;
    assert_eq!(shown.json, again.json);
    assert_eq!(shown.json["article"]["title"], "Yangi nom");
    assert_eq!(shown.json["excerpt"], "[QISQA]");

    // A scheduled article whose time has come is simply published.
    sqlx::query("UPDATE catalog.articles SET status = 'scheduled'")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert!(visible().await);
    assert_eq!(ctx.get(ARTICLES).await.json[0]["status"], "published");
    let actions = audit_actions(&ctx.db.pool).await;
    assert_eq!(actions.len(), 5, "{actions:?}");
}

#[tokio::test]
async fn invalid_article_data_is_refused() {
    let ctx = setup().await;
    let with = |key: &str, value: Value| {
        let mut body = new_article();
        body[key] = value;
        body
    };
    for body in [
        json!({}),
        with("title", json!("Ғоя")),
        with("tag", json!("cooking")),
        with("authorName", json!("")),
        with("slug", json!("a b")),
        with("excerpt", json!("x".repeat(501))),
        with("blocks", json!([{"type": "img", "src": "x"}])),
        with("blocks", json!([{"type": "p", "text": " "}])),
        with("status", json!("published")),
    ] {
        let res = ctx.post(ARTICLES, Some(body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    assert!(audit_actions(&ctx.db.pool).await.is_empty());
    assert_eq!(
        ctx.post(ARTICLES, Some(new_article())).await.status,
        StatusCode::CREATED
    );
    let taken = ctx.post(ARTICLES, Some(new_article())).await;
    assert_eq!(taken.status, StatusCode::CONFLICT);
    let unknown = format!("{ARTICLES}/{}", Uuid::now_v7());
    assert_eq!(ctx.get(&unknown).await.status, StatusCode::NOT_FOUND);
    let res = ctx
        .send(Method::PATCH, &unknown, Some(json!({"title": "x"})))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}
