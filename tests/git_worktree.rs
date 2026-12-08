use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Run {
    code: i32,
    stdout: String,
}

/// A fresh sandbox per test (process id + counter): `home/`, `xdg/` and the
/// repos live inside it, so nothing touches the real config or repositories.
struct Sandbox {
    root: PathBuf,
    path_prefix: Option<PathBuf>,
}

impl Sandbox {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "gwt-rust-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::create_dir_all(root.join("xdg")).unwrap();
        // Canonical, so paths printed by git and by us compare equal.
        let root = PathBuf::from(
            std::fs::canonicalize(&root)
                .unwrap()
                .display()
                .to_string()
                .trim_start_matches(r"\\?\"),
        );
        Self {
            root,
            path_prefix: None,
        }
    }

    fn env(&self, cmd: &mut Command) {
        cmd.env("HOME", self.root.join("home"))
            .env("USERPROFILE", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("xdg"))
            .env("GIT_CEILING_DIRECTORIES", &self.root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("NO_COLOR", "1")
            .env("COLUMNS", "80")
            .env_remove("VISUAL")
            .env_remove("EDITOR");
        if let Some(prefix) = &self.path_prefix {
            let mut paths = vec![prefix.clone()];
            paths.extend(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            ));
            cmd.env("PATH", std::env::join_paths(paths).unwrap());
        }
    }

