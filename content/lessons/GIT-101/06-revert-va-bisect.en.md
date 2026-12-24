---
kind: lesson
course: GIT-101
module: 3
slug: revert-va-bisect
locale: en
title: "Finding and undoing a mistake: bisect and revert"
summary: "We undo a bad commit with git revert without breaking published history, and find which commit introduced a bug with git bisect."
duration: 25m
level: 2
goals:
  - "Explain that git revert does not delete history but creates an opposite commit"
  - "Revert a commit in the middle of the history and keep the later commits"
  - "Find the first commit that introduced a bug with git bisect"
  - "Hand the search over to a test script with git bisect run"
sources:
  - {title: "git-revert", url: "https://git-scm.com/docs/git-revert"}
  - {title: "git: Reset, restore and revert", url: "https://git-scm.com/docs/git"}
  - {title: "git-bisect", url: "https://git-scm.com/docs/git-bisect"}
  - {title: "Pro Git: Rewriting History", url: "https://git-scm.com/book/en/v2/Git-Tools-Rewriting-History"}
  - {title: "git-show", url: "https://git-scm.com/docs/git-show"}
relatedLabs: [git-revert-bad, git-bisect]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

`git log --oneline` and `git show <commit>` (lesson 3), commit and push (lesson 1). The exit code of a script (`echo $?`): 0 is success, any other number is a failure.

## Revert: undo without deleting {#revert}

A commit that landed on `main` and was pushed to the server turned out to be wrong. Deleting it from the history is not a good idea: others have the pushed history too, and it should be treated as final. `git reset` moves the tip of the branch and removes commits, that is, it changes the history.

`git revert <commit>` works differently: it records the **opposite** of the changes the named commit made as a new commit. The old commits stay where they are, the history only grows forward, and the result can be sent with a plain `git push`.

## Worked example: the harorat repository {#example}

The `harorat` repository has 16 commits. One of them, `Salomlashuv qisqartirildi`, damaged the text in `xabar.txt`. It is in the middle of the history, with ten more commits after it:

```terminal
$ cd ~/harorat
$ git log --oneline
d020408 Qayd 15 qo'shildi
1cec97d Qayd 14 qo'shildi
…
2edc9f3 Qayd 6 qo'shildi
9f14961 Salomlashuv qisqartirildi
9b24f0e Qayd 4 qo'shildi
…
8a3716f Boshlang'ich commit
$ cat xabar.txt
Salom.
```

First look at what exactly the commit changed with `git show 9f14961`: the revert puts all of that back. Then:

```terminal
$ git revert --no-edit 9f14961
[main b1f7fed] Revert "Salomlashuv qisqartirildi"
 Date: Wed Dec 23 16:36:15 2026 +0000
 2 files changed, 1 insertion(+), 2 deletions(-)
 delete mode 100644 qayd/05.txt
$ git log --oneline -3
b1f7fed Revert "Salomlashuv qisqartirildi"
d020408 Qayd 15 qo'shildi
1cec97d Qayd 14 qo'shildi
$ cat xabar.txt
Assalomu alaykum! Harorat xizmatiga xush kelibsiz.
```

One new commit was added to the history. The old `9f14961` and the commits after it are still there. The message is restored. Notice that the commit had also added the file `qayd/05.txt`, and the revert removed that too. A revert undoes **all** the changes of a commit, not a part of them.

`--no-edit` accepts the ready message (`Revert "..."`) without opening an editor. In a terminal, without this option, Git opens an editor so you can edit the message.

> [!NOTE] A revert can conflict too
> If later commits changed the same lines again, the revert stops with a conflict. Resolve it as in lesson 4: edit, `git add`, then `git revert --continue`. `git revert --abort` cancels everything.

## Bisect: which commit introduced the bug {#bisect}

Now a harder case: there is a bug, but nobody knows which commit introduced it. In the repository `aylantir.sh` converts Celsius to Fahrenheit and `tekshir.sh` tests it:

```terminal
$ sh tekshir.sh; echo $?
1
$ sh aylantir.sh 100
203
```

The test fails: 100 °C should give 212. We know everything worked in the first commit. Rather than checking the commits one by one, `git bisect` does a binary search: at every step it checks out the commit in the middle of the range and waits for your answer, “good” or “bad”.

