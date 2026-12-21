//! Lab templates in the admin app (step 13, W2): validation with positions, versions, statuses, the
//! audit trail, and the seed import.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{audit_outcomes, setup};

const TEMPLATES: &str = "/api/v1/admin/labs/templates";
/// The seed lab as a new template: the file is its version 3 (D-168, D-181), and a new template
/// starts at 1.
static LOGS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    include_str!("../../../../labs/logs-find-crash.yaml").replace("version: 3", "version: 1")
});

fn source(yaml: &str) -> Option<Value> {
    Some(json!({ "source": yaml }))
}

#[tokio::test]
async fn the_editor_validates_with_positions_and_gets_the_schema() {
    let ctx = setup().await;
    let schema = ctx.get("/api/v1/admin/labs/template-schema").await;
    assert_eq!(schema.status, StatusCode::OK);
    assert_eq!(schema.json["title"], "KubeSec lab template");

    let ok = ctx
        .post(&format!("{TEMPLATES}/validate"), source(&LOGS))
        .await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.json, json!({"valid": true, "errors": [], "objects": 0}));

    let bad = LOGS.replace("kind: linux", "kind: windows");
    let found = ctx
        .post(&format!("{TEMPLATES}/validate"), source(&bad))
        .await;
    assert_eq!(found.json["valid"], false);
    let error = &found.json["errors"][0];
    assert_eq!(error["path"], "/kind", "{}", found.json);
    assert_eq!(error["line"], 14);
    assert_eq!(error["column"], 7);

    let learner = ctx.issuer.token(uuid::Uuid::now_v7(), &[]);
    let refused = ctx
        .client
        .get("/api/v1/admin/labs/template-schema", Some(&learner))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn versions_are_numbered_by_the_save_and_published_one_at_a_time() {
    let ctx = setup().await;
    let made = ctx.post(TEMPLATES, source(&LOGS)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    assert_eq!(made.json["id"], "logs-find-crash");
    assert_eq!(made.json["version"], 1);
    assert_eq!(made.json["status"], "draft");
    let taken = ctx.post(TEMPLATES, source(&LOGS)).await;
    assert_eq!(taken.status, StatusCode::CONFLICT, "the id is taken");
    assert_eq!(taken.json["code"], "lab-template-exists");

    let one = format!("{TEMPLATES}/logs-find-crash");
    let same = ctx.send(Method::PUT, &one, source(&LOGS)).await;
    assert_eq!(same.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(same.json["errors"][0]["field"], "/version", "{}", same.json);
    assert!(
        same.json["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("version must be 2")
    );
    let second = LOGS.replace("version: 1", "version: 2");
    let saved = ctx.send(Method::PUT, &one, source(&second)).await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.json);
    assert_eq!(saved.json["version"], 2);
    assert_eq!(saved.json["versions"].as_array().unwrap().len(), 2);

    let elsewhere = ctx
        .send(
            Method::PUT,
            &format!("{TEMPLATES}/other-lab"),
            source(&second),
        )
        .await;
    assert_eq!(elsewhere.status, StatusCode::UNPROCESSABLE_ENTITY);
    let ghost = LOGS.replace("id: logs-find-crash", "id: ghost-lab");
    let missing = ctx
        .send(
            Method::PUT,
            &format!("{TEMPLATES}/ghost-lab"),
            source(&ghost),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    let status = |version: u32| format!("{one}/versions/{version}/status");
    let published = ctx
        .send(
            Method::PUT,
            &status(1),
            Some(json!({"status": "published"})),
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    assert_eq!(published.json["status"], "published");
    assert!(published.json["publishedAt"].is_string());
    let next = ctx
        .send(
            Method::PUT,
            &status(2),
            Some(json!({"status": "published"})),
        )
        .await;
    assert_eq!(next.json["status"], "published");
    let first = ctx.get(&format!("{one}?version=1")).await;
    assert_eq!(
        first.json["status"], "disabled",
        "publishing disables the previous one"
    );
    let back = ctx
        .send(Method::PUT, &status(2), Some(json!({"status": "draft"})))
        .await;
    assert_eq!(back.status, StatusCode::CONFLICT);
    assert_eq!(back.json["code"], "lab-template-transition");
    let nowhere = ctx
        .send(
            Method::PUT,
            &status(9),
            Some(json!({"status": "published"})),
        )
        .await;
    assert_eq!(nowhere.status, StatusCode::NOT_FOUND);

    let listed = ctx.get(TEMPLATES).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json.as_array().unwrap().len(), 1);
    assert_eq!(listed.json[0]["version"], 2);
    assert_eq!(listed.json[0]["publishedVersion"], 2);
    assert_eq!(listed.json[0]["kind"], "linux");

    let audit = audit_outcomes(&ctx.db.pool).await;
    let row = |action: &str, target: &str, outcome: &str| {
        (action.to_owned(), target.to_owned(), outcome.to_owned())
    };
    assert_eq!(
        audit,
        vec![
            row(
                "lab.template_save",
                "lab-template:logs-find-crash@1",
                "done"
            ),
            row("lab.template_save", "lab-template:new", "failed"),
            row(
                "lab.template_save",
                "lab-template:logs-find-crash",
                "failed"
            ),
            row(
                "lab.template_save",
                "lab-template:logs-find-crash@2",
                "done"
            ),
            row("lab.template_save", "lab-template:other-lab", "failed"),
            row("lab.template_save", "lab-template:ghost-lab", "failed"),
            row(
                "lab.template_status",
                "lab-template:logs-find-crash@1",
                "done"
            ),
            row(
                "lab.template_status",
                "lab-template:logs-find-crash@2",
                "done"
            ),
            row(
                "lab.template_status",
                "lab-template:logs-find-crash@2",
                "failed"
            ),
            row(
                "lab.template_status",
                "lab-template:logs-find-crash@9",
                "failed"
            ),
        ]
    );
}

#[tokio::test]
async fn the_seed_labs_are_imported_once_as_drafts_or_published_in_development() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let seeds = u32::try_from(labs::SEED_LABS.len()).unwrap();
    assert_eq!(labs::import_seed_labs(pool, false).await.unwrap(), seeds);
    assert_eq!(
        labs::import_seed_labs(pool, true).await.unwrap(),
        0,
        "never changed"
    );
    let listed = ctx.get(TEMPLATES).await.json;
    let statuses: Vec<(&str, &str)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["id"].as_str().unwrap(), t["status"].as_str().unwrap()))
        .collect();
    assert_eq!(statuses.len(), labs::SEED_LABS.len());
    assert!(
        statuses.iter().all(|(_, status)| *status == "draft"),
        "{statuses:?}"
    );
    for id in [
        "logs-find-crash",
        "netpol-default-deny",
        "pss-fix-privileged",
    ] {
        assert!(statuses.iter().any(|(seed, _)| *seed == id), "{id}");
    }

    // The dev stack publishes the catalogue's ready labs only; a draft stays for an administrator
    // to test and publish (D-188).
    let ready: Vec<String> = labs::SEED_LABS
        .iter()
        .map(|(_, source)| labs::validate::validate(source).unwrap().template)
        .filter(|t| {
            t.catalogue
                .as_ref()
                .is_some_and(|c| c.status == labs::template::CatalogueStatus::Ready)
        })
        .map(|t| t.id)
        .collect();
    assert!(!ready.is_empty() && ready.len() < labs::SEED_LABS.len());
    let dev = setup().await;
    assert_eq!(
        labs::import_seed_labs(&dev.db.pool, true).await.unwrap(),
        seeds
    );
    let listed = dev.get(TEMPLATES).await.json;
    let statuses: Vec<(&str, &str, Option<u64>)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["id"].as_str().unwrap(),
                t["status"].as_str().unwrap(),
                t["publishedVersion"].as_u64(),
            )
        })
        .collect();
    assert_eq!(statuses.len(), labs::SEED_LABS.len());
    for (id, status, published) in &statuses {
        let wanted = if ready.iter().any(|r| r == id) {
            "published"
        } else {
            "draft"
        };
        assert_eq!(*status, wanted, "{id}");
        assert_eq!(published.is_some(), wanted == "published", "{id}");
    }
    for seed in [
        ("logs-find-crash", "draft", None),
        ("netpol-default-deny", "published", Some(3)),
        ("pss-fix-privileged", "published", Some(3)),
    ] {
        assert!(statuses.contains(&seed), "{seed:?}");
    }
}
