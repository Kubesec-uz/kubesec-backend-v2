//! Live lessons of step 12: the access rule, class lessons, list filters, reminders, attendance,
//! the teacher's studio and stream key, and recordings found by the worker's poll.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::time::Duration as StdDuration;

use axum::http::{Method, StatusCode};
use classroom::domain::MemberRole;
use live::domain::LiveProviderKind;
use live::fake::FakeLiveProvider;
use live::provider::LiveProviders;
use platform::testing::TestResponse;
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use time::{Duration as Span, OffsetDateTime};
use uuid::Uuid;

use support::{
    ADMIN_ROLE, API_ORIGIN, Ctx, LIVE, WEB_ORIGIN, draft, id_of, in_minutes, profile, setup,
    setup_with,
};

fn with(mut body: Value, extra: Value) -> Value {
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

impl Ctx {
    /// A class that the teacher teaches.
    fn taught_class(&self, name: &str) -> Uuid {
        let class = self.classroom.class(name);
        self.classroom.add(class, self.teacher, MemberRole::Teacher);
        class
    }

    async fn get_as(&self, user: Uuid, roles: &[&str], uri: &str) -> TestResponse {
        self.as_user(user, roles, Method::GET, uri, None).await
    }
}

#[tokio::test]
async fn the_access_rule_decides_who_watches() {
    let ctx = setup().await;
    let class = ctx.taught_class("[10-A]");
    let member = profile(&ctx.db, "[AʼZO]").await;
    ctx.classroom.add(class, member, MemberRole::Student);
    let admin = Uuid::now_v7();
    let public = ctx.on_air(json!({"access": "public"})).await;
    let signed_in = ctx.on_air(json!({})).await;
    let class_only = ctx
        .on_air(json!({"access": "class", "classId": class}))
        .await;

    // Signed out: the lesson can be read; only the public one can be watched.
    for (uri, can_watch, denial) in [
        (&public, true, Value::Null),
        (&signed_in, false, json!("sign_in")),
        (&class_only, false, json!("sign_in")),
    ] {
        let read = ctx.anonymous(Method::GET, uri).await;
        assert_eq!(read.status, StatusCode::OK, "{}", read.json);
        assert_eq!(read.json["viewer"]["canWatch"], can_watch, "{uri}");
        assert_eq!(read.json["viewer"]["denial"], denial, "{uri}");
        let join = ctx.anonymous(Method::GET, &format!("{uri}/join")).await;
        let expected = if can_watch {
            StatusCode::OK
        } else {
            StatusCode::UNAUTHORIZED
        };
        assert_eq!(join.status, expected, "{uri}");
        for path in ["chat", "questions"] {
            let read = ctx.anonymous(Method::GET, &format!("{uri}/{path}")).await;
            assert_eq!(read.status, expected, "{uri}/{path}");
        }
        let ticket = ctx
            .anonymous(Method::POST, &format!("{uri}/chat/ticket"))
            .await;
        assert_eq!(ticket.status, expected, "{uri} ticket");
    }
    let guest = ctx.anonymous(Method::GET, &format!("{public}/join")).await;
    assert_eq!(guest.json["kind"], "embed");
    assert_eq!(
        ctx.anonymous(Method::GET, &public).await.json["viewer"]["canModerate"],
        false
    );

    // Signed in, not a member: every lesson but the class one.
    let outsider = ctx.learner(&class_only).await.json;
    assert_eq!(outsider["viewer"]["canWatch"], false);
    assert_eq!(outsider["viewer"]["denial"], "class_only");
    assert_eq!(outsider["className"], "[10-A]");
    for (uri, expected) in [
        (&public, StatusCode::OK),
        (&signed_in, StatusCode::OK),
        (&class_only, StatusCode::FORBIDDEN),
    ] {
        assert_eq!(ctx.learner(&format!("{uri}/join")).await.status, expected);
        assert_eq!(ctx.learner(&format!("{uri}/chat")).await.status, expected);
        let ticket = ctx
            .as_user(
                ctx.learner,
                &["student"],
                Method::POST,
                &format!("{uri}/chat/ticket"),
                None,
            )
            .await;
        assert_eq!(ticket.status, expected);
    }

    // A member and an administrator watch the class lesson; the administrator moderates.
    let seen = ctx.get_as(member, &["student"], &class_only).await.json;
    assert_eq!(seen["viewer"]["canWatch"], true);
    assert_eq!(seen["viewer"]["canModerate"], false);
    let joined = ctx
        .get_as(member, &["student"], &format!("{class_only}/join"))
        .await;
    assert_eq!(joined.status, StatusCode::OK);
    let by_admin = ctx.get_as(admin, &[ADMIN_ROLE], &class_only).await.json;
    assert_eq!(by_admin["viewer"]["canWatch"], true);
    assert_eq!(by_admin["viewer"]["canModerate"], true);
    let joined = ctx
        .get_as(admin, &[ADMIN_ROLE], &format!("{class_only}/join"))
        .await;
    assert_eq!(joined.status, StatusCode::OK);

    // A member who leaves loses access, the recording included.
    ctx.post(&format!("{class_only}/end")).await;
    let recording = format!("{class_only}/recording");
    assert_eq!(
        ctx.get_as(member, &["student"], &recording).await.status,
        StatusCode::OK
    );
    ctx.classroom.remove(class, member);
    assert_eq!(
        ctx.get_as(member, &["student"], &recording).await.status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn class_lessons_need_a_class_that_the_teacher_teaches() {
    let ctx = setup().await;
    let class = ctx.taught_class("[11-B]");
    let other = ctx.classroom.class("[BOSHQA]");
    let student_of = ctx.classroom.class("[OʻQIYDI]");
    ctx.classroom
        .add(student_of, ctx.teacher, MemberRole::Student);
    let refused = async |extra: Value| {
        let made = ctx
            .teacher(Method::POST, LIVE, Some(with(draft("bbb"), extra)))
            .await;
        assert_eq!(
            made.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            made.json
        );
        made.json["errors"][0]["field"].as_str().unwrap().to_owned()
    };
    assert_eq!(refused(json!({"access": "class"})).await, "classId");
    assert_eq!(refused(json!({"classId": other})).await, "classId");
    assert_eq!(refused(json!({"classId": student_of})).await, "classId");
    let long = "x".repeat(2001);
    assert_eq!(refused(json!({"description": long})).await, "description");

    let uri = ctx
        .planned_with(with(
            draft("bbb"),
            json!({"access": "class", "classId": class, "courseId": Uuid::nil(),
                   "description": "  Tarmoq siyosatlari  ", "record": false, "chat": false,
                   "moderateQuestions": false}),
        ))
        .await;
    let made = ctx.teacher(Method::GET, &uri, None).await.json;
    assert_eq!(made["access"], "class");
    assert_eq!(made["classId"], json!(class));
    assert_eq!(made["className"], "[11-B]");
    assert_eq!(made["courseId"], json!(Uuid::nil()));
    assert_eq!(made["description"], "Tarmoq siyosatlari");
    assert_eq!(
        (&made["record"], &made["chat"], &made["moderateQuestions"]),
        (&json!(false), &json!(false), &json!(false))
    );

    let patch = async |body: Value| ctx.teacher(Method::PATCH, &uri, Some(body)).await;
    let detached = patch(json!({"classId": null})).await;
    assert_eq!(detached.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(detached.json["errors"][0]["field"], "classId");
    let moved = patch(json!({"classId": other})).await;
    assert_eq!(moved.status, StatusCode::UNPROCESSABLE_ENTITY);
    let opened = patch(json!({"classId": null, "access": "public", "description": null})).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.json);
    assert_eq!(opened.json["classId"], Value::Null);
    assert_eq!(opened.json["access"], "public");
    assert_eq!(opened.json["description"], Value::Null);
    // The chat of this lesson is off: no ticket.
    let ticket = ctx
        .teacher(Method::POST, &format!("{uri}/chat/ticket"), None)
        .await;
    assert_eq!(ticket.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn lists_filter_and_show_class_lessons_to_members_only() {
    let ctx = setup().await;
    let class = ctx.taught_class("[9-V]");
    let course = Uuid::now_v7();
    let in_class = ctx
        .planned_with(with(
            draft("bbb"),
            json!({"access": "class", "classId": class}),
        ))
        .await;
    let of_course = ctx
        .planned_with(with(draft("bbb"), json!({"courseId": course})))
        .await;
    let on_air = ctx.on_air(json!({"access": "public"})).await;
    let colleague = profile(&ctx.db, "[HAMKASB]").await;
    let theirs = ctx
        .as_user(
            colleague,
            &["teacher"],
            Method::POST,
            LIVE,
            Some(draft("bbb")),
        )
        .await;
    assert_eq!(theirs.status, StatusCode::CREATED);

    let ids = |list: Value| -> Vec<Uuid> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap().parse().unwrap())
            .collect()
    };
    let seen = ids(ctx.learner(LIVE).await.json);
    assert_eq!(seen.len(), 3, "the class lesson is hidden");
    assert!(!seen.contains(&id_of(&in_class)));
    let only_class = ids(ctx.learner(&format!("{LIVE}?classId={class}")).await.json);
    assert!(only_class.is_empty());

    ctx.classroom.add(class, ctx.learner, MemberRole::Student);
    assert_eq!(ids(ctx.learner(LIVE).await.json).len(), 4);
    assert_eq!(
        ids(ctx.learner(&format!("{LIVE}?classId={class}")).await.json),
        [id_of(&in_class)]
    );
    assert_eq!(
        ids(ctx.learner(&format!("{LIVE}?courseId={course}")).await.json),
        [id_of(&of_course)]
    );
    let live_now = ctx.learner(&format!("{LIVE}?state=live")).await.json;
    assert_eq!(ids(live_now.clone()), [id_of(&on_air)]);
    assert_eq!(live_now[0]["viewers"], 0);
    let mine = ids(ctx
        .teacher(Method::GET, &format!("{LIVE}?mine=true"), None)
        .await
        .json);
    assert_eq!(mine.len(), 3);
    assert_eq!(
        ctx.learner(&format!("{LIVE}?state=nope")).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn reminders_become_events_when_the_lesson_goes_on_air() {
    let ctx = setup().await;
    let class = ctx.taught_class("[8-G]");
    let uri = ctx.planned("bbb").await;
    let reminder = format!("{uri}/reminder");
    let second = profile(&ctx.db, "[IKKINCHI]").await;
    let third = profile(&ctx.db, "[UCHINCHI]").await;
    for user in [ctx.learner, ctx.learner, second, third] {
        let set = ctx
            .as_user(user, &["student"], Method::PUT, &reminder, None)
            .await;
        assert_eq!(set.status, StatusCode::NO_CONTENT);
    }
    let dropped = ctx
        .as_user(third, &["student"], Method::DELETE, &reminder, None)
        .await;
    assert_eq!(dropped.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.learner(&uri).await.json["viewer"]["reminder"], true);
    assert_eq!(
        ctx.get_as(third, &["student"], &uri).await.json["viewer"]["reminder"],
        false
    );
    let closed = ctx
        .planned_with(with(
            draft("bbb"),
            json!({"access": "class", "classId": class}),
        ))
        .await;
    let outsider = ctx
        .as_user(
            ctx.learner,
            &["student"],
            Method::PUT,
            &format!("{closed}/reminder"),
            None,
        )
        .await;
    assert_eq!(outsider.status, StatusCode::FORBIDDEN);
    let unknown = format!("{LIVE}/{}/reminder", Uuid::now_v7());
    let missing = ctx
        .as_user(ctx.learner, &["student"], Method::PUT, &unknown, None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    ctx.post(&format!("{uri}/start")).await;
    let events: Vec<Value> =
        sqlx::query_scalar("SELECT payload FROM live.outbox WHERE type = 'live.reminder_due'")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    let mut holders: Vec<Uuid> = events
        .iter()
        .map(|e| e["data"]["userId"].as_str().unwrap().parse().unwrap())
        .collect();
    holders.sort();
    let mut expected = vec![ctx.learner, second];
    expected.sort();
    assert_eq!(holders, expected);
    assert_eq!(events[0]["data"]["lectureId"], json!(id_of(&uri)));
    assert_eq!(events[0]["data"]["title"], "[JONLI DARS]");
    let late = ctx
        .as_user(third, &["student"], Method::PUT, &reminder, None)
        .await;
    assert_eq!(late.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn attendance_counts_the_students_who_joined_on_air() {
    let ctx = setup().await;
    let class = ctx.taught_class("[7-D]");
    let (first, second) = (
        profile(&ctx.db, "[BIRINCHI]").await,
        profile(&ctx.db, "[IKKINCHI]").await,
    );
    for student in [first, second] {
        ctx.classroom.add(class, student, MemberRole::Student);
    }
    let attendance = format!("{LIVE}/attendance?classId={class}");
    let empty = ctx.teacher(Method::GET, &attendance, None).await;
    assert_eq!(empty.status, StatusCode::OK, "{}", empty.json);
    assert_eq!(empty.json, json!({"lessons": 0, "averagePercent": null}));

    let lesson = json!({"access": "class", "classId": class});
    let early = ctx.planned_with(with(draft("bbb"), lesson.clone())).await;
    // Joining before the lesson is on air does not count.
    ctx.get_as(first, &["student"], &format!("{early}/join"))
        .await;
    ctx.post(&format!("{early}/start")).await;
    // BigBlueButton: a link that is never opened does not count; opened twice, it counts once.
    ctx.get_as(second, &["student"], &format!("{early}/join"))
        .await;
    for _ in 0..2 {
        let joined = ctx
            .get_as(first, &["student"], &format!("{early}/join"))
            .await;
        assert_eq!(joined.status, StatusCode::OK);
        ctx.open_room(&joined.json).await;
    }
    ctx.post(&format!("{early}/end")).await;
    let full = ctx.on_air(lesson).await;
    for student in [first, second] {
        ctx.get_as(student, &["student"], &format!("{full}/join"))
            .await;
    }
    // Still on air: not counted yet.
    let counted = ctx.teacher(Method::GET, &attendance, None).await.json;
    assert_eq!(counted, json!({"lessons": 1, "averagePercent": 50}));
    ctx.post(&format!("{full}/end")).await;
    let counted = ctx.teacher(Method::GET, &attendance, None).await.json;
    assert_eq!(counted, json!({"lessons": 2, "averagePercent": 75}));

    let admin = Uuid::now_v7();
    assert_eq!(
        ctx.get_as(admin, &[ADMIN_ROLE], &attendance).await.json,
        counted
    );
    assert_eq!(
        ctx.get_as(first, &["student"], &attendance).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(ctx.learner(&attendance).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_studio_and_the_stream_key_are_for_the_assigned_teacher() {
    let ctx = setup().await;
    let admin = Uuid::now_v7();
    let colleague = profile(&ctx.db, "[HAMKASB]").await;
    let later = ctx.planned("youtube").await;
    let studio = ctx
        .teacher(Method::GET, &format!("{later}/studio"), None)
        .await;
    assert_eq!(studio.status, StatusCode::OK, "{}", studio.json);
    let ingest = &studio.json["ingest"];
    assert_eq!(ingest["serverUrl"], "rtmps://fake.invalid/live");
    assert_eq!(ingest["keyAvailable"], false);
    assert!(
        ingest["keyAvailableFrom"].as_str().unwrap()
            < studio.json["lesson"]["startsAt"].as_str().unwrap()
    );
    assert_eq!(
        studio.json["stats"],
        json!({"viewers": 0, "peakViewers": 0, "durationSec": 0, "questions": 0,
               "pendingQuestions": 0})
    );
    assert!(!String::from_utf8_lossy(&studio.body).contains("fake-key"));
    let reveal = |uri: &str| format!("{uri}/stream-key");
    let too_early = ctx.post(&reveal(&later)).await;
    assert_eq!(too_early.status, StatusCode::CONFLICT);
    assert_eq!(
        ctx.learner(&format!("{later}/studio")).await.status,
        StatusCode::FORBIDDEN
    );
    let by_admin = ctx
        .get_as(admin, &[ADMIN_ROLE], &format!("{later}/studio"))
        .await;
    assert_eq!(by_admin.status, StatusCode::OK);
    assert_eq!(by_admin.json["ingest"]["keyAvailable"], false);

    let soon = ctx
        .planned_with(with(draft("youtube"), json!({"startsAt": in_minutes(10)})))
        .await;
    let studio = ctx
        .teacher(Method::GET, &format!("{soon}/studio"), None)
        .await;
    assert_eq!(studio.json["ingest"]["keyAvailable"], true);
    let key = ctx.post(&reveal(&soon)).await;
    assert_eq!(key.status, StatusCode::OK, "{}", key.json);
    assert_eq!(key.headers["cache-control"], "no-store");
    assert_eq!(key.json["serverUrl"], "rtmps://fake.invalid/live");
    let first = key.json["streamKey"].as_str().unwrap().to_owned();
    assert!(first.starts_with("fake-key-"));
    assert_eq!(ctx.post(&reveal(&soon)).await.json["streamKey"], first);
    for (user, roles) in [(admin, &[ADMIN_ROLE][..]), (colleague, &["teacher"][..])] {
        let refused = ctx
            .as_user(user, roles, Method::POST, &reveal(&soon), None)
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
    }
    let rotated = ctx.post(&format!("{soon}/stream-key/rotate")).await;
    assert_eq!(rotated.status, StatusCode::OK);
    assert_eq!(rotated.headers["cache-control"], "no-store");
    let second = rotated.json["streamKey"].as_str().unwrap().to_owned();
    assert_ne!(second, first);
    assert_eq!(ctx.post(&reveal(&soon)).await.json["streamKey"], second);

    ctx.post(&format!("{soon}/start")).await;
    assert_eq!(ctx.post(&reveal(&soon)).await.status, StatusCode::OK);
    let on_air = ctx.post(&format!("{soon}/stream-key/rotate")).await;
    assert_eq!(on_air.status, StatusCode::CONFLICT);
    let studio = ctx
        .teacher(Method::GET, &format!("{soon}/studio"), None)
        .await;
    assert_eq!(studio.json["lesson"]["state"], "live");
    ctx.post(&format!("{soon}/end")).await;
    assert_eq!(ctx.post(&reveal(&soon)).await.status, StatusCode::CONFLICT);
    let ended = ctx
        .teacher(Method::GET, &format!("{soon}/studio"), None)
        .await;
    assert_eq!(ended.json["ingest"], Value::Null);

    // BigBlueButton takes no stream: the teacher joins as moderator instead.
    let meeting = ctx
        .planned_with(with(draft("bbb"), json!({"startsAt": in_minutes(10)})))
        .await;
    let studio = ctx
        .teacher(Method::GET, &format!("{meeting}/studio"), None)
        .await;
    assert_eq!(studio.json["ingest"], Value::Null);
    assert_eq!(
        ctx.post(&reveal(&meeting)).await.status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn the_poll_finds_recordings_of_recorded_lessons() {
    let ctx = setup().await;
    let recorded = ctx
        .on_air(json!({"access": "public", "videoAfterLesson": "unlisted"}))
        .await;
    let unrecorded = ctx
        .on_air(json!({"record": false, "videoAfterLesson": "unlisted"}))
        .await;
    assert_eq!(ctx.live.poll_recordings(10).await.unwrap(), 0, "on air");
    for uri in [&recorded, &unrecorded] {
        ctx.post(&format!("{uri}/end")).await;
    }
    let ended = ctx.anonymous(Method::GET, &recorded).await.json;
    assert_eq!(ended["state"], "ended");
    assert_eq!(ended["recordingUrl"], Value::Null);
    assert_eq!(ctx.live.poll_recordings(10).await.unwrap(), 1);
    assert_eq!(ctx.live.poll_recordings(10).await.unwrap(), 0);
    let ready = ctx.anonymous(Method::GET, &recorded).await.json;
    assert_eq!(ready["state"], "recording_ready");
    let url = ready["recordingUrl"].as_str().unwrap();
    assert!(url.starts_with("https://live.invalid/recording/"));
    assert_eq!(
        ctx.learner(&format!("{recorded}/recording")).await.json["url"],
        url
    );
    assert_eq!(ctx.learner(&unrecorded).await.json["state"], "ended");
    assert_eq!(
        ctx.learner(&format!("{unrecorded}/recording")).await.json["url"],
        Value::Null
    );
}

/// A lesson on air at BigBlueButton with these extra fields.
async fn bbb_on_air(ctx: &Ctx, extra: Value) -> String {
    let uri = ctx.planned_with(with(draft("bbb"), extra)).await;
    let started = ctx.post(&format!("{uri}/start")).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.json);
    uri
}

#[tokio::test]
async fn bbb_join_links_are_single_use_and_checked_again_when_opened() {
    let ctx = setup().await;
    let class = ctx.classroom.class("[10-A]");
    ctx.classroom.add(class, ctx.teacher, MemberRole::Teacher);
    let member = Uuid::now_v7();
    ctx.classroom.add(class, member, MemberRole::Student);
    let uri = bbb_on_air(&ctx, json!({"access": "class", "classId": class})).await;
    let id = id_of(&uri);
    let back = |reason: &str| format!("{WEB_ORIGIN}/live/{id}?join={reason}");
    let link = || async {
        ctx.get_as(member, &["student"], &format!("{uri}/join"))
            .await
    };

    // Opened once: into the room. Again: back to the lesson's page.
    let join = link().await;
    assert_eq!(join.status, StatusCode::OK, "{}", join.json);
    let url = join.json["url"].as_str().unwrap();
    assert!(
        url.starts_with(&format!("{API_ORIGIN}/api/v1/live/{id}/room?ticket=")),
        "{url}"
    );
    let expires =
        OffsetDateTime::parse(join.json["expiresAt"].as_str().unwrap(), &Rfc3339).unwrap();
    let left = expires - OffsetDateTime::now_utc();
    assert!(
        left > Span::seconds(50) && left <= Span::seconds(60),
        "{left}"
    );
    assert!(
        ctx.open_room(&join.json)
            .await
            .ends_with(&format!("/viewer/{member}"))
    );
    assert_eq!(ctx.open_room(&join.json).await, back("expired"));

    // A made-up ticket, and a ticket of another lesson.
    let made_up = json!({"url": format!("{API_ORIGIN}{uri}/room?ticket={}", "ab".repeat(32))});
    assert_eq!(ctx.open_room(&made_up).await, back("expired"));
    let other = bbb_on_air(&ctx, json!({})).await;
    let elsewhere = ctx.learner(&format!("{other}/join")).await.json;
    let moved = elsewhere["url"].as_str().unwrap().replace(&other, &uri);
    assert_eq!(ctx.open_room(&json!({"url": moved})).await, back("expired"));

    // Access is checked again: a student who left the class in the meantime stays out.
    let join = link().await;
    ctx.classroom.remove(class, member);
    assert_eq!(ctx.open_room(&join.json).await, back("denied"));
    ctx.classroom.add(class, member, MemberRole::Student);

    // A lesson that ended in the meantime.
    let join = link().await;
    ctx.post(&format!("{uri}/end")).await;
    assert_eq!(ctx.open_room(&join.json).await, back("ended"));
    let joins = ctx
        .bbb
        .calls()
        .iter()
        .filter(|call| **call == "join")
        .count();
    assert_eq!(
        joins, 1,
        "BigBlueButton is asked only for the link that got in"
    );
}

#[tokio::test]
async fn guests_of_a_public_bbb_lesson_get_a_link_too() {
    let ctx = setup().await;
    let uri = bbb_on_air(&ctx, json!({"access": "public"})).await;
    let guest = ctx.anonymous(Method::GET, &format!("{uri}/join")).await;
    assert_eq!(guest.status, StatusCode::OK, "{}", guest.json);
    assert_eq!(guest.json["kind"], "redirect");
    assert!(ctx.open_room(&guest.json).await.contains("/viewer/"));
}

#[tokio::test]
async fn bbb_join_links_expire() {
    let youtube = Arc::new(FakeLiveProvider::new(LiveProviderKind::Youtube));
    let bbb = Arc::new(FakeLiveProvider::new(LiveProviderKind::Bbb));
    let providers = LiveProviders::default()
        .with(LiveProviderKind::Youtube, youtube.clone())
        .with(LiveProviderKind::Bbb, bbb.clone());
    let ctx = setup_with(providers, youtube, bbb, StdDuration::from_millis(300)).await;
    let uri = bbb_on_air(&ctx, json!({})).await;
    let join = ctx.learner(&format!("{uri}/join")).await;
    tokio::time::sleep(StdDuration::from_millis(600)).await;
    assert_eq!(
        ctx.open_room(&join.json).await,
        format!("{WEB_ORIGIN}/live/{}?join=expired", id_of(&uri))
    );
}
