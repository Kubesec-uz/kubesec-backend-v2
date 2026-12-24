//! Visual lessons (step 21): who may edit, what documents are refused and where, the working
//! copy from draft to published and back, languages and the fallback to Uzbek, files, the audit
//! trail, and a visual lesson inside a course as its learner sees it. The admin routes, the
//! catalog's public route and the learning routes run together, over real PostgreSQL.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use catalog::app::visual::{VisualActor, VisualDraft, VisualEditor, VisualLab, VisualLabs};
use catalog::domain::{ContentStatus, LessonKind};
use catalog::testing::{NewCourse, NewLesson, insert_course};
use learning::app::{CertificateCounter, ConfirmedEmail, Entitlements};
use live::fake::FakeLiveProvider;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, redis, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, admin_state, audit_actions};

const VISUALS: &str = "/api/v1/admin/visual-lessons";
const NETWORK_POLICY: &str = include_str!("../../../../content/visual/network-policy.yaml");

/// The lab templates of the test: id to (title, published).
#[derive(Default, Clone)]
struct FakeLabs(Arc<Mutex<HashMap<String, (String, bool)>>>);

impl FakeLabs {
    fn set(&self, id: &str, title: &str, published: bool) {
        self.0
            .lock()
            .unwrap()
            .insert(id.to_owned(), (title.to_owned(), published));
    }
}

#[async_trait::async_trait]
impl VisualLabs for FakeLabs {
    async fn lab(&self, id: &str) -> anyhow::Result<Option<VisualLab>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(id)
            .map(|(title, published)| VisualLab {
                title: title.clone(),
                published: *published,
            }))
    }
}

#[derive(Default, Clone)]
struct FakePlans(Arc<Mutex<HashMap<Uuid, Plan>>>);

#[async_trait::async_trait]
impl Entitlements for FakePlans {
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan> {
        let plans = self.0.lock().unwrap();
        Ok(plans.get(&user).copied().unwrap_or(Plan::Free))
    }
}

struct TokenSays;

#[async_trait::async_trait]
impl ConfirmedEmail for TokenSays {
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool> {
        Ok(user.email_verified)
    }
}

struct NoCertificates;

#[async_trait::async_trait]
impl CertificateCounter for NoCertificates {
    async fn count(&self, _user: Uuid) -> anyhow::Result<i64> {
        Ok(0)
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    admin: Uuid,
    visuals: catalog::Visuals,
    labs: FakeLabs,
    plans: FakePlans,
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
    let labs = FakeLabs::default();
    let plans = FakePlans::default();
    let visuals =
        catalog::Visuals::new(db.pool.clone()).with_labs(Some(Arc::new(labs.clone()) as _));
    let content = catalog::Content::new(
        db.pool.clone(),
        redis().await,
        format!("t{}", Uuid::new_v4().simple()),
    )
    .with_visuals(Arc::new(visuals.clone()));
    let state = admin_state(&db.pool, None, None, FakeLiveProvider::all(), None)
        .with_content(Arc::new(content.clone()), Arc::new(content.clone()))
        .with_visuals(Arc::new(visuals.clone()));
    let learning_state = learning::LearningState::new(
        learning::PgLearning::new(db.pool.clone()),
        Arc::new(catalog::PgCatalog::new(db.pool.clone()).with_visual_labs(Arc::new(labs.clone()))),
        Arc::new(plans.clone()),
        Arc::new(NoCertificates),
        Arc::new(TokenSays),
    )
    .with_reader(Arc::new(content.clone()));
    let issuer = TestIssuer::default();
    let (admin_routes, _) = admin::router().with_state(state).split_for_parts();
    let (public_routes, _) = catalog::visual_router()
        .with_state(visuals.clone())
        .split_for_parts();
    let (learning_routes, _) = learning::router()
        .with_state(learning_state)
        .split_for_parts();
    let (docs_routes, _) = catalog::docs_router().with_state(content).split_for_parts();
    let router = admin_routes
        .merge(public_routes)
        .merge(docs_routes)
        .merge(learning_routes)
        .layer(platform::auth::layer(issuer.authenticator()));
    Ctx {
        db,
        issuer,
        client: TestClient::new(router),
        admin: Uuid::now_v7(),
        visuals,
        labs,
        plans,
    }
}

impl Ctx {
    fn token(&self) -> String {
        self.issuer.token(self.admin, &[ADMIN_ROLE])
    }

    async fn get(&self, uri: &str) -> TestResponse {
        self.client.get(uri, Some(&self.token())).await
    }

    async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.client
            .json(method, uri, Some(&self.token()), body)
            .await
    }

    async fn post(&self, uri: &str, body: Value) -> TestResponse {
        self.send(Method::POST, uri, Some(body)).await
    }

    /// Creates a visual lesson with `data` as its draft and returns its id.
    async fn create(&self, slug: &str, data: Value) -> Uuid {
        let res = self
            .post(VISUALS, json!({ "slug": slug, "data": data }))
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
        res.json["id"].as_str().unwrap().parse().unwrap()
    }

    /// Saves `data` over the working copy the server has now.
    async fn save(&self, id: Uuid, data: Value) -> TestResponse {
        let detail = self.get(&format!("{VISUALS}/{id}")).await;
        let base = detail.json["working"]["updatedAt"].clone();
        let mut body = json!({ "data": data });
        if !base.is_null() {
            body["baseUpdatedAt"] = base;
        }
        self.send(Method::PUT, &format!("{VISUALS}/{id}/draft"), Some(body))
            .await
    }

    async fn act(&self, id: Uuid, action: &str, body: Value) -> TestResponse {
        self.post(&format!("{VISUALS}/{id}/{action}"), body).await
    }

    async fn publish(&self, id: Uuid) -> Value {
        let res = self.act(id, "publish", json!({})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.json);
        res.json
    }

    /// The public route, as a reader without an account asking for `language`.
    async fn read(&self, slug: &str, language: &str) -> TestResponse {
        self.client
            .in_language(language)
            .get(&format!("/api/v1/visual-lessons/{slug}"), None)
            .await
    }

    /// The audit entries of visual lessons, in order.
    async fn audit(&self) -> Vec<(String, String)> {
        audit_actions(&self.db.pool)
            .await
            .into_iter()
            .filter(|(action, _)| action.starts_with("visual."))
            .collect()
    }

    /// A docs page with a published Uzbek text that shows the visual lesson in a tab: what
    /// makes a published visual lesson open to readers without an account.
    async fn show_in_docs(&self, visual: Uuid, slug: &str) -> Uuid {
        let page = self.docs_page(visual, slug).await;
        let published = self
            .send(
                Method::POST,
                &format!("/api/v1/admin/content/docs/{page}/uz/publish"),
                None,
            )
            .await;
        assert_eq!(published.status, StatusCode::OK, "{}", published.json);
        page
    }

