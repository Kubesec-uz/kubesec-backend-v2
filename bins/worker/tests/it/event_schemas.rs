//! Event contracts (spec §6): one JSON Schema (draft 2020-12) per event type and version in
//! `api/events/`, generated from the Rust payload types. The committed files must match the code;
//! regenerate with `make event-schemas`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use platform::outbox::{Actor, DomainEvent, EventEnvelope};
use platform::vocab::Plan;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/events");

fn actor_schema() -> Value {
    json!({
        "description": "Who caused the event.",
        "oneOf": [
            {
                "type": "object",
                "required": ["kind", "id"],
                "additionalProperties": false,
                "properties": {
                    "kind": {"const": "user"},
                    "id": {"type": "string", "format": "uuid"}
                }
            },
            {
                "type": "object",
                "required": ["kind", "name"],
                "additionalProperties": false,
                "properties": {
                    "kind": {"const": "provider"},
                    "name": {"type": "string"}
                }
            },
            {
                "type": "object",
                "required": ["kind"],
                "additionalProperties": false,
                "properties": {"kind": {"const": "system"}}
            }
        ]
    })
}

/// The schema document of `E`, and a sample envelope to check it against.
fn document<E: DomainEvent + ToSchema>(sample: &E) -> (String, Value, Value) {
    let mut nested = Vec::new();
    E::schemas(&mut nested);
    let mut defs = Map::new();
    defs.insert("Actor".to_owned(), actor_schema());
    for (name, schema) in nested {
        defs.insert(name, serde_json::to_value(schema).unwrap());
    }
    let doc = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": format!("urn:kubesec:event:{}:v{}", E::TYPE, E::VERSION),
        "title": format!("{} (version {})", E::TYPE, E::VERSION),
        "description": "Outbox event envelope { id, type, version, occurredAt, actor, data } (spec §6).",
        "type": "object",
        "required": ["id", "type", "version", "occurredAt", "actor", "data"],
        "additionalProperties": false,
        "properties": {
            "id": {"type": "string", "format": "uuid", "description": "Event id (UUIDv7); consumers dedupe by it."},
            "type": {"const": E::TYPE},
            "version": {"const": E::VERSION},
            "occurredAt": {"type": "string", "format": "date-time"},
            "actor": {"$ref": "#/$defs/Actor"},
            "data": serde_json::to_value(E::schema()).unwrap(),
        },
        "$defs": defs,
    });
    // utoipa writes OpenAPI component references; in a standalone schema they live in `$defs`.
    let text = serde_json::to_string(&doc)
        .unwrap()
        .replace("#/components/schemas/", "#/$defs/");
    let envelope = EventEnvelope {
        id: Uuid::now_v7(),
        kind: E::TYPE.to_owned(),
        version: E::VERSION,
        occurred_at: OffsetDateTime::now_utc(),
        actor: Actor::System,
        data: serde_json::to_value(sample).unwrap(),
    };
    (
        format!("{}.v{}.schema.json", E::TYPE, E::VERSION),
        serde_json::from_str(&text).unwrap(),
        serde_json::to_value(envelope).unwrap(),
    )
}

fn documents() -> Vec<(String, Value, Value)> {
    let id = Uuid::now_v7;
    vec![
        document(&accounts::app::UserRegistered { user_id: id() }),
        document(&learning::app::LessonCompleted {
            user_id: id(),
            lesson_id: id(),
            course_id: id(),
            lesson_kind: catalog::domain::LessonKind::Lab,
            course_completed: false,
        }),
        document(&labs::app::LabPassed {
            user_id: id(),
            template_id: "git-first-commit".to_owned(),
            session_id: id(),
            track: labs::template::Track::Git,
            difficulty: labs::template::Difficulty::Easy,
            points: 20,
        }),
        document(&ctf::app::CtfSolved {
            event_id: id(),
            challenge_id: id(),
            user_id: id(),
            points: 100,
        }),
        document(&assessment::app::ExamSubmitted {
            user_id: id(),
            exam_id: id(),
            course_id: id(),
            attempt_id: id(),
            score_percent: 40,
            passed: false,
        }),
        document(&assessment::app::ExamPassed {
            user_id: id(),
            exam_id: id(),
            course_id: id(),
            attempt_id: id(),
            score_percent: 90,
        }),
        document(&certificates::app::CertificateIssued {
            certificate_id: id(),
            user_id: id(),
            course_id: id(),
            code: "KS-AAAA-BBBB-CCCC".to_owned(),
        }),
        document(&billing::app::PaymentSucceeded {
            order_id: id(),
            user_id: id(),
            plan: Plan::Pro,
            period: billing::domain::Period::Monthly,
            amount_tiyin: 100,
            provider: billing::domain::Provider::Payme,
        }),
        document(&billing::app::PaymentRefunded {
            order_id: id(),
            user_id: id(),
            amount_tiyin: 100,
            provider: billing::domain::Provider::Click,
        }),
        document(&billing::app::SubscriptionChanged {
            user_id: id(),
            plan: Plan::Free,
            current_period_end: Some(OffsetDateTime::now_utc()),
        }),
        document(&community::app::ThreadReplied {
            thread_id: id(),
            thread_author_id: id(),
            comment_id: id(),
            replier_id: id(),
        }),
        document(&live::app::ReminderDue {
            user_id: id(),
            lecture_id: id(),
            title: "[JONLI DARS]".to_owned(),
        }),
    ]
}

fn refs(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                if key == "$ref"
                    && let Some(target) = v.as_str()
                {
                    out.insert(target.to_owned());
                }
                refs(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| refs(v, out)),
        _ => {}
    }
}

/// Every reference resolves, and a real envelope has exactly the documented keys.
#[test]
fn schemas_are_self_contained_and_match_real_events() {
    for (file, schema, envelope) in documents() {
        let mut found = BTreeSet::new();
        refs(&schema, &mut found);
        for target in found {
            let name = target
                .strip_prefix("#/$defs/")
                .unwrap_or_else(|| panic!("{file}: foreign reference {target}"));
            assert!(
                schema["$defs"][name].is_object(),
                "{file}: missing $defs/{name}"
            );
        }
        let documented: BTreeSet<&String> =
            schema["properties"].as_object().unwrap().keys().collect();
        let actual: BTreeSet<&String> = envelope.as_object().unwrap().keys().collect();
        assert_eq!(documented, actual, "{file}: envelope keys");
        let data_props: BTreeSet<&String> = schema["properties"]["data"]["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{file}: data has no properties"))
            .keys()
            .collect();
        let data_keys: BTreeSet<&String> = envelope["data"].as_object().unwrap().keys().collect();
        assert_eq!(data_props, data_keys, "{file}: payload keys");
        assert_eq!(schema["properties"]["type"]["const"], envelope["type"]);
    }
}

#[test]
fn committed_event_schemas_are_current() {
    let update = std::env::var_os("UPDATE_EVENT_SCHEMAS").is_some();
    if update {
        std::fs::create_dir_all(DIR).unwrap();
    }
    let mut expected = BTreeSet::new();
    for (file, schema, _) in documents() {
        let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        let path = format!("{DIR}/{file}");
        if update {
            std::fs::write(&path, &text).unwrap();
        } else {
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                committed == text,
                "{path} is stale: run `make event-schemas`"
            );
        }
        expected.insert(file);
    }
    let present: BTreeSet<String> = std::fs::read_dir(DIR)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".schema.json"))
        .collect();
    assert_eq!(present, expected, "api/events has files for unknown events");
}
