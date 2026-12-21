//! The learners' lab catalogue (step 15, D-191): `GET /api/v1/labs/catalogue` gives `/play`'s
//! "Topshiriqli lablar" tab everything in one answer: the caller's numbers, their live session,
//! the tracks with published labs and each lab's status for them, and the tracks still to come.

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use catalog::app::CourseLab;
use catalog::domain::TextLocale;
use platform::auth::AuthUser;
use platform::error::{ApiResult, Problem};
use platform::i18n::{Locale, RequestLocale};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::db::{LabProgressRow, TemplateRow};
use super::http::LabsState;
use super::translations;
use crate::session::LabSession;
use crate::template::{Difficulty, LabEnvironment, Track, environment};

const PROBLEM: &str = "application/problem+json";

platform::string_enum! {
    /// Where the caller is with a lab, over their lesson and catalogue sessions.
    pub enum CatalogueLabStatus {
        /// A session of it passed ("Bajarildi").
        Passed = "passed",
        /// Started, not passed yet ("Jarayonda").
        InProgress = "in_progress",
        /// Never started ("Yangi").
        New = "new",
    }
}

/// The catalogue of `/play` for the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabCatalogue {
    /// The caller's numbers.
    pub stats: CatalogueStats,
    /// The caller's newest live session (any lab, test runs aside), to go back to.
    pub active: Option<LabSession>,
    /// Tracks with published labs, in track order; labs easiest first.
    pub tracks: Vec<CatalogueTrack>,
    /// Tracks with no published lab yet ("Tez orada"), in track order.
    pub upcoming: Vec<UpcomingTrack>,
}

/// A track with no published lab yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpcomingTrack {
    /// The track.
    pub track: Track,
    /// Its catalogue labs in preparation, with a draft or testing version and none published:
    /// "[N] ta lab tayyorlanmoqda" (D-193).
    pub preparing: u32,
}

/// The caller's numbers on the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueStats {
    /// Catalogue labs the caller passed.
    pub passed: u32,
    /// Catalogue labs.
    pub total: u32,
    /// Catalogue labs started and not passed.
    pub in_progress: u32,
    /// KUBE points catalogue labs earned in all months (D-192, D-193).
    pub points: u32,
    /// KUBE points catalogue labs earned this calendar month (UTC; D-192).
    pub month_points: u32,
    /// Lab minutes a learner may use per day (UTC).
    pub daily_minutes: u32,
    /// Lab minutes the caller has left today.
    pub minutes_left_today: u32,
}

/// One track of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueTrack {
    /// The track.
    pub track: Track,
    /// Its labs the caller passed.
    pub passed: u32,
    /// Its labs.
    pub total: u32,
    /// The published course with most of the track's labs as lessons, if any.
    pub course: Option<TrackCourse>,
    /// Its labs: easy first, then shorter first.
    pub labs: Vec<CatalogueLab>,
}

/// A course that teaches a track's labs as lessons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrackCourse {
    /// Course slug (`/courses/{slug}`).
    pub slug: String,
    /// Course title.
    pub title: String,
    /// Language of `title` (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// One lab of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueLab {
    /// Template id: `POST /labs/sessions` with it (no lesson) starts the lab.
    pub template_id: String,
    /// Title.
    pub title: String,
    /// What the learner is asked to do.
    pub description: String,
    /// Track.
    pub track: Track,
    /// Difficulty.
    pub difficulty: Difficulty,
    /// What the learner works in.
    pub environment: LabEnvironment,
    /// About how long it takes, in minutes.
    pub estimated_minutes: u32,
    /// KUBE points its first pass earns.
    pub points: u32,
    /// Lowest plan that may start it.
    pub plan: Plan,
    /// The caller's plan does not include it (starting answers 402).
    pub locked: bool,
    /// Where the caller is with it.
    pub status: CatalogueLabStatus,
    /// The caller's live session of it, to continue.
    pub session_id: Option<Uuid>,
    /// Topic tags.
    pub tags: Vec<String>,
    /// Language of `title` and `description` (D-213): the request's (`Accept-Language`) when the
    /// published version has a reviewed translation into it, else `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// The lab catalogue for the caller.
