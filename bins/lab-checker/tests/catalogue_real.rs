//! The lab catalogue end to end on the lab host (step 14 part 2, D-181), `#[ignore]`d: `make
//! test-labs-catalogue LAB_KUBECONFIG=… [CATALOGUE=id,id] [CATALOGUE_SESSIONS=3]`.
//!
//! Every lab with a test spec in `tests/catalogue/<id>.yaml` is solved two ways and once wrongly,
//! each in a fresh session, as production runs it:
//! - lab-orchestrator's driver provisions the session and runs the template's setup with
//!   `setup::commands`, the orchestrator's own code;
//! - the learner's script runs in the learner's shell, as the learner (`kubectl exec` into the
//!   shell pod, a login shell as the terminal's, with the shell's own ServiceAccount and the
//!   kubeconfig the image's profile writes): nothing the learner could not do;
//! - lab-checker's driver grades every check with `grade`, the checker's own code.
//!
//! A solution passes when its points reach `pass_points` (a learner may press "Tekshirish" again:
//! up to four gradings, 10 s apart). The wrong one must stay below `pass_points`, and the check it
//! names must fail with the template's own `fail_message`. Solutions live only in these specs.
//!
//! Needs the lab services' kubeconfigs (kubesec-deploy `make lab-cluster LAB_KUBECONFIG=…`), the
//! track image as `KUBESEC_LABS_SHELL_IMAGE` (kubesec-deploy `lab-images/images.lock`), and no
//! lab-orchestrator running against the same host: its reaper removes environments that no
//! session of its own holds. Sessions run `CATALOGUE_SESSIONS` (default 3) at once: the test host
//! holds 6 (D-179).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream;
use lab_checker::grade::{Context, grade};
use lab_drivers::Role;
use lab_drivers::vcluster::{VclusterConfig, VclusterDriver};
use labs::check::{CheckResult, CheckSpec, CheckStatus};
use labs::driver::{
    EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecPrincipal, ExecRequest,
    ExecTarget, ProvisionRequest,
};
use labs::seed::{self, Builtins};
use labs::template::{EnvironmentKind, LabTemplate};
use serde::Deserialize;

/// One lab's test spec.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    solutions: Vec<Script>,
    wrong: Wrong,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    name: String,
    run: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wrong {
    name: String,
    run: String,
    /// The check that must fail, with its `fail_message`.
    fails: String,
}

/// What one session showed.
#[derive(Debug)]
struct Outcome {
    lab: String,
    run: String,
    ok: bool,
    detail: String,
    seconds: f64,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn specs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/catalogue")
}

/// The labs to run: `CATALOGUE` (ids, comma-separated), or every spec.
fn chosen() -> Vec<String> {
    if let Ok(list) = std::env::var("CATALOGUE")
        && !list.trim().is_empty()
    {
        return list.split(',').map(|s| s.trim().to_owned()).collect();
    }
    let mut ids: Vec<String> = std::fs::read_dir(specs_dir())
        .unwrap()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".yaml").map(str::to_owned)
        })
        .collect();
    ids.sort();
    ids
}

fn load(id: &str) -> (LabTemplate, Spec) {
    let source = std::fs::read_to_string(root().join(format!("labs/{id}.yaml")))
        .unwrap_or_else(|e| panic!("labs/{id}.yaml: {e}"));
    let template = labs::validate::validate(&source)
        .unwrap_or_else(|errors| panic!("labs/{id}.yaml is invalid: {errors:?}"))
        .template;
    let spec = labs::validate::yaml(
        &std::fs::read_to_string(specs_dir().join(format!("{id}.yaml"))).unwrap(),
    )
    .unwrap_or_else(|e| panic!("tests/catalogue/{id}.yaml: {e:?}"));
    let spec: Spec =
        serde_json::from_value(spec).unwrap_or_else(|e| panic!("tests/catalogue/{id}.yaml: {e}"));
    assert_eq!(spec.solutions.len(), 2, "{id}: two solutions");
    assert!(
        template.checks.iter().any(|c| c.id == spec.wrong.fails),
        "{id}: the wrong run names no check of the lab"
    );
    (template, spec)
}

