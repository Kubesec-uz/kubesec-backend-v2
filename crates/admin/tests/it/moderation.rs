//! Who may hide forum threads and comments (D-117, the correction to D-115): the permission matrix
//! of the two hide routes and of `GET /api/v1/admin/comments/rights`.

use axum::http::{Method, StatusCode};
use catalog::testing::{NewCourse, insert_course};
use community::domain::Target;
use community::{PgCommunity, Posted};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, setup};

/// What can be hidden; each cell of the matrix hides a fresh one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Thread,
    Reply,
    ArticleComment,
    DocComment,
    /// On a lesson of the course assigned to class A.
    CourseLessonComment,
    /// On the one lesson of the second course assigned to class B.
    AssignedLessonComment,
    /// On another lesson of the second course, which no class has.
    OtherLessonComment,
}

const CONTENT: [Content; 7] = [
    Content::Thread,
    Content::Reply,
    Content::ArticleComment,
    Content::DocComment,
    Content::CourseLessonComment,
    Content::AssignedLessonComment,
    Content::OtherLessonComment,
];

/// Callers, by what they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    Anonymous,
    Student,
    Support,
    ContentEditor,
    /// The `teacher` realm role, no class.
    TeacherWithoutClass,
    /// Owner of class A (the course assigned).
    ClassOwner,
    /// Co-teacher of class A.
    CoTeacher,
    /// Teacher of class B (one lesson of the second course assigned).
    LessonClassTeacher,
    /// The `teacher` realm role, but a student in class A.
    TeacherStudentInClass,
    /// A teacher in class A without the `teacher` realm role.
    ClassTeacherWithoutRole,
    /// Teacher of an archived class that has the course.
    ArchivedClassTeacher,
    Moderator,
    Administrator,
}

const OK: StatusCode = StatusCode::NO_CONTENT;
const NO: StatusCode = StatusCode::FORBIDDEN;
const ANON: StatusCode = StatusCode::UNAUTHORIZED;

/// Expected answers, columns in the order of [`CONTENT`].
const MATRIX: [(Who, [StatusCode; 7]); 13] = [
    (Who::Anonymous, [ANON; 7]),
    (Who::Student, [NO; 7]),
    (Who::Support, [NO; 7]),
    (Who::ContentEditor, [NO; 7]),
    (Who::TeacherWithoutClass, [NO; 7]),
    (Who::ClassOwner, [NO, NO, NO, NO, OK, NO, NO]),
    (Who::CoTeacher, [NO, NO, NO, NO, OK, NO, NO]),
    (Who::LessonClassTeacher, [NO, NO, NO, NO, NO, OK, NO]),
    (Who::TeacherStudentInClass, [NO; 7]),
    (Who::ClassTeacherWithoutRole, [NO; 7]),
    (Who::ArchivedClassTeacher, [NO; 7]),
    (Who::Moderator, [OK; 7]),
    (Who::Administrator, [OK; 7]),
];

struct World {
    forum: PgCommunity,
    /// A lesson of the course assigned to class A.
    course_lesson: Uuid,
    /// The lesson of the second course assigned to class B.
    assigned_lesson: Uuid,
    /// Another lesson of the second course.
    other_lesson: Uuid,
    users: Vec<(Who, Uuid)>,
}

impl World {
    fn user(&self, who: Who) -> Uuid {
        self.users.iter().find(|(w, _)| *w == who).unwrap().1
    }

    /// A new thread by a new author (posting limits are per author).
    async fn thread(&self) -> Uuid {
        match self
            .forum
            .create_thread(Uuid::now_v7(), "Savol sarlavhasi", "[MATN]", "cks")
            .await
            .unwrap()
        {
            Posted::Stored(row) => row.id,
            Posted::RateLimited => panic!("rate limited"),
        }
    }

    async fn comment(&self, target: Target, thread_author: Option<Uuid>) -> Uuid {
        match self
            .forum
            .create_comment(Uuid::now_v7(), &target, thread_author, "[IZOH]")
            .await
            .unwrap()
        {
            Posted::Stored(row) => row.id,
            Posted::RateLimited => panic!("rate limited"),
        }
    }

