//! Every check type against the fake driver's scripted answers (step 13, W2): what passes, what
//! fails with which message (Uzbek here; stored as a text that each reader gets in their own
//! language, step 19), and that no message reveals an expected value.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use lab_checker::grade::{Context, PROBE_WAIT, grade, resource_name};
use labs::check::{CheckResult, CheckStatus};
use labs::driver::{EnvironmentDriver, EnvironmentHandle, ProvisionRequest};
use labs::fake::{FakeDriver, failed, ok};
use labs::seed::Builtins;
use labs::template::{Check, EnvironmentKind, EnvironmentOptions, Resources};
use platform::i18n::Locale;
use serde_json::json;

struct Lab {
    driver: FakeDriver,
    env: EnvironmentHandle,
    kind: EnvironmentKind,
    seeds: BTreeMap<String, String>,
    builtins: Builtins,
}

async fn lab(kind: EnvironmentKind) -> Lab {
    let driver = FakeDriver::new(kind, 4);
    let env = driver
        .provision(&ProvisionRequest {
            environment_id: uuid::Uuid::now_v7(),
            kind,
            template_id: "t".to_owned(),
            template_version: 1,
            resources: Resources {
                cpu: "1".to_owned(),
                memory: "1Gi".to_owned(),
                ttl_minutes: 30,
                extend_minutes: 0,
                max_extends: 0,
            },
            options: EnvironmentOptions::default(),
            outside_ports: Vec::new(),
        })
        .await
        .unwrap();
    Lab {
        driver,
        env,
        kind,
        seeds: BTreeMap::from([("error_id".to_owned(), "ERR-AB12C".to_owned())]),
        builtins: Builtins::new("registry.lab:5000", uuid::Uuid::now_v7()),
    }
}

fn check(value: serde_json::Value) -> Check {
    serde_json::from_value(value).unwrap()
}

impl Lab {
    async fn run(&self, check: &Check, answers: &[(&str, &str)]) -> CheckResult {
        let answers: BTreeMap<String, String> = answers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let ctx = Context {
            env: &self.env,
            kind: self.kind,
            seeds: &self.seeds,
            builtins: &self.builtins,
            answers: &answers,
        };
        grade(&self.driver, check, &ctx).await.expect("reachable")
    }
}

fn passed(result: &CheckResult) {
    assert_eq!(result.status, CheckStatus::Passed, "{result:?}");
    assert_eq!(result.points, result.max_points);
    assert!(result.message.is_empty());
}

fn failed_with(result: &CheckResult, message: &str) {
    assert_eq!(result.status, CheckStatus::Failed, "{result:?}");
    assert_eq!(result.points, 0);
    assert_eq!(result.message, message);
    // The checker's own message is also stored as its text, which renders to the same Uzbek.
    if let Some(text) = &result.text {
        let again = text.resolve(&labs::texts::stored()).expect("a labs text");
        assert_eq!(again.render(Locale::Uz), message);
    }
}

#[tokio::test]
async fn answer_checks_compare_without_revealing_the_value() {
    let lab = lab(EnvironmentKind::Linux).await;
    let exact = check(json!({"id": "a", "type": "answer", "prompt": "Xato ID",
                             "expect": "{error_id}", "points": 40}));
    passed(&lab.run(&exact, &[("a", "  ERR-AB12C\n")]).await);
    let wrong = lab.run(&exact, &[("a", "err-ab12c")]).await;
    failed_with(
        &wrong,
        "«Xato ID» uchun javob notoʻgʻri. Qayta tekshirib koʻring.",
    );
    assert!(!wrong.message.contains("AB12C"));
    failed_with(
        &lab.run(&exact, &[]).await,
        "Javob kiritilmagan: «Xato ID» maydonini toʻldiring.",
    );
    let folded = check(
        json!({"id": "a", "type": "answer", "prompt": "P", "expect": "{error_id}",
                              "match": "case_insensitive", "points": 1}),
    );
    passed(&lab.run(&folded, &[("a", "err-ab12c")]).await);
    let pattern = check(json!({"id": "a", "type": "answer", "prompt": "P",
                               "expect": "[0-9]+ ta", "match": "regex", "points": 1}));
    passed(&lab.run(&pattern, &[("a", "12 ta")]).await);
    failed_with(
        &lab.run(&pattern, &[("a", "12 ta emas")]).await,
        "«P» uchun javob notoʻgʻri. Qayta tekshirib koʻring.",
    );
    assert!(lab.driver.commands().is_empty(), "answers run nothing");
}

