//! Profile rules that need no I/O.

use platform::error::InvalidField;

use crate::texts;

/// Interface language; shared with every module that writes for people (D-198).
pub use platform::i18n::Locale;

platform::string_enum! {
    /// Account status as the admin sees it.
    pub enum AccountStatus {
        /// Has signed in and may do so.
        Active = "active",
        /// Blocked by an administrator (also when the invitation is still open).
        Blocked = "blocked",
        /// Invited by an administrator, not signed in yet.
        Invited = "invited",
    }
}

impl AccountStatus {
    /// The status that follows from the two facts stored about an account.
    pub fn of(blocked: bool, invited: bool) -> Self {
        match (blocked, invited) {
            (true, _) => Self::Blocked,
            (false, true) => Self::Invited,
            (false, false) => Self::Active,
        }
    }
}

platform::string_enum! {
    /// What an invite code is good for now.
    pub enum InviteCodeStatus {
        /// Somebody can sign up with it.
        Active = "active",
        /// Every use is taken.
        UsedUp = "used_up",
        /// Its time is over.
        Expired = "expired",
        /// An administrator took it back.
        Revoked = "revoked",
    }
}

/// Characters of an invite code: 79 random bits, so its plain hash cannot be guessed back.
pub const INVITE_CODE_LEN: usize = 16;
/// Most uses of one invite code.
pub const INVITE_USES_MAX: i32 = 1000;
/// Longest life of an invite code, in days.
pub const INVITE_DAYS_MAX: i32 = 365;
/// Longest note of an invite code.
pub const INVITE_NOTE_MAX: usize = 200;

