---
kind: lesson
course: BASH-101
module: 3
slug: pipeline-hisobot
locale: en
title: "Pipelines: a “top N” report from a log"
summary: "Building a report by joining small commands with |: selecting by field with awk, counting with sort and uniq -c, ordering with sort -n, limiting with head, and putting the output into the required form."
duration: 18m
level: 3
goals:
  - "Build a pipeline step by step and check the result of each step"
  - "Count repeated values with sort | uniq -c"
  - "Order by number with sort -n, -r and -k and control the order of equal values"
  - "Remove the extra spaces from the output of uniq -c and give the output an exact form"
  - "Test the right field exactly and end with code 0 even on empty input"
sources:
  - {title: "GNU Coreutils 9.11 Manual: sort invocation, uniq invocation, head invocation", url: "https://www.gnu.org/software/coreutils/manual/coreutils.html"}
  - {title: "GAWK: Effective AWK Programming (Fields, Regexp Usage, Arrays)", url: "https://www.gnu.org/software/gawk/manual/gawk.html"}
  - {title: "Bash Reference Manual (Edition 5.3): Pipelines", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
relatedLabs: [bash-log-top-ips]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: gawk, version: "5.3.2"}, {tool: coreutils, version: "9.11"}]
---
## What you need to know first {#prerequisites}

Fields in awk (`$1`, `$2`) and the condition `$N == "…"`, and a script that reads stdin (lesson 3).

## What a pipeline is {#pipeline}

The `|` character connects the stdout of the command on its left to the stdin of the command on its right. In this way you build a chain out of small commands that each do one job. The exit code of the chain is the code of the **last** command:

```terminal
$ false | true; echo $?
0
$ true | false; echo $?
1
```

As an example we take an action log: a time, a user, an action, a result and an optional comment.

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

The question: which two users have the most failed (`FAIL`) actions? We print the answer as `USER: COUNT`.

## Step 1: the right lines and the right field {#filter}

The result is in the fourth field. awk tests that field exactly and prints only the user name:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log
vali
ali
vali
soli
vali
ali
```

Be careful when you count fields: awk splits a line at spaces only and knows nothing about brackets or quotes. For example, `[21/Dec/2026 10:00]` is two fields, and so is `"GET /x"`. With an unfamiliar format, number the fields first:

```terminal
$ echo 'ali [21/Dec/2026 10:00] "GET /x" 200' | awk '{ for (i = 1; i <= NF; i++) print i": "$i }'
1: ali
2: [21/Dec/2026
3: 10:00]
4: "GET
5: /x"
6: 200
```

When a field has to match a shape rather than one exact value, the `~` operator matches the field against a regular expression: `$4 ~ /^FA/` means “the fourth field starts with `FA`”. Here `^` and `$` are the start and the end of the field.

## Step 2: counting {#count}

`uniq -c` counts how many times each line occurs, but it merges only identical lines that are **next to each other**. That is why `sort` has to come before it:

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

## Step 3: ordering and limiting {#sort-and-limit}

`sort` normally compares lines as text; `-n` orders by number and `-r` reverses the order. The difference:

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

`head -n N` keeps the first N lines (or as many as there are, if fewer):

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c | sort -rn | head -n 2
      3 vali
      2 ali
```

**What if the numbers are equal?** As a last resort, `sort` compares lines whose keys came out equal by the whole line, and `-r` affects that comparison too. `-k1,1nr` means “the first field only, as a number, reversed”; with a second key you set the order of equal lines yourself:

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

If the task does not state the order of equal values, it does not matter; if it does, write the keys out explicitly.

## Step 4: the form of the output {#format}

`uniq -c` right-aligns the number and puts spaces in front of it. When another program reads the result, or an exact form is required, those spaces get in the way. A final awk puts the fields together again:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c | sort -rn | head -n 2 | awk '{ print $2 ": " $1 }'
vali: 3
ali: 2
```

In awk, `print $1, $2` puts one space between the fields, while `print $2 ": " $1` joins the parts exactly as written.

## Worked example: the script {#worked-example}

You can write a long pipeline with a new line after each `|`:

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

With one matching line, one line is printed; with none, nothing is printed and the code is 0: none of the commands in the chain treats empty input as an error.

## Common mistakes {#common-mistakes}

The most common mistake is to search the whole line with `grep` instead of testing a field. `grep FAIL` also takes the `OK` lines whose comment contains the word `FAIL`, and spoils the count:

```terminal
$ grep FAIL amallar.log | awk '{ print $2 }' | sort | uniq -c | sort -rn
      3 vali
      2 gani
      2 ali
      1 soli
```

`gani` has no failed action at all, yet he is in the list, and in second place. In addition, `grep` ends with code 1 when it finds nothing. Other mistakes:

- **`uniq -c` without `sort`.** Every line is counted separately.
- **`sort -r` (without `-n`).** The number 9 comes out “greater” than 10.
- **Leading spaces** are not removed, so the result does not have the expected form.
- **A wrong field number.** Spaces inside brackets or quotes split a field too: count and check.

## Recap {#recap}

- The pattern: `awk 'condition { print field }' | sort | uniq -c | sort -rn | head -n N | awk '{ … }'`.
- Run each step separately and look at its result — that shows you where the error is.
- Put the condition on one exact field, not on the whole line.
- `sort` before `uniq -c`; `sort -n` for numbers; fix the form at the end.

## Lab {#labs}

In the lab you produce a report like this from a web server's access log: you work out which field you need, then count and order.

::lab{id=bash-log-top-ips}
