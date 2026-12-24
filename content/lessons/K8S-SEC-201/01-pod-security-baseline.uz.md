---
kind: lesson
course: K8S-SEC-201
module: 1
slug: pod-security-baseline
locale: uz
title: "Pod Security Standards: baseline darajasi va rad etilgan pod"
summary: "Pod Security Standards ning uch darajasi, namespace yorliqlari orqali ularni yoqish, baseline nimani taqiqlashi va rad etilgan pod manifestini xato xabariga qarab tuzatish."
duration: 15m
level: 2
goals:
  - "Pod Security Standards ning privileged, baseline va restricted darajalarini farqlash"
  - "Namespace yorliqlaridan qaysi daraja va qaysi rejim yoqilganini oʻqish"
  - "API server qaytargan xato xabaridan qoidani buzayotgan maydonni topish"
  - "Manifestni baseline talablariga moslab, podni ishga tushirish"
  - "Nima uchun Deployment yaratilib, uning podi yaratilmasligini tushuntirish"
sources:
  - {title: "Pod Security Standards", url: "https://kubernetes.io/docs/concepts/security/pod-security-standards/"}
  - {title: "Pod Security Admission", url: "https://kubernetes.io/docs/concepts/security/pod-security-admission/"}
  - {title: "Enforce Pod Security Standards with Namespace Labels", url: "https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/"}
  - {title: "Configure a Security Context for a Pod or Container", url: "https://kubernetes.io/docs/tasks/configure-pod-container/security-context/"}
relatedLabs: [pss-fix-privileged]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Pod va namespace nima ekanini, `kubectl apply -f` bilan manifest qoʻllashni hamda `kubectl get` chiqishini oʻqishni bilishingiz kerak. YAML da boʻsh joylar (indentatsiya) muhimligini ham eslang.

## Nega podlarni cheklash kerak {#why}

Konteyner odatda tugun (node) dan ajratilgan holda ishlaydi. Lekin pod manifestidagi bir necha maydon bu ajratishni olib tashlaydi: masalan, `privileged: true` yoki tugunning tarmogʻi va jarayonlarini koʻrsatadigan `hostNetwork`, `hostPID`. Hujjatlarga koʻra, privileged pod xavfsizlik mexanizmlarining koʻpini oʻchirib qoʻyadi. Shuning uchun klaster bunday podlarni, alohida ruxsat berilmagan boʻlsa, qabul qilmasligi kerak.

## Uch daraja {#levels}

Kubernetes hujjatlari **Pod Security Standards** deb ataladigan uchta tayyor darajani belgilaydi. Ular ketma-ket qattiqlashadi:

| Daraja | Maʼnosi |
|---|---|
| `privileged` | Cheklov yoʻq: eng keng huquqlar, maʼlum huquqni oshirish yoʻllari ham ochiq |
| `baseline` | Maʼlum boʻlgan huquqni oshirish yoʻllarini yopadi, oddiy (qoʻshimcha sozlanmagan) pod esa oʻtadi |
| `restricted` | Eng qattiq daraja: podlarni mustahkamlashning bugungi tavsiyalariga mos. Keyingi darsda |

## Namespace yorliqlari va rejimlar {#labels}

Darajani **Pod Security Admission** tekshiradi (Kubernetes v1.25 dan beri barqaror). U API serverning ichida ishlaydi va namespace yorliqlariga qaraydi:

```text
pod-security.kubernetes.io/<MODE>: <LEVEL>
```

`<LEVEL>` — daraja nomi, `<MODE>` — rejim. Rejim uch xil boʻladi:

| Rejim | Qoida buzilganda |
|---|---|
| `enforce` | pod rad etiladi |
| `warn` | foydalanuvchiga ogohlantirish chiqadi, pod qabul qilinadi |
| `audit` | audit jurnaliga yozuv qoʻshiladi, pod qabul qilinadi |

Bitta namespace da bir nechta rejim, hatto har biriga boshqa daraja qoʻyilishi mumkin.