#[utoipa::path(
    get, path = "/api/v1/labs/catalogue", tag = "labs",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The catalogue", body = LabCatalogue),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn lab_catalogue(
    State(state): State<LabsState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<LabCatalogue>> {
    let templates = state.db.catalogue_templates().await?;
    let templates = translations::localize_all(state.db.pool(), templates, locale).await?;
    let progress = state.db.lab_progress(user.id).await?;
    let course_labs = state.ports.catalog.published_course_labs_in(locale).await?;
    let plan = state.ports.entitlements.plan(user.id).await?;
    let (tracks, upcoming) = tracks(&templates, &progress, &course_labs, plan);
    let settings = state.db.settings().await?;
    let active = match state.db.active_session(user.id).await? {
        Some(row) => Some(state.view(&row, locale).await?),
        None => None,
    };
    let labs = tracks.iter().flat_map(|track| &track.labs);
    let count = |status: CatalogueLabStatus| -> u32 {
        let n = labs.clone().filter(|lab| lab.status == status).count();
        u32::try_from(n).unwrap_or(u32::MAX)
    };
    let stats = CatalogueStats {
        passed: count(CatalogueLabStatus::Passed),
        total: tracks.iter().map(|track| track.total).sum(),
        in_progress: count(CatalogueLabStatus::InProgress),
        points: state.db.award_points(user.id).await?,
        month_points: state.db.month_points(user.id).await?,
        daily_minutes: settings.daily_minutes_per_user,
        minutes_left_today: state
            .db
            .minutes_left_today(user.id, settings.daily_minutes_per_user)
            .await?,
    };
    let preparing = state.db.unpublished_by_track().await?;
    let upcoming = upcoming
        .into_iter()
        .map(|track| UpcomingTrack {
            track,
            preparing: preparing.get(track.as_str()).copied().unwrap_or(0),
        })
        .collect();
    Ok(Json(LabCatalogue {
        stats,
        active,
        tracks,
        upcoming,
    }))
}

/// Groups the published catalogue labs (each with the language of its texts) by track with the
/// caller's status of each, and lists the tracks that have none yet.
fn tracks(
    templates: &[(TemplateRow, TextLocale)],
    progress: &[LabProgressRow],
    course_labs: &[CourseLab],
    plan: Plan,
) -> (Vec<CatalogueTrack>, Vec<Track>) {
    let progress: HashMap<&str, &LabProgressRow> = progress
        .iter()
        .map(|row| (row.template_id.as_str(), row))
        .collect();
    let mut by_track: HashMap<Track, Vec<CatalogueLab>> = HashMap::new();
    for (TemplateRow { id, spec, .. }, text) in templates {
        let Some(catalogue) = &spec.catalogue else {
            continue;
        };
        let mine = progress.get(id.as_str());
        let status = match mine {
            Some(row) if row.passed => CatalogueLabStatus::Passed,
            Some(_) => CatalogueLabStatus::InProgress,
            None => CatalogueLabStatus::New,
        };
        by_track
            .entry(catalogue.track)
            .or_default()
            .push(CatalogueLab {
                template_id: id.clone(),
                title: spec.title.clone(),
                description: spec.description.clone(),
                track: catalogue.track,
                difficulty: catalogue.difficulty,
                environment: environment(spec.kind, catalogue.track),
                estimated_minutes: catalogue.estimated_minutes,
                points: catalogue.difficulty.kube_points(),
                plan: spec.access.plan,
                locked: !plan.includes(spec.access.plan),
                status,
                session_id: mine.and_then(|row| row.live_session),
                tags: catalogue.tags.clone(),
                locale: text.locale,
                locale_fallback: text.fallback,
            });
    }
    let mut tracks = Vec::new();
    let mut upcoming = Vec::new();
    for &track in Track::ALL {
        let Some(mut labs) = by_track.remove(&track) else {
            upcoming.push(track);
            continue;
        };
        labs.sort_by(|a, b| {
            rank(a.difficulty)
                .cmp(&rank(b.difficulty))
                .then(a.estimated_minutes.cmp(&b.estimated_minutes))
                .then_with(|| a.title.cmp(&b.title))
        });
        let passed = labs
            .iter()
            .filter(|lab| lab.status == CatalogueLabStatus::Passed)
            .count();
        tracks.push(CatalogueTrack {
            track,
            passed: u32::try_from(passed).unwrap_or(u32::MAX),
            total: u32::try_from(labs.len()).unwrap_or(u32::MAX),
            course: course_for(&labs, course_labs),
            labs,
        });
    }
    (tracks, upcoming)
}

fn rank(difficulty: Difficulty) -> usize {
    Difficulty::ALL
        .iter()
        .position(|d| *d == difficulty)
        .unwrap_or(usize::MAX)
}

