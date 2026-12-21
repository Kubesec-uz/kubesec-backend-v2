//! Seeded values and placeholders (step 13 contract, D-120). The orchestrator draws a session's
//! seeds once, when it provisions ([`draw`]), and stores them in `labs.session_seeds`; the
//! orchestrator (`setup`) and the checker (`checks`) put them into strings with [`fill`]; the
//! validator lists what a string uses with [`placeholders`].
//!
//! A placeholder is `{name}` where `name` is a bare lower-case identifier (`[a-z][a-z0-9_]*`).
//! `{{name}}` writes `{name}` literally. Any other brace is text as written, so manifests (`{ app:
//! web }`), Rego (`if {`) and JSON need no escaping.

use std::collections::BTreeMap;

use crate::template::SeedSpec;

/// Values the platform gives every session, besides its seeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Builtins {
    /// `{registry}`: host of the internal registry mirror (`KUBESEC_LABS_REGISTRY`).
    pub registry: String,
    /// `{session}`: the last 8 hex digits of the session id (its random part).
    pub session: String,
    /// `{shell_image}`: the track image the session's shell runs (`KUBESEC_LABS_SHELL_IMAGE`),
    /// for the workloads of a lab that need its tools, such as a Git server (D-187).
    pub shell_image: String,
}

impl Builtins {
    /// The built-ins of one session.
    /// The built-ins of one session, with the default shell image (see [`shell_image`]).
    pub fn new(registry: impl Into<String>, session: uuid::Uuid) -> Self {
        let registry = registry.into();
        let id = session.simple().to_string();
        Self {
            shell_image: shell_image(&registry, None),
            registry,
            session: id[id.len() - 8..].to_owned(),
        }
    }

    /// The same built-ins with another shell image.
    #[must_use]
    pub fn with_shell_image(mut self, image: impl Into<String>) -> Self {
        self.shell_image = image.into();
        self
    }

    fn get(&self, name: &str) -> Option<&str> {
        match name {
            "registry" => Some(&self.registry),
            "session" => Some(&self.session),
            "shell_image" => Some(&self.shell_image),
            _ => None,
        }
    }
}

/// The image of a k8s session's shell: `configured` (`KUBESEC_LABS_SHELL_IMAGE`, the track image
/// by digest) or, when that is unset or empty, the mirror's `alpine/k8s`.
pub fn shell_image(registry: &str, configured: Option<String>) -> String {
    configured
        .filter(|image| !image.is_empty())
        .unwrap_or_else(|| format!("{registry}/alpine/k8s:1.36.8"))
}

/// Names the platform gives every session.
pub const BUILTIN_NAMES: [&str; 3] = ["registry", "session", "shell_image"];

/// What is wrong with a seed or a placeholder.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SeedError {
    /// A `{…:…}` in a seed that is not a known generator, or has bad bounds.
    #[error(
        "{{{0}}} is not a seed generator ({{rand:N}}, {{hex:N}} with N 1-32, {{int:A-B}} with A <= B)"
    )]
    Generator(String),
    /// A placeholder that is neither a seed nor a built-in.
    #[error("{{{0}}} is not a seed of this template, nor registry, session or shell_image")]
    Unknown(String),
}

enum Piece<'a> {
    Text(&'a str),
    Placeholder(&'a str),
}

/// Splits a string into text and placeholders (see the module comment).
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        if let Some(name) = after
            .strip_prefix('{')
            .and_then(|inner| name_then(inner, "}}"))
        {
            // `{{name}}`: the text `{name}`.
            out.push(Piece::Text(&rest[..open]));
            out.push(Piece::Text(&rest[open + 1..open + 2 + name.len() + 1]));
            rest = &rest[open + 2 + name.len() + 2..];
        } else if let Some(name) = name_then(after, "}") {
            out.push(Piece::Text(&rest[..open]));
            out.push(Piece::Placeholder(name));
            rest = &rest[open + 1 + name.len() + 1..];
        } else {
            out.push(Piece::Text(&rest[..=open]));
            rest = after;
        }
    }
    out.push(Piece::Text(rest));
    out
}

