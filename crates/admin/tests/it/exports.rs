//! CSV exports: request, worker run, download, access, failures, purge.

use std::sync::Arc;

use admin::{Exporter, PgAdmin};
use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, Ctx, audit_actions, cancelled_order, paid_order, profile, setup};

const EXPORTS: &str = "/api/v1/admin/exports";

/// An exporter that keeps its queue in `queue` and reads the rows from `source`.
fn exporter(queue: &PgPool, source: &PgPool) -> Exporter {
    let accounts = Arc::new(accounts::PgAccounts::new(source.clone()));
    Exporter::new(
        PgAdmin::new(queue.clone()),
        accounts.clone(),
        accounts,
        Arc::new(billing::PgBilling::new(source.clone())),
    )
}

async fn request(ctx: &Ctx, spec: serde_json::Value) -> String {
    let res = ctx.post(EXPORTS, Some(spec)).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.json);
    assert_eq!(res.json["status"], "queued");
    res.json["id"].as_str().unwrap().to_owned()
}

async fn file(ctx: &Ctx, id: &str) -> Vec<String> {
    let res = ctx.get(&format!("{EXPORTS}/{id}/file")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    let text = String::from_utf8(res.body).unwrap();
    let text = text.strip_prefix('\u{feff}').unwrap();
    text.lines().map(str::to_owned).collect()
}

async fn status(ctx: &Ctx, id: &str) -> String {
    let res = ctx.get(&format!("{EXPORTS}/{id}")).await;
    assert_eq!(res.status, StatusCode::OK);
    res.json["status"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn payments_are_exported_by_the_worker() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let ali = profile(pool, "=cmd|' /C calc'!A0", "ali@example.test").await;
    let order = paid_order(pool, ali, "pro", 14_900_000).await;
    cancelled_order(pool, Uuid::now_v7()).await;

    let all = request(&ctx, json!({"kind": "payments"})).await;
    let paid = request(&ctx, json!({"kind": "payments", "status": "paid"})).await;
    let early = ctx.get(&format!("{EXPORTS}/{all}/file")).await;
    assert_eq!(early.status, StatusCode::CONFLICT);

    assert_eq!(exporter(pool, pool).run_due().await.unwrap(), 2);

    let lines = file(&ctx, &all).await;
    assert_eq!(lines.len(), 3);
    // The headers are in the language of the administrator's profile: Uzbek here (D-204).
    assert_eq!(
        lines[0],
        "ID,Yaratilgan vaqti,Foydalanuvchi ID,Foydalanuvchi,Email,Tarif,Davr,Toʻlov tizimi,Summa (soʻm),Holat"
    );
    assert!(lines[1].ends_with(",,,pro,yearly,click,5.00,cancelled"));
    let lines = file(&ctx, &paid).await;
    assert_eq!(lines.len(), 2);
    assert!(lines[1].starts_with(&order.to_string()));
    assert!(
        lines[1].ends_with(
            ",\"'=cmd|' /C calc'!A0\",ali@example.test,pro,monthly,payme,149000.00,paid"
        )
    );

    let res = ctx.get(&format!("{EXPORTS}/{paid}/file")).await;
    assert_eq!(res.headers["content-type"], "text/csv; charset=utf-8");
    assert_eq!(res.headers["cache-control"], "no-store");
    let disposition = res.headers["content-disposition"].to_str().unwrap();
    assert!(disposition.starts_with("attachment; filename=\"kubesec-payments-20"));

    let list = ctx.get(EXPORTS).await;
    assert_eq!(list.json[0]["id"], paid.as_str());
    assert_eq!(list.json[0]["rows"], 1);
    assert_eq!(
        list.json[0]["spec"],
        json!({"kind": "payments", "status": "paid"})
    );
    assert_eq!(list.json[1]["rows"], 2);
    let actions = audit_actions(pool).await;
    assert_eq!(
        actions[0],
        ("export.create".to_owned(), format!("export:{all}"))
    );
}

#[tokio::test]
async fn accounts_are_exported_with_the_filters_of_the_list() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let ali = profile(pool, "Ali", "ali@example.test").await;
    profile(pool, "Vali", "vali@example.test").await;
    paid_order(pool, ali, "team", 100).await;

    let all = request(&ctx, json!({"kind": "users", "q": "  "})).await;
    let free = request(&ctx, json!({"kind": "users", "plan": "free"})).await;
    let team = request(&ctx, json!({"kind": "users", "plan": "team", "q": "ali"})).await;
    exporter(pool, pool).run_due().await.unwrap();

    let lines = file(&ctx, &all).await;
    assert_eq!(lines[0], "ID,Roʻyxatdan oʻtgan vaqti,Ism,Email,Tarif,Holat");
    assert_eq!(lines.len(), 3);
    let lines = file(&ctx, &free).await;
    assert_eq!(lines.len(), 2);
    assert!(lines[1].ends_with(",Vali,vali@example.test,free,active"));
    let lines = file(&ctx, &team).await;
    assert_eq!(lines.len(), 2);
    assert!(lines[1].ends_with(",Ali,ali@example.test,team,active"));
}

/// The administrator's profile, in `locale`.
async fn speaks(pool: &PgPool, admin: Uuid, locale: &str) {
    sqlx::query(
        "INSERT INTO accounts.profiles (id, display_name, locale) VALUES ($1, 'Admin', $2)
         ON CONFLICT (id) DO UPDATE SET locale = EXCLUDED.locale",
    )
    .bind(admin)
    .bind(locale)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn the_headers_follow_the_language_of_the_administrator_who_asked() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let first = request(&ctx, json!({"kind": "users"})).await;
    speaks(pool, ctx.admin, "ru").await;
    let russian = request(&ctx, json!({"kind": "payments"})).await;
    exporter(pool, pool).run_due().await.unwrap();
    // Made after the change: the language when the worker makes the file counts.
    assert_eq!(
        file(&ctx, &first).await[0],
        "ID,Дата регистрации,Имя,Email,Тариф,Статус"
    );
    assert_eq!(
        file(&ctx, &russian).await[0],
        "ID,Дата создания,ID пользователя,Пользователь,Email,Тариф,Период,Платёжная система,Сумма (сум),Статус"
    );
    speaks(pool, ctx.admin, "en").await;
    let english = request(&ctx, json!({"kind": "users"})).await;
    exporter(pool, pool).run_due().await.unwrap();
    assert_eq!(
        file(&ctx, &english).await[0],
        "ID,Signed up,Name,Email,Plan,Status"
    );
}

#[tokio::test]
async fn more_rows_than_one_batch() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    sqlx::query(
        "INSERT INTO accounts.profiles (id, display_name, email) \
         SELECT gen_random_uuid(), '[ISM]', n || '@example.test' FROM generate_series(1, 1203) n",
    )
    .execute(pool)
    .await
    .unwrap();
    let id = request(&ctx, json!({"kind": "users"})).await;
    exporter(pool, pool).run_due().await.unwrap();
    let mut lines = file(&ctx, &id).await;
    assert_eq!(lines.len(), 1204);
    lines.sort_unstable();
    lines.dedup();
    assert_eq!(lines.len(), 1204, "no row twice");
}

