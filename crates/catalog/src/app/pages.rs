//! Editable pages as other modules see them (step 20): what the admin module calls to edit a
//! page and to take an image, and the shapes both the admin and the public routes answer with.

use axum::body::Bytes;
use platform::error::ApiResult;
use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::pages::{ImageKind, PageBlock};

platform::string_enum! {
    /// State of a page revision.
    pub enum PageRevisionState {
        /// Being written; readers do not see it.
        Draft = "draft",
        /// What readers get.
        Published = "published",
        /// Was published; a later revision replaced it.
        Superseded = "superseded",
    }
}

platform::string_enum! {
    /// How far a page is in one language.
    pub enum PageLocaleState {
        /// Nothing written.
        Missing = "missing",
        /// A draft only: readers get the Uzbek page.
        Draft = "draft",
        /// Published.
        Published = "published",
    }
}

/// What an administrator writes of a page in one language.
#[derive(Debug, Clone, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageContent {
    /// Title (1 to 200 characters); also the page's `<title>`.
    pub title: String,
    /// Meta description (at most 300 characters).
    #[serde(default)]
    pub description: String,
    /// Blocks in order (at most 200). A field or block type that is not listed is refused (422
    /// with its JSON pointer); `mediaUrl` and `photoUrl` are ignored.
    #[schema(value_type = Vec<PageBlock>)]
    pub blocks: Vec<serde_json::Value>,
}

/// One saved state of a page in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageRevision {
    /// Id.
    pub id: Uuid,
    /// State.
    pub state: PageRevisionState,
    /// 1, 2, … in the order of publishing; `null` while a draft.
    pub number: Option<i32>,
    /// Title.
    pub title: String,
    /// Meta description.
    pub description: String,
    /// Blocks in order.
    pub blocks: Vec<PageBlock>,
    /// When it was first saved (RFC 3339).
    pub created_at: String,
    /// When it was last saved or published (RFC 3339).
    pub updated_at: String,
    /// When it was published (RFC 3339).
    pub published_at: Option<String>,
    /// The administrator who published it; `null` for a draft and for the first text of a page.
    pub published_by: Option<Uuid>,
}

/// A published or superseded revision in the history list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RevisionInfo {
    /// Id.
    pub id: Uuid,
    /// Number.
    pub number: i32,
    /// `published` or `superseded`.
    pub state: PageRevisionState,
    /// When it was published (RFC 3339).
    pub published_at: String,
    /// The administrator who published it; `null` for the first text of a page.
    pub published_by: Option<Uuid>,
}

/// A page in one language, in the admin list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageLocaleSummary {
    /// `published` when readers get this language, `draft` when only a draft exists.
    pub state: PageLocaleState,
    /// True when there is a draft (also next to a published revision).
    pub has_draft: bool,
    /// Number of the published revision.
    pub published_number: Option<i32>,
    /// When it was published (RFC 3339).
    pub published_at: Option<String>,
}

impl PageLocaleSummary {
    /// Nothing written in the language.
    pub const MISSING: Self = Self {
        state: PageLocaleState::Missing,
        has_draft: false,
        published_number: None,
        published_at: None,
    };
}

/// A page in every language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PageLocales {
    /// Uzbek.
    pub uz: PageLocaleSummary,
    /// Russian.
    pub ru: PageLocaleSummary,
    /// English.
    pub en: PageLocaleSummary,
}

/// A page in the admin list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageSummary {
    /// Slug, such as `about`.
    pub slug: String,
    /// Its state in each language.
    pub locales: PageLocales,
}

/// A page in one language, for the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageDetail {
    /// Slug.
    pub slug: String,
    /// Language.
    pub locale: Locale,
    /// The draft, if there is one.
    pub draft: Option<PageRevision>,
    /// What readers get, if anything is published.
    pub published: Option<PageRevision>,
    /// Published and superseded revisions, newest first.
    pub revisions: Vec<RevisionInfo>,
}

