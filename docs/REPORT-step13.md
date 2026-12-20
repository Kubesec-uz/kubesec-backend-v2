# Step 13 report: labs (2026-12-20)

Brief: `~/code/Kubesec/STEP13.md`. The lead wrote the contract (Phase 0), four workers built the
parts in parallel (Phase 1), the lead merged and checked them (Phase 2). Everything is on local
branches; nothing is pushed.

## 1. Where things are

`main` in each repo was fast-forwarded to `wip/step-13` after this report was committed; nothing
is pushed. The workers' branches `wip/13-*` were deleted after the merge (their commits are in
`main`); `wip/step-13` is kept.

| Repo | Before step 13's merge | Commits added to `main` |
| --- | --- | --- |
| kubesec-backend | `d2603e5` | 31, ending with this report |
| kubesec-frontend | `343a7a2` | 9, ending with `528b28e` |
| kubesec-deploy | `dd73966` | 10, ending with `517f977` |

## 2. Commits and tests, per step and worker

**Before the labs** (on `main`): the three bugs (frontend `44f4c1b`, `f523e38`; deploy `a27e408`,
`dd73966`; backend `5dee401`). **Phase 0, the contract**: backend `ab3fd3c`, `1354bde` (D-127, the
owner's answers), `1963ce6` (D-128), `5647e02`; frontend `0ff9974`, `343a7a2`. 378 tests passed.

| Worker | Backend | Deploy | Frontend | Tests after its merge |
| --- | --- | --- | --- | --- |
| W1 orchestrator: sessions, limits, lab-orchestrator, vcluster driver (D-130–D-136) | `722e2a4` `bab9b71` `40e8c2b` `5abb0ea` `14953b8`; merge `2663f16` | `52fc693` | – | 410 passed, 10 ignored |
| W2 checker and templates: validator, lab-checker, seed labs, linux driver (D-140–D-149) | `67c62e5` `90f0709` `f7f64e4` `678e0b1` `5b208a3` `3075cca` `ab99771` `ecaf2a3` `f379197`; merge `f43ef4c` | `b667113` | – | 439 passed, 13 ignored |
| W3 lab cluster and terminal-gateway (D-150–D-158) | `f45632d` `bd77046` `052229b` `c1578db`; merge `fdaa8ac` | `e0577e8` `14c44c5` `385e071` | – | 457 passed, 13 ignored |
| W4 frontend: lab page, playgrounds, admin labs (D-W4.x) | – | – | `79103a0` `318b5c4` `48181a7` `08b34ed` `ba17557` `3c708b3` `90963b6`; merge `5a15246` | unit 232 passed, 1 skipped; browser 459 passed, 1 flaky |

**Lead, Phase 2**: backend `0578ee2` (progress), `009b68a` (`make test-labs`, a second right way per
k8s seed lab), `68bb88b` (the learner's network position on the real cluster), `466c74d`
(decisions D-129, D-160–D-163; seed lessons `lab-02`, `lab-03`), `8387943` (progress), `d5a1af8`
(`make test-labs` as three targets, so `make -k` runs every suite), `0526d10` and `7cad75e` (two
orchestrator bugs the real stack found, section 11), `070a64c` and this report (progress); deploy
merges `850b0f0`, `02b0c84`, `18cbdac`, then `7d2e60b` (the three lab services in compose, the
terminal host, a kubeconfig per lab service) and `517f977` (the teardown removes every
kubeconfig); frontend merge `5a15246` and `528b28e` (a stack test of the labs through the running
stack).

**Final checks** (backend `7cad75e`, frontend `528b28e`, deploy `517f977`):

- backend: `make lint` clean; `cargo test --workspace --all-features` 458 passed, 0 failed,
  16 ignored; `make deny` ok; `make audit` ok (7 allowed warnings, as before; run on `8387943`,
  no dependency changed since);
- `make -k test-labs` on the lab cluster (section 5): k8s seed labs 4 of 4 passed; vcluster 2 of 3,
  the third being the gVisor shell test, which fails on this host as designed (D-161); the linux
  stand-in passed (5.0 s) once the lab cluster was down; while the cluster and the stack ran it
  failed at the inotify limit (item 8 in section 9);
- frontend: lint, typecheck, prettier; unit 232 passed, 1 skipped (api-client 15, tokens 4, web
  66, ui 101, auth 12, admin 26, auth-theme 8); fixture browser suite 459 passed and 1 flaky
  (section 9), with the projects web, admin, labs, a11y (1440 and 390), reduced motion (the
  5-second test), segmented, routes and billing-off;
- deploy: `make test` 4 cases; compose config valid; `bash -n` on the scripts; `make lab-cluster`
  rerun writes the three kubeconfigs (mode 600); on the stack, `scripts/check.sh` all ok;
- the whole stack suite (`pnpm --filter @kubesec/e2e stack`) on the real stack: 14 passed, twice.

## 3. What runs where

| Part | Real lab cluster (`make lab-cluster`) | Fake driver |
| --- | --- | --- |
| k8s labs: a vcluster per session (namespace, quota, limits, policies, control plane, toolbox) | yes: provisioned, checked, destroyed by the tests | the dev stack and the unit tests |
| Learner shell under gVisor | **blocked here**: runsc needs the `cpuset` controller (owner command 1); the session fails with `LAB-RUNTIME`, the pool turns unhealthy, nothing falls back to runc | the dev stack |
| The k8s seed labs' checks (`k8s_resource`, `behaviour_probe`, `dns`, `policy`) | yes, on the lab cluster, with test pods under runc standing in for learner pods | the dev stack (empty answers) |
| linux labs (KubeVirt) | **blocked here** (owner commands 2 and 3); the KubeVirt driver is not written yet (D-147) | the dev stack, marked "Simulyatsiya" |
| The linux seed lab's checks | on a real systemd and journald in a container (stand-in for the VM) | the dev stack |
| terminal-gateway | the RBAC is checked on the cluster; the exec path needs a running shell (gVisor) | the dev stack, through the proxy |
| The dev stack (`make up`) | – | all three lab services (D-129) |

## 4. The linux driver

KubeVirt, as the owner chose (D-127): a VM with its own kernel, systemd and journald. W2 read the
KubeVirt docs and found no blocker in KubeVirt itself (D-147). The blockers are this development
host, rootless and without sudo:

- virt-controller crashes at the inotify limit (128 instances per user here);
- virt-handler's init container runs `chmod o+rw /dev/kvm`, which a rootless node cannot do.

So `lab-cluster/kubevirt/install.sh` says why and skips; linux labs run on the fake driver locally
and say so on the page. A hardened systemd container would have run here, but it shares the host
kernel; using it would weaken the isolation the owner chose, so it serves only as the tests'
stand-in. The KubeVirt driver (`crates/lab-drivers/src/linux/`) is still to be written once KubeVirt
runs; VM boot time could not be measured, so the warm pool is provisional (2 per published linux
template), to be sized as `ceil(starts per minute at peak × boot minutes)`.

## 5. Measurements

On this machine (Ryzen, 22 CPU threads; kind node: 62 GiB allocatable, 110 pods), 2026-12-20.

| Lab kind | Provisioning | Teardown | Resources |
| --- | --- | --- | --- |
| k8s (vcluster 0.38.1) | objects 0.1–0.6 s; control plane ready 19.4 s warm (48.6 s cold, 31.7 s under the image builds' load); toolbox answering 33.4–35.8 s | namespace gone 11.1–12.3 s (42.9 s with CoreDNS running) | idle control plane 281–286 MiB, 25–73 mCPU, 446 MiB ephemeral storage; toolbox under 1 MiB |
| k8s, learner shell under gVisor | not measurable here (fails with `LAB-RUNTIME` after 125–159 s) | – | – |
| linux (KubeVirt VM) | not measurable here | – | – |
| linux stand-in (systemd container) | the seed lab's setup and checks in 15.2 s | – | – |
| fake (dev stack) | 0.019–0.024 s from leaving the queue to ready; the terminal shows its prompt 250–300 ms after the click | removed 4 ms after the session expired; the page says so 4.5 s after the expiry time (the orchestrator's round) | – |

The k8s seed labs' checks on the cluster: a run takes 0.3–13 s (probes 3.7–12.7 s; DNS and
connection probes wait for their timeout when blocked).

## 6. Default limits and capacity

Defaults (D-126; environment variables, overridden by the admin settings): 1 live session per
user, 90 lab minutes per user per day, 6 check runs per session per minute, a queue of 20, terminal
idle close after 900 s, 2 terminals per user, 10 terminal tickets per user per minute, a ticket
lives 60 s; k8s pool capacity 4 (`KUBESEC_LABS_K8S_CAPACITY`); a passed lab closes after at most
10 minutes; seed labs' TTL 45 minutes, +15 twice.

How to measure capacity on the Ryzen host (W1, `docs/labs-notes.md`, "Capacity"):

1. `KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG=… KUBESEC_LABS_REGISTRY=10.96.100.100:5000 cargo test -p
   lab-drivers --test vcluster_real -- --ignored --nocapture --test-threads 1`, twice (cold, then
   warm): it prints the time to objects, control plane, toolbox and teardown.
2. While a session lives: `kubectl get --raw /api/v1/nodes/<node>/proxy/stats/summary` for each
   pod's working set, CPU and ephemeral storage (no metrics-server on the lab cluster).
3. The node's allocatable: `kubectl get node -o jsonpath='{.status.allocatable}'`.
4. Per session = control plane + toolbox + CoreDNS + shell + the template's workloads. Capacity is
   the smallest of memory, CPU under load and pods (110 per node) divided by the per-session
   figure, keeping 20 % free.

Today pods bound it: about 9 pods per session gives at most 12 sessions per node, 9 with 20 %
free. The default stays 4 until gVisor runs here and the shell is measured.

## 7. Security tests

| Test | Where | Result |
| --- | --- | --- |
| A learner's pod reaches its own virtual cluster's API and the registry (controls) | real cluster, `vcluster_real` (D-162) | open, as needed |
| … but not the cloud metadata address 169.254.169.254:80 | same | closed |
| … nor the host cluster's API (Service 10.96.0.1:443, node :6443) or the kubelet (:10250) | same | closed |
| … nor the host's DNS (10.96.0.10:53) | same | closed |
| … nor another session's virtual cluster (:8443) | same | closed |
| The learner sees no credentials: listing secrets, pods and service accounts of its virtual cluster shows no toolbox, `vc-vcluster` or lab service | same | none seen |
| The services' identities on the cluster: each its own ServiceAccount; none can create pods in kube-system, read its secrets, exec in default or list nodes; only the orchestrator writes namespaces, and its admission policy refuses anything but labelled `lab-*` | real cluster, lead's check and W3's `make lab-cluster-verify` | as designed |
| terminal-gateway's rights: exec and console only in a bound session namespace | `make lab-cluster-verify` | PASS |
| A terminal ticket works once (4401 on reuse), only for its session (4403), from the product's origins only (403 before the upgrade) | `terminal-gateway` tests; on the stack through the proxy: a reused ticket closes with 4401; the upgrade from another origin, the mail host's origin or no origin is 403, from the web app's origin 101 | pass |
| The platform network | the platform's services run outside the lab cluster; from a learner's pod the only ways out (node, host API, DNS, metadata) are closed (above) | closed |

## 8. Decisions

Contract and answers: D-119–D-128. Workers: W1 D-130–D-136, W2 D-140–D-149, W3 D-150–D-158, W4
D-W4.x (frontend `docs/decisions.md`). Lead, Phase 2:

- **D-129** the dev stack runs the labs on the fake driver; the real drivers run from the host
  against `make lab-cluster` (gVisor and KubeVirt are blocked here; isolation is not weakened).
- **D-160** the proxy's terminal host passes only the socket path (metrics stay internal).
- **D-161** `make test-labs` fails where gVisor cannot start, rather than skipping that test.
- **D-162** the learner's network position is tested with a probe that carries the learner
  workloads' own policy, read from the cluster.
- **D-163** machine-readable problem codes for the labs (paused / queue full; live session /
  passed / no extensions) are left as a follow-up for the owner.
- **D-164** each orchestrator round forgets the pools no driver reports (a renamed pool would
  otherwise keep counting for the queue limit, the admin overview and the metrics); all replicas
  run the same drivers.
- Seed lessons `lab-02` and `lab-03` for the two k8s seed labs, so every seed lab can be started
  on the stack.
- Fixed without a decision (a plain bug, `0526d10`): the orchestrator chose a driver by name only;
  both fakes are named `fake`, so linux environments were destroyed through the k8s fake.

## 9. Open questions and follow-ups

1. **Owner commands** (sudo; nothing here was weakened to get around them):
   1. gVisor needs the `cpuset` controller delegated to users:
      `sudo mkdir -p /etc/systemd/system/user@.service.d && printf '[Service]\nDelegate=cpu cpuset io memory pids\n' | sudo tee /etc/systemd/system/user@.service.d/delegate.conf && sudo systemctl daemon-reload`,
      then log out and in, then in kubesec-deploy: `make lab-cluster-down lab-cluster lab-cluster-verify`.
   2. The inotify limit for kind and KubeVirt:
      `echo fs.inotify.max_user_instances=512 | sudo tee /etc/sysctl.d/99-kind.conf && sudo sysctl --system`.
   3. KubeVirt needs a rootful lab cluster (or a node running as real root); after 2,
      `LAB_KUBEVIRT_FORCE=1 make lab-cluster` tries the rootless one anyway (D-147).
   After 1: `make test-labs` should be all green; then re-measure capacity (section 6).
2. The KubeVirt driver is not written (needs 2 and 3); its warm pool size waits for a measured
   boot time.
3. Problem codes for the labs (D-163): the owner's call.
4. W1's open points: Pod Security on session namespaces is `baseline` enforced and `restricted`
   only warned (D-135); learners are cluster-admin of their own virtual cluster; lab hints should
   say `journalctl -t <unit>` (the journal tag), not `-u`.
5. W2: `script_test` checks on k8s labs error (there is no sandbox principal there yet); the admin
   template list has no `course_code` and no `last_test_run` yet.
6. W3: the ticket rate (10 per minute) is a constant, not a setting; `RedisKeys` lacks the rate,
   registry and eviction keys (they are built in the gateway).
7. A flaky fixture test, not changed: `labs.spec.ts:196` (the terminal's "opened in another
   window" text after a 4409 close) failed once in the full suite and passed on retry; 40 of 40
   alone. A fix without a cause would be a guess.
8. The linux stand-in test (`make test-labs-linux`) needs free inotify instances for systemd. It
   passed (15.2 s, later 5.0 s) when fewer were in use, and failed three times with "systemd did
   not start" while the lab cluster, the stack and the builds ran (121 of the 128 in use; kind's
   node alone held about 45). Owner command 2 removes the limit; the test is unchanged.
9. `make lab-cluster-down` left the orchestrator's and the checker's kubeconfigs behind (`up.sh`
   gained them in `7d2e60b`, `down.sh` did not); fixed in deploy `517f977`.
10. My mistake in the worker rules: they forbade `exec` into the shared test containers, but my own
   `sqlx-prep13.sh`, which the workers were told to use, does exactly that. W1 reported it after
   using it (a temporary database created and dropped). No harm; the rule was wrong, not W1.

## 10. Workers' tokens and time

| Worker | Tokens | Time |
| --- | --- | --- |
| W1 | 248k | 82 min |
| W2 | 256k | 75 min |
| W3 | 223k | 49 min |
| W4 | 359k | 55 min |

## 11. Real-stack run

The compose stack from `kubesec-deploy` `wip/step-13`, as project `ks13` on 8100/8101 in my own
Podman storage, with a copy of the owner's `.env` (the owner's stack on 8000/8001 and their `.env`
untouched). The lab services use the fake driver (D-129).

- Images, one at a time: core-api 1151 s, worker 1208 s, lab-orchestrator 653 s, lab-checker
  657 s, terminal-gateway 634 s, web 31 s, admin 24 s, auth-theme 26 s. After the two fixes the
  lab images were rebuilt (259, 223, 220 s; lab-orchestrator once more after `7cad75e`). core-api
  and worker are from `8387943`; nothing they run changed after it.
- All 13 services healthy; `scripts/check.sh` all ok (the terminal host's `/metrics` is 404).
- Seed labs: imported and published (`KUBESEC_DEV_AUTOPUBLISH_LABS=true`), `inserted=3`, and
  `inserted=0` after a restart; lessons `lab-01`, `lab-02`, `lab-03` open them.
- `e2e/stack/labs.spec.ts`: each seed lab starts, its terminal opens through the proxy and the
  gateway, the checker answers (a wrong answer gets the template's text; the k8s labs show their
  "N / 3" result), stop works, a reused ticket closes with 4401.
- A one-off check of mine (not committed; it reads the stack's database): the right answer for
  the session's own seed gives "1 / 3 shart bajarildi" and a check run `done`, 40 of 100 points,
  in 9 ms; after setting the session's expiry to now, the page said "Vaqt tugadi. Muhit
  oʻchirildi." 4.5 s later and the orchestrator had removed the environment 4 ms after expiry.
- The whole stack suite: 14 passed (4.2 min), and again with the fixed images.

What the stack found:

1. `0526d10`: the orchestrator destroyed linux environments through the k8s fake (it chose the
   driver by name, and both fakes are named `fake`). The environment stayed, the reaper removed it
   as a leftover about 60 s later, and the pools' row flipped between the kinds. The orchestrator
   tests now run with the production driver order (4 of 6 failed before the fix).
2. `7cad75e` (D-164): the renamed pool's old row stayed in `labs.pools`, counted by the queue
   limit, the admin overview and the metrics. With the new image the orchestrator logged
   `pools no driver reports were forgotten removed=1` in its first round; the table and the
   metrics then held only `fake-k8s` and `fake-linux`, and both lab specs passed again.
3. Not a product bug: after rebuilding auth-theme, Keycloak served the theme's assets as 404 until
   it was restarted (it was up before the new theme); `make theme` already restarts it.

## 12. Cleanup

Stopped and removed what I started: the `ks13` stack (with its volumes), the lab cluster (`make
lab-cluster-down`; its kubeconfigs are gone), the shared test containers `kubesec-w13-postgres`
and `kubesec-w13-redis`, my Podman API service, the workers' worktrees (17 GB, earlier) and the
`.env` copy for the stack. No watcher or dev server is left running. The owner's stack on
8000/8001, Podman's default storage and the owner's `.env` were not touched.

| | Before | After |
| --- | --- | --- |
| `kubesec-backend/target` | 81 GB | removed (`cargo clean`: 82.5 GiB, 129,700 files) |
| my Podman storage (`.work/podman/storage`) | 82 GB (747 images, 73 GB of them build stages) | 4.7 GB |
| free on `/home` | 246 GB | 310 GB |

Kept in my Podman storage (4.7 GB): the eight product images `localhost/kubesec/*:dev` from this
step (a real-stack run without rebuilding them saves about 75 minutes), the base images the builds
and `make lab-cluster` use (rust, node, postgres, redis, keycloak, caddy, minio, mailpit, kind's
node, ubi-init), and 17 stopped containers of earlier local stacks with their 9 volumes (353 MB
and 159 MB), kept as in earlier cleanups. Removed: every untagged build stage and 40 build
containers that interrupted builds had left days ago.
