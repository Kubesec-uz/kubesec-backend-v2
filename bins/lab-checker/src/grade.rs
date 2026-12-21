//! One check, graded from outside the learner's reach (step 13, D-122, D-145): every type of
//! [`CheckSpec`] becomes commands the driver runs with the checker's credentials
//! ([`EnvironmentDriver::exec_for_checker`]), never through the learner's shell. Messages are
//! Uzbek, say what is wrong and never reveal an expected value.
//!
//! Commands per kind (what the drivers' machines and probe pods must have, docs/labs-notes.md):
//! `linux` runs `systemctl`, `curl`, `bash` (`/dev/tcp`), `getent`, `stat` and `head` as root on the
//! machine; `k8s` runs `kubectl` in the checker's pod and `nc`, `nslookup`, `wget` (busybox) in
//! probe pods, and `script_test` and `probe_script` in a sandbox pod of the track image (D-187).
//!
//! `http` and `tcp` checks `from: outside` (`linux`, D-168) run nothing in the machine: the driver
//! opens a connection to the machine's port from outside it
//! ([`EnvironmentDriver::connect_outside`]), and the checker speaks HTTP/1.1 over it itself, so
//! the learner's root cannot change what it sees.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use http_body_util::BodyExt as _;
use hyper_util::rt::TokioIo;
use labs::check::{
    AnswerMatch, CheckResult, CheckSpec, CheckStatus, Collect, DnsExpect, FieldExpect, FileExpect,
    HttpExpect, MACHINE, OUTSIDE, OutsideUrl, ProbeAction, ProbeOutcome, ResourceExpect,
    ScriptCase, ScriptExpect, ScriptLimits, ServiceExpect,
};
use labs::driver::{
    Connection, DriverError, EnvironmentDriver, EnvironmentHandle, ExecOutput, ExecPrincipal,
    ExecRequest, ExecTarget, SANDBOX_START,
};
use labs::seed::{self, Builtins};
use labs::template::{Check, EnvironmentKind};
use serde_json::Value;

/// Time one check may take unless it says otherwise (docs/step13-contract.md, "Checks").
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// Time a command inside the environment gives itself (`curl --max-time`, `nc -w`), under the
/// check's own limit so that a blocked connection reads as blocked, not as a timeout.
const PROBE_SECONDS: u64 = 5;
/// `timeout` around a network command, a second after its own limit: name lookups are not bounded
/// by `nc -w`, `wget -T` or `getent`, and a lookup that a NetworkPolicy blocks would otherwise
/// outlast the check and read as the environment's fault (measured on the lab cluster,
/// 2026-12-20). busybox and coreutils `timeout` both take `timeout SECS PROG ARGS`.
const GUARD_SECONDS: u64 = PROBE_SECONDS + 1;
/// What a probe pod runs before the check's command (`sh -c PROBE_WAIT sh <argv>`): kindnet
/// enforced NetworkPolicy on a new pod about 1.7 s after it was Ready, and until then its traffic
/// was open (measured on the lab cluster, 2026-12-20; D-148). Probe pods are new for each command,
/// so they wait first.
pub const PROBE_WAIT: &str = r#"sleep 3; exec "$@""#;
/// Time a probe command gets on top of [`CHECK_TIMEOUT`]: for its pod to start (`kubectl run` in
/// the virtual cluster, vcluster syncs it, gVisor starts it: 1.1 s on an idle lab host) and for
/// [`PROBE_WAIT`]. Without it, a probe whose name lookup a learner's NetworkPolicy blocks took
/// 11.1–11.8 s and a correct block ended in `error` (D-180).
const PROBE_START: Duration = Duration::from_secs(8);
/// The learner's shell in a `k8s` session's virtual cluster (`namespace`, pod: the driver's inner
/// manifest), where `script_test` reads the learner's script.
const LEARNER_SHELL: [&str; 2] = ["default", "shell"];
/// The largest learner script a `k8s` session sends to its sandbox (bytes).
const SCRIPT_BYTES: u32 = 32 * 1024;
/// Reads a learner's script in the shell (`sh -c READ_SCRIPT sh <path> <bytes>`), as base64 so
/// that any bytes travel as one argument: 126 when it is not an executable file, 125 when it is
/// larger than `<bytes>`.
const READ_SCRIPT: &str = r#"test -f "$1" && test -x "$1" || exit 126
test "$(wc -c < "$1")" -le "$2" || exit 125
base64 -w 0 "$1""#;
/// Writes the learner's script at its own path in the sandbox pod and runs it with the case's
/// arguments (`sh -c RUN_SCRIPT sh <base64> <path> <args…>`).
const RUN_SCRIPT: &str = r#"mkdir -p "${2%/*}" && printf '%s' "$1" | base64 -d > "$2" && chmod 700 "$2" || exit 125
script=$2
shift 2
exec "$script" "$@""#;
/// Body characters an `http` check reads.
const BODY_LIMIT: usize = 64 * 1024;
/// The checker's `User-Agent` on outside `http` checks.
const USER_AGENT: &str = "kubesec-lab-checker";

/// What a check needs besides its spec.
#[derive(Debug, Clone)]
pub struct Context<'a> {
    /// The environment.
    pub env: &'a EnvironmentHandle,
    /// Its kind.
    pub kind: EnvironmentKind,
    /// The session's seeds.
    pub seeds: &'a BTreeMap<String, String>,
    /// `{registry}`, `{session}`.
    pub builtins: &'a Builtins,
    /// The learner's answers, by check id.
    pub answers: &'a BTreeMap<String, String>,
}

