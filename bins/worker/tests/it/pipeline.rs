//! The worker's wiring: events written by producers reach the consumers through the relay.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use catalog::testing::{NewCourse, insert_course};
use certificates::testing::MemoryPdfStore;
use notifications::testing::MemoryMailer;
use platform::outbox::{Actor, Relay, RelayConfig, enqueue};
use platform::testing::{TestDb, redis, test_db};
use uuid::Uuid;

async fn profile(pool: &sqlx::PgPool, user: Uuid) {
    sqlx::query("INSERT INTO accounts.profiles (id, display_name, email) VALUES ($1, '[ISM]', $2)")
        .bind(user)
        .bind(format!("{}@example.test", user.simple()))
        .execute(pool)
        .await
        .unwrap();
}

async fn kinds(pool: &sqlx::PgPool, user: Uuid) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT kind FROM notifications.notifications WHERE user_id = $1 ORDER BY id",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn database() -> TestDb {
    test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &learning::MIGRATOR,
        &assessment::MIGRATOR,
        &gamification::MIGRATOR,
        &certificates::MIGRATOR,
        &billing::MIGRATOR,
        &community::MIGRATOR,
        &classroom::MIGRATOR,
        &live::MIGRATOR,
        &labs::MIGRATOR,
        &ctf::MIGRATOR,
        &notifications::MIGRATOR,
        &admin::MIGRATOR,
    ])
    .await
}

#[tokio::test]
async fn learning_and_assessment_events_grant_points() {
    let db = database().await;
    let deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: None,
        mailer: None,
        identity: None,
        live: Default::default(),
    };
    let relay = Relay::new(
        db.pool.clone(),
        worker::producer_schemas(),
        worker::handlers(&deps).unwrap(),
        RelayConfig::default(),
    );
    let user = Uuid::now_v7();
    profile(&db.pool, user).await;
    let mut conn = db.pool.acquire().await.unwrap();
    enqueue(
        &mut conn,
        learning::SCHEMA,
        Actor::User { id: user },
        &learning::app::LessonCompleted {
            user_id: user,
            lesson_id: Uuid::now_v7(),
            course_id: Uuid::now_v7(),
            lesson_kind: catalog::domain::LessonKind::Lab,
            course_completed: true,
        },
    )
    .await
    .unwrap();
    enqueue(
        &mut conn,
        assessment::SCHEMA,
        Actor::User { id: user },
        &assessment::app::ExamPassed {
            user_id: user,
            exam_id: Uuid::now_v7(),
            course_id: Uuid::now_v7(),
            attempt_id: Uuid::now_v7(),
            score_percent: 90,
        },
    )
    .await
    .unwrap();
    drop(conn);

    let stats = relay.poll_once().await.unwrap();
    assert_eq!(stats.published, 2);
    let total: i64 = sqlx::query_scalar(
        "SELECT sum(amount)::bigint FROM gamification.points_ledger WHERE user_id = $1",
    )
    .bind(user)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(total, 30 + 100 + 50);
    assert_eq!(relay.poll_once().await.unwrap().published, 0);
    // exam.passed also reached the notifications consumer.
    assert_eq!(kinds(&db.pool, user).await, ["exam_passed"]);

    // The rebuild job runs against the same data.
    let jobs = worker::jobs(&deps).unwrap();
    let rebuild = jobs
        .iter()
        .find(|j| j.name == "leaderboard-rebuild")
        .unwrap();
    (rebuild.run)().await.unwrap();
    let mut redis = redis().await;
    let score: Option<f64> = redis::cmd("ZSCORE")
        .arg(format!("{}:lb:all", deps.redis_prefix))
        .arg(user.to_string())
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(score, Some(180.0));
}