#[tokio::test]
async fn service_checks_ask_systemd() {
    let lab = lab(EnvironmentKind::Linux).await;
    let active = check(json!({"id": "s", "type": "service", "unit": "payment-api",
                              "expect": {"active": true, "enabled": true}, "points": 40}));
    lab.driver
        .answer(&["systemctl", "is-active", "payment-api"], failed(3, ""));
    failed_with(
        &lab.run(&active, &[]).await,
        "payment-api xizmati ishlamayapti.",
    );
    lab.driver
        .answer(&["systemctl", "is-active", "payment-api"], ok("active\n"));
    lab.driver.answer(
        &["systemctl", "is-enabled", "payment-api"],
        ok("disabled\n"),
    );
    failed_with(
        &lab.run(&active, &[]).await,
        "payment-api xizmati tizim yuklanganda avtomatik ishga tushmaydi.",
    );
    lab.driver
        .answer(&["systemctl", "is-enabled", "payment-api"], ok("enabled\n"));
    passed(&lab.run(&active, &[]).await);
}

#[tokio::test]
async fn http_tcp_and_dns_on_a_machine() {
    let lab = lab(EnvironmentKind::Linux).await;
    let http = check(
        json!({"id": "h", "type": "http", "url": "http://localhost:8080/health",
                            "expect": {"status": 200, "body_matches": "ok"}, "points": 20}),
    );
    lab.driver
        .answer(&["curl"], failed(7, "connection refused"));
    failed_with(
        &lab.run(&http, &[]).await,
        "http://localhost:8080/health manzili javob bermadi.",
    );
    lab.driver.answer(&["curl"], ok("down\n503"));
    failed_with(
        &lab.run(&http, &[]).await,
        "http://localhost:8080/health soʻroviga kutilgan javob kelmadi (holat kodi 503).",
    );
    lab.driver.answer(&["curl"], ok("{\"status\":\"ok\"}\n200"));
    passed(&lab.run(&http, &[]).await);

    let tcp = check(
        json!({"id": "t", "type": "tcp", "host": "localhost", "port": 5432,
                           "expect": {"open": false}, "points": 5}),
    );
    lab.driver.answer(&["timeout"], ok(""));
    failed_with(
        &lab.run(&tcp, &[]).await,
        "localhost:5432 ga ulanish hali ham ochiq.",
    );
    lab.driver.answer(&["timeout"], failed(1, "refused"));
    passed(&lab.run(&tcp, &[]).await);

    let dns = check(json!({"id": "d", "type": "dns", "name": "db.internal",
                           "expect": {"resolves": true, "address_matches": "^10\\."},
                           "points": 5}));
    lab.driver
        .answer(&["timeout", "6", "getent", "ahosts"], failed(2, ""));
    failed_with(
        &lab.run(&dns, &[]).await,
        "db.internal nomi aniqlanmadi: DNS soʻrovi javobsiz qoldi.",
    );
    lab.driver.answer(
        &["timeout", "6", "getent", "ahosts"],
        ok("192.168.1.5 STREAM db.internal\n"),
    );
    failed_with(
        &lab.run(&dns, &[]).await,
        "db.internal nomi aniqlandi, lekin kutilgan manzilga emas.",
    );
    lab.driver.answer(
        &["timeout", "6", "getent", "ahosts"],
        ok("10.1.2.3 STREAM db.internal\n"),
    );
    passed(&lab.run(&dns, &[]).await);
}

