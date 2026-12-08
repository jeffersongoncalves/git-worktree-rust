mod config;
mod git;
mod out;

use clap::{Parser, Subcommand};
use git::{MergeStatus, Status, Worktree};
use out::Out;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::{Command as Process, ExitCode};

const REPO_OWNER: &str = "jeffersongoncalves";
const REPO_NAME: &str = "git-worktree-rust";
const SEP: char = std::path::MAIN_SEPARATOR;

/// Audit git worktrees and check whether their branches are merged into the main branch.
#[derive(Parser)]
#[command(name = "git-worktree", version, infer_subcommands = true)]
struct Cli {
    /// Do not ask any interactive question
    #[arg(short = 'n', long = "no-interaction", global = true, hide = true)]
    no_interaction: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a worktree for a new or existing branch
    Add {
        /// Branch name (new or existing)
        branch: String,
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Base ref for a brand-new branch (auto-detected main when omitted)
        #[arg(long)]
        from: Option<String>,
        /// Remote used to validate the branch
        #[arg(long, default_value = "origin")]
        remote: String,
        /// Skip `git fetch` before validating the branch on the remote
        #[arg(long)]
        no_fetch: bool,
        /// Override the worktree directory (defaults to <repo-parent>/<repo>-<suffix>)
        #[arg(long)]
        target: Option<String>,
        /// Skip recursive submodule init in the new worktree
        #[arg(long)]
        no_submodules: bool,
        /// Copy a file/dir (e.g. .env) from the main worktree into the new one (repeatable)
        #[arg(long)]
        copy: Vec<String>,
        /// Run a command inside the new worktree after creation (repeatable)
        #[arg(long)]
        run: Vec<String>,
        /// Ignore the per-repo add.copy / add.run config
        #[arg(long)]
        no_config: bool,
        /// Skip confirmation when creating a new branch
        #[arg(short, long)]
        yes: bool,
    },
    /// Check whether worktree branches have been merged into the main branch
    Check {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Name of the main branch (auto-detected when omitted)
        #[arg(long)]
        main: Option<String>,
        /// Only show worktrees whose branches are not merged
        #[arg(long)]
        only_unmerged: bool,
    },
    /// Remove worktrees whose branches are already merged into the main branch
    Clean {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Name of the main branch (auto-detected when omitted)
        #[arg(long)]
        main: Option<String>,
        /// Show what would be removed without removing anything
        #[arg(long)]
        dry_run: bool,
        /// Also delete the local branch after removing the worktree
        #[arg(long)]
        delete_branch: bool,
        /// Force removal (pass --force to git worktree remove, use -D to delete branch)
        #[arg(long)]
        force: bool,
        /// Only consider branches directly merged (exclude squash/rebase detection)
        #[arg(long)]
        strict: bool,
        /// Branch name or glob to never remove (repeatable, e.g. --protect=develop --protect=release/*)
        #[arg(long)]
        protect: Vec<String>,
        /// Ignore the per-repo protected-branches config file
        #[arg(long)]
        no_config: bool,
        /// Skip confirmation prompt
        #[arg(short, long)]
        yes: bool,
    },
    /// List all worktrees registered in the repository
    #[command(name = "list-worktrees")]
    ListWorktrees {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Include merge status against the main branch and a dirty flag
        #[arg(long)]
        status: bool,
        /// Name of the main branch (used with --status; auto-detected when omitted)
        #[arg(long)]
        main: Option<String>,
    },
    /// Open a worktree in your editor
    Open {
        /// Branch name or path of the worktree
        target: String,
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Editor command to use (defaults to $VISUAL, $EDITOR, then "code")
        #[arg(long)]
        editor: Option<String>,
    },
    /// Print the absolute path of a worktree (for shell cd integration)
    Path {
        /// Branch name or path of the worktree
        target: String,
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
    },
    /// Prune stale worktree administrative records (git worktree prune)
    Prune {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Show what would be pruned without removing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a single worktree by branch name or path
    Remove {
        /// Branch name or path of the worktree to remove
        target: String,
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
        /// Also delete the local branch after removing the worktree
        #[arg(long)]
        delete_branch: bool,
        /// Force removal (pass --force to git, use -D to delete branch)
        #[arg(long)]
        force: bool,
        /// Skip confirmation prompt
        #[arg(short, long)]
        yes: bool,
    },
    /// Update the git-worktree CLI to the latest version
    SelfUpdate {
        /// Only check for updates without installing
        #[arg(long)]
        check: bool,
    },
    /// Print a shell function enabling `gwt cd <branch>` to change directory
    ShellInit {
        /// Target shell: bash, zsh or fish (auto-detected from $SHELL when omitted)
        shell: Option<String>,
    },
    /// Disable the protected-branches config for this repository (clean ignores it)
    #[command(name = "config:disable")]
    ConfigDisable {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
    },
    /// Enable the protected-branches config for this repository
    #[command(name = "config:enable")]
    ConfigEnable {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
    },
    /// Toggle automatically running `herd unlink` before removing a worktree (global setting)
    #[command(name = "config:herd")]
    ConfigHerd {
        /// enable, disable, or status
        #[arg(default_value = "status")]
        action: String,
    },
    /// Add a branch (or glob) to the protected list for this repository
    #[command(name = "config:protect")]
    ConfigProtect {
        /// Branch name or glob to protect (e.g. develop or release/*)
        branch: String,
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
    },
    /// Show the resolved protected-branches config for this repository
    #[command(name = "config:show")]
    ConfigShow {
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
    },
    /// Remove a branch (or glob) from the protected list for this repository
    #[command(name = "config:unprotect")]
    ConfigUnprotect {
        /// Branch name or glob to remove from the protected list
        branch: String,
        /// Path to the git repository (defaults to the current directory)
        path: Option<String>,
    },
    /// List commands
    #[command(hide = true)]
    List,
}

/// `check` is the default command: `git-worktree`, `git-worktree --main=x`
/// run it, like Laravel Zero's default command (a first positional is a command name).
fn argv() -> Vec<OsString> {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    let rest: Vec<String> = args
        .iter()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if runs_default(&rest) {
        args.insert(1, "check".into());
    }
    args
}

const COMMANDS: [&str; 18] = [
    "add",
    "check",
    "clean",
    "config:disable",
    "config:enable",
    "config:herd",
    "config:protect",
    "config:show",
    "config:unprotect",
    "help",
    "list",
    "list-worktrees",
    "open",
    "path",
    "prune",
    "remove",
    "self-update",
    "shell-init",
];

/// The first positional isn't a command name (or its prefix), and not
/// help/version: Laravel Zero then runs `check` with every argument, so
/// `git-worktree /path/to/repo` checks that repo.
fn runs_default(args: &[String]) -> bool {
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "-h" | "--help" | "-V" | "--version" => return false,
            "--main" => {
                rest.next();
            }
            a if !a.starts_with('-') => return !COMMANDS.iter().any(|c| c.starts_with(a)),
            _ => {}
        }
    }
    true
}

