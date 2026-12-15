//! Live lessons in the admin app: choosing the provider, going on air, and the audit trail.

use axum::http::{Method, StatusCode};
use live::provider::LiveProviderError;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{Ctx, audit_outcomes, profile, setup};

const LIVE: &str = "/api/v1/admin/live";

fn draft(teacher: Uuid, provider: &str) -> Value {
    json!({"teacherId": teacher, "title": "[JONLI DARS]", "startsAt": "2100-01-01T10:00:00+05:00",
           "durationMin": 60, "provider": provider})
}

async fn planned(ctx: &Ctx) -> String {
    let teacher = profile(&ctx.db.pool, "[OʻQITUVCHI]", "teacher@example.test").await;
    let made = ctx.post(LIVE, Some(draft(teacher, "bbb"))).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    assert_eq!(made.json["teacherId"], json!(teacher));
    assert_eq!(made.json["teacherName"], "[OʻQITUVCHI]");
    assert_eq!(made.json["startsAt"], "2100-01-01T05:00:00Z");
    assert_eq!(made.json["provider"], "bbb");
    assert_eq!(made.json["providerSessionId"], Value::Null);
    format!("{LIVE}/{}", made.json["id"].as_str().unwrap())
}

#[tokio::test]
async fn an_administrator_runs_a_lesson_of_a_teacher() {
    let ctx = setup().await;
    let options = ctx.get(&format!("{LIVE}/providers")).await.json;
    assert_eq!(
        options,
        json!([{"provider": "youtube", "available": false}, {"provider": "bbb", "available": true}])
    );
    let uri = planned(&ctx).await;
    let listed = ctx
        .get(&format!(
            "{LIVE}?from=2099-12-31T00:00:00Z&to=2100-01-02T00:00:00Z"
        ))
        .await;
    assert_eq!(listed.json.as_array().unwrap().len(), 1);
    assert_eq!(listed.json[0], ctx.get(&uri).await.json);

    let started = ctx.post(&format!("{uri}/start"), None).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.json);
    assert_eq!(started.json["state"], "live");
    assert!(started.json["providerSessionId"].is_string());
    let late = ctx.post(&format!("{uri}/cancel"), None).await;
    assert_eq!(late.status, StatusCode::CONFLICT);
    let ended = ctx.post(&format!("{uri}/end"), None).await;
    assert_eq!(ended.json["state"], "ended");

    let target = uri.replace("/api/v1/admin/live/", "live:");
    let entry = |action: &str| (action.to_owned(), target.clone(), "done".to_owned());
    assert_eq!(
        audit_outcomes(&ctx.db.pool).await,
        [entry("live.create"), entry("live.start"), entry("live.end")]
    );
}

#[tokio::test]
async fn a_failure_of_the_provider_is_in_the_audit_log() {
    let ctx = setup().await;
    let uri = planned(&ctx).await;
    let outage = std::io::Error::other("down").into();
    ctx.bbb.fail_next(LiveProviderError::Unavailable(outage));
    let start = ctx.post(&format!("{uri}/start"), None).await;
    assert_eq!(start.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(ctx.get(&uri).await.json["state"], "scheduled");
    let cancelled = ctx.post(&format!("{uri}/cancel"), None).await;
    assert_eq!(cancelled.json["state"], "cancelled");
    let outcomes: Vec<_> = audit_outcomes(&ctx.db.pool)
        .await
        .into_iter()
        .map(|(action, _, outcome)| (action, outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("live.create", "done"),
            ("live.start", "failed"),
            ("live.cancel", "done")
        ]
        .map(|(action, outcome)| (action.to_owned(), outcome.to_owned()))
    );
}

#[tokio::test]
async fn invalid_lessons_are_refused_without_a_trace() {
    let ctx = setup().await;
    let teacher = profile(&ctx.db.pool, "[OʻQITUVCHI]", "teacher@example.test").await;
    for (body, field) in [
        (draft(Uuid::now_v7(), "bbb"), "teacherId"),
        (draft(teacher, "youtube"), "provider"),
    ] {
        let refused = ctx.post(LIVE, Some(body)).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.json["errors"][0]["field"], field);
    }
    let missing = format!("{LIVE}/{}", Uuid::now_v7());
    assert_eq!(ctx.get(&missing).await.status, StatusCode::NOT_FOUND);
    let patched = ctx.send(Method::PATCH, &missing, Some(json!({}))).await;
    assert_eq!(patched.status, StatusCode::NOT_FOUND);
    let started = ctx.post(&format!("{missing}/start"), None).await;
    assert_eq!(started.status, StatusCode::NOT_FOUND);
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());

    let teacher = ctx.issuer.token(teacher, &["teacher"]);
    let foreign = ctx.client.get(LIVE, Some(&teacher)).await;
    assert_eq!(foreign.status, StatusCode::FORBIDDEN);
}
