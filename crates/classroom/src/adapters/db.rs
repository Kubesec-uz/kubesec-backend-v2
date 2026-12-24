//! Storage of the classroom module.

use platform::outbox::{Actor, enqueue};
use platform::vocab::decode;
use sqlx::{Acquire, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::SCHEMA;
use crate::app::{
    AnnouncementPosted, AssignmentCreated, ClassRef, ClassroomQueries, Completions,
    CourseDirectory, DeadlineSoon,
};
use crate::domain::{MemberRole, TargetKind, generate_code};

use super::progress::{Targets, completion_times};

/// SQL assembled from the column lists below (constants, never user input).
macro_rules! sql {
    ($($t:tt)*) => {
        sqlx::AssertSqlSafe(format!($($t)*))
    };
}

const CLASS_COLS: &str = "id, name, description, subject, group_label, owner_id, join_code, \
                          code_expires_at, archived_at, created_at";
const ASSIGNMENT_COLS: &str =
    "id, class_id, target_kind, target_id, course_id, due_at, allow_late, created_by, created_at";

/// A class row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ClassRow {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub subject: Option<String>,
    pub group_label: Option<String>,
    pub owner_id: Uuid,
    pub join_code: Option<String>,
    pub code_expires_at: Option<OffsetDateTime>,
    pub archived_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

impl ClassRow {
    /// The code if it works now.
    pub fn live_code(&self) -> Option<&str> {
        if self.archived_at.is_some() {
            return None;
        }
        match (&self.join_code, self.code_expires_at) {
            (Some(code), None) => Some(code),
            (Some(code), Some(at)) if at > OffsetDateTime::now_utc() => Some(code),
            _ => None,
        }
    }
}

/// A member row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MemberRow {
    pub user_id: Uuid,
    pub role: String,
    pub joined_at: OffsetDateTime,
}

impl MemberRow {
    pub fn role(&self) -> anyhow::Result<MemberRole> {
        decode(&self.role)
    }
}

/// An assignment row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AssignmentRow {
    pub id: Uuid,
    pub class_id: Uuid,
    pub target_kind: String,
    /// The id of the course or lesson, or the lab template id.
    pub target_id: String,
    /// The course (for a lesson or quiz: its course); `None` for a lab.
    pub course_id: Option<Uuid>,
    pub due_at: Option<OffsetDateTime>,
    pub allow_late: bool,
    #[allow(dead_code)]
    pub created_by: Uuid,
    pub created_at: OffsetDateTime,
}

impl AssignmentRow {
    pub fn kind(&self) -> anyhow::Result<TargetKind> {
        decode(&self.target_kind)
    }

    /// The target's id as a UUID (courses, lessons and quizzes).
    pub fn target_uuid(&self) -> Option<Uuid> {
        self.target_id.parse().ok()
    }
}

/// An announcement row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AnnouncementRow {
    pub id: Uuid,
    pub class_id: Uuid,
    pub author_id: Uuid,
    pub body: String,
    pub created_at: OffsetDateTime,
    pub edited_at: Option<OffsetDateTime>,
}

const ANNOUNCEMENT_COLS: &str = "id, class_id, author_id, body, created_at, edited_at";

/// Fields of a new class.
#[derive(Debug, Clone)]
pub struct NewClass {
    pub name: String,
    pub description: Option<String>,
    pub subject: Option<String>,
    pub group: Option<String>,
    pub code_expires_at: Option<OffsetDateTime>,
}

/// What to change in a class (`Some(None)` clears).
#[derive(Debug, Clone, Default)]
pub struct ClassChanges {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub subject: Option<Option<String>>,
    pub group: Option<Option<String>>,
}

/// Fields of a new assignment.
#[derive(Debug, Clone)]
pub struct NewAssignment {
    pub kind: TargetKind,
    pub target_id: String,
    pub course_id: Option<Uuid>,
    pub due_at: Option<OffsetDateTime>,
    pub allow_late: bool,
}

/// An item of the feed before its row is loaded.
#[derive(Debug, Clone, Copy)]
pub enum FeedKey {
    Announcement(Uuid),
    Assignment(Uuid),
}