/// The environment cannot be reached: the run ends `error` (docs/step13-contract.md).
#[derive(Debug, thiserror::Error)]
#[error("the environment is gone")]
pub struct Unreachable;

/// Why a check could not decide (an `error` result).
#[derive(Debug)]
enum Undecided {
    /// The environment is gone: the whole run is an error.
    Gone,
    /// This check could not run (timeout, a broken command); for the logs, never for browsers.
    Broken(String),
}

impl From<DriverError> for Undecided {
    fn from(error: DriverError) -> Self {
        match error {
            DriverError::Gone => Self::Gone,
            other => Self::Broken(other.to_string()),
        }
    }
}

/// Pass, or fail with the learner's message.
type Verdict = Result<(), String>;

/// Runs one check.
pub async fn grade(
    driver: &dyn EnvironmentDriver,
    check: &Check,
    ctx: &Context<'_>,
) -> Result<CheckResult, Unreachable> {
    let started = Instant::now();
    let outcome = match tokio::time::timeout(hard_stop(check), decide(driver, check, ctx)).await {
        Ok(outcome) => outcome,
        Err(_) => Err(Undecided::Broken("the check took too long".to_owned())),
    };
    let duration_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
    let (status, message) = match outcome {
        Ok(Ok(())) => (CheckStatus::Passed, String::new()),
        Ok(Err(message)) => (
            CheckStatus::Failed,
            check.fail_message.clone().unwrap_or(message),
        ),
        Err(Undecided::Gone) => return Err(Unreachable),
        Err(Undecided::Broken(reason)) => {
            tracing::warn!(check = %check.id, %reason, "lab check could not run");
            (
                CheckStatus::Error,
                "Tekshiruvni bajarib bo'lmadi: muhit javob bermadi. Bu sizning xatoingiz emas, \
                 birozdan so'ng qayta tekshiring."
                    .to_owned(),
            )
        }
    };
    Ok(CheckResult {
        check_id: check.id.clone(),
        points: if status == CheckStatus::Passed {
            check.points
        } else {
            0
        },
        status,
        max_points: check.points,
        message,
        duration_ms,
    })
}

/// The most a check may take before it ends in `error`: twice [`CHECK_TIMEOUT`] (each command has
/// its own [`CHECK_TIMEOUT`]) and a probe pod's [`PROBE_START`]; a sandbox command also gets its
/// own limit and its pod's [`SANDBOX_START`], once per script case.
fn hard_stop(check: &Check) -> Duration {
    let base = CHECK_TIMEOUT * 2 + PROBE_START;
    let sandboxed = |runs: usize, limits: &ScriptLimits| {
        let each = Duration::from_secs(u64::from(limits.seconds)) + SANDBOX_START;
        base + each * u32::try_from(runs).unwrap_or(u32::MAX)
    };
    match &check.spec {
        CheckSpec::ScriptTest { cases, limits, .. } => sandboxed(cases.len(), limits),
        CheckSpec::ProbeScript { limits, .. } => sandboxed(1, limits),
        _ => base,
    }
}

async fn decide(
    driver: &dyn EnvironmentDriver,
    check: &Check,
    ctx: &Context<'_>,
) -> Result<Verdict, Undecided> {
    let run = Runner { driver, ctx };
    match &check.spec {
        CheckSpec::Answer {
            prompt,
            expect,
            compare,
        } => run.answer(&check.id, prompt, expect, *compare),
        CheckSpec::Service { unit, expect } => run.service(unit, expect).await,
        CheckSpec::Http {
            url,
            from,
            method,
            expect,
        } => {
            run.http(url, from.as_deref(), method.as_deref(), expect)
                .await
        }
        CheckSpec::Tcp {
            host,
            port,
            from,
            expect,
        } => {
            let open = run.connects(host, *port, from.as_deref()).await?;
            Ok(match (open, expect.open) {
                (true, true) | (false, false) => Ok(()),
                (false, true) => Err(format!("{host}:{port} ga ulanib bo'lmadi.")),
                (true, false) => Err(format!("{host}:{port} ga ulanish hali ham ochiq.")),
            })
        }
        CheckSpec::Dns { name, from, expect } => run.dns(name, from.as_deref(), expect).await,
        CheckSpec::File { path, expect } => run.file(path, expect).await,
        CheckSpec::K8sResource {
            api_version,
            kind,
            namespace,
            name,
            label_selector,
            expect,
        } => {
            let objects = run
                .objects(
                    api_version,
                    kind,
                    namespace.as_deref(),
                    name.as_deref(),
                    label_selector.as_deref(),
                )
                .await?;
            Ok(resource_verdict(
                kind,
                name.as_deref(),
                &objects,
                expect,
                ctx,
            ))
        }
        CheckSpec::BehaviourProbe {
            action,
            from,
            manifest,
            target,
            subject,
            namespace,
            expect,
            message_matches,
        } => {
            run.probe(
                *action,
                Probe {
                    from: from.as_deref(),
                    manifest: manifest.as_deref(),
                    target: target.as_deref(),
                    subject: subject.as_deref(),
                    namespace: namespace.as_deref(),
                },
                *expect,
                message_matches.as_deref(),
            )
            .await
        }
        CheckSpec::ScriptTest {
            path,
            cases,
            limits,
        } => run.script(path, cases, limits).await,
        CheckSpec::ProbeScript {
            script,
            expect,
            limits,
        } => run.probe_script(script, expect, limits).await,
        CheckSpec::Policy { collect, rego } => run.policy(collect, rego).await,
    }
}

