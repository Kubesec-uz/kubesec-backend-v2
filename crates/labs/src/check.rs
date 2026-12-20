//! Checks (step 13 contract, D-122): what a template declares ([`CheckSpec`]) and what the
//! lab-checker returns ([`CheckResult`], [`CheckRun`]). Every check inspects state or behaviour from
//! outside the learner's reach, with the checker's credentials (`driver::ExecPrincipal`); nothing
//! the learner's shell reports is trusted, and typed commands are never graded.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// A check's type and its own fields (`type:` in the YAML).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CheckSpec {
    /// `k8s`: an object exists (or not) and its fields match.
    K8sResource {
        /// `apiVersion`, such as `networking.k8s.io/v1`.
        api_version: String,
        /// `kind`, such as `NetworkPolicy`.
        kind: String,
        /// Namespace; cluster-scoped kinds have none.
        #[serde(default)]
        namespace: Option<String>,
        /// Name; without it, every object that matches `label_selector`.
        #[serde(default)]
        name: Option<String>,
        /// Label selector, `kubectl -l` syntax.
        #[serde(default)]
        label_selector: Option<String>,
        /// What must hold.
        expect: ResourceExpect,
    },
    /// The checker attempts an action and expects it to be allowed or denied.
    BehaviourProbe {
        /// The action.
        action: ProbeAction,
        /// `k8s`: where it starts, `namespace/pod` of a probe pod the driver runs with the labels of
        /// that pod (`team-a/test`); `linux`: unused.
        #[serde(default)]
        from: Option<String>,
        /// `create`: the object(s) to create, as the learner would (impersonated by the checker).
        #[serde(default)]
        manifest: Option<String>,
        /// `connect`: `host:port`; `resolve`: a DNS name.
        #[serde(default)]
        target: Option<String>,
        /// The expected outcome.
        expect: ProbeOutcome,
        /// `create` denied: a regex the refusal message must match (`privileged`).
        #[serde(default)]
        message_matches: Option<String>,
    },
    /// An HTTP request from inside the environment, by the checker.
    Http {
        /// URL.
        url: String,
        /// `k8s`: probe pod `namespace/pod`; default the checker's own pod.
        #[serde(default)]
        from: Option<String>,
        /// Method, default `GET`.
        #[serde(default)]
        method: Option<String>,
        /// Expected answer.
        expect: HttpExpect,
    },
    /// A TCP connection from inside the environment, by the checker.
    Tcp {
        /// Host.
        host: String,
        /// Port.
        port: u16,
        /// As for `http`.
        #[serde(default)]
        from: Option<String>,
        /// Expected result.
        expect: TcpExpect,
    },
    /// A DNS lookup from inside the environment, by the checker.
    Dns {
        /// Name to resolve.
        name: String,
        /// As for `http`.
        #[serde(default)]
        from: Option<String>,
        /// Expected result.
        expect: DnsExpect,
    },
    /// `linux`: a systemd unit's state.
    Service {
        /// Unit name (`payment-api` means `payment-api.service`).
        unit: String,
        /// Expected state.
        expect: ServiceExpect,
    },
    /// A file's existence, mode, owner or content. Lowest trust: pair it with a behaviour check.
    File {
        /// Absolute path (`linux`) or `namespace/pod:path` (`k8s`).
        path: String,
        /// Expected state.
        expect: FileExpect,
    },
    /// A value the learner submits, compared with the expected one (usually a seeded value).
    Answer {
        /// The label of the input (Uzbek).
        prompt: String,
        /// Expected value; placeholders allowed (`"{error_id}"`).
        expect: String,
        /// How to compare, default `exact` (after trimming whitespace).
        #[serde(default, rename = "match")]
        compare: AnswerMatch,
    },
    /// Runs the learner's script as an unprivileged user against the checker's inputs.
    ScriptTest {
        /// Path of the learner's script (stated in the task).
        path: String,
        /// Inputs and expected results.
        cases: Vec<ScriptCase>,
        /// Limits per case.
        #[serde(default)]
        limits: ScriptLimits,
    },
    /// Rego (OPA) over objects the checker collects: passes when `data.lab.deny` is empty.
    Policy {
        /// What to collect into `input.objects`.
        collect: Vec<Collect>,
        /// A Rego module in `package lab` defining the set `deny` (each entry a message).
        rego: String,
    },
}

platform::string_enum! {
    /// What a behaviour probe does.
    pub enum ProbeAction {
        /// Creates the `manifest` objects (server-side dry run is not enough for admission webhooks,
        /// so the checker creates and deletes them).
        Create = "create",
        /// Opens a TCP connection to `target`.
        Connect = "connect",
        /// Resolves `target`.
        Resolve = "resolve",
    }
}

platform::string_enum! {
    /// The outcome a behaviour probe expects.
    pub enum ProbeOutcome {
        /// The action succeeds.
        Allowed = "allowed",
        /// The action is refused or blocked.
        Denied = "denied",
    }
}

/// What a `k8s_resource` check expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceExpect {
    /// Whether at least one object exists, default true.
    #[serde(default = "yes")]
    pub exists: bool,
    /// Exact number of matching objects.
    #[serde(default)]
    pub count: Option<u32>,
    /// Conditions on every matching object.
    #[serde(default)]
    pub fields: Vec<FieldExpect>,
}

fn yes() -> bool {
    true
}

