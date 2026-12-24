---
kind: lesson
course: TOFU-101
module: 3
slug: modullar-va-xatolarni-topish
locale: uz
title: "Modullar va xatolarni topish"
summary: "Takrorlanadigan resurslarni mahalliy modulga yigʻish, uni for_each bilan bir necha marta chaqirish hamda buzilgan konfiguratsiyadagi xatolarni tofu init, tofu validate va kubectl yordamida bosqichma-bosqich topish."
duration: 30m
level: 3
goals:
  - "Modulni variables.tf, main.tf va outputs.tf fayllariga ajratib yozish"
  - "module bloki bilan modulni chaqirish, unga qiymat berish va natijasini (output) oʻqish"
  - "Bitta modulni for_each bilan bir nechta nusxada ishlatish"
  - "Xato qaysi bosqichda chiqqaniga qarab (init, validate, apply, ishlash vaqti) sababini topish"
sources:
  - {title: "OpenTofu: Modules (module blocks)", url: "https://opentofu.org/docs/language/modules/syntax/"}
  - {title: "OpenTofu: Standard Module Structure", url: "https://opentofu.org/docs/language/modules/develop/structure/"}
  - {title: "OpenTofu: The for_each Meta-Argument", url: "https://opentofu.org/docs/language/meta-arguments/for_each/"}
  - {title: "OpenTofu: Output Values", url: "https://opentofu.org/docs/language/values/outputs/"}
  - {title: "OpenTofu: Command init", url: "https://opentofu.org/docs/cli/commands/init/"}
  - {title: "OpenTofu: Command validate", url: "https://opentofu.org/docs/cli/commands/validate/"}
  - {title: "OpenTofu: Provider Requirements", url: "https://opentofu.org/docs/language/providers/requirements/"}
  - {title: "OpenTofu: Version Constraints", url: "https://opentofu.org/docs/language/expressions/version-constraints/"}
  - {title: "OpenTofu: CLI Configuration File (provider_installation)", url: "https://opentofu.org/docs/cli/config/config-file/"}
relatedLabs: [tofu-module, tofu-fix-broken]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: "hashicorp/random provider", version: "3.9.1"}, {tool: kubectl, version: "1.36.8"}]
---
## Avval nimani bilish kerak {#prerequisites}

Oʻzgaruvchilar va `for_each` (ikkinchi dars), Deployment bilan Service (toʻrtinchi dars). Misollarda `s21-tofu-mod` namespace i oldindan yaratilgan.

## Modul nima {#what-is-a-module}

Modul — birga ishlatiladigan resurslar toʻplami. Aslida siz doim modul ichida ishlagansiz: `tofu` ishga tushirilgan katalog root modul deb ataladi. Root modul boshqa katalogdagi modulni chaqirishi mumkin; chaqirilgan modul bola (child) modul boʻladi.

Modulning chegarasi uch narsadan iborat:

- **kirish** — `variable` bloklari (odatda `variables.tf` da);
- **resurslar** — `main.tf` da;
- **chiqish** — `output` bloklari (`outputs.tf` da).

Modul ichidagi resurslar yopiq: chaqiruvchi ularning atributlariga toʻgʻridan-toʻgʻri murojaat qila olmaydi, faqat `output` orqali.

## Amaliy misol: worker moduli {#example-module}

Har bir fon ishchisi uchun ServiceAccount va sozlamalar ConfigMap i kerak. Buni `~/tofu/modules/worker` moduliga yigʻamiz.

```hcl title="modules/worker/variables.tf"
variable "name" {
  type        = string
  description = "Ishchi nomi: ServiceAccount shu nom bilan, sozlamalar <name>-config ConfigMap'ida"
}

variable "namespace" {
  type = string
}

variable "schedule" {
  type    = string
  default = "hourly"
}
```

```hcl title="modules/worker/main.tf"
resource "kubernetes_service_account_v1" "worker" {
  metadata {
    name      = var.name
    namespace = var.namespace
  }
}

resource "kubernetes_config_map_v1" "config" {
  metadata {
    name      = "${var.name}-config"
    namespace = var.namespace
  }
  data = {
    schedule        = var.schedule
    service_account = kubernetes_service_account_v1.worker.metadata[0].name
  }
}
```