    /// A docs page whose Uzbek draft shows the visual lesson in a tab.
    async fn docs_page(&self, visual: Uuid, slug: &str) -> Uuid {
        let made = self
            .post(
                "/api/v1/admin/content/docs/nodes",
                json!({ "parentId": null, "kind": "page" }),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        let page: Uuid = serde_json::from_value(made.json["id"].clone()).unwrap();
        let saved = self
            .send(
                Method::PUT,
                &format!("/api/v1/admin/content/docs/{page}/uz/draft"),
                Some(json!({ "title": "Sahifa", "slug": slug, "blocks": [
                    paragraph("Matn."),
                    { "type": "tabs", "tabs": [
                        { "label": "Rasm", "blocks": [{ "type": "visual", "visualId": visual }] },
                        { "label": "Matn", "blocks": [paragraph("Boshqa.")] }] }] })),
            )
            .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
        page
    }
}

fn paragraph(text: &str) -> Value {
    json!({ "type": "richText", "nodes": [{ "kind": "p", "content": [text] }] })
}

fn text(uz: &str) -> Value {
    json!({ "uz": uz })
}

fn all(uz: &str, ru: &str, en: &str) -> Value {
    json!({ "uz": uz, "ru": ru, "en": en })
}

fn step(id: &str) -> Value {
    json!({
        "id": id,
        "title": text("Qadam"),
        "text": { "uz": [{ "kind": "p", "content": ["Matn."] }] },
        "description": text("Rasmda ikki pod bor."),
        "links": { "a-b": "ok" },
        "nodes": { "a": "highlight" },
    })
}

/// A small valid document, in Uzbek only.
fn document() -> Value {
    json!({
        "title": text("Sarlavha"),
        "summary": text("Qisqacha."),
        "duration": 5,
        "level": 1,
        "scene": {
            "grid": { "cols": 8, "rows": 4 },
            "groups": [
                { "id": "ns", "kind": "namespace", "label": text("ns: demo"),
                  "x": 0, "y": 0, "w": 6, "h": 4 }
            ],
            "nodes": [
                { "id": "a", "kind": "pod", "label": text("a"), "x": 1, "y": 1, "group": "ns" },
                { "id": "b", "kind": "pod", "label": text("b"), "x": 4, "y": 1, "group": "ns" }
            ],
            "links": [{ "id": "a-b", "from": "a", "to": "b" }]
        },
        "steps": [step("one"), step("two")]
    })
}

fn translated_step(id: &str) -> Value {
    json!({
        "id": id,
        "title": all("Qadam", "Шаг", "Step"),
        "text": {
            "uz": [{ "kind": "p", "content": ["Matn."] }],
            "ru": [{ "kind": "p", "content": ["Текст."] }],
            "en": [{ "kind": "p", "content": ["Text."] }],
        },
        "description": all("Rasmda ikki pod bor.", "На рисунке два пода.", "Two pods."),
        "links": { "a-b": "blocked" },
        "nodes": {},
    })
}

/// The document in all three languages.
fn translated() -> Value {
    let mut data = document();
    data["title"] = all("Sarlavha", "Заголовок", "Title");
    data["summary"] = all("Qisqacha.", "Кратко.", "In short.");
    data["scene"]["groups"][0]["label"] = all("ns: demo", "ns: demo", "ns: demo");
    data["scene"]["nodes"][0]["label"] = all("a", "a", "a");
    data["scene"]["nodes"][1]["label"] = all("b", "b", "b");
    data["steps"] = json!([translated_step("one"), translated_step("two")]);
    data
}

fn fields(res: &TestResponse) -> Vec<(String, String)> {
    res.json["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of errors: {}", res.json))
        .iter()
        .map(|error| {
            (
                error["field"].as_str().unwrap().to_owned(),
                error["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn problem(at: &str, code: &str) -> (String, String) {
    (at.to_owned(), code.to_owned())
}

#[tokio::test]
async fn only_an_administrator_reaches_the_routes() {
    let ctx = setup().await;
    let id = ctx.create("demo", document()).await;
    let revision = Uuid::now_v7();
    let routes: Vec<(Method, String, Option<Value>)> = vec![
        (Method::GET, VISUALS.to_owned(), None),
        (
            Method::POST,
            VISUALS.to_owned(),
            Some(json!({ "slug": "other" })),
        ),
        (Method::GET, format!("{VISUALS}/schema"), None),
        (Method::GET, format!("{VISUALS}/review"), None),
        (
            Method::POST,
            format!("{VISUALS}/validate"),
            Some(json!({ "data": document() })),
        ),
        (
            Method::POST,
            format!("{VISUALS}/import"),
            Some(json!({ "source": NETWORK_POLICY })),
        ),
        (Method::GET, format!("{VISUALS}/{id}"), None),
        (
            Method::PUT,
            format!("{VISUALS}/{id}/draft"),
            Some(json!({ "data": document() })),
        ),
        (Method::DELETE, format!("{VISUALS}/{id}/draft"), None),
        (
            Method::POST,
            format!("{VISUALS}/{id}/submit"),
            Some(json!({})),
        ),
        (
            Method::POST,
            format!("{VISUALS}/{id}/return"),
            Some(json!({ "note": "x" })),
        ),
        (
            Method::POST,
            format!("{VISUALS}/{id}/publish"),
            Some(json!({})),
        ),
        (
            Method::GET,
            format!("{VISUALS}/{id}/revisions/{revision}"),
            None,
        ),
        (
            Method::POST,
            format!("{VISUALS}/{id}/revisions/{revision}/restore"),
            None,
        ),
        (Method::GET, format!("{VISUALS}/{id}/export"), None),
    ];
    let callers: [(&str, &[&str]); 4] = [
        ("learner", &["student"]),
        ("teacher", &["student", "staff", "teacher"]),
        ("moderator", &["student", "staff", "moderator"]),
        ("content editor", &["student", "staff", "content-editor"]),
    ];
    for (method, uri, body) in &routes {
        let anonymous = ctx
            .client
            .json(method.clone(), uri, None, body.clone())
            .await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        for (who, roles) in callers {
            let token = ctx.issuer.token(Uuid::now_v7(), roles);
            let res = ctx
                .client
                .json(method.clone(), uri, Some(&token), body.clone())
                .await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "{who}: {method} {uri}");
        }
    }
    // Nothing of that happened.
    let detail = ctx.get(&format!("{VISUALS}/{id}")).await;
    assert_eq!(detail.json["working"]["state"], "draft");
    assert!(detail.json["published"].is_null());
    assert_eq!(ctx.get(VISUALS).await.json.as_array().unwrap().len(), 1);
    assert_eq!(
        ctx.audit().await,
        [("visual.create".to_owned(), format!("visual:{id}"))]
    );

    // The schema is the committed file.
    let schema = ctx.get(&format!("{VISUALS}/schema")).await;
    assert_eq!(schema.status, StatusCode::OK);
    assert_eq!(schema.json["title"], "KubeSec visual lesson");
    assert_eq!(&schema.json, catalog::visual::schema());
}

#[tokio::test]
async fn documents_are_refused_with_json_pointers() {
    let ctx = setup().await;
    let id = ctx.create("demo", document()).await;

    type Change = fn(&mut Value);
    let cases: [(&str, Change, &str, &str); 9] = [
        (
            "unknown node in a link",
            |d| d["scene"]["links"][0]["to"] = json!("ghost"),
            "/data/scene/links/0/to",
            "reference",
        ),
        (
            "unknown link in a step",
            |d| d["steps"][1]["links"] = json!({ "b-a": "blocked" }),
            "/data/steps/1/links/b-a",
            "reference",
        ),
        (
            "unknown group in a wall",
            |d| d["steps"][0]["walls"] = json!(["zone"]),
            "/data/steps/0/walls/0",
            "reference",
        ),
        (
            "duplicate id",
            |d| {
                d["scene"]["groups"].as_array_mut().unwrap().push(json!({
                    "id": "a", "kind": "zone", "label": { "uz": "zona" },
                    "x": 6, "y": 0, "w": 2, "h": 2
                }));
            },
            "/data/scene/nodes/0/id",
            "duplicate",
        ),
        (
            "coordinate outside the grid",
            |d| d["scene"]["nodes"][1]["y"] = json!(4),
            "/data/scene/nodes/1/y",
            "range",
        ),
        (
            "missing description in a language of the step",
            |d| d["steps"][0]["title"]["en"] = json!("Step"),
            "/data/steps/0/description/en",
            "required",
        ),
        (
            "javascript: link in a text",
            |d| {
                d["steps"][0]["text"]["uz"][0]["content"] =
                    json!([{ "text": "bosing", "href": "javascript:alert(1)" }]);
            },
            "/data/steps/0/text/uz/0/content/0/href",
            "href",
        ),
        (
            "extra field",
            |d| d["scene"]["nodes"][0]["html"] = json!("<b>a</b>"),
            "/data/scene/nodes/0/html",
            "unknown",
        ),
        (
            "missing description",
            |d| {
                d["steps"][1].as_object_mut().unwrap().remove("description");
            },
            "/data/steps/1/description",
            "required",
        ),
    ];
    for (what, change, at, code) in cases {
        let mut data = document();
        change(&mut data);
        let saved = ctx.save(id, data.clone()).await;
        assert_eq!(
            saved.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{what}: {}",
            saved.json
        );
        assert_eq!(fields(&saved), [problem(at, code)], "{what}");
        assert!(
            saved.json["errors"][0]["message"].as_str().is_some(),
            "{what}"
        );

        // The check without saving says the same, and creating and importing refuse it too.
        let checked = ctx
            .post(&format!("{VISUALS}/validate"), json!({ "data": data }))
            .await;
        assert_eq!(checked.status, StatusCode::OK, "{what}");
        assert_eq!(checked.json["valid"], false, "{what}");
        assert_eq!(fields(&checked), [problem(at, code)], "{what}");
        let created = ctx
            .post(VISUALS, json!({ "slug": "refused", "data": data }))
            .await;
        assert_eq!(created.status, StatusCode::UNPROCESSABLE_ENTITY, "{what}");
        let source = json!({ "slug": "refused", "data": data }).to_string();
        let imported = ctx
            .post(&format!("{VISUALS}/import"), json!({ "source": source }))
            .await;
        assert_eq!(imported.status, StatusCode::UNPROCESSABLE_ENTITY, "{what}");
        assert_eq!(fields(&imported), [problem(at, code)], "{what}");
    }

    // Every problem of a document comes at once, and nothing of it was saved.
    let mut data = document();
    data["scene"]["links"][0]["from"] = json!("ghost");
    data["steps"][0]["nodes"] = json!({ "c": "dim" });
    data["steps"][1]["id"] = json!("one");
    let saved = ctx.save(id, data).await;
    assert_eq!(
        fields(&saved),
        [
            problem("/data/scene/links/0/from", "reference"),
            problem("/data/steps/0/nodes/c", "reference"),
            problem("/data/steps/1/id", "duplicate"),
        ]
    );
    let checked = ctx
        .post(
            &format!("{VISUALS}/validate"),
            json!({ "data": document() }),
        )
        .await;
    assert_eq!(checked.json["valid"], true);
    assert_eq!(checked.json["languages"]["ru"]["present"], false);
    let detail = ctx.get(&format!("{VISUALS}/{id}")).await;
    assert_eq!(detail.json["working"]["data"], stored(&document()));
    assert_eq!(ctx.get(VISUALS).await.json.as_array().unwrap().len(), 1);

    // The messages follow the request's language.
    let mut data = document();
    data["scene"]["links"][0]["to"] = json!("ghost");
    let russian = ctx
        .client
        .in_language("ru")
        .json(
            Method::POST,
            &format!("{VISUALS}/validate"),
            Some(&ctx.token()),
            Some(json!({ "data": data })),
        )
        .await;
    assert_eq!(
        russian.json["errors"][0]["message"],
        "В сцене нет такого элемента с именем «ghost»."
    );

    // Slugs, unknown fields of the request, a file that is not one.
    for slug in ["A", "1a", "a", "with space"] {
        let res = ctx.post(VISUALS, json!({ "slug": slug })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{slug}");
        assert_eq!(fields(&res), [problem("slug", "format")], "{slug}");
    }
    let taken = ctx.post(VISUALS, json!({ "slug": "demo" })).await;
    assert_eq!(taken.status, StatusCode::CONFLICT);
    assert_eq!(taken.json["code"], "slug-taken");
    let extra = ctx
        .send(
            Method::PUT,
            &format!("{VISUALS}/{id}/draft"),
            Some(json!({ "data": document(), "publish": true })),
        )
        .await;
    assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);
    for source in ["slug: [", "- a\n- b\n", "slug: demo\n"] {
        let res = ctx
            .post(&format!("{VISUALS}/import"), json!({ "source": source }))
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{source}");
        assert!(res.json["errors"].as_array().is_none_or(Vec::is_empty));
    }
}

/// The document as the server stores it: with the lists a document may leave out.
fn stored(data: &Value) -> Value {
    let checked = catalog::visual::check(data).unwrap();
    serde_json::to_value(checked).unwrap()
}

#[tokio::test]
async fn a_working_copy_goes_from_draft_to_published_and_back() {
    let ctx = setup().await;
    let created = ctx.post(VISUALS, json!({ "slug": "demo" })).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.json);
    assert!(created.json["working"].is_null() && created.json["published"].is_null());
    let id: Uuid = created.json["id"].as_str().unwrap().parse().unwrap();
    ctx.show_in_docs(id, "demo").await;
    let draft_uri = format!("{VISUALS}/{id}/draft");

    // Nothing to submit, publish, discard or export yet.
    for (method, action) in [
        (Method::POST, "submit"),
        (Method::POST, "publish"),
        (Method::DELETE, "draft"),
    ] {
        let body = (method == Method::POST).then(|| json!({}));
        let res = ctx
            .send(method, &format!("{VISUALS}/{id}/{action}"), body)
            .await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{action}");
        assert_eq!(res.json["code"], "no-draft", "{action}");
    }
    let export = ctx.get(&format!("{VISUALS}/{id}/export")).await;
    assert_eq!(export.json["code"], "no-draft");

    // The first save names no working copy; the next one must name the one it loaded.
    let first = ctx
        .send(Method::PUT, &draft_uri, Some(json!({ "data": document() })))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.json);
    assert_eq!(first.json["state"], "draft");
    assert!(first.json["number"].is_null());
    assert_eq!(first.json["createdBy"], ctx.admin.to_string());
    assert_eq!(first.json["languages"]["uz"]["present"], true);
    let base = first.json["updatedAt"].as_str().unwrap().to_owned();

    let mut second = document();
    second["title"]["uz"] = json!("Ikkinchi");
    let without_base = ctx
        .send(Method::PUT, &draft_uri, Some(json!({ "data": second })))
        .await;
    assert_eq!(without_base.status, StatusCode::CONFLICT);
    assert_eq!(without_base.json["code"], "stale-draft");
    let saved = ctx
        .send(
            Method::PUT,
            &draft_uri,
            Some(json!({ "data": second, "baseUpdatedAt": base })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    assert_eq!(saved.json["id"], first.json["id"], "one working copy");
    assert_ne!(saved.json["updatedAt"], base);
    // The other editor still has the first state.
    let mut third = document();
    third["title"]["uz"] = json!("Boshqa muharrir");
    let stale = ctx
        .send(
            Method::PUT,
            &draft_uri,
            Some(json!({ "data": third, "baseUpdatedAt": base })),
        )
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "{}", stale.json);
    assert_eq!(stale.json["code"], "stale-draft");
    let bad_base = ctx
        .send(
            Method::PUT,
            &draft_uri,
            Some(json!({ "data": third, "baseUpdatedAt": "yesterday" })),
        )
        .await;
    assert_eq!(fields(&bad_base), [problem("baseUpdatedAt", "format")]);
    let detail = ctx.get(&format!("{VISUALS}/{id}")).await;
    assert_eq!(detail.json["working"]["data"]["title"]["uz"], "Ikkinchi");

    // Readers see nothing of a draft.
    assert_eq!(ctx.read("demo", "uz").await.status, StatusCode::NOT_FOUND);

    // Review: submit, return with a note, submit again.
    let not_submitted = ctx.act(id, "return", json!({ "note": "x" })).await;
    assert_eq!(not_submitted.json["code"], "not-submitted");
    let submitted = ctx.act(id, "submit", json!({})).await;
    assert_eq!(submitted.status, StatusCode::OK, "{}", submitted.json);
    assert_eq!(submitted.json["state"], "submitted");
    assert_eq!(submitted.json["submittedBy"], ctx.admin.to_string());
    assert!(submitted.json["submittedAt"].is_string());
    let again = ctx.act(id, "submit", json!({})).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.json["code"], "submitted");
    assert_eq!(ctx.get(VISUALS).await.json[0]["working"], "submitted");

    // Its author cannot change it while it is in review; an administrator can.
    let author = VisualActor::Author(Uuid::now_v7());
    let draft = VisualDraft {
        data: document(),
        base_updated_at: Some(submitted.json["updatedAt"].as_str().unwrap().to_owned()),
    };
    let mut conn = ctx.db.pool.acquire().await.unwrap();
    let refused = ctx.visuals.save_draft(&mut conn, id, &draft, author).await;
    assert_eq!(refused.unwrap_err().code(), "submitted");
    let refused = ctx.visuals.discard_draft(&mut conn, id, author).await;
    assert_eq!(refused.unwrap_err().code(), "submitted");
    drop(conn);
    let by_admin = ctx.save(id, second.clone()).await;
    assert_eq!(by_admin.status, StatusCode::OK, "{}", by_admin.json);
    assert_eq!(by_admin.json["state"], "submitted", "still in review");

    for note in ["", "   "] {
        let res = ctx.act(id, "return", json!({ "note": note })).await;
        assert_eq!(fields(&res), [problem("note", "length")]);
    }
    let returned = ctx
        .act(
            id,
            "return",
            json!({ "note": " Ikkinchi qadamga tavsif kerak. " }),
        )
        .await;
    assert_eq!(returned.status, StatusCode::OK, "{}", returned.json);
    assert_eq!(returned.json["state"], "draft");
    assert_eq!(
        returned.json["reviewNote"],
        "Ikkinchi qadamga tavsif kerak."
    );
    assert!(returned.json["returnedAt"].is_string());
    let resubmitted = ctx.act(id, "submit", json!({})).await;
    assert_eq!(resubmitted.json["state"], "submitted");
    assert!(resubmitted.json["reviewNote"].is_null(), "a new round");

    // Publishing a submitted working copy: number 1, readers get it.
    let one = ctx.publish(id).await;
    assert_eq!(one["state"], "published");
    assert_eq!(one["number"], 1);
    assert_eq!(one["publishedBy"], ctx.admin.to_string());
    let read = ctx.read("demo", "uz").await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.json);
    assert_eq!(read.json["title"], "Ikkinchi");
    assert_eq!(read.json["publishedAt"], one["publishedAt"]);
    let detail = ctx.get(&format!("{VISUALS}/{id}")).await;
    assert!(detail.json["working"].is_null());
    assert_eq!(detail.json["published"]["number"], 1);

