//! Editable pages (step 20): the names this module had before the blocks became the one block
//! module of pages, lessons and docs ([`crate::blocks`], step 21).

pub use crate::blocks::{
    BLOCKS_MAX, CleanPage, DESCRIPTION_MAX, IMAGE_MAX_BYTES, IMAGE_MAX_SIDE, ImageKind, PageBlock,
    PageCard, PageInline, PageLink, PageNode, PageSpan, PageStat, TITLE_MAX, clean_page, media_url,
    with_media_urls,
};
