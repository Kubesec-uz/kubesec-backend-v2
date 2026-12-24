//! The docs (step 21, D-243 and D-246): the tree of sections and pages, the addresses of the
//! published pages in each language with their history, what readers get, and the search.

use std::collections::HashMap;
use std::sync::LazyLock;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiPath, ApiQuery};
use platform::i18n::{Locale, RequestLocale};
use platform::input::text;
use platform::time_fmt::rfc3339;
use platform::vocab::decode;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::content::{Content, locale_states};
use super::edit::clean_slug;
use super::http::{DocItem, DocLink};
use crate::app::content::{
    AdminDocNode, ContentLocales, ContentMeta, DocNodeKind, DocNodePatch, NewDocNode, OwnerKind,
    SectionName, SectionNames,
};
use crate::blocks::{PageBlock, TITLE_MAX, legacy_blocks};
use crate::domain::DocBlock;
use crate::texts;

/// Levels the docs tree may have.
pub const DOC_LEVELS_MAX: usize = 4;
/// Searches one address may make in [`SEARCH_WINDOW_SECS`].
pub const SEARCHES_PER_WINDOW: i64 = 30;
/// Window of the search limit, in seconds.
pub const SEARCH_WINDOW_SECS: u64 = 60;
/// Shortest and longest search text, in characters.
pub const SEARCH_CHARS: std::ops::RangeInclusive<usize> = 2..=100;
/// Most search results.
pub const SEARCH_LIMIT_MAX: i64 = 30;

const LOCALES: [Locale; 3] = [Locale::Uz, Locale::Ru, Locale::En];

/// Counts one more in a fixed window that starts with its first entry; returns the count.
const COUNT_SCRIPT: &str = r"
local n = redis.call('INCR', KEYS[1])
if n == 1 then redis.call('EXPIRE', KEYS[1], tonumber(ARGV[1])) end
return n
";

static COUNT: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(COUNT_SCRIPT));

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub id: Uuid,
    pub parent: Option<Uuid>,
    pub kind: DocNodeKind,
    pub position: i32,
    pub comment_key: String,
}

#[derive(Debug, Clone)]
struct PageText {
    title: String,
    label: Option<String>,
    slug: Option<String>,
}

/// The whole docs tree with the names of its sections and the titles and slugs of its pages.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    /// In reading order of siblings (position, id).
    nodes: Vec<Node>,
    index: HashMap<Uuid, usize>,
    names: HashMap<(Uuid, Locale), SectionName>,
    published: HashMap<(Uuid, Locale), PageText>,
    working: HashMap<(Uuid, Locale), Option<String>>,
}

impl Tree {
    pub(crate) async fn load(conn: &mut PgConnection) -> anyhow::Result<Self> {
        let mut tree = Self::default();
        let nodes = sqlx::query!(
            "SELECT id, parent_id, kind, position, comment_key FROM catalog.doc_nodes
             ORDER BY position, id"
        )
        .fetch_all(&mut *conn)
        .await?;
        for row in nodes {
            tree.index.insert(row.id, tree.nodes.len());
            tree.nodes.push(Node {
                id: row.id,
                parent: row.parent_id,
                kind: decode(&row.kind)?,
                position: row.position,
                comment_key: row.comment_key,
            });
        }
        let names =
            sqlx::query!("SELECT node_id, locale, title, slug FROM catalog.doc_section_names")
                .fetch_all(&mut *conn)
                .await?;
        for row in names {
            tree.names.insert(
                (row.node_id, decode(&row.locale)?),
                SectionName {
                    title: row.title,
                    slug: row.slug,
                },
            );
        }
        let texts = sqlx::query!(
            "SELECT owner_id, locale, state, title, slug, meta FROM catalog.content_revisions
             WHERE owner_kind = 'doc' AND state <> 'superseded'"
        )
        .fetch_all(&mut *conn)
        .await?;
        for row in texts {
            let key = (row.owner_id, decode::<Locale>(&row.locale)?);
            if row.state == "published" {
                let meta: ContentMeta = serde_json::from_value(row.meta)?;
                tree.published.insert(
                    key,
                    PageText {
                        title: row.title,
                        label: meta.label,
                        slug: row.slug,
                    },
                );
            } else {
                tree.working.insert(key, row.slug);
            }
        }
        Ok(tree)
    }

    pub(crate) fn node(&self, id: Uuid) -> Option<&Node> {
        self.index.get(&id).map(|i| &self.nodes[*i])
    }

    pub(crate) fn parent(&self, id: Uuid) -> Option<Uuid> {
        self.node(id).and_then(|node| node.parent)
    }

