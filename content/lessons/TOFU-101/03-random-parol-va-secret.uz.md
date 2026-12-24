---
kind: lesson
course: TOFU-101
module: 1
slug: random-parol-va-secret
locale: uz
title: "Tasodifiy qiymat va Secret"
summary: "Ikkinchi provayderni ulash, random_password va random_string bilan tasodifiy qiymat yaratish, uni Kubernetes Secret iga yozish va maxfiy qiymat holat (state) faylida qanday saqlanishini bilish."
duration: 20m
level: 1
goals:
  - "required_providers ga ikkinchi provayderni qoʻshish va uni oʻrnatish"
  - "random_password argumentlari bilan qiymat uzunligi va belgilar toʻplamini boshqarish"
  - "Yaratilgan qiymatni kubernetes_secret_v1 orqali Secret ga yozish va tekshirish"
  - "Maxfiy (sensitive) qiymat rejada, output da va holat faylida qanday koʻrinishini tushuntirish"
sources:
  - {title: "hashicorp/random 3.9.1: random_password (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/random/v3.9.1/resources/password.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_secret_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/secret_v1.md"}
  - {title: "OpenTofu: Provider Requirements", url: "https://opentofu.org/docs/language/providers/requirements/"}
  - {title: "OpenTofu: Sensitive Data in State", url: "https://opentofu.org/docs/language/state/sensitive-data/"}
  - {title: "OpenTofu: Output Values (sensitive)", url: "https://opentofu.org/docs/language/values/outputs/"}
  - {title: "OpenTofu: Command init", url: "https://opentofu.org/docs/cli/commands/init/"}
relatedLabs: [tofu-random-secret]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: "hashicorp/random provider", version: "3.9.1"}, {tool: kubectl, version: "1.36.8"}]
---
## Avval nimani bilish kerak {#prerequisites}

`tofu init`, `plan`, `apply` va resurslar orasidagi havolalar (birinchi dars). Kubernetes Secret i nima ekanini va uning qiymatlari API da base64 koʻrinishida qaytishini bilish foydali. Misolda `s21-tofu-secret` namespace i oldindan yaratilgan.

## Parolni nega OpenTofu yaratadi {#why}

Parolni qoʻlda oʻylab topib, faylga yozib qoʻysangiz, u koʻpincha kod bilan birga omborga tushadi. `random` provayderi qiymatni oʻzi yaratadi, holatda saqlaydi va keyingi `apply` larda oʻzgartirmaydi. Bu provayder klasterda hech narsa yaratmaydi: qiymat faqat holatda paydo boʻladi.

Unda ikkita oʻxshash resurs bor:

| Resurs | Natija (`result`) |
|---|---|
| `random_string` | oddiy qiymat, konsolda koʻrinadi |
| `random_password` | maxfiy (sensitive) deb belgilanadi, konsol chiqishida koʻrsatilmaydi |

Ikkalasining asosiy argumentlari bir xil:

| Argument | Maʼnosi | Sukut qiymati |
|---|---|---|
| `length` | uzunlik (majburiy) | — |
| `upper` | katta harflar | `true` |
| `lower` | kichik harflar | `true` |
| `numeric` | raqamlar | `true` |
| `special` | maxsus belgilar (`!@#$%&*()-_=+[]{}<>:?`) | `true` |
| `override_special` | maxsus belgilarning oʻz roʻyxatingiz | — |
| `min_upper`, `min_lower`, `min_numeric`, `min_special` | har bir turdan eng kam soni | `0` |

Demak, hech narsa yozmasangiz, parolda maxsus belgilar ham boʻladi. Qiymat faqat harf va raqamdan iborat boʻlishi kerak boʻlsa, mos argumentni oʻchirish kerak.

## Amaliy misol: API tokeni {#example}

Vazifa: 12 belgili, faqat kichik harf va raqamlardan iborat token yaratib, uni `api-token` Secret ining `token` kalitiga yozish. `~/tofu/token/main.tf`:

```hcl title="main.tf"
terraform {
  required_providers {
    kubernetes = {
      source  = "hashicorp/kubernetes"
      version = "3.6.0"
    }
    random = {
      source  = "hashicorp/random"
      version = "3.9.1"
    }
  }
}

provider "kubernetes" {}

resource "random_password" "api" {
  length  = 12
  upper   = false
  special = false
}

resource "kubernetes_secret_v1" "api" {
  metadata {
    name      = "api-token"
    namespace = "s21-tofu-secret"
  }
  data = {
    token = random_password.api.result
  }
}
```

`random` provayderi uchun `provider` bloki yozilmagan: unga sozlama kerak emas. Lekin u `required_providers` da turishi va `tofu init` bilan oʻrnatilishi kerak:

```terminal
$ tofu init -input=false
…
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Finding hashicorp/random versions matching "3.9.1"...
- Installing hashicorp/kubernetes v3.6.0...
- Installing hashicorp/random v3.9.1...
- Installed hashicorp/random v3.9.1 (unauthenticated)
- Installed hashicorp/kubernetes v3.6.0 (unauthenticated)
…
OpenTofu has been successfully initialized!
```