struct Ctx {
    out: Out,
    interactive: bool,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse_from(argv()) {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            // Like Symfony Console: usage errors exit 1, help/version exit 0.
            return ExitCode::from(u8::from(e.use_stderr()));
        }
    };
    // No TTY on stdin (AI agents, CI, pipes): nobody can answer a prompt.
    let ctx = Ctx {
        out: Out::new(),
        interactive: !cli.no_interaction && std::io::stdin().is_terminal(),
    };
    let ok = match cli.command {
        Command::List => {
            summary();
            true
        }
        Command::Add {
            branch,
            path,
            from,
            remote,
            no_fetch,
            target,
            no_submodules,
            copy,
            run,
            no_config,
            yes,
        } => add(
            &ctx,
            AddArgs {
                branch,
                cwd: resolve_path(path),
                from,
                remote,
                no_fetch,
                target,
                no_submodules,
                copy,
                run,
                no_config,
                yes,
            },
        ),
        Command::Check {
            path,
            main,
            only_unmerged,
        } => check(&ctx.out, &resolve_path(path), main, only_unmerged),
        Command::Clean {
            path,
            main,
            dry_run,
            delete_branch,
            force,
            strict,
            protect,
            no_config,
            yes,
        } => clean(
            &ctx,
            CleanArgs {
                cwd: resolve_path(path),
                main,
                dry_run,
                delete_branch,
                force,
                strict,
                protect,
                no_config,
                yes,
            },
        ),
        Command::ListWorktrees { path, status, main } => {
            list_worktrees(&ctx.out, &resolve_path(path), status, main)
        }
        Command::Open {
            target,
            path,
            editor,
        } => open(&ctx.out, &target, &resolve_path(path), editor),
        Command::Path { target, path } => path_cmd(&ctx.out, &target, &resolve_path(path)),
        Command::Prune { path, dry_run } => prune(&ctx.out, &resolve_path(path), dry_run),
        Command::Remove {
            target,
            path,
            delete_branch,
            force,
            yes,
        } => remove(
            &ctx,
            &target,
            &resolve_path(path),
            delete_branch,
            force,
            yes,
        ),
        Command::SelfUpdate { check } => self_update(&ctx.out, check),
        Command::ShellInit { shell } => {
            shell_init(shell);
            true
        }
        Command::ConfigDisable { path } => config_toggle(&ctx.out, &resolve_path(path), false),
        Command::ConfigEnable { path } => config_toggle(&ctx.out, &resolve_path(path), true),
        Command::ConfigHerd { action } => config_herd(&ctx.out, &action),
        Command::ConfigProtect { branch, path } => {
            config_protect(&ctx.out, &branch, &resolve_path(path), true)
        }
        Command::ConfigShow { path } => config_show(&ctx.out, &resolve_path(path)),
        Command::ConfigUnprotect { branch, path } => {
            config_protect(&ctx.out, &branch, &resolve_path(path), false)
        }
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Laravel Zero's command summary.
fn summary() {
    println!(
        "Git Worktree  {}

  USAGE:  <command> [options] [arguments]

  add              Create a worktree for a new or existing branch
  check            Check whether worktree branches have been merged into the main branch
  clean            Remove worktrees whose branches are already merged into the main branch
  list-worktrees   List all worktrees registered in the repository
  open             Open a worktree in your editor
  path             Print the absolute path of a worktree (for shell cd integration)
  prune            Prune stale worktree administrative records (git worktree prune)
  remove           Remove a single worktree by branch name or path
  self-update      Update the git-worktree CLI to the latest version
  shell-init       Print a shell function enabling `gwt cd <branch>` to change directory

  config:disable   Disable the protected-branches config for this repository (clean ignores it)
  config:enable    Enable the protected-branches config for this repository
  config:herd      Toggle automatically running `herd unlink` before removing a worktree (global setting)
  config:protect   Add a branch (or glob) to the protected list for this repository
  config:show      Show the resolved protected-branches config for this repository
  config:unprotect Remove a branch (or glob) from the protected list for this repository",
        env!("CARGO_PKG_VERSION")
    );
}

/// PHP `realpath()`: canonical path without Windows' `\\?\` prefix.
fn realpath(path: &Path) -> Option<String> {
    let p = std::fs::canonicalize(path).ok()?.display().to_string();
    Some(match p.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => rest.to_string(),
        _ => p,
    })
}

