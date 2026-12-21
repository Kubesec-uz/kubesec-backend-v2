//! The lab template format (step 13 contract, D-120): what an author writes in YAML, in the admin
//! editor or in `labs/*.yaml`. `api/lab-template.schema.json` validates the YAML first (strictly,
//! with line-level errors); these types then read it. Field names are the YAML's (snake_case).
//!
//! Placeholders: a `{name}` (a bare lower-case identifier) in a string of `setup` or `checks` is
//! replaced with the session's seeded value `name` (see [`SeedSpec`]), or with a value the
//! platform gives every session: `{registry}` (the internal registry mirror, the only registry a
//! lab can pull from) and `{session}` (8 hex digits of the session id, for unique names).
//! `{{name}}` writes `{name}`; any other brace is text, so manifests and Rego need no escaping.
//! [`crate::seed`] implements the rules.

use std::collections::BTreeMap;

use platform::vocab::Plan;
use serde::{Deserialize, Serialize};

use crate::check::CheckSpec;

platform::string_enum! {
    /// What a lab runs in.
    pub enum EnvironmentKind {
        /// A virtual cluster of its own per session (vcluster), learner pods under gVisor.
        K8s = "k8s",
        /// A Linux machine with systemd and journald (the driver is chosen in D-12x by W2).
        Linux = "linux",
    }
}

/// One lab template, one version. A change to a published template is a new version; sessions keep
/// the version they started with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabTemplate {
    /// Stable id, a slug of 3–64 characters (`netpol-default-deny`).
    pub id: String,
    /// Version, from 1. The API assigns the next one on save; a file in `labs/` states it.
    pub version: u32,
    /// Title for learners (Uzbek).
    pub title: String,
    /// What the learner is asked to do, shown before the tasks (Uzbek).
    #[serde(default)]
    pub description: String,
    /// The environment kind.
    pub kind: EnvironmentKind,
    /// A free environment without tasks (`/play`), not a lab of a lesson.
    #[serde(default)]
    pub playground: bool,
    /// Filter group on `/play` ("Kubernetes", "Xavfsizlik", "Linux", …).
    #[serde(default)]
    pub category: Option<String>,
    /// Where it sits in the lab catalogue (track, difficulty, time, tags, prerequisites) and whether
    /// it is ready (D-181). Every lab in `labs/` has one; the admin editor's templates may omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalogue: Option<Catalogue>,
    /// Who may start it and how fast it starts.
    #[serde(default)]
    pub access: Access,
    /// Limits of one session.
    pub resources: Resources,
    /// Details of the environment.
    #[serde(default)]
    pub environment: EnvironmentOptions,
    /// Values drawn per session, by name: generator expressions such as `"ERR-{rand:5}"`.
    #[serde(default)]
    pub seed: BTreeMap<String, SeedSpec>,
    /// Steps the platform runs, in order, before the learner connects.
    #[serde(default)]
    pub setup: Vec<SetupStep>,
    /// What the learner is asked to do; each task lists the checks that prove it.
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// The checks (lab-checker).
    #[serde(default)]
    pub checks: Vec<Check>,
    /// Hints, shown on request, in order.
    #[serde(default)]
    pub hints: Vec<String>,
    /// Points needed to pass; at most the sum of the checks' points. 0 for playgrounds.
    #[serde(default)]
    pub pass_points: u32,
}

platform::string_enum! {
    /// The ten tracks of the lab catalogue (D-181). Each lab chooses its environment kind (D-186):
    /// bash-scripting and git labs run in `k8s` sessions as well as in `linux` machines.
    pub enum Track {
        /// Files, users, permissions, processes.
        LinuxBasics = "linux-basics",
        /// Bash scripts, graded with `script_test`.
        BashScripting = "bash-scripting",
        /// Branches, merge conflicts, history repair.
        Git = "git",
        /// Docker and Podman: images, Containerfiles, volumes, networks.
        Containers = "containers",
        /// DNS, nftables and firewalld, routing, curl.
        Networking = "networking",
        /// Kubernetes basics.
        K8sBasics = "k8s-basics",
        /// Kubernetes security: Pod Security, RBAC, NetworkPolicy, Secrets.
        K8sSecurity = "k8s-security",
        /// Ansible: inventory, playbooks, roles, idempotency.
        Ansible = "ansible",
        /// OpenTofu with offline providers, against the lab's own virtual cluster.
        Opentofu = "opentofu",
        /// journald, logs, systemd failures, Prometheus metrics.
        Observability = "observability",
    }
}

