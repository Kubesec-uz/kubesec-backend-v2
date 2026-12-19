//! BigBlueButton over its API: every call carries the checksum of the call name, the query string
//! and the shared secret.
//!
//! - A BigBlueButton meeting exists only in the server's memory and ends a few minutes after its
//!   last participant leaves (5 when nobody ever joined). So `create` here only stores what the
//!   meeting needs (`live.bbb_meetings`); BigBlueButton's own `create`, which is idempotent, is
//!   called when the lesson starts and again before every join (D-106).
//! - Join links are made per participant after our access check: moderator for the teacher,
//!   viewer otherwise, bound to the meeting's `createTime`. The API documents no expiry for them,
//!   so they are made only when our own single-use link (60 s) is opened
//!   ([`LiveProvider::personal_join`]).
//! - The recording-ready callback is a JWT signed HS256 with the shared secret
//!   ([`BbbCallbacks::verify`]).
//!
//! Facts and links: `docs/providers-notes.md`.

use std::collections::HashSet;
use std::sync::Arc;

use aws_lc_rs::digest;
use platform::config::{ConfigError, var};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use sqlx::PgPool;

use super::{http_client, plain_id, truncate, unavailable};
use crate::provider::{
    Join, JoinKind, LiveProvider, LiveProviderError, Participant, SessionRequest, SessionStatus,
};

/// Path of our recording-ready callback, below the public API address.
pub const CALLBACK_PATH: &str = "/api/v1/live/callbacks/bbb/recording-ready";

/// Hash of the checksum. BigBlueButton accepts SHA-1, SHA-256, SHA-384 and SHA-512 unless the
/// server's `supportedChecksumAlgorithms` says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecksumAlgorithm {
    /// SHA-1 (the documentation's example).
    Sha1,
    /// SHA-256 (the default here).
    Sha256,
    /// SHA-384.
    Sha384,
    /// SHA-512.
    Sha512,
}

impl std::str::FromStr for ChecksumAlgorithm {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "sha1" => Ok(Self::Sha1),
            "sha256" => Ok(Self::Sha256),
            "sha384" => Ok(Self::Sha384),
            "sha512" => Ok(Self::Sha512),
            other => Err(format!(
                "{other:?} is not one of sha1, sha256, sha384, sha512"
            )),
        }
    }
}

/// The checksum of a call: hex of `hash(call + query + secret)`, `query` exactly as sent and
/// without the checksum itself.
pub fn checksum(algorithm: ChecksumAlgorithm, call: &str, query: &str, secret: &str) -> String {
    let algorithm = match algorithm {
        ChecksumAlgorithm::Sha1 => &digest::SHA1_FOR_LEGACY_USE_ONLY,
        ChecksumAlgorithm::Sha256 => &digest::SHA256,
        ChecksumAlgorithm::Sha384 => &digest::SHA384,
        ChecksumAlgorithm::Sha512 => &digest::SHA512,
    };
    let mut context = digest::Context::new(algorithm);
    context.update(call.as_bytes());
    context.update(query.as_bytes());
    context.update(secret.as_bytes());
    context
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Settings of the BigBlueButton server.
#[derive(Clone)]
pub struct BbbConfig {
    /// API base, ending in `/api/` (from `BBB_URL`, the address that `bbb-conf --secret` prints).
    pub api_url: String,
    /// `BBB_SECRET`.
    pub secret: SecretString,
    /// `BBB_CHECKSUM_ALGORITHM` (default `sha256`).
    pub checksum: ChecksumAlgorithm,
    /// Public web origin: participants leave to `<web>/live/<lesson id>`.
    pub public_web_url: String,
    /// Public API origin (`KUBESEC_PUBLIC_API_URL`, default `http://localhost:8080`): base of the
    /// recording-ready callback.
    pub public_api_url: String,
}

impl std::fmt::Debug for BbbConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BbbConfig")
            .field("api_url", &self.api_url)
            .field("checksum", &self.checksum)
            .field("public_web_url", &self.public_web_url)
            .field("public_api_url", &self.public_api_url)
            .finish_non_exhaustive()
    }
}

