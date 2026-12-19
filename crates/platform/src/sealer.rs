//! Sealing of secrets that the server must store and later use again: a provider's OAuth refresh
//! token, a stream key. The database holds only the sealed text; the key that opens it is kept
//! outside the database.
//!
//! Step 12 contract: the trait is fixed. Below it: [`LocalSealer`], the development
//! implementation (AES-256-GCM with a key from `KUBESEC_SEALER_KEY`), and [`VaultTransitSealer`],
//! the production interface (HashiCorp Vault's Transit engine), which is not built yet.

use std::sync::Arc;

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::digest;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use secrecy::{ExposeSecret, SecretString};

use crate::config::{ConfigError, var};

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

/// The variable with the development key: base64 of 32 random bytes
/// (`openssl rand -base64 32`).
pub const SEALER_KEY_VAR: &str = "KUBESEC_SEALER_KEY";

/// The sealer of this server: a [`LocalSealer`] when `KUBESEC_SEALER_KEY` is set, `None`
/// otherwise (then nothing that needs one may be enabled).
pub fn from_env() -> Result<Option<Arc<dyn SecretSealer>>, ConfigError> {
    let Some(key) = var(SEALER_KEY_VAR)? else {
        return Ok(None);
    };
    let sealer = LocalSealer::from_base64(&SecretString::from(key))?;
    Ok(Some(Arc::new(sealer)))
}

/// Text format of [`LocalSealer`]: `local:v1:<key id>:<payload>`, where the payload is base64url
/// (no padding) of nonce (12 bytes) ‖ ciphertext ‖ tag (16 bytes), and the key id is the first
/// 8 hex digits of a SHA-256 over the key. A new format gets a new version; old texts stay
/// readable while their version is supported.
const LOCAL_SCHEME: &str = "local";
const LOCAL_VERSION: &str = "v1";
const TAG_LEN: usize = 16;

/// Development sealer: AES-256-GCM with a key from the environment, a random nonce per seal, and
/// the context as associated data.
///
/// The key lives in the environment of the server, so anybody who can read both the database and
/// that environment can open the secrets. Production uses [`VaultTransitSealer`] instead.
pub struct LocalSealer {
    key: RandomizedNonceKey,
    key_id: String,
}

impl std::fmt::Debug for LocalSealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalSealer")
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

impl LocalSealer {
    /// A sealer over a 32-byte key.
    pub fn new(key: &[u8; 32]) -> Result<Self, ConfigError> {
        let sealing = RandomizedNonceKey::new(&AES_256_GCM, key).map_err(|_| invalid_key())?;
        let mut input = b"kubesec-sealer-key-id\0".to_vec();
        input.extend_from_slice(key);
        let hash = digest::digest(&digest::SHA256, &input);
        let key_id = hash.as_ref()[..4]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self {
            key: sealing,
            key_id,
        })
    }

    /// A sealer over the key in `KUBESEC_SEALER_KEY` form: standard base64 of 32 bytes.
    pub fn from_base64(key: &SecretString) -> Result<Self, ConfigError> {
        let bytes = STANDARD
            .decode(key.expose_secret().trim())
            .map_err(|_| invalid_key())?;
        let key: [u8; 32] = bytes.as_slice().try_into().map_err(|_| invalid_key())?;
        Self::new(&key)
    }

    /// The id that every text sealed by this key carries.
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    fn seal_now(&self, plain: &SecretString, context: &str) -> anyhow::Result<Sealed> {
        let mut in_out = plain.expose_secret().as_bytes().to_vec();
        let nonce = self
            .key
            .seal_in_place_append_tag(Aad::from(context.as_bytes()), &mut in_out)
            .map_err(|_| anyhow::anyhow!("sealing failed"))?;
        let mut payload = nonce.as_ref().to_vec();
        payload.extend_from_slice(&in_out);
        Ok(Sealed(format!(
            "{LOCAL_SCHEME}:{LOCAL_VERSION}:{}:{}",
            self.key_id,
            URL_SAFE_NO_PAD.encode(payload)
        )))
    }

    fn open_now(&self, sealed: &Sealed, context: &str) -> anyhow::Result<SecretString> {
        let mut parts = sealed.0.splitn(4, ':');
        let (Some(scheme), Some(version), Some(key_id), Some(payload)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            anyhow::bail!("not a sealed secret");
        };
        if scheme != LOCAL_SCHEME || version != LOCAL_VERSION {
            anyhow::bail!("sealed by another sealer ({scheme}:{version})");
        }
        if key_id != self.key_id {
            anyhow::bail!(
                "sealed with key {key_id}, but this server has key {}",
                self.key_id
            );
        }
        let mut payload = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| anyhow::anyhow!("the sealed secret is damaged"))?;
        if payload.len() < NONCE_LEN + TAG_LEN {
            anyhow::bail!("the sealed secret is damaged");
        }
        let mut in_out = payload.split_off(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(&payload)
            .map_err(|_| anyhow::anyhow!("the sealed secret is damaged"))?;
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(context.as_bytes()), &mut in_out)
            .map_err(|_| {
                anyhow::anyhow!("the sealed secret does not open: changed, or of another context")
            })?;
        let plain = String::from_utf8(plain.to_vec())
            .map_err(|_| anyhow::anyhow!("the sealed secret is not text"))?;
        Ok(SecretString::from(plain))
    }
}

