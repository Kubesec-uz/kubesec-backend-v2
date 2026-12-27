//! Lessons and docs (step 21): the blocks that are accepted and refused, who reaches which
//! route, the draft → submitted → published flow with its conflicts, the docs tree with its
//! addresses and redirects, the search and its limit, and the audit trail. The admin and teacher
//! routes and the catalog's docs routes run together, over real PostgreSQL and Redis.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use catalog::app::content::ContentRefs;
use catalog::domain::LessonKind;
use catalog::testing::{CreatedCourse, NewCourse, NewLesson, insert_course};
use live::fake::FakeLiveProvider;
use platform::i18n::Locale;
use platform::objects::{MemoryObjectStore, ObjectStore};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, redis, test_db};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, admin_state};

const LAB: &str = "netpol-default-deny";

/// One lab and one recording exist.
struct Links {
    lecture: Uuid,
}

#[async_trait::async_trait]
impl ContentRefs for Links {
    async fn lab_titles(
        &self,
        ids: &[String],
        _locale: Locale,
    ) -> anyhow::Result<HashMap<String, String>> {
        Ok(ids
            .iter()
            .filter(|id| id.as_str() == LAB)
            .map(|id| (id.clone(), "[LAB]".to_owned()))
            .collect())
    }

    async fn recordings(&self, ids: &[Uuid]) -> anyhow::Result<HashMap<Uuid, String>> {
        Ok(ids
            .iter()
            .filter(|id| **id == self.lecture)
            .map(|id| (*id, "https://video.example/embed/1".to_owned()))
            .collect())
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    admin: Uuid,
    teacher: Uuid,
    course: CreatedCourse,
    lecture: Uuid,
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &learning::MIGRATOR,
        &assessment::MIGRATOR,
        &billing::MIGRATOR,
        &certificates::MIGRATOR,
        &community::MIGRATOR,
        &classroom::MIGRATOR,
        &live::MIGRATOR,
        &labs::MIGRATOR,
        &admin::MIGRATOR,
    ])
    .await;
    let redis = redis().await;
    let prefix = format!("t{}", Uuid::new_v4().simple());
    let store = Arc::new(MemoryObjectStore::new());
    let pages = catalog::Pages::new(
        db.pool.clone(),
        redis.clone(),
        prefix.clone(),
        Some(store as Arc<dyn ObjectStore>),
    );
    let lecture = Uuid::now_v7();
    let uploads = admin::UploadLimit::new(redis.clone(), prefix.clone());
    let content = catalog::Content::new(db.pool.clone(), redis, prefix)
        .with_refs(Arc::new(Links { lecture }))
        .with_video_hosts(vec!["player.example".to_owned()]);
    let state = admin_state(&db.pool, None, None, FakeLiveProvider::all(), None)
        .with_pages(Arc::new(pages))
        .with_upload_limit(uploads)
        .with_content(Arc::new(content.clone()), Arc::new(content.clone()));
    let issuer = TestIssuer::default();
    let (admin_routes, _) = admin::router().with_state(state).split_for_parts();
    let (docs_routes, _) = catalog::docs_router().with_state(content).split_for_parts();
    let router = admin_routes
        .merge(docs_routes)
        .layer(platform::auth::layer(issuer.authenticator()));
    let mut course = NewCourse::sample("kurs");
    course.modules = vec![vec![
        NewLesson::new("matn", LessonKind::Text),
        NewLesson::new("test", LessonKind::Quiz),
    ]];
    let course = insert_course(&db.pool, &course).await;
    let ctx = Ctx {
        db,
        issuer,
        client: TestClient::new(router),
        admin: Uuid::now_v7(),
        teacher: Uuid::now_v7(),
        course,
        lecture,
    };
    let assigned = ctx
        .admin(
            Method::PUT,
            &format!("/api/v1/admin/courses/{}/teachers", ctx.course.id),
            Some(json!({ "userIds": [ctx.teacher] })),
        )
        .await;
    assert_eq!(assigned.status, StatusCode::OK, "{}", assigned.json);
    ctx
}

impl Ctx {
    async fn call(
        &self,
        user: Uuid,
        roles: &[&str],
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        let token = self.issuer.token(user, roles);
        self.client.json(method, uri, Some(&token), body).await
    }

    async fn admin(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.call(self.admin, &[ADMIN_ROLE], method, uri, body)
            .await
    }

    async fn teach(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.call(self.teacher, &["teacher"], method, uri, body)
            .await
    }

    fn lesson(&self) -> Uuid {
        self.course.lesson_ids[0]
    }

    fn admin_lesson(&self, locale: &str) -> String {
        format!("/api/v1/admin/content/lessons/{}/{locale}", self.lesson())
    }

    fn teach_lesson(&self, locale: &str) -> String {
        format!("/api/v1/teach/content/lessons/{}/{locale}", self.lesson())
    }

    async fn audit(&self) -> Vec<(String, String, Value)> {
        sqlx::query_as("SELECT action, target, details FROM admin.audit_log ORDER BY id")
            .fetch_all(&self.db.pool)
            .await
            .unwrap()
    }

