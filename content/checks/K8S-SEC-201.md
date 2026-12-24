# K8S-SEC-201: check log (step 21, W5)

Checked 2026-12-23. Drafts only: nothing here is published.

## Where the commands were run

- Environment: `.work/step21/env/` as in its `HOWTO.md`: image `localhost/kubesec/lab-k8s:s21` through `labsh`
  (kubectl v1.36.8), kind cluster `kubesec-s21` (Kubernetes v1.36.4, kindnet), as `kubernetes-admin`.
- Scripts: `.work/step21/env/work/k8s-security/l1.sh … l7b.sh`, run with `run.sh` (under
  `flock env/cluster.lock`, home `work/k8s-security/home`). Full output: `work/k8s-security/out/<script>.log`.
- Every terminal line of the Uzbek lessons was compared with those logs by a script. Exceptions are listed
  per lesson below. Russian and English files are built from templates (`work/k8s-security/tr/`,
  `build.py`) that take every code and terminal block from the Uzbek file, so the blocks are identical
  (one translated placeholder block in lesson 7).
- Image: the lessons write `{registry}/library/busybox:1.38@sha256:850f…`; the runs used
  `docker.io/library/busybox:1.38@sha256:850f…` (HOWTO rule).
- Namespaces used: `s21-sec-pss, -res, -np, -bank, -ext, -port, -rbac, -rbac2, -audit, -sec, -sec2`;
  cluster objects `s21-sec-pod-inspector`, `s21-sec-pod-viewer`, `s21-sec-inspector`, `s21-sec-cache-view`,
  `s21-sec-kuzatuvchi-view`. All deleted; checked again on 2026-12-24 (none left).
- Namespace names in the lessons are the real ones (`s21-sec-…`), not replaced.

## Sources read (kubernetes.io, pages served for v1.38; cluster is v1.36)

1. Pod Security Standards — https://kubernetes.io/docs/concepts/security/pod-security-standards/
2. Pod Security Admission — https://kubernetes.io/docs/concepts/security/pod-security-admission/
3. Enforce Pod Security Standards with Namespace Labels — https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/
4. Configure a Security Context for a Pod or Container — https://kubernetes.io/docs/tasks/configure-pod-container/security-context/
5. Network Policies — https://kubernetes.io/docs/concepts/services-networking/network-policies/
6. Debugging DNS Resolution — https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/
7. Using RBAC Authorization — https://kubernetes.io/docs/reference/access-authn-authz/rbac/
8. Service Accounts — https://kubernetes.io/docs/concepts/security/service-accounts/
9. kubectl auth can-i — https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/
10. Secrets — https://kubernetes.io/docs/concepts/configuration/secret/
11. Good practices for Kubernetes Secrets — https://kubernetes.io/docs/concepts/security/secrets-good-practices/
12. Managing Secrets using kubectl — https://kubernetes.io/docs/tasks/configmap-secret/managing-secret-using-kubectl/
13. Distribute Credentials Securely Using Secrets — https://kubernetes.io/docs/tasks/inject-data-application/distribute-credentials-secure/
14. ConfigMaps — https://kubernetes.io/docs/concepts/configuration/configmap/

Also read from the cluster itself (`kubectl explain`, in `out/l4b.log` and the session): the fields of
`pod.spec.securityContext` and `pod.spec.containers.securityContext` (no `allowPrivilegeEscalation` or
`capabilities` at pod level), `networkpolicy.spec.ingress.ports.port` ("numerical or named port on a pod"),
`pod.spec.containers.env.valueFrom.secretKeyRef` ("a key of a secret in the pod's namespace").

## 01-pod-security-baseline (lab: pss-fix-privileged)

- Script `l1.sh`, log `out/l1.log`. Sources 1, 2, 3, 4.
- Claims from sources: three levels and their meaning (1); label syntax, modes, stable since v1.25, enforce
  only on pods while warn/audit also on workload resources (2); baseline fields and allowed values (1);
  capability names without `CAP_` (4); "privileged pods disable most security mechanisms" (1).
