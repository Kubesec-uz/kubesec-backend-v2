//! Notifications: the event consumer, the e-mail queue and sender, and the HTTP API.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use accounts::PgAccounts;
use accounts::app::UserRegistered;
use assessment::app::ExamPassed;
use axum::http::{Method, StatusCode};
use billing::app::{PaymentRefunded, PaymentSucceeded};
use billing::domain::{Period, Provider};
use catalog::PgCatalog;
use certificates::app::CertificateIssued;
use notifications::app::Mailer as _;
use notifications::config::EmailConfig;
use notifications::testing::{MailerMode, MemoryMailer};
use notifications::{
    EmailSender, MAX_EMAIL_ATTEMPTS, NotificationsState, NotifyConsumer, PgNotifications,
    SmtpMailer,
};
use platform::i18n::Locale;
use platform::outbox::{Actor, DomainEvent, EventEnvelope, EventHandler as _};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

const WEB: &str = "https://kubesec.example";

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    consumer: NotifyConsumer,
    store: PgNotifications,
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &community::MIGRATOR,
        &notifications::MIGRATOR,
    ])
    .await;
    let store = PgNotifications::new(db.pool.clone());
    let consumer = NotifyConsumer::new(
        store.clone(),
        Arc::new(PgAccounts::new(db.pool.clone())),
        Arc::new(PgCatalog::new(db.pool.clone())),
        Arc::new(community::PgCommunity::new(db.pool.clone())),
        WEB,
    );
    let issuer = TestIssuer::default();
    let (router, _) = notifications::router()
        .with_state(NotificationsState::new(store.clone()))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        db,
        issuer,
        client,
        consumer,
        store,
    }
}

async fn profile(pool: &PgPool, email: Option<&str>) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name, email) VALUES ($1, $2, $3)")
        .bind(id)
        .bind("[ISM FAMILIYA]")
        .bind(email)
        .execute(pool)
        .await
        .unwrap();
    id
}

fn envelope<E: DomainEvent>(event: &E) -> EventEnvelope {
    EventEnvelope {
        id: Uuid::now_v7(),
        kind: E::TYPE.to_owned(),
        version: E::VERSION,
        occurred_at: OffsetDateTime::now_utc(),
        actor: Actor::System,
        data: serde_json::to_value(event).unwrap(),
    }
}

async fn emails(pool: &PgPool, user: Uuid) -> Vec<(String, String, String)> {
    sqlx::query_as::<_, (String, String, String)>(
        "SELECT to_address, subject, body FROM notifications.emails WHERE user_id = $1 ORDER BY id",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn count(pool: &PgPool, sql: &'static str, user: Uuid) -> i64 {
    sqlx::query_scalar::<_, i64>(sql)
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn payment(user: Uuid) -> PaymentSucceeded {
    PaymentSucceeded {
        order_id: Uuid::now_v7(),
        user_id: user,
        plan: Plan::Pro,
        period: Period::Monthly,
        amount_tiyin: 100_000,
        provider: Provider::Payme,
    }
}

#[tokio::test]
async fn welcome_creates_one_notification_and_one_email_even_when_replayed() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, Some("learner@example.test")).await;
    let event = envelope(&UserRegistered { user_id: user });

    ctx.consumer.handle(&event).await.unwrap();
    ctx.consumer.handle(&event).await.unwrap();

    let token = ctx.issuer.token(user, &[]);
    let page = ctx
        .client
        .get("/api/v1/me/notifications", Some(&token))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.json["unreadCount"], 1);
    assert_eq!(page.json["nextCursor"], Value::Null);
    let items = page.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "welcome");
    assert_eq!(items[0]["title"], "Xush kelibsiz!");
    assert_eq!(items[0]["read"], false);
    assert!(items[0]["createdAt"].as_str().unwrap().ends_with('Z'));

    let sent = emails(&ctx.db.pool, user).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "learner@example.test");
    assert_eq!(sent[0].1, "Xush kelibsiz!");
    assert!(sent[0].2.starts_with("Assalomu alaykum, [ISM FAMILIYA]!"));
    assert!(sent[0].2.contains("https://kubesec.example/settings"));
}

