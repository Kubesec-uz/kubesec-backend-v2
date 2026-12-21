//! Texts for people in three languages (D-200): every sentence the backend writes for a person
//! (problem titles and details, field messages, notifications, e-mails, CSV headers, certificate
//! PDFs) is a [`Text`] with an Uzbek source and Russian and English translations.
//!
//! Each module declares its texts with [`texts!`](crate::texts) in its own `texts.rs`: one
//! function per text, whose parameters are the text's arguments, so a call cannot leave one out.
//! A [`Msg`] is a text with its arguments; it becomes a sentence only when the reader's language
//! is known ([`Msg::render`]).
//!
//! Templates are ICU MessageFormat, the subset the frontend's catalogues use: `{name}`,
//! `{count, plural, one {# dars} other {# dars}}` (with `=N` cases and `#`), and
//! `{name, select, a {…} other {…}}`. A quote (`'`) escapes `{`, `}` and `#` as ICU's
//! "double optional" apostrophe mode does; elsewhere it is printed. [`check`] proves the
//! templates parse, use exactly the declared arguments in every language, and have every plural
//! form the language needs.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::{self, Write as _};

use time::{OffsetDateTime, UtcOffset};

use crate::i18n::{Locale, PluralCategory, plural_category};

/// Tashkent's offset (UTC+5, no daylight saving): dates and times are printed in it.
pub const TASHKENT: UtcOffset = time::macros::offset!(+5);

/// One text in the three languages. Declared with [`texts!`](crate::texts), never by hand.
#[derive(Debug, PartialEq, Eq)]
pub struct Text {
    /// Stable key, `<module>.<kebab-case>`.
    pub key: &'static str,
    /// The argument names every template must use, in declaration order.
    pub args: &'static [&'static str],
    /// Uzbek (Latin script): the source of meaning.
    pub uz: &'static str,
    /// Russian (machine draft until proofread).
    pub ru: &'static str,
    /// English (machine draft until proofread).
    pub en: &'static str,
    /// Where a person sees it (the declaration's doc comment).
    pub place: &'static str,
    /// The crate that declares it.
    pub module: &'static str,
}

impl Text {
    /// The template of one language.
    pub fn template(&self, locale: Locale) -> &'static str {
        match locale {
            Locale::Uz => self.uz,
            Locale::Ru => self.ru,
            Locale::En => self.en,
        }
    }
}