Rejada maxfiy qiymatlar yashirilgan:

```terminal
$ tofu plan
…
  # kubernetes_secret_v1.api will be created
  + resource "kubernetes_secret_v1" "api" {
      + binary_data_wo                 = (write-only attribute)
      + data                           = (sensitive value)
…
  # random_password.api will be created
  + resource "random_password" "api" {
      + bcrypt_hash = (sensitive value)
      + id          = (known after apply)
      + length      = 12
      + lower       = true
…
      + result      = (sensitive value)
      + special     = false
      + upper       = false
    }

Plan: 2 to add, 0 to change, 0 to destroy.
```

Qoʻllaymiz va natijani klasterdan tekshiramiz:

```terminal
$ tofu apply -auto-approve
…
random_password.api: Creation complete after 0s [id=none]
kubernetes_secret_v1.api: Creating...
kubernetes_secret_v1.api: Creation complete after 0s [id=s21-tofu-secret/api-token]

Apply complete! Resources: 2 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-secret get secret api-token
NAME        TYPE     DATA   AGE
api-token   Opaque   1      0s
$ kubectl -n s21-tofu-secret get secret api-token -o jsonpath="{.data.token}"
Z25nMWp2N2d2dXAw
$ kubectl -n s21-tofu-secret get secret api-token -o jsonpath="{.data.token}" | base64 -d
gng1jv7gvup0
$ kubectl -n s21-tofu-secret get secret api-token -o jsonpath="{.data.token}" | base64 -d | wc -c
12
```

Eʼtibor bering: `data` ga oddiy matn (`random_password.api.result`) berildi, API esa uning base64 koʻrinishini qaytardi. `kubernetes_secret_v1` ning `data` maydoniga qiymatni oʻzingiz base64 ga oʻgirib bermang, aks holda Secret da ikki marta kodlangan qiymat qoladi. Sizda token boshqa boʻladi: u tasodifiy.

Qayta `tofu plan` hech narsa taklif qilmaydi — qiymat holatda saqlangan va qayta yaratilmaydi:

```terminal
$ tofu plan | tail -n 3

No changes. Your infrastructure matches the configuration.
```

Argument oʻzgarsa, qiymat yangidan yaratiladi. `length = 20` qilib koʻrganimizda:

```terminal
$ tofu plan | grep -E "must be|will be|forces|Plan:"
  # kubernetes_secret_v1.api will be updated in-place
  # random_password.api must be replaced
      ~ length      = 12 -> 20 # forces replacement
Plan: 1 to add, 1 to change, 1 to destroy.
```

## Maxfiy qiymat qayerda koʻrinadi {#sensitive}

Maxfiy qiymatni root moduldan `output` qilib chiqarmoqchi boʻlsangiz, OpenTofu buni ochiq tasdiqlashni talab qiladi:

```terminal
$ tofu validate
╷
│ Error: Output refers to sensitive values
│ 
│   on main.tf line 32:
│   32: output "token" {
…
│ If you do intend to export this data, annotate the output value as
│ sensitive by adding the following argument:
│     sensitive = true
╵
```

`sensitive = true` qoʻshilgach:

```terminal
$ tofu output
token = <sensitive>
$ tofu output -raw token
gng1jv7gvup0
```

> [!SECURITY] Holat fayli ham maxfiy
> `sensitive` belgisi qiymatni faqat konsol chiqishida yashiradi. Holatda u ochiq matnda turadi: `kubernetes_secret_v1` hujjati «All arguments including the secret data will be stored in the raw state as plain-text» deb ogohlantiradi, mahalliy holat esa oddiy JSON fayl. Sinov muhitida `grep '"result"' terraform.tfstate` buyrugʻi `"result": "gng1jv7gvup0",` qatorini koʻrsatdi. Holat faylini parol kabi saqlang va uni Git omboriga qoʻshmang.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **`special` ni unutish.** Sukut boʻyicha `true`, shuning uchun «faqat harf va raqam» talabi buziladi.
- **Uzunlikni taxminan yozish.** Talab qilingan uzunlikni manbadan (masalan, ConfigMap dan `kubectl get configmap … -o jsonpath=…` bilan) aniq oʻqing va tekshirishda `base64 -d | wc -c` dan foydalaning.
- **`data` ga `base64encode(...)` berish.** `kubernetes_secret_v1` uchun bu ortiqcha.
- **Secret ni `kubectl create secret` bilan yaratish.** Qiymat toʻgʻri boʻlsa ham, uni OpenTofu yozmagan boʻladi.
- **Yangi provayderdan keyin `tofu init` ni unutish.**

## Xulosa {#recap}

- Har bir provayder `required_providers` da eʼlon qilinadi va `tofu init` bilan oʻrnatiladi.
- `random_password` qiymatni bir marta yaratadi va holatda saqlaydi; argument oʻzgarsa, yangisini yaratadi.
- `length`, `upper`, `lower`, `numeric`, `special` belgilar toʻplamini belgilaydi.
- `kubernetes_secret_v1.data` oddiy matn oladi.
- `sensitive` faqat chiqishni yashiradi; holat faylida qiymat ochiq.

::lab{id=tofu-random-secret}
