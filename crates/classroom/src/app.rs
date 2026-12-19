//! What other modules may ask the classroom module (implemented by [`crate::PgClassroom`]).

use uuid::Uuid;

use crate::domain::MemberRole;

/// A class the user belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRef {
    /// Class id.
    pub id: Uuid,
    /// Class name.
    pub name: String,
    /// The user's role in it.
    pub role: MemberRole,
}

/// Read access for other modules: live lessons check `access = class` with it, and
/// notifications find whom to tell.
#[async_trait::async_trait]
pub trait ClassroomQueries: Send + Sync + 'static {
    /// The user's role in a class that exists and is not archived; `None` otherwise.
    async fn role(&self, class: Uuid, user: Uuid) -> anyhow::Result<Option<MemberRole>>;
    /// The classes (not archived) that the user belongs to.
    async fn classes_of(&self, user: Uuid) -> anyhow::Result<Vec<ClassRef>>;
    /// Names of classes by id, archived ones included; unknown ids are left out.
    async fn class_names(&self, ids: &[Uuid]) -> anyhow::Result<Vec<(Uuid, String)>>;
    /// Students of a class.
    async fn students(&self, class: Uuid) -> anyhow::Result<Vec<Uuid>>;
}