/// Declares a module's texts: one function per text, returning a [`Msg`], and `ALL`, the list
/// the completeness test and the review files read. Every text has a doc comment (where a
/// person sees it), a key, and its three templates; a missing language does not compile.
///
/// ```ignore
/// platform::texts! {
///     /// Problem detail: `POST /api/v1/labs/{id}/sessions` while the queue is full.
///     queue_full(minutes) = "labs.queue-full" {
///         uz: "Navbat toʻla. {minutes} daqiqadan keyin urinib koʻring.",
///         ru: "Очередь заполнена. Попробуйте через {minutes, plural, one {# минуту} few {# минуты} many {# минут} other {# минуты}}.",
///         en: "The queue is full. Try again in {minutes, plural, one {# minute} other {# minutes}}.",
///     }
/// }
/// ```
///
/// Each crate's unit tests check its texts ([`check`]).
#[macro_export]
macro_rules! texts {
    ($(
        $(#[doc = $doc:literal])+
        $name:ident ( $($arg:ident),* $(,)? ) = $key:literal {
            uz: $uz:literal,
            ru: $ru:literal,
            en: $en:literal $(,)?
        }
    )*) => {
        $(
            #[doc(hidden)]
            #[allow(non_snake_case, missing_docs)]
            pub mod $name {
                pub static TEXT: $crate::text::Text = $crate::text::Text {
                    key: $key,
                    args: &[$(stringify!($arg)),*],
                    uz: $uz,
                    ru: $ru,
                    en: $en,
                    place: concat!($($doc),+),
                    module: env!("CARGO_PKG_NAME"),
                };
            }

            $(#[doc = $doc])+
            #[must_use]
            pub fn $name($($arg: impl Into<$crate::text::Arg>),*) -> $crate::text::Msg {
                $crate::text::Msg::new(&$name::TEXT, vec![$((stringify!($arg), $arg.into())),*])
            }
        )*

        /// Every text of this module (the completeness test and the review files read it).
        pub static ALL: &[&$crate::text::Text] = &[$(&$name::TEXT),*];

        #[cfg(test)]
        mod texts_are_complete {
            #[test]
            fn every_text_parses_and_matches_in_every_language() {
                let problems = $crate::text::check(super::ALL);
                assert!(problems.is_empty(), "{}", problems.join("\n"));
            }
        }
    };
}

/// An argument of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// Printed as it is: names, titles, codes, commands. Never translated.
    Str(Cow<'static, str>),
    /// A whole number, written the reader's way (`1 250`, `1,250`); also the count of a plural.
    Int(i64),
    /// Another text, in the reader's language (a plan's name, a resource).
    Msg(Box<Msg>),
    /// A sum in tiyin, as money (`149 000 soʻm`, `149 000 сум`, `UZS 149,000`).
    Money(i64),
    /// A day in Tashkent (`21.12.2026`, `21/12/2026` in English).
    Date(OffsetDateTime),
    /// A day and time in Tashkent (`21.12.2026 09:05`).
    DateTime(OffsetDateTime),
}

impl Arg {
    /// A sum in tiyin.
    pub fn money(tiyin: i64) -> Self {
        Self::Money(tiyin)
    }

    /// A day in Tashkent.
    pub fn date(at: OffsetDateTime) -> Self {
        Self::Date(at)
    }

    /// A day and time in Tashkent.
    pub fn date_time(at: OffsetDateTime) -> Self {
        Self::DateTime(at)
    }

    fn render(&self, locale: Locale) -> Cow<'_, str> {
        match self {
            Self::Str(s) => Cow::Borrowed(s.as_ref()),
            Self::Int(n) => Cow::Owned(number(locale, *n)),
            Self::Msg(m) => Cow::Owned(m.render(locale)),
            Self::Money(tiyin) => Cow::Owned(money(locale, *tiyin)),
            Self::Date(at) => Cow::Owned(date(locale, *at)),
            Self::DateTime(at) => Cow::Owned(date_time(locale, *at)),
        }
    }
}

impl From<&str> for Arg {
    fn from(value: &str) -> Self {
        Self::Str(Cow::Owned(value.to_owned()))
    }
}

impl From<String> for Arg {
    fn from(value: String) -> Self {
        Self::Str(Cow::Owned(value))
    }
}

impl From<&String> for Arg {
    fn from(value: &String) -> Self {
        Self::Str(Cow::Owned(value.clone()))
    }
}

impl From<Msg> for Arg {
    fn from(value: Msg) -> Self {
        Self::Msg(Box::new(value))
    }
}

macro_rules! int_arg {
    ($($t:ty),*) => {$(
        impl From<$t> for Arg {
            fn from(value: $t) -> Self {
                Self::Int(i64::from(value))
            }
        }
    )*};
}
int_arg!(i8, i16, i32, i64, u8, u16, u32);

impl From<usize> for Arg {
    fn from(value: usize) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<u64> for Arg {
    fn from(value: u64) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

/// A text with its arguments; a sentence once the reader's language is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    text: &'static Text,
    args: Vec<(&'static str, Arg)>,
}

impl Msg {
    /// A text with its arguments (the functions [`texts!`](crate::texts) declares call this).
    pub fn new(text: &'static Text, args: Vec<(&'static str, Arg)>) -> Self {
        Self { text, args }
    }

    /// The text's key.
    pub fn key(&self) -> &'static str {
        self.text.key
    }

    /// The text.
    pub fn text(&self) -> &'static Text {
        self.text
    }

    /// The sentence in `locale`.
    pub fn render(&self, locale: Locale) -> String {
        let template = self.text.template(locale);
        match parse(template) {
            Ok(nodes) => {
                let mut out = String::with_capacity(template.len() + 16);
                self.write(&nodes, locale, None, &mut out);
                out
            }
            // `check` keeps this from happening; the raw template is better than nothing.
            Err(error) => {
                tracing::error!(key = self.text.key, %locale, %error, "text does not parse");
                template.to_owned()
            }
        }
    }

    fn arg(&self, name: &str) -> Option<&Arg> {
        self.args.iter().find(|(n, _)| *n == name).map(|(_, a)| a)
    }

    fn write(&self, nodes: &[Node<'_>], locale: Locale, count: Option<i64>, out: &mut String) {
        for node in nodes {
            match node {
                Node::Literal(text) => out.push_str(text),
                Node::Hash => match count {
                    Some(n) => out.push_str(&number(locale, n)),
                    None => out.push('#'),
                },
                Node::Arg(name) => match self.arg(name) {
                    Some(value) => out.push_str(&value.render(locale)),
                    None => {
                        tracing::error!(key = self.text.key, arg = name, "text argument missing");
                        let _ = write!(out, "{{{name}}}");
                    }
                },
                Node::Plural { arg, cases } => {
                    let n = match self.arg(arg) {
                        Some(Arg::Int(n)) => *n,
                        _ => {
                            tracing::error!(key = self.text.key, arg, "plural needs a number");
                            0
                        }
                    };
                    let category = plural_category(locale, n.unsigned_abs());
                    let exact = cases
                        .iter()
                        .find(|(selector, _)| *selector == Selector::Exact(n));
                    let chosen = exact
                        .or_else(|| {
                            cases
                                .iter()
                                .find(|(s, _)| *s == Selector::Category(category))
                        })
                        .or_else(|| {
                            cases
                                .iter()
                                .find(|(s, _)| *s == Selector::Category(PluralCategory::Other))
                        });
                    if let Some((_, body)) = chosen {
                        self.write(body, locale, Some(n), out);
                    }
                }
                Node::Select { arg, cases } => {
                    let value = match self.arg(arg) {
                        Some(Arg::Str(s)) => s.as_ref(),
                        _ => "",
                    };
                    let chosen = cases
                        .iter()
                        .find(|(key, _)| *key == value)
                        .or_else(|| cases.iter().find(|(key, _)| *key == "other"));
                    if let Some((_, body)) = chosen {
                        self.write(body, locale, count, out);
                    }
                }
            }
        }
    }
}

/// A [`Msg`] kept for later (a JSON column, a stored check result): its key and its arguments, so
/// whoever reads it renders it in the reader's language then (D-203). Turn it back with
/// [`StoredMsg::resolve`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredMsg {
    /// The text's key.
    pub key: String,
    /// The arguments by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub args: BTreeMap<String, StoredArg>,
}

