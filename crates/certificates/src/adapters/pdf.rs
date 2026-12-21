//! Certificate PDFs: typst rendering in the worker and upload to object storage.

use std::sync::Arc;

use futures::future::BoxFuture;
use platform::i18n::Locale;
use platform::outbox::{DomainEvent as _, EventEnvelope, EventHandler};
use platform::text::Arg;
use platform::vocab::decode;
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Dict, Duration, Value};
use typst::syntax::{FileId, Source};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt as _, World};
use typst_layout::PagedDocument;
use uuid::Uuid;

use super::db::PgCertificates;
use crate::app::{CertificateIssued, PdfStore};
use crate::domain::{pdf_key, verify_url};
use crate::texts;

/// The template, kept in the repo (spec §4.2).
const TEMPLATE: &str = include_str!("../../templates/certificate.typ");

/// What a certificate PDF shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateText {
    /// Holder's name as issued.
    pub holder: String,
    /// Course title as issued.
    pub course: String,
    /// Verification code.
    pub code: String,
    /// Issue time (printed as a Tashkent date in `locale`).
    pub issued_at: time::OffsetDateTime,
    /// Public verification URL.
    pub verify_url: String,
    /// The language the learner had chosen at issue time: the PDF's wording is in it.
    pub locale: Locale,
}

impl CertificateText {
    /// The template's inputs: the values and the wording in `locale`. Every value is a string
    /// the template prints as text, never as markup.
    fn inputs(&self) -> Vec<(&'static str, String)> {
        let locale = self.locale;
        vec![
            ("lang", locale.as_str().to_owned()),
            (
                "document_title",
                texts::pdf_document_title(&self.code).render(locale),
            ),
            ("heading", texts::pdf_heading().render(locale)),
            ("before_holder", texts::pdf_before_holder().render(locale)),
            ("holder", self.holder.clone()),
            ("after_holder", texts::pdf_after_holder().render(locale)),
            ("course", self.course.clone()),
            (
                "issued",
                texts::pdf_issued(Arg::date(self.issued_at)).render(locale),
            ),
            ("number", texts::pdf_number(&self.code).render(locale)),
            ("verify", texts::pdf_verify(&self.verify_url).render(locale)),
        ]
    }
}

/// Renders certificates with typst. Fonts are the ones bundled with typst (`typst-assets`);
/// the template can read no files and no packages.
pub struct Renderer {
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("fonts", &self.fonts.len())
            .finish()
    }
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    /// Loads the bundled fonts (once per process; keep the renderer).
    pub fn new() -> Self {
        let fonts: Vec<Font> = typst_assets::fonts()
            .flat_map(|data| Font::iter(Bytes::new(data)))
            .collect();
        Self {
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
        }
    }

    /// Renders one certificate. Returns the PDF and typst's warnings (for example a glyph that
    /// no bundled font has).
    pub fn render(&self, text: &CertificateText) -> anyhow::Result<(Vec<u8>, Vec<String>)> {
        let mut inputs = Dict::new();
        for (key, value) in text.inputs() {
            inputs.insert(key.into(), Value::Str(value.as_str().into()));
        }
        let world = CertificateWorld {
            library: LazyHash::new(Library::builder().with_inputs(inputs).build()),
            book: &self.book,
            fonts: &self.fonts,
            main: Source::detached(TEMPLATE),
        };
        let compiled = typst::compile::<PagedDocument>(&world);
        let warnings = messages(&compiled.warnings);
        let document = compiled
            .output
            .map_err(|errors| anyhow::anyhow!("typst: {}", messages(&errors).join("; ")))?;
        let options = typst_pdf::PdfOptions {
            ident: typst::foundations::Smart::Custom(text.code.clone()),
            ..Default::default()
        };
        let pdf = typst_pdf::pdf(&document, &options)
            .map_err(|errors| anyhow::anyhow!("typst-pdf: {}", messages(&errors).join("; ")))?;
        Ok((pdf, warnings))
    }
}

