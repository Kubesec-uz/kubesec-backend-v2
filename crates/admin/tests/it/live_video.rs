//! What a lesson's YouTube video becomes after the lesson (step 22, 1.5) in the admin app: the
//! setting, the lesson's own choice, "Hide on YouTube", the problems, and the audit trail.

use std::sync::Arc;

use admin::PgAdmin;
use axum::http::{Method, StatusCode};
use live::domain::LiveProviderKind;
use live::fake::FakeLiveProvider;
use live::provider::LiveProviders;
use live::providers::video::VideoChanges;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{Ctx, audit_outcomes, profile, setup_with};

const LIVE: &str = "/api/v1/admin/live";

struct Videos {
    ctx: Ctx,
    youtube: Arc<FakeLiveProvider>,
    worker: VideoChanges,
    teacher: Uuid,
}

async fn videos() -> Videos {
    let youtube = Arc::new(FakeLiveProvider::new(LiveProviderKind::Youtube));
    let providers = LiveProviders::default().with(LiveProviderKind::Youtube, youtube.clone());
    let ctx = setup_with(providers.clone(), |_| None).await;
    let pool = ctx.db.pool.clone();
    let worker = VideoChanges::new(pool.clone(), providers, Arc::new(PgAdmin::new(pool)));
    let teacher = profile(&ctx.db.pool, "[OʻQITUVCHI]", "teacher@example.test").await;
    Videos {
        ctx,
        youtube,
        worker,
        teacher,
    }
}

impl Videos {
    async fn planned(&self, after: Value) -> String {
        let body = json!({"teacherId": self.teacher, "title": "[JONLI DARS]",
                          "startsAt": "2100-01-01T10:00:00+05:00", "durationMin": 60,
                          "provider": "youtube", "videoAfterLesson": after});
        let made = self.ctx.post(LIVE, Some(body)).await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        format!("{LIVE}/{}", made.json["id"].as_str().unwrap())
    }

    async fn on_air(&self, after: Value) -> String {
        let uri = self.planned(after).await;
        let started = self.ctx.post(&format!("{uri}/start"), None).await;
        assert_eq!(started.status, StatusCode::OK, "{}", started.json);
        uri
    }

    async fn outcomes(&self, uri: &str) -> Vec<(String, String)> {
        let target = uri.replace("/api/v1/admin/live/", "live:");
        audit_outcomes(&self.ctx.db.pool)
            .await
            .into_iter()
            .filter(|(_, of, _)| *of == target)
            .map(|(action, _, outcome)| (action, outcome))
            .collect()
    }
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(a, b): &(&str, &str)| ((*a).to_owned(), (*b).to_owned());
    expected.iter().map(owned).collect()
}

#[tokio::test]
async fn the_setting_is_private_until_an_administrator_changes_it() {
    let v = videos().await;
    let settings = format!("{LIVE}/settings");
    assert_eq!(
        v.ctx.get(&settings).await.json,
        json!({"videoAfterLesson": "private"})
    );
    let uri = v.planned(Value::Null).await;
    assert_eq!(
        v.ctx.get(&uri).await.json["videoAfterLesson"],
        json!({"choice": null, "default": "private", "effective": "private"})
    );
    let public = json!({"videoAfterLesson": "public"});
    let refused = v.ctx.send(Method::PUT, &settings, Some(public)).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unlisted = json!({"videoAfterLesson": "unlisted"});
    let changed = v
        .ctx
        .send(Method::PUT, &settings, Some(unlisted.clone()))
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.json);
    assert_eq!(v.ctx.get(&settings).await.json, unlisted);
    let listed = v.ctx.get(&uri).await.json;
    assert_eq!(listed["videoAfterLesson"]["effective"], "unlisted");
    let entry = (
        "live.settings".to_owned(),
        "live:settings".to_owned(),
        "done".to_owned(),
    );
    assert!(audit_outcomes(&v.ctx.db.pool).await.contains(&entry));

    // A lesson's own choice wins, from planning on.
    let own = v.planned(json!("private")).await;
    let own = v.ctx.get(&own).await.json;
    assert_eq!(own["videoAfterLesson"]["choice"], "private");
    assert_eq!(own["videoAfterLesson"]["effective"], "private");
    let edited = v
        .ctx
        .send(
            Method::PATCH,
            &uri,
            Some(json!({"videoAfterLesson": "private"})),
        )
        .await;
    assert_eq!(edited.json["videoAfterLesson"]["effective"], "private");
}

