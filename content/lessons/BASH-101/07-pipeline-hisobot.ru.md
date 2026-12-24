---
kind: lesson
course: BASH-101
module: 3
slug: pipeline-hisobot
locale: ru
title: "Pipeline: отчёт «кто чаще всех» по логу"
summary: "Как собрать отчёт, соединяя небольшие команды через |: отбор по полю в awk, подсчёт через sort и uniq -c, упорядочивание через sort -n, ограничение через head и приведение вывода к нужному виду."
duration: 18m
level: 3
goals:
  - "Строить pipeline по шагам и проверять результат каждого шага"
  - "Считать повторяющиеся значения через sort | uniq -c"
  - "Упорядочивать по числам через sort -n, -r и -k и управлять порядком равных значений"
  - "Убирать лишние пробелы из вывода uniq -c и приводить вывод к точному виду"
  - "Точно проверять нужное поле и завершаться с кодом 0 даже на пустом вводе"
sources:
  - {title: "GNU Coreutils 9.11 Manual: sort invocation, uniq invocation, head invocation", url: "https://www.gnu.org/software/coreutils/manual/coreutils.html"}
  - {title: "GAWK: Effective AWK Programming (Fields, Regexp Usage, Arrays)", url: "https://www.gnu.org/software/gawk/manual/gawk.html"}
  - {title: "Bash Reference Manual (Edition 5.3): Pipelines", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
relatedLabs: [bash-log-top-ips]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: gawk, version: "5.3.2"}, {tool: coreutils, version: "9.11"}]
---
## Что нужно знать заранее {#prerequisites}

Поля в awk (`$1`, `$2`) и условие `$N == "…"`, скрипт, читающий stdin (урок 3).

## Что такое pipeline {#pipeline}

Знак `|` соединяет stdout команды слева с stdin команды справа. Так из небольших команд, каждая из которых делает одно дело, строится цепочка. Код завершения цепочки — это код **последней** команды:

```terminal
$ false | true; echo $?
0
$ true | false; echo $?
1
```

Для примера возьмём журнал действий: время, пользователь, действие, результат и необязательный комментарий.

```text title="amallar.log"
10:00:01 ali deploy OK
10:00:07 vali deploy FAIL image topilmadi
10:01:15 ali backup FAIL diskda joy qolmadi
10:02:30 gani deploy OK oldingi FAIL tuzatildi
10:03:02 vali deploy FAIL image topilmadi
10:04:44 soli restart FAIL vaqt tugadi
10:05:10 vali backup FAIL diskda joy qolmadi
10:06:00 ali deploy FAIL image topilmadi
10:07:21 gani report OK FAIL soni: 0
```

Вопрос: у каких двух пользователей больше всего неудачных (`FAIL`) действий? Ответ выведем в виде `ПОЛЬЗОВАТЕЛЬ: ЧИСЛО`.

## Шаг 1: нужные строки и нужное поле {#filter}

Результат находится в четвёртом поле. awk точно проверяет это поле и выводит только имя пользователя:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log
vali
ali
vali
soli
vali
ali
```

Будьте внимательны при подсчёте полей: awk делит строку только по пробелам и не понимает скобок и кавычек. Например, `[21/Dec/2026 10:00]` — это два поля, `"GET /x"` — тоже два. В незнакомом формате сначала пронумеруйте поля:

```terminal
$ echo 'ali [21/Dec/2026 10:00] "GET /x" 200' | awk '{ for (i = 1; i <= NF; i++) print i": "$i }'
1: ali
2: [21/Dec/2026
3: 10:00]
4: "GET
5: /x"
6: 200
```

Если поле должно подходить не под точное значение, а под форму, оператор `~` сравнивает поле с регулярным выражением: `$4 ~ /^FA/` — «четвёртое поле начинается с `FA`». `^` и `$` здесь означают начало и конец поля.

## Шаг 2: подсчёт {#count}

`uniq -c` считает, сколько раз встретилась каждая строка, но объединяет только одинаковые строки, стоящие **рядом**. Поэтому перед ним нужен `sort`:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | uniq -c
      1 vali
      1 ali
      1 vali
      1 soli
      1 vali
      1 ali
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c
      2 ali
      1 soli
      3 vali
```

