//! Editable pages (step 20): the names this module had before the blocks became the one block
//! module of pages, lessons and docs ([`crate::blocks`], step 21).

use platform::error::{ApiError, ApiResult};

use crate::texts;

pub use crate::blocks::{
    BLOCKS_MAX, CleanPage, DESCRIPTION_MAX, IMAGE_MAX_BYTES, IMAGE_MAX_SIDE, ImageKind, PageBlock,
    PageCard, PageInline, PageLink, PageNode, PageSpan, PageStat, TITLE_MAX, clean_page, media_url,
    with_media_urls,
};

/// An image file that passed [`check_image`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckedImage {
    /// Its type, read from the file.
    pub kind: ImageKind,
    /// Size in bytes.
    pub size_bytes: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

/// Checks an uploaded image, the same for every upload: at most [`IMAGE_MAX_BYTES`] (413), a PNG,
/// JPEG or WebP file that is what `declared` (its `Content-Type`) says (415), and at most
/// [`IMAGE_MAX_SIDE`] pixels a side (422).
pub fn check_image(declared: Option<&str>, bytes: &[u8]) -> ApiResult<CheckedImage> {
    if bytes.len() > IMAGE_MAX_BYTES {
        return Err(ApiError::PayloadTooLarge(texts::image_too_large(
            IMAGE_MAX_BYTES,
        )));
    }
    let wrong_type = || ApiError::UnsupportedMediaType(texts::image_type());
    let kind = ImageKind::sniff(bytes).ok_or_else(wrong_type)?;
    let declared = declared
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase());
    if declared.as_deref() != Some(kind.as_str()) {
        return Err(wrong_type());
    }
    let side = |pixels: u32| {
        i32::try_from(pixels)
            .ok()
            .filter(|_| (1..=IMAGE_MAX_SIDE).contains(&pixels))
    };
    let (width, height) = kind
        .dimensions(bytes)
        .and_then(|(width, height)| Some((side(width)?, side(height)?)))
        .ok_or_else(|| ApiError::Unprocessable(texts::image_dimensions(IMAGE_MAX_SIDE)))?;
    Ok(CheckedImage {
        kind,
        size_bytes: i32::try_from(bytes.len()).map_err(anyhow::Error::from)?,
        width,
        height,
    })
}
