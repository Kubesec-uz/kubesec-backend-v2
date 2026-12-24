//! The teacher's pages of a class (step 21): lab and quiz assignments in the gradebook and its
//! CSV, one student's progress, the class's progress per lesson, announcements changed and
//! deleted by their author, and the overview behind the teacher's home page.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use axum::http::{Method, StatusCode};
use classroom::app::TeacherQueries as _;
use classroom::domain::TargetKind;
use common::{Ctx, LAB, Who, setup};
use platform::testing::TestResponse;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const EVERYONE: [Who; 8] = [
    Who::Owner,
    Who::Co,
    Who::S1,
    Who::S2,
    Who::OtherTeacher,
    Who::Outsider,
    Who::Moderator,
    Who::Admin,
];

fn id_of(response: &TestResponse) -> String {
    response.json["id"].as_str().unwrap().to_owned()
}

/// Moves the time an assignment was given (the API always uses now).
async fn set_created(ctx: &Ctx, assignment: &str, at: OffsetDateTime) {
    sqlx::query("UPDATE classroom.assignments SET created_at = $2 WHERE id = $1")
        .bind(assignment.parse::<Uuid>().unwrap())
        .bind(at)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn only_teachers_of_the_class_and_administrators_read_progress() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    ctx.assign(id, "course", ctx.c1, None).await;
    let routes = [
        format!("/api/v1/classes/{id}/progress"),
        format!("/api/v1/classes/{id}/students/{}/progress", ctx.s1),
        format!("/api/v1/classes/{id}/gradebook"),
        format!("/api/v1/classes/{id}/gradebook.csv"),
    ];
    for uri in &routes {
        let anonymous = ctx.client.get(uri, None).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{uri}");
        for who in EVERYONE {
            let want = match who {
                Who::Owner | Who::Co | Who::Admin => StatusCode::OK,
                // A student of the class knows it exists; everyone else must not learn that.
                Who::S1 | Who::S2 => StatusCode::FORBIDDEN,
                Who::OtherTeacher | Who::Outsider | Who::Moderator => StatusCode::NOT_FOUND,
            };
            assert_eq!(ctx.get(who, uri).await.status, want, "{who:?} {uri}");
        }
    }
    // Another teacher's own class does not open this one's students either.
    let other = ctx
        .post(
            Who::OtherTeacher,
            "/api/v1/classes",
            json!({"name": "[BOSHQA SINF]"}),
        )
        .await;
    let other_id = other.json["id"].as_str().unwrap();
    let foreign = ctx
        .get(
            Who::OtherTeacher,
            &format!("/api/v1/classes/{other_id}/students/{}/progress", ctx.s1),
        )
        .await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.json);
    // Only students have a progress page: not a teacher of the class, not a stranger.
    for user in [ctx.co, ctx.outsider] {
        let r = ctx
            .get(
                Who::Owner,
                &format!("/api/v1/classes/{id}/students/{user}/progress"),
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_lab_and_a_quiz_can_be_assigned_with_checks() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let lab = ctx.assign(id, "lab", LAB, Some(Duration::days(3))).await;
    assert_eq!(lab.status, StatusCode::CREATED, "{}", lab.json);
    assert_eq!(
        lab.json["target"],
        json!({
            "kind": "lab", "id": LAB, "courseId": null, "title": "[LABORATORIYA]",
            "courseTitle": null, "lessonKind": null, "courseSlug": null, "lessonSlug": null,
        })
    );
    let quiz = ctx.assign(id, "quiz", ctx.q1, None).await;
    assert_eq!(quiz.status, StatusCode::CREATED, "{}", quiz.json);
    assert_eq!(
        quiz.json["target"],
        json!({
            "kind": "quiz", "id": ctx.q1, "courseId": ctx.c3, "title": "[TEST 1]",
            "courseTitle": "[KURS 3]", "lessonKind": "quiz", "courseSlug": "kurs-3",
            "lessonSlug": "test-1",
        })
    );
    for (kind, target) in [("lab", LAB.to_owned()), ("quiz", ctx.q1.to_string())] {
        let again = ctx.assign(id, kind, target, None).await;
        assert_eq!(again.status, StatusCode::CONFLICT, "{kind}");
    }
    for (kind, target) in [
        ("lab", "no-such-lab".to_owned()),
        ("lab", String::new()),
        ("lab", "x".repeat(101)),
        // A lesson that is not a quiz, a lesson of a draft course, an id that is no lesson.
        ("quiz", ctx.l1.to_string()),
        ("quiz", ctx.l3.to_string()),
        ("quiz", Uuid::now_v7().to_string()),
        ("quiz", "not-a-uuid".to_owned()),
        ("lesson", LAB.to_owned()),
        ("course", LAB.to_owned()),
    ] {
        let r = ctx.assign(id, kind, &target, None).await;
        assert_eq!(
            r.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{kind} {target}: {}",
            r.json
        );
        assert_eq!(r.json["errors"][0]["field"], "targetId", "{}", r.json);
    }
    // The students are told the lab's title.
    let titles: Vec<String> = sqlx::query_scalar(
        "SELECT payload->'data'->>'title' FROM classroom.outbox
         WHERE type = 'class.assignment_created' ORDER BY id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        titles,
        ["[LABORATORIYA]", "[LABORATORIYA]", "[TEST 1]", "[TEST 1]"]
    );
    // The card of the class names the lab as the next deadline.
    let cards = ctx.get(Who::S1, "/api/v1/me/classes").await;
    assert_eq!(cards.json[0]["nextDeadline"]["kind"], "lab");
    assert_eq!(cards.json[0]["nextDeadline"]["title"], "[LABORATORIYA]");
    // A teacher of a class that has the quiz assigned may hide comments under that lesson.
    use classroom::app::ClassroomQueries as _;
    assert!(
        ctx.store
            .teaches_lesson(ctx.owner, ctx.c3, ctx.q1)
            .await
            .unwrap()
    );
    assert!(
        !ctx.store
            .teaches_lesson(ctx.owner, ctx.c3, ctx.l4)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_lab_counts_when_a_session_passed_after_the_assignment_was_given() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let now = OffsetDateTime::now_utc();
    let lab = ctx.assign(id, "lab", LAB, Some(Duration::days(1))).await;
    let lab_id = id_of(&lab);
    set_created(&ctx, &lab_id, now - Duration::days(2)).await;
    ctx.assign(id, "quiz", ctx.q1, None).await;
    // S1 passed the lab before it was assigned: that does not count.
    ctx.lab_session(ctx.s1, now - Duration::days(5), true);
    let book = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook"))
        .await;
    assert_eq!(book.json["rows"][0]["name"], "[TALABA A]");
    assert_eq!(book.json["rows"][0]["cells"][0]["status"], "pending");
    // Then failed once, and passed twice.
    ctx.lab_session(ctx.s1, now - Duration::hours(30), false);
    ctx.lab_session(ctx.s1, now - Duration::hours(20), true);
    ctx.lab_session(ctx.s1, now - Duration::hours(10), true);
    // S2 passed the quiz.
    ctx.complete(ctx.s2, ctx.q1, now - Duration::hours(1));
    ctx.completions.3.lock().unwrap().push((ctx.s2, ctx.q1, 80));

    let book = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook"))
        .await;
    assert_eq!(book.status, StatusCode::OK, "{}", book.json);
    assert_eq!(book.json["columns"][0]["target"]["kind"], "lab");
    assert_eq!(book.json["columns"][0]["target"]["id"], LAB);
    assert_eq!(book.json["columns"][1]["target"]["kind"], "quiz");
    let a = &book.json["rows"][0];
    assert_eq!(a["cells"][0]["status"], "done");
    // The first pass after the assignment, not the newest one.
    assert_eq!(
        a["cells"][0]["completedAt"],
        platform::time_fmt::rfc3339(now - Duration::hours(20))
    );
    assert_eq!(a["cells"][1]["status"], "pending");
    assert_eq!(a["progressPercent"], 50);
    let b = &book.json["rows"][1];
    assert_eq!(b["cells"][0]["status"], "pending");
    assert_eq!(b["cells"][1]["status"], "done");
    assert_eq!(
        book.json["summary"],
        json!({"students": 2, "averagePercent": 50, "completed": 2, "expected": 4})
    );

    // A pass after the deadline is late; no pass at all is overdue.
    ctx.set_due(&lab_id, now - Duration::hours(25)).await;
    let late = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook"))
        .await;
    assert_eq!(late.json["rows"][0]["cells"][0]["status"], "late");
    assert_eq!(late.json["rows"][1]["cells"][0]["status"], "overdue");

    let csv = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook.csv"))
        .await;
    let text = String::from_utf8(csv.body[3..].to_vec()).unwrap();
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "Ism,Progress (%),[LABORATORIYA],[TEST 1]",
            "[TALABA A],50,Kechikdi,Kutilmoqda",
            "[TALABA B],50,Muddat oʻtdi,Bajarildi",
        ]
    );
    // The student sees the same status, and the teacher the count.
    let mine = ctx
        .get(Who::S1, &format!("/api/v1/classes/{id}/assignments"))
        .await;
    let lab_row = mine
        .json
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["target"]["kind"] == "lab")
        .unwrap();
    assert_eq!(lab_row["myStatus"], "late");
    let all = ctx
        .get(Who::Co, &format!("/api/v1/classes/{id}/assignments"))
        .await;
    let counts: Vec<&Value> = all
        .json
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["completedCount"])
        .collect();
    assert_eq!(counts, [&json!(1), &json!(1)]);
    // A lab that is no longer published keeps its column, without a title.
    ctx.courses.1.lock().unwrap().clear();
    let gone = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/gradebook"))
        .await;
    assert_eq!(gone.json["columns"][0]["target"]["title"], Value::Null);
    assert_eq!(gone.json["rows"][0]["cells"][0]["status"], "late");
}

