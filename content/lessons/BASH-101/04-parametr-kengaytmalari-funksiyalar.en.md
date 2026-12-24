---
kind: lesson
course: BASH-101
module: 2
slug: parametr-kengaytmalari-funksiyalar
locale: en
title: "Cutting and checking strings: parameter expansion and functions"
summary: "How to cut the start or the end off a string with ${…}, change letter case, handle edge cases, and move a check into a function that tests shape and range separately."
duration: 20m
level: 2
goals:
  - "Take the part of a string you need with ${x#…}, ${x##…}, ${x%…}, ${x%%…}"
  - "Change letter case with ${x,,} and ${x^^}"
  - "Handle the edge cases separately: no separator, or a separator at the start of the string"
  - "Write a function and use its exit code in if"
  - "Check the shape of a value with a regex and its range with arithmetic"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Shell Parameter Expansion, Shell Functions, Here Strings, Bash Builtins (read, local)", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
  - {title: "GNU Grep Manual", url: "https://www.gnu.org/software/grep/manual/grep.html"}
relatedLabs: [bash-lowercase-ext, bash-valid-ipv4]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: grep, version: "3.12"}]
---
## What you need to know first {#prerequisites}

Reading line by line with `while IFS= read -r qator`, `[[ … =~ … ]]`, `(( ))` and `10#` (lessons 2 and 3).

## Cutting the start and the end off a string {#trimming}

Notations of the form `${name…}` give you a changed value of a variable without any outside command (the variable itself does not change). The four basic forms cut off the part that matches a pattern:

| Notation | What it cuts |
|---|---|
| `${x#pattern}` | from the start, the shortest match |
| `${x##pattern}` | from the start, the longest match |
| `${x%pattern}` | from the end, the shortest match |
| `${x%%pattern}` | from the end, the longest match |

In a pattern, `*` stands for any sequence of characters:

```terminal
$ yol=/var/log/nginx/access.log.gz
$ echo "${yol##*/}"
access.log.gz
$ echo "${yol%/*}"
/var/log/nginx
$ echo "${yol%%.*}"
/var/log/nginx/access
$ echo "${yol#*.}"
log.gz
```

`##*/` cuts everything up to the last `/` — the file name is left. And `%/*` cuts from the last `/` on — the directory is left. To remember which is which: on a US keyboard `#` is to the left of `$` (the start side) and `%` is to the right (the end side).

## Letter case and other forms {#case-and-more}

```terminal
$ s="Salom Dunyo"
$ echo "${s,,}"
salom dunyo
$ echo "${s^^}"
SALOM DUNYO
$ echo "${#s}"
11
$ unset port
$ echo "${port:-8080}"
8080
```

`${s,,}` makes every letter lower case, `${s^^}` upper case; `${#s}` is the length; `${port:-8080}` gives `8080` when the variable is empty or not set.

## Edge cases {#edge-cases}

If the pattern does not match, nothing is cut and the value comes back **whole**. If the separator is at the start of the string, the part before it is empty:

```terminal
$ q="izoh qatori"
$ echo "[${q%%=*}] [${q#*=}]"
[izoh qatori] [izoh qatori]
$ q="=qiymat"
$ echo "[${q%%=*}] [${q#*=}]"
[] [qiymat]
$ q="TOKEN=a=b"
$ echo "[${q%%=*}] [${q#*=}]"
[TOKEN] [a=b]
```

So check two things before you cut: whether the separator is there at all (`[[ $q == *=* ]]`) and whether the part you need is not empty (`[[ -n … ]]`).

## Worked example 1: a key in lower case {#worked-example-keys}

A settings file has `KEY=value` lines. We turn only the key (the part before the first `=`) into lower case; the value and the lines without `=` must not change.

```text title="sozlama.txt"
DB_HOST=Baza.Ichki
Max Ulanish=20
TOKEN=a=b=C
izoh qatori
=qiymat
```

```bash title="kalit.sh"
#!/bin/bash
while IFS= read -r qator; do
  kalit=${qator%%=*}
  if [[ $qator == *=* && -n $kalit ]]; then
    qiymat=${qator#*=}
    printf '%s=%s\n' "${kalit,,}" "$qiymat"
  else
    printf '%s\n' "$qator"
  fi
done
```