fn exec(argv: &[&str], stdin: Option<String>, seconds: u64) -> ExecRequest {
    ExecRequest {
        target: ExecTarget::Checker,
        principal: ExecPrincipal::Checker,
        argv: argv.iter().map(|a| (*a).to_owned()).collect(),
        stdin: stdin.map(String::into_bytes),
        timeout: Duration::from_secs(seconds),
        memory_limit_mib: None,
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Every check, with the learner's answers: the points and each result by check id.
async fn grade_all(
    checker: &VclusterDriver,
    env: &EnvironmentHandle,
    template: &LabTemplate,
    seeds: &BTreeMap<String, String>,
    builtins: &Builtins,
    answers: &BTreeMap<String, String>,
) -> Result<(u32, BTreeMap<String, CheckResult>), String> {
    let ctx = Context {
        env,
        kind: EnvironmentKind::K8s,
        seeds,
        builtins,
        answers,
    };
    let mut points = 0;
    let mut results = BTreeMap::new();
    for check in &template.checks {
        let result = grade(checker, check, &ctx)
            .await
            .map_err(|_| "the environment is gone".to_owned())?;
        points += result.points;
        results.insert(check.id.clone(), result);
    }
    Ok((points, results))
}

fn summary(results: &BTreeMap<String, CheckResult>) -> String {
    results
        .iter()
        .map(|(id, r)| {
            let seconds = f64::from(r.duration_ms) / 1000.0;
            format!("{id}={:?}:{}:{seconds:.1}s", r.status, r.points)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One session: provision, set up, the learner's script, grading. `fails`: the wrong run's check.
async fn session(
    template: &LabTemplate,
    script: &str,
    fails: Option<&str>,
) -> Result<String, String> {
    let orchestrator = VclusterDriver::new(VclusterConfig::from_env(Role::Orchestrator).unwrap());
    let checker = VclusterDriver::new(VclusterConfig::from_env(Role::Checker).unwrap());
    let registry = std::env::var("KUBESEC_LABS_REGISTRY").unwrap();
    let request = ProvisionRequest {
        environment_id: uuid::Uuid::now_v7(),
        kind: EnvironmentKind::K8s,
        template_id: template.id.clone(),
        template_version: template.version,
        resources: template.resources.clone(),
        options: template.environment.clone(),
        outside_ports: template.outside_ports(),
    };
    let env = match orchestrator.provision(&request).await {
        Ok(env) => env,
        Err(e) => {
            // What a failed provision made stays until the reaper removes it (in production):
            // here the test removes it, as the reaper does, so a failed run leaves nothing.
            if let Ok(listed) = orchestrator.list().await {
                for left in listed
                    .iter()
                    .filter(|h| h.environment_id == request.environment_id)
                {
                    if let Err(e) = orchestrator.destroy(left).await {
                        eprintln!("{}: destroy failed: {e:?}", template.id);
                    }
                }
            }
            return Err(format!("provision: {e:?}"));
        }
    };
    let outcome = run_in(
        &orchestrator,
        &checker,
        &env,
        template,
        &registry,
        script,
        fails,
    )
    .await;
    let removed = orchestrator.destroy(&env).await;
    if let Err(e) = removed {
        eprintln!("{}: destroy failed: {e:?}", template.id);
    }
    outcome
}

async fn run_in(
    orchestrator: &VclusterDriver,
    checker: &VclusterDriver,
    env: &EnvironmentHandle,
    template: &LabTemplate,
    registry: &str,
    script: &str,
    fails: Option<&str>,
) -> Result<String, String> {
    let started = Instant::now();
    loop {
        match orchestrator.status(env).await {
            Ok(EnvironmentStatus::Ready) => break,
            Ok(EnvironmentStatus::Provisioning(_)) | Err(_) => {}
            Ok(other) => return Err(format!("not ready: {other:?}")),
        }
        if started.elapsed() > Duration::from_secs(420) {
            return Err("not Ready in 420 s".into());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }

    let seeds = seed::draw(&template.seed).map_err(|e| format!("seeds: {e}"))?;
    let builtins = Builtins::new(registry, env.environment_id).with_shell_image(seed::shell_image(
        registry,
        std::env::var("KUBESEC_LABS_SHELL_IMAGE").ok(),
    ));
    for step in &template.setup {
        let commands =
            lab_orchestrator::setup::commands(EnvironmentKind::K8s, step, &seeds, &builtins)
                .map_err(|e| format!("setup: {e}"))?;
        for command in commands {
            let out = orchestrator
                .exec_for_checker(env, &command)
                .await
                .map_err(|e| format!("setup: {e:?}"))?;
            if out.exit_code != 0 || out.timed_out {
                return Err(format!(
                    "setup {:?} exit {}: {}",
                    command.argv.first(),
                    out.exit_code,
                    text(&out.stderr)
                ));
            }
        }
    }

    // The learner, in the shell: `kubectl exec` from the toolbox runs bash in the shell container,
    // as uid 1000 with the learner's ServiceAccount and home. A login shell, as the learner's
    // terminal is (`bash -l`), so the image's profile has run: it writes ~/.kube/config (D-184).
    let learner = exec(
        &[
            "kubectl", "exec", "-i", "-n", "default", "shell", "--", "bash", "-l", "-s",
        ],
        Some(format!("set -euo pipefail\ncd ~\n{script}")),
        300,
    );
    let out = orchestrator
        .exec_for_checker(env, &learner)
        .await
        .map_err(|e| format!("learner: {e:?}"))?;
    let stdout = text(&out.stdout);
    if out.exit_code != 0 || out.timed_out {
        return Err(format!(
            "the learner's script exit {}{}: {}{}",
            out.exit_code,
            if out.timed_out { " (timed out)" } else { "" },
            stdout,
            text(&out.stderr)
        ));
    }
    let answers: BTreeMap<String, String> = stdout
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("ANSWER ")?;
            let (id, value) = rest.split_once(' ')?;
            Some((id.to_owned(), value.trim().to_owned()))
        })
        .collect();

    let pass = template.pass_points;
    match fails {
        None => {
            let mut last = String::new();
            let mut last_results = BTreeMap::new();
            for attempt in 0..4 {
                if attempt > 0 {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
                let (points, results) =
                    grade_all(checker, env, template, &seeds, &builtins, &answers).await?;
                if results.values().any(|r| r.status == CheckStatus::Error) {
                    last = format!("an error: {}", summary(&results));
                    last_results = results;
                    continue;
                }
                if points >= pass {
                    return Ok(format!(
                        "{points}/{} ({})",
                        template.max_points(),
                        summary(&results)
                    ));
                }
                last = format!("{points} < {pass}: {}", summary(&results));
                last_results = results;
            }
            Err(format!(
                "{last}{}",
                policy_objects(orchestrator, env, template, &last_results).await
            ))
        }
        Some(check) => {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let (points, results) =
                grade_all(checker, env, template, &seeds, &builtins, &answers).await?;
            let result = &results[check];
            let expected = template
                .checks
                .iter()
                .find(|c| c.id == check)
                .and_then(|c| c.fail_message.clone())
                .map(|m| seed::fill(&m, &seeds, &builtins).unwrap());
            if points >= pass {
                return Err(format!("passed with {points}: {}", summary(&results)));
            }
            if result.status != CheckStatus::Failed {
                return Err(format!(
                    "{check} is {:?}: {}",
                    result.status,
                    summary(&results)
                ));
            }
            if expected.as_deref() != Some(result.message.as_str()) {
                return Err(format!(
                    "{check} said {:?}, not the template's {expected:?}",
                    result.message
                ));
            }
            Ok(format!("{points} < {pass}; {check}: {}", result.message))
        }
    }
}

/// For a solution that failed: what each failed policy collected, as kind/name and the managers of
/// its fields, to tell why without the environment, which is gone by then.
async fn policy_objects(
    orchestrator: &VclusterDriver,
    env: &EnvironmentHandle,
    template: &LabTemplate,
    results: &BTreeMap<String, CheckResult>,
) -> String {
    let mut out = String::new();
    for check in &template.checks {
        let CheckSpec::Policy { collect, .. } = &check.spec else {
            continue;
        };
        if results
            .get(&check.id)
            .is_none_or(|r| r.status == CheckStatus::Passed)
        {
            continue;
        }
        for c in collect {
            let resource = lab_checker::grade::resource_name(&c.api_version, &c.kind);
            let mut argv = vec!["kubectl", "get", resource.as_str()];
            match &c.namespace {
                Some(namespace) => argv.extend(["-n", namespace.as_str()]),
                None => argv.push("-A"),
            }
            argv.extend([
                "-o",
                "jsonpath={range .items[*]}{.kind}/{.metadata.name}:{range .metadata.managedFields[*]} {.manager}{end};{end}",
            ]);
            let shown = match orchestrator
                .exec_for_checker(env, &exec(&argv, None, 30))
                .await
            {
                Ok(out) => text(&out.stdout) + &text(&out.stderr),
                Err(e) => format!("{e:?}"),
            };
            out.push_str(&format!("\n  [{}] {resource}: {shown}", check.id));
        }
    }
    out
}

#[tokio::test]
#[ignore = "needs the lab host (make test-labs-catalogue LAB_KUBECONFIG=…)"]
async fn the_catalogue_labs_on_the_lab_host() {
    // A check that could not run says why only in its `warn!` (the learner sees a generic
    // message): print those, so a report's `Error` has its reason next to it.
    tracing_subscriber::fmt()
        .with_env_filter("warn")
        .with_writer(std::io::stderr)
        .with_target(false)
        .init();
    let sessions: usize = std::env::var("CATALOGUE_SESSIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let labs: Vec<(LabTemplate, Spec)> = chosen().iter().map(|id| load(id)).collect();
    let mut jobs = Vec::new();
    for (template, spec) in &labs {
        if template.kind != EnvironmentKind::K8s {
            eprintln!("{}: a linux lab; this test runs k8s labs only", template.id);
            continue;
        }
        for script in &spec.solutions {
            jobs.push((template, script.name.clone(), script.run.clone(), None));
        }
        jobs.push((
            template,
            format!("wrong: {}", spec.wrong.name),
            spec.wrong.run.clone(),
            Some(spec.wrong.fails.clone()),
        ));
    }
    let outcomes: Vec<Outcome> = stream::iter(jobs)
        .map(|(template, name, script, fails)| async move {
            let started = Instant::now();
            let result = session(template, &script, fails.as_deref()).await;
            let outcome = Outcome {
                lab: template.id.clone(),
                run: name,
                ok: result.is_ok(),
                detail: result.unwrap_or_else(|e| e),
                seconds: started.elapsed().as_secs_f64(),
            };
            eprintln!(
                "{} {} [{}] {:.0} s: {}",
                if outcome.ok { "PASS" } else { "FAIL" },
                outcome.lab,
                outcome.run,
                outcome.seconds,
                outcome.detail
            );
            outcome
        })
        .buffer_unordered(sessions)
        .collect()
        .await;

    let mut by_lab: BTreeMap<&str, Vec<&Outcome>> = BTreeMap::new();
    for outcome in &outcomes {
        by_lab.entry(&outcome.lab).or_default().push(outcome);
    }
    println!("\ncatalogue end to end on the lab host:");
    let mut failed = Vec::new();
    for (lab, runs) in &by_lab {
        let ok = runs.iter().all(|r| r.ok);
        println!(
            "{} {lab} ({} runs)",
            if ok { "READY" } else { "FAILED" },
            runs.len()
        );
        if !ok {
            failed.push(*lab);
        }
    }
    if let Ok(path) = std::env::var("CATALOGUE_REPORT") {
        let lines: Vec<String> = outcomes
            .iter()
            .map(|o| {
                format!(
                    "{}\t{}\t{}\t{:.0}\t{}",
                    o.lab,
                    if o.ok { "ok" } else { "fail" },
                    o.run,
                    o.seconds,
                    o.detail.replace(['\n', '\t'], " ")
                )
            })
            .collect();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    assert!(failed.is_empty(), "labs that failed: {failed:?}");
}