    // An administrator publishes a draft directly: number 2, number 1 is superseded.
    let mut newer = document();
    newer["title"]["uz"] = json!("Uchinchi");
    let saved = ctx.save(id, newer).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    assert_eq!(
        ctx.read("demo", "uz").await.json["title"],
        "Ikkinchi",
        "a draft changes nothing for readers"
    );
    let two = ctx.publish(id).await;
    assert_eq!(two["number"], 2);
    assert_eq!(ctx.read("demo", "uz").await.json["title"], "Uchinchi");
    let detail = ctx.get(&format!("{VISUALS}/{id}")).await;
    let history = detail.json["revisions"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        (&history[0]["number"], &history[0]["state"]),
        (&json!(2), &json!("published"))
    );
    assert_eq!(
        (&history[1]["number"], &history[1]["state"]),
        (&json!(1), &json!("superseded"))
    );
    let first_id = one["id"].as_str().unwrap();
    let old = ctx
        .get(&format!("{VISUALS}/{id}/revisions/{first_id}"))
        .await;
    assert_eq!(old.json["state"], "superseded");
    assert_eq!(old.json["data"]["title"]["uz"], "Ikkinchi");

    // Published and superseded rows are final, whoever asks.
    for revision in [first_id, two["id"].as_str().unwrap()] {
        let revision: Uuid = revision.parse().unwrap();
        let changed = sqlx::query(
            "UPDATE catalog.visual_revisions SET data = jsonb_set(data, '{level}', '3') \
             WHERE id = $1",
        )
        .bind(revision)
        .execute(&ctx.db.pool)
        .await;
        assert!(changed.is_err(), "a final row changed");
        let deleted = sqlx::query("DELETE FROM catalog.visual_revisions WHERE id = $1")
            .bind(revision)
            .execute(&ctx.db.pool)
            .await;
        assert!(deleted.is_err(), "a final row was deleted");
    }