#[tokio::test]
async fn completing_a_course_issues_a_certificate_and_renders_its_pdf() {
    let db = database().await;
    let store = Arc::new(MemoryPdfStore::new());
    let deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: Some(store.clone()),
        mailer: None,
        identity: None,
        live: Default::default(),
    };
    let relay = Relay::new(
        db.pool.clone(),
        worker::producer_schemas(),
        worker::handlers(&deps).unwrap(),
        RelayConfig::default(),
    );
    let user = Uuid::now_v7();
    let course = insert_course(&db.pool, &NewCourse::sample("worker-sertifikat")).await;
    profile(&db.pool, user).await;
    sqlx::query(
        "INSERT INTO learning.enrollments (user_id, course_id, completed_at) VALUES ($1, $2, now())",
    )
    .bind(user)
    .bind(course.id)
    .execute(&db.pool)
    .await
    .unwrap();
    let mut conn = db.pool.acquire().await.unwrap();
    enqueue(
        &mut conn,
        learning::SCHEMA,
        Actor::User { id: user },
        &learning::app::LessonCompleted {
            user_id: user,
            lesson_id: course.lesson_ids[3],
            course_id: course.id,
            lesson_kind: catalog::domain::LessonKind::Quiz,
            course_completed: true,
        },
    )
    .await
    .unwrap();
    drop(conn);

    // One poll: lesson.completed → points and the certificate; the certificates schema is
    // polled after learning, so certificate.issued → PDF goes out in the same pass.
    assert_eq!(relay.poll_once().await.unwrap().published, 2);
    let (id, key): (Uuid, Option<String>) = sqlx::query_as(
        "SELECT id, pdf_object_key FROM certificates.certificates WHERE user_id = $1",
    )
    .bind(user)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let expected = format!("certificates/{id}.pdf");
    assert_eq!(key.as_deref(), Some(expected.as_str()));
    assert!(store.get(&expected).unwrap().starts_with(b"%PDF-"));
    assert_eq!(relay.poll_once().await.unwrap().published, 0);
    assert_eq!(kinds(&db.pool, user).await, ["certificate_issued"]);

    // The backfill job finds nothing left to render.
    let jobs = worker::jobs(&deps).unwrap();
    let backfill = jobs
        .iter()
        .find(|j| j.name == "certificate-pdf-backfill")
        .unwrap();
    (backfill.run)().await.unwrap();
}

#[tokio::test]
async fn a_new_account_gets_a_welcome_notification_and_email() {
    let db = database().await;
    let mailer = Arc::new(MemoryMailer::new());
    let deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: None,
        mailer: Some(mailer.clone()),
        identity: None,
        live: Default::default(),
    };
    let relay = Relay::new(
        db.pool.clone(),
        worker::producer_schemas(),
        worker::handlers(&deps).unwrap(),
        RelayConfig::default(),
    );
    let user = Uuid::now_v7();
    profile(&db.pool, user).await;
    let mut conn = db.pool.acquire().await.unwrap();
    enqueue(
        &mut conn,
        accounts::SCHEMA,
        Actor::User { id: user },
        &accounts::app::UserRegistered { user_id: user },
    )
    .await
    .unwrap();
    drop(conn);

    assert_eq!(relay.poll_once().await.unwrap().published, 1);
    assert_eq!(kinds(&db.pool, user).await, ["welcome"]);

    let jobs = worker::jobs(&deps).unwrap();
    let send = jobs.iter().find(|j| j.name == "email-send").unwrap();
    (send.run)().await.unwrap();
    let sent = mailer.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, format!("{}@example.test", user.simple()));
    assert!(sent[0].body.contains("http://localhost:3000/notifications"));
    let purge = jobs.iter().find(|j| j.name == "email-purge").unwrap();
    (purge.run)().await.unwrap();
}

#[tokio::test]
async fn the_export_jobs_make_and_purge_csv_files() {
    let db = database().await;
    profile(&db.pool, Uuid::now_v7()).await;
    sqlx::query(
        "INSERT INTO admin.exports (id, spec, requested_by) VALUES ($1, '{\"kind\": \"users\"}', $1)",
    )
    .bind(Uuid::now_v7())
    .execute(&db.pool)
    .await
    .unwrap();
    let deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: None,
        mailer: None,
        identity: None,
        live: Default::default(),
    };
    let jobs = worker::jobs(&deps).unwrap();
    for name in ["admin-export", "admin-export-purge"] {
        let job = jobs.iter().find(|j| j.name == name).unwrap();
        (job.run)().await.unwrap();
    }
    let made: (String, i32) = sqlx::query_as("SELECT status, rows FROM admin.exports")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(made, ("done".to_owned(), 1));
}

