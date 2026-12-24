---
kind: lesson
course: K8S-SEC-201
module: 3
slug: rbac-role-rolebinding
locale: uz
title: "RBAC: Role, RoleBinding va eng kam huquq"
summary: "ServiceAccount ga bitta namespace ichida aniq huquq berish: Role qoidalari, RoleBinding, API guruhlari, tayyor view va edit rollari hamda natijani kubectl auth can-i bilan tekshirish."
duration: 25m
level: 2
goals:
  - "Role qoidasining uch qismini (apiGroups, resources, verbs) oʻqish va yozish"
  - "Role ni RoleBinding orqali ServiceAccount ga bogʻlash"
  - "kubectl auth can-i --as yordamida ruxsat berilgan va berilmagan amallarni tekshirish"
  - "Resurs qaysi API guruhida ekanini topish"
  - "Tayyor view va edit rollari nimaga ruxsat berishini bilib, eng kam huquqni tanlash"
sources:
  - {title: "Using RBAC Authorization", url: "https://kubernetes.io/docs/reference/access-authn-authz/rbac/"}
  - {title: "Service Accounts", url: "https://kubernetes.io/docs/concepts/security/service-accounts/"}
  - {title: "kubectl auth can-i", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/"}
relatedLabs: [sec-rbac-read-pods, sec-rbac-deployer]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Namespace, pod va Deployment tushunchalarini, `kubectl get` va `kubectl apply` ni bilishingiz kerak. ServiceAccount haqida shuni bilish yetarli: bu odam emas, dastur (pod, CI tizimi) nomidan API serverga murojaat qiladigan hisob.

## Kim, nima, qayerda {#model}

RBAC (Role-Based Access Control) har bir soʻrovga uch savol beradi: **kim** soʻrayapti, **qaysi amalni** va **qaysi resurs ustida**. Javob toʻrt xil obyektda saqlanadi:

| Obyekt | Vazifasi | Qamrovi |
|---|---|---|
| Role | huquqlar roʻyxati | bitta namespace |
| ClusterRole | huquqlar roʻyxati | butun klaster |
| RoleBinding | rolni subyektga bogʻlaydi | bitta namespace |
| ClusterRoleBinding | rolni subyektga bogʻlaydi | butun klaster |

Ikki muhim qoida:

- Huquqlar faqat **qoʻshiladi**. «Taqiqlovchi» qoida yoʻq: nima yozilmagan boʻlsa, shunga ruxsat yoʻq.
- Yangi ServiceAccount da (API ni aniqlash uchun kerakli eng oddiy huquqlardan tashqari) hech qanday huquq boʻlmaydi.

ServiceAccount ning API serverdagi toʻliq nomi: `system:serviceaccount:<namespace>:<nom>`.

## Role va RoleBinding {#role-and-binding}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

`s21-sec-rbac` namespace ida `hisobotchi` ServiceAccount i ConfigMap larni oʻqiy olishi kerak, boshqa hech narsa emas.

```terminal
$ kubectl -n s21-sec-rbac create serviceaccount hisobotchi
serviceaccount/hisobotchi created
$ kubectl auth can-i list configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
```

`kubectl auth can-i` API serverdan «shu amalga ruxsat bormi» deb soʻraydi; `--as` esa savolni boshqa hisob nomidan beradi.

> [!NOTE] --as huquqi
> `--as` ishlashi uchun oʻzingizda boshqa hisob nomidan ish koʻrish (impersonation) huquqi boʻlishi kerak. [TEKSHIRISH: dars buyruqlari klaster administratori nomidan bajarildi; lab muhitida sizning hisobingizda bu huquq borligi sinalmagan.]

Role yaratamiz va uning ichini koʻramiz:

```terminal
$ kubectl -n s21-sec-rbac create role configmap-reader --verb=get,list --resource=configmaps
role.rbac.authorization.k8s.io/configmap-reader created
$ kubectl -n s21-sec-rbac get role configmap-reader -o yaml
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata:
  creationTimestamp: "2026-12-23T16:45:57Z"
  name: configmap-reader
  namespace: s21-sec-rbac
  resourceVersion: "5333"
  uid: 52ed3fac-6f59-4556-893d-8ab29af38a23
rules:
- apiGroups:
  - ""
  resources:
  - configmaps
  verbs:
  - get
  - list
```

Qoidaning uch qismi: `apiGroups` — resurs qaysi API guruhida (`""` — asosiy, «core» guruh), `resources` — qaysi resurslar, `verbs` — qaysi amallar (`get`, `list`, `watch`, `create`, `update`, `patch`, `delete`).

Role oʻzi hech kimga hech narsa bermaydi. Uni subyektga RoleBinding bogʻlaydi:

```terminal
$ kubectl -n s21-sec-rbac create rolebinding hisobotchi-configmap-reader --role=configmap-reader --serviceaccount=s21-sec-rbac:hisobotchi
rolebinding.rbac.authorization.k8s.io/hisobotchi-configmap-reader created
$ kubectl -n s21-sec-rbac get rolebinding -o wide
NAME                          ROLE                    AGE   USERS   GROUPS   SERVICEACCOUNTS
hisobotchi-configmap-reader   Role/configmap-reader   0s                     s21-sec-rbac/hisobotchi
```

## Tekshirish: ruxsat ham, rad ham {#verify}

Faqat «ishlayapti» ni emas, «ortiqchasi yoʻq» ni ham tekshiring:

```terminal
$ kubectl auth can-i list configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
yes
$ kubectl auth can-i delete configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
$ kubectl auth can-i list configmaps -n s21-sec-rbac2 --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
$ kubectl auth can-i list secrets -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
```

Oʻqiy oladi, oʻchira olmaydi, boshqa namespace da (`s21-sec-rbac2`) hech narsa qila olmaydi. Haqiqiy soʻrov ham shuni koʻrsatadi:

```terminal
$ kubectl -n s21-sec-rbac get pods --as=system:serviceaccount:s21-sec-rbac:hisobotchi
Error from server (Forbidden): pods is forbidden: User "system:serviceaccount:s21-sec-rbac:hisobotchi" cannot list resource "pods" in API group "" in the namespace "s21-sec-rbac"
```

Xato xabarida kerakli hamma narsa bor: kim, qaysi amal, qaysi resurs, qaysi API guruhi, qaysi namespace.

## API guruhlari {#api-groups}

Hamma resurs ham asosiy guruhda emas. Guruhni `kubectl api-resources` koʻrsatadi (`APIVERSION` ustunida `/` dan oldingi qism):

```terminal
$ kubectl api-resources --api-group=batch
NAME       SHORTNAMES   APIVERSION   NAMESPACED   KIND
cronjobs   cj           batch/v1     true         CronJob
jobs                    batch/v1     true         Job
```

`rejalashtiruvchi` ServiceAccount i CronJob larni yaratishi va yangilashi kerak. Manifestda guruh notoʻgʻri — `""` yozilgan:

```yaml title="cron-role.yaml"
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata:
  name: cronjob-manager
  namespace: s21-sec-rbac
rules:
  - apiGroups: [""]
    resources: ["cronjobs"]
    verbs: ["get", "list", "watch", "create", "update", "patch"]
```

Manifest xatosiz qoʻllanadi, lekin huquq paydo boʻlmaydi:

```terminal
$ kubectl apply -f cron-role.yaml
role.rbac.authorization.k8s.io/cronjob-manager created
rolebinding.rbac.authorization.k8s.io/rejalashtiruvchi-cronjob-manager created
$ kubectl auth can-i create cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
no
```

`apiGroups: ["batch"]` ga tuzatib, qayta qoʻllagach:

```terminal
$ kubectl auth can-i create cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
yes
$ kubectl auth can-i delete cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
no
$ kubectl -n s21-sec-rbac describe role cronjob-manager
Name:         cronjob-manager
Labels:       <none>
Annotations:  <none>
PolicyRule:
  Resources       Non-Resource URLs  Resource Names  Verbs
  ---------       -----------------  --------------  -----
  cronjobs.batch  []                 []              [get list watch create update patch]
```

`kubectl create role … --resource=cronjobs` buyrugʻi guruhni oʻzi topib yozadi; YAML ni qoʻlda yozganda bu sizning zimmangizda. `can-i` da ham `resurs.guruh` shaklida yozing: `cronjobs.batch`, `deployments.apps`.

## Tayyor rollar: view va edit {#builtin-roles}

Klasterda tayyor ClusterRole lar bor: `view`, `edit`, `admin`, `cluster-admin`. RoleBinding ClusterRole ga ham ishora qila oladi — shunda huquq faqat RoleBinding turgan namespace ichida beriladi. `kuzatuvchi` ga `view`, `muharrir` ga `edit` bogʻlandi:

```terminal
$ kubectl -n s21-sec-rbac create rolebinding kuzatuvchi-view --clusterrole=view --serviceaccount=s21-sec-rbac:kuzatuvchi
rolebinding.rbac.authorization.k8s.io/kuzatuvchi-view created
$ kubectl -n s21-sec-rbac create rolebinding muharrir-edit --clusterrole=edit --serviceaccount=s21-sec-rbac:muharrir
rolebinding.rbac.authorization.k8s.io/muharrir-edit created
```

| Savol (`can-i`) | `kuzatuvchi` (view) | `muharrir` (edit) |
|---|---|---|
| `list pods -n s21-sec-rbac` | yes | yes |
| `get secrets -n s21-sec-rbac` | no | yes |
| `create deployments.apps -n s21-sec-rbac` | no | yes |
| `list pods -n s21-sec-rbac2` | no | no |

> [!SECURITY] edit Secret larni ham ochadi
> Hujjatlarga koʻra, `edit` roli namespace dagi Secret larga kirishga va podlarni istalgan ServiceAccount nomidan ishga tushirishga ruxsat beradi. `view` esa Secret larni koʻrsatmaydi. «Deployment larni boshqarsin» degan vazifa uchun `edit` — ortiqcha: aniq resurslar yozilgan oʻz Role ingizni yarating.

Xuddi shu `view` ni RoleBinding oʻrniga ClusterRoleBinding bilan bogʻlasangiz, huquq hamma namespace ga tarqaladi: dars muhitida shundan keyin `list pods -n kube-system` ham `yes` berdi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Mavjud boʻlmagan nomga bogʻlash.** `kubectl create rolebinding` yoʻq Role ga (`--role=yoq-role`) yoki xato yozilgan ServiceAccount ga ham xatosiz bogʻlanma yaratdi. Xatoni faqat `can-i` koʻrsatadi.
- **`--serviceaccount` da namespace ni tushirib qoldirish.** Shakli `<namespace>:<nom>`; aks holda `error: serviceaccount must be <namespace>:<name>`.
- **ClusterRoleBinding ishlatish.** Bitta namespace uchun huquq kerak boʻlsa — RoleBinding.
- **Notoʻgʻri API guruhi.** Deployment — `apps`, CronJob — `batch`, pod va ConfigMap — `""`.
- **Faqat `yes` ni tekshirish.** Eng kam huquq — rad etilishi kerak boʻlgan amallar haqiqatan `no` berishi demak.

## Xulosa {#recap}

- Role — nima qilish mumkinligi; RoleBinding — kimga; ikkalasi ham bitta namespace ichida.
- Qoida = `apiGroups` + `resources` + `verbs`; yozilmagan narsa taqiqlangan.
- RoleBinding + ClusterRole = tayyor rol, lekin faqat shu namespace da.
- `view` Secret larni koʻrsatmaydi, `edit` koʻrsatadi.
- Har doim ikki tomonini tekshiring: `kubectl auth can-i … --as=system:serviceaccount:<namespace>:<nom>`.

::lab{id=sec-rbac-read-pods}

::lab{id=sec-rbac-deployer}