/// The path argument (or the current directory), as its realpath when it exists.
fn resolve_path(arg: Option<String>) -> String {
    let path = arg.filter(|a| !a.is_empty()).unwrap_or_else(|| {
        std::env::current_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default()
    });
    realpath(Path::new(&path)).unwrap_or(path)
}

/// `isGitRepository` + `listWorktrees`, with the PHP error messages.
fn open_repo(out: &Out, cwd: &str) -> Option<Vec<Worktree>> {
    if !git::is_git_repository(cwd) {
        out.error(&format!("Not a git repository: {cwd}"));
        return None;
    }
    git::list_worktrees(cwd).map_err(|e| out.error(&e)).ok()
}

/// A command line through the platform shell (Symfony's fromShellCommandline).
fn shell(line: &str) -> Process {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Process::new("cmd");
        c.raw_arg(format!("/D /S /C \"{line}\""));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Process::new("sh");
        c.arg("-c").arg(line);
        c
    }
}

/// PHP `escapeshellarg()`.
fn escape_arg(arg: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", arg.replace(['"', '%', '!'], " "))
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// Whether `name` is an executable on PATH (with PATHEXT on Windows).
fn on_path(name: &str) -> bool {
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.BAT;.CMD;.COM".into())
            .split(';')
            .map(str::to_string)
            .chain([String::new()])
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|dir| {
        exts.iter()
            .any(|e| dir.join(format!("{name}{e}")).is_file())
    })
}

fn short_path(path: &str) -> String {
    let home = std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("USERPROFILE").ok())
        .unwrap_or_default();
    match path.strip_prefix(home.as_str()) {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => path.to_string(),
    }
}

fn not_main_branch_error(out: &Out) {
    out.error("Could not detect the main branch. Provide it explicitly with --main=<branch>.");
}

// ---- check ----

fn check(out: &Out, cwd: &str, main: Option<String>, only_unmerged: bool) -> bool {
    if !Path::new(cwd).is_dir() {
        out.error(&format!("Path does not exist: {cwd}"));
        return false;
    }
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    if !git::has_linked_worktrees(&worktrees) {
        out.error("No linked worktrees found. This command requires a repository with at least one worktree beyond the main checkout.");
        out.line("  Create one with: <comment>git worktree add ../my-branch my-branch</comment>");
        return false;
    }
    let Some(main) = git::detect_main_branch(cwd, main.as_deref()) else {
        not_main_branch_error(out);
        return false;
    };
    out.info(&format!("Repository: <comment>{cwd}</comment>"));
    out.info(&format!("Main branch: <comment>{main}</comment>"));

    let results = git::analyze_worktrees(cwd, &worktrees, &main);
    if results.is_empty() {
        out.warn("No worktree branches to analyze.");
        return true;
    }

    let shown: Vec<&MergeStatus> = results
        .iter()
        .filter(|r| !only_unmerged || r.status == Status::NotMerged)
        .collect();
    if shown.is_empty() {
        out.newline();
        out.info("Nothing to display.");
    } else {
        let rows: Vec<Vec<String>> = shown
            .iter()
            .map(|r| {
                vec![
                    r.worktree.name(),
                    format_status(r),
                    match (r.ahead, r.behind) {
                        (None, None) => "-".into(),
                        (a, b) => format!("+{} / -{}", a.unwrap_or(0), b.unwrap_or(0)),
                    },
                    short_path(&r.worktree.path),
                ]
            })
            .collect();
        out.newline();
        out.table(&["Branch", "Status", "Ahead/Behind", "Worktree"], &rows);
    }

    let unmerged = results
        .iter()
        .filter(|r| r.status == Status::NotMerged)
        .count();
    out.newline();
    if unmerged == 0 {
        out.info(&format!("All worktree branches are merged into {main}."));
    } else {
        out.warn(&format!(
            "{unmerged} worktree branch(es) not merged into {main}."
        ));
    }
    true
}

