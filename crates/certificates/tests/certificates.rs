//! Issuing (rules, order of events, idempotency), PDF rendering and storage, the learner's list
//! and public verification.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use accounts::PgAccounts;
use assessment::PgAssessment;
use axum::http::StatusCode;
use catalog::PgCatalog;
use catalog::testing::{NewCourse, insert_course};
use certificates::app::{CertificateIssued, PdfStore};
use certificates::testing::MemoryPdfStore;
use certificates::{
    CertificatesState, IssueConsumer, PdfConsumer, PgCertificates, Renderer, S3PdfStore,
};
use learning::PgLearning;
use learning::app::CertificateCounter;
use platform::outbox::{Actor, EventEnvelope, EventHandler};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    issue: IssueConsumer,
    pdf: PdfConsumer,
    store: Arc<MemoryPdfStore>,
    certificates: PgCertificates,
}

const WEB: &str = "https://kubesec.example";

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &learning::MIGRATOR,
        &assessment::MIGRATOR,
        &certificates::MIGRATOR,
    ])
    .await;
    let pool = db.pool.clone();
    let certificates = PgCertificates::new(pool.clone());
    let issue = IssueConsumer::new(
        certificates.clone(),
        Arc::new(PgCatalog::new(pool.clone())),
        Arc::new(PgLearning::new(pool.clone())),
        Arc::new(PgAssessment::new(pool.clone())),
        Arc::new(PgAccounts::new(pool.clone())),
    );
    let store = Arc::new(MemoryPdfStore::new());
    let pdf = PdfConsumer::new(
        certificates.clone(),
        Arc::new(Renderer::new()),
        store.clone(),
        WEB.to_owned(),
    );
    let state = CertificatesState::new(
        certificates.clone(),
        Some(store.clone() as Arc<dyn PdfStore>),
        WEB,
    );
    let issuer = TestIssuer::default();
    let (router, _) = certificates::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        db,
        issuer,
        client,
        issue,
        pdf,
        store,
        certificates,
    }
}

fn envelope(kind: &str, data: Value) -> EventEnvelope {
    EventEnvelope {
        id: Uuid::now_v7(),
        kind: kind.to_owned(),
        version: 1,
        occurred_at: OffsetDateTime::now_utc(),
        actor: Actor::System,
        data,
    }
}

fn lesson_completed(user: Uuid, course: Uuid, course_completed: bool) -> EventEnvelope {
    envelope(
        "lesson.completed",
        json!({"userId": user, "lessonId": Uuid::now_v7(), "courseId": course,
               "lessonKind": "quiz", "courseCompleted": course_completed}),
    )
}

fn exam_passed(user: Uuid, course: Uuid, exam: Uuid, attempt: Uuid) -> EventEnvelope {
    envelope(
        "exam.passed",
        json!({"userId": user, "examId": exam, "courseId": course,
               "attemptId": attempt, "scorePercent": 90}),
    )
}

impl Ctx {
    async fn learner(&self, name: &str) -> Uuid {
        let user = Uuid::now_v7();
        sqlx::query("INSERT INTO accounts.profiles (id, display_name) VALUES ($1, $2)")
            .bind(user)
            .bind(name)
            .execute(&self.db.pool)
            .await
            .unwrap();
        user
    }

    async fn course(&self, slug: &str) -> Uuid {
        insert_course(&self.db.pool, &NewCourse::sample(slug))
            .await
            .id
    }

    async fn complete(&self, user: Uuid, course: Uuid) {
        sqlx::query(
            "INSERT INTO learning.enrollments (user_id, course_id, completed_at) \
             VALUES ($1, $2, now()) \
             ON CONFLICT (user_id, course_id) DO UPDATE SET completed_at = now()",
        )
        .bind(user)
        .bind(course)
        .execute(&self.db.pool)
        .await
        .unwrap();
    }