- Claims from the run: the Forbidden message for `hostNetwork`, `hostPID`, `NET_ADMIN`; `--dry-run=server`
  runs the check; the Deployment with `hostPID` is created with a warning and its pod is refused.
- `[TEKSHIRISH]` 1: the platform puts `enforce=baseline`, `warn=baseline` on every namespace and puts them
  back. Reason: HOWTO says this is true only in a real lab (vcluster); not testable here.
- `[TEKSHIRISH]` 2: the `{registry}` address. Reason: differs per environment; runs used `docker.io`.
- `[TEKSHIRISH]` 3 (in every lesson): pod names, IPs, times and ages come from the lesson environment.

## 02-pod-security-restricted (lab: sec-pss-restricted)

- Scripts `l2.sh`, `l2c.sh`; logs `out/l2.log`, `out/l2c.log`, `out/l2-first-run-excerpt.log`. Sources 1, 2, 3, 4.
- Claims from sources: every restricted control, its allowed values and where it may be set (1);
  `allowPrivilegeEscalation` meaning and default `true`, container overrides pod, seccomp types (4); labelling
  with `--dry-run=server` evaluates existing pods and returns warnings (3).
- Claims from the run: `id` before and after; the four violations in the dry-run warning; no warning after
  the fix once the old pod is gone; the app still answers through its Service from pod `mijoz`;
  `CreateContainerConfigError` with "container has runAsNonRoot and image will run as root"; a plain pod
  is refused when `enforce=restricted` is really set (possible only here).
- Exception: the one-line warning in "Fixing only a part" (`hisobot-67cf5c4cc4-jzj44: …`) comes from the
  first run of `l2.sh`, whose log was overwritten by the rerun; it is kept in
  `out/l2-first-run-excerpt.log`, transcribed from the session output.
- Outputs of this lesson come from two runs (`l2.log`: the dry-run warning, rollout, `id`, the client, the
  mistake; `l2c.log`: the clean pod list and the dry run without warnings), so pod name suffixes differ.
- `[TEKSHIRISH]`: in a real lab `kubectl label --dry-run=server … enforce=restricted` prints the same
  output. Reason: labels are managed by vcluster there; not testable here. (The lab's own hint gives this
  command.)

## 03-networkpolicy-default-deny (lab: netpol-default-deny)

- Script `l3.sh`, log `out/l3.log`. Sources 5, 6.
- Claims from sources: plugin requirement, isolation rules, additive policies, both sides must allow, reply
  traffic, empty `podSelector`, default `policyTypes`, the default-deny manifests, the caution that
  default-deny egress blocks DNS, `kubernetes.io/metadata.name` (5); `k8s-app=kube-dns` label and the
  `kube-dns` Service name (6).
- Claims from the run: timeouts instead of refusals; DNS works with ingress-only deny and fails with
  deny-all (`bad address`); works again with `allow-dns`; with deny-all in place an allow-all-ingress policy
  did not make `wget` pass; the `kube-dns` Service ports.
- nslookup output is shown without its trailing empty lines.
- `[TEKSHIRISH]`: the label, names, count and IPs of the DNS pods in a lab cluster (vcluster). Reason: not
  visible from here.

## 04-networkpolicy-ruxsat-qoidalari (labs: sec-netpol-allow-frontend, sec-netpol-egress)

- Scripts `l4.sh`, `l4b.sh`; logs `out/l4.log`, `out/l4b.log`. Sources 5, 6.
- Claims from sources: the four selectors, AND/OR with the two YAML forms, `kubectl describe` advice,
  `ipBlock` for cluster-external addresses, Services cannot be targeted by name, `ingress: [{}]` allows
  all (5).
- Claims from the run: every `wget`/`nslookup` result; the egress policy without a DNS rule gives
  `bad address` while the pod IP works; removing the ingress allow breaks the connection although egress
  allows it; the OR form lets `sayt` in and the AND form does not; `port: 80` (Service port) does not
  pass, `port: 8080` and `port: http` do (`l4b.log`).