/// The identifier at the start of `text` when `close` follows it.
fn name_then<'a>(text: &'a str, close: &str) -> Option<&'a str> {
    let end = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_lowercase() || (i > 0 && (c.is_ascii_digit() || c == '_'))))
        .map_or(text.len(), |(i, _)| i);
    (end > 0 && text[end..].starts_with(close)).then(|| &text[..end])
}

/// The placeholders a string uses, in order, repeated as often as they appear.
pub fn placeholders(text: &str) -> Vec<&str> {
    pieces(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Placeholder(name) => Some(name),
            Piece::Text(_) => None,
        })
        .collect()
}

/// `text` with every placeholder replaced.
pub fn fill(
    text: &str,
    seeds: &BTreeMap<String, String>,
    builtins: &Builtins,
) -> Result<String, SeedError> {
    let mut out = String::with_capacity(text.len());
    for piece in pieces(text) {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Placeholder(name) => match seeds.get(name).map(String::as_str) {
                Some(value) => out.push_str(value),
                None => out.push_str(
                    builtins
                        .get(name)
                        .ok_or_else(|| SeedError::Unknown(name.to_owned()))?,
                ),
            },
        }
    }
    Ok(out)
}

/// One generator of a seed spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Generator {
    Rand(usize),
    Hex(usize),
    Int(u64, u64),
}

/// Parses `{rand:N}`, `{hex:N}`, `{int:A-B}` (the text between the braces).
fn generator(inner: &str) -> Option<Generator> {
    let length = |n: &str| n.parse::<usize>().ok().filter(|n| (1..=32).contains(n));
    if let Some(n) = inner.strip_prefix("rand:") {
        return length(n).map(Generator::Rand);
    }
    if let Some(n) = inner.strip_prefix("hex:") {
        return length(n).map(Generator::Hex);
    }
    let (low, high) = inner.strip_prefix("int:")?.split_once('-')?;
    let (low, high) = (low.parse().ok()?, high.parse().ok()?);
    (low <= high).then_some(Generator::Int(low, high))
}

