//! Assignments, progress from verified completions, the gradebook, the feed and notifications.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use axum::http::{Method, StatusCode, header};
use classroom::app::{AnnouncementPosted, AssignmentCreated, DeadlineSoon};
use common::{Who, setup};
use platform::outbox::DomainEvent as _;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

async fn outbox(pool: &PgPool, kind: &str) -> Vec<Value> {
    sqlx::query_scalar::<_, Value>(
        "SELECT payload->'data' FROM classroom.outbox WHERE type = $1 ORDER BY id",
    )
    .bind(kind)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn teachers_assign_courses_and_lessons_with_checks() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let day = Some(Duration::days(2));
    let lesson = ctx.assign(id, "lesson", ctx.l1, day).await;
    assert_eq!(lesson.status, StatusCode::CREATED, "{}", lesson.json);
    assert_eq!(lesson.json["target"]["title"], "[DARS 1]");
    assert_eq!(lesson.json["target"]["courseTitle"], "[KURS 1]");
    assert_eq!(lesson.json["target"]["lessonKind"], "video");
    assert_eq!(lesson.json["target"]["courseId"], ctx.c1.to_string());
    assert_eq!(lesson.json["target"]["courseSlug"], "kurs-1");
    assert_eq!(lesson.json["target"]["lessonSlug"], "dars-1");
    assert_eq!(lesson.json["allowLate"], true);
    assert_eq!(lesson.json["completedCount"], 0);
    assert_eq!(lesson.json["myStatus"], Value::Null);

    let course = ctx.assign(id, "course", ctx.c1, None).await;
    assert_eq!(course.status, StatusCode::CREATED);
    assert_eq!(course.json["target"]["title"], "[KURS 1]");
    assert_eq!(course.json["target"]["lessonKind"], Value::Null);
    assert_eq!(course.json["target"]["courseSlug"], "kurs-1");
    assert_eq!(course.json["target"]["lessonSlug"], Value::Null);
    assert_eq!(course.json["dueAt"], Value::Null);

    assert_eq!(
        ctx.assign(id, "lesson", ctx.l1, day).await.status,
        StatusCode::CONFLICT
    );
    for (kind, target) in [
        ("course", ctx.c2),
        ("lesson", ctx.l3),
        ("course", Uuid::now_v7()),
        ("lesson", Uuid::now_v7()),
    ] {
        let r = ctx.assign(id, kind, target, None).await;
        assert_eq!(
            r.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{kind}: {}",
            r.json
        );
    }
    let past = ctx
        .assign(id, "lesson", ctx.l2, Some(Duration::hours(-1)))
        .await;
    assert_eq!(past.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The list is ordered by deadline with the open ones last; a student sees own status.
    let list = ctx
        .get(Who::S1, &format!("/api/v1/classes/{id}/assignments"))
        .await;
    let items = list.json.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["target"]["kind"], "lesson");
    assert_eq!(items[1]["target"]["kind"], "course");
    assert_eq!(items[0]["myStatus"], "pending");
    assert_eq!(items[0]["completedCount"], Value::Null);

    // Patch: the deadline moves or clears; a past one is refused.
    let uri = format!(
        "/api/v1/classes/{id}/assignments/{}",
        lesson.json["id"].as_str().unwrap()
    );
    let cleared = ctx
        .call(
            Who::Co,
            Method::PATCH,
            &uri,
            Some(json!({"dueAt": null, "allowLate": false})),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.json);
    assert_eq!(cleared.json["dueAt"], Value::Null);
    assert_eq!(cleared.json["allowLate"], false);
    let bad = ctx
        .call(
            Who::Co,
            Method::PATCH,
            &uri,
            Some(json!({"dueAt": "2001-01-01T00:00:00Z"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let text = ctx
        .call(
            Who::Co,
            Method::PATCH,
            &uri,
            Some(json!({"dueAt": "tomorrow"})),
        )
        .await;
    assert_eq!(text.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Withdrawing.
    assert_eq!(
        ctx.call(Who::S1, Method::DELETE, &uri, None).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        ctx.call(Who::Co, Method::DELETE, &uri, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        ctx.call(Who::Co, Method::DELETE, &uri, None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn statuses_and_progress_come_from_verified_completions() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let a = ctx
        .assign(id, "lesson", ctx.l1, Some(Duration::days(1)))
        .await; // done for both
    let b = ctx
        .assign(id, "lesson", ctx.l2, Some(Duration::days(1)))
        .await; // late / overdue
    let c = ctx.assign(id, "course", ctx.c1, None).await; // needs both lessons
    let b_id = b.json["id"].as_str().unwrap().to_owned();
    ctx.set_due(&b_id, OffsetDateTime::now_utc() - Duration::days(2))
        .await;
    let now = OffsetDateTime::now_utc();
    ctx.complete(ctx.s1, ctx.l1, now - Duration::hours(1));
    ctx.complete(ctx.s1, ctx.l2, now);
    ctx.complete(ctx.s2, ctx.l1, now);

    let base = format!("/api/v1/classes/{id}");
    let book = ctx.get(Who::Owner, &format!("{base}/gradebook")).await;
    assert_eq!(book.status, StatusCode::OK, "{}", book.json);
    let cols: Vec<&str> = book.json["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["assignmentId"].as_str().unwrap())
        .collect();
    assert_eq!(
        cols,
        [
            a.json["id"].as_str().unwrap(),
            b_id.as_str(),
            c.json["id"].as_str().unwrap()
        ]
    );
    let rows = book.json["rows"].as_array().unwrap();
    assert_eq!(rows[0]["name"], "[TALABA A]");
    let status = |row: &Value| -> Vec<String> {
        row["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["status"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(status(&rows[0]), ["done", "late", "done"]);
    assert_eq!(rows[0]["progressPercent"], 100);
    assert!(rows[0]["cells"][1]["completedAt"].is_string());
    assert_eq!(status(&rows[1]), ["done", "overdue", "pending"]);
    assert_eq!(rows[1]["progressPercent"], 33);
    assert_eq!(rows[1]["cells"][2]["completedAt"], Value::Null);
    assert_eq!(
        book.json["summary"],
        json!({"students": 2, "averagePercent": 67, "completed": 4, "expected": 6})
    );

    // A student sees own status; the teacher sees counts; the class card has the average.
    let mine = ctx.get(Who::S2, &format!("{base}/assignments")).await;
    let mine: Vec<&str> = mine
        .json
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["myStatus"].as_str().unwrap())
        .collect();
    assert_eq!(mine, ["overdue", "done", "pending"]); // ordered by deadline: past one first
    let teacher = ctx.get(Who::Co, &format!("{base}/assignments")).await;
    let counts: Vec<i64> = teacher
        .json
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["completedCount"].as_i64().unwrap())
        .collect();
    assert_eq!(counts, [1, 2, 1]);
    let detail_student = ctx.get(Who::S2, &base).await;
    assert_eq!(detail_student.json["myProgressPercent"], 33);
    assert_eq!(detail_student.json["averageProgressPercent"], Value::Null);
    let detail_teacher = ctx.get(Who::Owner, &base).await;
    assert_eq!(detail_teacher.json["averageProgressPercent"], 67);
    assert_eq!(detail_teacher.json["myProgressPercent"], Value::Null);
    let cards = ctx.get(Who::S2, "/api/v1/me/classes").await;
    assert_eq!(cards.json[0]["progressPercent"], 33);
    assert_eq!(cards.json[0]["role"], "student");
    assert_eq!(cards.json[0]["students"], 2);
    assert_eq!(cards.json[0]["owner"]["name"], "[OʻQITUVCHI]");
    // The nearest open deadline is the lesson A (the student completed it; so none is open).
    assert_eq!(cards.json[0]["nextDeadline"], Value::Null);
    let teacher_cards = ctx.get(Who::Owner, "/api/v1/me/classes").await;
    assert_eq!(teacher_cards.json[0]["progressPercent"], 67);
    assert_eq!(
        teacher_cards.json[0]["nextDeadline"]["assignmentId"],
        a.json["id"]
    );
    assert_eq!(teacher_cards.json[0]["nextDeadline"]["title"], "[DARS 1]");
    assert_eq!(teacher_cards.json[0]["nextDeadline"]["lessonKind"], "video");
    let s_cards = ctx.get(Who::S1, "/api/v1/me/classes").await;
    assert_eq!(s_cards.json[0]["progressPercent"], 100);
}

#[tokio::test]
async fn late_work_that_is_not_allowed_is_overdue_and_a_student_sees_the_next_deadline() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let made = ctx
        .post(
            Who::Owner,
            &format!("/api/v1/classes/{id}/assignments"),
            json!({"kind": "lesson", "targetId": ctx.l1, "allowLate": false,
                   "dueAt": platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + Duration::days(3))}),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let uri = format!("/api/v1/classes/{id}");
    let cards = ctx.get(Who::S1, "/api/v1/me/classes").await;
    assert_eq!(cards.json[0]["nextDeadline"]["kind"], "lesson");
    assert_eq!(cards.json[0]["nextDeadline"]["title"], "[DARS 1]");
    ctx.set_due(
        made.json["id"].as_str().unwrap(),
        OffsetDateTime::now_utc() - Duration::days(1),
    )
    .await;
    ctx.complete(ctx.s1, ctx.l1, OffsetDateTime::now_utc());
    let book = ctx.get(Who::Owner, &format!("{uri}/gradebook")).await;
    assert_eq!(book.json["rows"][0]["cells"][0]["status"], "overdue");
    assert_eq!(book.json["rows"][0]["progressPercent"], 0);
    assert!(book.json["rows"][0]["cells"][0]["completedAt"].is_string());
}

#[tokio::test]
async fn a_gradebook_csv_is_rfc_4180_with_a_byte_order_mark() {
    let ctx = setup().await;
    let (id, code) = ctx.class().await;
    let tricky = common::profile(&ctx.db, "=Talaba, \"Q\"").await;
    sqlx::query(
        "INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, 'student')",
    )
    .bind(id)
    .bind(tricky)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    ctx.join(Who::S1, &code).await;
    ctx.assign(id, "lesson", ctx.l1, None).await;
    ctx.assign(id, "course", ctx.c1, None).await;
    ctx.complete(ctx.s1, ctx.l1, OffsetDateTime::now_utc());
    let r = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook.csv"))
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers[header::CONTENT_TYPE], "text/csv; charset=utf-8");
    assert!(r.body.starts_with(&[0xEF, 0xBB, 0xBF]), "byte order mark");
    let text = String::from_utf8(r.body[3..].to_vec()).unwrap();
    assert_eq!(
        text,
        "Ism,Progress (%),".to_owned()
            + "[DARS 1],[KURS 1]\r\n"
            + "\"'=Talaba, \"\"Q\"\"\",0,Kutilmoqda,Kutilmoqda\r\n"
            + "[TALABA A],50,Bajarildi,Kutilmoqda\r\n"
    );
    // Headers and statuses follow the teacher's profile language, not the request's.
    sqlx::query("UPDATE accounts.profiles SET locale = 'ru' WHERE id = $1")
        .bind(ctx.owner)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let r = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook.csv"))
        .await;
    let text = String::from_utf8(r.body[3..].to_vec()).unwrap();
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "Имя,Прогресс (%),[DARS 1],[KURS 1]",
            "\"'=Talaba, \"\"Q\"\"\",0,Ожидается,Ожидается",
            "[TALABA A],50,Выполнено,Ожидается",
        ]
    );
    assert_eq!(
        ctx.get(Who::S1, &format!("/api/v1/classes/{id}/gradebook.csv"))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn the_feed_pages_announcements_and_assignments_newest_first() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let base = format!("/api/v1/classes/{id}");
    let mut made = Vec::new();
    for i in 0..3 {
        let r = ctx
            .post(
                Who::Co,
                &format!("{base}/announcements"),
                json!({"body": format!(" [E'LON {i}]\nikkinchi qator ")}),
            )
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
        assert_eq!(r.json["author"]["name"], "[YORDAMCHI]");
        assert_eq!(r.json["body"], format!("[E'LON {i}]\nikkinchi qator"));
        made.push(r.json["id"].as_str().unwrap().to_owned());
        if i == 1 {
            let a = ctx.assign(id, "lesson", ctx.l1, None).await;
            made.push(a.json["id"].as_str().unwrap().to_owned());
        }
    }
    made.reverse();
    let first = ctx.get(Who::S1, &format!("{base}/feed?limit=3")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.json);
    let cursor = first.json["nextCursor"].as_str().unwrap().to_owned();
    let second = ctx
        .get(Who::S1, &format!("{base}/feed?limit=3&cursor={cursor}"))
        .await;
    assert_eq!(second.json["nextCursor"], Value::Null);
    assert_eq!(second.json["items"].as_array().unwrap().len(), 1);
    let all: Vec<&Value> = [&first, &second]
        .iter()
        .flat_map(|p| p.json["items"].as_array().unwrap())
        .collect();
    let ids: Vec<&str> = all.iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, made.iter().map(String::as_str).collect::<Vec<_>>());
    let kinds: Vec<&str> = all.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        ["announcement", "assignment", "announcement", "announcement"]
    );
    assert_eq!(all[1]["assignment"]["target"]["title"], "[DARS 1]");
    assert_eq!(all[1]["announcement"], Value::Null);
    assert_eq!(all[0]["assignment"], Value::Null);
    assert_eq!(all[0]["announcement"]["author"]["name"], "[YORDAMCHI]");
    assert_eq!(
        ctx.get(Who::S1, &format!("{base}/feed?limit=0"))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        ctx.get(Who::S1, &format!("{base}/feed?cursor=bad"))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Deleting an announcement: its author only (D-258), here the co-teacher.
    let uri = format!("{base}/announcements/{}", made[0]);
    for who in [Who::S1, Who::Owner] {
        assert_eq!(
            ctx.call(who, Method::DELETE, &uri, None).await.status,
            StatusCode::FORBIDDEN,
            "{who:?}"
        );
    }
    assert_eq!(
        ctx.call(Who::Co, Method::DELETE, &uri, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        ctx.call(Who::Co, Method::DELETE, &uri, None).await.status,
        StatusCode::NOT_FOUND
    );
    let empty = ctx
        .post(
            Who::Owner,
            &format!("{base}/announcements"),
            json!({"body": "  "}),
        )
        .await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let long = ctx
        .post(
            Who::Owner,
            &format!("{base}/announcements"),
            json!({"body": "x".repeat(4001)}),
        )
        .await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn new_assignments_and_announcements_write_one_event_per_student() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let base = format!("/api/v1/classes/{id}");
    let due = OffsetDateTime::now_utc() + Duration::days(2);
    let a = ctx
        .post(Who::Owner, &format!("{base}/assignments"), json!({"kind": "lesson", "targetId": ctx.l2, "dueAt": platform::time_fmt::rfc3339(due)}))
        .await;
    assert_eq!(a.status, StatusCode::CREATED);
    ctx.post(
        Who::Owner,
        &format!("{base}/announcements"),
        json!({"body": "[E'LON]"}),
    )
    .await;
    // A refused request writes nothing.
    ctx.assign(id, "lesson", ctx.l2, None).await;

    let created = outbox(&ctx.db.pool, AssignmentCreated::TYPE).await;
    assert_eq!(created.len(), 2);
    let mut users: Vec<String> = created
        .iter()
        .map(|p| p["userId"].as_str().unwrap().to_owned())
        .collect();
    users.sort();
    let mut want = vec![ctx.s1.to_string(), ctx.s2.to_string()];
    want.sort();
    assert_eq!(users, want, "students only, the teachers are not told");
    assert_eq!(created[0]["classId"], id.to_string());
    assert_eq!(created[0]["className"], "[SINF]");
    assert_eq!(created[0]["title"], "[LAB 2]");
    assert!(created[0]["dueAt"].is_string());
    let posted = outbox(&ctx.db.pool, AnnouncementPosted::TYPE).await;
    assert_eq!(posted.len(), 2);
    assert_eq!(posted[0]["className"], "[SINF]");
}

#[tokio::test]
async fn the_deadline_job_tells_each_unfinished_student_once() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let soon = ctx
        .assign(id, "lesson", ctx.l1, Some(Duration::hours(12)))
        .await;
    let later = ctx
        .assign(id, "lesson", ctx.l2, Some(Duration::hours(48)))
        .await;
    let open = ctx.assign(id, "course", ctx.c1, None).await;
    assert_eq!(open.status, StatusCode::CREATED);
    ctx.complete(ctx.s1, ctx.l1, OffsetDateTime::now_utc());
    let run = || {
        ctx.store
            .notify_deadlines(ctx.courses.as_ref(), ctx.completions.as_ref())
    };

    // Two runs at once: the assignment is claimed by one of them only.
    let (x, y) = tokio::join!(run(), run());
    assert_eq!(
        x.unwrap() + y.unwrap(),
        1,
        "only the student who has not completed it"
    );
    assert_eq!(run().await.unwrap(), 0, "once per assignment");
    let events = outbox(&ctx.db.pool, DeadlineSoon::TYPE).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["userId"], ctx.s2.to_string());
    assert_eq!(events[0]["title"], "[DARS 1]");
    assert_eq!(events[0]["className"], "[SINF]");
    assert_eq!(events[0]["classId"], id.to_string());
    let notified: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT id, deadline_notified_at IS NOT NULL FROM classroom.assignments ORDER BY id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    let flag = |v: &Value| {
        notified
            .iter()
            .find(|(i, _)| i.to_string() == v["id"].as_str().unwrap())
            .unwrap()
            .1
    };
    assert_eq!(
        (flag(&soon.json), flag(&later.json), flag(&open.json)),
        (true, false, false)
    );

    // The deadline comes into the window later: reminded then. Moving a deadline re-arms it.
    ctx.set_due(
        later.json["id"].as_str().unwrap(),
        OffsetDateTime::now_utc() + Duration::hours(2),
    )
    .await;
    assert_eq!(run().await.unwrap(), 2);
    let uri = format!(
        "/api/v1/classes/{id}/assignments/{}",
        soon.json["id"].as_str().unwrap()
    );
    let moved = ctx
        .call(Who::Owner, Method::PATCH, &uri, Some(json!({"dueAt": platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + Duration::hours(5))})))
        .await;
    assert_eq!(moved.status, StatusCode::OK);
    assert_eq!(run().await.unwrap(), 1);
    // Archived classes are left alone.
    ctx.post(
        Who::Owner,
        &format!("/api/v1/classes/{id}/archive"),
        json!({}),
    )
    .await;
    sqlx::query("UPDATE classroom.assignments SET deadline_notified_at = NULL")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(run().await.unwrap(), 0);
}
