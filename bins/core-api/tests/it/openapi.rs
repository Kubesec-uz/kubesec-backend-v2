//! The committed `api/openapi.json` must match the code. Regenerate with `make openapi`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[test]
fn committed_openapi_is_current() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/openapi.json");
    let generated = core_api::openapi::document_json().unwrap();
    if std::env::var_os("UPDATE_OPENAPI").is_some() {
        std::fs::write(path, &generated).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        committed == generated,
        "api/openapi.json is stale: run `make openapi` (or UPDATE_OPENAPI=1 cargo test -p core-api --test it openapi::)"
    );
}

#[test]
fn document_is_openapi_3_1_with_bearer_auth() {
    let doc: serde_json::Value =
        serde_json::from_str(&core_api::openapi::document_json().unwrap()).unwrap();
    assert!(doc["openapi"].as_str().unwrap().starts_with("3.1"));
    assert_eq!(
        doc["components"]["securitySchemes"]["bearer"]["scheme"],
        "bearer"
    );
    assert!(doc["components"]["schemas"]["Problem"].is_object());
}

/// Generated clients use these values, so they must be the serialized ones, not Rust names.
#[test]
fn enum_values_are_machine_keys() {
    fn check(value: &serde_json::Value, path: &str) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(serde_json::Value::Array(values)) = map.get("enum") {
                    for v in values.iter().filter_map(|v| v.as_str()) {
                        assert!(
                            !v.starts_with(|c: char| c.is_ascii_uppercase()),
                            "{path}: enum value {v:?} looks like a Rust variant name"
                        );
                    }
                }
                for (key, child) in map {
                    check(child, &format!("{path}/{key}"));
                }
            }
            serde_json::Value::Array(items) => {
                for child in items {
                    check(child, path);
                }
            }
            _ => {}
        }
    }
    let doc: serde_json::Value =
        serde_json::from_str(&core_api::openapi::document_json().unwrap()).unwrap();
    check(&doc, "");
}

#[test]
fn operation_ids_are_unique() {
    let doc: serde_json::Value =
        serde_json::from_str(&core_api::openapi::document_json().unwrap()).unwrap();
    let mut seen = std::collections::HashSet::new();
    for path in doc["paths"].as_object().unwrap().values() {
        for operation in path.as_object().unwrap().values() {
            if let Some(id) = operation["operationId"].as_str() {
                assert!(seen.insert(id.to_owned()), "{id} is used twice");
            }
        }
    }
    assert!(seen.len() > 50);
}
