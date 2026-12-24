//! Progress of students on assignments, from what the server checked only: verified lesson
//! completions, and lab sessions that passed.

use std::collections::{HashMap, HashSet};

use time::OffsetDateTime;
use uuid::Uuid;

use super::db::AssignmentRow;
use super::http::AssignmentTarget;
use crate::app::{Completions, CourseDirectory, CourseInfo, LabInfo, LessonInfo};
use crate::domain::TargetKind;

/// Titles and lessons of the courses, and titles of the labs, that assignments point at.
#[derive(Debug, Default)]
pub struct Targets {
    courses: HashMap<Uuid, CourseInfo>,
    labs: HashMap<String, LabInfo>,
}

impl Targets {
    /// Reads the courses and labs of `rows` from the catalog and the lab catalogue.
    pub async fn load(dir: &dyn CourseDirectory, rows: &[AssignmentRow]) -> anyhow::Result<Self> {
        let ids: Vec<Uuid> = rows
            .iter()
            .filter_map(|a| a.course_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let courses = if ids.is_empty() {
            Vec::new()
        } else {
            dir.courses(&ids).await?
        };
        let lab_ids = lab_ids(rows);
        let labs = if lab_ids.is_empty() {
            Vec::new()
        } else {
            dir.labs(&lab_ids).await?
        };
        Ok(Self {
            courses: courses.into_iter().map(|c| (c.id, c)).collect(),
            labs: labs.into_iter().map(|l| (l.id.clone(), l)).collect(),
        })
    }

    /// The course of an assignment, if it has one and the course still exists.
    pub fn course(&self, a: &AssignmentRow) -> Option<&CourseInfo> {
        self.courses.get(&a.course_id?)
    }

    /// The lessons that must be completed for the assignment (none for a lab, or if the course
    /// is gone).
    pub fn lessons(&self, a: &AssignmentRow) -> Vec<Uuid> {
        match a.kind().ok() {
            Some(kind) if kind.is_lesson() => a.target_uuid().into_iter().collect(),
            Some(TargetKind::Course) => self
                .course(a)
                .map(|c| c.lessons.iter().map(|l| l.id).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Title of the course, lesson or lab.
    pub fn title(&self, a: &AssignmentRow) -> Option<String> {
        match a.kind().ok()? {
            TargetKind::Lab => self.labs.get(&a.target_id).map(|l| l.title.clone()),
            TargetKind::Course => self.course(a).map(|c| c.title.clone()),
            TargetKind::Lesson | TargetKind::Quiz => self.lesson(a).map(|l| l.title.clone()),
        }
    }

    /// The lesson kind, for lesson and quiz targets.
    pub fn lesson_kind(&self, a: &AssignmentRow) -> Option<String> {
        self.lesson(a).map(|l| l.kind.clone())
    }

    /// The lesson of a lesson or quiz target, if its course still has it.
    fn lesson(&self, a: &AssignmentRow) -> Option<&LessonInfo> {
        if !a.kind().ok()?.is_lesson() {
            return None;
        }
        let id = a.target_uuid()?;
        self.course(a)?.lessons.iter().find(|l| l.id == id)
    }

    /// The target as the API shows it.
    pub fn target(&self, a: &AssignmentRow) -> anyhow::Result<AssignmentTarget> {
        let kind = a.kind()?;
        Ok(AssignmentTarget {
            kind,
            id: a.target_id.clone(),
            course_id: a.course_id,
            title: self.title(a),
            course_title: if kind.is_lesson() {
                self.course(a).map(|c| c.title.clone())
            } else {
                None
            },
            lesson_kind: self.lesson_kind(a),
            course_slug: self.course(a).map(|c| c.slug.clone()),
            lesson_slug: self.lesson(a).map(|l| l.slug.clone()),
        })
    }
}

/// The lab template ids of the lab assignments among `rows`, each once.
pub fn lab_ids(rows: &[AssignmentRow]) -> Vec<String> {
    rows.iter()
        .filter(|a| a.kind().ok() == Some(TargetKind::Lab))
        .map(|a| a.target_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect()
}

/// When each `(user, assignment)` pair was completed. Courses, lessons and quizzes: the last of
/// the verified completions of its lessons, present only if every lesson is completed (a course
/// without lessons never is). A lab: the first time a session of the user passed after the
/// assignment was given.
pub async fn completion_times(
    completions: &dyn Completions,
    targets: &Targets,
    rows: &[AssignmentRow],
    users: &[Uuid],
) -> anyhow::Result<HashMap<(Uuid, Uuid), OffsetDateTime>> {
    let mut out = HashMap::new();
    if users.is_empty() {
        return Ok(out);
    }
    let lessons_of: Vec<(Uuid, Vec<Uuid>)> =
        rows.iter().map(|a| (a.id, targets.lessons(a))).collect();
    let all: Vec<Uuid> = lessons_of
        .iter()
        .flat_map(|(_, l)| l.iter().copied())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if !all.is_empty() {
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
    }
    let labs = lab_ids(rows);
    if !labs.is_empty() {
        let sessions = completions.lab_sessions(users, &labs).await?;
        for a in rows
            .iter()
            .filter(|a| a.kind().ok() == Some(TargetKind::Lab))
        {
            for session in sessions.iter().filter(|s| s.template_id == a.target_id) {
                let Some(passed) = session.passed_at.filter(|at| *at >= a.created_at) else {
                    continue;
                };
                out.entry((session.user_id, a.id))
                    .and_modify(|at: &mut OffsetDateTime| *at = (*at).min(passed))
                    .or_insert(passed);
            }
        }
    }
    Ok(out)
}
