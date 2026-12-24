//! Class notifications: assignment, announcement and the 24-hour deadline reminder, from the
//! classroom outbox to the in-app list and the e-mail queue.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::http::StatusCode;
use classroom::PgClassroom;
use classroom::app::{
    AnnouncementPosted, AssignmentCreated, Completions, CourseDirectory, CourseInfo, DeadlineSoon,
    LessonInfo,
};
use notifications::{NotificationsState, NotifyConsumer, PgNotifications};
use platform::outbox::{Actor, DomainEvent, EventEnvelope, EventHandler as _};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

struct Course(CourseInfo);

#[async_trait::async_trait]
impl CourseDirectory for Course {
    async fn courses(&self, ids: &[Uuid]) -> anyhow::Result<Vec<CourseInfo>> {
        Ok(ids
            .contains(&self.0.id)
            .then(|| self.0.clone())
            .into_iter()
            .collect())
    }

    async fn course_of_lesson(&self, _lesson: Uuid) -> anyhow::Result<Option<Uuid>> {
        Ok(Some(self.0.id))
    }

    async fn labs(&self, _ids: &[String]) -> anyhow::Result<Vec<classroom::app::LabInfo>> {
        Ok(Vec::new())
    }
}

struct Done(Vec<(Uuid, Uuid, OffsetDateTime)>);

#[async_trait::async_trait]
impl Completions for Done {
    async fn completed_at(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, OffsetDateTime)>> {
        Ok(self
            .0
            .iter()
            .filter(|(u, l, _)| users.contains(u) && lessons.contains(l))
            .copied()
            .collect())
    }

    async fn lab_sessions(
        &self,
        _users: &[Uuid],
        _labs: &[String],
    ) -> anyhow::Result<Vec<classroom::app::LabSessionWork>> {
        Ok(Vec::new())
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    consumer: NotifyConsumer,
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &community::MIGRATOR,
        &classroom::MIGRATOR,
        &notifications::MIGRATOR,
    ])
    .await;
    let store = PgNotifications::new(db.pool.clone());
    let consumer = NotifyConsumer::new(
        store.clone(),
        Arc::new(accounts::PgAccounts::new(db.pool.clone())),
        Arc::new(catalog::PgCatalog::new(db.pool.clone())),
        Arc::new(community::PgCommunity::new(db.pool.clone())),
        "https://kubesec.example",
    );
    let issuer = TestIssuer::default();
    let (router, _) = notifications::router()
        .with_state(NotificationsState::new(store))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        db,
        issuer,
        client,
        consumer,
    }
}

async fn profile(pool: &PgPool, email: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name, email) VALUES ($1, $2, $3)")
        .bind(id)
        .bind("[ISM]")
        .bind(email)
        .execute(pool)
        .await
        .unwrap();
    id
}

fn envelope<E: DomainEvent>(event: &E) -> EventEnvelope {
    EventEnvelope {
        id: Uuid::now_v7(),
        kind: E::TYPE.to_owned(),
        version: E::VERSION,
        occurred_at: OffsetDateTime::now_utc(),
        actor: Actor::System,
        data: serde_json::to_value(event).unwrap(),
    }
}

impl Ctx {
    async fn list(&self, user: Uuid) -> Value {
        let token = self.issuer.token(user, &[]);
        let page = self
            .client
            .get("/api/v1/me/notifications", Some(&token))
            .await;
        assert_eq!(page.status, StatusCode::OK);
        page.json
    }