#[async_trait::async_trait]
impl SecretSealer for LocalSealer {
    async fn seal(&self, plain: &SecretString, context: &str) -> anyhow::Result<Sealed> {
        self.seal_now(plain, context)
    }

    async fn open(&self, sealed: &Sealed, context: &str) -> anyhow::Result<SecretString> {
        self.open_now(sealed, context)
    }
}

fn invalid_key() -> ConfigError {
    ConfigError::Invalid {
        name: SEALER_KEY_VAR.to_owned(),
        reason: "must be standard base64 of exactly 32 bytes (openssl rand -base64 32)".to_owned(),
    }
}

/// Settings of [`VaultTransitSealer`].
#[derive(Clone)]
pub struct VaultTransitConfig {
    /// Vault's address, e.g. `https://vault.example:8200`.
    pub address: String,
    /// Mount path of the Transit engine (Vault's default is `transit`).
    pub mount: String,
    /// Name of the key: an AEAD type (the Transit docs name `aes128-gcm96`, `aes256-gcm`,
    /// `chacha20-poly1305`), so that `associated_data` is authenticated.
    pub key: String,
    /// Token sent as `X-Vault-Token`; in Kubernetes it comes from Vault's Kubernetes auth.
    pub token: SecretString,
}

impl std::fmt::Debug for VaultTransitConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultTransitConfig")
            .field("address", &self.address)
            .field("mount", &self.mount)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// Production sealer over HashiCorp Vault's Transit engine. **Not built yet**: both methods
/// return an error. The calls it will make, from the Transit API documentation
/// (<https://developer.hashicorp.com/vault/api-docs/secret/transit>):
///
/// - seal: `POST {address}/v1/{mount}/encrypt/{key}` with JSON `{"plaintext": base64(plain),
///   "associated_data": base64(context)}` → `data.ciphertext` (`vault:v1:…`, which names the key
///   version), stored as [`Sealed`] unchanged;
/// - open: `POST {address}/v1/{mount}/decrypt/{key}` with `{"ciphertext": …,
///   "associated_data": base64(context)}` → `data.plaintext` (base64).
///
/// Key rotation stays in Vault (`POST /v1/{mount}/keys/{key}/rotate`); older versions keep
/// opening. The key itself never leaves Vault.
pub struct VaultTransitSealer {
    config: VaultTransitConfig,
}

impl std::fmt::Debug for VaultTransitSealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultTransitSealer")
            .field("config", &self.config)
            .finish()
    }
}

impl VaultTransitSealer {
    /// A sealer over these settings.
    pub fn new(config: VaultTransitConfig) -> Self {
        Self { config }
    }

    /// Its settings.
    pub fn config(&self) -> &VaultTransitConfig {
        &self.config
    }
}

#[async_trait::async_trait]
impl SecretSealer for VaultTransitSealer {
    async fn seal(&self, _plain: &SecretString, _context: &str) -> anyhow::Result<Sealed> {
        anyhow::bail!("the Vault Transit sealer is not built")
    }

