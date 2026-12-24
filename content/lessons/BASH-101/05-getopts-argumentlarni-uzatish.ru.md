---
kind: lesson
course: BASH-101
module: 3
slug: getopts-argumentlarni-uzatish
locale: ru
title: "Параметры и передача команды: getopts, \"$@\" и циклы"
summary: "Чтение параметров вроде -n N и -r через getopts, shift, передача аргументов другой команде без изменений через \"$@\", сохранение кода завершения команды и цикл со счётчиком."
duration: 22m
level: 2
goals:
  - "Читать через getopts параметры со значением и без него в любом порядке"
  - "Ловить неизвестный параметр и параметр без значения и завершаться с сообщением об использовании"
  - "Объяснить разницу между \"$@\" и $* и передавать аргументы команде без изменений"
  - "Сохранять код завершения команды в переменной и завершать скрипт с этим кодом"
  - "Повторять действие ограниченное число раз циклом for (( ))"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Bourne Shell Builtins (getopts, shift, break, exit), Special Parameters, Looping Constructs", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
  - {title: "POSIX.1-2024: getopts", url: "https://pubs.opengroup.org/onlinepubs/9799919799/utilities/getopts.html"}
relatedLabs: [bash-getopts-head, bash-retry]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## Что нужно знать заранее {#prerequisites}

Аргументы (`$1`, `$#`), `case`, `[[ =~ ]]`, `(( ))`, функции и коды завершения (уроки 1, 2 и 4).

## Как работает getopts {#getopts}

`-l` и `-n 5` в `ls -l`, `head -n 5` — это параметры (options). Читать их вручную через `$1`, `$2` неудобно: пользователь может написать `-r -n 5`, `-n5 -r` или `-rn 5`. Встроенная команда Bash `getopts` понимает все эти формы.

`getopts 'СТРОКА' имя` при каждом вызове записывает букву очередного параметра в переменную `имя`; когда параметры кончаются, возвращает ненулевой код, поэтому её используют с `while`. В строке перечислены разрешённые буквы; `:` после буквы означает «этот параметр принимает значение», значение попадает в `OPTARG`. `OPTIND` — порядковый номер аргумента, который будет прочитан следующим.

```bash title="iz.sh"
#!/bin/bash
while getopts ':t:k' p; do
  echo "p=$p OPTARG=${OPTARG-}"
done
shift $(( OPTIND - 1 ))
echo "qolgan argumentlar: $#"
```

```terminal
$ chmod +x iz.sh
$ ./iz.sh -k -t 5 fayl.txt
p=k OPTARG=
p=t OPTARG=5
qolgan argumentlar: 1
$ ./iz.sh -kt5 fayl.txt
p=k OPTARG=
p=t OPTARG=5
qolgan argumentlar: 1
$ ./iz.sh -x -t
p=? OPTARG=x
p=: OPTARG=t
qolgan argumentlar: 0
```

Обратите внимание на три вещи:

- **`:` в начале строки** включает «тихий» режим: `getopts` сама не выводит сообщений. При неизвестном параметре в `p` записывается `?`, при параметре без нужного значения — `:`, а сама буква находится в `OPTARG`. Сообщение пишете вы.
- **`shift $(( OPTIND - 1 ))`** отбрасывает прочитанные параметры; после этого `$1`, `$#` и `"$@"` означают только оставшиеся аргументы. `shift N` сдвигает аргументы влево на N, просто `shift` — на один.
- `getopts` останавливается на первом аргументе, который не является параметром, или на `--`.

## Практический пример 1: повтор текста {#worked-example-options}

`takror.sh [-t N] [-k] MATN...`: выводит текст N раз (по умолчанию 1), с `-k` — прописными буквами. При неверном вызове — сообщение об использовании в stderr и код 2.

```bash title="takror.sh"
#!/bin/bash
foydalanish() {
  echo "foydalanish: $0 [-t N] [-k] MATN..." >&2
  exit 2
}

marta=1
katta=yoq
while getopts ':t:k' p; do
  case $p in
    t) marta=$OPTARG ;;
    k) katta=ha ;;
    *) foydalanish ;;
  esac
done
shift $(( OPTIND - 1 ))

[[ $marta =~ ^[0-9]+$ ]] && (( 10#$marta > 0 )) || foydalanish
(( $# > 0 )) || foydalanish

matn="$*"
if [[ $katta == ha ]]; then
  matn=${matn^^}
fi
for (( i = 1; i <= 10#$marta; i++ )); do
  echo "$i: $matn"
done
```

Ветка `*)` в `case` ловит и `?`, и `:`. `getopts` проверяет только наличие параметра; смысл значения (положительное целое число) мы проверяем сами после цикла. `for (( i = 1; i <= N; i++ ))` — цикл со счётчиком: `i` растёт от 1 до N.

```terminal
$ chmod +x takror.sh
$ ./takror.sh -t 2 salom dunyo
1: salom dunyo
2: salom dunyo
$ ./takror.sh -kt 2 salom
1: SALOM
2: SALOM
$ ./takror.sh -t2 -k salom
1: SALOM
2: SALOM
$ ./takror.sh -x salom; echo "kod: $?"
foydalanish: ./takror.sh [-t N] [-k] MATN...
kod: 2
$ ./takror.sh -t; echo "kod: $?"
foydalanish: ./takror.sh [-t N] [-k] MATN...
kod: 2
$ ./takror.sh -t nol salom 2>/dev/null; echo "kod: $?"
kod: 2
```

