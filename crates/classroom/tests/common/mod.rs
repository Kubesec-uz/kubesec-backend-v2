//! Shared setup for the classroom tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use classroom::app::{
    Completions, CourseDirectory, CourseInfo, LabInfo, LabSessionWork, LessonInfo, LessonWork,
    StudentWork,
};
use classroom::{ClassroomSettings, ClassroomState, PgClassroom};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, redis, test_db};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

pub const WEB: &str = "https://kubesec.example";

/// The lab every test may assign.
pub const LAB: &str = "netpol-default-deny";

#[derive(Default)]
pub struct FakeCourses(pub Mutex<Vec<CourseInfo>>, pub Mutex<Vec<LabInfo>>);

#[async_trait::async_trait]
impl CourseDirectory for FakeCourses {
    async fn courses(&self, ids: &[Uuid]) -> anyhow::Result<Vec<CourseInfo>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|c| ids.contains(&c.id))
            .cloned()
            .collect())
    }

    async fn course_of_lesson(&self, lesson: Uuid) -> anyhow::Result<Option<Uuid>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.lessons.iter().any(|l| l.id == lesson))
            .map(|c| c.id))
    }

    async fn labs(&self, ids: &[String]) -> anyhow::Result<Vec<LabInfo>> {
        Ok(self
            .1
            .lock()
            .unwrap()
            .iter()
            .filter(|l| ids.contains(&l.id))
            .cloned()
            .collect())
    }
}

/// What the server checked: verified completions, lab sessions, and for the teacher's pages
/// the lessons a student opened without completing, quiz scores, and other work.
#[derive(Default)]
pub struct FakeCompletions(
    pub Mutex<Vec<(Uuid, Uuid, OffsetDateTime)>>,
    pub Mutex<Vec<LabSessionWork>>,
    /// `(user, lesson, last write)` of lessons opened and not completed.
    pub Mutex<Vec<(Uuid, Uuid, OffsetDateTime)>>,
    /// `(user, lesson, best score)`.
    pub Mutex<Vec<(Uuid, Uuid, i32)>>,
    /// `(user, last work anywhere)`.
    pub Mutex<Vec<(Uuid, OffsetDateTime)>>,
);

#[async_trait::async_trait]
impl Completions for FakeCompletions {
    async fn completed_at(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, OffsetDateTime)>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, l, _)| users.contains(u) && lessons.contains(l))
            .copied()
            .collect())
    }

    async fn lab_sessions(
        &self,
        users: &[Uuid],
        labs: &[String],
    ) -> anyhow::Result<Vec<LabSessionWork>> {
        Ok(self
            .1
            .lock()
            .unwrap()
            .iter()
            .filter(|s| users.contains(&s.user_id) && labs.contains(&s.template_id))
            .cloned()
            .collect())
    }
}

#[async_trait::async_trait]
impl StudentWork for FakeCompletions {
    async fn lesson_work(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<LessonWork>> {
        let wanted = |u: &Uuid, l: &Uuid| users.contains(u) && lessons.contains(l);
        let done = self.0.lock().unwrap();
        let opened = self.2.lock().unwrap();
        Ok(done
            .iter()
            .filter(|(u, l, _)| wanted(u, l))
            .map(|(u, l, at)| LessonWork {
                user_id: *u,
                lesson_id: *l,
                completed_at: Some(*at),
                last_activity_at: *at,
            })
            .chain(
                opened
                    .iter()
                    .filter(|(u, l, _)| wanted(u, l))
                    .map(|(u, l, at)| LessonWork {
                        user_id: *u,
                        lesson_id: *l,
                        completed_at: None,
                        last_activity_at: *at,
                    }),
            )
            .collect())
    }

    async fn quiz_scores(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, i32)>> {
        Ok(self
            .3
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, l, _)| users.contains(u) && lessons.contains(l))
            .copied()
            .collect())
    }

    async fn last_activity(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, OffsetDateTime)>> {
        Ok(self
            .4
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, _)| users.contains(u))
            .copied()
            .collect())
    }
}

