# TOFU-101: verification log (step 21, W5)

Checked 2026-12-23. Nothing here is published.

## How the commands were run

- Environment: `.work/step21/env/` (HOWTO.md): image `localhost/kubesec/lab-k8s:s21` through `labsh`, kind cluster
  `kubesec-s21` (Kubernetes v1.36.4), no internet, providers from the image's offline mirror.
- Versions printed by the image: OpenTofu v1.13.12 (linux_amd64), hashicorp/kubernetes 3.6.0, hashicorp/random 3.9.1,
  kubectl v1.36.8, jq 1.8.2.
- Every run: `flock env/cluster.lock env/work/opentofu/run.sh <name>`; the script `<name>.lab.sh` creates its
  `s21-tofu-*` namespaces, runs the commands, destroys and deletes the namespaces before the lock is released.
  Full output: `env/work/opentofu/<name>.log` (all ended `exit: 0`).
- ANSI colour codes were stripped from the logs (`sed`); nothing else was changed. Long output is cut with `…`.
- Russian and English files are built from the Uzbek file by `env/work/opentofu/build_tr.py` (templates in
  `env/work/opentofu/tr/`): code and terminal blocks are copied byte for byte, anchors, lab directives and
  `[TEKSHIRISH]` counts are compared.

## Deviations between what was run and what the lessons show

| Lesson | Run | Shown | Why |
|---|---|---|---|
| 04, 06 | image `docker.io/library/nginx:1.30-alpine@sha256:83cc…` / `docker.io/library/busybox:1.38@sha256:850f…` | `{registry}/library/…` with the same tag and digest | HOWTO: lessons use the lab's mirror form; the kind node pulls from docker.io. Said in the lesson text. |
| 04 | the `tester` pod was made with `kubectl run tester --image=docker.io/library/busybox:1.38@sha256:850f… --restart=Never --command -- sleep 86400` | described in words, command not shown | the image name would not be the lab's |
| 01 | first `tofu apply` was run as `echo yes \| tofu apply` (prompt text seen), later ones with `-auto-approve` | `tofu apply -auto-approve`, the prompt described in prose | no TTY in labsh |
| 02, 03, 05, 06, 07 | several commands were run with `\| tail -n N` or `\| grep -vE …` to keep logs short | the plain command with `…` where lines are left out | same output lines |
| 05 | backend block without `in_cluster_config` (labsh gives `KUBE_CONFIG_PATH`) | the block as run; `in_cluster_config = true` named in a note | see `[TEKSHIRISH]` |
| 06 | jq filter passed in double quotes with escaped inner quotes | the same filter in single quotes | same string reaches jq |
| 07 | `tofu init -input=false > /tmp/init.log; head -n 8 /tmp/init.log` | `tofu init -input=false` with `…` | a pipe into `head` killed init before the provider was installed (first try, `l7b` rerun) |

## Per lesson

### 01 birinchi-resurslar (lab: tofu-first-apply) — `l1.log`
Commands: `tofu version`, `tofu plan` before init (error), `tofu init`, `tofu validate`, `tofu plan`, `tofu apply`,
`tofu state list`, `tofu state show`, data source + second resource, `kubectl get … -o jsonpath` (data, managedFields),
`tofu destroy`.
Sources read: opentofu.org/docs/cli/commands/{init,plan,apply,destroy}/, language/providers/requirements/,
language/data-sources/, language/resources/behavior/, language/state/, cli/config/config-file/; provider overview and
`config_map_v1` on api.opentofu.org; kubernetes.io server-side-apply.

### 02 ozgaruvchilar-va-for-each (labs: tofu-variables, tofu-for-each) — `l2.log`
Commands: plan without a value (`-input=false`), `-var`, wrong type, `terraform.tfvars`, `TF_VAR_…` against the
file and against `-var`, `*.auto.tfvars` without a declaration (warning), `for_each` over `map(string)`, state
addresses, removing a key, `for_each` with a list (error) and `toset`.
Sources read: language/values/variables/, language/meta-arguments/for_each/, cli/commands/plan/, apply/,
language/values/outputs/.

