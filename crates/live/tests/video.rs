//! A lesson's YouTube video after the lesson (step 22, 1.5): the setting and the lesson's own
//! choice, "Hide on YouTube", the worker's retries, and who may see any of it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use axum::http::{Method, StatusCode};
use live::app::{LiveAdmin as _, LiveSettings};
use live::domain::{VideoAfterLesson, VideoPrivacy};
use live::provider::LiveProviderError;
use serde_json::{Value, json};
use uuid::Uuid;

use support::{ADMIN_ROLE, Ctx, LIVE, draft, id_of, in_minutes, profile, setup};

async fn session(ctx: &Ctx, uri: &str) -> String {
    sqlx::query_scalar("SELECT provider_session_id FROM live.lectures WHERE id = $1")
        .bind(id_of(uri))
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap()
}

/// What the (fake) provider itself says.
async fn at_youtube(ctx: &Ctx, uri: &str) -> VideoPrivacy {
    use live::provider::LiveProvider as _;
    let session = session(ctx, uri).await;
    ctx.youtube.privacy(&session).await.unwrap().unwrap()
}

async fn video(ctx: &Ctx, uri: &str) -> Value {
    let answer = ctx
        .teacher(Method::GET, &format!("{uri}/video"), None)
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.json);
    answer.json
}

async fn choose(ctx: &Ctx, uri: &str, choice: Value) -> Value {
    let body = json!({ "afterLesson": choice });
    let answer = ctx
        .teacher(Method::PUT, &format!("{uri}/video"), Some(body))
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.json);
    answer.json
}

async fn hide(ctx: &Ctx, uri: &str, body: Value) -> platform::testing::TestResponse {
    ctx.teacher(Method::POST, &format!("{uri}/video/hide"), Some(body))
        .await
}

async fn set_default(ctx: &Ctx, after: VideoAfterLesson) {
    let mut conn = ctx.db.pool.acquire().await.unwrap();
    let settings = LiveSettings {
        video_after_lesson: after,
    };
    ctx.live.set_settings(&mut conn, settings).await.unwrap();
}

/// Taught and ended; the worker has not run yet.
async fn ended(ctx: &Ctx, extra: Value) -> String {
    let uri = ctx.on_air(extra).await;
    let done = ctx.post(&format!("{uri}/end")).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json);
    uri
}

/// The next retry is due now.
async fn time_passes(ctx: &Ctx) {
    sqlx::query("UPDATE live.video_changes SET next_attempt_at = now() WHERE state = 'pending'")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn after_the_lesson_the_video_is_private_and_no_recording_is_offered() {
    let ctx = setup().await;
    let uri = ctx.on_air(json!({"access": "public"})).await;
    assert_eq!(video(&ctx, &uri).await["privacy"], "unlisted");
    assert_eq!(video(&ctx, &uri).await["change"], Value::Null);
    assert_eq!(ctx.learner(&uri).await.json["recordingExpected"], false);
    ctx.post(&format!("{uri}/end")).await;

    // The end is recorded together with the wish; the worker makes it.
    let waiting = video(&ctx, &uri).await;
    assert_eq!(waiting["privacy"], "unlisted");
    assert_eq!(waiting["change"]["state"], "pending");
    assert_eq!(waiting["change"]["target"], "private");
    assert_eq!(ctx.worker.run(10).await.unwrap(), 1);
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Private);
    let made = video(&ctx, &uri).await;
    assert_eq!(made["privacy"], "private");
    assert_eq!(made["simulated"], true);
    assert_eq!(made["canHide"], false);
    assert_eq!(made["change"]["state"], "done");
    assert_eq!(
        made["afterLesson"],
        json!({"choice": null, "default": "private", "effective": "private"})
    );
    assert_eq!(ctx.worker.run(10).await.unwrap(), 0, "nothing left to do");
    assert_eq!(
        ctx.audit.actions(),
        [("live.video_privacy", None, false)],
        "the server's own change is audited"
    );

    // A private video does not play on our page: no poll, no callback and no route offers it.
    assert_eq!(ctx.live.poll_recordings(10).await.unwrap(), 0);
    let url = "https://live.invalid/recording/x";
    assert!(!ctx.live.recording_ready(id_of(&uri), url).await.unwrap());
    let seen = ctx.learner(&uri).await.json;
    assert_eq!(seen["state"], "ended");
    assert_eq!(seen["recordingUrl"], Value::Null);
    assert_eq!(seen["recordingExpected"], false);
    let recording = ctx.learner(&format!("{uri}/recording")).await;
    assert_eq!(recording.json["url"], Value::Null);
}