    /// A submitted, passed attempt; returns its id.
    async fn pass_exam(&self, user: Uuid, exam: Uuid) -> Uuid {
        let attempt = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO assessment.attempts (id, user_id, exam_id, deadline_at, submitted_at, \
             correct, total, score_percent, passed) \
             VALUES ($1, $2, $3, now() + interval '1 hour', now(), 9, 10, 90, true)",
        )
        .bind(attempt)
        .bind(user)
        .bind(exam)
        .execute(&self.db.pool)
        .await
        .unwrap();
        attempt
    }

    async fn certificates_of(&self, user: Uuid) -> Vec<(Uuid, Uuid, String, String)> {
        sqlx::query_as(
            "SELECT id, course_id, code, holder_name FROM certificates.certificates \
             WHERE user_id = $1 ORDER BY issued_at",
        )
        .bind(user)
        .fetch_all(&self.db.pool)
        .await
        .unwrap()
    }

    async fn issued_events(&self) -> Vec<EventEnvelope> {
        let payloads: Vec<Value> = sqlx::query_scalar(
            "SELECT payload FROM certificates.outbox WHERE type = 'certificate.issued' \
             ORDER BY created_at",
        )
        .fetch_all(&self.db.pool)
        .await
        .unwrap();
        payloads
            .into_iter()
            .map(|p| serde_json::from_value(p).unwrap())
            .collect()
    }
}

#[tokio::test]
async fn completing_a_course_without_exam_issues_exactly_one_certificate() {
    let ctx = setup().await;
    let user = ctx.learner("Oʻgʻiloy Gʻulomova").await;
    let course = ctx.course("sertifikat-a").await;
    ctx.complete(user, course).await;

    let event = lesson_completed(user, course, true);
    ctx.issue.handle(&event).await.unwrap();
    // Replay of the same event, and a second completion event for the same course.
    ctx.issue.handle(&event).await.unwrap();
    ctx.issue
        .handle(&lesson_completed(user, course, true))
        .await
        .unwrap();

    let issued = ctx.certificates_of(user).await;
    assert_eq!(issued.len(), 1);
    let (id, course_id, code, holder) = &issued[0];
    assert_eq!(*course_id, course);
    assert_eq!(holder, "Oʻgʻiloy Gʻulomova");
    assert_eq!(
        certificates::domain::normalize_code(code).as_deref(),
        Some(code.as_str())
    );

    let events = ctx.issued_events().await;
    assert_eq!(events.len(), 1, "certificate.issued is emitted once");
    let data: CertificateIssued = events[0].decode().unwrap();
    assert_eq!(data.certificate_id, *id);
    assert_eq!(data.user_id, user);
    assert_eq!(&data.code, code);
    assert_eq!(ctx.certificates.count(user).await.unwrap(), 1);
}

#[tokio::test]
async fn a_course_with_an_exam_needs_both_completion_and_a_pass_in_either_order() {
    let ctx = setup().await;
    let course = ctx.course("sertifikat-b").await;
    let exam = assessment::testing::insert_exam(&ctx.db.pool, course, 3, 60, None, 600)
        .await
        .id;

    // Completion first, exam later.
    let first = ctx.learner("Birinchi").await;
    ctx.complete(first, course).await;
    ctx.issue
        .handle(&lesson_completed(first, course, true))
        .await
        .unwrap();
    assert!(
        ctx.certificates_of(first).await.is_empty(),
        "exam not passed"
    );
    let attempt = ctx.pass_exam(first, exam).await;
    ctx.issue
        .handle(&exam_passed(first, course, exam, attempt))
        .await
        .unwrap();
    assert_eq!(ctx.certificates_of(first).await.len(), 1);

    // Exam first, completion later.
    let second = ctx.learner("Ikkinchi").await;
    let attempt = ctx.pass_exam(second, exam).await;
    let passed = exam_passed(second, course, exam, attempt);
    ctx.issue.handle(&passed).await.unwrap();
    assert!(
        ctx.certificates_of(second).await.is_empty(),
        "course not completed"
    );
    ctx.complete(second, course).await;
    ctx.issue
        .handle(&lesson_completed(second, course, true))
        .await
        .unwrap();
    assert_eq!(ctx.certificates_of(second).await.len(), 1);
    // The earlier exam.passed was not claimed while ineligible; replaying it changes nothing.
    ctx.issue.handle(&passed).await.unwrap();
    assert_eq!(ctx.certificates_of(second).await.len(), 1);
    assert_eq!(ctx.issued_events().await.len(), 2);
}

