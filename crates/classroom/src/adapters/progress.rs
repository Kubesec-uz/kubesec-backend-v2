//! Progress of students on assignments, from verified completions only.

use std::collections::{HashMap, HashSet};

use time::OffsetDateTime;
use uuid::Uuid;

use super::db::AssignmentRow;
use super::http::AssignmentTarget;
use crate::app::{Completions, CourseDirectory, CourseInfo, LessonInfo};
use crate::domain::TargetKind;

/// Titles and lessons of the courses that assignments point at.
#[derive(Debug, Default)]
pub struct Targets {
    courses: HashMap<Uuid, CourseInfo>,
}

impl Targets {
    /// Reads the courses of `rows` from the catalog.
    pub async fn load(dir: &dyn CourseDirectory, rows: &[AssignmentRow]) -> anyhow::Result<Self> {
        let ids: Vec<Uuid> = rows
            .iter()
            .map(|a| a.course_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let courses = if ids.is_empty() {
            Vec::new()
        } else {
            dir.courses(&ids).await?
        };
        Ok(Self {
            courses: courses.into_iter().map(|c| (c.id, c)).collect(),
        })
    }

    /// The lessons that must be completed for the assignment (none if the course is gone).
    pub fn lessons(&self, a: &AssignmentRow) -> Vec<Uuid> {
        if a.kind().ok() == Some(TargetKind::Lesson) {
            return vec![a.target_id];
        }
        self.courses
            .get(&a.course_id)
            .map(|c| c.lessons.iter().map(|l| l.id).collect())
            .unwrap_or_default()
    }

    /// Title of the course or lesson.
    pub fn title(&self, a: &AssignmentRow) -> Option<String> {
        let course = self.courses.get(&a.course_id)?;
        if a.kind().ok() == Some(TargetKind::Lesson) {
            course
                .lessons
                .iter()
                .find(|l| l.id == a.target_id)
                .map(|l| l.title.clone())
        } else {
            Some(course.title.clone())
        }
    }

    /// The lesson kind, for lesson targets.
    pub fn lesson_kind(&self, a: &AssignmentRow) -> Option<String> {
        self.lesson(a).map(|l| l.kind.clone())
    }

    /// The lesson of a lesson target, if its course still has it.
    fn lesson(&self, a: &AssignmentRow) -> Option<&LessonInfo> {
        if a.kind().ok() != Some(TargetKind::Lesson) {
            return None;
        }
        self.courses
            .get(&a.course_id)?
            .lessons
            .iter()
            .find(|l| l.id == a.target_id)
    }

    /// The target as the API shows it.
    pub fn target(&self, a: &AssignmentRow) -> anyhow::Result<AssignmentTarget> {
        let kind = a.kind()?;
        Ok(AssignmentTarget {
            kind,
            id: a.target_id,
            course_id: a.course_id,
            title: self.title(a),
            course_title: match kind {
                TargetKind::Lesson => self.courses.get(&a.course_id).map(|c| c.title.clone()),
                TargetKind::Course => None,
            },
            lesson_kind: self.lesson_kind(a),
            course_slug: self.courses.get(&a.course_id).map(|c| c.slug.clone()),
            lesson_slug: self.lesson(a).map(|l| l.slug.clone()),
        })
    }
}

/// When each `(user, assignment)` pair was completed: the last of the verified completions of
/// its lessons, present only if every lesson is completed (a course without lessons never is).
pub async fn completion_times(
    completions: &dyn Completions,
    targets: &Targets,
    rows: &[AssignmentRow],
    users: &[Uuid],
) -> anyhow::Result<HashMap<(Uuid, Uuid), OffsetDateTime>> {
    let lessons_of: Vec<(Uuid, Vec<Uuid>)> =
        rows.iter().map(|a| (a.id, targets.lessons(a))).collect();
    let all: Vec<Uuid> = lessons_of
        .iter()
        .flat_map(|(_, l)| l.iter().copied())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut out = HashMap::new();
    if all.is_empty() || users.is_empty() {
        return Ok(out);
    }
    let found: HashMap<(Uuid, Uuid), OffsetDateTime> = completions
        .completed_at(users, &all)
        .await?
        .into_iter()
        .map(|(user, lesson, at)| ((user, lesson), at))
        .collect();
    for user in users {
        for (assignment, lessons) in &lessons_of {
            if lessons.is_empty() {
                continue;
            }
            let times: Option<Vec<OffsetDateTime>> = lessons
                .iter()
                .map(|l| found.get(&(*user, *l)).copied())
                .collect();
            if let Some(last) = times.and_then(|t| t.into_iter().max()) {
                out.insert((*user, *assignment), last);
            }
        }
    }
    Ok(out)
}