/// A condition on one field, by JSONPath (`$.spec.podSelector`, `$.spec.containers[*].image`).
/// With several matches, every match must hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldExpect {
    /// JSONPath (RFC 9535).
    pub path: String,
    /// Equal to this JSON value.
    #[serde(default)]
    pub equals: Option<serde_json::Value>,
    /// The string form matches this regex.
    #[serde(default)]
    pub matches: Option<String>,
    /// Present (true) or absent (false).
    #[serde(default)]
    pub present: Option<bool>,
}

/// What an `http` check expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpExpect {
    /// Status code.
    #[serde(default)]
    pub status: Option<u16>,
    /// Regex on the body (first 64 KiB).
    #[serde(default)]
    pub body_matches: Option<String>,
}

/// What a `tcp` check expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TcpExpect {
    /// Whether the connection opens.
    pub open: bool,
}

/// What a `dns` check expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DnsExpect {
    /// Whether the name resolves.
    pub resolves: bool,
    /// Regex one of the addresses must match.
    #[serde(default)]
    pub address_matches: Option<String>,
}

/// What a `service` check expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceExpect {
    /// `systemctl is-active` says `active` (true) or not (false).
    #[serde(default)]
    pub active: Option<bool>,
    /// `systemctl is-enabled` says `enabled` (true) or not (false).
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// What a `file` check expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileExpect {
    /// Whether it exists, default true.
    #[serde(default = "yes")]
    pub exists: bool,
    /// Octal mode (`"0600"`).
    #[serde(default)]
    pub mode: Option<String>,
    /// Owner user name.
    #[serde(default)]
    pub owner: Option<String>,
    /// Group name.
    #[serde(default)]
    pub group: Option<String>,
    /// Regex on the content (first 1 MiB).
    #[serde(default)]
    pub content_matches: Option<String>,
}

platform::string_enum! {
    /// How an answer is compared.
    #[derive(Default)]
    pub enum AnswerMatch {
        /// Equal after trimming whitespace.
        #[default]
        Exact = "exact",
        /// Equal after trimming and Unicode case folding.
        CaseInsensitive = "case_insensitive",
        /// `expect` is a regex the trimmed answer must match as a whole.
        Regex = "regex",
    }
}

/// One input of a `script_test`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptCase {
    /// Arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Standard input.
    #[serde(default)]
    pub stdin: Option<String>,
    /// Expected output; all given conditions must hold.
    pub expect: ScriptExpect,
}

/// What a script case expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptExpect {
    /// Standard output, compared after trimming trailing whitespace.
    #[serde(default)]
    pub stdout: Option<String>,
    /// Regex on standard output.
    #[serde(default)]
    pub stdout_matches: Option<String>,
    /// Exit code, default 0.
    #[serde(default)]
    pub exit_code: Option<i32>,
}

/// Limits of one script case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptLimits {
    /// Wall-clock seconds, 1–60, default 10.
    #[serde(default = "ten")]
    pub seconds: u32,
    /// Memory in MiB, 16–1024, default 128.
    #[serde(default = "mib128")]
    pub memory_mib: u32,
}

impl Default for ScriptLimits {
    fn default() -> Self {
        Self {
            seconds: ten(),
            memory_mib: mib128(),
        }
    }
}

fn ten() -> u32 {
    10
}

fn mib128() -> u32 {
    128
}

/// Objects a `policy` check collects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collect {
    /// `apiVersion`.
    pub api_version: String,
    /// `kind`.
    pub kind: String,
    /// Namespace; all namespaces when absent.
    #[serde(default)]
    pub namespace: Option<String>,
}

// --- results ------------------------------------------------------------------------------------

platform::string_enum! {
    /// The result of one check.
    pub enum CheckStatus {
        /// Not run yet in this session.
        Pending = "pending",
        /// Holds.
        Passed = "passed",
        /// Does not hold; `message` says what is wrong.
        Failed = "failed",
        /// Could not be run (environment or checker failure); not the learner's fault, no points.
        Error = "error",
    }
}

/// What the lab-checker returns for one check. Stored in `labs.check_runs.results`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    /// Check id.
    pub check_id: String,
    /// Result.
    pub status: CheckStatus,
    /// Points earned: the check's points when passed, else 0.
    pub points: u32,
    /// The check's points.
    pub max_points: u32,
    /// For the learner (Uzbek): what is wrong, never the solution; empty when passed.
    pub message: String,
    /// How long it took.
    pub duration_ms: u32,
}

platform::string_enum! {
    /// Where a check run is.
    pub enum CheckRunState {
        /// Waiting for the checker.
        Queued = "queued",
        /// Checks are running; `results` fills in as they finish.
        Running = "running",
        /// Finished; `points` and `passed` are final.
        Done = "done",
        /// The run failed as a whole (checker or environment); no points were taken or given.
        Error = "error",
    }
}

/// One run of all checks of a session (the learner pressed "Tekshirish").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckRun {
    /// Id (UUIDv7).
    pub id: Uuid,
    /// Session.
    pub session_id: Uuid,
    /// State.
    pub state: CheckRunState,
    /// Results so far, in the template's check order.
    pub results: Vec<CheckResult>,
    /// Points of this run.
    pub points: u32,
    /// Sum of all checks' points.
    pub max_points: u32,
    /// Whether this run reached the template's `pass_points`.
    pub passed: bool,
    /// When it was requested (RFC 3339).
    pub requested_at: String,
    /// When it finished (RFC 3339).
    pub finished_at: Option<String>,
}

/// The learner's request to run the checks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckRequest {
    /// Values for `answer` checks, by check id (each 1–500 characters). Unanswered `answer` checks
    /// fail with a message asking for the value.
    #[serde(default)]
    pub answers: std::collections::BTreeMap<String, String>,
}
