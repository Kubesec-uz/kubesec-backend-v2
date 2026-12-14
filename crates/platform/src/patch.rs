//! JSON merge-patch style fields: absent = keep, `null` = clear, value = set.

use serde::{Deserialize, Deserializer};

/// Use with `#[serde(default, deserialize_with = "platform::patch::double_option")]` on an
/// `Option<Option<T>>` field: absent gives `None`, `null` gives `Some(None)`, a value gives
/// `Some(Some(v))`.
pub fn double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    #[derive(Debug, Deserialize)]
    struct Body {
        #[serde(default, deserialize_with = "super::double_option")]
        city: Option<Option<String>>,
    }

    #[test]
    fn absent_null_and_value() {
        let parse = |s: &str| serde_json::from_str::<Body>(s).map(|b| b.city).ok();
        assert_eq!(parse("{}"), Some(None));
        assert_eq!(parse(r#"{"city":null}"#), Some(Some(None)));
        assert_eq!(parse(r#"{"city":"x"}"#), Some(Some(Some("x".to_owned()))));
    }
}
