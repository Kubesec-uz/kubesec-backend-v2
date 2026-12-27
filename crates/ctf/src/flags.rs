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

/// The variable with the keys that `KUBESEC_CTF_FLAG_KEY` had before, comma-separated: what was
/// made with them still counts (D-264).
pub const OLD_FLAG_KEYS_VAR: &str = "KUBESEC_CTF_FLAG_KEYS_OLD";

/// Longest flag a learner may submit, in characters.
pub const MAX_FLAG_CHARS: usize = 512;
/// Longest regex pattern, in characters.
pub const MAX_REGEX_CHARS: usize = 500;
/// Largest compiled regex, in bytes (the `regex` crate's guard).
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// A key that flag hashes and dynamic flags are made with.
#[derive(Clone)]
pub struct FlagKey {
    key: hmac::Key,
    /// Names the key in what is stored: the first 8 hex digits of a hash of its own. It tells
    /// nothing about the key.
    id: String,
}

impl std::fmt::Debug for FlagKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FlagKey(..)")
    }
}

/// The error names the variable, never the value.
fn invalid(name: &str, reason: &str) -> ConfigError {
    ConfigError::Invalid {
        name: name.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Fewest different byte values in a production key. 32 random bytes have fewer less often than
/// once in 10^14; a repeated pattern always has.
const DISTINCT_BYTES_MIN: usize = 16;

/// Whether a key of the right length is an example rather than a random key: a repeated pattern,
/// or bytes that count up.
fn looks_like_an_example(key: &[u8; 32]) -> bool {
    let distinct: std::collections::BTreeSet<u8> = key.iter().copied().collect();
    distinct.len() < DISTINCT_BYTES_MIN
        || key
            .windows(2)
            .all(|pair| pair[1] == pair[0].wrapping_add(1))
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
        let key = hmac::Key::new(hmac::HMAC_SHA256, key);
        let id = hex(&hmac::sign(&key, b"key-id").as_ref()[..4]);
        Self { key, id }
    }

    /// The key in its text form: 64 hex digits, or base64 of 32 bytes.
    pub fn parse(text: &SecretString) -> Result<Self, ConfigError> {
        Self::bytes(FLAG_KEY_VAR, text).map(|key| Self::new(&key))
    }

    /// The 32 bytes of `text`, the value of the variable `name`.
    fn bytes(name: &str, text: &SecretString) -> Result<[u8; 32], ConfigError> {
        let wrong = || invalid(name, "must be 32 bytes as 64 hex digits or as base64");
        let text = text.expose_secret().trim();
        let bytes = if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            hex::decode(text).map_err(|_| wrong())?
        } else {
            base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|_| wrong())?
        };
        bytes.as_slice().try_into().map_err(|_| wrong())
    }

    /// `hmac-sha256(key, label | 0 | id | 0 | text)`.
    fn mac(&self, label: &str, id: Uuid, text: &[u8]) -> hmac::Tag {
        let mut context = hmac::Context::with_key(&self.key);
        context.update(label.as_bytes());
        context.update(&[0]);
        context.update(id.as_bytes());
        context.update(&[0]);
        context.update(text);
        context.sign()
    }

    /// `<key id>:<64 hex digits>`, the stored form of a keyed hash.
    fn stored(&self, label: &str, id: Uuid, text: &[u8]) -> String {
        format!("{}:{}", self.id, hex(self.mac(label, id, text).as_ref()))
    }

    /// Whether `stored` is what this key makes of `text`. A stored form without a key id is from
    /// before the ids (D-264).
    fn made(&self, stored: &str, label: &str, id: Uuid, text: &[u8]) -> bool {
        let made = self.stored(label, id, text);
        match stored.split_once(':') {
            Some(_) => same_hash(stored, &made),
            None => same_hash(stored, &made[self.id.len() + 1..]),
        }
    }

    /// The stored form of a value typed for `challenge`: a keyed hash of the normalised value,
    /// with the key's id. A static flag is stored like this, and so is every submission, so a
    /// leaked database does not allow guessing short flags offline.
    pub fn value_hash(&self, challenge: Uuid, normalised: &str) -> String {
        self.stored("static", challenge, normalised.as_bytes())
    }

    /// The flag of `user` for `challenge`: `KUBESEC{<32 hex>}`, the first 16 bytes of
    /// `hmac-sha256(key, "dynamic" | challenge | user)`.
    pub fn dynamic_flag(&self, challenge: Uuid, user: Uuid) -> SecretString {
        let tag = self.mac("dynamic", challenge, user.as_bytes());
        SecretString::from(format!("KUBESEC{{{}}}", hex(&tag.as_ref()[..16])))
    }

    /// The stored form of an event's invite code.
    pub fn invite_hash(&self, event: Uuid, code: &str) -> String {
        self.stored("invite", event, normalise_code(code).as_bytes())
    }
}

