---
kind: lesson
course: TOFU-101
module: 2
slug: import-va-kubernetes-backend
locale: uz
title: "Holat (state): import va kubernetes backend"
summary: "Holat nima uchun kerak, qoʻlda yaratilgan obyektni tofu import buyrugʻi yoki import bloki bilan oʻchirmasdan boshqaruvga olish va holatni mahalliy fayldan klasterdagi Secret ga koʻchirish."
duration: 25m
level: 2
goals:
  - "Holat konfiguratsiyadagi resursni klasterdagi obyektga qanday bogʻlashini tushuntirish"
  - "Mavjud obyektni tofu import buyrugʻi va import bloki bilan holatga olish"
  - "Importdan keyin tofu plan nimani koʻrsatishini oʻqish"
  - "kubernetes backend ini sozlash va mahalliy holatni -migrate-state bilan koʻchirish"
sources:
  - {title: "OpenTofu: State", url: "https://opentofu.org/docs/language/state/"}
  - {title: "OpenTofu: Command import", url: "https://opentofu.org/docs/cli/commands/import/"}
  - {title: "OpenTofu: Import (import block)", url: "https://opentofu.org/docs/language/import/"}
  - {title: "OpenTofu: Backend Configuration", url: "https://opentofu.org/docs/language/settings/backends/configuration/"}
  - {title: "OpenTofu: Backend Type kubernetes", url: "https://opentofu.org/docs/language/settings/backends/kubernetes/"}
  - {title: "OpenTofu: Command init (-migrate-state, -reconfigure, -force-copy)", url: "https://opentofu.org/docs/cli/commands/init/"}
  - {title: "OpenTofu: Command state list", url: "https://opentofu.org/docs/cli/commands/state/list/"}
  - {title: "OpenTofu: Sensitive Data in State", url: "https://opentofu.org/docs/language/state/sensitive-data/"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1, Import (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_namespace_v1, Import (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/namespace_v1.md"}
  - {title: "Kubernetes: Server-Side Apply (field management)", url: "https://kubernetes.io/docs/reference/using-api/server-side-apply/"}
  - {title: "Kubernetes: Share a Cluster with Namespaces (deleting a namespace)", url: "https://kubernetes.io/docs/tasks/administer-cluster/namespaces/"}
relatedLabs: [tofu-import, tofu-kubernetes-backend]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## Avval nimani bilish kerak {#prerequisites}

Birinchi darsdagi `init`, `plan`, `apply` va `tofu state list`. Misollarda `s21-tofu-legacy` va `s21-tofu-state` namespace lari oldindan yaratilgan.

## Holat nima uchun kerak {#state}

Holat konfiguratsiyadagi har bir resursni klasterdagi aniq obyektga bogʻlaydi. Sukut boʻyicha u ishchi katalogdagi `terraform.tfstate` faylida turadi. Resurs holatda boʻlmasa, OpenTofu uni hali yaratilmagan deb hisoblaydi — klasterda shu nomli obyekt bor boʻlsa ham.

Buni koʻramiz. Kimdir ConfigMap ni qoʻlda yaratgan:

```terminal
$ kubectl -n s21-tofu-legacy create configmap flags --from-literal=beta=off
configmap/flags created
```

Biz esa uni `~/tofu/legacy/main.tf` da tasvirladik (`terraform` va `provider` bloklaridan keyin) va yana bitta kalit qoʻshmoqchimiz:

```hcl title="main.tf"
resource "kubernetes_config_map_v1" "flags" {
  metadata {
    name      = "flags"
    namespace = "s21-tofu-legacy"
  }
  data = {
    beta   = "off"
    search = "on"
  }
}
```

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.flags will be created
Plan: 1 to add, 0 to change, 0 to destroy.
$ tofu apply -auto-approve
…
kubernetes_config_map_v1.flags: Creating...
╷
│ Error: configmaps "flags" already exists
│ 
│   with kubernetes_config_map_v1.flags,
│   on main.tf line 12, in resource "kubernetes_config_map_v1" "flags":
│   12: resource "kubernetes_config_map_v1" "flags" {
│ 
╵
```

Obyektni oʻchirib, qayta yaratish yechim emas: namespace oʻchirilsa, undagi hamma narsa ham oʻchadi. Toʻgʻri yoʻl — import.

## tofu import buyrugʻi {#import-command}

Sintaksis: `tofu import MANZIL ID`. `MANZIL` — konfiguratsiyadagi resurs manzili, `ID` — obyektning provayder kutadigan identifikatori. ID koʻrinishi resurs turiga bogʻliq va provayder hujjatining «Import» boʻlimida yozilgan: `kubernetes_config_map_v1` uchun `namespace/nom`, `kubernetes_namespace_v1` uchun namespace nomining oʻzi.

```terminal
$ tofu import kubernetes_config_map_v1.flags s21-tofu-legacy/flags
kubernetes_config_map_v1.flags: Importing from ID "s21-tofu-legacy/flags"...
kubernetes_config_map_v1.flags: Import prepared!
  Prepared kubernetes_config_map_v1 for import
kubernetes_config_map_v1.flags: Refreshing state... [id=s21-tofu-legacy/flags]

Import successful!
…
$ tofu state list
kubernetes_config_map_v1.flags
```

Import faqat holatni oʻzgartiradi, klasterga tegmaydi. Endi reja «yaratish» emas, «joyida oʻzgartirish» ni koʻrsatadi:

```terminal
$ tofu plan
…
  # kubernetes_config_map_v1.flags will be updated in-place
  ~ resource "kubernetes_config_map_v1" "flags" {
      ~ data        = {
          + "search" = "on"
            # (1 unchanged element hidden)
        }
…
Plan: 0 to add, 1 to change, 0 to destroy.
…
$ tofu apply -auto-approve
…
Apply complete! Resources: 0 added, 1 changed, 0 destroyed.
```

Obyekt qayta yaratilmaganini uning `uid` qiymatidan bilish mumkin: sinov muhitida importdan oldin ham, `apply` dan keyin ham u `406ea596-8781-4817-b748-8e77919a1cc8` edi. `managedFields` esa har bir maydonni kim yozganini koʻrsatadi:

```terminal
$ kubectl -n s21-tofu-legacy get configmap flags -o jsonpath="{.metadata.managedFields[*].manager}"
kubectl-create HashiCorp
```

`beta` kaliti hamon `kubectl-create` niki, OpenTofu qoʻshgan `search` kaliti esa `HashiCorp` niki.

## import bloki {#import-block}

Ikkinchi yoʻl — importni konfiguratsiyaning oʻzida yozish. `to` — resurs manzili, `id` — obyekt identifikatori:

```hcl title="limits.tf"
import {
  to = kubernetes_config_map_v1.limits
  id = "s21-tofu-legacy/limits"
}

resource "kubernetes_config_map_v1" "limits" {
  metadata {
    name      = "limits"
    namespace = "s21-tofu-legacy"
  }
  data = {
    rps = "100"
  }
}
```

Bunda import odatdagi `plan` va `apply` ichida bajariladi, yaʼni nima boʻlishini oldindan koʻrasiz:

```terminal
$ tofu plan
…
  # kubernetes_config_map_v1.limits will be imported
  # (imported from "s21-tofu-legacy/limits")
…
Plan: 1 to import, 0 to add, 0 to change, 0 to destroy.
…
$ tofu apply -auto-approve
…
Apply complete! Resources: 1 imported, 0 added, 0 changed, 0 destroyed.
```

Import muvaffaqiyatli oʻtgach, `import` bloki hech narsa qilmaydi: uni olib tashlash ham, tarix uchun qoldirish ham mumkin.

## Holatni klasterda saqlash {#backend}

Mahalliy `terraform.tfstate` faqat sizning katalogingizda turadi. Backend holat qayerda saqlanishini belgilaydi; hech narsa yozilmasa, `local` backend ishlatiladi. `kubernetes` backend i holatni Kubernetes Secret ida saqlaydi va qulflash uchun Lease obyektidan foydalanadi. Secret nomi `tfstate-{workspace}-{secret_suffix}` koʻrinishida boʻladi.

```hcl title="backend.tf"
terraform {
  backend "kubernetes" {
    secret_suffix = "legacy"
    namespace     = "s21-tofu-state"
  }
}
```

> [!NOTE] Pod ichidan ulanish
> Backend klasterga provayderdan alohida ulanadi. Sinov muhitida u kubeconfig faylini `KUBE_CONFIG_PATH` muhit oʻzgaruvchisidan oldi. Pod ichida ishlaganda backend ning `in_cluster_config = true` argumenti kerak boʻladi: hujjatga koʻra u holda backend klasterga service account orqali ulanadi. [TEKSHIRISH] Lab terminali pod ichida ishlaydi; `in_cluster_config` bilan ulanish bu muhitda sinalmagan.

Backend oʻzgargach, `tofu init` ni qayta ishga tushirish kerak, aks holda:

```terminal
$ tofu plan
╷
│ Error: Backend initialization required, please run "tofu init"
│ 
│ Reason: Initial configuration of the requested backend "kubernetes"
…
```

`-migrate-state` mavjud holatni yangi backend ga koʻchiradi; `-force-copy` koʻchirish haqidagi savolga «yes» deb javob beradi (interaktiv terminalda usiz ham boʻladi — OpenTofu oʻzi soʻraydi):

```terminal
$ tofu init -input=false -migrate-state -force-copy

Initializing the backend...

Successfully configured the backend "kubernetes"! OpenTofu will automatically
use this backend unless the backend configuration changes.
…
$ kubectl -n s21-tofu-state get secrets,leases
NAME                            TYPE     DATA   AGE
secret/tfstate-default-legacy   Opaque   1      0s

NAME                                                    HOLDER   AGE
lease.coordination.k8s.io/lock-tfstate-default-legacy            0s
$ tofu state list
kubernetes_config_map_v1.flags
kubernetes_config_map_v1.limits
$ tofu plan | tail -n 3

No changes. Your infrastructure matches the configuration.
```

Holat koʻchdi: mahalliy `terraform.tfstate` boʻshab qoldi (0 bayt), eski nusxa `terraform.tfstate.backup` da. Secret ni OpenTofu ning oʻzi yozgan:

```terminal
$ kubectl -n s21-tofu-state get secret tfstate-default-legacy -o jsonpath="{.metadata.managedFields[*].manager} {.type}"
OpenTofu Opaque
```

> [!SECURITY] Holat Secret i
> Holatda resurslarning barcha atributlari, jumladan maxfiy qiymatlar ham bor. Holat Secret i turgan namespace da Secret larni oʻqiy oladigan har kim uni ham oʻqiy oladi. Bu backend Kubernetes Secret ining 1MB lik chegarasi bilan cheklangan.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Import oʻrniga oʻchirib qayta yaratish.** Obyekt bilan birga unga bogʻliq narsalar ham yoʻqoladi.
- **Notoʻgʻri ID.** Namespace li resurslarda `namespace/nom`, namespace ning oʻzida faqat nom.
- **Resurs blokisiz import.** Avval `resource` blokini yozing, keyin import qiling.
- **Bir obyektni ikki marta import qilish.** Takroriy `tofu import` sinov muhitida `Error: Resource already managed by OpenTofu` bilan toʻxtadi; bir obyektni ikki xil manzilga import qilmang.
- **Yorliqni `kubectl label` bilan qoʻshish.** Qiymat paydo boʻladi, lekin uni OpenTofu yozmagan boʻladi.
- **Backend blokidan keyin `tofu init` ni unutish** yoki holatni koʻchirmasdan `-reconfigure` ishlatish: u mavjud holatni koʻchirmaydi.

## Xulosa {#recap}

- Holat resursni obyektga bogʻlaydi; holatda yoʻq obyektni OpenTofu yaratmoqchi boʻladi.
- `tofu import MANZIL ID` yoki `import { to, id }` mavjud obyektni oʻchirmasdan holatga oladi.
- Importdan keyin `tofu plan` farqni «update in-place» sifatida koʻrsatadi.
- `backend "kubernetes"` holatni `tfstate-{workspace}-{secret_suffix}` Secret ida saqlaydi; koʻchirish uchun `tofu init -migrate-state`.

::lab{id=tofu-import}

::lab{id=tofu-kubernetes-backend}
