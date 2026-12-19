//! Classes: creating, rights, join codes, members and their audit.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use axum::http::{Method, StatusCode};
use classroom::app::ClassroomQueries as _;
use common::{WEB, Who, setup};
use serde_json::{Value, json};
use uuid::Uuid;

#[tokio::test]
async fn only_teachers_and_admins_create_classes() {
    let ctx = setup().await;
    let body = json!({"name": " [SINF] ", "description": "[TAVSIF]", "subject": "[FAN]", "group": "KS-24"});
    let student = ctx.post(Who::S1, "/api/v1/classes", body.clone()).await;
    assert_eq!(student.status, StatusCode::FORBIDDEN);

    let made = ctx.post(Who::Owner, "/api/v1/classes", body.clone()).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    assert_eq!(made.json["name"], "[SINF]");
    assert_eq!(made.json["role"], "teacher");
    assert_eq!(made.json["owner"]["name"], "[OʻQITUVCHI]");
    assert_eq!(made.json["students"], 0);
    let code = made.json["joinCode"]["code"].as_str().unwrap();
    assert_eq!(code.len(), 8);
    assert!(!code.contains(['0', 'O', '1', 'I', 'L']));
    assert_eq!(
        made.json["joinCode"]["inviteUrl"],
        format!("{WEB}/join/{code}")
    );
    assert_eq!(made.json["joinCode"]["expiresAt"], Value::Null);

    let admin = ctx.post(Who::Admin, "/api/v1/classes", body).await;
    assert_eq!(admin.status, StatusCode::CREATED);
    assert_eq!(admin.json["role"], "teacher");

    let empty = ctx
        .post(Who::Owner, "/api/v1/classes", json!({"name": "  "}))
        .await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let days = ctx
        .post(
            Who::Owner,
            "/api/v1/classes",
            json!({"name": "x", "codeExpiresInDays": 400}),
        )
        .await;
    assert_eq!(days.status, StatusCode::UNPROCESSABLE_ENTITY);

    let id: Uuid = made.json["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        ctx.store.audit_actions(id).await.unwrap(),
        vec![(ctx.owner, "created".to_owned())]
    );
}

