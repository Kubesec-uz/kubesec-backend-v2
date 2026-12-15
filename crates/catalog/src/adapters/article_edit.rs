//! Article editing (admin module).

use platform::error::{ApiError, ApiResult};
use platform::input::{optional_text, text, violated_unique};
use serde_json::json;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::db::PgCatalog;
use super::edit::{clean_slug, slug_or_from};
use crate::app::{ArticleDraft, ArticleEditor, ArticlePatch};
use crate::domain::{ArticleBlock, ArticleStatus, read_minutes, word_count};

fn check_blocks(blocks: &[ArticleBlock]) -> ApiResult<()> {
    if blocks.len() > 500 {
        return Err(ApiError::field(
            "blocks",
            "length",
            "must have at most 500 items",
        ));
    }
    for (i, block) in blocks.iter().enumerate() {
        let (value, max) = match block {
            ArticleBlock::H2 { text } => (text, 200),
            ArticleBlock::P { text } => (text, 10_000),
            ArticleBlock::Code { text } => (text, 20_000),
        };
        text(&format!("blocks[{i}].text"), value, max)?;
    }
    Ok(())
}

fn article_error(error: sqlx::Error) -> ApiError {
    match violated_unique(&error) {
        Some("articles_slug_key") => ApiError::Conflict("another article has this slug".to_owned()),
        _ => error.into(),
    }
}

/// The publication time that follows from a change of status.
fn publication(
    patch: &ArticlePatch,
    old: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> ApiResult<Option<OffsetDateTime>> {
    let seen = old.filter(|at| *at <= now);
    match (patch.status, patch.published_at) {
        (Some(ArticleStatus::Scheduled), Some(at)) if at > now => Ok(Some(at)),
        (Some(ArticleStatus::Scheduled), _) => Err(ApiError::field(
            "publishedAt",
            "future",
            "a scheduled article needs a time in the future",
        )),
        (_, Some(_)) => Err(ApiError::field(
            "publishedAt",
            "unexpected",
            "can only be set together with the status scheduled",
        )),
        // An article that was visible before keeps its date.
        (Some(ArticleStatus::Published), None) => Ok(Some(seen.unwrap_or(now))),
        (Some(ArticleStatus::Draft), None) => Ok(seen),
        (None, None) => Ok(old),
    }
}

#[async_trait::async_trait]
impl ArticleEditor for PgCatalog {
    async fn create_article(&self, conn: &mut PgConnection, new: &ArticleDraft) -> ApiResult<Uuid> {
        let title = text("title", &new.title, 200)?;
        check_blocks(&new.blocks)?;
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.articles
               (id, slug, tag, title, excerpt, author_name, read_minutes, blocks)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            id,
            slug_or_from(new.slug.as_deref(), &title)?,
            new.tag.as_str(),
            title,
            optional_text("excerpt", &new.excerpt, 500)?,
            text("authorName", &new.author_name, 100)?,
            read_minutes(word_count(&new.blocks)),
            json!(new.blocks)
        )
        .execute(conn)
        .await
        .map_err(article_error)?;
        Ok(id)
    }

    async fn update_article(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &ArticlePatch,
    ) -> ApiResult<()> {
        let old = sqlx::query!(
            r#"
            SELECT published_at, status <> 'draft' AS "public!", blocks = '[]'::jsonb AS "empty!"
            FROM catalog.articles WHERE id = $1 FOR UPDATE
            "#,
            id
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found("article"))?;
        let now = OffsetDateTime::now_utc();
        let slug = patch.slug.as_deref().map(clean_slug).transpose()?;
        if slug.is_some() && old.published_at.is_some_and(|at| at <= now) {
            return Err(ApiError::Conflict(
                "the slug is in the address of an article readers have seen; it cannot change"
                    .to_owned(),
            ));
        }
        if let Some(blocks) = &patch.blocks {
            check_blocks(blocks)?;
        }
        let public = patch
            .status
            .map_or(old.public, |status| status != ArticleStatus::Draft);
        let empty = patch.blocks.as_ref().map_or(old.empty, Vec::is_empty);
        if public && empty {
            return Err(ApiError::Unprocessable(
                "an article without text cannot be published".to_owned(),
            ));
        }
        let cleaned = |field: &str, value: &Option<String>, max| {
            value.as_ref().map(|v| text(field, v, max)).transpose()
        };
        sqlx::query!(
            "UPDATE catalog.articles SET
               title = coalesce($2, title),
               tag = coalesce($3, tag),
               author_name = coalesce($4, author_name),
               slug = coalesce($5, slug),
               excerpt = coalesce($6, excerpt),
               blocks = coalesce($7, blocks),
               read_minutes = coalesce($8, read_minutes),
               status = coalesce($9, status),
               published_at = $10,
               updated_at = now()
             WHERE id = $1",
            id,
            cleaned("title", &patch.title, 200)?,
            patch.tag.map(|t| t.as_str()),
            cleaned("authorName", &patch.author_name, 100)?,
            slug,
            patch
                .excerpt
                .as_ref()
                .map(|e| optional_text("excerpt", e, 500))
                .transpose()?,
            patch.blocks.as_ref().map(|b| json!(b)),
            patch.blocks.as_ref().map(|b| read_minutes(word_count(b))),
            patch.status.map(|s| s.as_str()),
            publication(patch, old.published_at, now)?
        )
        .execute(conn)
        .await
        .map_err(article_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use time::Duration;

    use super::*;

    #[test]
    fn publication_times() {
        let now = OffsetDateTime::now_utc();
        let (past, future) = (now - Duration::days(1), now + Duration::days(1));
        let patch = |status, published_at| ArticlePatch {
            status,
            published_at,
            ..ArticlePatch::default()
        };
        let time = |status, at, old| publication(&patch(status, at), old, now).ok();
        use ArticleStatus::{Draft, Published, Scheduled};
        assert_eq!(time(Some(Published), None, None), Some(Some(now)));
        assert_eq!(
            time(Some(Published), None, Some(past)),
            Some(Some(past)),
            "kept"
        );
        assert_eq!(
            time(Some(Published), None, Some(future)),
            Some(Some(now)),
            "early"
        );
        assert_eq!(
            time(Some(Scheduled), Some(future), None),
            Some(Some(future))
        );
        assert_eq!(time(Some(Scheduled), Some(past), None), None);
        assert_eq!(time(Some(Scheduled), None, None), None);
        assert_eq!(
            time(Some(Draft), None, Some(future)),
            Some(None),
            "unscheduled"
        );
        assert_eq!(time(Some(Draft), None, Some(past)), Some(Some(past)));
        assert_eq!(time(None, Some(future), None), None, "only with scheduled");
        assert_eq!(time(None, None, Some(past)), Some(Some(past)));
    }
}
