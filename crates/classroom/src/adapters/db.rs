//! Storage of the classroom module.

use sqlx::PgPool;
use uuid::Uuid;

use crate::app::{ClassRef, ClassroomQueries};
use crate::domain::MemberRole;

/// The classroom schema.
#[derive(Debug, Clone)]
pub struct PgClassroom {
    #[allow(dead_code)]
    pool: PgPool,
}

impl PgClassroom {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Step 12 contract: answers "no class" until the module is built, so `access = class` lets
// nobody in.
#[async_trait::async_trait]
impl ClassroomQueries for PgClassroom {
    async fn role(&self, _class: Uuid, _user: Uuid) -> anyhow::Result<Option<MemberRole>> {
        Ok(None)
    }

    async fn classes_of(&self, _user: Uuid) -> anyhow::Result<Vec<ClassRef>> {
        Ok(Vec::new())
    }

    async fn class_names(&self, _ids: &[Uuid]) -> anyhow::Result<Vec<(Uuid, String)>> {
        Ok(Vec::new())
    }

    async fn students(&self, _class: Uuid) -> anyhow::Result<Vec<Uuid>> {
        Ok(Vec::new())
    }
}
