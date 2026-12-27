//! The real video providers of step 12: YouTube Live ([`youtube`]) and BigBlueButton ([`bbb`]).
//! What they rely on in the providers' documentation, with links: `docs/providers-notes.md`.
//!
//! Neither adapter logs a secret: refresh tokens, access tokens, stream keys, the BigBlueButton
//! secret and its checksums stay out of every log line and error message.

pub mod bbb;
pub mod recordings;
pub mod video;
pub mod youtube;

use std::time::Duration;

use crate::provider::LiveProviderError;

/// Longest wait for one call to a provider.
const CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// The HTTP client of the adapters: bounded waits, no redirects (an answer that redirects is an
/// error, never a place to send a token to).
fn http_client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(CALL_TIMEOUT)
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("kubesec-live/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

fn unavailable(error: impl Into<anyhow::Error>) -> LiveProviderError {
    LiveProviderError::Unavailable(error.into())
}

/// `text` cut to at most `max` characters.
fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Whether `id` is safe in a path or query without escaping (ids that the providers hand out and
/// our UUIDs): ASCII letters, digits, `-` and `_`.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