### 03 random-parol-va-secret (lab: tofu-random-secret) — `l3.log`, `x.log`
Commands: init with two providers, plan (sensitive values), apply, `kubectl get secret … | base64 -d | wc -c`,
`tofu state show`, `grep '"result"' terraform.tfstate`, output without and with `sensitive = true`,
`tofu output -raw`, `length` 12 -> 20 (replacement), `random_string`; `x.log`: `base64encode()` into
`kubernetes_secret_v1.data` gives a doubly encoded value.
Sources read: `random_password` (random 3.9.1) and `secret_v1` (kubernetes 3.6.0) on api.opentofu.org,
language/state/sensitive-data/, language/values/outputs/, providers/requirements/.
Note: that `kubernetes_secret_v1.data` takes plain text is from the run (the provider page only says "A map of the
secret data").

### 04 deployment-va-service (lab: tofu-deployment-service; also the run-time fault of tofu-fix-broken) — `l4.log`
Commands: validate, apply (ConfigMap, Deployment, Service with a wrong selector), `wget` from the `tester` pod
(refused), `kubectl get endpointslices/endpoints/pods --show-labels`, fix in the configuration, plan, apply, `wget`
by short and full DNS name, managedFields.
Sources read: `deployment_v1`, `service_v1`, `config_map_v1` on api.opentofu.org; kubernetes.io Service and DNS for
Services and Pods; resources/behavior/; cli/commands/validate/.
Note: that a ConfigMap key appears as a file under the mount path is from the run (the page served by nginx).

### 05 import-va-kubernetes-backend (labs: tofu-import, tofu-kubernetes-backend) — `l5.log`
Commands: plan/apply against an existing ConfigMap ("already exists"), `tofu import`, plan (update in-place), apply,
uid before and after, managedFields, an `import` block (plan "1 to import", apply), a second `tofu import` (error),
backend block, plan before init (error), `tofu init -input=false` (error), `tofu init -migrate-state -force-copy`,
`kubectl get secrets,leases`, the Secret's manager, local state file sizes, `tofu state list`, plan.
Sources read: language/state/, cli/commands/import/, language/import/, settings/backends/configuration/,
settings/backends/kubernetes/, cli/commands/init/, cli/commands/state/list/, `config_map_v1` and `namespace_v1`
Import sections, kubernetes.io tasks/administer-cluster/namespaces/.

### 06 drift-chetlanish (lab: tofu-drift) — `l6.log`, `x.log`
Commands: apply, `plan -detailed-exitcode` (0, then 2), `kubectl scale`, `kubectl patch`, managedFields through jq,
`tofu plan`, `tofu plan -refresh-only`, `tofu apply -refresh-only` and the plan after it, `tofu plan -out`,
`tofu show fix.plan`, `tofu apply fix.plan`, stale plan error, `-replace` (uid changed), values put back with
kubectl (plan: No changes, owner kubectl), ownership after `-replace` (`x.log`).
Sources read: cli/commands/plan/, apply/, language/state/, resources/behavior/, kubernetes.io server-side-apply.

### 07 modullar-va-xatolarni-topish (labs: tofu-module, tofu-fix-broken) — `l7.log`, `l7b.log`
Commands: a local module (ServiceAccount + ConfigMap), init ("Initializing modules"), plan, apply, state addresses,
a new module block without init (error), output from a module, `for_each` on a module (clean run in `l7b`), switch
from two blocks to `for_each` (4 to add, 4 to destroy, "already exists"), missing and unsupported module argument,
init with `~> 3.5.0` (error), listing the mirror, `tofu providers`, validate with an undeclared resource reference.
Sources read: language/modules/syntax/, modules/develop/structure/, meta-arguments/for_each/, values/outputs/,
cli/commands/init/, validate/, providers/requirements/, expressions/version-constraints/, cli/config/config-file/.

## Every `[TEKSHIRISH]`

| Lesson | Where | Reason |
|---|---|---|
| 01 | note "Lab ichida provayder qanday ulanadi" | An empty provider block using the pod's service account is documented by the provider, but labsh is not a pod: it connects with `KUBE_CONFIG_PATH`. |
| 01 | section `managed-fields` | The lab's `by-tofu` check verdict cannot be seen here (no checker). The manager `HashiCorp` itself was observed. |
| 04 | warning "Tekshirish joyi" | A Service cannot be reached from labsh, and the `http` check cannot be run here; the request was tested from a pod. |
| 05 | note "Pod ichidan ulanish" | `in_cluster_config = true` of the kubernetes backend could not be run outside a pod; here the backend used `KUBE_CONFIG_PATH`. |
| 06 | after the `-replace` warning | The lab's ownership check verdict cannot be seen here; ownership in managedFields was observed. |

## Not verified or not run

- The provider documentation was read from `api.opentofu.org/registry/docs/…` (Markdown); `search.opentofu.org`
  is a JavaScript page that the fetch tool cannot read. The `deployment_v1` page is long: only its first 100000
  characters were read (`wait_for_rollout`, `replicas`, `volume_mount`); its Import section was not read and is not used.
- The meaning of `(unauthenticated)` in `tofu init` is not explained in the lessons: it was observed, no source read.
- The kubernetes.io Service page was cut before "Port definitions": the default of `targetPort` is not stated in a lesson.
- Not run: anything in a real lab session (vcluster, the shell pod, the checker, Pod Security labels).

## Things noticed in the lab files

- `labs/tofu-first-apply.yaml` (comment at the top) says a namespace applied with only a name keeps no managedFields
  entry for its manager (measured with `kubernetes_manifest`). With `kubernetes_namespace_v1` on kind v1.36.4 the
  namespace did get the manager `HashiCorp` (`l1.log`). Not a fault: the check does not grade the namespace's manager.
- `tofu-kubernetes-backend`: the task text does not say that `in_cluster_config` is needed; only hint 1 does. Without
  it (and without `KUBE_CONFIG_PATH`) a learner's `tofu init` in the pod probably fails. Not verified here.
- `tofu-drift`: values put back with `kubectl` leave `tofu plan` at "No changes" (measured, `l6.log`), so a learner who
  first tries kubectl can only pass afterwards with `-replace` (or by drifting again). The hints do not mention `-replace`.
