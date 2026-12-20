//! The first administrator at core-api's start (D-116).

use std::sync::Arc;

use accounts::app::AccountsAdmin as _;
use accounts::identity::{IdentityAdmin, LinkPurpose, Role};
use admin::bootstrap::SYSTEM_ACTOR;
use admin::{Bootstrap, BootstrapAdmin, BootstrapOutcome};
use platform::testing::{TestDb, test_db};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::common::{FakeIdentity, audit_outcomes};

const EMAIL: &str = "boss@kubesec.example";

async fn database() -> TestDb {
    test_db(&[&accounts::MIGRATOR, &admin::MIGRATOR]).await
}

/// One core-api instance: its own pool, the shared Keycloak.
fn instance(pool: &PgPool, identity: &Arc<FakeIdentity>) -> Bootstrap {
    Bootstrap::new(
        pool.clone(),
        Arc::new(accounts::PgAccounts::new(pool.clone())),
        Some(identity.clone() as Arc<dyn IdentityAdmin>),
    )
}

fn wanted() -> BootstrapAdmin {
    BootstrapAdmin::from_values(Some(" Boss@KubeSec.example "), Some("Dilnoza  Rahimova"))
        .unwrap()
        .unwrap()
}

fn accounts_of(identity: &FakeIdentity) -> Vec<(String, Vec<Role>)> {
    identity
        .accounts
        .lock()
        .unwrap()
        .values()
        .cloned()
        .collect()
}

fn links_of(identity: &FakeIdentity) -> Vec<(Uuid, LinkPurpose)> {
    identity.links.lock().unwrap().clone()
}

async fn actors(pool: &PgPool) -> Vec<Uuid> {
    sqlx::query_scalar("SELECT actor_id FROM admin.audit_log ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_first_start_creates_one_admin_and_sends_one_invitation() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());

    let outcome = instance(&db.pool, &identity)
        .run(Some(&wanted()))
        .await
        .unwrap();

    let BootstrapOutcome::Created { id, invited: true } = outcome else {
        panic!("not created: {outcome:?}");
    };
    // One account in Keycloak, with the e-mail as given (trimmed, lower case) and the role only.
    assert_eq!(
        accounts_of(&identity),
        [(EMAIL.to_owned(), vec![Role::KubesecAdmin])]
    );
    // One e-mail: the invitation to confirm the address and choose a password.
    assert_eq!(links_of(&identity), [(id, LinkPurpose::Invite)]);
    // The profile is invited, with the role, so the admin app lists it at once.
    let accounts = accounts::PgAccounts::new(db.pool.clone());
    let account = accounts.account(id).await.unwrap().unwrap();
    assert_eq!(account.profile.display_name, "Dilnoza Rahimova");
    assert_eq!(account.profile.email.as_deref(), Some(EMAIL));
    assert!(account.invited_at.is_some());
    let roles: Vec<String> = sqlx::query_scalar("SELECT unnest(roles) FROM accounts.profiles")
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(roles, ["kubesec-admin"]);
    // Audited, by core-api itself.
    let target = format!("user:{id}");
    assert_eq!(
        audit_outcomes(&db.pool).await,
        [
            (
                "admin.bootstrap".to_owned(),
                target.clone(),
                "done".to_owned()
            ),
            ("user.invite".to_owned(), target, "done".to_owned()),
        ]
    );
    assert_eq!(actors(&db.pool).await, [SYSTEM_ACTOR, SYSTEM_ACTOR]);
}

#[tokio::test]
async fn later_and_parallel_starts_create_nothing_more() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    let first = instance(&db.pool, &identity);
    assert!(matches!(
        first.run(Some(&wanted())).await.unwrap(),
        BootstrapOutcome::Created { .. }
    ));

    // A second start, while the administrator has not signed in yet (still invited).
    let again = first.run(Some(&wanted())).await.unwrap();
    assert_eq!(again, BootstrapOutcome::AdminExists);

    // Several instances at once, each with its own connections.
    let mut starts = Vec::new();
    for _ in 0..4 {
        let pool = PgPoolOptions::new()
            .max_connections(3)
            .connect(&db.url)
            .await
            .unwrap();
        let bootstrap = instance(&pool, &identity);
        starts.push(tokio::spawn(async move {
            bootstrap.run(Some(&wanted())).await.unwrap()
        }));
    }
    for start in starts {
        assert_eq!(start.await.unwrap(), BootstrapOutcome::AdminExists);
    }

    assert_eq!(accounts_of(&identity).len(), 1);
    assert_eq!(links_of(&identity).len(), 1);
    assert_eq!(audit_outcomes(&db.pool).await.len(), 2);
}

