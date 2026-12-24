# BASH-101: verification log (step 21, W5, track bash-scripting)

Date: 2026-12-23. Nothing here is published; all files are drafts.

## How the commands were run

- Environment: `/home/neo/code/Kubesec/.work/step21/env/labsh` (image `localhost/kubesec/lab-k8s:s21`, user
  `student`, no internet, no cluster used, so no `flock`).
- Tools the image printed: GNU bash 5.3.9(1)-release, GNU Awk 5.3.2 (`awk` is a link to `gawk`),
  GNU grep 3.12, GNU sed 4.10, GNU coreutils 9.11 (`sort`, `uniq`, `head`, `tac`, `wc`, `printf` ...),
  jq-1.8.2. `/bin/sh` is BusyBox. `nano`, `vi` and `vim` exist. `LANG=C.UTF-8`.
- Exploration scripts (first runs, more cases than the lessons show): `env/work/bash/l1.sh` ... `l7.sh`.
- Final check: `env/work/bash/verify.py <lesson.md>`. It writes every code block that has a
  `title="..."` into a fresh directory, runs every `$ ` line of every `terminal` block, in order, in ONE
  `labsh --dir` bash session (stderr merged into stdout, as on a terminal), and compares the output with the
  lines shown in the lesson, character for character. Result for the final files, all three languages:

| Lesson | Commands | Mismatches |
|---|---|---|
| 01-birinchi-skript-argumentlar | 26 | 0 |
| 02-shartlar-va-chiqish-kodlari | 28 | 0 |
| 03-stdin-read-awk | 23 | 0 |
| 04-parametr-kengaytmalari-funksiyalar | 31 | 0 |
| 05-getopts-argumentlarni-uzatish | 24 | 0 |
| 06-jq-bilan-json | 20 | 0 |
| 07-pipeline-hisobot | 17 | 0 |

- One normalisation in the harness: bash run from a script file prefixes its own errors with
  `bash: line N: `; an interactive bash prints `bash: `. The lessons show the interactive form
  (`bash: ./sanoq.sh: Permission denied`, `bash: mavjud-emas: command not found`,
  `bash: [: =: unary operator expected`, `bash: 08: value too great for base ...`). The interactive form was
  confirmed with `bash -i -c './nofile.sh'` in the image (`bash: ./nofile.sh: No such file or directory`).
  Affected lines: lesson 01 (2 lines), lesson 02 (2 lines).
- The Russian and English files were produced from translated prose plus the code and terminal blocks copied
  mechanically from the Uzbek file (same count, same order, same anchors, same `::lab` lines: asserted by
  script), and then verified again with `verify.py`.
- The harness caught one wrong example while writing (lesson 01: `echo ... >&2 2>/dev/null` does not hide
  the message); it was replaced by `ls /yoq-katalog 2>/dev/null`.

## Sources read

| Source | How it was read | Used in |
|---|---|---|
| Bash Reference Manual, Edition 5.3 (18 May 2025), https://tiswww.case.edu/php/chet/bash/bashref.html (the maintainer's copy of the GNU manual) | fetched and read as text | 01-07 |
| jq 1.8 Manual, https://jqlang.org/manual/v1.8/ | fetched and read as text | 06 |
| POSIX.1-2024 getopts, https://pubs.opengroup.org/onlinepubs/9799919799/utilities/getopts.html | fetched and read as text | 05 |
| GNU Coreutils manual, version 9.11 (sort, uniq, head, tac) | NOT fetched: read from the info file of coreutils 9.11 (`/usr/share/info/coreutils.info.gz` on the host) and `--help` in the image | 07 |
| GAWK: Effective AWK Programming | NOT fetched: read from the info file on the host, which is Edition 5.4 (gawk 5.4.1); the image has gawk 5.3.2. Every awk statement in the lessons was also run in the image | 03, 07 |
| GNU Grep manual 3.12 | NOT fetched: `grep --help` in the image (exit status 0 / 1 / 2, `-c`, `-q`, `-E`) | 03, 04 |
| `help read`, `help getopts`, `help test`, `help [[`, `help exit`, `help local` in the image's bash | run in the image | 01-05 |

`www.gnu.org` did not answer from this host (curl: connection reset / timeout, later HTTP 403; WebFetch:
ETIMEDOUT). The `sources` entries that point to `www.gnu.org` (Bash, Coreutils, Gawk, Grep manuals) are
therefore the canonical addresses of manuals whose text was read from the copies above, not pages that
were opened. The lead should open these four URLs once before publishing, or drop them.