#[tokio::test]
async fn a_lesson_follows_the_setting_or_its_own_choice() {
    let ctx = setup().await;
    for (default, choice, expected) in [
        (VideoAfterLesson::Private, json!(null), "private"),
        (VideoAfterLesson::Unlisted, json!(null), "unlisted"),
        (VideoAfterLesson::Private, json!("unlisted"), "unlisted"),
        (VideoAfterLesson::Unlisted, json!("private"), "private"),
    ] {
        let case = format!("default {default}, choice {choice}");
        set_default(&ctx, default).await;
        let settings = ctx
            .teacher(Method::GET, &format!("{LIVE}/settings"), None)
            .await;
        assert_eq!(settings.json["videoAfterLesson"], default.as_str());
        let uri = ctx.on_air(json!({"videoAfterLesson": choice})).await;
        let mine = ctx.teacher(Method::GET, &uri, None).await.json;
        assert_eq!(
            mine["videoAfterLesson"],
            json!({"choice": choice, "default": default.as_str(), "effective": expected}),
            "{case}"
        );
        assert_eq!(
            ctx.learner(&uri).await.json["recordingExpected"],
            expected == "unlisted",
            "{case}"
        );
        assert_eq!(
            at_youtube(&ctx, &uri).await,
            VideoPrivacy::Unlisted,
            "{case}: on air"
        );
        ctx.post(&format!("{uri}/end")).await;
        ctx.worker.run(10).await.unwrap();
        assert_eq!(at_youtube(&ctx, &uri).await.as_str(), expected, "{case}");
        let seen = ctx.learner(&uri).await.json;
        let state = if expected == "unlisted" {
            "recording_ready"
        } else {
            "ended"
        };
        assert_eq!(seen["state"], state, "{case}");
        // The setting of later lessons leaves this one alone.
        set_default(&ctx, VideoAfterLesson::Private).await;
        ctx.worker.run(10).await.unwrap();
        assert_eq!(at_youtube(&ctx, &uri).await.as_str(), expected, "{case}");
    }
}

#[tokio::test]
async fn the_choice_can_change_while_planning_and_on_air() {
    let ctx = setup().await;
    let uri = ctx.planned("youtube").await;
    let effective = |lesson: Value| lesson["videoAfterLesson"]["effective"].clone();
    let patched = ctx
        .teacher(
            Method::PATCH,
            &uri,
            Some(json!({"videoAfterLesson": "unlisted"})),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.json);
    assert_eq!(effective(patched.json), "unlisted");
    let other = ctx
        .teacher(Method::PATCH, &uri, Some(json!({"title": "[YANGI]"})))
        .await;
    assert_eq!(effective(other.json), "unlisted", "kept when left out");
    let back = ctx
        .teacher(Method::PATCH, &uri, Some(json!({"videoAfterLesson": null})))
        .await;
    assert_eq!(back.json["videoAfterLesson"]["choice"], Value::Null);
    let wrong = ctx
        .teacher(
            Method::PATCH,
            &uri,
            Some(json!({"videoAfterLesson": "public"})),
        )
        .await;
    assert!(wrong.status.is_client_error());

    ctx.post(&format!("{uri}/start")).await;
    let chosen = choose(&ctx, &uri, json!("unlisted")).await;
    assert_eq!(chosen["afterLesson"]["effective"], "unlisted");
    assert_eq!(chosen["change"], Value::Null, "it waits for the end");
    ctx.post(&format!("{uri}/end")).await;
    ctx.worker.run(10).await.unwrap();
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Unlisted);
    assert_eq!(ctx.learner(&uri).await.json["state"], "recording_ready");
}