## Шаг 3: упорядочивание и ограничение {#sort-and-limit}

`sort` обычно сравнивает строки как текст; `-n` упорядочивает по числам, `-r` — в обратном порядке. Разница:

```terminal
$ printf '%s\n' 9 10 100 25 | sort
10
100
25
9
$ printf '%s\n' 9 10 100 25 | sort -rn
100
25
10
9
```

`head -n N` оставляет первые N строк (если строк меньше — сколько есть):

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c | sort -rn | head -n 2
      3 vali
      2 ali
```

**А если числа равны?** Строки, у которых ключи оказались равны, `sort` в качестве последнего средства сравнивает по всей строке, и `-r` влияет и на это сравнение. `-k1,1nr` означает «только первое поле, как число, в обратном порядке»; вторым ключом вы сами задаёте порядок равных строк:

```terminal
$ printf '%s\n' "2 b" "3 z" "2 a" "2 c" | sort -rn
3 z
2 c
2 b
2 a
$ printf '%s\n' "2 b" "3 z" "2 a" "2 c" | sort -k1,1nr -k2,2
3 z
2 a
2 b
2 c
```

Если в задании порядок равных значений не назван, он не важен; если назван — запишите ключи явно.

## Шаг 4: вид вывода {#format}

`uniq -c` выравнивает число по правому краю и ставит перед ним пробелы. Если результат читает другая программа или требуется точный вид, эти пробелы мешают. Последний awk собирает поля заново:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c | sort -rn | head -n 2 | awk '{ print $2 ": " $1 }'
vali: 3
ali: 2
```

В awk `print $1, $2` ставит между полями один пробел, а `print $2 ": " $1` склеивает части точно так, как написано.

## Практический пример: скрипт {#worked-example}

Длинный pipeline можно записать, переходя на новую строку после каждого `|`:

```bash title="muammoli.sh"
#!/bin/bash
awk '$4 == "FAIL" { print $2 }' |
  sort |
  uniq -c |
  sort -k1,1nr -k2,2 |
  head -n 2 |
  awk '{ print $2 ": " $1 }'
```

```terminal
$ chmod +x muammoli.sh
$ ./muammoli.sh < amallar.log
vali: 3
ali: 2
$ printf '10:00:01 ali deploy FAIL x\n' | ./muammoli.sh
ali: 1
$ printf '10:00:01 ali deploy OK\n' | ./muammoli.sh; echo "kod: $?"
kod: 0
```

Если подходящая строка одна — выводится одна строка; если ни одной — ничего, и код 0: ни одна из команд цепочки не считает пустой ввод ошибкой.

## Частые ошибки {#common-mistakes}

Самая частая ошибка — искать через `grep` по всей строке вместо поля. `grep FAIL` берёт и строки `OK`, в комментарии которых есть слово `FAIL`, и портит подсчёт:

```terminal
$ grep FAIL amallar.log | awk '{ print $2 }' | sort | uniq -c | sort -rn
      3 vali
      2 gani
      2 ali
      1 soli
```

У `gani` нет ни одного неудачного действия, но он в списке, причём на втором месте. Кроме того, `grep` завершается с кодом 1, если ничего не нашёл. Другие ошибки:

- **`uniq -c` без `sort`.** Каждая строка считается отдельно.
- **`sort -r` (без `-n`).** Число 9 оказывается «больше» 10.
- **Пробелы в начале** не убраны, результат не совпадает с ожидаемым видом.
- **Неверный номер поля.** Пробелы внутри скобок или кавычек тоже делят поле: пересчитайте и проверьте.

## Итоги {#recap}

- Шаблон: `awk 'условие { print поле }' | sort | uniq -c | sort -rn | head -n N | awk '{ … }'`.
- Запускайте каждый шаг отдельно и смотрите на его результат — так видно, где ошибка.
- Условие ставьте на конкретное поле, а не на всю строку.
- Перед `uniq -c` — `sort`; для чисел — `sort -n`; в конце поправьте вид вывода.

## Лабораторная {#labs}

В лабораторной вы составите такой отчёт по access-логу веб-сервера: сами определите нужное поле, посчитаете и упорядочите.

::lab{id=bash-log-top-ips}
