---
kind: lesson
course: GIT-101
module: 2
slug: merge-va-konflikt
locale: en
title: "Merge and resolving a conflict"
summary: "We join two branches with git merge, learn to read conflict markers and resolve a conflict correctly by hand."
duration: 20m
level: 2
goals:
  - "Explain the difference between a fast-forward and a merge commit"
  - "Say when and why a conflict appears"
  - "Read the conflict markers and fix the file by hand"
  - "Finish the merge with git add and git commit, or cancel it with git merge --abort"
sources:
  - {title: "git-merge", url: "https://git-scm.com/docs/git-merge"}
  - {title: "Pro Git: Basic Branching and Merging", url: "https://git-scm.com/book/en/v2/Git-Branching-Basic-Branching-and-Merging"}
  - {title: "gitrevisions", url: "https://git-scm.com/docs/gitrevisions"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
relatedLabs: [git-merge-conflict]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

Creating a branch and switching to it (lesson 2), `git log --oneline --graph` and `git show <commit>:<file>` (lesson 3).

## What merge does {#what-merge-does}

`git merge <branch>` brings the changes of the named branch into the current one. There are two possible results:

- **Fast-forward.** If the current branch is an ancestor of the branch being merged, there is nothing to combine: Git moves the branch pointer forward and creates no new commit.
- **Merge commit.** If both branches have new commits, Git combines them and creates a new commit with two parents.

When two branches changed different places of one file, Git combines them by itself. When they changed the same place in two different ways, Git cannot know which one is right. That is a **conflict**: Git stops and leaves the decision to you.

## Worked example: the taomnoma repository {#example}

Besides `main`, the `taomnoma` repository has two branches on the server:

```terminal
$ cd ~/taomnoma
$ git log --oneline --graph --all
* 510f192 Osh narxi va ish vaqti
| * 37f2a18 Narxlar yangilandi
|/  
| * 1a499b6 Ichimliklar ro'yxati
|/  
* a9c9e0f Boshlang'ich commit
```

The `ichimliklar` branch only added a new file. We merge it into `main`:

```terminal
$ git merge --no-edit origin/ichimliklar
Merge made by the 'ort' strategy.
 ichimliklar.txt | 2 ++
 1 file changed, 2 insertions(+)
 create mode 100644 ichimliklar.txt
```

Because `main` has a commit of its own, a merge commit was created. `--no-edit` accepts the message Git proposes without opening an editor. `origin/ichimliklar` is the local copy of the server's branch: you do not need a local branch to merge it.

## The conflict {#conflict}

Both the `narxlar` branch and `main` changed the price of osh in `menyu.txt`:

```terminal
$ git merge origin/narxlar
Auto-merging menyu.txt
CONFLICT (content): Merge conflict in menyu.txt
Automatic merge failed; fix conflicts and then commit the result.
$ git status
On branch main
Your branch is ahead of 'origin/main' by 2 commits.
  (use "git push" to publish your local commits)

You have unmerged paths.
  (fix conflicts and run "git commit")
  (use "git merge --abort" to abort the merge)

Unmerged paths:
  (use "git add <file>..." to mark resolution)
	both modified:   menyu.txt

no changes added to commit (use "git add" and/or "git commit -a")
```

No merge commit was created: the process is paused until you resolve the conflict. Inside the file Git has marked the conflicting place:

```terminal
$ cat menyu.txt
<<<<<<< HEAD
osh=38000
=======
osh=40000
>>>>>>> origin/narxlar
somsa=8000
choy=3000
non=5000
```

- between `<<<<<<< HEAD` and `=======` is the version of the current branch (`main`);
- between `=======` and `>>>>>>> origin/narxlar` is the version of the branch being merged.

Look at the last line: only `narxlar` changed the price of bread, so Git accepted `non=5000` by itself. The conflict appeared only in the line that both sides changed.

You can see each side's whole version without markers:

```terminal
$ git show main:menyu.txt
osh=38000
somsa=8000
choy=3000
non=4000
$ git show origin/narxlar:menyu.txt
osh=40000
somsa=8000
choy=3000
non=5000
```

## Resolving it {#resolve}

Say the new price should be the one from `narxlar`. Open the file in an editor (`nano menyu.txt` or `vi menyu.txt`), keep the line you want and delete all three marker lines. The result:

```terminal
$ cat menyu.txt
osh=40000
somsa=8000
choy=3000
non=5000
```

Then mark the file as resolved and finish the merge:

```terminal
$ git add menyu.txt
$ git status
On branch main
Your branch is ahead of 'origin/main' by 2 commits.
  (use "git push" to publish your local commits)

All conflicts fixed but you are still merging.
  (use "git commit" to conclude merge)

Changes to be committed:
	modified:   menyu.txt

$ git commit --no-edit
[main f31a67b] Merge remote-tracking branch 'origin/narxlar'
$ git push origin main
To git://git.git.svc.cluster.local/taomnoma.git
   510f192..f31a67b  main -> main
```

The commits of both branches are kept in the history:

```terminal
$ git log --oneline --graph
*   f31a67b Merge remote-tracking branch 'origin/narxlar'
|\  
| * 37f2a18 Narxlar yangilandi
* |   fdae127 Merge remote-tracking branch 'origin/ichimliklar'
|\ \  
| * | 1a499b6 Ichimliklar ro'yxati
| |/  
* / 510f192 Osh narxi va ish vaqti
|/  
* a9c9e0f Boshlang'ich commit
```

> [!NOTE] The way back
> If you get lost, `git merge --abort` restores the state from before the merge and you can start over. So start a merge with a clean working tree: if there are uncommitted changes, `--abort` cannot always restore them.

## Common mistakes {#mistakes}

- **Markers stay in the file.** A file committed with the lines `<<<<<<<`, `=======`, `>>>>>>>` is a broken file. Check it with `cat` before `git add`.
- **Taking one side blindly.** `git merge -X ours` always picks the current branch's version in conflicting places. If the task asks for the other side's value, the result is wrong. Read and resolve every conflict.
- **Committing without `git add`.** Git refuses with `error: Committing is not possible because you have unmerged files.` Run `git add <file>` first.
- **Forgetting to push.** The merge happened only in your copy. You need `git push origin main`.

## Recap {#recap}

- `git merge <branch>` brings changes into the current branch: by a fast-forward or with a merge commit.
- A conflict appears when one place was changed in two ways. The `HEAD` version is on top, the merged branch's version below.
- The order: edit the file → delete the markers → `git add` → `git commit` → `git push`.

## Practice {#practice}

In the lab two branches changed the same settings file: you merge them and take each value from the side the task names.

::lab{id=git-merge-conflict}
