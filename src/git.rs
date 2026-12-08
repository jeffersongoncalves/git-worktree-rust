//! Git plumbing: worktree listing, merge-status analysis, add/remove/prune.
//! Same git calls, in the same order, as the PHP GitWorktreeService.

use std::path::Path;
use std::process::Command;

/// Candidate names for the "main" branch, in order of preference.
const DEFAULT_MAIN_CANDIDATES: [&str; 4] = ["main", "master", "develop", "trunk"];

#[derive(Clone, Debug)]
pub struct Worktree {
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub detached: bool,
    pub bare: bool,
    pub is_main: bool,
}

impl Worktree {
    pub fn short_branch(&self) -> Option<&str> {
        self.branch
            .as_deref()
            .map(|b| b.strip_prefix("refs/heads/").unwrap_or(b))
    }

    pub fn label(&self) -> String {
        if self.bare {
            return "(bare)".into();
        }
        if self.detached {
            return format!("(detached HEAD {})", short_sha(self.head.as_deref()));
        }
        self.short_branch().unwrap_or("(unknown)").to_string()
    }

    /// Branch name, or the label for detached/bare worktrees.
    pub fn name(&self) -> String {
        self.short_branch()
            .map(str::to_string)
            .unwrap_or_else(|| self.label())
    }
}

pub fn short_sha(head: Option<&str>) -> String {
    head.unwrap_or("").chars().take(7).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Merged,
    SquashMerged,
    NotMerged,
    SameAsMain,
    Skipped,
}

#[derive(Clone, Debug)]
pub struct MergeStatus {
    pub worktree: Worktree,
    pub status: Status,
    pub ahead: Option<u64>,
    pub behind: Option<u64>,
    pub reason: Option<&'static str>,
}

impl MergeStatus {
    fn new(wt: &Worktree, status: Status) -> Self {
        Self {
            worktree: wt.clone(),
            status,
            ahead: None,
            behind: None,
            reason: None,
        }
    }

    fn skipped(wt: &Worktree, reason: &'static str) -> Self {
        Self {
            reason: Some(reason),
            ..Self::new(wt, Status::Skipped)
        }
    }

    fn counted(wt: &Worktree, status: Status, ahead: u64, behind: u64) -> Self {
        Self {
            ahead: Some(ahead),
            behind: Some(behind),
            ..Self::new(wt, status)
        }
    }

    pub fn human(&self) -> String {
        match self.status {
            Status::Merged => "merged".into(),
            Status::SquashMerged => "squash/rebase merged".into(),
            Status::SameAsMain => "same as main".into(),
            Status::NotMerged => "not merged".into(),
            Status::Skipped => match self.reason {
                Some(r) => format!("skipped ({r})"),
                None => "skipped".into(),
            },
        }
    }
}

/// Result of a git command: success flag plus trimmed stdout+stderr.
pub struct Run {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub output: String,
}

pub fn git(cwd: &str, args: &[&str]) -> Run {
    match Command::new("git").args(args).current_dir(cwd).output() {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
            let output = format!("{stdout}{stderr}").trim().to_string();
            Run {
                ok: o.status.success(),
                code: o.status.code(),
                stdout,
                stderr,
                output,
            }
        }
        Err(e) => Run {
            ok: false,
            code: None,
            stdout: String::new(),
            stderr: e.to_string(),
            output: e.to_string(),
        },
    }
}

fn stdout_of(cwd: &str, args: &[&str]) -> Option<String> {
    let r = git(cwd, args);
    let out = r.stdout.trim().to_string();
    (r.ok && !out.is_empty()).then_some(out)
}

pub fn is_git_repository(cwd: &str) -> bool {
    Path::new(cwd).is_dir()
        && stdout_of(cwd, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true")
}

/// Parse `git worktree list --porcelain`.
pub fn list_worktrees(cwd: &str) -> Result<Vec<Worktree>, String> {
    let r = git(cwd, &["worktree", "list", "--porcelain"]);
    if !r.ok {
        return Err(format!("Failed to list git worktrees: {}", r.stderr.trim()));
    }
    let text = r.stdout.replace("\r\n", "\n");
    let mut worktrees = Vec::new();
    for block in text.trim().split("\n\n") {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }
        let mut wt = Worktree {
            path: String::new(),
            head: None,
            branch: None,
            detached: false,
            bare: false,
            is_main: worktrees.is_empty(),
        };
        let mut has_path = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                wt.path = p.to_string();
                has_path = true;
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                wt.head = Some(h.to_string());
            } else if let Some(b) = line.strip_prefix("branch ") {
                wt.branch = Some(b.to_string());
            } else if line == "detached" {
                wt.detached = true;
            } else if line == "bare" {
                wt.bare = true;
            }
        }
        if has_path {
            worktrees.push(wt);
        }
    }
    Ok(worktrees)
}

