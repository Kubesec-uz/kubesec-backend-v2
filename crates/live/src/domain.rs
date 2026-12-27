//! States and rules of a live lesson.

platform::string_enum! {
    /// Where a live lesson is broadcast.
    pub enum LiveProviderKind {
        /// YouTube Live: viewers watch an embedded player.
        Youtube = "youtube",
        /// BigBlueButton: participants open a meeting.
        Bbb = "bbb",
    }
}

platform::string_enum! {
    /// State of a live lesson.
    pub enum LectureState {
        /// Planned.
        Scheduled = "scheduled",
        /// Broadcasting.
        Live = "live",
        /// Finished; the recording is not ready (yet), or the lesson was not recorded.
        Ended = "ended",
        /// Finished, and its recording can be watched.
        RecordingReady = "recording_ready",
        /// Called off before it started.
        Cancelled = "cancelled",
    }
}

platform::string_enum! {
    /// Who may watch a live lesson and its recording. Checked whenever someone joins.
    pub enum LiveAccess {
        /// Anyone with the link, signed in or not (chat needs signing in).
        Public = "public",
        /// Any signed-in user.
        SignedIn = "signed_in",
        /// Members of the lesson's class only.
        Class = "class",
    }
}

impl LiveAccess {
    /// Why a caller may not watch; `None` when they may. `insider`: the lesson's teacher, an
    /// administrator, or a member of the lesson's class.
    pub fn denial(self, signed_in: bool, insider: bool) -> Option<JoinDenial> {
        match self {
            Self::Public => None,
            Self::SignedIn | Self::Class if !signed_in => Some(JoinDenial::SignIn),
            Self::SignedIn => None,
            Self::Class if insider => None,
            Self::Class => Some(JoinDenial::ClassOnly),
        }
    }
}

platform::string_enum! {
    /// Why the caller may not watch.
    pub enum JoinDenial {
        /// Sign in first (`signed_in` or `class` access).
        SignIn = "sign_in",
        /// Only members of the class may watch (`class` access).
        ClassOnly = "class_only",
    }
}

platform::string_enum! {
    /// Who can see a lesson's video at its provider (YouTube's privacy status).
    pub enum VideoPrivacy {
        /// Everyone; the video is listed and found by search.
        Public = "public",
        /// Everyone who has the link.
        Unlisted = "unlisted",
        /// Only the channel. It does not play on our page either.
        Private = "private",
    }
}

platform::string_enum! {
    /// What a lesson's YouTube video becomes when the lesson is over.
    pub enum VideoAfterLesson {
        /// Nobody can watch the recording, on KubeSec either.
        Private = "private",
        /// The recording can be watched on KubeSec, and on YouTube by anyone who has the link.
        Unlisted = "unlisted",
    }
}

impl From<VideoAfterLesson> for VideoPrivacy {
    fn from(after: VideoAfterLesson) -> Self {
        match after {
            VideoAfterLesson::Private => Self::Private,
            VideoAfterLesson::Unlisted => Self::Unlisted,
        }
    }
}

platform::string_enum! {
    /// Where the last change of a video stands.
    pub enum VideoChangeState {
        /// Not made yet; the worker tries (again) at `nextAttemptAt`.
        Pending = "pending",
        /// Made, and read back from the provider.
        Done = "done",
        /// Given up after the last attempt; an administrator can try again.
        Failed = "failed",
    }
}

platform::string_enum! {
    /// Why a video's privacy could not be read or changed.
    pub enum VideoProblem {
        /// The provider did not answer.
        Unavailable = "unavailable",
        /// The provider refused (no channel connected, no permission, quota used up, …), or
        /// took the change and kept the old privacy.
        Refused = "refused",
        /// The connected channel has no such video: deleted, or it belongs to another channel.
        NotFound = "not_found",
    }
}

/// A step from one state to the next. Each one also has to happen at the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// Scheduled → live.
    Start,
    /// Live → ended.
    End,
    /// Scheduled → cancelled.
    Cancel,
}

impl Transition {
    /// The state that it starts in.
    pub fn source(self) -> LectureState {
        match self {
            Self::Start | Self::Cancel => LectureState::Scheduled,
            Self::End => LectureState::Live,
        }
    }

    /// The state it leads to.
    pub fn target(self) -> LectureState {
        match self {
            Self::Start => LectureState::Live,
            Self::End => LectureState::Ended,
            Self::Cancel => LectureState::Cancelled,
        }
    }

    /// Short name, used in the audit log.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
            Self::Cancel => "cancel",
        }
    }
}