    fn children(&self, parent: Option<Uuid>) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |node| node.parent == parent)
    }

    /// 1 for a top-level node.
    fn level(&self, id: Uuid) -> usize {
        let mut level = 1;
        let mut at = self.parent(id);
        while let Some(parent) = at {
            level += 1;
            at = self.parent(parent);
        }
        level
    }

    /// 1 for a node without children.
    fn height(&self, id: Uuid) -> usize {
        1 + self
            .children(Some(id))
            .map(|child| self.height(child.id))
            .max()
            .unwrap_or(0)
    }

    fn name(&self, id: Uuid, locale: Locale) -> Option<&SectionName> {
        self.names
            .get(&(id, locale))
            .or_else(|| self.names.get(&(id, Locale::Uz)))
    }

    /// True when readers get the page: its Uzbek text is published.
    fn visible(&self, id: Uuid) -> bool {
        self.published.contains_key(&(id, Locale::Uz))
    }

    /// The text readers of `locale` get, and its language.
    fn text(&self, id: Uuid, locale: Locale) -> Option<(&PageText, Locale)> {
        let source = self.published.get(&(id, Locale::Uz))?;
        Some(match self.published.get(&(id, locale)) {
            Some(text) => (text, locale),
            None => (source, Locale::Uz),
        })
    }

    /// The slug of a page in a language: its published text's there, else the Uzbek one; with
    /// `working`, a page with nothing published answers its Uzbek draft's.
    pub(crate) fn page_slug(&self, id: Uuid, locale: Locale, working: bool) -> Option<String> {
        let published = |locale| {
            self.published
                .get(&(id, locale))
                .and_then(|text| text.slug.clone())
        };
        published(locale)
            .or_else(|| published(Locale::Uz))
            .or_else(|| {
                working
                    .then(|| self.working.get(&(id, Locale::Uz)).cloned().flatten())
                    .flatten()
            })
    }

    /// The slugs of a section from the root, in a language; `None` while a section on the way
    /// has no name.
    pub(crate) fn section_path(&self, id: Uuid, locale: Locale) -> Option<String> {
        let mut slugs = Vec::new();
        let mut at = Some(id);
        while let Some(section) = at {
            slugs.push(self.name(section, locale)?.slug.clone());
            at = self.parent(section);
        }
        slugs.reverse();
        Some(slugs.join("/"))
    }

    /// The address of a published page in a language.
    fn page_path(&self, id: Uuid, locale: Locale) -> Option<String> {
        if !self.visible(id) {
            return None;
        }
        let slug = self.page_slug(id, locale, false)?;
        match self.parent(id) {
            Some(parent) => Some(format!("{}/{slug}", self.section_path(parent, locale)?)),
            None => Some(slug),
        }
    }

    /// The section with these Uzbek slugs from the root.
    pub(crate) fn section_at(&self, slugs: &[String]) -> Option<Uuid> {
        let mut parent = None;
        for slug in slugs {
            parent = Some(
                self.children(parent)
                    .find(|node| {
                        node.kind == DocNodeKind::Section
                            && self
                                .names
                                .get(&(node.id, Locale::Uz))
                                .is_some_and(|name| &name.slug == slug)
                    })?
                    .id,
            );
        }
        parent
    }

    /// The page of a section (or of the top level) with this Uzbek slug, published or not.
    pub(crate) fn page_in(&self, parent: Option<Uuid>, slug: &str) -> Option<Uuid> {
        self.children(parent)
            .find(|node| {
                node.kind == DocNodeKind::Page
                    && (self.page_slug(node.id, Locale::Uz, true).as_deref() == Some(slug)
                        || self
                            .working
                            .get(&(node.id, Locale::Uz))
                            .cloned()
                            .flatten()
                            .as_deref()
                            == Some(slug))
            })
            .map(|node| node.id)
    }

    /// The published pages in reading order.
    fn reading_order(&self) -> Vec<Uuid> {
        fn walk(tree: &Tree, parent: Option<Uuid>, out: &mut Vec<Uuid>) {
            for node in tree.children(parent) {
                match node.kind {
                    DocNodeKind::Page if tree.visible(node.id) => out.push(node.id),
                    DocNodeKind::Page => {}
                    DocNodeKind::Section => walk(tree, Some(node.id), out),
                }
            }
        }
        let mut out = Vec::new();
        walk(self, None, &mut out);
        out
    }

    /// The slugs a sibling may not take in a language: what `id` answers to there.
    fn slugs_of(&self, id: Uuid, locale: Locale) -> Vec<String> {
        let mut slugs = Vec::new();
        if let Some(name) = self.name(id, locale) {
            slugs.push(name.slug.clone());
        }
        slugs.extend(self.page_slug(id, locale, true));
        slugs.extend(self.working.get(&(id, locale)).cloned().flatten());
        slugs
    }

    fn clashes(&self, id: Uuid, parent: Option<Uuid>, locale: Locale, slug: &str) -> bool {
        self.children(parent)
            .filter(|sibling| sibling.id != id)
            .any(|sibling| self.slugs_of(sibling.id, locale).iter().any(|s| s == slug))
    }
}

