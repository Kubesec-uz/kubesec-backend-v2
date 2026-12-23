//! Points consumer (idempotency, rules, achievements), Redis leaderboards and the HTTP API.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use accounts::PgAccounts;
use assessment::app::PointsLookup;
use axum::http::StatusCode;
use gamification::{GamificationState, Leaderboard, PgGamification, PointsConsumer};
use learning::PgLearning;
use platform::outbox::{Actor, EventEnvelope, EventHandler};
use platform::testing::{TestClient, TestDb, TestIssuer, redis, test_db};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    consumer: PointsConsumer,
    leaderboard: Leaderboard,
    store: PgGamification,
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &learning::MIGRATOR,
        &gamification::MIGRATOR,
    ])
    .await;
    let leaderboard = Leaderboard::new(redis().await, format!("t{}", Uuid::now_v7().simple()));
    let store = PgGamification::new(db.pool.clone());
    let consumer = PointsConsumer::new(store.clone(), leaderboard.clone());
    let state = GamificationState::new(
        store.clone(),
        leaderboard.clone(),
        Arc::new(PgAccounts::new(db.pool.clone())),
        Arc::new(PgLearning::new(db.pool.clone())),
    );
    let issuer = TestIssuer::default();
    let (router, _) = gamification::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        db,
        issuer,
        client,
        consumer,
        leaderboard,
        store,
    }
}

fn envelope(kind: &str, data: Value, at: OffsetDateTime) -> EventEnvelope {
    EventEnvelope {
        id: Uuid::now_v7(),
        kind: kind.to_owned(),
        version: 1,
        occurred_at: at,
        actor: Actor::System,
        data,
    }
}

fn lesson(user: Uuid, kind: &str, course_completed: bool) -> EventEnvelope {
    envelope(
        "lesson.completed",
        json!({"userId": user, "lessonId": Uuid::now_v7(), "courseId": Uuid::now_v7(),
               "lessonKind": kind, "courseCompleted": course_completed}),
        OffsetDateTime::now_utc(),
    )
}

fn exam(user: Uuid) -> EventEnvelope {
    envelope(
        "exam.passed",
        json!({"userId": user, "examId": Uuid::now_v7(), "courseId": Uuid::now_v7(),
               "attemptId": Uuid::now_v7(), "scorePercent": 80}),
        OffsetDateTime::now_utc(),
    )
}

fn lab_passed(user: Uuid, difficulty: &str, points: u32) -> EventEnvelope {
    envelope(
        "lab.passed",
        json!({"userId": user, "templateId": "git-first-commit", "sessionId": Uuid::now_v7(),
               "track": "git", "difficulty": difficulty, "points": points}),
        OffsetDateTime::now_utc(),
    )
}

async fn profile(ctx: &Ctx, user: Uuid, name: &str, public: bool) {
    sqlx::query(
        "INSERT INTO accounts.profiles (id, display_name, profile_public) VALUES ($1, $2, $3)",
    )
    .bind(user)
    .bind(name)
    .bind(public)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
}

