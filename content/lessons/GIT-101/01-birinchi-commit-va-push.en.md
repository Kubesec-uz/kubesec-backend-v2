---
kind: lesson
course: GIT-101
module: 1
slug: birinchi-commit-va-push
locale: en
title: "Your first commit and push"
summary: "Step by step, we follow a change from the working tree to the index, from there into a commit and finally to the server."
duration: 15m
level: 1
goals:
  - "Explain the difference between the working tree, the index and the repository"
  - "Read git status output and say which state a file is in"
  - "Create a commit with git add and git commit"
  - "Send the commit to the server with git push and check the result"
sources:
  - {title: "Pro Git: What is Git? (The Three States)", url: "https://git-scm.com/book/en/v2/Getting-Started-What-is-Git%3F"}
  - {title: "Pro Git: Recording Changes to the Repository", url: "https://git-scm.com/book/en/v2/Git-Basics-Recording-Changes-to-the-Repository"}
  - {title: "git-status", url: "https://git-scm.com/docs/git-status"}
  - {title: "git-add", url: "https://git-scm.com/docs/git-add"}
  - {title: "git-commit", url: "https://git-scm.com/docs/git-commit"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-clone", url: "https://git-scm.com/docs/git-clone"}
  - {title: "Pro Git: Remote Branches", url: "https://git-scm.com/book/en/v2/Git-Branching-Remote-Branches"}
relatedLabs: [git-first-commit]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

It is enough to move between directories in a terminal (`cd`), create a file and look at its contents (`echo`, `cat`). You do not need to know anything about Git yet.

## Three places: working tree, index, repository {#three-places}

In a Git project a file lives in three places:

- **Working tree**: the ordinary files on disk. These are the ones you edit.
- **Index** (staging area): the place that records what will go into the next commit.
- **Repository** (the Git directory, `.git`): the database that holds the commits, that is, the saved states of the project.

The workflow has the same three steps: you change a file, add the change you want to the index with `git add`, and then `git commit` stores the state of the index in the repository permanently.

Git sorts files into two kinds. **Tracked** files are in the last commit or have been added to the index. Everything else is **untracked**: Git sees those files but does not put them in a commit until you add them yourself.

There is a fourth place too: the **server**. `git clone` copies the repository from the server to your machine and remembers the server under the name `origin`. A commit is written only to your copy. For others to see it, you need `git push`.

## Worked example: the daftar repository {#example}

For this example the server has a repository named `daftar` with one commit. We clone it and look at its state:

```terminal
$ git clone git://git.git.svc.cluster.local/daftar.git ~/daftar
Cloning into '/home/student/daftar'...
$ cd ~/daftar
$ git status
On branch main
Your branch is up to date with 'origin/main'.

nothing to commit, working tree clean
$ git log --oneline
c093178 Boshlang'ich commit
```

> [!NOTE] In the labs the repository is ready
> In the Git labs the repository is already cloned into your home directory, so you do not have to type `git clone`. The commit author is set up as well: `git config user.name` prints `Talaba`.

We create a new file and see what `git status` says:

```terminal
$ echo "1. Git asoslarini o'rganish" > reja.txt
$ git status
On branch main
Your branch is up to date with 'origin/main'.

Untracked files:
  (use "git add <file>..." to include in what will be committed)
	reja.txt

nothing added to commit but untracked files present (use "git add" to track)
```

The file is in the `Untracked files` list: Git has seen it but is not tracking it yet. We add it to the index:

```terminal
$ git add reja.txt
$ git status
On branch main
Your branch is up to date with 'origin/main'.

Changes to be committed:
  (use "git restore --staged <file>..." to unstage)
	new file:   reja.txt

```

Now the file is under `Changes to be committed`: this is exactly what goes into the next commit. We create the commit. The commit message follows `-m`:

```terminal
$ git commit -m "Reja qo'shildi"
[main fc43a45] Reja qo'shildi
 1 file changed, 1 insertion(+)
 create mode 100644 reja.txt
$ git log --oneline
fc43a45 Reja qo'shildi
c093178 Boshlang'ich commit
```

`fc43a45` is the abbreviated hash of the commit, that is, its name. A commit that you create will have a different hash.

## The commit is not on the server yet {#local-vs-server}

`git status` now says something new:

```terminal
$ git status
On branch main
Your branch is ahead of 'origin/main' by 1 commit.
  (use "git push" to publish your local commits)

nothing to commit, working tree clean
$ git log --oneline origin/main
c093178 Boshlang'ich commit
```

`origin/main` is the state of the server's `main` branch as you last saw it. It is one commit behind your `main`. We send the commit to the server:

```terminal
$ git push origin main
To git://git.git.svc.cluster.local/daftar.git
   c093178..fc43a45  main -> main
$ git status
On branch main
Your branch is up to date with 'origin/main'.

nothing to commit, working tree clean
```

In `git push origin main`, `origin` says where to send and `main` says which branch. The line `c093178..fc43a45  main -> main` shows that `main` on the server moved from the old commit to the new one. In a terminal Git also prints lines about the progress of the transfer before these.

## Changing an existing file {#modify}

Even when you change a tracked file, the change does not reach the index by itself:

```terminal
$ echo "2. Shoxchalar bilan ishlash" >> reja.txt
$ git status --short
 M reja.txt
$ git diff
diff --git a/reja.txt b/reja.txt
index 7e01fe7..2b3bffd 100644
--- a/reja.txt
+++ b/reja.txt
@@ -1 +1,2 @@
 1. Git asoslarini o'rganish
+2. Shoxchalar bilan ishlash
```

The short format has two columns: the left one is the state of the index, the right one the state of the working tree. ` M` means the change exists only in the working tree. `git diff` shows changes that are not yet in the index, while `git diff --staged` shows the changes in the index, that is, the ones ready to commit. After that it is the same three steps again: `git add reja.txt`, `git commit -m "..."`, `git push`.

## Common mistakes {#mistakes}

- **Forgetting `git add`.** `git commit` then creates nothing and answers `no changes added to commit`. Run `git add` first, then commit.
- **Forgetting to push.** The commit exists, but the server stays in its old state. The sign: the line `Your branch is ahead of 'origin/main'` in `git status`.
- **Changing the file again after `git add`.** The index holds the file as it was when you ran `git add`. Run `git add` again for the later change to go into the commit.
- **Leaving out `-m`.** Git then opens an editor for the message (`vi` in the lab environment). For a short message `-m "message"` is easier.

## Recap {#recap}

- The path of a change: working tree → `git add` → index → `git commit` → repository → `git push` → server.
- `git status` tells you at every step where a file is, and `git log --oneline` shows the history.
- `origin/main` is the state of the server as you know it. With `git log --oneline origin/main` you check that the push arrived.

## Practice {#practice}

Now do these steps yourself in the lab: a new file, a commit and a push.

::lab{id=git-first-commit}