#[tokio::test]
async fn a_choice_after_the_lesson_changes_the_video_and_the_recording_comes_back() {
    let ctx = setup().await;
    let uri = ended(&ctx, json!({})).await;
    ctx.worker.run(10).await.unwrap();
    // Long over: the recording poll would not ask about it any more.
    sqlx::query("UPDATE live.lectures SET ended_at = now() - interval '30 days' WHERE id = $1")
        .bind(id_of(&uri))
        .execute(&ctx.db.pool)
        .await
        .unwrap();

    let shared = choose(&ctx, &uri, json!("unlisted")).await;
    assert_eq!(shared["privacy"], "unlisted");
    assert_eq!(shared["change"]["state"], "done");
    let seen = ctx.learner(&uri).await.json;
    assert_eq!(seen["state"], "recording_ready");
    assert!(seen["recordingUrl"].is_string());
    let signed_out = ctx.anonymous(Method::GET, &uri).await.json;
    assert_eq!(
        signed_out["recordingUrl"],
        Value::Null,
        "the access rule holds"
    );

    let hidden = choose(&ctx, &uri, json!("private")).await;
    assert_eq!(hidden["privacy"], "private");
    let seen = ctx.learner(&uri).await.json;
    assert_eq!(seen["state"], "ended");
    assert_eq!(seen["recordingUrl"], Value::Null);

    // Back to the setting, which is `unlisted` by now.
    set_default(&ctx, VideoAfterLesson::Unlisted).await;
    assert_eq!(video(&ctx, &uri).await["privacy"], "private");
    let inherited = choose(&ctx, &uri, json!(null)).await;
    assert_eq!(inherited["privacy"], "unlisted");
    assert_eq!(ctx.learner(&uri).await.json["state"], "recording_ready");
    let chosen = ctx
        .audit
        .actions()
        .into_iter()
        .filter(|(action, actor, _)| *action == "live.video_after" && *actor == Some(ctx.teacher))
        .count();
    assert_eq!(chosen, 3);
}

#[tokio::test]
async fn a_recording_that_is_not_ready_when_the_video_is_shared_is_found_later() {
    let ctx = setup().await;
    let uri = ended(&ctx, json!({})).await;
    ctx.worker.run(10).await.unwrap();
    sqlx::query("UPDATE live.lectures SET ended_at = now() - interval '30 days' WHERE id = $1")
        .bind(id_of(&uri))
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    choose(&ctx, &uri, json!("unlisted")).await;
    // As if YouTube had not had it yet.
    sqlx::query("UPDATE live.lectures SET state = 'ended', recording_url = NULL WHERE id = $1")
        .bind(id_of(&uri))
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(ctx.learner(&uri).await.json["recordingExpected"], true);
    assert_eq!(ctx.live.poll_recordings(10).await.unwrap(), 1);
    assert_eq!(ctx.learner(&uri).await.json["state"], "recording_ready");
}

#[tokio::test]
async fn hiding_a_shared_video_holds_until_somebody_shares_it_again() {
    let ctx = setup().await;
    let uri = ended(&ctx, json!({"videoAfterLesson": "unlisted"})).await;
    ctx.worker.run(10).await.unwrap();
    assert_eq!(ctx.learner(&uri).await.json["state"], "recording_ready");
    assert_eq!(video(&ctx, &uri).await["canHide"], true);

    let hidden = hide(&ctx, &uri, json!({})).await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.json);
    assert_eq!(hidden.json["privacy"], "private");
    assert_eq!(hidden.json["afterLesson"]["choice"], "private");
    assert_eq!(ctx.learner(&uri).await.json["recordingUrl"], Value::Null);
    set_default(&ctx, VideoAfterLesson::Unlisted).await;
    ctx.worker.run(10).await.unwrap();
    ctx.live.poll_recordings(10).await.unwrap();
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Private);
    assert_eq!(ctx.learner(&uri).await.json["state"], "ended");

    choose(&ctx, &uri, json!("unlisted")).await;
    assert_eq!(ctx.learner(&uri).await.json["state"], "recording_ready");
}

#[tokio::test]
async fn hiding_on_air_warns_first_and_the_end_does_not_undo_it() {
    let ctx = setup().await;
    let uri = ctx
        .on_air(json!({"videoAfterLesson": "unlisted", "startsAt": in_minutes(10)}))
        .await;
    let warned = hide(&ctx, &uri, json!({})).await;
    assert_eq!(warned.status, StatusCode::CONFLICT);
    assert_eq!(warned.json["code"], "lesson-on-air");
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Unlisted);
    assert!(
        ctx.audit.actions().is_empty(),
        "a warning changes nothing, so it leaves no trace"
    );
    assert_eq!(
        ctx.learner(&format!("{uri}/join")).await.status,
        StatusCode::OK
    );

    let hidden = hide(&ctx, &uri, json!({"confirmLive": true})).await;
    assert_eq!(hidden.json["privacy"], "private");
    assert_eq!(ctx.learner(&uri).await.json["state"], "live");
    let join = ctx.learner(&format!("{uri}/join")).await;
    assert_eq!(join.status, StatusCode::CONFLICT);
    // The key of a video that is not unlisted is not handed out, on air either.
    let key = ctx.post(&format!("{uri}/stream-key")).await;
    assert_eq!(key.status, StatusCode::CONFLICT);
    assert_eq!(key.json["code"], "video-not-unlisted");

    ctx.post(&format!("{uri}/end")).await;
    ctx.worker.run(10).await.unwrap();
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Private);
    assert_eq!(ctx.learner(&uri).await.json["state"], "ended");

    // Hidden on air, then deliberately shared before the end: hidden until the end, shared after.
    let uri = ctx.on_air(json!({})).await;
    hide(&ctx, &uri, json!({"confirmLive": true})).await;
    choose(&ctx, &uri, json!("unlisted")).await;
    ctx.worker.run(10).await.unwrap();
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Private);
    ctx.post(&format!("{uri}/end")).await;
    ctx.worker.run(10).await.unwrap();
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Unlisted);
}