#[tokio::test]
async fn http_and_tcp_from_outside_the_machine() {
    let lab = lab(EnvironmentKind::Linux).await;
    let http = check(json!({"id": "h", "type": "http", "from": "outside",
                            "url": "http://machine:8080/health?from={error_id}",
                            "expect": {"status": 200, "body_matches": "^ok"}, "points": 50}));
    let silent = "http://machine:8080/health?from=ERR-AB12C manzili javob bermadi.";
    failed_with(&lab.run(&http, &[]).await, silent);
    lab.driver.listen(8080, "SSH-2.0-OpenSSH_9.9\r\n");
    failed_with(&lab.run(&http, &[]).await, silent);
    lab.driver.listen(
        8080,
        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\n\r\ndown",
    );
    failed_with(
        &lab.run(&http, &[]).await,
        "http://machine:8080/health?from=ERR-AB12C soʻroviga kutilgan javob kelmadi (holat kodi \
         503).",
    );
    lab.driver.listen(8080, "HTTP/1.0 200 OK\r\n\r\nnot ok\n");
    failed_with(
        &lab.run(&http, &[]).await,
        "http://machine:8080/health?from=ERR-AB12C javob berdi, lekin javob mazmuni talabga mos \
         emas.",
    );
    // python3 -m http.server answers HTTP/1.0 and closes; a chunked HTTP/1.1 body reads too.
    lab.driver
        .listen(8080, "HTTP/1.0 200 OK\r\nContent-Length: 3\r\n\r\nok\n");
    passed(&lab.run(&http, &[]).await);
    lab.driver.listen(
        8080,
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n",
    );
    passed(&lab.run(&http, &[]).await);
    let sent = lab.driver.outside_requests();
    let last = sent.last().unwrap().to_lowercase();
    assert!(
        last.starts_with(
            "get /health?from=ERR-AB12C http/1.1\r\n"
                .to_lowercase()
                .as_str()
        ) && last.contains("host: machine:8080\r\n")
            && last.contains("connection: close\r\n")
            && last.contains("user-agent: kubesec-lab-checker\r\n"),
        "{last}"
    );

    let tcp = check(
        json!({"id": "t", "type": "tcp", "from": "outside", "host": "machine",
                           "port": 6379, "expect": {"open": false}, "points": 5}),
    );
    passed(&lab.run(&tcp, &[]).await);
    lab.driver.listen(6379, "");
    failed_with(
        &lab.run(&tcp, &[]).await,
        "machine:6379 ga ulanish hali ham ochiq.",
    );
    assert!(
        lab.driver.commands().is_empty(),
        "nothing ran in the machine"
    );
    assert_eq!(
        lab.driver.outside_connections(),
        [8080, 8080, 8080, 8080, 8080, 8080, 6379, 6379]
    );
}

#[tokio::test]
async fn file_checks_read_mode_owner_and_content() {
    let lab = lab(EnvironmentKind::Linux).await;
    let file = check(json!({"id": "f", "type": "file", "path": "/etc/app.conf",
                            "expect": {"mode": "0600", "owner": "app",
                                       "content_matches": "^port=8080$"},
                            "points": 10}));
    lab.driver.answer(&["stat"], failed(1, "No such file"));
    failed_with(&lab.run(&file, &[]).await, "/etc/app.conf fayli topilmadi.");
    lab.driver.answer(&["stat"], ok("644 app app\n"));
    failed_with(
        &lab.run(&file, &[]).await,
        "/etc/app.conf faylining ruxsatlari talabga mos emas.",
    );
    lab.driver.answer(&["stat"], ok("600 root root\n"));
    failed_with(
        &lab.run(&file, &[]).await,
        "/etc/app.conf faylining egasi talabga mos emas.",
    );
    lab.driver.answer(&["stat"], ok("600 app app\n"));
    lab.driver.answer(&["head"], ok("port=9090"));
    failed_with(
        &lab.run(&file, &[]).await,
        "/etc/app.conf faylining mazmuni talabga mos emas.",
    );
    lab.driver.answer(&["head"], ok("port=8080"));
    passed(&lab.run(&file, &[]).await);
}

#[tokio::test]
async fn script_tests_run_in_the_sandbox() {
    let lab = lab(EnvironmentKind::Linux).await;
    let script = check(
        json!({"id": "s", "type": "script_test", "path": "/home/student/sum.sh",
                              "cases": [{"args": ["2", "3"], "expect": {"stdout": "5"}},
                                        {"args": ["x"], "expect": {"exit_code": 2}}],
                              "points": 30}),
    );
    lab.driver
        .answer(&["/home/student/sum.sh"], failed(127, "not found"));
    failed_with(
        &lab.run(&script, &[]).await,
        "/home/student/sum.sh skripti topilmadi yoki ishga tushirib boʻlmadi.",
    );
    lab.driver.answer(&["/home/student/sum.sh"], ok("5\n"));
    failed_with(
        &lab.run(&script, &[]).await,
        "/home/student/sum.sh skripti 2-sinovda kutilgan natijani bermadi.",
    );
    lab.driver
        .answer(&["/home/student/sum.sh", "x"], failed(2, "not a number"));
    passed(&lab.run(&script, &[]).await);
}

