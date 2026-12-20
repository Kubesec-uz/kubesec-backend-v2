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

/// A Rust variant name is UpperCamelCase (`LabRuntime`, `Running`). Serialized values are kebab or
/// snake case, or, like the session's `errorCode` values (`LAB-RUNTIME`, D-165), upper-case words
/// joined by hyphens.
fn looks_like_variant(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_uppercase())
        && value.chars().all(|c| c.is_ascii_alphanumeric())
        && value.chars().any(|c| c.is_ascii_lowercase())
}

#[test]
fn a_variant_name_is_told_from_a_wire_code() {
    assert!(looks_like_variant("LabRuntime"));
    assert!(looks_like_variant("Running"));
    assert!(!looks_like_variant("LAB-RUNTIME"));
    assert!(!looks_like_variant("lab-daily-limit"));
    assert!(!looks_like_variant("email_unverified"));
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
                            !looks_like_variant(v),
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

/// The document keeps one schema per name and each module brings its own. A reference that only
/// another module can resolve, or two different schemas of one name, would document a wrong type.
#[test]
fn modules_do_not_borrow_or_replace_schemas() {
    fn refs(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(target) = map.get("$ref").and_then(|r| r.as_str()) {
                    found.push(target.rsplit('/').next().unwrap().to_owned());
                }
                map.values().for_each(|child| refs(child, found));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|child| refs(child, found)),
            _ => {}
        }
    }
    let mut seen = std::collections::HashMap::new();
    for module in core_api::app::module_docs() {
        let doc = serde_json::to_value(module).unwrap();
        let schemas = doc["components"]["schemas"].as_object().unwrap();
        let mut used = Vec::new();
        refs(&doc, &mut used);
        for name in used {
            assert!(
                schemas.contains_key(&name),
                "{name} is not a schema of the module using it"
            );
        }
        for (name, schema) in schemas {
            let mut schema = schema.clone();
            // The same type may be described differently by each module.
            schema.as_object_mut().unwrap().remove("description");
            let first = seen.entry(name.clone()).or_insert_with(|| schema.clone());
            assert_eq!(*first, schema, "two different schemas are called {name}");
        }
    }
}
