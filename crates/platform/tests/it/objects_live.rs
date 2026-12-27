//! `S3ObjectStore` against a real S3 server: the compose MinIO (`make up`, then `make test-s3`),
//! with the `KUBESEC_S3_*` settings of `.env`. Ignored in the ordinary run, which has no MinIO.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Bytes;
use platform::config::S3Config;
use platform::objects::{Object, ObjectStore, S3ObjectStore};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs the compose MinIO and .env: make up && make test-s3"]
async fn the_s3_store_puts_gets_replaces_and_deletes() {
    let config = S3Config::from_env()
        .unwrap()
        .expect("KUBESEC_S3_BUCKET is set");
    let store = S3ObjectStore::new(&config).unwrap();
    let key = format!("media/test-{}", Uuid::now_v7());

    assert_eq!(store.get(&key).await.unwrap(), None);
    store.delete(&key).await.unwrap();
    let png = Bytes::from_static(b"\x89PNG\r\n\x1a\n first");
    store.put(&key, "image/png", png.clone()).await.unwrap();
    let found = store.get(&key).await.unwrap();
    assert_eq!(
        found,
        Some(Object {
            content_type: "image/png".to_owned(),
            bytes: png
        })
    );
    let webp = Bytes::from_static(b"RIFF\x00\x00\x00\x00WEBP second");
    store.put(&key, "image/webp", webp.clone()).await.unwrap();
    let replaced = store.get(&key).await.unwrap().unwrap();
    assert_eq!(
        (replaced.content_type.as_str(), replaced.bytes),
        ("image/webp", webp)
    );
    store.delete(&key).await.unwrap();
    assert_eq!(store.get(&key).await.unwrap(), None);
}

/// What is in the bucket is nobody's to read without a key: neither the file, nor the list of
/// files, nor a file of their own (step 22, screenshots of the feedback button).
#[tokio::test]
#[ignore = "needs the compose MinIO and .env: make up && make test-s3"]
async fn an_anonymous_request_gets_nothing_from_the_bucket() {
    let config = S3Config::from_env()
        .unwrap()
        .expect("KUBESEC_S3_BUCKET is set");
    let store = S3ObjectStore::new(&config).unwrap();
    let key = format!("feedback/test-{}", Uuid::now_v7());
    let png = Bytes::from_static(b"\x89PNG\r\n\x1a\n private");
    store.put(&key, "image/png", png).await.unwrap();

    let bucket = format!("{}/{}", config.endpoint, config.bucket);
    let http = reqwest::Client::new();
    let requests = [
        http.get(format!("{bucket}/{key}")),
        http.head(format!("{bucket}/{key}")),
        http.get(format!("{bucket}?list-type=2&prefix=feedback/")),
        http.put(format!("{bucket}/{key}")).body("mine"),
        http.delete(format!("{bucket}/{key}")),
    ];
    for request in requests {
        let answer = request.send().await.unwrap();
        assert_eq!(answer.status(), 403, "{}", answer.url());
        let body = answer.text().await.unwrap();
        assert!(!body.contains("private"), "{body}");
    }
    assert!(store.get(&key).await.unwrap().is_some());
    store.delete(&key).await.unwrap();
}