fn slug_taken() -> ApiError {
    ApiError::Conflict(texts::doc_slug_taken()).with_code("slug-taken")
}

/// One change of the tree at a time.
pub(crate) async fn lock_tree(conn: &mut PgConnection) -> ApiResult<()> {
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtext('catalog.doc_nodes'))")
        .fetch_one(conn)
        .await?;
    Ok(())
}

/// 409 `slug-taken` when another node of the same section answers to `slug` in `locale`.
pub(crate) async fn check_sibling_slug(
    conn: &mut PgConnection,
    id: Uuid,
    parent: Option<Uuid>,
    locale: Locale,
    slug: &str,
) -> ApiResult<()> {
    let tree = Tree::load(conn).await?;
    if tree.clashes(id, parent, locale, slug) {
        return Err(slug_taken());
    }
    Ok(())
}

/// Brings `doc_paths` in line with the tree: every published page gets its address in each
/// language as the current one; the address it had stays as a redirect. 409 `path-taken` when
/// the address is, or once was, another page's; 422 when a section on the way has no name.
pub(crate) async fn refresh_paths(conn: &mut PgConnection) -> ApiResult<()> {
    let tree = Tree::load(conn).await?;
    let known = sqlx::query!("SELECT locale, path, node_id, current FROM catalog.doc_paths")
        .fetch_all(&mut *conn)
        .await?;
    let mut owner: HashMap<(String, String), (Uuid, bool)> = HashMap::new();
    for row in known {
        owner.insert((row.locale, row.path), (row.node_id, row.current));
    }
    for id in tree.reading_order() {
        for locale in LOCALES {
            let Some(path) = tree.page_path(id, locale) else {
                return Err(ApiError::Unprocessable(texts::doc_section_unnamed()));
            };
            match owner.get(&(locale.as_str().to_owned(), path.clone())) {
                Some((node, true)) if *node == id => continue,
                Some((node, _)) if *node != id => {
                    return Err(
                        ApiError::Conflict(texts::doc_path_taken(&path)).with_code("path-taken")
                    );
                }
                _ => {}
            }
            sqlx::query!(
                "UPDATE catalog.doc_paths SET current = false
                 WHERE node_id = $1 AND locale = $2 AND current",
                id,
                locale.as_str()
            )
            .execute(&mut *conn)
            .await?;
            sqlx::query!(
                "INSERT INTO catalog.doc_paths (locale, path, node_id, current)
                 VALUES ($1, $2, $3, true)
                 ON CONFLICT (locale, path) DO UPDATE SET current = true",
                locale.as_str(),
                path,
                id
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

async fn renumber(conn: &mut PgConnection, parent: Option<Uuid>, order: &[Uuid]) -> ApiResult<()> {
    sqlx::query!(
        "UPDATE catalog.doc_nodes n SET parent_id = $1, position = o.n - 1
         FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, n) WHERE n.id = o.id",
        parent,
        order
    )
    .execute(conn)
    .await?;
    Ok(())
}

fn section_of(tree: &Tree, parent: Option<Uuid>) -> ApiResult<()> {
    let Some(parent) = parent else {
        return Ok(());
    };
    match tree.node(parent) {
        None => Err(ApiError::not_found(texts::doc_node_not_found())),
        Some(node) if node.kind != DocNodeKind::Section => {
            Err(ApiError::Unprocessable(texts::doc_parent_not_section()))
        }
        Some(_) => Ok(()),
    }
}

pub(crate) async fn create_node(conn: &mut PgConnection, new: &NewDocNode) -> ApiResult<Uuid> {
    lock_tree(conn).await?;
    let tree = Tree::load(conn).await?;
    section_of(&tree, new.parent_id)?;
    let level = new.parent_id.map_or(1, |parent| tree.level(parent) + 1);
    if level > DOC_LEVELS_MAX {
        return Err(ApiError::Unprocessable(texts::doc_too_deep(DOC_LEVELS_MAX)));
    }
    let id = Uuid::now_v7();
    let position = tree.children(new.parent_id).count();
    sqlx::query!(
        "INSERT INTO catalog.doc_nodes (id, parent_id, kind, position, comment_key)
         VALUES ($1, $2, $3, $4, $5)",
        id,
        new.parent_id,
        new.kind.as_str(),
        i32::try_from(position).unwrap_or(i32::MAX),
        id.to_string()
    )
    .execute(conn)
    .await?;
    Ok(id)
}

pub(crate) async fn move_node(
    conn: &mut PgConnection,
    id: Uuid,
    patch: &DocNodePatch,
) -> ApiResult<()> {
    lock_tree(conn).await?;
    let tree = Tree::load(conn).await?;
    let node = tree
        .node(id)
        .ok_or_else(|| ApiError::not_found(texts::doc_node_not_found()))?;
    let parent = patch.parent_id.unwrap_or(node.parent);
    if parent != node.parent {
        section_of(&tree, parent)?;
        let mut at = parent;
        while let Some(above) = at {
            if above == id {
                return Err(ApiError::Unprocessable(texts::doc_move_into_itself()));
            }
            at = tree.parent(above);
        }
        let level = parent.map_or(0, |parent| tree.level(parent));
        if level + tree.height(id) > DOC_LEVELS_MAX {
            return Err(ApiError::Unprocessable(texts::doc_too_deep(DOC_LEVELS_MAX)));
        }
        for locale in LOCALES {
            for slug in tree.slugs_of(id, locale) {
                if tree.clashes(id, parent, locale, &slug) {
                    return Err(slug_taken());
                }
            }
        }
        let left: Vec<Uuid> = tree
            .children(node.parent)
            .filter(|sibling| sibling.id != id)
            .map(|sibling| sibling.id)
            .collect();
        renumber(conn, node.parent, &left).await?;
    }
    let mut order: Vec<Uuid> = tree
        .children(parent)
        .filter(|sibling| sibling.id != id)
        .map(|sibling| sibling.id)
        .collect();
    let wanted = match patch.position {
        Some(position) => usize::try_from(position).unwrap_or(0),
        None if parent == node.parent => usize::try_from(node.position).unwrap_or(0),
        None => order.len(),
    };
    order.insert(wanted.min(order.len()), id);
    renumber(conn, parent, &order).await?;
    refresh_paths(conn).await
}

pub(crate) async fn name_section(
    conn: &mut PgConnection,
    id: Uuid,
    locale: Locale,
    name: &SectionName,
) -> ApiResult<()> {
    let title = text("title", &name.title, TITLE_MAX)?;
    let slug = clean_slug(&name.slug)?;
    lock_tree(conn).await?;
    let tree = Tree::load(conn).await?;
    let node = tree
        .node(id)
        .ok_or_else(|| ApiError::not_found(texts::doc_node_not_found()))?;
    if node.kind != DocNodeKind::Section {
        return Err(ApiError::Unprocessable(texts::doc_wrong_kind()));
    }
    if locale != Locale::Uz && !tree.names.contains_key(&(id, Locale::Uz)) {
        return Err(ApiError::Unprocessable(texts::doc_section_unnamed()));
    }
    if tree.clashes(id, node.parent, locale, &slug) {
        return Err(slug_taken());
    }
    sqlx::query!(
        "INSERT INTO catalog.doc_section_names (node_id, locale, title, slug)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (node_id, locale) DO UPDATE SET title = EXCLUDED.title, slug = EXCLUDED.slug",
        id,
        locale.as_str(),
        title,
        slug
    )
    .execute(&mut *conn)
    .await?;
    refresh_paths(conn).await
}

pub(crate) async fn delete_node(conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
    lock_tree(conn).await?;
    let tree = Tree::load(conn).await?;
    let node = tree
        .node(id)
        .ok_or_else(|| ApiError::not_found(texts::doc_node_not_found()))?;
    if tree.children(Some(id)).next().is_some() {
        return Err(ApiError::Conflict(texts::doc_node_not_empty()).with_code("not-empty"));
    }
    let published = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM catalog.content_revisions
                          WHERE owner_kind = 'doc' AND owner_id = $1
                            AND state IN ('published', 'superseded')) AS "found!""#,
        id
    )
    .fetch_one(&mut *conn)
    .await?;
    if published {
        return Err(ApiError::Conflict(texts::doc_node_published()).with_code("published"));
    }
    sqlx::query!("DELETE FROM catalog.doc_nodes WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    let left: Vec<Uuid> = tree
        .children(node.parent)
        .filter(|sibling| sibling.id != id)
        .map(|sibling| sibling.id)
        .collect();
    renumber(conn, node.parent, &left).await
}

pub(crate) async fn admin_tree(pool: &PgPool) -> anyhow::Result<Vec<AdminDocNode>> {
    fn build(
        tree: &Tree,
        parent: Option<Uuid>,
        states: &mut HashMap<Uuid, ContentLocales>,
    ) -> Vec<AdminDocNode> {
        tree.children(parent)
            .map(|node| {
                let page = node.kind == DocNodeKind::Page;
                let name = |locale| tree.names.get(&(node.id, locale)).cloned();
                AdminDocNode {
                    id: node.id,
                    kind: node.kind,
                    position: node.position,
                    comment_key: node.comment_key.clone(),
                    names: (!page).then(|| SectionNames {
                        uz: name(Locale::Uz),
                        ru: name(Locale::Ru),
                        en: name(Locale::En),
                    }),
                    locales: page
                        .then(|| states.remove(&node.id).unwrap_or(ContentLocales::MISSING)),
                    path: tree.page_path(node.id, Locale::Uz),
                    children: build(tree, Some(node.id), states),
                }
            })
            .collect()
    }
    let tree = Tree::load(&mut *pool.acquire().await?).await?;
    let pages: Vec<Uuid> = tree
        .nodes
        .iter()
        .filter(|node| node.kind == DocNodeKind::Page)
        .map(|node| node.id)
        .collect();
    let mut states = locale_states(pool, OwnerKind::Doc, &pages).await?;
    Ok(build(&tree, None, &mut states))
}

/// A section or published page of the docs, for readers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocTreeNode {
    /// Id.
    pub id: Uuid,
    /// Section or page.
    pub kind: DocNodeKind,
    /// Title in the asked language, else Uzbek.
    pub title: String,
    /// Name in the navigation: a page's short name when it has one, else the title.
    pub label: String,
    /// Slug in the asked language, else Uzbek.
    pub slug: String,
    /// Pages: the address (`GET /api/v1/docs/page?path=`).
    pub path: Option<String>,
    /// Sections: what is in them, in order. Sections without a published page are left out.
    #[schema(no_recursion)]
    pub children: Vec<DocTreeNode>,
    /// Sections: their own pages, as the flat list of step 19 (`slug`, `label`).
    pub items: Vec<DocItem>,
}

fn reader_tree(tree: &Tree, parent: Option<Uuid>, locale: Locale) -> Vec<DocTreeNode> {
    let mut out = Vec::new();
    for node in tree.children(parent) {
        match node.kind {
            DocNodeKind::Page => {
                let (Some((text, _)), Some(path)) =
                    (tree.text(node.id, locale), tree.page_path(node.id, locale))
                else {
                    continue;
                };
                out.push(DocTreeNode {
                    id: node.id,
                    kind: node.kind,
                    title: text.title.clone(),
                    label: text.label.clone().unwrap_or_else(|| text.title.clone()),
                    slug: path.rsplit('/').next().unwrap_or_default().to_owned(),
                    path: Some(path),
                    children: Vec::new(),
                    items: Vec::new(),
                });
            }
            DocNodeKind::Section => {
                let children = reader_tree(tree, Some(node.id), locale);
                let Some(name) = tree.name(node.id, locale) else {
                    continue;
                };
                if children.is_empty() {
                    continue;
                }
                out.push(DocTreeNode {
                    id: node.id,
                    kind: node.kind,
                    title: name.title.clone(),
                    label: name.title.clone(),
                    slug: name.slug.clone(),
                    path: None,
                    items: children
                        .iter()
                        .filter(|child| child.kind == DocNodeKind::Page)
                        .map(|child| DocItem {
                            slug: child.slug.clone(),
                            label: child.label.clone(),
                        })
                        .collect(),
                    children,
                });
            }
        }
    }
    out
}

/// A neighbouring docs page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DocNeighbour {
    /// Its address in the asked language.
    pub path: String,
    /// Its title.
    pub title: String,
    /// Its name in the navigation: the short name when it has one, else the title.
    pub label: String,
}