    async fn open(&self, _sealed: &Sealed, _context: &str) -> anyhow::Result<SecretString> {
        anyhow::bail!("the Vault Transit sealer is not built")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    fn sealer() -> LocalSealer {
        LocalSealer::new(&KEY).unwrap()
    }

    fn secret(text: &str) -> SecretString {
        SecretString::from(text.to_owned())
    }

    #[tokio::test]
    async fn seals_and_opens_for_the_same_context() {
        let sealer = sealer();
        let sealed = sealer
            .seal(
                &secret("fake-refresh-token"),
                "live.provider_accounts:youtube",
            )
            .await
            .unwrap();
        assert!(
            sealed
                .0
                .starts_with(&format!("local:v1:{}:", sealer.key_id()))
        );
        assert!(!sealed.0.contains("fake-refresh-token"));
        let opened = sealer
            .open(&sealed, "live.provider_accounts:youtube")
            .await
            .unwrap();
        assert_eq!(opened.expose_secret(), "fake-refresh-token");
    }

    #[tokio::test]
    async fn every_seal_has_its_own_nonce() {
        let sealer = sealer();
        let a = sealer.seal(&secret("same"), "ctx").await.unwrap();
        let b = sealer.seal(&secret("same"), "ctx").await.unwrap();
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn another_context_does_not_open() {
        let sealer = sealer();
        let sealed = sealer
            .seal(&secret("fake-stream-key"), "live.stream_keys:a")
            .await
            .unwrap();
        let error = sealer
            .open(&sealed, "live.stream_keys:b")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("does not open"), "{error}");
    }

    #[tokio::test]
    async fn a_changed_text_does_not_open() {
        let sealer = sealer();
        let sealed = sealer.seal(&secret("fake-secret"), "ctx").await.unwrap();
        let (head, payload) = sealed.0.rsplit_once(':').unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(payload).unwrap();
        for index in [0, NONCE_LEN, bytes.len() - 1] {
            let mut changed = bytes.clone();
            changed[index] ^= 1;
            let text = Sealed(format!("{head}:{}", URL_SAFE_NO_PAD.encode(&changed)));
            assert!(sealer.open(&text, "ctx").await.is_err(), "byte {index}");
        }
        bytes.truncate(NONCE_LEN + TAG_LEN - 1);
        let short = Sealed(format!("{head}:{}", URL_SAFE_NO_PAD.encode(&bytes)));
        assert!(sealer.open(&short, "ctx").await.is_err());
        assert!(sealer.open(&Sealed("plain".into()), "ctx").await.is_err());
    }

    #[tokio::test]
    async fn another_key_or_version_is_refused() {
        let sealed = sealer().seal(&secret("fake"), "ctx").await.unwrap();
        let other = LocalSealer::new(&[9; 32]).unwrap();
        let error = other.open(&sealed, "ctx").await.unwrap_err();
        assert!(error.to_string().contains("sealed with key"), "{error}");
        let v2 = Sealed(sealed.0.replacen("local:v1:", "local:v2:", 1));
        assert!(sealer().open(&v2, "ctx").await.is_err());
    }

    #[test]
    fn the_key_comes_as_base64_of_32_bytes() {
        let good = SecretString::from(STANDARD.encode(KEY));
        assert_eq!(
            LocalSealer::from_base64(&good).unwrap().key_id(),
            sealer().key_id()
        );
        let short = SecretString::from(STANDARD.encode([1u8; 16]));
        assert!(LocalSealer::from_base64(&short).is_err());
        assert!(LocalSealer::from_base64(&SecretString::from("not base64!".to_owned())).is_err());
    }

    #[tokio::test]
    async fn debug_shows_no_secret() {
        let sealer = sealer();
        let sealed = sealer.seal(&secret("fake-plain"), "ctx").await.unwrap();
        let text = format!("{sealer:?} {sealed:?}");
        assert!(!text.contains("fake-plain"));
        assert!(!text.contains(&sealed.0));
        assert!(!text.contains("[7, 7"));
        let vault = VaultTransitSealer::new(VaultTransitConfig {
            address: "https://vault.example:8200".into(),
            mount: "transit".into(),
            key: "kubesec".into(),
            token: SecretString::from("fake-vault-token".to_owned()),
        });
        assert!(!format!("{vault:?}").contains("fake-vault-token"));
    }

    #[tokio::test]
    async fn vault_transit_is_not_built() {
        let vault = VaultTransitSealer::new(VaultTransitConfig {
            address: "https://vault.example:8200".into(),
            mount: "transit".into(),
            key: "kubesec".into(),
            token: SecretString::from("fake-vault-token".to_owned()),
        });
        let error = vault.seal(&secret("x"), "ctx").await.unwrap_err();
        assert!(error.to_string().contains("not built"));
        assert!(
            vault
                .open(&Sealed("vault:v1:x".into()), "ctx")
                .await
                .is_err()
        );
    }
}