- `describe networkpolicy or-trap` is shortened with `…`.
- `[TEKSHIRISH]`: only the general one about names, IPs and ages.

## 05-rbac-role-rolebinding (labs: sec-rbac-read-pods, sec-rbac-deployer)

- Script `l5.sh`, log `out/l5.log`. Sources 7, 8, 9.
- Claims from sources: the four objects, additive permissions, no permissions for a new ServiceAccount
  beyond discovery, a RoleBinding to a ClusterRole grants only in its namespace, descriptions of `view`
  and `edit` (Secrets, running pods as any ServiceAccount) (7, 8); `can-i`, `--as` needs impersonation (9).
- Claims from the run: every `can-i` answer, including the table for `view`/`edit`; the Forbidden message;
  the wrong API group gives `no`; `kubectl create role --resource=cronjobs` writes group `batch`; a
  ClusterRoleBinding to `view` makes `list pods -n kube-system` answer `yes`; bindings to a missing Role or
  a misspelled ServiceAccount are created without an error.
- The ServiceAccount user name format `system:serviceaccount:<namespace>:<name>`: from the `can-i`
  examples (9) and the Forbidden message of the run.
- `[TEKSHIRISH]`: whether the learner's account may use `--as` in a real lab. Reason: the runs were done as
  `kubernetes-admin`; the lab shell uses a pod's service account (HOWTO). The labs' hints give `--as`.

## 06-rbac-audit (lab: sec-rbac-audit)

- Script `l6.sh`, log `out/l6.log`. Sources 7, 9, 11.
- Claims from sources: ClusterRoleBinding is cluster-wide, `roleRef` cannot be changed (7); `--list`,
  `--all-namespaces` (9); `list` on Secrets lets the subject read their contents (11).
- Claims from the run: the loop over ServiceAccounts; `--list`; finding the binding with `-o wide` and with
  `jq`; `cannot change roleRef`; both fixes; the final table; deleting and recreating the ServiceAccount
  keeps `yes`.
- Exceptions: the `get clusterrolebindings -o wide | grep` table is shown with narrower columns (said in
  the text); `can-i --list` is shortened with `…`.
- `[TEKSHIRISH]`: `--as` in a real lab (as in lesson 5).

## 07-secret-yaratish-va-kochirish (labs: sec-secret-create, sec-secret-leak)

- Scripts `l7.sh`, `l7b.sh`; logs `out/l7.log`, `out/l7b.log`. Sources 10, 11, 12, 13, 14.
- Claims from sources: ConfigMap gives no secrecy (14); base64 is not encryption, Secrets unencrypted in
  etcd by default, do not share manifests (10, 11); `--from-literal`, `--from-file[=key=]`, default key =
  file name, the newline, `describe` hides values (12); the kubelet retries when a Secret is missing (10);
  `secretKeyRef`, `envFrom.secretRef`, env not updated until restart (13).
- Claims from the run: `CreateContainerConfigError` and both event texts; the pod started without being
  deleted about 10 s after the Secret was created; 15 vs 16 bytes; `view` reads the ConfigMap but not
  Secrets; the three-part move and its checks; `kubectl patch` leaves the token in the
  `last-applied-configuration` annotation and `kubectl apply` of the corrected manifest removes it
  (`l7b.log`); the old value stays in the pod until `rollout restart`.
- `describe pod … | tail` outputs are shortened with `…` to the last line.
- Not from a source, written as advice: replacing an exposed key after the move; `--from-literal` values
  staying in shell history (plain shell behaviour).
- `[TEKSHIRISH]`: only the general one about names, IPs and ages.

## Not run, not claimed

- No checker verdicts, points or fail messages are stated anywhere.
- Nothing was run from the learner's shell pod, and no Service was reached from the shell itself; all
  network tests go through `kubectl exec` into pods.
