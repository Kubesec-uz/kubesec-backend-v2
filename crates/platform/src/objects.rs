//! Files kept in object storage (D-228): images of editable pages, later other uploads. A module
//! names its objects with a prefix of its own (`media/`); the store neither lists nor guesses
//! keys.
//!
//! [`S3ObjectStore`] keeps them in the bucket of [`S3Config`] (MinIO in development);
//! [`MemoryObjectStore`] keeps them in memory, for tests.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use axum::body::Bytes;
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::path::Path;
use object_store::{Attribute, Attributes, ObjectStore as _, ObjectStoreExt as _, PutOptions};
use secrecy::ExposeSecret as _;

use crate::config::S3Config;

/// A stored file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    /// Media type it was stored with.
    pub content_type: String,
    /// The content.
    pub bytes: Bytes,
}

/// The storage did not answer or refused.
#[derive(Debug, thiserror::Error)]
#[error("object storage: {0}")]
pub struct ObjectError(#[source] anyhow::Error);

impl ObjectError {
    /// An error of the storage behind the trait.
    pub fn new(cause: impl Into<anyhow::Error>) -> Self {
        Self(cause.into())
    }
}

/// Files by key.
#[async_trait::async_trait]
pub trait ObjectStore: Send + Sync {
    /// Stores `bytes` under `key`, replacing what was there.
    async fn put(&self, key: &str, content_type: &str, bytes: Bytes) -> Result<(), ObjectError>;
    /// The file under `key`; `None` when there is none.
    async fn get(&self, key: &str) -> Result<Option<Object>, ObjectError>;
    /// Removes the file under `key`; no error when there is none.
    async fn delete(&self, key: &str) -> Result<(), ObjectError>;
}

/// Files in an S3 bucket, read and written through the internal endpoint.
#[derive(Debug)]
pub struct S3ObjectStore {
    bucket: AmazonS3,
}

impl S3ObjectStore {
    /// Store for the configured bucket.
    pub fn new(config: &S3Config) -> anyhow::Result<Self> {
        let bucket = AmazonS3Builder::new()
            .with_endpoint(&config.endpoint)
            .with_allow_http(config.endpoint.starts_with("http://"))
            .with_virtual_hosted_style_request(false)
            .with_region(&config.region)
            .with_bucket_name(&config.bucket)
            .with_access_key_id(&config.access_key)
            .with_secret_access_key(config.secret_key.expose_secret())
            .build()?;
        Ok(Self { bucket })
    }
}

#[async_trait::async_trait]
impl ObjectStore for S3ObjectStore {
    async fn put(&self, key: &str, content_type: &str, bytes: Bytes) -> Result<(), ObjectError> {
        let mut attributes = Attributes::new();
        attributes.insert(Attribute::ContentType, content_type.to_owned().into());
        let options = PutOptions {
            attributes,
            ..Default::default()
        };
        self.bucket
            .put_opts(&Path::from(key), bytes.into(), options)
            .await
            .map_err(ObjectError::new)?;
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Object>, ObjectError> {
        let found = match self.bucket.get(&Path::from(key)).await {
            Ok(found) => found,
            Err(object_store::Error::NotFound { .. }) => return Ok(None),
            Err(error) => return Err(ObjectError::new(error)),
        };
        let content_type = found
            .attributes
            .get(&Attribute::ContentType)
            .map_or("application/octet-stream", AsRef::as_ref)
            .to_owned();
        let bytes = found.bytes().await.map_err(ObjectError::new)?;
        Ok(Some(Object {
            content_type,
            bytes,
        }))
    }

    async fn delete(&self, key: &str) -> Result<(), ObjectError> {
        match self.bucket.delete(&Path::from(key)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(error) => Err(ObjectError::new(error)),
        }
    }
}

/// Files in memory: for tests, and for a server that should forget them when it stops.
#[derive(Debug, Default)]
pub struct MemoryObjectStore {
    objects: Mutex<HashMap<String, Object>>,
}

impl MemoryObjectStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The keys in the store, sorted.
    pub fn keys(&self) -> Vec<String> {
        let objects = self.objects.lock().unwrap_or_else(PoisonError::into_inner);
        let mut keys: Vec<String> = objects.keys().cloned().collect();
        keys.sort_unstable();
        keys
    }
}

#[async_trait::async_trait]
impl ObjectStore for MemoryObjectStore {
    async fn put(&self, key: &str, content_type: &str, bytes: Bytes) -> Result<(), ObjectError> {
        let object = Object {
            content_type: content_type.to_owned(),
            bytes,
        };
        self.objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), object);
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Object>, ObjectError> {
        let objects = self.objects.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(objects.get(key).cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), ObjectError> {
        self.objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_memory_store_keeps_replaces_and_forgets() -> Result<(), ObjectError> {
        let store = MemoryObjectStore::new();
        assert_eq!(store.get("media/a").await?, None);
        store
            .put("media/a", "image/png", Bytes::from_static(b"one"))
            .await?;
        store
            .put("media/a", "image/webp", Bytes::from_static(b"two"))
            .await?;
        let found = store.get("media/a").await?;
        assert_eq!(
            found,
            Some(Object {
                content_type: "image/webp".to_owned(),
                bytes: Bytes::from_static(b"two"),
            })
        );
        assert_eq!(store.keys(), ["media/a"]);
        store.delete("media/a").await?;
        store.delete("media/a").await?;
        assert_eq!(store.get("media/a").await?, None);
        Ok(())
    }
}