    // Restore copies revision 1 into a draft; nothing is published by it.
    let restored = ctx
        .send(
            Method::POST,
            &format!("{VISUALS}/{id}/revisions/{first_id}/restore"),
            None,
        )
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.json);
    assert_eq!(restored.json["state"], "draft");
    assert_eq!(restored.json["data"]["title"]["uz"], "Ikkinchi");
    assert_eq!(ctx.read("demo", "uz").await.json["title"], "Uchinchi");
    // A working copy is not a revision to restore; another visual lesson's revision is not ours.
    let working_id = restored.json["id"].as_str().unwrap();
    let res = ctx
        .send(
            Method::POST,
            &format!("{VISUALS}/{id}/revisions/{working_id}/restore"),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let other = ctx.create("other", document()).await;
    let res = ctx
        .get(&format!("{VISUALS}/{other}/revisions/{first_id}"))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = ctx.get(&format!("{VISUALS}/{}", Uuid::now_v7())).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Discarding the draft leaves what is published.
    let discarded = ctx.send(Method::DELETE, &draft_uri, None).await;
    assert_eq!(discarded.status, StatusCode::NO_CONTENT);
    let three = {
        let saved = ctx.save(id, stored(&document())).await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
        ctx.publish(id).await
    };
    assert_eq!(three["number"], 3);

    let target = format!("visual:{id}");
    let expected: Vec<(String, String)> = [
        ("visual.create", &target),
        ("visual.draft_save", &target),
        ("visual.draft_save", &target),
        ("visual.submit", &target),
        ("visual.draft_save", &target),
        ("visual.return", &target),
        ("visual.submit", &target),
        ("visual.publish", &target),
        ("visual.draft_save", &target),
        ("visual.publish", &target),
        ("visual.restore", &target),
        ("visual.create", &format!("visual:{other}")),
        ("visual.draft_discard", &target),
        ("visual.draft_save", &target),
        ("visual.publish", &target),
    ]
    .into_iter()
    .map(|(action, target)| (action.to_owned(), target.clone()))
    .collect();
    assert_eq!(
        ctx.audit().await,
        expected,
        "refused requests leave no entry"
    );
    let details: Vec<(String, Value)> = sqlx::query_as(
        "SELECT action, details FROM admin.audit_log WHERE action IN \
         ('visual.publish', 'visual.return', 'visual.restore') ORDER BY id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(details[0].1["note"], "Ikkinchi qadamga tavsif kerak.");
    assert_eq!(details[1].1["number"], 1);
    assert_eq!(details[3].1["number"], 1, "restored from revision 1");
    let actor: Uuid = sqlx::query_scalar(
        "SELECT actor_id FROM admin.audit_log WHERE action = 'visual.publish' LIMIT 1",
    )
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(actor, ctx.admin);
}

#[tokio::test]
async fn readers_get_the_asked_language_or_the_whole_lesson_in_uzbek() {
    let ctx = setup().await;
    // English is missing in one label only.
    let mut data = translated();
    data["scene"]["nodes"][1]["label"] = json!({ "uz": "b", "ru": "б" });
    let id = ctx.create("demo", data.clone()).await;
    ctx.show_in_docs(id, "demo").await;
    let detail = ctx.get(&format!("{VISUALS}/{id}")).await;
    let languages = &detail.json["working"]["languages"];
    assert_eq!(languages["uz"], json!({ "present": true, "missing": [] }));
    assert_eq!(languages["ru"], json!({ "present": true, "missing": [] }));
    assert_eq!(
        languages["en"],
        json!({ "present": false, "missing": ["/scene/nodes/1/label"] })
    );
    let list = ctx.get(VISUALS).await;
    assert_eq!(
        list.json[0]["languages"],
        json!({ "uz": true, "ru": true, "en": false })
    );
    assert_eq!(list.json[0]["title"], "Sarlavha");
    ctx.publish(id).await;

    let russian = ctx.read("demo", "ru").await;
    assert_eq!(russian.status, StatusCode::OK, "{}", russian.json);
    assert_eq!(russian.json["locale"], "ru");
    assert_eq!(russian.json["localeFallback"], false);
    assert_eq!(russian.json["title"], "Заголовок");
    assert_eq!(russian.json["scene"]["nodes"][1]["label"], "б");
    assert_eq!(russian.json["steps"][0]["title"], "Шаг");
    assert_eq!(
        russian.json["steps"][0]["text"],
        json!([{ "kind": "p", "content": ["Текст."] }])
    );
    assert_eq!(
        russian.json["steps"][0]["description"],
        "На рисунке два пода."
    );

    // The whole lesson falls back, also the texts that do exist in English.
    let english = ctx.read("demo", "en").await;
    assert_eq!(english.json["locale"], "uz");
    assert_eq!(english.json["localeFallback"], true);
    assert_eq!(english.json["title"], "Sarlavha");
    assert_eq!(english.json["steps"][0]["title"], "Qadam");
    let uzbek = ctx.read("demo", "uz").await;
    assert_eq!(uzbek.json["locale"], "uz");
    assert_eq!(uzbek.json["localeFallback"], false);

    // The answer names the state of every link and node at every step, and nothing else of
    // the other languages.
    assert_eq!(uzbek.json["steps"][0]["links"], json!({ "a-b": "blocked" }));
    assert_eq!(
        uzbek.json["steps"][0]["nodes"],
        json!({ "a": "normal", "b": "normal" })
    );
    assert_eq!(uzbek.json["scene"]["grid"], json!({ "cols": 8, "rows": 4 }));
    assert_eq!(uzbek.json["slug"], "demo");
    assert_eq!(uzbek.json["duration"], 5);
    assert!(uzbek.json["labTemplate"].is_null());
    assert!(
        !uzbek
            .body
            .windows(4)
            .any(|w| w == "Шаг".as_bytes().get(..4).unwrap())
    );

    // Once the label has English, English readers get English.
    data["scene"]["nodes"][1]["label"]["en"] = json!("b");
    assert_eq!(ctx.save(id, data).await.status, StatusCode::OK);
    assert_eq!(ctx.read("demo", "en").await.json["locale"], "uz", "a draft");
    ctx.publish(id).await;
    let english = ctx.read("demo", "en").await;
    assert_eq!(english.json["locale"], "en");
    assert_eq!(english.json["localeFallback"], false);
    assert_eq!(english.json["title"], "Title");

    for slug in ["nothing", "Not-A-Slug", "a"] {
        assert_eq!(
            ctx.read(slug, "uz").await.status,
            StatusCode::NOT_FOUND,
            "{slug}"
        );
    }
}

#[tokio::test]
async fn a_file_is_exported_and_imported_back() {
    let ctx = setup().await;
    let mut data = translated();
    data["steps"][0]["code"] =
        json!({ "language": "yaml", "text": "kind: Pod\nmetadata:\n  name: \"on\"" });
    data["sources"] = json!([{ "title": "Docs", "url": "https://kubernetes.io/docs/" }]);
    data["lastChecked"] = json!("2026-12-23");
    let id = ctx.create("walk", data.clone()).await;
    let before = ctx.get(&format!("{VISUALS}/{id}")).await.json["working"]["data"].clone();

    for format in ["yaml", "json"] {
        let export = ctx
            .get(&format!("{VISUALS}/{id}/export?format={format}"))
            .await;
        assert_eq!(export.status, StatusCode::OK, "{}", export.json);
        assert_eq!(export.json["slug"], "walk");
        assert_eq!(export.json["format"], format);
        let source = export.json["source"].as_str().unwrap();
        // Into the same visual lesson: the draft is replaced by the same document.
        let imported = ctx
            .post(&format!("{VISUALS}/import"), json!({ "source": source }))
            .await;
        assert_eq!(
            imported.status,
            StatusCode::OK,
            "{format}: {}",
            imported.json
        );
        assert_eq!(imported.json["id"], id.to_string());
        assert_eq!(imported.json["working"]["data"], before, "{format}");
        // Under another slug: a new visual lesson with the same document, as a draft.
        let renamed = source.replacen("walk", &format!("copy-{format}"), 1);
        let copy = ctx
            .post(&format!("{VISUALS}/import"), json!({ "source": renamed }))
            .await;
        assert_eq!(copy.status, StatusCode::CREATED, "{format}: {}", copy.json);
        assert_eq!(copy.json["slug"], format!("copy-{format}"));
        assert_eq!(copy.json["working"]["state"], "draft");
        assert_eq!(copy.json["working"]["data"], before, "{format}");
        assert!(copy.json["published"].is_null());
    }
    let default = ctx.get(&format!("{VISUALS}/{id}/export")).await;
    assert_eq!(default.json["format"], "yaml");
    assert!(
        default.json["source"]
            .as_str()
            .unwrap()
            .starts_with("slug: walk\ndata:\n")
    );
    let bad = ctx.get(&format!("{VISUALS}/{id}/export?format=xml")).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);

    // An import over a submitted working copy makes it a draft again; what is published stays.
    ctx.publish(id).await;
    let export = ctx.get(&format!("{VISUALS}/{id}/export")).await;
    assert_eq!(export.status, StatusCode::OK, "the published revision");
    let source = export.json["source"].as_str().unwrap().to_owned();
    assert_eq!(ctx.save(id, data).await.status, StatusCode::OK);
    assert_eq!(
        ctx.act(id, "submit", json!({})).await.status,
        StatusCode::OK
    );
    let imported = ctx
        .post(&format!("{VISUALS}/import"), json!({ "source": source }))
        .await;
    assert_eq!(imported.json["working"]["state"], "draft");
    assert_eq!(imported.json["published"]["number"], 1);

    // The NetworkPolicy lesson of the repository: imported as a draft, never published.
    let imported = ctx
        .post(
            &format!("{VISUALS}/import"),
            json!({ "source": NETWORK_POLICY }),
        )
        .await;
    assert_eq!(imported.status, StatusCode::CREATED, "{}", imported.json);
    assert_eq!(imported.json["slug"], "network-policy");
    let working = &imported.json["working"];
    assert_eq!(working["state"], "draft");
    assert_eq!(working["data"]["steps"].as_array().unwrap().len(), 6);
    for language in ["uz", "ru", "en"] {
        assert_eq!(
            working["languages"][language]["present"], true,
            "{language}"
        );
    }
    assert!(imported.json["published"].is_null());
    assert_eq!(
        ctx.read("network-policy", "uz").await.status,
        StatusCode::NOT_FOUND
    );
    let audit = ctx.audit().await;
    assert_eq!(
        audit.iter().filter(|(a, _)| a == "visual.import").count(),
        6
    );
    assert_eq!(audit.last().unwrap().0, "visual.import");
}