/// Whether the identity provider takes `name` as a person's name. Keycloak 26.8 refuses exactly
/// these ASCII characters in one (`person-name-prohibited-characters`, measured). They are
/// refused here first, because Keycloak looks at the address before the name: its answer to a bad
/// name would tell whether the address has an account.
pub fn is_person_name(name: &str) -> bool {
    !name
        .chars()
        .any(|c| r##"!"#$%&()*/;<=>?[\]^{|}~"##.contains(c))
}

/// Longest display name.
pub const DISPLAY_NAME_MAX: usize = 80;
/// Longest headline.
pub const HEADLINE_MAX: usize = 120;
/// Longest city name.
pub const CITY_MAX: usize = 80;
/// Most skills on a profile.
pub const SKILLS_MAX: usize = 20;
/// Longest skill.
pub const SKILL_MAX: usize = 40;

/// The display name for a new profile: the token's name, else the part of the e-mail before `@`,
/// else a neutral placeholder. Cut to [`DISPLAY_NAME_MAX`] characters.
pub fn initial_display_name(name: Option<&str>, email: Option<&str>) -> String {
    let from_email = email
        .and_then(|e| e.split('@').next())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let chosen = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(from_email)
        .unwrap_or("[ISM]");
    chosen.chars().take(DISPLAY_NAME_MAX).collect()
}

/// GitHub's username rules: 1–39 characters, ASCII letters, digits and single hyphens, not at the
/// start or end.
pub fn is_github_username(value: &str) -> bool {
    (1..=39).contains(&value.len())
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn has_control(value: &str) -> bool {
    value.chars().any(char::is_control)
}

/// Checks a single-line text field; `None` when it is valid.
pub fn check_line(field: &str, value: &str, min: usize, max: usize) -> Option<InvalidField> {
    let len = value.chars().count();
    if len < min || len > max {
        return Some(InvalidField::new(
            field,
            "length",
            platform::texts::length_between(min, max),
        ));
    }
    if has_control(value) {
        return Some(InvalidField::new(
            field,
            "invalid",
            texts::no_control_characters(),
        ));
    }
    None
}

/// Normalizes and checks a skills list: trims, drops empty entries and case-insensitive
/// duplicates (keeping the first spelling).
pub fn normalize_skills(skills: &[String]) -> Result<Vec<String>, InvalidField> {
    let mut out: Vec<String> = Vec::new();
    for (i, raw) in skills.iter().enumerate() {
        let skill = raw.trim();
        if skill.is_empty() {
            continue;
        }
        if let Some(mut err) = check_line(&format!("skills[{i}]"), skill, 1, SKILL_MAX) {
            err.field = format!("skills[{i}]");
            return Err(err);
        }
        if !out.iter().any(|s| s.eq_ignore_ascii_case(skill)) {
            out.push(skill.to_owned());
        }
    }
    if out.len() > SKILLS_MAX {
        return Err(InvalidField::new(
            "skills",
            "length",
            platform::texts::at_most_items(SKILLS_MAX),
        ));
    }
    Ok(out)
}

/// Longest text of a teacher's public profile, per language.
pub const TEACHER_BIO_MAX: usize = 1000;

/// Whether `value` can be the address of a teacher's public page: 3 to 41 lowercase Latin
/// letters, digits and hyphens, not starting with a hyphen (`^[a-z0-9][a-z0-9-]{2,40}$`).
pub fn is_teacher_slug(value: &str) -> bool {
    (3..=41).contains(&value.len())
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Checks the address of a teacher's public page.
pub fn teacher_slug(field: &str, value: &str) -> Result<String, InvalidField> {
    let value = value.trim();
    if is_teacher_slug(value) {
        Ok(value.to_owned())
    } else {
        Err(InvalidField::new(
            field,
            "format",
            texts::teacher_slug_invalid(),
        ))
    }
}

/// A text of a teacher's public profile as it is stored: plain text with its line breaks (`\n`),
/// without other control characters, trimmed; at most [`TEACHER_BIO_MAX`] characters. Markup is
/// not interpreted anywhere: the text is shown as text.
pub fn clean_bio(field: &str, value: &str) -> Result<String, InvalidField> {
    let cleaned: String = value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.chars().count() > TEACHER_BIO_MAX {
        return Err(InvalidField::new(
            field,
            "length",
            platform::texts::at_most_chars(TEACHER_BIO_MAX),
        ));
    }
    Ok(cleaned.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teacher_slugs() {
        for ok in ["ali", "a-b", "ali-valiyev-2", &"a".repeat(41)] {
            assert!(is_teacher_slug(ok), "{ok}");
        }
        for bad in [
            "ab",
            "-ab",
            "Ali",
            "a b",
            "a_b",
            "ali.v",
            &"a".repeat(42),
            "али",
        ] {
            assert!(!is_teacher_slug(bad), "{bad}");
        }
        assert_eq!(teacher_slug("slug", " ali ").unwrap(), "ali");
    }

    #[test]
    fn bios_are_plain_text() {
        assert_eq!(
            clean_bio("bio.uz", "  A\r\nB\u{7}\u{0}\tC \n").unwrap(),
            "A\nBC"
        );
        assert_eq!(clean_bio("bio.uz", "<b>x</b>").unwrap(), "<b>x</b>");
        assert!(clean_bio("bio.uz", &"a".repeat(1000)).is_ok());
        assert_eq!(
            clean_bio("bio.uz", &"a".repeat(1001)).unwrap_err().code,
            "length"
        );
    }

    #[test]
    fn display_name_fallbacks() {
        assert_eq!(initial_display_name(Some(" Ali "), Some("a@b")), "Ali");
        assert_eq!(
            initial_display_name(Some(""), Some("vali@example.test")),
            "vali"
        );
        assert_eq!(initial_display_name(None, None), "[ISM]");
        assert_eq!(initial_display_name(None, Some("@x")), "[ISM]");
        assert_eq!(initial_display_name(Some(&"x".repeat(100)), None).len(), 80);
    }

    #[test]
    fn github_usernames() {
        for ok in ["a", "octo-cat", "A1", &"a".repeat(39)] {
            assert!(is_github_username(ok), "{ok}");
        }
        for bad in ["", "-a", "a-", "a--b", "a_b", "a.b", &"a".repeat(40), "кот"] {
            assert!(!is_github_username(bad), "{bad}");
        }
    }

    #[test]
    fn lines() {
        assert!(check_line("f", "ok", 1, 5).is_none());
        assert_eq!(
            check_line("f", "", 1, 5).map(|e| e.code),
            Some("length".into())
        );
        assert_eq!(
            check_line("f", "abcdef", 1, 5).map(|e| e.code),
            Some("length".into())
        );
        assert_eq!(
            check_line("f", "a\nb", 1, 5).map(|e| e.code),
            Some("invalid".into())
        );
        // Characters, not bytes.
        assert!(check_line("f", "ўўўўў", 1, 5).is_none());
    }

    #[test]
    fn skills_are_trimmed_deduplicated_and_limited() {
        let input: Vec<String> = ["Kubernetes", " kubernetes ", "", "Go"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(normalize_skills(&input).unwrap(), ["Kubernetes", "Go"]);
        let many: Vec<String> = (0..21).map(|i| format!("s{i}")).collect();
        assert_eq!(normalize_skills(&many).unwrap_err().field, "skills");
        let long = vec!["ok".to_owned(), "x".repeat(41)];
        assert_eq!(normalize_skills(&long).unwrap_err().field, "skills[1]");
    }
}
