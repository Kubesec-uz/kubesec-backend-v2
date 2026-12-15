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
        /// Finished.
        Ended = "ended",
        /// Called off before it started.
        Cancelled = "cancelled",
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
