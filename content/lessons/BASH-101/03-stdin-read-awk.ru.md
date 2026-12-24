---
kind: lesson
course: BASH-101
module: 2
slug: stdin-read-awk
locale: ru
title: "Чтение ввода построчно: read и awk"
summary: "Как скрипт читает stdin, как while read делит строку на поля, подсчёт и сумма по полю в awk и две ловушки grep -c."
duration: 20m
level: 1
goals:
  - "Передавать данные скрипту через stdin и читать их через while read -r"
  - "Делить строку на поля по запятой или другому разделителю с помощью IFS"
  - "В awk точно сравнивать поле, считать строки и суммировать столбец"
  - "Передавать переменную Bash в awk через -v"
  - "Возвращать правильный результат и код 0, даже когда ничего не найдено"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Redirections, Bash Builtins (read), Word Splitting, Pipelines", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GAWK: Effective AWK Programming (Fields, Field Separators, Options, BEGIN/END, Built-in Variables)", url: "https://www.gnu.org/software/gawk/manual/gawk.html"}
  - {title: "GNU Grep Manual: Exit Status, General Output Control", url: "https://www.gnu.org/software/grep/manual/grep.html"}
relatedLabs: [bash-count-errors, bash-csv-total]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: gawk, version: "5.3.2"}, {tool: grep, version: "3.12"}]
---
## Что нужно знать заранее {#prerequisites}

Как написать и запустить скрипт, `if`, `[[ ]]`, `$(( ))` и коды завершения (два предыдущих урока).

## Stdin: как передать скрипту данные {#stdin}

Многие команды, если им не дали имя файла, читают стандартный ввод (stdin). `<` подключает к stdin файл, а `|` — вывод предыдущей команды. Для примеров создайте журнал задач: в каждой строке имя задачи, её состояние, длительность (в секундах) и комментарий.

```text title="ishlar.log"
backup OK 12 tugadi
deploy FAILED 3 image topilmadi
report OK 40 FAILED testlar qayta ishladi
FAILED-alert OK 1 xabar yuborildi
backup FAILED 7 diskda joy qolmadi
```

```terminal
$ wc -l < ishlar.log
5
$ cat ishlar.log | wc -l
5
```

Команды внутри скрипта наследуют stdin скрипта. Значит, если в скрипте `wc -l` или `awk '…'` написаны без имени файла, то при вызове `./skript.sh < ishlar.log` эта команда прочитает именно этот файл.

## while read: чтение средствами самого Bash {#while-read}

`read` читает из stdin одну строку, делит её на слова и раздаёт их переменным; лишние слова попадают в последнюю переменную. Когда строки кончаются, `read` возвращает ненулевой код, и `while` останавливается:

```terminal
$ while read -r ish holat soniya izoh; do echo "$ish -> $holat"; done < ishlar.log
backup -> OK
deploy -> FAILED
report -> OK
FAILED-alert -> OK
backup -> FAILED
```

