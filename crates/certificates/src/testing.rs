//! Test helpers (feature `test-support`).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app::PdfStore;

/// PDFs kept in memory. Download links are `memory://<key>`.
#[derive(Debug, Default)]
pub struct MemoryPdfStore {
    objects: Mutex<HashMap<String, Vec<u8>>>,
    failing: AtomicBool,
}

impl MemoryPdfStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The stored object.
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    /// Makes uploads fail (`true`) or succeed again (`false`).
    pub fn set_failing(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl PdfStore for MemoryPdfStore {
    async fn put(&self, key: &str, pdf: Vec<u8>) -> anyhow::Result<()> {
        anyhow::ensure!(!self.failing.load(Ordering::SeqCst), "storage is down");
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_owned(), pdf);
        Ok(())
    }

    async fn download_url(&self, key: &str) -> anyhow::Result<String> {
        Ok(format!("memory://{key}"))
    }
}