struct Runner<'a> {
    driver: &'a dyn EnvironmentDriver,
    ctx: &'a Context<'a>,
}

/// A behaviour probe's fields besides its action and outcome.
#[derive(Debug, Clone, Copy)]
struct Probe<'a> {
    from: Option<&'a str>,
    manifest: Option<&'a str>,
    target: Option<&'a str>,
    subject: Option<&'a str>,
    namespace: Option<&'a str>,
}

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

/// `parts` under `timeout GUARD_SECONDS`.
fn guarded(parts: &[&str]) -> Vec<String> {
    let mut all = argv(&["timeout", &GUARD_SECONDS.to_string()]);
    all.extend(argv(parts));
    all
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Runner<'_> {
    fn fill(&self, text: &str) -> Result<String, Undecided> {
        seed::fill(text, self.ctx.seeds, self.ctx.builtins)
            .map_err(|error| Undecided::Broken(format!("placeholder: {error}")))
    }

    async fn exec(
        &self,
        target: ExecTarget,
        principal: ExecPrincipal,
        argv: Vec<String>,
        stdin: Option<Vec<u8>>,
    ) -> Result<ExecOutput, Undecided> {
        let (argv, timeout) = match target {
            ExecTarget::Probe { .. } => {
                let mut waited: Vec<String> =
                    ["sh", "-c", PROBE_WAIT, "sh"].map(str::to_owned).into();
                waited.extend(argv);
                (waited, CHECK_TIMEOUT + PROBE_START)
            }
            ExecTarget::Checker => (argv, CHECK_TIMEOUT),
        };
        let request = ExecRequest {
            target,
            principal,
            argv,
            stdin,
            timeout,
            memory_limit_mib: None,
        };
        let output = self.driver.exec_for_checker(self.ctx.env, &request).await?;
        if output.timed_out {
            return Err(Undecided::Broken(format!(
                "`{}` timed out",
                request.argv.first().map_or("", String::as_str)
            )));
        }
        Ok(output)
    }

    /// As the checker, at its own vantage point.
    async fn checker(&self, parts: Vec<String>) -> Result<ExecOutput, Undecided> {
        self.exec(ExecTarget::Checker, ExecPrincipal::Checker, parts, None)
            .await
    }

    /// Where a network check starts: `k8s` with `from` is a probe pod with that pod's labels.
    async fn vantage(&self, from: Option<&str>) -> Result<ExecTarget, Undecided> {
        let (EnvironmentKind::K8s, Some(from)) = (self.ctx.kind, from) else {
            return Ok(ExecTarget::Checker);
        };
        let (namespace, pod) = from
            .split_once('/')
            .ok_or_else(|| Undecided::Broken(format!("`from` {from} is not namespace/pod")))?;
        let found = self
            .checker(argv(&[
                "kubectl", "get", "pod", pod, "-n", namespace, "-o", "json",
            ]))
            .await?;
        if found.exit_code != 0 {
            return Err(Undecided::Broken(format!("the pod {from} is not there")));
        }
        let pod: Value = serde_json::from_slice(&found.stdout)
            .map_err(|error| Undecided::Broken(format!("pod {from}: {error}")))?;
        let labels = pod["metadata"]["labels"]
            .as_object()
            .map(|labels| {
                labels
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        Ok(ExecTarget::Probe {
            namespace: namespace.to_owned(),
            labels,
        })
    }

    fn answer(
        &self,
        id: &str,
        prompt: &str,
        expect: &str,
        compare: AnswerMatch,
    ) -> Result<Verdict, Undecided> {
        let Some(given) = self.ctx.answers.get(id) else {
            return Ok(Err(format!(
                "Javob kiritilmagan: «{prompt}» maydonini to'ldiring."
            )));
        };
        let given = given.trim();
        let expected = self.fill(expect)?;
        let expected = expected.trim();
        let right = match compare {
            AnswerMatch::Exact => given == expected,
            AnswerMatch::CaseInsensitive => given.to_lowercase() == expected.to_lowercase(),
            AnswerMatch::Regex => labs::validate::compile(&format!("^(?:{expected})$"))
                .map_err(|error| Undecided::Broken(format!("answer regex: {error}")))?
                .is_match(given),
        };
        Ok(if right {
            Ok(())
        } else {
            Err(format!(
                "«{prompt}» uchun javob noto'g'ri. Qayta tekshirib ko'ring."
            ))
        })
    }

    async fn service(&self, unit: &str, expect: &ServiceExpect) -> Result<Verdict, Undecided> {
        if let Some(active) = expect.active {
            let out = self
                .checker(argv(&["systemctl", "is-active", unit]))
                .await?;
            let is = text(&out.stdout).trim() == "active";
            if is != active {
                return Ok(Err(if active {
                    format!("{unit} xizmati ishlamayapti.")
                } else {
                    format!("{unit} xizmati hali ham ishlayapti.")
                }));
            }
        }
        if let Some(enabled) = expect.enabled {
            let out = self
                .checker(argv(&["systemctl", "is-enabled", unit]))
                .await?;
            let is = text(&out.stdout).trim() == "enabled";
            if is != enabled {
                return Ok(Err(if enabled {
                    format!("{unit} xizmati tizim yuklanganda avtomatik ishga tushmaydi.")
                } else {
                    format!("{unit} xizmati hali ham avtomatik ishga tushadi.")
                }));
            }
        }
        Ok(Ok(()))
    }

    async fn http(
        &self,
        url: &str,
        from: Option<&str>,
        method: Option<&str>,
        expect: &HttpExpect,
    ) -> Result<Verdict, Undecided> {
        let url = self.fill(url)?;
        let method = method.unwrap_or("GET").to_uppercase();
        let seconds = PROBE_SECONDS.to_string();
        let (status, body) = match self.ctx.kind {
            _ if from == Some(OUTSIDE) => self.fetch_outside(&url, &method).await?,
            EnvironmentKind::Linux => {
                let target = self.vantage(from).await?;
                let out = self
                    .exec(
                        target,
                        ExecPrincipal::Checker,
                        argv(&[
                            "curl",
                            "-sS",
                            "-o",
                            "-",
                            "-w",
                            "\n%{http_code}",
                            "--max-time",
                            &seconds,
                            "-X",
                            &method,
                            &url,
                        ]),
                        None,
                    )
                    .await?;
                let stdout = text(&out.stdout);
                let (body, code) = stdout.rsplit_once('\n').unwrap_or(("", &stdout));
                let status = code.trim().parse::<u16>().ok().filter(|code| *code != 0);
                (status, body.to_owned())
            }
            EnvironmentKind::K8s => {
                if method != "GET" {
                    return Err(Undecided::Broken(
                        "k8s http checks support GET only".to_owned(),
                    ));
                }
                let target = self.vantage(from).await?;
                let out = self
                    .exec(
                        target,
                        ExecPrincipal::Checker,
                        guarded(&["wget", "-S", "-O", "-", "-T", &seconds, &url]),
                        None,
                    )
                    .await?;
                let status = labs::validate::compile(r"HTTP/[0-9.]+ ([0-9]{3})")
                    .ok()
                    .and_then(|re| {
                        re.captures_iter(&text(&out.stderr))
                            .last()
                            .and_then(|c| c[1].parse::<u16>().ok())
                    });
                (status, text(&out.stdout))
            }
        };
        let Some(status) = status else {
            return Ok(Err(format!("{url} manzili javob bermadi.")));
        };
        if let Some(wanted) = expect.status
            && wanted != status
        {
            return Ok(Err(format!(
                "{url} so'roviga kutilgan javob kelmadi (holat kodi {status})."
            )));
        }
        if let Some(pattern) = &expect.body_matches {
            let re = labs::validate::compile(&self.fill(pattern)?)
                .map_err(|error| Undecided::Broken(format!("body regex: {error}")))?;
            let cut = body
                .char_indices()
                .nth(BODY_LIMIT)
                .map_or(body.len(), |(i, _)| i);
            if !re.is_match(&body[..cut]) {
                return Ok(Err(format!(
                    "{url} javob berdi, lekin javob mazmuni talabga mos emas."
                )));
            }
        }
        Ok(Ok(()))
    }

    /// An outside `http` request ([`OUTSIDE`]): the status (`None` when the machine did not
    /// answer, or not with HTTP, within [`PROBE_SECONDS`]) and the start of the body.
    async fn fetch_outside(
        &self,
        url: &str,
        method: &str,
    ) -> Result<(Option<u16>, String), Undecided> {
        let target = labs::check::outside_url(url)
            .map_err(|error| Undecided::Broken(format!("outside url {url}: {error}")))?;
        let seconds = Duration::from_secs(PROBE_SECONDS);
        let Some(connection) = self
            .driver
            .connect_outside(self.ctx.env, target.port, seconds)
            .await?
        else {
            return Ok((None, String::new()));
        };
        Ok(
            match tokio::time::timeout(seconds, fetch(connection, &target, method)).await {
                Ok(Ok((status, body))) => (Some(status), body),
                Ok(Err(error)) => {
                    tracing::debug!(%url, error = %format!("{error:#}"), "no HTTP answer");
                    (None, String::new())
                }
                Err(_) => (None, String::new()),
            },
        )
    }

    /// Whether a TCP connection to `host:port` opens from the vantage point; [`OUTSIDE`]: whether
    /// the machine's port accepts a connection from outside it.
    async fn connects(&self, host: &str, port: u16, from: Option<&str>) -> Result<bool, Undecided> {
        if from == Some(OUTSIDE) {
            let seconds = Duration::from_secs(PROBE_SECONDS);
            return Ok(self
                .driver
                .connect_outside(self.ctx.env, port, seconds)
                .await?
                .is_some());
        }
        let host = self.fill(host)?;
        let target = self.vantage(from).await?;
        let seconds = PROBE_SECONDS.to_string();
        let port = port.to_string();
        let parts = match self.ctx.kind {
            EnvironmentKind::Linux => argv(&[
                "timeout",
                &seconds,
                "bash",
                "-c",
                "exec 3<>\"/dev/tcp/$0/$1\"",
                &host,
                &port,
            ]),
            EnvironmentKind::K8s => guarded(&["nc", "-z", "-w", &seconds, &host, &port]),
        };
        let out = self
            .exec(target, ExecPrincipal::Checker, parts, None)
            .await?;
        Ok(out.exit_code == 0)
    }

    /// The addresses `name` resolves to from the vantage point (empty when it does not).
    async fn resolve(&self, name: &str, from: Option<&str>) -> Result<Vec<String>, Undecided> {
        let name = self.fill(name)?;
        let target = self.vantage(from).await?;
        let parts = match self.ctx.kind {
            EnvironmentKind::Linux => guarded(&["getent", "ahosts", &name]),
            EnvironmentKind::K8s => guarded(&["nslookup", &name]),
        };
        let out = self
            .exec(target, ExecPrincipal::Checker, parts, None)
            .await?;
        if out.exit_code != 0 {
            return Ok(Vec::new());
        }
        let stdout = text(&out.stdout);
        let mut addresses: Vec<String> = match self.ctx.kind {
            EnvironmentKind::Linux => stdout
                .lines()
                .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
                .collect(),
            // busybox: the server's lines, then `Name:` and the answer's `Address: …` lines.
            EnvironmentKind::K8s => stdout
                .lines()
                .skip_while(|line| !line.trim_start().starts_with("Name:"))
                .filter(|line| line.trim_start().starts_with("Address"))
                .filter_map(|line| {
                    let (_, rest) = line.split_once(':')?;
                    rest.split_whitespace().next().map(str::to_owned)
                })
                .collect(),
        };
        addresses.dedup();
        Ok(addresses)
    }

    async fn dns(
        &self,
        name: &str,
        from: Option<&str>,
        expect: &DnsExpect,
    ) -> Result<Verdict, Undecided> {
        let addresses = self.resolve(name, from).await?;
        let resolves = !addresses.is_empty();
        if resolves != expect.resolves {
            return Ok(Err(if expect.resolves {
                format!("{name} nomi aniqlanmadi: DNS so'rovi javobsiz qoldi.")
            } else {
                format!("{name} nomi hali ham aniqlanyapti.")
            }));
        }
        if let Some(pattern) = &expect.address_matches {
            let re = labs::validate::compile(&self.fill(pattern)?)
                .map_err(|error| Undecided::Broken(format!("address regex: {error}")))?;
            if !addresses.iter().any(|address| re.is_match(address)) {
                return Ok(Err(format!(
                    "{name} nomi aniqlandi, lekin kutilgan manzilga emas."
                )));
            }
        }
        Ok(Ok(()))
    }

    async fn file(&self, path: &str, expect: &FileExpect) -> Result<Verdict, Undecided> {
        let path = self.fill(path)?;
        let (prefix, file): (Vec<String>, String) = match self.ctx.kind {
            EnvironmentKind::Linux => (Vec::new(), path.clone()),
            EnvironmentKind::K8s => {
                let (pod, file) = path
                    .split_once(':')
                    .ok_or_else(|| Undecided::Broken(format!("{path} is not ns/pod:path")))?;
                let (namespace, pod) = pod
                    .split_once('/')
                    .ok_or_else(|| Undecided::Broken(format!("{path} is not ns/pod:path")))?;
                (
                    argv(&["kubectl", "exec", "-n", namespace, pod, "--"]),
                    file.to_owned(),
                )
            }
        };
        let with = |rest: &[&str]| -> Vec<String> {
            let mut parts = prefix.clone();
            parts.extend(argv(rest));
            parts
        };
        let stat = self
            .checker(with(&["stat", "-c", "%a %U %G", &file]))
            .await?;
        let exists = stat.exit_code == 0;
        if exists != expect.exists {
            return Ok(Err(if expect.exists {
                format!("{file} fayli topilmadi.")
            } else {
                format!("{file} fayli hali ham mavjud.")
            }));
        }
        if !exists {
            return Ok(Ok(()));
        }
        let stat = text(&stat.stdout);
        let mut fields = stat.split_whitespace();
        let (mode, owner, group) = (
            fields.next().unwrap_or(""),
            fields.next().unwrap_or(""),
            fields.next().unwrap_or(""),
        );
        if let Some(wanted) = &expect.mode
            && wanted.trim_start_matches('0') != mode.trim_start_matches('0')
        {
            return Ok(Err(format!(
                "{file} faylining ruxsatlari talabga mos emas."
            )));
        }
        if expect
            .owner
            .as_deref()
            .is_some_and(|wanted| wanted != owner)
            || expect
                .group
                .as_deref()
                .is_some_and(|wanted| wanted != group)
        {
            return Ok(Err(format!("{file} faylining egasi talabga mos emas.")));
        }
        if let Some(pattern) = &expect.content_matches {
            let re = labs::validate::compile(&self.fill(pattern)?)
                .map_err(|error| Undecided::Broken(format!("content regex: {error}")))?;
            let content = self
                .checker(with(&["head", "-c", "1048576", &file]))
                .await?;
            if !re.is_match(&text(&content.stdout)) {
                return Ok(Err(format!("{file} faylining mazmuni talabga mos emas.")));
            }
        }
        Ok(Ok(()))
    }

    /// The objects of a kind (a `List`'s items, one object, or none).
    async fn objects(
        &self,
        api_version: &str,
        kind: &str,
        namespace: Option<&str>,
        name: Option<&str>,
        selector: Option<&str>,
    ) -> Result<Vec<Value>, Undecided> {
        let resource = resource_name(api_version, kind);
        let mut parts = argv(&["kubectl", "get", &resource]);
        match namespace {
            Some(namespace) => parts.extend(argv(&["-n", &self.fill(namespace)?])),
            None if name.is_none() => parts.push("-A".to_owned()),
            None => {}
        }
        if let Some(name) = name {
            parts.push(self.fill(name)?);
        }
        if let Some(selector) = selector {
            parts.extend(argv(&["-l", &self.fill(selector)?]));
        }
        // With managedFields: a policy can tell who set a field, such as OpenTofu's kubernetes
        // provider (D-183); kubectl leaves them out of JSON by default.
        parts.extend(argv(&[
            "-o",
            "json",
            "--show-managed-fields",
            "--ignore-not-found",
        ]));
        let out = self.checker(parts).await?;
        if out.exit_code != 0 {
            return Err(Undecided::Broken(format!(
                "kubectl get {resource}: {}",
                text(&out.stderr).trim()
            )));
        }
        if out.stdout.iter().all(u8::is_ascii_whitespace) {
            return Ok(Vec::new());
        }
        let value: Value = serde_json::from_slice(&out.stdout)
            .map_err(|error| Undecided::Broken(format!("kubectl get {resource}: {error}")))?;
        Ok(match value.get("items") {
            Some(Value::Array(items)) => items.clone(),
            _ => vec![value],
        })
    }

    async fn probe(
        &self,
        action: ProbeAction,
        probe: Probe<'_>,
        expect: ProbeOutcome,
        message_matches: Option<&str>,
    ) -> Result<Verdict, Undecided> {
        let Probe {
            from,
            manifest,
            target,
            subject,
            namespace,
        } = probe;
        let missing = || Undecided::Broken(format!("{action} probe without its field"));
        let allowed = match action {
            ProbeAction::Create => {
                let manifest = self.fill(manifest.ok_or_else(missing)?)?;
                let created = self
                    .exec(
                        ExecTarget::Checker,
                        ExecPrincipal::Learner,
                        argv(&["kubectl", "create", "-f", "-"]),
                        Some(manifest.clone().into_bytes()),
                    )
                    .await?;
                if created.exit_code == 0 {
                    // The probe's objects never stay.
                    let _ = self
                        .exec(
                            ExecTarget::Checker,
                            ExecPrincipal::Checker,
                            argv(&[
                                "kubectl",
                                "delete",
                                "-f",
                                "-",
                                "--ignore-not-found",
                                "--wait=false",
                            ]),
                            Some(manifest.into_bytes()),
                        )
                        .await?;
                    true
                } else {
                    let refusal = text(&created.stderr);
                    let because = match message_matches {
                        Some(pattern) => labs::validate::compile(&self.fill(pattern)?)
                            .map_err(|error| Undecided::Broken(format!("message regex: {error}")))?
                            .is_match(&refusal),
                        None => true,
                    };
                    if expect == ProbeOutcome::Denied && !because {
                        return Ok(Err(
                            "Obyekt rad etildi, lekin kutilgan sabab bilan emas.".to_owned()
                        ));
                    }
                    false
                }
            }
            ProbeAction::Connect => {
                let target = target.ok_or_else(missing)?;
                let (host, port) = target
                    .rsplit_once(':')
                    .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)))
                    .ok_or_else(|| Undecided::Broken(format!("{target} is not host:port")))?;
                self.connects(host, port, from).await?
            }
            ProbeAction::Resolve => !self
                .resolve(target.ok_or_else(missing)?, from)
                .await?
                .is_empty(),
            ProbeAction::Access => {
                let target = self.fill(target.ok_or_else(missing)?)?;
                let subject = self.fill(subject.ok_or_else(missing)?)?;
                self.can(&target, &subject, namespace).await?
            }
        };
        let shown = target.unwrap_or_default();
        Ok(match (action, expect, allowed) {
            (_, ProbeOutcome::Allowed, true) | (_, ProbeOutcome::Denied, false) => Ok(()),
            (ProbeAction::Create, ProbeOutcome::Denied, true) => {
                Err("Talabga zid obyekt yaratildi: himoya ishlamayapti.".to_owned())
            }
            (ProbeAction::Create, ProbeOutcome::Allowed, false) => {
                Err("Obyektni yaratib bo'lmadi: u rad etildi.".to_owned())
            }
            (ProbeAction::Connect, ProbeOutcome::Denied, true) => {
                Err(format!("{shown} ga ulanish hali ham ochiq."))
            }
            (ProbeAction::Connect, ProbeOutcome::Allowed, false) => {
                Err(format!("{shown} ga ulanib bo'lmadi."))
            }
            (ProbeAction::Resolve, ProbeOutcome::Denied, true) => {
                Err(format!("{shown} nomi hali ham aniqlanyapti."))
            }
            (ProbeAction::Resolve, ProbeOutcome::Allowed, false) => {
                Err(format!("{shown} nomi aniqlanmadi."))
            }
            (ProbeAction::Access, ProbeOutcome::Denied, true) => Err(format!(
                "{} hali ham `{shown}` amalini bajara oladi.",
                subject.unwrap_or_default()
            )),
            (ProbeAction::Access, ProbeOutcome::Allowed, false) => Err(format!(
                "{} `{shown}` amalini bajara olmayapti.",
                subject.unwrap_or_default()
            )),
        })
    }

    /// `kubectl auth can-i` as `subject`, with the checker's credentials (which may impersonate):
    /// exit 0 is yes, 1 is no, anything else the checker's own problem (D-182).
    async fn can(
        &self,
        target: &str,
        subject: &str,
        namespace: Option<&str>,
    ) -> Result<bool, Undecided> {
        let mut parts = vec!["kubectl".to_owned(), "auth".to_owned(), "can-i".to_owned()];
        parts.extend(target.split_whitespace().map(str::to_owned));
        if let Some(namespace) = namespace {
            parts.extend(argv(&["-n", &self.fill(namespace)?]));
        }
        parts.push(format!("--as={subject}"));
        parts.push("--quiet".to_owned());
        let out = self.checker(parts).await?;
        match out.exit_code {
            0 => Ok(true),
            1 => Ok(false),
            code => Err(Undecided::Broken(format!(
                "kubectl auth can-i {target} (exit {code}): {}",
                text(&out.stderr).trim()
            ))),
        }
    }

    /// Runs `argv` as the sandbox principal with a script check's limits.
    async fn sandbox(
        &self,
        argv: Vec<String>,
        stdin: Option<Vec<u8>>,
        limits: &ScriptLimits,
    ) -> Result<ExecOutput, Undecided> {
        let request = ExecRequest {
            target: ExecTarget::Checker,
            principal: ExecPrincipal::Sandbox,
            argv,
            stdin,
            timeout: Duration::from_secs(u64::from(limits.seconds)),
            memory_limit_mib: Some(limits.memory_mib),
        };
        Ok(self.driver.exec_for_checker(self.ctx.env, &request).await?)
    }

    /// Whether a sandbox's output is what `expect` asks for.
    fn expected(&self, out: &ExecOutput, expect: &ScriptExpect) -> Result<bool, Undecided> {
        let stdout = text(&out.stdout);
        let mut right = out.exit_code == expect.exit_code.unwrap_or(0);
        if let Some(wanted) = &expect.stdout {
            right &= stdout.trim_end() == self.fill(wanted)?.trim_end();
        }
        if let Some(pattern) = &expect.stdout_matches {
            right &= labs::validate::compile(&self.fill(pattern)?)
                .map_err(|error| Undecided::Broken(format!("stdout regex: {error}")))?
                .is_match(&stdout);
        }
        Ok(right)
    }

    /// The command that runs the learner's script in the sandbox: the script itself on a `linux`
    /// machine; in a `k8s` session, the script read from the learner's shell and written at the
    /// same path in the sandbox pod (D-187). `Err` is the learner's message.
    async fn script_command(&self, path: &str) -> Result<Result<Vec<String>, String>, Undecided> {
        if self.ctx.kind == EnvironmentKind::Linux {
            return Ok(Ok(vec![path.to_owned()]));
        }
        let [namespace, pod] = LEARNER_SHELL;
        let bytes = SCRIPT_BYTES.to_string();
        let read = self
            .checker(argv(&[
                "kubectl",
                "exec",
                "-n",
                namespace,
                pod,
                "--",
                "sh",
                "-c",
                READ_SCRIPT,
                "sh",
                path,
                &bytes,
            ]))
            .await?;
        match read.exit_code {
            0 => Ok(Ok(argv(&[
                "sh",
                "-c",
                RUN_SCRIPT,
                "sh",
                text(&read.stdout).trim(),
                path,
            ]))),
            125 => Ok(Err(format!(
                "{path} skripti juda katta ({} KiB dan ortiq).",
                SCRIPT_BYTES / 1024
            ))),
            126 => Ok(Err(format!(
                "{path} skripti topilmadi yoki ishga tushirib bo'lmadi."
            ))),
            code => Err(Undecided::Broken(format!(
                "reading {path} in the shell: exit {code}: {}",
                text(&read.stderr).trim()
            ))),
        }
    }

    async fn script(
        &self,
        path: &str,
        cases: &[ScriptCase],
        limits: &ScriptLimits,
    ) -> Result<Verdict, Undecided> {
        let path = self.fill(path)?;
        let command = match self.script_command(&path).await? {
            Ok(command) => command,
            Err(message) => return Ok(Err(message)),
        };
        for (n, case) in cases.iter().enumerate() {
            let mut parts = command.clone();
            for arg in &case.args {
                parts.push(self.fill(arg)?);
            }
            let stdin = match &case.stdin {
                Some(stdin) => Some(self.fill(stdin)?.into_bytes()),
                None => None,
            };
            let out = self.sandbox(parts, stdin, limits).await?;
            let number = n + 1;
            if out.timed_out {
                return Ok(Err(format!(
                    "{path} skripti {number}-sinovda vaqt chegarasidan oshib ketdi."
                )));
            }
            if out.exit_code == 126 || out.exit_code == 127 {
                return Ok(Err(format!(
                    "{path} skripti topilmadi yoki ishga tushirib bo'lmadi."
                )));
            }
            if !self.expected(&out, &case.expect)? {
                return Ok(Err(format!(
                    "{path} skripti {number}-sinovda kutilgan natijani bermadi."
                )));
            }
        }
        Ok(Ok(()))
    }

    /// The lab's own script (`bash -c`) in the sandbox: what the learner built, seen from a pod
    /// that starts fresh for each check (D-187).
    async fn probe_script(
        &self,
        script: &str,
        expect: &ScriptExpect,
        limits: &ScriptLimits,
    ) -> Result<Verdict, Undecided> {
        let script = self.fill(script)?;
        let out = self
            .sandbox(argv(&["bash", "-c", &script]), None, limits)
            .await?;
        if out.timed_out {
            return Ok(Err(
                "Tekshiruv vaqt chegarasida natija olmadi: xizmat javob bermayapti.".to_owned(),
            ));
        }
        Ok(if self.expected(&out, expect)? {
            Ok(())
        } else {
            Err("Natija kutilganidek emas.".to_owned())
        })
    }

    async fn policy(&self, collect: &[Collect], rego: &str) -> Result<Verdict, Undecided> {
        let mut objects = Vec::new();
        for what in collect {
            objects.extend(
                self.objects(
                    &what.api_version,
                    &what.kind,
                    what.namespace.as_deref(),
                    None,
                    None,
                )
                .await?,
            );
        }
        let rego = self.fill(rego)?;
        let denied = crate::rego::deny(&rego, &serde_json::json!({ "objects": objects }))
            .map_err(|error| Undecided::Broken(format!("rego: {error:#}")))?;
        Ok(if denied == 0 {
            Ok(())
        } else {
            Err(format!(
                "Siyosat tekshiruvi {denied} ta qoidabuzarlik topdi."
            ))
        })
    }
}