    async fn emails(&self, user: Uuid) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT subject, body FROM notifications.emails WHERE user_id = $1 ORDER BY id",
        )
        .bind(user)
        .fetch_all(&self.db.pool)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn an_assignment_and_an_announcement_notify_with_a_link_and_an_email() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, "student@example.test").await;
    let class = Uuid::now_v7();
    let due = OffsetDateTime::now_utc() + Duration::days(2);
    let assigned = envelope(&AssignmentCreated {
        user_id: user,
        class_id: class,
        class_name: "[SINF]".to_owned(),
        title: "[DARS 1]".to_owned(),
        due_at: Some(due),
    });
    let posted = envelope(&AnnouncementPosted {
        user_id: user,
        class_id: class,
        class_name: "[SINF]\nBcc: x@y".to_owned(),
    });
    for event in [&assigned, &assigned, &posted] {
        ctx.consumer.handle(event).await.unwrap();
    }
    let page = ctx.list(user).await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "a replayed event notifies once");
    assert_eq!(items[0]["kind"], "class_announcement");
    assert_eq!(items[0]["link"], format!("/classes/{class}"));
    assert_eq!(
        items[0]["body"],
        "«[SINF] Bcc: x@y» sinfida oʻqituvchi yangi eʼlon joyladi."
    );
    assert_eq!(items[1]["kind"], "class_assignment");
    assert_eq!(items[1]["title"], "Yangi topshiriq");
    assert_eq!(items[1]["link"], format!("/classes/{class}"));
    let body = items[1]["body"].as_str().unwrap();
    assert!(
        body.starts_with("«[SINF]» sinfida yangi topshiriq: «[DARS 1]». Muddat: "),
        "{body}"
    );
    assert!(body.ends_with("(Toshkent vaqti)."), "{body}");

    let mails = ctx.emails(user).await;
    assert_eq!(mails.len(), 2);
    assert_eq!(mails[0].0, "Yangi topshiriq");
    assert!(mails[0].1.contains("[DARS 1]"));

    // No deadline: the text says so by leaving it out. The "courses" switch turns e-mail off.
    sqlx::query("INSERT INTO notifications.preferences (user_id, key, email, telegram) VALUES ($1, 'courses', false, false)")
        .bind(user)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let plain = envelope(&AssignmentCreated {
        user_id: user,
        class_id: class,
        class_name: "[SINF]".to_owned(),
        title: "[KURS]".to_owned(),
        due_at: None,
    });
    ctx.consumer.handle(&plain).await.unwrap();
    let page = ctx.list(user).await;
    assert_eq!(
        page["items"][0]["body"],
        "«[SINF]» sinfida yangi topshiriq: «[KURS]»."
    );
    assert_eq!(ctx.emails(user).await.len(), 2, "switched off: in-app only");
}

#[tokio::test]
async fn the_deadline_job_events_become_reminders_for_unfinished_students() {
    let ctx = setup().await;
    let done = profile(&ctx.db.pool, "done@example.test").await;
    let late = profile(&ctx.db.pool, "late@example.test").await;
    let teacher = profile(&ctx.db.pool, "teacher@example.test").await;
    let (class, course, lesson) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    sqlx::query("INSERT INTO classroom.classes (id, name, owner_id) VALUES ($1, '[SINF]', $2)")
        .bind(class)
        .bind(teacher)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    for (user, role) in [(teacher, "teacher"), (done, "student"), (late, "student")] {
        sqlx::query("INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(class)
            .bind(user)
            .bind(role)
            .execute(&ctx.db.pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO classroom.assignments (id, class_id, target_kind, target_id, course_id, due_at, created_by)
         VALUES ($1, $2, 'lesson', $3, $4, now() + interval '5 hours', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(class)
    .bind(lesson)
    .bind(course)
    .bind(teacher)
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    let courses = Course(CourseInfo {
        id: course,
        slug: "kurs".to_owned(),
        title: "[KURS]".to_owned(),
        published: true,
        lessons: vec![LessonInfo {
            id: lesson,
            slug: "dars-1".to_owned(),
            title: "[DARS 1]".to_owned(),
            kind: "video".to_owned(),
        }],
    });
    let completions = Done(vec![(done, lesson, OffsetDateTime::now_utc())]);
    let job = PgClassroom::new(ctx.db.pool.clone());
    assert_eq!(
        job.notify_deadlines(&courses, &completions).await.unwrap(),
        1
    );
    assert_eq!(
        job.notify_deadlines(&courses, &completions).await.unwrap(),
        0
    );

    // The relay would publish the row; the consumer gets the envelope that is stored in it.
    let rows: Vec<Value> =
        sqlx::query_scalar("SELECT payload FROM classroom.outbox WHERE type = $1")
            .bind(DeadlineSoon::TYPE)
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 1);
    let event: EventEnvelope = serde_json::from_value(rows[0].clone()).unwrap();
    ctx.consumer.handle(&event).await.unwrap();
    ctx.consumer.handle(&event).await.unwrap();

    let page = ctx.list(late).await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "class_deadline");
    assert_eq!(items[0]["title"], "Topshiriq muddati yaqin");
    assert_eq!(items[0]["link"], format!("/classes/{class}"));
    let body = items[0]["body"].as_str().unwrap();
    assert!(
        body.starts_with("«[SINF]» sinfidagi «[DARS 1]» topshirigʻiga 24 soatdan kam qoldi."),
        "{body}"
    );
    assert_eq!(ctx.emails(late).await.len(), 1);
    assert_eq!(ctx.list(done).await["items"], json!([]));
    assert_eq!(ctx.list(teacher).await["items"], json!([]));
}

#[test]
fn deadlines_are_shown_in_tashkent_time() {
    let at = OffsetDateTime::parse(
        "2026-12-24T20:30:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert_eq!(
        platform::text::date_time(platform::i18n::Locale::Uz, at),
        "25.12.2026 01:30"
    );
}
