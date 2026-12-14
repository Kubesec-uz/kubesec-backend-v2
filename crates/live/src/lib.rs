//! `live` module (spec §4.7) — Phase 1b. Only the application interface and the provider-agnostic
//! video interface exist now. Cloudflare Stream and MediaMTX implementations come with Phase 1b,
//! after every endpoint and webhook field is verified against the provider documentation.
#![forbid(unsafe_code)]

pub mod app {
    //! Use cases and the video provider interface.

    use std::time::Duration;

    use futures::future::BoxFuture;
    use platform::ApiResult;
    use time::OffsetDateTime;
    use uuid::Uuid;

    /// Lecture state (`lectures.state`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum LectureState {
        /// Planned.
        Scheduled,
        /// Broadcasting.
        Live,
        /// Finished.
        Ended,
        /// Cancelled.
        Cancelled,
    }

    /// A provider-side live input (where the teacher's OBS sends RTMPS/SRT).
    #[derive(Debug, Clone)]
    pub struct LiveInput {
        /// Provider's input id.
        pub provider_input_id: String,
        /// Ingest URL shown to the teacher.
        pub ingest_url: String,
        /// Stream key (secret; stored encrypted, shown only to the lecture's teacher).
        pub stream_key: String,
    }

    /// A provider webhook, normalised.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum VideoEvent {
        /// The encoder connected.
        Connected {
            /// Provider's input id.
            provider_input_id: String,
        },
        /// The encoder disconnected.
        Disconnected {
            /// Provider's input id.
            provider_input_id: String,
        },
        /// A recording can be copied to media-service.
        RecordingReady {
            /// Provider's input id.
            provider_input_id: String,
            /// Provider's recording id.
            recording_id: String,
        },
    }

    /// Switching provider is a configuration change (spec §4.7).
    pub trait VideoProvider: Send + Sync {
        /// Creates a live input for a lecture.
        fn create_live_input<'a>(
            &'a self,
            lecture: Uuid,
        ) -> BoxFuture<'a, anyhow::Result<LiveInput>>;
        /// Replaces the stream key.
        fn rotate_stream_key<'a>(
            &'a self,
            provider_input_id: &'a str,
        ) -> BoxFuture<'a, anyhow::Result<String>>;
        /// A playback URL; signed and short-lived when `signed`.
        fn playback_url<'a>(
            &'a self,
            provider_input_id: &'a str,
            signed: bool,
            ttl: Duration,
        ) -> BoxFuture<'a, anyhow::Result<String>>;
        /// Verifies and parses a webhook (headers and raw body).
        fn parse_webhook(
            &self,
            headers: &[(String, String)],
            body: &[u8],
        ) -> anyhow::Result<VideoEvent>;
        /// Recordings of a live input.
        fn list_recordings<'a>(
            &'a self,
            provider_input_id: &'a str,
        ) -> BoxFuture<'a, anyhow::Result<Vec<String>>>;
        /// Deletes a recording after it was copied to media-service.
        fn delete_recording<'a>(
            &'a self,
            recording_id: &'a str,
        ) -> BoxFuture<'a, anyhow::Result<()>>;
    }

    /// A lecture as listed in the schedule.
    #[derive(Debug, Clone)]
    pub struct LectureSummary {
        /// Lecture id.
        pub id: Uuid,
        /// Title.
        pub title: String,
        /// Start time.
        pub starts_at: OffsetDateTime,
        /// Planned length.
        pub duration_min: u32,
        /// State.
        pub state: LectureState,
    }

    /// Live-lesson use cases (`GET /live`, `GET /live/{id}`, …).
    pub trait LiveApi: Send + Sync {
        /// Lectures in a time range.
        fn schedule(
            &self,
            from: OffsetDateTime,
            to: OffsetDateTime,
        ) -> BoxFuture<'_, ApiResult<Vec<LectureSummary>>>;
    }
}