> [!NOTE] KubeSec lablarida
> Lab muhitida platforma har bir namespace ga `enforce=baseline` va `warn=baseline` yorliqlarini oʻzi qoʻyadi va oʻzgartirilsa, qaytarib qoʻyadi. [TEKSHIRISH: bu xatti-harakat platforma hujjatida yozilgan, dars muhitida sinab boʻlmadi.] Shuning uchun quyidagi misoldagi `kubectl label` buyrugʻi labda ortiqcha, lekin zarar qilmaydi.

## baseline nimani taqiqlaydi {#baseline}

Eng koʻp uchraydigan baseline qoidalari:

| Qoida | Maydon | Ruxsat etilgan qiymat |
|---|---|---|
| Privileged konteyner | `securityContext.privileged` | yozilmagan yoki `false` |
| Tugun namespace lari | `spec.hostNetwork`, `spec.hostPID`, `spec.hostIPC` | yozilmagan yoki `false` |
| Qoʻshimcha capability | `securityContext.capabilities.add` | faqat qisqa roʻyxatdagilar (masalan, `CHOWN`, `KILL`, `NET_BIND_SERVICE`) |
| hostPath volume | `spec.volumes[*].hostPath` | yozilmagan |
| Tugun porti | `ports[*].hostPort` | yozilmagan yoki `0` |
| Seccomp | `securityContext.seccompProfile.type` | `Unconfined` boʻlmasin |

Toʻliq roʻyxat (AppArmor, SELinux, sysctl va boshqalar) manbalardagi «Pod Security Standards» sahifasida.

## Amaliy misol {#example}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

Namespace yaratamiz, baseline ni yoqamiz va yorliqlarni koʻramiz:

```terminal
$ kubectl create namespace s21-sec-pss
namespace/s21-sec-pss created
$ kubectl label namespace s21-sec-pss pod-security.kubernetes.io/enforce=baseline pod-security.kubernetes.io/warn=baseline
namespace/s21-sec-pss labeled
$ kubectl get namespace s21-sec-pss --show-labels
NAME          STATUS   AGE   LABELS
s21-sec-pss   Active   0s    kubernetes.io/metadata.name=s21-sec-pss,pod-security.kubernetes.io/enforce=baseline,pod-security.kubernetes.io/warn=baseline
```

Tarmoqni tekshirish uchun yozilgan pod manifesti. Muallif «qulay boʻlsin» deb unga tugun tarmogʻini, tugun jarayonlarini va `NET_ADMIN` capability sini bergan:

```yaml title="tools-pod.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: tools
  namespace: s21-sec-pss
spec:
  hostNetwork: true
  hostPID: true
  containers:
    - name: tools
      image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
      command: ["sleep", "3600"]
      securityContext:
        capabilities:
          add: ["NET_ADMIN"]
```

> [!NOTE] {registry} nima
> Lab muhitida internet yoʻq, imagelar ichki registry dan olinadi. `{registry}` oʻrniga shu registry manzili yoziladi: uni labda berilgan tayyor manifestdan koʻchirib oling. [TEKSHIRISH: manzil har bir muhitda boshqa; dars buyruqlari `docker.io` bilan tekshirildi.]

```terminal
$ kubectl apply -f tools-pod.yaml
Error from server (Forbidden): error when creating "tools-pod.yaml": pods "tools" is forbidden: violates PodSecurity "baseline:latest": non-default capabilities (container "tools" must not include "NET_ADMIN" in securityContext.capabilities.add), host namespaces (hostNetwork=true, hostPID=true)
$ kubectl -n s21-sec-pss get pods
No resources found in s21-sec-pss namespace.
```

Xabarni qismlarga boʻlib oʻqing:

- `violates PodSecurity "baseline:latest"` — qaysi daraja buzilgan;
- `non-default capabilities (container "tools" must not include "NET_ADMIN" …)` — birinchi sabab: qaysi konteyner va qaysi maydon;
- `host namespaces (hostNetwork=true, hostPID=true)` — ikkinchi sabab.