/// One HTTP/1.1 request over `connection` to the machine (`Host: machine[:port]`, `Connection:
/// close`): the status and the body's first [`BODY_LIMIT`] characters at most.
async fn fetch(
    connection: Box<dyn Connection>,
    target: &OutsideUrl,
    method: &str,
) -> anyhow::Result<(u16, String)> {
    let (mut sender, driving) =
        hyper::client::conn::http1::handshake(TokioIo::new(connection)).await?;
    let driving = tokio::spawn(driving);
    let host = match target.port {
        80 => MACHINE.to_owned(),
        port => format!("{MACHINE}:{port}"),
    };
    let request = http::Request::builder()
        .method(method)
        .uri(target.target.as_str())
        .header(http::header::HOST, host)
        .header(http::header::USER_AGENT, USER_AGENT)
        .header(http::header::CONNECTION, "close")
        .body(http_body_util::Empty::<hyper::body::Bytes>::new())?;
    let response = sender.send_request(request).await;
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            driving.abort();
            return Err(error.into());
        }
    };
    let status = response.status().as_u16();
    let mut body = response.into_body();
    let mut bytes = Vec::new();
    // UTF-8 takes at most 4 bytes a character.
    while bytes.len() < 4 * BODY_LIMIT {
        match body.frame().await {
            Some(Ok(frame)) => {
                if let Some(data) = frame.data_ref() {
                    bytes.extend_from_slice(data);
                }
            }
            // A body cut short still has its status and what came of it.
            Some(Err(_)) | None => break,
        }
    }
    driving.abort();
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