#[tokio::test]
async fn the_lab_of_the_last_step_must_exist_and_is_shown_when_published() {
    let ctx = setup().await;
    let mut data = document();
    data["labTemplate"] = json!("netpol-demo");
    // A draft may name a lab that is made next.
    let id = ctx.create("demo", data).await;
    ctx.show_in_docs(id, "demo").await;
    for action in ["submit", "publish"] {
        let res = ctx.act(id, action, json!({})).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{action}");
        assert_eq!(
            fields(&res),
            [problem("/data/labTemplate", "reference")],
            "{action}"
        );
    }
    ctx.labs.set("netpol-demo", "NetworkPolicy lab", false);
    ctx.publish(id).await;
    let read = ctx.read("demo", "uz").await;
    assert!(
        read.json["labTemplate"].is_null(),
        "learners cannot start it"
    );
    ctx.labs.set("netpol-demo", "NetworkPolicy lab", true);
    let read = ctx.read("demo", "uz").await;
    assert_eq!(
        read.json["labTemplate"],
        json!({ "id": "netpol-demo", "title": "NetworkPolicy lab" })
    );
}

#[tokio::test]
async fn a_visual_lesson_in_a_course() {
    let ctx = setup().await;
    let visual = ctx.create("policy-walk", translated()).await;
    let mut course = NewCourse::sample("net-course")
        .plan(Plan::Pro)
        .status(ContentStatus::Draft);
    course.modules = vec![vec![NewLesson::new("intro", LessonKind::Video)]];
    let course = insert_course(&ctx.db.pool, &course).await;
    let module = course.module_ids[0];
    let lessons_uri = format!("/api/v1/admin/modules/{module}/lessons");

    // A visual lesson of a course points at a visual lesson that exists.
    let unknown = ctx
        .post(
            &lessons_uri,
            json!({
                "title": "Vizual dars",
                "content": { "kind": "visual", "visualId": Uuid::now_v7() }
            }),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&unknown), [problem("content.visualId", "reference")]);
    let created = ctx
        .post(
            &lessons_uri,
            json!({
                "title": "NetworkPolicy qanday ishlaydi",
                "slug": "policy",
                "content": { "kind": "visual", "visualId": visual }
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.json);
    assert_eq!(
        created.json["content"],
        json!({ "kind": "visual", "visualId": visual })
    );
    let lesson: Uuid = created.json["id"].as_str().unwrap().parse().unwrap();
    let lesson_uri = format!("/api/v1/admin/lessons/{lesson}");
    assert_eq!(ctx.get(VISUALS).await.json[0]["lessons"], 1);

    // The kind is fixed; the visual lesson it shows can change.
    let other_kind = ctx
        .send(
            Method::PATCH,
            &lesson_uri,
            Some(json!({ "content": { "kind": "video", "durationSeconds": 60 } })),
        )
        .await;
    assert_eq!(other_kind.status, StatusCode::CONFLICT);
    let none = ctx
        .send(
            Method::PATCH,
            &lesson_uri,
            Some(json!({ "content": { "kind": "visual" } })),
        )
        .await;
    assert_eq!(none.status, StatusCode::OK, "{}", none.json);
    assert_eq!(
        none.json["content"],
        json!({ "kind": "visual", "visualId": null })
    );

    // A course is not published while its visual lesson shows nothing published.
    let course_uri = format!("/api/v1/admin/courses/{}", course.id);
    let publish_course = || {
        ctx.send(
            Method::PATCH,
            &course_uri,
            Some(json!({ "status": "published" })),
        )
    };
    let refused = publish_course().await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "nothing chosen"
    );
    let chosen = ctx
        .send(
            Method::PATCH,
            &lesson_uri,
            Some(json!({ "content": { "kind": "visual", "visualId": visual } })),
        )
        .await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.json);
    let refused = publish_course().await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a draft only"
    );
    assert!(
        refused.json["detail"]
            .as_str()
            .unwrap()
            .contains("nashr qilingan vizual dars"),
        "{}",
        refused.json
    );
    ctx.publish(visual).await;
    let published = publish_course().await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    // In a published course a visual lesson cannot lose what it shows.
    let unpublished = ctx.create("unpublished", document()).await;
    for content in [
        json!({ "kind": "visual" }),
        json!({ "kind": "visual", "visualId": unpublished }),
    ] {
        let res = ctx
            .send(
                Method::PATCH,
                &lesson_uri,
                Some(json!({ "content": content })),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.json);
    }
    assert_eq!(
        ctx.get(&lesson_uri).await.json["content"]["visualId"],
        visual.to_string(),
        "the refused change was rolled back"
    );

    // The course is paid: without an account the visual lesson is read through its course only.
    assert_eq!(
        ctx.read("policy-walk", "uz").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ctx.read("unpublished", "uz").await.status,
        StatusCode::NOT_FOUND
    );

    // The learner: enrolled with a plan that includes the course.
    let learner = Uuid::now_v7();
    let token = ctx.issuer.token(learner, &["student"]);
    let view_uri = "/api/v1/me/learning/courses/net-course/lessons/policy";
    let visual_uri = format!("{view_uri}/visual");
    assert_eq!(
        ctx.client.get(&visual_uri, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let enroll = || {
        ctx.client.json(
            Method::POST,
            "/api/v1/enrollments",
            Some(&token),
            Some(json!({ "courseSlug": "net-course" })),
        )
    };
    assert_eq!(enroll().await.status, StatusCode::PAYMENT_REQUIRED);
    assert_ne!(
        ctx.client.get(&visual_uri, Some(&token)).await.status,
        StatusCode::OK,
        "not enrolled"
    );
    ctx.plans.0.lock().unwrap().insert(learner, Plan::Pro);
    let enrolled = enroll().await;
    assert!(enrolled.status.is_success(), "{}", enrolled.json);

    let view = ctx.client.get(view_uri, Some(&token)).await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.json);
    assert_eq!(view.json["lesson"]["kind"], "visual");
    assert_eq!(view.json["lesson"]["done"], false);
    assert_eq!(view.json["visual"], json!({ "slug": "policy-walk" }));
    assert_eq!(view.json["blocks"], json!([]));
    let intro = ctx
        .client
        .get(
            "/api/v1/me/learning/courses/net-course/lessons/intro",
            Some(&token),
        )
        .await;
    assert!(intro.json["visual"].is_null(), "a video lesson");

    let document = ctx
        .client
        .in_language("ru")
        .get(&visual_uri, Some(&token))
        .await;
    assert_eq!(document.status, StatusCode::OK, "{}", document.json);
    assert_eq!(document.json["slug"], "policy-walk");
    assert_eq!(document.json["locale"], "ru");
    assert_eq!(document.json["title"], "Заголовок");
    assert_eq!(document.json["steps"].as_array().unwrap().len(), 2);
    let not_visual = ctx
        .client
        .get(
            "/api/v1/me/learning/courses/net-course/lessons/intro/visual",
            Some(&token),
        )
        .await;
    assert_eq!(not_visual.status, StatusCode::NOT_FOUND);

    // The client reports the last step; the completion counts like a text lesson's.
    let progress = ctx
        .client
        .json(
            Method::PUT,
            &format!("/api/v1/lessons/{lesson}/progress"),
            Some(&token),
            Some(json!({ "status": "completed" })),
        )
        .await;
    assert_eq!(progress.status, StatusCode::OK, "{}", progress.json);
    assert_eq!(progress.json["status"], "completed");
    assert_eq!(progress.json["verified"], true);
    let view = ctx.client.get(view_uri, Some(&token)).await;
    assert_eq!(view.json["lesson"]["done"], true);
    let learn = ctx
        .client
        .get("/api/v1/me/learning/courses/net-course", Some(&token))
        .await;
    assert_eq!(learn.json["progress"], 50, "one of two lessons");
    let (kind, verified_by): (String, Option<String>) = sqlx::query_as(
        "SELECT lesson_kind, verified_by FROM learning.lesson_progress \
         WHERE user_id = $1 AND lesson_id = $2",
    )
    .bind(learner)
    .bind(lesson)
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), verified_by.as_deref()),
        ("visual", Some("client"))
    );
    let events: Vec<(Value,)> = sqlx::query_as(
        "SELECT payload FROM learning.outbox WHERE payload::text LIKE '%' || $1 || '%'",
    )
    .bind(lesson.to_string())
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(events.len(), 1, "lesson.completed once");
    assert!(
        events[0].0.to_string().contains(r#""lessonKind":"visual""#),
        "{}",
        events[0].0
    );

    // The same visual lesson in a published free course: open to everyone.
    let mut free = NewCourse::sample("free-course");
    free.modules = vec![vec![NewLesson::new("intro", LessonKind::Video)]];
    let free = insert_course(&ctx.db.pool, &free).await;
    let added = ctx
        .post(
            &format!("/api/v1/admin/modules/{}/lessons", free.module_ids[0]),
            json!({
                "title": "Vizual dars",
                "content": { "kind": "visual", "visualId": visual }
            }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.json);
    let read = ctx.read("policy-walk", "en").await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.json);
    assert_eq!(read.json["title"], "Title");
    assert_eq!(ctx.get(VISUALS).await.json[0]["lessons"], 2);

    // What other content asks about a visual lesson.
    assert!(ctx.visuals.exists(visual).await.unwrap());
    assert!(!ctx.visuals.exists(Uuid::now_v7()).await.unwrap());
    let names = ctx
        .visuals
        .names(
            &[visual, unpublished, Uuid::now_v7()],
            platform::i18n::Locale::Ru,
        )
        .await
        .unwrap();
    assert_eq!(names.len(), 2);
    assert_eq!(names[&visual].slug, "policy-walk");
    assert_eq!(names[&visual].title.as_deref(), Some("Заголовок"));
    assert!(names[&visual].published && !names[&unpublished].published);

    let actions: Vec<String> = audit_actions(&ctx.db.pool)
        .await
        .into_iter()
        .map(|(a, _)| a)
        .collect();
    assert_eq!(actions.iter().filter(|a| *a == "lesson.create").count(), 2);
}