pub fn has_linked_worktrees(worktrees: &[Worktree]) -> bool {
    worktrees.iter().any(|w| !w.is_main && !w.bare)
}

/// `--main` when the ref exists, then origin/HEAD, then main/master/develop/trunk.
pub fn detect_main_branch(cwd: &str, preferred: Option<&str>) -> Option<String> {
    if let Some(p) = preferred.filter(|p| !p.is_empty())
        && ref_exists(cwd, p)
    {
        return Some(p.to_string());
    }
    if let Some(head) = resolve_origin_head(cwd) {
        return Some(head);
    }
    DEFAULT_MAIN_CANDIDATES
        .iter()
        .find(|c| ref_exists(cwd, c))
        .map(|c| c.to_string())
}

pub fn analyze_worktrees(cwd: &str, worktrees: &[Worktree], main: &str) -> Vec<MergeStatus> {
    let mut results = Vec::new();
    for wt in worktrees {
        if wt.is_main || wt.bare {
            continue;
        }
        if wt.detached || wt.branch.is_none() {
            results.push(MergeStatus::skipped(wt, "detached HEAD"));
            continue;
        }
        if wt.short_branch() == Some(main) {
            results.push(MergeStatus::skipped(wt, "main worktree branch"));
            continue;
        }
        results.push(compute_status(cwd, wt, main));
    }
    results
}

fn compute_status(cwd: &str, wt: &Worktree, main: &str) -> MergeStatus {
    let branch = wt.short_branch().unwrap_or("");
    let (Some(branch_tip), Some(main_tip)) = (rev_parse(cwd, branch), rev_parse(cwd, main)) else {
        return MergeStatus::skipped(wt, "unable to resolve revisions");
    };
    if branch_tip == main_tip {
        return MergeStatus::counted(wt, Status::SameAsMain, 0, 0);
    }
    let (ahead, behind) = ahead_behind(cwd, branch, main);
    let status = if git(
        cwd,
        &["merge-base", "--is-ancestor", &branch_tip, &main_tip],
    )
    .code
        == Some(0)
    {
        Status::Merged
    } else if is_squash_or_rebase_merged(cwd, branch, main) {
        Status::SquashMerged
    } else {
        Status::NotMerged
    };
    MergeStatus::counted(wt, status, ahead, behind)
}

/// `git cherry main branch`: merged when no commit is left with a `+`.
fn is_squash_or_rebase_merged(cwd: &str, branch: &str, main: &str) -> bool {
    let r = git(cwd, &["cherry", main, branch]);
    r.ok && !r.stdout.lines().any(|l| l.starts_with("+ "))
}

