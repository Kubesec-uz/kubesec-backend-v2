//! A change and its audit entry exist together or not at all (docs/decisions.md D-49), also when
//! the process dies between them.

use std::process::{Command, Stdio};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use catalog::domain::ContentStatus;
use catalog::testing::{NewCourse, insert_course};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, Ctx, app, audit_actions, profile, setup};

/// Environment of the child process in [`a_killed_process_leaves_neither_change_nor_audit_entry`].
const CHILD_DB: &str = "KUBESEC_TEST_KILL_DATABASE_URL";
const CHILD_URI: &str = "KUBESEC_TEST_KILL_URI";

/// Runs `body` (PL/pgSQL) before every audit insert.
async fn on_audit_insert(pool: &PgPool, body: &str) {
    for sql in [
        format!(
            "CREATE OR REPLACE FUNCTION admin.test_hook() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN {body} RETURN NEW; END $$"
        ),
        "CREATE OR REPLACE TRIGGER test_hook BEFORE INSERT ON admin.audit_log \
         FOR EACH ROW EXECUTE FUNCTION admin.test_hook()"
            .to_owned(),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(pool)
            .await
            .unwrap();
    }
}

/// Backend that is writing an audit entry in this test's database right now.
async fn backend_in_audit_insert(pool: &PgPool) -> i32 {
    for _ in 0..200 {
        let pid: Option<i32> = sqlx::query_scalar(
            "SELECT pid FROM pg_stat_activity WHERE datname = current_database() \
             AND state = 'active' AND query LIKE 'INSERT INTO admin.audit_log%'",
        )
        .fetch_optional(pool)
        .await
        .unwrap();
        if let Some(pid) = pid {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no audit insert is running");
}

async fn wait_until_gone(pool: &PgPool, pid: i32) {
    for _ in 0..400 {
        let alive: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE pid = $1)")
                .bind(pid)
                .fetch_one(pool)
                .await
                .unwrap();
        if !alive {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("backend {pid} is still there");
}

async fn is_blocked(pool: &PgPool, user: Uuid) -> bool {
    sqlx::query_scalar("SELECT blocked_at IS NOT NULL FROM accounts.profiles WHERE id = $1")
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// An admin request and a query that counts what it changes.
struct Mutation {
    method: Method,
    uri: String,
    body: Option<Value>,
    changed: String,
}

/// Every mutation of the admin module with a target it can change.
async fn mutations(ctx: &Ctx) -> Vec<Mutation> {
    let pool = &ctx.db.pool;
    let user = profile(pool, "Talaba", "student@example.test").await;
    let blocked = profile(pool, "Bloklangan", "blocked@example.test").await;
    sqlx::query("UPDATE accounts.profiles SET blocked_at = now() WHERE id = $1")
        .bind(blocked)
        .execute(pool)
        .await
        .unwrap();
    let course = insert_course(pool, &NewCourse::sample("kurs")).await;
    sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
        .bind(user)
        .bind(course.id)
        .execute(pool)
        .await
        .unwrap();
    let certificate = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO certificates.certificates (id, user_id, course_id, code, holder_name, \
         course_slug, course_title, source_event_id) \
         VALUES ($1, $2, $3, 'KS-AAAA-BBBB-DDDD', 'Talaba', 'kurs', '[KURS]', $4)",
    )
    .bind(certificate)
    .bind(user)
    .bind(course.id)
    .bind(Uuid::now_v7())
    .execute(pool)
    .await
    .unwrap();
    let forum = community::PgCommunity::new(pool.clone());
    let community::Posted::Stored(thread) = forum
        .create_thread(user, "[MAVZU]", "[MATN]", "savol")
        .await
        .unwrap()
    else {
        panic!("rate limited")
    };
    let target = community::domain::Target::Thread(thread.id);
    let community::Posted::Stored(comment) = forum
        .create_comment(user, &target, Some(user), "[IZOH]")
        .await
        .unwrap()
    else {
        panic!("rate limited")
    };
    let reason = || Some(json!({"reason": "test"}));
    let (thread, comment, lab) = (thread.id, comment.id, course.lesson_ids[2]);
    vec![
        Mutation {
            method: Method::POST,
            uri: format!("/api/v1/admin/users/{user}/block"),
            body: reason(),
            changed: format!(
                "SELECT count(*) FROM accounts.profiles WHERE id = '{user}' AND blocked_at IS NOT NULL"
            ),
        },
        Mutation {
            method: Method::POST,
            uri: format!("/api/v1/admin/users/{blocked}/unblock"),
            body: None,
            changed: format!(
                "SELECT count(*) FROM accounts.profiles WHERE id = '{blocked}' AND blocked_at IS NULL"
            ),
        },
        Mutation {
            method: Method::POST,
            uri: format!("/api/v1/admin/users/{user}/lessons/{lab}/complete"),
            body: reason(),
            changed: "SELECT (SELECT count(*) FROM learning.lesson_progress) \
                      + (SELECT count(*) FROM learning.outbox) - 1"
                .to_owned(),
        },
        Mutation {
            method: Method::POST,
            uri: format!("/api/v1/admin/certificates/{certificate}/revoke"),
            body: reason(),
            changed: "SELECT count(*) FROM certificates.certificates WHERE revoked_at IS NOT NULL"
                .to_owned(),
        },
        Mutation {
            method: Method::POST,
            uri: format!("/api/v1/admin/comments/{comment}/hide"),
            body: None,
            changed: "SELECT count(*) FROM community.comments WHERE hidden_at IS NOT NULL"
                .to_owned(),
        },
        Mutation {
            method: Method::POST,
            uri: format!("/api/v1/admin/threads/{thread}/hide"),
            body: None,
            changed: "SELECT count(*) FROM community.threads WHERE hidden_at IS NOT NULL"
                .to_owned(),
        },
    ]
    .into_iter()
    .chain(course_mutations(pool).await)
    .chain(exam_mutations(pool).await)
    .chain(article_mutations(pool).await)
    .chain(live_mutations(pool, user).await)
    .collect()
}

/// Every mutation of the course editor, in an order in which each one can succeed.
async fn course_mutations(pool: &PgPool) -> Vec<Mutation> {
    let draft = NewCourse::sample("qoralama").status(ContentStatus::Draft);
    let course = insert_course(pool, &draft).await;
    let (id, modules, lessons) = (course.id, course.module_ids, course.lesson_ids);
    let quiz = lessons[3];
    assessment::testing::insert_quiz(pool, quiz, 2, 50).await;
    let mutation = |method: Method, uri: String, body: Option<Value>, changed: String| Mutation {
        method,
        uri: format!("/api/v1/admin/{uri}"),
        body,
        changed,
    };
    let in_course = |table: &str, condition: &str| {
        format!("SELECT count(*) FROM catalog.{table} WHERE course_id = '{id}' AND {condition}")
    };
    vec![
        mutation(
            Method::POST,
            "courses".to_owned(),
            Some(json!({"title": "Yangi", "code": "NEW-1", "level": 1})),
            "SELECT count(*) FROM catalog.courses WHERE code = 'NEW-1'".to_owned(),
        ),
        mutation(
            Method::PATCH,
            format!("courses/{id}"),
            Some(json!({"status": "review"})),
            format!("SELECT count(*) FROM catalog.courses WHERE id = '{id}' AND status = 'review'"),
        ),
        mutation(
            Method::PATCH,
            format!("lessons/{quiz}"),
            Some(
                json!({"content": {"kind": "quiz", "passMark": 90, "questions":
                [{"text": "x", "options": ["a", "b"], "correctIndex": 0}]}}),
            ),
            format!(
                "SELECT count(*) FROM assessment.quizzes z JOIN catalog.lessons l \
                 ON l.id = z.lesson_id WHERE l.id = '{quiz}' AND pass_mark = 90 \
                 AND question_count = 1"
            ),
        ),
        mutation(
            Method::PUT,
            format!("courses/{id}/outline"),
            Some(json!({"modules": [
                {"id": modules[0], "lessons": lessons[..2]},
                {"id": modules[1], "lessons": [quiz, lessons[2]]},
            ]})),
            format!("SELECT count(*) FROM catalog.lessons WHERE id = '{quiz}' AND position = 0"),
        ),
        mutation(
            Method::DELETE,
            format!("lessons/{quiz}"),
            None,
            format!(
                "SELECT 1 - count(*) FROM catalog.lessons l JOIN assessment.quizzes z \
                 ON z.lesson_id = l.id WHERE l.id = '{quiz}'"
            ),
        ),
        mutation(
            Method::POST,
            format!("modules/{}/lessons", modules[0]),
            Some(json!({"title": "Dars", "content": {"kind": "video", "durationSeconds": 5}})),
            in_course("lessons", "slug = 'dars'"),
        ),
        mutation(
            Method::PATCH,
            format!("modules/{}", modules[1]),
            Some(json!({"title": "[YANGI NOM]"})),
            in_course("modules", "title = '[YANGI NOM]'"),
        ),
        mutation(
            Method::DELETE,
            format!("modules/{}", modules[1]),
            None,
            format!(
                "SELECT 1 - count(*) FROM catalog.modules WHERE id = '{}'",
                modules[1]
            ),
        ),
        mutation(
            Method::POST,
            format!("courses/{id}/modules"),
            Some(json!({"title": "[QOʻSHILGAN]"})),
            in_course("modules", "title = '[QOʻSHILGAN]'"),
        ),
    ]
}

/// Every mutation of the exam builder, in an order in which each one can succeed.
async fn exam_mutations(pool: &PgPool) -> Vec<Mutation> {
    let exam = assessment::testing::insert_exam(pool, Uuid::now_v7(), 2, 50, None, 600).await;
    sqlx::query("UPDATE assessment.exams SET status = 'draft'")
        .execute(pool)
        .await
        .unwrap();
    let course = insert_course(pool, &NewCourse::sample("imtihonli"))
        .await
        .id;
    let (id, first, second) = (exam.id, exam.questions[0].0, exam.questions[1].0);
    let question =
        |text: &str| Some(json!({"text": text, "options": ["a", "b", "c"], "correctIndex": 2}));
    let texts = |text: &str| {
        format!(
            "SELECT count(*) FROM assessment.questions q JOIN assessment.options o \
             ON o.question_id = q.id WHERE q.text = '{text}' AND o.is_correct AND o.position = 2"
        )
    };
    let mutation = |method: Method, uri: String, body: Option<Value>, changed: String| Mutation {
        method,
        uri: format!("/api/v1/admin/exams{uri}"),
        body,
        changed,
    };
    vec![
        mutation(
            Method::POST,
            String::new(),
            Some(
                json!({"courseId": course, "title": "Yakuniy", "timeLimitSeconds": 600,
                        "passMark": 70}),
            ),
            "SELECT count(*) FROM assessment.exams WHERE title = 'Yakuniy'".to_owned(),
        ),
        mutation(
            Method::PUT,
            format!("/{id}/question-order"),
            Some(json!({"questionIds": [second, first]})),
            format!(
                "SELECT count(*) FROM assessment.questions WHERE id = '{second}' AND position = 0"
            ),
        ),
        mutation(
            Method::PUT,
            format!("/{id}/questions/{first}"),
            question("[TUZATILGAN]"),
            texts("[TUZATILGAN]"),
        ),
        mutation(
            Method::POST,
            format!("/{id}/questions"),
            question("[YANGI SAVOL]"),
            texts("[YANGI SAVOL]"),
        ),
        mutation(
            Method::DELETE,
            format!("/{id}/questions/{second}"),
            None,
            format!("SELECT 1 - count(*) FROM assessment.questions WHERE id = '{second}'"),
        ),
        mutation(
            Method::PATCH,
            format!("/{id}"),
            Some(json!({"status": "published"})),
            format!(
                "SELECT count(*) FROM assessment.exams WHERE id = '{id}' AND status = 'published'"
            ),
        ),
    ]
}

async fn article_mutations(pool: &PgPool) -> [Mutation; 3] {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO catalog.articles (id, slug, tag, title, author_name) \
         VALUES ($1, 'qoralama', 'devops', '[SARLAVHA]', '[MUALLIF]')",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
    [
        Mutation {
            method: Method::POST,
            uri: "/api/v1/admin/exports".to_owned(),
            body: Some(json!({"kind": "users"})),
            changed: "SELECT count(*) FROM admin.exports".to_owned(),
        },
        Mutation {
            method: Method::POST,
            uri: "/api/v1/admin/articles".to_owned(),
            body: Some(json!({"title": "Yangi", "tag": "security", "authorName": "[MUALLIF]"})),
            changed: "SELECT count(*) FROM catalog.articles WHERE slug = 'yangi'".to_owned(),
        },
        Mutation {
            method: Method::PATCH,
            uri: format!("/api/v1/admin/articles/{id}"),
            body: Some(json!({"status": "published", "blocks": [{"type": "p", "text": "[MATN]"}]})),
            changed: "SELECT count(*) FROM catalog.articles WHERE status = 'published'".to_owned(),
        },
    ]
}

async fn live_mutations(pool: &PgPool, teacher: Uuid) -> [Mutation; 2] {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO live.lectures (id, title, teacher_id, starts_at, duration_min, provider) \
         VALUES ($1, '[JONLI DARS]', $2, now() + interval '1 day', 60, 'bbb')",
    )
    .bind(id)
    .bind(teacher)
    .execute(pool)
    .await
    .unwrap();
    [
        Mutation {
            method: Method::POST,
            uri: "/api/v1/admin/live".to_owned(),
            body: Some(
                json!({"teacherId": teacher, "title": "Yangi", "provider": "bbb",
                              "startsAt": "2100-01-01T00:00:00Z", "durationMin": 60}),
            ),
            changed: "SELECT count(*) FROM live.lectures WHERE title = 'Yangi'".to_owned(),
        },
        Mutation {
            method: Method::PATCH,
            uri: format!("/api/v1/admin/live/{id}"),
            body: Some(json!({"durationMin": 90})),
            changed: "SELECT count(*) FROM live.lectures WHERE duration_min = 90".to_owned(),
        },
    ]
}

async fn count(pool: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn when_the_audit_entry_fails_no_mutation_happens() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let mutations = mutations(&ctx).await;
    on_audit_insert(pool, "RAISE EXCEPTION 'audit storage is broken';").await;
    for m in &mutations {
        let before = count(pool, &m.changed).await;
        let res = ctx.send(m.method.clone(), &m.uri, m.body.clone()).await;
        assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", m.uri);
        assert_eq!(
            count(pool, &m.changed).await,
            before,
            "{} rolled back",
            m.uri
        );
    }
    assert!(audit_actions(pool).await.is_empty());

    // The same requests succeed, each with one entry, once the audit log works.
    on_audit_insert(pool, "").await;
    for (i, m) in mutations.iter().enumerate() {
        let res = ctx.send(m.method.clone(), &m.uri, m.body.clone()).await;
        assert!(res.status.is_success(), "{} {}", m.uri, res.json);
        assert_eq!(count(pool, &m.changed).await, 1, "{}", m.uri);
        assert_eq!(audit_actions(pool).await.len(), i + 1, "{}", m.uri);
    }
}

#[tokio::test]
async fn a_lost_connection_between_change_and_audit_entry_leaves_neither() {
    let ctx = setup().await;
    let pool = ctx.db.pool.clone();
    let user = profile(&pool, "Talaba", "student@example.test").await;
    on_audit_insert(&pool, "PERFORM pg_sleep(30);").await;
    let uri = format!("/api/v1/admin/users/{user}/block");
    let killer = async {
        let pid = backend_in_audit_insert(&pool).await;
        sqlx::query("SELECT pg_terminate_backend($1)")
            .bind(pid)
            .execute(&pool)
            .await
            .unwrap();
    };
    let (res, ()) = tokio::join!(ctx.post(&uri, Some(json!({"reason": "spam"}))), killer);
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!is_blocked(&pool, user).await);
    assert!(audit_actions(&pool).await.is_empty());
}

/// Not a test of its own: the process that gets killed below.
#[tokio::test]
async fn child_process_for_the_kill_test() {
    let (Ok(url), Ok(uri)) = (std::env::var(CHILD_DB), std::env::var(CHILD_URI)) else {
        return;
    };
    let pool = PgPool::connect(&url).await.unwrap();
    let (issuer, client) = app(&pool, None, None);
    let token = issuer.token(Uuid::now_v7(), &[ADMIN_ROLE]);
    client
        .json(
            Method::POST,
            &uri,
            Some(&token),
            Some(json!({"reason": "spam"})),
        )
        .await;
    panic!("the request finished, but the process should have been killed");
}

#[tokio::test]
async fn a_killed_process_leaves_neither_change_nor_audit_entry() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let user = profile(pool, "Talaba", "student@example.test").await;
    let uri = format!("/api/v1/admin/users/{user}/block");
    on_audit_insert(pool, "PERFORM pg_sleep(3);").await;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "atomicity::child_process_for_the_kill_test"])
        .env(CHILD_DB, &ctx.db.url)
        .env(CHILD_URI, &uri)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = backend_in_audit_insert(pool).await;
    child.kill().unwrap(); // SIGKILL: the change is made, its audit entry is not.
    let status = child.wait().unwrap();
    assert_eq!(status.code(), None, "killed by a signal");
    wait_until_gone(pool, pid).await;
    assert!(!is_blocked(pool, user).await);
    assert!(audit_actions(pool).await.is_empty());

    // The next attempt writes both.
    on_audit_insert(pool, "").await;
    assert_eq!(
        ctx.post(&uri, Some(json!({"reason": "spam"}))).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(is_blocked(pool, user).await);
    assert_eq!(audit_actions(pool).await.len(), 1);
}