    /// A fresh piece of `content`, its hide route and the target of its comments.
    async fn fresh(&self, content: Content) -> (String, Option<Target>) {
        let comment = |target: Target| async move {
            let id = self.comment(target.clone(), None).await;
            (format!("/api/v1/admin/comments/{id}/hide"), Some(target))
        };
        match content {
            Content::Thread => {
                let id = self.thread().await;
                (format!("/api/v1/admin/threads/{id}/hide"), None)
            }
            Content::Reply => {
                let thread = self.thread().await;
                let target = Target::Thread(thread);
                let id = self.comment(target.clone(), Some(Uuid::now_v7())).await;
                (format!("/api/v1/admin/comments/{id}/hide"), Some(target))
            }
            Content::ArticleComment => comment(Target::Article("rbac-asoslari".to_owned())).await,
            Content::DocComment => {
                comment(Target::Doc {
                    group: "asoslar".to_owned(),
                    slug: "pod".to_owned(),
                })
                .await
            }
            Content::CourseLessonComment => comment(Target::Lesson(self.course_lesson)).await,
            Content::AssignedLessonComment => comment(Target::Lesson(self.assigned_lesson)).await,
            Content::OtherLessonComment => comment(Target::Lesson(self.other_lesson)).await,
        }
    }
}

async fn class(pool: &PgPool, owner: Uuid, archived: bool) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO classroom.classes (id, name, owner_id, archived_at)
         VALUES ($1, '[SINF]', $2, CASE WHEN $3 THEN now() END)",
    )
    .bind(id)
    .bind(owner)
    .bind(archived)
    .execute(pool)
    .await
    .unwrap();
    member(pool, id, owner, "teacher").await;
    id
}

async fn member(pool: &PgPool, class: Uuid, user: Uuid, role: &str) {
    sqlx::query("INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, $3)")
        .bind(class)
        .bind(user)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
}

async fn assign(pool: &PgPool, class: Uuid, kind: &str, target: Uuid, course: Uuid) {
    sqlx::query(
        "INSERT INTO classroom.assignments (id, class_id, target_kind, target_id, course_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(class)
    .bind(kind)
    .bind(target)
    .bind(course)
    .bind(Uuid::now_v7())
    .execute(pool)
    .await
    .unwrap();
}

fn roles(who: Who) -> &'static [&'static str] {
    match who {
        Who::Anonymous => &[],
        Who::Student | Who::ClassTeacherWithoutRole => &["student"],
        Who::Support => &["student", "staff", "support"],
        Who::ContentEditor => &["student", "staff", "content-editor"],
        Who::TeacherWithoutClass
        | Who::ClassOwner
        | Who::CoTeacher
        | Who::LessonClassTeacher
        | Who::TeacherStudentInClass
        | Who::ArchivedClassTeacher => &["student", "staff", "teacher"],
        Who::Moderator => &["student", "staff", "moderator"],
        Who::Administrator => &["student", "staff", ADMIN_ROLE],
    }
}

async fn world(pool: &PgPool) -> World {
    let first = insert_course(pool, &NewCourse::sample("birinchi")).await;
    let second = insert_course(pool, &NewCourse::sample("ikkinchi")).await;
    let users: Vec<(Who, Uuid)> = MATRIX
        .iter()
        .map(|(who, _)| (*who, Uuid::now_v7()))
        .collect();
    let id = |who: Who| users.iter().find(|(w, _)| *w == who).unwrap().1;

    let a = class(pool, id(Who::ClassOwner), false).await;
    member(pool, a, id(Who::CoTeacher), "teacher").await;
    member(pool, a, id(Who::TeacherStudentInClass), "student").await;
    member(pool, a, id(Who::ClassTeacherWithoutRole), "teacher").await;
    assign(pool, a, "course", first.id, first.id).await;

    let b = class(pool, id(Who::LessonClassTeacher), false).await;
    assign(pool, b, "lesson", second.lesson_ids[0], second.id).await;

    let archived = class(pool, id(Who::ArchivedClassTeacher), true).await;
    assign(pool, archived, "course", first.id, first.id).await;

    World {
        forum: PgCommunity::new(pool.clone()),
        course_lesson: first.lesson_ids[1],
        assigned_lesson: second.lesson_ids[0],
        other_lesson: second.lesson_ids[1],
        users,
    }
}

