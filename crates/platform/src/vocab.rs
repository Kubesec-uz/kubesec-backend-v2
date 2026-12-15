//! Shared vocabulary: small enums several modules use, and a macro for enums stored as text.

/// Declares an enum whose variants map to fixed strings (database text and JSON), with
/// `as_str`, `FromStr`, `Display`, serde and OpenAPI schema support.
///
/// ```ignore
/// platform::string_enum! {
///     /// Lesson kind.
///     pub enum LessonKind { Video = "video", Lab = "lab" }
/// }
/// ```
#[macro_export]
macro_rules! string_enum {
    // `$value` is a `tt`, not a `literal`: derive macros get a `literal` wrapped in an invisible
    // group, and utoipa then documents the Rust variant name instead of the serialized value.
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $value:tt ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash,
            serde::Serialize, serde::Deserialize, utoipa::ToSchema
        )]
        $vis enum $name {
            $( $(#[$vmeta])* #[serde(rename = $value)] $variant ),+
        }

        impl $name {
            /// Every variant.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The stored/serialized form.
            pub fn as_str(&self) -> &'static str {
                match self { $($name::$variant => $value),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::vocab::UnknownVariant;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($value => Ok($name::$variant),)+
                    other => Err($crate::vocab::UnknownVariant {
                        kind: stringify!($name),
                        value: other.to_owned(),
                    }),
                }
            }
        }
    };
}

/// A string that is not a variant of the enum.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} value {value:?}")]
pub struct UnknownVariant {
    /// Enum name.
    pub kind: &'static str,
    /// The rejected value.
    pub value: String,
}

/// Parses a stored enum value; a bad value in the database is an internal error.
pub fn decode<T>(value: &str) -> anyhow::Result<T>
where
    T: std::str::FromStr<Err = UnknownVariant>,
{
    value.parse::<T>().map_err(anyhow::Error::from)
}

string_enum! {
    /// Subscription plan tier. Course access: `free` courses are open to everyone, `pro` courses
    /// need `pro` or `team`, `team` courses need `team`.
    pub enum Plan {
        /// Free tier.
        Free = "free",
        /// Individual paid tier.
        Pro = "pro",
        /// Team tier.
        Team = "team",
    }
}

impl Plan {
    /// True when a user on `self` may open content that requires `required`.
    pub fn includes(self, required: Plan) -> bool {
        match required {
            Plan::Free => true,
            Plan::Pro => matches!(self, Plan::Pro | Plan::Team),
            Plan::Team => matches!(self, Plan::Team),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_documents_the_serialized_values() {
        let schema = serde_json::to_value(<Plan as utoipa::PartialSchema>::schema()).unwrap();
        assert_eq!(schema["enum"], serde_json::json!(["free", "pro", "team"]));
        assert_eq!(schema["enum"], serde_json::to_value(Plan::ALL).unwrap());
    }

    #[test]
    fn plan_inclusion() {
        assert!(Plan::Free.includes(Plan::Free));
        assert!(!Plan::Free.includes(Plan::Pro));
        assert!(Plan::Pro.includes(Plan::Pro));
        assert!(!Plan::Pro.includes(Plan::Team));
        assert!(Plan::Team.includes(Plan::Pro));
    }

    #[test]
    fn string_enum_round_trips() {
        for plan in Plan::ALL {
            assert_eq!(plan.as_str().parse::<Plan>().ok(), Some(*plan));
        }
        assert!("gold".parse::<Plan>().is_err());
        assert_eq!(
            serde_json::to_string(&Plan::Pro).ok().as_deref(),
            Some("\"pro\"")
        );
    }
}