API server hamma buzilishni bitta xabarda sanaydi. Demak, tuzatish — sanalgan maydonlarni olib tashlash. `hostNetwork`, `hostPID` qatorlarini va butun `securityContext` blokini oʻchiramiz:

```yaml title="tools-pod.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: tools
  namespace: s21-sec-pss
spec:
  containers:
    - name: tools
      image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
      command: ["sleep", "3600"]
```

Avval `--dry-run=server` bilan sinab koʻrish mumkin: tekshiruv ishlaydi, lekin hech narsa yaratilmaydi.

```terminal
$ kubectl apply -f tools-pod.yaml --dry-run=server
pod/tools created (server dry run)
$ kubectl apply -f tools-pod.yaml
pod/tools created
$ kubectl -n s21-sec-pss wait pod/tools --for=condition=Ready --timeout=120s
pod/tools condition met
$ kubectl -n s21-sec-pss get pod tools
NAME    READY   STATUS    RESTARTS   AGE
tools   1/1     Running   0          1s
```

> [!SECURITY] Himoyani oʻchirmang
> Rad etilgan podni «oʻtkazish» uchun namespace yorligʻini `privileged` ga almashtirish — muammoni yechish emas, himoyani olib tashlash. Tuzatiladigan narsa — manifest.

## Deployment bilan nima boʻladi {#workloads}

Podlar koʻpincha bevosita emas, Deployment yoki Job orqali yaratiladi. `enforce` rejimi faqat pod obyektlariga qoʻllanadi, `warn` va `audit` esa Deployment kabi obyektlarga ham. Natijada qoidani buzadigan Deployment **yaratiladi**, lekin uning podi yaratilmaydi. Pod shablonida `hostPID: true` boʻlgan Deployment:

```terminal
$ kubectl apply -f agent-deploy.yaml
Warning: would violate PodSecurity "baseline:latest": host namespaces (hostPID=true)
deployment.apps/agent created
$ kubectl -n s21-sec-pss get deployment agent
NAME    READY   UP-TO-DATE   AVAILABLE   AGE
agent   0/1     0            0           5s
$ kubectl -n s21-sec-pss get events --field-selector reason=FailedCreate -o jsonpath="{.items[0].message}"
Error creating: pods "agent-7575c54d75-92287" is forbidden: violates PodSecurity "baseline:latest": host namespaces (hostPID=true)
```

`READY 0/1` boʻlib turgan Deployment ni koʻrsangiz, sababni namespace hodisalaridan (`kubectl get events`) yoki `kubectl describe replicaset` dan qidiring.

## Koʻp uchraydigan xatolar {#mistakes}

- **Ogohlantirishni oʻtkazib yuborish.** `Warning: would violate PodSecurity …` qatoridan keyin `created` chiqadi, lekin pod paydo boʻlmaydi.
- **Faqat bitta sababni tuzatish.** Xabarda bir nechta buzilish vergul bilan sanaladi; hammasini tuzating.
- **Notoʻgʻri joydagi maydon.** `hostNetwork` va `hostPID` — pod darajasida (`spec`), `privileged` va `capabilities` — konteynerning `securityContext` ida.
- **Capability nomini `CAP_` bilan yozish.** Manifestda `NET_ADMIN` yoziladi, `CAP_NET_ADMIN` emas.

## Xulosa {#recap}

- Pod Security Standards — uch daraja: `privileged`, `baseline`, `restricted`.
- Daraja namespace yorligʻi bilan yoqiladi: `pod-security.kubernetes.io/enforce=baseline`.
- `enforce` podni rad etadi; xato xabarida buzilgan har bir maydon nomi yoziladi.
- Tuzatish — manifestdan xavfli maydonlarni olib tashlash yoki ruxsat etilgan qiymatga oʻtkazish.
- Deployment yaratilsa ham, qoidani buzadigan podi yaratilmaydi: hodisalarni tekshiring.

::lab{id=pss-fix-privileged}
