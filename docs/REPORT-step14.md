# Step 14 report: the lab host on k3s and the lab catalogue (2026-12-21)

Brief: step 14 (the lab VM as the lab host with k3s, real lab tests), then the unattended run:
Part 1 finish step 14, Part 2 the lab catalogue (10 tracks × 10 labs, Uzbek, offline), Part 3
stop and clean up. All work is on `wip/step-14` in the three repos. Nothing is merged into `main`,
and nothing is pushed.

## 1. Where things are

| Repo | Step 14 commits | Last |
| --- | --- | --- |
| kubesec-backend | `5517b63` … `8265f9d`, `f51d1d1` (part 1); `616cb09`, `69cdc2b`, `b6e9298`, `371b6d5`, this report (part 2) | this report |
| kubesec-frontend | `d81c1de` | `d81c1de` |
| kubesec-deploy | `47eb38e`, `8dd4b4b`, `3cc5f9f` (part 1); `4d25fa2`, `62bf41a` (part 2) | `62bf41a` |

`PROGRESS.md` has the step 14 sections. Decisions D-171 to D-185 are in `docs/decisions.md`. Every
command run on the lab host is in kubesec-deploy `docs/lab-host-install-log.md` (201 commands).

**For you:** remove `/etc/sudoers.d/90-kubesec-setup` on the lab host. It gave the setup
passwordless sudo and is no longer needed.

## 2. Part 1: the lab host

The lab host is the VirtualBox VM "kuber" (Rocky Linux 10.3, 8 vCPU, 19 GiB, nested VT-x) at
192.168.100.189, on k3s. It is left running.

- **Versions installed:**
  - Rocky Linux 10.3, kernel 6.12.0-264.28.1.el10_3;
  - k3s v1.37.4+k3s1 (containerd 2.3.8-k3s1, runc 1.6.0, local-path v0.0.38);
  - container-selinux 2.250.0 and k3s-selinux 1.7-5.el10;
  - gVisor release-20261214.0;
  - Calico v3.33.1 (operator v1.44.1);
  - KubeVirt v1.10.0;
  - two registries: the mirror at 10.96.100.100:5000 and the lab images registry at
    10.96.100.101:5000.

  SELinux is enforcing, firewalld runs until Calico's host endpoints take over, and IPv6 is off.
- **`make lab-cluster-verify`:** PASS for hostfw, kubevirt, mirror, gvisor, netpol, tenants and
  rbac. `kvm` FAILs on purpose: VirtualBox cannot run lab VMs (D-176).
- **`make test-labs`:** k8s 4/4, linux 1/1 (Podman), vcluster 3/3.
- **`make test-labs-kubevirt` and the VM boot time:** not possible on this host. Booting one lab VM
  stopped the whole VirtualBox VM (Guru Meditation, triple fault in the nested guest), with BIOS
  and with UEFI. So there is no VM boot time (D-176).
- **Real-stack lab tests** (frontend `e2e/stack/labs-real.spec.ts` through the ks14 stack):
  - run 8: lab-02 (pss-fix-privileged) and lab-03 (netpol-default-deny) were each solved two ways
    and once wrongly, with the lab's own message; an expired session ended and its environment
    left the cluster;
  - run 9 passed the same, with the stack's shells on the k8s track image;
  - lab-01 was skipped: linux labs are simulated on this host.
- **Capacity** (D-179):
  - one environment Ready in 37.6 s alone, 37.7–39.7 s with 6 at once;
  - one to four of 8–10 at once took 69.7–73.5 s;
  - about 0.44 GiB per idle session;
  - proposal: 6 k8s sessions at once and warm pools of 2. Linux sessions could not be measured.
- **In-cluster credentials fallback** (D-174): the lab services use the pod's ServiceAccount when
  no kubeconfig is given. Tested in a pod on the lab host.
- **Gaps found and fixed:**
  - gVisor under SELinux (D-173);
  - KubeVirt's launcher seccomp (D-175);
  - the k8s shell's home and files (D-177);
  - learners' NetworkPolicies behind a Calico tier (D-178);
  - probe pods that did not fit in a session (D-180);
  - an expiry toast that covered a passed lab's stop button (frontend);
  - a skipped test that left its session live (frontend).

## 3. Part 2: the lab catalogue

