---
kind: lesson
course: BASH-101
module: 2
slug: stdin-read-awk
locale: en
title: "Reading input line by line: read and awk"
summary: "How a script reads stdin, how while read splits a line into fields, counting and summing by field with awk, and two traps of grep -c."
duration: 20m
level: 1
goals:
  - "Give data to a script through stdin and read it with while read -r"
  - "Split a line into fields at a comma or another separator with IFS"
  - "Compare a field exactly in awk, count lines and sum a column"
  - "Pass a Bash variable to awk with -v"
  - "Return the right result and code 0 even when nothing is found"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Redirections, Bash Builtins (read), Word Splitting, Pipelines", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GAWK: Effective AWK Programming (Fields, Field Separators, Options, BEGIN/END, Built-in Variables)", url: "https://www.gnu.org/software/gawk/manual/gawk.html"}
  - {title: "GNU Grep Manual: Exit Status, General Output Control", url: "https://www.gnu.org/software/grep/manual/grep.html"}
relatedLabs: [bash-count-errors, bash-csv-total]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: gawk, version: "5.3.2"}, {tool: grep, version: "3.12"}]
---
## What you need to know first {#prerequisites}

Writing and running a script, `if`, `[[ ]]`, `$(( ))` and exit codes (the previous two lessons).

## Stdin: giving data to a script {#stdin}

Many commands read standard input (stdin) when they get no file name. `<` connects a file to stdin, and `|` connects the output of the previous command. For the examples, create a job log: each line has a job name, its state, its duration (in seconds) and a comment.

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

Commands inside a script inherit the script's stdin. So if `wc -l` or `awk '…'` is written in the script without a file name, then in a call such as `./skript.sh < ishlar.log` that command reads exactly this file.

## while read: reading in Bash itself {#while-read}

`read` reads one line from stdin, splits it into words and hands them out to variables; the words left over go to the last variable. When the lines run out, `read` returns a non-zero code and `while` stops:

```terminal
$ while read -r ish holat soniya izoh; do echo "$ish -> $holat"; done < ishlar.log
backup -> OK
deploy -> FAILED
report -> OK
FAILED-alert -> OK
backup -> FAILED
```

Always write `-r`: without it `read` treats a backslash (`\`) as a special character and damages the text.

The `IFS` variable sets which characters split the words (normally space, tab and newline). You can change it for a single `read` only:

```terminal
$ IFS=, read -r a b c <<< "Aziza Karimova,k1,70"; echo "[$a] [$b] [$c]"
[Aziza Karimova] [k1] [70]
$ read -r a b c <<< "Aziza Karimova,k1,70"; echo "[$a] [$b] [$c]"
[Aziza] [Karimova,k1,70] []
```

`<<<` gives the string on its right to the command's stdin. To take a line whole, without splitting it, write `while IFS= read -r qator`.

## awk: working with fields {#awk-fields}

`awk` splits every line into fields: `$1` is the first field, `$2` the second, `$0` the whole line, `NF` the number of fields, `NR` the line number. A program is made of `condition { action }` pairs; with no action, a line that matches the condition is printed:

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

An awk program is written in single quotes, so that awk, not Bash, reads `$2`. `$2 == "FAILED"` compares the field **exactly**: neither the `report` line, whose comment contains the word `FAILED`, nor the job named `FAILED-alert` came out.

Counting takes a variable and an `END` block. `END` runs once, after all the lines have been read:

```terminal
$ awk '$2 == "FAILED" { n++ } END { print n }' ishlar.log
2
$ awk '$2 == "XATO" { n++ } END { print n }' ishlar.log

$ awk '$2 == "XATO" { n++ } END { print n + 0 }' ishlar.log
0
```

In awk a variable that has no value equals the empty string, and zero when converted to a number. So when no line matches, `print n` prints an empty line and `print n + 0` prints `0`.

## Two traps of grep -c {#grep-count}

`grep -c` counts the matching lines, but it searches the whole line, not a field. In addition, when no line is found, `grep` ends with code 1:

```terminal
$ grep -c FAILED ishlar.log
4
$ grep -c XATO ishlar.log; echo "kod: $?"
0
kod: 1
```

The first result is wrong (two jobs really failed). In the second the number is right, but if this is the last command of a script, the script also ends with code 1. `grep -c XATO || true` fixes that; the field problem remains.

## CSV: a separator and a value from outside {#csv}

```text title="baholar.csv"
talaba,guruh,ball
Aziza,k1,80
Bekzod,k10,95
Aziza Karimova,k1,70
Dilshod,k2,60
```

`-F,` tells awk that the fields are separated by commas. `NR > 1` skips the first line (the header). And `-v name=value` gives an awk variable a value before the program starts — this is the right way to pass a Bash variable to awk:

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

Why did the third command give 0? Inside single quotes Bash does not replace `$g`, and awk reads it as the text `"$g"`. The last command shows one more trap: the text `k1` is also inside `k10`.

## Worked example: two solutions {#worked-example}

**The first script** counts the failed jobs with a Bash loop:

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

**The second script** uses awk to sum the points of the group given as its argument:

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

`/dev/null` is empty input. On empty input and when “nothing was found”, both scripts print `0` and end with code 0: the `echo` after the loop and awk's `END` block always run.

## Common mistakes {#common-mistakes}

- **Searching the whole line instead of a field.** `grep WORD` finds the word anywhere in the line. Compare the field with `$2 == "…"` or `[[ $holat == … ]]`.
- **A partial match of a name.** `grep "^Aziza"` also takes the line `Aziza Karimova`, and `$2 ~ /k1/` also takes `k10`; `==` compares exactly.
- **A Bash variable inside single quotes.** Use `-v`.
- **Forgetting the header.** In awk, `NR > 1`; in a Bash loop, one `read -r sarlavha` before the loop.
- **An empty result.** `print s` gives an empty line, `print s + 0` gives `0`.
- **A loop inside a pipeline.** In `cat file | while read …; do son=…; done` the loop runs in a separate process (a subshell), and after the loop `son` still has its old value. If the script reads stdin, or you write `done < file`, there is no such problem.

## Recap {#recap}

- A command written without a file name reads the script's stdin.
- `while read -r a b c` splits a line into fields; the separator is in `IFS`.
- awk: `-F` is the separator, `-v` a value from outside, `$N == "…"` an exact comparison, `END { print n + 0 }` the result.
- `grep -c` searches the whole line and ends with code 1 when it finds nothing.

## Lab {#labs}

Two labs build on this lesson: in the first you count log lines by a field, in the second you sum a CSV column.

::lab{id=bash-count-errors}

::lab{id=bash-csv-total}