impl BbbConfig {
    /// From `BBB_URL` and `BBB_SECRET`: `None` when both are empty (BigBlueButton is then
    /// disabled), an error when only one is set.
    pub fn from_env(public_web_url: &str) -> Result<Option<Self>, ConfigError> {
        let url = var("BBB_URL")?;
        let secret = var("BBB_SECRET")?;
        let (url, secret) = match (url, secret) {
            (None, None) => return Ok(None),
            (Some(url), Some(secret)) => (url, SecretString::from(secret)),
            (Some(_), None) => return Err(ConfigError::Missing("BBB_SECRET".into())),
            (None, Some(_)) => return Err(ConfigError::Missing("BBB_URL".into())),
        };
        let checksum =
            platform::config::parse_or("BBB_CHECKSUM_ALGORITHM", ChecksumAlgorithm::Sha256)?;
        let public_api_url =
            var("KUBESEC_PUBLIC_API_URL")?.unwrap_or_else(|| "http://localhost:8080".to_owned());
        Ok(Some(Self {
            api_url: api_url(&url).ok_or_else(|| ConfigError::Invalid {
                name: "BBB_URL".into(),
                reason: "must be an http(s) address such as https://bbb.example/bigbluebutton/"
                    .into(),
            })?,
            secret,
            checksum,
            public_web_url: public_web_url.trim_end_matches('/').to_owned(),
            public_api_url: public_api_url.trim_end_matches('/').to_owned(),
        }))
    }
}

/// `…/bigbluebutton/` → `…/bigbluebutton/api/` (an address already ending in `/api` is kept).
pub fn api_url(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    Some(if url.ends_with("/api") {
        format!("{url}/")
    } else {
        format!("{url}/api/")
    })
}

/// The answer of a call, read from its XML.
struct Answer {
    text: String,
}

/// A recording-ready notice that verified.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RecordingReady {
    /// Our meeting id (the lesson id).
    pub meeting_id: String,
    /// BigBlueButton's recording id.
    pub record_id: String,
}

/// Verifies BigBlueButton's callbacks with the shared secret.
#[derive(Clone)]
pub struct BbbCallbacks {
    secret: SecretString,
}

impl std::fmt::Debug for BbbCallbacks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BbbCallbacks").finish_non_exhaustive()
    }
}

/// The callback does not verify.
#[derive(Debug, thiserror::Error)]
#[error("the BigBlueButton callback does not verify")]
pub struct CallbackRejected;

impl BbbCallbacks {
    /// Callbacks signed with `secret`.
    pub fn new(secret: SecretString) -> Self {
        Self { secret }
    }

    /// Checks `signed_parameters`: a JWT, HS256 with the shared secret, carrying `meeting_id`
    /// and `record_id` ("Recording ready callback URL" in the API reference,
    /// <https://docs.bigbluebutton.org/development/api/#recording-ready-callback-url>; the sender,
    /// `post_publish_recording_ready_callback.rb`, calls ruby-jwt's `JWT.encode(payload,
    /// securitySalt)`). Only HS256 passes: `none` and every other algorithm are refused. The
    /// documentation names no expiry or other claim, so none is required; a replayed notice only
    /// marks the same recording ready again.
    pub fn verify(&self, signed_parameters: &str) -> Result<RecordingReady, CallbackRejected> {
        let key = jsonwebtoken::DecodingKey::from_secret(self.secret.expose_secret().as_bytes())
            .map_err(|_| CallbackRejected)?;
        let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
        validation.required_spec_claims = HashSet::new();
        validation.validate_exp = false;
        validation.validate_aud = false;
        let data = jsonwebtoken::decode::<RecordingReady>(signed_parameters, &key, &validation)
            .map_err(|_| CallbackRejected)?;
        if !plain_id(&data.claims.meeting_id) {
            return Err(CallbackRejected);
        }
        Ok(data.claims)
    }
}

/// The BigBlueButton [`LiveProvider`].
#[derive(Clone)]
pub struct BbbProvider {
    http: reqwest::Client,
    config: Arc<BbbConfig>,
    pool: PgPool,
}

impl std::fmt::Debug for BbbProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BbbProvider")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

/// What BigBlueButton's `create` needs, as stored.
struct Meeting {
    name: String,
    record: bool,
}

impl BbbProvider {
    /// The provider over `config`, keeping meeting settings in `pool`.
    pub fn new(config: BbbConfig, pool: PgPool) -> anyhow::Result<Self> {
        Ok(Self {
            http: http_client()?,
            config: Arc::new(config),
            pool,
        })
    }