/// In a `k8s` session the learner's script is read from their shell and run at the same path in
/// a sandbox pod; the lab's own `probe_script` runs there too (D-187).
#[tokio::test]
async fn k8s_scripts_are_read_from_the_shell_and_run_in_the_sandbox() {
    let lab = lab(EnvironmentKind::K8s).await;
    let script = check(
        json!({"id": "s", "type": "script_test", "path": "/home/student/sum.sh",
                              "cases": [{"args": ["2", "3"], "expect": {"stdout": "5"}},
                                        {"args": ["x"], "expect": {"exit_code": 2}}],
                              "points": 30}),
    );
    lab.driver.answer(&["kubectl", "exec"], failed(126, ""));
    failed_with(
        &lab.run(&script, &[]).await,
        "/home/student/sum.sh skripti topilmadi yoki ishga tushirib boʻlmadi.",
    );
    lab.driver.answer(&["kubectl", "exec"], failed(125, ""));
    failed_with(
        &lab.run(&script, &[]).await,
        "/home/student/sum.sh skripti juda katta (32 KiB dan ortiq).",
    );
    lab.driver
        .answer(&["kubectl", "exec"], failed(1, "pod not found"));
    assert_eq!(lab.run(&script, &[]).await.status, CheckStatus::Error);
    lab.driver
        .answer(&["kubectl", "exec"], ok("IyEvYmluL3NoCg==\n"));
    lab.driver.answer(&["sh", "-c"], ok("5\n"));
    failed_with(
        &lab.run(&script, &[]).await,
        "/home/student/sum.sh skripti 2-sinovda kutilgan natijani bermadi.",
    );
    let commands = lab.driver.commands();
    let read = &commands[commands.len() - 3];
    assert_eq!(read[..5], ["kubectl", "exec", "-n", "default", "shell"]);
    assert_eq!(read[read.len() - 2..], ["/home/student/sum.sh", "32768"]);
    let first = &commands[commands.len() - 2];
    assert_eq!(first[..2], ["sh", "-c"]);
    assert_eq!(
        first[3..],
        ["sh", "IyEvYmluL3NoCg==", "/home/student/sum.sh", "2", "3"]
    );

    let probe = check(json!({"id": "p", "type": "probe_script",
                              "script": "git ls-remote git://git.git/{error_id}.git",
                              "expect": {"stdout_matches": "refs/heads/{error_id}"},
                              "points": 20}));
    lab.driver
        .answer(&["bash", "-c"], ok("abc\trefs/heads/main\n"));
    failed_with(&lab.run(&probe, &[]).await, "Natija kutilganidek emas.");
    let commands = lab.driver.commands();
    assert_eq!(
        commands.last().unwrap(),
        &["bash", "-c", "git ls-remote git://git.git/ERR-AB12C.git"]
    );
    lab.driver
        .answer(&["bash", "-c"], ok("abc\trefs/heads/ERR-AB12C\n"));
    passed(&lab.run(&probe, &[]).await);
    lab.driver.answer(&["bash", "-c"], failed(1, "unreachable"));
    failed_with(&lab.run(&probe, &[]).await, "Natija kutilganidek emas.");
}