/// An argument of a [`StoredMsg`] (JSON: `{"str": "…"}`, `{"int": 5}`, `{"msg": {…}}`,
/// `{"money": 14900000}`, `{"date": "<RFC 3339>"}`, `{"dateTime": "<RFC 3339>"}`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum StoredArg {
    Str(String),
    Int(i64),
    Msg(StoredMsg),
    Money(i64),
    Date(#[serde(with = "time::serde::rfc3339")] OffsetDateTime),
    DateTime(#[serde(with = "time::serde::rfc3339")] OffsetDateTime),
}

impl Msg {
    /// The form to store.
    pub fn to_stored(&self) -> StoredMsg {
        StoredMsg {
            key: self.text.key.to_owned(),
            args: self
                .args
                .iter()
                .map(|(name, arg)| {
                    let arg = match arg {
                        Arg::Str(s) => StoredArg::Str(s.to_string()),
                        Arg::Int(n) => StoredArg::Int(*n),
                        Arg::Msg(m) => StoredArg::Msg(m.to_stored()),
                        Arg::Money(tiyin) => StoredArg::Money(*tiyin),
                        Arg::Date(at) => StoredArg::Date(*at),
                        Arg::DateTime(at) => StoredArg::DateTime(*at),
                    };
                    ((*name).to_owned(), arg)
                })
                .collect(),
        }
    }
}

impl StoredMsg {
    /// The message again, looking its text (and its nested texts) up in `texts`, the `ALL` lists
    /// of the modules that may have written it. `None` when the key is unknown or the arguments
    /// no longer match (a text renamed or changed since): the caller shows what it stored.
    pub fn resolve(&self, texts: &[&'static [&'static Text]]) -> Option<Msg> {
        let text = texts
            .iter()
            .flat_map(|list| list.iter())
            .find(|text| text.key == self.key)?;
        if self.args.len() != text.args.len() {
            return None;
        }
        let args = text
            .args
            .iter()
            .map(|name| {
                let arg = match self.args.get(*name)? {
                    StoredArg::Str(s) => Arg::Str(Cow::Owned(s.clone())),
                    StoredArg::Int(n) => Arg::Int(*n),
                    StoredArg::Msg(m) => Arg::Msg(Box::new(m.resolve(texts)?)),
                    StoredArg::Money(tiyin) => Arg::Money(*tiyin),
                    StoredArg::Date(at) => Arg::Date(*at),
                    StoredArg::DateTime(at) => Arg::DateTime(*at),
                };
                Some((*name, arg))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Msg::new(text, args))
    }
}

/// English, for logs (the people who read logs read English).
impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(Locale::En))
    }
}

// ---------------------------------------------------------------------------------------------
// Numbers, money and dates, as the frontend's `@kubesec/i18n` formatters write them (Intl with
// uz-Latn-UZ, ru-RU, en-GB): the reader never sees a number written by hand.

/// The no-break space Intl groups digits with in Uzbek and Russian.
const NBSP: char = '\u{a0}';