#[tokio::test]
async fn no_certificate_without_completion_or_for_courses_without_one() {
    let ctx = setup().await;
    let user = ctx.learner("Uchinchi").await;

    // The event does not say the course is complete.
    let course = ctx.course("sertifikat-c").await;
    ctx.complete(user, course).await;
    ctx.issue
        .handle(&lesson_completed(user, course, false))
        .await
        .unwrap();
    assert!(ctx.certificates_of(user).await.is_empty());

    // The event says so, but learning does not agree (stale or forged event).
    let other = ctx.course("sertifikat-d").await;
    ctx.issue
        .handle(&lesson_completed(user, other, true))
        .await
        .unwrap();
    assert!(ctx.certificates_of(user).await.is_empty());

    // The course has no certificate.
    let plain = ctx.course("sertifikatsiz").await;
    sqlx::query("UPDATE catalog.courses SET has_certificate = false WHERE id = $1")
        .bind(plain)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    ctx.complete(user, plain).await;
    ctx.issue
        .handle(&lesson_completed(user, plain, true))
        .await
        .unwrap();
    assert!(ctx.certificates_of(user).await.is_empty());

    // Unknown course: ignored, not retried forever.
    ctx.issue
        .handle(&lesson_completed(user, Uuid::now_v7(), true))
        .await
        .unwrap();

    // Other event types are ignored.
    ctx.issue
        .handle(&envelope("user.registered", json!({"userId": user})))
        .await
        .unwrap();
    assert!(ctx.issued_events().await.is_empty());
}

#[tokio::test]
async fn a_missing_profile_fails_so_the_relay_retries() {
    let ctx = setup().await;
    let course = ctx.course("sertifikat-e").await;
    let ghost = Uuid::now_v7();
    ctx.complete(ghost, course).await;
    let event = lesson_completed(ghost, course, true);
    assert!(ctx.issue.handle(&event).await.is_err());
    // Not claimed: once the profile exists, the retry issues.
    sqlx::query("INSERT INTO accounts.profiles (id, display_name) VALUES ($1, 'Kech')")
        .bind(ghost)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    ctx.issue.handle(&event).await.unwrap();
    assert_eq!(ctx.certificates_of(ghost).await.len(), 1);
}

async fn issue_one(ctx: &Ctx, name: &str, slug: &str) -> (Uuid, Uuid, String) {
    let user = ctx.learner(name).await;
    let course = ctx.course(slug).await;
    ctx.complete(user, course).await;
    ctx.issue
        .handle(&lesson_completed(user, course, true))
        .await
        .unwrap();
    let (id, _, code, _) = ctx.certificates_of(user).await.remove(0);
    (user, id, code)
}