#[tokio::test]
async fn the_deadline_job_reminds_students_through_the_relay() {
    let db = database().await;
    let deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: None,
        mailer: None,
        identity: None,
        live: Default::default(),
    };
    let relay = Relay::new(
        db.pool.clone(),
        worker::producer_schemas(),
        worker::handlers(&deps).unwrap(),
        RelayConfig::default(),
    );
    let course = insert_course(&db.pool, &NewCourse::sample("worker-sinf")).await;
    let (teacher, first, second, class) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    for user in [teacher, first, second] {
        profile(&db.pool, user).await;
    }
    sqlx::query("INSERT INTO classroom.classes (id, name, owner_id) VALUES ($1, '[SINF]', $2)")
        .bind(class)
        .bind(teacher)
        .execute(&db.pool)
        .await
        .unwrap();
    for (user, role) in [
        (teacher, "teacher"),
        (first, "student"),
        (second, "student"),
    ] {
        sqlx::query("INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(class)
            .bind(user)
            .bind(role)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO classroom.assignments
           (id, class_id, target_kind, target_id, course_id, due_at, created_by)
         VALUES ($1, $2, 'course', $3, $3, now() + interval '3 hours', $4)",
    )
    .bind(Uuid::now_v7())
    .bind(class)
    .bind(course.id)
    .bind(teacher)
    .execute(&db.pool)
    .await
    .unwrap();

    let jobs = worker::jobs(&deps).unwrap();
    let job = jobs.iter().find(|j| j.name == "class-deadlines").unwrap();
    (job.run)().await.unwrap();
    (job.run)().await.unwrap();
    assert_eq!(relay.poll_once().await.unwrap().published, 2);
    assert_eq!(kinds(&db.pool, first).await, ["class_deadline"]);
    assert_eq!(kinds(&db.pool, second).await, ["class_deadline"]);
    assert!(kinds(&db.pool, teacher).await.is_empty());
}

#[tokio::test]
async fn a_lesson_on_air_reaches_the_holders_of_its_reminders() {
    let db = database().await;
    let deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: None,
        mailer: None,
        identity: None,
        live: Default::default(),
    };
    let relay = Relay::new(
        db.pool.clone(),
        worker::producer_schemas(),
        worker::handlers(&deps).unwrap(),
        RelayConfig::default(),
    );
    let user = Uuid::now_v7();
    profile(&db.pool, user).await;
    let mut conn = db.pool.acquire().await.unwrap();
    enqueue(
        &mut conn,
        live::SCHEMA,
        Actor::System,
        &live::app::ReminderDue {
            user_id: user,
            lecture_id: Uuid::now_v7(),
            title: "[JONLI DARS]".to_owned(),
        },
    )
    .await
    .unwrap();
    drop(conn);

    assert_eq!(relay.poll_once().await.unwrap().published, 1);
    assert_eq!(kinds(&db.pool, user).await, ["live_starting"]);
}

#[tokio::test]
async fn the_video_job_runs_where_there_is_youtube() {
    let db = database().await;
    let mut deps = worker::Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        public_web_url: "http://localhost:3000".to_owned(),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        pdf_store: None,
        mailer: None,
        identity: None,
        live: Default::default(),
    };
    let find = |deps: &worker::Deps| {
        worker::jobs(deps)
            .unwrap()
            .into_iter()
            .find(|job| job.name == "live-video-privacy")
    };
    assert!(find(&deps).is_none());
    deps.live = live::fake::FakeLiveProvider::all();
    let lecture = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO live.video_changes (provider, provider_session_id, lecture_id, reason, target)
         VALUES ('youtube', $1, $2, 'ended', 'private')",
    )
    .bind(format!("fake-youtube-{lecture}"))
    .bind(lecture)
    .execute(&db.pool)
    .await
    .unwrap();
    (find(&deps).unwrap().run)().await.unwrap();
    let state: String = sqlx::query_scalar("SELECT state FROM live.video_changes")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(state, "done");
    let audited: String = sqlx::query_scalar("SELECT action FROM admin.audit_log")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(audited, "live.video_privacy");
}
