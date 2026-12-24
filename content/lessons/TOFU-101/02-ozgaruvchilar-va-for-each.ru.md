---
kind: lesson
course: TOFU-101
module: 1
slug: ozgaruvchilar-va-for-each
locale: ru
title: "Переменные и for_each"
summary: "Как объявить входную переменную, передать ей значение через -var, файл tfvars или TF_VAR_, какой источник важнее и как с for_each создать несколько ресурсов из одного блока."
duration: 20m
level: 1
goals:
  - "Объявлять в блоке variable тип и значение по умолчанию"
  - "Передавать значение через -var, terraform.tfvars, *.auto.tfvars и TF_VAR_ и называть, какой источник важнее"
  - "Создавать с for_each ресурс для каждого элемента map или множества"
  - "Использовать each.key, each.value и адрес экземпляра ресурса (РЕСУРС[\"ключ\"])"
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
## Что нужно знать заранее {#prerequisites}

Команды `tofu init`, `tofu plan`, `tofu apply` и блок `resource` из предыдущего урока. В примерах namespace `s21-tofu-vars` создан заранее (`kubectl create namespace s21-tofu-vars`), в каждом каталоге есть блоки `terraform` и `provider "kubernetes" {}` и выполнен `tofu init`.

## Входная переменная {#variables}

Переменная позволяет передать значение в конфигурацию снаружи, не меняя саму конфигурацию. Её объявляют в блоке `variable` и используют как `var.ИМЯ`:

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

Переменная с `default` считается необязательной. У `log_level` нет `default`, значит, значение обязаны передать вы. Если не указать `type`, принимается значение любого типа.

Что будет, если значение не передать? Флаг `-input=false` отключает вопросы OpenTofu, и ошибка видна сразу:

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

## Три способа передать значение {#assigning}

**1. Флаг `-var`** — для одной переменной, в командной строке:

```terminal
$ tofu apply -auto-approve -var "log_level=debug"
…
Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-vars get configmap settings -o jsonpath="{.data}"
{"LOG_LEVEL":"debug","MAX_CONNECTIONS":"50"}
```

**2. Файл tfvars.** Файл с именем `terraform.tfvars` и файлы, имя которых заканчивается на `.auto.tfvars`, читаются автоматически; файл с другим именем указывают через `-var-file`.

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

Знак `~` означает, что объект изменяется на месте, без пересоздания.

**3. Переменная окружения** — её имя состоит из `TF_VAR_` и имени переменной, например `TF_VAR_log_level`.

## Какое значение побеждает {#precedence}

OpenTofu читает источники в таком порядке, и более поздний важнее более раннего:

1. переменные окружения (`TF_VAR_…`);
2. `terraform.tfvars`;
3. `terraform.tfvars.json`;
4. `*.auto.tfvars` и `*.auto.tfvars.json` (в порядке имён файлов);
5. `-var` и `-var-file` в командной строке.

Проверим. В `terraform.tfvars` стоит `info`:

```terminal
$ TF_VAR_log_level=warn tofu plan | tail -n 4
kubernetes_config_map_v1.settings: Refreshing state... [id=s21-tofu-vars/settings]

No changes. Your infrastructure matches the configuration.
$ TF_VAR_log_level=warn tofu plan -var "log_level=error" | grep LOG_LEVEL
          ~ "LOG_LEVEL"       = "info" -> "error"
```

В первой команде файл оказался важнее переменной окружения (изменений нет), во второй `-var` важнее всего.

Значение неподходящего типа до плана не доходит:

```terminal
$ tofu plan -var "log_level=debug" -var "max_connections=ko`p"
…
│ Error: Invalid value for input variable
…
│ Unsuitable value for var.max_connections set using
│ -var="max_connections=...": a number is required.
```

## for_each: один блок, несколько ресурсов {#for-each}

Если передать в `for_each` map или множество строк, OpenTofu создаст отдельный экземпляр для каждого элемента. Внутри блока `each.key` — ключ map (или элемент множества), `each.value` — значение map.

В каталоге `~/tofu/queues` список очередей лежит в файле tfvars:

```hcl title="queues.auto.tfvars"
# Navbat nomi = bir vaqtda ishlaydigan ishchilar soni
queues = {
  mail    = "2"
  reports = "1"
  backup  = "4"
}
```

Файл читается автоматически, но если переменная не объявлена, значение не используется и появляется предупреждение:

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

Объявим переменную и создадим ConfigMap для каждой очереди:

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

У каждого экземпляра свой адрес: `kubernetes_config_map_v1.queue["mail"]`. Поэтому если убрать из map один ключ, удалится только этот экземпляр, остальные не затрагиваются:

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.queue["reports"] will be destroyed
Plan: 0 to add, 0 to change, 1 to destroy.
```

Этот результат получен после удаления строки `reports` из `queues.auto.tfvars`.

## Частые ошибки {#common-mistakes}

- **Список в `for_each`.** Для `for_each = ["a", "b"]` команда `tofu validate` выдала ошибку `Error: Invalid for_each argument`: «the "for_each" argument must be a map, or set of strings, and you have provided a value of type tuple». Преобразуйте список в множество: `toset(["a", "b"])`. `toset` не сохраняет порядок и убирает повторы.
- **Значение есть в файле tfvars, а блока `variable` нет.** Появляется предупреждение, показанное выше, и ничего не создаётся.
- **Исправление значения через `kubectl` вместо OpenTofu** (например, `kubectl scale`). Кластер меняется, но владельцем поля становится не OpenTofu; подробнее об этом в уроке про дрейф.
- **Забытый приоритет.** Если значение есть в `terraform.tfvars`, `TF_VAR_…` его не изменит, а `-var` изменит.

## Итоги {#recap}

- Если в блоке `variable` нет `default`, значение передавать обязательно.
- Источники значений: `TF_VAR_…` → `terraform.tfvars` → `*.auto.tfvars` → `-var`/`-var-file`; более поздний важнее.
- `for_each` принимает map или множество строк; `each.key` и `each.value` — значения текущего экземпляра.
- Экземпляры адресуются по ключу, поэтому добавление или удаление одного элемента не влияет на остальные.

::lab{id=tofu-variables}

::lab{id=tofu-for-each}
