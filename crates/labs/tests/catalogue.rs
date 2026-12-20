//! The lab catalogue as a whole (D-181): every file of `labs/` is a valid template with a
//! `catalogue` block, its prerequisites exist, and a lab is `ready` only with an end-to-end test
//! spec (`bins/lab-checker/tests/catalogue/<id>.yaml`) that solves it two ways and once wrongly.
//! Whether that test passed on the lab host is the author's record in the lab's status; this test
//! keeps the two in step.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use labs::template::{CatalogueStatus, LabTemplate};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn labs() -> BTreeMap<String, LabTemplate> {
    let mut found = BTreeMap::new();
    for (file, source) in labs::SEED_LABS {
        let valid = labs::validate::validate(source)
            .unwrap_or_else(|errors| panic!("{file}: {:?}", errors));
        let id = valid.template.id.clone();
        assert_eq!(
            *file,
            format!("{id}.yaml"),
            "a lab's file is named by its id"
        );
        found.insert(id, valid.template);
    }
    found
}

#[test]
fn every_file_of_labs_is_embedded() {
    let files: BTreeSet<String> = fs::read_dir(root().join("labs"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".yaml"))
        .collect();
    let embedded: BTreeSet<String> = labs::SEED_LABS
        .iter()
        .map(|(file, _)| (*file).to_owned())
        .collect();
    assert_eq!(files, embedded);
}

#[test]
fn every_lab_is_in_the_catalogue_with_known_prerequisites() {
    let labs = labs();
    for (id, template) in &labs {
        let catalogue = template
            .catalogue
            .as_ref()
            .unwrap_or_else(|| panic!("{id}: no catalogue block"));
        for prerequisite in &catalogue.prerequisites {
            assert!(
                labs.contains_key(prerequisite),
                "{id}: prerequisite {prerequisite} is not a lab"
            );
        }
    }
}

#[test]
fn a_ready_lab_has_an_end_to_end_spec_that_solves_it_two_ways_and_once_wrongly() {
    let specs = root().join("bins/lab-checker/tests/catalogue");
    for (id, template) in labs() {
        let catalogue = template.catalogue.as_ref().unwrap();
        let path = specs.join(format!("{id}.yaml"));
        if catalogue.status == CatalogueStatus::Ready {
            assert!(path.exists(), "{id} is ready without {}", path.display());
        }
        if !path.exists() {
            continue;
        }
        let spec = labs::validate::yaml(&fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|errors| panic!("{}: {:?}", path.display(), errors));
        let solutions = spec["solutions"].as_array().unwrap();
        assert_eq!(solutions.len(), 2, "{id}: two solutions");
        for solution in solutions {
            assert!(solution["name"].is_string() && solution["run"].is_string());
        }
        let fails = spec["wrong"]["fails"].as_str().unwrap();
        assert!(spec["wrong"]["run"].is_string(), "{id}: a wrong solution");
        assert!(
            template.checks.iter().any(|check| check.id == fails),
            "{id}: the wrong solution fails `{fails}`, which is not a check"
        );
    }
}
