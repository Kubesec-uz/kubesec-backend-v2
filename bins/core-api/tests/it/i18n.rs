//! Every module's texts together (D-200): the keys are unique across modules, every text is
//! complete in the three languages, and the review files for proofreaders are current.
//! `make i18n-review` (or `UPDATE_I18N_REVIEW=1`) writes them.

use platform::i18n::Locale;
use platform::text::{Text, check, review_markdown};

fn all_texts() -> Vec<&'static Text> {
    [
        platform::texts::ALL,
        accounts::texts::ALL,
        admin::texts::ALL,
        assessment::texts::ALL,
        billing::texts::ALL,
        catalog::texts::ALL,
        certificates::texts::ALL,
        classroom::texts::ALL,
        community::texts::ALL,
        ctf::texts::ALL,
        feedback::texts::ALL,
        labs::texts::ALL,
        learning::texts::ALL,
        live::texts::ALL,
        notifications::texts::ALL,
    ]
    .into_iter()
    .flatten()
    .copied()
    .collect()
}

#[test]
fn every_text_is_complete_and_its_key_unique() {
    let texts = all_texts();
    let problems = check(&texts);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // Each module writes its own keys, so a reader can find the text from the key.
    for text in &texts {
        let prefix = text.key.split('.').next().unwrap_or_default();
        assert_eq!(
            prefix, text.module,
            "{} is declared in {}",
            text.key, text.module
        );
    }
}

#[test]
fn committed_review_files_are_current() {
    let texts = all_texts();
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs");
    let mut stale = Vec::new();
    for (locale, name) in [
        (Locale::Ru, "i18n-review-ru.md"),
        (Locale::En, "i18n-review-en.md"),
    ] {
        let path = format!("{docs}/{name}");
        let generated = review_markdown(locale, &texts);
        if std::env::var_os("UPDATE_I18N_REVIEW").is_some() {
            std::fs::write(&path, &generated).unwrap();
        } else if std::fs::read_to_string(&path).unwrap_or_default() != generated {
            stale.push(name);
        }
    }
    assert!(
        stale.is_empty(),
        "docs/{stale:?} are stale: run `make i18n-review` (or UPDATE_I18N_REVIEW=1 cargo test -p core-api --test it i18n::)"
    );
}