Each lab is one file `labs/<id>.yaml` with a `catalogue` block: track, difficulty, minutes, tags,
prerequisites, and status (D-181). A lab is `ready` only when its end-to-end spec passed on the
lab host (`make test-labs-catalogue`). Each run is a fresh session, set up by the orchestrator's
own code; the learner's script runs in the learner's shell as the learner. Both solutions must
pass, and the wrong one must fail the named check with the lab's own Uzbek message. Solutions live
only in `bins/lab-checker/tests/catalogue/<id>.yaml`. Production imports every seed lab as a draft;
only the dev stack's autopublish flag publishes.

### Per track

| Track | Ready | Draft | Not written | Why |
| --- | --- | --- | --- | --- |
| 1 Linux basics | 0 | 0 | 10 | linux labs run in KubeVirt VMs, which this host cannot run (D-176) |
| 2 Bash scripting | 0 | 0 | 10 | as track 1: `script_test` runs a script as a throw-away user on a linux machine, and vcluster sessions refuse that principal |
| 3 Git | 0 | 0 | 10 | as track 1 |
| 4 Docker/Podman | 0 | 0 | 10 | as track 1 |
| 5 Networking | 0 | 0 | 10 | as track 1 |
| 6 Kubernetes basics | 10 | 0 | 0 | – |
| 7 Kubernetes security | 10 | 0 | 0 | – |
| 8 Ansible | 0 | 0 | 10 | as track 1 |
| 9 OpenTofu | 10 | 0 | 0 | – |
| 10 Observability | 0 | 1 | 9 | as track 1; `logs-find-crash` (step 13) is a draft: its test passed with the Podman driver only |

"60 verified labs are better than 100 half-done": no lab was written for a track that cannot be
tested here.

### The 30 ready labs

| Track | Easy | Medium | Hard |
| --- | --- | --- | --- |
| 6 | k8s-deployment-scale (10 min), k8s-pod-logs (10), k8s-service-expose (15) | k8s-configmap-env (20), k8s-readiness-probe (20), k8s-resource-quota (20), k8s-rollout-undo (20) | k8s-broken-chain (35), k8s-cronjob-schedule (30), k8s-statefulset-headless (40) |
| 7 | pss-fix-privileged (15), sec-rbac-read-pods (15), sec-secret-create (10) | netpol-default-deny (25), sec-netpol-allow-frontend (20), sec-pss-restricted (25), sec-rbac-deployer (20) | sec-netpol-egress (35), sec-rbac-audit (30), sec-secret-leak (30) |
| 9 | tofu-first-apply (15), tofu-random-secret (15), tofu-variables (15) | tofu-deployment-service (25), tofu-for-each (20), tofu-import (25), tofu-kubernetes-backend (25) | tofu-drift (30), tofu-fix-broken (35), tofu-module (40) |

How they are graded:
- **Seeds and checks.** Whatever the learner must find or use is seeded per session. Points reach
  `pass_points` only from checks the learner cannot fake: objects read with the platform's
  credentials, HTTP and DNS probes from other pods, the API server's authorizer for RBAC (D-182),
  and seeded answers.
- **OpenTofu labs** need fields OpenTofu set, told apart from kubectl's by their field manager
  (D-183). They run offline from a provider mirror in the track image.

### Images

- **`kubesec/lab-k8s`**, the one base image of tracks 6, 7 and 9:
  - `10.96.100.101:5000/kubesec/lab-k8s@sha256:1cf69ee91d06c98389db38e98e9f4a45ed8a77abd7429d06e6e05848cb4bcc13`
    (tag `2026.12.21.2`), built and scanned by kubesec-deploy `make lab-images`;
  - Trivy: CRITICAL 0, HIGH 16, MEDIUM 11, every HIGH in the upstream kubectl and tofu binaries;
  - contents: Alpine 3.25.1, kubectl 1.36.8, OpenTofu 1.13.12 with the providers kubernetes
    3.6.0, random 3.9.1, local 2.9.1 and null 3.3.2, plus bash, jq, yq, vim, nano and dig;
  - its profile writes the learner's kubeconfig (D-184). The first build (`614a623e…`, the same
    without that) is superseded.
- **Workload images** in the labs are pinned by digest and scanned, not rebuilt:
  - `busybox:1.38@sha256:850f8d5d…`: Trivy finds no OS packages to read;
  - `nginx:1.30-alpine@sha256:83cc137b…`: CRITICAL 0, HIGH 9, busybox CVEs fixed in Alpine and
    not yet in nginx's image;
  - they replaced busybox 1.37 from 2024 and nginx 1.29-alpine (CRITICAL 1, HIGH 77).

