//! Checks for text that people type into forms. Each returns the cleaned value or a validation
//! error for `field`.

use crate::error::{ApiError, ApiResult};

/// Trims `value`; it must have 1 to `max` characters.
pub fn text(field: &str, value: &str, max: usize) -> ApiResult<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max {
        return Err(ApiError::field(
            field,
            "length",
            format!("must be 1–{max} characters"),
        ));
    }
    Ok(value.to_owned())
}

/// Trims `value`; it may be empty, but not longer than `max` characters.
pub fn optional_text(field: &str, value: &str, max: usize) -> ApiResult<String> {
    let value = value.trim();
    if value.chars().count() > max {
        return Err(ApiError::field(
            field,
            "length",
            format!("must be at most {max} characters"),
        ));
    }
    Ok(value.to_owned())
}

/// A list of at most `max_items` texts of 1 to `max` characters.
pub fn texts(
    field: &str,
    values: &[String],
    max_items: usize,
    max: usize,
) -> ApiResult<Vec<String>> {
    if values.len() > max_items {
        return Err(ApiError::field(
            field,
            "length",
            format!("must have at most {max_items} items"),
        ));
    }
    values
        .iter()
        .enumerate()
        .map(|(i, value)| text(&format!("{field}[{i}]"), value, max))
        .collect()
}

/// Checks that `value` is between `min` and `max`.
pub fn range(field: &str, value: i32, min: i32, max: i32) -> ApiResult<i32> {
    if !(min..=max).contains(&value) {
        return Err(ApiError::field(
            field,
            "range",
            format!("must be between {min} and {max}"),
        ));
    }
    Ok(value)
}

/// The name of the unique constraint or index an insert or update ran into.
pub fn violated_unique(error: &sqlx::Error) -> Option<&str> {
    let db = error.as_database_error()?;
    if !db.is_unique_violation() {
        return None;
    }
    db.constraint()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_trimmed_and_measured_in_characters() {
        assert_eq!(text("a", "  oʻq ", 3).ok().as_deref(), Some("oʻq"));
        assert!(text("a", " ", 3).is_err());
        assert!(text("a", "oʻqi", 3).is_err());
        assert_eq!(optional_text("a", "  ", 3).ok().as_deref(), Some(""));
        assert!(optional_text("a", "abcd", 3).is_err());
        assert!(texts("a", &["x".to_owned(), "y".to_owned()], 1, 5).is_err());
        let Err(ApiError::Validation(errors)) = texts("a", &["x".to_owned(), String::new()], 2, 5)
        else {
            panic!("an empty item is refused")
        };
        assert_eq!(errors[0].field, "a[1]");
        assert!(range("a", 0, 1, 3).is_err());
        assert_eq!(range("a", 3, 1, 3).ok(), Some(3));
    }
}