fn ahead_behind(cwd: &str, branch: &str, main: &str) -> (u64, u64) {
    let Some(out) = stdout_of(
        cwd,
        &[
            "rev-list",
            "--left-right",
            "--count",
            &format!("{branch}...{main}"),
        ],
    ) else {
        return (0, 0);
    };
    let mut parts = out.split_whitespace().map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

fn rev_parse(cwd: &str, rev: &str) -> Option<String> {
    stdout_of(
        cwd,
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )
}

fn ref_exists(cwd: &str, rev: &str) -> bool {
    rev_parse(cwd, rev).is_some()
}

fn resolve_origin_head(cwd: &str) -> Option<String> {
    let r = stdout_of(
        cwd,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )?;
    let branch = r.strip_prefix("origin/").unwrap_or(&r).to_string();
    ref_exists(cwd, &branch).then_some(branch)
}

pub fn fetch(cwd: &str, remote: &str) -> Run {
    git(cwd, &["fetch", remote])
}

pub fn branch_exists_on_remote(cwd: &str, remote: &str, branch: &str) -> bool {
    stdout_of(cwd, &["ls-remote", "--heads", remote, branch]).is_some()
}

pub fn branch_exists_locally(cwd: &str, branch: &str) -> bool {
    ref_exists(cwd, &format!("refs/heads/{branch}"))
}

pub fn has_submodules(cwd: &str) -> bool {
    Path::new(cwd.trim_end_matches(['/', '\\']))
        .join(".gitmodules")
        .is_file()
}

/// Locate a worktree by branch name (short or full), then by path or basename.
pub fn find_worktree<'a>(worktrees: &'a [Worktree], needle: &str) -> Option<&'a Worktree> {
    let needle = php_trim(needle);
    if needle.is_empty() {
        return None;
    }
    if let Some(wt) = worktrees
        .iter()
        .find(|w| w.short_branch() == Some(needle) || w.branch.as_deref() == Some(needle))
    {
        return Some(wt);
    }
    let normalize = |p: &str| p.trim_end_matches(['/', '\\']).replace('\\', "/");
    let wanted = normalize(needle);
    worktrees.iter().find(|w| {
        let path = normalize(&w.path);
        path == wanted || basename(&path) == basename(&wanted)
    })
}

pub fn basename(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
}

/// PHP `dirname()` for a path with `/` or `\` separators.
pub fn dirname(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(0) => trimmed[..1].to_string(),
        Some(i) if i == 2 && trimmed.as_bytes()[1] == b':' => trimmed[..3].to_string(),
        Some(i) => trimmed[..i].to_string(),
        None => ".".into(),
    }
}

pub fn php_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

pub fn is_dirty(path: &str) -> bool {
    stdout_of(path, &["status", "--porcelain"]).is_some()
}

pub fn prune_worktrees(cwd: &str, dry_run: bool) -> Run {
    let mut args = vec!["worktree", "prune", "-v"];
    if dry_run {
        args.push("--dry-run");
    }
    git(cwd, &args)
}

pub fn main_worktree_path(worktrees: &[Worktree]) -> Option<&str> {
    worktrees
        .iter()
        .find(|w| w.is_main)
        .map(|w| w.path.as_str())
}

pub fn remove_worktree(cwd: &str, path: &str, force: bool) -> Run {
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(path);
    git(cwd, &args)
}

pub fn delete_branch(cwd: &str, branch: &str, force: bool) -> Run {
    git(cwd, &["branch", if force { "-D" } else { "-d" }, branch])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wt(path: &str, branch: Option<&str>) -> Worktree {
        Worktree {
            path: path.into(),
            head: Some("0123456789abcdef".into()),
            branch: branch.map(str::to_string),
            detached: branch.is_none(),
            bare: false,
            is_main: false,
        }
    }

    #[test]
    fn labels_like_the_php_dto() {
        assert_eq!(wt("/a", Some("refs/heads/feat/x")).label(), "feat/x");
        assert_eq!(wt("/a", None).label(), "(detached HEAD 0123456)");
    }

    #[test]
    fn finds_by_branch_path_or_basename() {
        let list = vec![
            wt("D:/code/repo", Some("refs/heads/main")),
            wt("D:/code/repo-feat", Some("refs/heads/feature/feat")),
        ];
        assert_eq!(
            find_worktree(&list, "feature/feat").unwrap().path,
            "D:/code/repo-feat"
        );
        assert_eq!(
            find_worktree(&list, "refs/heads/main").unwrap().path,
            "D:/code/repo"
        );
        assert_eq!(
            find_worktree(&list, r"D:\code\repo-feat\").unwrap().path,
            "D:/code/repo-feat"
        );
        assert_eq!(
            find_worktree(&list, "repo-feat").unwrap().path,
            "D:/code/repo-feat"
        );
        assert!(find_worktree(&list, "ghost").is_none());
        assert!(find_worktree(&list, "  ").is_none());
    }

    #[test]
    fn dirname_matches_php() {
        assert_eq!(dirname("D:/code/repo"), "D:/code");
        assert_eq!(dirname("/home/u/repo/"), "/home/u");
        assert_eq!(dirname("D:/repo"), "D:/");
        assert_eq!(dirname("/repo"), "/");
    }
}
