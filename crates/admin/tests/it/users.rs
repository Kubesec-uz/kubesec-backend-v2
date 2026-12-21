//! Account management: what goes to the identity provider, what stays in our database, and the
//! audit entries that tie the two together.

use accounts::identity::{LinkPurpose, Role};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, Ctx, app, audit_outcomes, paid_order, profile, setup};

fn outcome(action: &str, target: &str, outcome: &str) -> (String, String, String) {
    (action.to_owned(), target.to_owned(), outcome.to_owned())
}

fn new_user() -> Value {
    json!({"email": " Yangi@Example.test ", "firstName": "Yangi", "lastName": "Talaba",
           "roles": ["teacher"]})
}

async fn profiles(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM accounts.profiles")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn create(ctx: &Ctx) -> Uuid {
    let res = ctx.post("/api/v1/admin/users", Some(new_user())).await;
    assert_eq!(res.status, StatusCode::CREATED);
    res.json["id"].as_str().unwrap().parse().unwrap()
}

#[tokio::test]
async fn account_routes_need_the_admin_role() {
    let ctx = setup().await;
    let id = profile(&ctx.db.pool, "Talaba", "student@example.test").await;
    ctx.identity.add(id, "student@example.test", &[]);
    let one = format!("/api/v1/admin/users/{id}");
    let routes = [
        (
            Method::POST,
            "/api/v1/admin/users".to_owned(),
            Some(new_user()),
        ),
        (Method::GET, one.clone(), None),
        (
            Method::PUT,
            format!("{one}/roles"),
            Some(json!({"roles": ["kubesec-admin"]})),
        ),
        (Method::POST, format!("{one}/invite"), None),
        (Method::POST, format!("{one}/reset-password"), None),
        (Method::DELETE, format!("{one}/sessions"), None),
        (Method::GET, "/api/v1/admin/teachers".to_owned(), None),
    ];
    for roles in [&["student"][..], &["teacher", "support", "content-editor"]] {
        let token = ctx.issuer.token(id, roles);
        for (method, uri, body) in &routes {
            let res = ctx
                .client
                .json(method.clone(), uri, Some(&token), body.clone())
                .await;
            assert_eq!(res.status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }
    assert!(ctx.identity.roles(id).is_empty());
    assert!(ctx.identity.links.lock().unwrap().is_empty());
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn an_admin_invites_a_person_and_sees_the_account() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let id = create(&ctx).await;
    let user = format!("user:{id}");
    assert_eq!(ctx.identity.roles(id), [Role::Teacher]);
    assert_eq!(
        *ctx.identity.links.lock().unwrap(),
        [(id, LinkPurpose::Invite)]
    );
    assert_eq!(
        audit_outcomes(pool).await,
        [
            outcome("user.create", &user, "done"),
            outcome("user.invite", &user, "done")
        ]
    );

    let list = ctx.get("/api/v1/admin/users?status=invited").await;
    assert_eq!(list.json["items"][0]["id"], id.to_string());
    assert_eq!(list.json["items"][0]["status"], "invited");
    let one = format!("/api/v1/admin/users/{id}");
    let detail = ctx.get(&one).await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(detail.json["displayName"], "Yangi Talaba");
    assert_eq!(detail.json["email"], "yangi@example.test");
    assert_eq!(detail.json["status"], "invited");
    assert!(detail.json["invitedAt"].is_string());
    assert_eq!(detail.json["identity"]["roles"], json!(["teacher"]));
    assert_eq!(
        detail.json["identity"]["sessions"][0]["ipAddress"],
        "192.0.2.1"
    );
    assert_eq!(detail.json["payments"], json!([]));

    // The invitation can be sent again until the first sign-in.
    let again = format!("{one}/invite");
    assert_eq!(ctx.post(&again, None).await.status, StatusCode::NO_CONTENT);
    sqlx::query("UPDATE accounts.profiles SET invited_at = NULL WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(ctx.post(&again, None).await.status, StatusCode::CONFLICT);
    assert_eq!(ctx.identity.links.lock().unwrap().len(), 2);

    // The same address again.
    let res = ctx.post("/api/v1/admin/users", Some(new_user())).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(profiles(pool).await, 1);
    assert_eq!(
        audit_outcomes(pool).await.last().unwrap(),
        &outcome("user.create", "user:new", "failed")
    );
}

#[tokio::test]
async fn an_invitation_goes_out_in_the_language_asked_for_else_the_requests() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let locale_of = async |id: Uuid| -> String {
        sqlx::query_scalar("SELECT locale FROM accounts.profiles WHERE id = $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    // Named in the body: the identity provider's account and the profile get it.
    let mut body = new_user();
    body["locale"] = json!("en");
    let res = ctx
        .client
        .in_language("ru")
        .json(
            Method::POST,
            "/api/v1/admin/users",
            Some(&ctx.token()),
            Some(body),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
    let named: Uuid = res.json["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(locale_of(named).await, "en");
    assert_eq!(
        ctx.identity.locales.lock().unwrap()[&named],
        accounts::domain::Locale::En
    );
    // Not named: the language of the administrator's request.
    let body =
        json!({"email": "ikkinchi@example.test", "firstName": "Ikkinchi", "lastName": "Talaba"});
    let res = ctx
        .client
        .in_language("ru-RU,ru;q=0.9")
        .json(
            Method::POST,
            "/api/v1/admin/users",
            Some(&ctx.token()),
            Some(body),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
    let defaulted: Uuid = res.json["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(locale_of(defaulted).await, "ru");
    assert_eq!(
        ctx.identity.locales.lock().unwrap()[&defaulted],
        accounts::domain::Locale::Ru
    );
    // An unknown language is refused.
    let mut body = new_user();
    body["email"] = json!("uchinchi@example.test");
    body["locale"] = json!("de");
    let res = ctx.post("/api/v1/admin/users", Some(body)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn bad_account_data_is_refused_before_anything_happens() {
    let ctx = setup().await;
    let body = |key: &str, value: Value| {
        let mut body = new_user();
        body[key] = value;
        body
    };
    for bad in [
        json!({}),
        body("email", json!("not-an-address")),
        body("email", json!(format!("{}@example.test", "x".repeat(250)))),
        body("firstName", json!("  ")),
        body("lastName", json!("x".repeat(101))),
        body("roles", json!(["root"])),
        body("roles", json!(["student"])),
        body("password", json!("chosen by the admin")),
    ] {
        let res = ctx.post("/api/v1/admin/users", Some(bad.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    assert!(ctx.identity.accounts.lock().unwrap().is_empty());
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn an_interrupted_creation_is_finished_by_the_next_attempt() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    // Keycloak has the account, we have no profile: the process died in between.
    let id = Uuid::now_v7();
    ctx.identity.add(id, "yangi@example.test", &[]);
    assert_eq!(create(&ctx).await, id);
    assert_eq!(profiles(pool).await, 1);
    assert_eq!(ctx.identity.roles(id), [Role::Teacher]);
}

#[tokio::test]
async fn a_lost_invitation_mail_does_not_lose_the_account() {
    let ctx = setup().await;
    *ctx.identity.mail_down.lock().unwrap() = true;
    let res = ctx.post("/api/v1/admin/users", Some(new_user())).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json["inviteSent"], false);
    let user = format!("user:{}", res.json["id"].as_str().unwrap());
    assert_eq!(
        audit_outcomes(&ctx.db.pool).await,
        [
            outcome("user.create", &user, "done"),
            outcome("user.invite", &user, "failed")
        ]
    );
}

#[tokio::test]
async fn roles_links_and_sessions_are_changed_in_the_identity_provider() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let id = profile(pool, "Talaba", "student@example.test").await;
    ctx.identity
        .add(id, "student@example.test", &[Role::Support]);
    ctx.identity
        .add(ctx.admin, "admin@example.test", &[Role::KubesecAdmin]);
    let one = format!("/api/v1/admin/users/{id}");
    let roles = |roles: Value| Some(json!({ "roles": roles }));

    let uri = format!("{one}/roles");
    let set = ctx
        .send(
            Method::PUT,
            &uri,
            roles(json!(["teacher", "content-editor"])),
        )
        .await;
    assert_eq!(set.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.identity.roles(id), [Role::Teacher, Role::ContentEditor]);
    let unknown = ctx.send(Method::PUT, &uri, roles(json!(["owner"]))).await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);

    // An admin may change their other roles, but not lock themselves out.
    let own = format!("/api/v1/admin/users/{}/roles", ctx.admin);
    let refused = ctx.send(Method::PUT, &own, roles(json!(["teacher"]))).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let allowed = ctx
        .send(
            Method::PUT,
            &own,
            roles(json!(["kubesec-admin", "teacher"])),
        )
        .await;
    assert_eq!(allowed.status, StatusCode::NO_CONTENT);

    let reset = ctx.post(&format!("{one}/reset-password"), None).await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT);
    assert_eq!(
        *ctx.identity.links.lock().unwrap(),
        [(id, LinkPurpose::ResetPassword)]
    );
    let ended = ctx
        .send(Method::DELETE, &format!("{one}/sessions"), None)
        .await;
    assert_eq!(ended.status, StatusCode::NO_CONTENT);
    assert_eq!(*ctx.identity.ended.lock().unwrap(), [id]);

    let stranger = Uuid::now_v7();
    for (method, action) in [
        (Method::POST, "reset-password"),
        (Method::DELETE, "sessions"),
    ] {
        let uri = format!("/api/v1/admin/users/{stranger}/{action}");
        assert_eq!(
            ctx.send(method, &uri, None).await.status,
            StatusCode::NOT_FOUND
        );
    }
    let user = format!("user:{id}");
    let (own, stranger) = (format!("user:{}", ctx.admin), format!("user:{stranger}"));
    assert_eq!(
        audit_outcomes(pool).await,
        [
            outcome("user.set_roles", &user, "done"),
            outcome("user.set_roles", &own, "done"),
            outcome("user.reset_password", &user, "done"),
            outcome("user.end_sessions", &user, "done"),
            outcome("user.reset_password", &stranger, "failed"),
            outcome("user.end_sessions", &stranger, "failed"),
        ]
    );
}

#[tokio::test]
async fn without_the_identity_provider_the_rest_of_the_page_works() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let id = profile(pool, "Talaba", "student@example.test").await;
    let order = paid_order(pool, id, "pro", 100_000).await;
    ctx.identity.add(id, "student@example.test", &[]);
    *ctx.identity.down.lock().unwrap() = true;
    let one = format!("/api/v1/admin/users/{id}");

    let detail = ctx.get(&one).await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(detail.json["identity"], Value::Null);
    assert_eq!(detail.json["plan"], "pro");
    assert_eq!(detail.json["payments"][0]["id"], order.to_string());
    assert_eq!(
        detail.json["learning"],
        json!({"courses": 0, "coursesCompleted": 0, "labsCompleted": 0})
    );
    let res = ctx.post(&format!("{one}/reset-password"), None).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    let res = ctx.post("/api/v1/admin/users", Some(new_user())).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(profiles(pool).await, 1);
    let outcomes = audit_outcomes(pool).await;
    assert!(
        outcomes.iter().all(|(_, _, o)| o == "failed"),
        "{outcomes:?}"
    );
    let missing = format!("/api/v1/admin/users/{}", Uuid::now_v7());
    assert_eq!(ctx.get(&missing).await.status, StatusCode::NOT_FOUND);

    // Not configured at all: refused before an audit entry is written.
    let (issuer, client) = app(pool, None, None);
    let token = issuer.token(ctx.admin, &[ADMIN_ROLE]);
    let entries = audit_outcomes(pool).await.len();
    let res = client
        .json(
            Method::POST,
            "/api/v1/admin/users",
            Some(&token),
            Some(new_user()),
        )
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(client.get(&one, Some(&token)).await.status, StatusCode::OK);
    assert_eq!(audit_outcomes(pool).await.len(), entries);
}

/// Marks a profile as invited or blocked, as the accounts module does.
async fn mark(pool: &PgPool, id: Uuid, status: &str) {
    let sql = match status {
        "invited" => "UPDATE accounts.profiles SET invited_at = now() WHERE id = $1",
        "blocked" => {
            "UPDATE accounts.profiles SET blocked_at = now(), blocked_reason = 'test' WHERE id = $1"
        }
        other => panic!("no such status {other}"),
    };
    sqlx::query(sql).bind(id).execute(pool).await.unwrap();
}

/// Gives a profile roles, as the accounts module stores them from a token or an admin change.
async fn give(pool: &PgPool, id: Uuid, roles: &[&str]) {
    let roles: Vec<String> = roles.iter().map(|r| (*r).to_owned()).collect();
    sqlx::query("UPDATE accounts.profiles SET roles = $2, roles_at = now() WHERE id = $1")
        .bind(id)
        .bind(roles)
        .execute(pool)
        .await
        .unwrap();
}

fn ids(page: &Value) -> Vec<Uuid> {
    let items = page["items"].as_array().unwrap();
    items
        .iter()
        .map(|t| t["id"].as_str().unwrap().parse().unwrap())
        .collect()
}

#[tokio::test]
async fn teachers_are_searched_by_the_role_in_their_profile() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let mut teachers = Vec::new();
    for (name, email) in [
        ("Aziza Karimova", "aziza@example.test"),
        ("Bekzod Rahimov", "bekzod@example.test"),
        ("Dilnoza Yusupova", "dilnoza@example.test"),
        ("Eldor Blok", "eldor@example.test"),
    ] {
        let id = profile(pool, name, email).await;
        give(pool, id, &["teacher", "support"]).await;
        teachers.push(id);
    }
    let [aziza, bekzod, dilnoza, eldor] = teachers[..] else {
        unreachable!()
    };
    mark(pool, dilnoza, "invited").await;
    mark(pool, eldor, "blocked").await;
    let student = profile(pool, "Aziz Talaba", "aziz@example.test").await;
    give(pool, student, &["support"]).await;
    // Keycloak says nothing here: the list is ours.
    *ctx.identity.down.lock().unwrap() = true;

    let all = ctx.get("/api/v1/admin/teachers").await;
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(ids(&all.json), [dilnoza, bekzod, aziza], "newest first");
    assert_eq!(
        all.json["items"][0],
        json!({"id": dilnoza, "displayName": "Dilnoza Yusupova",
               "email": "dilnoza@example.test", "status": "invited"})
    );
    assert_eq!(all.json["items"][1]["status"], "active");

    let found = ctx.get("/api/v1/admin/teachers?q=%20AZIZ%20").await;
    assert_eq!(ids(&found.json), [aziza], "{}", found.json);
    let found = ctx.get("/api/v1/admin/teachers?q=bekzod@").await;
    assert_eq!(ids(&found.json), [bekzod]);

    let first = ctx.get("/api/v1/admin/teachers?limit=2").await;
    assert_eq!(ids(&first.json), [dilnoza, bekzod]);
    let cursor = first.json["nextCursor"].as_str().unwrap();
    let rest = ctx
        .get(&format!("/api/v1/admin/teachers?limit=2&cursor={cursor}"))
        .await;
    assert_eq!(ids(&rest.json), [aziza]);
    assert_eq!(rest.json["nextCursor"], Value::Null);

    let long = "a".repeat(101);
    for bad in [
        format!("/api/v1/admin/teachers?q={long}"),
        "/api/v1/admin/teachers?cursor=bm90LWEtY3Vyc29y".to_owned(),
        "/api/v1/admin/teachers?limit=0".to_owned(),
    ] {
        assert_eq!(
            ctx.get(&bad).await.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }

    // Without user management in Keycloak at all.
    let (issuer, client) = app(pool, None, None);
    let token = issuer.token(ctx.admin, &[ADMIN_ROLE]);
    let res = client.get("/api/v1/admin/teachers", Some(&token)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(ids(&res.json), [dilnoza, bekzod, aziza]);
}

#[tokio::test]
async fn role_changes_through_the_admin_api_reach_the_teacher_list() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let id = profile(pool, "Aziza Karimova", "aziza@example.test").await;
    ctx.identity.add(id, "aziza@example.test", &[]);
    let roles = format!("/api/v1/admin/users/{id}/roles");
    let teachers = async || ids(&ctx.get("/api/v1/admin/teachers").await.json);
    assert!(teachers().await.is_empty());

    let set = |roles: Value| json!({ "roles": roles });
    let res = ctx
        .send(Method::PUT, &roles, Some(set(json!(["teacher"]))))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.json);
    assert_eq!(ctx.identity.roles(id), [Role::Teacher]);
    assert_eq!(teachers().await, [id]);

    let res = ctx.send(Method::PUT, &roles, Some(set(json!([])))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert!(teachers().await.is_empty());

    // Keycloak refuses: our copy stays as Keycloak has it.
    *ctx.identity.down.lock().unwrap() = true;
    let res = ctx
        .send(Method::PUT, &roles, Some(set(json!(["teacher"]))))
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(teachers().await.is_empty());
    *ctx.identity.down.lock().unwrap() = false;

    // An account created with the role is a teacher before its first sign-in.
    let mut body = new_user();
    body["roles"] = json!(["teacher"]);
    let res = ctx.post("/api/v1/admin/users", Some(body)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
    let created: Uuid = res.json["id"].as_str().unwrap().parse().unwrap();
    let list = ctx.get("/api/v1/admin/teachers").await;
    assert_eq!(ids(&list.json), [created]);
    assert_eq!(list.json["items"][0]["status"], "invited");

    let outcomes: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, outcome FROM admin.audit_log WHERE action = 'user.set_roles' ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let done = ("user.set_roles".to_owned(), "done".to_owned());
    let failed = ("user.set_roles".to_owned(), "failed".to_owned());
    assert_eq!(outcomes, [done.clone(), done, failed]);
}

/// The database fails after Keycloak acted: the entry stays `pending`, so the gap is visible.
#[tokio::test]
async fn a_change_that_never_finished_stays_pending() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    for sql in [
        "CREATE FUNCTION accounts.fail() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'disk full'; END $$",
        "CREATE TRIGGER fail BEFORE INSERT ON accounts.profiles \
         FOR EACH ROW EXECUTE FUNCTION accounts.fail()",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
    let res = ctx.post("/api/v1/admin/users", Some(new_user())).await;
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(profiles(pool).await, 0);
    assert_eq!(
        audit_outcomes(pool).await,
        [outcome("user.create", "user:new", "pending")]
    );
    let log = ctx.get("/api/v1/admin/audit").await;
    assert_eq!(log.json["items"][0]["outcome"], "pending");
    assert_eq!(
        log.json["items"][0]["details"]["email"],
        "yangi@example.test"
    );

    sqlx::query("DROP TRIGGER fail ON accounts.profiles")
        .execute(pool)
        .await
        .unwrap();
    create(&ctx).await;
    assert_eq!(profiles(pool).await, 1);
}