/// Saves `blocks` as the Uzbek text of a lesson and publishes it.
async fn publish_lesson_text(ctx: &Ctx, lesson: Uuid, blocks: Value) {
    let uri = format!("/api/v1/admin/content/lessons/{lesson}/uz");
    let saved = ctx
        .send(
            Method::PUT,
            &format!("{uri}/draft"),
            Some(json!({ "title": "Matnli dars", "blocks": blocks })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    let published = ctx
        .send(Method::POST, &format!("{uri}/publish"), None)
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
}

#[tokio::test]
async fn a_visual_lesson_is_public_only_where_a_public_text_shows_it() {
    let ctx = setup().await;
    // Published, and nothing shows it: nobody reads it without an account.
    let walk = ctx.create("walk", translated()).await;
    ctx.publish(walk).await;
    assert_eq!(ctx.read("walk", "uz").await.status, StatusCode::NOT_FOUND);

    // A docs page shows it (inside a tab): only once the page is published.
    let page = ctx.docs_page(walk, "walk-page").await;
    assert_eq!(ctx.read("walk", "uz").await.status, StatusCode::NOT_FOUND);
    let published = ctx
        .send(
            Method::POST,
            &format!("/api/v1/admin/content/docs/{page}/uz/publish"),
            None,
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    let read = ctx.read("walk", "ru").await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.json);
    assert_eq!(read.json["title"], "Заголовок");
    // The page's readers get the slug and title with the block.
    let docs = ctx
        .client
        .get("/api/v1/docs/page?path=walk-page", None)
        .await;
    assert_eq!(docs.status, StatusCode::OK, "{}", docs.json);
    assert!(
        docs.body
            .windows(br#""slug":"walk""#.len())
            .any(|w| w == br#""slug":"walk""#),
        "{}",
        docs.json
    );

    // A text lesson of a paid course shows another one: its learners only.
    let paid = ctx.create("paid-walk", document()).await;
    let mut course = NewCourse::sample("pro-course").plan(Plan::Pro);
    course.modules = vec![vec![NewLesson::new("matn", LessonKind::Text)]];
    let course = insert_course(&ctx.db.pool, &course).await;
    let blocks = json!([paragraph("Matn."), { "type": "visual", "visualId": paid }]);
    publish_lesson_text(&ctx, course.lesson_ids[0], blocks.clone()).await;
    assert_eq!(
        ctx.read("paid-walk", "uz").await.status,
        StatusCode::NOT_FOUND,
        "nothing of it is published"
    );
    ctx.publish(paid).await;
    assert_eq!(
        ctx.read("paid-walk", "uz").await.status,
        StatusCode::NOT_FOUND,
        "read through the course"
    );

    let learner = Uuid::now_v7();
    let token = ctx.issuer.token(learner, &["student"]);
    let lesson_uri = "/api/v1/me/learning/courses/pro-course/lessons/matn";
    let embedded = format!("{lesson_uri}/visuals/paid-walk");
    assert_eq!(
        ctx.client.get(&embedded, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_ne!(
        ctx.client.get(&embedded, Some(&token)).await.status,
        StatusCode::OK,
        "not enrolled"
    );
    ctx.plans.0.lock().unwrap().insert(learner, Plan::Pro);
    let enrolled = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/enrollments",
            Some(&token),
            Some(json!({ "courseSlug": "pro-course" })),
        )
        .await;
    assert!(enrolled.status.is_success(), "{}", enrolled.json);
    let view = ctx.client.get(lesson_uri, Some(&token)).await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.json);
    assert!(view.json["visual"].is_null(), "a text lesson");
    assert_eq!(
        view.json["content"][1],
        json!({ "type": "visual", "visualId": paid, "slug": "paid-walk", "title": "Sarlavha" })
    );
    let read = ctx.client.get(&embedded, Some(&token)).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.json);
    assert_eq!(read.json["slug"], "paid-walk");
    assert_eq!(read.json["steps"].as_array().unwrap().len(), 2);
    for (what, uri) in [
        (
            "a visual lesson the lesson does not show",
            format!("{lesson_uri}/visuals/walk"),
        ),
        (
            "no such visual lesson",
            format!("{lesson_uri}/visuals/nothing"),
        ),
        (
            "the lesson is not a visual lesson",
            format!("{lesson_uri}/visual"),
        ),
    ] {
        let res = ctx.client.get(&uri, Some(&token)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{what}");
    }

    // The same block in a lesson of a published free course opens it to everyone.
    let mut free = NewCourse::sample("free-course");
    free.modules = vec![vec![NewLesson::new("matn", LessonKind::Text)]];
    let free = insert_course(&ctx.db.pool, &free).await;
    publish_lesson_text(&ctx, free.lesson_ids[0], blocks).await;
    let read = ctx.read("paid-walk", "uz").await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.json);
    assert_eq!(read.json["title"], "Sarlavha");
    // A draft of a free course is not public yet.
    let hidden = ctx.create("hidden-walk", document()).await;
    ctx.publish(hidden).await;
    let mut draft = NewCourse::sample("draft-course").status(ContentStatus::Draft);
    draft.modules = vec![vec![NewLesson::new("matn", LessonKind::Text)]];
    let draft = insert_course(&ctx.db.pool, &draft).await;
    publish_lesson_text(
        &ctx,
        draft.lesson_ids[0],
        json!([{ "type": "visual", "visualId": hidden }]),
    )
    .await;
    assert_eq!(
        ctx.read("hidden-walk", "uz").await.status,
        StatusCode::NOT_FOUND
    );

    // A block that names no visual lesson is refused when the text is published.
    let uri = format!("/api/v1/admin/content/lessons/{}/uz", free.lesson_ids[0]);
    let detail = ctx.get(&uri).await;
    assert!(detail.json["working"].is_null(), "{}", detail.json);
    let saved = ctx
        .send(
            Method::PUT,
            &format!("{uri}/draft"),
            Some(json!({ "title": "Matnli dars", "blocks": [
                { "type": "visual", "visualId": Uuid::now_v7() }] })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    let refused = ctx
        .send(Method::POST, &format!("{uri}/publish"), None)
        .await;
    assert_eq!(
        fields(&refused),
        [problem("/blocks/0/visualId", "reference")]
    );
}

const TEACH: &str = "/api/v1/teach/visual-lessons";
const TEACHER: &[&str] = &["student", "staff", "teacher"];

#[tokio::test]
async fn a_teacher_writes_visual_lessons_and_an_administrator_publishes_them() {
    let ctx = setup().await;
    let teacher = Uuid::now_v7();
    let token = ctx.issuer.token(teacher, TEACHER);
    let teach = |method: Method, uri: String, body: Option<Value>| {
        let token = token.clone();
        let client = &ctx.client;
        async move { client.json(method, &uri, Some(&token), body).await }
    };

    let created = teach(
        Method::POST,
        TEACH.to_owned(),
        Some(json!({ "slug": "my-walk", "data": document() })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.json);
    assert_eq!(created.json["working"]["state"], "draft");
    assert_eq!(created.json["working"]["createdBy"], teacher.to_string());
    let id: Uuid = created.json["id"].as_str().unwrap().parse().unwrap();
    let foreign = ctx.create("admins-walk", document()).await;
    let revision = Uuid::now_v7();

    // Who reaches the teacher's routes.
    let routes = |id: Uuid| -> Vec<(Method, String, Option<Value>)> {
        vec![
            (Method::GET, TEACH.to_owned(), None),
            (
                Method::POST,
                TEACH.to_owned(),
                Some(json!({ "slug": "another" })),
            ),
            (Method::GET, format!("{TEACH}/schema"), None),
            (
                Method::POST,
                format!("{TEACH}/validate"),
                Some(json!({ "data": document() })),
            ),
            (Method::GET, format!("{TEACH}/{id}"), None),
            (
                Method::PUT,
                format!("{TEACH}/{id}/draft"),
                Some(json!({ "data": document() })),
            ),
            (Method::DELETE, format!("{TEACH}/{id}/draft"), None),
            (
                Method::POST,
                format!("{TEACH}/{id}/submit"),
                Some(json!({})),
            ),
            (
                Method::GET,
                format!("{TEACH}/{id}/revisions/{revision}"),
                None,
            ),
            (
                Method::POST,
                format!("{TEACH}/{id}/revisions/{revision}/restore"),
                None,
            ),
            (Method::GET, format!("{TEACH}/{id}/export"), None),
        ]
    };
    let outsiders: [(&str, &[&str]); 4] = [
        ("learner", &["student"]),
        ("moderator", &["student", "staff", "moderator"]),
        ("content editor", &["student", "staff", "content-editor"]),
        ("administrator", &["student", "staff", ADMIN_ROLE]),
    ];
    for (method, uri, body) in routes(id) {
        let anonymous = ctx
            .client
            .json(method.clone(), &uri, None, body.clone())
            .await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        for (who, roles) in outsiders {
            let other = ctx.issuer.token(Uuid::now_v7(), roles);
            let res = ctx
                .client
                .json(method.clone(), &uri, Some(&other), body.clone())
                .await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "{who}: {method} {uri}");
        }
    }
    // Another teacher, and this teacher on a visual lesson an administrator created: 404 on
    // everything that names it.
    let other_teacher = ctx.issuer.token(Uuid::now_v7(), TEACHER);
    for (target, caller) in [(id, &other_teacher), (foreign, &token)] {
        for (method, uri, body) in routes(target).into_iter().skip(4) {
            let res = ctx
                .client
                .json(method.clone(), &uri, Some(caller), body)
                .await;
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{method} {uri}");
        }
    }
    let mine = teach(Method::GET, TEACH.to_owned(), None).await;
    assert_eq!(mine.json.as_array().unwrap().len(), 1, "{}", mine.json);
    assert_eq!(mine.json[0]["slug"], "my-walk");
    assert_eq!(
        ctx.client.get(TEACH, Some(&other_teacher)).await.json,
        json!([])
    );
    let schema = teach(Method::GET, format!("{TEACH}/schema"), None).await;
    assert_eq!(&schema.json, catalog::visual::schema());
    let mut broken = document();
    broken["scene"]["links"][0]["to"] = json!("ghost");
    let checked = teach(
        Method::POST,
        format!("{TEACH}/validate"),
        Some(json!({ "data": broken })),
    )
    .await;
    assert_eq!(
        fields(&checked),
        [problem("/data/scene/links/0/to", "reference")]
    );

    // A teacher never reaches the administrator's routes: no publish, no return, no review list.
    for (method, uri, body) in [
        (
            Method::POST,
            format!("{VISUALS}/{id}/publish"),
            Some(json!({})),
        ),
        (
            Method::POST,
            format!("{VISUALS}/{id}/return"),
            Some(json!({ "note": "x" })),
        ),
        (Method::GET, format!("{VISUALS}/review"), None),
        (Method::GET, format!("{VISUALS}/{id}"), None),
        (
            Method::POST,
            format!("{VISUALS}/import"),
            Some(json!({ "source": NETWORK_POLICY })),
        ),
    ] {
        let res = teach(method.clone(), uri.clone(), body).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{method} {uri}");
    }
    for action in ["publish", "return"] {
        let res = teach(
            Method::POST,
            format!("{TEACH}/{id}/{action}"),
            Some(json!({})),
        )
        .await;
        assert!(
            res.status == StatusCode::NOT_FOUND || res.status == StatusCode::METHOD_NOT_ALLOWED,
            "{action}: {}",
            res.status
        );
    }

    // The teacher edits and submits; a submitted copy is closed to its author.
    let detail = teach(Method::GET, format!("{TEACH}/{id}"), None).await;
    let base = detail.json["working"]["updatedAt"].clone();
    let mut second = document();
    second["title"]["uz"] = json!("Oʻqituvchi darsi");
    let saved = teach(
        Method::PUT,
        format!("{TEACH}/{id}/draft"),
        Some(json!({ "data": second, "baseUpdatedAt": base })),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    let stale = teach(
        Method::PUT,
        format!("{TEACH}/{id}/draft"),
        Some(json!({ "data": second, "baseUpdatedAt": base })),
    )
    .await;
    assert_eq!(stale.json["code"], "stale-draft");
    assert_eq!(ctx.get(&format!("{VISUALS}/review")).await.json, json!([]));
    let submitted = teach(
        Method::POST,
        format!("{TEACH}/{id}/submit"),
        Some(json!({})),
    )
    .await;
    assert_eq!(submitted.status, StatusCode::OK, "{}", submitted.json);
    assert_eq!(submitted.json["state"], "submitted");
    assert_eq!(submitted.json["submittedBy"], teacher.to_string());
    for (method, action, body) in [
        (
            Method::PUT,
            "draft",
            Some(json!({ "data": document(), "baseUpdatedAt": submitted.json["updatedAt"] })),
        ),
        (Method::DELETE, "draft", None),
        (Method::POST, "submit", Some(json!({}))),
    ] {
        let res = teach(method.clone(), format!("{TEACH}/{id}/{action}"), body).await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{method} {action}");
        assert_eq!(res.json["code"], "submitted", "{method} {action}");
    }

    // The administrator sees it in the review list, returns it, and the teacher goes on.
    let queue = ctx.get(&format!("{VISUALS}/review")).await;
    assert_eq!(queue.status, StatusCode::OK, "{}", queue.json);
    assert_eq!(
        queue.json,
        json!([{
            "id": id,
            "slug": "my-walk",
            "revision": submitted.json["id"],
            "title": "Oʻqituvchi darsi",
            "first": true,
            "submittedBy": teacher,
            "submittedAt": submitted.json["submittedAt"],
        }])
    );
    let returned = ctx
        .act(id, "return", json!({ "note": "Tavsifni toʻldiring." }))
        .await;
    assert_eq!(returned.status, StatusCode::OK, "{}", returned.json);
    assert_eq!(ctx.get(&format!("{VISUALS}/review")).await.json, json!([]));
    let detail = teach(Method::GET, format!("{TEACH}/{id}"), None).await;
    assert_eq!(detail.json["working"]["state"], "draft");
    assert_eq!(detail.json["working"]["reviewNote"], "Tavsifni toʻldiring.");
    let saved = teach(
        Method::PUT,
        format!("{TEACH}/{id}/draft"),
        Some(json!({ "data": second, "baseUpdatedAt": detail.json["working"]["updatedAt"] })),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.json);
    let resubmitted = teach(
        Method::POST,
        format!("{TEACH}/{id}/submit"),
        Some(json!({})),
    )
    .await;
    assert_eq!(resubmitted.status, StatusCode::OK, "{}", resubmitted.json);

    // A lesson of a course the teacher is assigned to shows the visual lesson. Learners see it
    // when an administrator has published the visual lesson and then the lesson's Uzbek text.
    let mut course = NewCourse::sample("net-course");
    course.modules = vec![vec![NewLesson::new("intro", LessonKind::Video)]];
    let course = insert_course(&ctx.db.pool, &course).await;
    let lessons_uri = format!("/api/v1/teach/content/courses/{}/lessons", course.id);
    let new_lesson = |visual: Option<Uuid>| {
        let mut body = json!({
            "moduleId": course.module_ids[0], "kind": "visual", "title": "Vizual dars"
        });
        if let Some(visual) = visual {
            body["visualId"] = json!(visual);
        }
        body
    };
    let unassigned = teach(
        Method::POST,
        lessons_uri.clone(),
        Some(new_lesson(Some(id))),
    )
    .await;
    assert_eq!(unassigned.status, StatusCode::NOT_FOUND);
    let assigned = ctx
        .send(
            Method::PUT,
            &format!("/api/v1/admin/courses/{}/teachers", course.id),
            Some(json!({ "userIds": [teacher] })),
        )
        .await;
    assert_eq!(assigned.status, StatusCode::OK, "{}", assigned.json);
    let missing = teach(Method::POST, lessons_uri.clone(), Some(new_lesson(None))).await;
    assert_eq!(fields(&missing), [problem("visualId", "required")]);
    for visual in [foreign, Uuid::now_v7()] {
        let res = teach(
            Method::POST,
            lessons_uri.clone(),
            Some(new_lesson(Some(visual))),
        )
        .await;
        assert_eq!(fields(&res), [problem("visualId", "reference")]);
    }
    let on_text = teach(
        Method::POST,
        lessons_uri.clone(),
        Some(json!({
            "moduleId": course.module_ids[0], "kind": "text", "title": "Matn", "visualId": id
        })),
    )
    .await;
    assert_eq!(fields(&on_text), [problem("visualId", "unknown")]);
    let made = teach(
        Method::POST,
        lessons_uri.clone(),
        Some(new_lesson(Some(id))),
    )
    .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    let lesson: Uuid = made.json["id"].as_str().unwrap().parse().unwrap();
    let (kind, visual_id): (String, Option<Uuid>) =
        sqlx::query_as("SELECT kind, visual_id FROM catalog.lessons WHERE id = $1")
            .bind(lesson)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!((kind.as_str(), visual_id), ("visual", Some(id)));
    assert_eq!(mine_lessons(&ctx, &token).await, 1);
    let lesson_text = format!("/api/v1/teach/content/lessons/{lesson}/uz");
    let sent = teach(Method::POST, format!("{lesson_text}/submit"), None).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.json);

    let learner = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let enrolled = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/enrollments",
            Some(&learner),
            Some(json!({ "courseSlug": "net-course" })),
        )
        .await;
    assert!(enrolled.status.is_success(), "{}", enrolled.json);
    let view_uri = "/api/v1/me/learning/courses/net-course/lessons/vizual-dars";
    assert_eq!(
        ctx.client.get(view_uri, Some(&learner)).await.status,
        StatusCode::NOT_FOUND,
        "the lesson's text is not published"
    );
    let admin_text = format!("/api/v1/admin/content/lessons/{lesson}/uz");
    let early = ctx
        .send(Method::POST, &format!("{admin_text}/publish"), None)
        .await;
    assert_eq!(
        early.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        early.json
    );
    assert!(
        early.json["detail"]
            .as_str()
            .unwrap()
            .contains("vizual dars"),
        "{}",
        early.json
    );
    let one = ctx.publish(id).await;
    assert_eq!(one["number"], 1);
    assert_eq!(one["createdBy"], teacher.to_string());
    let published = ctx
        .send(Method::POST, &format!("{admin_text}/publish"), None)
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    let view = ctx.client.get(view_uri, Some(&learner)).await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.json);
    assert_eq!(view.json["lesson"]["kind"], "visual");
    assert_eq!(view.json["visual"], json!({ "slug": "my-walk" }));
    let shown = ctx
        .client
        .get(&format!("{view_uri}/visual"), Some(&learner))
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.json);
    assert_eq!(shown.json["title"], "Oʻqituvchi darsi");
    // The course is free and published, so the visual lesson is public now.
    assert_eq!(ctx.read("my-walk", "uz").await.status, StatusCode::OK);

    // After the publication the teacher starts the next draft; the administrator publishes
    // their own change; the teacher restores only what they wrote.
    let mut third = document();
    third["title"]["uz"] = json!("Administrator tahriri");
    assert_eq!(ctx.save(id, third).await.status, StatusCode::OK);
    let two = ctx.publish(id).await;
    assert_eq!(two["number"], 2);
    let restore = |revision: &Value| {
        let uri = format!(
            "{TEACH}/{id}/revisions/{}/restore",
            revision.as_str().unwrap()
        );
        teach(Method::POST, uri, None)
    };
    let not_mine = restore(&two["id"]).await;
    assert_eq!(not_mine.status, StatusCode::FORBIDDEN, "{}", not_mine.json);
    let restored = restore(&one["id"]).await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.json);
    assert_eq!(restored.json["state"], "draft");
    assert_eq!(restored.json["data"]["title"]["uz"], "Oʻqituvchi darsi");
    let old = teach(
        Method::GET,
        format!("{TEACH}/{id}/revisions/{}", two["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(old.json["data"]["title"]["uz"], "Administrator tahriri");
    let export = teach(
        Method::GET,
        format!("{TEACH}/{id}/export?format=json"),
        None,
    )
    .await;
    assert_eq!(export.status, StatusCode::OK, "{}", export.json);
    assert_eq!(export.json["slug"], "my-walk");
    let discarded = teach(Method::DELETE, format!("{TEACH}/{id}/draft"), None).await;
    assert_eq!(discarded.status, StatusCode::NO_CONTENT);
    assert_eq!(
        ctx.read("my-walk", "uz").await.json["title"],
        "Administrator tahriri"
    );

    // The audit trail says who acted as a teacher.
    let entries: Vec<(String, Uuid, Value)> = sqlx::query_as(
        "SELECT action, actor_id, details FROM admin.audit_log \
         WHERE target = $1 ORDER BY id",
    )
    .bind(format!("visual:{id}"))
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    let trail: Vec<(&str, bool)> = entries
        .iter()
        .map(|(action, actor, details)| {
            assert_eq!(*actor == teacher, details["as"] == "teacher", "{action}");
            (action.as_str(), *actor == teacher)
        })
        .collect();
    assert_eq!(
        trail,
        [
            ("visual.create", true),
            ("visual.draft_save", true),
            ("visual.submit", true),
            ("visual.return", false),
            ("visual.draft_save", true),
            ("visual.submit", true),
            ("visual.publish", false),
            ("visual.draft_save", false),
            ("visual.publish", false),
            ("visual.restore", true),
            ("visual.draft_discard", true),
        ]
    );
}

/// How many lessons use the teacher's only visual lesson, as their list says.
async fn mine_lessons(ctx: &Ctx, token: &str) -> i64 {
    let mine = ctx.client.get(TEACH, Some(token)).await;
    mine.json[0]["lessons"].as_i64().unwrap()
}