Passages checked (manual wording -> lesson):

- 01: `#!` first line names the interpreter (Shell Scripts); `$#`, `$?`, `$0`, positional parameters
  (Special Parameters); exit statuses 0..255, 127 not found, 126 not executable (Exit Status); double and
  single quotes (Quoting); `exit [n]`, status of the last command when `n` is omitted.
- 02: `[[ ]]` no word splitting, `==` right side is a pattern unless quoted, `=~` POSIX ERE, quoted part
  matched literally (Conditional Constructs); `(( ))` status 0 when the value is non-zero; leading 0 is
  octal, `base#n`; unset or null variable evaluates to 0 (Shell Arithmetic).
- 03: `read` assigns words to names, leftovers to the last name, `-r`, non-zero status at end of file;
  IFS default; here strings; each command of a pipeline runs in a subshell; gawk: default field splitting,
  `-F`, `-v` (set before the program starts), `NR`, `NF`, `END`, default action prints, uninitialised
  variable is the empty string / zero; grep exit status.
- 04: `${p#w}`, `${p##w}`, `${p%w}`, `${p%%w}`, `${p,,}`, `${p^^}`, `${#p}`, `${p:-w}` (Shell Parameter
  Expansion); function exit status is that of the last command, `return [n]`, `local` (Shell Functions).
- 05: `getopts` (silent mode, `?`, `:`, OPTARG, OPTIND, end of options), `shift [n]`, `"$@"` and `"$*"`,
  `for (( ))`, `break`; POSIX: `--` and the first non-option argument end the options.
- 06: `.[]`, `.foo` gives null for a missing key, `|`, `select`, `-r`, `-c`, `==` (strings never equal
  numbers), ordering of types (null, false, true, numbers, strings ...), "false and null are false
  values", `//`, `.[]?`, `index`, `any(generator; condition)`, `contains` (substring for strings),
  `type`, string interpolation, `--exit-status` and the exit codes 0 / 2 / 3; Bash: the exit status of an
  assignment with a command substitution is that of the substitution (Simple Command Expansion).
- 07: pipeline exit status is that of the last command; `uniq` only detects adjacent repeats, `-c`;
  `sort -n`, `-r`, `-k`, the last-resort comparison and `-s`; `head -n`.

## [TEKSHIRISH]

No `[TEKSHIRISH]` marker is in the lesson texts: the lessons make no statement about the checker, its
verdicts or points, the cluster, the session or its limits, and every command shown was run. Points that
are weaker than "run and read in the opened source", for the lead to decide:

1. The four `www.gnu.org` source URLs were not opened from this host (see above).
2. The gawk manual text read is Edition 5.4, the image has gawk 5.3.2 (behaviour confirmed by running).
3. jq exit code 5 on broken JSON and on "Cannot iterate over null" is what jq 1.8.2 returned in the
   image; the jq 1.8 manual's exit-status passage names only 0, 2, 3 (and 1 / 4 with `-e`). Lesson 06
   says exactly this and tells the reader to rely on "non-zero".
4. The interactive form of four bash error lines (see the normalisation above).
5. Not run in a real lab session: the lessons were run with `labsh` (a container of the lab image), not in
   a lab's shell pod.

## Format notes

- Blocks used: `##` headings with `{#anchor}`, paragraphs, bullet lists, tables, fenced code
  (`bash`, `text`, `json`, with `title="..."`), `terminal` fences, `> [!NOTE]`, `> [!WARNING] Title`,
  `::lab{id=...}`. No images, HTML, video or quiz directives, no nested blocks inside list items.
- Text shown inside scripts and sample data is plain ASCII Uzbek (no oʻ/gʻ/ʼ), so that the same code and
  output are valid in all three languages.
- `content/courses/BASH-101.yaml`: the contract does not fix this file's schema; the keys used are
  `code`, `status: draft`, `level`, `track`, `title`/`summary` per language, `modules[]` with `position`,
  `title` per language and the lesson file stems.

## Lead note (2026-12-24)

[TEKSHIRISH] The four `www.gnu.org` manual URLs in the `sources` of these lessons were not
opened from the writing machine (connection reset, then 403). The claims were checked against
the same manuals read locally (coreutils 9.11 and gawk info files, `grep --help` in the lab
image) and the Bash Reference Manual on the maintainer's site. Open the four URLs before
publishing, or remove them from `sources`.
