//! The closed beta (step 22, D-289 to D-292): invite codes, signing up with one, and the gate
//! that keeps out accounts nobody invited.

use std::sync::Arc;

use accounts::app::AccountsAdmin as _;
use accounts::domain::{AccountStatus, Locale};
use accounts::identity::{IdentityAdmin, LinkPurpose, Role};
use accounts::{
    AccountGate, AccountsState, EmailVerification, InviteOnly, PgAccounts, SIGN_UPS_PER_VISITOR,
    SIGN_UPS_UNVOUCHED, SignUpLimits, SignUpState, record_invite_only,
};
use admin::PgAdmin;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use futures::future::join_all;
use live::provider::LiveProviders;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, redis, test_db};
use secrecy::SecretString;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, FakeIdentity, admin_state, audit_actions, audit_outcomes};

const WEB_SECRET: &str = "a-secret-of-the-web-app-for-tests-only";

struct Beta {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    identity: Arc<FakeIdentity>,
    admin: Uuid,
}

/// Every route a beta touches, with the gate, as core-api wires them.
async fn beta(on: bool) -> Beta {
    let db = test_db(&[&accounts::MIGRATOR, &admin::MIGRATOR]).await;
    let identity = Arc::new(FakeIdentity::default());
    let provider = Some(identity.clone() as Arc<dyn IdentityAdmin>);
    let store = PgAccounts::new(db.pool.clone());
    let since = record_invite_only(&db.pool, on).await.unwrap();
    assert_eq!(since.is_some(), on);
    let invite_only = since.map(|since| InviteOnly::new(since, provider.clone()));
    let limits = SignUpLimits::new(
        redis().await,
        format!("t{}", Uuid::now_v7().simple()),
        Some(SecretString::from(WEB_SECRET)),
    );
    let sign_up = SignUpState::new(
        store.clone(),
        provider.clone(),
        Arc::new(PgAdmin::new(db.pool.clone())),
        limits,
        on,
    );
    let verification = EmailVerification::new(store.clone(), provider.clone());
    let admin_routes = admin_state(&db.pool, provider, None, LiveProviders::default(), None);
    let (router, _) = accounts::router()
        .with_state(AccountsState::new(store.clone(), verification))
        .merge(accounts::sign_up_router().with_state(sign_up))
        .merge(admin::router().with_state(admin_routes))
        .split_for_parts();
    let issuer = TestIssuer::default();
    let auth = issuer
        .authenticator()
        .with_gate(Arc::new(AccountGate::new(store, invite_only)));
    Beta {
        client: TestClient::new(router.layer(platform::auth::layer(auth))),
        db,
        issuer,
        identity,
        admin: Uuid::now_v7(),
    }
}

impl Beta {
    async fn as_admin(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        let token = self.issuer.token(self.admin, &[ADMIN_ROLE]);
        self.client.json(method, uri, Some(&token), body).await
    }

    /// A new code: its id and its text.
    async fn code(&self, uses: i32) -> (Uuid, String) {
        let body = json!({"note": "Guruh 1", "maxUses": uses, "expiresInDays": 30});
        let made = self
            .as_admin(Method::POST, "/api/v1/admin/invite-codes", Some(body))
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        (
            made.json["invite"]["id"].as_str().unwrap().parse().unwrap(),
            made.json["code"].as_str().unwrap().to_owned(),
        )
    }

    async fn sign_up(&self, code: &str, email: &str) -> TestResponse {
        let body = json!({"code": code, "name": "Ali Valiyev", "email": email, "locale": "ru"});
        self.client
            .json(Method::POST, "/api/v1/sign-up", None, Some(body))
            .await
    }

    /// A sign-up through the web app (or somebody who says so) for the visitor `address`.
    async fn sign_up_from(&self, secret: &str, address: &str) -> TestResponse {
        let body = json!({"code": "NOPE", "name": "Ali", "email": "ali@example.test"});
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/sign-up")
            .header("content-type", "application/json")
            .header("x-kubesec-web-secret", secret)
            .header("x-kubesec-visitor", address)
            .header("x-forwarded-for", address)
            .body(Body::from(body.to_string()))
            .unwrap();
        self.client.send(request).await
    }