platform::string_enum! {
    /// How hard a lab is, for ordering and filtering the catalogue.
    pub enum Difficulty {
        /// One idea, guided.
        Easy = "easy",
        /// Several steps or a diagnosis.
        Medium = "medium",
        /// Several faults or a design from scratch.
        Hard = "hard",
    }
}

platform::string_enum! {
    /// Whether a catalogue lab may be offered (D-181).
    pub enum CatalogueStatus {
        /// Its end-to-end test (two solutions pass, a wrong one fails with its message) passed on
        /// the real lab host.
        Ready = "ready",
        /// Not yet: `draft_reason` says why.
        Draft = "draft",
    }
}

impl Difficulty {
    /// KUBE points the first pass of a catalogue lab earns (D-192). A lesson's lab earns the
    /// lesson's points instead (gamification, `lesson_points`: 30).
    pub fn kube_points(self) -> u32 {
        match self {
            Difficulty::Easy => 20,
            Difficulty::Medium => 30,
            Difficulty::Hard => 50,
        }
    }
}

platform::string_enum! {
    /// What the learner works in, as the catalogue names it (D-191).
    pub enum LabEnvironment {
        /// Their own virtual cluster: kubectl, manifests, tofu against the cluster.
        Kubernetes = "kubernetes",
        /// A shell in a container (a `k8s` session whose track is not about Kubernetes).
        Container = "container",
        /// A Linux machine of its own (`linux` sessions).
        Linux = "linux",
    }
}

impl Track {
    /// Whether the track's labs are about the cluster itself (`k8s` sessions of other tracks give
    /// the learner a container's shell).
    pub fn is_kubernetes(self) -> bool {
        matches!(
            self,
            Track::K8sBasics | Track::K8sSecurity | Track::Opentofu | Track::Observability
        )
    }
}

/// The environment a learner sees on a catalogue card: the session kind, and for `k8s` sessions
/// the track (D-191).
pub fn environment(kind: EnvironmentKind, track: Track) -> LabEnvironment {
    match kind {
        EnvironmentKind::Linux => LabEnvironment::Linux,
        EnvironmentKind::K8s if track.is_kubernetes() => LabEnvironment::Kubernetes,
        EnvironmentKind::K8s => LabEnvironment::Container,
    }
}

/// A lab's place in the catalogue (D-181).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    /// The track.
    pub track: Track,
    /// Easy, medium or hard.
    pub difficulty: Difficulty,
    /// About how long a learner needs, in minutes.
    pub estimated_minutes: u32,
    /// Topic tags (lower-case slugs).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Ids of labs best done first.
    #[serde(default)]
    pub prerequisites: Vec<String>,
    /// Ready or draft.
    pub status: CatalogueStatus,
    /// Why a draft is not ready; only for drafts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_reason: Option<String>,
}

/// Who may start a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    /// Lowest plan that may start it (a lab of a lesson also needs access to the course).
    #[serde(default = "free")]
    pub plan: Plan,
    /// Environments kept ready for this template's published version (warm pool), 0–50.
    #[serde(default)]
    pub warm_pool: u32,
}

impl Default for Access {
    fn default() -> Self {
        Self {
            plan: Plan::Free,
            warm_pool: 0,
        }
    }
}

fn free() -> Plan {
    Plan::Free
}

/// Limits of one session. Quantities use Kubernetes notation for both kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resources {
    /// CPU limit (`"1"`, `"500m"`).
    pub cpu: String,
    /// Memory limit (`"1Gi"`, `"512Mi"`).
    pub memory: String,
    /// Lifetime from `ready`, in minutes.
    pub ttl_minutes: u32,
    /// Minutes one extension adds.
    #[serde(default)]
    pub extend_minutes: u32,
    /// How many extensions a session may have.
    #[serde(default)]
    pub max_extends: u32,
}

