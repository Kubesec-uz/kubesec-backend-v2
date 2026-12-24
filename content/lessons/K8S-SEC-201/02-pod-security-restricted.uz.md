---
kind: lesson
course: K8S-SEC-201
module: 1
slug: pod-security-restricted
locale: uz
title: "restricted darajasi: securityContext ni toʻgʻri yozish"
summary: "restricted darajasining talablari, pod va konteyner darajasidagi securityContext, namespace ni oʻzgartirmasdan moslikni tekshirish va ishlab turgan Deployment ni restricted ga moslash."
duration: 20m
level: 2
goals:
  - "restricted darajasi baseline ga qoʻshimcha nimalarni talab qilishini sanab berish"
  - "Qaysi maydon pod darajasida, qaysi biri konteyner darajasida yozilishini bilish"
  - "kubectl label --dry-run=server yordamida mavjud podlarning restricted ga mosligini tekshirish"
  - "Deployment ning pod shablonini restricted talablariga moslab, ilovani ishlab turgan holda qoldirish"
sources:
  - {title: "Pod Security Standards", url: "https://kubernetes.io/docs/concepts/security/pod-security-standards/"}
  - {title: "Pod Security Admission", url: "https://kubernetes.io/docs/concepts/security/pod-security-admission/"}
  - {title: "Enforce Pod Security Standards with Namespace Labels", url: "https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/"}
  - {title: "Configure a Security Context for a Pod or Container", url: "https://kubernetes.io/docs/tasks/configure-pod-container/security-context/"}
relatedLabs: [sec-pss-restricted]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Oldingi darsdagi Pod Security darajalari va namespace yorliqlarini, shuningdek Deployment, uning pod shabloni (`spec.template`) va `kubectl rollout status` buyrugʻini bilishingiz kerak.

## restricted nimani talab qiladi {#requirements}

`baseline` xavfli maydonlarni **taqiqlaydi**: hech narsa yozilmagan oddiy pod undan oʻtadi. `restricted` esa baseline ning hamma qoidasiga qoʻshimcha ravishda baʼzi maydonlarni **aniq yozishni talab qiladi**. Shu sababli oddiy pod restricted dan oʻtmaydi.

| Talab | Maydon | Kerakli qiymat | Qayerda yoziladi |
|---|---|---|---|
| Huquqni oshirish taqiqlangan | `allowPrivilegeEscalation` | `false` | faqat konteynerda |
| Root boʻlmagan foydalanuvchi | `runAsNonRoot` | `true` | pod yoki konteynerda |
| Foydalanuvchi 0 emas | `runAsUser` | 0 dan boshqa son yoki yozilmagan | pod yoki konteynerda |
| Seccomp profili | `seccompProfile.type` | `RuntimeDefault` yoki `Localhost` | pod yoki konteynerda |
| Capability lar tashlangan | `capabilities.drop` | roʻyxatda `ALL` boʻlsin | faqat konteynerda |
| Qoʻshiladigan capability | `capabilities.add` | yozilmagan yoki faqat `NET_BIND_SERVICE` | faqat konteynerda |
| Volume turlari | `spec.volumes[*]` | `configMap`, `csi`, `downwardAPI`, `emptyDir`, `ephemeral`, `persistentVolumeClaim`, `projected`, `secret` | podda |

Bu maydonlar nima qiladi:

- `allowPrivilegeEscalation` jarayon oʻz ota jarayonidan koʻproq huquq ola olishini boshqaradi (masalan, setuid fayl orqali). Yozilmasa, qiymati `true`.
- `runAsNonRoot: true` — konteyner root (UID 0) sifatida ishga tushmasligi shart.
- `seccompProfile` jarayon chaqira oladigan tizim chaqiruvlarini (syscall) filtrlaydi. `RuntimeDefault` — konteyner runtime ining standart profili.
- `capabilities` — root huquqlarining alohida boʻlaklari. `drop: ["ALL"]` hammasini olib tashlaydi.

## Pod darajasi va konteyner darajasi {#pod-vs-container}

`securityContext` ikki joyda yoziladi. `spec.securityContext` poddagi hamma konteynerga tegishli. Konteynerning oʻz `securityContext` i faqat shu konteynerga tegishli va ikkalasida bir xil maydon boʻlsa, konteynerdagi qiymat ustun keladi.

`allowPrivilegeEscalation` va `capabilities` pod darajasida mavjud emas: ularni **har bir** konteynerda (init konteynerlarda ham) yozish kerak.

## Amaliy misol: hisobot ilovasi {#example}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

`s21-sec-res` namespace ida `hisobot` nomli Deployment ishlab turibdi. Pod shablonining kerakli qismi:

```yaml title="hisobot.yaml"
    spec:
      containers:
        - name: hisobot
          image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
          command: ["sh", "-c", "mkdir -p /tmp/www && echo hisobot-v1 > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
```

Konteyner hozir kim nomidan ishlayapti?

```terminal
$ kubectl -n s21-sec-res exec deploy/hisobot -- id
uid=0(root) gid=0(root) groups=0(root),10(wheel)
```

### Namespace ni oʻzgartirmasdan tekshirish {#dry-run}

Namespace ga `enforce` yorligʻi qoʻyilganda yoki oʻzgartirilganda API server shu namespace dagi mavjud podlarni yangi darajaga solishtiradi va buzilishlarni ogohlantirish sifatida qaytaradi. `--dry-run=server` bilan bu tekshiruv ishlaydi, yorliq esa oʻzgarmaydi:

```terminal
$ kubectl label --dry-run=server --overwrite ns s21-sec-res pod-security.kubernetes.io/enforce=restricted
Warning: existing pods in namespace "s21-sec-res" violate the new PodSecurity enforce level "restricted:latest"
Warning: hisobot-d695d9f7c-5jzxq: allowPrivilegeEscalation != false, unrestricted capabilities, runAsNonRoot != true, seccompProfile
namespace/s21-sec-res labeled (server dry run)
```

Toʻrtta buzilish sanaldi. Har biri yuqoridagi jadvalning bir qatoriga toʻgʻri keladi.

> [!NOTE] KubeSec lablarida
> Lab muhitida namespace yorliqlarini platforma boshqaradi, shuning uchun `enforce=restricted` ni haqiqatan qoʻyib boʻlmaydi; `--dry-run=server` esa hech narsani oʻzgartirmaydi. [TEKSHIRISH: lab muhitida bu buyruq chiqishi dars muhitidagidek boʻlishi sinalmagan.]

### Shablonni tuzatish {#fix}

Pod darajasiga foydalanuvchi va seccomp ni, konteynerga qolgan ikkitasini yozamiz:

```yaml title="hisobot.yaml"
    spec:
      securityContext:
        runAsNonRoot: true
        runAsUser: 10001
        runAsGroup: 10001
        seccompProfile:
          type: RuntimeDefault
      containers:
        - name: hisobot
          image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
          command: ["sh", "-c", "mkdir -p /tmp/www && echo hisobot-v1 > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
          securityContext:
            allowPrivilegeEscalation: false
            capabilities:
              drop: ["ALL"]
```

```terminal
$ kubectl apply -f hisobot.yaml
deployment.apps/hisobot configured
$ kubectl -n s21-sec-res rollout status deployment hisobot --timeout=120s
Waiting for deployment "hisobot" rollout to finish: 1 old replicas are pending termination...
Waiting for deployment "hisobot" rollout to finish: 1 old replicas are pending termination...
deployment "hisobot" successfully rolled out
$ kubectl -n s21-sec-res exec deploy/hisobot -- id
uid=10001 gid=10001 groups=10001
```

Eski pod toʻliq oʻchgach, tekshiruvni takrorlaymiz. Ogohlantirish yoʻq — podlar restricted ga mos:

```terminal
$ kubectl -n s21-sec-res get pods
NAME                       READY   STATUS    RESTARTS   AGE
hisobot-6cf74dd77d-zwmnq   1/1     Running   0          44s
$ kubectl label --dry-run=server --overwrite ns s21-sec-res pod-security.kubernetes.io/enforce=restricted
namespace/s21-sec-res labeled (server dry run)
```

### Ilova hali ham ishlayaptimi {#still-works}

Xavfsizlik sozlamasi ilovani buzmasligi kerak. Shu namespace dagi boshqa poddan (`mijoz`) Service orqali soʻrov yuboramiz:

```terminal
$ kubectl -n s21-sec-res exec mijoz -- wget -qO- -T 3 http://hisobot.s21-sec-res.svc.cluster.local/
hisobot-v1
```

Bu ilova faqat `/tmp` ga yozadi va 8080-portni tinglaydi; root boʻlmagan foydalanuvchi bilan ham ishlashda davom etdi. Oʻz ilovangizda buni albatta tekshiring: root huquqiga tayanadigan dastur bunday oʻzgarishdan keyin ishga tushmasligi mumkin.

## Koʻp uchraydigan xatolar {#mistakes}

**`runAsNonRoot: true` bor, `runAsUser` yoʻq, image esa root bilan ishlaydi.** Pod Security tekshiruvidan oʻtadi, lekin konteyner ishga tushmaydi:

```terminal
$ kubectl -n s21-sec-res get pods -l app=hisobot2
NAME                        READY   STATUS                       RESTARTS   AGE
hisobot2-548bf4c858-fcjwg   0/1     CreateContainerConfigError   0          8s
```

Pod hodisalarida sababi yozilgan: `Error: container has runAsNonRoot and image will run as root`. Yechim — `runAsUser` ga 0 dan boshqa son berish (yoki image ning oʻzi root boʻlmagan foydalanuvchi bilan qurilgan boʻlishi).

**Faqat bir qismini tuzatish.** Faqat `runAsNonRoot` qoʻshilsa, qolgan uchta buzilish joyida qoladi:

```terminal
Warning: hisobot-67cf5c4cc4-jzj44: allowPrivilegeEscalation != false, unrestricted capabilities, seccompProfile
```

**Eski podni unutish.** Yangilanishdan keyin eski pod bir muddat `Terminating` holatida turadi va shu vaqt ichida ogohlantirishda koʻrinaveradi. `kubectl get pods` da faqat yangi pod qolganini kuting.

**`capabilities` ni pod darajasiga yozish.** Bunday maydon u yerda yoʻq; uni har bir konteynerda yozing.

## Xulosa {#recap}

- `restricted` = baseline + aniq yozilishi shart boʻlgan maydonlar.
- Toʻrtta asosiy maydon: `runAsNonRoot: true`, `allowPrivilegeEscalation: false`, `capabilities.drop: ["ALL"]`, `seccompProfile.type: RuntimeDefault`.
- Birinchi va oxirgisini pod darajasida yozish mumkin; ikkinchi va uchinchisi faqat konteynerda.
- `kubectl label --dry-run=server … enforce=restricted` namespace ni oʻzgartirmasdan, qaysi pod nimaga mos emasligini aytadi.
- Tuzatgandan keyin rollout tugaganini va ilova javob berayotganini tekshiring.

::lab{id=sec-pss-restricted}