    async fn invite(&self, id: Uuid) -> Value {
        self.as_admin(
            Method::GET,
            &format!("/api/v1/admin/invite-codes/{id}"),
            None,
        )
        .await
        .json
    }

    async fn profiles(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM accounts.profiles WHERE id <> $1")
            .bind(self.admin)
            .fetch_one(&self.db.pool)
            .await
            .unwrap()
    }

    /// The e-mail goes out after the answer: waits until `count` did, sent or failed.
    async fn mails(&self, count: i64) {
        for _ in 0..200 {
            let done: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM admin.audit_log
                 WHERE action = 'user.invite' AND outcome <> 'pending'",
            )
            .fetch_one(&self.db.pool)
            .await
            .unwrap();
            if done == count {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the e-mails did not go out");
    }

    async fn sql(&self, statement: &'static str) {
        sqlx::query(statement).execute(&self.db.pool).await.unwrap();
    }

    fn token(&self, user: Uuid) -> String {
        self.issuer.token(user, &["student"])
    }
}

#[tokio::test]
async fn a_code_makes_an_ordinary_learner_who_can_come_in() {
    let beta = beta(true).await;
    let (id, code) = beta.code(2).await;
    assert_eq!(code.len(), 19, "four groups of four");
    // Typed in lower case and without the hyphens.
    let typed = code.to_lowercase().replace('-', " ");
    let answer = beta.sign_up(&typed, "Ali@Example.test").await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.json);
    assert!(answer.body.is_empty());
    beta.mails(1).await;

    let user = beta
        .identity
        .find_by_email("ali@example.test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(beta.identity.roles(user), [], "no role comes with a code");
    assert_eq!(beta.identity.locales.lock().unwrap()[&user], Locale::Ru);
    assert_eq!(
        *beta.identity.links.lock().unwrap(),
        [(user, LinkPurpose::Invite)]
    );
    let store = PgAccounts::new(beta.db.pool.clone());
    let account = store.account(user).await.unwrap().unwrap().profile;
    assert_eq!(account.status, AccountStatus::Invited);
    assert_eq!(account.display_name, "Ali Valiyev");
    assert_eq!(account.locale, Locale::Ru);

    // The first sign-in works, during the beta, although the account is new.
    beta.identity
        .made
        .lock()
        .unwrap()
        .insert(user, OffsetDateTime::now_utc());
    let mut claims = beta.issuer.claims(user, &["student"]);
    claims["email"] = json!("ali@example.test");
    let token = beta.issuer.sign(&claims);
    let me = beta.client.get("/api/v1/me", Some(&token)).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.json);

    let seen = beta.invite(id).await;
    assert_eq!(seen["invite"]["used"], 1);
    assert_eq!(seen["invite"]["status"], "active");
    assert_eq!(seen["accounts"][0]["userId"], user.to_string());
    assert_eq!(seen["accounts"][0]["email"], "ali@example.test");
    assert_eq!(seen["accounts"][0]["status"], "active");
    assert_eq!(
        audit_outcomes(&beta.db.pool).await,
        [
            ("invite.create", format!("invite:{id}"), "done"),
            ("user.sign_up", format!("user:{user}"), "done"),
            ("user.invite", format!("user:{user}"), "done"),
        ]
        .map(|(action, target, outcome)| (action.to_owned(), target, outcome.to_owned()))
    );
}

