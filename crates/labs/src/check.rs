//! Checks (step 13 contract, D-122): what a template declares ([`CheckSpec`]) and what the
//! lab-checker returns ([`CheckResult`], [`CheckRun`]). Every check inspects state or behaviour from
//! outside the learner's reach, with the checker's credentials (`driver::ExecPrincipal`); nothing
//! the learner's shell reports is trusted, and typed commands are never graded.
//!
//! A `linux` learner is root in their machine (D-166), so whatever the checker runs there
//! (`systemctl`, `curl`, `stat`) can be made to lie. Only some checks hold against that root
//! ([`CheckSpec::holds_against_root`], D-168): a seeded `answer`, and `http` or `tcp` checks
//! [`OUTSIDE`] the machine. A `linux` template reaches its `pass_points` with those
//! (docs/lab-templates.md).

use std::collections::BTreeMap;

use platform::i18n::Locale;
use platform::text::StoredMsg;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::seed;
use crate::template::SeedSpec;

/// `from: outside` (`linux`): the checker connects to the machine from outside it, as a client on
/// the network would, through the driver ([`crate::driver::EnvironmentDriver::connect_outside`]).
/// Nothing in the machine takes part but its network stack and the program that answers.
pub const OUTSIDE: &str = "outside";
/// The host an outside check names: the lab machine (`http://machine:8080/health`).
pub const MACHINE: &str = "machine";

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
        /// that pod (`team-a/test`); `linux`: none (the probe runs in the machine).
        #[serde(default)]
        from: Option<String>,
        /// `create`: the object(s) to create, as the learner would (impersonated by the checker).
        #[serde(default)]
        manifest: Option<String>,
        /// `connect`: `host:port`; `resolve`: a DNS name; `access`: the verb and resource as
        /// `kubectl auth can-i` takes them (`list pods`, `get secrets/db-password`,
        /// `create deployments.apps`).
        #[serde(default)]
        target: Option<String>,
        /// `access`: who asks (`system:serviceaccount:app:reader`, or a user name); the checker
        /// impersonates them.
        #[serde(default)]
        subject: Option<String>,
        /// `access`: the namespace of the request; without it, cluster scope.
        #[serde(default)]
        namespace: Option<String>,
        /// The expected outcome.
        expect: ProbeOutcome,
        /// `create` denied: a regex the refusal message must match (`privileged`).
        #[serde(default)]
        message_matches: Option<String>,
    },
    /// An HTTP request by the checker: from inside the environment, or ([`OUTSIDE`]) from outside
    /// a `linux` machine.
    Http {
        /// URL. `from: outside`: `http://machine[:port]/path` ([`outside_url`]).
        url: String,
        /// `k8s`: probe pod `namespace/pod`, default the checker's own pod; `linux`: [`OUTSIDE`],
        /// default the machine itself.
        #[serde(default)]
        from: Option<String>,
        /// Method, default `GET`.
        #[serde(default)]
        method: Option<String>,
        /// Expected answer.
        expect: HttpExpect,
    },
    /// A TCP connection by the checker: from inside the environment, or ([`OUTSIDE`]) from outside
    /// a `linux` machine.
    Tcp {
        /// Host; `from: outside`: [`MACHINE`].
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
        /// `k8s`: as for `http`; `linux`: none (a lookup runs in the machine).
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
    /// `k8s`: the lab's own Bash script, placeholders filled, in a throw-away pod of the track
    /// image as the learner's Unix user, without Kubernetes credentials (D-187): to look at what
    /// the learner built from outside their shell, such as cloning the session's Git server and
    /// reading the history the learner pushed. Never shown to the learner.
    ProbeScript {
        /// The script (`bash -c`).
        script: String,
        /// Expected output; default: exit code 0.
        #[serde(default)]
        expect: ScriptExpect,
        /// Limits.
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

impl CheckSpec {
    /// Whether it starts outside a `linux` machine: `http` or `tcp` with `from: outside`.
    pub fn is_outside(&self) -> bool {
        match self {
            Self::Http { from, .. } | Self::Tcp { from, .. } => from.as_deref() == Some(OUTSIDE),
            _ => false,
        }
    }

    /// The machine's port an outside check connects to (`None` for other checks, and for an
    /// outside URL the validator refuses).
    pub fn outside_port(&self) -> Option<u16> {
        if !self.is_outside() {
            return None;
        }
        match self {
            Self::Http { url, .. } => outside_url(url).ok().map(|url| url.port),
            Self::Tcp { port, .. } => Some(*port),
            _ => None,
        }
    }

    /// Whether a `linux` learner's root cannot make it pass without doing the task (D-168): an
    /// `answer` whose expected value uses a seed drawn per session (the value is kept outside the
    /// machine, and shared answers do not work), or an outside `http` or `tcp` check (the machine
    /// must really answer on the network). Everything else runs in the machine, where root can
    /// replace the programs the checker calls.
    pub fn holds_against_root(&self, seeds: &BTreeMap<String, SeedSpec>) -> bool {
        match self {
            Self::Answer { expect, .. } => seed::placeholders(expect)
                .into_iter()
                .any(|name| seeds.get(name).is_some_and(|spec| seed::is_drawn(spec))),
            other => other.is_outside(),
        }
    }
}

/// Where an outside `http` check goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideUrl {
    /// The machine's port (80 when the URL names none).
    pub port: u16,
    /// Path and query, as sent in the request line (`/` at least).
    pub target: String,
}

/// Reads an outside `http` check's URL: `http://machine[:port][/path][?query]`. Plain HTTP only
/// (the checker reads the status and the body; a TLS port is a `tcp` check), the host is
/// [`MACHINE`] and the port a number, never a placeholder: the driver opens the port to the
/// checker when it creates the machine, before seeds exist. A fragment is dropped, as clients do.
pub fn outside_url(url: &str) -> Result<OutsideUrl, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("an outside URL is plain HTTP: `http://{MACHINE}:port/path`"))?;
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, target) = rest.split_at(end);
    let port = match authority.split_once(':') {
        None if authority == MACHINE => 80,
        Some((MACHINE, port)) => port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| format!("the port `{port}` is not a number from 1 to 65535"))?,
        _ => {
            return Err(format!(
                "an outside URL names the machine as `{MACHINE}`, not `{authority}`"
            ));
        }
    };
    let target = match target.chars().next() {
        None => "/".to_owned(),
        Some('?') => format!("/{target}"),
        Some(_) => target.to_owned(),
    };
    Ok(OutsideUrl { port, target })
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
        /// Asks the API server whether `subject` may do `target` (`kubectl auth can-i`, D-182):
        /// the answer of the authorizer itself, however the RBAC objects are written.
        Access = "access",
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// For the learner, in the request's language: what is wrong, never the solution; empty when
    /// passed. A template's own failure message is shown as written.
    pub message: String,
    /// How long it took.
    pub duration_ms: u32,
    /// Stored only: the checker's message as a text and its arguments, so that each reader gets
    /// it in their language ([`CheckRun::localize`]); `message` holds its Uzbek form. Never sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(ignore)]
    pub text: Option<StoredMsg>,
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

