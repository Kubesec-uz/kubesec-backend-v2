---
kind: lesson
course: GIT-101
module: 1
slug: tarix-va-teglar
locale: en
title: "Reading history and tagging: git log, git show, git tag"
summary: "We learn to find the right commit in the history, look at an old version of a file, mark an important commit with an annotated tag and push the tag to the server."
duration: 20m
level: 1
goals:
  - "Filter git log by file, author and message"
  - "Read the letters A, M and D in --name-status output"
  - "Look at a commit and at an old version of a file with git show"
  - "Create an annotated tag and tell it apart from a lightweight tag"
  - "Push a tag to the server separately"
sources:
  - {title: "git-log", url: "https://git-scm.com/docs/git-log"}
  - {title: "git-show", url: "https://git-scm.com/docs/git-show"}
  - {title: "gitrevisions", url: "https://git-scm.com/docs/gitrevisions"}
  - {title: "git-tag", url: "https://git-scm.com/docs/git-tag"}
  - {title: "Pro Git: Tagging", url: "https://git-scm.com/book/en/v2/Git-Basics-Tagging"}
  - {title: "git-ls-remote", url: "https://git-scm.com/docs/git-ls-remote"}
  - {title: "git (pager)", url: "https://git-scm.com/docs/git"}
relatedLabs: [git-log-find, git-tag-release]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

What a commit and a push are (lesson 1) and how to read the output of `git log --oneline`.

## History answers questions {#why}

History is more than a list. It answers questions such as “who deleted this file, and when?” or “what was this setting before?”. Two commands do the work: `git log` selects commits, and `git show` shows what is inside one commit or file.

> [!NOTE] Long output
> In a terminal Git opens long output in a pager (`less` in the lab environment). Press `Space` to move down and `q` to quit.

## Worked example: the oshxona repository {#example}

The `oshxona` repository has seven commits by three authors:

```terminal
$ cd ~/oshxona
$ git log --oneline
bcfa667 README to'ldirildi
7493041 Palov: guruch yana ko'paytirildi
a8db5b9 Somsa: pishirish vaqti
36ff567 Keraksiz fayl olib tashlandi
0412d63 Palov: guruch ko'paytirildi
9f6cfa3 Somsa retsepti qo'shildi
157de8d Boshlang'ich tuzilma
```

The newest commit is at the top. Ways to narrow the list:

```terminal
$ git log --oneline -- palov.txt
7493041 Palov: guruch yana ko'paytirildi
0412d63 Palov: guruch ko'paytirildi
157de8d Boshlang'ich tuzilma
$ git log --oneline --author=Sardor
a8db5b9 Somsa: pishirish vaqti
9f6cfa3 Somsa retsepti qo'shildi
$ git log --oneline --reverse -- palov.txt
157de8d Boshlang'ich tuzilma
0412d63 Palov: guruch ko'paytirildi
7493041 Palov: guruch yana ko'paytirildi
```

| Option | What it does |
|---|---|
| `-- <file>` | only commits that concern this file |
| `--author=<pattern>` | by author |
| `--grep=<pattern>` | by commit message |
| `-<number>` | only the first `<number>` commits |
| `--reverse` | the selected commits in reverse order, oldest at the top |

## What changed in each commit {#name-status}

`--name-status` writes the changed files and a status letter under every commit:

```terminal
$ git log --oneline --name-status -- qaydlar.txt
36ff567 Keraksiz fayl olib tashlandi
D	qaydlar.txt
157de8d Boshlang'ich tuzilma
A	qaydlar.txt
```

`A` (Added) means the file was added, `M` (Modified) changed, `D` (Deleted) deleted. So `qaydlar.txt` appeared in the first commit and was deleted in `36ff567`. `--diff-filter` selects by these letters: for example, `git log --oneline --diff-filter=A -- somsa.txt` prints only the commit that added `somsa.txt` (`9f6cfa3`).

## A commit and an old version of a file {#show}

`git show <commit>` shows the commit message and its changes:

```terminal
$ git show 0412d63
commit 0412d63e874e41bda6de2d06341d16fd87603798
Author: Kamola <kamola@misol.local>
Date:   Thu Nov 12 10:00:00 2026 +0000

    Palov: guruch ko'paytirildi

diff --git a/palov.txt b/palov.txt
index 449aa6a..6737ec4 100644
--- a/palov.txt
+++ b/palov.txt
@@ -1,3 +1,3 @@
-guruch=1kg
+guruch=1.2kg
 sabzi=1kg
 gosht=800g
```