/// The address of a page in each language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DocAlternates {
    /// Uzbek.
    pub uz: String,
    /// Russian.
    pub ru: String,
    /// English.
    pub en: String,
}

/// A published docs page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocPageView {
    /// Id of the page.
    pub id: Uuid,
    /// The address that was asked for.
    pub path: String,
    /// The page's current address in the asked language.
    pub canonical_path: String,
    /// Set when `path` is an old address, or another language's: where the page is now.
    pub redirect_to: Option<String>,
    /// Language of the texts.
    pub locale: Locale,
    /// True when it is not the language asked for.
    pub locale_fallback: bool,
    /// Title.
    pub title: String,
    /// Summary.
    pub summary: String,
    /// Blocks in order.
    pub blocks: Vec<PageBlock>,
    /// When this revision was published (RFC 3339).
    pub updated_at: String,
    /// What the page's comments hang on: target `doc:{commentKey}`.
    pub comment_key: String,
    /// The page before it in reading order.
    pub previous: Option<DocNeighbour>,
    /// The page after it.
    pub next: Option<DocNeighbour>,
    /// Its address in each language.
    pub alternates: DocAlternates,
}

/// A docs page as step 19 answered it, with the page of step 21 in `page`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DocPage {
    /// Group slug.
    pub group: String,
    /// Page slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Lead paragraph (the summary).
    pub lead: String,
    /// Content as the blocks of step 19 (`h2`, `p`, `code`, `callout`); what they cannot say is
    /// left out. `page.blocks` has everything.
    pub blocks: Vec<DocBlock>,
    /// Previous page in reading order, when it is a page of a top-level section.
    pub prev: Option<DocLink>,
    /// Next page in reading order.
    pub next: Option<DocLink>,
    /// The page as `GET /api/v1/docs/page` answers it.
    pub page: DocPageView,
}