#[tokio::test]
async fn the_pdf_is_rendered_once_and_offered_for_download() {
    let ctx = setup().await;
    let (user, id, code) = issue_one(&ctx, "Toʻrtinchi", "sertifikat-f").await;

    // Before rendering: listed without a download link.
    let token = ctx.issuer.token(user, &[]);
    let list = ctx
        .client
        .get("/api/v1/me/certificates", Some(&token))
        .await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json[0]["pdfUrl"], Value::Null);

    let event = ctx.issued_events().await.remove(0);
    ctx.pdf.handle(&event).await.unwrap();
    let key = format!("certificates/{id}.pdf");
    let pdf = ctx.store.get(&key).expect("PDF stored");
    assert!(pdf.starts_with(b"%PDF-"));
    // Replays do not render again.
    assert!(!ctx.pdf.render_one(id).await.unwrap());
    assert_eq!(ctx.pdf.render_missing(10).await.unwrap(), 0);

    let list = ctx
        .client
        .get("/api/v1/me/certificates", Some(&token))
        .await;
    assert_eq!(list.status, StatusCode::OK);
    let items = list.json.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(id));
    assert_eq!(items[0]["code"], json!(code));
    assert_eq!(items[0]["courseSlug"], "sertifikat-f");
    assert_eq!(items[0]["courseTitle"], "[KURS] sertifikat-f");
    assert_eq!(items[0]["pdfUrl"], json!(format!("memory://{key}")));
    assert_eq!(items[0]["verifyUrl"], json!(format!("{WEB}/verify/{code}")));
    assert!(items[0]["issuedAt"].as_str().unwrap().ends_with('Z'));

    // Other users see none of it; the list needs a token.
    let stranger = ctx.issuer.token(Uuid::now_v7(), &[]);
    let other = ctx
        .client
        .get("/api/v1/me/certificates", Some(&stranger))
        .await;
    assert_eq!(other.json, json!([]));
    let anonymous = ctx.client.get("/api/v1/me/certificates", None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

/// The PDF is worded in the language the learner had chosen when the certificate was issued, and
/// stays so when the learner switches later (D-205).
#[tokio::test]
async fn the_certificate_keeps_the_language_it_was_issued_in() {
    let ctx = setup().await;
    let speak = |user: Uuid, locale: &'static str| {
        let pool = ctx.db.pool.clone();
        async move {
            sqlx::query("UPDATE accounts.profiles SET locale = $2 WHERE id = $1")
                .bind(user)
                .bind(locale)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    let user = ctx.learner("Ёлкина Эльвира").await;
    speak(user, "ru").await;
    let course = ctx.course("sertifikat-ru").await;
    // The title is printed in the learner's language when a reviewed translation exists
    // (catalog D-211); a draft is not used.
    for (locale, status, title) in [
        ("ru", "reviewed", "[КУРС] сертификат"),
        ("en", "draft", "[COURSE] draft"),
    ] {
        sqlx::query(
            "INSERT INTO catalog.course_translations (course_id, locale, status, title)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(course)
        .bind(locale)
        .bind(status)
        .bind(title)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    }
    ctx.complete(user, course).await;
    ctx.issue
        .handle(&lesson_completed(user, course, true))
        .await
        .unwrap();
    speak(user, "en").await;

    let (id, _, _, holder) = ctx.certificates_of(user).await.remove(0);
    assert_eq!(holder, "Ёлкина Эльвира");
    let issued_in: String =
        sqlx::query_scalar("SELECT locale FROM certificates.certificates WHERE id = $1")
            .bind(id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(issued_in, "ru");
    let title: String =
        sqlx::query_scalar("SELECT course_title FROM certificates.certificates WHERE id = $1")
            .bind(id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(title, "[КУРС] сертификат");

    // An English learner of the same course: the draft is not used, the Uzbek title is.
    let other = ctx.learner("Jane").await;
    speak(other, "en").await;
    ctx.complete(other, course).await;
    ctx.issue
        .handle(&lesson_completed(other, course, true))
        .await
        .unwrap();
    let (other_id, ..) = ctx.certificates_of(other).await.remove(0);
    let title: String =
        sqlx::query_scalar("SELECT course_title FROM certificates.certificates WHERE id = $1")
            .bind(other_id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(title, "[KURS] sertifikat-ru");
    assert!(ctx.pdf.render_one(id).await.unwrap());
    let pdf = ctx.store.get(&format!("certificates/{id}.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn a_storage_outage_is_caught_up_by_the_backfill() {
    let ctx = setup().await;
    let (_, id, _) = issue_one(&ctx, "Beshinchi", "sertifikat-g").await;
    ctx.store.set_failing(true);
    let event = ctx.issued_events().await.remove(0);
    assert!(ctx.pdf.handle(&event).await.is_err());
    assert!(ctx.pdf.render_missing(10).await.is_err());

    ctx.store.set_failing(false);
    assert_eq!(ctx.pdf.render_missing(10).await.unwrap(), 1);
    assert!(ctx.store.get(&format!("certificates/{id}.pdf")).is_some());
    assert_eq!(ctx.pdf.render_missing(10).await.unwrap(), 0);
}

#[tokio::test]
async fn verification_is_public_case_insensitive_and_shows_revocation() {
    let ctx = setup().await;
    let (user, id, code) = issue_one(&ctx, "Oltinchi", "sertifikat-h").await;

    let ok = ctx
        .client
        .get(
            &format!("/api/v1/certificates/verify/{}", code.to_lowercase()),
            None,
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.json["code"], json!(code));
    assert_eq!(ok.json["holderName"], "Oltinchi");
    assert_eq!(ok.json["courseTitle"], "[KURS] sertifikat-h");
    assert_eq!(ok.json["valid"], true);

    for missing in ["KS-0000-0000-0000", "not-a-code", "KS-AAAA-AAAA-AAAI"] {
        let r = ctx
            .client
            .get(&format!("/api/v1/certificates/verify/{missing}"), None)
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{missing}");
        assert_eq!(r.json["code"], "not-found");
    }

    sqlx::query(
        "UPDATE certificates.certificates SET revoked_at = now(), revoked_reason = 'test' \
         WHERE id = $1",
    )
    .bind(id)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let revoked = ctx
        .client
        .get(&format!("/api/v1/certificates/verify/{code}"), None)
        .await;
    assert_eq!(revoked.status, StatusCode::OK);
    assert_eq!(revoked.json["valid"], false);
    assert_eq!(ctx.certificates.count(user).await.unwrap(), 0);
    let token = ctx.issuer.token(user, &[]);
    let list = ctx
        .client
        .get("/api/v1/me/certificates", Some(&token))
        .await;
    assert_eq!(list.json, json!([]));
    // A revoked certificate gets no PDF.
    assert!(!ctx.pdf.render_one(id).await.unwrap());
}

/// S3 store against MinIO: upload, then download through the signed link. Uses
/// `KUBESEC_TEST_S3_*` when set, else starts a MinIO container.
#[tokio::test]
async fn s3_store_uploads_and_signs_download_links() {
    use platform::config::S3Config;
    use testcontainers::core::{ContainerPort, WaitFor};
    use testcontainers::runners::AsyncRunner as _;
    use testcontainers::{GenericImage, ImageExt as _};

    let password = Uuid::new_v4().simple().to_string();
    let mut _container = None;
    let config = if let Ok(endpoint) = std::env::var("KUBESEC_TEST_S3_ENDPOINT") {
        S3Config {
            public_endpoint: endpoint.clone(),
            endpoint,
            bucket: std::env::var("KUBESEC_TEST_S3_BUCKET").unwrap(),
            region: "us-east-1".to_owned(),
            access_key: std::env::var("KUBESEC_TEST_S3_ACCESS_KEY").unwrap(),
            secret_key: std::env::var("KUBESEC_TEST_S3_SECRET_KEY").unwrap().into(),
        }
    } else {
        let container =
            GenericImage::new("docker.io/bitnamilegacy/minio", "2025.7.23-debian-12-r5")
                .with_exposed_port(ContainerPort::Tcp(9000))
                // The image logs to stderr: "** Starting MinIO setup **" (a temporary server that
                // creates the bucket), then "** Starting MinIO **". Wait for the second line, or
                // the restart can reset a connection of this test; the upload below retries until
                // the final server listens.
                .with_wait_for(WaitFor::message_on_stderr("** Starting MinIO **"))
                .with_env_var("MINIO_ROOT_USER", "kubesec-test")
                .with_env_var("MINIO_ROOT_PASSWORD", &password)
                .with_env_var("MINIO_DEFAULT_BUCKETS", "kubesec-test")
                .start()
                .await
                .expect("start MinIO");
        let host = container.get_host().await.unwrap();
        let port = container.get_host_port_ipv4(9000).await.unwrap();
        _container = Some(container);
        let endpoint = format!("http://{host}:{port}");
        S3Config {
            public_endpoint: endpoint.clone(),
            endpoint,
            bucket: "kubesec-test".to_owned(),
            region: "us-east-1".to_owned(),
            access_key: "kubesec-test".to_owned(),
            secret_key: password.clone().into(),
        }
    };
    let store = S3PdfStore::new(&config).unwrap();
    let key = format!("certificates/{}.pdf", Uuid::now_v7());
    let pdf = b"%PDF-1.7 test".to_vec();

    // Up to three minutes: the image's setup is slow on rootless Podman.
    let mut last = None;
    for _ in 0..360 {
        match store.put(&key, pdf.clone()).await {
            Ok(()) => {
                last = None;
                break;
            }
            Err(error) => {
                last = Some(error);
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
        }
    }
    assert!(last.is_none(), "upload failed: {last:?}");

    let url = store.download_url(&key).await.unwrap();
    assert!(url.contains("X-Amz-Signature="), "{url}");
    let response = reqwest::get(&url).await.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(
        response.headers()["content-type"].to_str().unwrap(),
        "application/pdf"
    );
    assert_eq!(response.bytes().await.unwrap().to_vec(), pdf);

    // A tampered link is refused.
    let tampered = url.replace(&key, &format!("{key}x"));
    let refused = reqwest::get(&tampered).await.unwrap();
    assert_eq!(refused.status(), reqwest::StatusCode::FORBIDDEN);
}