impl CheckRun {
    /// The results' messages in `locale`, ready to send: a message the checker stored as a text
    /// is rendered again; one it cannot find (a text renamed since) and a template's own message
    /// stay as stored.
    pub fn localize(&mut self, locale: Locale) {
        let texts = crate::texts::stored();
        for result in &mut self.results {
            if let Some(text) = result.text.take()
                && let Some(message) = text.resolve(&texts)
            {
                result.message = message.render(locale);
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn outside(url: &str) -> Result<(u16, String), String> {
        outside_url(url).map(|url| (url.port, url.target))
    }

    #[test]
    fn an_outside_url_names_the_machine_and_a_literal_port() {
        assert_eq!(
            outside("http://machine:8080/health"),
            Ok((8080, "/health".into()))
        );
        assert_eq!(outside("http://machine"), Ok((80, "/".into())));
        assert_eq!(outside("http://machine?a=1"), Ok((80, "/?a=1".into())));
        assert_eq!(
            outside("http://machine:81/p/{token}?q=1#frag"),
            Ok((81, "/p/{token}?q=1".into()))
        );
        for bad in [
            "https://machine/",
            "http://localhost:8080/",
            "http://user@machine/",
            "http://machine:{port}/",
            "http://machine:0/",
            "http://machine:70000/",
            "machine:8080",
        ] {
            assert!(outside(bad).is_err(), "{bad}");
        }
    }

    fn spec(yaml: &str) -> CheckSpec {
        serde_json::from_value(serde_json::from_str::<serde_json::Value>(yaml).unwrap()).unwrap()
    }

    #[test]
    fn only_seeded_answers_and_outside_probes_hold_against_root() {
        let seeds = BTreeMap::from([
            ("error_id".to_owned(), "ERR-{rand:5}".to_owned()),
            ("fixed".to_owned(), "ERR-12345".to_owned()),
        ]);
        let holds = |json: &str| spec(json).holds_against_root(&seeds);
        assert!(holds(
            r#"{"type":"answer","prompt":"P","expect":"id {error_id}"}"#
        ));
        assert!(!holds(
            r#"{"type":"answer","prompt":"P","expect":"{fixed}"}"#
        ));
        assert!(!holds(
            r#"{"type":"answer","prompt":"P","expect":"{session}"}"#
        ));
        assert!(!holds(r#"{"type":"answer","prompt":"P","expect":"42"}"#));
        assert!(holds(
            r#"{"type":"http","from":"outside","url":"http://machine:8080/","expect":{"status":200}}"#
        ));
        assert!(!holds(
            r#"{"type":"http","url":"http://localhost:8080/","expect":{"status":200}}"#
        ));
        assert!(holds(
            r#"{"type":"tcp","from":"outside","host":"machine","port":22,"expect":{"open":true}}"#
        ));
        assert!(!holds(
            r#"{"type":"service","unit":"payment-api","expect":{"active":true}}"#
        ));
        assert!(!holds(r#"{"type":"file","path":"/etc/x","expect":{}}"#));

        let tcp = spec(
            r#"{"type":"tcp","from":"outside","host":"machine","port":6379,"expect":{"open":false}}"#,
        );
        assert_eq!(tcp.outside_port(), Some(6379));
        let http =
            spec(r#"{"type":"http","from":"outside","url":"http://machine/health","expect":{}}"#);
        assert_eq!(http.outside_port(), Some(80));
        let inside =
            spec(r#"{"type":"tcp","host":"localhost","port":5432,"expect":{"open":true}}"#);
        assert_eq!(inside.outside_port(), None);
    }

    fn result(id: &str, message: &str, text: Option<StoredMsg>) -> CheckResult {
        CheckResult {
            check_id: id.to_owned(),
            status: CheckStatus::Failed,
            points: 0,
            max_points: 10,
            message: message.to_owned(),
            duration_ms: 5,
            text,
        }
    }

    #[test]
    fn a_run_is_read_in_the_readers_language_and_the_authors_words_stay() {
        let said = crate::texts::result_service_not_running("payment-api");
        let mut renamed = said.to_stored();
        renamed.key = "labs.result.gone-since".to_owned();
        let mut run = CheckRun {
            id: Uuid::now_v7(),
            session_id: Uuid::now_v7(),
            state: CheckRunState::Done,
            results: vec![
                result("fixed", &said.render(Locale::Uz), Some(said.to_stored())),
                result("own", "nginx ishlamayapti!", None),
                result("old", "Eski xabar.", Some(renamed)),
            ],
            points: 0,
            max_points: 30,
            passed: false,
            requested_at: "2026-12-22T09:00:00Z".to_owned(),
            finished_at: None,
        };
        let stored = serde_json::to_value(&run.results).unwrap();
        assert_eq!(stored[0]["text"]["key"], "labs.result.service-not-running");
        assert_eq!(stored[0]["text"]["args"]["unit"]["str"], "payment-api");
        assert_eq!(stored[1].get("text"), None);

        run.localize(Locale::Ru);
        let messages: Vec<&str> = run.results.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "Служба payment-api не работает.",
                "nginx ishlamayapti!",
                "Eski xabar."
            ]
        );
        let sent = serde_json::to_string(&run).unwrap();
        assert!(
            !sent.contains("\"text\""),
            "the stored text is never sent: {sent}"
        );
    }

    #[test]
    fn the_stored_text_is_not_part_of_the_api() {
        use utoipa::PartialSchema as _;
        let schema = serde_json::to_value(CheckResult::schema()).unwrap();
        assert!(schema["properties"].get("message").is_some(), "{schema}");
        assert_eq!(schema["properties"].get("text"), None, "{schema}");
    }

    #[test]
    fn russian_counts_violations_in_their_forms() {
        let found = |n: u32, locale| crate::texts::result_policy_violations(n).render(locale);
        assert_eq!(found(1, Locale::Ru), "Проверка политики нашла 1 нарушение.");
        assert_eq!(found(2, Locale::Ru), "Проверка политики нашла 2 нарушения.");
        assert_eq!(found(5, Locale::Ru), "Проверка политики нашла 5 нарушений.");
        assert_eq!(
            found(21, Locale::Ru),
            "Проверка политики нашла 21 нарушение."
        );
        assert_eq!(found(1, Locale::En), "The policy check found 1 violation.");
        assert_eq!(
            found(21, Locale::En),
            "The policy check found 21 violations."
        );
        assert_eq!(
            found(5, Locale::Uz),
            "Siyosat tekshiruvi 5 ta qoidabuzarlik topdi."
        );
    }
}