/// The published course with the most lab lessons that run the track's labs; the first in catalog
/// order on a tie. `None` when no course uses them.
fn course_for(labs: &[CatalogueLab], course_labs: &[CourseLab]) -> Option<TrackCourse> {
    let mut counts: Vec<(&CourseLab, usize)> = Vec::new();
    for lesson in course_labs {
        if !labs.iter().any(|lab| lab.template_id == lesson.template) {
            continue;
        }
        match counts
            .iter_mut()
            .find(|(course, _)| course.course_slug == lesson.course_slug)
        {
            Some((_, n)) => *n += 1,
            None => counts.push((lesson, 1)),
        }
    }
    // `max_by_key` keeps the last of equal maxima; reversing keeps the first in catalog order.
    counts
        .into_iter()
        .rev()
        .max_by_key(|(_, n)| *n)
        .map(|(course, _)| TrackCourse {
            slug: course.course_slug.clone(),
            title: course.course_title.clone(),
            locale: course.text.locale,
            locale_fallback: course.text.fallback,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::app::TemplateStatus;
    use crate::template::LabTemplate;

    fn template(
        id: &str,
        track: &str,
        difficulty: &str,
        minutes: u32,
        plan: &str,
    ) -> (TemplateRow, TextLocale) {
        let spec: LabTemplate = serde_json::from_value(json!({
            "id": id, "version": 1, "title": format!("{id} lab"), "kind": "k8s",
            "description": "[TAVSIF]",
            "catalogue": {"track": track, "difficulty": difficulty, "estimated_minutes": minutes,
                          "tags": ["t"], "status": "ready"},
            "access": {"plan": plan},
            "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30},
            "checks": [{"id": "c", "type": "answer", "prompt": "?", "expect": "x", "points": 100}],
            "pass_points": 100
        }))
        .unwrap();
        let row = TemplateRow {
            id: id.to_owned(),
            version: 1,
            status: TemplateStatus::Published,
            spec,
        };
        (row, TextLocale::SOURCE)
    }

    fn course_lab(course: &str, template: &str) -> CourseLab {
        CourseLab {
            course_slug: course.to_owned(),
            course_title: format!("{course} title"),
            text: TextLocale::SOURCE,
            template: template.to_owned(),
        }
    }

    #[test]
    fn groups_by_track_orders_labs_and_marks_progress() {
        let templates = [
            template("git-hard", "git", "hard", 30, "free"),
            template("git-easy-long", "git", "easy", 20, "free"),
            template("git-easy-short", "git", "easy", 10, "pro"),
            template("pods", "k8s-basics", "medium", 20, "free"),
        ];
        let live = Uuid::now_v7();
        let progress = [
            LabProgressRow {
                template_id: "git-hard".to_owned(),
                passed: true,
                live_session: None,
            },
            LabProgressRow {
                template_id: "pods".to_owned(),
                passed: false,
                live_session: Some(live),
            },
            // A lesson lab outside the catalogue does not show.
            LabProgressRow {
                template_id: "other".to_owned(),
                passed: true,
                live_session: None,
            },
        ];
        let (tracks, upcoming) = tracks(&templates, &progress, &[], Plan::Free);
        let order: Vec<Track> = tracks.iter().map(|t| t.track).collect();
        assert_eq!(order, [Track::Git, Track::K8sBasics]);
        assert_eq!(upcoming.len(), Track::ALL.len() - 2);
        assert!(!upcoming.contains(&Track::Git));
        let git = &tracks[0];
        let ids: Vec<&str> = git.labs.iter().map(|l| l.template_id.as_str()).collect();
        assert_eq!(ids, ["git-easy-short", "git-easy-long", "git-hard"]);
        assert_eq!((git.passed, git.total), (1, 3));
        assert_eq!(git.labs[2].status, CatalogueLabStatus::Passed);
        assert_eq!(git.labs[0].status, CatalogueLabStatus::New);
        assert!(git.labs[0].locked, "a pro lab is locked on the free plan");
        assert!(!git.labs[1].locked);
        assert_eq!(git.labs[0].environment, LabEnvironment::Container);
        assert_eq!(git.labs[2].points, 50);
        let pods = &tracks[1].labs[0];
        assert_eq!(pods.status, CatalogueLabStatus::InProgress);
        assert_eq!(pods.session_id, Some(live));
        assert_eq!(pods.environment, LabEnvironment::Kubernetes);
        assert_eq!(pods.points, 30);
    }

    #[test]
    fn a_track_links_the_course_with_most_of_its_labs() {
        let templates = [
            template("a", "git", "easy", 10, "free"),
            template("b", "git", "easy", 10, "free"),
            template("c", "k8s-basics", "easy", 10, "free"),
        ];
        let course_labs = [
            course_lab("first", "a"),
            course_lab("second", "a"),
            course_lab("second", "b"),
            course_lab("third", "c"),
            course_lab("fourth", "c"),
            // A lesson whose lab is not in the catalogue counts for nothing.
            course_lab("first", "zzz"),
            course_lab("first", "zzz"),
        ];
        let (tracks, _) = tracks(&templates, &[], &course_labs, Plan::Team);
        let course = |i: usize| tracks[i].course.as_ref().map(|c| c.slug.as_str());
        assert_eq!(course(0), Some("second"), "most lessons win");
        assert_eq!(
            course(1),
            Some("third"),
            "a tie goes to the first in catalog order"
        );
        let (none, _) = super::tracks(&templates, &[], &[], Plan::Team);
        assert!(none.iter().all(|t| t.course.is_none()));
    }
}