#[tokio::test]
async fn a_change_that_failed_is_listed_and_tried_again() {
    let v = videos().await;
    let problems = format!("{LIVE}/video-problems");
    assert_eq!(v.ctx.get(&problems).await.json, json!([]));
    let uri = v.on_air(Value::Null).await;
    v.ctx.post(&format!("{uri}/end"), None).await;
    v.youtube.videos_down(true);
    v.worker.run(10).await.unwrap();
    let listed = v.ctx.get(&problems).await.json;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["title"], "[JONLI DARS]");
    assert_eq!(listed[0]["change"]["state"], "pending");
    // The last of the attempts.
    sqlx::query("UPDATE live.video_changes SET attempts = 9, next_attempt_at = now()")
        .execute(&v.ctx.db.pool)
        .await
        .unwrap();
    v.worker.run(10).await.unwrap();
    let listed = v.ctx.get(&problems).await.json;
    assert_eq!(listed[0]["change"]["state"], "failed");
    assert_eq!(listed[0]["change"]["problem"], "unavailable");
    let detail = listed[0]["change"]["detail"].as_str().unwrap();
    assert!(detail.contains("down"), "{detail}");

    // Still down, then back.
    let retry = format!("{uri}/video/retry");
    let again = v.ctx.post(&retry, None).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.json);
    assert_eq!(again.json["change"]["state"], "pending");
    v.youtube.videos_down(false);
    let made = v.ctx.post(&retry, None).await.json;
    assert_eq!(made["change"]["state"], "done");
    assert_eq!(made["privacy"], "private");
    assert_eq!(v.ctx.get(&problems).await.json, json!([]));
    assert_eq!(v.ctx.post(&retry, None).await.status, StatusCode::CONFLICT);
    assert_eq!(
        v.outcomes(&uri).await,
        pairs(&[
            ("live.create", "done"),
            ("live.start", "done"),
            ("live.end", "done"),
            ("live.video_privacy", "failed"),
            ("live.video_retry", "done"),
            ("live.video_retry", "done"),
            ("live.video_privacy", "done"),
        ])
    );
    // The server's own entries name the server, and no entry holds a key.
    let (own, keys): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE action = 'live.video_privacy' AND actor_id = $1),
                count(*) FILTER (WHERE details::text ILIKE '%key%')
         FROM admin.audit_log",
    )
    .bind(Uuid::nil())
    .fetch_one(&v.ctx.db.pool)
    .await
    .unwrap();
    assert_eq!((own, keys), (2, 0));
}

#[tokio::test]
async fn an_administrator_hides_and_shares_any_lessons_video() {
    let v = videos().await;
    let uri = v.on_air(json!("unlisted")).await;
    let hide = format!("{uri}/video/hide");
    let warned = v.ctx.post(&hide, Some(json!({}))).await;
    assert_eq!(warned.status, StatusCode::CONFLICT);
    assert_eq!(warned.json["code"], "lesson-on-air");
    let hidden = v.ctx.post(&hide, Some(json!({"confirmLive": true}))).await;
    assert_eq!(hidden.json["privacy"], "private", "{}", hidden.json);
    v.ctx.post(&format!("{uri}/end"), None).await;
    v.worker.run(10).await.unwrap();
    let video = format!("{uri}/video");
    let seen = v.ctx.get(&video).await.json;
    assert_eq!(seen["privacy"], "private");
    assert_eq!(seen["afterLesson"]["choice"], "private");
    let share = json!({"afterLesson": "unlisted"});
    let shared = v.ctx.send(Method::PUT, &video, Some(share)).await;
    assert_eq!(shared.json["privacy"], "unlisted", "{}", shared.json);
    assert_eq!(v.ctx.get(&uri).await.json["state"], "recording_ready");

    // Nobody else comes in here, the lesson's own teacher neither (hers is /live).
    let teacher = v.ctx.issuer.token(v.teacher, &["teacher"]);
    for (method, path, body) in [
        (Method::GET, video.clone(), None),
        (
            Method::PUT,
            video.clone(),
            Some(json!({"afterLesson": null})),
        ),
        (Method::POST, hide.clone(), Some(json!({}))),
        (Method::POST, format!("{uri}/video/retry"), None),
        (Method::GET, format!("{LIVE}/video-problems"), None),
        (
            Method::PUT,
            format!("{LIVE}/settings"),
            Some(json!({"videoAfterLesson": "unlisted"})),
        ),
    ] {
        let refused = v
            .ctx
            .client
            .json(method.clone(), &path, Some(&teacher), body)
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let missing = format!("{LIVE}/{}/video", Uuid::now_v7());
    assert_eq!(v.ctx.get(&missing).await.status, StatusCode::NOT_FOUND);
}
