//! A lab template's texts in Russian or English (`labs.template_translations`, D-213). The Uzbek
//! texts are the template's own (its YAML); a translation replaces every text a learner reads, and
//! only the version it was written for.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::check::CheckSpec;
use crate::template::LabTemplate;

/// The texts of one check in another language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckTexts {
    /// Short name in the task list.
    #[serde(default)]
    pub title: Option<String>,
    /// The input's label (answer checks).
    #[serde(default)]
    pub prompt: Option<String>,
    /// Message when it fails.
    #[serde(default)]
    pub fail_message: Option<String>,
}

/// Every text a learner reads of one template version, in one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateTexts {
    /// The version these texts translate.
    pub version: u32,
    /// Title.
    pub title: String,
    /// What the learner is asked to do.
    pub description: String,
    /// The `/play` filter group.
    pub category: Option<String>,
    /// Task id → what to do.
    pub tasks: BTreeMap<String, String>,
    /// Check id → its texts.
    pub checks: BTreeMap<String, CheckTexts>,
    /// Hints, in the template's order.
    pub hints: Vec<String>,
}

impl TemplateTexts {
    /// The template with these texts in place of the Uzbek ones, or `None` when they do not fit
    /// it: written for another version, or without a text the template shows (a task, the name of
    /// a check, an answer check's label, a hint, the category). A translation that does not fit is
    /// not shown, so a learner never gets two languages in one lab.
    pub fn apply(&self, spec: &LabTemplate) -> Option<LabTemplate> {
        if self.version != spec.version
            || self.hints.len() != spec.hints.len()
            || self.category.is_some() != spec.category.is_some()
        {
            return None;
        }
        let mut out = spec.clone();
        out.title.clone_from(&self.title);
        out.description.clone_from(&self.description);
        out.category.clone_from(&self.category);
        out.hints.clone_from(&self.hints);
        for task in &mut out.tasks {
            task.text.clone_from(self.tasks.get(&task.id)?);
        }
        for check in &mut out.checks {
            let texts = self.checks.get(&check.id)?;
            check.title = Some(texts.title.clone()?);
            if let CheckSpec::Answer { prompt, .. } = &mut check.spec {
                prompt.clone_from(texts.prompt.as_ref()?);
            }
            if check.fail_message.is_some() {
                check.fail_message = Some(texts.fail_message.clone()?);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn spec() -> LabTemplate {
        serde_json::from_value(json!({
            "id": "pod-basics", "version": 2, "title": "[LAB]", "kind": "k8s",
            "description": "[TAVSIF]", "category": "Kubernetes",
            "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30},
            "tasks": [{"id": "t1", "text": "[VAZIFA]", "checks": ["c1", "c2"]}],
            "checks": [
                {"id": "c1", "type": "answer", "prompt": "[SAVOL]", "expect": "x", "points": 50},
                {"id": "c2", "type": "answer", "prompt": "[SAVOL 2]", "expect": "y", "points": 50,
                 "title": "[NOMI]", "fail_message": "[XATO]"}
            ],
            "hints": ["[MASLAHAT]"],
            "pass_points": 100
        }))
        .unwrap()
    }

    fn texts() -> TemplateTexts {
        let check = |title: &str, prompt: &str, fail: Option<&str>| CheckTexts {
            title: Some(title.to_owned()),
            prompt: Some(prompt.to_owned()),
            fail_message: fail.map(str::to_owned),
        };
        TemplateTexts {
            version: 2,
            title: "[LAB ru]".to_owned(),
            description: "[DESC ru]".to_owned(),
            category: Some("Kubernetes".to_owned()),
            tasks: BTreeMap::from([("t1".to_owned(), "[TASK ru]".to_owned())]),
            checks: BTreeMap::from([
                ("c1".to_owned(), check("[C1 ru]", "[Q1 ru]", None)),
                (
                    "c2".to_owned(),
                    check("[C2 ru]", "[Q2 ru]", Some("[FAIL ru]")),
                ),
            ]),
            hints: vec!["[HINT ru]".to_owned()],
        }
    }

    #[test]
    fn a_fitting_translation_replaces_every_text() {
        let out = texts().apply(&spec()).unwrap();
        assert_eq!(out.title, "[LAB ru]");
        assert_eq!(out.description, "[DESC ru]");
        assert_eq!(out.tasks[0].text, "[TASK ru]");
        assert_eq!(out.checks[0].title.as_deref(), Some("[C1 ru]"));
        assert_eq!(out.checks[1].fail_message.as_deref(), Some("[FAIL ru]"));
        assert!(
            matches!(&out.checks[1].spec, CheckSpec::Answer { prompt, expect, .. }
            if prompt == "[Q2 ru]" && expect == "y")
        );
        assert_eq!(out.hints, ["[HINT ru]"]);
        assert_eq!(out.checks[0].points, 50, "only texts change");
    }

    #[test]
    fn a_translation_that_does_not_fit_is_not_used() {
        let other_version = TemplateTexts {
            version: 1,
            ..texts()
        };
        assert!(other_version.apply(&spec()).is_none());
        let mut no_task = texts();
        no_task.tasks.clear();
        assert!(no_task.apply(&spec()).is_none());
        let mut no_prompt = texts();
        no_prompt.checks.get_mut("c1").unwrap().prompt = None;
        assert!(no_prompt.apply(&spec()).is_none());
        let mut no_fail = texts();
        no_fail.checks.get_mut("c2").unwrap().fail_message = None;
        assert!(no_fail.apply(&spec()).is_none());
        let mut hints = texts();
        hints.hints.push("[MORE]".to_owned());
        assert!(hints.apply(&spec()).is_none());
        let no_category = TemplateTexts {
            category: None,
            ..texts()
        };
        assert!(no_category.apply(&spec()).is_none());
    }
}