/// `kubectl get` resource argument: `kind` for the core group, else `kind.version.group`.
pub fn resource_name(api_version: &str, kind: &str) -> String {
    let kind = kind.to_lowercase();
    match api_version.split_once('/') {
        Some((group, version)) => format!("{kind}.{version}.{group}"),
        None => kind,
    }
}

fn resource_verdict(
    kind: &str,
    name: Option<&str>,
    objects: &[Value],
    expect: &ResourceExpect,
    ctx: &Context<'_>,
) -> Verdict {
    let shown = name.map_or_else(|| kind.to_owned(), |name| format!("{kind} {name}"));
    if objects.is_empty() == expect.exists {
        return Err(if expect.exists {
            format!("{shown} topilmadi.")
        } else {
            format!("{shown} hali ham mavjud.")
        });
    }
    if let Some(count) = expect.count
        && usize::try_from(count).ok() != Some(objects.len())
    {
        return Err(format!("{kind} obyektlari soni talabga mos emas."));
    }
    for object in objects {
        for field in &expect.fields {
            if !field_holds(object, field, ctx) {
                return Err(format!("{shown}: {} maydoni talabga mos emas.", field.path));
            }
        }
    }
    Ok(())
}

/// A field condition on one object; with several matches every match must hold.
fn field_holds(object: &Value, field: &FieldExpect, ctx: &Context<'_>) -> bool {
    let Ok(path) = serde_json_path::JsonPath::parse(&field.path) else {
        return false;
    };
    let nodes = path.query(object).all();
    if let Some(present) = field.present
        && present == nodes.is_empty()
    {
        return false;
    }
    if let Some(equals) = &field.equals {
        let equals = match equals {
            Value::String(text) => Value::String(
                seed::fill(text, ctx.seeds, ctx.builtins).unwrap_or_else(|_| text.clone()),
            ),
            other => other.clone(),
        };
        if nodes.is_empty() || nodes.iter().any(|node| **node != equals) {
            return false;
        }
    }
    if let Some(pattern) = &field.matches {
        let filled =
            seed::fill(pattern, ctx.seeds, ctx.builtins).unwrap_or_else(|_| pattern.clone());
        let Ok(re) = labs::validate::compile(&filled) else {
            return false;
        };
        let shown = |node: &Value| match node {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        if nodes.is_empty() || nodes.iter().any(|node| !re.is_match(&shown(node))) {
            return false;
        }
    }
    true
}