#[tokio::test]
async fn instances_that_start_together_create_one_admin() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());

    let mut starts = Vec::new();
    for _ in 0..5 {
        let pool = PgPoolOptions::new()
            .max_connections(3)
            .connect(&db.url)
            .await
            .unwrap();
        let bootstrap = instance(&pool, &identity);
        starts.push(tokio::spawn(async move {
            bootstrap.run(Some(&wanted())).await.unwrap()
        }));
    }
    let mut outcomes = Vec::new();
    for start in starts {
        outcomes.push(start.await.unwrap());
    }

    let created = outcomes
        .iter()
        .filter(|o| matches!(o, BootstrapOutcome::Created { .. }))
        .count();
    let waited = outcomes
        .iter()
        .filter(|o| **o == BootstrapOutcome::AdminExists)
        .count();
    assert_eq!((created, waited), (1, 4), "{outcomes:?}");
    assert_eq!(accounts_of(&identity).len(), 1);
    assert_eq!(links_of(&identity).len(), 1);
}

#[tokio::test]
async fn an_existing_admin_means_no_action() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    // An administrator who signed in before: Keycloak has the account, the profile has the role.
    let admin = Uuid::now_v7();
    identity.add(admin, "owner@kubesec.example", &[Role::KubesecAdmin]);
    sqlx::query(
        "INSERT INTO accounts.profiles (id, display_name, email, roles) \
         VALUES ($1, 'Owner', 'owner@kubesec.example', '{kubesec-admin}')",
    )
    .bind(admin)
    .execute(&db.pool)
    .await
    .unwrap();

    let outcome = instance(&db.pool, &identity)
        .run(Some(&wanted()))
        .await
        .unwrap();

    assert_eq!(outcome, BootstrapOutcome::AdminExists);
    assert_eq!(accounts_of(&identity).len(), 1);
    assert!(links_of(&identity).is_empty());
    assert!(audit_outcomes(&db.pool).await.is_empty());
}

#[tokio::test]
async fn a_blocked_admin_does_not_count() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    sqlx::query(
        "INSERT INTO accounts.profiles (id, display_name, email, roles, blocked_at) \
         VALUES ($1, 'Gone', 'gone@kubesec.example', '{kubesec-admin}', now())",
    )
    .bind(Uuid::now_v7())
    .execute(&db.pool)
    .await
    .unwrap();

    let outcome = instance(&db.pool, &identity)
        .run(Some(&wanted()))
        .await
        .unwrap();

    assert!(
        matches!(outcome, BootstrapOutcome::Created { .. }),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn an_empty_variable_means_no_action() {
    for email in [None, Some(""), Some("   ")] {
        assert_eq!(
            BootstrapAdmin::from_values(email, Some("Ism")).unwrap(),
            None
        );
    }
    // A value that is not an address stops the start instead.
    assert!(BootstrapAdmin::from_values(Some("boss"), None).is_err());

    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    let outcome = instance(&db.pool, &identity).run(None).await.unwrap();

    assert_eq!(outcome, BootstrapOutcome::NotWanted);
    assert!(accounts_of(&identity).is_empty());
    assert!(links_of(&identity).is_empty());
    assert!(audit_outcomes(&db.pool).await.is_empty());
}

#[tokio::test]
async fn an_existing_account_with_the_address_is_left_alone() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    // Somebody registered the address before core-api started.
    let learner = Uuid::now_v7();
    identity.add(learner, EMAIL, &[]);

    let outcome = instance(&db.pool, &identity)
        .run(Some(&wanted()))
        .await
        .unwrap();

    assert_eq!(outcome, BootstrapOutcome::EmailTaken);
    assert!(identity.roles(learner).is_empty());
    assert!(links_of(&identity).is_empty());
    let profiles: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts.profiles")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(profiles, 0);
    assert_eq!(
        audit_outcomes(&db.pool).await,
        [(
            "admin.bootstrap".to_owned(),
            "user:new".to_owned(),
            "failed".to_owned()
        )]
    );
}