async fn earned(ctx: &Ctx, user: Uuid) -> Vec<String> {
    let token = ctx.issuer.token(user, &[]);
    let res = ctx
        .client
        .get("/api/v1/me/achievements", Some(&token))
        .await;
    res.json
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| !a["earnedAt"].is_null())
        .map(|a| a["code"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_catalogue_lab_earns_its_points_once() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let passed = lab_passed(user, "hard", 50);
    ctx.consumer.handle(&passed).await.unwrap();
    ctx.consumer.handle(&passed).await.unwrap(); // replay
    // Labs emit one event per learner and lab; another lab earns its own points.
    ctx.consumer
        .handle(&lab_passed(user, "easy", 20))
        .await
        .unwrap();

    let token = ctx.issuer.token(user, &[]);
    let stats = ctx.client.get("/api/v1/me/stats", Some(&token)).await;
    assert_eq!(stats.json["kube"], 70);
    assert_eq!(
        stats.json["labs"], 2,
        "two catalogue labs, the replay once (D-193)"
    );
    assert_eq!(earned(&ctx, user).await, ["first-lab"]);
    let rows: Vec<(String, i32)> = sqlx::query_as(
        "SELECT reason, amount FROM gamification.points_ledger ORDER BY created_at, id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [("lab.passed".to_owned(), 50), ("lab.passed".to_owned(), 20)]
    );
    let board = ctx
        .client
        .get("/api/v1/leaderboard?period=month", Some(&token))
        .await;
    assert_eq!(board.json["me"], json!({"rank": 1, "kube": 70}));
}

#[tokio::test]
async fn lessons_and_exams_earn_points_once() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let video = lesson(user, "video", false);
    ctx.consumer.handle(&video).await.unwrap();
    ctx.consumer.handle(&video).await.unwrap(); // replay
    ctx.consumer
        .handle(&lesson(user, "lab", false))
        .await
        .unwrap();
    ctx.consumer
        .handle(&lesson(user, "quiz", true))
        .await
        .unwrap();
    let passed = exam(user);
    ctx.consumer.handle(&passed).await.unwrap();
    ctx.consumer.handle(&passed).await.unwrap(); // replay
    // Unrelated events are ignored.
    ctx.consumer
        .handle(&envelope(
            "user.registered",
            json!({"userId": user}),
            OffsetDateTime::now_utc(),
        ))
        .await
        .unwrap();

    // 10 + 30 + (20 + 100) + 50
    let token = ctx.issuer.token(user, &[]);
    let stats = ctx.client.get("/api/v1/me/stats", Some(&token)).await;
    assert_eq!(
        stats.json,
        json!({"courses": 0, "labs": 0, "kube": 210, "ctfRank": null})
    );
    assert_eq!(ctx.store.awarded_for(passed.id).await.unwrap(), Some(50));
    assert_eq!(ctx.store.awarded_for(Uuid::now_v7()).await.unwrap(), None);
    assert_eq!(
        earned(&ctx, user).await,
        ["first-lab", "first-course", "first-exam"]
    );
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT reason FROM gamification.points_ledger ORDER BY created_at, id")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    let reasons: Vec<&str> = rows.iter().map(|(r,)| r.as_str()).collect();
    assert_eq!(
        reasons,
        [
            "lesson.completed",
            "lesson.completed",
            "course.completed",
            "exam.passed"
        ]
    );

    let board = ctx
        .client
        .get("/api/v1/leaderboard?period=week", Some(&token))
        .await;
    assert_eq!(board.json["items"][0]["kube"], 210);
    assert_eq!(board.json["me"], json!({"rank": 1, "kube": 210}));
}

#[tokio::test]
async fn seven_learning_days_in_a_row_earn_the_streak() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let today = OffsetDateTime::now_utc();
    for back in (1..=5).rev() {
        let mut e = lesson(user, "video", false);
        e.occurred_at = today - Duration::days(back);
        ctx.consumer.handle(&e).await.unwrap();
    }
    ctx.consumer
        .handle(&lesson(user, "video", false))
        .await
        .unwrap();
    assert!(
        !earned(&ctx, user).await.contains(&"streak-7".to_owned()),
        "6 days"
    );
    let mut e = lesson(user, "text", false);
    e.occurred_at = today - Duration::days(6);
    ctx.consumer.handle(&e).await.unwrap();
    // The run is checked on the day of each event; a later event closes the run.
    ctx.consumer
        .handle(&lesson(user, "text", false))
        .await
        .unwrap();
    assert!(earned(&ctx, user).await.contains(&"streak-7".to_owned()));
}

