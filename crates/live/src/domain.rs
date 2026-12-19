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