#[tokio::test]
async fn a_failing_provider_is_asked_again_then_given_up_and_can_be_retried() {
    let ctx = setup().await;
    let uri = ended(&ctx, json!({})).await;
    ctx.youtube.videos_down(true);
    assert_eq!(ctx.worker.run(10).await.unwrap(), 1);
    assert_eq!(ctx.worker.run(10).await.unwrap(), 0, "it waits first");
    let broken = video(&ctx, &uri).await;
    assert_eq!(broken["privacy"], Value::Null);
    assert_eq!(broken["problem"], "unavailable", "it says so");
    assert_eq!(broken["change"]["state"], "pending");
    assert_eq!(broken["change"]["problem"], "unavailable");
    assert_eq!(broken["change"]["attempts"], 1);
    assert!(broken["change"]["nextAttemptAt"].is_string());
    assert_eq!(
        broken["change"]["detail"],
        Value::Null,
        "not for the teacher"
    );
    assert!(ctx.audit.actions().is_empty(), "not decided yet");

    // Longer and longer waits.
    let wait = || async {
        sqlx::query_scalar::<_, f64>(
            "SELECT extract(epoch FROM next_attempt_at - now())::float8 FROM live.video_changes",
        )
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap()
    };
    let mut last = wait().await;
    assert!((20.0..=30.0).contains(&last), "{last}");
    for attempt in 2..=9 {
        time_passes(&ctx).await;
        assert_eq!(ctx.worker.run(10).await.unwrap(), 1, "attempt {attempt}");
        let next = wait().await;
        assert!(next > last - 5.0, "attempt {attempt}: {next} after {last}");
        last = next;
    }
    assert_eq!(video(&ctx, &uri).await["change"]["state"], "pending");
    time_passes(&ctx).await;
    ctx.worker.run(10).await.unwrap();
    let given_up = video(&ctx, &uri).await;
    assert_eq!(given_up["change"]["state"], "failed");
    assert_eq!(given_up["change"]["attempts"], 10);
    assert_eq!(given_up["change"]["nextAttemptAt"], Value::Null);
    assert_eq!(ctx.audit.actions(), [("live.video_privacy", None, true)]);
    time_passes(&ctx).await;
    assert_eq!(ctx.worker.run(10).await.unwrap(), 0);

    // The administrators see it, with the provider's words, and try again.
    let problems = ctx.live.video_problems().await.unwrap();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].lesson_id, id_of(&uri));
    assert_eq!(problems[0].title.as_deref(), Some("[JONLI DARS]"));
    assert!(
        problems[0]
            .change
            .detail
            .as_deref()
            .unwrap()
            .contains("down")
    );
    ctx.youtube.videos_down(false);
    let admin = Uuid::now_v7();
    let retried = ctx.live.retry_video(admin, id_of(&uri)).await.unwrap();
    assert_eq!(retried.privacy, Some(VideoPrivacy::Private));
    assert!(ctx.live.video_problems().await.unwrap().is_empty());
    assert_eq!(
        ctx.audit.actions()[1..],
        [
            ("live.video_retry", Some(admin), false),
            ("live.video_privacy", None, false)
        ]
    );
    assert!(ctx.live.retry_video(admin, id_of(&uri)).await.is_err());
}