```hcl title="modules/worker/outputs.tf"
output "config_map" {
  value = kubernetes_config_map_v1.config.metadata[0].name
}
```

Modul ichida nomlar qotirib yozilmagan: hammasi `var.name` dan yasaladi. Aks holda modulni ikkinchi marta chaqirganda bir xil nomli obyektlar toʻqnashadi.

Root modul (`~/tofu/platform/main.tf`, `terraform` va `provider` bloklaridan keyin) modulni `module` bloki bilan chaqiradi. `source` majburiy; qolgan argumentlar modulning oʻzgaruvchilariga mos keladi:

```hcl title="platform/main.tf"
module "worker" {
  source   = "../modules/worker"
  for_each = toset(["mail", "report"])

  name      = each.key
  namespace = "s21-tofu-mod"
}

output "configs" {
  value = { for k, m in module.worker : k => m.config_map }
}
```

`module` bloki qoʻshilgan, olib tashlangan yoki oʻzgartirilgandan keyin `tofu init` ni qayta ishga tushirish kerak:

```terminal
$ tofu init -input=false

Initializing the backend...
Initializing modules...
- worker in ../modules/worker

Initializing provider plugins...
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Installing hashicorp/kubernetes v3.6.0...
…
$ tofu plan | grep -E "will be|Plan:"
  # module.worker["mail"].kubernetes_config_map_v1.config will be created
  # module.worker["mail"].kubernetes_service_account_v1.worker will be created
  # module.worker["report"].kubernetes_config_map_v1.config will be created
  # module.worker["report"].kubernetes_service_account_v1.worker will be created
Plan: 4 to add, 0 to change, 0 to destroy.
$ tofu apply -auto-approve
…
Apply complete! Resources: 4 added, 0 changed, 0 destroyed.

Outputs:

configs = {
  "mail" = "mail-config"
  "report" = "report-config"
}
$ kubectl -n s21-tofu-mod get configmap mail-config -o jsonpath="{.data}"
{"schedule":"hourly","service_account":"mail"}
```

Ikki qatorli roʻyxatdan toʻrtta obyekt chiqdi. Manzillar `module.worker["mail"].…` koʻrinishida: avval modul nusxasi, keyin uning ichidagi resurs.

`for_each` siz ham boʻladi: ikkita alohida blok (`module "mail" { … }`, `module "report" { … }`) yozib, har biriga `name` berish mumkin. Lekin bir usuldan ikkinchisiga oʻtganda manzillar oʻzgaradi. Sinov muhitida `module.mail` dan `module.worker["mail"]` ga oʻtilganda reja `4 to add, 4 to destroy` boʻldi va `apply` `serviceaccounts "mail" already exists` xatosi bilan toʻxtadi. Usulni boshidan tanlang.

## Xato qaysi bosqichda chiqadi {#stages}

Buzilgan konfiguratsiyada odatda bir nechta xato boʻladi va ular navbat bilan ochiladi: birinchisini tuzatmaguningizcha ikkinchisi koʻrinmaydi.

| Bosqich | Nimani tekshiradi | Asbob |
|---|---|---|
| 1. Oʻrnatish | provayder versiyalari, modullar | `tofu init` |
| 2. Konfiguratsiya | sintaksis, havolalar, argument nomlari va turlari | `tofu validate` |
| 3. Qoʻllash | API server obyektni qabul qiladimi | `tofu apply` |
| 4. Ishlash | ilova haqiqatan javob beradimi | `kubectl` |

### 1-bosqich: init {#stage-init}

`~/tofu/broken/main.tf` da `random` provayderi `version = "~> 3.5.0"` bilan soʻralgan:

```terminal
$ tofu init -input=false
…
- Finding hashicorp/random versions matching "~> 3.5.0"...
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Installing hashicorp/kubernetes v3.6.0...
- Installed hashicorp/kubernetes v3.6.0 (unauthenticated)
╷
│ Error: Failed to resolve provider packages
│ 
│ Could not resolve provider hashicorp/random: no available releases match
│ the given constraints ~> 3.5.0
╵
```

`~>` faqat eng oʻngdagi qismning oʻsishiga ruxsat beradi: `~> 3.5.0` 3.5.x versiyalarni qabul qiladi, 3.6 va undan yuqorisini emas. Lab ichida internet yoʻq, provayderlar faqat koʻzgudan olinadi, shuning uchun u yerda nima borligini koʻring:

```terminal
$ ls /usr/local/share/tofu/providers/registry.opentofu.org/hashicorp/random
3.9.1.json
index.json
terraform-provider-random_3.9.1_linux_amd64.zip
```

Cheklovni koʻzgudagi versiyaga mos qilib oʻzgartirgach (`"~> 3.9"` yoki aniq `"3.9.1"`), `tofu init` muvaffaqiyatli oʻtdi. `tofu providers` konfiguratsiya qaysi provayderlarni soʻrayotganini koʻrsatadi.

### 2-bosqich: validate {#stage-validate}

`tofu validate` konfiguratsiyaning sintaksisini va ichki izchilligini tekshiradi; klasterga murojaat qilmaydi, lekin `init` qilingan katalogni talab qiladi.

```terminal
$ tofu validate
╷
│ Error: Reference to undeclared resource
│ 
│   on main.tf line 24, in resource "kubernetes_config_map_v1" "notes":
│   24:     name      = "notes-${random_string.sufix.result}"
│ 
│ There is no managed resource "random_string" "sufix" definition in the root
│ module.
╵
```

Xabar fayl, qator va sababni aytadi: resurs `suffix` deb eʼlon qilingan, havolada `sufix` yozilgan. Modul chaqiruvidagi xatolar ham shu yerda chiqadi. Majburiy `namespace` argumenti tushirib qoldirilganda `Error: Missing required argument` («The argument "namespace" is required, but no definition was found.»), modulda yoʻq `colour` argumenti berilganda esa `Error: Unsupported argument` chiqdi.

### 3 va 4-bosqich: apply va ishlash {#stage-runtime}

`tofu apply` xatosiz oʻtishi ilova ishlayotganini bildirmaydi. Toʻrtinchi darsdagi misolni eslang: Service selektori pod yorliqlariga mos kelmagan, EndpointSlice boʻsh edi va soʻrov rad etilgan. Bunday xatoni faqat natijani tekshirib topasiz: poddan soʻrov yuboring, `kubectl get endpointslices`, `kubectl get pods --show-labels` va `kubectl describe` ga qarang, keyin sababni **konfiguratsiyada** tuzatib, qayta `apply` qiling.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Modul qoʻshilgach `tofu init` ni unutish.** `tofu plan` `Error: Module not installed` deydi.
- **Modul ichida nomni qotirib yozish.** Ikkinchi nusxa birinchisi bilan toʻqnashadi.
- **Modulni faqat bitta qiymat uchun chaqirish**, ikkinchisini esa qoʻlda yaratish.
- **Birinchi xatoni tuzatib, toʻxtash.** Har tuzatishdan keyin `init` → `validate` → `apply` → natijani tekshirish zanjirini oxirigacha oʻting.
- **Koʻzguda yoʻq versiyani soʻrash.** Lab ichida registrga chiqish yoʻq.

## Xulosa {#recap}

- Modul = oʻzgaruvchilar + resurslar + output lar; `module` blokida `source` va qiymatlar beriladi.
- `for_each` bilan bitta `module` bloki bir nechta nusxa yaratadi; manzil `module.NOM["kalit"]`.
- `module` bloki oʻzgarsa, `tofu init` qayta kerak.
- Xatolar bosqichma-bosqich ochiladi: `init` (versiyalar), `validate` (havolalar va argumentlar), `apply` (API), soʻng ishlash vaqti (`kubectl`).

::lab{id=tofu-module}

::lab{id=tofu-fix-broken}
