---
kind: lesson
course: BASH-101
module: 3
slug: jq-bilan-json
locale: ru
title: "Фильтрация JSON с помощью jq"
summary: "Фильтры jq: обход элементов массива, отбор через select, разница между логическим значением и текстом, отсутствующие поля, поиск в массиве и завершение скрипта с правильным кодом на испорченном JSON."
duration: 22m
level: 3
goals:
  - "Получать нужное поле из элементов массива через .[] , .поле и | в jq"
  - "Отбирать элементы по условию через select и выводить обычный текст с -r"
  - "Сравнивать точно, учитывая разницу между true и \"true\", числом и текстом"
  - "Работать с отсутствующим полем без ошибок через // и []?"
  - "По коду завершения jq завершать скрипт со своим сообщением и кодом"
sources:
  - {title: "jq 1.8 Manual", url: "https://jqlang.org/manual/v1.8/"}
  - {title: "Bash Reference Manual (Edition 5.3): Command Substitution, Conditional Constructs", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
relatedLabs: [bash-jq-admins]
lastChecked: 2026-12-23
toolVersions: [{tool: jq, version: "1.8.2"}, {tool: bash, version: "5.3.9"}]
---
## Что нужно знать заранее {#prerequisites}

Как написать скрипт, читающий stdin, `if`, коды завершения и stderr (уроки 1–3). Устройство JSON: объект `{…}`, массив `[…]`, строка, число, `true`/`false`/`null`.

## Фильтр jq {#filters}

`jq` читает JSON, применяет к нему **фильтр** и выводит результат. Для примеров создайте список сервисов. Данные намеренно «неровные»: где-то порт записан текстом, где-то `debug` — текст, у одного сервиса `labels` нет совсем — в настоящих данных так и бывает.

```json title="xizmatlar.json"
[
  {"name": "web", "port": 443, "debug": false, "labels": ["public", "frontend"]},
  {"name": "api", "port": 8080, "debug": "false", "labels": ["internal"]},
  {"name": "ssh-gw", "port": 22, "debug": false},
  {"name": "metrics", "port": "80", "debug": true, "labels": ["internal-only"]},
  {"name": "dns", "port": 53, "debug": false, "labels": ["internal", "core"]}
]
```

Самые нужные фильтры:

| Фильтр | Значение |
|---|---|
| `.` | сам ввод |
| `.[]` | каждый элемент массива как отдельный результат |
| `.name` | поле `name` объекта; если поля нет — `null` |
| `select(условие)` | пропускает элемент, если условие истинно, иначе ничего не выводит |

Фильтры соединяются знаком `|`: каждый результат левого фильтра становится вводом правого.

```terminal
$ jq 'length' xizmatlar.json
5
$ jq '.[] | .name' xizmatlar.json
"web"
"api"
"ssh-gw"
"metrics"
"dns"
$ jq -r '.[] | select(.port == 22) | .name' xizmatlar.json
ssh-gw
```

Фильтр пишется в одинарных кавычках (чтобы Bash не трогал `"…"` и `$` внутри). `-r` выводит строку без кавычек JSON, обычным текстом — для результата скрипта почти всегда нужно именно это.

## Истинное значение и ровно true {#truthiness}

В jq «ложными» считаются только `false` и `null`, всё остальное истинно, в том числе текст `"false"`. Поэтому `select(.debug)` и `select(.debug == true)` дают разные результаты:

```terminal
$ jq -r '.[] | select(.debug) | .name' xizmatlar.json
api
metrics
$ jq -r '.[] | select(.debug == true) | .name' xizmatlar.json
metrics
$ jq -r '.[] | "\(.name): \(.debug | type)"' xizmatlar.json
web: boolean
api: string
ssh-gw: boolean
metrics: boolean
dns: boolean
```

У `api` поле `debug` — текст (`string`), а не логическое значение. `==` сравнивает и тип: строка никогда не равна числу или логическому значению. `"\(…)"` подставляет в строку результат выражения; `type` называет тип значения.

С числами та же ловушка. jq умеет упорядочивать и значения разных типов, и в этом порядке любая строка «больше» любого числа:

```terminal
$ jq -r '.[] | select(.port < 1024) | .name' xizmatlar.json
web
ssh-gw
dns
$ jq -r '.[] | select(.port > 1024) | .name' xizmatlar.json
api
metrics
```

Порт у `metrics` — `"80"`, текст, поэтому он оказался «больше 1024». Тип можно потребовать явно: `(.port | type) == "number" and .port < 1024`. Условия соединяются через `and`, `or`, `not`.

## Отсутствующее поле {#missing-fields}

У `ssh-gw` нет `labels`, значит, `.labels` — это `null`. Обойти `null` как массив нельзя:

```terminal
$ jq -r '.[] | select(.labels[] == "internal") | .name' xizmatlar.json
api
jq: error (at xizmatlar.json:7): Cannot iterate over null (null)
$ echo $?
5
```

Есть два решения. `a // b` — «`a`, но если это `null` или `false`, то `b`»: `(.labels // [])` превращает отсутствующий список в пустой. А `.labels[]?` на значении, которое нельзя обойти, не даёт ошибки и просто ничего не выводит:

```terminal
$ jq -c '.[] | (.labels // [])' xizmatlar.json
["public","frontend"]
["internal"]
[]
["internal-only"]
["internal","core"]
```

(`-c` выводит каждый результат в одну строку.)

## Поиск в массиве {#searching-arrays}

Проверить, есть ли в массиве ровно такое значение, можно двумя способами: `index("x")` даёт позицию элемента в массиве (если не найден — `null`), а `any(генератор; условие)` возвращает `true`, если хотя бы один из результатов подходит под условие.

```terminal
$ jq -r '.[] | select((.labels // []) | index("internal") != null) | .name' xizmatlar.json
api
dns
$ jq -r '.[] | select(any(.labels[]?; . == "internal")) | .name' xizmatlar.json
api
dns
$ jq -r '.[] | select((.labels // []) | contains(["internal"])) | .name' xizmatlar.json
api
metrics
dns
```

> [!WARNING] contains не сравнивает точно
> Согласно руководству, для строк `contains` работает в смысле «содержится» (подстрока), поэтому подошло и `"internal-only"`. Для точного равенства используйте `index(…) != null` или `any(…; . == …)`. И `index` применяйте только к **массиву**: для строки он тоже ищет подстроку.

## Ошибки и код завершения {#errors}

Если ввод испорчен, jq пишет сообщение в stderr и завершается с ненулевым кодом. А пустой массив — не ошибка:

```terminal
$ echo '[{"name": "web"' | jq -r '.[].name'; echo "kod: $?"
jq: parse error: Unfinished JSON term at EOF at line 2, column 0
kod: 5
$ echo '[]' | jq -r '.[].name'; echo "kod: $?"
kod: 0
```

Число 5 здесь — значение, которое мы наблюдали в этой версии (jq 1.8.2); в разделе руководства о кодах завершения описаны только коды 0, 2 и 3 и параметр `-e`. Поэтому в скрипте опирайтесь не на точное число, а на «0 или не 0» и возвращайте вызывающей стороне код, который задали сами.

## Практический пример: привилегированные порты {#worked-example}

Задача: вывести в виде `ИМЯ ПОРТ` сервисы, у которых порт — **число** меньше 1024 и **нет** метки `internal`. Если JSON не читается: stdout пуст, сообщение в stderr, код 3.

```bash title="imtiyozli.sh"
#!/bin/bash
filtr='.[]
  | select((.port | type) == "number" and .port < 1024)
  | select((.labels // []) | index("internal") == null)
  | "\(.name) \(.port)"'

if ! natija=$(jq -r "$filtr" 2>/dev/null); then
  echo "xato: kirishni JSON sifatida oqib bolmadi" >&2
  exit 3
fi
if [[ -n $natija ]]; then
  printf '%s\n' "$natija"
fi
```

`natija=$(…)` собирает вывод jq в переменную; код завершения присваивания — это код команды внутри, поэтому его можно проверить через `if !`. Результат сначала собирается целиком и только потом выводится, поэтому, даже если jq встретит ошибку на полпути, в stdout ничего не попадёт.

```terminal
$ chmod +x imtiyozli.sh
$ ./imtiyozli.sh < xizmatlar.json
web 443
ssh-gw 22
$ echo '[]' | ./imtiyozli.sh; echo "kod: $?"
kod: 0
$ echo '[{"name": "web", "port": 443' | ./imtiyozli.sh; echo "kod: $?"
xato: kirishni JSON sifatida oqib bolmadi
kod: 3
```

`dns` (порт 53) не вышел, потому что он `internal`, а `metrics` — потому что его порт записан текстом.

## Частые ошибки {#common-mistakes}

- **`select(.поле)`** — истинны и `"false"`, и `"true"`, и `0`, и пустая строка. Если нужно логическое значение, пишите `== true`.
- **Забыто отсутствующее поле.** `.labels[]` на `null` даёт ошибку, и jq останавливается: `// []` или `[]?`.
- **Похожее имя.** `contains`, `test` и `index` для строки находят подстроку: `internal-only` — это не `internal`.
- **Забыт `-r`** — результат выводится в кавычках.
- **Код jq возвращается без изменений.** Если в задании назван точный код, задайте его сами через `exit`.
- **Частичный результат.** До ошибки jq успевает вывести то, что уже нашёл (как `api` выше): сначала соберите вывод в переменную.

## Итоги {#recap}

- `jq -r '.[] | select(условие) | .поле'` — основной шаблон.
- `== true` проверяет именно логическое значение; строка не равна ни числу, ни `true`.
- `// []` и `[]?` защищают от отсутствующего поля; точный поиск в массиве — `index(…) != null` или `any(…)`.
- Проверяйте код jq и завершайте скрипт со своим кодом.

## Лабораторная {#labs}

В лабораторной вы напишете скрипт, который отбирает из списка JSON элементы, подходящие под несколько условий, и правильно отклоняет испорченный ввод.

::lab{id=bash-jq-admins}