/// A page as readers get it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicPage {
    /// Slug.
    pub slug: String,
    /// Language of the texts: the request's (`Accept-Language`) when the page is published in
    /// it, else `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for. The whole page falls back,
    /// never one field.
    pub locale_fallback: bool,
    /// Title.
    pub title: String,
    /// Meta description.
    pub description: String,
    /// Blocks in order; images carry their address (`mediaUrl`, `photoUrl`).
    pub blocks: Vec<PageBlock>,
    /// When this text was published (RFC 3339).
    pub published_at: String,
}

/// An uploaded image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    /// Id: what `mediaId` and `photoMediaId` of a block take.
    pub id: Uuid,
    /// Where it is served: a path on the API's origin (`/api/v1/media/{id}`).
    pub url: String,
    /// Media type, decided from the file itself.
    pub content_type: ImageKind,
    /// Size in bytes.
    pub size_bytes: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

/// The bytes of an image file, as the body of a request or an answer.
#[derive(Debug, Clone, PartialEq, Eq, ToSchema)]
#[schema(value_type = String, format = Binary)]
pub struct ImageBytes(pub Bytes);

/// An image that is in object storage and not yet in the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImage {
    /// The id it gets.
    pub id: Uuid,
    /// Its type.
    pub kind: ImageKind,
    /// Size in bytes.
    pub size_bytes: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
    /// Key in object storage.
    pub object_key: String,
    /// SHA-256 of the bytes, hex.
    pub sha256: String,
}

/// Editing of pages (admin module). Changes run on the caller's transaction, like
/// [`ArticleEditor`](super::ArticleEditor), so that they commit with their audit entry.
#[async_trait::async_trait]
pub trait PageEditor: Send + Sync + 'static {
    /// Every page with its state in each language, by slug.
    async fn pages(&self) -> anyhow::Result<Vec<PageSummary>>;
    /// A page in one language; 404 when there is no such page.
    async fn page(&self, slug: &str, locale: Locale) -> ApiResult<PageDetail>;
    /// One revision of a page in one language (a draft too); 404 when it is not one.
    async fn revision(&self, slug: &str, locale: Locale, id: Uuid) -> ApiResult<PageRevision>;
    /// Checks `content` and saves it as the draft of the language, replacing the draft there
    /// was.
    async fn save_draft(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
        content: &PageContent,
        by: Uuid,
    ) -> ApiResult<PageRevision>;
    /// Deletes the draft and returns its id; 409 `no-draft` when there is none.
    async fn discard_draft(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
    ) -> ApiResult<Uuid>;
    /// Publishes the draft under the next number; the revision that was published becomes
    /// superseded. 409 `no-draft` without a draft, 422 for a draft without blocks. Call
    /// [`PageEditor::forget_published`] once the transaction is committed.
    async fn publish(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
        by: Uuid,
    ) -> ApiResult<PageRevision>;
    /// Copies a published or superseded revision into the draft and returns the draft together
    /// with the number of the revision it came from.
    async fn restore(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
        id: Uuid,
        by: Uuid,
    ) -> ApiResult<(PageRevision, i32)>;
    /// Drops the cached public answers of the page in every language (D-229).
    async fn forget_published(&self, slug: &str);
    /// Checks an upload (type by its first bytes, size, pixels) and puts it into object storage.
    /// `declared` is the request's `Content-Type`. 503 `storage-off` without storage.
    async fn store_image(&self, declared: Option<&str>, bytes: Bytes) -> ApiResult<StoredImage>;
    /// Records a stored image.
    async fn record_image(
        &self,
        conn: &mut PgConnection,
        image: &StoredImage,
        by: Uuid,
    ) -> ApiResult<Media>;
    /// Removes a stored image that was not recorded after all.
    async fn drop_image(&self, image: &StoredImage);
    /// Whether an uploaded image has this id (the photo of a teacher's profile, step 21).
    async fn image_exists(&self, id: Uuid) -> anyhow::Result<bool>;
}