#[tokio::test]
async fn the_code_is_shown_once_and_stored_as_a_hash() {
    let beta = beta(true).await;
    let (id, code) = beta.code(1).await;
    assert_eq!(
        beta.sign_up(&code, "ali@example.test").await.status,
        StatusCode::ACCEPTED
    );
    let bare = code.replace('-', "");
    let list = beta
        .as_admin(Method::GET, "/api/v1/admin/invite-codes", None)
        .await;
    assert_eq!(list.json["items"][0]["id"], id.to_string());
    assert_eq!(list.json["items"][0]["note"], "Guruh 1");
    for shown in [list.json, beta.invite(id).await] {
        let shown = shown.to_string();
        assert!(!shown.contains(&code) && !shown.contains(&bare));
    }
    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT row_to_json(c)::text FROM accounts.invite_codes c
         UNION ALL SELECT row_to_json(u)::text FROM accounts.invite_uses u
         UNION ALL SELECT row_to_json(a)::text FROM admin.audit_log a",
    )
    .fetch_all(&beta.db.pool)
    .await
    .unwrap();
    assert!(stored.len() >= 4);
    for row in stored {
        assert!(!row.contains(&code) && !row.contains(&bare), "{row}");
        assert!(!row.contains("ali@example.test"), "{row}");
    }
}

