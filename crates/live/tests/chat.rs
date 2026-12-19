//! The chat of a live lesson over real sockets: two core-api instances that share Redis, tickets,
//! rate limits, mutes, moderation, questions and the close codes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use classroom::domain::MemberRole;
use live::domain::LiveProviderKind;
use live::fake::FakeLiveProvider;
use live::provider::LiveProviders;
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

use support::{
    ADMIN_ROLE, Ctx, Server, Ws, connect, connect_from, instance, profile, serve, setup, setup_with,
};

fn send(client_id: &str, text: &str) -> Value {
    json!({"type": "send", "clientId": client_id, "text": text})
}

fn ask(client_id: &str, text: &str) -> Value {
    json!({"type": "ask", "clientId": client_id, "text": text})
}

impl Ctx {
    fn teacher_token(&self) -> String {
        self.token(self.teacher, &["teacher"])
    }

    fn learner_token(&self) -> String {
        self.token(self.learner, &["student"])
    }

    /// A socket of this user (`None`: signed out) on `server`, past its `welcome`.
    async fn socket(&self, server: &Server, uri: &str, token: Option<&str>) -> (Ws, Value) {
        let path = self.ticket(uri, token).await;
        let mut ws = connect(server, &path).await;
        let welcome = ws.next_of("welcome").await;
        (ws, welcome)
    }

    /// Another core-api instance over the same database and Redis, on its own port.
    async fn second_instance(&self) -> Server {
        let state = instance(&self.db, &self.live, &self.classroom, &self.settings).await;
        serve(state, &self.issuer).await
    }
}

/// Waits until a `viewers` message says `count`.
async fn viewers(ws: &mut Ws, count: i64) {
    loop {
        let message = ws.next_of("viewers").await;
        if message["count"] == count {
            return;
        }
    }
}