```terminal
$ chmod +x kalit.sh
$ ./kalit.sh < sozlama.txt
db_host=Baza.Ichki
max ulanish=20
token=a=b=C
izoh qatori
=qiymat
```

`IFS= read -r` takes the line together with its spaces. `printf '%s\n'` always prints it as it is, whereas `echo` takes a line such as `-n` for an option of its own.

## Functions {#functions}

A function is a named group of commands. Like a script, it takes arguments (`$1`, `$2`, `$#`) and returns an exit code: the code of the last command it ran, or `return N`. So you can use a function directly in `if`:

```terminal
$ katta() { echo "${1^^}"; }
$ katta salom
SALOM
$ kichikmi() { (( $1 < 10 )); }
$ kichikmi 4; echo $?
0
$ kichikmi 40; echo $?
1
$ if kichikmi 7; then echo "kichik son"; fi
kichik son
```

Variables inside a function are normally shared with the whole script. `local` makes a variable visible only inside that function:

```terminal
$ f() { local x=ichki; y=ozgardi; }
$ x=asl; y=asl; f; echo "$x $y"
asl ozgardi
```

## Worked example 2: picking out valid times {#worked-example-times}

From the input lines we print only valid times of the form `HOUR:MINUTE`: hours 0–23, minutes 0–59.

```text title="vaqtlar.txt"
09:45
24:00
7:05
23:59
12:60
08:09
12:30:15
9.45
```

Checking the shape alone is not enough — `grep -E` also accepts `24:00` and `12:60`:

```terminal
$ grep -E '^[0-9]{1,2}:[0-9]{2}$' vaqtlar.txt
09:45
24:00
7:05
23:59
12:60
08:09
```

So the check has two steps: first the shape, then the range.

```bash title="vaqt.sh"
#!/bin/bash
togri_vaqt() {
  local soat daqiqa
  [[ $1 =~ ^[0-9]{1,2}:[0-9]{2}$ ]] || return 1
  IFS=: read -r soat daqiqa <<< "$1"
  (( 10#$soat <= 23 && 10#$daqiqa <= 59 ))
}

while IFS= read -r qator; do
  if togri_vaqt "$qator"; then
    printf '%s\n' "$qator"
  fi
done
exit 0
```

`IFS=: read` splits the string at the colon. Without `10#`, `08` and `09` would be read as octal numbers and give an error. The last command of the function is `(( … ))`, so its result becomes the function's exit code.

```terminal
$ chmod +x vaqt.sh
$ ./vaqt.sh < vaqtlar.txt
09:45
7:05
23:59
08:09
$ printf 'salom\n25:00\n' | ./vaqt.sh; echo "kod: $?"
kod: 0
```

When there is no valid line at all, the script prints nothing and ends with code 0.

## Common mistakes {#common-mistakes}

- **Mixing up `#` and `##` (or `%` and `%%`).** With several separators the result differs: for `TOKEN=a=b`, `${q#*=}` is `a=b` and `${q##*=}` is `b`.
- **Forgetting the case with no separator.** `${q#*=}` returns the whole string, and the script takes it for the “value”.
- **Changing the whole string.** `tr 'A-Z' 'a-z'` or `${qator,,}` lowers every letter, not only the part you need.
- **Checking the shape only.** The regex `[0-9]{1,3}` also accepts 999: check the range separately with `(( ))`.
- **A dot in a regex.** `.` means any character; when you need a real dot, write `\.`.
- **`[[ … ]] && command` at the end of a loop.** If the condition is false on the last line, the script ends with code 1. Use `if`, or write `exit 0` at the end.

## Recap {#recap}

- `#`/`##` cut from the start, `%`/`%%` from the end; one character is the shortest match, two the longest.
- If the pattern does not match, the value does not change: check first that the separator is there.
- Move the check into a function: its exit code is a ready-made condition for `if`.
- Shape with a regex, range with `(( 10#… ))`.

## Lab {#labs}

In the first lab you change one part of a string; in the second you pick out lines by shape and range.

::lab{id=bash-lowercase-ext}

::lab{id=bash-valid-ipv4}