/// A published revision of a docs page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocHistoryEntry {
    /// Number.
    pub number: i32,
    /// When it was published (RFC 3339).
    pub published_at: String,
}

/// A page the search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DocSearchHit {
    /// Address in the asked language.
    pub path: String,
    /// Title.
    pub title: String,
    /// Title of the section the page is in; empty for a top-level page.
    pub section: String,
    /// A piece of the page's text around the words (plain text).
    pub excerpt: String,
    /// Language of the title and excerpt.
    pub locale: Locale,
}

/// The address of a docs page.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PathQuery {
    /// Slugs from the root joined by `/`, such as `xavfsizlik/network-policy`.
    pub path: String,
}

/// A docs search.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Words to find (2 to 100 characters); the last one also matches as a prefix.
    pub q: String,
    /// Most results (1 to 30; 10 when absent).
    pub limit: Option<i64>,
}

fn page_not_found() -> ApiError {
    ApiError::not_found(texts::docs_page_not_found())
}

impl Content {
    /// The page an address leads to, for a reader of `locale`: in that language first, then in
    /// the others (a link kept from another language).
    async fn page_at(&self, path: &str, locale: Locale) -> ApiResult<Uuid> {
        let path = path.trim().trim_matches('/');
        if path.is_empty() || path.len() > 500 {
            return Err(page_not_found());
        }
        sqlx::query_scalar!(
            "SELECT node_id FROM catalog.doc_paths WHERE path = $1
             ORDER BY (locale = $2) DESC, (locale = 'uz') DESC, current DESC LIMIT 1",
            path,
            locale.as_str()
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(page_not_found)
    }

    async fn page_view(&self, asked: &str, locale: Locale) -> ApiResult<DocPageView> {
        let id = self.page_at(asked, locale).await?;
        let tree = Tree::load(&mut *self.pool.acquire().await?).await?;
        let (Some(node), Some((_, found))) = (tree.node(id), tree.text(id, locale)) else {
            return Err(page_not_found());
        };
        let path_in = |locale| tree.page_path(id, locale).ok_or_else(page_not_found);
        let canonical = path_in(locale)?;
        let row = sqlx::query!(
            r#"SELECT title, summary, blocks, published_at AS "published_at!"
               FROM catalog.content_revisions
               WHERE owner_kind = 'doc' AND owner_id = $1 AND locale = $2 AND state = 'published'"#,
            id,
            found.as_str()
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(page_not_found)?;
        let blocks: Vec<PageBlock> =
            serde_json::from_value(row.blocks).map_err(anyhow::Error::from)?;
        let blocks = self.for_readers(blocks, None, found).await?;
        let order = tree.reading_order();
        let neighbour = |at: Option<usize>| {
            let id = *order.get(at?)?;
            let text = tree.text(id, locale)?.0;
            Some(DocNeighbour {
                path: tree.page_path(id, locale)?,
                title: text.title.clone(),
                label: text.label.clone().unwrap_or_else(|| text.title.clone()),
            })
        };
        let at = order.iter().position(|page| *page == id);
        let asked = asked.trim().trim_matches('/').to_owned();
        Ok(DocPageView {
            id,
            redirect_to: (asked != canonical).then(|| canonical.clone()),
            path: asked,
            locale: found,
            locale_fallback: found != locale,
            title: row.title,
            summary: row.summary,
            blocks,
            updated_at: rfc3339(row.published_at),
            comment_key: node.comment_key.clone(),
            previous: neighbour(at.and_then(|at| at.checked_sub(1))),
            next: neighbour(at.map(|at| at + 1)),
            alternates: DocAlternates {
                uz: path_in(Locale::Uz)?,
                ru: path_in(Locale::Ru)?,
                en: path_in(Locale::En)?,
            },
            canonical_path: canonical,
        })
    }

    /// Counts a search of `address`; 429 past the limit.
    async fn count_search(&self, address: &str) -> ApiResult<()> {
        let count: i64 = COUNT
            .key(format!("{}:docs:search:{address}", self.redis_prefix))
            .arg(SEARCH_WINDOW_SECS)
            .invoke_async(&mut self.redis.clone())
            .await
            .map_err(anyhow::Error::from)?;
        if count > SEARCHES_PER_WINDOW {
            return Err(ApiError::TooManyRequests);
        }
        Ok(())
    }
}

/// The address a request came from, as the proxy in front says it (the last entry of
/// `X-Forwarded-For`, the one the proxy wrote). Without the header every caller shares one
/// bucket.
fn client_address(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 64)
        .map_or_else(|| "direct".to_owned(), str::to_owned)
}

/// The words of a search as a `tsquery`: all of them, the last one as a prefix. `None` when
/// there is no letter or digit in it.
pub(crate) fn search_query(q: &str) -> Option<String> {
    let words: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let (last, first) = words.split_last()?;
    let mut query: Vec<String> = first.to_vec();
    query.push(format!("{last}:*"));
    Some(query.join(" & "))
}

/// The docs routes for readers.
pub fn docs_router() -> OpenApiRouter<Content> {
    OpenApiRouter::new()
        .routes(routes!(list_docs))
        .routes(routes!(get_doc_page))
        .routes(routes!(get_doc_history))
        .routes(routes!(search_docs))
        .routes(routes!(get_doc))
}

/// The docs tree: sections and published pages, in the request's language.
///
/// A page shows when its Uzbek text is published; its title, slug and address are those of the
/// asked language when it is published there, else the Uzbek ones. Top-level sections also carry
/// `items`, their own pages as step 19 listed them.
#[utoipa::path(
    get, path = "/api/v1/docs", tag = "catalog",
    responses((status = 200, description = "The tree", body = Vec<DocTreeNode>))
)]
async fn list_docs(
    State(state): State<Content>,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Vec<DocTreeNode>>> {
    let tree = Tree::load(&mut *state.pool.acquire().await?).await?;
    Ok(Json(reader_tree(&tree, None, locale)))
}

/// A published docs page by its address.
///
/// An old address of the page, or its address in another language, answers the page with
/// `redirectTo`: its current address in the asked language.
#[utoipa::path(
    get, path = "/api/v1/docs/page", tag = "catalog",
    params(PathQuery),
    responses(
        (status = 200, description = "The page", body = DocPageView),
        (status = 404, description = "No published page has or had this address", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_doc_page(
    State(state): State<Content>,
    RequestLocale(locale): RequestLocale,
    ApiQuery(query): ApiQuery<PathQuery>,
) -> ApiResult<Json<DocPageView>> {
    Ok(Json(state.page_view(&query.path, locale).await?))
}

/// When a docs page was published, the newest first: the revisions of the language the page is
/// answered in. No names.
#[utoipa::path(
    get, path = "/api/v1/docs/history", tag = "catalog",
    params(PathQuery),
    responses(
        (status = 200, description = "The revisions", body = Vec<DocHistoryEntry>),
        (status = 404, description = "No published page has or had this address", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_doc_history(
    State(state): State<Content>,
    RequestLocale(locale): RequestLocale,
    ApiQuery(query): ApiQuery<PathQuery>,
) -> ApiResult<Json<Vec<DocHistoryEntry>>> {
    let id = state.page_at(&query.path, locale).await?;
    let rows = sqlx::query!(
        r#"
        SELECT r.number AS "number!", r.published_at AS "published_at!"
        FROM catalog.content_revisions r
        WHERE r.owner_kind = 'doc' AND r.owner_id = $1 AND r.number IS NOT NULL
          AND r.locale = CASE WHEN EXISTS (
                SELECT 1 FROM catalog.content_revisions p
                WHERE p.owner_kind = 'doc' AND p.owner_id = $1 AND p.locale = $2
                  AND p.state = 'published') THEN $2 ELSE 'uz' END
          AND EXISTS (
                SELECT 1 FROM catalog.content_revisions u
                WHERE u.owner_kind = 'doc' AND u.owner_id = $1 AND u.locale = 'uz'
                  AND u.state = 'published')
        ORDER BY r.number DESC
        "#,
        id,
        locale.as_str()
    )
    .fetch_all(&state.pool)
    .await?;
    if rows.is_empty() {
        return Err(page_not_found());
    }
    Ok(Json(
        rows.into_iter()
            .map(|row| DocHistoryEntry {
                number: row.number,
                published_at: rfc3339(row.published_at),
            })
            .collect(),
    ))
}

#[derive(sqlx::FromRow)]
struct HitRow {
    owner_id: Uuid,
    locale: String,
    title: String,
    excerpt: String,
}

/// Searches the published docs pages in the request's language.
///
/// Full-text search over title, summary and text: Russian and English words match in any form,
/// Uzbek words as written; the last word also matches as a prefix. A page that is not published
/// in the asked language is searched in Uzbek. At most 30 searches a minute from one address.
#[utoipa::path(
    get, path = "/api/v1/docs/search", tag = "catalog",
    params(SearchQuery),
    responses(
        (status = 200, description = "The pages found, the best first", body = Vec<DocSearchHit>),
        (status = 422, description = "`q` is not 2 to 100 characters, or `limit` is not 1 to 30", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many searches from this address", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn search_docs(
    State(state): State<Content>,
    RequestLocale(locale): RequestLocale,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<SearchQuery>,
) -> ApiResult<Json<Vec<DocSearchHit>>> {
    let q = query.q.trim();
    if !SEARCH_CHARS.contains(&q.chars().count()) {
        return Err(ApiError::field(
            "q",
            "length",
            platform::texts::length_between(*SEARCH_CHARS.start(), *SEARCH_CHARS.end()),
        ));
    }
    let limit = query.limit.unwrap_or(10);
    if !(1..=SEARCH_LIMIT_MAX).contains(&limit) {
        return Err(ApiError::field(
            "limit",
            "range",
            platform::texts::between(1, SEARCH_LIMIT_MAX),
        ));
    }
    state.count_search(&client_address(&headers)).await?;
    let Some(words) = search_query(q) else {
        return Ok(Json(Vec::new()));
    };
    let rows = sqlx::query_as::<_, HitRow>(
        r#"
        SELECT r.owner_id, r.locale, r.title,
               ts_headline(c.cfg, r.summary || ' ' || r.plain, to_tsquery(c.cfg, $1),
                           'MaxWords=30, MinWords=12, StartSel="", StopSel=""')
                 AS excerpt
        FROM catalog.content_revisions r
        CROSS JOIN LATERAL (
            SELECT CASE r.locale WHEN 'ru' THEN 'russian' WHEN 'en' THEN 'english'
                   ELSE 'simple' END::regconfig AS cfg) c
        WHERE r.owner_kind = 'doc' AND r.state = 'published'
          AND r.search @@ to_tsquery(c.cfg, $1)
          AND (r.locale = $2 OR (r.locale = 'uz' AND NOT EXISTS (
                SELECT 1 FROM catalog.content_revisions t
                WHERE t.owner_kind = 'doc' AND t.owner_id = r.owner_id AND t.locale = $2
                  AND t.state = 'published')))
          AND EXISTS (
                SELECT 1 FROM catalog.content_revisions u
                WHERE u.owner_kind = 'doc' AND u.owner_id = r.owner_id AND u.locale = 'uz'
                  AND u.state = 'published')
        ORDER BY ts_rank(r.search, to_tsquery(c.cfg, $1)) DESC, r.owner_id
        LIMIT $3
        "#,
    )
    .bind(&words)
    .bind(locale.as_str())
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    let tree = Tree::load(&mut *state.pool.acquire().await?).await?;
    let mut hits = Vec::new();
    for row in rows {
        let Some(path) = tree.page_path(row.owner_id, locale) else {
            continue;
        };
        let section = tree
            .parent(row.owner_id)
            .and_then(|parent| tree.name(parent, locale))
            .map(|name| name.title.clone())
            .unwrap_or_default();
        hits.push(DocSearchHit {
            path,
            title: row.title,
            section,
            excerpt: row.excerpt,
            locale: decode(&row.locale)?,
        });
    }
    Ok(Json(hits))
}

/// A published docs page by the address of step 19 (a section's slug and a page's slug), with
/// its neighbours.
///
/// Answers the fields of step 19, and in `page` the page as `GET /api/v1/docs/page` gives it.
#[utoipa::path(
    get, path = "/api/v1/docs/{group}/{slug}", tag = "catalog",
    params(
        ("group" = String, Path, description = "Section slug"),
        ("slug" = String, Path, description = "Page slug"),
    ),
    responses(
        (status = 200, description = "The page", body = DocPage),
        (status = 404, description = "No such published page", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_doc(
    State(state): State<Content>,
    RequestLocale(locale): RequestLocale,
    ApiPath((group, slug)): ApiPath<(String, String)>,
) -> ApiResult<Json<DocPage>> {
    let page = state.page_view(&format!("{group}/{slug}"), locale).await?;
    let link = |neighbour: &Option<DocNeighbour>| {
        let neighbour = neighbour.as_ref()?;
        let (group, slug) = neighbour.path.split_once('/')?;
        (!slug.contains('/')).then(|| DocLink {
            group: group.to_owned(),
            slug: slug.to_owned(),
            label: neighbour.label.clone(),
        })
    };
    Ok(Json(DocPage {
        group,
        slug,
        title: page.title.clone(),
        lead: page.summary.clone(),
        blocks: legacy_blocks(&page.blocks),
        prev: link(&page.previous),
        next: link(&page.next),
        page,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_word_of_a_search_is_a_prefix() {
        assert_eq!(
            search_query("Network pol").as_deref(),
            Some("network & pol:*")
        );
        assert_eq!(search_query("a'b | !c:*").as_deref(), Some("a & b & c:*"));
        assert_eq!(search_query("сеть").as_deref(), Some("сеть:*"));
        assert_eq!(search_query(" -- "), None);
    }

    #[test]
    fn the_proxy_names_the_address() {
        let mut headers = HeaderMap::new();
        assert_eq!(client_address(&headers), "direct");
        headers.insert("x-forwarded-for", "1.1.1.1, 10.0.0.7".parse().unwrap());
        assert_eq!(client_address(&headers), "10.0.0.7");
    }
}
