---
kind: lesson
course: TOFU-101
module: 1
slug: ozgaruvchilar-va-for-each
locale: uz
title: "Oʻzgaruvchilar va for_each"
summary: "Kirish oʻzgaruvchisini eʼlon qilish, unga -var, tfvars fayli yoki TF_VAR_ orqali qiymat berish, qiymatlarning ustuvorligi va for_each bilan bitta blokdan bir nechta resurs yaratish."
duration: 20m
level: 1
goals:
  - "variable blokida tur va sukut qiymatini eʼlon qilish"
  - "Qiymatni -var, terraform.tfvars, *.auto.tfvars va TF_VAR_ orqali berish hamda qaysi biri ustun kelishini aytish"
  - "for_each bilan map yoki toʻplamdagi har bir element uchun resurs yaratish"
  - "each.key, each.value va resurs nusxasining manzilini (RESURS[\"kalit\"]) ishlatish"
sources:
  - {title: "OpenTofu: Input Variables", url: "https://opentofu.org/docs/language/values/variables/"}
  - {title: "OpenTofu: The for_each Meta-Argument", url: "https://opentofu.org/docs/language/meta-arguments/for_each/"}
  - {title: "OpenTofu: Command plan (-var, -var-file, -input)", url: "https://opentofu.org/docs/cli/commands/plan/"}
  - {title: "OpenTofu: Command apply", url: "https://opentofu.org/docs/cli/commands/apply/"}
  - {title: "OpenTofu: Output Values", url: "https://opentofu.org/docs/language/values/outputs/"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
relatedLabs: [tofu-variables, tofu-for-each]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## Avval nimani bilish kerak {#prerequisites}

Oldingi darsdagi `tofu init`, `tofu plan`, `tofu apply` buyruqlari va `resource` bloki. Misollarda `s21-tofu-vars` namespace i oldindan yaratilgan (`kubectl create namespace s21-tofu-vars`), har bir katalogda `terraform` va `provider "kubernetes" {}` bloklari bor va `tofu init` bajarilgan.

## Kirish oʻzgaruvchisi {#variables}

Oʻzgaruvchi konfiguratsiyani oʻzgartirmasdan unga tashqaridan qiymat berish imkonini beradi. U `variable` blokida eʼlon qilinadi va `var.NOM` koʻrinishida ishlatiladi:

```hcl title="main.tf"
variable "log_level" {
  type        = string
  description = "Ilovaning log darajasi"
}

variable "max_connections" {
  type    = number
  default = 50
}

resource "kubernetes_config_map_v1" "settings" {
  metadata {
    name      = "settings"
    namespace = "s21-tofu-vars"
  }
  data = {
    LOG_LEVEL       = var.log_level
    MAX_CONNECTIONS = var.max_connections
  }
}
```

`default` berilgan oʻzgaruvchi ixtiyoriy hisoblanadi. `log_level` da `default` yoʻq, demak qiymatni siz berishingiz shart. `type` yozilmasa, istalgan turdagi qiymat qabul qilinadi.

Qiymat berilmasa nima boʻladi? `-input=false` bayrogʻi OpenTofu ning savol berishini oʻchiradi va xato darhol koʻrinadi:

```terminal
$ tofu plan -input=false
╷
│ Error: No value for required variable
│ 
│   on main.tf line 12:
│   12: variable "log_level" {
│ 
│ The root module input variable "log_level" is not set, and has no default
│ value. Use a -var or -var-file command line argument to provide a value for
│ this variable.
╵
```

## Qiymat berishning uch yoʻli {#assigning}

**1. `-var` bayrogʻi** — bitta oʻzgaruvchi uchun, buyruq satrida:

```terminal
$ tofu apply -auto-approve -var "log_level=debug"
…
Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-vars get configmap settings -o jsonpath="{.data}"
{"LOG_LEVEL":"debug","MAX_CONNECTIONS":"50"}
```

**2. tfvars fayli.** `terraform.tfvars` nomli fayl va nomi `.auto.tfvars` bilan tugaydigan fayllar avtomatik oʻqiladi; boshqa nomdagi fayl `-var-file` bilan koʻrsatiladi.

```hcl title="terraform.tfvars"
log_level       = "info"
max_connections = 80
```

```terminal
$ tofu apply -auto-approve
…
  ~ resource "kubernetes_config_map_v1" "settings" {
      ~ data        = {
          ~ "LOG_LEVEL"       = "debug" -> "info"
          ~ "MAX_CONNECTIONS" = "50" -> "80"
        }
…
Apply complete! Resources: 0 added, 1 changed, 0 destroyed.
```

`~` belgisi obyekt qayta yaratilmasdan, joyida oʻzgartirilishini bildiradi.

**3. Muhit oʻzgaruvchisi** — nomi `TF_VAR_` va oʻzgaruvchi nomidan tuziladi, masalan `TF_VAR_log_level`.

## Qaysi qiymat ustun keladi {#precedence}

OpenTofu manbalarni quyidagi tartibda oʻqiydi, keyingisi oldingisidan ustun:

1. muhit oʻzgaruvchilari (`TF_VAR_…`);
2. `terraform.tfvars`;
3. `terraform.tfvars.json`;
4. `*.auto.tfvars` va `*.auto.tfvars.json` (fayl nomi tartibida);
5. buyruq satridagi `-var` va `-var-file`.

Buni tekshirib koʻramiz. `terraform.tfvars` da `info` turibdi:

```terminal
$ TF_VAR_log_level=warn tofu plan | tail -n 4
kubernetes_config_map_v1.settings: Refreshing state... [id=s21-tofu-vars/settings]

No changes. Your infrastructure matches the configuration.
$ TF_VAR_log_level=warn tofu plan -var "log_level=error" | grep LOG_LEVEL
          ~ "LOG_LEVEL"       = "info" -> "error"
```

Birinchi buyruqda fayl muhit oʻzgaruvchisidan ustun keldi (oʻzgarish yoʻq), ikkinchisida `-var` hammasidan ustun.

Notoʻgʻri turdagi qiymat rejagacha yetmaydi:

```terminal
$ tofu plan -var "log_level=debug" -var "max_connections=ko`p"
…
│ Error: Invalid value for input variable
…
│ Unsuitable value for var.max_connections set using
│ -var="max_connections=...": a number is required.
```

## for_each: bitta blok, bir nechta resurs {#for-each}

`for_each` ga map yoki satrlar toʻplami berilsa, OpenTofu uning har bir elementi uchun alohida nusxa yaratadi. Blok ichida `each.key` — map kaliti (yoki toʻplam elementi), `each.value` — map qiymati.

`~/tofu/queues` katalogida navbatlar roʻyxati tfvars faylida turibdi:

```hcl title="queues.auto.tfvars"
# Navbat nomi = bir vaqtda ishlaydigan ishchilar soni
queues = {
  mail    = "2"
  reports = "1"
  backup  = "4"
}
```

Fayl avtomatik oʻqiladi, lekin oʻzgaruvchi eʼlon qilinmagan boʻlsa, qiymat ishlatilmaydi va ogohlantirish chiqadi:

```terminal
$ tofu plan

No changes. Your infrastructure matches the configuration.
╷
│ Warning: Value for undeclared variable
│ 
│ The root module does not declare a variable named "queues" but a value was
│ found in file "queues.auto.tfvars". If you meant to use this value, add a
│ "variable" block to the configuration.
…
```

Oʻzgaruvchini eʼlon qilib, har bir navbat uchun ConfigMap yaratamiz:

```hcl title="queues.tf"
variable "queues" {
  type = map(string)
}

resource "kubernetes_config_map_v1" "queue" {
  for_each = var.queues

  metadata {
    name      = "queue-${each.key}"
    namespace = "s21-tofu-vars"
    labels = {
      queue = each.key
    }
  }
  data = {
    workers = each.value
  }
}

output "queue_names" {
  value = [for q in kubernetes_config_map_v1.queue : q.metadata[0].name]
}
```

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.queue["backup"] will be created
  # kubernetes_config_map_v1.queue["mail"] will be created
  # kubernetes_config_map_v1.queue["reports"] will be created
Plan: 3 to add, 0 to change, 0 to destroy.
$ tofu apply -auto-approve
…
Apply complete! Resources: 3 added, 0 changed, 0 destroyed.

Outputs:

queue_names = [
  "queue-backup",
  "queue-mail",
  "queue-reports",
]
$ kubectl -n s21-tofu-vars get configmap -L queue
NAME               DATA   AGE   QUEUE
kube-root-ca.crt   1      5s    
queue-backup       1      1s    backup
queue-mail         1      1s    mail
queue-reports      1      1s    reports
```

Har bir nusxaning oʻz manzili bor: `kubernetes_config_map_v1.queue["mail"]`. Shu sababli mapdan bitta kalitni olib tashlasangiz, faqat oʻsha nusxa oʻchiriladi, qolganlariga tegilmaydi:

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.queue["reports"] will be destroyed
Plan: 0 to add, 0 to change, 1 to destroy.
```

Bu natija `queues.auto.tfvars` dan `reports` qatori oʻchirilgandan keyin olingan.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **`for_each` ga roʻyxat berish.** `for_each = ["a", "b"]` uchun `tofu validate` `Error: Invalid for_each argument` xatosini berdi: «the "for_each" argument must be a map, or set of strings, and you have provided a value of type tuple». Roʻyxatni `toset(["a", "b"])` bilan toʻplamga aylantiring. `toset` tartibni saqlamaydi va takrorlarni olib tashlaydi.
- **tfvars faylida qiymat bor, `variable` bloki yoʻq.** Yuqoridagi ogohlantirish chiqadi va hech narsa yaratilmaydi.
- **Qiymatni OpenTofu oʻrniga `kubectl` bilan tuzatish** (masalan, `kubectl scale`). Klaster oʻzgaradi, lekin maydonning egasi OpenTofu boʻlmay qoladi; bu haqda drift darsida batafsil.
- **Ustuvorlikni unutish.** `terraform.tfvars` da qiymat boʻlsa, `TF_VAR_…` uni oʻzgartira olmaydi; `-var` oʻzgartiradi.

## Xulosa {#recap}

- `variable` blokida `default` boʻlmasa, qiymat berish shart.
- Qiymat manbalari: `TF_VAR_…` → `terraform.tfvars` → `*.auto.tfvars` → `-var`/`-var-file`; keyingisi ustun.
- `for_each` map yoki satrlar toʻplamini oladi; `each.key` va `each.value` nusxaga tegishli qiymatlar.
- Nusxalar kalit boʻyicha manzillanadi, shuning uchun bitta elementni qoʻshish yoki olib tashlash boshqalariga taʼsir qilmaydi.

::lab{id=tofu-variables}

::lab{id=tofu-for-each}