#[tokio::test]
async fn leaderboard_pages_ranks_and_privacy() {
    let ctx = setup().await;
    let (a, b, c) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    profile(&ctx, a, "[A]", true).await;
    profile(&ctx, b, "[B]", false).await;
    profile(&ctx, c, "[C]", true).await;
    for (user, events) in [(a, 3), (b, 2), (c, 1)] {
        for _ in 0..events {
            ctx.consumer.handle(&exam(user)).await.unwrap();
        }
    }

    let anonymous = ctx.client.get("/api/v1/leaderboard?limit=2", None).await;
    assert_eq!(anonymous.status, StatusCode::OK);
    assert_eq!(anonymous.json["me"], Value::Null);
    let items = anonymous.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0],
        json!({"rank": 1, "userId": a, "displayName": "[A]", "kube": 150, "isMe": false})
    );
    assert_eq!(items[1]["displayName"], Value::Null, "private profile");
    let cursor = anonymous.json["nextCursor"].as_str().unwrap();
    let next = ctx
        .client
        .get(
            &format!("/api/v1/leaderboard?limit=2&cursor={cursor}"),
            None,
        )
        .await;
    assert_eq!(next.json["items"][0]["rank"], 3);
    assert_eq!(next.json["items"][0]["userId"], c.to_string());
    assert_eq!(next.json["nextCursor"], Value::Null);

    // The private user sees their own name.
    let token_b = ctx.issuer.token(b, &[]);
    let mine = ctx
        .client
        .get("/api/v1/leaderboard?period=month", Some(&token_b))
        .await;
    assert_eq!(mine.json["items"][1]["displayName"], "[B]");
    assert_eq!(mine.json["items"][1]["isMe"], true);
    assert_eq!(mine.json["me"], json!({"rank": 2, "kube": 100}));
    let nobody = ctx.issuer.token(Uuid::now_v7(), &[]);
    let res = ctx.client.get("/api/v1/leaderboard", Some(&nobody)).await;
    assert_eq!(res.json["me"], json!({"rank": null, "kube": 0}));

    for uri in [
        "/api/v1/leaderboard?period=year",
        "/api/v1/leaderboard?limit=0",
    ] {
        assert!(
            ctx.client.get(uri, None).await.status.is_client_error(),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn rebuild_restores_boards_from_the_ledger() {
    let ctx = setup().await;
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    ctx.consumer.handle(&exam(a)).await.unwrap();
    ctx.consumer.handle(&exam(b)).await.unwrap();
    ctx.consumer.handle(&lesson(b, "lab", false)).await.unwrap();
    let before = ctx.client.get("/api/v1/leaderboard", None).await.json;

    // Drift: a ledger row disappears (e.g. manual correction) and Redis is wiped.
    sqlx::query("DELETE FROM gamification.points_ledger WHERE user_id = $1")
        .bind(a)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let mut conn = redis().await;
    let keys: Vec<String> = redis::cmd("KEYS")
        .arg("*")
        .query_async(&mut conn)
        .await
        .unwrap();
    assert!(!keys.is_empty());
    ctx.leaderboard.rebuild(&ctx.db.pool).await.unwrap();

    let after = ctx.client.get("/api/v1/leaderboard", None).await.json;
    assert_eq!(before["items"].as_array().unwrap().len(), 2);
    assert_eq!(after["items"].as_array().unwrap().len(), 1);
    assert_eq!(after["items"][0]["userId"], b.to_string());
    assert_eq!(after["items"][0]["kube"], 80);
}

fn ctf_solved(user: Uuid, points: u32) -> EventEnvelope {
    envelope(
        "ctf.solved",
        json!({"eventId": Uuid::now_v7(), "challengeId": Uuid::now_v7(), "userId": user,
               "points": points}),
        OffsetDateTime::now_utc(),
    )
}

#[tokio::test]
async fn a_ctf_solve_earns_its_points_once_and_the_first_flag() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let solved = ctf_solved(user, 300);
    ctx.consumer.handle(&solved).await.unwrap();
    ctx.consumer.handle(&solved).await.unwrap(); // replay
    ctx.consumer.handle(&ctf_solved(user, 120)).await.unwrap();
    // A solve worth nothing credits nothing.
    ctx.consumer.handle(&ctf_solved(user, 0)).await.unwrap();

    let token = ctx.issuer.token(user, &[]);
    let stats = ctx.client.get("/api/v1/me/stats", Some(&token)).await;
    assert_eq!(stats.json["kube"], 420);
    assert_eq!(stats.json["labs"], 0, "a CTF solve is not a catalogue lab");
    assert_eq!(earned(&ctx, user).await, ["first-flag"]);
    let rows: Vec<(String, i32)> = sqlx::query_as(
        "SELECT reason, amount FROM gamification.points_ledger ORDER BY created_at, id",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            ("ctf.solved".to_owned(), 300),
            ("ctf.solved".to_owned(), 120)
        ]
    );
}