#[tokio::test]
async fn kubernetes_objects_fields_and_policies() {
    let lab = lab(EnvironmentKind::K8s).await;
    assert_eq!(resource_name("v1", "Pod"), "pod");
    assert_eq!(
        resource_name("networking.k8s.io/v1", "NetworkPolicy"),
        "networkpolicy.v1.networking.k8s.io"
    );
    let running = check(
        json!({"id": "r", "type": "k8s_resource", "api_version": "v1",
                               "kind": "Pod", "namespace": "team-a", "name": "debug",
                               "expect": {"fields": [{"path": "$.status.phase",
                                                      "equals": "Running"}]},
                               "points": 40}),
    );
    lab.driver.answer(&["kubectl", "get", "pod"], ok(""));
    failed_with(&lab.run(&running, &[]).await, "Pod debug topilmadi.");
    lab.driver.answer(
        &["kubectl", "get", "pod"],
        ok(&json!({"kind": "Pod", "status": {"phase": "Pending"}}).to_string()),
    );
    failed_with(
        &lab.run(&running, &[]).await,
        "Pod debug: $.status.phase maydoni talabga mos emas.",
    );
    lab.driver.answer(
        &["kubectl", "get", "pod"],
        ok(&json!({"kind": "Pod", "status": {"phase": "Running"}}).to_string()),
    );
    passed(&lab.run(&running, &[]).await);
    assert!(lab.driver.commands().last().unwrap().ends_with(&[
        "-n".to_owned(),
        "team-a".to_owned(),
        "debug".to_owned(),
        "-o".to_owned(),
        "json".to_owned(),
        "--show-managed-fields".to_owned(),
        "--ignore-not-found".to_owned()
    ]));

    let counted = check(json!({"id": "c", "type": "k8s_resource",
                               "api_version": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                               "namespace": "team-a", "expect": {"count": 1}, "points": 5}));
    lab.driver.answer(
        &["kubectl", "get", "networkpolicy.v1.networking.k8s.io"],
        ok(&json!({"kind": "List", "items": [{}, {}]}).to_string()),
    );
    failed_with(
        &lab.run(&counted, &[]).await,
        "NetworkPolicy obyektlari soni talabga mos emas.",
    );

    let policy = check(json!({"id": "p", "type": "policy",
        "collect": [{"api_version": "v1", "kind": "Pod", "namespace": "team-a"}],
        "rego": "package lab\n\ndeny contains msg if {\n  some pod in input.objects\n  pod.spec.hostNetwork == true\n  msg := pod.metadata.name\n}\n",
        "points": 30}));
    let pods = |host: bool| {
        ok(&json!({"kind": "List", "items": [
            {"metadata": {"name": "a"}, "spec": {"hostNetwork": host}},
            {"metadata": {"name": "b"}, "spec": {}}
        ]})
        .to_string())
    };
    lab.driver.answer(&["kubectl", "get", "pod"], pods(true));
    failed_with(
        &lab.run(&policy, &[]).await,
        "Siyosat tekshiruvi 1 ta qoidabuzarlik topdi.",
    );
    lab.driver.answer(&["kubectl", "get", "pod"], pods(false));
    passed(&lab.run(&policy, &[]).await);

    // A policy reads a Secret's value (base64.decode, D-183) and who set a field (managedFields).
    let secret = check(json!({"id": "s", "type": "policy",
        "collect": [{"api_version": "v1", "kind": "Secret", "namespace": "app"}],
        "rego": "package lab\n\ndeny contains s.metadata.name if {\n  some s in input.objects\n  not regex.match(\"^[A-Za-z0-9]{24}$\", base64.decode(s.data.password))\n}\n\ndeny contains s.metadata.name if {\n  some s in input.objects\n  not by_tofu(s)\n}\n\nby_tofu(s) if {\n  some m in s.metadata.managedFields\n  m.manager == \"HashiCorp\"\n}\n",
        "points": 30}));
    // base64 of "Ab3dEf6hIj9kLm2nOp5qRs8t" (24 letters and digits) and of "short-with-dash".
    let (strong, weak) = ("QWIzZEVmNmhJajlrTG0ybk9wNXFSczh0", "c2hvcnQtd2l0aC1kYXNo");
    let secrets = |password: &str, manager: &str| {
        ok(&json!({"kind": "List", "items": [{
            "metadata": {"name": "db", "managedFields": [{"manager": manager, "operation": "Update"}]},
            "data": {"password": password}
        }]})
        .to_string())
    };
    lab.driver
        .answer(&["kubectl", "get", "secret"], secrets(strong, "HashiCorp"));
    passed(&lab.run(&secret, &[]).await);
    lab.driver.answer(
        &["kubectl", "get", "secret"],
        secrets(strong, "kubectl-create"),
    );
    failed_with(
        &lab.run(&secret, &[]).await,
        "Siyosat tekshiruvi 1 ta qoidabuzarlik topdi.",
    );
    lab.driver
        .answer(&["kubectl", "get", "secret"], secrets(weak, "HashiCorp"));
    failed_with(
        &lab.run(&secret, &[]).await,
        "Siyosat tekshiruvi 1 ta qoidabuzarlik topdi.",
    );
}

