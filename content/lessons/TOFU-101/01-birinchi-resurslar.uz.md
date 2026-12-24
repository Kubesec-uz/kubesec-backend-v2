---
kind: lesson
course: TOFU-101
module: 1
slug: birinchi-resurslar
locale: uz
title: "Birinchi resurslar: init, plan, apply"
summary: "OpenTofu konfiguratsiyasi nimadan iborat, tofu init, plan va apply nima qiladi, klasterdagi mavjud obyektni data manbasi bilan qanday oʻqiladi va resursni kim yaratganini qayerdan koʻrish mumkin."
duration: 20m
level: 1
goals:
  - "terraform, provider, resource va data bloklarining vazifasini tushuntirish"
  - "tofu init, tofu plan va tofu apply buyruqlarini toʻgʻri tartibda ishlatish"
  - "Bir resursning qiymatini boshqa resursda va data manbasida ishlatish"
  - "Holat (state) roʻyxatini va obyektning managedFields yozuvini oʻqish"
sources:
  - {title: "OpenTofu: Command init", url: "https://opentofu.org/docs/cli/commands/init/"}
  - {title: "OpenTofu: Command plan", url: "https://opentofu.org/docs/cli/commands/plan/"}
  - {title: "OpenTofu: Command apply", url: "https://opentofu.org/docs/cli/commands/apply/"}
  - {title: "OpenTofu: Command destroy", url: "https://opentofu.org/docs/cli/commands/destroy/"}
  - {title: "OpenTofu: Provider Requirements", url: "https://opentofu.org/docs/language/providers/requirements/"}
  - {title: "OpenTofu: Data Sources", url: "https://opentofu.org/docs/language/data-sources/"}
  - {title: "OpenTofu: Resource Behavior (dependencies)", url: "https://opentofu.org/docs/language/resources/behavior/"}
  - {title: "OpenTofu: State", url: "https://opentofu.org/docs/language/state/"}
  - {title: "OpenTofu: CLI Configuration File (provider_installation)", url: "https://opentofu.org/docs/cli/config/config-file/"}
  - {title: "hashicorp/kubernetes 3.6.0 provider: overview (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/index.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
  - {title: "Kubernetes: Server-Side Apply (field management)", url: "https://kubernetes.io/docs/reference/using-api/server-side-apply/"}
relatedLabs: [tofu-first-apply]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## Avval nimani bilish kerak {#prerequisites}

`kubectl get` va `kubectl create` buyruqlarini, namespace va ConfigMap nima ekanini bilsangiz yetarli. OpenTofu bilan oldin ishlamagan boʻlishingiz mumkin.

## OpenTofu nima qiladi {#what-it-does}

OpenTofu bilan siz kerakli natijani fayllarda tasvirlaysiz, OpenTofu esa uni klasterdagi haqiqiy holat bilan solishtirib, farqni bartaraf etadi. Ish uch qadamdan iborat:

1. `tofu init` ishchi katalogni tayyorlaydi: kerakli provayder plaginlarini topib oʻrnatadi. Bu buyruqni bir necha marta ishga tushirish xavfsiz.
2. `tofu plan` mavjud obyektlarning joriy holatini oʻqiydi, konfiguratsiya bilan solishtiradi va oʻzgarishlar roʻyxatini taklif qiladi. Oʻzi hech narsani oʻzgartirmaydi.
3. `tofu apply` rejani tuzadi, tasdiq soʻraydi va oʻzgarishlarni bajaradi.

OpenTofu qaysi obyektni oʻzi yaratganini holat (state) faylida eslab qoladi. Sukut boʻyicha bu ishchi katalogdagi `terraform.tfstate` fayli.

## Konfiguratsiya bloklari {#blocks}

`.tf` fayllari bloklardan tuziladi:

| Blok | Vazifasi |
|---|---|
| `terraform { required_providers { … } }` | Qaysi provayder, qayerdan (`source`) va qaysi versiyada kerakligi |
| `provider "kubernetes" {}` | Provayderning sozlamasi (klasterga qanday ulanish) |
| `resource "TUR" "NOM" { … }` | OpenTofu yaratadigan va boshqaradigan obyekt |
| `data "TUR" "NOM" { … }` | Mavjud obyektni faqat oʻqish |

`source = "hashicorp/kubernetes"` yozuvida host koʻrsatilmagan, shuning uchun u `registry.opentofu.org` deb olinadi.

> [!NOTE] Lab ichida provayder qanday ulanadi
> Kubernetes provayderi klaster ichida ishlayotganini `KUBERNETES_SERVICE_HOST` va `KUBERNETES_SERVICE_PORT` muhit oʻzgaruvchilaridan aniqlaydi va bunda provider blokiga hech narsa yozish shart emas. Lab terminali pod ichida ishlaydi, shu sababli u yerda `provider "kubernetes" {}` yetarli boʻlishi kerak. [TEKSHIRISH] Bu darsdagi buyruqlar pod ichida emas, kubeconfig fayli bilan ulangan sinov muhitida bajarilgan.

## Amaliy misol: namespace yaratish {#example-namespace}

`~/tofu/demo` katalogida `main.tf` faylini yarating:

```hcl title="main.tf"
terraform {
  required_providers {
    kubernetes = {
      source  = "hashicorp/kubernetes"
      version = "3.6.0"
    }
  }
}

provider "kubernetes" {}

resource "kubernetes_namespace_v1" "demo" {
  metadata {
    name = "s21-tofu-demo"
  }
}
```

Avval `tofu init`:

```terminal
$ tofu init

Initializing the backend...

Initializing provider plugins...
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Installing hashicorp/kubernetes v3.6.0...
- Installed hashicorp/kubernetes v3.6.0 (unauthenticated)

OpenTofu has created a lock file .terraform.lock.hcl to record the provider
selections it made above. Include this file in your version control repository
so that OpenTofu can guarantee to make the same selections by default when
you run "tofu init" in the future.
…
OpenTofu has been successfully initialized!
…
```

Lab muhitida internet yoʻq: provayderlar tasvir ichidagi koʻzgudan (`/usr/local/share/tofu/providers`) oʻrnatiladi. Shu sababli sinov muhitida `(unauthenticated)` yozuvi va lock fayli haqidagi `Warning: Incomplete lock file information for providers` ogohlantirishi chiqdi. Ikkalasi ham xato emas, init muvaffaqiyatli tugaydi.

Endi reja:

```terminal
$ tofu plan

OpenTofu used the selected providers to generate the following execution
plan. Resource actions are indicated with the following symbols:
  + create

OpenTofu will perform the following actions:

  # kubernetes_namespace_v1.demo will be created
  + resource "kubernetes_namespace_v1" "demo" {
      + id                               = (known after apply)
      + wait_for_default_service_account = false

      + metadata {
          + generation       = (known after apply)
          + name             = "s21-tofu-demo"
          + resource_version = (known after apply)
          + uid              = (known after apply)
        }
    }

Plan: 1 to add, 0 to change, 0 to destroy.
…
```

`+` belgisi yangi obyektni bildiradi, `(known after apply)` esa qiymat faqat yaratilgandan keyin maʼlum boʻlishini. `tofu apply` shu rejani yana koʻrsatadi va `Enter a value:` deb soʻraydi: faqat `yes` javobi qabul qilinadi. `-auto-approve` bayrogʻi bilan tasdiq soʻralmaydi.

```terminal
$ tofu apply -auto-approve
…
kubernetes_namespace_v1.demo: Creating...
kubernetes_namespace_v1.demo: Creation complete after 0s [id=s21-tofu-demo]

Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ tofu plan
kubernetes_namespace_v1.demo: Refreshing state... [id=s21-tofu-demo]

No changes. Your infrastructure matches the configuration.
```

Ikkinchi `tofu plan` hech narsa taklif qilmaydi: klaster konfiguratsiyaga mos.

## Mavjud obyektni oʻqish: data manbasi {#data-source}

Faraz qilaylik, klasterda `s21-tofu-src` namespace ida `release` nomli ConfigMap bor va uning `version` kalitida `2.4.1` yozilgan. Shu qiymatni oʻzimiz yaratadigan ConfigMap ga koʻchiramiz. `main.tf` oxiriga qoʻshing:

```hcl title="main.tf"
data "kubernetes_config_map_v1" "release" {
  metadata {
    name      = "release"
    namespace = "s21-tofu-src"
  }
}

resource "kubernetes_config_map_v1" "info" {
  metadata {
    name      = "info"
    namespace = kubernetes_namespace_v1.demo.metadata[0].name
  }
  data = {
    owner   = "platform"
    version = data.kubernetes_config_map_v1.release.data.version
  }
}
```

Ikki xil havola bor. `kubernetes_namespace_v1.demo.metadata[0].name` boshqa resursning qiymatini oladi, shu bilan OpenTofu avval namespace, keyin ConfigMap yaratilishi kerakligini biladi. `data.kubernetes_config_map_v1.release.data.version` esa klasterdan oʻqilgan qiymat: data bloki obyektni faqat oʻqiydi, uni oʻzgartirmaydi.

```terminal
$ tofu apply -auto-approve
data.kubernetes_config_map_v1.release: Reading...
kubernetes_namespace_v1.demo: Refreshing state... [id=s21-tofu-demo]
data.kubernetes_config_map_v1.release: Read complete after 0s [id=s21-tofu-src/release]
…
  # kubernetes_config_map_v1.info will be created
  + resource "kubernetes_config_map_v1" "info" {
      + data = {
          + "owner"   = "platform"
          + "version" = "2.4.1"
        }
…
Plan: 1 to add, 0 to change, 0 to destroy.
kubernetes_config_map_v1.info: Creating...
kubernetes_config_map_v1.info: Creation complete after 0s [id=s21-tofu-demo/info]

Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-demo get configmap info -o jsonpath="{.data}"
{"owner":"platform","version":"2.4.1"}
$ tofu state list
data.kubernetes_config_map_v1.release
kubernetes_config_map_v1.info
kubernetes_namespace_v1.demo
```

## Obyektni kim yozgan {#managed-fields}

Kubernetes API serveri har bir obyektning `metadata.managedFields` qismida qaysi maydonni qaysi mijoz (manager) oʻrnatganini yozib boradi. Sinov muhitida OpenTofu yaratgan ConfigMap shunday koʻrindi:

```terminal
$ kubectl -n s21-tofu-demo get configmap info -o jsonpath="{.metadata.managedFields[*].manager}"
HashiCorp
```

`kubectl create` bilan yaratilgan obyektda bu yerda `kubectl-create` turadi. Lablarning tekshiruvi obyekt mavjudligidan tashqari uni OpenTofu yozganiga ham qaraydi, shuning uchun xuddi shu obyektni `kubectl` bilan yaratish topshiriqni yechmaydi. [TEKSHIRISH] Tekshiruv natijasini bu muhitda koʻrib boʻlmaydi; lab tavsifi shunday yozilgan.

## Tozalash {#destroy}

`tofu destroy` shu konfiguratsiya boshqarayotgan barcha obyektlarni oʻchiradi (bu `tofu apply -destroy` ning qisqa nomi):

```terminal
$ tofu destroy -auto-approve
…
Plan: 0 to add, 0 to change, 2 to destroy.
kubernetes_config_map_v1.info: Destroying... [id=s21-tofu-demo/info]
kubernetes_config_map_v1.info: Destruction complete after 0s
kubernetes_namespace_v1.demo: Destroying... [id=s21-tofu-demo]
kubernetes_namespace_v1.demo: Destruction complete after 6s

Destroy complete! Resources: 2 destroyed.
```

Data manbasi orqali oʻqilgan `release` ConfigMap i oʻchirilmaydi: uni OpenTofu boshqarmaydi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **`tofu init` siz `tofu plan`.** Sinov muhitida `Error: Inconsistent dependency lock file` xatosi chiqdi va xabarning oʻzi `tofu init` ni ishga tushirishni aytdi.
- **Obyektni `kubectl` bilan yaratish.** U holatga tushmaydi va `managedFields` da OpenTofu koʻrinmaydi.
- **Namespace nomini ikki joyda qoʻlda yozish.** Resursga havola (`kubernetes_namespace_v1.demo.metadata[0].name`) tartibni ham, nomning bir xilligini ham kafolatlaydi.
- **`terraform.tfstate` faylini oʻchirish yoki qoʻlda tahrirlash.** Holatsiz OpenTofu oʻzi yaratgan obyektlarni tanimaydi.

## Xulosa {#recap}

- `init` provayderlarni oʻrnatadi, `plan` farqni koʻrsatadi, `apply` uni bajaradi, `destroy` oʻchiradi.
- `resource` obyektni boshqaradi, `data` faqat oʻqiydi.
- Resurslar orasidagi havolalar yaratish tartibini belgilaydi.
- Holat (`tofu state list`) OpenTofu nimani boshqarayotganini, `managedFields` esa maydonni kim yozganini koʻrsatadi.

::lab{id=tofu-first-apply}