#[tokio::test]
async fn course_emails_follow_the_switch_but_payment_emails_always_go() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, Some("learner@example.test")).await;
    let course =
        catalog::testing::insert_course(&ctx.db.pool, &catalog::testing::NewCourse::sample("k8s"))
            .await;
    let token = ctx.issuer.token(user, &[]);

    // Courses on (default): the certificate is e-mailed and names the course.
    let issued = CertificateIssued {
        certificate_id: Uuid::now_v7(),
        user_id: user,
        course_id: course.id,
        code: "KS-AAAA-BBBB-CCCC".to_owned(),
    };
    ctx.consumer.handle(&envelope(&issued)).await.unwrap();
    let sent = emails(&ctx.db.pool, user).await;
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]
            .2
            .contains("«[KURS] k8s» kursi uchun sertifikat tayyor")
    );

    // Switch course e-mail off.
    let put = ctx
        .client
        .json(
            Method::PUT,
            "/api/v1/me/notification-preferences",
            Some(&token),
            Some(json!([{"key": "courses", "email": false, "telegram": true}])),
        )
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.json);

    let passed = ExamPassed {
        user_id: user,
        exam_id: Uuid::now_v7(),
        course_id: course.id,
        attempt_id: Uuid::now_v7(),
        score_percent: 85,
    };
    ctx.consumer.handle(&envelope(&passed)).await.unwrap();
    ctx.consumer
        .handle(&envelope(&payment(user)))
        .await
        .unwrap();
    ctx.consumer
        .handle(&envelope(&PaymentRefunded {
            order_id: Uuid::now_v7(),
            user_id: user,
            amount_tiyin: 100_000,
            provider: Provider::Click,
        }))
        .await
        .unwrap();

    let sent = emails(&ctx.db.pool, user).await;
    let subjects: Vec<&str> = sent.iter().map(|e| e.1.as_str()).collect();
    assert_eq!(
        subjects,
        [
            "Sertifikat berildi",
            "Toʻlov qabul qilindi",
            "Toʻlov qaytarildi"
        ]
    );
    assert!(
        sent[1]
            .2
            .contains("«Pro» tarifi (oylik) faollashtirildi. Summa: 1\u{a0}000\u{a0}soʻm."),
        "{}",
        sent[1].2
    );

    // All four are in the app.
    let page = ctx
        .client
        .get("/api/v1/me/notifications", Some(&token))
        .await;
    let kinds: Vec<&str> = page.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "payment_refunded",
            "payment_succeeded",
            "exam_passed",
            "certificate_issued"
        ]
    );
    assert_eq!(
        page.json["items"][2]["body"],
        "«[KURS] k8s» imtihoni natijasi: 85%"
    );
}

#[tokio::test]
async fn no_email_without_an_address_or_for_a_blocked_account() {
    let ctx = setup().await;
    let no_address = profile(&ctx.db.pool, None).await;
    let blocked = profile(&ctx.db.pool, Some("blocked@example.test")).await;
    sqlx::query(
        "UPDATE accounts.profiles SET blocked_at = now(), blocked_reason = 'test' WHERE id = $1",
    )
    .bind(blocked)
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    for user in [no_address, blocked] {
        ctx.consumer
            .handle(&envelope(&payment(user)))
            .await
            .unwrap();
        let notes = count(
            &ctx.db.pool,
            "SELECT count(*) FROM notifications.notifications WHERE user_id = $1",
            user,
        )
        .await;
        assert_eq!(notes, 1);
        assert!(emails(&ctx.db.pool, user).await.is_empty());
    }
}

