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

#[tokio::test]
async fn lessons_keep_their_settings_and_class_ids_are_checked() {
    let ctx = setup().await;
    let teacher = profile(&ctx.db.pool, "[OʻQITUVCHI]", "teacher@example.test").await;
    let mut body = draft(teacher, "bbb");
    body["access"] = json!("public");
    body["description"] = json!("Tarmoq siyosatlari");
    body["courseId"] = json!(Uuid::nil());
    body["record"] = json!(false);
    let made = ctx.post(LIVE, Some(body)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    assert_eq!(made.json["access"], "public");
    assert_eq!(made.json["classId"], Value::Null);
    assert_eq!(made.json["peakViewers"], Value::Null, "not on air yet");
    assert_eq!(made.json["recordingUrl"], Value::Null);
    let uri = format!("{LIVE}/{}", made.json["id"].as_str().unwrap());

    // This server's admin app has no classroom to look classes up in: every class is unknown.
    let mut in_class = draft(teacher, "bbb");
    in_class["access"] = json!("class");
    let refused = ctx.post(LIVE, Some(in_class.clone())).await;
    assert_eq!(refused.json["errors"][0]["field"], "classId");
    in_class["classId"] = json!(Uuid::now_v7());
    let refused = ctx.post(LIVE, Some(in_class)).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.json["errors"][0]["code"], "unknown");
    let moved = ctx
        .send(
            Method::PATCH,
            &uri,
            Some(json!({"classId": Uuid::now_v7()})),
        )
        .await;
    assert_eq!(moved.status, StatusCode::UNPROCESSABLE_ENTITY);
    let closed = ctx
        .send(Method::PATCH, &uri, Some(json!({"access": "class"})))
        .await;
    assert_eq!(closed.json["errors"][0]["field"], "classId");

    let changed = ctx
        .send(
            Method::PATCH,
            &uri,
            Some(json!({"access": "signed_in", "record": true})),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.json);
    assert_eq!(changed.json["access"], "signed_in");
    let started = ctx.post(&format!("{uri}/start"), None).await;
    assert_eq!(started.json["peakViewers"], 0);
    ctx.post(&format!("{uri}/end"), None).await;
    let id: Uuid = made.json["id"].as_str().unwrap().parse().unwrap();
    sqlx::query(
        "UPDATE live.lectures SET state = 'recording_ready', recording_url = $2 WHERE id = $1",
    )
    .bind(id)
    .bind("https://live.invalid/recording/1")
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let ready = ctx.get(&uri).await.json;
    assert_eq!(ready["state"], "recording_ready");
    assert_eq!(ready["recordingUrl"], "https://live.invalid/recording/1");
}

#[tokio::test]
async fn the_numbers_count_this_month_in_tashkent() {
    let ctx = setup().await;
    let empty = ctx.get(&format!("{LIVE}/stats")).await;
    assert_eq!(empty.status, StatusCode::OK, "{}", empty.json);
    assert_eq!(
        empty.json,
        json!({"monthLessons": 0, "watchMinutes": 0, "recordings": 0, "recordingMinutes": 0})
    );
    let teacher = Uuid::now_v7();
    for (state, starts, watched, on_air_min) in [
        ("scheduled", "now() + interval '1 minute'", 0, None),
        ("cancelled", "now() + interval '1 minute'", 0, None),
        ("recording_ready", "now()", 40, Some(90)),
        (
            "recording_ready",
            "now() - interval '40 days'",
            25,
            Some(30),
        ),
        ("ended", "now()", 15, Some(10)),
    ] {
        let (session, started, ended, url) = match on_air_min {
            Some(minutes) => (
                "concat('s-', gen_random_uuid())".to_owned(),
                "now()".to_owned(),
                format!("now() + interval '{minutes} minutes 20 seconds'"),
                if state == "recording_ready" {
                    "'https://live.invalid/r'"
                } else {
                    "NULL"
                },
            ),
            None => (
                "NULL".to_owned(),
                "NULL".to_owned(),
                "NULL".to_owned(),
                "NULL",
            ),
        };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO live.lectures
               (id, title, teacher_id, starts_at, duration_min, state, provider,
                provider_session_id, started_at, ended_at, recording_url, watch_minutes)
             VALUES (gen_random_uuid(), 'Dars', $1, {starts}, 60, '{state}', 'bbb',
                     {session}, {started}, {ended}, {url}, {watched})"
        )))
        .bind(teacher)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    }
    let stats = ctx.get(&format!("{LIVE}/stats")).await.json;
    assert_eq!(
        stats,
        json!({"monthLessons": 3, "watchMinutes": 55, "recordings": 2, "recordingMinutes": 120})
    );
    let teacher_token = ctx.issuer.token(teacher, &["teacher"]);
    let refused = ctx
        .client
        .get(&format!("{LIVE}/stats"), Some(&teacher_token))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}
