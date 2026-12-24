---
kind: lesson
course: TOFU-101
module: 3
slug: modullar-va-xatolarni-topish
locale: ru
title: "Модули и поиск ошибок"
summary: "Как собрать повторяющиеся ресурсы в локальный модуль, вызвать его несколько раз через for_each и шаг за шагом найти ошибки в сломанной конфигурации с помощью tofu init, tofu validate и kubectl."
duration: 30m
level: 3
goals:
  - "Написать модуль, разделив его на файлы variables.tf, main.tf и outputs.tf"
  - "Вызвать модуль блоком module, передать ему значения и прочитать его результат (output)"
  - "Использовать один модуль в нескольких экземплярах через for_each"
  - "Найти причину ошибки по этапу, на котором она появилась (init, validate, apply, работа приложения)"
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
## Что нужно знать заранее {#prerequisites}

Переменные и `for_each` (второй урок), Deployment и Service (четвёртый урок). В примерах namespace `s21-tofu-mod` создан заранее.

## Что такое модуль {#what-is-a-module}

Модуль — набор ресурсов, которые используются вместе. На самом деле вы всё время работали внутри модуля: каталог, в котором запущен `tofu`, называется root-модулем. Root-модуль может вызвать модуль из другого каталога; вызванный модуль называется дочерним (child).

Граница модуля состоит из трёх частей:

- **вход** — блоки `variable` (обычно в `variables.tf`);
- **ресурсы** — в `main.tf`;
- **выход** — блоки `output` (в `outputs.tf`).

Ресурсы внутри модуля закрыты: вызывающий модуль не может обратиться к их атрибутам напрямую, только через `output`.

## Пример: модуль worker {#example-module}

Каждому фоновому обработчику нужны ServiceAccount и ConfigMap с настройками. Соберём это в модуль `~/tofu/modules/worker`.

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

Имена в модуле не зашиты: всё строится из `var.name`. Иначе при втором вызове модуля объекты с одинаковыми именами столкнутся.

Root-модуль (`~/tofu/platform/main.tf`, после блоков `terraform` и `provider`) вызывает модуль блоком `module`. `source` обязателен; остальные аргументы соответствуют переменным модуля:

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

После того как блок `module` добавлен, удалён или изменён, нужно снова запустить `tofu init`:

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

Из списка в две строки получились четыре объекта. Адреса имеют вид `module.worker["mail"].…`: сначала экземпляр модуля, потом ресурс внутри него.

Можно и без `for_each`: написать два отдельных блока (`module "mail" { … }`, `module "report" { … }`) и каждому передать `name`. Но при переходе от одного способа к другому адреса меняются. В тестовой среде при переходе от `module.mail` к `module.worker["mail"]` план стал `4 to add, 4 to destroy`, а `apply` остановился с ошибкой `serviceaccounts "mail" already exists`. Выбирайте способ с самого начала.

## На каком этапе появляется ошибка {#stages}

В сломанной конфигурации обычно несколько ошибок, и открываются они по очереди: пока не исправлена первая, вторая не видна.

| Этап | Что проверяется | Инструмент |
|---|---|---|
| 1. Установка | версии провайдеров, модули | `tofu init` |
| 2. Конфигурация | синтаксис, ссылки, имена и типы аргументов | `tofu validate` |
| 3. Применение | принимает ли объект API-сервер | `tofu apply` |
| 4. Работа | действительно ли приложение отвечает | `kubectl` |

### Этап 1: init {#stage-init}

В `~/tofu/broken/main.tf` провайдер `random` запрошен с `version = "~> 3.5.0"`:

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

`~>` разрешает увеличивать только самую правую часть версии: `~> 3.5.0` принимает версии 3.5.x, но не 3.6 и выше. В лабораторной нет интернета, провайдеры берутся только из зеркала, поэтому посмотрите, что в нём есть:

```terminal
$ ls /usr/local/share/tofu/providers/registry.opentofu.org/hashicorp/random
3.9.1.json
index.json
terraform-provider-random_3.9.1_linux_amd64.zip
```

После того как ограничение изменили под версию из зеркала (`"~> 3.9"` или точно `"3.9.1"`), `tofu init` прошёл успешно. `tofu providers` показывает, какие провайдеры запрашивает конфигурация.

### Этап 2: validate {#stage-validate}

`tofu validate` проверяет синтаксис и внутреннюю согласованность конфигурации; к кластеру он не обращается, но требует каталог, в котором выполнен `init`.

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

Сообщение называет файл, строку и причину: ресурс объявлен как `suffix`, а в ссылке написано `sufix`. Ошибки в вызове модуля появляются здесь же. Когда был пропущен обязательный аргумент `namespace`, появилась `Error: Missing required argument` («The argument "namespace" is required, but no definition was found.»), а когда был передан аргумент `colour`, которого в модуле нет, — `Error: Unsupported argument`.

### Этапы 3 и 4: apply и работа {#stage-runtime}

То, что `tofu apply` прошёл без ошибок, не означает, что приложение работает. Вспомните пример из четвёртого урока: селектор Service не совпадал с метками подов, EndpointSlice был пуст, и запрос отклонялся. Такую ошибку можно найти, только проверив результат: отправьте запрос из пода, посмотрите `kubectl get endpointslices`, `kubectl get pods --show-labels` и `kubectl describe`, затем исправьте причину **в конфигурации** и снова выполните `apply`.

## Частые ошибки {#common-mistakes}

- **Забыли `tofu init` после добавления модуля.** `tofu plan` отвечает `Error: Module not installed`.
- **Имя, зашитое внутри модуля.** Второй экземпляр столкнётся с первым.
- **Модуль вызван только для одного значения**, а второе создано вручную.
- **Исправили первую ошибку и остановились.** После каждого исправления пройдите цепочку `init` → `validate` → `apply` → проверка результата до конца.
- **Запрошена версия, которой нет в зеркале.** Из лабораторной нет выхода в реестр.

## Итоги {#recap}

- Модуль = переменные + ресурсы + output; в блоке `module` задаются `source` и значения.
- С `for_each` один блок `module` создаёт несколько экземпляров; адрес — `module.ИМЯ["ключ"]`.
- Если блок `module` изменился, снова нужен `tofu init`.
- Ошибки открываются по этапам: `init` (версии), `validate` (ссылки и аргументы), `apply` (API), затем работа приложения (`kubectl`).

::lab{id=tofu-module}

::lab{id=tofu-fix-broken}