#[tokio::test]
async fn a_user_without_a_profile_gets_the_notification_but_no_email() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    ctx.consumer
        .handle(&envelope(&payment(user)))
        .await
        .unwrap();
    assert!(emails(&ctx.db.pool, user).await.is_empty());
    let notes = count(
        &ctx.db.pool,
        "SELECT count(*) FROM notifications.notifications WHERE user_id = $1",
        user,
    )
    .await;
    assert_eq!(notes, 1);
}

#[tokio::test]
async fn other_events_are_ignored() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, Some("learner@example.test")).await;
    let mut event = envelope(&UserRegistered { user_id: user });
    event.kind = "lesson.completed".to_owned();
    ctx.consumer.handle(&event).await.unwrap();
    let notes = count(
        &ctx.db.pool,
        "SELECT count(*) FROM notifications.notifications WHERE user_id = $1",
        user,
    )
    .await;
    assert_eq!(notes, 0);
}

#[tokio::test]
async fn list_pages_and_mark_read() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, None).await;
    let other = profile(&ctx.db.pool, None).await;
    for _ in 0..3 {
        ctx.consumer
            .handle(&envelope(&payment(user)))
            .await
            .unwrap();
    }
    ctx.consumer
        .handle(&envelope(&payment(other)))
        .await
        .unwrap();
    let token = ctx.issuer.token(user, &[]);
    let other_token = ctx.issuer.token(other, &[]);

    let first = ctx
        .client
        .get("/api/v1/me/notifications?limit=2", Some(&token))
        .await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.json["items"].as_array().unwrap().len(), 2);
    assert_eq!(first.json["unreadCount"], 3);
    let cursor = first.json["nextCursor"].as_str().unwrap().to_owned();
    let second = ctx
        .client
        .get(
            &format!("/api/v1/me/notifications?limit=2&cursor={cursor}"),
            Some(&token),
        )
        .await;
    let second_items = second.json["items"].as_array().unwrap();
    assert_eq!(second_items.len(), 1);
    assert_eq!(second.json["nextCursor"], Value::Null);
    let newest = first.json["items"][0]["id"].as_str().unwrap().to_owned();
    let oldest = second_items[0]["id"].as_str().unwrap().to_owned();
    assert!(oldest < newest);

    // Bad limit and cursor.
    let bad = ctx
        .client
        .get("/api/v1/me/notifications?limit=0", Some(&token))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad = ctx
        .client
        .get("/api/v1/me/notifications?cursor=nope", Some(&token))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Someone else's id changes nothing.
    let other_page = ctx
        .client
        .get("/api/v1/me/notifications", Some(&other_token))
        .await;
    let other_id = other_page.json["items"][0]["id"].clone();
    let read = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/me/notifications/read",
            Some(&token),
            Some(json!({"ids": [other_id, newest]})),
        )
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT);
    let after = ctx
        .client
        .get("/api/v1/me/notifications", Some(&token))
        .await;
    assert_eq!(after.json["unreadCount"], 2);
    assert_eq!(after.json["items"][0]["read"], true);
    let other_after = ctx
        .client
        .get("/api/v1/me/notifications", Some(&other_token))
        .await;
    assert_eq!(other_after.json["unreadCount"], 1);

    // `{}` marks all.
    let all = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/me/notifications/read",
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert_eq!(all.status, StatusCode::NO_CONTENT);
    let after = ctx
        .client
        .get("/api/v1/me/notifications", Some(&token))
        .await;
    assert_eq!(after.json["unreadCount"], 0);

    // Limits and shape.
    let too_many: Vec<Uuid> = (0..101).map(|_| Uuid::now_v7()).collect();
    let refused = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/me/notifications/read",
            Some(&token),
            Some(json!({ "ids": too_many })),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/me/notifications/read",
            Some(&token),
            Some(json!({"all": true})),
        )
        .await;
    assert!(unknown.status.is_client_error(), "{}", unknown.status);

    // A token is required.
    let anonymous = ctx.client.get("/api/v1/me/notifications", None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn preferences_have_defaults_and_validate_keys() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.issuer.token(user, &[]);
    let defaults = ctx
        .client
        .get("/api/v1/me/notification-preferences", Some(&token))
        .await;
    assert_eq!(defaults.status, StatusCode::OK);
    assert_eq!(
        defaults.json,
        json!([
            {"key": "courses", "email": true, "telegram": true},
            {"key": "reminders", "email": true, "telegram": true},
            {"key": "community", "email": false, "telegram": false},
        ])
    );

    let put = ctx
        .client
        .json(
            Method::PUT,
            "/api/v1/me/notification-preferences",
            Some(&token),
            Some(json!([
                {"key": "community", "email": true, "telegram": false},
                {"key": "reminders", "email": false, "telegram": false},
            ])),
        )
        .await;
    assert_eq!(put.status, StatusCode::OK);
    assert_eq!(
        put.json,
        json!([
            {"key": "courses", "email": true, "telegram": true},
            {"key": "reminders", "email": false, "telegram": false},
            {"key": "community", "email": true, "telegram": false},
        ])
    );
    // A second PUT changes only its key.
    let put = ctx
        .client
        .json(
            Method::PUT,
            "/api/v1/me/notification-preferences",
            Some(&token),
            Some(json!([{"key": "community", "email": false, "telegram": true}])),
        )
        .await;
    assert_eq!(
        put.json[2],
        json!({"key": "community", "email": false, "telegram": true})
    );
    assert_eq!(
        put.json[1],
        json!({"key": "reminders", "email": false, "telegram": false})
    );

    for body in [
        json!([{"key": "courses", "email": true, "telegram": true},
               {"key": "courses", "email": false, "telegram": true}]),
        json!([{"key": "marketing", "email": true, "telegram": true}]),
        json!([{"key": "courses", "email": true}]),
        json!({"key": "courses", "email": true, "telegram": true}),
    ] {
        let refused = ctx
            .client
            .json(
                Method::PUT,
                "/api/v1/me/notification-preferences",
                Some(&token),
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body} → {}",
            refused.json
        );
    }
    let anonymous = ctx
        .client
        .get("/api/v1/me/notification-preferences", None)
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