    /// The callback verifier with the same secret.
    pub fn callbacks(&self) -> BbbCallbacks {
        BbbCallbacks::new(self.config.secret.clone())
    }

    /// `<api>/<call>?<query>&checksum=<checksum>`.
    fn url(&self, call: &str, params: &[(&str, &str)]) -> Result<String, LiveProviderError> {
        let query = serde_urlencoded::to_string(params).map_err(unavailable)?;
        let sum = checksum(
            self.config.checksum,
            call,
            &query,
            self.config.secret.expose_secret(),
        );
        let separator = if query.is_empty() { "" } else { "&" };
        Ok(format!(
            "{}{call}?{query}{separator}checksum={sum}",
            self.config.api_url
        ))
    }

    async fn call(&self, call: &str, params: &[(&str, &str)]) -> Result<Answer, LiveProviderError> {
        let response = self
            .http
            .get(self.url(call, params)?)
            .send()
            .await
            .map_err(unavailable)?;
        let status = response.status();
        let text = response.text().await.map_err(unavailable)?;
        if !status.is_success() {
            return Err(unavailable(anyhow::anyhow!(
                "BigBlueButton answered {status} to {call}"
            )));
        }
        let answer = Answer { text };
        let document = answer.document()?;
        if field(&document, "returncode").as_deref() == Some("SUCCESS") {
            return Ok(answer);
        }
        let key = field(&document, "messageKey").unwrap_or_default();
        let message = field(&document, "message").unwrap_or_default();
        Err(match key.as_str() {
            "notFound" | "invalidMeetingIdentifier" | "noRecordings" => LiveProviderError::NotFound,
            "checksumError" => unavailable(anyhow::anyhow!(
                "BigBlueButton refused the checksum: check BBB_SECRET and BBB_CHECKSUM_ALGORITHM"
            )),
            _ => LiveProviderError::Rejected(format!(
                "BigBlueButton refused {call}: {key} {message}"
            )),
        })
    }

    async fn meeting(&self, session: &str) -> Result<Meeting, LiveProviderError> {
        if !plain_id(session) {
            return Err(LiveProviderError::NotFound);
        }
        let row: Option<(String, bool)> =
            sqlx::query_as("SELECT name, record FROM live.bbb_meetings WHERE meeting_id = $1")
                .bind(session)
                .fetch_optional(&self.pool)
                .await
                .map_err(unavailable)?;
        let (name, record) = row.ok_or(LiveProviderError::NotFound)?;
        Ok(Meeting { name, record })
    }

    /// BigBlueButton's `create` (idempotent); returns the meeting's `createTime`.
    async fn create_meeting(&self, session: &str) -> Result<String, LiveProviderError> {
        let meeting = self.meeting(session).await?;
        let record = if meeting.record { "true" } else { "false" };
        let logout = format!("{}/live/{session}", self.config.public_web_url);
        let callback = format!("{}{CALLBACK_PATH}", self.config.public_api_url);
        let answer = self
            .call(
                "create",
                &[
                    ("name", &meeting.name),
                    ("meetingID", session),
                    ("record", record),
                    ("autoStartRecording", record),
                    ("allowStartStopRecording", "true"),
                    ("logoutURL", &logout),
                    ("meta_bbb-recording-ready-url", &callback),
                ],
            )
            .await?;
        let document = answer.document()?;
        field(&document, "createTime").ok_or_else(|| {
            unavailable(anyhow::anyhow!(
                "BigBlueButton's create answer has no createTime"
            ))
        })
    }

    async fn store(
        &self,
        session: &str,
        request: &SessionRequest,
    ) -> Result<(), LiveProviderError> {
        sqlx::query(
            "INSERT INTO live.bbb_meetings (meeting_id, name, record) VALUES ($1, $2, $3)
             ON CONFLICT (meeting_id) DO UPDATE
             SET name = excluded.name, record = excluded.record, updated_at = now()",
        )
        .bind(session)
        .bind(meeting_name(&request.title))
        .bind(request.record)
        .execute(&self.pool)
        .await
        .map_err(unavailable)?;
        Ok(())
    }
}