    fn run(&self, args: &[&str]) -> Run {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_git-worktree"));
        cmd.args(args).current_dir(&self.root).stdin(Stdio::null());
        self.env(&mut cmd);
        let out = cmd.output().unwrap();
        Run {
            code: out.status.code().unwrap(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        }
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(dir);
        self.env(&mut cmd);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// `repo/` on `main` with one commit.
    fn repo(&self) -> PathBuf {
        let repo = self.root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        self.git(&repo, &["init", "-q", "-b", "main"]);
        self.git(&repo, &["config", "user.email", "test@test.test"]);
        self.git(&repo, &["config", "user.name", "Test"]);
        self.commit(&repo, "README.md", "initial");
        repo
    }

    fn commit(&self, repo: &Path, file: &str, content: &str) {
        std::fs::write(repo.join(file), format!("{content}\n")).unwrap();
        self.git(repo, &["add", file]);
        self.git(repo, &["commit", "-q", "-m", &format!("update {file}")]);
    }

    /// A branch with one commit, back on main, optionally merged.
    fn branch(&self, repo: &Path, branch: &str, file: &str, merge: bool) {
        self.git(repo, &["checkout", "-q", "-b", branch]);
        self.commit(repo, file, file);
        self.git(repo, &["checkout", "-q", "main"]);
        if merge {
            self.git(
                repo,
                &[
                    "merge",
                    "--no-ff",
                    "-q",
                    branch,
                    "-m",
                    &format!("merge {branch}"),
                ],
            );
        }
    }

    fn worktree(&self, repo: &Path, suffix: &str, branch: &str) -> PathBuf {
        let path = self.root.join(format!("repo-{suffix}"));
        self.git(repo, &["worktree", "add", path.to_str().unwrap(), branch]);
        path
    }

    fn worktrees(&self, repo: &Path) -> String {
        self.git(repo, &["worktree", "list"])
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

// ---- check ----

#[test]
fn check_fails_for_a_missing_path() {
    let sb = Sandbox::new();
    let missing = sb.root.join("nowhere");
    let run = sb.run(&["check", s(&missing)]);
    assert_eq!(run.code, 1);
    assert!(run.stdout.contains("Path does not exist"), "{}", run.stdout);
}

#[test]
fn check_fails_without_linked_worktrees() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    let run = sb.run(&["check", s(&repo)]);
    assert_eq!(run.code, 1);
    assert!(run.stdout.contains("  ERROR  No linked worktrees found."));
    assert!(
        run.stdout
            .contains("  Create one with: git worktree add ../my-branch my-branch")
    );
}

#[test]
fn check_reports_merged_and_unmerged_branches() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feat-merged", "m.txt", true);
    sb.branch(&repo, "feat-unmerged", "u.txt", false);
    sb.worktree(&repo, "merged", "feat-merged");
    sb.worktree(&repo, "unmerged", "feat-unmerged");

    let run = sb.run(&["check", s(&repo)]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("  INFO  Main branch: main."));
    assert!(
        run.stdout
            .contains("| Branch        | Status     | Ahead/Behind |")
    );
    assert!(
        run.stdout
            .contains("| feat-merged   | merged     | +0 / -1      |")
    );
    assert!(
        run.stdout
            .contains("| feat-unmerged | not merged | +1 / -0      |"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains("  WARN  1 worktree branch(es) not merged into main.")
    );

    let only = sb.run(&["check", s(&repo), "--only-unmerged"]);
    assert!(!only.stdout.contains("feat-merged "), "{}", only.stdout);
}

#[test]
fn check_detects_squash_merges_and_is_the_default_command() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feat-squash", "q.txt", false);
    sb.git(&repo, &["merge", "--squash", "feat-squash"]);
    sb.git(&repo, &["commit", "-q", "-m", "squash"]);
    let wt = sb.worktree(&repo, "squash", "feat-squash");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_git-worktree"));
    cmd.current_dir(&wt).stdin(Stdio::null());
    sb.env(&mut cmd);
    let out = String::from_utf8_lossy(&cmd.output().unwrap().stdout).into_owned();
    assert!(out.contains("squash/rebase merged"), "{out}");
    assert!(
        out.contains("All worktree branches are merged into main."),
        "{out}"
    );
}

// ---- clean ----

fn merged_repo(sb: &Sandbox, branch: &str) -> PathBuf {
    let repo = sb.repo();
    sb.branch(&repo, branch, "m.txt", true);
    sb.worktree(&repo, "wt", branch);
    repo
}

#[test]
fn clean_dry_run_changes_nothing() {
    let sb = Sandbox::new();
    let repo = merged_repo(&sb, "feat-merged");
    let run = sb.run(&["clean", s(&repo), "--dry-run"]);
    assert_eq!(run.code, 0);
    assert!(run.stdout.contains("  INFO  Worktrees to remove:"));
    assert!(run.stdout.contains("| feat-merged | merged |"));
    assert!(run.stdout.contains("Dry run: no changes were made."));
    assert!(sb.worktrees(&repo).contains("feat-merged"));
}

#[test]
fn clean_removes_merged_worktrees_with_yes() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feat-merged", "m.txt", true);
    sb.branch(&repo, "feat-unmerged", "u.txt", false);
    sb.worktree(&repo, "merged", "feat-merged");
    sb.worktree(&repo, "unmerged", "feat-unmerged");

    let run = sb.run(&["clean", s(&repo), "--yes", "--delete-branch"]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("  Removed worktree feat-merged ."));
    assert!(run.stdout.contains("DONE"));
    assert!(run.stdout.contains("Removed 1 worktree(s)."));
    assert!(run.stdout.contains("Deleted 1 branch(es)."));
    let after = sb.worktrees(&repo);
    assert!(!after.contains("feat-merged") && after.contains("feat-unmerged"));
    assert!(
        sb.git(&repo, &["branch", "--list", "feat-merged"])
            .trim()
            .is_empty()
    );
}

#[test]
fn clean_refuses_without_confirmation_when_not_interactive() {
    let sb = Sandbox::new();
    let repo = merged_repo(&sb, "feat-merged");
    let run = sb.run(&["clean", s(&repo)]);
    assert_eq!(run.code, 0);
    assert!(
        run.stdout.contains(
            "Refusing to remove worktrees without confirmation. Pass --yes or --dry-run."
        )
    );
    assert!(run.stdout.contains("  WARN  Aborted."));
    assert!(sb.worktrees(&repo).contains("feat-merged"));
}

#[test]
fn clean_reports_nothing_when_no_branch_is_merged() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feat-unmerged", "u.txt", false);
    sb.worktree(&repo, "wt", "feat-unmerged");
    let run = sb.run(&["clean", s(&repo), "--yes"]);
    assert_eq!(run.code, 0);
    assert!(
        run.stdout
            .contains("Nothing to clean — no merged worktree branches found.")
    );
}

#[test]
fn clean_keeps_protected_branches() {
    let sb = Sandbox::new();
    let repo = merged_repo(&sb, "release/1.0");
    let run = sb.run(&["clean", s(&repo), "--protect=release/*", "--yes"]);
    assert!(run.stdout.contains("  INFO  Protected: release/*."));
    assert!(run.stdout.contains("Protected (kept): release/1.0."));
    assert!(run.stdout.contains("Nothing to clean"));
    assert!(sb.worktrees(&repo).contains("release/1.0"));
}