/// The keys of this server: the current one makes everything new, and what an earlier one made
/// still counts (D-264). Every key is tried whether or not one matched.
#[derive(Debug, Clone)]
pub struct FlagKeys {
    current: FlagKey,
    old: Vec<FlagKey>,
}

impl From<FlagKey> for FlagKeys {
    fn from(current: FlagKey) -> Self {
        Self::new(current, Vec::new())
    }
}

impl FlagKeys {
    /// The current key and the earlier ones.
    pub fn new(current: FlagKey, old: Vec<FlagKey>) -> Self {
        Self { current, old }
    }

    /// The keys of `KUBESEC_CTF_FLAG_KEY` and `KUBESEC_CTF_FLAG_KEYS_OLD`. Without the first,
    /// `None` (the routes that need flags then answer 503 `ctf-off`; there is no built-in key),
    /// and in production an error (D-263).
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        Self::from_values(
            platform::config::production()?,
            platform::config::optional_secret(FLAG_KEY_VAR)?.as_ref(),
            &platform::config::list(OLD_FLAG_KEYS_VAR)?
                .into_iter()
                .map(SecretString::from)
                .collect::<Vec<_>>(),
        )
    }

    fn from_values(
        production: bool,
        current: Option<&SecretString>,
        old: &[SecretString],
    ) -> Result<Option<Self>, ConfigError> {
        let Some(current) = current else {
            return if production {
                Err(invalid(
                    FLAG_KEY_VAR,
                    "is empty; production needs a key (scripts/ctf-key.sh makes one)",
                ))
            } else {
                Ok(None)
            };
        };
        let bytes = FlagKey::bytes(FLAG_KEY_VAR, current)?;
        if production && looks_like_an_example(&bytes) {
            return Err(invalid(
                FLAG_KEY_VAR,
                "is an example, not a random key; production needs a random one \
                 (scripts/ctf-key.sh makes one)",
            ));
        }
        let old = old
            .iter()
            .map(|text| FlagKey::bytes(OLD_FLAG_KEYS_VAR, text).map(|key| FlagKey::new(&key)))
            .collect::<Result<_, _>>()?;
        Ok(Some(Self::new(FlagKey::new(&bytes), old)))
    }

    /// The key that makes new hashes, flags and codes.
    pub fn current(&self) -> &FlagKey {
        &self.current
    }

    fn all(&self) -> impl Iterator<Item = &FlagKey> {
        std::iter::once(&self.current).chain(&self.old)
    }

    /// Whether `normalised` is the static flag stored as `stored`.
    pub fn is_static_flag(&self, stored: &str, challenge: Uuid, normalised: &str) -> bool {
        self.all().fold(false, |right, key| {
            right | key.made(stored, "static", challenge, normalised.as_bytes())
        })
    }

    /// Whether `normalised` is the dynamic flag of `user` under any of the keys: an environment
    /// that was started before a rotation holds the flag of the key of that time.
    pub fn is_dynamic_flag(
        &self,
        challenge: Uuid,
        user: Uuid,
        normalised: &str,
        case_sensitive: bool,
        trim: bool,
    ) -> bool {
        self.all().fold(false, |right, key| {
            let flag = key.dynamic_flag(challenge, user);
            let flag = normalise(flag.expose_secret(), case_sensitive, trim);
            // Hashes of one length are compared, whatever the length of what was typed.
            right
                | same_hash(
                    &key.value_hash(challenge, &flag),
                    &key.value_hash(challenge, normalised),
                )
        })
    }

    /// Whether `code` is the invite code stored as `stored`.
    pub fn is_invite(&self, stored: &str, event: Uuid, code: &str) -> bool {
        let code = normalise_code(code);
        self.all().fold(false, |right, key| {
            right | key.made(stored, "invite", event, code.as_bytes())
        })
    }

    /// Every form in which `normalised` can be stored for `challenge`: with the id of each key,
    /// and without one.
    pub fn stored_forms(&self, challenge: Uuid, normalised: &str) -> Vec<String> {
        self.all()
            .flat_map(|key| {
                let with_id = key.value_hash(challenge, normalised);
                let without = with_id[key.id.len() + 1..].to_owned();
                [with_id, without]
            })
            .collect()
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
        assert_eq!(hash.len(), "01234567:".len() + 64);
        assert_eq!(hash, key(1).value_hash(a, "KUBESEC{x}"));
        assert_ne!(hash, key(2).value_hash(a, "KUBESEC{x}"));
        assert_ne!(hash, key(1).value_hash(b, "KUBESEC{x}"));
        assert_ne!(hash, key(1).value_hash(a, "KUBESEC{y}"));
        assert!(same_hash(&hash, &key(1).value_hash(a, "KUBESEC{x}")));
        assert!(!same_hash(&hash, &hash[..70]));
        assert_ne!(key(1).invite_hash(a, "ABCD"), key(1).value_hash(a, "ABCD"));
        assert_eq!(
            key(1).invite_hash(a, "ab-cd "),
            key(1).invite_hash(a, "ABCD")
        );
    }

    #[test]
    fn what_an_earlier_key_made_still_counts() {
        let id = Uuid::from_u128(5);
        let user = Uuid::from_u128(6);
        let rotated = FlagKeys::new(key(2), vec![key(1)]);
        let without_old = FlagKeys::from(key(2));

        let stored = key(1).value_hash(id, "KUBESEC{x}");
        assert!(stored.starts_with(&key(1).id) && !stored.starts_with(&key(2).id));
        // As stored before the key ids.
        let legacy = stored[9..].to_owned();
        assert_eq!(legacy.len(), 64);
        for stored in [&stored, &legacy] {
            assert!(rotated.is_static_flag(stored, id, "KUBESEC{x}"));
            assert!(!rotated.is_static_flag(stored, id, "KUBESEC{y}"));
            assert!(!rotated.is_static_flag(stored, user, "KUBESEC{x}"));
            assert!(!without_old.is_static_flag(stored, id, "KUBESEC{x}"));
        }
        // A hash is only what the key it names made of the value.
        let forged = format!("{}:{legacy}", key(2).id);
        assert!(!rotated.is_static_flag(&forged, id, "KUBESEC{x}"));

        let invite = key(1).invite_hash(id, "ABCDE-FGHJK");
        for stored in [&invite[..], &invite[9..]] {
            assert!(rotated.is_invite(stored, id, "abcdefghjk"));
            assert!(!rotated.is_invite(stored, id, "abcdefghjz"));
            assert!(!without_old.is_invite(stored, id, "abcdefghjk"));
        }

        for by in [1, 2] {
            let flag = key(by).dynamic_flag(id, user);
            assert!(rotated.is_dynamic_flag(id, user, flag.expose_secret(), true, true));
            assert!(!rotated.is_dynamic_flag(id, id, flag.expose_secret(), true, true));
            let forms = rotated.stored_forms(id, flag.expose_secret());
            let recorded = key(by).value_hash(id, flag.expose_secret());
            assert!(forms.contains(&recorded) && forms.contains(&recorded[9..].to_owned()));
        }
        let old = key(1).dynamic_flag(id, user);
        assert!(!without_old.is_dynamic_flag(id, user, old.expose_secret(), true, true));
    }

    #[test]
    fn production_needs_a_random_key() {
        let text = |text: &str| SecretString::from(text.to_owned());
        let good: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(73).wrapping_add(41));
        let good = text(&hex(&good));
        let from = |production, current: Option<&SecretString>| {
            FlagKeys::from_values(production, current, &[])
        };
        assert!(matches!(from(false, None), Ok(None)));
        assert!(matches!(from(true, Some(&good)), Ok(Some(_))));
        assert!(from(true, None).is_err());
        let counting: Vec<u8> = (0..32).collect();
        for example in [
            hex(&counting),
            "ab".repeat(32),
            "0123456789abcdef".repeat(4),
            "0".repeat(64),
        ] {
            let refused = from(true, Some(&text(&example)));
            let Err(error) = refused else {
                panic!("{example} is taken in production")
            };
            let error = error.to_string();
            assert!(
                error.contains(FLAG_KEY_VAR) && !error.contains(&example),
                "{error}"
            );
            // Development takes any key of the right size.
            assert!(matches!(from(false, Some(&text(&example))), Ok(Some(_))));
        }
        for bad in ["change-me", "change-me-flag-key", "short", &"ab".repeat(31)] {
            for production in [true, false] {
                let Err(error) = from(production, Some(&text(bad))) else {
                    panic!("{bad} is taken")
                };
                let error = error.to_string();
                assert!(
                    error.contains(FLAG_KEY_VAR) && !error.contains(bad),
                    "{error}"
                );
            }
        }
        // An earlier key that cannot be read stops the start too, and is named as such.
        let refused = FlagKeys::from_values(true, Some(&good), &[text("short")]);
        assert!(refused.is_err_and(|e| e.to_string().contains(OLD_FLAG_KEYS_VAR)));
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