pub struct Ctx {
    pub db: TestDb,
    pub issuer: TestIssuer,
    pub client: TestClient,
    pub store: PgClassroom,
    /// The routes' state: also the teacher's overview (`TeacherQueries`).
    pub state: ClassroomState,
    pub courses: Arc<FakeCourses>,
    pub completions: Arc<FakeCompletions>,
    pub owner: Uuid,
    pub co: Uuid,
    pub s1: Uuid,
    pub s2: Uuid,
    pub other_teacher: Uuid,
    pub outsider: Uuid,
    pub admin: Uuid,
    pub moderator: Uuid,
    /// Course 1 (published) with lessons `l1` (video) and `l2` (lab).
    pub c1: Uuid,
    pub l1: Uuid,
    pub l2: Uuid,
    /// Course 3 (published) with lessons `q1` (quiz) and `l4` (text).
    pub c3: Uuid,
    pub q1: Uuid,
    pub l4: Uuid,
    /// Course 2 (a draft) with lesson `l3`.
    pub c2: Uuid,
    pub l3: Uuid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Owner,
    Co,
    S1,
    S2,
    OtherTeacher,
    Outsider,
    Admin,
    Moderator,
}

pub async fn profile(db: &TestDb, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name) VALUES ($1, $2)")
        .bind(id)
        .bind(name)
        .execute(&db.pool)
        .await
        .unwrap();
    id
}

pub async fn setup() -> Ctx {
    let db = test_db(&[&accounts::MIGRATOR, &classroom::MIGRATOR]).await;
    let store = PgClassroom::new(db.pool.clone());
    let courses = Arc::new(FakeCourses::default());
    let completions = Arc::new(FakeCompletions::default());
    let (c3, q1, l4) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    *courses.1.lock().unwrap() = vec![LabInfo {
        id: LAB.to_owned(),
        title: "[LABORATORIYA]".to_owned(),
    }];
    let (c1, l1, l2, c2, l3) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    let lesson = |id, slug: &str, title: &str, kind: &str| LessonInfo {
        id,
        slug: slug.to_owned(),
        title: title.to_owned(),
        kind: kind.to_owned(),
    };
    *courses.0.lock().unwrap() = vec![
        CourseInfo {
            id: c1,
            slug: "kurs-1".to_owned(),
            title: "[KURS 1]".to_owned(),
            published: true,
            lessons: vec![
                lesson(l1, "dars-1", "[DARS 1]", "video"),
                lesson(l2, "lab-2", "[LAB 2]", "lab"),
            ],
        },
        CourseInfo {
            id: c2,
            slug: "kurs-2".to_owned(),
            title: "[KURS 2]".to_owned(),
            published: false,
            lessons: vec![lesson(l3, "dars-3", "[DARS 3]", "text")],
        },
        CourseInfo {
            id: c3,
            slug: "kurs-3".to_owned(),
            title: "[KURS 3]".to_owned(),
            published: true,
            lessons: vec![
                lesson(q1, "test-1", "[TEST 1]", "quiz"),
                lesson(l4, "dars-4", "[DARS 4]", "text"),
            ],
        },
    ];
    let issuer = TestIssuer::default();
    let state = ClassroomState::new(
        store.clone(),
        Arc::new(accounts::PgAccounts::new(db.pool.clone())),
        courses.clone(),
        completions.clone(),
        completions.clone(),
        redis().await,
        ClassroomSettings {
            public_web_url: WEB.to_owned(),
            redis_prefix: format!("test-{}", Uuid::now_v7()),
            admin_role: "kubesec-admin".to_owned(),
        },
    );
    let (router, _) = classroom::router()
        .with_state(state.clone())
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        owner: profile(&db, "[OʻQITUVCHI]").await,
        co: profile(&db, "[YORDAMCHI]").await,
        s1: profile(&db, "[TALABA A]").await,
        s2: profile(&db, "[TALABA B]").await,
        other_teacher: profile(&db, "[BOSHQA OʻQITUVCHI]").await,
        outsider: profile(&db, "[BEGONA]").await,
        admin: profile(&db, "[ADMIN]").await,
        moderator: profile(&db, "[MODERATOR]").await,
        state,
        db,
        issuer,
        client,
        store,
        courses,
        completions,
        c1,
        l1,
        l2,
        c3,
        q1,
        l4,
        c2,
        l3,
    }
}