#[tokio::test]
async fn invalid_requests_are_refused() {
    let ctx = setup().await;
    for body in [
        json!({}),
        json!({"kind": "audit"}),
        json!({"kind": "payments", "status": "lost"}),
        json!({"kind": "payments", "plan": "pro"}),
        json!({"kind": "users", "q": "x".repeat(101)}),
    ] {
        let res = ctx.post(EXPORTS, Some(body.clone())).await;
        assert!(res.status.is_client_error(), "{body}: {}", res.status);
    }
    assert!(audit_actions(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn only_the_administrator_who_asked_sees_the_export() {
    let ctx = setup().await;
    let id = request(&ctx, json!({"kind": "users"})).await;
    exporter(&ctx.db.pool, &ctx.db.pool)
        .run_due()
        .await
        .unwrap();

    let other = ctx.issuer.token(Uuid::now_v7(), &[ADMIN_ROLE]);
    let learner = ctx.issuer.token(ctx.admin, &[]);
    for uri in [format!("{EXPORTS}/{id}"), format!("{EXPORTS}/{id}/file")] {
        let res = ctx.client.get(&uri, Some(&other)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
        let res = ctx.client.get(&uri, Some(&learner)).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN);
        let res = ctx.client.get(&uri, None).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(ctx.client.get(EXPORTS, Some(&other)).await.json, json!([]));
    let body = Some(json!({"kind": "users"}));
    let res = ctx
        .client
        .json(Method::POST, EXPORTS, Some(&learner), body)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_failing_export_is_given_up_after_three_attempts() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let id = request(&ctx, json!({"kind": "users"})).await;
    let closed = PgPool::connect_lazy_with((*pool.connect_options()).clone());
    closed.close().await;
    let broken = exporter(pool, &closed);

    for expected in ["queued", "queued", "failed"] {
        broken.run_due().await.unwrap_err();
        assert_eq!(status(&ctx, &id).await, expected);
    }
    assert_eq!(broken.run_due().await.unwrap(), 0);
    let res = ctx.get(&format!("{EXPORTS}/{id}/file")).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn an_export_left_behind_by_a_dead_worker_is_taken_over() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let id = request(&ctx, json!({"kind": "users"})).await;
    let left_behind = |attempts: i32, minutes: i32| {
        sqlx::query(
            "UPDATE admin.exports SET status = 'running', attempts = $1, \
             started_at = now() - make_interval(mins => $2)",
        )
        .bind(attempts)
        .bind(minutes)
        .execute(pool)
    };
    let worker = exporter(pool, pool);

    left_behind(1, 1).await.unwrap();
    assert_eq!(worker.run_due().await.unwrap(), 0, "still being made");
    left_behind(3, 11).await.unwrap();
    assert_eq!(worker.run_due().await.unwrap(), 0);
    assert_eq!(status(&ctx, &id).await, "failed", "no attempt left");
    left_behind(1, 11).await.unwrap();
    assert_eq!(worker.run_due().await.unwrap(), 1);
    assert_eq!(status(&ctx, &id).await, "done");
}

#[tokio::test]
async fn concurrent_workers_make_each_export_once() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    for _ in 0..6 {
        request(&ctx, json!({"kind": "users"})).await;
    }
    let worker = exporter(pool, pool);
    let (a, b, c) = tokio::join!(worker.run_due(), worker.run_due(), worker.run_due());
    assert_eq!(a.unwrap() + b.unwrap() + c.unwrap(), 6);
    let attempts: Vec<i32> = sqlx::query_scalar("SELECT attempts FROM admin.exports")
        .fetch_all(pool)
        .await
        .unwrap();
    assert_eq!(attempts, [1; 6]);
}

#[tokio::test]
async fn exports_are_deleted_after_a_day() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let old = request(&ctx, json!({"kind": "users"})).await;
    let new = request(&ctx, json!({"kind": "users"})).await;
    let worker = exporter(pool, pool);
    worker.run_due().await.unwrap();
    sqlx::query("UPDATE admin.exports SET created_at = now() - interval '25 hours' WHERE id = $1")
        .bind(Uuid::parse_str(&old).unwrap())
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(worker.purge().await.unwrap(), 1);
    let res = ctx.get(&format!("{EXPORTS}/{old}")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(status(&ctx, &new).await, "done");
    assert_eq!(audit_actions(pool).await.len(), 2, "the audit entry stays");
}
