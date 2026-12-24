---
kind: lesson
course: GIT-101
module: 3
slug: maxfiy-malumotni-tarixdan-tozalash
locale: en
title: "Cleaning a secret out of history"
summary: "We look at why a password or key that got into the history must be replaced first, and then how to remove the file from every commit and tag with git filter-branch."
duration: 25m
level: 3
goals:
  - "Show that deleting a file in a new commit does not remove the secret from history"
  - "Explain why a leaked key must be replaced in any case"
  - "Remove a file from every commit, branch and tag with git filter-branch"
  - "Send the rewritten history with a forced push and check the result"
  - "Keep the file from being added again with .gitignore"
sources:
  - {title: "git-filter-branch", url: "https://git-scm.com/docs/git-filter-branch"}
  - {title: "Pro Git: Rewriting History", url: "https://git-scm.com/book/en/v2/Git-Tools-Rewriting-History"}
  - {title: "GitHub Docs: Removing sensitive data from a repository", url: "https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository"}
  - {title: "gitignore", url: "https://git-scm.com/docs/gitignore"}
  - {title: "git-rm", url: "https://git-scm.com/docs/git-rm"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-check-ignore", url: "https://git-scm.com/docs/git-check-ignore"}
  - {title: "git-rebase (Recovering from upstream rebase)", url: "https://git-scm.com/docs/git-rebase"}
relatedLabs: [git-secret-purge]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## What you need to know first {#prerequisites}

Reading history and tags (lesson 3), rewriting history and forced pushes (lesson 5). The commands in this lesson change history in a way that cannot be undone, so make sure you understand each step as you do it.

## Replace the key first {#rotate-first}

If a password, token or API key got into a commit and was pushed to the server, treat it as **exposed**. The first thing to do is not in Git: revoke the key at the service that issued it and get a new one.

> [!SECURITY] Cleaning history does not save the key
> The GitHub documentation says this plainly: if a secret (a password, token or credential) has leaked, first revoke or rotate it. If you only rewrite the history and force-push, the same commits remain elsewhere: in any clone of the repository and in its forks. You cannot remove the data from other people's clones.

Cleaning the history is the second step: it keeps the repository tidy and the old key out of plain sight. Once the key has been replaced, rewriting history is not always needed. In this lesson we learn how it is done.

## Why a plain delete is not enough {#why-not-rm}

`git rm` removes a file only from the **next** commit. The old commits do not change, and the file stays in them. An example: in the `portfolio` repository `db.conf` was added in the second commit, changed once more later, and the tag `v1.0` was put in between:

```terminal
$ cd ~/portfolio
$ git log --oneline --decorate
33e6ddd (HEAD -> main, origin/main, origin/HEAD) Aloqa sahifasi
eebbddc Baza manzili o'zgardi
bc2084b (tag: v1.0) Loyihalar sahifasi
e5e9031 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
$ git show e5e9031:db.conf
DB_HOST=db.misol.local
DB_PAROL=misol-parol-4f9a2c71
```

Anyone who knows the hash can read the password with `git show`. The file is in four commits (from `e5e9031` on), and the tag `v1.0` points at one of them. So all of those commits have to be created again.

## Which tool {#tool}

The Git documentation recommends a separate tool, `git filter-repo`, for filtering history and warns that `git filter-branch` has many pitfalls. But `git filter-repo` is not part of Git and is not installed in the lab environment. `git filter-branch` comes with Git itself, so that is what we use here. Removing one file is a ready example in its documentation.

## Worked example: rewriting the history {#example}

```terminal
$ git filter-branch --index-filter 'git rm -q --cached --ignore-unmatch db.conf' --tag-name-filter cat -- --all
WARNING: git-filter-branch has a glut of gotchas generating mangled history
	 rewrites.  Hit Ctrl-C before proceeding to abort, then use an
	 alternative filtering tool such as 'git filter-repo'
	 (https://github.com/newren/git-filter-repo/) instead.  See the
	 filter-branch manual page for more details; to squelch this warning,
	 set FILTER_BRANCH_SQUELCH_WARNING=1.
Proceeding with filter-branch...

Rewrite 33e6dddf59bb9424523915a41b394f2a6702c9ba (5/5) (0 seconds passed, remaining 0 predicted)
Ref 'refs/heads/main' was rewritten
Ref 'refs/remotes/origin/main' was rewritten
WARNING: Ref 'refs/remotes/origin/main' is unchanged
Ref 'refs/tags/v1.0' was rewritten
v1.0 -> v1.0 (bc2084b84655c9e7a4e7ecb88bfa1c492ddbd67e -> 9d54c7a19477227dffa445cadafc558822b1e063)
```

After the warning Git waits for a few seconds and then starts. The parts of the command:

| Part | What it is for |
|---|---|
| `--index-filter '<command>'` | runs `<command>` on the index of every commit |
| `git rm -q --cached --ignore-unmatch db.conf` | removes the file from the index. `--ignore-unmatch` avoids an error in commits that do not have the file |
| `--tag-name-filter cat` | moves the tags to the rewritten commits as well, keeping their names |
| `-- --all` | rewrites every branch and tag |

The result: the first commit did not change (the file was not in it), the others got new hashes, `v1.0` moved to a new commit, and the file is gone from the working tree too:

```terminal
$ git log --oneline --decorate
4aa5fcc (HEAD -> main, origin/main, origin/HEAD) Aloqa sahifasi
b560610 Baza manzili o'zgardi
9d54c7a (tag: v1.0) Loyihalar sahifasi
2450a58 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
```

The commit messages and the other files are kept. Now we write the file into `.gitignore` so that it is not added again by accident:

```terminal
$ echo "db.conf" >> .gitignore
$ git add .gitignore
$ git commit -m "db.conf e'tiborsiz qoldirildi"
[main cb0e687] db.conf e'tiborsiz qoldirildi
 1 file changed, 1 insertion(+)
 create mode 100644 .gitignore
$ git check-ignore -v db.conf
.gitignore:1:db.conf	db.conf
```

`.gitignore` affects only untracked files. That is why we took the file out of the history first and ignored it afterwards.

## Updating the server {#force-push}

The server still has the old history. A plain push is rejected, because the new history does not continue the old one. We force-push both the branch and the tag:

```terminal
$ git push --force origin main v1.0
To git://git.git.svc.cluster.local/portfolio.git
 + 33e6ddd...cb0e687 main -> main (forced update)
 + 483b226...b598645 v1.0 -> v1.0 (forced update)
```

You must name the tag: if it is not pushed, `v1.0` on the server keeps pointing at the old commit with the password.

> [!WARNING] --force-with-lease does not work here
> `-- --all` rewrote the local `origin/main` marker too, so it no longer reflects the real state of the server. `git push --force-with-lease origin main v1.0` is rejected with `! [rejected] main -> main (stale info)`. `--force` overwrites without a check: use it only when you know exactly what you are doing.

## Checking {#verify}

We take a clean copy from the server and check that neither the file nor the password is left in it:

```terminal
$ git clone -q --mirror git://git.git.svc.cluster.local/portfolio.git ~/tekshiruv.git
$ git -C ~/tekshiruv.git log --oneline --all -- db.conf
$ git -C ~/tekshiruv.git log --oneline --decorate --all
cb0e687 (HEAD -> main) db.conf e'tiborsiz qoldirildi
4aa5fcc Aloqa sahifasi
b560610 Baza manzili o'zgardi
9d54c7a (tag: v1.0) Loyihalar sahifasi
2450a58 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
```

The first `git log` printed nothing: `db.conf` is in none of the commits reachable from the server's branches and tags.

Your own copy still has the old commits, though. `git filter-branch` keeps a backup of the original state under `refs/original/`:

```terminal
$ git grep -c "misol-parol" refs/original/refs/heads/main
refs/original/refs/heads/main:db.conf:1
```

This is one more reason the key must be replaced: even after the history is rewritten, the old commits remain in your copy and in other people's copies. Your colleagues have to discard their old copy and clone the repository again.

## Common mistakes {#mistakes}

- **Deleting the file only in a new commit.** `git rm db.conf` and a commit: the password stays in the old commits.
- **Forgetting the tags.** Without `--tag-name-filter cat`, or if the tag is not force-pushed, the tag keeps holding the old commit.
- **Rewriting only one branch.** The file can still be found through another branch or tag. Use `-- --all`.
- **Forgetting the forced push.** The cleanup stays in your copy only.
- **Forgetting `.gitignore`.** The file may get into the history again at the next `git add`.
- **Not replacing the key.** The most dangerous mistake: the history looks clean, but someone has the key.

## Recap {#recap}

- First revoke and replace the key, then clean the history.
- `git filter-branch --index-filter 'git rm -q --cached --ignore-unmatch <file>' --tag-name-filter cat -- --all` removes the file from every commit and tag.
- Then `.gitignore`, a forced push (the branch and the tags) and a check on a clean copy.

## Practice {#practice}

In the lab you remove a secret file that got into the history from every commit and tag, and update the server.

::lab{id=git-secret-purge}
