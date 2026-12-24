//! Storage of the teachers' public profiles (step 21).

use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::{PublicTeacher, TeacherBio, TeacherProfile, TeacherProfileDraft, TeacherProfiles};

const COLS: &str =
    "user_id, slug, public, hidden_by_admin, photo_media_id, bio_uz, bio_ru, bio_en, updated_at";

#[derive(sqlx::FromRow)]
struct Row {
    user_id: Uuid,
    slug: String,
    public: bool,
    hidden_by_admin: bool,
    photo_media_id: Option<Uuid>,
    bio_uz: String,
    bio_ru: String,
    bio_en: String,
    updated_at: OffsetDateTime,
}

impl From<Row> for TeacherProfile {
    fn from(r: Row) -> Self {
        Self {
            user_id: r.user_id,
            slug: r.slug,
            public: r.public,
            hidden_by_admin: r.hidden_by_admin,
            photo_media_id: r.photo_media_id,
            bio: TeacherBio {
                uz: r.bio_uz,
                ru: r.bio_ru,
                en: r.bio_en,
            },
            updated_at: r.updated_at,
        }
    }
}

/// [`TeacherProfiles`] over the accounts schema.
#[derive(Debug, Clone)]
pub struct PgTeacherProfiles {
    pool: PgPool,
}

impl PgTeacherProfiles {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl TeacherProfiles for PgTeacherProfiles {
    async fn own(&self, user: Uuid) -> anyhow::Result<Option<TeacherProfile>> {
        let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLS} FROM accounts.teacher_profiles WHERE user_id = $1"
        )))
        .bind(user)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(Into::into))
    }

    async fn save(
        &self,
        user: Uuid,
        draft: &TeacherProfileDraft,
    ) -> anyhow::Result<Option<TeacherProfile>> {
        let saved = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO accounts.teacher_profiles AS t
               (user_id, slug, public, photo_media_id, bio_uz, bio_ru, bio_en)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (user_id) DO UPDATE SET
               slug = EXCLUDED.slug, public = EXCLUDED.public,
               photo_media_id = EXCLUDED.photo_media_id, bio_uz = EXCLUDED.bio_uz,
               bio_ru = EXCLUDED.bio_ru, bio_en = EXCLUDED.bio_en, updated_at = now()
             RETURNING {COLS}"
        )))
        .bind(user)
        .bind(&draft.slug)
        .bind(draft.public)
        .bind(draft.photo_media_id)
        .bind(&draft.bio.uz)
        .bind(&draft.bio.ru)
        .bind(&draft.bio.en)
        .fetch_one(&self.pool)
        .await;
        match saved {
            Ok(row) => Ok(Some(row.into())),
            // The only unique rule besides the key is the slug.
            Err(e) if platform::input::violated_unique(&e).is_some() => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn public_by_slug(&self, slug: &str) -> anyhow::Result<Option<PublicTeacher>> {
        let row: Option<(Uuid, String, String, Option<Uuid>, String, String, String)> =
            sqlx::query_as(
                "SELECT t.user_id, t.slug, p.display_name, t.photo_media_id,
                        t.bio_uz, t.bio_ru, t.bio_en
                 FROM accounts.teacher_profiles t JOIN accounts.profiles p ON p.id = t.user_id
                 WHERE t.slug = $1 AND t.public AND NOT t.hidden_by_admin
                   AND 'teacher' = ANY(p.roles) AND p.blocked_at IS NULL",
            )
            .bind(slug)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(
            |(user_id, slug, name, photo_media_id, uz, ru, en)| PublicTeacher {
                user_id,
                slug,
                name,
                photo_media_id,
                bio: TeacherBio { uz, ru, en },
            },
        ))
    }

    async fn set_hidden(
        &self,
        conn: &mut PgConnection,
        user: Uuid,
        hidden: bool,
    ) -> anyhow::Result<bool> {
        Ok(sqlx::query(
            "UPDATE accounts.teacher_profiles SET hidden_by_admin = $2 WHERE user_id = $1",
        )
        .bind(user)
        .bind(hidden)
        .execute(conn)
        .await?
        .rows_affected()
            == 1)
    }
}
