//! The teacher's pages (step 21) in the fully wired application: the home page with the real
//! classroom, learning, assessment, labs, live and catalog modules behind it, and the teacher's
//! public page.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::http::{Method, StatusCode};
use catalog::testing::{NewCourse, insert_course};
use platform::testing::TestResponse;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::e2e::{App, app};

const LEARNER: &[&str] = &["student"];
const TEACHER: &[&str] = &["student", "staff", "teacher"];
const MODERATOR: &[&str] = &["student", "staff", "moderator"];
const ADMIN: &[&str] = &["student", "staff", "kubesec-admin"];

const HOME: &str = "/api/v1/teach/home";
const PROFILE: &str = "/api/v1/teach/profile";

impl App {
    async fn call(
        &self,
        user: Uuid,
        roles: &[&str],
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        let token = self.issuer.token(user, roles);
        self.client.json(method, uri, Some(&token), body).await
    }

    async fn ok(
        &self,
        user: Uuid,
        roles: &[&str],
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> Value {
        let res = self.call(user, roles, method.clone(), uri, body).await;
        assert!(
            res.status.is_success(),
            "{method} {uri}: {} {}",
            res.status,
            String::from_utf8_lossy(&res.body)
        );
        res.json
    }

    async fn sql(&self, query: &str, id: Uuid) {
        sqlx::query(sqlx::AssertSqlSafe(query.to_owned()))
            .bind(id)
            .execute(&self.db.pool)
            .await
            .unwrap();
    }
}

fn id_of(value: &Value) -> Uuid {
    value.as_str().unwrap().parse().unwrap()
}

fn in_time(span: Duration) -> String {
    platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + span)
}

fn page(slug: &str) -> String {
    format!("/api/v1/teachers/{slug}")
}

fn hide(user: Uuid) -> String {
    format!("/api/v1/admin/teachers/{user}/hide")
}

fn form(slug: &str, public: bool) -> Value {
    json!({ "slug": slug, "public": public, "bio": { "uz": "[BIO UZ]", "ru": "[BIO RU]" } })
}

/// A small valid visual lesson, in Uzbek only.
fn visual_document() -> Value {
    let text = |uz: &str| json!({ "uz": uz });
    let step = |id: &str| {
        json!({
            "id": id,
            "title": text("[QADAM]"),
            "text": { "uz": [{ "kind": "p", "content": ["[MATN]"] }] },
            "description": text("[TAVSIF]"),
            "links": { "a-b": "ok" },
            "nodes": { "a": "highlight" },
        })
    };
    json!({
        "title": text("[VIZUAL]"),
        "summary": text("[XULOSA]"),
        "duration": 5,
        "level": 1,
        "scene": {
            "grid": { "cols": 8, "rows": 4 },
            "groups": [
                { "id": "ns", "kind": "namespace", "label": text("ns"),
                  "x": 0, "y": 0, "w": 6, "h": 4 }
            ],
            "nodes": [
                { "id": "a", "kind": "pod", "label": text("a"), "x": 1, "y": 1, "group": "ns" },
                { "id": "b", "kind": "pod", "label": text("b"), "x": 4, "y": 1, "group": "ns" }
            ],
            "links": [{ "id": "a-b", "from": "a", "to": "b" }]
        },
        "steps": [step("one"), step("two")]
    })
}