fn format_status(r: &MergeStatus) -> String {
    match r.status {
        Status::Merged => "<fg=green>merged</>".into(),
        Status::SquashMerged => "<fg=green>squash/rebase merged</>".into(),
        Status::SameAsMain => "<fg=green>same as main</>".into(),
        Status::NotMerged => "<fg=red>not merged</>".into(),
        Status::Skipped => format!("<fg=yellow>{}</>", r.human()),
    }
}

// ---- clean ----

struct CleanArgs {
    cwd: String,
    main: Option<String>,
    dry_run: bool,
    delete_branch: bool,
    force: bool,
    strict: bool,
    protect: Vec<String>,
    no_config: bool,
    yes: bool,
}

fn clean(ctx: &Ctx, a: CleanArgs) -> bool {
    let out = &ctx.out;
    let cwd = a.cwd.as_str();
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    if !git::has_linked_worktrees(&worktrees) {
        out.error("No linked worktrees found. Nothing to clean.");
        return false;
    }
    let Some(main) = git::detect_main_branch(cwd, a.main.as_deref()) else {
        not_main_branch_error(out);
        return false;
    };
    out.info(&format!("Repository: <comment>{cwd}</comment>"));
    out.info(&format!("Main branch: <comment>{main}</comment>"));

    let mut protected = config::protected_branches(cwd, !a.no_config);
    protected.extend(
        a.protect
            .iter()
            .map(|p| git::php_trim(p).to_string())
            .filter(|p| !p.is_empty()),
    );
    protected.sort();
    protected.dedup();
    if !protected.is_empty() {
        out.info(&format!(
            "Protected: <comment>{}</comment>",
            protected.join(", ")
        ));
    }

    let mut skipped = Vec::new();
    let candidates: Vec<MergeStatus> = git::analyze_worktrees(cwd, &worktrees, &main)
        .into_iter()
        .filter(|r| {
            let allowed = matches!(r.status, Status::Merged | Status::SameAsMain)
                || (!a.strict && r.status == Status::SquashMerged);
            if !allowed {
                return false;
            }
            match r.worktree.short_branch() {
                Some(b) if config::is_protected(b, &protected) => {
                    skipped.push(b.to_string());
                    false
                }
                _ => true,
            }
        })
        .collect();
    if !skipped.is_empty() {
        out.newline();
        out.info(&format!(
            "Protected (kept): <comment>{}</comment>",
            skipped.join(", ")
        ));
    }

    if candidates.is_empty() {
        out.newline();
        out.info("Nothing to clean — no merged worktree branches found.");
        return true;
    }

    let rows: Vec<Vec<String>> = candidates
        .iter()
        .map(|r| {
            vec![
                r.worktree.name(),
                format_status(r),
                short_path(&r.worktree.path),
            ]
        })
        .collect();
    out.newline();
    out.info("Worktrees to remove:");
    out.table(&["Branch", "Status", "Worktree"], &rows);

    if a.dry_run {
        out.newline();
        out.info("Dry run: no changes were made.");
        return true;
    }

    if !a.yes {
        let confirmed = if ctx.interactive {
            out.confirm(&format!("Remove {} worktree(s)?", candidates.len()), false)
        } else {
            out.error(
                "Refusing to remove worktrees without confirmation. Pass --yes or --dry-run.",
            );
            false
        };
        if !confirmed {
            out.warn("Aborted.");
            return true;
        }
    }

    let (mut removed, mut failed, mut deleted) = (0, 0, 0);
    let mut herd = config::herd_unlink_on_remove();
    if herd && !on_path("herd") {
        out.warn("Herd unlink on remove is enabled but the `herd` CLI was not found.");
        herd = false;
    }

    for r in &candidates {
        let wt = &r.worktree;
        let label = wt.name();
        if herd {
            let (ok, output) = herd_unlink(&wt.path);
            if ok {
                out.done(&format!("Unlinked <comment>{label}</comment> from Herd"));
            } else {
                out.warn(&format!("Could not unlink {label} from Herd: {output}"));
            }
        }

        let run = git::remove_worktree(cwd, &wt.path, a.force);
        if !run.ok {
            failed += 1;
            out.error(&format!("Failed to remove {label}: {}", run.output));
            continue;
        }
        removed += 1;
        out.done(&format!("Removed worktree <comment>{label}</comment>"));

        if a.delete_branch && wt.branch.is_some() {
            let run = git::delete_branch(cwd, wt.short_branch().unwrap_or(""), a.force);
            if run.ok {
                deleted += 1;
                out.done(&format!("Deleted branch <comment>{label}</comment>"));
            } else {
                out.warn(&format!("Could not delete branch {label}: {}", run.output));
            }
        }
    }

    out.newline();
    if removed > 0 {
        out.info(&format!("Removed {removed} worktree(s)."));
    }
    if deleted > 0 {
        out.info(&format!("Deleted {deleted} branch(es)."));
    }
    if failed > 0 {
        out.warn(&format!("{failed} worktree(s) could not be removed. Re-run with --force if they have untracked or modified files."));
        return false;
    }
    true
}

