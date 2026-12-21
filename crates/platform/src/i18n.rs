//! Interface languages (D-198): the locale type every module shares, the request's locale from
//! `Accept-Language`, and the CLDR plural categories that texts with a count pick from.
//!
//! Uzbek (Latin script) is the source language and the fallback; Russian and English follow it.
//! The texts themselves live with the modules that write them; this module only says which
//! language a reader gets.

use axum::extract::FromRequestParts;
use axum::http::header::ACCEPT_LANGUAGE;
use axum::http::{HeaderMap, request::Parts};

crate::string_enum! {
    /// Interface language.
    #[derive(Default)]
    pub enum Locale {
        /// Uzbek, Latin script (default and fallback).
        #[default]
        Uz = "uz",
        /// Russian.
        Ru = "ru",
        /// English.
        En = "en",
    }
}

impl Locale {
    /// The language a primary subtag (`ru` in `ru-RU`) names, if it is one of ours. Uzbek in
    /// Cyrillic script (`uz-Cyrl`) still gets the Latin texts: there are no others.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let primary = tag.split(['-', '_']).next().unwrap_or_default().trim();
        Self::ALL
            .iter()
            .copied()
            .find(|locale| primary.eq_ignore_ascii_case(locale.as_str()))
    }

    /// The best of our languages in an `Accept-Language` value (RFC 9110 §12.5.4): the highest
    /// weight wins, the earlier entry on a tie; `q=0`, `*` and malformed entries count for
    /// nothing. `None` when the value names none of ours.
    pub fn negotiate(accept_language: &str) -> Option<Self> {
        let mut best: Option<(Self, u16)> = None;
        for entry in accept_language.split(',') {
            let mut parts = entry.split(';');
            let tag = parts.next().unwrap_or_default().trim();
            let Some(weight) = weight(parts) else {
                continue;
            };
            let Some(locale) = Self::from_tag(tag) else {
                continue;
            };
            if weight > 0 && best.is_none_or(|(_, w)| weight > w) {
                best = Some((locale, weight));
            }
        }
        best.map(|(locale, _)| locale)
    }

    /// The language the request asks for in `Accept-Language` (every header line), if any.
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let joined = headers
            .get_all(ACCEPT_LANGUAGE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect::<Vec<_>>()
            .join(",");
        Self::negotiate(&joined)
    }
}

/// An entry's `q` in thousandths (1000 when absent); `None` when the parameter is malformed.
fn weight<'a>(params: impl Iterator<Item = &'a str>) -> Option<u16> {
    let mut weight = 1000;
    for param in params {
        let (name, value) = param.split_once('=')?;
        if !name.trim().eq_ignore_ascii_case("q") {
            continue;
        }
        let q: f32 = value.trim().parse().ok()?;
        if !(0.0..=1.0).contains(&q) {
            return None;
        }
        // In range 0..=1000 after the check above.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            weight = (q * 1000.0).round() as u16;
        }
    }
    Some(weight)
}

/// The request's language: `Accept-Language`, else Uzbek. Never rejects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RequestLocale(pub Locale);

impl<S: Send + Sync> FromRequestParts<S> for RequestLocale {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            Locale::from_headers(&parts.headers).unwrap_or_default(),
        ))
    }
}

/// A CLDR plural category: which form of a word a count takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluralCategory {
    /// `1 урок`, `21 урок`; `1 lesson`.
    One,
    /// `2 урока`, `24 урока`.
    Few,
    /// `5 уроков`, `11 уроков`.
    Many,
    /// Every other count; the only form Uzbek needs (`5 dars`), and the one a text without the
    /// count's own form falls back to.
    Other,
}

/// The plural category of a whole count, by the CLDR rules
/// (<https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html>).
pub fn plural_category(locale: Locale, count: u64) -> PluralCategory {
    match locale {
        // Uzbek nouns do not change after a number; CLDR's `one` for 1 has the same text.
        Locale::Uz => PluralCategory::Other,
        Locale::En if count == 1 => PluralCategory::One,
        Locale::En => PluralCategory::Other,
        Locale::Ru => match (count % 10, count % 100) {
            (1, n) if n != 11 => PluralCategory::One,
            (2..=4, n) if !(12..=14).contains(&n) => PluralCategory::Few,
            _ => PluralCategory::Many,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn the_best_weighted_language_of_ours_wins() {
        let cases = [
            ("ru-RU,ru;q=0.9,en-US;q=0.8,en;q=0.7", Some(Locale::Ru)),
            ("en-US,en;q=0.9", Some(Locale::En)),
            ("uz-Latn-UZ", Some(Locale::Uz)),
            ("uz-Cyrl", Some(Locale::Uz)),
            ("de-DE, fr;q=0.9, ru;q=0.5", Some(Locale::Ru)),
            ("en;q=0.5, ru;q=0.8", Some(Locale::Ru)),
            ("en, ru", Some(Locale::En)),
            ("ru;q=0, en;q=0.1", Some(Locale::En)),
            ("RU", Some(Locale::Ru)),
            ("en;q=abc, ru;q=0.2", Some(Locale::Ru)),
            ("de-DE,de;q=0.9", None),
            ("*", None),
            ("", None),
        ];
        for (header, want) in cases {
            assert_eq!(Locale::negotiate(header), want, "{header:?}");
        }
    }

    #[test]
    fn every_header_line_counts_and_none_means_uzbek() {
        let mut headers = HeaderMap::new();
        assert_eq!(Locale::from_headers(&headers), None);
        headers.append(ACCEPT_LANGUAGE, HeaderValue::from_static("de"));
        headers.append(ACCEPT_LANGUAGE, HeaderValue::from_static("en;q=0.4"));
        assert_eq!(Locale::from_headers(&headers), Some(Locale::En));
        assert_eq!(RequestLocale::default().0, Locale::Uz);
    }

    #[test]
    fn russian_counts_take_one_few_and_many() {
        let cases = [
            (0, PluralCategory::Many),
            (1, PluralCategory::One),
            (2, PluralCategory::Few),
            (4, PluralCategory::Few),
            (5, PluralCategory::Many),
            (11, PluralCategory::Many),
            (12, PluralCategory::Many),
            (21, PluralCategory::One),
            (22, PluralCategory::Few),
            (111, PluralCategory::Many),
            (114, PluralCategory::Many),
        ];
        for (count, want) in cases {
            assert_eq!(plural_category(Locale::Ru, count), want, "{count}");
        }
    }

    #[test]
    fn english_has_one_and_other_and_uzbek_one_form() {
        assert_eq!(plural_category(Locale::En, 1), PluralCategory::One);
        assert_eq!(plural_category(Locale::En, 0), PluralCategory::Other);
        assert_eq!(plural_category(Locale::En, 21), PluralCategory::Other);
        assert_eq!(plural_category(Locale::Uz, 1), PluralCategory::Other);
        assert_eq!(plural_category(Locale::Uz, 5), PluralCategory::Other);
    }
}