#[tokio::test]
async fn moderators_hide_anything_teachers_only_comments_on_their_classes_lessons() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let world = world(pool).await;
    let mut allowed = Vec::new();
    for (who, row) in MATRIX {
        let token = (who != Who::Anonymous).then(|| ctx.issuer.token(world.user(who), roles(who)));
        for (content, expected) in CONTENT.into_iter().zip(row) {
            let (uri, target) = world.fresh(content).await;
            let status = ctx
                .client
                .json(Method::POST, &uri, token.as_deref(), None)
                .await
                .status;
            assert_eq!(status, expected, "{who:?} hides a {content:?}");
            if expected == OK {
                allowed.push((who, uri.clone()));
                // Hidden once: the second time there is nothing left to hide.
                let again = ctx
                    .client
                    .json(Method::POST, &uri, token.as_deref(), None)
                    .await
                    .status;
                assert_eq!(
                    again,
                    StatusCode::NOT_FOUND,
                    "{who:?} hides a {content:?} again"
                );
            }

            // The rights read agrees with the hide route for comments.
            let Some(target) = target else { continue };
            let query = format!("{}:{}", target.kind(), target.key());
            let rights = ctx
                .client
                .get(
                    &format!("/api/v1/admin/comments/rights?target={query}"),
                    token.as_deref(),
                )
                .await;
            if who == Who::Anonymous {
                assert_eq!(rights.status, StatusCode::UNAUTHORIZED);
            } else {
                assert_eq!(rights.status, StatusCode::OK, "{who:?} {content:?}");
                assert_eq!(
                    rights.json["hide"],
                    Value::Bool(expected == OK),
                    "{who:?} may hide comments on a {content:?}"
                );
            }
        }
    }

    // Exactly the allowed cells are hidden and audited, under the caller, with the right used.
    let hidden: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM community.comments WHERE hidden_at IS NOT NULL)
              + (SELECT count(*) FROM community.threads WHERE hidden_at IS NOT NULL)",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(usize::try_from(hidden).unwrap(), allowed.len());
    let audit: Vec<(Uuid, String, Value)> =
        sqlx::query_as("SELECT actor_id, action, details FROM admin.audit_log ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(audit.len(), allowed.len());
    for ((who, uri), (actor, action, details)) in allowed.iter().zip(&audit) {
        assert_eq!(*actor, world.user(*who), "{uri}");
        let expected_action = if uri.contains("/threads/") {
            "thread.hide"
        } else {
            "comment.hide"
        };
        assert_eq!(action, expected_action);
        let right = match who {
            Who::Moderator => "moderator",
            Who::Administrator => "administrator",
            _ => "class-teacher",
        };
        assert_eq!(details["as"], right, "{who:?} {uri}");
    }
    let lesson_hide = audit
        .iter()
        .find(|(actor, ..)| *actor == world.user(Who::LessonClassTeacher))
        .unwrap();
    assert_eq!(
        lesson_hide.2["on"],
        format!("lesson:{}", world.assigned_lesson)
    );
}

#[tokio::test]
async fn hiding_and_rights_answer_unknown_and_invalid_targets() {
    let ctx = setup().await;
    let world = world(&ctx.db.pool).await;
    let teacher = ctx
        .issuer
        .token(world.user(Who::ClassOwner), roles(Who::ClassOwner));
    let student = ctx
        .issuer
        .token(world.user(Who::Student), roles(Who::Student));
    let missing = Uuid::now_v7();
    let hide = format!("/api/v1/admin/comments/{missing}/hide");
    // A teacher learns that a comment does not exist; a student learns nothing.
    assert_eq!(
        ctx.client
            .json(Method::POST, &hide, Some(&teacher), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ctx.client
            .json(Method::POST, &hide, Some(&student), None)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // A lesson that is not in the catalogue: nobody's class has it.
    let rights = ctx
        .client
        .get(
            &format!("/api/v1/admin/comments/rights?target=lesson:{missing}"),
            Some(&teacher),
        )
        .await;
    assert_eq!(rights.json["hide"], false);
    let bad = ctx
        .client
        .get(
            "/api/v1/admin/comments/rights?target=course:k8s",
            Some(&teacher),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let none = ctx
        .client
        .get("/api/v1/admin/comments/rights", Some(&teacher))
        .await;
    assert!(none.status.is_client_error());
    // The rest of the admin API stays closed to teachers and moderators.
    for who in [Who::ClassOwner, Who::Moderator] {
        let token = ctx.issuer.token(world.user(who), roles(who));
        assert_eq!(
            ctx.client
                .get("/api/v1/admin/audit", Some(&token))
                .await
                .status,
            StatusCode::FORBIDDEN,
            "{who:?}"
        );
    }
}