#[tokio::test]
async fn messages_and_viewer_counts_cross_instances() {
    let ctx = setup().await;
    let uri = ctx.on_air(json!({"access": "public"})).await;
    let one = serve(ctx.state.clone(), &ctx.issuer).await;
    let two = ctx.second_instance().await;

    let (mut teacher, welcome) = ctx.socket(&one, &uri, Some(&ctx.teacher_token())).await;
    assert_eq!(welcome["you"]["role"], "teacher");
    assert_eq!(welcome["you"]["name"], "[OʻQITUVCHI]");
    assert_eq!(welcome["canPost"], true);
    assert_eq!(welcome["canModerate"], true);
    assert_eq!(welcome["state"], "live");
    assert_eq!(welcome["mutedUntil"], Value::Null);
    assert_eq!(welcome["history"], json!([]));
    let (mut learner, welcome) = ctx.socket(&two, &uri, Some(&ctx.learner_token())).await;
    assert_eq!(welcome["you"]["role"], "viewer");
    assert_eq!(welcome["canModerate"], false);
    assert_eq!(welcome["viewers"], 2, "counted on both instances");

    learner.send(send("c-1", "  Salom, ustoz!  ")).await;
    let ack = learner.next_of("ack").await;
    assert_eq!(ack["clientId"], "c-1");
    let heard = teacher.next_of("message").await;
    assert_eq!(heard["message"]["id"], ack["id"]);
    assert_eq!(heard["message"]["text"], "Salom, ustoz!");
    assert_eq!(heard["message"]["author"]["name"], "[TALABA]");
    assert_eq!(heard["message"]["author"]["role"], "viewer");
    assert_eq!(learner.next_of("message").await["message"]["id"], ack["id"]);

    viewers(&mut teacher, 2).await;
    // Connecting while on air counts as attending.
    let attended: Vec<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM live.attendance ORDER BY user_id")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    let mut expected = vec![ctx.teacher, ctx.learner];
    expected.sort();
    assert_eq!(attended, expected);
    let guest = ctx.socket(&two, &uri, None).await;
    viewers(&mut teacher, 3).await;
    viewers(&mut learner, 3).await;
    drop(guest);
    drop(learner);
    viewers(&mut teacher, 1).await;
    let lesson = ctx.anonymous(Method::GET, &uri).await.json;
    assert_eq!(lesson["viewers"], 1);
    let peak: i32 = sqlx::query_scalar("SELECT peak_viewers FROM live.lectures")
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(peak, 3);
    let studio = ctx
        .teacher(Method::GET, &format!("{uri}/studio"), None)
        .await;
    assert_eq!(studio.json["stats"]["viewers"], 1);
    assert_eq!(studio.json["stats"]["peakViewers"], 3);

    // The chat stays readable, newest first, in pages.
    teacher.send(send("t-1", "Ikkinchi")).await;
    teacher.next_of("ack").await;
    let page = ctx
        .anonymous(Method::GET, &format!("{uri}/chat?limit=1"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.json["items"][0]["text"], "Ikkinchi");
    let cursor = page.json["nextCursor"].as_str().unwrap();
    let older = ctx
        .anonymous(Method::GET, &format!("{uri}/chat?limit=1&cursor={cursor}"))
        .await;
    assert_eq!(older.json["items"][0]["text"], "Salom, ustoz!");
    assert_eq!(older.json["nextCursor"], Value::Null);
}

#[tokio::test]
async fn tickets_are_single_use_short_lived_and_bound_to_the_origin() {
    let ctx = setup().await;
    let uri = ctx.on_air(json!({"access": "public"})).await;
    let other = ctx.on_air(json!({"access": "public"})).await;
    let server = serve(ctx.state.clone(), &ctx.issuer).await;
    let token = ctx.learner_token();

    let path = ctx.ticket(&uri, Some(&token)).await;
    assert!(path.starts_with(&format!("{uri}/chat/ws?ticket=")));
    let mut first = connect(&server, &path).await;
    first.next_of("welcome").await;
    let mut again = connect(&server, &path).await;
    assert_eq!(again.closed().await, Some(4401));

    // A ticket of another lesson, an unknown one, and a socket from a foreign page.
    let elsewhere = ctx.ticket(&other, Some(&token)).await;
    let swapped = elsewhere.replace(&other, &uri);
    assert_eq!(connect(&server, &swapped).await.closed().await, Some(4401));
    let unknown = format!("{uri}/chat/ws?ticket=abc123");
    assert_eq!(connect(&server, &unknown).await.closed().await, Some(4401));
    let fresh = ctx.ticket(&uri, Some(&token)).await;
    let foreign = connect_from(&server, &fresh, "https://evil.example").await;
    match foreign {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
        other => panic!("expected 403, got {:?}", other.map(|_| ())),
    }
    // The refused attempt did not use the ticket up.
    connect(&server, &fresh).await.next_of("welcome").await;
    let plain = ctx.anonymous(Method::GET, &unknown).await;
    assert_eq!(plain.status, StatusCode::BAD_REQUEST);

    // At most five sockets of one user in one lesson per instance.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut open = Vec::new();
    for _ in 0..4 {
        open.push(ctx.socket(&server, &uri, Some(&token)).await.0);
    }
    let path = ctx.ticket(&uri, Some(&token)).await;
    assert_eq!(connect(&server, &path).await.closed().await, Some(4429));
    drop(open);

    // Tickets expire unused.
    let fake = |kind| Arc::new(FakeLiveProvider::new(kind));
    let (youtube, bbb) = (fake(LiveProviderKind::Youtube), fake(LiveProviderKind::Bbb));
    let providers = LiveProviders::default()
        .with(LiveProviderKind::Youtube, youtube.clone())
        .with(LiveProviderKind::Bbb, bbb.clone());
    let quick = setup_with(providers, youtube, bbb, Duration::from_millis(300)).await;
    let uri = quick.on_air(json!({"access": "public"})).await;
    let server = serve(quick.state.clone(), &quick.issuer).await;
    let path = quick.ticket(&uri, None).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(connect(&server, &path).await.closed().await, Some(4401));
}

#[tokio::test]
async fn rate_limits_and_mutes_hold_across_sockets() {
    let ctx = setup().await;
    let uri = ctx.on_air(json!({})).await;
    let one = serve(ctx.state.clone(), &ctx.issuer).await;
    let two = ctx.second_instance().await;
    let (mut learner, _) = ctx.socket(&one, &uri, Some(&ctx.learner_token())).await;
    let (mut tab, _) = ctx.socket(&two, &uri, Some(&ctx.learner_token())).await;

    learner.send(send("a", "Birinchi")).await;
    assert_eq!(learner.next_of("ack").await["clientId"], "a");
    // The second tab on another instance shares the limit: one message per second.
    tab.send(send("b", "Ikkinchi")).await;
    let refused = tab.next_of("error").await;
    assert_eq!(refused["code"], "rate_limited");
    assert_eq!(refused["clientId"], "b");
    let wait = refused["retryAfterMs"].as_i64().unwrap();
    assert!((1..=1000).contains(&wait), "{wait}");

    for (n, text) in ["Bir", "Ikki", "Uch"].iter().enumerate() {
        learner.send(ask(&format!("q{n}"), text)).await;
        assert_eq!(learner.next_of("ack").await["clientId"], format!("q{n}"));
    }
    learner.send(ask("q3", "Toʻrt")).await;
    let refused = learner.next_of("error").await;
    assert_eq!(refused["code"], "rate_limited");
    assert!(refused["retryAfterMs"].as_i64().unwrap() > 50_000);

    for (body, code) in [
        (send("x", "   "), "invalid_text"),
        (send("x", &"a".repeat(501)), "invalid_text"),
        (ask("x", &"a".repeat(301)), "invalid_text"),
        (send("", "Salom"), "bad_message"),
        (json!({"type": "shout"}), "bad_message"),
    ] {
        learner.send(body).await;
        assert_eq!(learner.next_of("error").await["code"], code);
    }
    learner.send(json!({"type": "ping"})).await;
    learner.next_of("pong").await;

    // Moderators mute over REST; the muted user is told on every socket.
    let mutes = format!("{uri}/chat/mutes/{}", ctx.learner);
    let muted = ctx
        .teacher(Method::PUT, &mutes, Some(json!({"minutes": 5})))
        .await;
    assert_eq!(muted.status, StatusCode::OK, "{}", muted.json);
    assert_eq!(muted.json["userId"], json!(ctx.learner));
    let until = muted.json["until"].as_str().unwrap().to_owned();
    assert_eq!(learner.next_of("muted").await["until"], until);
    assert_eq!(tab.next_of("muted").await["until"], until);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    tab.send(send("m", "Jim turolmayman")).await;
    let refused = tab.next_of("error").await;
    assert_eq!(refused["code"], "muted");
    let (_, welcome) = ctx.socket(&one, &uri, Some(&ctx.learner_token())).await;
    assert_eq!(welcome["canPost"], false);
    assert_eq!(welcome["mutedUntil"], until);

    let forever = ctx.teacher(Method::PUT, &mutes, Some(json!({}))).await;
    assert_eq!(forever.json["until"], Value::Null);
    assert!(learner.next_of("muted").await["until"].is_string());
    for (target, roles, expected) in [
        (ctx.teacher, &["teacher"][..], StatusCode::CONFLICT),
        (ctx.learner, &["student"][..], StatusCode::FORBIDDEN),
    ] {
        let uri = format!("{uri}/chat/mutes/{target}");
        let user = if roles == ["teacher"] {
            ctx.teacher
        } else {
            ctx.learner
        };
        let tried = ctx
            .as_user(user, roles, Method::PUT, &uri, Some(json!({})))
            .await;
        assert_eq!(tried.status, expected);
    }
    let invalid = ctx
        .teacher(Method::PUT, &mutes, Some(json!({"minutes": 0})))
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);

    let unmuted = ctx.teacher(Method::DELETE, &mutes, None).await;
    assert_eq!(unmuted.status, StatusCode::NO_CONTENT);
    assert_eq!(learner.next_of("muted").await["until"], Value::Null);
    learner.send(send("u", "Rahmat")).await;
    assert_eq!(learner.next_of("ack").await["clientId"], "u");
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT action FROM live.moderation_log ORDER BY id")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(actions, ["user_muted", "user_muted", "user_unmuted"]);
}