```terminal
$ git bisect start
status: waiting for both 'good' and 'bad' commits
$ git bisect bad
status: waiting for 'good' commit(s), 'bad' commit known
$ git bisect good 8a3716f
Bisecting: 7 revisions left to test after this (roughly 3 steps)
[3bbc5e585761311df6d1ef98d1283ef0f49b920f] Qayd 8 qo'shildi
```

`git bisect bad` says the current commit is bad, and `git bisect good 8a3716f` says the first commit is good. Git checked out the commit in the middle (`Qayd 8`). We test it and answer:

```terminal
$ sh tekshir.sh; echo $?
0
$ git bisect good
Bisecting: 3 revisions left to test after this (roughly 2 steps)
[33597790a9e6a406158a515b8fc96f561252b94d] Qayd 12 qo'shildi
$ sh tekshir.sh; echo $?
1
$ git bisect bad
Bisecting: 1 revision left to test after this (roughly 1 step)
[77e0700f862524fe66d78725ff9227925d4f7293] Qayd 10 qo'shildi
```

After every answer the range is cut in half. Since there is a test script, Git can do the rest. `git bisect run <command>` runs the command at every step: exit code 0 means the commit is good, 1 to 127 (except 125) means it is bad.

```terminal
$ git bisect run sh tekshir.sh
running 'sh' 'tekshir.sh'
Bisecting: 0 revisions left to test after this (roughly 0 steps)
[5566e0aefcf554f1bd79695e5513ef9a6f374691] Hisob soddalashtirildi
running 'sh' 'tekshir.sh'
5566e0aefcf554f1bd79695e5513ef9a6f374691 is the first 'bad' commit
commit 5566e0aefcf554f1bd79695e5513ef9a6f374691
Author: Talaba <talaba@lab.local>
Date:   Tue Dec 1 09:33:00 2026 +0000

    Hisob soddalashtirildi

 aylantir.sh | 2 +-
 qayd/11.txt | 1 +
 2 files changed, 2 insertions(+), 1 deletion(-)
 create mode 100644 qayd/11.txt
bisect found first 'bad' commit
```

The answer is found: `5566e0a`, `Hisob soddalashtirildi`. During a bisect the working tree sits on an old commit, so always go back when the search is over:

```terminal
$ git bisect reset
Previous HEAD position was 5566e0a Hisob soddalashtirildi
Switched to branch 'main'
Your branch is ahead of 'origin/main' by 1 commit.
  (use "git push" to publish your local commits)
```

## Fixing the bug you found {#fix}

`git show 5566e0a` shows the cause: `+ 23` was written where `+ 32` should be. Now that the commit is known, we undo it the way shown above and push:

```terminal
$ git revert --no-edit 5566e0a
[main 194578d] Revert "Hisob soddalashtirildi"
 Date: Wed Dec 23 16:36:15 2026 +0000
 2 files changed, 1 insertion(+), 2 deletions(-)
 delete mode 100644 qayd/11.txt
$ sh tekshir.sh; echo $?
0
$ git push origin main
To git://git.git.svc.cluster.local/harorat.git
   d020408..194578d  main -> main
```

All 16 earlier commits are still in the history, with two revert commits on top. You could also fix the wrong line by hand and create an ordinary new commit: what matters is that the old commits are not touched.

## Common mistakes {#mistakes}

- **Reverting the wrong commit.** `git revert HEAD` undoes the last commit, while the bad one may be in the middle of the history. Take the hash from `git log --oneline`.
- **`git reset` or rebase on a published `main`.** They rewrite history. For pushed history you use revert.
- **Mixing up good and bad.** Bisect finds the **first** commit marked “bad”. The one before it is the last good commit, and that is not the answer.
- **Forgetting `git bisect reset`.** You stay on an old commit and your next work does not land on `main`. Check with `git status`.
- **The bug is found but not fixed or not pushed.** Bisect only searches. Fixing and `git push` are separate steps.

## Recap {#recap}

- `git revert <commit>` creates an opposite commit: the history is kept and a plain push is enough.
- `git bisect start` → `bad` → `good <commit>` → test and answer, or `git bisect run <command>`.
- At the end `git bisect reset`, then fix the bug with a new commit and push.

## Practice {#practice}

In the first lab you revert a bad commit whose name is known. In the second you first find the bad commit yourself.

::lab{id=git-revert-bad}

::lab{id=git-bisect}
