---
kind: lesson
course: BASH-101
module: 3
slug: getopts-argumentlarni-uzatish
locale: en
title: "Options and passing a command on: getopts, \"$@\" and loops"
summary: "Reading options such as -n N and -r with getopts, shift, passing arguments to another command unchanged with \"$@\", keeping a command's exit code, and a counting loop."
duration: 22m
level: 2
goals:
  - "Read options with and without a value, in any order, with getopts"
  - "Catch an unknown option and an option with its value missing, and end with a usage message"
  - "Explain how \"$@\" differs from $* and pass arguments to a command unchanged"
  - "Keep a command's exit code in a variable and end the script with that code"
  - "Repeat an action a limited number of times with a for (( )) loop"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Bourne Shell Builtins (getopts, shift, break, exit), Special Parameters, Looping Constructs", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
  - {title: "POSIX.1-2024: getopts", url: "https://pubs.opengroup.org/onlinepubs/9799919799/utilities/getopts.html"}
relatedLabs: [bash-getopts-head, bash-retry]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## What you need to know first {#prerequisites}

Arguments (`$1`, `$#`), `case`, `[[ =~ ]]`, `(( ))`, functions and exit codes (lessons 1, 2 and 4).

## How getopts works {#getopts}

The `-l` and `-n 5` in `ls -l` and `head -n 5` are options. Reading them by hand through `$1`, `$2` is awkward: the user may write `-r -n 5`, `-n5 -r` or `-rn 5`. Bash's builtin `getopts` command understands all of these forms.

Each time `getopts 'STRING' name` is called, it writes the letter of the next option into the variable `name`; when the options run out it returns a non-zero code, which is why it is used with `while`. The string lists the letters that are allowed; a `:` after a letter means “this option takes a value”, and the value goes into `OPTARG`. `OPTIND` is the position of the argument that will be read next.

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

Notice three things:

- **A `:` at the start of the string** turns on “silent” mode: `getopts` prints no messages itself. For an unknown option `p` is set to `?`, for an option whose value is missing it is set to `:`, and the letter itself is in `OPTARG`. You write the message.
- **`shift $(( OPTIND - 1 ))`** drops the options that have been read; after it `$1`, `$#` and `"$@"` mean only the remaining arguments. `shift N` moves the arguments N places to the left; `shift` alone moves them one place.
- `getopts` stops at the first argument that is not an option, or at `--`.

## Worked example 1: repeating a text {#worked-example-options}

`takror.sh [-t N] [-k] MATN...` prints the text N times (1 by default), in upper case with `-k`. On a wrong call: a usage message to stderr and code 2.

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

The `*)` branch of `case` catches both `?` and `:`. `getopts` only checks that an option is there; we check what its value means (a positive integer) ourselves, after the loop. `for (( i = 1; i <= N; i++ ))` is a counting loop: `i` goes from 1 up to N.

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

## "$@": passing arguments on unchanged {#passing-arguments}

When a script has to pass its arguments to another command, the only correct notation is `"$@"`: it gives each argument as a separate word, exactly as it was given. An unquoted `$*` (or `$@`) is split at spaces, turns `*` into file names and loses an empty argument; `"$*"` glues everything into one word.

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

`"$@"` can also stand as a command by itself: the first word becomes the command name and the rest become its arguments.

## Keeping the exit code {#keeping-exit-status}

`$?` holds the code of the **last** command only — any next command, even `echo`, replaces it. After `command && …` or `if command; then …; fi`, `$?` may not be the value you expect either:

```terminal
$ false; echo "birinchi: $?"; echo "ikkinchi: $?"
birinchi: 1
ikkinchi: 0
$ if sh -c 'exit 7'; then echo ok; fi; echo "if dan keyin: $?"
if dan keyin: 0
$ if sh -c 'exit 7'; then echo ok; else echo "else ichida: $?"; fi
else ichida: 7
```

So when you need the code, put it in a variable on the first line after the command.

## Worked example 2: run a command and report its code {#worked-example-wrapper}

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

The two spaces inside `"bir  ikki"` were kept, and the script ended with the command's own code.

## A loop: checking a limited number of times {#loops}

Often an action has to be done “at most N times, stopping as soon as there is a result”. Inside a loop, `exit` stops the script and `break` stops only the loop:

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

## Common mistakes {#common-mistakes}

- **Reading options by position** (`$1` is `-n`, `$2` is the number). When `-r -n 2` or `-n2` arrives, the script gets it wrong.
- **Forgetting the `:` at the start of the string** — `getopts` prints its own message and gives `?` for an option with a missing value as well.
- **Forgetting `shift $(( OPTIND - 1 ))`** — `$1` still points at an option.
- **Not checking the value.** `getopts` does not call `-t nol` or `-t 0` an error.
- **An unquoted `$*` or `$@`.** An argument with spaces is split, and `*` turns into file names.
- **Taking the code too late.** After `echo`, `$?` is the code of `echo`.

## Recap {#recap}

- `while getopts ':n:r' p; do case $p in …; esac; done`, then `shift $(( OPTIND - 1 ))`.
- `?` is an unknown option, `:` a missing value (in silent mode).
- Passing arguments on: only `"$@"`.
- Keep the code at once: `kod=$?`, and `exit "$kod"` at the end.

## Lab {#labs}

In the first lab you write a script with options. In the second you write a script that runs another command with its arguments and acts on its code.

::lab{id=bash-getopts-head}

::lab{id=bash-retry}