#[tokio::test]
async fn hiding_while_youtube_is_down_is_finished_by_the_worker() {
    let ctx = setup().await;
    let uri = ended(&ctx, json!({"videoAfterLesson": "unlisted"})).await;
    ctx.worker.run(10).await.unwrap();
    ctx.youtube.videos_down(true);
    let hidden = hide(&ctx, &uri, json!({})).await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.json);
    assert_eq!(hidden.json["change"]["state"], "pending");
    assert_eq!(hidden.json["change"]["problem"], "unavailable");
    assert_eq!(
        ctx.learner(&uri).await.json["recordingUrl"],
        Value::Null,
        "our page stops offering it at once"
    );
    ctx.youtube.videos_down(false);
    time_passes(&ctx).await;
    ctx.worker.run(10).await.unwrap();
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Private);
}

#[tokio::test]
async fn a_cancelled_lessons_broadcast_is_deleted_even_when_youtube_was_down() {
    let ctx = setup().await;
    let uri = ctx.planned("youtube").await;
    ctx.teacher(Method::GET, &format!("{uri}/studio"), None)
        .await;
    ctx.youtube.videos_down(true);
    let cancelled = ctx.post(&format!("{uri}/cancel")).await;
    assert_eq!(cancelled.json["state"], "cancelled", "{}", cancelled.json);
    ctx.worker.run(10).await.unwrap();
    assert_eq!(ctx.live.video_problems().await.unwrap().len(), 1);
    ctx.youtube.videos_down(false);
    time_passes(&ctx).await;
    ctx.worker.run(10).await.unwrap();
    let gone = video(&ctx, &uri).await;
    assert_eq!(gone["change"]["removed"], true);
    assert_eq!(gone["change"]["state"], "done");
    assert_eq!(gone["privacy"], Value::Null);
    assert_eq!(gone["problem"], Value::Null);
    assert_eq!(gone["canHide"], false);
    let refused = hide(&ctx, &uri, json!({})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);

    // A lesson that never had a broadcast leaves nothing to do.
    let uri = ctx.planned("youtube").await;
    ctx.post(&format!("{uri}/cancel")).await;
    assert_eq!(ctx.worker.run(10).await.unwrap(), 0);
}

#[tokio::test]
async fn only_the_lessons_teacher_and_administrators_reach_its_video() {
    let ctx = setup().await;
    let uri = ended(&ctx, json!({"videoAfterLesson": "unlisted"})).await;
    ctx.worker.run(10).await.unwrap();
    let colleague = profile(&ctx.db, "[HAMKASB]").await;
    let before = ctx.audit.actions().len();
    let calls: [(Method, String, Option<Value>); 3] = [
        (Method::GET, format!("{uri}/video"), None),
        (
            Method::PUT,
            format!("{uri}/video"),
            Some(json!({"afterLesson": "private"})),
        ),
        (
            Method::POST,
            format!("{uri}/video/hide"),
            Some(json!({"confirmLive": true})),
        ),
    ];
    for (method, path, body) in &calls {
        for (user, roles) in [(colleague, ["teacher"]), (ctx.learner, ["student"])] {
            let refused = ctx
                .as_user(user, &roles, method.clone(), path, body.clone())
                .await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN, "{method} {path}");
            assert!(refused.json.get("privacy").is_none());
        }
        let signed_out = ctx
            .client
            .json(method.clone(), path, None, body.clone())
            .await;
        assert_eq!(
            signed_out.status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }
    assert_eq!(at_youtube(&ctx, &uri).await, VideoPrivacy::Unlisted);
    assert_eq!(ctx.audit.actions().len(), before);
    // The lesson itself tells them nothing about the video either.
    for (user, role) in [(colleague, "teacher"), (ctx.learner, "student")] {
        let seen = ctx.as_user(user, &[role], Method::GET, &uri, None).await;
        assert_eq!(seen.json["videoAfterLesson"], Value::Null);
    }
    let settings = ctx.learner(&format!("{LIVE}/settings")).await;
    assert_eq!(settings.status, StatusCode::FORBIDDEN);

    let admin = Uuid::now_v7();
    let hidden = ctx
        .as_user(
            admin,
            &[ADMIN_ROLE],
            Method::POST,
            &format!("{uri}/video/hide"),
            Some(json!({})),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.json);
    assert!(
        ctx.audit
            .actions()
            .contains(&("live.video_hide", Some(admin), false))
    );
}