#[tokio::test]
async fn behaviour_probes_create_connect_and_resolve() {
    let lab = lab(EnvironmentKind::K8s).await;
    let privileged = check(
        json!({"id": "b", "type": "behaviour_probe", "action": "create",
        "manifest": "apiVersion: v1\nkind: Pod\nmetadata:\n  name: probe-{session}\n",
        "expect": "denied", "message_matches": "privileged", "points": 30}),
    );
    lab.driver
        .answer(&["kubectl", "create"], ok("pod/probe created"));
    failed_with(
        &lab.run(&privileged, &[]).await,
        "Talabga zid obyekt yaratildi: himoya ishlamayapti.",
    );
    assert!(
        lab.driver
            .commands()
            .iter()
            .any(|c| c.starts_with(&["kubectl".to_owned(), "delete".to_owned()])),
        "a created probe is deleted"
    );
    lab.driver
        .answer(&["kubectl", "create"], failed(1, "quota exceeded"));
    failed_with(
        &lab.run(&privileged, &[]).await,
        "Obyekt rad etildi, lekin kutilgan sabab bilan emas.",
    );
    lab.driver.answer(
        &["kubectl", "create"],
        failed(
            1,
            "Error from server (Forbidden): pods \"probe\" is forbidden: violates PodSecurity \
             \"baseline:latest\": privileged (container \"probe\" must not set \
             securityContext.privileged=true)",
        ),
    );
    passed(&lab.run(&privileged, &[]).await);

    let blocked = check(
        json!({"id": "n", "type": "behaviour_probe", "action": "connect",
        "from": "team-a/test", "target": "web.team-a:80", "expect": "denied", "points": 50}),
    );
    lab.driver.answer(
        &["kubectl", "get", "pod", "test"],
        ok(&json!({"metadata": {"labels": {"app": "test"}}}).to_string()),
    );
    lab.driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "nc"],
        ok(""),
    );
    failed_with(
        &lab.run(&blocked, &[]).await,
        "web.team-a:80 ga ulanish hali ham ochiq.",
    );
    lab.driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "nc"],
        failed(1, ""),
    );
    passed(&lab.run(&blocked, &[]).await);

    let dns = check(
        json!({"id": "d", "type": "dns", "name": "kubernetes.default",
        "from": "team-a/test", "expect": {"resolves": true}, "points": 30}),
    );
    lab.driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "nslookup"],
        failed(1, ";; connection timed out"),
    );
    failed_with(
        &lab.run(&dns, &[]).await,
        "kubernetes.default nomi aniqlanmadi: DNS soʻrovi javobsiz qoldi.",
    );
    lab.driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "nslookup"],
        ok("Server:\t\t10.96.0.10\nAddress:\t10.96.0.10:53\n\nName:\tkubernetes.default.svc.cluster.local\nAddress: 10.96.0.1\n"),
    );
    passed(&lab.run(&dns, &[]).await);

    let http = check(
        json!({"id": "h", "type": "http", "url": "http://web.team-a",
        "from": "team-a/test", "expect": {"status": 200}, "points": 5}),
    );
    lab.driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "wget"],
        failed(1, "  HTTP/1.1 403 Forbidden\nwget: server returned error"),
    );
    failed_with(
        &lab.run(&http, &[]).await,
        "http://web.team-a soʻroviga kutilgan javob kelmadi (holat kodi 403).",
    );
}

#[tokio::test]
async fn author_messages_errors_and_a_gone_environment() {
    let lab = lab(EnvironmentKind::Linux).await;
    let own = check(json!({"id": "s", "type": "service", "unit": "nginx",
                           "expect": {"active": true}, "fail_message": "nginx ishlamayapti!",
                           "points": 10}));
    lab.driver.answer(&["systemctl"], ok("failed\n"));
    let result = lab.run(&own, &[]).await;
    failed_with(&result, "nginx ishlamayapti!");
    assert_eq!(result.text, None, "the author's words are kept as written");

    let broken = check(json!({"id": "f", "type": "file", "path": "/x",
                              "expect": {"content_matches": "{nope}"}, "points": 10}));
    lab.driver.answer(&["stat"], ok("600 root root"));
    let result = lab.run(&broken, &[]).await;
    assert_eq!(result.status, CheckStatus::Error, "{result:?}");
    assert_eq!(result.points, 0);
    assert!(result.message.contains("sizning xatoingiz emas"));
    assert_eq!(
        result.text.as_ref().map(|text| text.key.as_str()),
        Some("labs.result.could-not-run")
    );

    lab.driver.destroy(&lab.env).await.unwrap();
    let answers = BTreeMap::new();
    let ctx = Context {
        env: &lab.env,
        kind: lab.kind,
        seeds: &lab.seeds,
        builtins: &lab.builtins,
        answers: &answers,
    };
    assert!(
        grade(&lab.driver, &own, &ctx).await.is_err(),
        "gone: the run ends in error"
    );
}
