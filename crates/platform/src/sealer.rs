//! Sealing of secrets that the server must store and later use again: a provider's OAuth refresh
//! token, a stream key. The database holds only the sealed text; the key that opens it is kept
//! outside the database.
//!
//! Step 12 contract: the trait is fixed. The development implementation (a local key from the
//! environment) and the production interface (Vault Transit) are built behind it.

use secrecy::SecretString;

/// A sealed secret as stored: opaque text that names the key version that sealed it.
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed(pub String);

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealed(..)")
    }
}

/// Seals and opens secrets. A secret sealed for one `context` (for example
/// `live.stream_key:<lesson id>`) opens only for the same context, so a sealed value copied to
/// another row is useless.
#[async_trait::async_trait]
pub trait SecretSealer: Send + Sync + 'static {
    /// Seals `plain` for `context`.
    async fn seal(&self, plain: &SecretString, context: &str) -> anyhow::Result<Sealed>;
    /// Opens a sealed secret of `context`. Fails for another context, a changed text or an unknown
    /// key version.
    async fn open(&self, sealed: &Sealed, context: &str) -> anyhow::Result<SecretString>;
}