/// `herd unlink` inside the worktree (herd is a .bat shim on Windows).
fn herd_unlink(path: &str) -> (bool, String) {
    match shell("herd unlink").current_dir(path).output() {
        Ok(o) => (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
            .trim()
            .to_string(),
        ),
        Err(e) => (false, e.to_string()),
    }
}

// ---- remove ----

fn remove(ctx: &Ctx, target: &str, cwd: &str, delete_branch: bool, force: bool, yes: bool) -> bool {
    let out = &ctx.out;
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    let target = git::php_trim(target);
    let Some(wt) = git::find_worktree(&worktrees, target) else {
        out.error(&format!("No worktree found matching '{target}'."));
        return false;
    };
    if wt.is_main {
        out.error("Refusing to remove the main worktree.");
        return false;
    }
    let label = wt.name();

    if !force && git::is_dirty(&wt.path) {
        out.warn(&format!("Worktree '{label}' has uncommitted changes."));
        if !yes {
            let confirmed = if ctx.interactive {
                out.confirm("Remove anyway? Uncommitted changes will be lost.", false)
            } else {
                out.error(&format!(
                    "Refusing to remove dirty worktree '{label}' without --force or --yes."
                ));
                false
            };
            if !confirmed {
                out.warn("Aborted.");
                return true;
            }
        }
    }

    if !yes {
        let confirmed = if ctx.interactive {
            out.confirm(&format!("Remove worktree '{label}'?"), false)
        } else {
            out.error("Refusing to remove a worktree without confirmation. Pass --yes.");
            false
        };
        if !confirmed {
            out.warn("Aborted.");
            return true;
        }
    }

    if config::herd_unlink_on_remove() {
        if !on_path("herd") {
            out.warn("Herd unlink on remove is enabled but the `herd` CLI was not found.");
        } else {
            let (ok, output) = herd_unlink(&wt.path);
            if ok {
                out.done("Unlinked from Herd");
            } else {
                out.warn(&format!("Could not unlink from Herd: {output}"));
            }
        }
    }

    let run = git::remove_worktree(cwd, &wt.path, force);
    if !run.ok {
        out.error(&format!("Failed to remove worktree: {}", run.output));
        return false;
    }
    out.done(&format!("Removed worktree <comment>{label}</comment>"));

    if delete_branch && wt.branch.is_some() {
        let run = git::delete_branch(cwd, wt.short_branch().unwrap_or(""), force);
        if run.ok {
            out.done(&format!("Deleted branch <comment>{label}</comment>"));
        } else {
            out.warn(&format!("Could not delete branch {label}: {}", run.output));
        }
    }
    true
}

// ---- add ----

struct AddArgs {
    branch: String,
    cwd: String,
    from: Option<String>,
    remote: String,
    no_fetch: bool,
    target: Option<String>,
    no_submodules: bool,
    copy: Vec<String>,
    run: Vec<String>,
    no_config: bool,
    yes: bool,
}

