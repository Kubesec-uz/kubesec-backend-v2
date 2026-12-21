//! Cursor pagination (`?cursor=…&limit=…`, limit ≤ 100), spec §8.
//!
//! A cursor is an opaque base64url string. Inside it is `v1|<part>|<part>…`: the sort key of the
//! last item returned. Lists sorted by UUIDv7 use one part (the id); lists sorted by another key use
//! that key and the id as a tie-breaker.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::error::ApiError;

/// Default page size.
pub const DEFAULT_LIMIT: u32 = 20;
/// Maximum page size.
pub const MAX_LIMIT: u32 = 100;

/// Query parameters of a paginated list.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    /// Cursor from the previous page's `nextCursor`.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

impl PageQuery {
    /// The validated page size.
    pub fn limit(&self) -> Result<u32, ApiError> {
        match self.limit {
            None => Ok(DEFAULT_LIMIT),
            Some(n) if (1..=MAX_LIMIT).contains(&n) => Ok(n),
            Some(_) => Err(ApiError::field(
                "limit",
                "range",
                crate::texts::between(1, MAX_LIMIT),
            )),
        }
    }

    /// `limit + 1` as `i64`, for "fetch one more to know if there is a next page".
    pub fn fetch_limit(&self) -> Result<i64, ApiError> {
        Ok(i64::from(self.limit()?) + 1)
    }

    /// The cursor's parts, if a cursor was given.
    pub fn cursor_parts(&self) -> Result<Option<Vec<String>>, ApiError> {
        self.cursor.as_deref().map(decode_cursor).transpose()
    }

    /// The cursor as a single UUID (lists ordered by id).
    pub fn after_id(&self) -> Result<Option<Uuid>, ApiError> {
        match self.cursor_parts()? {
            None => Ok(None),
            Some(parts) => match parts.as_slice() {
                [id] => Uuid::parse_str(id).map(Some).map_err(|_| bad_cursor()),
                _ => Err(bad_cursor()),
            },
        }
    }
}

/// The validation error of a cursor that does not belong to the list (or its filters).
pub fn bad_cursor() -> ApiError {
    ApiError::field("cursor", "invalid", crate::texts::cursor_invalid())
}

/// Encodes sort-key parts into a cursor.
pub fn encode_cursor(parts: &[&str]) -> String {
    let mut raw = String::from("v1");
    for part in parts {
        raw.push('|');
        raw.push_str(part);
    }
    URL_SAFE_NO_PAD.encode(raw)
}

/// Decodes a cursor into its parts.
pub fn decode_cursor(cursor: &str) -> Result<Vec<String>, ApiError> {
    if cursor.len() > 512 {
        return Err(bad_cursor());
    }
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| bad_cursor())?;
    let raw = String::from_utf8(bytes).map_err(|_| bad_cursor())?;
    let mut parts = raw.split('|');
    if parts.next() != Some("v1") {
        return Err(bad_cursor());
    }
    let parts: Vec<String> = parts.map(str::to_owned).collect();
    if parts.is_empty() {
        return Err(bad_cursor());
    }
    Ok(parts)
}

/// One page of results.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    /// Items of this page.
    pub items: Vec<T>,
    /// Cursor for the next page; `null` on the last page.
    pub next_cursor: Option<String>,
}

impl<T> Page<T> {
    /// Builds a page from up to `limit + 1` rows: the extra row only signals that a next page
    /// exists. `key` gives the cursor parts of an item.
    pub fn from_rows(mut rows: Vec<T>, limit: u32, key: impl Fn(&T) -> Vec<String>) -> Self {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        let next_cursor = if has_more {
            rows.last().map(|last| {
                let parts = key(last);
                let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
                encode_cursor(&refs)
            })
        } else {
            None
        };
        Self {
            items: rows,
            next_cursor,
        }
    }

    /// Maps the items, keeping the cursor.
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            next_cursor: self.next_cursor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trips() {
        let id = Uuid::now_v7().to_string();
        let cursor = encode_cursor(&["2026-12-14T00:00:00Z", &id]);
        assert_eq!(
            decode_cursor(&cursor).ok(),
            Some(vec!["2026-12-14T00:00:00Z".to_owned(), id])
        );
    }

    #[test]
    fn bad_cursors_are_rejected() {
        assert!(decode_cursor("%%%").is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode("v2|x")).is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode("v1")).is_err());
        assert!(decode_cursor(&"a".repeat(600)).is_err());
    }

    #[test]
    fn limit_is_bounded() {
        let q = |limit| PageQuery {
            cursor: None,
            limit,
        };
        assert_eq!(q(None).limit().ok(), Some(DEFAULT_LIMIT));
        assert_eq!(q(Some(100)).limit().ok(), Some(100));
        assert!(q(Some(0)).limit().is_err());
        assert!(q(Some(101)).limit().is_err());
    }

    #[test]
    fn page_signals_next_only_with_extra_row() {
        let page = Page::from_rows(vec![1, 2, 3], 2, |n| vec![n.to_string()]);
        assert_eq!(page.items, vec![1, 2]);
        let next = page.next_cursor.as_deref().map(decode_cursor);
        assert_eq!(next.and_then(Result::ok), Some(vec!["2".to_owned()]));
        let last = Page::from_rows(vec![1, 2], 2, |n| vec![n.to_string()]);
        assert!(last.next_cursor.is_none());
    }
}
