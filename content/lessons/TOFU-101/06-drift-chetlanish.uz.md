---
kind: lesson
course: TOFU-101
module: 3
slug: drift-chetlanish
locale: uz
title: "Konfiguratsiyadan chetlanish (drift)"
summary: "Kimdir OpenTofu boshqarayotgan obyektni kubectl bilan oʻzgartirsa nima boʻladi: tofu plan bilan chetlanishni topish, -refresh-only nima qilishini bilish, saqlangan reja va -replace bilan klasterni konfiguratsiyaga qaytarish."
duration: 25m
level: 3
goals:
  - "tofu plan chiqishidan chetlanishni (joriy qiymat -> rejadagi qiymat) oʻqish"
  - "Oddiy reja bilan -refresh-only rejasi orasidagi farqni tushuntirish"
  - "Rejani -out bilan saqlab, aynan shu rejani qoʻllash"
  - "managedFields orqali maydonni OpenTofu qaytarganini tekshirish va -replace qachon kerakligini aytish"
sources:
  - {title: "OpenTofu: Command plan (planning modes, -refresh-only, -replace, -out, -detailed-exitcode)", url: "https://opentofu.org/docs/cli/commands/plan/"}
  - {title: "OpenTofu: Command apply (saved plan)", url: "https://opentofu.org/docs/cli/commands/apply/"}
  - {title: "OpenTofu: State", url: "https://opentofu.org/docs/language/state/"}
  - {title: "OpenTofu: Resource Behavior", url: "https://opentofu.org/docs/language/resources/behavior/"}
  - {title: "Kubernetes: Server-Side Apply (field management)", url: "https://kubernetes.io/docs/reference/using-api/server-side-apply/"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_deployment_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/deployment_v1.md"}
relatedLabs: [tofu-drift]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}, {tool: jq, version: "1.8.2"}]
---
## Avval nimani bilish kerak {#prerequisites}

Holat (state) va `managedFields` (birinchi va beshinchi darslar), `kubectl scale` va `kubectl patch`. Misolda `s21-tofu-drift` namespace i oldindan yaratilgan.

## Chetlanish nima {#what-is-drift}

Konfiguratsiya bir narsani aytadi, klasterda esa boshqa narsa turibdi — shu chetlanish (drift). Odatda u kimdir obyektni OpenTofu ni chetlab, `kubectl` bilan oʻzgartirganda paydo boʻladi. OpenTofu buni oʻzi sezmaydi: u faqat buyruq ishga tushirilganda klasterga qaraydi. `tofu plan` avval mavjud obyektlarning joriy holatini oʻqiydi, keyin uni konfiguratsiya bilan solishtiradi.

## Boshlangʻich holat {#baseline}

`~/tofu/cache/main.tf` da ConfigMap va Deployment bor (`terraform` va `provider` bloklari odatdagidek):

```hcl title="main.tf"
resource "kubernetes_config_map_v1" "cache" {
  metadata {
    name      = "cache-config"
    namespace = "s21-tofu-drift"
  }
  data = {
    ttl_seconds = "60"
  }
}

resource "kubernetes_deployment_v1" "cache" {
  metadata {
    name      = "cache"
    namespace = "s21-tofu-drift"
  }
  spec {
    replicas = 1
    selector {
      match_labels = { app = "cache" }
    }
    template {
      metadata {
        labels = { app = "cache" }
      }
      spec {
        termination_grace_period_seconds = 1
        container {
          name    = "cache"
          image   = "{registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5"
          command = ["sleep", "86400"]
        }
      }
    }
  }
}
```

`{registry}` — lab ichki koʻzgusining manzili; sinov muhitida tasvir `docker.io` dan olingan. Qoʻllangandan keyin reja boʻsh:

```terminal
$ tofu apply -auto-approve | tail -n 2
Apply complete! Resources: 2 added, 0 changed, 0 destroyed.
$ tofu plan | tail -n 2
No changes. Your infrastructure matches the configuration.
```

## Hamkasb qoʻlda oʻzgartirdi {#drift-happens}