fn messages(diagnostics: &[SourceDiagnostic]) -> Vec<String> {
    diagnostics.iter().map(|d| d.message.to_string()).collect()
}

struct CertificateWorld<'a> {
    library: LazyHash<Library>,
    book: &'a LazyHash<FontBook>,
    fonts: &'a [Font],
    main: Source,
}

impl World for CertificateWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        self.book
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }

    fn file(&self, _id: FileId) -> FileResult<Bytes> {
        Err(FileError::AccessDenied)
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

/// Renders the PDF of `certificate.issued` and stores it. Idempotent: a certificate that already
/// has a PDF is skipped, and the object key is fixed per certificate. Also runs as a periodic
/// job for certificates whose PDF is missing (storage was down, or the event was parked).
#[derive(Clone)]
pub struct PdfConsumer {
    db: PgCertificates,
    renderer: Arc<Renderer>,
    store: Arc<dyn PdfStore>,
    public_web_url: String,
}

impl std::fmt::Debug for PdfConsumer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfConsumer").finish_non_exhaustive()
    }
}

impl PdfConsumer {
    /// Consumer over storage, a renderer and the PDF store.
    pub fn new(
        db: PgCertificates,
        renderer: Arc<Renderer>,
        store: Arc<dyn PdfStore>,
        public_web_url: String,
    ) -> Self {
        Self {
            db,
            renderer,
            store,
            public_web_url,
        }
    }

    /// Renders and stores the PDF of one certificate unless it has one. Returns whether it
    /// rendered.
    pub async fn render_one(&self, id: Uuid) -> anyhow::Result<bool> {
        let Some(row) = self.db.pdf_source(id).await? else {
            tracing::warn!(certificate = %id, "certificate not found for PDF rendering");
            return Ok(false);
        };
        if row.pdf_object_key.is_some() || row.revoked {
            return Ok(false);
        }
        let text = CertificateText {
            verify_url: verify_url(&self.public_web_url, &row.code),
            holder: row.holder_name,
            course: row.course_title,
            code: row.code,
            issued_at: row.issued_at,
            locale: decode(&row.locale)?,
        };
        let renderer = Arc::clone(&self.renderer);
        let (pdf, warnings) = tokio::task::spawn_blocking(move || renderer.render(&text)).await??;
        for warning in warnings {
            tracing::warn!(certificate = %id, %warning, "typst warning");
        }
        let key = pdf_key(id);
        self.store.put(&key, pdf).await?;
        self.db.mark_rendered(id, &key).await?;
        Ok(true)
    }

    /// Renders up to `limit` certificates that have no PDF yet. Returns how many it rendered.
    pub async fn render_missing(&self, limit: i64) -> anyhow::Result<usize> {
        let mut rendered = 0;
        for id in self.db.missing_pdfs(limit).await? {
            if self.render_one(id).await? {
                rendered += 1;
            }
        }
        Ok(rendered)
    }

    async fn apply(&self, event: &EventEnvelope) -> anyhow::Result<()> {
        let issued: CertificateIssued = event.decode()?;
        self.render_one(issued.certificate_id).await.map(|_| ())
    }
}

