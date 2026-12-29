![git-worktree-rust](banners/git-worktree-rust.png)

# git-worktree-rust

Audit the git worktrees of a repository: report whether each worktree's branch is already merged into the main branch (direct, fast-forward, squash or rebase), clean the merged ones, and add, remove, list, prune, jump to or open worktrees. One native `git-worktree` binary.

```console
> git-worktree

   INFO  Repository: D:\projects\app.

   INFO  Main branch: main.


+---------+------------+--------------+-------------------------+
| Branch  | Status     | Ahead/Behind | Worktree                |
+---------+------------+--------------+-------------------------+
| feature | merged     | +0 / -3      | D:/projects/app-feature |
| hotfix  | not merged | +2 / -0      | D:/projects/app-hotfix  |
+---------+------------+--------------+-------------------------+

   WARN  1 worktree branch(es) not merged into main.
```

It replaces [git-worktree-cli](https://github.com/jeffersongoncalves/git-worktree-cli), the PHP version: same `git-worktree` command, same options and config files, no runtime to install.

## Install

**Scoop**

```console
scoop bucket add git-worktree-rust https://github.com/jeffersongoncalves/git-worktree-rust
scoop install git-worktree-rust
```

**winget**

```console
winget install JeffersonGoncalves.GitWorktreeRust
```

**Cargo**

```console
cargo install jeffersongoncalves-git-worktree-rust
```

**Download**: grab the archive for your machine from [Releases](https://github.com/jeffersongoncalves/git-worktree-rust/releases) (`x86_64-pc-windows-msvc` for most PCs, `aarch64-pc-windows-msvc` for ARM) and put `git-worktree.exe` in a folder on your `PATH`. Linux (static musl) and macOS builds are there too.

Coming from git-worktree-cli? Run `composer global remove jeffersongoncalves/git-worktree-cli` first so the two `git-worktree` commands don't clash. Your config files keep working.

`git` must be on `PATH`.

## Usage

### Check merge status

```console
git-worktree                          # audit the current directory (the default command)
git-worktree /path/to/repo            # audit another repo
git-worktree check --main=develop     # force the main branch (otherwise auto-detected)
git-worktree check --only-unmerged    # only show branches that are NOT merged
```

For each linked worktree (the main worktree and bare repos are skipped):

1. Detached HEAD or the main branch itself: skipped.
2. Branch tip equals main tip: **same as main**.
3. Branch tip is an ancestor of main: **merged**.
4. `git cherry main branch` finds an equivalent patch on main for every commit: **squash/rebase merged**.
5. Anything else: **not merged**.

Ahead/behind counts come from `git rev-list --left-right --count branch...main`.

The main branch is `--main` when that ref exists, else the remote default branch (`origin/HEAD`), else the first of `main`, `master`, `develop`, `trunk` that exists.

### Add a worktree

```console
git-worktree add feature                 # existing local branch -> <repo-parent>/<repo>-feature
git-worktree add feature/foo             # suffix after the last "/" -> <repo-parent>/<repo>-foo
git-worktree add hotfix/login            # existing remote branch: tracks origin/hotfix/login
git-worktree add my-new-feature --yes    # new branch from the detected main, no prompt
git-worktree add 2.x --from=3.x --yes    # new branch from another base ref
git-worktree add my-feat --target=/tmp/wt-myfeat
git-worktree add my-feat --no-fetch      # skip `git fetch` (local refs only)
git-worktree add my-feat --remote=upstream
git-worktree add my-feat --no-submodules # skip `git submodule update --init --recursive`
git-worktree add my-feat --copy=.env --copy=auth.json               # copy untracked files from the main worktree
git-worktree add my-feat --run="composer install" --run="php artisan key:generate"
git-worktree add my-feat --no-config     # ignore the per-repo add.copy / add.run config
```

Resolution order: existing local branch, then existing remote branch (creates a tracking branch), then a new branch from `--from` or the detected main. `--run` commands go through the platform shell (`cmd` on Windows, `sh` elsewhere) inside the new worktree.

Without a terminal on stdin (scripts, CI, AI agents) or with `-n`, nothing prompts: `add` creates the new branch (the prompt's default), `remove` and `clean` refuse unless `--yes`.

### Clean merged worktrees

```console
git-worktree clean --dry-run                        # preview, changes nothing
git-worktree clean                                  # confirm, then remove
git-worktree clean --yes --delete-branch            # no prompt, also delete the local branches
git-worktree clean --yes --delete-branch --force    # dirty worktrees too, branches with -D
git-worktree clean --strict                         # only direct merges (no squash/rebase detection)
git-worktree clean --protect=develop --protect="release/*"   # never remove these (globs allowed)
git-worktree clean --no-config                      # ignore the per-repo protected-branches file
```

### Remove, list, prune

```console
git-worktree remove feature/login                       # prompts; warns when dirty
git-worktree remove feature/login --yes --delete-branch
git-worktree remove feature/login --force --yes         # uncommitted changes are lost
git-worktree list-worktrees                             # type, branch, HEAD, path
git-worktree list-worktrees --status                    # plus merge status and clean/dirty
git-worktree prune                                      # drop records of deleted worktree dirs
git-worktree prune --dry-run
```

### Jump to or open a worktree

```console
cd "$(git-worktree path feature/login)"
git-worktree open feature/login                 # $VISUAL, $EDITOR, then "code"
git-worktree open feature/login --editor=subl
```

`gwt cd <branch>` shell helper:

```console
eval "$(git-worktree shell-init)"          # bash / zsh: add to ~/.bashrc or ~/.zshrc
git-worktree shell-init fish | source      # fish: add to ~/.config/fish/config.fish
```

Any other `gwt <args>` forwards to `git-worktree`.

### Update

```console
git-worktree self-update            # download and install the latest release
git-worktree self-update --check    # only check
```

## Config

**Per repo**: `${XDG_CONFIG_HOME:-~/.config}/git-worktree/<owner>-<repo>.json`. The slug comes from the `origin` remote, else the directory name plus a short hash.

```json
{
    "protect": {
        "enabled": true,
        "branches": ["develop", "release/*", "staging"]
    },
    "add": {
        "copy": [".env", "auth.json"],
        "run": ["composer install"]
    }
}
```

```console
git-worktree config:protect develop
git-worktree config:protect "release/*"
git-worktree config:unprotect develop
git-worktree config:show              # slug, file, enabled flag, branches, add.copy / add.run
git-worktree config:disable           # keep the file, ignore it
git-worktree config:enable
```

Protected branches from the file and from `--protect` are combined on every `clean`; the main branch is always skipped anyway.

**Global**: `~/.git-worktree/config.json`. Run [Laravel Herd](https://herd.laravel.com)'s `herd unlink` in a worktree before `remove`/`clean` deletes it (off by default; warns, never fails, when `herd` is missing):

```console
git-worktree config:herd enable
git-worktree config:herd disable
git-worktree config:herd status   # the default
```

## Exit codes

`0` on success (including "nothing to clean" and an aborted prompt), `1` on errors: not a git repository, no linked worktrees (`check`, `clean`), main branch not found, worktree not found, a failed git command, or a usage error.

## License

MIT. See [LICENSE.md](LICENSE.md).