    async fn upload(&self, uri: &str, user: Uuid, roles: &[&str]) -> TestResponse {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        bytes.extend(10_u32.to_be_bytes());
        bytes.extend(10_u32.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0]);
        let request = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", self.issuer.token(user, roles)),
            )
            .header(header::CONTENT_TYPE, "image/png");
        self.client
            .send(request.body(Body::from(bytes)).unwrap())
            .await
    }

    /// A docs section with an Uzbek name at the top level (or in `parent`).
    async fn section(&self, parent: Option<Uuid>, slug: &str) -> Uuid {
        let made = self
            .admin(
                Method::POST,
                "/api/v1/admin/content/docs/nodes",
                Some(json!({ "parentId": parent, "kind": "section" })),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        let id: Uuid = serde_json::from_value(made.json["id"].clone()).unwrap();
        let named = self
            .admin(
                Method::PUT,
                &format!("/api/v1/admin/content/docs/nodes/{id}/names/uz"),
                Some(json!({ "title": format!("[BOLIM {slug}]"), "slug": slug })),
            )
            .await;
        assert_eq!(named.status, StatusCode::NO_CONTENT, "{}", named.json);
        id
    }

    /// A docs page in `parent` with a published Uzbek text.
    async fn page(&self, parent: Option<Uuid>, slug: &str, words: &str) -> Uuid {
        let made = self
            .admin(
                Method::POST,
                "/api/v1/admin/content/docs/nodes",
                Some(json!({ "parentId": parent, "kind": "page" })),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        let id: Uuid = serde_json::from_value(made.json["id"].clone()).unwrap();
        let uri = format!("/api/v1/admin/content/docs/{id}/uz");
        let saved = self
            .admin(
                Method::PUT,
                &format!("{uri}/draft"),
                Some(json!({ "title": format!("[SAHIFA {slug}]"), "slug": slug, "blocks": [para(words)] })),
            )
            .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
        let published = self
            .admin(Method::POST, &format!("{uri}/publish"), None)
            .await;
        assert_eq!(published.status, StatusCode::OK, "{}", published.json);
        id
    }

    async fn read(&self, language: &str, uri: &str) -> TestResponse {
        self.client.in_language(language).get(uri, None).await
    }
}

fn para(text: &str) -> Value {
    json!({"type": "richText", "nodes": [{"kind": "p", "content": [text]}]})
}

fn draft(blocks: Value) -> Value {
    json!({ "title": "[SARLAVHA]", "summary": "[XULOSA]", "blocks": blocks })
}

fn field_of(response: &TestResponse) -> String {
    assert_eq!(
        response.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        response.json
    );
    response.json["errors"][0]["field"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn every_block_type_is_accepted_and_bad_forms_are_refused_with_a_pointer() {
    let ctx = setup().await;
    let media = ctx
        .upload("/api/v1/admin/media", ctx.admin, &[ADMIN_ROLE])
        .await;
    assert_eq!(media.status, StatusCode::CREATED, "{}", media.json);
    let media = media.json["id"].clone();
    let quiz = ctx.course.lesson_ids[1];
    let code = "apiVersion: v1\nkind: Pod\n\n  indented: <b>x</b>\n";
    let blocks = json!([
        {"type": "heading", "level": 2, "text": "Tarmoq", "id": "tarmoq"},
        {"type": "heading", "level": 3, "text": "Second one"},
        {"type": "richText", "nodes": [
            {"kind": "p", "content": ["<script>alert(1)</script> ", {"text": "bold", "bold": true},
                {"text": "kubectl", "code": true}, {"text": "docs", "href": "https://kubernetes.io/docs/"}]},
            {"kind": "ul", "items": [["a"], ["b"]]},
            {"kind": "ol", "items": [["c"]]}]},
        {"type": "code", "language": "yaml", "filename": "pod.yaml", "text": code},
        {"type": "terminal", "prompt": "$", "lines": [
            {"kind": "command", "text": "kubectl get pods \\\n  -A"},
            {"kind": "output", "text": "NAME   READY\nweb    1/1"}]},
        {"type": "callout", "variant": "warning", "title": "Diqqat", "nodes": [{"kind": "p", "content": ["x"]}]},
        {"type": "callout", "variant": "security", "nodes": [{"kind": "p", "content": ["y"]}]},
        {"type": "callout", "variant": "note", "nodes": [{"kind": "p", "content": ["z"]}]},
        {"type": "table", "caption": "Jadval", "header": [["a"], ["b"]], "rows": [[["1"], [{"text": "2", "code": true}]]]},
        {"type": "image", "mediaId": media, "alt": "rasm", "caption": "izoh"},
        {"type": "tabs", "tabs": [
            {"label": "Linux", "blocks": [{"type": "code", "language": "bash", "text": "ls\n"}]},
            {"label": "macOS", "blocks": [para("m")]}]},
        {"type": "quiz", "lessonId": quiz},
        {"type": "labLink", "templateId": LAB, "label": "Boshlash"},
        {"type": "visual", "visualId": Uuid::now_v7()},
        {"type": "video", "lectureId": ctx.lecture},
        {"type": "video", "url": "https://player.example/v/1"},
    ]);
    let saved = ctx
        .admin(
            Method::PUT,
            &format!("{}/draft", ctx.admin_lesson("uz")),
            Some(draft(blocks)),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    let stored = &saved.json["blocks"];
    assert_eq!(stored.as_array().unwrap().len(), 16);
    // Code and terminal text keep their newlines and their angle brackets, as text.
    assert_eq!(stored[3]["text"], code);
    assert_eq!(stored[4]["lines"][0]["text"], "kubectl get pods \\\n  -A");
    assert_eq!(stored[4]["lines"][1]["text"], "NAME   READY\nweb    1/1");
    assert_eq!(
        stored[2]["nodes"][0]["content"][0],
        "<script>alert(1)</script> "
    );
    // A heading without an id gets one from its text.
    assert_eq!(stored[0]["id"], "tarmoq");
    assert_eq!(stored[1]["id"], "second-one");
    assert!(stored[9]["mediaUrl"].as_str().unwrap().contains("/media/"));

    // The Markdown of every block reads back as the same blocks.
    let export = ctx
        .admin(
            Method::GET,
            &format!("{}/export", ctx.admin_lesson("uz")),
            None,
        )
        .await;
    assert_eq!(export.status, StatusCode::OK);
    let source = String::from_utf8(export.body.clone()).unwrap();
    assert!(source.starts_with("---\n"), "{source}");
    let imported = ctx
        .admin(
            Method::POST,
            &format!("{}/import", ctx.admin_lesson("uz")),
            Some(json!({ "source": source })),
        )
        .await;
    assert_eq!(imported.status, StatusCode::OK, "{}", imported.json);
    assert_eq!(&imported.json["blocks"], stored);
    assert_eq!(imported.json["state"], "draft");

    let host = "https://evil.example/v/1";
    let bad: Vec<(Value, &str)> = vec![
        (
            json!([{"type": "richText", "nodes": [{"kind": "p", "content": [{"text": "x", "href": "javascript:alert(1)"}]}]}]),
            "/blocks/0/nodes/0/content/0/href",
        ),
        (
            json!([{"type": "html", "html": "<b>x</b>"}]),
            "/blocks/0/type",
        ),
        (
            json!([{"type": "code", "language": "yaml", "text": "a", "html": "x"}]),
            "/blocks/0/html",
        ),
        (
            json!([para("ok"), {"type": "code", "language": "brainfuck", "text": "+"}]),
            "/blocks/1/language",
        ),
        (
            json!([{"type": "table", "header": [["a"], ["b"]], "rows": [[["1"], ["2"]], [["only"]]]}]),
            "/blocks/0/rows/1",
        ),
        (
            json!([{"type": "tabs", "tabs": [{"label": "a", "blocks": [para("x")]}, {"label": "b", "blocks": [
                {"type": "tabs", "tabs": [{"label": "c", "blocks": []}, {"label": "d", "blocks": []}]}]}]}]),
            "/blocks/0/tabs/1/blocks/0/type",
        ),
        (
            json!([{"type": "video", "lectureId": ctx.lecture, "url": "https://player.example/v/1"}]),
            "/blocks/0",
        ),
        (json!([{"type": "video"}]), "/blocks/0"),
        (json!([{"type": "video", "url": host}]), "/blocks/0/url"),
        (
            json!([{"type": "heading", "level": 2, "text": "a", "id": "x"}, {"type": "heading", "level": 2, "text": "b", "id": "x"}]),
            "/blocks/1/id",
        ),
        (
            json!([{"type": "callout", "variant": "danger", "nodes": []}]),
            "/blocks/0/variant",
        ),
        (
            json!([{"type": "hero", "title": "only pages have a hero"}]),
            "/blocks/0/type",
        ),
    ];
    for (blocks, pointer) in bad {
        let refused = ctx
            .admin(
                Method::PUT,
                &format!("{}/draft", ctx.admin_lesson("uz")),
                Some(draft(blocks.clone())),
            )
            .await;
        assert_eq!(field_of(&refused), pointer, "{blocks}");
    }
    let unknown = ctx
        .admin(
            Method::PUT,
            &format!("{}/draft", ctx.admin_lesson("uz")),
            Some(json!({ "title": "t", "blocks": [], "html": "<p>" })),
        )
        .await;
    assert!(unknown.status.is_client_error());

    // What a block points at is checked when the text goes to review or is published: the
    // visual lesson does not exist.
    let submit = ctx
        .admin(
            Method::POST,
            &format!("{}/submit", ctx.admin_lesson("uz")),
            None,
        )
        .await;
    assert_eq!(field_of(&submit), "/blocks/13/visualId");
    let publish = ctx
        .admin(
            Method::POST,
            &format!("{}/publish", ctx.admin_lesson("uz")),
            None,
        )
        .await;
    assert_eq!(field_of(&publish), "/blocks/13/visualId");
}

#[tokio::test]
async fn each_role_reaches_only_its_routes() {
    let ctx = setup().await;
    let other_teacher = Uuid::now_v7();
    let rev = Uuid::now_v7();
    let admin_lesson = ctx.admin_lesson("uz");
    let teach_lesson = ctx.teach_lesson("uz");
    let node = Uuid::now_v7();
    let admin_routes: Vec<(Method, String)> = vec![
        (
            Method::GET,
            format!("/api/v1/admin/content/lessons/{}", ctx.lesson()),
        ),
        (
            Method::PATCH,
            format!("/api/v1/admin/content/lessons/{}/meta", ctx.lesson()),
        ),
        (Method::GET, admin_lesson.clone()),
        (Method::PUT, format!("{admin_lesson}/draft")),
        (Method::DELETE, format!("{admin_lesson}/draft")),
        (Method::POST, format!("{admin_lesson}/submit")),
        (Method::POST, format!("{admin_lesson}/return")),
        (Method::POST, format!("{admin_lesson}/publish")),
        (Method::GET, format!("{admin_lesson}/revisions/{rev}")),
        (
            Method::POST,
            format!("{admin_lesson}/revisions/{rev}/restore"),
        ),
        (Method::GET, format!("{admin_lesson}/export")),
        (Method::POST, format!("{admin_lesson}/import")),
        (Method::GET, "/api/v1/admin/content/review".to_owned()),
        (
            Method::GET,
            format!("/api/v1/admin/courses/{}/teachers", ctx.course.id),
        ),
        (
            Method::PUT,
            format!("/api/v1/admin/courses/{}/teachers", ctx.course.id),
        ),
        (Method::GET, "/api/v1/admin/content/docs".to_owned()),
        (Method::POST, "/api/v1/admin/content/docs/nodes".to_owned()),
        (
            Method::PATCH,
            format!("/api/v1/admin/content/docs/nodes/{node}"),
        ),
        (
            Method::DELETE,
            format!("/api/v1/admin/content/docs/nodes/{node}"),
        ),
        (
            Method::PUT,
            format!("/api/v1/admin/content/docs/nodes/{node}/names/uz"),
        ),
        (Method::GET, format!("/api/v1/admin/content/docs/{node}/uz")),
        (
            Method::PUT,
            format!("/api/v1/admin/content/docs/{node}/uz/draft"),
        ),
        (
            Method::POST,
            format!("/api/v1/admin/content/docs/{node}/uz/publish"),
        ),
    ];
    let teacher_lesson_routes: Vec<(Method, String)> = vec![
        (
            Method::GET,
            format!("/api/v1/teach/content/lessons/{}", ctx.lesson()),
        ),
        (
            Method::PATCH,
            format!("/api/v1/teach/content/lessons/{}/meta", ctx.lesson()),
        ),
        (Method::GET, teach_lesson.clone()),
        (Method::PUT, format!("{teach_lesson}/draft")),
        (Method::DELETE, format!("{teach_lesson}/draft")),
        (Method::POST, format!("{teach_lesson}/submit")),
        (Method::GET, format!("{teach_lesson}/revisions/{rev}")),
        (
            Method::POST,
            format!("{teach_lesson}/revisions/{rev}/restore"),
        ),
        (Method::GET, format!("{teach_lesson}/export")),
        (Method::POST, format!("{teach_lesson}/import")),
        (
            Method::POST,
            format!("/api/v1/teach/content/courses/{}/lessons", ctx.course.id),
        ),
    ];
    let mut teacher_routes = teacher_lesson_routes.clone();
    teacher_routes.push((Method::GET, "/api/v1/teach/content".to_owned()));
    teacher_routes.push((Method::POST, "/api/v1/teach/media".to_owned()));

    let outsiders: [(&str, &[&str]); 4] = [
        ("learner", &[]),
        ("teacher", &["teacher"]),
        ("moderator", &["moderator"]),
        ("content-editor", &["content-editor"]),
    ];
    for (method, uri) in &admin_routes {
        let anonymous = ctx.client.json(method.clone(), uri, None, None).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        for (who, roles) in outsiders {
            let user = if who == "teacher" {
                ctx.teacher
            } else {
                Uuid::now_v7()
            };
            let refused = ctx.call(user, roles, method.clone(), uri, None).await;
            assert_eq!(
                refused.status,
                StatusCode::FORBIDDEN,
                "{who} {method} {uri}"
            );
        }
    }
    for (method, uri) in &teacher_routes {
        let anonymous = ctx.client.json(method.clone(), uri, None, None).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let refused: [(&str, &[&str]); 4] = [
            ("learner", &[]),
            ("moderator", &["moderator"]),
            ("content-editor", &["content-editor"]),
            ("administrator", &[ADMIN_ROLE]),
        ];
        for (who, roles) in refused {
            let response = ctx
                .call(Uuid::now_v7(), roles, method.clone(), uri, None)
                .await;
            assert_eq!(
                response.status,
                StatusCode::FORBIDDEN,
                "{who} {method} {uri}"
            );
        }
    }
    // A teacher of another course learns nothing about the lesson: 404, as if it did not exist.
    for (method, uri) in &teacher_lesson_routes {
        let body = Some(json!({
            "title": "t", "blocks": [], "source": "x", "moduleId": ctx.course.module_ids[0],
            "kind": "text",
        }));
        let body = match uri {
            uri if uri.ends_with("/draft") && *method == Method::PUT => {
                Some(json!({ "title": "t", "blocks": [] }))
            }
            uri if uri.ends_with("/import") => Some(json!({ "source": "x" })),
            uri if uri.ends_with("/lessons") => {
                Some(json!({ "moduleId": ctx.course.module_ids[0], "kind": "text", "title": "t" }))
            }
            uri if uri.ends_with("/meta") => Some(json!({})),
            _ => body.filter(|_| false),
        };
        let hidden = ctx
            .call(other_teacher, &["teacher"], method.clone(), uri, body)
            .await;
        assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    // The teacher of the course reaches them, and has no route to publish or return.
    let detail = ctx.teach(Method::GET, &teach_lesson, None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.json);
    assert_eq!(detail.json["published"]["number"], 1);
    for verb in ["publish", "return"] {
        let none = ctx
            .teach(Method::POST, &format!("{teach_lesson}/{verb}"), None)
            .await;
        assert!(
            matches!(
                none.status,
                StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
            ),
            "{verb}: {}",
            none.status
        );
    }
    let mine = ctx.teach(Method::GET, "/api/v1/teach/content", None).await;
    assert_eq!(mine.status, StatusCode::OK);
    assert_eq!(mine.json["courses"][0]["id"], json!(ctx.course.id));
    assert_eq!(
        mine.json["courses"][0]["modules"][0]["lessons"][0]["locales"]["uz"]["state"],
        "published"
    );
    let empty = ctx
        .call(
            other_teacher,
            &["teacher"],
            Method::GET,
            "/api/v1/teach/content",
            None,
        )
        .await;
    assert_eq!(empty.json["courses"], json!([]));
    let image = ctx
        .upload("/api/v1/teach/media", ctx.teacher, &["teacher"])
        .await;
    assert_eq!(image.status, StatusCode::CREATED, "{}", image.json);
    // Nothing was written by the refused calls.
    let actions: Vec<String> = ctx.audit().await.into_iter().map(|e| e.0).collect();
    assert_eq!(actions, ["course.teachers_set", "media.upload"]);
}

#[tokio::test]
async fn uploads_are_limited_per_account_over_every_route_and_session() {
    let ctx = setup().await;
    let (admin, teach) = ("/api/v1/admin/media", "/api/v1/teach/media");
    let both = Uuid::now_v7();
    let limit = admin::UPLOADS_PER_MINUTE;
    for n in 0..limit {
        // Two routes, and a token of its own for each upload.
        let (uri, roles) = if n % 2 == 0 {
            (admin, [ADMIN_ROLE])
        } else {
            (teach, ["teacher"])
        };
        let stored = ctx.upload(uri, both, &roles).await;
        assert_eq!(stored.status, StatusCode::CREATED, "{n}: {}", stored.json);
        // A caller without the role is refused as such, and uses nothing up.
        let refused = ctx.upload(uri, both, &["student"]).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{n}");
    }
    for (uri, role) in [(admin, ADMIN_ROLE), (teach, "teacher")] {
        let over = ctx.upload(uri, both, &[role]).await;
        assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS, "{uri}");
        assert_eq!(over.json["code"], "rate-limited");
        let wait = over.headers[header::RETRY_AFTER].to_str().unwrap();
        assert!((1..=60).contains(&wait.parse::<u64>().unwrap()), "{wait}");
    }
    let other = ctx.upload(teach, ctx.teacher, &["teacher"]).await;
    assert_eq!(other.status, StatusCode::CREATED, "another account");
    let uploads = ctx
        .audit()
        .await
        .into_iter()
        .filter(|e| e.0 == "media.upload");
    assert_eq!(uploads.count(), limit as usize + 1);
}

#[tokio::test]
async fn a_text_goes_from_draft_through_review_to_readers_and_back_from_history() {
    let ctx = setup().await;
    let admin = ctx.admin_lesson("uz");
    let teach = ctx.teach_lesson("uz");
    let save = |title: &str, base: Option<&str>| json!({ "title": title, "blocks": [para("matn")], "baseUpdatedAt": base });

    // The teacher writes; a second save from an old copy is refused.
    let first = ctx
        .teach(
            Method::PUT,
            &format!("{teach}/draft"),
            Some(save("[BIR]", None)),
        )
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.json);
    assert_eq!(first.json["state"], "draft");
    assert_eq!(first.json["number"], Value::Null);
    let stamp = first.json["updatedAt"].as_str().unwrap().to_owned();
    // The administrator's editor was opened before that first save: it names no working copy, and
    // does not silently replace the teacher's.
    for blind in [
        save("[KOʻRMASDAN]", None),
        json!({ "title": "[KOʻRMASDAN]", "blocks": [] }),
    ] {
        let refused = ctx
            .admin(Method::PUT, &format!("{admin}/draft"), Some(blind))
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.json);
        assert_eq!(refused.json["code"], "stale-draft");
    }
    let kept = ctx.admin(Method::GET, &admin, None).await;
    assert_eq!(kept.json["working"]["title"], "[BIR]");
    let second = ctx
        .admin(
            Method::PUT,
            &format!("{admin}/draft"),
            Some(save("[IKKI]", Some(&stamp))),
        )
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.json);
    let stale = ctx
        .teach(
            Method::PUT,
            &format!("{teach}/draft"),
            Some(save("[ESKI]", Some(&stamp))),
        )
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert_eq!(stale.json["code"], "stale-draft");
    let fresh = second.json["updatedAt"].as_str().unwrap().to_owned();
    let third = ctx
        .teach(
            Method::PUT,
            &format!("{teach}/draft"),
            Some(save("[UCH]", Some(&fresh))),
        )
        .await;
    assert_eq!(third.status, StatusCode::OK, "{}", third.json);

    // Submitted: the teacher cannot change, discard or submit it again; an administrator can
    // still correct it.
    let submitted = ctx
        .teach(Method::POST, &format!("{teach}/submit"), None)
        .await;
    assert_eq!(submitted.status, StatusCode::OK, "{}", submitted.json);
    assert_eq!(submitted.json["state"], "submitted");
    assert_eq!(submitted.json["submittedBy"], json!(ctx.teacher));
    for (method, uri, body) in [
        (
            Method::PUT,
            format!("{teach}/draft"),
            Some(save("[YANA]", None)),
        ),
        (Method::DELETE, format!("{teach}/draft"), None),
        (Method::POST, format!("{teach}/submit"), None),
    ] {
        let locked = ctx.teach(method, &uri, body).await;
        assert_eq!(locked.status, StatusCode::CONFLICT, "{uri}");
        assert_eq!(locked.json["code"], "submitted", "{uri}");
    }
    let queue = ctx
        .admin(Method::GET, "/api/v1/admin/content/review", None)
        .await;
    assert_eq!(queue.json.as_array().unwrap().len(), 1);
    assert_eq!(queue.json[0]["id"], json!(ctx.lesson()));
    assert_eq!(queue.json[0]["kind"], "lesson");
    assert_eq!(queue.json[0]["first"], false);
    assert_eq!(queue.json[0]["submittedBy"], json!(ctx.teacher));

    // Returned with a note: a draft again, the teacher sees the note.
    let empty_note = ctx
        .admin(
            Method::POST,
            &format!("{admin}/return"),
            Some(json!({ "note": " " })),
        )
        .await;
    assert_eq!(empty_note.status, StatusCode::UNPROCESSABLE_ENTITY);
    let returned = ctx
        .admin(
            Method::POST,
            &format!("{admin}/return"),
            Some(json!({ "note": "[IZOH]" })),
        )
        .await;
    assert_eq!(returned.status, StatusCode::OK, "{}", returned.json);
    assert_eq!(returned.json["state"], "draft");
    let again = ctx
        .admin(
            Method::POST,
            &format!("{admin}/return"),
            Some(json!({ "note": "[IZOH]" })),
        )
        .await;
    assert_eq!(again.json["code"], "not-submitted");
    let mine = ctx.teach(Method::GET, "/api/v1/teach/content", None).await;
    assert_eq!(mine.json["drafts"][0]["reviewNote"], "[IZOH]");
    assert_eq!(mine.json["drafts"][0]["state"], "draft");

    // Published: number 2 (the migrated text was 1), the old one is history.
    ctx.teach(Method::POST, &format!("{teach}/submit"), None)
        .await;
    let published = ctx
        .admin(Method::POST, &format!("{admin}/publish"), None)
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    assert_eq!(published.json["state"], "published");
    assert_eq!(published.json["number"], 2);
    assert_eq!(published.json["title"], "[UCH]");
    let nothing = ctx
        .admin(Method::POST, &format!("{admin}/publish"), None)
        .await;
    assert_eq!(nothing.json["code"], "no-draft");
    let detail = ctx.admin(Method::GET, &admin, None).await;
    assert_eq!(detail.json["working"], Value::Null);
    assert_eq!(detail.json["published"]["number"], 2);
    let history = detail.json["revisions"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["state"], "superseded");
    let old = history[1]["id"].as_str().unwrap().to_owned();
    let new = history[0]["id"].as_str().unwrap().to_owned();

    // A published revision is final, in the database too.
    let changed = sqlx::query("UPDATE catalog.content_revisions SET title = 'x' WHERE id = $1")
        .bind(Uuid::parse_str(&new).unwrap())
        .execute(&ctx.db.pool)
        .await;
    assert!(changed.is_err());

    // Restore: the teacher only what they wrote (revision 1 came with the migration).
    let foreign = ctx
        .teach(
            Method::POST,
            &format!("{teach}/revisions/{old}/restore"),
            None,
        )
        .await;
    assert_eq!(foreign.status, StatusCode::FORBIDDEN);
    let own = ctx
        .teach(
            Method::POST,
            &format!("{teach}/revisions/{new}/restore"),
            None,
        )
        .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.json);
    let restored = ctx
        .admin(
            Method::POST,
            &format!("{admin}/revisions/{old}/restore"),
            None,
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.json);
    assert_eq!(restored.json["state"], "draft");
    assert!(
        restored.json["title"]
            .as_str()
            .unwrap()
            .starts_with("[DARS]")
    );
    let one = ctx
        .admin(Method::GET, &format!("{admin}/revisions/{old}"), None)
        .await;
    assert_eq!(one.json["number"], 1);
    let discarded = ctx
        .admin(Method::DELETE, &format!("{admin}/draft"), None)
        .await;
    assert_eq!(discarded.status, StatusCode::NO_CONTENT);

    // Shared metadata: the teacher only while nothing is published.
    let meta = json!({
        "level": 2, "lastChecked": "2026-12-23", "relatedLabs": [LAB],
        "sources": [{"title": "[MANBA]", "url": "https://kubernetes.io/docs/"}],
        "toolVersions": [{"tool": "kubectl", "version": "1.36.8"}],
        "prerequisiteLessons": [ctx.course.lesson_ids[1]],
    });
    let uri = format!("/api/v1/teach/content/lessons/{}/meta", ctx.lesson());
    let locked = ctx.teach(Method::PATCH, &uri, Some(meta.clone())).await;
    assert_eq!(locked.status, StatusCode::CONFLICT);
    assert_eq!(locked.json["code"], "lesson-published");
    let uri = format!("/api/v1/admin/content/lessons/{}/meta", ctx.lesson());
    let set = ctx.admin(Method::PATCH, &uri, Some(meta)).await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.json);
    assert_eq!(set.json["level"], 2);
    assert_eq!(set.json["lastChecked"], "2026-12-23");
    assert_eq!(set.json["locales"]["uz"]["publishedNumber"], 2);
    assert_eq!(set.json["locales"]["ru"]["state"], "missing");
    for bad in [
        json!({ "sources": [{"title": "x", "url": "http://plain.example/"}] }),
        json!({ "relatedLabs": ["no-such-lab"] }),
        json!({ "prerequisiteLessons": [Uuid::now_v7()] }),
        json!({ "lastChecked": "yesterday" }),
        json!({ "level": 7 }),
    ] {
        let refused = ctx.admin(Method::PATCH, &uri, Some(bad.clone())).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }

    // The audit log has every write, with who made it and as what.
    let audit = ctx.audit().await;
    let actions: Vec<&str> = audit.iter().map(|e| e.0.as_str()).collect();
    assert_eq!(
        actions,
        [
            "course.teachers_set",
            "content.draft_save",
            "content.draft_save",
            "content.draft_save",
            "content.submit",
            "content.return",
            "content.submit",
            "content.publish",
            "content.restore",
            "content.restore",
            "content.draft_discard",
            "content.meta_update",
        ]
    );
    let target = format!("lesson:{}:uz", ctx.lesson());
    assert!(audit[1..11].iter().all(|e| e.1 == target));
    assert_eq!(audit[1].2["as"], "teacher");
    assert_eq!(audit[2].2["as"], "administrator");
    assert_eq!(audit[7].2["number"], 2);
    assert_eq!(audit[7].2["author"], json!(ctx.teacher));
    let actors: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT actor_id FROM admin.audit_log WHERE action = 'content.submit' ORDER BY id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(actors, [(ctx.teacher,), (ctx.teacher,)]);
}

