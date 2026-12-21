# Writing lab templates

This guide is for people who write lab templates, in the admin editor or as `labs/*.yaml`. The
format itself is `api/lab-template.schema.json`. The rules a schema cannot state are in
[step13-contract.md](step13-contract.md), "Templates". The validator checks both whenever a template
is validated or saved, and gives each error with its line and column.

Most of this guide is about one thing: what a check can prove when the learner controls the machine
it looks at.

## The threat: the learner is root in a `linux` machine

A `linux` lab gives each learner a virtual machine of their own (the KubeVirt driver, D-166). The
learner has `sudo`, because the labs need it (`journalctl`, `systemctl`). So inside that machine
the learner can change anything:

- replace or wrap the programs the checker runs there: `systemctl`, `curl`, `stat`, `head`,
  `getent`, `bash`. A two-line script named `systemctl` placed first on the `PATH` makes every
  service look `active`;
- edit any file the checker reads, and its mode and owner;
- see the commands the checker runs (the checker logs in over SSH as the platform's user
  `kubesec` and uses `sudo`), and answer them as they like.

The learner cannot reach the checker's credentials: the SSH key stays with lab-checker, and the
machine's host key is pinned per environment. But the output of any command that runs in the
machine is the learner's to decide. A check that trusts that output can be passed without doing the
task. `bins/lab-checker/tests/real_linux.rs` shows exactly that with a fake `systemctl`.

`k8s` labs differ. The checker reads the virtual cluster's API server, and the learner cannot
rewrite that. Behaviour probes there run in probe pods the platform starts, and `script_test` and
`probe_script` in sandbox pods it starts (D-187). The rules below are for `linux` labs.

## Checks the learner's root cannot fake

| Check | Where it runs | Holds against root |
|---|---|---|
| `answer` whose `expect` uses a seed drawn per session (`"{error_id}"`, with `error_id: "ERR-{rand:5}"`) | nowhere: the value is compared on the platform | **yes**: the seed is drawn per session and kept outside the machine. The learner must find the value, and one learner's answer is wrong for everyone else |
| `answer` with a fixed value, or a seed without a generator (`code: "ERR-1"`) | nowhere | no: the value is the same for everyone and can be shared |
| `http` and `tcp` with `from: outside` | outside the machine: the checker connects to the machine's port over the network | **yes**: the machine must really answer. Nothing runs in it except its network stack and the program that answers |
| `http`, `tcp`, `dns`, `behaviour_probe` without `from` | in the machine (`curl`, `bash`, `getent`) | no |
| `service` | in the machine (`systemctl`) | no |
| `file` | in the machine (`stat`, `head`) | no |
| `script_test` | in the machine, as an unprivileged user | no: root controls the machine around the script |

A third kind of check would also hold: state the platform reads from its own side, such as the
machine's state as KubeVirt reports it. No check type reads such state yet. When one is added, it
counts with the checks marked **yes**.

## The rules the validator enforces (`linux`)

1. **The pass comes from checks root cannot fake.** The points of the **yes** checks must reach
   `pass_points`:

   ```
   a `linux` lab reaches pass_points (90) with checks the learner's root cannot fake, and these
   give 40: …
   ```

2. **In-machine checks cannot stand in for a missing one.** Take any set of **yes** checks that
   stays below `pass_points`. Adding every in-machine check's points to it must still stay below
   `pass_points`. If it does not, a learner who fakes the in-machine checks passes without one of
   the checks that matter:

   ```
   checks that run in the machine give 30 points, and the learner's root can make them pass:
   with them, outside checks worth only 50 would reach pass_points (70). Keep the checks in the
   machine under 20 points in all, or raise pass_points
   ```

3. **Outside checks name the machine.** In a `linux` lab, `from` is either absent (the check runs
   in the machine) or `outside`, and `outside` is allowed only on `http` and `tcp`.
   - An outside `http` URL is `http://machine[:port][/path][?query]`: plain HTTP, with the host
     `machine`.
   - An outside `tcp` check has `host: machine`.
   - The port is a number, never a placeholder. The driver opens exactly these ports to the
     checker when it creates the machine, before any seed is drawn.
   - The path and the query may use placeholders.