impl FeedKey {
    /// The id of the announcement or assignment.
    pub fn id(self) -> Uuid {
        match self {
            FeedKey::Announcement(id) | FeedKey::Assignment(id) => id,
        }
    }
}

/// What happened to a member, for the audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audit {
    Created,
    Joined,
    Left,
    Removed,
    RoleChanged,
}

impl Audit {
    fn as_str(self) -> &'static str {
        match self {
            Audit::Created => "created",
            Audit::Joined => "joined",
            Audit::Left => "left",
            Audit::Removed => "removed",
            Audit::RoleChanged => "role_changed",
        }
    }
}

async fn audit(
    conn: &mut sqlx::PgConnection,
    class: Uuid,
    actor: Uuid,
    user: Uuid,
    action: Audit,
    old_role: Option<MemberRole>,
    new_role: Option<MemberRole>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO classroom.member_audit (id, class_id, actor_id, user_id, action, old_role, new_role)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(class)
    .bind(actor)
    .bind(user)
    .bind(action.as_str())
    .bind(old_role.map(|r| r.as_str()))
    .bind(new_role.map(|r| r.as_str()))
    .execute(conn)
    .await?;
    Ok(())
}

async fn announcement_audit(
    conn: &mut sqlx::PgConnection,
    class: Uuid,
    announcement: Uuid,
    actor: Uuid,
    action: &str,
    old_body: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO classroom.announcement_audit
           (id, class_id, announcement_id, actor_id, action, old_body)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(class)
    .bind(announcement)
    .bind(actor)
    .bind(action)
    .bind(old_body)
    .execute(conn)
    .await?;
    Ok(())
}

async fn students_in(conn: &mut sqlx::PgConnection, class: Uuid) -> anyhow::Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT user_id FROM classroom.members WHERE class_id = $1 AND role = 'student'
         ORDER BY user_id",
    )
    .bind(class)
    .fetch_all(conn)
    .await?)
}

/// The classroom schema.
#[derive(Debug, Clone)]
pub struct PgClassroom {
    pool: PgPool,
}

impl PgClassroom {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    // ----- classes -----

    pub(crate) async fn class(&self, id: Uuid) -> anyhow::Result<Option<ClassRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {CLASS_COLS} FROM classroom.classes WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn member_role(
        &self,
        class: Uuid,
        user: Uuid,
    ) -> anyhow::Result<Option<MemberRole>> {
        let role: Option<String> = sqlx::query_scalar(
            "SELECT role FROM classroom.members WHERE class_id = $1 AND user_id = $2",
        )
        .bind(class)
        .bind(user)
        .fetch_optional(&self.pool)
        .await?;
        role.as_deref().map(decode).transpose()
    }