```terminal
$ kubectl -n s21-tofu-drift scale deployment cache --replicas=3
deployment.apps/cache scaled
$ kubectl -n s21-tofu-drift patch configmap cache-config --type merge -p '{"data":{"ttl_seconds":"5"}}'
configmap/cache-config patched
```

Endi maydonlarning egasi oʻzgardi. `spec.replicas` ni kim yozganini koʻramiz:

```terminal
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"kubectl","operation":"Update","subresource":"scale","replicas":true}
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":false}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
```

Maydon qiymati oʻzgarganda egalik oʻzgartirgan mijozga oʻtadi: `replicas` endi `kubectl` niki. Holat fayli esa hali eski qiymatni eslaydi (`tofu state show kubernetes_deployment_v1.cache | grep replicas` → `replicas = "1"`).

## Chetlanishni topish {#detect}

```terminal
$ tofu plan
kubernetes_config_map_v1.cache: Refreshing state... [id=s21-tofu-drift/cache-config]
kubernetes_deployment_v1.cache: Refreshing state... [id=s21-tofu-drift/cache]

OpenTofu used the selected providers to generate the following execution
plan. Resource actions are indicated with the following symbols:
  ~ update in-place (current -> planned)

OpenTofu will perform the following actions:

  # kubernetes_config_map_v1.cache will be updated in-place
  ~ resource "kubernetes_config_map_v1" "cache" {
      ~ data        = {
          ~ "ttl_seconds" = "5" -> "60"
        }
…
  # kubernetes_deployment_v1.cache will be updated in-place
  ~ resource "kubernetes_deployment_v1" "cache" {
…
      ~ spec {
          ~ replicas                  = "3" -> "1"
…
Plan: 0 to add, 2 to change, 0 to destroy.
…
```

Oʻqing: chapda klasterdagi joriy qiymat, oʻngda konfiguratsiyadagi qiymat. Konfiguratsiya oʻzgarmagan, demak bu farq — chetlanish. Skriptda foydali bayroq: `-detailed-exitcode`. Chetlanishdan oldin `tofu plan -detailed-exitcode` 0 kodi bilan tugadi, keyin esa 2 bilan (0 — oʻzgarish yoʻq, 1 — xato, 2 — oʻzgarishlar bor).

## -refresh-only: klasterni emas, holatni oʻzgartiradi {#refresh-only}

`-refresh-only` rejimi boshqa savolga javob beradi: «OpenTofu dan tashqarida nima oʻzgargan?»

```terminal
$ tofu plan -refresh-only
…
Note: Objects have changed outside of OpenTofu

OpenTofu detected the following changes made outside of OpenTofu since the
last "tofu apply" which may have affected this plan:

  # kubernetes_config_map_v1.cache has changed
  ~ resource "kubernetes_config_map_v1" "cache" {
…
          ~ "ttl_seconds" = "60" -> "5"
…
          ~ replicas                  = "1" -> "3"
…
This is a refresh-only plan, so OpenTofu will not take any actions to undo
these. If you were expecting these changes then you can apply this plan to
record the updated values in the OpenTofu state without changing any remote
objects.
```

Yoʻnalish teskari: `"60" -> "5"`. Bunday rejani qoʻllash (`tofu apply -refresh-only`) faqat holat faylini yangilaydi. Sinov muhitida shundan keyin holatda `replicas = "3"` boʻldi, klasterda ham 3 ta nusxa qoldi, oddiy `tofu plan` esa hamon `"3" -> "1"` ni taklif qildi. Yaʼni `-refresh-only` chetlanishni **tuzatmaydi**, faqat qayd etadi.

## Tuzatish: saqlangan reja {#fix}

Klasterni konfiguratsiyaga qaytarish uchun oddiy `tofu apply` yetarli. Ehtiyotkor yoʻl — rejani faylga saqlab, koʻrib chiqib, aynan oʻshani qoʻllash:

```terminal
$ tofu plan -out=fix.plan
…
Plan: 0 to add, 2 to change, 0 to destroy.

─────────────────────────────────────────────────────────────────────────────

Saved the plan to: fix.plan

To perform exactly these actions, run the following command to apply:
    tofu apply "fix.plan"
$ tofu apply fix.plan
kubernetes_config_map_v1.cache: Modifying... [id=s21-tofu-drift/cache-config]
kubernetes_config_map_v1.cache: Modifications complete after 0s [id=s21-tofu-drift/cache-config]
kubernetes_deployment_v1.cache: Modifying... [id=s21-tofu-drift/cache]
kubernetes_deployment_v1.cache: Modifications complete after 1s [id=s21-tofu-drift/cache]

Apply complete! Resources: 0 added, 2 changed, 0 destroyed.
```

Saqlangan reja tasdiq soʻramasdan qoʻllanadi. Natijani va egalikni tekshiramiz:

```terminal
$ kubectl -n s21-tofu-drift get deployment cache -o jsonpath="{.spec.replicas} {.status.readyReplicas}"
1 1
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":true}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
```

`replicas` yana `HashiCorp` niki, `kubectl` yozuvi yoʻqoldi.

## kubectl bilan «tuzatish» nega yetmaydi {#why-not-kubectl}

Qiymatni `kubectl scale` bilan qaytarsangiz, klaster konfiguratsiyaga mos keladi va `tofu plan` `No changes` deydi. Lekin maydonning egasi `kubectl` boʻlib qoladi. Sinov muhitida (yana 3 ga oʻzgartirilgan Deployment bilan):

```terminal
$ kubectl -n s21-tofu-drift scale deployment cache --replicas=1
deployment.apps/cache scaled
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"kubectl","operation":"Update","subresource":"scale","replicas":true}
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":false}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
$ tofu plan | tail -n 2
No changes. Your infrastructure matches the configuration.
```

Bu holatda OpenTofu oʻzgartiradigan narsa topmaydi. Obyektni OpenTofu qoʻli bilan qaytadan yaratish uchun `-replace` bor:

```terminal
$ tofu plan -replace=kubernetes_deployment_v1.cache | grep -E "will be|Plan:"
  # kubernetes_deployment_v1.cache will be replaced, as requested
Plan: 1 to add, 0 to change, 1 to destroy.
$ tofu apply -auto-approve -replace=kubernetes_deployment_v1.cache
…
Apply complete! Resources: 1 added, 0 changed, 1 destroyed.
```

Shundan keyin `replicas` maydoni yana `HashiCorp` niki boʻldi.

> [!WARNING] -replace obyektni oʻchiradi
> Deployment oʻchirilib, yangidan yaratiladi (sinov muhitida `uid` oʻzgardi), yaʼni podlar ham qayta ishga tushadi. Oddiy `tofu apply` esa obyektni joyida oʻzgartiradi.

Lab tekshiruvi qiymatlardan tashqari ularni OpenTofu qaytarganiga ham qaraydi. [TEKSHIRISH] Tekshiruv natijasini bu muhitda koʻrib boʻlmaydi; lab tavsifiga koʻra maydon egasi `managedFields` dan olinadi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Chetlanishni `kubectl` bilan qaytarish.** Qiymat toʻgʻri, egasi notoʻgʻri.
- **`tofu apply -refresh-only` ni tuzatish deb oʻylash.** U chetlanishni holatga yozib qoʻyadi, klaster oʻzgarmaydi.
- **Konfiguratsiyani klasterga moslab oʻzgartirish.** Vazifa klasterni konfiguratsiyaga qaytarish boʻlsa, `.tf` fayllarga tegmang.
- **Eskirgan rejani qoʻllash.** Holat oʻzgargandan keyin eski `fix.plan` ni qayta qoʻllaganimizda `Error: Saved plan is stale` chiqdi. Yangi reja tuzing.

## Xulosa {#recap}

- `tofu plan` har safar klasterni oʻqiydi va chetlanishni `joriy -> rejadagi` koʻrinishida koʻrsatadi.
- `-refresh-only` holatni klasterga moslaydi; oddiy `apply` klasterni konfiguratsiyaga moslaydi.
- `-out` bilan saqlangan reja aynan koʻrilgan oʻzgarishlarni bajaradi.
- `-replace=MANZIL` obyektni majburan qayta yaratadi.
- Maydonni kim yozganini `managedFields` koʻrsatadi.

::lab{id=tofu-drift}