/// Details of the environment; each driver documents which values it supports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentOptions {
    /// `k8s`: Kubernetes version of the virtual cluster (`"1.33"`); the driver's default if absent.
    #[serde(default)]
    pub kubernetes_version: Option<String>,
    /// `linux`: the machine image (`ubuntu-24.04`, `rocky-9`, `alpine-3`); the driver's default if
    /// absent.
    #[serde(default)]
    pub image: Option<String>,
}

/// A seed generator: literal text with `{rand:N}` (N of `A–Z0–9`), `{hex:N}` (N lower-case hex
/// digits) and `{int:A-B}` (a decimal from A to B). N is 1–32. Drawn once per session and stored in
/// `labs.session_seeds`, never sent to browsers.
pub type SeedSpec = String;

/// One setup step, written as a one-key map (`- stop_service: payment-api`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SetupStep {
    /// `k8s`: applies manifests to the virtual cluster, as its administrator.
    Apply {
        /// One or more YAML documents.
        manifest: String,
        /// Default namespace for objects without one.
        #[serde(default)]
        namespace: Option<String>,
    },
    /// `k8s`: waits until objects meet a condition (`kubectl wait` semantics).
    Wait {
        /// `kind/name` or `kind` with `selector`.
        target: String,
        /// Namespace.
        #[serde(default)]
        namespace: Option<String>,
        /// Condition, such as `condition=Ready` or `jsonpath={.status.phase}=Running`.
        r#for: String,
        /// Seconds, default 120.
        #[serde(default)]
        timeout_seconds: Option<u32>,
    },
    /// Writes a file (parent directories are created): on the machine (`linux`), in the learner's
    /// shell container (`k8s`, for manifests to work on).
    WriteFile {
        /// Absolute path.
        path: String,
        /// Content.
        content: String,
        /// Octal mode, default `"0644"`.
        #[serde(default)]
        mode: Option<String>,
        /// `user` or `user:group`, default `root:root`. `linux` labs only: a `k8s` lab's files are the
        /// learner's, under `/home/student` (D-177).
        #[serde(default)]
        owner: Option<String>,
    },
    /// `linux`: writes one log line to the journal (under a unit's name) and/or to a file.
    WriteLog {
        /// Unit (syslog identifier) of the journal entry.
        unit: String,
        /// Whether the line goes to the journal.
        #[serde(default)]
        journald: bool,
        /// File the line is appended to.
        #[serde(default)]
        file: Option<String>,
        /// The line.
        line: String,
    },
    /// `linux`: `systemctl start`.
    StartService(String),
    /// `linux`: `systemctl stop`.
    StopService(String),
    /// `linux`: `systemctl enable`.
    EnableService(String),
    /// `linux`: `systemctl disable`.
    DisableService(String),
    /// Either kind, last resort: runs a command as the platform (root on the machine; the virtual
    /// cluster's administrator in the checker's pod for `k8s`).
    Run {
        /// Program and arguments (no shell unless the program is one).
        command: Vec<String>,
        /// Seconds, default 60.
        #[serde(default)]
        timeout_seconds: Option<u32>,
    },
}

/// A task shown to the learner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// Id, unique in the template.
    pub id: String,
    /// What to do (Uzbek).
    pub text: String,
    /// Ids of the checks that prove it.
    pub checks: Vec<String>,
}

/// A check: the fields every type has, and the type's own (`type: answer`, …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    /// Id, unique in the template.
    pub id: String,
    /// Points for passing it (partial credit is per check).
    pub points: u32,
    /// Short name shown in the task list ("NetworkPolicy team-a da mavjud"); a default per type
    /// when absent.
    #[serde(default)]
    pub title: Option<String>,
    /// Message when it fails: says what is wrong, never the solution (Uzbek). A default per type
    /// when absent.
    #[serde(default)]
    pub fail_message: Option<String>,
    /// The type and its fields.
    #[serde(flatten)]
    pub spec: CheckSpec,
}

impl LabTemplate {
    /// Sum of the checks' points.
    pub fn max_points(&self) -> u32 {
        self.checks.iter().map(|check| check.points).sum()
    }

