---
kind: lesson
course: GIT-101
module: 2
slug: rebase-va-cherry-pick
locale: en
title: "Moving commits: rebase and cherry-pick"
summary: "We move a branch onto main with rebase, push the rewritten branch safely and carry a single commit over to another branch with cherry-pick."
duration: 25m
level: 2
goals:
  - "Explain that rebase creates commits again and makes the history linear"
  - "Move a branch onto a new base with git rebase"
  - "Push a rewritten branch with --force-with-lease"
  - "Carry a chosen commit over with git cherry-pick and resolve the conflict"
sources:
  - {title: "git-rebase", url: "https://git-scm.com/docs/git-rebase"}
  - {title: "Pro Git: Rebasing", url: "https://git-scm.com/book/en/v2/Git-Branching-Rebasing"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-cherry-pick", url: "https://git-scm.com/docs/git-cherry-pick"}
  - {title: "git-commit", url: "https://git-scm.com/docs/git-commit"}
relatedLabs: [git-rebase-linear, git-cherry-pick-hotfix]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

Merge and resolving a conflict (lesson 4): the conflict markers, and marking a file as resolved with `git add`. Pushing a branch to the server (lesson 2).

## What rebase does {#what-rebase-does}

Your branch started from an old commit of `main`, and `main` has moved on. A merge ties the two lines together with a merge commit. Rebase takes another route: the commits of your branch are **created again**, one by one and in order, on top of the new base. The history becomes linear, as if you had started the work from today's `main`.

The final state of the files is the same as with a merge. Only the history differs. One thing matters, though: the commits created again are **new commits** with different hashes. The old commits drop off the branch.

> [!WARNING] Do not rewrite history that others use
> Rebase rewrites history. If you rebase a branch that others have based their work on, they are forced to fix their history by hand. Rebase is for your own private branch.

## Worked example: the blog repository {#example}

The `izohlar` branch started from the first commit of `main`, and three commits have appeared on `main` since:

```terminal
$ cd ~/blog
$ git log --oneline --graph --all
* 0948f27 Hujjat yangilandi
* cfc0696 Sarlavha xatosi tuzatildi
* 1b4a378 Qidiruv qo'shildi
| * a2eb686 Izohlar uchun test
| * 8544df6 Izohlar qo'shildi
|/  
| * f54dcb1 Barqaror 1.0 tayyorlandi
|/  
* c649a76 Boshlang'ich commit
```

We switch to the branch and move it onto the server's `main`:

```terminal
$ git switch izohlar
branch 'izohlar' set up to track 'origin/izohlar'.
Switched to a new branch 'izohlar'
$ git rebase origin/main
Successfully rebased and updated refs/heads/izohlar.
$ git log --oneline --graph
* 57a6363 Izohlar uchun test
* 1a26a9e Izohlar qo'shildi
* 0948f27 Hujjat yangilandi
* cfc0696 Sarlavha xatosi tuzatildi
* 1b4a378 Qidiruv qo'shildi
* c649a76 Boshlang'ich commit
```

The history is now one line. The messages and the order of the two commits are kept, but their hashes changed: `1a26a9e` in place of `8544df6`, and `57a6363` in place of `a2eb686`.

If a conflict appears during a rebase, Git stops. You fix the file as in lesson 4, run `git add` and go on with `git rebase --continue` (it opens an editor for the commit message too). `git rebase --abort` puts the branch back as it was.

## Pushing the rewritten branch {#force-with-lease}

On the server `izohlar` is still on the old commits. A plain push is rejected:

```terminal
$ git push origin izohlar
To git://git.git.svc.cluster.local/blog.git
 ! [rejected]        izohlar -> izohlar (non-fast-forward)
error: failed to push some refs to 'git://git.git.svc.cluster.local/blog.git'
hint: Updates were rejected because the tip of your current branch is behind
hint: its remote counterpart. If you want to integrate the remote changes,
hint: use 'git pull' before pushing again.
hint: See the 'Note about fast-forwards' in 'git push --help' for details.
```

Normally Git only moves a branch on the server forward. Here the old commits have to be replaced by the new ones. The `git pull` from the hint is not what we need in this case: the old commits on the server are exactly what we want to replace. We need a forced push:

```terminal
$ git push --force-with-lease origin izohlar
To git://git.git.svc.cluster.local/blog.git
 + a2eb686...57a6363 izohlar -> izohlar (forced update)
```

`--force-with-lease` replaces the branch on the server only if it is still in the state you last saw (`origin/izohlar`). If someone has pushed a commit to that branch in the meantime, the push is rejected and their work is not lost. `--force` overwrites without that check, so `--force-with-lease` is the safer one. None of these commands touched `main`.

## Cherry-pick: carrying one commit over {#cherry-pick}

Sometimes you need one commit of a branch, not all of it. An example: the `barqaror` branch needs only the fix from `main` (`cfc0696`), not the search feature or the documentation. `git cherry-pick <commit>` applies the change that commit introduced to the current branch as a new commit:

```terminal
$ git switch barqaror
branch 'barqaror' set up to track 'origin/barqaror'.
Switched to a new branch 'barqaror'
$ git cherry-pick cfc0696
Auto-merging sahifa.sh
CONFLICT (content): Merge conflict in sahifa.sh
error: could not apply cfc0696... Sarlavha xatosi tuzatildi
hint: After resolving the conflicts, mark them with
hint: "git add/rm <pathspec>", then run
hint: "git cherry-pick --continue".
…
$ cat sahifa.sh
<<<<<<< HEAD
# sahifa.sh: blog sahifasi (barqaror 1.0)
sarlavha="Blog"
=======
# sahifa.sh: blog sahifasi (ishlab chiqish)
sarlavha="Mening blogim"
>>>>>>> cfc0696 (Sarlavha xatosi tuzatildi)
echo "$sarlavha: $1"
```

The conflict appeared because `barqaror` changed the first line and the fix changed the second line right next to it. The current branch (`HEAD`) is on top, the commit being picked below. Here we need one line from each: the header comment from `barqaror`, the `sarlavha=` value from the fix. We leave the file like this in the editor and continue:

```terminal
$ cat sahifa.sh
# sahifa.sh: blog sahifasi (barqaror 1.0)
sarlavha="Mening blogim"
echo "$sarlavha: $1"
$ git add sahifa.sh
$ git cherry-pick --continue
[barqaror 6c8f524] Sarlavha xatosi tuzatildi
 Date: Tue Dec 1 09:40:00 2026 +0000
 1 file changed, 1 insertion(+), 1 deletion(-)
$ git log --oneline
6c8f524 Sarlavha xatosi tuzatildi
f54dcb1 Barqaror 1.0 tayyorlandi
c649a76 Boshlang'ich commit
$ git push origin barqaror
To git://git.git.svc.cluster.local/blog.git
   f54dcb1..6c8f524  barqaror -> barqaror
```

In a terminal `git cherry-pick --continue` may open the editor (`vi` in the lab environment) to confirm the commit message `[TEKSHIRISH]`: type `:wq` to save the message unchanged and quit. Only the fix reached `barqaror`. `qidiruv.sh` is not there. This is a plain push: the branch only moved forward. If you need several commits, pick them one after another, in the order they have in the history. `git cherry-pick --abort` cancels everything.

## Common mistakes {#mistakes}

- **Merge in place of rebase.** `git merge origin/main` also updates the branch, but it adds a merge commit and the history is not linear.
- **`git pull` after a rebase.** When the push is rejected, Git suggests `git pull`, but after a rebase you do not want the old commits from the server. The command you need: `git push --force-with-lease origin <branch>`.
- **Rebasing on the wrong branch.** Rebase moves the current branch. Run `git switch <branch>` first.
- **Merge in place of cherry-pick.** `git merge main` brings every commit, not the chosen one.
- **Forgetting a related commit.** If the test for the fix is in a commit of its own, pick that one too.

## Recap {#recap}

- `git rebase <base>` creates the commits of the current branch again on top of `<base>`: linear history, new hashes.
- A rewritten branch is pushed with `git push --force-with-lease origin <branch>`.
- `git cherry-pick <commit>` carries the change of one commit over to the current branch. After a conflict: edit, `git add`, `git cherry-pick --continue`.

## Practice {#practice}

In the first lab you move a branch onto today's `main`. In the second you carry only the commits you need over to a release branch.

::lab{id=git-rebase-linear}

::lab{id=git-cherry-pick-hotfix}