In-machine checks still have a place. They give precise feedback ("payment-api xizmati
ishlamayapti."), and they lead the learner to the fix. Give them few points.

## Writing an outside check

```yaml
- id: responds
  type: http
  from: outside
  url: "http://machine:8080/health"
  expect: { status: 200, body_matches: "^ok" }
  points: 50
```

- **The service must listen on the network.** A service bound to `127.0.0.1` cannot be reached
  from outside, and the check fails, just as it would for any client. Set up the lab's services
  on `0.0.0.0`, or on the machine's own address. If the task is "make it reachable", the outside
  check is the one that proves it.
- **The request.** `METHOD <path> HTTP/1.1` with `Host: machine:<port>` (just `machine` on port
  80), `User-Agent: kubesec-lab-checker` and `Connection: close`. The checker waits 5 s for the
  connection and 5 s for the answer, and reads the first 64 Ki characters of the body. No answer,
  or an answer that is not HTTP, fails with "… manzili javob bermadi."
- **`tcp` with `open: false`** proves that a port is closed to the network: a firewall lab. A
  port that refuses the connection is closed. A port that does not answer at all, because a
  firewall drops the packets, is closed only if the machine's SSH port answers through the same
  path. Otherwise the platform's path may be at fault, and the check ends in `error` with no
  points.
- **How it reaches the machine.** On KubeVirt, the connection goes through the VMI's
  `portforward` subresource. virt-api connects from its pod to the launcher pod's address, and the
  masquerade binding passes the connection to the machine. The machine sees it as a connection
  from the network, so its own firewall applies. See D-168 and `docs/labs-notes.md`.

## An example: `logs-find-crash`

```yaml
seed:
  error_id: "ERR-{rand:5}"
checks:
  - { id: found-cause, type: answer, prompt: "Xato ID", expect: "{error_id}", points: 40 }
  - { id: fixed, type: service, unit: payment-api, expect: { active: true }, points: 10 }
  - { id: responds, type: http, from: outside, url: "http://machine:8080/health",
      expect: { status: 200, body_matches: "^ok" }, points: 50 }
pass_points: 90
```

- The **yes** checks give 40 + 50 = 90, which reaches `pass_points` (rule 1).
- The largest set of **yes** checks below 90 is worth 50. Adding the in-machine 10 gives 60, still
  below 90 (rule 2). A learner who fakes `systemctl` and types the right id gets 50 points, and
  fails.
- The service listens on `0.0.0.0:8080`, so the outside check reaches it.

## Changing a template

A saved version never changes. Saving makes the next version (D-120), and sessions keep the
version they started on. A seed lab in `labs/` gets a new `version:` in its file whenever its
content changes. core-api inserts that version as a draft at start (D-127). With
`KUBESEC_DEV_AUTOPUBLISH_LABS=true`, it is published only when its catalogue status is `ready` and
the template has no published version yet (D-188); a draft stays a draft for an administrator to
test and publish. In a database that already has one, publish the new version in the admin.

## The catalogue: `labs/` and the `catalogue` block

Every file in `labs/` is a lab of the catalogue and a seed lab: a build script embeds all of them
(D-181). The file is named after the lab's `id`. Each one has a `catalogue` block:

```yaml
catalogue:
  track: k8s-security        # one of the ten tracks, below
  difficulty: medium         # easy, medium or hard
  estimated_minutes: 20      # 5 to 240
  tags: [rbac, least-privilege]
  prerequisites: [sec-rbac-read-pods]   # ids of labs in labs/
  status: draft              # ready or draft
  draft_reason: "e2e test not yet run on the lab host"   # drafts only
```

Each lab chooses its `kind`; the track does not fix it (D-186). The kind of the labs written so far:

| Track | `track` | Labs so far |
| --- | --- | --- |
| 1. Linux basics | `linux-basics` | none yet (`linux`, on a bare-metal lab host) |
| 2. Bash scripting | `bash-scripting` | `k8s` |
| 3. Git | `git` | `k8s` |
| 4. Docker and Podman | `containers` | none yet (`linux`) |
| 5. Networking | `networking` | none yet (`linux`) |
| 6. Kubernetes basics | `k8s-basics` | `k8s` |
| 7. Kubernetes security | `k8s-security` | `k8s` |
| 8. Ansible | `ansible` | none yet (`linux`) |
| 9. OpenTofu | `opentofu` | `k8s` |
| 10. Observability and troubleshooting | `observability` | none yet (`linux`) |

A lab is `ready` only when its end-to-end test passed on the real lab host. The test is a spec in
`bins/lab-checker/tests/catalogue/<id>.yaml`, kept next to the checker and never shown to learners:

```yaml
solutions:          # two different ways; both must reach pass_points
  - name: …
    run: |          # bash, run in the learner's shell as the learner, from ~
      …
  - name: …
    run: |
      …
wrong:              # one plausible mistake
  name: …
  run: |
    …
  fails: <check id> # must fail, with the template's own fail_message
```

A script may print `ANSWER <check id> <value>` lines; those are the learner's answers to `answer`
checks. Run the specs with `make test-labs-catalogue LAB_KUBECONFIG=… LAB_SHELL_IMAGE=…`
(`CATALOGUE=id,id` picks labs, `CATALOGUE_SESSIONS` sets how many sessions run at once). Stop any
lab-orchestrator that uses the same host first: its reaper removes environments it does not hold.
`cargo test -p labs --test catalogue` refuses a `ready` lab without a spec.

Rules for every catalogue lab:

- What the learner must find is seeded per session (`seed:`), so answers cannot be shared.
- `pass_points` is reached only with checks the learner cannot fake: probes from probe pods,
  `access` probes (the API server's authorizer, D-182), `script_test` and `probe_script` in sandbox
  pods (D-187), seeded answers, and objects the platform reads with its own credentials. A file in
  the learner's shell is supporting evidence at most.
- Grade the result, not the commands: write the task as an outcome, and make sure a second,
  different solution passes (the spec's two solutions are there to prove it).
- Images are pinned by digest. Labs pull through `{registry}`; the learner's shell is the track
  image from `kubesec-deploy/lab-images/` (docs/lab-images.md there).
- The learner's shell (`bash -l`) has `~/.kube/config`, the in-cluster values as a file, so flags
  such as `--as` work (D-184). Spec scripts run as a login shell too.
- In a `k8s` session every namespace is Pod Security `baseline`: vcluster puts the labels back when
  they change (D-185). Do not build a task on another level's namespace label. Grade the pod spec
  against the level's controls instead (sec-pss-restricted); the API server's
  `kubectl label --dry-run=server --overwrite ns <ns> pod-security.kubernetes.io/enforce=<level>`
  shows learners what would be refused.

### RBAC tasks: the `access` probe

```yaml
- id: no-secrets
  type: behaviour_probe
  action: access
  subject: "system:serviceaccount:apps:ci"
  target: "get secrets"          # a verb and a resource, as kubectl auth can-i takes them
  namespace: apps                # cluster scope without it
  expect: denied
  points: 30
```

The checker asks the API server (`kubectl auth can-i … --as=<subject>`), so a Role, a ClusterRole
bound in one namespace, or an aggregated role all pass when the access is right.

### OpenTofu tasks: who set the field

Track 9 grades what OpenTofu changed in the virtual cluster (D-183). The checker's objects carry
`metadata.managedFields`. OpenTofu's kubernetes provider writes as `HashiCorp` (typed resources) or
`Terraform` (`kubernetes_manifest`), and its kubernetes backend writes the state Secret as
`OpenTofu`. A `by-tofu` policy holds the points that kubectl cannot earn:

```rego
package lab

tofu := {"HashiCorp", "Terraform"}

deny contains "web" if {
  not replicas_by_tofu
}

replicas_by_tofu if {
  some d in input.objects
  d.metadata.name == "web"
  some m in d.metadata.managedFields
  tofu[m.manager]
  m.fieldsV1["f:spec"]["f:replicas"]
}
```

Name a field OpenTofu sets: under server-side apply a manager that owns no field keeps no entry. Do
not check a Service's writer: in a session vcluster's syncer rewrites a Service's managedFields, so
an `http` check grades the Service instead. For a deeper field, `object.get(m.fieldsV1,
["f:spec", …], null) != null` walks a path. A
Secret's value is readable with `base64.decode`. Starter files go to the learner's home with
`write_file`. A step that must run OpenTofu as the learner, such as a first apply before drift,
is a `run` of `kubectl exec --namespace default shell -- bash -lc "…"`. Use one working directory
per lab: the kubernetes provider unpacks to 66 MB in a 256 MiB home.

### Bash tasks: the script runs in a sandbox pod

In a `k8s` lab a `script_test` names a script under `/home/student/`. The checker reads it from
the learner's shell (at most 32 KiB) and runs each case in its own sandbox pod: the track image, as
uid 1000 with HOME `/home/student`, no ServiceAccount token, the check's `limits` (D-187). The pod
sees the script and the case's arguments and stdin, nothing else of the shell, so a case must give
the script everything it reads:

```yaml
- id: counts
  type: script_test
  path: /home/student/xatolar.sh
  cases:
    - { args: ["{word}"], stdin: "a\n{word} b\n", expect: { stdout: "1", exit_code: 0 } }
  limits: { seconds: 10 }
  points: 60
```

Draw the inputs per session (`seed:`) so a script that prints a remembered answer fails. Each case
starts a pod (5 to 7 s each on the lab host, measured), so keep to a few cases per check. The track image has
GNU coreutils, grep, sed, gawk, findutils and diffutils, and `jq`, so tasks may use their options.

### Git tasks: a server in the session, graded by `probe_script`

A Git lab runs its own server in the session: a `setup` `apply` of a namespace `git`, a ConfigMap
`repos` whose `init.sh` builds the bare repositories under `/srv/git` (fixed `GIT_*_DATE`s, seeds
for what the learner must find), a Deployment `server` of `{shell_image}` running `git daemon`
(`--enable=receive-pack` when the learner pushes), and a Service `git` on port 9418. Then a `wait`
for the Deployment and a `run` that clones into the learner's home:
`git://git.git.svc.cluster.local/<repo>.git`. `labs/git-first-commit.yaml` is the model to copy.
git-daemon's receive-pack has no authentication ("solely meant for a closed LAN",
git-scm.com/docs/git-daemon): the server is reachable only inside the session's virtual cluster.

What was pushed is graded by a `probe_script`: a bash script in a sandbox pod that clones the
server and tests the result, passing on exit 0 (or on its `expect`):

```yaml
- id: pushed
  type: probe_script
  title: "Serverdagi main da salom.txt bor"
  fail_message: "…"
  script: |
    set -eu
    git clone -q git://git.git.svc.cluster.local/loyiha.git /tmp/r
    cd /tmp/r
    test "$(cat salom.txt)" = "{code}"
  limits: { seconds: 20 }
  points: 60
```

Grade the outcome that any method reaches: `git merge-base --is-ancestor` for "on top of",
commit subjects for "history kept", `git check-ignore` for "ignored", a mirror clone
(`git clone --mirror`) for "in no branch or tag". A merge and a rebase that give the same result
both pass. Under `set -e` a pipeline fails only on its last command and `! cmd` never fails, so
write `if cmd; then exit 1; fi` for "must not". An `answer` with a seeded `expect` grades what the
learner finds in the history (git-log-find, git-bisect).

Placeholders are filled in `setup` and `checks`, so a shell `${var}` there is read as the
placeholder `{var}`: write `$var`, and `{{name}}` for a literal `{name}` (`rev^{{commit}}`).