#[tokio::test]
async fn keycloak_down_creates_nothing_and_a_later_attempt_does() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    let bootstrap = instance(&db.pool, &identity);

    *identity.down.lock().unwrap() = true;
    assert!(bootstrap.run(Some(&wanted())).await.is_err());
    assert!(accounts_of(&identity).is_empty());

    *identity.down.lock().unwrap() = false;
    let outcome = bootstrap.run(Some(&wanted())).await.unwrap();
    assert!(matches!(
        outcome,
        BootstrapOutcome::Created { invited: true, .. }
    ));
    assert_eq!(links_of(&identity).len(), 1);
}

#[tokio::test]
async fn a_start_that_stopped_after_keycloak_created_the_account_is_finished() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    // What a start leaves when it stops between Keycloak's answer and the role: the account, and
    // the pending entry that names it.
    let id = Uuid::now_v7();
    identity.add(id, EMAIL, &[]);
    sqlx::query(
        "INSERT INTO admin.audit_log (id, actor_id, action, target, outcome) \
         VALUES ($1, $2, 'admin.bootstrap', $3, 'pending')",
    )
    .bind(Uuid::now_v7())
    .bind(SYSTEM_ACTOR)
    .bind(format!("user:{id}"))
    .execute(&db.pool)
    .await
    .unwrap();

    let outcome = instance(&db.pool, &identity)
        .run(Some(&wanted()))
        .await
        .unwrap();

    assert_eq!(outcome, BootstrapOutcome::Created { id, invited: true });
    assert_eq!(identity.roles(id), [Role::KubesecAdmin]);
    assert_eq!(links_of(&identity), [(id, LinkPurpose::Invite)]);
    let outcomes: Vec<String> = audit_outcomes(&db.pool)
        .await
        .into_iter()
        .map(|(action, _, outcome)| format!("{action} {outcome}"))
        .collect();
    assert_eq!(outcomes, ["admin.bootstrap done", "user.invite done"]);
}

#[tokio::test]
async fn a_failed_invitation_is_logged_and_not_repeated() {
    let db = database().await;
    let identity = Arc::new(FakeIdentity::default());
    let bootstrap = instance(&db.pool, &identity);
    *identity.mail_down.lock().unwrap() = true;

    let outcome = bootstrap.run(Some(&wanted())).await.unwrap();
    assert!(matches!(
        outcome,
        BootstrapOutcome::Created { invited: false, .. }
    ));
    let invite = audit_outcomes(&db.pool).await.pop().unwrap();
    assert_eq!(
        (invite.0.as_str(), invite.2.as_str()),
        ("user.invite", "failed")
    );

    // The account exists; the next start does not create another one.
    *identity.mail_down.lock().unwrap() = false;
    assert_eq!(
        bootstrap.run(Some(&wanted())).await.unwrap(),
        BootstrapOutcome::AdminExists
    );
    assert_eq!(accounts_of(&identity).len(), 1);
}

#[tokio::test]
async fn without_keycloak_nothing_is_created() {
    let db = database().await;
    let bootstrap = Bootstrap::new(
        db.pool.clone(),
        Arc::new(accounts::PgAccounts::new(db.pool.clone())),
        None,
    );
    let outcome = bootstrap.run(Some(&wanted())).await.unwrap();
    assert_eq!(outcome, BootstrapOutcome::NoIdentityProvider);
    assert!(audit_outcomes(&db.pool).await.is_empty());
}
