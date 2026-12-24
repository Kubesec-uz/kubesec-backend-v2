---
kind: lesson
course: BASH-101
module: 3
slug: jq-bilan-json
locale: en
title: "Filtering JSON with jq"
summary: "jq filters: going through the elements of an array, selecting with select, a boolean versus a text, missing fields, searching inside an array, and ending the script with the right code on broken JSON."
duration: 22m
level: 3
goals:
  - "Take the field you need from the elements of an array with .[] , .field and | in jq"
  - "Select elements by a condition with select and print plain text with -r"
  - "Compare exactly, minding the difference between true and \"true\" and between a number and a text"
  - "Handle a missing field without errors using // and []?"
  - "Act on jq's exit code and end the script with your own message and code"
sources:
  - {title: "jq 1.8 Manual", url: "https://jqlang.org/manual/v1.8/"}
  - {title: "Bash Reference Manual (Edition 5.3): Command Substitution, Conditional Constructs", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
relatedLabs: [bash-jq-admins]
lastChecked: 2026-12-23
toolVersions: [{tool: jq, version: "1.8.2"}, {tool: bash, version: "5.3.9"}]
---
## What you need to know first {#prerequisites}

Writing a script that reads stdin, `if`, exit codes and stderr (lessons 1–3). The structure of JSON: an object `{…}`, an array `[…]`, a string, a number, `true`/`false`/`null`.

## A jq filter {#filters}

`jq` reads JSON, applies a **filter** to it and prints the result. For the examples, create a list of services. The data is “uneven” on purpose: in one place the port is written as text, in another `debug` is text, and one service has no `labels` at all — real data is like that too.

```json title="xizmatlar.json"
[
  {"name": "web", "port": 443, "debug": false, "labels": ["public", "frontend"]},
  {"name": "api", "port": 8080, "debug": "false", "labels": ["internal"]},
  {"name": "ssh-gw", "port": 22, "debug": false},
  {"name": "metrics", "port": "80", "debug": true, "labels": ["internal-only"]},
  {"name": "dns", "port": 53, "debug": false, "labels": ["internal", "core"]}
]
```

The filters you need most:

| Filter | Meaning |
|---|---|
| `.` | the input itself |
| `.[]` | each element of an array as a separate result |
| `.name` | the `name` field of an object; `null` if there is no such field |
| `select(condition)` | passes the element on if the condition is true, otherwise prints nothing |

Filters are joined with `|`: each result of the filter on the left becomes the input of the one on the right.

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

A filter is written in single quotes (so that Bash leaves the `"…"` and `$` inside it alone). `-r` prints a string without JSON quotes, as plain text — for a script's result that is almost always what you need.

## A true value and exactly true {#truthiness}

In jq only `false` and `null` count as “false”; everything else is true, the text `"false"` included. That is why `select(.debug)` and `select(.debug == true)` give different results:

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

In `api`, `debug` is a text (`string`), not a boolean. `==` compares the type as well: a string is never equal to a number or to a boolean. `"\(…)"` puts the result of an expression into a string; `type` names the type of a value.

Numbers have the same trap. jq can order values of different types too, and in that order any string is “greater” than any number:

```terminal
$ jq -r '.[] | select(.port < 1024) | .name' xizmatlar.json
web
ssh-gw
dns
$ jq -r '.[] | select(.port > 1024) | .name' xizmatlar.json
api
metrics
```

The port of `metrics` is `"80"`, a text, so it came out as “greater than 1024”. You can demand the type explicitly: `(.port | type) == "number" and .port < 1024`. Conditions are combined with `and`, `or`, `not`.

## A missing field {#missing-fields}

`ssh-gw` has no `labels`, so `.labels` is `null`. You cannot go through `null` as if it were an array:

```terminal
$ jq -r '.[] | select(.labels[] == "internal") | .name' xizmatlar.json
api
jq: error (at xizmatlar.json:7): Cannot iterate over null (null)
$ echo $?
5
```

There are two solutions. `a // b` means “`a`, but `b` if that is `null` or `false`”: `(.labels // [])` turns a missing list into an empty one. And `.labels[]?` gives no error on a value that cannot be gone through; it simply prints nothing:

```terminal
$ jq -c '.[] | (.labels // [])' xizmatlar.json
["public","frontend"]
["internal"]
[]
["internal-only"]
["internal","core"]
```

(`-c` prints each result on one line.)

## Searching inside an array {#searching-arrays}

There are two ways to test whether an array holds exactly this value: `index("x")` gives the position of the element in the array (`null` if it is not found), and `any(generator; condition)` returns `true` if at least one of the results meets the condition.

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

> [!WARNING] contains does not compare exactly
> According to the manual, for strings `contains` means “is contained in” (a substring), which is why `"internal-only"` matched as well. For exact equality use `index(…) != null` or `any(…; . == …)`. And apply `index` to an **array** only: on a string it searches for a substring too.

## Errors and the exit code {#errors}

If the input is broken, jq writes a message to stderr and ends with a non-zero code. An empty array is not an error:

```terminal
$ echo '[{"name": "web"' | jq -r '.[].name'; echo "kod: $?"
jq: parse error: Unfinished JSON term at EOF at line 2, column 0
kod: 5
$ echo '[]' | jq -r '.[].name'; echo "kod: $?"
kod: 0
```

The 5 here is the value we observed in this version (jq 1.8.2); the manual's passage on exit codes describes only the codes 0, 2 and 3 and the `-e` option. So in a script rely on “0 or not 0”, not on the exact number, and return to the caller a code that you set yourself.

## Worked example: privileged ports {#worked-example}

The task: print, as `NAME PORT`, the services whose port is a **number** below 1024 and that do **not** have the label `internal`. If the JSON cannot be read: empty stdout, a message to stderr, code 3.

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

`natija=$(…)` collects jq's output in a variable; the exit code of the assignment is the code of the command inside it, so you can test it with `if !`. The result is collected in full first and printed afterward, so nothing reaches stdout even when jq hits an error halfway.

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

`dns` (port 53) did not come out because it is `internal`, and `metrics` did not because its port is a text.

## Common mistakes {#common-mistakes}

- **`select(.field)`** — `"false"`, `"true"`, `0` and the empty string are all true. When you need a boolean, write `== true`.
- **Forgetting a missing field.** `.labels[]` gives an error on `null` and jq stops: use `// []` or `[]?`.
- **A similar name.** `contains`, `test` and `index` on a string find a substring: `internal-only` is not `internal`.
- **Forgetting `-r`** — the result is printed in quotes.
- **Returning jq's code unchanged.** If the task names an exact code, set it yourself with `exit`.
- **A partial result.** Before the error, jq has already printed what it found (like `api` above): collect the output in a variable first.

## Recap {#recap}

- `jq -r '.[] | select(condition) | .field'` is the basic pattern.
- `== true` tests for the boolean itself; a string equals neither a number nor `true`.
- `// []` and `[]?` protect you from a missing field; an exact search in an array is `index(…) != null` or `any(…)`.
- Check jq's code and end the script with your own.

## Lab {#labs}

In the lab you write a script that picks from a JSON list the elements that meet several conditions and correctly rejects broken input.

::lab{id=bash-jq-admins}