fn grouped(digits: &str, separator: char) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

/// A whole number: `1 234 567` (uz, ru: no-break spaces), `1,234,567` (en).
pub fn number(locale: Locale, n: i64) -> String {
    let separator = match locale {
        Locale::Uz | Locale::Ru => NBSP,
        Locale::En => ',',
    };
    let sign = if n < 0 { "-" } else { "" };
    format!(
        "{sign}{}",
        grouped(&n.unsigned_abs().to_string(), separator)
    )
}

/// A sum in tiyin: `149 000 soʻm` (uz), `149 000 сум` (ru), `UZS 149,000` (en). Tiyin are shown
/// only when there are some (`1 250,50 soʻm`, `UZS 1,250.50`).
pub fn money(locale: Locale, tiyin: i64) -> String {
    let whole = number(locale, tiyin / 100);
    let whole = if tiyin < 0 && tiyin / 100 == 0 {
        format!("-{whole}")
    } else {
        whole
    };
    let cents = (tiyin % 100).unsigned_abs();
    let decimal = if locale == Locale::En { '.' } else { ',' };
    let amount = if cents == 0 {
        whole
    } else {
        format!("{whole}{decimal}{cents:02}")
    };
    match locale {
        Locale::Uz => format!("{amount}{NBSP}soʻm"),
        Locale::Ru => format!("{amount}{NBSP}сум"),
        Locale::En => format!("UZS{NBSP}{amount}"),
    }
}

