---
kind: lesson
course: BASH-101
module: 1
slug: birinchi-skript-argumentlar
locale: en
title: "Your first script: arguments, quotes and the exit code"
summary: "How to create and run a Bash script, read its arguments, what quotes are for, how stdout differs from stderr, and what an exit code is."
duration: 15m
level: 1
goals:
  - "Create a script file, make it executable and run it"
  - "Read arguments with $1, $2, $# and $0"
  - "Explain how double quotes keep a value with spaces in one piece"
  - "Write an error message to stderr and end the script with the right exit code"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Shell Scripts, Positional Parameters, Special Parameters, Quoting, Exit Status, Redirections", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
relatedLabs: [bash-hello-args]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## What you need to know first {#prerequisites}

It is enough to be able to type commands in a terminal, to know simple commands such as `ls` and `cat`, and to save a file in a text editor (for example, `nano`). You do not need programming experience.

## What a script is {#what-is-a-script}

A script is a text file with commands that run one after another. If the first line of the file begins with the characters `#!`, the rest of the line names the program that runs the file. Here that is Bash: `#!/bin/bash`.

Create a file named `sanoq.sh` (`nano sanoq.sh`) and write this in it:

```bash title="sanoq.sh"
#!/bin/bash
echo "Skript nomi: $0"
echo "Argumentlar soni: $#"
echo "Birinchi: $1"
echo "Ikkinchi: $2"
```

A new file is a plain text file; you cannot run it as a command yet:

```terminal
$ ./sanoq.sh olma
bash: ./sanoq.sh: Permission denied
$ chmod +x sanoq.sh
$ ./sanoq.sh olma "qizil anor"
Skript nomi: ./sanoq.sh
Argumentlar soni: 2
Birinchi: olma
Ikkinchi: qizil anor
```

`chmod +x` gives the file permission to be executed. And `./` means “the file in this directory”: Bash looks for a command only in the directories listed in `PATH`, and the current directory is usually not one of them.

## Arguments {#arguments}

The words after the script's name are its arguments. Inside the script you read them through special names:

| Notation | Meaning |
|---|---|
| `$1`, `$2`, … | the first, second, … argument |
| `$#` | the number of arguments |
| `$0` | the name the script was called by |

In the example above, `"qizil anor"` is written in double quotes, so it reached the script as one argument. If no argument is given, `$1` is simply empty; there is no error:

```terminal
$ ./sanoq.sh
Skript nomi: ./sanoq.sh
Argumentlar soni: 0
Birinchi: 
Ikkinchi: 
```

## What quotes are for {#quoting}

After Bash puts in the value of a variable, it splits an unquoted result into words at the spaces. Inside double quotes (`"…"`) the value stays in one piece. `printf '<%s>\n'` prints each argument on its own line, so the difference is easy to see:

```terminal
$ ism="Vali   Aliyev"
$ printf '<%s>\n' $ism
<Vali>
<Aliyev>
$ printf '<%s>\n' "$ism"
<Vali   Aliyev>
```

Inside single quotes (`'…'`) every character stays as it is, `$` included. Inside double quotes `$` still works:

```terminal
$ echo 'Qiymat: $ism'
Qiymat: $ism
$ echo "Qiymat: $ism"
Qiymat: Vali   Aliyev
```

The rule is simple: write variables and arguments in double quotes almost always — `"$1"`, `"$ism"`.

## The exit code {#exit-status}

Every command returns a number from 0 to 255 when it ends: its exit code. 0 means success; any other number means failure. The code of the last command is in `$?`:

```terminal
$ true
$ echo $?
0
$ ls /yoq-katalog
ls: cannot access '/yoq-katalog': No such file or directory
$ echo $?
2
$ mavjud-emas
bash: mavjud-emas: command not found
$ echo $?
127
```

Bash returns 127 for a command that is not found, and 126 for a file that is found but cannot be executed (the `Permission denied` above is exactly that case). A script ends with a code of its own choice with `exit N`. Without `exit`, the script's code is the code of the last command it ran.

## stdout and stderr {#stdout-stderr}

A program has two output streams: stdout for the result and stderr for error messages. In a terminal both appear on the screen, but you can redirect them separately. `echo` writes to stdout; `>&2` sends its output to stderr:

```terminal
$ echo "natija"
natija
$ echo "xato xabari" >&2
xato xabari
$ ls /yoq-katalog 2>/dev/null
$ echo $?
2
```

In the last example `2>/dev/null` sent stderr “nowhere”: the message from `ls` did not appear, and the exit code was still 2. This separation matters: when another program reads your script's result, an error message must not get mixed into it.

## Worked example: a payment message {#worked-example}

The script takes exactly two arguments: a customer and an amount. With any other number of arguments it writes the usage rule to stderr and ends with code 2.

```bash title="tolov.sh"
#!/bin/bash
if [ "$#" -ne 2 ]; then
  echo "foydalanish: $0 MIJOZ SUMMA" >&2
  exit 2
fi
echo "Mijoz: $1, summa: $2"
```

`[ "$#" -ne 2 ]` is the condition “the number of arguments is not 2” (the next lesson covers conditions in detail). Try it:

```terminal
$ chmod +x tolov.sh
$ ./tolov.sh "Anvar Karimov" 5000
Mijoz: Anvar Karimov, summa: 5000
$ echo $?
0
$ ./tolov.sh Anvar Karimov 5000
foydalanish: ./tolov.sh MIJOZ SUMMA
$ echo $?
2
$ ./tolov.sh > natija.txt
foydalanish: ./tolov.sh MIJOZ SUMMA
$ wc -c < natija.txt
0
```

Without quotes, `Anvar Karimov 5000` is three arguments, so the script refused. The last two commands show that stdout and stderr are separate: stdout is redirected to `natija.txt`, yet the file is empty (0 bytes), because the message went to the screen through stderr.

## Common mistakes {#common-mistakes}

- **Forgetting `chmod +x`.** The result: `Permission denied`, code 126.
- **Not checking the argument.** Even with an empty `$1` the script runs and ends with code 0, and the caller does not notice the error.
- **Writing the error message to stdout.** Without `>&2` the message gets mixed with the result.
- **Leaving out the quotes.** Write `"$1"`, not `$1`, or a value with spaces is split.
- **No code after the error.** The `echo` after the error message succeeds, so the script can end with 0. On an error, give the code explicitly: `exit 1` or `exit 2`.

> [!NOTE]
> The author of a script decides what each code means; only 0 always means success. A common convention: 1 is a general error, 2 is incorrect usage. If the task names a code, return exactly that one.

## Recap {#recap}

- A script begins with `#!/bin/bash` and, after `chmod +x`, runs as `./name.sh`.
- `$1`, `$2` are the arguments, `$#` is how many there are, `$?` is the exit code of the last command.
- `"$1"` keeps the value in one piece.
- The result goes to stdout, an error message goes to stderr with `>&2`; on an error, `exit` with a non-zero code.

## Lab {#labs}

Now try this in a lab: you write your own script that uses its argument and ends with an error when it is called without one.

::lab{id=bash-hello-args}