/// The in-app list is rendered when it is read, in the request's language; an e-mail is written
/// when it is queued, in the recipient's profile language (D-203).
#[tokio::test]
async fn the_list_speaks_the_readers_language_and_email_the_recipients() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, Some("learner@example.test")).await;
    sqlx::query("UPDATE accounts.profiles SET locale = 'ru' WHERE id = $1")
        .bind(user)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    ctx.consumer
        .handle(&envelope(&payment(user)))
        .await
        .unwrap();

    let sent = emails(&ctx.db.pool, user).await;
    assert_eq!(sent[0].1, "Платёж получен");
    assert_eq!(
        sent[0].2,
        "Здравствуйте, [ISM FAMILIYA]!\n\n\
         Тариф «Pro» (на месяц) активирован. Сумма: 1\u{a0}000\u{a0}сум.\n\n\
         Все уведомления: https://kubesec.example/notifications\n\
         Настройка уведомлений: https://kubesec.example/settings\n\n— KubeSec\n"
    );
    let mailer = Arc::new(MemoryMailer::new());
    EmailSender::new(ctx.store.clone(), mailer.clone())
        .send_due(10)
        .await
        .unwrap();
    assert_eq!(mailer.sent()[0].language, Locale::Ru);

    let token = ctx.issuer.token(user, &[]);
    let list = |language: Option<&'static str>| {
        let client = match language {
            Some(language) => ctx.client.in_language(language),
            None => ctx.client.clone(),
        };
        let token = token.clone();
        async move {
            let page = client.get("/api/v1/me/notifications", Some(&token)).await;
            assert_eq!(page.status, StatusCode::OK);
            (
                page.json["items"][0]["title"].as_str().unwrap().to_owned(),
                page.json["items"][0]["body"].as_str().unwrap().to_owned(),
            )
        }
    };
    assert_eq!(
        list(None).await,
        (
            "Toʻlov qabul qilindi".to_owned(),
            "«Pro» tarifi (oylik) faollashtirildi. Summa: 1\u{a0}000\u{a0}soʻm.".to_owned()
        )
    );
    assert_eq!(
        list(Some("en-GB,en;q=0.9")).await,
        (
            "Payment received".to_owned(),
            "The Pro plan (monthly) is now active. Amount: UZS\u{a0}1,000.".to_owned()
        )
    );
    assert_eq!(list(Some("ru")).await.0, "Платёж получен");
    assert_eq!(list(Some("de")).await.0, "Toʻlov qabul qilindi");

    // A row written before step 19 has no stored text: its Uzbek is shown in any language.
    sqlx::query(
        "UPDATE notifications.notifications SET title_text = NULL, body_text = NULL,
                title = 'Eski sarlavha', body = 'Eski matn' WHERE user_id = $1",
    )
    .bind(user)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        list(Some("en")).await,
        ("Eski sarlavha".to_owned(), "Eski matn".to_owned())
    );
}