/// A day in Tashkent: `21.12.2026` (uz, ru), `21/12/2026` (en).
pub fn date(locale: Locale, at: OffsetDateTime) -> String {
    let local = at.to_offset(TASHKENT);
    let separator = if locale == Locale::En { '/' } else { '.' };
    format!(
        "{:02}{separator}{:02}{separator}{}",
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

/// A day and time in Tashkent, 24-hour clock: `21.12.2026 09:05`.
pub fn date_time(locale: Locale, at: OffsetDateTime) -> String {
    let local = at.to_offset(TASHKENT);
    format!(
        "{} {:02}:{:02}",
        date(locale, at),
        local.hour(),
        local.minute()
    )
}

// ---------------------------------------------------------------------------------------------
// The template language

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selector {
    Exact(i64),
    Category(PluralCategory),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node<'a> {
    Literal(Cow<'a, str>),
    Arg(&'a str),
    /// `#` inside a plural case: the count.
    Hash,
    Plural {
        arg: &'a str,
        cases: Vec<(Selector, Vec<Node<'a>>)>,
    },
    Select {
        arg: &'a str,
        cases: Vec<(&'a str, Vec<Node<'a>>)>,
    },
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

fn parse(template: &str) -> Result<Vec<Node<'_>>, String> {
    let mut parser = Parser {
        src: template,
        pos: 0,
    };
    let nodes = parser.message(false)?;
    if parser.pos < template.len() {
        return Err(format!("unexpected `}}` at byte {}", parser.pos));
    }
    Ok(nodes)
}

fn category_name(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::One => "one",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

fn category(word: &str) -> Option<PluralCategory> {
    Some(match word {
        "one" => PluralCategory::One,
        "few" => PluralCategory::Few,
        "many" => PluralCategory::Many,
        "other" => PluralCategory::Other,
        _ => return None,
    })
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn word(&mut self) -> Result<&'a str, String> {
        self.skip_space();
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '=')
        {
            self.bump();
        }
        if self.pos == start {
            return Err(format!("expected a name at byte {start}"));
        }
        let word = &self.src[start..self.pos];
        self.skip_space();
        Ok(word)
    }

    fn expect(&mut self, wanted: char) -> Result<(), String> {
        self.skip_space();
        match self.bump() {
            Some(c) if c == wanted => Ok(()),
            Some(c) => Err(format!(
                "expected `{wanted}`, found `{c}` at byte {}",
                self.pos
            )),
            None => Err(format!("expected `{wanted}`, found the end")),
        }
    }

    /// Text up to the `}` that closes the enclosing case (not consumed) or the end.
    fn message(&mut self, in_plural: bool) -> Result<Vec<Node<'a>>, String> {
        let mut nodes = Vec::new();
        let mut literal = String::new();
        while let Some(c) = self.peek() {
            match c {
                '}' => break,
                '{' => {
                    if !literal.is_empty() {
                        nodes.push(Node::Literal(Cow::Owned(std::mem::take(&mut literal))));
                    }
                    self.bump();
                    nodes.push(self.argument()?);
                }
                '#' if in_plural => {
                    self.bump();
                    if !literal.is_empty() {
                        nodes.push(Node::Literal(Cow::Owned(std::mem::take(&mut literal))));
                    }
                    nodes.push(Node::Hash);
                }
                '\'' => {
                    self.bump();
                    let next = self.peek();
                    if next == Some('\'') {
                        self.bump();
                        literal.push('\'');
                    } else if matches!(next, Some('{' | '}')) || (in_plural && next == Some('#')) {
                        // Quoted text up to the next lone quote.
                        loop {
                            match self.bump() {
                                None => return Err("unclosed quote".to_owned()),
                                Some('\'') if self.peek() == Some('\'') => {
                                    self.bump();
                                    literal.push('\'');
                                }
                                Some('\'') => break,
                                Some(other) => literal.push(other),
                            }
                        }
                    } else {
                        literal.push('\'');
                    }
                }
                other => {
                    self.bump();
                    literal.push(other);
                }
            }
        }
        if !literal.is_empty() {
            nodes.push(Node::Literal(Cow::Owned(literal)));
        }
        Ok(nodes)
    }

    /// After `{`: `name}`, `name, plural, …}` or `name, select, …}`.
    fn argument(&mut self) -> Result<Node<'a>, String> {
        let name = self.word()?;
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("bad argument name `{name}`"));
        }
        match self.bump() {
            Some('}') => Ok(Node::Arg(name)),
            Some(',') => {
                let kind = self.word()?;
                self.expect(',')?;
                match kind {
                    "plural" => {
                        let mut cases = Vec::new();
                        loop {
                            self.skip_space();
                            if self.peek() == Some('}') {
                                self.bump();
                                break;
                            }
                            let key = self.word()?;
                            let selector = if let Some(n) = key.strip_prefix('=') {
                                Selector::Exact(
                                    n.parse().map_err(|_| format!("bad plural case `{key}`"))?,
                                )
                            } else {
                                Selector::Category(
                                    category(key)
                                        .ok_or_else(|| format!("unknown plural case `{key}`"))?,
                                )
                            };
                            if cases.iter().any(|(s, _)| *s == selector) {
                                return Err(format!("plural case `{key}` twice"));
                            }
                            self.expect('{')?;
                            let body = self.message(true)?;
                            self.expect('}')?;
                            cases.push((selector, body));
                        }
                        Ok(Node::Plural { arg: name, cases })
                    }
                    "select" => {
                        let mut cases = Vec::new();
                        loop {
                            self.skip_space();
                            if self.peek() == Some('}') {
                                self.bump();
                                break;
                            }
                            let key = self.word()?;
                            if cases.iter().any(|(k, _)| *k == key) {
                                return Err(format!("select case `{key}` twice"));
                            }
                            self.expect('{')?;
                            let body = self.message(false)?;
                            self.expect('}')?;
                            cases.push((key, body));
                        }
                        Ok(Node::Select { arg: name, cases })
                    }
                    other => Err(format!("unsupported argument type `{other}`")),
                }
            }
            Some(c) => Err(format!("unexpected `{c}` in argument `{name}`")),
            None => Err(format!("unclosed argument `{name}`")),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The check

/// What a template uses: argument names, and the plural cases of each plural.
#[derive(Default)]
struct Usage<'a> {
    args: BTreeSet<&'a str>,
    plurals: Vec<(&'a str, BTreeSet<&'static str>)>,
    selects_without_other: Vec<&'a str>,
}

fn usage<'a>(nodes: &[Node<'a>], into: &mut Usage<'a>) {
    for node in nodes {
        match node {
            Node::Literal(_) | Node::Hash => {}
            Node::Arg(name) => {
                into.args.insert(name);
            }
            Node::Plural { arg, cases } => {
                into.args.insert(arg);
                let categories = cases
                    .iter()
                    .filter_map(|(s, _)| match s {
                        Selector::Category(c) => Some(category_name(*c)),
                        Selector::Exact(_) => None,
                    })
                    .collect();
                into.plurals.push((arg, categories));
                for (_, body) in cases {
                    usage(body, into);
                }
            }
            Node::Select { arg, cases } => {
                into.args.insert(arg);
                if !cases.iter().any(|(k, _)| *k == "other") {
                    into.selects_without_other.push(arg);
                }
                for (_, body) in cases {
                    usage(body, into);
                }
            }
        }
    }
}