#[test]
fn clean_honors_the_config_file_unless_no_config() {
    let sb = Sandbox::new();
    let repo = merged_repo(&sb, "feat-merged");
    assert_eq!(sb.run(&["config:protect", "feat-merged", s(&repo)]).code, 0);

    let run = sb.run(&["clean", s(&repo), "--yes"]);
    assert!(run.stdout.contains("Nothing to clean"), "{}", run.stdout);

    let run = sb.run(&["clean", s(&repo), "--yes", "--no-config"]);
    assert!(
        run.stdout.contains("Removed 1 worktree(s)."),
        "{}",
        run.stdout
    );
    assert!(!sb.worktrees(&repo).contains("feat-merged"));
}

// ---- add ----

#[test]
fn add_uses_an_existing_local_branch_and_the_suffix_after_the_last_slash() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feature/foo", "f.txt", false);
    let run = sb.run(&["add", "feature/foo", s(&repo), "--no-fetch"]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("Mode: existing local branch."));
    assert!(run.stdout.contains("  Created worktree feature/foo ."));
    assert!(sb.root.join("repo-foo").is_dir());
}

#[test]
fn add_creates_a_new_branch_without_a_tty() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    // stdin is not a terminal: the confirmation takes its default (yes).
    let run = sb.run(&["add", "brand-new", s(&repo), "--no-fetch"]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("new branch from main"));
    assert!(sb.root.join("repo-brand-new").is_dir());
    assert!(sb.worktrees(&repo).contains("brand-new"));
}

#[test]
fn add_tracks_a_remote_branch() {
    let sb = Sandbox::new();
    let origin = sb.repo();
    sb.branch(&origin, "hotfix", "h.txt", false);
    let clone = sb.root.join("clone");
    sb.git(&sb.root, &["clone", "-q", s(&origin), s(&clone)]);
    let run = sb.run(&["add", "hotfix", s(&clone)]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("tracking origin/hotfix"));
    assert!(sb.root.join("clone-hotfix").is_dir());
}

#[test]
fn add_fails_when_the_target_exists() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    std::fs::create_dir_all(sb.root.join("repo-feature")).unwrap();
    let run = sb.run(&["add", "feature", s(&repo), "--no-fetch", "--yes"]);
    assert_eq!(run.code, 1);
    assert!(run.stdout.contains("Target path already exists"));
}

#[test]
fn add_copies_files_and_runs_hooks() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    std::fs::write(repo.join(".env"), "APP_ENV=local").unwrap();
    std::fs::create_dir_all(repo.join("keys/sub")).unwrap();
    std::fs::write(repo.join("keys/sub/k.pem"), "k").unwrap();
    let target = sb.root.join("custom-wt");
    let run = sb.run(&[
        "add",
        "feature",
        s(&repo),
        "--no-fetch",
        "--yes",
        "--copy=.env",
        "--copy",
        "keys",
        "--copy=missing.json",
        "--run=git status",
        "--run=git definitely-not-a-command",
        &format!("--target={}", s(&target)),
    ]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert_eq!(
        std::fs::read_to_string(target.join(".env")).unwrap(),
        "APP_ENV=local"
    );
    assert!(target.join("keys/sub/k.pem").is_file());
    assert!(run.stdout.contains("  Copied .env ."));
    assert!(
        run.stdout
            .contains("Skipped copy (not found in main worktree): missing.json")
    );
    assert!(run.stdout.contains("  INFO  Running: git status."));
    assert!(run.stdout.contains("  Ran git status ."));
    assert!(
        run.stdout
            .contains("Command failed (exit 1): git definitely-not-a-command")
    );
}

