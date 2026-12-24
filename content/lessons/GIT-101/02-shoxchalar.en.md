---
kind: lesson
course: GIT-101
module: 1
slug: shoxchalar
locale: en
title: "Branches: create, switch and push to the server"
summary: "We look at what a branch is, how to work on one and how to push it to the server without touching main."
duration: 15m
level: 1
goals:
  - "Explain that a branch is a movable pointer to a commit"
  - "Create a branch with git switch -c and switch between branches"
  - "Push a branch to the server with git push -u origin <branch>"
  - "Check the result with git branch -vv and git ls-remote"
sources:
  - {title: "Pro Git: Branches in a Nutshell", url: "https://git-scm.com/book/en/v2/Git-Branching-Branches-in-a-Nutshell"}
  - {title: "Pro Git: Remote Branches", url: "https://git-scm.com/book/en/v2/Git-Branching-Remote-Branches"}
  - {title: "git-branch", url: "https://git-scm.com/docs/git-branch"}
  - {title: "git-switch", url: "https://git-scm.com/docs/git-switch"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-ls-remote", url: "https://git-scm.com/docs/git-ls-remote"}
relatedLabs: [git-branch-push]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

The three steps from the previous lesson: `git add`, `git commit`, `git push`. You should be able to read the output of `git status` and `git log --oneline`.

## What a branch is {#what-is-a-branch}

In Git a branch is a lightweight, movable pointer to a commit. When you create a new commit, the current branch moves forward to it by itself. Git knows which branch you are on through a special pointer named `HEAD`.

Creating a branch is cheap: no files are copied, only one more pointer appears. That is why a separate branch for every task is normal practice. `main` stays stable while the experiment happens on the branch.

Local branches do not synchronize with the server by themselves. You push a branch that others should see yourself, by name.

## Worked example: the sayohat repository {#example}

The `sayohat` repository has two commits and one branch, `main`:

```terminal
$ cd ~/sayohat
$ git branch
* main
$ git log --oneline
15c4748 Shaharlar ro'yxati
7d87980 Boshlang'ich commit
```

The asterisk marks the current branch. We create a new branch and switch to it at once:

```terminal
$ git switch -c samarqand
Switched to a new branch 'samarqand'
$ git branch
  main
* samarqand
```

`git switch -c <name>` does two things together: it creates the branch and switches to it. `git branch <name>` only creates it and does not switch. `git checkout -b <name>`, which you meet in older guides, works like `git switch -c`.

A commit now lands on this branch:

```terminal
$ echo "Registon maydoni" > samarqand.txt
$ git add samarqand.txt
$ git commit -m "Samarqand rejasi"
[samarqand e06892e] Samarqand rejasi
 1 file changed, 1 insertion(+)
 create mode 100644 samarqand.txt
```

## Pushing the branch to the server {#push-branch}

The new branch exists only on your side so far. A plain `git push` does not send it:

```terminal
$ git push
fatal: The current branch samarqand has no upstream branch.
To push the current branch and set the remote as upstream, use

    git push --set-upstream origin samarqand

To have this happen automatically for branches without a tracking
upstream, see 'push.autoSetupRemote' in 'git help config'.

```

Git is saying that the branch has no counterpart on the server (an upstream). We name the branch explicitly. `-u` (`--set-upstream`) remembers the pairing:

```terminal
$ git push -u origin samarqand
To git://git.git.svc.cluster.local/sayohat.git
 * [new branch]      samarqand -> samarqand
branch 'samarqand' set up to track 'origin/samarqand'.
```

The `*` flag means a new branch appeared on the server. We check the result from both sides:

```terminal
$ git branch -vv
  main      15c4748 [origin/main] Shaharlar ro'yxati
* samarqand e06892e [origin/samarqand] Samarqand rejasi
$ git ls-remote origin
15c4748750a7ca529ff26ef076e80c830bb9facf	HEAD
15c4748750a7ca529ff26ef076e80c830bb9facf	refs/heads/main
e06892ebe8056bc3fc1f1efae6a1283db2592262	refs/heads/samarqand
```

`git branch -vv` shows the server counterpart of every local branch. `git ls-remote origin` asks the server itself: there `main` stayed on the old commit (`15c4748`) and `samarqand` is on the new one (`e06892e`).

## main did not change {#main-untouched}

When we go back to `main`, the new file disappears from the working tree, because it exists only in the commit on the `samarqand` branch:

```terminal
$ git switch main
Switched to branch 'main'
Your branch is up to date with 'origin/main'.
$ ls
README.md
shaharlar.txt
$ git switch samarqand
Switched to branch 'samarqand'
Your branch is up to date with 'origin/samarqand'.
$ ls
README.md
samarqand.txt
shaharlar.txt
```

When you switch, Git makes the working tree match the last commit of that branch. The file was not deleted: it is kept in the commit.

> [!NOTE] git switch -
> `git switch -` takes you back to the previous branch. Handy when you move between two branches often.

## Common mistakes {#mistakes}

- **Committing without creating the branch.** The commit lands on `main`. Before you commit, check where you are with `git branch` or `git status`.
- **Pushing the wrong branch.** `git push origin main` sends only `main`. Your new branch does not reach the server. And if `main` has an extra commit, that goes too. Write the name of the branch you are pushing.
- **Forgetting to switch after `git branch <name>`.** The branch exists, but you are still on the old one.
- **Switching to a branch that does not exist.** `git switch yoq-shoxcha` answers `fatal: invalid reference: yoq-shoxcha`. A new branch needs `-c`.

## Recap {#recap}

- A branch is a pointer to a commit. A commit moves the current branch forward.
- `git switch -c <name>` creates and switches, `git switch <name>` switches to an existing branch.
- Always be explicit about the server: `git push -u origin <branch>`.
- Checking: `git branch -vv` (the local side), `git ls-remote origin` (the server side).

## Practice {#practice}

In the lab you create a branch, commit on it and push only that branch to the server.

::lab{id=git-branch-push}