/// The plural cases a language's plurals must have, exactly (`=N` cases may be added).
pub fn plural_forms(locale: Locale) -> &'static [PluralCategory] {
    match locale {
        Locale::Uz => &[PluralCategory::Other],
        Locale::Ru => &[
            PluralCategory::One,
            PluralCategory::Few,
            PluralCategory::Many,
            PluralCategory::Other,
        ],
        Locale::En => &[PluralCategory::One, PluralCategory::Other],
    }
}

/// Letters that are Uzbek only (oʻ, gʻ, the tutuq belgisi): never in Russian or English texts.
const UZBEK_MARKS: [char; 2] = ['\u{2bb}', '\u{2bc}'];

/// What is wrong with these texts, one line per problem; empty when nothing is. Checks: keys
/// are `<module>.<kebab-case>` and unique; no template is empty (a missing translation); every
/// template parses; every language uses exactly the declared arguments; plurals have exactly
/// the forms of their language and selects an `other`; Uzbek writes oʻ, gʻ and ʼ with U+02BB
/// and U+02BC; Russian and English have no Uzbek marks; no text names the identity server.
pub fn check(texts: &[&Text]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    for text in texts {
        let key = text.key;
        if !seen.insert(key) {
            problems.push(format!("{key}: the key is declared twice"));
        }
        let well_formed = key.split_once('.').is_some_and(|(module, rest)| {
            !module.is_empty()
                && !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        });
        if !well_formed {
            problems.push(format!("{key}: a key is `<module>.<kebab-case>`"));
        }
        if text.place.trim().is_empty() {
            problems.push(format!("{key}: no doc comment says where it is shown"));
        }
        let declared: BTreeSet<&str> = text.args.iter().copied().collect();
        for locale in Locale::ALL.iter().copied() {
            let template = text.template(locale);
            if template.trim().is_empty() {
                problems.push(format!("{key} [{locale}]: missing (empty)"));
                continue;
            }
            if template.to_lowercase().contains("keycloak") {
                problems.push(format!("{key} [{locale}]: names the identity server"));
            }
            let nodes = match parse(template) {
                Ok(nodes) => nodes,
                Err(error) => {
                    problems.push(format!("{key} [{locale}]: does not parse: {error}"));
                    continue;
                }
            };
            let mut used = Usage::default();
            usage(&nodes, &mut used);
            if used.args != declared {
                problems.push(format!(
                    "{key} [{locale}]: uses arguments {:?}, declared {:?}",
                    used.args, declared
                ));
            }
            let forms: BTreeSet<&str> = plural_forms(locale)
                .iter()
                .map(|c| category_name(*c))
                .collect();
            for (arg, categories) in &used.plurals {
                if *categories != forms {
                    problems.push(format!(
                        "{key} [{locale}]: plural `{arg}` has forms {categories:?}, needs {forms:?}"
                    ));
                }
            }
            for arg in &used.selects_without_other {
                problems.push(format!("{key} [{locale}]: select `{arg}` has no `other`"));
            }
            match locale {
                Locale::Uz => {
                    if has_ascii_apostrophe_in_word(template) {
                        problems.push(format!(
                            "{key} [uz]: write oʻ, gʻ with U+02BB and the tutuq belgisi with U+02BC"
                        ));
                    }
                }
                Locale::Ru | Locale::En => {
                    if template.contains(UZBEK_MARKS) {
                        problems.push(format!("{key} [{locale}]: has an Uzbek letter mark"));
                    }
                }
            }
        }
    }
    problems
}

/// `o'`, `g'`, `ma'lumot`, `` o` ``: a straight or curly quote or a backtick between letters.
fn has_ascii_apostrophe_in_word(template: &str) -> bool {
    let chars: Vec<char> = template.chars().collect();
    chars.windows(3).any(|w| {
        w[0].is_alphabetic()
            && matches!(w[1], '\'' | '`' | '\u{2018}' | '\u{2019}')
            && w[2].is_alphabetic()
    })
}

// ---------------------------------------------------------------------------------------------
// Review files