#[test]
fn add_reads_copy_and_run_from_the_config_file() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    std::fs::write(repo.join(".env"), "X=1").unwrap();
    // Seed the file through the CLI, then add the `add` section by hand.
    sb.run(&["config:protect", "develop", s(&repo)]);
    let file = std::fs::read_dir(sb.root.join("xdg/git-worktree"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(
        &file,
        r#"{"protect":{"enabled":true,"branches":["develop"]},"add":{"copy":[".env"],"run":["git status"]}}"#,
    )
    .unwrap();
    let run = sb.run(&["add", "feature", s(&repo), "--no-fetch", "--yes"]);
    assert!(run.stdout.contains("  Copied .env ."), "{}", run.stdout);
    assert!(run.stdout.contains("  Ran git status ."));

    let run = sb.run(&[
        "add",
        "other",
        s(&repo),
        "--no-fetch",
        "--yes",
        "--no-config",
    ]);
    assert!(!run.stdout.contains("Copied"), "{}", run.stdout);
}

// ---- remove / path / list / prune ----

#[test]
fn remove_by_branch_and_refuses_main_or_unknown() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feature", "f.txt", false);
    let wt = sb.worktree(&repo, "wt", "feature");

    let run = sb.run(&["remove", "main", s(&repo), "--yes"]);
    assert_eq!(run.code, 1);
    assert!(run.stdout.contains("Refusing to remove the main worktree."));

    let run = sb.run(&["remove", "ghost", s(&repo), "--yes"]);
    assert_eq!(run.code, 1);
    assert!(run.stdout.contains("No worktree found matching 'ghost'."));

    let run = sb.run(&["remove", "feature", s(&repo)]);
    assert_eq!(run.code, 0);
    assert!(
        run.stdout
            .contains("Refusing to remove a worktree without confirmation. Pass --yes.")
    );
    assert!(wt.is_dir());

    std::fs::write(wt.join("dirty.txt"), "x").unwrap();
    let run = sb.run(&["remove", "feature", s(&repo)]);
    assert!(
        run.stdout
            .contains("Worktree 'feature' has uncommitted changes.")
    );
    assert!(
        run.stdout
            .contains("Refusing to remove dirty worktree 'feature' without --force or --yes.")
    );

    let run = sb.run(&["remove", "feature", s(&repo), "--yes", "--force"]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(run.stdout.contains("  Removed worktree feature ."));
    assert!(!run.stdout.contains("Herd"));
    assert!(!wt.is_dir());
}

#[test]
fn path_prints_the_worktree_path() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feature", "f.txt", false);
    sb.worktree(&repo, "wt", "feature");
    let run = sb.run(&["path", "feature", s(&repo)]);
    assert_eq!(run.code, 0);
    assert!(run.stdout.trim_end().ends_with("repo-wt"), "{}", run.stdout);
    assert_eq!(run.stdout.lines().count(), 1);
    assert_eq!(sb.run(&["path", "ghost", s(&repo)]).code, 1);
}

#[test]
fn list_worktrees_with_and_without_status() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.branch(&repo, "feat-unmerged", "u.txt", false);
    sb.worktree(&repo, "unmerged", "feat-unmerged");

    let run = sb.run(&["list-worktrees", s(&repo)]);
    assert_eq!(run.code, 0);
    assert!(
        run.stdout
            .contains("| Type   | Branch        | HEAD    | Path")
    );
    assert!(run.stdout.contains("| linked | feat-unmerged |"));

    let run = sb.run(&["list-worktrees", s(&repo), "--status"]);
    assert!(
        run.stdout.contains("| Merge      | State |"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("| not merged | clean |"));
}

#[test]
fn prune_reports_and_removes_stale_records() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    let run = sb.run(&["prune", s(&repo)]);
    assert!(
        run.stdout
            .contains("Nothing to prune — no stale worktree records.")
    );

    sb.branch(&repo, "feature", "f.txt", false);
    let wt = sb.worktree(&repo, "wt", "feature");
    std::fs::remove_dir_all(&wt).unwrap();
    let run = sb.run(&["prune", s(&repo), "--dry-run"]);
    assert!(
        run.stdout.contains("Dry run: no records were removed."),
        "{}",
        run.stdout
    );
    let run = sb.run(&["prune", s(&repo)]);
    assert!(run.stdout.contains("Pruned stale worktree records."));
    assert!(!sb.worktrees(&repo).contains("feature"));
}

#[test]
fn commands_fail_outside_a_git_repository() {
    let sb = Sandbox::new();
    let run = sb.run(&["list-worktrees", s(&sb.root)]);
    assert_eq!(run.code, 1);
    assert!(run.stdout.contains("  ERROR  Not a git repository: "));
}

// ---- config ----

