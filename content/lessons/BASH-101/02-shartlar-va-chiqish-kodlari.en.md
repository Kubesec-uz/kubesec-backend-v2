---
kind: lesson
course: BASH-101
module: 1
slug: shartlar-va-chiqish-kodlari
locale: en
title: "Conditions: if, [[ ]], regex and arithmetic"
summary: "How if works, string and regex tests inside [[ ]], numbers inside (( )), case, and checking the input so that the script ends with the right code when it is wrong."
duration: 18m
level: 1
goals:
  - "Explain that if acts on the exit code of a command"
  - "Compare strings inside [[ ]] and check the shape of a value with =~"
  - "Write arithmetic and comparisons inside (( ))"
  - "Avoid the error caused by a number with a leading zero (08)"
  - "On bad input, write a message to stderr and end with the given code"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Conditional Constructs, Shell Arithmetic, Bash Conditional Expressions", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
relatedLabs: [bash-even-odd]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## What you need to know first {#prerequisites}

The topics of the previous lesson: running a script, `$1` and `$#`, quotes, `$?` and `exit`, writing a message to stderr with `>&2`.

## if looks at the exit code {#if-and-exit-status}

What follows `if` is not a condition but a **command**. If the command ends with code 0, the `then` part runs; otherwise the `else` part runs. For example, `grep -q` prints nothing and reports only through its code whether it found something:

```terminal
$ if grep -q student /etc/passwd; then echo "bor"; else echo "topilmadi"; fi
bor
$ if grep -q mehmon /etc/passwd; then echo "bor"; else echo "topilmadi"; fi
topilmadi
```

`[[ … ]]` and `(( … ))` are commands of the same kind: they evaluate a condition and end with code 0 if it is true and with code 1 if it is false.

## [[ ]]: testing strings {#double-brackets}

```terminal
$ [[ olma == olma ]]; echo $?
0
$ [[ olma == anor ]]; echo $?
1
$ n=""
$ [[ -z $n ]]; echo $?
0
$ [[ -n $n ]]; echo $?
1
```

| Notation | True when |
|---|---|
| `[[ $a == "$b" ]]` | the strings are the same |
| `[[ $a != "$b" ]]` | the strings differ |
| `[[ -z $a ]]` | the string is empty |
| `[[ -n $a ]]` | the string is not empty |
| `[[ -e file ]]` | the file exists |
| `[[ ! condition ]]` | the condition is false |

Inside `[[ ]]` a variable is not split into words, so an empty value causes no error either. In the old `[ ]` command, an unquoted empty variable leads to a syntax error:

```terminal
$ [ $n = abc ]; echo $?
bash: [: =: unary operator expected
2
$ [ "$n" = abc ]; echo $?
1
```

> [!NOTE]
> If the right side of `==` is written without quotes, it is read as a pattern: `[[ olma == o* ]]` is true. For an exact comparison, put the right side in quotes: `[[ $a == "$b" ]]`.

## Checking the shape with =~ {#regex}

The `=~` operator matches the string on the left against the extended regular expression (POSIX ERE) on the right. `^` is the start of the string, `$` is its end, `[0-9]+` is one or more digits, and `-?` means “a minus sign may or may not be there”:

```terminal
$ for v in 42 -7 4.5 12a - 007; do if [[ $v =~ ^-?[0-9]+$ ]]; then echo "$v: butun son"; else echo "$v: butun son emas"; fi; done
42: butun son
-7: butun son
4.5: butun son emas
12a: butun son emas
-: butun son emas
007: butun son
```

Without `^` and `$` it is enough for the expression to match any part of the string — this is the most common mistake. The second fine point: write the regex without quotes, because a quoted part is matched as plain text:

```terminal
$ [[ abc123 =~ [0-9]+ ]]; echo $?
0
$ [[ abc123 =~ ^[0-9]+$ ]]; echo $?
1
$ [[ 42 =~ "^[0-9]+$" ]]; echo $?
1
```

## (( )): working with numbers {#arithmetic}

`$(( … ))` evaluates an expression and puts in its result; `(( … ))` is used as a condition: if the result is not zero, the code is 0 (true). Inside, you do not have to write `$` before a variable name. Bash works with integers only:

```terminal
$ echo $(( 7 + 5 )) $(( 7 / 2 )) $(( 7 % 2 ))
12 3 1
$ a=15
$ (( a > 10 )); echo $?
0
$ (( a % 2 == 0 )); echo $?
1
```

`%` is the remainder of a division. The comparison operators are `<`, `<=`, `>`, `>=`, `==`, `!=`.

> [!WARNING] 08 is not an octal number
> In Bash arithmetic, a number with a leading zero is read as octal. `08` and `09` contain a digit that octal does not have, so you get an error. The prefix `10#` forces the number to be read as decimal.

```terminal
$ echo $(( 010 + 1 ))
9
$ echo $(( 08 + 1 ))
bash: 08: value too great for base (error token is "08")
$ echo $(( 10#08 + 1 ))
9
```

It also goes wrong when something that is not a number reaches the arithmetic: `4.5` gives an error, and a word made of letters is taken as a variable name and (if there is no such variable) becomes 0. So **check the shape with `=~` first, then calculate**.

## case: one of several variants {#case}

`case` compares a value with patterns in turn and runs the first branch that matches. `|` means “or”, `*` means every other case:

```terminal
$ for j in ha H yoq balki; do case $j in ha|H) echo "$j: rozi" ;; yoq) echo "$j: rozi emas" ;; *) echo "$j: tushunarsiz" ;; esac; done
ha: rozi
H: rozi
yoq: rozi emas
balki: tushunarsiz
```

## Worked example: an age group {#worked-example}

The script takes an age (a non-negative integer) and names the group: under 7 is `kichik`, under 18 is `maktab`, the rest is `katta`. On any other input stdout stays empty, the message goes to stderr and the code is 2.

```bash title="yosh.sh"
#!/bin/bash
if [[ ! ${1-} =~ ^[0-9]+$ ]]; then
  echo "xato: yosh raqamlardan iborat butun son, masalan: $0 12" >&2
  exit 2
fi
yosh=$(( 10#$1 ))

if (( yosh < 7 )); then
  echo "kichik"
elif (( yosh < 18 )); then
  echo "maktab"
else
  echo "katta"
fi
```

`${1-}` means “`$1`, or an empty string if it was not given”. An empty string does not match the regex, so a call without arguments is caught by the same check. And `10#$1` reads input such as `08` as a decimal number.

```terminal
$ chmod +x yosh.sh
$ ./yosh.sh 5
kichik
$ ./yosh.sh 08
maktab
$ ./yosh.sh 18; echo "kod: $?"
katta
kod: 0
$ ./yosh.sh 4.5; echo "kod: $?"
xato: yosh raqamlardan iborat butun son, masalan: ./yosh.sh 12
kod: 2
$ ./yosh.sh; echo "kod: $?"
xato: yosh raqamlardan iborat butun son, masalan: ./yosh.sh 12
kod: 2
$ ./yosh.sh -3 2>/dev/null; echo "kod: $?"
kod: 2
```

In the last command stderr is hidden: nothing is on the screen, so on bad input the script wrote nothing to stdout.

## Common mistakes {#common-mistakes}

- **Arithmetic without a check.** Something like `(( $1 % 2 ))` treats `abc` as 0, and on `4.5` it prints an error message and carries on. The script then gives a wrong answer and ends with code 0.
- **A regex without `^` and `$`.** `[[ $1 =~ [0-9]+ ]]` also accepts `12a`.
- **A regex in quotes.** `"^[0-9]+$"` is searched for as plain text.
- **`08` and `09`.** The regex accepts them as valid numbers, but arithmetic gives an error: add `10#`, or test the number as a string without calculating (for example, its last character with `case`).
- **A negative number and `10#`.** `10#-8` gives an error: take the minus sign off first.
- **Writing the error message to stdout**, or forgetting the code in `exit`.

## Recap {#recap}

- `if` looks at a command's exit code; `[[ ]]` and `(( ))` are commands too.
- Check the shape of a value with `[[ $x =~ ^…$ ]]` and numbers with `(( ))`.
- Check first, calculate second; on bad input, a message to stderr and `exit` with the right code.
- Watch out for numbers with a leading zero: `10#`.

## Lab {#labs}

In the lab you write a script that answers a question about a number and rejects bad input.

::lab{id=bash-even-odd}