#[tokio::test]
async fn the_last_use_goes_to_one_of_many_at_once() {
    let beta = beta(true).await;
    let (id, code) = beta.code(3).await;
    let tries: Vec<_> = (0..20).map(|n| format!("p{n}@example.test")).collect();
    let answers = join_all(tries.iter().map(|email| beta.sign_up(&code, email))).await;
    let taken = |status| answers.iter().filter(|a| a.status == status).count();
    assert_eq!(taken(StatusCode::ACCEPTED), 3);
    assert_eq!(taken(StatusCode::UNPROCESSABLE_ENTITY), 17);
    assert_eq!(beta.identity.accounts.lock().unwrap().len(), 3);
    assert_eq!(beta.profiles().await, 3);
    let seen = beta.invite(id).await;
    assert_eq!(seen["invite"]["used"], 3);
    assert_eq!(seen["invite"]["status"], "used_up");
    assert_eq!(seen["accounts"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn one_address_at_once_takes_one_use() {
    let beta = beta(true).await;
    let (id, code) = beta.code(10).await;
    let answers = join_all((0..8).map(|_| beta.sign_up(&code, "ali@example.test"))).await;
    assert!(answers.iter().all(|a| a.status == StatusCode::ACCEPTED));
    assert_eq!(beta.identity.accounts.lock().unwrap().len(), 1);
    assert_eq!(beta.profiles().await, 1);
    assert_eq!(beta.invite(id).await["invite"]["used"], 1);
}

#[tokio::test]
async fn a_use_comes_back_when_keycloak_fails() {
    let beta = beta(true).await;
    let (id, code) = beta.code(1).await;
    *beta.identity.down.lock().unwrap() = true;
    let down = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(down.status, StatusCode::SERVICE_UNAVAILABLE);
    *beta.identity.down.lock().unwrap() = false;
    assert_eq!(beta.invite(id).await["invite"]["used"], 0);
    *beta.identity.refuse.lock().unwrap() = Some("error-invalid-email".to_owned());
    let refused = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.json["code"], "unprocessable");
    assert_eq!(beta.invite(id).await["invite"]["used"], 0);
    assert_eq!(beta.profiles().await, 0);

    // The code still works, and its one use then is gone.
    let ok = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(ok.status, StatusCode::ACCEPTED);
    let outcomes: Vec<String> = audit_outcomes(&beta.db.pool)
        .await
        .into_iter()
        .filter(|(action, _, _)| action == "user.sign_up")
        .map(|(_, _, outcome)| outcome)
        .collect();
    assert_eq!(outcomes, ["failed", "failed", "done"]);
}

#[tokio::test]
async fn a_mail_that_fails_keeps_the_account_and_is_audited() {
    let beta = beta(true).await;
    let (id, code) = beta.code(1).await;
    *beta.identity.mail_down.lock().unwrap() = true;
    let answer = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(answer.status, StatusCode::ACCEPTED);
    beta.mails(1).await;
    assert_eq!(beta.invite(id).await["invite"]["used"], 1);
    let last = audit_outcomes(&beta.db.pool).await.pop().unwrap();
    assert_eq!(
        (last.0.as_str(), last.2.as_str()),
        ("user.invite", "failed")
    );
}

#[tokio::test]
async fn every_bad_code_gets_one_answer_whatever_the_address() {
    let beta = beta(true).await;
    beta.identity
        .add(Uuid::now_v7(), "taken@example.test", &[Role::Teacher]);
    let (_, used_up) = beta.code(1).await;
    assert_eq!(
        beta.sign_up(&used_up, "first@example.test").await.status,
        StatusCode::ACCEPTED
    );
    let (expired_id, expired) = beta.code(5).await;
    sqlx::query("UPDATE accounts.invite_codes SET expires_at = now() WHERE id = $1")
        .bind(expired_id)
        .execute(&beta.db.pool)
        .await
        .unwrap();
    let (revoked_id, revoked) = beta.code(5).await;
    let uri = format!("/api/v1/admin/invite-codes/{revoked_id}/revoke");
    let done = beta.as_admin(Method::POST, &uri, None).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    let again = beta.as_admin(Method::POST, &uri, None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(
        audit_actions(&beta.db.pool).await.pop().unwrap(),
        ("invite.revoke".to_owned(), format!("invite:{revoked_id}"))
    );
    assert_eq!(beta.invite(expired_id).await["invite"]["status"], "expired");
    assert_eq!(beta.invite(revoked_id).await["invite"]["status"], "revoked");

    let unknown = beta
        .sign_up("ABCD-EFGH-JKMN-PQRS", "new@example.test")
        .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(unknown.json["code"], "invite-code-invalid");
    for code in [&used_up, &expired, &revoked, "?"] {
        for email in [
            "new@example.test",
            "taken@example.test",
            "first@example.test",
        ] {
            let answer = beta.sign_up(code, email).await;
            assert_eq!(answer.status, unknown.status, "{email}");
            assert_eq!(answer.body, unknown.body, "{email}");
        }
    }
}

#[tokio::test]
async fn a_taken_address_gets_the_answer_of_a_new_one() {
    let beta = beta(true).await;
    let (id, code) = beta.code(1).await;
    let owner = Uuid::now_v7();
    beta.identity.add(owner, "taken@example.test", &[]);
    beta.identity.passwords.lock().unwrap().push(owner);
    let taken = beta.sign_up(&code, "taken@example.test").await;
    // The code kept its use, nothing was sent, and the owner's account is as it was.
    assert_eq!(beta.invite(id).await["invite"]["used"], 0);
    assert_eq!(beta.profiles().await, 0);
    assert!(beta.identity.links.lock().unwrap().is_empty());
    assert!(beta.identity.locales.lock().unwrap().is_empty());

    let new = beta.sign_up(&code, "new@example.test").await;
    assert_eq!(new.status, StatusCode::ACCEPTED);
    assert_eq!((taken.status, &taken.body), (new.status, &new.body));
    let names = |answer: &TestResponse| -> Vec<String> {
        let mut names: Vec<String> = answer.headers.keys().map(ToString::to_string).collect();
        names.sort();
        names
    };
    assert_eq!(names(&taken), names(&new));

    // A name or an address that Keycloak would refuse is refused before the address is looked
    // at: otherwise the two addresses would get different answers.
    for name in ["A<b", "A;b", "", " "] {
        for email in ["taken@example.test", "other@example.test"] {
            let body = json!({"code": code, "name": name, "email": email});
            let answer = beta
                .client
                .json(Method::POST, "/api/v1/sign-up", None, Some(body))
                .await;
            assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(answer.json["errors"][0]["field"], "name", "{email}");
        }
    }
}

/// core-api died after Keycloak made the account and before it was stored here.
#[tokio::test]
async fn a_sign_up_that_was_cut_off_can_be_repeated() {
    let beta = beta(true).await;
    let (id, code) = beta.code(1).await;
    let half_made = Uuid::now_v7();
    beta.identity.add(half_made, "ali@example.test", &[]);
    sqlx::query("INSERT INTO accounts.invite_uses (id, code_id) VALUES ($1, $2)")
        .bind(Uuid::now_v7())
        .bind(id)
        .execute(&beta.db.pool)
        .await
        .unwrap();
    beta.sql("UPDATE accounts.invite_codes SET used = 1").await;
    // While it may still be running, its use is its own.
    let early = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(early.status, StatusCode::UNPROCESSABLE_ENTITY);
    beta.sql("UPDATE accounts.invite_uses SET started_at = now() - interval '11 minutes'")
        .await;
    let answer = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.json);
    beta.mails(1).await;
    assert_eq!(
        *beta.identity.links.lock().unwrap(),
        [(half_made, LinkPurpose::Invite)]
    );
    let seen = beta.invite(id).await;
    assert_eq!(seen["invite"]["used"], 1);
    assert_eq!(seen["accounts"][0]["userId"], half_made.to_string());
}

/// The second lock: Keycloak's registration is closed; an account made there all the same gets
/// no profile.
#[tokio::test]
async fn an_account_nobody_invited_is_kept_out_and_an_old_one_is_not() {
    let beta = beta(true).await;
    let now = OffsetDateTime::now_utc();
    let account = |email: &str, made: OffsetDateTime| {
        let id = Uuid::now_v7();
        beta.identity.add(id, email, &[]);
        beta.identity.made.lock().unwrap().insert(id, made);
        id
    };
    let fresh = account("fresh@example.test", now + time::Duration::seconds(5));
    let old = account("old@example.test", now - time::Duration::days(1));
    let me = async |user: Uuid| beta.client.get("/api/v1/me", Some(&beta.token(user))).await;

    for _ in 0..2 {
        let refused = me(fresh).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
        assert_eq!(refused.json["code"], "invite-only");
    }
    assert_eq!(me(Uuid::now_v7()).await.status, StatusCode::FORBIDDEN);
    assert_eq!(beta.profiles().await, 0);
    // Keycloak does not answer: nobody is let in by mistake, and nobody is told a wrong reason.
    *beta.identity.down.lock().unwrap() = true;
    assert_eq!(me(old).await.status, StatusCode::SERVICE_UNAVAILABLE);
    *beta.identity.down.lock().unwrap() = false;
    assert_eq!(me(old).await.status, StatusCode::OK);
    // With a profile Keycloak is not asked again.
    *beta.identity.down.lock().unwrap() = true;
    assert_eq!(me(old).await.status, StatusCode::OK);
    *beta.identity.down.lock().unwrap() = false;

    // Staff made in Keycloak's console, and an account an administrator makes here.
    let teacher = account("teacher@example.test", now + time::Duration::seconds(5));
    let token = beta.issuer.token(teacher, &["teacher"]);
    let staff = beta.client.get("/api/v1/me", Some(&token)).await;
    assert_eq!(staff.status, StatusCode::OK);
    let body = json!({"email": "invited@example.test", "firstName": "A", "lastName": "B"});
    let made = beta
        .as_admin(Method::POST, "/api/v1/admin/users", Some(body))
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
    let invited: Uuid = made.json["id"].as_str().unwrap().parse().unwrap();
    beta.identity
        .made
        .lock()
        .unwrap()
        .insert(invited, now + time::Duration::seconds(5));
    assert_eq!(me(invited).await.status, StatusCode::OK);
}

#[tokio::test]
async fn the_beta_starts_once_and_starts_again_after_it_was_off() {
    let db = test_db(&[&accounts::MIGRATOR]).await;
    let first = record_invite_only(&db.pool, true).await.unwrap().unwrap();
    // A restart does not move the start: accounts made meanwhile stay out.
    assert_eq!(
        record_invite_only(&db.pool, true).await.unwrap(),
        Some(first)
    );
    assert_eq!(record_invite_only(&db.pool, false).await.unwrap(), None);
    let second = record_invite_only(&db.pool, true).await.unwrap().unwrap();
    assert!(second > first);
}

#[tokio::test]
async fn without_the_beta_nothing_changes() {
    let beta = beta(false).await;
    let (id, code) = beta.code(1).await;
    let answer = beta.sign_up(&code, "ali@example.test").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(answer.json["code"], "sign-up-off");
    assert_eq!(beta.invite(id).await["invite"]["used"], 0);
    // An account that registered in Keycloak just now gets its profile, and Keycloak is not asked.
    *beta.identity.down.lock().unwrap() = true;
    let me = beta
        .client
        .get("/api/v1/me", Some(&beta.token(Uuid::now_v7())))
        .await;
    assert_eq!(me.status, StatusCode::OK);
}

#[tokio::test]
async fn tries_are_limited_per_visitor_and_a_forged_address_gains_nothing() {
    let beta = beta(true).await;
    // Straight to core-api, a new address each time: they all share one small count.
    for n in 0..SIGN_UPS_UNVOUCHED {
        let secret = if n % 2 == 0 { "" } else { "a-guess" };
        let answer = beta.sign_up_from(secret, &format!("198.51.100.{n}")).await;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY, "{n}");
    }
    let over = beta.sign_up_from("", "203.0.113.9").await;
    assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(over.json["code"], "rate-limited");
    let wait: u64 = over.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=900).contains(&wait), "{wait}");

    // Visitors of the web app are not held up by that, each with a count of their own.
    for n in 0..SIGN_UPS_PER_VISITOR {
        let answer = beta.sign_up_from(WEB_SECRET, "192.0.2.1").await;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY, "{n}");
    }
    let over = beta.sign_up_from(WEB_SECRET, "192.0.2.1").await;
    assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS);
    // The total is the backstop: 60 and 300 are taken, 640 are left for everybody else.
    let mut allowed = 0;
    for n in 0..700 {
        let address = format!("2001:db8:0:{n:x}::1");
        match beta.sign_up_from(WEB_SECRET, &address).await.status {
            StatusCode::UNPROCESSABLE_ENTITY => allowed += 1,
            status => {
                assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
                break;
            }
        }
    }
    assert_eq!(allowed, 640);
}