#[tokio::test]
async fn deletions_and_pins_reach_everyone() {
    let ctx = setup().await;
    let uri = ctx.on_air(json!({"access": "public"})).await;
    let one = serve(ctx.state.clone(), &ctx.issuer).await;
    let two = ctx.second_instance().await;
    let (mut teacher, _) = ctx.socket(&one, &uri, Some(&ctx.teacher_token())).await;
    let (mut learner, _) = ctx.socket(&two, &uri, Some(&ctx.learner_token())).await;
    learner.send(send("1", "Muhim savol")).await;
    let id = learner.next_of("ack").await["id"].clone();
    teacher.next_of("message").await;

    let pin = format!("{uri}/chat/pin");
    let refused = ctx
        .as_user(
            ctx.learner,
            &["student"],
            Method::PUT,
            &pin,
            Some(json!({"messageId": id})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let unknown = ctx
        .teacher(
            Method::PUT,
            &pin,
            Some(json!({"messageId": Uuid::now_v7()})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let pinned = ctx
        .teacher(Method::PUT, &pin, Some(json!({"messageId": id})))
        .await;
    assert_eq!(pinned.status, StatusCode::NO_CONTENT);
    for ws in [&mut teacher, &mut learner] {
        assert_eq!(ws.next_of("pinned").await["message"]["id"], id);
    }
    let (_, welcome) = ctx.socket(&two, &uri, None).await;
    assert_eq!(welcome["pinned"]["id"], id);
    assert_eq!(welcome["history"][0]["id"], id);

    // An administrator deletes it: gone from the chat, and unpinned.
    let admin = Uuid::now_v7();
    let delete = format!("{uri}/chat/messages/{}", id.as_str().unwrap());
    let deleted = ctx
        .as_user(admin, &[ADMIN_ROLE], Method::DELETE, &delete, None)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    for ws in [&mut teacher, &mut learner] {
        assert_eq!(ws.next_of("deleted").await["messageId"], id);
        assert_eq!(ws.next_of("pinned").await["message"], Value::Null);
    }
    let again = ctx
        .as_user(admin, &[ADMIN_ROLE], Method::DELETE, &delete, None)
        .await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);
    let history = ctx.anonymous(Method::GET, &format!("{uri}/chat")).await;
    assert_eq!(history.json["items"], json!([]));
    let unpinned = ctx.teacher(Method::DELETE, &pin, None).await;
    assert_eq!(unpinned.status, StatusCode::NO_CONTENT);
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT action FROM live.moderation_log ORDER BY id")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(actions, ["message_pinned", "message_deleted"]);
}

#[tokio::test]
async fn questions_are_seen_as_their_status_allows() {
    let ctx = setup().await;
    let uri = ctx.on_air(json!({})).await;
    let server = serve(ctx.state.clone(), &ctx.issuer).await;
    let other = profile(&ctx.db, "[BOSHQA]").await;
    let other_token = ctx.token(other, &["student"]);
    let (mut teacher, _) = ctx.socket(&server, &uri, Some(&ctx.teacher_token())).await;
    let (mut author, _) = ctx.socket(&server, &uri, Some(&ctx.learner_token())).await;
    let (mut viewer, _) = ctx.socket(&server, &uri, Some(&other_token)).await;

    author.send(ask("q", "Pod nega qayta ishga tushadi?")).await;
    let id = author.next_of("ack").await["id"].clone();
    let own = author.next_of("question").await["question"].clone();
    assert_eq!((&own["id"], &own["status"]), (&id, &json!("pending")));
    assert_eq!(
        teacher.next_of("question").await["question"]["status"],
        "pending"
    );
    assert!(
        !viewer
            .gets_within("question", Duration::from_millis(400))
            .await
    );

    let status = format!("{uri}/questions/{}/status", id.as_str().unwrap());
    let refused = ctx
        .teacher(Method::PUT, &status, Some(json!({"status": "pending"})))
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let by_viewer = ctx
        .as_user(
            other,
            &["student"],
            Method::PUT,
            &status,
            Some(json!({"status": "approved"})),
        )
        .await;
    assert_eq!(by_viewer.status, StatusCode::FORBIDDEN);
    let approved = ctx
        .teacher(Method::PUT, &status, Some(json!({"status": "approved"})))
        .await;
    assert_eq!(approved.status, StatusCode::OK, "{}", approved.json);
    assert_eq!(approved.json["status"], "approved");
    assert_eq!(
        viewer.next_of("question").await["question"]["status"],
        "approved"
    );

    viewer.send(json!({"type": "vote", "questionId": id})).await;
    let voted = viewer.next_of("question").await["question"].clone();
    assert_eq!(
        (&voted["votes"], &voted["voted"]),
        (&json!(1), &json!(true))
    );
    author.next_of("question").await; // approved
    let seen = author.next_of("question").await["question"].clone();
    assert_eq!((&seen["votes"], &seen["voted"]), (&json!(1), &json!(false)));
    let listed = ctx
        .as_user(
            other,
            &["student"],
            Method::GET,
            &format!("{uri}/questions"),
            None,
        )
        .await;
    assert_eq!(listed.json[0]["voted"], true);
    viewer
        .send(json!({"type": "vote", "questionId": Uuid::now_v7()}))
        .await;
    assert_eq!(viewer.next_of("error").await["code"], "not_found");

    let hidden = ctx
        .teacher(Method::PUT, &status, Some(json!({"status": "hidden"})))
        .await;
    assert_eq!(hidden.json["status"], "hidden");
    assert_eq!(viewer.next_of("question_removed").await["questionId"], id);
    let own = author.next_of("question").await["question"].clone();
    assert_eq!(own["status"], "hidden");
    let count = async |token: Option<&str>| {
        let path = format!("{uri}/questions");
        let listed = ctx.client.json(Method::GET, &path, token, None).await;
        listed.json.as_array().unwrap().len()
    };
    assert_eq!(count(Some(&other_token)).await, 0);
    assert_eq!(count(Some(&ctx.learner_token())).await, 1);
    assert_eq!(count(Some(&ctx.teacher_token())).await, 1);
    let studio = ctx
        .teacher(Method::GET, &format!("{uri}/studio"), None)
        .await;
    assert_eq!(studio.json["stats"]["questions"], 1);
    assert_eq!(studio.json["stats"]["pendingQuestions"], 0);
}

#[tokio::test]
async fn signed_out_sockets_only_read_and_lost_access_closes() {
    let ctx = setup().await;
    let server = serve(ctx.state.clone(), &ctx.issuer).await;
    let public = ctx.on_air(json!({"access": "public"})).await;
    let (mut guest, welcome) = ctx.socket(&server, &public, None).await;
    assert_eq!(welcome["you"], Value::Null);
    assert_eq!(welcome["canPost"], false);
    guest.send(send("g", "Salom")).await;
    let refused = guest.next_of("error").await;
    assert_eq!(
        (&refused["code"], &refused["clientId"]),
        (&json!("not_allowed"), &json!("g"))
    );
    let (mut teacher, _) = ctx
        .socket(&server, &public, Some(&ctx.teacher_token()))
        .await;
    teacher.send(send("t", "Xush kelibsiz")).await;
    assert_eq!(
        guest.next_of("message").await["message"]["text"],
        "Xush kelibsiz"
    );

    // A member who left the class cannot connect with an earlier ticket, nor post.
    let class = ctx.classroom.class("[6-E]");
    ctx.classroom.add(class, ctx.teacher, MemberRole::Teacher);
    ctx.classroom.add(class, ctx.learner, MemberRole::Student);
    let closed = ctx
        .on_air(json!({"access": "class", "classId": class}))
        .await;
    let path = ctx.ticket(&closed, Some(&ctx.learner_token())).await;
    let (mut member, _) = ctx
        .socket(&server, &closed, Some(&ctx.learner_token()))
        .await;
    ctx.classroom.remove(class, ctx.learner);
    assert_eq!(connect(&server, &path).await.closed().await, Some(4403));
    member.send(send("m", "Salom")).await;
    assert_eq!(member.closed().await, Some(4403));

    // Sockets follow the lesson's state; a cancelled lesson closes them.
    let planned = ctx.planned("youtube").await;
    let (mut early, welcome) = ctx
        .socket(&server, &planned, Some(&ctx.learner_token()))
        .await;
    assert_eq!(welcome["state"], "scheduled");
    assert_eq!(welcome["canPost"], false);
    early.send(send("e", "Qachon?")).await;
    assert_eq!(early.next_of("error").await["code"], "not_allowed");
    ctx.post(&format!("{planned}/start")).await;
    assert_eq!(early.next_of("state").await["state"], "live");
    early.send(send("e2", "Boshlandi!")).await;
    assert_eq!(early.next_of("ack").await["clientId"], "e2");
    let mut body = support::draft("youtube");
    body["access"] = json!("public");
    let cancelled = ctx.planned_with(body).await;
    let (mut waiting, _) = ctx.socket(&server, &cancelled, None).await;
    let path = ctx.ticket(&cancelled, None).await;
    ctx.post(&format!("{cancelled}/cancel")).await;
    assert_eq!(waiting.closed().await, Some(4410));
    assert_eq!(connect(&server, &path).await.closed().await, Some(4410));
    let ticket = ctx
        .anonymous(Method::POST, &format!("{cancelled}/chat/ticket"))
        .await;
    assert_eq!(ticket.status, StatusCode::CONFLICT);
}