#[tokio::test]
async fn there_is_nothing_to_hide_before_the_lesson_or_at_bigbluebutton() {
    let ctx = setup().await;
    let planned = ctx.planned("youtube").await;
    assert_eq!(
        hide(&ctx, &planned, json!({"confirmLive": true}))
            .await
            .status,
        StatusCode::CONFLICT
    );
    assert_eq!(video(&ctx, &planned).await["privacy"], Value::Null);
    let meeting = ended(&ctx, json!({"provider": "bbb"})).await;
    assert_eq!(
        hide(&ctx, &meeting, json!({})).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(ctx.worker.run(10).await.unwrap(), 0);
    let seen = ctx.teacher(Method::GET, &meeting, None).await.json;
    assert_eq!(seen["videoAfterLesson"], Value::Null);
    assert_eq!(seen["recordingExpected"], true);
    assert_eq!(ctx.live.poll_recordings(10).await.unwrap(), 1);
}

#[tokio::test]
async fn the_key_of_a_video_that_is_not_unlisted_is_refused_until_the_lesson_is_saved() {
    let ctx = setup().await;
    let mut body = draft("youtube");
    body["startsAt"] = json!(in_minutes(10));
    let uri = ctx.planned_with(body).await;
    let key = format!("{uri}/stream-key");
    assert_eq!(ctx.post(&key).await.status, StatusCode::OK);
    // A lesson from before this change (D-102), or a hand on YouTube Studio.
    for privacy in [VideoPrivacy::Public, VideoPrivacy::Private] {
        ctx.youtube
            .changed_elsewhere(&session(&ctx, &uri).await, privacy);
        for path in [&key, &format!("{key}/rotate")] {
            let refused = ctx.post(path).await;
            assert_eq!(refused.status, StatusCode::CONFLICT);
            assert_eq!(refused.json["code"], "video-not-unlisted");
            assert!(!String::from_utf8_lossy(&refused.body).contains("fake-key"));
        }
        // The studio still opens: it shows what YouTube says.
        let studio = ctx
            .teacher(Method::GET, &format!("{uri}/studio"), None)
            .await;
        assert_eq!(studio.status, StatusCode::OK);
        assert_eq!(video(&ctx, &uri).await["privacy"], privacy.as_str());
        ctx.teacher(Method::PATCH, &uri, Some(json!({}))).await;
        assert_eq!(ctx.post(&key).await.status, StatusCode::OK);
    }
    // YouTube cannot say: no key either.
    ctx.youtube.videos_down(true);
    assert_eq!(ctx.post(&key).await.status, StatusCode::SERVICE_UNAVAILABLE);
    ctx.youtube.videos_down(false);
    ctx.youtube
        .fail_next(LiveProviderError::Rejected("quotaExceeded".to_owned()));
    assert_eq!(ctx.post(&key).await.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn lessons_that_were_over_before_this_change_keep_their_video() {
    let db = platform::testing::test_db(&[]).await;
    let migrator = sqlx::migrate::Migrator {
        migrations: live::MIGRATOR.migrations.iter().take(4).cloned().collect(),
        create_schemas: live::MIGRATOR.create_schemas.clone(),
        table_name: live::MIGRATOR.table_name.clone(),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    migrator.run(&db.pool).await.unwrap();
    for (title, provider, state) in [
        ("over", "youtube", "ended"),
        ("recorded", "youtube", "recording_ready"),
        ("planned", "youtube", "scheduled"),
        ("cancelled", "youtube", "cancelled"),
        ("meeting", "bbb", "ended"),
    ] {
        sqlx::query(
            "INSERT INTO live.lectures (id, title, teacher_id, starts_at, duration_min, state,
                                        provider, provider_session_id, started_at, ended_at,
                                        recording_url)
             VALUES ($1, $2, $3, now(), 60, $4, $5, $2,
                     CASE WHEN $4 IN ('ended', 'recording_ready') THEN now() END,
                     CASE WHEN $4 IN ('ended', 'recording_ready') THEN now() END,
                     CASE WHEN $4 = 'recording_ready' THEN 'https://live.invalid/r' END)",
        )
        .bind(Uuid::now_v7())
        .bind(title)
        .bind(Uuid::now_v7())
        .bind(state)
        .bind(provider)
        .execute(&db.pool)
        .await
        .unwrap();
    }
    live::MIGRATOR.run(&db.pool).await.unwrap();
    let unlisted: Vec<String> = sqlx::query_scalar(
        "SELECT title FROM live.lectures WHERE video_after = 'unlisted' ORDER BY 1",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(unlisted, ["over", "recorded"]);
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM live.video_changes")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(waiting, 0, "nothing is changed at YouTube");
}