#[test]
fn config_protect_show_unprotect_enable_disable() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    let p = s(&repo);

    let run = sb.run(&["config:protect", "develop", p]);
    assert!(run.stdout.contains("  Protected develop ."));
    let run = sb.run(&["config:protect", "develop", p]);
    assert!(run.stdout.contains("  WARN  Already protected: develop."));
    sb.run(&["config:protect", "alpha", p]);

    let run = sb.run(&["config:show", p]);
    assert!(
        run.stdout.contains("  INFO  Enabled: yes."),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("| alpha   |\n| develop |"));
    // No remote: directory name + sha1 of the common git dir.
    assert!(run.stdout.contains("  INFO  Slug: repo-"));

    sb.run(&["config:disable", p]);
    let file = std::fs::read_dir(sb.root.join("xdg/git-worktree"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "{\n    \"protect\": {\n        \"enabled\": false,\n        \"branches\": [\n            \"alpha\",\n            \"develop\"\n        ]\n    }\n}"
    );
    sb.run(&["config:enable", p]);

    let run = sb.run(&["config:unprotect", "develop", p]);
    assert!(run.stdout.contains("  Unprotected develop ."));
    let run = sb.run(&["config:unprotect", "ghost", p]);
    assert!(run.stdout.contains("Not protected: ghost"));
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("\"enabled\": true")
    );
}

#[test]
fn config_slug_comes_from_the_origin_remote() {
    let sb = Sandbox::new();
    let repo = sb.repo();
    sb.git(
        &repo,
        &["remote", "add", "origin", "git@github.com:Acme/My-Repo.git"],
    );
    let run = sb.run(&["config:show", s(&repo)]);
    assert!(run.stdout.contains("Slug: acme-my-repo."), "{}", run.stdout);
    assert!(run.stdout.contains("acme-my-repo.json"));
}

#[test]
fn config_herd_toggles_the_global_setting() {
    let sb = Sandbox::new();
    let run = sb.run(&["config:herd"]);
    assert!(run.stdout.contains("Herd unlink on remove: disabled."));
    let run = sb.run(&["config:herd", "enable"]);
    assert!(run.stdout.contains("  Herd unlink on remove enabled ."));
    assert!(
        std::fs::read_to_string(sb.root.join("home/.git-worktree/config.json"))
            .unwrap()
            .contains("\"unlink_on_remove\": true")
    );
    let run = sb.run(&["config:herd", "status"]);
    assert!(run.stdout.contains("Herd unlink on remove: enabled."));
    let run = sb.run(&["config:herd", "bogus"]);
    assert_eq!(run.code, 1);
    assert!(
        run.stdout
            .contains("Unknown action 'bogus'. Use enable, disable, or status.")
    );
}

#[test]
fn remove_runs_herd_unlink_when_enabled() {
    let mut sb = Sandbox::new();
    // A fake `herd` first on PATH, so the real one is never called.
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    if cfg!(windows) {
        std::fs::write(bin.join("herd.bat"), "@echo unlinked\r\n").unwrap();
    } else {
        let herd = bin.join("herd");
        std::fs::write(&herd, "#!/bin/sh\necho unlinked\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&herd, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    sb.path_prefix = Some(bin);

    let repo = sb.repo();
    sb.branch(&repo, "feature", "f.txt", true);
    let wt = sb.worktree(&repo, "wt", "feature");
    sb.run(&["config:herd", "enable"]);
    let run = sb.run(&["remove", "feature", s(&repo), "--yes"]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    assert!(
        run.stdout.contains("  Unlinked from Herd ."),
        "{}",
        run.stdout
    );
    assert!(!wt.is_dir());
}

// ---- misc ----

#[test]
fn shell_init_prints_posix_and_fish_functions() {
    let sb = Sandbox::new();
    let run = sb.run(&["shell-init", "bash"]);
    assert!(run.stdout.contains("gwt() {"));
    assert!(
        run.stdout
            .contains("dir=\"$(git-worktree path \"$@\")\" && cd \"$dir\" || return")
    );
    let run = sb.run(&["shell-init", "fish"]);
    assert!(run.stdout.contains("function gwt"));
}

#[test]
fn list_prints_the_command_summary() {
    let sb = Sandbox::new();
    let run = sb.run(&["list"]);
    assert!(run.stdout.starts_with("Git Worktree  "));
    assert!(run.stdout.contains("  config:unprotect Remove a branch"));
}