#[tokio::test]
async fn who_reaches_the_teacher_pages() {
    let app = app().await;
    let teacher = Uuid::now_v7();
    app.ok(
        teacher,
        TEACHER,
        Method::PUT,
        PROFILE,
        Some(form("ustoz", true)),
    )
    .await;

    let teach: [(Method, &str, Option<Value>); 3] = [
        (Method::GET, HOME, None),
        (Method::GET, PROFILE, None),
        (Method::PUT, PROFILE, Some(form("another", false))),
    ];
    for (method, uri, body) in teach {
        let anonymous = app
            .client
            .json(method.clone(), uri, None, body.clone())
            .await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        for (who, roles) in [
            ("learner", LEARNER),
            ("moderator", MODERATOR),
            ("administrator", ADMIN),
        ] {
            let res = app
                .call(Uuid::now_v7(), roles, method.clone(), uri, body.clone())
                .await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "{who}: {method} {uri}");
        }
        // A teacher, and an administrator who is a teacher too.
        for roles in [TEACHER, &["student", "staff", "teacher", "kubesec-admin"]] {
            let res = app
                .call(Uuid::now_v7(), roles, method.clone(), uri, body.clone())
                .await;
            // The second caller of PUT finds the address taken: it got past the guard.
            assert!(
                res.status == StatusCode::OK || res.status == StatusCode::CONFLICT,
                "{method} {uri}: {}",
                res.status
            );
        }
    }

    // Another teacher sees their own (empty) home and profile, never this teacher's.
    let other = app
        .ok(Uuid::now_v7(), TEACHER, Method::GET, PROFILE, None)
        .await;
    assert_eq!(other["slug"], Value::Null);
    assert_eq!(other["public"], false);

    // The switch is the administrators'.
    let body = Some(json!({ "hidden": true }));
    let anonymous = app
        .client
        .json(Method::POST, &hide(teacher), None, body.clone())
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    for (who, user, roles) in [
        ("learner", Uuid::now_v7(), LEARNER),
        ("the teacher", teacher, TEACHER),
        ("another teacher", Uuid::now_v7(), TEACHER),
        ("moderator", Uuid::now_v7(), MODERATOR),
    ] {
        let res = app
            .call(user, roles, Method::POST, &hide(teacher), body.clone())
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{who}");
    }
    assert_eq!(
        app.client.get(&page("ustoz"), None).await.status,
        StatusCode::OK
    );
    let admin = Uuid::now_v7();
    let nobody = app
        .call(
            admin,
            ADMIN,
            Method::POST,
            &hide(Uuid::now_v7()),
            body.clone(),
        )
        .await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);
    let hidden = app
        .ok(admin, ADMIN, Method::POST, &hide(teacher), body)
        .await;
    assert_eq!(hidden, json!({ "hidden": true }));

    // The public page needs no token, and a token changes nothing.
    for token in [None, Some(app.issuer.token(Uuid::now_v7(), LEARNER))] {
        let res = app.client.get(&page("ustoz"), token.as_deref()).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn the_public_page_is_opt_in_and_can_be_taken_down() {
    let app = app().await;
    let teacher = Uuid::now_v7();
    let admin = Uuid::now_v7();
    // The teacher's token is a minute old, so that a later one can take the role away.
    let mut claims = app.issuer.claims(teacher, TEACHER);
    let issued = claims["iat"].as_i64().unwrap();
    claims["iat"] = json!(issued - 60);
    let token = app.issuer.sign(&claims);
    let save = async |body: Value| {
        app.client
            .json(Method::PUT, PROFILE, Some(&token), Some(body))
            .await
    };
    let public = async |language: &str| {
        app.client
            .in_language(language)
            .get(&page("aziza-k"), None)
            .await
    };

    let empty = app.client.get(PROFILE, Some(&token)).await;
    assert_eq!(
        empty.json,
        json!({ "slug": null, "public": false, "hiddenByAdmin": false, "photoMediaId": null,
                "photoUrl": null, "bio": { "uz": "", "ru": "", "en": "" }, "updatedAt": null })
    );

    // What is refused.
    let photo = Uuid::now_v7();
    let refused = save(json!({
        "slug": "A b", "photoMediaId": photo,
        "bio": { "uz": "x".repeat(1001), "en": "ok" }
    }))
    .await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.json
    );
    let fields: Vec<&str> = refused.json["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["slug", "bio.uz", "photoMediaId"]);
    for slug in ["ab", "-abc", "Aziza", "a_b_c", &"a".repeat(42)] {
        let res = save(json!({ "slug": slug })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{slug}");
    }
    let unknown = save(json!({ "slug": "aziza-k", "email": "x@example.test" })).await;
    assert!(unknown.status.is_client_error());

    // Saved, but not public: nobody sees it.
    let saved = save(form("aziza-k", false)).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    assert_eq!(saved.json["slug"], "aziza-k");
    assert_eq!(saved.json["public"], false);
    assert_eq!(
        saved.json["bio"],
        json!({ "uz": "[BIO UZ]", "ru": "[BIO RU]", "en": "" })
    );
    assert_eq!(public("uz").await.status, StatusCode::NOT_FOUND);

    // Another teacher cannot take the address.
    let taken = app
        .call(
            Uuid::now_v7(),
            TEACHER,
            Method::PUT,
            PROFILE,
            Some(form("aziza-k", true)),
        )
        .await;
    assert_eq!(taken.status, StatusCode::CONFLICT);
    assert_eq!(taken.json["code"], "slug-taken");

    // Public, with a photo, courses and live lessons.
    sqlx::query(
        "INSERT INTO catalog.media (id, content_type, size_bytes, width, height, object_key, \
         sha256, created_by) VALUES ($1, 'image/png', 10, 1, 1, 'media/test.png', $2, $3)",
    )
    .bind(photo)
    .bind("0".repeat(64))
    .bind(teacher)
    .execute(&app.db.pool)
    .await
    .unwrap();
    let mut with_photo = form("aziza-k", true);
    with_photo["photoMediaId"] = json!(photo);
    let saved = save(with_photo.clone()).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    let photo_url = saved.json["photoUrl"].as_str().unwrap().to_owned();
    assert!(photo_url.contains(&photo.to_string()), "{photo_url}");

    let course = insert_course(&app.db.pool, &NewCourse::sample("taught")).await;
    let hidden_course = insert_course(
        &app.db.pool,
        &NewCourse::sample("unfinished").status(catalog::domain::ContentStatus::Draft),
    )
    .await;
    insert_course(&app.db.pool, &NewCourse::sample("not-mine")).await;
    for id in [course.id, hidden_course.id] {
        app.ok(
            admin,
            ADMIN,
            Method::PUT,
            &format!("/api/v1/admin/courses/{id}/teachers"),
            Some(json!({ "userIds": [teacher] })),
        )
        .await;
    }
    let lesson = |title: &str, access: &str, days: i64| {
        json!({ "title": title, "startsAt": in_time(Duration::days(days)), "durationMin": 60,
                "provider": "bbb", "access": access })
    };
    let open = app
        .client
        .json(
            Method::POST,
            "/api/v1/live",
            Some(&token),
            Some(lesson("[OCHIQ DARS]", "public", 3)),
        )
        .await;
    assert_eq!(open.status, StatusCode::CREATED, "{}", open.json);
    for body in [
        lesson("[YOPIQ DARS]", "signed_in", 2),
        lesson("[UZOQ DARS]", "public", 70),
    ] {
        let made = app
            .client
            .json(Method::POST, "/api/v1/live", Some(&token), Some(body))
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    }
    let foreign = app
        .call(
            Uuid::now_v7(),
            TEACHER,
            Method::POST,
            "/api/v1/live",
            Some(lesson("[BOSHQA USTOZ]", "public", 1)),
        )
        .await;
    assert_eq!(foreign.status, StatusCode::CREATED, "{}", foreign.json);

    let uz = public("uz").await;
    assert_eq!(uz.status, StatusCode::OK, "{}", uz.json);
    assert_eq!(
        uz.json,
        json!({
            "slug": "aziza-k", "name": "[ISM]", "photoUrl": photo_url, "bio": "[BIO UZ]",
            "locale": "uz", "localeFallback": false,
            "courses": [{ "slug": "taught", "title": "[KURS] taught" }],
            "live": [{ "id": open.json["id"], "title": "[OCHIQ DARS]",
                       "startsAt": open.json["startsAt"], "durationMin": 60,
                       "state": "scheduled" }],
        })
    );
    // Nothing private: no e-mail address, no account id.
    let text = String::from_utf8_lossy(&uz.body).to_string();
    assert!(!text.contains(&teacher.to_string()), "{text}");
    assert!(!text.contains("example.test"), "{text}");
    assert!(!text.to_lowercase().contains("email"), "{text}");

    // The reader's language when the teacher wrote in it, else Uzbek.
    let ru = public("ru").await;
    assert_eq!(ru.json["bio"], "[BIO RU]");
    assert_eq!(ru.json["locale"], "ru");
    assert_eq!(ru.json["localeFallback"], false);
    let en = public("en").await;
    assert_eq!(en.json["bio"], "[BIO UZ]");
    assert_eq!(en.json["locale"], "uz");
    assert_eq!(en.json["localeFallback"], true);
    let mut no_text = with_photo.clone();
    no_text["bio"] = json!({});
    assert_eq!(save(no_text).await.status, StatusCode::OK);
    let en = public("en").await;
    assert_eq!(en.json["bio"], Value::Null);
    assert_eq!(en.json["locale"], "en");
    assert_eq!(en.json["localeFallback"], false);

    // An administrator takes it down: the teacher sees why, and cannot bring it back.
    let hidden = app
        .ok(
            admin,
            ADMIN,
            Method::POST,
            &hide(teacher),
            Some(json!({ "hidden": true })),
        )
        .await;
    assert_eq!(hidden["hidden"], true);
    assert_eq!(public("uz").await.status, StatusCode::NOT_FOUND);
    assert_eq!(save(with_photo.clone()).await.json["hiddenByAdmin"], true);
    assert_eq!(public("uz").await.status, StatusCode::NOT_FOUND);
    let audit: (Uuid, String, Value) = sqlx::query_as(
        "SELECT actor_id, target, details FROM admin.audit_log WHERE action = 'teacher.profile_hide'",
    )
    .fetch_one(&app.db.pool)
    .await
    .unwrap();
    assert_eq!(
        audit,
        (admin, format!("user:{teacher}"), json!({ "hidden": true }))
    );
    app.ok(
        admin,
        ADMIN,
        Method::POST,
        &hide(teacher),
        Some(json!({ "hidden": false })),
    )
    .await;
    assert_eq!(public("uz").await.status, StatusCode::OK);

    // A blocked account has no page.
    app.sql(
        "UPDATE accounts.profiles SET blocked_at = now() WHERE id = $1",
        teacher,
    )
    .await;
    assert_eq!(public("uz").await.status, StatusCode::NOT_FOUND);
    app.sql(
        "UPDATE accounts.profiles SET blocked_at = NULL WHERE id = $1",
        teacher,
    )
    .await;
    assert_eq!(public("uz").await.status, StatusCode::OK);

    // The role is gone (a newer token without it): no page, and no form.
    let demoted = app.call(teacher, LEARNER, Method::GET, PROFILE, None).await;
    assert_eq!(demoted.status, StatusCode::FORBIDDEN);
    assert_eq!(public("uz").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_home_page_gathers_the_teachers_work() {
    let app = app().await;
    let teacher = Uuid::now_v7();
    let admin = Uuid::now_v7();
    let (busy, idle) = (Uuid::now_v7(), Uuid::now_v7());
    let teach = async |method: Method, uri: &str, body: Option<Value>| {
        app.ok(teacher, TEACHER, method, uri, body).await
    };

    let empty = teach(Method::GET, HOME, None).await;
    assert_eq!(
        empty,
        json!({ "classes": [], "live": { "today": [], "upcoming": [] }, "toGrade": [],
                "stuck": [], "drafts": [] })
    );
    for days in ["0", "61", "x"] {
        let res = app
            .call(
                teacher,
                TEACHER,
                Method::GET,
                &format!("{HOME}?days={days}"),
                None,
            )
            .await;
        assert!(res.status.is_client_error(), "days={days}: {}", res.status);
    }

    // A course with a text lesson, a lab lesson and a quiz; a lab of the catalogue.
    let course = insert_course(&app.db.pool, &NewCourse::sample("home")).await;
    let [_, reading, _, quiz_lesson] = course.lesson_ids[..] else {
        panic!()
    };
    let quiz = assessment::testing::insert_quiz(&app.db.pool, quiz_lesson, 1, 100).await;
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, source, spec) \
         VALUES ('home-lab', 1, 'published', 'k8s', '[LAB]', 'id: x', '{}')",
    )
    .execute(&app.db.pool)
    .await
    .unwrap();

    // The class, two students, three assignments.
    let class = teach(
        Method::POST,
        "/api/v1/classes",
        Some(json!({ "name": "[SINF]" })),
    )
    .await;
    let class_id = id_of(&class["id"]);
    let code = class["joinCode"]["code"].as_str().unwrap().to_owned();
    for student in [busy, idle] {
        app.ok(
            student,
            LEARNER,
            Method::POST,
            "/api/v1/classes/join",
            Some(json!({ "code": code })),
        )
        .await;
    }
    let assignments = format!("/api/v1/classes/{class_id}/assignments");
    let mut made = Vec::new();
    for (kind, target) in [
        ("lesson", reading.to_string()),
        ("quiz", quiz_lesson.to_string()),
        ("lab", "home-lab".to_owned()),
    ] {
        let assignment = teach(
            Method::POST,
            &assignments,
            Some(json!({ "kind": kind, "targetId": target,
                         "dueAt": in_time(Duration::days(5)) })),
        )
        .await;
        made.push(id_of(&assignment["id"]));
    }
    // A lab that is not published cannot be assigned.
    let no_lab = app
        .call(
            teacher,
            TEACHER,
            Method::POST,
            &assignments,
            Some(json!({ "kind": "lab", "targetId": "no-such-lab" })),
        )
        .await;
    assert_eq!(no_lab.status, StatusCode::UNPROCESSABLE_ENTITY);

    // One student does all three: reads the lesson, passes the quiz, passes the lab.
    app.ok(
        busy,
        LEARNER,
        Method::POST,
        "/api/v1/enrollments",
        Some(json!({ "courseSlug": "home" })),
    )
    .await;
    app.ok(
        busy,
        LEARNER,
        Method::PUT,
        &format!("/api/v1/lessons/{reading}/progress"),
        Some(json!({ "status": "completed" })),
    )
    .await;
    let (question, option) = quiz.right(0);
    let graded = app
        .ok(
            busy,
            LEARNER,
            Method::POST,
            &format!("/api/v1/lessons/{quiz_lesson}/quiz/attempts"),
            Some(json!({ "answers": [{ "questionId": question, "optionId": option }] })),
        )
        .await;
    assert_eq!(graded["passed"], true, "{graded}");
    sqlx::query(
        "INSERT INTO labs.sessions (id, user_id, template_id, template_version, purpose, kind, \
         state, ended_at, passed_at) \
         VALUES ($1, $2, 'home-lab', 1, 'catalogue', 'k8s', 'stopped', now(), now())",
    )
    .bind(Uuid::now_v7())
    .bind(busy)
    .execute(&app.db.pool)
    .await
    .unwrap();

    // The gradebook and the progress pages read the same real modules.
    let book = teach(
        Method::GET,
        &format!("/api/v1/classes/{class_id}/gradebook"),
        None,
    )
    .await;
    let row_of = |user: Uuid| -> Value {
        book["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["userId"] == json!(user))
            .unwrap_or_else(|| panic!("no row of {user} in {book}"))
            .clone()
    };
    assert_eq!(row_of(busy)["progressPercent"], 100, "{book}");
    assert_eq!(row_of(idle)["progressPercent"], 0, "{book}");
    let progress = teach(
        Method::GET,
        &format!("/api/v1/classes/{class_id}/students/{busy}/progress"),
        None,
    )
    .await;
    assert_eq!(progress["progressPercent"], 100, "{progress}");
    let lessons = progress["courses"][0]["lessons"].as_array().unwrap();
    let lesson_of = |id: Uuid| {
        lessons
            .iter()
            .find(|l| l["lessonId"] == json!(id))
            .unwrap_or_else(|| panic!("no lesson {id} in {progress}"))
    };
    assert_eq!(lesson_of(reading)["done"], true);
    assert_eq!(lesson_of(quiz_lesson)["done"], true);
    assert_eq!(lesson_of(quiz_lesson)["scorePercent"], 100);
    assert_eq!(progress["labs"][0]["templateId"], "home-lab");
    assert_eq!(progress["labs"][0]["title"], "[LAB]");
    assert_eq!(progress["labs"][0]["done"], true);
    assert!(progress["lastActivityAt"].is_string(), "{progress}");
    let whole = teach(
        Method::GET,
        &format!("/api/v1/classes/{class_id}/progress"),
        None,
    )
    .await;
    assert_eq!(whole["students"], 2);
    assert_eq!(
        whole["labs"],
        json!([{ "templateId": "home-lab", "title": "[LAB]", "done": 1, "started": 0 }])
    );

    // Live lessons: two of this teacher's (one for the class), one of another teacher.
    let lecture = |title: &str, days: i64, extra: Value| {
        let mut body = json!({ "title": title, "startsAt": in_time(Duration::days(days)),
                               "durationMin": 60, "provider": "bbb" });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    let for_class = teach(
        Method::POST,
        "/api/v1/live",
        Some(lecture(
            "[SINF DARSI]",
            2,
            json!({ "access": "class", "classId": class_id }),
        )),
    )
    .await;
    let open = teach(
        Method::POST,
        "/api/v1/live",
        Some(lecture("[OCHIQ DARS]", 4, json!({}))),
    )
    .await;
    teach(
        Method::POST,
        "/api/v1/live",
        Some(lecture("[UZOQ DARS]", 30, json!({}))),
    )
    .await;
    app.ok(
        Uuid::now_v7(),
        TEACHER,
        Method::POST,
        "/api/v1/live",
        Some(lecture("[BOSHQA USTOZ]", 1, json!({}))),
    )
    .await;

    // Drafts: a lesson text returned by an administrator, and a visual lesson.
    app.ok(
        admin,
        ADMIN,
        Method::PUT,
        &format!("/api/v1/admin/courses/{}/teachers", course.id),
        Some(json!({ "userIds": [teacher] })),
    )
    .await;
    let written = teach(
        Method::POST,
        &format!("/api/v1/teach/content/courses/{}/lessons", course.id),
        Some(json!({ "moduleId": course.module_ids[0], "kind": "text", "title": "[YANGI DARS]" })),
    )
    .await;
    let written = id_of(&written["id"]);
    let text = format!("/api/v1/teach/content/lessons/{written}/uz");
    let copy = teach(Method::GET, &text, None).await;
    teach(
        Method::PUT,
        &format!("{text}/draft"),
        Some(json!({
            "title": "[YANGI DARS]",
            "blocks": [{ "type": "richText", "nodes": [{ "kind": "p", "content": ["matn"] }] }],
            "baseUpdatedAt": copy["working"]["updatedAt"],
        })),
    )
    .await;
    teach(Method::POST, &format!("{text}/submit"), None).await;
    let home = teach(Method::GET, HOME, None).await;
    assert_eq!(home["drafts"][0]["state"], "submitted", "{home}");
    app.ok(
        admin,
        ADMIN,
        Method::POST,
        &format!("/api/v1/admin/content/lessons/{written}/uz/return"),
        Some(json!({ "note": "[IZOH]" })),
    )
    .await;
    let visual = teach(
        Method::POST,
        "/api/v1/teach/visual-lessons",
        Some(json!({ "slug": "my-walk", "data": visual_document() })),
    )
    .await;
    // Another teacher's work is not in this teacher's home.
    app.ok(
        Uuid::now_v7(),
        TEACHER,
        Method::POST,
        "/api/v1/teach/visual-lessons",
        Some(json!({ "slug": "their-walk", "data": visual_document() })),
    )
    .await;

    // Three days pass: the deadlines are over and the idle student did nothing.
    for id in &made {
        app.sql(
            "UPDATE classroom.assignments SET due_at = now() - interval '1 hour', \
             created_at = now() - interval '4 days' WHERE id = $1",
            *id,
        )
        .await;
    }
    app.sql(
        "UPDATE classroom.members SET joined_at = now() - interval '3 days 1 hour' \
         WHERE class_id = $1 AND role = 'student'",
        class_id,
    )
    .await;

    let home = teach(Method::GET, &format!("{HOME}?days=3"), None).await;
    assert_eq!(home["classes"].as_array().unwrap().len(), 1, "{home}");
    let class = &home["classes"][0];
    assert_eq!(class["id"], json!(class_id));
    assert_eq!(class["name"], "[SINF]");
    assert_eq!(class["students"], 2);
    // One of the two students has done everything.
    assert_eq!(class["averageProgress"], 50, "{home}");
    assert_eq!(class["nextLive"]["id"], for_class["id"]);
    assert_eq!(class["nextLive"]["className"], "[SINF]");

    let live: Vec<&Value> = home["live"]["today"]
        .as_array()
        .unwrap()
        .iter()
        .chain(home["live"]["upcoming"].as_array().unwrap())
        .collect();
    let titles: Vec<&str> = live.iter().map(|l| l["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["[SINF DARSI]", "[OCHIQ DARS]"], "{home}");
    assert_eq!(live[0]["access"], "class");
    assert_eq!(live[0]["classId"], json!(class_id));
    assert_eq!(live[1]["id"], open["id"]);
    assert_eq!(live[1]["classId"], Value::Null);
    assert_eq!(home["live"]["today"], json!([]));

    // Nothing waits for a grade: the list is the overdue work (D-257).
    let overdue = home["toGrade"].as_array().unwrap();
    assert_eq!(overdue.len(), 3, "{home}");
    let kinds: Vec<&str> = overdue
        .iter()
        .map(|o| o["assignment"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["lesson", "quiz", "lab"]);
    for item in overdue {
        assert_eq!(item["classId"], json!(class_id));
        assert_eq!(item["students"], 2);
        assert_eq!(item["allowLate"], true);
        assert_eq!(
            item["missing"],
            json!([{ "id": idle, "name": "[ISM]" }]),
            "{item}"
        );
    }
    assert_eq!(overdue[2]["assignment"]["title"], "[LAB]");

    // The idle student is listed at exactly three days, and not at four; the busy one has no
    // open assignment and is never listed.
    assert_eq!(home["stuck"].as_array().unwrap().len(), 1, "{home}");
    let stuck = &home["stuck"][0];
    assert_eq!(stuck["student"], json!({ "id": idle, "name": "[ISM]" }));
    assert_eq!(stuck["classId"], json!(class_id));
    assert_eq!(stuck["daysIdle"], 3);
    assert_eq!(stuck["lastActivityAt"], Value::Null);
    assert_eq!(stuck["assignment"]["id"], json!(made[0]));
    let later = teach(Method::GET, &format!("{HOME}?days=4"), None).await;
    assert_eq!(later["stuck"], json!([]));
    // The default is seven days.
    assert_eq!(teach(Method::GET, HOME, None).await["stuck"], json!([]));

    let drafts = home["drafts"].as_array().unwrap();
    assert_eq!(drafts.len(), 2, "{home}");
    assert_eq!(drafts[0]["kind"], "visual");
    assert_eq!(drafts[0]["id"], visual["id"]);
    assert_eq!(drafts[0]["title"], "[VIZUAL]");
    assert_eq!(drafts[0]["courseTitle"], Value::Null);
    assert_eq!(drafts[0]["locale"], "uz");
    assert_eq!(drafts[0]["state"], "draft");
    assert_eq!(drafts[0]["reviewNote"], Value::Null);
    assert_eq!(drafts[1]["kind"], "lesson");
    assert_eq!(drafts[1]["id"], json!(written));
    assert_eq!(drafts[1]["title"], "[YANGI DARS]");
    assert_eq!(drafts[1]["courseTitle"], "[KURS] home");
    assert_eq!(drafts[1]["locale"], "uz");
    assert_eq!(drafts[1]["state"], "returned");
    assert_eq!(drafts[1]["reviewNote"], "[IZOH]");

    // Another teacher, and an administrator who teaches nothing, see none of it; the class and
    // its students stay closed to the other teacher.
    let other = Uuid::now_v7();
    let theirs = app.ok(other, TEACHER, Method::GET, HOME, None).await;
    assert_eq!(theirs["classes"], json!([]));
    assert_eq!(theirs["toGrade"], json!([]));
    assert_eq!(theirs["stuck"], json!([]));
    for uri in [
        format!("/api/v1/classes/{class_id}/progress"),
        format!("/api/v1/classes/{class_id}/students/{busy}/progress"),
        format!("/api/v1/classes/{class_id}/gradebook"),
    ] {
        let res = app.call(other, TEACHER, Method::GET, &uri, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
    }
}
