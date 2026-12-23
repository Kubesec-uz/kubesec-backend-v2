//! Flags (D-230). Nothing here stores or returns a plain flag: a static flag is a keyed hash, a
//! dynamic flag is derived from the key each time it is needed, and every comparison is in
//! constant time on fixed-length hashes.

use std::fmt::Write as _;

use aws_lc_rs::hmac;
use base64::Engine as _;
use platform::config::ConfigError;
use secrecy::{ExposeSecret as _, SecretString};
use subtle::ConstantTimeEq as _;
use uuid::Uuid;

/// The variable with the flag key: 32 random bytes as 64 hex digits or as base64
/// (`openssl rand -hex 32`).
pub const FLAG_KEY_VAR: &str = "KUBESEC_CTF_FLAG_KEY";

/// Longest flag a learner may submit, in characters.
pub const MAX_FLAG_CHARS: usize = 512;
/// Longest regex pattern, in characters.
pub const MAX_REGEX_CHARS: usize = 500;
/// Largest compiled regex, in bytes (the `regex` crate's guard).
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// The key that every flag hash and every dynamic flag is made with.
#[derive(Clone)]
pub struct FlagKey(hmac::Key);

impl std::fmt::Debug for FlagKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FlagKey(..)")
    }
}

fn invalid_key() -> ConfigError {
    ConfigError::Invalid {
        name: FLAG_KEY_VAR.to_owned(),
        reason: "must be 32 bytes as 64 hex digits or as base64".to_owned(),
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

impl FlagKey {
    /// A key over 32 bytes.
    pub fn new(key: &[u8; 32]) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, key))
    }

    /// The key in its text form: 64 hex digits, or base64 of 32 bytes.
    pub fn parse(text: &SecretString) -> Result<Self, ConfigError> {
        let text = text.expose_secret().trim();
        let bytes = if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            hex::decode(text).map_err(|_| invalid_key())?
        } else {
            base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|_| invalid_key())?
        };
        let key: [u8; 32] = bytes.as_slice().try_into().map_err(|_| invalid_key())?;
        Ok(Self::new(&key))
    }

    /// The key of this server, or `None` when `KUBESEC_CTF_FLAG_KEY` is not set (the routes that
    /// need flags then answer 503 `ctf-off`; there is no built-in key).
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        match platform::config::optional_secret(FLAG_KEY_VAR)? {
            Some(text) => Self::parse(&text).map(Some),
            None => Ok(None),
        }
    }

    /// `hmac-sha256(key, label | 0 | id | 0 | text)`.
    fn mac(&self, label: &str, id: Uuid, text: &[u8]) -> hmac::Tag {
        let mut context = hmac::Context::with_key(&self.0);
        context.update(label.as_bytes());
        context.update(&[0]);
        context.update(id.as_bytes());
        context.update(&[0]);
        context.update(text);
        context.sign()
    }

    /// The stored form of a value typed for `challenge`: hex of a keyed hash of the normalised
    /// value. A static flag is stored like this, and so is every submission, so a leaked database
    /// does not allow guessing short flags offline.
    pub fn value_hash(&self, challenge: Uuid, normalised: &str) -> String {
        hex(self
            .mac("static", challenge, normalised.as_bytes())
            .as_ref())
    }

    /// The flag of `user` for `challenge`: `KUBESEC{<32 hex>}`, the first 16 bytes of
    /// `hmac-sha256(key, "dynamic" | challenge | user)`.
    pub fn dynamic_flag(&self, challenge: Uuid, user: Uuid) -> SecretString {
        let tag = self.mac("dynamic", challenge, user.as_bytes());
        SecretString::from(format!("KUBESEC{{{}}}", hex(&tag.as_ref()[..16])))
    }

    /// The stored form of an event's invite code.
    pub fn invite_hash(&self, event: Uuid, code: &str) -> String {
        hex(self
            .mac("invite", event, normalise_code(code).as_bytes())
            .as_ref())
    }
}

/// An invite or team code as compared: without spaces and hyphens, upper case.
pub fn normalise_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}

/// A flag as hashed and compared: trimmed when `trim`, lower case when not `case_sensitive`.
pub fn normalise(flag: &str, case_sensitive: bool, trim: bool) -> String {
    let flag = if trim { flag.trim() } else { flag };
    if case_sensitive {
        flag.to_owned()
    } else {
        flag.to_lowercase()
    }
}