#[tokio::test]
async fn the_deadline_job_counts_a_passed_lab_as_done() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let lab = ctx.assign(id, "lab", LAB, Some(Duration::hours(30))).await;
    ctx.set_due(&id_of(&lab), OffsetDateTime::now_utc() + Duration::hours(2))
        .await;
    ctx.lab_session(ctx.s1, OffsetDateTime::now_utc(), true);
    let written = ctx
        .store
        .notify_deadlines(ctx.courses.as_ref(), ctx.completions.as_ref())
        .await
        .unwrap();
    assert_eq!(written, 1);
    let told: Vec<(String, String)> = sqlx::query_as(
        "SELECT payload->'data'->>'userId', payload->'data'->>'title' FROM classroom.outbox
         WHERE type = 'class.deadline_soon'",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(told, [(ctx.s2.to_string(), "[LABORATORIYA]".to_owned())]);
}

#[tokio::test]
async fn one_students_progress_lists_the_assigned_lessons_and_labs() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let now = OffsetDateTime::now_utc();
    let at = platform::time_fmt::rfc3339;
    // The whole of course 1, one lesson of it again, one quiz of course 3, and the lab.
    ctx.assign(id, "course", ctx.c1, None).await;
    ctx.assign(id, "lesson", ctx.l1, None).await;
    ctx.assign(id, "quiz", ctx.q1, None).await;
    let lab = ctx.assign(id, "lab", LAB, None).await;
    set_created(&ctx, &id_of(&lab), now - Duration::days(3)).await;
    ctx.complete(ctx.s1, ctx.l1, now - Duration::days(2));
    // Opened and not completed.
    ctx.completions
        .2
        .lock()
        .unwrap()
        .push((ctx.s1, ctx.l2, now - Duration::hours(5)));
    ctx.completions.3.lock().unwrap().push((ctx.s1, ctx.q1, 40));
    ctx.lab_session(ctx.s1, now - Duration::hours(3), false);
    ctx.active(ctx.s1, now - Duration::hours(3));
    // Another student's work is not part of it.
    ctx.complete(ctx.s2, ctx.l2, now);

    let r = ctx
        .get(
            Who::Co,
            &format!("/api/v1/classes/{id}/students/{}/progress", ctx.s1),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(
        r.json["student"],
        json!({"id": ctx.s1, "name": "[TALABA A]"})
    );
    assert!(r.json["joinedAt"].is_string());
    assert_eq!(r.json["lastActivityAt"], at(now - Duration::hours(3)));
    // One of four assignments: the lesson.
    assert_eq!(r.json["progressPercent"], 25);
    let courses = r.json["courses"].as_array().unwrap();
    assert_eq!(courses.len(), 2);
    assert_eq!(courses[0]["courseId"], ctx.c1.to_string());
    assert_eq!(courses[0]["slug"], "kurs-1");
    assert_eq!(
        courses[0]["lessons"],
        json!([
            {
                "lessonId": ctx.l1, "title": "[DARS 1]", "slug": "dars-1", "kind": "video",
                "done": true, "completedAt": at(now - Duration::days(2)),
                "scorePercent": null, "lastActivityAt": at(now - Duration::days(2)),
            },
            {
                "lessonId": ctx.l2, "title": "[LAB 2]", "slug": "lab-2", "kind": "lab",
                "done": false, "completedAt": null, "scorePercent": null,
                "lastActivityAt": at(now - Duration::hours(5)),
            },
        ])
    );
    // Of course 3 only the assigned quiz, with the best score of a quiz that is not passed.
    assert_eq!(
        courses[1]["lessons"],
        json!([{
            "lessonId": ctx.q1, "title": "[TEST 1]", "slug": "test-1", "kind": "quiz",
            "done": false, "completedAt": null, "scorePercent": 40, "lastActivityAt": null,
        }])
    );
    assert_eq!(
        r.json["labs"],
        json!([{
            "templateId": LAB, "title": "[LABORATORIYA]", "done": false, "passedAt": null,
            "lastActivityAt": at(now - Duration::hours(3)),
        }])
    );
    let statuses: Vec<&Value> = r.json["assignments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["status"])
        .collect();
    // Oldest first: the lab (moved back above), the course, the lesson, the quiz.
    assert_eq!(statuses, ["pending", "pending", "done", "pending"]);

    // The other student has the same lessons with their own work.
    let other = ctx
        .get(
            Who::Owner,
            &format!("/api/v1/classes/{id}/students/{}/progress", ctx.s2),
        )
        .await;
    assert_eq!(other.json["lastActivityAt"], Value::Null);
    assert_eq!(other.json["courses"][0]["lessons"][0]["done"], false);
    assert_eq!(other.json["courses"][0]["lessons"][1]["done"], true);
    assert_eq!(other.json["labs"][0]["lastActivityAt"], Value::Null);
}

#[tokio::test]
async fn the_class_progress_counts_students_per_lesson() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let now = OffsetDateTime::now_utc();
    let empty = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/progress"))
        .await;
    assert_eq!(
        empty.json,
        json!({"students": 2, "courses": [], "labs": []})
    );
    ctx.assign(id, "course", ctx.c1, None).await;
    ctx.assign(id, "quiz", ctx.q1, None).await;
    let lab = ctx.assign(id, "lab", LAB, None).await;
    set_created(&ctx, &id_of(&lab), now - Duration::days(1)).await;
    ctx.complete(ctx.s1, ctx.l1, now);
    ctx.complete(ctx.s2, ctx.l1, now);
    ctx.completions
        .2
        .lock()
        .unwrap()
        .push((ctx.s1, ctx.l2, now));
    ctx.complete(ctx.s1, ctx.q1, now);
    {
        let mut scores = ctx.completions.3.lock().unwrap();
        scores.push((ctx.s1, ctx.q1, 100));
        scores.push((ctx.s2, ctx.q1, 45));
    }
    ctx.lab_session(ctx.s1, now, true);
    ctx.lab_session(ctx.s2, now, false);
    // A teacher's own work in the lesson is not a student's.
    ctx.complete(ctx.co, ctx.l2, now);

    let r = ctx
        .get(Who::Owner, &format!("/api/v1/classes/{id}/progress"))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json["students"], 2);
    let lessons = &r.json["courses"][0]["lessons"];
    assert_eq!(
        lessons[0],
        json!({
            "lessonId": ctx.l1, "title": "[DARS 1]", "slug": "dars-1", "kind": "video",
            "done": 2, "started": 0, "averageScorePercent": null,
        })
    );
    assert_eq!(lessons[1]["done"], 0);
    assert_eq!(lessons[1]["started"], 1);
    assert_eq!(
        r.json["courses"][1]["lessons"],
        json!([{
            "lessonId": ctx.q1, "title": "[TEST 1]", "slug": "test-1", "kind": "quiz",
            "done": 1, "started": 0, "averageScorePercent": 73,
        }])
    );
    assert_eq!(
        r.json["labs"],
        json!([{"templateId": LAB, "title": "[LABORATORIYA]", "done": 1, "started": 1}])
    );
    // One course only: no labs, no other course.
    let one = ctx
        .get(
            Who::Owner,
            &format!("/api/v1/classes/{id}/progress?courseId={}", ctx.c3),
        )
        .await;
    assert_eq!(one.json["courses"].as_array().unwrap().len(), 1);
    assert_eq!(one.json["courses"][0]["courseId"], ctx.c3.to_string());
    assert_eq!(one.json["labs"], json!([]));
    let none = ctx
        .get(
            Who::Owner,
            &format!("/api/v1/classes/{id}/progress?courseId={}", Uuid::now_v7()),
        )
        .await;
    assert_eq!(none.json["courses"], json!([]));
}