Всегда пишите `-r`: без него `read` считает обратную косую черту (`\`) специальным символом и портит текст.

По каким символам делятся слова, задаёт переменная `IFS` (обычно пробел, табуляция и перевод строки). Её можно изменить только для одного `read`:

```terminal
$ IFS=, read -r a b c <<< "Aziza Karimova,k1,70"; echo "[$a] [$b] [$c]"
[Aziza Karimova] [k1] [70]
$ read -r a b c <<< "Aziza Karimova,k1,70"; echo "[$a] [$b] [$c]"
[Aziza] [Karimova,k1,70] []
```

`<<<` подаёт строку справа на stdin команды. Чтобы получить строку целиком, не разделяя её, пишут `while IFS= read -r qator`.

## awk: работа с полями {#awk-fields}

`awk` делит каждую строку на поля: `$1` — первое поле, `$2` — второе, `$0` — вся строка, `NF` — число полей, `NR` — номер строки. Программа состоит из пар `условие { действие }`; если действие не указано, строка, подходящая под условие, печатается:

```terminal
$ awk '{ print $1, $3 }' ishlar.log
backup 12
deploy 3
report 40
FAILED-alert 1
backup 7
$ awk '$2 == "FAILED"' ishlar.log
deploy FAILED 3 image topilmadi
backup FAILED 7 diskda joy qolmadi
```

Программа awk пишется в одинарных кавычках, чтобы `$2` читал awk, а не Bash. `$2 == "FAILED"` сравнивает поле **точно**: не вышли ни строка `report`, в комментарии которой есть слово `FAILED`, ни задача с именем `FAILED-alert`.

Для подсчёта нужны переменная и блок `END`. `END` выполняется один раз, после того как прочитаны все строки:

```terminal
$ awk '$2 == "FAILED" { n++ } END { print n }' ishlar.log
2
$ awk '$2 == "XATO" { n++ } END { print n }' ishlar.log

$ awk '$2 == "XATO" { n++ } END { print n + 0 }' ishlar.log
0
```

В awk переменная без значения равна пустой строке, а при преобразовании в число — нулю. Поэтому, если не подошла ни одна строка, `print n` выводит пустую строку, а `print n + 0` — `0`.

## Две ловушки grep -c {#grep-count}

`grep -c` считает подходящие строки, но ищет не в поле, а во всей строке. Кроме того, если не найдено ни одной строки, `grep` завершается с кодом 1:

```terminal
$ grep -c FAILED ishlar.log
4
$ grep -c XATO ishlar.log; echo "kod: $?"
0
kod: 1
```

Первый результат неверен (на самом деле упали две задачи). Во втором число верное, но если это последняя команда скрипта, скрипт тоже завершится с кодом 1. Это исправляется через `grep -c XATO || true`, а проблема с полем остаётся.

## CSV: разделитель и значение снаружи {#csv}

```text title="baholar.csv"
talaba,guruh,ball
Aziza,k1,80
Bekzod,k10,95
Aziza Karimova,k1,70
Dilshod,k2,60
```

`-F,` сообщает awk, что поля разделены запятой. `NR > 1` пропускает первую строку (заголовок). А `-v имя=значение` задаёт переменную awk до начала программы — это правильный способ передать в awk переменную Bash:

```terminal
$ awk -F, 'NR > 1 { print $1 }' baholar.csv
Aziza
Bekzod
Aziza Karimova
Dilshod
$ g=k1
$ awk -F, -v g="$g" 'NR > 1 && $2 == g { s += $3 } END { print s + 0 }' baholar.csv
150
$ awk -F, '$2 == "$g" { s += $3 } END { print s + 0 }' baholar.csv
0
$ grep -c k1 baholar.csv
3
```

Почему третья команда дала 0? Внутри одинарных кавычек Bash не подставляет `$g`, а awk читает это как текст `"$g"`. Последняя команда показывает ещё одну ловушку: текст `k1` есть и внутри `k10`.

## Практический пример: два решения {#worked-example}

**Первый скрипт** считает упавшие задачи циклом Bash:

```bash title="yiqilgan.sh"
#!/bin/bash
son=0
while read -r ish holat soniya izoh; do
  if [[ $holat == FAILED ]]; then
    son=$(( son + 1 ))
  fi
done
echo "$son"
```

**Второй скрипт** считает через awk сумму баллов группы, переданной в аргументе:

```bash title="guruh.sh"
#!/bin/bash
awk -F, -v g="$1" 'NR > 1 && $2 == g { s += $3 } END { print s + 0 }'
```

```terminal
$ chmod +x yiqilgan.sh guruh.sh
$ ./yiqilgan.sh < ishlar.log
2
$ ./yiqilgan.sh < /dev/null; echo "kod: $?"
0
kod: 0
$ ./guruh.sh k1 < baholar.csv
150
$ ./guruh.sh k10 < baholar.csv
95
$ ./guruh.sh k9 < baholar.csv; echo "kod: $?"
0
kod: 0
```

`/dev/null` — пустой ввод. Оба скрипта и на пустом вводе, и в случае «ничего не найдено» выводят `0` и завершаются с кодом 0: `echo` после цикла и блок `END` в awk выполняются всегда.

## Частые ошибки {#common-mistakes}

- **Поиск по всей строке вместо поля.** `grep СЛОВО` находит слово в любом месте строки. Сравнивайте поле через `$2 == "…"` или `[[ $holat == … ]]`.
- **Совпадение части имени.** `grep "^Aziza"` берёт и строку `Aziza Karimova`, а `$2 ~ /k1/` — и `k10`; `==` сравнивает точно.
- **Переменная Bash внутри одинарных кавычек.** Используйте `-v`.
- **Забыт заголовок.** В awk — `NR > 1`; в цикле Bash — один `read -r sarlavha` перед циклом.
- **Пустой результат.** `print s` даёт пустую строку, `print s + 0` — `0`.
- **Цикл внутри pipeline.** В `cat файл | while read …; do son=…; done` цикл работает в отдельном процессе (subshell), и после цикла `son` остаётся со старым значением. Если скрипт читает stdin или написано `done < файл`, этой проблемы нет.

## Итоги {#recap}

- Команда без имени файла читает stdin скрипта.
- `while read -r a b c` делит строку на поля; разделитель задаёт `IFS`.
- awk: `-F` — разделитель, `-v` — значение снаружи, `$N == "…"` — точное сравнение, `END { print n + 0 }` — результат.
- `grep -c` ищет по всей строке и завершается с кодом 1, если ничего не нашёл.

## Лабораторная {#labs}

На этот урок опираются две лабораторные: в первой вы считаете строки лога по полю, во второй суммируете столбец CSV.

::lab{id=bash-count-errors}

::lab{id=bash-csv-total}