/// BigBlueButton wants a name of 2 to 64 characters.
fn meeting_name(title: &str) -> String {
    let name = truncate(title.trim(), 64);
    if name.chars().count() < 2 {
        "KubeSec".to_owned()
    } else {
        name
    }
}

impl Answer {
    fn document(&self) -> Result<roxmltree::Document<'_>, LiveProviderError> {
        roxmltree::Document::parse(&self.text).map_err(unavailable)
    }
}

/// Text of the first `<name>` directly under the root `<response>`.
fn field(document: &roxmltree::Document<'_>, name: &str) -> Option<String> {
    document
        .root_element()
        .children()
        .find(|node| node.has_tag_name(name))
        .and_then(|node| node.text())
        .map(|text| text.trim().to_owned())
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.has_tag_name(name))
        .and_then(|child| child.text())
        .map(|text| text.trim().to_owned())
}

/// The playback address of the first published recording: its `presentation` format, or else
/// its first format.
fn playback_url(document: &roxmltree::Document<'_>) -> Option<String> {
    let recordings = document
        .descendants()
        .filter(|node| node.has_tag_name("recording"))
        .filter(|node| child_text(*node, "published").as_deref() == Some("true"));
    for recording in recordings {
        let formats: Vec<_> = recording
            .descendants()
            .filter(|node| node.has_tag_name("format"))
            .collect();
        let chosen = formats
            .iter()
            .find(|format| child_text(**format, "type").as_deref() == Some("presentation"))
            .or_else(|| formats.first());
        if let Some(url) = chosen.and_then(|format| child_text(*format, "url")) {
            return Some(url);
        }
    }
    None
}

#[async_trait::async_trait]
impl LiveProvider for BbbProvider {
    async fn create(&self, request: &SessionRequest) -> Result<String, LiveProviderError> {
        let session = request.lecture.to_string();
        self.store(&session, request).await?;
        Ok(session)
    }

    fn personal_join(&self) -> bool {
        true
    }

    async fn update(
        &self,
        session: &str,
        request: &SessionRequest,
    ) -> Result<(), LiveProviderError> {
        if session != request.lecture.to_string() {
            return Err(LiveProviderError::NotFound);
        }
        self.store(session, request).await
    }

    async fn start(&self, session: &str) -> Result<(), LiveProviderError> {
        self.create_meeting(session).await.map(drop)
    }

    async fn end(&self, session: &str) -> Result<(), LiveProviderError> {
        if !plain_id(session) {
            return Err(LiveProviderError::NotFound);
        }
        self.call("end", &[("meetingID", session)]).await.map(drop)
    }

    async fn join(
        &self,
        session: &str,
        participant: &Participant,
    ) -> Result<Join, LiveProviderError> {
        let create_time = self.create_meeting(session).await?;
        let role = if participant.host {
            "MODERATOR"
        } else {
            "VIEWER"
        };
        let name = match truncate(participant.name.trim(), 255) {
            name if name.is_empty() => "KubeSec".to_owned(),
            name => name,
        };
        let user = participant.user.to_string();
        let url = self.url(
            "join",
            &[
                ("fullName", &name),
                ("meetingID", session),
                ("role", role),
                ("userID", &user),
                ("createTime", &create_time),
            ],
        )?;
        Ok(Join {
            kind: JoinKind::Redirect,
            url,
        })
    }

    async fn status(&self, session: &str) -> Result<SessionStatus, LiveProviderError> {
        if !plain_id(session) {
            return Err(LiveProviderError::NotFound);
        }
        let answer = self
            .call("isMeetingRunning", &[("meetingID", session)])
            .await?;
        let document = answer.document()?;
        // `false` is both "not started yet" and "over": the schedule knows which.
        Ok(match field(&document, "running").as_deref() {
            Some("true") => SessionStatus::Live,
            _ => SessionStatus::Created,
        })
    }

