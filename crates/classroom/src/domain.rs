//! Vocabulary of the classroom module.

platform::string_enum! {
    /// A member's role in a class. The owner is a teacher member too.
    pub enum MemberRole {
        /// Teaches: the owner or a co-teacher.
        Teacher = "teacher",
        /// Learns.
        Student = "student",
    }
}

platform::string_enum! {
    /// What an assignment points at.
    pub enum TargetKind {
        /// A whole course: done when every lesson of it is completed.
        Course = "course",
        /// One lesson of a course.
        Lesson = "lesson",
    }
}

platform::string_enum! {
    /// Where one student is with one assignment.
    pub enum AssignmentStatus {
        /// Completed on time, or there is no deadline.
        Done = "done",
        /// Completed after the deadline, and late work is allowed.
        Late = "late",
        /// Not completed; the deadline (if any) has not passed.
        Pending = "pending",
        /// Not completed by the deadline (or completed late when late work is not allowed).
        Overdue = "overdue",
    }
}

platform::string_enum! {
    /// What an item of the class feed is.
    pub enum FeedKind {
        /// A teacher's announcement.
        Announcement = "announcement",
        /// A system post about a new assignment.
        Assignment = "assignment",
    }
}