#[tokio::test]
async fn rights_follow_the_role_in_the_class() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let base = format!("/api/v1/classes/{id}");
    // (method, uri, body, expected for Owner, Co, S1, Admin); outsiders always get 404.
    let rows: Vec<(Method, String, Option<Value>, [u16; 4])> = vec![
        (Method::GET, base.clone(), None, [200, 200, 200, 200]),
        (
            Method::GET,
            format!("{base}/members"),
            None,
            [200, 200, 200, 200],
        ),
        (
            Method::GET,
            format!("{base}/assignments"),
            None,
            [200, 200, 200, 200],
        ),
        (
            Method::GET,
            format!("{base}/feed"),
            None,
            [200, 200, 200, 200],
        ),
        (
            Method::GET,
            format!("{base}/gradebook"),
            None,
            [200, 200, 403, 200],
        ),
        (
            Method::GET,
            format!("{base}/gradebook.csv"),
            None,
            [200, 200, 403, 200],
        ),
        (
            Method::PATCH,
            base.clone(),
            Some(json!({"subject": "[YANGI]"})),
            [200, 200, 403, 200],
        ),
        (
            Method::POST,
            format!("{base}/code"),
            Some(json!({})),
            [200, 200, 403, 200],
        ),
        (
            Method::POST,
            format!("{base}/announcements"),
            Some(json!({"body": "[E'LON]"})),
            [201, 201, 403, 201],
        ),
        (
            Method::POST,
            format!("{base}/assignments"),
            Some(json!({"kind": "lesson", "targetId": ctx.l1})),
            [201, 409, 403, 409],
        ),
    ];
    for (method, uri, body, expected) in rows {
        let actors = [Who::Owner, Who::Co, Who::S1, Who::Admin];
        for (actor, want) in actors.into_iter().zip(expected) {
            let got = ctx.call(actor, method.clone(), &uri, body.clone()).await;
            assert_eq!(
                got.status.as_u16(),
                want,
                "{actor:?} {method} {uri}: {}",
                got.json
            );
        }
        for stranger in [Who::Outsider, Who::OtherTeacher] {
            let got = ctx.call(stranger, method.clone(), &uri, body.clone()).await;
            assert_eq!(
                got.status,
                StatusCode::NOT_FOUND,
                "{stranger:?} {method} {uri}"
            );
        }
    }
    // Only the owner (or an administrator) archives, restores and changes roles.
    let (s1, co) = (ctx.s1, ctx.co);
    for actor in [Who::Co, Who::S1] {
        for uri in [format!("{base}/archive"), format!("{base}/restore")] {
            let r = ctx.post(actor, &uri, json!({})).await;
            assert_eq!(r.status, StatusCode::FORBIDDEN, "{actor:?} {uri}");
        }
        let r = ctx
            .call(
                actor,
                Method::PUT,
                &format!("{base}/members/{s1}/role"),
                Some(json!({"role": "teacher"})),
            )
            .await;
        assert_eq!(r.status, StatusCode::FORBIDDEN);
    }
    let r = ctx
        .post(Who::Outsider, &format!("{base}/archive"), json!({}))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Removing: students may not; a co-teacher removes students but not co-teachers.
    let r = ctx
        .call(
            Who::S1,
            Method::DELETE,
            &format!("{base}/members/{}", ctx.s2),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = ctx
        .call(
            Who::Co,
            Method::DELETE,
            &format!("{base}/members/{co}"),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = ctx
        .call(
            Who::Co,
            Method::DELETE,
            &format!("{base}/members/{}", ctx.s2),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    // Every other class endpoint is closed to a user who is no member; admins see all.
    let listed = ctx.get(Who::Owner, "/api/v1/me/classes").await;
    assert_eq!(listed.json.as_array().unwrap().len(), 1);
    let none = ctx.get(Who::OtherTeacher, "/api/v1/me/classes").await;
    assert_eq!(none.json, json!([]));
    assert_eq!(
        ctx.get(Who::Admin, "/api/v1/classes")
            .await
            .json
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        ctx.get(Who::Owner, "/api/v1/classes").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(ctx.get(Who::Admin, &base).await.json["role"], Value::Null);
}

#[tokio::test]
async fn a_class_can_be_edited_with_merge_patch_rules() {
    let ctx = setup().await;
    let (id, _) = ctx.class().await;
    let uri = format!("/api/v1/classes/{id}");
    let r = ctx
        .call(
            Who::Owner,
            Method::PATCH,
            &uri,
            Some(json!({"subject": null, "group": "KS-25", "name": "[YANGI]"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json["subject"], Value::Null);
    assert_eq!(r.json["group"], "KS-25");
    assert_eq!(r.json["name"], "[YANGI]");
    let bad = ctx
        .call(Who::Owner, Method::PATCH, &uri, Some(json!({"name": ""})))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn joining_by_code_ignores_case_spaces_and_dashes() {
    let ctx = setup().await;
    let (id, code) = ctx.class().await;
    let typed = format!(
        " {}-{} ",
        code[..4].to_lowercase(),
        code[4..].to_lowercase()
    );
    let joined = ctx.join(Who::S1, &typed).await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.json);
    assert_eq!(joined.json["role"], "student");
    assert_eq!(joined.json["students"], 1);
    assert_eq!(
        joined.json["joinCode"],
        Value::Null,
        "students do not see the code"
    );
    assert_eq!(joined.json["myProgressPercent"], 0);
    // Joining again changes nothing and is not audited twice.
    let again = ctx.join(Who::S1, &code).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json["students"], 1);
    let audit = ctx.store.audit_actions(id).await.unwrap();
    assert_eq!(audit.iter().filter(|(_, a)| a == "joined").count(), 1);
    // A teacher of the class who types the code stays a teacher.
    let owner = ctx.join(Who::Owner, &code).await;
    assert_eq!(owner.json["role"], "teacher");
    assert_eq!(
        ctx.store.role(id, ctx.s1).await.unwrap().unwrap().as_str(),
        "student"
    );
}

#[tokio::test]
async fn expired_rotated_and_archived_codes_do_not_work() {
    let ctx = setup().await;
    let (id, code) = ctx.class().await;
    let base = format!("/api/v1/classes/{id}");
    // Expired.
    sqlx::query(
        "UPDATE classroom.classes SET code_expires_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(id)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(ctx.join(Who::S1, &code).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        ctx.get(Who::S1, &format!("/api/v1/classes/join/{code}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ctx.get(Who::Owner, &base).await.json["joinCode"],
        Value::Null
    );
    // Rotated: a new code with an expiry, the old one is gone.
    let rotated = ctx
        .post(
            Who::Owner,
            &format!("{base}/code"),
            json!({"expiresInDays": 7}),
        )
        .await;
    assert_eq!(rotated.status, StatusCode::OK, "{}", rotated.json);
    let fresh = rotated.json["code"].as_str().unwrap().to_owned();
    assert_ne!(fresh, code);
    assert!(rotated.json["expiresAt"].is_string());
    assert_eq!(rotated.json["inviteUrl"], format!("{WEB}/join/{fresh}"));
    assert_eq!(ctx.join(Who::S1, &code).await.status, StatusCode::NOT_FOUND);
    let bad = ctx
        .post(
            Who::Owner,
            &format!("{base}/code"),
            json!({"expiresInDays": 0}),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let ok = ctx
        .post(Who::Owner, &format!("{base}/code"), json!({}))
        .await;
    let fresh = ok.json["code"].as_str().unwrap().to_owned();
    assert_eq!(ok.json["expiresAt"], Value::Null);
    // Archived: 409 on join, 404 on preview, the code is hidden, rotating is refused.
    assert_eq!(
        ctx.post(Who::Owner, &format!("{base}/archive"), json!({}))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(ctx.join(Who::S1, &fresh).await.status, StatusCode::CONFLICT);
    assert_eq!(
        ctx.get(Who::S1, &format!("/api/v1/classes/join/{fresh}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ctx.get(Who::Owner, &base).await.json["joinCode"],
        Value::Null
    );
    assert_eq!(
        ctx.post(Who::Owner, &format!("{base}/code"), json!({}))
            .await
            .status,
        StatusCode::CONFLICT
    );
    // Restored: the code works again.
    assert_eq!(
        ctx.post(Who::Owner, &format!("{base}/restore"), json!({}))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(ctx.join(Who::S1, &fresh).await.status, StatusCode::OK);
}

#[tokio::test]
async fn wrong_codes_are_rate_limited_per_user() {
    let ctx = setup().await;
    let (_, code) = ctx.class().await;
    for i in 0..10 {
        let r = ctx.join(Who::S1, &format!("ZZZZZZZ{}", i % 5 + 2)).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "attempt {i}");
    }
    assert_eq!(
        ctx.join(Who::S1, "ZZZZZZZ2").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Even the right code waits, and so does the preview.
    assert_eq!(
        ctx.join(Who::S1, &code).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        ctx.get(Who::S1, &format!("/api/v1/classes/join/{code}"))
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Another user is not affected, and right codes never count.
    assert_eq!(ctx.join(Who::S2, &code).await.status, StatusCode::OK);
    for _ in 0..12 {
        assert_eq!(ctx.join(Who::S2, &code).await.status, StatusCode::OK);
    }
}

#[tokio::test]
async fn the_invite_preview_shows_the_class_before_joining() {
    let ctx = setup().await;
    let (id, code) = ctx.class().await;
    let uri = format!("/api/v1/classes/join/{}", code.to_lowercase());
    let preview = ctx.get(Who::S1, &uri).await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.json);
    assert_eq!(preview.json["id"], id.to_string());
    assert_eq!(preview.json["name"], "[SINF]");
    assert_eq!(preview.json["ownerName"], "[OʻQITUVCHI]");
    assert_eq!(preview.json["students"], 0);
    assert_eq!(preview.json["member"], false);
    ctx.join(Who::S1, &code).await;
    let after = ctx.get(Who::S1, &uri).await;
    assert_eq!(after.json["member"], true);
    assert_eq!(after.json["students"], 1);
    assert_eq!(
        ctx.get(Who::S1, "/api/v1/classes/join/NOSUCHCD")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn members_leave_are_removed_and_change_roles_with_an_audit() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let base = format!("/api/v1/classes/{id}");
    let members = ctx.get(Who::S1, &format!("{base}/members")).await;
    let list = members.json.as_array().unwrap();
    assert_eq!(list.len(), 4);
    let roles: Vec<_> = list
        .iter()
        .map(|m| (m["role"].as_str().unwrap(), m["owner"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        roles,
        [
            ("teacher", true),
            ("teacher", false),
            ("student", false),
            ("student", false)
        ]
    );
    assert_eq!(list[2]["name"], "[TALABA A]");
    let detail = ctx.get(Who::S1, &base).await;
    assert_eq!(detail.json["coTeachers"].as_array().unwrap().len(), 1);
    assert_eq!(detail.json["students"], 2);

    // The owner can neither leave nor be removed nor change role.
    assert_eq!(
        ctx.post(Who::Owner, &format!("{base}/leave"), json!({}))
            .await
            .status,
        StatusCode::CONFLICT
    );
    let owner = ctx.owner;
    assert_eq!(
        ctx.call(
            Who::Admin,
            Method::DELETE,
            &format!("{base}/members/{owner}"),
            None
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    let r = ctx
        .call(
            Who::Admin,
            Method::PUT,
            &format!("{base}/members/{owner}/role"),
            Some(json!({"role": "student"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // Role changes: demote the co-teacher, promote a student; unknown member is 404.
    let co = ctx.co;
    let r = ctx
        .call(
            Who::Owner,
            Method::PUT,
            &format!("{base}/members/{co}/role"),
            Some(json!({"role": "student"})),
        )
        .await;
    assert_eq!(r.json["role"], "student");
    let r = ctx
        .call(
            Who::Owner,
            Method::PUT,
            &format!("{base}/members/{}/role", ctx.outsider),
            Some(json!({"role": "teacher"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Leaving and removing.
    assert_eq!(
        ctx.post(Who::S1, &format!("{base}/leave"), json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(ctx.get(Who::S1, &base).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        ctx.post(Who::S1, &format!("{base}/leave"), json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let removed = ctx
        .call(
            Who::Owner,
            Method::DELETE,
            &format!("{base}/members/{}", ctx.s2),
            None,
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let again = ctx
        .call(
            Who::Owner,
            Method::DELETE,
            &format!("{base}/members/{}", ctx.s2),
            None,
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);

    let audit = ctx.store.audit_actions(id).await.unwrap();
    let actions: Vec<&str> = audit.iter().map(|(_, a)| a.as_str()).collect();
    assert_eq!(
        actions,
        [
            "created",
            "joined",
            "joined",
            "joined",
            "role_changed",
            "role_changed",
            "left",
            "removed"
        ]
    );
    let row: (Uuid, Uuid, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT actor_id, user_id, old_role, new_role FROM classroom.member_audit
         WHERE class_id = $1 AND action = 'removed'",
    )
    .bind(id)
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(row, (ctx.owner, ctx.s2, Some("student".to_owned()), None));
}

#[tokio::test]
async fn queries_for_other_modules_see_active_classes_only() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    assert_eq!(
        ctx.store.role(id, ctx.s1).await.unwrap().unwrap().as_str(),
        "student"
    );
    assert_eq!(
        ctx.store
            .role(id, ctx.owner)
            .await
            .unwrap()
            .unwrap()
            .as_str(),
        "teacher"
    );
    assert_eq!(ctx.store.role(id, ctx.outsider).await.unwrap(), None);
    assert_eq!(ctx.store.role(Uuid::now_v7(), ctx.s1).await.unwrap(), None);
    let mut students = ctx.store.students(id).await.unwrap();
    students.sort();
    let mut want = vec![ctx.s1, ctx.s2];
    want.sort();
    assert_eq!(students, want);
    let classes = ctx.store.classes_of(ctx.s1).await.unwrap();
    assert_eq!((classes.len(), classes[0].id), (1, id));
    ctx.post(
        Who::Owner,
        &format!("/api/v1/classes/{id}/archive"),
        json!({}),
    )
    .await;
    assert_eq!(ctx.store.role(id, ctx.s1).await.unwrap(), None);
    assert!(ctx.store.classes_of(ctx.s1).await.unwrap().is_empty());
    let names = ctx.store.class_names(&[id, Uuid::now_v7()]).await.unwrap();
    assert_eq!(names, vec![(id, "[SINF]".to_owned())]);
}

#[tokio::test]
async fn archived_classes_are_read_only_and_listed_apart() {
    let ctx = setup().await;
    let id = ctx.full_class().await;
    let base = format!("/api/v1/classes/{id}");
    let archived = ctx
        .post(Who::Owner, &format!("{base}/archive"), json!({}))
        .await;
    assert_eq!(archived.status, StatusCode::OK);
    assert!(archived.json["archivedAt"].is_string());
    let twice = ctx
        .post(Who::Owner, &format!("{base}/archive"), json!({}))
        .await;
    assert_eq!(twice.json["archivedAt"], archived.json["archivedAt"]);
    for (uri, body) in [
        (format!("{base}/announcements"), json!({"body": "x"})),
        (
            format!("{base}/assignments"),
            json!({"kind": "lesson", "targetId": ctx.l1}),
        ),
    ] {
        assert_eq!(
            ctx.post(Who::Owner, &uri, body).await.status,
            StatusCode::CONFLICT,
            "{uri}"
        );
    }
    let r = ctx
        .call(
            Who::Owner,
            Method::PUT,
            &format!("{base}/members/{}/role", ctx.s1),
            Some(json!({"role": "teacher"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(ctx.get(Who::S1, &base).await.status, StatusCode::OK);
    let active = ctx.get(Who::S1, "/api/v1/me/classes").await;
    assert_eq!(active.json, json!([]));
    let old = ctx.get(Who::S1, "/api/v1/me/classes?archived=true").await;
    assert_eq!(old.json.as_array().unwrap().len(), 1);
    assert!(old.json[0]["archivedAt"].is_string());
    let restored = ctx
        .post(Who::Owner, &format!("{base}/restore"), json!({}))
        .await;
    assert_eq!(restored.json["archivedAt"], Value::Null);
    assert_eq!(
        ctx.get(Who::S1, "/api/v1/me/classes")
            .await
            .json
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
