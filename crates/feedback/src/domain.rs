//! What a message may hold: its text, and the page it is about.

use url::Url;

/// Longest text, in characters.
pub const TEXT_MAX: usize = 2000;
/// Longest page address that is kept; the rest is cut off.
pub const PAGE_MAX: usize = 500;

/// Pages whose address carries a code: `/join/<class code>`, `/verify/<certificate code>`. What
/// follows the first segment is not kept.
const PAGES_WITH_CODES: [&str; 2] = ["join", "verify"];
/// What stands for a code that was left out.
const LEFT_OUT: &str = "…";

platform::string_enum! {
    /// Whether an administrator is through with a message.
    pub enum FeedbackStatus {
        /// Nobody has marked it done.
        Open = "open",
        /// Done.
        Done = "done",
    }
}

platform::string_enum! {
    /// Who sent a message.
    pub enum FeedbackSender {
        /// Somebody who was signed in.
        Account = "account",
        /// A visitor who was not.
        Visitor = "visitor",
    }
}

/// The text without control characters (a NUL cannot be stored); lines and tabs stay.
pub fn clean_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// The path of a page of `site`: from a whole address or from a path, without the query string,
/// the fragment and any code in it. `None` for an address of another site, or none at all.
pub fn page_path(page: &str, site: &Url) -> Option<String> {
    let address = site.join(page).ok()?;
    // `blob:https://site/…` has the site's origin too.
    if address.scheme() != site.scheme() || address.origin() != site.origin() {
        return None;
    }
    let path = address.path();
    if !path.starts_with('/') {
        return None;
    }
    // A path from `Url` is ASCII: percent-encoded.
    Some(without_codes(path).chars().take(PAGE_MAX).collect())
}

fn without_codes(path: &str) -> String {
    let named = |segment: &&str| !segment.is_empty();
    let mut segments = path.split('/').filter(named);
    let mut first = segments.next();
    let mut prefix = String::new();
    if let Some(locale @ ("uz" | "ru" | "en")) = first {
        prefix = format!("/{locale}");
        first = segments.next();
    }
    match first {
        Some(page) if PAGES_WITH_CODES.contains(&page) && segments.next().is_some() => {
            format!("{prefix}/{page}/{LEFT_OUT}")
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn kept(page: &str) -> Option<String> {
        page_path(page, &Url::parse("https://kubesec.uz").unwrap())
    }

    #[test]
    fn a_page_is_kept_as_its_path() {
        for (page, path) in [
            ("/ru/courses/cks", "/ru/courses/cks"),
            ("https://kubesec.uz/uz", "/uz"),
            ("/login?callbackUrl=%2Flearn&code=s3cret", "/login"),
            ("/docs/pods#token=s3cret", "/docs/pods"),
            ("https://kubesec.uz/en/live/1?ticket=a#b?c", "/en/live/1"),
            ("https://me:s3cret@kubesec.uz/uz", "/uz"),
            ("/uz/a/../b", "/uz/b"),
            // A class code and a certificate's code are not kept either.
            ("/uz/join/ABC234", "/uz/join/…"),
            ("/join/ABC234/", "/join/…"),
            ("/ru//join//ABC234", "/ru/join/…"),
            ("/en/verify/KS-1", "/en/verify/…"),
            ("/verify", "/verify"),
            ("/uz/docs/verify/images", "/uz/docs/verify/images"),
        ] {
            assert_eq!(kept(page).as_deref(), Some(path), "{page}");
        }
        assert_eq!(kept(&format!("/{}", "a".repeat(900))).unwrap().len(), 500);
    }

    #[test]
    fn other_sites_are_refused() {
        for page in [
            "https://evil.test/uz",
            "http://kubesec.uz/uz",
            "https://kubesec.uz:8443/uz",
            "https://kubesec.uz.evil.test/",
            "https://kubesec.uz@evil.test/",
            "//evil.test/uz",
            "\\\\evil.test\\uz",
            "/\t/evil.test/uz",
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:https://kubesec.uz/1",
        ] {
            assert_eq!(kept(page), None, "{page}");
        }
    }

    #[test]
    fn a_text_loses_control_characters_only() {
        assert_eq!(
            clean_text("a\0b\r\nc\td\u{1b}[31m <b>é</b>"),
            "ab\nc\td[31m <b>é</b>"
        );
    }
}