#[tokio::test]
async fn an_announcement_is_changed_and_deleted_by_its_author_only() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let base = format!("/api/v1/classes/{id}/announcements");
    let posted = ctx
        .post(Who::Co, &base, json!({"body": "[ESKI MATN]"}))
        .await;
    assert_eq!(posted.status, StatusCode::CREATED);
    assert_eq!(posted.json["editedAt"], Value::Null);
    let uri = format!("{base}/{}", id_of(&posted));
    let new_text = json!({"body": " [YANGI MATN] "});

    let anonymous = ctx
        .client
        .json(Method::PATCH, &uri, None, Some(new_text.clone()))
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    for who in EVERYONE {
        let want = match who {
            Who::Co => StatusCode::OK,
            // The owner of the class and an administrator do not rewrite a teacher's words.
            Who::Owner | Who::Admin | Who::S1 | Who::S2 => StatusCode::FORBIDDEN,
            Who::OtherTeacher | Who::Outsider | Who::Moderator => StatusCode::NOT_FOUND,
        };
        let r = ctx
            .call(who, Method::PATCH, &uri, Some(new_text.clone()))
            .await;
        assert_eq!(r.status, want, "{who:?}: {}", r.json);
    }
    let changed = ctx
        .call(Who::Co, Method::PATCH, &uri, Some(new_text.clone()))
        .await;
    assert_eq!(changed.json["body"], "[YANGI MATN]");
    assert!(changed.json["editedAt"].is_string());
    assert_eq!(changed.json["author"]["name"], "[YORDAMCHI]");
    assert_eq!(changed.json["createdAt"], posted.json["createdAt"]);
    for body in ["", "   ", &"x".repeat(4001)] {
        let r = ctx
            .call(Who::Co, Method::PATCH, &uri, Some(json!({"body": body})))
            .await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let unknown = ctx
        .call(
            Who::Co,
            Method::PATCH,
            &format!("{base}/{}", Uuid::now_v7()),
            Some(json!({"body": "x"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    // The feed shows the new text; nobody is notified a second time.
    let feed = ctx
        .get(Who::S1, &format!("/api/v1/classes/{id}/feed"))
        .await;
    assert_eq!(
        feed.json["items"][0]["announcement"]["body"],
        "[YANGI MATN]"
    );
    assert!(feed.json["items"][0]["announcement"]["editedAt"].is_string());
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM classroom.outbox WHERE type = 'class.announcement_posted'",
    )
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(events, 2);
    // One audit row for the one real change (saving the same text again writes none).
    let audit = ctx.store.announcement_audit(id).await.unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(
        (audit[0].1, audit[0].2.as_str(), audit[0].3.as_str()),
        (ctx.co, "edited", "[ESKI MATN]")
    );

    // Deleting: the author, or an administrator; not the owner of the class.
    for who in [Who::Owner, Who::S1] {
        assert_eq!(
            ctx.call(who, Method::DELETE, &uri, None).await.status,
            StatusCode::FORBIDDEN,
            "{who:?}"
        );
    }
    for who in [Who::OtherTeacher, Who::Moderator, Who::Outsider] {
        assert_eq!(
            ctx.call(who, Method::DELETE, &uri, None).await.status,
            StatusCode::NOT_FOUND,
            "{who:?}"
        );
    }
    assert_eq!(
        ctx.call(Who::Co, Method::DELETE, &uri, None).await.status,
        StatusCode::NO_CONTENT
    );
    let second = ctx
        .post(Who::Owner, &base, json!({"body": "[IKKINCHI]"}))
        .await;
    let second_uri = format!("{base}/{}", id_of(&second));
    assert_eq!(
        ctx.call(Who::Admin, Method::DELETE, &second_uri, None)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let audit = ctx.store.announcement_audit(id).await.unwrap();
    let rows: Vec<(Uuid, &str, &str)> = audit
        .iter()
        .map(|(_, actor, action, old)| (*actor, action.as_str(), old.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            (ctx.co, "edited", "[ESKI MATN]"),
            (ctx.co, "deleted", "[YANGI MATN]"),
            (ctx.admin, "deleted", "[IKKINCHI]"),
        ]
    );
    // An archived class is read-only for its announcements too.
    let third = ctx
        .post(Who::Owner, &base, json!({"body": "[UCHINCHI]"}))
        .await;
    ctx.post(
        Who::Owner,
        &format!("/api/v1/classes/{id}/archive"),
        json!({}),
    )
    .await;
    let r = ctx
        .call(
            Who::Owner,
            Method::PATCH,
            &format!("{base}/{}", id_of(&third)),
            Some(json!({"body": "x"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_overview_lists_a_teachers_own_classes_overdue_work_and_stuck_students() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let now = OffsetDateTime::now_utc();
    let day = Duration::days(1);
    // Two more students: one who finishes everything, one who never does anything.
    let s3 = common::profile(&ctx.db, "[TALABA C]").await;
    let s4 = common::profile(&ctx.db, "[TALABA D]").await;
    for student in [s3, s4] {
        sqlx::query(
            "INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, 'student')",
        )
        .bind(id)
        .bind(student)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    }

    // Without an assignment nobody is stuck, however long they did nothing.
    for student in [ctx.s1, ctx.s2, s3, s4] {
        ctx.set_joined(id, student, now - day * 30).await;
    }
    let before = ctx.state.overview(ctx.owner, 7).await.unwrap();
    assert_eq!(before.classes.len(), 1);
    assert_eq!(
        (
            before.classes[0].students,
            before.classes[0].average_progress
        ),
        (4, 0)
    );
    assert!(before.stuck.is_empty() && before.overdue.is_empty());

    let lesson = ctx.assign(id, "lesson", ctx.l1, Some(day)).await;
    let lab = ctx.assign(id, "lab", LAB, None).await;
    set_created(&ctx, &id_of(&lab), now - day * 20).await;
    let lesson_id = id_of(&lesson);
    ctx.set_due(&lesson_id, now - day * 2).await;
    // S1: idle for just over 7 days. S2: one minute short of 7 days. S3: done with everything,
    // long ago. S4: never did anything, joined 30 days ago.
    ctx.active(ctx.s1, now - day * 7 - Duration::minutes(1));
    ctx.active(ctx.s2, now - day * 7 + Duration::minutes(1));
    ctx.complete(s3, ctx.l1, now - day * 10);
    ctx.lab_session(s3, now - day * 10, true);
    ctx.active(s3, now - day * 10);
    ctx.complete(ctx.s2, ctx.l1, now - day);

    let o = ctx.state.overview(ctx.owner, 7).await.unwrap();
    let stuck: Vec<(Uuid, i64)> = o.stuck.iter().map(|s| (s.user_id, s.days_idle)).collect();
    assert_eq!(stuck, [(s4, 30), (ctx.s1, 7)]);
    assert_eq!(o.stuck[0].last_activity_at, None);
    assert!(o.stuck[1].last_activity_at.is_some());
    assert_eq!(o.stuck[1].class_name, "[SINF]");
    // The open assignment with a deadline comes before the one without.
    let open = o.stuck[1].assignment.as_ref().unwrap();
    assert_eq!(
        (open.kind, open.title.as_deref()),
        (TargetKind::Lesson, Some("[DARS 1]"))
    );
    // The boundary moves with `days`.
    let six = ctx.state.overview(ctx.owner, 6).await.unwrap();
    let ids: Vec<Uuid> = six.stuck.iter().map(|s| s.user_id).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.contains(&ctx.s2) && !ids.contains(&s3));
    let eight = ctx.state.overview(ctx.owner, 8).await.unwrap();
    assert_eq!(eight.stuck.len(), 1);
    // S2's only open assignment is the lab.
    let s2 = six.stuck.iter().find(|s| s.user_id == ctx.s2).unwrap();
    assert_eq!(s2.assignment.as_ref().unwrap().kind, TargetKind::Lab);

    // Overdue: the lesson, missing S1 and S4. The lab has no deadline.
    assert_eq!(o.overdue.len(), 1);
    let overdue = &o.overdue[0];
    assert_eq!(overdue.assignment.id.to_string(), lesson_id);
    assert_eq!((overdue.students, overdue.allow_late), (4, true));
    let mut missing = overdue.missing.clone();
    missing.sort();
    let mut want = vec![ctx.s1, s4];
    want.sort();
    assert_eq!(missing, want);
    // S2 did the lesson late (it counts), S3 both in time: (0 + 50 + 100 + 0) / 4.
    assert_eq!(o.classes[0].average_progress, 38);

    // The co-teacher sees the class too; another teacher, a student and an administrator who
    // teaches nothing see no class of it.
    assert_eq!(ctx.state.overview(ctx.co, 7).await.unwrap(), o);
    for user in [ctx.other_teacher, ctx.s1, ctx.admin] {
        assert_eq!(
            ctx.state.overview(user, 1).await.unwrap(),
            Default::default()
        );
    }
    // When everyone did the lesson nothing is overdue.
    ctx.complete(ctx.s1, ctx.l1, now);
    ctx.complete(s4, ctx.l1, now);
    let done = ctx.state.overview(ctx.owner, 7).await.unwrap();
    assert!(done.overdue.is_empty());
    // An archived class leaves the overview.
    ctx.post(
        Who::Owner,
        &format!("/api/v1/classes/{id}/archive"),
        json!({}),
    )
    .await;
    assert_eq!(
        ctx.state.overview(ctx.owner, 1).await.unwrap(),
        Default::default()
    );
}