    /// Creates a class, its owner membership and the audit row.
    pub(crate) async fn create_class(
        &self,
        owner: Uuid,
        new: &NewClass,
    ) -> anyhow::Result<ClassRow> {
        let mut tx = self.pool.begin().await?;
        let mut attempts = 0;
        let class = loop {
            attempts += 1;
            // A code clash (rare) rolls back to a savepoint and tries another code.
            let mut sp = tx.begin().await?;
            let made = sqlx::query_as::<_, ClassRow>(sql!(
                "INSERT INTO classroom.classes
                   (id, name, description, subject, group_label, owner_id, join_code, code_expires_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                 RETURNING {CLASS_COLS}"
            ))
            .bind(Uuid::now_v7())
            .bind(&new.name)
            .bind(&new.description)
            .bind(&new.subject)
            .bind(&new.group)
            .bind(owner)
            .bind(generate_code())
            .bind(new.code_expires_at)
            .fetch_one(&mut *sp)
            .await;
            match made {
                Ok(row) => {
                    sp.commit().await?;
                    break row;
                }
                Err(e) if attempts < 6 && platform::input::violated_unique(&e).is_some() => {
                    sp.rollback().await?;
                }
                Err(e) => return Err(e.into()),
            }
        };
        sqlx::query(
            "INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, 'teacher')",
        )
        .bind(class.id)
        .bind(owner)
        .execute(&mut *tx)
        .await?;
        audit(
            &mut tx,
            class.id,
            owner,
            owner,
            Audit::Created,
            None,
            Some(MemberRole::Teacher),
        )
        .await?;
        tx.commit().await?;
        Ok(class)
    }

    pub(crate) async fn update_class(
        &self,
        id: Uuid,
        c: &ClassChanges,
    ) -> anyhow::Result<Option<ClassRow>> {
        Ok(sqlx::query_as(sql!(
            "UPDATE classroom.classes SET
               name = COALESCE($2, name),
               description = CASE WHEN $3 THEN $4 ELSE description END,
               subject = CASE WHEN $5 THEN $6 ELSE subject END,
               group_label = CASE WHEN $7 THEN $8 ELSE group_label END,
               updated_at = now()
             WHERE id = $1 RETURNING {CLASS_COLS}"
        ))
        .bind(id)
        .bind(&c.name)
        .bind(c.description.is_some())
        .bind(c.description.clone().flatten())
        .bind(c.subject.is_some())
        .bind(c.subject.clone().flatten())
        .bind(c.group.is_some())
        .bind(c.group.clone().flatten())
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn set_archived(&self, id: Uuid, archived: bool) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE classroom.classes SET
               archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) ELSE NULL END,
               updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .bind(archived)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A new code; the old one stops working at once.
    pub(crate) async fn rotate_code(
        &self,
        id: Uuid,
        expires_at: Option<OffsetDateTime>,
    ) -> anyhow::Result<ClassRow> {
        for attempt in 1..=6 {
            let made = sqlx::query_as::<_, ClassRow>(sql!(
                "UPDATE classroom.classes SET join_code = $2, code_expires_at = $3, updated_at = now()
                 WHERE id = $1 RETURNING {CLASS_COLS}"
            ))
            .bind(id)
            .bind(generate_code())
            .bind(expires_at)
            .fetch_one(&self.pool)
            .await;
            match made {
                Ok(row) => return Ok(row),
                Err(e) if attempt < 6 && platform::input::violated_unique(&e).is_some() => {}
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("no free join code after 6 tries")
    }

    /// The class whose code is `code` (normalized) and has not expired.
    pub(crate) async fn class_by_code(&self, code: &str) -> anyhow::Result<Option<ClassRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {CLASS_COLS} FROM classroom.classes
             WHERE join_code = $1 AND (code_expires_at IS NULL OR code_expires_at > now())"
        ))
        .bind(code)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Classes the user is a member of.
    pub(crate) async fn classes_of_member(
        &self,
        user: Uuid,
        archived: bool,
    ) -> anyhow::Result<Vec<ClassRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {} FROM classroom.classes c JOIN classroom.members m ON m.class_id = c.id
             WHERE m.user_id = $1 AND (c.archived_at IS NOT NULL) = $2
             ORDER BY c.id DESC",
            prefixed(CLASS_COLS)
        ))
        .bind(user)
        .bind(archived)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The classes (not archived) the user is a teacher of, newest first.
    pub(crate) async fn classes_taught_by(&self, user: Uuid) -> anyhow::Result<Vec<ClassRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {} FROM classroom.classes c JOIN classroom.members m ON m.class_id = c.id
             WHERE m.user_id = $1 AND m.role = 'teacher' AND c.archived_at IS NULL
             ORDER BY c.id DESC",
            prefixed(CLASS_COLS)
        ))
        .bind(user)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn all_classes(&self, archived: bool) -> anyhow::Result<Vec<ClassRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {CLASS_COLS} FROM classroom.classes
             WHERE (archived_at IS NOT NULL) = $1 ORDER BY id DESC"
        ))
        .bind(archived)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn students_of(&self, class: Uuid) -> anyhow::Result<Vec<Uuid>> {
        let mut conn = self.pool.acquire().await?;
        students_in(&mut conn, class).await
    }

    /// The user's role in every class they belong to (archived ones included).
    pub(crate) async fn roles_of(&self, user: Uuid) -> anyhow::Result<Vec<(Uuid, MemberRole)>> {
        let rows: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT class_id, role FROM classroom.members WHERE user_id = $1")
                .bind(user)
                .fetch_all(&self.pool)
                .await?;
        rows.into_iter()
            .map(|(id, role)| Ok((id, decode(&role)?)))
            .collect()
    }

    pub(crate) async fn student_counts(&self, ids: &[Uuid]) -> anyhow::Result<Vec<(Uuid, i64)>> {
        Ok(sqlx::query_as(
            "SELECT class_id, count(*) FROM classroom.members
             WHERE class_id = ANY($1) AND role = 'student' GROUP BY class_id",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    // ----- members -----

    pub(crate) async fn members(&self, class: Uuid) -> anyhow::Result<Vec<MemberRow>> {
        Ok(sqlx::query_as(
            "SELECT user_id, role, joined_at FROM classroom.members WHERE class_id = $1
             ORDER BY joined_at, user_id",
        )
        .bind(class)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn member(
        &self,
        class: Uuid,
        user: Uuid,
    ) -> anyhow::Result<Option<MemberRow>> {
        Ok(sqlx::query_as(
            "SELECT user_id, role, joined_at FROM classroom.members
             WHERE class_id = $1 AND user_id = $2",
        )
        .bind(class)
        .bind(user)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Adds a student; `false` when already a member.
    pub(crate) async fn join(&self, class: Uuid, user: Uuid) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO classroom.members (class_id, user_id, role) VALUES ($1, $2, 'student')
             ON CONFLICT DO NOTHING",
        )
        .bind(class)
        .bind(user)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if inserted {
            audit(
                &mut tx,
                class,
                user,
                user,
                Audit::Joined,
                None,
                Some(MemberRole::Student),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(inserted)
    }

    /// Removes a member (left or removed by `actor`). `false` when not a member.
    pub(crate) async fn remove_member(
        &self,
        class: Uuid,
        user: Uuid,
        actor: Uuid,
        action: Audit,
    ) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin().await?;
        let old: Option<String> = sqlx::query_scalar(
            "DELETE FROM classroom.members WHERE class_id = $1 AND user_id = $2 RETURNING role",
        )
        .bind(class)
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(old) = old else {
            return Ok(false);
        };
        let old: MemberRole = decode(&old)?;
        audit(&mut tx, class, actor, user, action, Some(old), None).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Changes a member's role; returns the old role, `None` if not a member.
    pub(crate) async fn set_role(
        &self,
        class: Uuid,
        user: Uuid,
        actor: Uuid,
        role: MemberRole,
    ) -> anyhow::Result<Option<MemberRole>> {
        let mut tx = self.pool.begin().await?;
        let old: Option<String> = sqlx::query_scalar(
            "SELECT role FROM classroom.members WHERE class_id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(class)
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(old) = old else {
            return Ok(None);
        };
        let old: MemberRole = decode(&old)?;
        if old != role {
            sqlx::query(
                "UPDATE classroom.members SET role = $3 WHERE class_id = $1 AND user_id = $2",
            )
            .bind(class)
            .bind(user)
            .bind(role.as_str())
            .execute(&mut *tx)
            .await?;
            audit(
                &mut tx,
                class,
                actor,
                user,
                Audit::RoleChanged,
                Some(old),
                Some(role),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(Some(old))
    }

    /// Number of audit rows of a class (tests and admin tools).
    pub async fn audit_actions(&self, class: Uuid) -> anyhow::Result<Vec<(Uuid, String)>> {
        Ok(sqlx::query_as(
            "SELECT user_id, action FROM classroom.member_audit WHERE class_id = $1 ORDER BY id",
        )
        .bind(class)
        .fetch_all(&self.pool)
        .await?)
    }

    // ----- assignments -----

    pub(crate) async fn assignments(&self, class: Uuid) -> anyhow::Result<Vec<AssignmentRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {ASSIGNMENT_COLS} FROM classroom.assignments WHERE class_id = $1
             ORDER BY due_at ASC NULLS LAST, id"
        ))
        .bind(class)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn assignments_of(
        &self,
        classes: &[Uuid],
    ) -> anyhow::Result<Vec<AssignmentRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {ASSIGNMENT_COLS} FROM classroom.assignments WHERE class_id = ANY($1)
             ORDER BY due_at ASC NULLS LAST, id"
        ))
        .bind(classes)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Adds an assignment and one event per student; `None` when it is already assigned.
    pub(crate) async fn create_assignment(
        &self,
        class: &ClassRow,
        new: &NewAssignment,
        title: &str,
        actor: Uuid,
    ) -> anyhow::Result<Option<AssignmentRow>> {
        let mut tx = self.pool.begin().await?;
        let row: Option<AssignmentRow> = sqlx::query_as(sql!(
            "INSERT INTO classroom.assignments
               (id, class_id, target_kind, target_id, course_id, due_at, allow_late, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (class_id, target_kind, target_id) DO NOTHING
             RETURNING {ASSIGNMENT_COLS}"
        ))
        .bind(Uuid::now_v7())
        .bind(class.id)
        .bind(new.kind.as_str())
        .bind(&new.target_id)
        .bind(new.course_id)
        .bind(new.due_at)
        .bind(new.allow_late)
        .bind(actor)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        for student in students_in(&mut tx, class.id).await? {
            let event = AssignmentCreated {
                user_id: student,
                class_id: class.id,
                class_name: class.name.clone(),
                title: title.to_owned(),
                due_at: new.due_at,
            };
            enqueue(&mut tx, SCHEMA, Actor::User { id: actor }, &event).await?;
        }
        tx.commit().await?;
        Ok(Some(row))
    }

    /// Changes the deadline and the late rule; a new deadline allows a new reminder.
    pub(crate) async fn update_assignment(
        &self,
        class: Uuid,
        id: Uuid,
        due_at: Option<Option<OffsetDateTime>>,
        allow_late: Option<bool>,
    ) -> anyhow::Result<Option<AssignmentRow>> {
        Ok(sqlx::query_as(sql!(
            "UPDATE classroom.assignments SET
               due_at = CASE WHEN $3 THEN $4 ELSE due_at END,
               deadline_notified_at = CASE WHEN $3 AND $4 IS DISTINCT FROM due_at
                                           THEN NULL ELSE deadline_notified_at END,
               allow_late = COALESCE($5, allow_late)
             WHERE class_id = $1 AND id = $2 RETURNING {ASSIGNMENT_COLS}"
        ))
        .bind(class)
        .bind(id)
        .bind(due_at.is_some())
        .bind(due_at.flatten())
        .bind(allow_late)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn delete_assignment(&self, class: Uuid, id: Uuid) -> anyhow::Result<bool> {
        Ok(
            sqlx::query("DELETE FROM classroom.assignments WHERE class_id = $1 AND id = $2")
                .bind(class)
                .bind(id)
                .execute(&self.pool)
                .await?
                .rows_affected()
                == 1,
        )
    }

    // ----- announcements and feed -----

    pub(crate) async fn post_announcement(
        &self,
        class: &ClassRow,
        author: Uuid,
        body: &str,
    ) -> anyhow::Result<AnnouncementRow> {
        let mut tx = self.pool.begin().await?;
        let row: AnnouncementRow = sqlx::query_as(sql!(
            "INSERT INTO classroom.announcements (id, class_id, author_id, body)
             VALUES ($1, $2, $3, $4)
             RETURNING {ANNOUNCEMENT_COLS}"
        ))
        .bind(Uuid::now_v7())
        .bind(class.id)
        .bind(author)
        .bind(body)
        .fetch_one(&mut *tx)
        .await?;
        for student in students_in(&mut tx, class.id).await? {
            let event = AnnouncementPosted {
                user_id: student,
                class_id: class.id,
                class_name: class.name.clone(),
            };
            enqueue(&mut tx, SCHEMA, Actor::User { id: author }, &event).await?;
        }
        tx.commit().await?;
        Ok(row)
    }

    pub(crate) async fn announcement(
        &self,
        class: Uuid,
        id: Uuid,
    ) -> anyhow::Result<Option<AnnouncementRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {ANNOUNCEMENT_COLS} FROM classroom.announcements
             WHERE class_id = $1 AND id = $2"
        ))
        .bind(class)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Replaces the text of an announcement and keeps the old text in the audit; `None` when
    /// there is no such announcement. The same text changes nothing.
    pub(crate) async fn edit_announcement(
        &self,
        class: Uuid,
        id: Uuid,
        actor: Uuid,
        body: &str,
    ) -> anyhow::Result<Option<AnnouncementRow>> {
        let mut tx = self.pool.begin().await?;
        let old: Option<String> = sqlx::query_scalar(
            "SELECT body FROM classroom.announcements WHERE class_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(class)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(old) = old else {
            return Ok(None);
        };
        if old != body {
            sqlx::query(
                "UPDATE classroom.announcements SET body = $3, edited_at = now()
                 WHERE class_id = $1 AND id = $2",
            )
            .bind(class)
            .bind(id)
            .bind(body)
            .execute(&mut *tx)
            .await?;
            announcement_audit(&mut tx, class, id, actor, "edited", &old).await?;
        }
        let row = sqlx::query_as(sql!(
            "SELECT {ANNOUNCEMENT_COLS} FROM classroom.announcements
             WHERE class_id = $1 AND id = $2"
        ))
        .bind(class)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(row))
    }

    /// Deletes an announcement and keeps its text in the audit; `false` when there is none.
    pub(crate) async fn delete_announcement(
        &self,
        class: Uuid,
        id: Uuid,
        actor: Uuid,
    ) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin().await?;
        let old: Option<String> = sqlx::query_scalar(
            "DELETE FROM classroom.announcements WHERE class_id = $1 AND id = $2 RETURNING body",
        )
        .bind(class)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(old) = old else {
            return Ok(false);
        };
        announcement_audit(&mut tx, class, id, actor, "deleted", &old).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// `(announcement, actor, action, old text)` of a class's announcement audit, oldest first
    /// (tests and admin tools).
    pub async fn announcement_audit(
        &self,
        class: Uuid,
    ) -> anyhow::Result<Vec<(Uuid, Uuid, String, String)>> {
        Ok(sqlx::query_as(
            "SELECT announcement_id, actor_id, action, old_body
             FROM classroom.announcement_audit WHERE class_id = $1 ORDER BY id",
        )
        .bind(class)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Feed keys, newest first, older than `before`.
    pub(crate) async fn feed_keys(
        &self,
        class: Uuid,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<FeedKey>> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, kind FROM (
               SELECT id, 'announcement' AS kind FROM classroom.announcements WHERE class_id = $1
               UNION ALL
               SELECT id, 'assignment' FROM classroom.assignments WHERE class_id = $1
             ) f WHERE ($2::uuid IS NULL OR id < $2) ORDER BY id DESC LIMIT $3",
        )
        .bind(class)
        .bind(before)
        .bind(fetch)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, kind)| {
                if kind == "announcement" {
                    FeedKey::Announcement(id)
                } else {
                    FeedKey::Assignment(id)
                }
            })
            .collect())
    }

    pub(crate) async fn announcements_by_id(
        &self,
        ids: &[Uuid],
    ) -> anyhow::Result<Vec<AnnouncementRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {ANNOUNCEMENT_COLS} FROM classroom.announcements WHERE id = ANY($1)"
        ))
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn assignments_by_id(
        &self,
        ids: &[Uuid],
    ) -> anyhow::Result<Vec<AssignmentRow>> {
        Ok(sqlx::query_as(sql!(
            "SELECT {ASSIGNMENT_COLS} FROM classroom.assignments WHERE id = ANY($1)"
        ))
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    // ----- deadline reminders -----

    /// Tells the students who have not completed an assignment that it is due within 24 hours:
    /// one `class.deadline_soon` event each, once per assignment. Assignments are claimed with
    /// `FOR UPDATE SKIP LOCKED` in one transaction with the events, so concurrent runs never
    /// send twice. Returns the number of events written.
    pub async fn notify_deadlines(
        &self,
        courses: &dyn CourseDirectory,
        completions: &dyn Completions,
    ) -> anyhow::Result<usize> {
        let mut tx = self.pool.begin().await?;
        let due: Vec<AssignmentRow> = sqlx::query_as(
            "UPDATE classroom.assignments a SET deadline_notified_at = now()
             WHERE a.id IN (
               SELECT x.id FROM classroom.assignments x
               JOIN classroom.classes c ON c.id = x.class_id
               WHERE x.due_at IS NOT NULL AND x.deadline_notified_at IS NULL
                 AND x.due_at > now() AND x.due_at <= now() + interval '24 hours'
                 AND c.archived_at IS NULL
               ORDER BY x.due_at LIMIT 100
               FOR UPDATE OF x SKIP LOCKED)
             RETURNING a.id, a.class_id, a.target_kind, a.target_id, a.course_id, a.due_at,
                       a.allow_late, a.created_by, a.created_at",
        )
        .fetch_all(&mut *tx)
        .await?;
        if due.is_empty() {
            return Ok(0);
        }
        let targets = Targets::load(courses, &due).await?;
        let mut written = 0;
        for assignment in &due {
            let Some(due_at) = assignment.due_at else {
                continue;
            };
            let name: String =
                sqlx::query_scalar("SELECT name FROM classroom.classes WHERE id = $1")
                    .bind(assignment.class_id)
                    .fetch_one(&mut *tx)
                    .await?;
            let students = students_in(&mut tx, assignment.class_id).await?;
            let done = completion_times(
                completions,
                &targets,
                std::slice::from_ref(assignment),
                &students,
            )
            .await?;
            let title = targets.title(assignment).unwrap_or_else(|| name.clone());
            for student in students {
                if done.contains_key(&(student, assignment.id)) {
                    continue;
                }
                let event = DeadlineSoon {
                    user_id: student,
                    class_id: assignment.class_id,
                    class_name: name.clone(),
                    title: title.clone(),
                    due_at,
                };
                enqueue(&mut tx, SCHEMA, Actor::System, &event).await?;
                written += 1;
            }
        }
        tx.commit().await?;
        Ok(written)
    }
}

fn prefixed(cols: &str) -> String {
    cols.split(", ")
        .map(|c| format!("c.{}", c.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

#[async_trait::async_trait]
impl ClassroomQueries for PgClassroom {
    async fn role(&self, class: Uuid, user: Uuid) -> anyhow::Result<Option<MemberRole>> {
        let role: Option<String> = sqlx::query_scalar(
            "SELECT m.role FROM classroom.members m JOIN classroom.classes c ON c.id = m.class_id
             WHERE m.class_id = $1 AND m.user_id = $2 AND c.archived_at IS NULL",
        )
        .bind(class)
        .bind(user)
        .fetch_optional(&self.pool)
        .await?;
        role.as_deref().map(decode).transpose()
    }

    async fn classes_of(&self, user: Uuid) -> anyhow::Result<Vec<ClassRef>> {
        let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
            "SELECT c.id, c.name, m.role FROM classroom.members m
             JOIN classroom.classes c ON c.id = m.class_id
             WHERE m.user_id = $1 AND c.archived_at IS NULL ORDER BY c.id DESC",
        )
        .bind(user)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, name, role)| {
                Ok(ClassRef {
                    id,
                    name,
                    role: decode(&role)?,
                })
            })
            .collect()
    }

    async fn class_names(&self, ids: &[Uuid]) -> anyhow::Result<Vec<(Uuid, String)>> {
        Ok(
            sqlx::query_as("SELECT id, name FROM classroom.classes WHERE id = ANY($1)")
                .bind(ids)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    async fn students(&self, class: Uuid) -> anyhow::Result<Vec<Uuid>> {
        let mut conn = self.pool.acquire().await?;
        students_in(&mut conn, class).await
    }

    async fn teaches_lesson(&self, user: Uuid, course: Uuid, lesson: Uuid) -> anyhow::Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM classroom.assignments a
                JOIN classroom.classes c ON c.id = a.class_id AND c.archived_at IS NULL
                JOIN classroom.members m ON m.class_id = a.class_id
                     AND m.user_id = $1 AND m.role = 'teacher'
                WHERE (a.target_kind = 'course' AND a.course_id = $2)
                   OR (a.target_kind IN ('lesson', 'quiz') AND a.target_id = $3))",
        )
        .bind(user)
        .bind(course)
        .bind(lesson.to_string())
        .fetch_one(&self.pool)
        .await?)
    }
}