async fn queue_email(ctx: &Ctx, address: &str) -> Uuid {
    let user = profile(&ctx.db.pool, Some(address)).await;
    ctx.consumer
        .handle(&envelope(&payment(user)))
        .await
        .unwrap();
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM notifications.emails WHERE user_id = $1")
        .bind(user)
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap()
}

async fn email_state(pool: &PgPool, id: Uuid) -> (i32, bool, bool, Option<String>) {
    sqlx::query_as::<_, (i32, bool, bool, Option<String>)>(
        "SELECT attempts, sent_at IS NOT NULL, failed_at IS NOT NULL, last_error
         FROM notifications.emails WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn make_due(pool: &PgPool) {
    sqlx::query("UPDATE notifications.emails SET next_attempt_at = now()")
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn sender_sends_retries_and_gives_up() {
    let ctx = setup().await;
    let mailer = Arc::new(MemoryMailer::new());
    let sender = EmailSender::new(ctx.store.clone(), mailer.clone());

    // Success.
    let ok = queue_email(&ctx, "ok@example.test").await;
    let stats = sender.send_due(10).await.unwrap();
    assert_eq!((stats.sent, stats.retried, stats.failed), (1, 0, 0));
    assert_eq!(email_state(&ctx.db.pool, ok).await, (1, true, false, None));
    assert_eq!(mailer.sent()[0].to, "ok@example.test");
    assert_eq!(mailer.sent()[0].subject, "Toʻlov qabul qilindi");
    // Nothing is due any more.
    assert_eq!(sender.send_due(10).await.unwrap().sent, 0);

    // Transient failures are retried later, then given up.
    mailer.set_mode(MailerMode::Transient);
    let flaky = queue_email(&ctx, "flaky@example.test").await;
    let stats = sender.send_due(10).await.unwrap();
    assert_eq!((stats.sent, stats.retried, stats.failed), (0, 1, 0));
    let (attempts, sent, failed, error) = email_state(&ctx.db.pool, flaky).await;
    assert_eq!((attempts, sent, failed), (1, false, false));
    assert!(error.unwrap().contains("relay unavailable"));
    // Not due yet: the backoff moved it into the future.
    assert_eq!(sender.send_due(10).await.unwrap().retried, 0);
    for _ in 1..MAX_EMAIL_ATTEMPTS {
        make_due(&ctx.db.pool).await;
        sender.send_due(10).await.unwrap();
    }
    let (attempts, sent, failed, _) = email_state(&ctx.db.pool, flaky).await;
    assert_eq!((attempts, sent, failed), (MAX_EMAIL_ATTEMPTS, false, true));

    // Permanent failures are given up at once.
    mailer.set_mode(MailerMode::Permanent);
    let bad = queue_email(&ctx, "bad@example.test").await;
    let stats = sender.send_due(10).await.unwrap();
    assert_eq!((stats.sent, stats.retried, stats.failed), (0, 0, 1));
    assert!(email_state(&ctx.db.pool, bad).await.2);

    // Old finished rows are purged; recent ones stay.
    assert_eq!(sender.purge().await.unwrap(), 0);
    sqlx::query(
        "UPDATE notifications.emails SET created_at = now() - interval '31 days' WHERE id = $1",
    )
    .bind(ok)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(sender.purge().await.unwrap(), 1);
}

#[tokio::test]
async fn smtp_mailer_reports_bad_addresses_and_unreachable_servers() {
    let config = EmailConfig {
        // Nothing listens on port 9 of the loopback address.
        smtp_url: "smtp://127.0.0.1:9".to_owned().into(),
        from: "KubeSec <no-reply@kubesec.example>".to_owned(),
    };
    assert!(config.is_plaintext());
    let mailer = SmtpMailer::new(&config).unwrap();
    let bad = mailer
        .send("not an address", "s", "b", Locale::Uz)
        .await
        .unwrap_err();
    assert!(
        matches!(bad, notifications::app::SendError::Permanent(_)),
        "{bad}"
    );
    let down = mailer
        .send("someone@example.test", "s", "b", Locale::Uz)
        .await
        .unwrap_err();
    assert!(
        matches!(down, notifications::app::SendError::Transient(_)),
        "{down}"
    );

    let tls = EmailConfig {
        smtp_url: "smtp://user:pass@smtp.example.test:587?tls=required"
            .to_owned()
            .into(),
        from: "no-reply@kubesec.example".to_owned(),
    };
    assert!(!tls.is_plaintext());
    assert!(
        SmtpMailer::new(&EmailConfig {
            smtp_url: "http://wrong".to_owned().into(),
            from: "no-reply@kubesec.example".to_owned(),
        })
        .is_err()
    );
}

/// SMTP delivery against Mailpit. Uses `KUBESEC_TEST_SMTP_PORT` / `KUBESEC_TEST_MAILPIT_URL`
/// when set, else starts a Mailpit container.
#[tokio::test]
async fn smtp_mailer_delivers_to_mailpit() {
    use testcontainers::GenericImage;
    use testcontainers::core::{ContainerPort, WaitFor};
    use testcontainers::runners::AsyncRunner as _;

    let mut _container = None;
    let (smtp, api) = if let (Ok(port), Ok(url)) = (
        std::env::var("KUBESEC_TEST_SMTP_PORT"),
        std::env::var("KUBESEC_TEST_MAILPIT_URL"),
    ) {
        (format!("smtp://127.0.0.1:{port}"), url)
    } else {
        let container = GenericImage::new("docker.io/axllent/mailpit", "v1.35.1")
            .with_exposed_port(ContainerPort::Tcp(1025))
            .with_exposed_port(ContainerPort::Tcp(8025))
            .with_wait_for(WaitFor::message_on_stdout("accessible via"))
            .start()
            .await
            .expect("start Mailpit");
        let host = container.get_host().await.unwrap();
        let smtp_port = container.get_host_port_ipv4(1025).await.unwrap();
        let http_port = container.get_host_port_ipv4(8025).await.unwrap();
        _container = Some(container);
        (
            format!("smtp://{host}:{smtp_port}"),
            format!("http://{host}:{http_port}"),
        )
    };

    let mailer = SmtpMailer::new(&EmailConfig {
        smtp_url: smtp.into(),
        from: "KubeSec <no-reply@kubesec.example>".to_owned(),
    })
    .unwrap();
    let to = format!("{}@example.test", Uuid::now_v7().simple());
    let subject = "Платёж получен";
    let body = "Здравствуйте!\n\nТариф «Pro» (на месяц) активирован.\n";

    let mut last = None;
    for _ in 0..60 {
        match mailer.send(&to, subject, body, Locale::Ru).await {
            Ok(()) => {
                last = None;
                break;
            }
            Err(error) => {
                last = Some(error);
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
        }
    }
    assert!(last.is_none(), "send failed: {last:?}");

    let search: Value = reqwest::get(format!("{api}/api/v1/search?query=to:{to}"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let messages = search["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "{search}");
    assert_eq!(messages[0]["Subject"], subject);
    assert_eq!(messages[0]["From"]["Address"], "no-reply@kubesec.example");
    let id = messages[0]["ID"].as_str().unwrap();
    let message: Value = reqwest::get(format!("{api}/api/v1/message/{id}"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(message["To"][0]["Address"], to.as_str());
    assert_eq!(
        message["Text"].as_str().unwrap().replace("\r\n", "\n"),
        body
    );
    // The message names its language (RFC 3282).
    let headers: Value = reqwest::get(format!("{api}/api/v1/message/{id}/headers"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(headers["Content-Language"], json!(["ru"]), "{headers}");
}

#[tokio::test]
async fn forum_replies_follow_the_community_switch() {
    let ctx = setup().await;
    let author = profile(&ctx.db.pool, Some("author@example.test")).await;
    let replier = profile(&ctx.db.pool, Some("replier@example.test")).await;
    let community = community::PgCommunity::new(ctx.db.pool.clone());
    let thread = match community
        .create_thread(author, "Savol sarlavhasi", "[MATN]", "cks")
        .await
        .unwrap()
    {
        community::Posted::Stored(row) => row.id,
        community::Posted::RateLimited => panic!("rate limited"),
    };
    let reply = community::app::ThreadReplied {
        thread_id: thread,
        thread_author_id: author,
        comment_id: Uuid::now_v7(),
        replier_id: replier,
    };
    // Community e-mail is off by default: in-app only.
    ctx.consumer.handle(&envelope(&reply)).await.unwrap();
    assert!(emails(&ctx.db.pool, author).await.is_empty());
    let token = ctx.issuer.token(author, &[]);
    let page = ctx
        .client
        .get("/api/v1/me/notifications", Some(&token))
        .await;
    assert_eq!(page.json["items"][0]["kind"], "forum_reply");
    assert_eq!(
        page.json["items"][0]["body"],
        "[ISM FAMILIYA] savolingizga javob berdi: «Savol sarlavhasi»"
    );
    // It opens the thread's page.
    assert_eq!(
        page.json["items"][0]["link"],
        format!("/community/threads/{thread}")
    );

    // Switched on: e-mailed.
    ctx.client
        .json(
            Method::PUT,
            "/api/v1/me/notification-preferences",
            Some(&token),
            Some(json!([{"key": "community", "email": true, "telegram": false}])),
        )
        .await;
    ctx.consumer.handle(&envelope(&reply)).await.unwrap();
    let sent = emails(&ctx.db.pool, author).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, "Forumda javob");
    // The replier is not notified.
    assert!(emails(&ctx.db.pool, replier).await.is_empty());
}

#[tokio::test]
async fn a_live_lesson_on_air_reaches_reminder_holders_with_a_link() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, Some("learner@example.test")).await;
    let lecture = Uuid::now_v7();
    let due = envelope(&live::app::ReminderDue {
        user_id: user,
        lecture_id: lecture,
        title: "Kubernetes\ntarmoqlari".to_owned(),
    });
    ctx.consumer.handle(&due).await.unwrap();
    ctx.consumer.handle(&due).await.unwrap();

    let stored: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT kind, title, body, link FROM notifications.notifications WHERE user_id = $1",
    )
    .bind(user)
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        stored,
        [(
            "live_starting".to_owned(),
            "Jonli dars boshlandi".to_owned(),
            "«Kubernetes tarmoqlari» jonli darsi efirda. Qoʻshiling!".to_owned(),
            Some(format!("/live/{lecture}")),
        )]
    );
    // Reminders are e-mailed by default.
    let sent = emails(&ctx.db.pool, user).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, "Jonli dars boshlandi");
}