#[tokio::test]
async fn only_administrators_reach_the_codes_and_their_input_is_checked() {
    let beta = beta(false).await;
    let uri = "/api/v1/admin/invite-codes";
    let student = beta.token(Uuid::now_v7());
    let teacher = beta.issuer.token(Uuid::now_v7(), &["teacher"]);
    let good = json!({"note": "a", "maxUses": 1, "expiresInDays": 1});
    for (token, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(student.as_str()), StatusCode::FORBIDDEN),
        (Some(teacher.as_str()), StatusCode::FORBIDDEN),
    ] {
        let detail = format!("{uri}/{}", Uuid::now_v7());
        let revoke = format!("{detail}/revoke");
        assert_eq!(beta.client.get(uri, token).await.status, status);
        assert_eq!(beta.client.get(&detail, token).await.status, status);
        for (uri, body) in [(uri, Some(good.clone())), (revoke.as_str(), None)] {
            let answer = beta.client.json(Method::POST, uri, token, body).await;
            assert_eq!(answer.status, status, "{uri}");
        }
    }
    for (field, value) in [
        ("note", json!(" ")),
        ("note", json!("x".repeat(201))),
        ("maxUses", json!(0)),
        ("maxUses", json!(1001)),
        ("expiresInDays", json!(0)),
        ("expiresInDays", json!(366)),
    ] {
        let mut body = good.clone();
        body[field] = value;
        let answer = beta.as_admin(Method::POST, uri, Some(body)).await;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(answer.json["errors"][0]["field"], field);
    }
    let missing = format!("{uri}/{}", Uuid::now_v7());
    let answer = beta.as_admin(Method::GET, &missing, None).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    // Pages, newest first.
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.insert(0, beta.code(1).await.0.to_string());
    }
    let first = beta
        .as_admin(Method::GET, &format!("{uri}?limit=2"), None)
        .await
        .json;
    let next = first["nextCursor"].as_str().unwrap();
    let second = beta
        .as_admin(Method::GET, &format!("{uri}?limit=2&cursor={next}"), None)
        .await
        .json;
    let listed: Vec<&str> = [&first, &second]
        .iter()
        .flat_map(|page| page["items"].as_array().unwrap())
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ids);
}