fn add(ctx: &Ctx, a: AddArgs) -> bool {
    let out = &ctx.out;
    let cwd = a.cwd.as_str();
    let branch = git::php_trim(&a.branch).to_string();
    if branch.is_empty() {
        out.error("Branch name is required.");
        return false;
    }
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    let Some(main_path) = git::main_worktree_path(&worktrees).map(str::to_string) else {
        out.error("Could not resolve the main worktree path.");
        return false;
    };

    let target_path = match a.target.as_deref() {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => {
            let suffix = branch.rsplit('/').next().unwrap_or(&branch);
            format!(
                "{}{SEP}{}-{suffix}",
                git::dirname(&main_path),
                git::basename(&main_path)
            )
        }
    };
    if Path::new(&target_path).exists() {
        out.error(&format!("Target path already exists: {target_path}"));
        return false;
    }

    let remote = if a.remote.is_empty() {
        "origin"
    } else {
        a.remote.as_str()
    };
    if !a.no_fetch {
        let run = git::fetch(cwd, remote);
        if !run.ok {
            out.warn(&format!(
                "Fetch failed (continuing with local refs): {}",
                run.output
            ));
        }
    }

    let exists_local = git::branch_exists_locally(cwd, &branch);
    let exists_remote = git::branch_exists_on_remote(cwd, remote, &branch);

    let (args, mode): (Vec<String>, String) = if exists_local {
        (
            vec![target_path.clone(), branch.clone()],
            "existing local branch".into(),
        )
    } else if exists_remote {
        (
            vec![
                "--track".into(),
                "-b".into(),
                branch.clone(),
                target_path.clone(),
                format!("{remote}/{branch}"),
            ],
            format!("tracking {remote}/{branch}"),
        )
    } else {
        let create = a.yes
            || !ctx.interactive
            || out.confirm(
                &format!("Branch '{branch}' does not exist. Create new branch and worktree?"),
                true,
            );
        if !create {
            out.warn("Aborted.");
            return true;
        }
        let from = match a.from.as_deref().map(git::php_trim) {
            Some(f) if !f.is_empty() => f.to_string(),
            _ => match git::detect_main_branch(cwd, None) {
                Some(d) => d,
                None => {
                    out.error(
                        "Could not detect the base ref. Provide it explicitly with --from=<ref>.",
                    );
                    return false;
                }
            },
        };
        (
            vec![
                "-b".into(),
                branch.clone(),
                target_path.clone(),
                from.clone(),
            ],
            format!("new branch from {from}"),
        )
    };

    out.info(&format!("Repository: <comment>{cwd}</comment>"));
    out.info(&format!("Worktree:   <comment>{target_path}</comment>"));
    out.info(&format!("Mode:       <comment>{mode}</comment>"));

    let mut git_args = vec!["worktree", "add"];
    git_args.extend(args.iter().map(String::as_str));
    let run = git::git(cwd, &git_args);
    if !run.ok {
        out.error(&format!("Failed to add worktree: {}", run.output));
        return false;
    }
    out.done(&format!("Created worktree <comment>{branch}</comment>"));

    let repo = (!a.no_config).then(|| config::load(cwd));
    let list = |from_flag: &[String], from_config: Option<&Vec<String>>| {
        let mut all: Vec<String> = from_config.cloned().unwrap_or_default();
        all.extend(
            from_flag
                .iter()
                .map(|v| git::php_trim(v).to_string())
                .filter(|v| !v.is_empty()),
        );
        let mut unique = Vec::new();
        for v in all {
            if !unique.contains(&v) {
                unique.push(v);
            }
        }
        unique
    };

    for relative in list(&a.copy, repo.as_ref().map(|r| &r.copy_on_add)) {
        let source = Path::new(main_path.trim_end_matches(['/', '\\'])).join(&relative);
        let dest = Path::new(target_path.trim_end_matches(['/', '\\'])).join(&relative);
        if !source.exists() {
            out.warn(&format!(
                "Skipped copy (not found in main worktree): {relative}"
            ));
            continue;
        }
        if copy_path(&source, &dest).is_err() {
            out.warn(&format!("Failed to copy: {relative}"));
            continue;
        }
        out.done(&format!("Copied <comment>{relative}</comment>"));
    }

    if !a.no_submodules && git::has_submodules(&target_path) {
        let run = git::git(
            &target_path,
            &["submodule", "update", "--init", "--recursive"],
        );
        if run.ok {
            out.done("Initialized submodules <comment>(recursive)</comment>");
        } else {
            out.warn(&format!(
                "Worktree created, but submodule init failed: {}",
                run.output
            ));
        }
    }

    for command in list(&a.run, repo.as_ref().map(|r| &r.post_add)) {
        out.info(&format!("Running: <comment>{command}</comment>"));
        let _ = std::io::stdout().flush();
        let status = shell(&command).current_dir(&target_path).status();
        out.reset();
        match status {
            Ok(s) if s.success() => out.done(&format!("Ran <comment>{command}</comment>")),
            Ok(s) => out.warn(&format!(
                "Command failed (exit {}): {command}",
                s.code().map_or_else(|| "?".into(), |c| c.to_string())
            )),
            Err(_) => out.warn(&format!("Command failed (exit ?): {command}")),
        }
    }
    true
}