    async fn recording(&self, session: &str) -> Result<Option<String>, LiveProviderError> {
        if !plain_id(session) {
            return Err(LiveProviderError::NotFound);
        }
        let answer = match self.call("getRecordings", &[("meetingID", session)]).await {
            Ok(answer) => answer,
            Err(LiveProviderError::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(playback_url(&answer.document()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_the_documentation_example() {
        // "API Security Model" in the BigBlueButton API documentation.
        let sum = checksum(
            ChecksumAlgorithm::Sha1,
            "create",
            "name=Test+Meeting&meetingID=abc123&attendeePW=111222&moderatorPW=333444",
            "639259d4-9dd8-4b25-bf01-95f9567eaf4b",
        );
        assert_eq!(sum, "1fcbb0c4fc1f039f73aa6d697d2db9ba7f803f17");
        assert_eq!(checksum(ChecksumAlgorithm::Sha256, "a", "b", "c").len(), 64);
        assert_eq!(checksum(ChecksumAlgorithm::Sha384, "a", "b", "c").len(), 96);
        assert_eq!(
            checksum(ChecksumAlgorithm::Sha512, "a", "b", "c").len(),
            128
        );
    }

    #[test]
    fn api_url_is_derived_from_the_server_address() {
        assert_eq!(
            api_url("https://bbb.example/bigbluebutton/").as_deref(),
            Some("https://bbb.example/bigbluebutton/api/")
        );
        assert_eq!(
            api_url("https://bbb.example/bigbluebutton/api").as_deref(),
            Some("https://bbb.example/bigbluebutton/api/")
        );
        assert_eq!(api_url("bbb.example"), None);
    }

    #[test]
    fn meeting_names_fit_the_limits() {
        assert_eq!(meeting_name("x"), "KubeSec");
        assert_eq!(meeting_name(&"a".repeat(80)).len(), 64);
    }

    const SECRET: &str = "fake-shared-secret-for-tests";

    fn token(header: &jsonwebtoken::Header, claims: &serde_json::Value, secret: &str) -> String {
        let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).unwrap();
        jsonwebtoken::encode(header, claims, &key).unwrap()
    }

    fn notice() -> serde_json::Value {
        serde_json::json!({ "meeting_id": "0193a7c2-meeting", "record_id": "fake-record-1" })
    }

    fn callbacks() -> BbbCallbacks {
        BbbCallbacks::new(SecretString::from(SECRET))
    }

    #[test]
    fn a_notice_signed_as_bigbluebutton_signs_it_verifies() {
        // ruby-jwt's `JWT.encode(payload, secret)` writes `{"alg":"HS256"}` without `typ`; the
        // documentation shows `{"typ":"JWT","alg":"HS256"}`. Both pass.
        let mut ruby = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
        ruby.typ = None;
        let documented = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
        for header in [ruby, documented] {
            let ready = callbacks()
                .verify(&token(&header, &notice(), SECRET))
                .unwrap();
            assert_eq!(ready.meeting_id, "0193a7c2-meeting");
            assert_eq!(ready.record_id, "fake-record-1");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        let hs256 = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
        let good = token(&hs256, &notice(), SECRET);
        let refused = |signed: &str| callbacks().verify(signed).is_err();
        // Another secret, another HMAC algorithm with the right secret, and no signature at all.
        assert!(refused(&token(&hs256, &notice(), "another-secret")));
        let hs512 = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512);
        assert!(refused(&token(&hs512, &notice(), SECRET)));
        let (head, rest) = good.split_once('.').unwrap();
        let (payload, _signature) = rest.split_once('.').unwrap();
        assert!(refused(&format!("{head}.{payload}.")));
        assert!(refused(&format!("eyJhbGciOiJub25lIn0.{payload}.")));
        // The signature of one notice on another payload.
        let other = token(
            &hs256,
            &serde_json::json!({ "meeting_id": "another-meeting", "record_id": "r" }),
            SECRET,
        );
        let other_payload = other.split('.').nth(1).unwrap();
        let signature = good.rsplit('.').next().unwrap();
        assert!(refused(&format!("{head}.{other_payload}.{signature}")));
        // A missing claim, a meeting id that is not one of ours, and no token.
        let no_meeting = serde_json::json!({ "record_id": "r" });
        assert!(refused(&token(&hs256, &no_meeting, SECRET)));
        let odd = serde_json::json!({ "meeting_id": "../x y", "record_id": "r" });
        assert!(refused(&token(&hs256, &odd, SECRET)));
        assert!(refused(""));
        assert!(refused("not-a-jwt"));
    }

    #[test]
    fn algorithms_parse() {
        assert_eq!("SHA512".parse(), Ok(ChecksumAlgorithm::Sha512));
        assert!("md5".parse::<ChecksumAlgorithm>().is_err());
    }
}
