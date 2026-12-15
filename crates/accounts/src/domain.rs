//! Profile rules that need no I/O.

use platform::error::FieldError;

platform::string_enum! {
    /// Interface language.
    pub enum Locale {
        /// Uzbek (default).
        Uz = "uz",
        /// Russian.
        Ru = "ru",
        /// English.
        En = "en",
    }
}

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
pub fn check_line(field: &str, value: &str, min: usize, max: usize) -> Option<FieldError> {
    let len = value.chars().count();
    if len < min || len > max {
        return Some(FieldError {
            field: field.to_owned(),
            code: "length".to_owned(),
            message: format!("must be {min}–{max} characters"),
        });
    }
    if has_control(value) {
        return Some(FieldError {
            field: field.to_owned(),
            code: "invalid".to_owned(),
            message: "must not contain control characters".to_owned(),
        });
    }
    None
}

/// Normalizes and checks a skills list: trims, drops empty entries and case-insensitive
/// duplicates (keeping the first spelling).
pub fn normalize_skills(skills: &[String]) -> Result<Vec<String>, FieldError> {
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
        return Err(FieldError {
            field: "skills".to_owned(),
            code: "length".to_owned(),
            message: format!("at most {SKILLS_MAX} skills"),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