impl EventHandler for PdfConsumer {
    fn name(&self) -> &'static str {
        "certificates.pdf"
    }

    fn event_types(&self) -> &'static [&'static str] {
        &[CertificateIssued::TYPE]
    }

    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.apply(event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use typst::text::FontStyle;

    fn sample(holder: &str) -> CertificateText {
        in_language(holder, Locale::Uz)
    }

    fn in_language(holder: &str, locale: Locale) -> CertificateText {
        CertificateText {
            holder: holder.to_owned(),
            course: "[KURS NOMI]".to_owned(),
            code: "KS-0000-0000-0001".to_owned(),
            issued_at: time::macros::datetime!(2026-12-15 19:30 UTC),
            verify_url: "https://kubesec.example/verify/KS-0000-0000-0001".to_owned(),
            locale,
        }
    }

    #[test]
    fn renders_a_pdf_without_warnings_in_every_language() {
        let renderer = Renderer::new();
        for (holder, locale) in [
            ("Oʻgʻiloy Gʻulomova — Shoʻxrux", Locale::Uz),
            ("Ёлкина Щука Эльвира", Locale::Ru),
            ("Jane O'Neill", Locale::En),
        ] {
            let (pdf, warnings) = renderer
                .render(&in_language(holder, locale))
                .expect("render");
            assert!(pdf.starts_with(b"%PDF-"), "not a PDF");
            assert!(warnings.is_empty(), "{locale}: {warnings:?}");
        }
    }

    #[test]
    fn the_wording_follows_the_language_issued_in() {
        let inputs = |locale| in_language("Ism", locale).inputs();
        let value = |inputs: &[(&str, String)], key: &str| {
            inputs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
                .unwrap()
        };
        let uz = inputs(Locale::Uz);
        assert_eq!(value(&uz, "heading"), "Sertifikat");
        // Issued at 00:30 on the 16th in Tashkent.
        assert_eq!(value(&uz, "issued"), "Berilgan sana: 16.12.2026");
        let ru = inputs(Locale::Ru);
        assert_eq!(value(&ru, "issued"), "Дата выдачи: 16.12.2026");
        assert_eq!(value(&ru, "number"), "Номер сертификата: KS-0000-0000-0001");
        assert_eq!(value(&ru, "lang"), "ru");
        let en = inputs(Locale::En);
        assert_eq!(value(&en, "issued"), "Issued on: 16/12/2026");
        assert_eq!(
            value(&en, "document_title"),
            "KubeSec.uz — Certificate KS-0000-0000-0001"
        );
        assert_eq!(value(&en, "holder"), "Ism");
    }

    /// The template's font, Libertinus Serif, has a glyph for every character of the wording in
    /// every language (Cyrillic included), so typst never falls back to another font.
    #[test]
    fn the_font_has_every_letter_of_every_language() {
        let renderer = Renderer::new();
        let faces: Vec<&Font> = renderer
            .fonts
            .iter()
            .filter(|f| f.info().family == "Libertinus Serif")
            .filter(|f| f.info().variant.style == FontStyle::Normal)
            .collect();
        assert!(
            faces.len() >= 2,
            "regular and bold faces of Libertinus Serif"
        );
        for locale in Locale::ALL {
            let wording: String = in_language("", *locale)
                .inputs()
                .into_iter()
                .filter(|(key, _)| *key != "lang")
                .map(|(_, value)| value)
                .collect();
            for face in &faces {
                let missing: String = wording
                    .chars()
                    .filter(|c| !face.info().coverage.contains(u32::from(*c)))
                    .collect();
                assert!(
                    missing.is_empty(),
                    "{locale}: {:?} lacks {missing:?}",
                    face.info().variant
                );
            }
        }
    }

    #[test]
    fn markup_in_names_is_printed_as_text_not_evaluated() {
        let renderer = Renderer::new();
        for name in [
            "#read(\"/etc/passwd\")",
            "]#panic(\"x\")[",
            "*bold* _x_ $x^2$ @label <l> `raw`",
            "#import \"@preview/x:0.1.0\": *",
        ] {
            let (pdf, warnings) = renderer.render(&sample(name)).expect(name);
            assert!(pdf.starts_with(b"%PDF-"));
            assert!(warnings.is_empty(), "{name}: {warnings:?}");
        }
    }

    #[test]
    fn the_template_cannot_read_files() {
        let renderer = Renderer::new();
        let world = CertificateWorld {
            library: LazyHash::new(Library::builder().build()),
            book: &renderer.book,
            fonts: &renderer.fonts,
            main: Source::detached("#read(\"/etc/hostname\")"),
        };
        let compiled = typst::compile::<PagedDocument>(&world);
        let errors = compiled.output.expect_err("reading a file must fail");
        assert!(!errors.is_empty());
    }
}