#[tokio::test]
async fn a_lesson_a_teacher_adds_is_a_draft_until_an_administrator_publishes_it() {
    let ctx = setup().await;
    let uri = format!("/api/v1/teach/content/courses/{}/lessons", ctx.course.id);
    let new = |kind: &str| json!({ "moduleId": ctx.course.module_ids[0], "kind": kind, "title": "Yangi dars" });
    let refused = ctx.teach(Method::POST, &uri, Some(new("video"))).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let foreign = ctx
        .teach(
            Method::POST,
            &uri,
            Some(json!({ "moduleId": Uuid::now_v7(), "kind": "text", "title": "x" })),
        )
        .await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
    let made = ctx.teach(Method::POST, &uri, Some(new("text"))).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    let id = made.json["id"].as_str().unwrap().to_owned();

    let summary = ctx
        .teach(
            Method::GET,
            &format!("/api/v1/teach/content/lessons/{id}"),
            None,
        )
        .await;
    assert_eq!(summary.json["slug"], "yangi-dars");
    assert_eq!(summary.json["locales"]["uz"]["state"], "draft");
    // Nothing is published, so the teacher sets the shared metadata.
    let meta = ctx
        .teach(
            Method::PATCH,
            &format!("/api/v1/teach/content/lessons/{id}/meta"),
            Some(json!({ "durationSeconds": 600 })),
        )
        .await;
    assert_eq!(meta.status, StatusCode::OK, "{}", meta.json);

    // Learners and every other module do not see it; the course editor does.
    let catalog = catalog::PgCatalog::new(ctx.db.pool.clone());
    let outline = catalog::app::CatalogQueries::course_by_id(&catalog, ctx.course.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(outline.lesson_count(), 2);
    let editing = catalog::app::CatalogQueries::course_for_editing(&catalog, ctx.course.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(editing.lesson_count(), 3);
    let lesson = Uuid::parse_str(&id).unwrap();
    assert!(
        !catalog::app::CatalogQueries::lesson_visible(&catalog, lesson)
            .await
            .unwrap()
    );

    // An empty text does not go to review.
    let teach = format!("/api/v1/teach/content/lessons/{id}/uz");
    let empty = ctx
        .teach(Method::POST, &format!("{teach}/submit"), None)
        .await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    // The new lesson has a working copy already: the save names it, as the editor does.
    let made = ctx.teach(Method::GET, &teach, None).await;
    let mut text = draft(json!([para("matn")]));
    text["baseUpdatedAt"] = made.json["working"]["updatedAt"].clone();
    let saved = ctx
        .teach(Method::PUT, &format!("{teach}/draft"), Some(text))
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    ctx.teach(Method::POST, &format!("{teach}/submit"), None)
        .await;
    let queue = ctx
        .admin(Method::GET, "/api/v1/admin/content/review", None)
        .await;
    assert_eq!(queue.json[0]["first"], true);
    let published = ctx
        .admin(
            Method::POST,
            &format!("/api/v1/admin/content/lessons/{id}/uz/publish"),
            None,
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    assert_eq!(published.json["number"], 1);
    let outline = catalog::app::CatalogQueries::course_by_id(&catalog, ctx.course.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(outline.lesson_count(), 3);
    assert!(
        catalog::app::CatalogQueries::lesson_visible(&catalog, lesson)
            .await
            .unwrap()
    );
    let actions: Vec<String> = ctx.audit().await.into_iter().map(|e| e.0).collect();
    assert!(actions.contains(&"content.lesson_create".to_owned()));
}

#[tokio::test]
async fn docs_tree_addresses_follow_moves_and_old_ones_redirect() {
    let ctx = setup().await;
    let security = ctx.section(None, "xavfsizlik").await;
    let network = ctx.section(Some(security), "tarmoq").await;
    let basics = ctx.section(None, "asoslar").await;
    let page = ctx
        .page(Some(network), "network-policy", "tarmoq siyosati")
        .await;
    let other = ctx.page(Some(basics), "kirish", "kirish matni").await;

    // The tree for readers: sections with published pages, in order.
    let tree = ctx.read("uz", "/api/v1/docs").await;
    assert_eq!(tree.status, StatusCode::OK);
    assert_eq!(tree.json[0]["slug"], "xavfsizlik");
    let leaf = &tree.json[0]["children"][0]["children"][0];
    assert_eq!(leaf["path"], "xavfsizlik/tarmoq/network-policy");
    assert_eq!(leaf["kind"], "page");
    assert_eq!(tree.json[1]["items"][0]["slug"], "kirish");

    let path = "/api/v1/docs/page?path=xavfsizlik/tarmoq/network-policy";
    let read = ctx.read("uz", path).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.json);
    assert_eq!(read.json["id"], json!(page));
    assert_eq!(read.json["redirectTo"], Value::Null);
    assert_eq!(read.json["commentKey"], page.to_string());
    assert_eq!(read.json["next"]["path"], "asoslar/kirish");
    assert_eq!(read.json["previous"], Value::Null);
    assert_eq!(
        read.json["alternates"]["ru"],
        "xavfsizlik/tarmoq/network-policy"
    );

    // Fallback per language, then a Russian text with its own slug and section name.
    let russian = ctx.read("ru", path).await;
    assert_eq!(russian.json["locale"], "uz");
    assert_eq!(russian.json["localeFallback"], true);
    let named = ctx
        .admin(
            Method::PUT,
            &format!("/api/v1/admin/content/docs/nodes/{security}/names/ru"),
            Some(json!({ "title": "Безопасность", "slug": "bezopasnost" })),
        )
        .await;
    assert_eq!(named.status, StatusCode::NO_CONTENT, "{}", named.json);
    let uri = format!("/api/v1/admin/content/docs/{page}/ru");
    let saved = ctx
        .admin(
            Method::PUT,
            &format!("{uri}/draft"),
            Some(
                json!({ "title": "Сетевые политики", "slug": "setevye-politiki",
                "blocks": [para("Политика запрещает входящий трафик")] }),
            ),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    // A draft changes nothing for readers.
    assert_eq!(ctx.read("ru", path).await.json["locale"], "uz");
    let published = ctx
        .admin(Method::POST, &format!("{uri}/publish"), None)
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    let russian = ctx
        .read(
            "ru",
            "/api/v1/docs/page?path=bezopasnost/tarmoq/setevye-politiki",
        )
        .await;
    assert_eq!(russian.status, StatusCode::OK, "{}", russian.json);
    assert_eq!(russian.json["locale"], "ru");
    assert_eq!(russian.json["localeFallback"], false);
    assert_eq!(russian.json["title"], "Сетевые политики");
    assert_eq!(
        russian.json["alternates"]["uz"],
        "xavfsizlik/tarmoq/network-policy"
    );
    // The Uzbek address asked in Russian, and the address the page had in Russian before:
    // both answer the page and say where it is now.
    for old in [
        "xavfsizlik/tarmoq/network-policy",
        "bezopasnost/tarmoq/network-policy",
    ] {
        let moved = ctx
            .read("ru", &format!("/api/v1/docs/page?path={old}"))
            .await;
        assert_eq!(moved.status, StatusCode::OK, "{old}");
        assert_eq!(
            moved.json["redirectTo"], "bezopasnost/tarmoq/setevye-politiki",
            "{old}"
        );
    }
    assert_eq!(ctx.read("en", path).await.json["locale"], "uz");

    // Clashes: a sibling's slug, and an address that was another page's.
    let clash = ctx
        .admin(
            Method::PUT,
            &format!("/api/v1/admin/content/docs/nodes/{basics}/names/uz"),
            Some(json!({ "title": "x", "slug": "xavfsizlik" })),
        )
        .await;
    assert_eq!(clash.status, StatusCode::CONFLICT);
    assert_eq!(clash.json["code"], "slug-taken");
    let twin = ctx
        .admin(
            Method::POST,
            "/api/v1/admin/content/docs/nodes",
            Some(json!({ "parentId": basics, "kind": "page" })),
        )
        .await;
    let twin = twin.json["id"].as_str().unwrap().to_owned();
    let same = ctx
        .admin(
            Method::PUT,
            &format!("/api/v1/admin/content/docs/{twin}/uz/draft"),
            Some(json!({ "title": "x", "slug": "kirish", "blocks": [para("x")] })),
        )
        .await;
    assert_eq!(same.status, StatusCode::CONFLICT);
    assert_eq!(same.json["code"], "slug-taken");

    // Move the page to the other section: the address follows, the old one redirects.
    let moved = ctx
        .admin(
            Method::PATCH,
            &format!("/api/v1/admin/content/docs/nodes/{page}"),
            Some(json!({ "parentId": basics, "position": 0 })),
        )
        .await;
    assert_eq!(moved.status, StatusCode::NO_CONTENT, "{}", moved.json);
    let now = ctx
        .read("uz", "/api/v1/docs/page?path=asoslar/network-policy")
        .await;
    assert_eq!(now.status, StatusCode::OK);
    assert_eq!(now.json["redirectTo"], Value::Null);
    assert_eq!(now.json["next"]["path"], "asoslar/kirish");
    assert_eq!(now.json["commentKey"], page.to_string());
    let old = ctx.read("uz", path).await;
    assert_eq!(old.status, StatusCode::OK);
    assert_eq!(old.json["redirectTo"], "asoslar/network-policy");
    // The old address is never given to another page.
    let back = ctx
        .admin(
            Method::POST,
            "/api/v1/admin/content/docs/nodes",
            Some(json!({ "parentId": network, "kind": "page" })),
        )
        .await;
    let back = back.json["id"].as_str().unwrap().to_owned();
    let uri = format!("/api/v1/admin/content/docs/{back}/uz");
    ctx.admin(
        Method::PUT,
        &format!("{uri}/draft"),
        Some(json!({ "title": "x", "slug": "network-policy", "blocks": [para("x")] })),
    )
    .await;
    let taken = ctx
        .admin(Method::POST, &format!("{uri}/publish"), None)
        .await;
    assert_eq!(taken.status, StatusCode::CONFLICT, "{}", taken.json);
    assert_eq!(taken.json["code"], "path-taken");
    assert_eq!(
        ctx.admin(Method::GET, &uri, None).await.json["published"],
        Value::Null
    );

    // History without names; the tree's rules.
    let history = ctx
        .read("uz", "/api/v1/docs/history?path=asoslar/network-policy")
        .await;
    assert_eq!(history.json.as_array().unwrap().len(), 1);
    assert_eq!(history.json[0]["number"], 1);
    assert!(history.json[0].get("publishedBy").is_none());
    let into_page = ctx
        .admin(
            Method::POST,
            "/api/v1/admin/content/docs/nodes",
            Some(json!({ "parentId": page, "kind": "page" })),
        )
        .await;
    assert_eq!(into_page.status, StatusCode::UNPROCESSABLE_ENTITY);
    let itself = ctx
        .admin(
            Method::PATCH,
            &format!("/api/v1/admin/content/docs/nodes/{security}"),
            Some(json!({ "parentId": network })),
        )
        .await;
    assert_eq!(itself.status, StatusCode::UNPROCESSABLE_ENTITY);
    let third = ctx.section(Some(network), "uchinchi").await;
    let fourth = ctx.section(Some(third), "tortinchi").await;
    let fifth = ctx
        .admin(
            Method::POST,
            "/api/v1/admin/content/docs/nodes",
            Some(json!({ "parentId": fourth, "kind": "page" })),
        )
        .await;
    assert_eq!(fifth.status, StatusCode::UNPROCESSABLE_ENTITY);
    let full = ctx
        .admin(
            Method::DELETE,
            &format!("/api/v1/admin/content/docs/nodes/{basics}"),
            None,
        )
        .await;
    assert_eq!(full.json["code"], "not-empty");
    let was_published = ctx
        .admin(
            Method::DELETE,
            &format!("/api/v1/admin/content/docs/nodes/{other}"),
            None,
        )
        .await;
    assert_eq!(was_published.json["code"], "published");
    let gone = ctx
        .admin(
            Method::DELETE,
            &format!("/api/v1/admin/content/docs/nodes/{fourth}"),
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let all = ctx
        .admin(Method::GET, "/api/v1/admin/content/docs", None)
        .await;
    assert_eq!(all.json[1]["names"]["uz"]["slug"], "asoslar");
    assert_eq!(
        all.json[1]["children"][0]["locales"]["ru"]["state"],
        "published"
    );
    assert_eq!(all.json[1]["children"][0]["path"], "asoslar/network-policy");
    let actions: Vec<String> = ctx.audit().await.into_iter().map(|e| e.0).collect();
    for action in [
        "docs.node_create",
        "docs.section_name",
        "docs.node_move",
        "docs.node_delete",
        "content.publish",
    ] {
        assert!(actions.contains(&action.to_owned()), "{action}");
    }
}

#[tokio::test]
async fn search_finds_words_per_language_with_prefixes_and_is_rate_limited() {
    let ctx = setup().await;
    let section = ctx.section(None, "xavfsizlik").await;
    let page = ctx
        .page(
            Some(section),
            "network-policy",
            "Tarmoq siyosati kiruvchi trafikni cheklaydi",
        )
        .await;
    ctx.page(Some(section), "rbac", "Rollar va huquqlar").await;
    let uri = format!("/api/v1/admin/content/docs/{page}/en");
    ctx.admin(
        Method::PUT,
        &format!("{uri}/draft"),
        Some(json!({ "title": "Network policies", "blocks": [para("A policy restricts incoming connections")] })),
    )
    .await;
    let published = ctx
        .admin(Method::POST, &format!("{uri}/publish"), None)
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);

    let find = |language: &'static str, q: &'static str| {
        let client = ctx.client.in_language(language);
        async move {
            let found = client
                .get(&format!("/api/v1/docs/search?q={q}"), None)
                .await;
            assert_eq!(found.status, StatusCode::OK, "{}", found.json);
            found.json
        }
    };
    // Uzbek: whole words and a prefix of the last one.
    let uz = find("uz", "trafikni").await;
    assert_eq!(uz.as_array().unwrap().len(), 1);
    assert_eq!(uz[0]["path"], "xavfsizlik/network-policy");
    assert_eq!(uz[0]["section"], "[BOLIM xavfsizlik]");
    assert!(uz[0]["excerpt"].as_str().unwrap().contains("trafikni"));
    assert!(!uz[0]["excerpt"].as_str().unwrap().contains('<'));
    assert_eq!(
        find("uz", "tarmoq%20siy").await[0]["title"],
        "[SAHIFA network-policy]"
    );
    assert_eq!(find("uz", "restricts").await, json!([]));
    // English: any form of the word; pages without an English text are searched in Uzbek.
    let en = find("en", "restricting%20connection").await;
    assert_eq!(en.as_array().unwrap().len(), 1);
    assert_eq!(en[0]["title"], "Network policies");
    assert_eq!(en[0]["locale"], "en");
    assert_eq!(find("en", "trafikni").await, json!([]));
    let fallback = find("en", "rollar").await;
    assert_eq!(fallback[0]["path"], "xavfsizlik/rbac");
    assert_eq!(fallback[0]["locale"], "uz");
    // A draft is not found.
    ctx.admin(
        Method::PUT,
        &format!("/api/v1/admin/content/docs/{page}/uz/draft"),
        Some(json!({ "title": "x", "slug": "network-policy", "blocks": [para("maxfiyqoralama")] })),
    )
    .await;
    assert_eq!(find("uz", "maxfiyqoralama").await, json!([]));

    for bad in ["q=a", "q=ok&limit=0", "q=ok&limit=31"] {
        let refused = ctx.read("uz", &format!("/api/v1/docs/search?{bad}")).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    // The limit is per address: this one is used up, another one still searches.
    let from = |address: &'static str| {
        let request = Request::builder()
            .uri("/api/v1/docs/search?q=tarmoq")
            .header("x-forwarded-for", address);
        ctx.client.send(request.body(Body::empty()).unwrap())
    };
    for _ in 0..catalog::SEARCHES_PER_WINDOW {
        assert_eq!(from("203.0.113.7").await.status, StatusCode::OK);
    }
    assert_eq!(
        from("203.0.113.7").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(from("203.0.113.8").await.status, StatusCode::OK);
}