    /// The machine's ports its outside checks connect to, sorted, each once: the driver opens them
    /// to the checker's path when it creates the machine (D-168).
    pub fn outside_ports(&self) -> Vec<u16> {
        let ports: std::collections::BTreeSet<u16> = self
            .checks
            .iter()
            .filter_map(|check| check.spec.outside_port())
            .collect();
        ports.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::check::{AnswerMatch, CheckSpec, HttpExpect, ServiceExpect};

    /// The brief's example, as JSON (W2 picks the YAML parser; labs/*.yaml hold the YAML).
    #[test]
    fn the_example_of_the_brief_reads() {
        let template: LabTemplate = serde_json::from_value(json!({
            "id": "logs-find-crash", "version": 1, "title": "Xizmat nega qulagan?", "kind": "linux",
            "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 45, "extend_minutes": 15,
                          "max_extends": 2},
            "seed": {"error_id": "ERR-{rand:5}"},
            "setup": [
                {"write_log": {"unit": "payment-api", "journald": true,
                               "file": "/var/log/payment/app.log",
                               "line": "FATAL db connection refused id={error_id}"}},
                {"stop_service": "payment-api"}
            ],
            "tasks": [
                {"id": "t1", "text": "Xizmat nega qulaganini toping va xato ID'sini yozing.",
                 "checks": ["found-cause"]},
                {"id": "t2", "text": "Xizmatni qayta ishga tushiring va /health javob bersin.",
                 "checks": ["fixed", "responds"]}
            ],
            "checks": [
                {"id": "found-cause", "type": "answer", "prompt": "Xato ID",
                 "expect": "{error_id}", "points": 40},
                {"id": "fixed", "type": "service", "unit": "payment-api",
                 "expect": {"active": true}, "points": 40},
                {"id": "responds", "type": "http", "url": "http://localhost:8080/health",
                 "expect": {"status": 200}, "points": 20}
            ],
            "hints": ["journalctl yoki /var/log ichiga qarang"],
            "pass_points": 80
        }))
        .unwrap();
        assert_eq!(template.kind, EnvironmentKind::Linux);
        assert_eq!(template.access, Access::default());
        assert_eq!(template.max_points(), 100);
        assert_eq!(
            template.setup[1],
            SetupStep::StopService("payment-api".to_owned())
        );
        assert_eq!(
            template.checks[0].spec,
            CheckSpec::Answer {
                prompt: "Xato ID".to_owned(),
                expect: "{error_id}".to_owned(),
                compare: AnswerMatch::Exact,
            }
        );
        assert_eq!(
            template.checks[1].spec,
            CheckSpec::Service {
                unit: "payment-api".to_owned(),
                expect: ServiceExpect {
                    active: Some(true),
                    enabled: None,
                },
            }
        );
        assert!(matches!(
            &template.checks[2].spec,
            CheckSpec::Http {
                expect: HttpExpect {
                    status: Some(200),
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn unknown_fields_and_steps_are_refused() {
        let base = json!({"id": "x-lab", "version": 1, "title": "x", "kind": "k8s",
                          "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30}});
        assert!(serde_json::from_value::<LabTemplate>(base.clone()).is_ok());
        let mut extra = base.clone();
        extra["extra"] = json!(1);
        assert!(serde_json::from_value::<LabTemplate>(extra).is_err());
        let mut step = base;
        step["setup"] = json!([{"reboot": true}]);
        assert!(serde_json::from_value::<LabTemplate>(step).is_err());
    }

    /// The schema file is the one the admin editor and the API use; it must stay valid JSON with
    /// every check type of [`CheckSpec`].
    #[test]
    fn the_json_schema_names_every_check_type() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../api/lab-template.schema.json")).unwrap();
        let types = schema["definitions"]["check"]["properties"]["type"]["enum"].clone();
        assert_eq!(
            types,
            json!([
                "k8s_resource",
                "behaviour_probe",
                "http",
                "tcp",
                "dns",
                "service",
                "file",
                "answer",
                "script_test",
                "probe_script",
                "policy"
            ])
        );
    }
}
