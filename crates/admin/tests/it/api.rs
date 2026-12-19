//! Admin API: access control, reads over the other modules, audited mutations.

use axum::http::{Method, StatusCode};
use catalog::testing::{NewCourse, insert_course};
use platform::testing::TestResponse;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{audit_actions, cancelled_order, paid_order, profile, setup};

const READS: &[&str] = &[
    "/api/v1/admin/overview",
    "/api/v1/admin/users",
    "/api/v1/admin/courses",
    "/api/v1/admin/exams",
    "/api/v1/admin/articles",
    "/api/v1/admin/payments",
    "/api/v1/admin/payments/stats",
    "/api/v1/admin/settings",
    "/api/v1/admin/audit",
];

#[tokio::test]
async fn every_route_needs_the_admin_role() {
    let ctx = setup().await;
    let student = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    for uri in READS {
        assert_eq!(
            ctx.client.get(uri, None).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
        let refused = ctx.client.get(uri, Some(&student)).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(ctx.get(uri).await.status, StatusCode::OK, "{uri}");
    }
    let target = Uuid::now_v7();
    for uri in [
        format!("/api/v1/admin/users/{target}/block"),
        format!("/api/v1/admin/users/{target}/unblock"),
        format!("/api/v1/admin/users/{target}/lessons/{target}/complete"),
        format!("/api/v1/admin/certificates/{target}/revoke"),
        format!("/api/v1/admin/threads/{target}/hide"),
        format!("/api/v1/admin/comments/{target}/hide"),
    ] {
        let refused = ctx
            .client
            .json(
                Method::POST,
                &uri,
                Some(&student),
                Some(json!({"reason": "test"})),
            )
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{uri}");
    }
    assert!(audit_actions(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn users_are_listed_filtered_and_blocked_with_an_audit_trail() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let ali = profile(pool, "Ali Valiyev", "ali@example.test").await;
    let vali = profile(pool, "Vali 100%_", "vali@example.test").await;
    let team = profile(pool, "Jamoa Egasi", "team@example.test").await;
    paid_order(pool, ali, "pro", 100).await;
    paid_order(pool, team, "team", 200).await;

    let all = ctx.get("/api/v1/admin/users?limit=2").await;
    assert_eq!(all.status, StatusCode::OK);
    let items = all.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], team.to_string());
    assert_eq!(items[0]["plan"], "team");
    assert_eq!(items[0]["status"], "active");
    assert_eq!(items[0]["email"], "team@example.test");
    let cursor = all.json["nextCursor"].as_str().unwrap();
    let rest = ctx
        .get(&format!("/api/v1/admin/users?limit=2&cursor={cursor}"))
        .await;
    assert_eq!(rest.json["items"][0]["id"], ali.to_string());
    assert_eq!(rest.json["nextCursor"], Value::Null);

    let ids = |res: &TestResponse| -> Vec<String> {
        res.json["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        ids(&ctx.get("/api/v1/admin/users?plan=pro").await),
        [ali.to_string()]
    );
    assert_eq!(
        ids(&ctx.get("/api/v1/admin/users?plan=free").await),
        [vali.to_string()]
    );
    assert_eq!(
        ids(&ctx.get("/api/v1/admin/users?q=VALIYEV").await),
        [ali.to_string()]
    );
    // `%` and `_` are literal.
    assert_eq!(
        ids(&ctx.get("/api/v1/admin/users?q=100%25_").await),
        [vali.to_string()]
    );
    assert_eq!(
        ids(&ctx.get("/api/v1/admin/users?q=%25").await),
        [vali.to_string()]
    );
    assert!(ids(&ctx.get("/api/v1/admin/users?status=invited").await).is_empty());
    let bad = ctx.get("/api/v1/admin/users?status=deleted").await;
    assert!(bad.status.is_client_error());

    // Block: reason required, not yourself, unknown user 404, nothing audited for refusals.
    let uri = format!("/api/v1/admin/users/{vali}/block");
    assert_eq!(
        ctx.post(&uri, Some(json!({"reason": "  "}))).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        ctx.post(
            &format!("/api/v1/admin/users/{}/block", ctx.admin),
            Some(json!({"reason": "x"}))
        )
        .await
        .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        ctx.post(
            &format!("/api/v1/admin/users/{}/block", Uuid::now_v7()),
            Some(json!({"reason": "spam"}))
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert!(audit_actions(pool).await.is_empty());

    let blocked = ctx.post(&uri, Some(json!({"reason": "spam"}))).await;
    assert_eq!(blocked.status, StatusCode::NO_CONTENT);
    let reason: Option<String> =
        sqlx::query_scalar("SELECT blocked_reason FROM accounts.profiles WHERE id = $1")
            .bind(vali)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(reason.as_deref(), Some("spam"));
    assert_eq!(
        ids(&ctx.get("/api/v1/admin/users?status=blocked").await),
        [vali.to_string()]
    );
    let unblocked = ctx
        .post(&format!("/api/v1/admin/users/{vali}/unblock"), None)
        .await;
    assert_eq!(unblocked.status, StatusCode::NO_CONTENT);
    assert!(
        ctx.get("/api/v1/admin/users?status=blocked").await.json["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    assert_eq!(
        audit_actions(pool).await,
        [
            ("user.block".to_owned(), format!("user:{vali}")),
            ("user.unblock".to_owned(), format!("user:{vali}")),
        ]
    );
    let log = ctx.get("/api/v1/admin/audit").await;
    assert_eq!(log.json["items"][0]["action"], "user.unblock");
    assert_eq!(log.json["items"][1]["details"]["reason"], "spam");
    assert_eq!(log.json["items"][1]["actorId"], ctx.admin.to_string());
}

#[tokio::test]
async fn overview_and_payments_add_up() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let buyer = profile(pool, "Xaridor", "buyer@example.test").await;
    let other = profile(pool, "Boshqa", "other@example.test").await;
    let order = paid_order(pool, buyer, "pro", 100_000).await;
    cancelled_order(pool, other).await;

    let overview = ctx.get("/api/v1/admin/overview").await;
    assert_eq!(overview.status, StatusCode::OK);
    assert_eq!(overview.json["users"], 2);
    assert_eq!(overview.json["activeSubscriptions"], 1);
    assert_eq!(overview.json["revenueTiyin30d"], 100_000);
    assert_eq!(overview.json["labSessions"], Value::Null);
    let months = overview.json["signupsByMonth"].as_array().unwrap();
    assert_eq!(months.len(), 12);
    assert_eq!(months[11]["count"], 2);
    assert_eq!(overview.json["recentEvents"][0]["kind"], "payment");
    assert_eq!(
        overview.json["recentEvents"][0]["text"],
        "Xaridor Pro obunasini oldi"
    );

    let stats = ctx.get("/api/v1/admin/payments/stats").await;
    assert_eq!(
        stats.json,
        json!({"revenueTiyin": 100_000, "revenueTiyin30d": 100_000,
               "activeSubscriptions": 1, "cancelled": 1, "refunded": 0})
    );
    let payments = ctx.get("/api/v1/admin/payments").await;
    let items = payments.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["status"], "cancelled");
    assert_eq!(items[1]["id"], order.to_string());
    assert_eq!(items[1]["userName"], "Xaridor");
    assert_eq!(items[1]["amountTiyin"], 100_000);
    let paid = ctx.get("/api/v1/admin/payments?status=paid").await;
    assert_eq!(paid.json["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn courses_exams_and_articles_are_readable_in_every_status() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let published = insert_course(pool, &NewCourse::sample("ochiq")).await;
    let draft = insert_course(
        pool,
        &NewCourse::sample("qoralama").status(catalog::domain::ContentStatus::Draft),
    )
    .await;
    for _ in 0..2 {
        sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
            .bind(Uuid::now_v7())
            .bind(published.id)
            .execute(pool)
            .await
            .unwrap();
    }
    let exam = assessment::testing::insert_exam(pool, published.id, 3, 70, Some(2), 1800).await;
    sqlx::query(
        "INSERT INTO catalog.articles (id, slug, tag, title, author_name, status) \
         VALUES ($1, 'qoralama-maqola', 'devops', '[SARLAVHA]', '[MUALLIF]', 'draft')",
    )
    .bind(Uuid::now_v7())
    .execute(pool)
    .await
    .unwrap();

    let courses = ctx.get("/api/v1/admin/courses").await;
    let items = courses.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], draft.id.to_string());
    assert_eq!(items[0]["status"], "draft");
    assert_eq!(items[1]["students"], 2);
    let drafts = ctx.get("/api/v1/admin/courses?status=draft").await;
    assert_eq!(drafts.json["items"].as_array().unwrap().len(), 1);

    let detail = ctx
        .get(&format!("/api/v1/admin/courses/{}", published.id))
        .await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(detail.json["students"], 2);
    assert_eq!(detail.json["plan"], "free");
    let lessons: usize = detail.json["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["lessons"].as_array().unwrap().len())
        .sum();
    assert_eq!(lessons, published.lesson_ids.len());
    assert_eq!(
        ctx.get(&format!("/api/v1/admin/courses/{}", Uuid::now_v7()))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let exams = ctx.get("/api/v1/admin/exams").await;
    assert_eq!(exams.json[0]["questions"], 3);
    assert_eq!(exams.json[0]["passMark"], 70);
    assert!(
        exams.json[0]["courseCode"]
            .as_str()
            .unwrap()
            .starts_with("TST-")
    );
    let builder = ctx.get(&format!("/api/v1/admin/exams/{}", exam.id)).await;
    assert_eq!(builder.status, StatusCode::OK);
    assert_eq!(
        builder.json["settings"],
        json!({"timeLimitSeconds": 1800, "passMark": 70, "attemptsAllowed": 2})
    );
    let questions = builder.json["questions"].as_array().unwrap();
    assert_eq!(questions.len(), 3);
    assert_eq!(questions[0]["correctIndex"], 0);
    assert!(questions[0]["options"].as_array().unwrap().len() >= 2);

    let articles = ctx.get("/api/v1/admin/articles").await;
    assert_eq!(articles.json[0]["status"], "draft");
    assert_eq!(articles.json[0]["views"], Value::Null);
    assert_eq!(articles.json[0]["publishedAt"], Value::Null);
}

#[tokio::test]
async fn labs_answer_501() {
    let ctx = setup().await;
    let res = ctx.get("/api/v1/admin/labs").await;
    assert_eq!(res.status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(res.json["code"], "not-implemented");
}

#[tokio::test]
async fn certificates_are_revoked_and_content_hidden_with_audit() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let user = profile(pool, "Egasi", "owner@example.test").await;
    let certificate = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO certificates.certificates (id, user_id, course_id, code, holder_name, \
         course_slug, course_title, source_event_id) \
         VALUES ($1, $2, $3, 'KS-AAAA-BBBB-CCCC', 'Egasi', 'kurs', '[KURS]', $4)",
    )
    .bind(certificate)
    .bind(user)
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .execute(pool)
    .await
    .unwrap();
    let uri = format!("/api/v1/admin/certificates/{certificate}/revoke");
    assert_eq!(
        ctx.post(&uri, Some(json!({}))).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        ctx.post(&uri, Some(json!({"reason": "copied answers"})))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    // Revoking twice is a 404 and writes nothing.
    assert_eq!(
        ctx.post(&uri, Some(json!({"reason": "again"})))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let revoked: bool = sqlx::query_scalar(
        "SELECT revoked_at IS NOT NULL FROM certificates.certificates WHERE id = $1",
    )
    .bind(certificate)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(revoked);

    let forum = community::PgCommunity::new(pool.clone());
    let thread = match forum
        .create_thread(user, "Spam mavzusi", "[MATN]", "spam")
        .await
        .unwrap()
    {
        community::Posted::Stored(row) => row.id,
        community::Posted::RateLimited => panic!("rate limited"),
    };
    let target = community::domain::Target::Thread(thread);
    let comment = match forum
        .create_comment(user, &target, Some(user), "spam")
        .await
        .unwrap()
    {
        community::Posted::Stored(row) => row.id,
        community::Posted::RateLimited => panic!("rate limited"),
    };
    assert_eq!(
        ctx.post(&format!("/api/v1/admin/comments/{comment}/hide"), None)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        ctx.post(&format!("/api/v1/admin/threads/{thread}/hide"), None)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        ctx.post(&format!("/api/v1/admin/threads/{thread}/hide"), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(forum.thread(thread).await.unwrap().is_none());

    assert_eq!(
        audit_actions(pool).await,
        [
            (
                "certificate.revoke".to_owned(),
                format!("certificate:{certificate}")
            ),
            ("comment.hide".to_owned(), format!("comment:{comment}")),
            ("thread.hide".to_owned(), format!("thread:{thread}")),
        ]
    );
    let page = ctx.get("/api/v1/admin/audit?limit=2").await;
    assert_eq!(page.json["items"].as_array().unwrap().len(), 2);
    let cursor = page.json["nextCursor"].as_str().unwrap();
    let rest = ctx
        .get(&format!("/api/v1/admin/audit?limit=2&cursor={cursor}"))
        .await;
    assert_eq!(rest.json["items"][0]["action"], "certificate.revoke");
}

/// D-115: teachers hide forum threads and comments with the administrators; the audit log names
/// the teacher. Other staff roles may not, and the rest of the admin API stays closed to teachers.
#[tokio::test]
async fn teachers_hide_threads_and_comments_too() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let author = profile(pool, "Ali Valiyev", "ali@example.test").await;
    let forum = community::PgCommunity::new(pool.clone());
    let thread = match forum
        .create_thread(author, "Spam mavzusi", "[MATN]", "spam")
        .await
        .unwrap()
    {
        community::Posted::Stored(row) => row.id,
        community::Posted::RateLimited => panic!("rate limited"),
    };
    let target = community::domain::Target::Thread(thread);
    let comment = match forum
        .create_comment(author, &target, Some(author), "spam")
        .await
        .unwrap()
    {
        community::Posted::Stored(row) => row.id,
        community::Posted::RateLimited => panic!("rate limited"),
    };
    let hide = |uri: String, roles: &'static [&'static str], who: Uuid| {
        let token = ctx.issuer.token(who, roles);
        let client = &ctx.client;
        async move {
            client
                .json(Method::POST, &uri, Some(&token), None)
                .await
                .status
        }
    };

    let support = Uuid::now_v7();
    assert_eq!(
        hide(
            format!("/api/v1/admin/comments/{comment}/hide"),
            &["support"],
            support
        )
        .await,
        StatusCode::FORBIDDEN
    );
    let teacher = Uuid::now_v7();
    assert_eq!(
        hide(
            format!("/api/v1/admin/comments/{comment}/hide"),
            &["teacher"],
            teacher
        )
        .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        hide(
            format!("/api/v1/admin/threads/{thread}/hide"),
            &["teacher"],
            teacher
        )
        .await,
        StatusCode::NO_CONTENT
    );
    assert!(forum.thread(thread).await.unwrap().is_none());
    let teacher_token = ctx.issuer.token(teacher, &["teacher"]);
    assert_eq!(
        ctx.client
            .get("/api/v1/admin/audit", Some(&teacher_token))
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    let actors: Vec<(String, Uuid)> =
        sqlx::query_as("SELECT action, actor_id FROM admin.audit_log ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(
        actors,
        [
            ("comment.hide".to_owned(), teacher),
            ("thread.hide".to_owned(), teacher)
        ]
    );
}

#[tokio::test]
async fn settings_report_configuration() {
    let ctx = setup().await;
    let settings = ctx.get("/api/v1/admin/settings").await;
    assert_eq!(settings.json["name"], "KubeSec.uz");
    assert_eq!(settings.json["supportEmail"], Value::Null);
    assert_eq!(
        settings.json["integrations"],
        json!([
            {"key": "payme", "enabled": true},
            {"key": "click", "enabled": false},
            {"key": "smtp", "enabled": true},
            {"key": "objectStorage", "enabled": false},
            {"key": "telegram", "enabled": false},
        ])
    );
    assert_eq!(
        settings.json["security"][0],
        json!({"key": "auditLog", "enabled": true})
    );
}

#[tokio::test]
async fn a_lesson_override_needs_a_reason_and_is_audited() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let course = insert_course(pool, &NewCourse::sample("kurs")).await;
    let lab = course.lesson_ids[2];
    let user = profile(pool, "Talaba", "student@example.test").await;
    let uri = format!("/api/v1/admin/users/{user}/lessons/{lab}/complete");
    let reason = || Some(json!({"reason": "  lab checked by hand  "}));

    for bad in [
        json!({}),
        json!({"reason": " "}),
        json!({"reason": "x".repeat(501)}),
        json!({"reason": "ok", "verified": true}),
    ] {
        assert_eq!(
            ctx.post(&uri, Some(bad.clone())).await.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }
    assert_eq!(
        ctx.post(&uri, reason()).await.status,
        StatusCode::NOT_FOUND,
        "not enrolled"
    );
    sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
        .bind(user)
        .bind(course.id)
        .execute(pool)
        .await
        .unwrap();
    let unknown = format!(
        "/api/v1/admin/users/{user}/lessons/{}/complete",
        Uuid::now_v7()
    );
    assert_eq!(
        ctx.post(&unknown, reason()).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(audit_actions(pool).await.is_empty(), "nothing changed yet");

    assert_eq!(
        ctx.post(&uri, reason()).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        ctx.post(&uri, reason()).await.status,
        StatusCode::CONFLICT,
        "it counts already"
    );
    let (verified_by, lessons): (String, i64) = sqlx::query_as(
        "SELECT min(verified_by), count(*) FROM learning.lesson_progress WHERE user_id = $1",
    )
    .bind(user)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        (verified_by.as_str(), lessons),
        ("override", 1),
        "one lesson"
    );
    let event: Value = sqlx::query_scalar("SELECT payload FROM learning.outbox")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(event["type"], "lesson.completed");
    assert_eq!(event["actor"]["id"], ctx.admin.to_string());
    assert_eq!(event["data"]["userId"], user.to_string());

    let log = ctx.get("/api/v1/admin/audit").await;
    let entries = log.json["items"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["action"], "lesson.override");
    assert_eq!(entries[0]["target"], format!("user:{user}"));
    assert_eq!(
        entries[0]["details"],
        json!({"lessonId": lab, "courseId": course.id, "reason": "lab checked by hand"})
    );
}