fn copy_path(source: &Path, dest: &Path) -> std::io::Result<()> {
    if source.is_dir() {
        std::fs::create_dir_all(dest)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy_path(&entry.path(), &dest.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(source, dest).map(|_| ())
}

// ---- list-worktrees ----

fn list_worktrees(out: &Out, cwd: &str, status: bool, main: Option<String>) -> bool {
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    if worktrees.is_empty() {
        out.warn("No worktrees found.");
        return true;
    }
    let kind = |w: &Worktree| if w.is_main { "main" } else { "linked" }.to_string();

    if !status {
        let rows: Vec<Vec<String>> = worktrees
            .iter()
            .map(|w| {
                vec![
                    kind(w),
                    w.label(),
                    git::short_sha(w.head.as_deref()),
                    w.path.clone(),
                ]
            })
            .collect();
        out.newline();
        out.table(&["Type", "Branch", "HEAD", "Path"], &rows);
        return true;
    }

    let Some(main) = git::detect_main_branch(cwd, main.as_deref()) else {
        not_main_branch_error(out);
        return false;
    };
    let statuses = git::analyze_worktrees(cwd, &worktrees, &main);
    let rows: Vec<Vec<String>> = worktrees
        .iter()
        .map(|w| {
            let merge = match statuses.iter().find(|r| r.worktree.path == w.path) {
                _ if w.is_main => "-".to_string(),
                None => "-".to_string(),
                Some(r) => match r.status {
                    Status::Merged | Status::SquashMerged | Status::SameAsMain => {
                        format!("<fg=green>{}</>", r.human())
                    }
                    Status::NotMerged => "<fg=red>not merged</>".into(),
                    Status::Skipped => format!("<fg=yellow>{}</>", r.human()),
                },
            };
            let state = if git::is_dirty(&w.path) {
                "<fg=yellow>dirty</>"
            } else {
                "<fg=green>clean</>"
            };
            vec![
                kind(w),
                w.label(),
                git::short_sha(w.head.as_deref()),
                merge,
                state.into(),
                w.path.clone(),
            ]
        })
        .collect();
    out.newline();
    out.table(&["Type", "Branch", "HEAD", "Merge", "State", "Path"], &rows);
    true
}

// ---- path / open / prune ----

fn path_cmd(out: &Out, target: &str, cwd: &str) -> bool {
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    match git::find_worktree(&worktrees, target) {
        // Raw path to stdout so a shell can capture it: cd "$(git-worktree path foo)"
        Some(wt) => {
            out.line(&wt.path);
            true
        }
        None => {
            out.error(&format!("No worktree found matching '{target}'."));
            false
        }
    }
}

fn open(out: &Out, target: &str, cwd: &str, editor: Option<String>) -> bool {
    let Some(worktrees) = open_repo(out, cwd) else {
        return false;
    };
    let Some(wt) = git::find_worktree(&worktrees, target) else {
        out.error(&format!("No worktree found matching '{target}'."));
        return false;
    };
    let editor = editor
        .filter(|e| !e.is_empty())
        .or_else(|| {
            ["VISUAL", "EDITOR"]
                .iter()
                .find_map(|v| std::env::var(v).ok().filter(|e| !e.is_empty()))
        })
        .unwrap_or_else(|| "code".into());

    out.info(&format!(
        "Opening <comment>{}</comment> in <comment>{editor}</comment>",
        wt.name()
    ));
    match shell(&format!("{editor} {}", escape_arg(&wt.path))).output() {
        Ok(o) if o.status.success() => true,
        Ok(o) => {
            out.error(&format!(
                "Editor exited with an error: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
            false
        }
        Err(e) => {
            out.error(&format!("Editor exited with an error: {e}"));
            false
        }
    }
}

fn prune(out: &Out, cwd: &str, dry_run: bool) -> bool {
    if !git::is_git_repository(cwd) {
        out.error(&format!("Not a git repository: {cwd}"));
        return false;
    }
    let run = git::prune_worktrees(cwd, dry_run);
    if !run.ok {
        out.error(&format!("Failed to prune worktrees: {}", run.output));
        return false;
    }
    if run.output.is_empty() {
        out.info("Nothing to prune — no stale worktree records.");
        return true;
    }
    out.newline();
    out.line(&run.output);
    out.newline();
    out.info(if dry_run {
        "Dry run: no records were removed."
    } else {
        "Pruned stale worktree records."
    });
    true
}

// ---- shell-init ----

const POSIX_INIT: &str = r#"# git-worktree-cli shell integration. Add to ~/.bashrc or ~/.zshrc:
#   eval "$(git-worktree shell-init)"
gwt() {
    if [ "$1" = "cd" ]; then
        shift
        local dir
        dir="$(git-worktree path "$@")" && cd "$dir" || return
    else
        git-worktree "$@"
    fi
}"#;

const FISH_INIT: &str = r#"# git-worktree-cli shell integration. Add to ~/.config/fish/config.fish:
#   git-worktree shell-init fish | source
function gwt
    if test "$argv[1]" = "cd"
        set -e argv[1]
        set -l dir (git-worktree path $argv); and cd $dir
    else
        git-worktree $argv
    end
end"#;

fn shell_init(shell: Option<String>) {
    let shell = match shell.filter(|s| !s.is_empty()) {
        Some(s) => s.to_lowercase(),
        None if std::env::var("SHELL").unwrap_or_default().contains("fish") => "fish".into(),
        None => "posix".into(),
    };
    println!(
        "{}",
        if shell == "fish" {
            FISH_INIT
        } else {
            POSIX_INIT
        }
    );
}

// ---- config:* ----

fn saved(out: &Out, result: std::io::Result<()>) -> bool {
    result
        .map_err(|e| out.error(&format!("Failed to save configuration: {e}")))
        .is_ok()
}

fn config_toggle(out: &Out, cwd: &str, enabled: bool) -> bool {
    let mut config = config::load(cwd);
    config.enabled = enabled;
    if !saved(out, config::save(cwd, &config)) {
        return false;
    }
    out.done(&format!(
        "Protected-branches config <comment>{}</comment>",
        if enabled { "enabled" } else { "disabled" }
    ));
    true
}

fn config_protect(out: &Out, branch: &str, cwd: &str, protect: bool) -> bool {
    let branch = git::php_trim(branch);
    if branch.is_empty() {
        out.error("Branch name is required.");
        return false;
    }
    let mut config = config::load(cwd);
    let changed = if protect {
        config.add_branch(branch)
    } else {
        config.remove_branch(branch)
    };
    if !changed {
        out.warn(&if protect {
            format!("Already protected: {branch}")
        } else {
            format!("Not protected: {branch}")
        });
        return true;
    }
    if !saved(out, config::save(cwd, &config)) {
        return false;
    }
    out.done(&format!(
        "{} <comment>{branch}</comment>",
        if protect { "Protected" } else { "Unprotected" }
    ));
    true
}

fn config_show(out: &Out, cwd: &str) -> bool {
    let config = config::load(cwd);
    out.info(&format!(
        "Slug:    <comment>{}</comment>",
        config::repo_slug(cwd)
    ));
    out.info(&format!(
        "File:    <comment>{}</comment>",
        config::repo_path(cwd)
    ));
    out.info(&format!(
        "Enabled: <comment>{}</comment>",
        if config.enabled { "yes" } else { "no" }
    ));
    let rows = |v: &[String]| v.iter().map(|s| vec![s.clone()]).collect::<Vec<_>>();

    out.newline();
    if config.branches.is_empty() {
        out.info("No protected branches configured.");
    } else {
        out.info("Protected branches:");
        out.table(&["Pattern"], &rows(&config.branches));
    }
    if !config.copy_on_add.is_empty() {
        out.newline();
        out.info("Files copied on add:");
        out.table(&["Path"], &rows(&config.copy_on_add));
    }
    if !config.post_add.is_empty() {
        out.newline();
        out.info("Commands run on add:");
        out.table(&["Command"], &rows(&config.post_add));
    }
    true
}

fn config_herd(out: &Out, action: &str) -> bool {
    if !["enable", "disable", "status"].contains(&action) {
        out.error(&format!(
            "Unknown action '{action}'. Use enable, disable, or status."
        ));
        return false;
    }
    let word = |on: bool| if on { "enabled" } else { "disabled" };
    if action == "status" {
        out.info(&format!(
            "Herd unlink on remove: <comment>{}</comment>",
            word(config::herd_unlink_on_remove())
        ));
        return true;
    }
    let enabled = action == "enable";
    if !saved(out, config::save_herd_unlink_on_remove(enabled)) {
        return false;
    }
    out.done(&format!(
        "Herd unlink on remove <comment>{}</comment>",
        word(enabled)
    ));
    true
}

// ---- self-update ----

fn self_update(out: &Out, check: bool) -> bool {
    let current = env!("CARGO_PKG_VERSION");
    out.info(&format!("Current version: <comment>{current}</comment>"));

    let releases = match self_update::backends::github::Update::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name("git-worktree")
        .current_version(current)
        .build()
        .and_then(|u| u.get_latest_release())
    {
        Ok(r) => r,
        Err(e) => {
            out.error(&format!("Failed to fetch latest release from GitHub: {e}"));
            return false;
        }
    };
    let Some(release) = releases.latest() else {
        out.error("Invalid release data from GitHub.");
        return false;
    };
    let latest = release.version().trim_start_matches('v').to_string();

    if !self_update::version::bump_is_greater(current, &latest).unwrap_or(false) {
        out.info("You are already using the latest version.");
        return true;
    }
    out.info(&format!(
        "A new version is available: <comment>{latest}</comment>"
    ));
    if check {
        return true;
    }

    let target = self_update::get_target();
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let asset_name = format!("{REPO_NAME}-{latest}-{target}.{ext}");
    let Some(asset) = release.assets().iter().find(|a| a.name() == asset_name) else {
        out.error(&format!(
            "Release asset {asset_name} not found in the latest release."
        ));
        return false;
    };

    let result = (|| -> Result<(), String> {
        let tmp = std::env::temp_dir().join(format!("git_worktree_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let archive = tmp.join(&asset_name);
        let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
        self_update::Download::from_url(asset.download_url())
            .request_header("Accept", "application/octet-stream")
            .download_to(&mut file)
            .map_err(|e| format!("Failed to download the update: {e}"))?;
        out.done("Downloading update");
        let bin = format!("git-worktree{}", std::env::consts::EXE_SUFFIX);
        let replaced = self_update::Extract::from_source(&archive)
            .extract_file(&tmp, &bin)
            .map_err(|e| format!("Failed to extract the update: {e}"))
            .and_then(|_| {
                self_replace::self_replace(tmp.join(&bin))
                    .map_err(|e| format!("Failed to replace the binary: {e}"))
            });
        let _ = std::fs::remove_dir_all(&tmp);
        replaced?;
        out.done("Replacing binary");
        Ok(())
    })();

    if let Err(e) = result {
        out.error(&e);
        return false;
    }
    out.newline();
    out.info(&format!(
        "Successfully updated to <comment>{latest}</comment>."
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_is_the_default_command() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(runs_default(&v(&[])));
        assert!(runs_default(&v(&["--only-unmerged"])));
        assert!(runs_default(&v(&["--main", "develop"])));
        assert!(runs_default(&v(&["--main=develop", "-n"])));
        assert!(!runs_default(&v(&["clean", "--dry-run"])));
        assert!(!runs_default(&v(&["cle"])));
        assert!(!runs_default(&v(&["config:show"])));
        assert!(runs_default(&v(&["/path/to/repo", "--only-unmerged"])));
        assert!(runs_default(&v(&["nonexistent-cmd"])));
        assert!(!runs_default(&v(&["--help"])));
        assert!(!runs_default(&v(&["-V"])));
    }

    #[test]
    fn escapes_shell_args_like_php() {
        if cfg!(windows) {
            assert_eq!(escape_arg(r#"D:/a "b"%"#), r#""D:/a  b  ""#);
        } else {
            assert_eq!(escape_arg("/a/it's"), r"'/a/it'\''s'");
        }
    }
}