### Test results

Each catalogue run used 3 sessions at once on the lab host.

| Run | Labs | Result | What it found |
| --- | --- | --- | --- |
| 1 | track 6 | 9 of 10 | k8s-rollout-undo's setup raced a Recreate rollout |
| 2, 3 | fixes, track 9 | – | a Namespace applied with `kubernetes_manifest` keeps no field manager; vcluster rewrites a Service's managedFields |
| 4 | all 30 | 28 of 30 (87 of 90 runs) | `kubectl auth can-i --as=…` in the shell went to localhost:8080 (D-184); vcluster keeps every namespace at Pod Security baseline (D-185) |
| 5 | all 30, final content and image | **30 of 30, 90 of 90 runs**, 1992 s; 65 s per run on average (42–170 s) | – (the run of record) |
| 6 | all 30, the committed content | **30 of 30, 90 of 90 runs**, 1761 s; 58 s per run on average (41–126 s) | nothing: a stability run. Every lab has passed six runs in a row (runs 5 and 6) |

- **Backend.** fmt and clippy `-D warnings` are clean, and the boundary check passes. The whole
  workspace test gives 518 passed, 0 failed, 24 ignored (80 suites).
- **Deploy.** `make test` passes.
- **Frontend.** Real-stack run 9 passed (section 2).

### Decisions in this part

- D-181: the catalogue block, and `ready` only by the end-to-end test.
- D-182: the `access` probe; RBAC is graded by the authorizer.
- D-183: OpenTofu labs are graded by field managers.
- D-184: the learner's kubeconfig, so `kubectl --as` works in the shell.
- D-185: vcluster keeps namespaces at baseline; restricted labs grade the pod spec.

## 4. Part 3: stopped and cleaned

- **Stopped.** The ks14 compose stack went down with its volumes, and its env copy was deleted.
  The Podman API service I started was stopped. The ssh master to the host had already closed.
- **Left running:**
  - the lab host;
  - the kind node `kubesec-lab-control-plane`;
  - the exited `kubesec-deploy-*` containers, untouched.
- **Podman storage** (`~/code/Kubesec/.work/podman/storage`) went from 24 GB to 4.6 GB of images.
  Removed: the three Buildah working containers left by interrupted builds, the local lab-k8s
  build tags (pushed to the host's registry), and the untagged layers.
- **`target/`:** `cargo clean` in kubesec-backend removed 30.7 GiB. The frontend and deploy repos have
  none. `.work/lab-images` keeps 1.9 GB, mostly the Trivy cache that `make lab-images` reuses.

## 5. Open questions

1. **A lab host for the seven linux tracks (70 labs).** It must run KubeVirt VMs: bare metal, or a
   cloud VM with nested virtualization. Linux tracks also need offline package sources: a dnf/apt
   mirror on the lab host, and Git, Ansible and container images. Which host, and when?
2. **Tracks 2 and 3 in k8s sessions?** Bash scripting and Git could run in the k8s shell, which is
   cheaper and starts in about 40 s. That needs new code: `script_test` in a throw-away pod, and a
   Git server pod in the session. It also reverses D-181's fixed environment kind per track. Do
   you want that, or VMs for all linux tracks?
3. **Restricted Pod Security for real.** vcluster's `podSecurityStandard: baseline` stays as a
   layer of isolation (D-185). Labs that enforce `restricted` for real would need it off.
4. **Workload images.** busybox and nginx come from Docker Hub through the mirror, pinned and
   scanned but not built by our pipeline. Should we build our own small workload images? Templates
   would then name them through the lab images registry, which needs a placeholder for it.
5. **Upstream HIGH findings.** lab-k8s has 16, all in upstream kubectl and tofu (Go stdlib, x/net,
   go-jose, grpc and others): rebuild when they release. nginx:1.30-alpine has 9, waiting for
   nginx's next image.
6. **Dev autopublish** still publishes every seed lab, drafts included (D-181), because the dev
   stack's linux seed lab is a draft on this host. Is that right for the dev stack?

## 6. For you

- Remove `/etc/sudoers.d/90-kubesec-setup` on the lab host.
- Review and merge `wip/step-14` in the three repos when you are ready.