/// Whether two stored hashes are the same, in constant time.
pub fn same_hash(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// A flag pattern compiled to match the whole flag: anchored on both ends, size limited,
/// case-insensitive when the flag is.
pub fn compile_regex(pattern: &str, case_sensitive: bool) -> Result<regex::Regex, String> {
    if pattern.is_empty() || pattern.chars().count() > MAX_REGEX_CHARS {
        return Err(format!(
            "the pattern must have 1 to {MAX_REGEX_CHARS} characters"
        ));
    }
    regex::RegexBuilder::new(&format!(r"\A(?:{pattern})\z"))
        .case_insensitive(!case_sensitive)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|error| match error {
            regex::Error::CompiledTooBig(_) => "the pattern is too large".to_owned(),
            other => other.to_string(),
        })
}

/// A new code of `length` characters from an alphabet without look-alikes (no 0, O, 1, I, L).
pub fn random_code(length: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    (0..length)
        .map(|_| char::from(ALPHABET[rand::random_range(0..ALPHABET.len())]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> FlagKey {
        FlagKey::new(&[byte; 32])
    }

    #[test]
    fn the_key_reads_hex_and_base64_and_nothing_else() {
        let hex_text = SecretString::from("ab".repeat(32));
        let base64_text =
            SecretString::from(base64::engine::general_purpose::STANDARD.encode([0xab_u8; 32]));
        let (Ok(a), Ok(b)) = (FlagKey::parse(&hex_text), FlagKey::parse(&base64_text)) else {
            panic!("both forms are read")
        };
        let id = Uuid::nil();
        assert_eq!(a.value_hash(id, "x"), b.value_hash(id, "x"));
        for bad in ["", "short", &"ab".repeat(31), &"zz".repeat(32)] {
            assert!(
                FlagKey::parse(&SecretString::from(bad.to_owned())).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn hashes_depend_on_the_key_the_challenge_and_the_value() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let hash = key(1).value_hash(a, "KUBESEC{x}");
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, key(1).value_hash(a, "KUBESEC{x}"));
        assert_ne!(hash, key(2).value_hash(a, "KUBESEC{x}"));
        assert_ne!(hash, key(1).value_hash(b, "KUBESEC{x}"));
        assert_ne!(hash, key(1).value_hash(a, "KUBESEC{y}"));
        assert!(same_hash(&hash, &key(1).value_hash(a, "KUBESEC{x}")));
        assert!(!same_hash(&hash, &hash[..63]));
        assert_ne!(key(1).invite_hash(a, "ABCD"), key(1).value_hash(a, "ABCD"));
        assert_eq!(
            key(1).invite_hash(a, "ab-cd "),
            key(1).invite_hash(a, "ABCD")
        );
    }

    #[test]
    fn dynamic_flags_differ_per_user_and_challenge() {
        let (c, u1, u2) = (Uuid::from_u128(7), Uuid::from_u128(1), Uuid::from_u128(2));
        let flag = key(3).dynamic_flag(c, u1);
        let text = flag.expose_secret();
        assert_eq!(text.len(), "KUBESEC{}".len() + 32);
        assert!(text.starts_with("KUBESEC{") && text.ends_with('}'));
        assert!(text[8..40].bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(text, key(3).dynamic_flag(c, u1).expose_secret());
        assert_ne!(text, key(3).dynamic_flag(c, u2).expose_secret());
        assert_ne!(text, key(3).dynamic_flag(u1, u1).expose_secret());
        assert_ne!(text, key(4).dynamic_flag(c, u1).expose_secret());
    }

    #[test]
    fn flags_are_normalised_as_the_challenge_says() {
        assert_eq!(normalise("  Flag{A} \n", true, true), "Flag{A}");
        assert_eq!(normalise("  Flag{A} ", true, false), "  Flag{A} ");
        assert_eq!(normalise(" Flag{A}", false, true), "flag{a}");
    }

    #[test]
    fn patterns_match_the_whole_flag_only() {
        let Ok(regex) = compile_regex(r"KUBESEC\{[0-9]{4}\}", true) else {
            panic!("a valid pattern")
        };
        assert!(regex.is_match("KUBESEC{1234}"));
        assert!(!regex.is_match("xKUBESEC{1234}"));
        assert!(!regex.is_match("KUBESEC{1234}\n"));
        assert!(!regex.is_match("kubesec{1234}"));
        // An alternation stays inside the anchors.
        let Ok(either) = compile_regex("a|b", false) else {
            panic!("a valid pattern")
        };
        assert!(either.is_match("A") && !either.is_match("ab"));
        assert!(compile_regex("(", true).is_err());
        assert!(compile_regex("", true).is_err());
        assert!(compile_regex(&"a".repeat(MAX_REGEX_CHARS + 1), true).is_err());
        assert!(compile_regex(r"(\w{1000}){1000}", true).is_err());
    }

    #[test]
    fn codes_use_the_clear_alphabet() {
        let code = random_code(10);
        assert_eq!(code.len(), 10);
        assert!(!code.contains(['0', 'O', '1', 'I', 'L']));
        assert_ne!(code, random_code(10));
    }
}