A line that starts with `-` was removed, one that starts with `+` was added. For the whole file as it was in some commit, use the form `<commit>:<file>`:

```terminal
$ git show 157de8d:palov.txt
guruch=1kg
sabzi=1kg
gosht=800g
$ git show 36ff567^:qaydlar.txt
Retseptlarni tekshirish kerak.
```

`36ff567^` means the parent of that commit: in the commit that deleted the file, the file is already gone, but one commit earlier it is still there. `git log -p -- <file>` shows all the changes one after another.

## Tags {#tags}

A tag is a permanent name given to an important commit, usually a release. There are two kinds:

- A **lightweight** tag is just a name put on a commit.
- An **annotated** tag is stored in the repository as an object of its own: it holds the tagger, the date and a message. This is the kind meant for releases.

The repository has one tag. We put a new annotated tag on commit `a8db5b9`:

```terminal
$ git tag -n
v0.1.0          Birinchi nashr
$ git tag -a v0.2.0 -m "Ikkinchi nashr" a8db5b9
$ git show --no-patch v0.2.0
tag v0.2.0
Tagger: Talaba <talaba@lab.local>
Date:   Wed Dec 23 16:34:16 2026 +0000

Ikkinchi nashr

commit a8db5b979114d9a3036322c31c93e95aa12927be
Author: Sardor <sardor@misol.local>
Date:   Sat Nov 14 10:00:00 2026 +0000

    Somsa: pishirish vaqti
```

`-a` creates an annotated tag, `-m` gives its message. The last argument says which commit is tagged. Without it the tag goes on `HEAD`, the current commit. `git cat-file -t` tells you the kind of a tag:

```terminal
$ git tag sinov
$ git cat-file -t sinov
commit
$ git cat-file -t v0.2.0
tag
$ git tag -d sinov
Deleted tag 'sinov' (was bcfa667)
```

`sinov`, created without `-a` and `-m`, is a lightweight tag: it points straight at the commit.

## Pushing a tag to the server {#push-tag}

`git push` does not send tags by itself:

```terminal
$ git push
Everything up-to-date
$ git push origin v0.2.0
To git://git.git.svc.cluster.local/oshxona.git
 * [new tag]         v0.2.0 -> v0.2.0
$ git ls-remote --tags origin
b197f29729864debcc2a59deadc491b120cf7a35	refs/tags/v0.1.0
9f6cfa39c283d6248dd6f6ddb5077c5d5d4f6bdb	refs/tags/v0.1.0^{}
2db7e0bc2d3eba390d2f75a9ecddd4abea4db457	refs/tags/v0.2.0
a8db5b979114d9a3036322c31c93e95aa12927be	refs/tags/v0.2.0^{}
```

An annotated tag gives two lines: the tag itself and, with `^{}`, the commit it points at. The old tag `v0.1.0` stayed where it was.

## Common mistakes {#mistakes}

- **Taking the current value for the “first” one.** `cat palov.txt` shows only today's state. For an old value look into the history: `git log --reverse -- <file>` and `git show <commit>:<file>`.
- **Looking for a deleted file in the commit that deleted it.** `git show 36ff567:qaydlar.txt` answers `fatal: path 'qaydlar.txt' does not exist in '36ff567'`. Look at the parent commit: `36ff567^`.
- **Tagging without naming the commit.** The tag lands on the last commit. Write the hash of the commit you want as the last argument.
- **Forgetting `-a`.** The result is a lightweight tag. Check with `git cat-file -t <tag>`: for an annotated tag the answer is `tag`.
- **Not pushing the tag.** Run `git push origin <tag>` separately.

## Recap {#recap}

- `git log` selects commits (`-- file`, `--author`, `--grep`, `--name-status`), `git show` shows what is inside.
- `<commit>:<file>` is the file as it was in that commit, `<commit>^` is its parent commit.
- For a release: `git tag -a <name> -m <message> <commit>`, then `git push origin <name>`.

## Practice {#practice}

In the first lab you find the answers in the history. In the second you put a release tag on the right commit.

::lab{id=git-log-find}

::lab{id=git-tag-release}