/// A review file for proofreading one language (`docs/i18n-review-ru.md`, `-en.md`): every text
/// with its Uzbek source, sorted by key. `texts` are the texts of every module.
pub fn review_markdown(locale: Locale, texts: &[&Text]) -> String {
    let (language, column) = match locale {
        Locale::Ru => ("Russian", "Russian"),
        Locale::En => ("English", "English"),
        Locale::Uz => ("Uzbek", "Uzbek"),
    };
    let mut sorted: Vec<&Text> = texts.to_vec();
    sorted.sort_by_key(|t| t.key);
    let mut out = String::new();
    let _ = writeln!(out, "# Backend texts: {language} review");
    out.push('\n');
    let _ = writeln!(
        out,
        "Every text the backend writes for people, with its Uzbek source and the {language} \
         machine draft, for a human proofreader ({count} texts). Generated from \
         `crates/*/src/texts.rs` by `make i18n-review`; do not edit this file. Fix a text in its \
         `texts.rs` and run `make i18n-review` again. Placeholders such as `{{count}}` and the \
         plural forms (`{{count, plural, one {{…}} other {{…}}}}`) stay as they are; the terms \
         follow `kubesec-frontend/docs/i18n-glossary.md`.",
        count = sorted.len()
    );
    out.push('\n');
    let _ = writeln!(out, "| Key | Uzbek | {column} | Where |");
    out.push_str("|---|---|---|---|\n");
    for text in sorted {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {}: {} |",
            text.key,
            cell(text.uz),
            cell(text.template(locale)),
            text.module,
            cell(text.place.trim()),
        );
    }
    out
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn text(key: &'static str, args: &'static [&'static str], t: [&'static str; 3]) -> Text {
        Text {
            key,
            args,
            uz: t[0],
            ru: t[1],
            en: t[2],
            place: "test",
            module: "platform",
        }
    }

    fn leak(t: Text) -> &'static Text {
        Box::leak(Box::new(t))
    }

    const LESSONS: Text = Text {
        key: "test.lessons",
        args: &["count"],
        uz: "{count} ta dars",
        ru: "{count, plural, one {# урок} few {# урока} many {# уроков} other {# урока}}",
        en: "{count, plural, one {# lesson} other {# lessons}}",
        place: "test",
        module: "platform",
    };

    #[test]
    fn russian_counts_take_their_forms() {
        let lessons =
            |n: i64, locale| Msg::new(&LESSONS, vec![("count", Arg::Int(n))]).render(locale);
        assert_eq!(lessons(1, Locale::Ru), "1 урок");
        assert_eq!(lessons(2, Locale::Ru), "2 урока");
        assert_eq!(lessons(5, Locale::Ru), "5 уроков");
        assert_eq!(lessons(21, Locale::Ru), "21 урок");
        assert_eq!(lessons(11, Locale::Ru), "11 уроков");
        assert_eq!(lessons(1, Locale::En), "1 lesson");
        assert_eq!(lessons(21, Locale::En), "21 lessons");
        assert_eq!(lessons(5, Locale::Uz), "5 ta dars");
        assert_eq!(lessons(1500, Locale::Ru), "1\u{a0}500 уроков");
        assert_eq!(lessons(1500, Locale::En), "1,500 lessons");
    }

    #[test]
    fn exact_cases_selects_nested_texts_and_quotes() {
        let t = leak(text(
            "test.mix",
            &["n", "kind", "what"],
            [
                "{kind, select, a {A} other {B}} {n} {what}",
                "{n, plural, =0 {ничего} one {#} few {#} many {#} other {#}} {kind, select, a {A} other {B}} {what}",
                "It's '{'{n, plural, =0 {none} one {one} other {#}}'}' {kind, select, a {A} other {B}} {what}",
            ],
        ));
        let inner = Msg::new(&LESSONS, vec![("count", Arg::Int(2))]);
        let msg = |n: i64, kind: &'static str| {
            Msg::new(
                t,
                vec![
                    ("n", Arg::Int(n)),
                    ("kind", kind.into()),
                    ("what", inner.clone().into()),
                ],
            )
        };
        assert_eq!(msg(0, "a").render(Locale::Ru), "ничего A 2 урока");
        assert_eq!(msg(3, "z").render(Locale::Ru), "3 B 2 урока");
        assert_eq!(msg(0, "a").render(Locale::En), "It's {none} A 2 lessons");
        assert_eq!(msg(7, "a").render(Locale::En), "It's {7} A 2 lessons");
        assert_eq!(msg(7, "a").render(Locale::Uz), "A 7 2 ta dars");
        assert!(check(&[t, &LESSONS]).is_empty(), "{:?}", check(&[t]));
    }

    #[test]
    fn a_stored_message_comes_back_in_any_language() {
        static PAID: Text = Text {
            key: "test.paid",
            args: &["sum", "on", "what"],
            uz: "{on}: {sum}, {what}",
            ru: "{on}: {sum}, {what}",
            en: "{on}: {sum}, {what}",
            place: "test",
            module: "platform",
        };
        static ALL: &[&Text] = &[&PAID, &LESSONS];
        let msg = Msg::new(
            &PAID,
            vec![
                ("sum", Arg::money(14_900_000)),
                ("on", Arg::date(datetime!(2026-12-21 20:00 UTC))),
                (
                    "what",
                    Msg::new(&LESSONS, vec![("count", Arg::Int(21))]).into(),
                ),
            ],
        );
        let json = serde_json::to_value(msg.to_stored()).unwrap();
        assert_eq!(json["args"]["what"]["msg"]["args"]["count"]["int"], 21);
        let stored: StoredMsg = serde_json::from_value(json).unwrap();
        let back = stored.resolve(&[ALL]).expect("known text");
        assert_eq!(
            back.render(Locale::Ru),
            "22.12.2026: 149\u{a0}000\u{a0}сум, 21 урок"
        );
        assert_eq!(back.render(Locale::En), msg.render(Locale::En));

        // A key nobody knows, or arguments that no longer match: the caller shows what it stored.
        assert_eq!(stored.resolve(&[&[&LESSONS]]), None);
        let mut changed = stored.clone();
        changed.args.remove("on");
        assert_eq!(changed.resolve(&[ALL]), None);
        let mut renamed = stored;
        renamed.args.insert("when".into(), StoredArg::Int(1));
        renamed.args.remove("on");
        assert_eq!(renamed.resolve(&[ALL]), None);
    }

    #[test]
    fn the_check_finds_every_kind_of_mistake() {
        let cases: [(Text, &str); 9] = [
            (text("test.a", &["n"], ["{n}", "", "{n}"]), "[ru]: missing"),
            (
                text("test.b", &["n"], ["{n}", "{m}", "{n}"]),
                "[ru]: uses arguments",
            ),
            (
                text("test.c", &["n"], ["{n}", "{n}", "x"]),
                "[en]: uses arguments",
            ),
            (
                text(
                    "test.d",
                    &["n"],
                    [
                        "{n}",
                        "{n, plural, one {#} few {#} other {#}}",
                        "{n, plural, one {#} other {#}}",
                    ],
                ),
                "plural `n` has forms",
            ),
            (
                text("test.e", &[], ["{x", "a", "a"]),
                "[uz]: does not parse",
            ),
            (text("test.f", &[], ["o'qish", "a", "a"]), "U+02BB"),
            (text("test.g", &[], ["a", "a", "soʻm"]), "Uzbek letter mark"),
            (
                text("test.h", &[], ["a", "a", "Keycloak"]),
                "identity server",
            ),
            (text("Test", &[], ["a", "a", "a"]), "kebab-case"),
        ];
        for (t, wanted) in cases {
            let t = leak(t);
            let problems = check(&[t]);
            assert!(
                problems.iter().any(|p| p.contains(wanted)),
                "{}: {problems:?}",
                t.key
            );
        }
        let twice = leak(text("test.same", &[], ["a", "a", "a"]));
        assert!(check(&[twice, twice])[0].contains("declared twice"));
    }

    #[test]
    fn numbers_money_and_dates_are_written_the_readers_way() {
        assert_eq!(number(Locale::Uz, 1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(number(Locale::En, -1_234), "-1,234");
        assert_eq!(money(Locale::Uz, 14_900_000), "149\u{a0}000\u{a0}soʻm");
        assert_eq!(money(Locale::Ru, 14_900_000), "149\u{a0}000\u{a0}сум");
        assert_eq!(money(Locale::En, 14_900_000), "UZS\u{a0}149,000");
        assert_eq!(
            money(Locale::Ru, 125_000_050),
            "1\u{a0}250\u{a0}000,50\u{a0}сум"
        );
        assert_eq!(money(Locale::En, 5), "UZS\u{a0}0.05");
        assert_eq!(money(Locale::Uz, -50), "-0,50\u{a0}soʻm");
        let at = datetime!(2026-12-31 19:30 UTC);
        assert_eq!(date(Locale::Uz, at), "01.01.2027");
        assert_eq!(date(Locale::En, at), "01/01/2027");
        assert_eq!(date_time(Locale::Ru, at), "01.01.2027 00:30");
    }

    #[test]
    fn review_files_list_every_text_with_its_source() {
        let t = leak(text("test.pipe", &[], ["a | b", "а | б", "a | b"]));
        let ru = review_markdown(Locale::Ru, &[&LESSONS, t]);
        assert!(ru.contains("| Key | Uzbek | Russian | Where |"));
        assert!(ru.contains("| `test.pipe` | a \\| b | а \\| б | platform: test |"));
        let lessons_row = ru.find("`test.lessons`").unwrap_or_default();
        assert!(lessons_row < ru.find("`test.pipe`").unwrap_or_default());
        assert!(review_markdown(Locale::En, &[t]).contains("| Key | Uzbek | English | Where |"));
    }
}