/// Walks a seed spec: text as written, generators drawn by `each`. A `{…:…}` that is not a valid
/// generator is an error; other braces are text.
fn walk(spec: &str, mut each: impl FnMut(Generator, &mut String)) -> Result<String, SeedError> {
    let mut out = String::with_capacity(spec.len());
    let mut rest = spec;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if after[..close].contains(':') && !after[..close].contains('{') => {
                let inner = &after[..close];
                let generator =
                    generator(inner).ok_or_else(|| SeedError::Generator(inner.to_owned()))?;
                each(generator, &mut out);
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// Whether a seed is drawn per session: it has at least one generator. A seed without one is the
/// same text in every session, so an answer built on it can be shared.
pub fn is_drawn(spec: &str) -> bool {
    let mut drawn = false;
    walk(spec, |_, _| drawn = true).is_ok() && drawn
}

/// Checks every seed spec of a template (for the validator).
pub fn check(specs: &BTreeMap<String, SeedSpec>) -> Result<(), (String, SeedError)> {
    for (name, spec) in specs {
        walk(spec, |_, _| ()).map_err(|error| (name.clone(), error))?;
    }
    Ok(())
}

/// Draws the seeds of one session.
pub fn draw(specs: &BTreeMap<String, SeedSpec>) -> Result<BTreeMap<String, String>, SeedError> {
    const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    const HEX: &[u8] = b"0123456789abcdef";
    specs
        .iter()
        .map(|(name, spec)| {
            let value = walk(spec, |generator, out| match generator {
                Generator::Rand(n) => (0..n)
                    .for_each(|_| out.push(char::from(UPPER[rand::random_range(0..UPPER.len())]))),
                Generator::Hex(n) => {
                    (0..n).for_each(|_| out.push(char::from(HEX[rand::random_range(0..HEX.len())])))
                }
                Generator::Int(low, high) => {
                    out.push_str(&rand::random_range(low..=high).to_string())
                }
            })?;
            Ok((name.clone(), value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeds() -> BTreeMap<String, String> {
        BTreeMap::from([("error_id".to_owned(), "ERR-AB12C".to_owned())])
    }

    fn builtins() -> Builtins {
        Builtins::new(
            "registry.lab:5000",
            uuid::Uuid::parse_str("0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b").unwrap(),
        )
    }

    #[test]
    fn placeholders_are_bare_lower_case_names() {
        let text = "id={error_id} image: {registry}/busybox pod-{session} \
                    labels: { app: web } if { x } {\"a\":{\"b\":1}} {{error_id}} {Error} {.status}";
        assert_eq!(
            placeholders(text),
            ["error_id", "registry", "session"],
            "flow maps, Rego, JSON, capitals and jsonpath stay text"
        );
        assert_eq!(
            fill(text, &seeds(), &builtins()).unwrap(),
            "id=ERR-AB12C image: registry.lab:5000/busybox pod-2e3f4a5b \
             labels: { app: web } if { x } {\"a\":{\"b\":1}} {error_id} {Error} {.status}"
        );
        assert_eq!(
            fill("{nope}", &seeds(), &builtins()),
            Err(SeedError::Unknown("nope".to_owned()))
        );
        assert_eq!(fill("{", &seeds(), &builtins()).unwrap(), "{");
        assert_eq!(fill("a}b{c", &seeds(), &builtins()).unwrap(), "a}b{c");
    }

    #[test]
    fn the_shell_image_defaults_to_the_mirrors_alpine_k8s() {
        assert_eq!(
            fill("{shell_image}", &seeds(), &builtins()).unwrap(),
            "registry.lab:5000/alpine/k8s:1.36.8"
        );
        let track = builtins().with_shell_image("10.0.0.2:5000/kubesec/lab-k8s@sha256:ab");
        assert_eq!(
            fill("{shell_image}", &seeds(), &track).unwrap(),
            "10.0.0.2:5000/kubesec/lab-k8s@sha256:ab"
        );
        assert_eq!(
            shell_image("r:5000", Some(String::new())),
            "r:5000/alpine/k8s:1.36.8",
            "empty is unset"
        );
    }

    #[test]
    fn seeds_are_drawn_from_their_generators() {
        let specs = BTreeMap::from([
            ("a".to_owned(), "ERR-{rand:5}".to_owned()),
            ("b".to_owned(), "{hex:8}".to_owned()),
            ("c".to_owned(), "port {int:30000-30010} {x}".to_owned()),
        ]);
        let drawn = draw(&specs).unwrap();
        let a = &drawn["a"];
        assert!(a.starts_with("ERR-") && a.len() == 9, "{a}");
        assert!(
            a[4..]
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        );
        assert!(drawn["b"].len() == 8 && drawn["b"].chars().all(|c| c.is_ascii_hexdigit()));
        let port: u32 = drawn["c"][5..10].parse().unwrap();
        assert!((30000..=30010).contains(&port) && drawn["c"].ends_with(" {x}"));
        assert_ne!(draw(&specs).unwrap()["b"], drawn["b"], "drawn per session");

        for bad in ["{rand:0}", "{rand:33}", "{hex:x}", "{int:5-1}", "{uuid:4}"] {
            let specs = BTreeMap::from([("s".to_owned(), bad.to_owned())]);
            assert!(
                matches!(check(&specs), Err((_, SeedError::Generator(_)))),
                "{bad}"
            );
            assert!(draw(&specs).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_seed_without_a_generator_is_not_drawn() {
        assert!(is_drawn("ERR-{rand:5}"));
        assert!(is_drawn("{int:1-9}"));
        assert!(!is_drawn("ERR-12345"), "the same in every session");
        assert!(!is_drawn("{ x }"), "braces as text");
        assert!(!is_drawn("{rand:0}"), "not a generator");
    }
}