impl Ctx {
    pub fn user(&self, who: Who) -> (Uuid, &'static [&'static str]) {
        match who {
            Who::Owner => (self.owner, &["teacher"]),
            Who::Co => (self.co, &["teacher"]),
            Who::S1 => (self.s1, &["student"]),
            Who::S2 => (self.s2, &["student"]),
            Who::OtherTeacher => (self.other_teacher, &["teacher"]),
            Who::Outsider => (self.outsider, &["student"]),
            Who::Admin => (self.admin, &["kubesec-admin"]),
            Who::Moderator => (self.moderator, &["moderator"]),
        }
    }

    pub async fn call(
        &self,
        who: Who,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        let (id, roles) = self.user(who);
        let token = self.issuer.token(id, roles);
        self.client.json(method, uri, Some(&token), body).await
    }

    pub async fn get(&self, who: Who, uri: &str) -> TestResponse {
        self.call(who, Method::GET, uri, None).await
    }

    pub async fn post(&self, who: Who, uri: &str, body: Value) -> TestResponse {
        self.call(who, Method::POST, uri, Some(body)).await
    }

    /// Creates a class as the owner and returns `(id, code)`.
    pub async fn class(&self) -> (Uuid, String) {
        let made = self
            .post(
                Who::Owner,
                "/api/v1/classes",
                json!({"name": " [SINF] ", "subject": "[FAN]", "group": "KS-24"}),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        (
            made.json["id"].as_str().unwrap().parse().unwrap(),
            made.json["joinCode"]["code"].as_str().unwrap().to_owned(),
        )
    }

    pub async fn join(&self, who: Who, code: &str) -> TestResponse {
        self.post(who, "/api/v1/classes/join", json!({"code": code}))
            .await
    }

    /// A class with `s1` and `s2` joined and `co` promoted to co-teacher.
    pub async fn full_class(&self) -> Uuid {
        let (id, code) = self.class().await;
        for who in [Who::S1, Who::S2, Who::Co] {
            assert_eq!(self.join(who, &code).await.status, StatusCode::OK);
        }
        let (co, _) = self.user(Who::Co);
        let r = self
            .call(
                Who::Owner,
                Method::PUT,
                &format!("/api/v1/classes/{id}/members/{co}/role"),
                Some(json!({"role": "teacher"})),
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.json);
        id
    }

    pub async fn assign(
        &self,
        class: Uuid,
        kind: &str,
        target: impl ToString,
        due: Option<Duration>,
    ) -> TestResponse {
        let target = target.to_string();
        let due_at = due.map(|d| platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + d));
        self.post(
            Who::Owner,
            &format!("/api/v1/classes/{class}/assignments"),
            json!({"kind": kind, "targetId": target, "dueAt": due_at}),
        )
        .await
    }

    /// A lab session of `user`, started at `at` and passed then when `passed`.
    pub fn lab_session(&self, user: Uuid, at: OffsetDateTime, passed: bool) {
        self.completions.1.lock().unwrap().push(LabSessionWork {
            user_id: user,
            template_id: LAB.to_owned(),
            started_at: at,
            passed_at: passed.then_some(at),
        });
    }

    /// When `user` last worked anywhere on the platform.
    pub fn active(&self, user: Uuid, at: OffsetDateTime) {
        self.completions.4.lock().unwrap().push((user, at));
    }

    /// Moves the time a student joined a class.
    pub async fn set_joined(&self, class: Uuid, user: Uuid, at: OffsetDateTime) {
        sqlx::query(
            "UPDATE classroom.members SET joined_at = $3 WHERE class_id = $1 AND user_id = $2",
        )
        .bind(class)
        .bind(user)
        .bind(at)
        .execute(&self.db.pool)
        .await
        .unwrap();
    }

    pub fn complete(&self, user: Uuid, lesson: Uuid, at: OffsetDateTime) {
        self.completions.0.lock().unwrap().push((user, lesson, at));
    }

    /// Moves a deadline directly (the API accepts future deadlines only).
    pub async fn set_due(&self, assignment: &str, due: OffsetDateTime) {
        sqlx::query("UPDATE classroom.assignments SET due_at = $2 WHERE id = $1")
            .bind(assignment.parse::<Uuid>().unwrap())
            .bind(due)
            .execute(&self.db.pool)
            .await
            .unwrap();
    }
}