## "$@": передача аргументов без изменений {#passing-arguments}

Если скрипт должен передать свои аргументы другой команде, единственная правильная запись — `"$@"`: она передаёт каждый аргумент отдельным словом, точно как он был задан. `$*` (и `$@`) без кавычек делится по пробелам, превращает `*` в имена файлов и теряет пустой аргумент; а `"$*"` склеивает всё в одно слово.

```bash title="arg.sh"
#!/bin/bash
echo "1-usul:"; printf '  <%s>\n' "$@"
echo "2-usul:"; printf '  <%s>\n' $*
echo "3-usul:"; printf '  <%s>\n' "$*"
```

```terminal
$ chmod +x arg.sh
$ mkdir bosh && cd bosh && touch a.txt b.txt
$ ../arg.sh "qizil  olma" '*' ""
1-usul:
  <qizil  olma>
  <*>
  <>
2-usul:
  <qizil>
  <olma>
  <a.txt>
  <b.txt>
3-usul:
  <qizil  olma * >
$ cd ..
```

`"$@"` можно написать и как саму команду: первое слово станет именем команды, остальные — её аргументами.

## Как сохранить код завершения {#keeping-exit-status}

`$?` хранит код только **последней** команды — любая следующая команда, даже `echo`, заменяет его. После `команда && …` или `if команда; then …; fi` в `$?` тоже может оказаться не то значение, которого вы ждёте:

```terminal
$ false; echo "birinchi: $?"; echo "ikkinchi: $?"
birinchi: 1
ikkinchi: 0
$ if sh -c 'exit 7'; then echo ok; fi; echo "if dan keyin: $?"
if dan keyin: 0
$ if sh -c 'exit 7'; then echo ok; else echo "else ichida: $?"; fi
else ichida: 7
```

Поэтому, если код нужен, сохраните его в переменной в первой же строке после команды.

## Практический пример 2: запустить команду и назвать её код {#worked-example-wrapper}

```bash title="kod.sh"
#!/bin/bash
if (( $# == 0 )); then
  echo "foydalanish: $0 BUYRUQ [ARGUMENT...]" >&2
  exit 2
fi
"$@"
kod=$?
echo "chiqish kodi: $kod" >&2
exit "$kod"
```

```terminal
$ chmod +x kod.sh
$ ./kod.sh printf '[%s]\n' "bir  ikki" uch
[bir  ikki]
[uch]
chiqish kodi: 0
$ ./kod.sh sh -c 'exit 7'; echo "kod: $?"
chiqish kodi: 7
kod: 7
```

Два пробела внутри `"bir  ikki"` сохранились, а скрипт завершился с кодом самой команды.

## Цикл: проверка ограниченное число раз {#loops}

Часто действие нужно выполнить «не больше N раз и остановиться, как только есть результат». Внутри цикла `exit` останавливает скрипт, а `break` — только цикл:

```bash title="kut.sh"
#!/bin/bash
for (( i = 1; i <= 3; i++ )); do
  if [[ -e $1 ]]; then
    echo "$i-tekshiruv: $1 topildi"
    exit 0
  fi
  echo "$i-tekshiruv: $1 topilmadi"
  sleep 1
done
exit 1
```

```terminal
$ chmod +x kut.sh
$ ./kut.sh kod.sh; echo "kod: $?"
1-tekshiruv: kod.sh topildi
kod: 0
$ ./kut.sh mavjud-emas.txt; echo "kod: $?"
1-tekshiruv: mavjud-emas.txt topilmadi
2-tekshiruv: mavjud-emas.txt topilmadi
3-tekshiruv: mavjud-emas.txt topilmadi
kod: 1
```

## Частые ошибки {#common-mistakes}

- **Параметры читаются по позиции** (`$1` — это `-n`, `$2` — число). Когда приходит `-r -n 2` или `-n2`, скрипт ошибается.
- **Забыто `:` в начале строки** — `getopts` выводит своё сообщение и для параметра без значения тоже даёт `?`.
- **Забыто `shift $(( OPTIND - 1 ))`** — `$1` всё ещё указывает на параметр.
- **Значение не проверяется.** `-t nol` или `-t 0` для `getopts` не ошибка.
- **`$*` или `$@` без кавычек.** Аргумент с пробелами делится, `*` превращается в имена файлов.
- **Код берётся поздно.** После `echo` в `$?` — код `echo`.

## Итоги {#recap}

- `while getopts ':n:r' p; do case $p in …; esac; done`, затем `shift $(( OPTIND - 1 ))`.
- `?` — неизвестный параметр, `:` — не хватает значения (в тихом режиме).
- Передача аргументов: только `"$@"`.
- Сохраняйте код сразу: `kod=$?`, в конце `exit "$kod"`.

## Лабораторная {#labs}

В первой лабораторной вы напишете скрипт с параметрами. Во второй — скрипт, который запускает другую команду с её аргументами и действует в зависимости от её кода.

::lab{id=bash-getopts-head}

::lab{id=bash-retry}
