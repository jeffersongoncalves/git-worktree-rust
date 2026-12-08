//! Config files, in the same places the PHP version used:
//! per-repo `${XDG_CONFIG_HOME:-~/.config}/git-worktree/<slug>.json`
//! (protected branches, add.copy/add.run) and global
//! `~/.git-worktree/config.json` (herd.unlink_on_remove).

use crate::git;
use serde_json::{Map, Value, json};
use std::path::Path;

const APP: &str = "git-worktree";
const SEP: char = std::path::MAIN_SEPARATOR;

/// HOME, USERPROFILE, HOMEDRIVE+HOMEPATH, then the current directory.
fn home() -> String {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    var("HOME")
        .or_else(|| var("USERPROFILE"))
        .or_else(|| Some(var("HOMEDRIVE")? + &var("HOMEPATH")?))
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|d| d.display().to_string())
        })
        .unwrap_or_else(|| ".".into())
        .trim_end_matches(['/', '\\'])
        .to_string()
}

/// Lowercase, runs of anything outside `[a-z0-9._-]` become `-`, trim `-`.
pub fn sanitize(value: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in value.to_ascii_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-') {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// `owner-repo` from a git remote URL (SSH, scp-like or HTTP(S)).
pub fn remote_slug(url: &str) -> Option<String> {
    let url = url.trim();
    let scp = regex_lite::Regex::new(r"^(?:ssh://)?[^@/]+@([^/:]+):([^/]+)/(.+?)(?:\.git)?/?$")
        .expect("valid regex");
    let http = regex_lite::Regex::new(
        r"^(?:ssh|https?)://(?:[^@/]+@)?([^/:]+)(?::\d+)?/([^/]+)/(.+?)(?:\.git)?/?$",
    )
    .expect("valid regex");
    let caps = scp.captures(url).or_else(|| http.captures(url))?;
    let slug = format!("{}-{}", sanitize(&caps[2]), sanitize(&caps[3]));
    (!slug.trim_matches('-').is_empty()).then_some(slug)
}

fn git_out(cwd: &str, args: &[&str]) -> Option<String> {
    let r = git::git(cwd, args);
    let out = r.stdout.trim().to_string();
    (r.ok && !out.is_empty()).then_some(out)
}

/// The origin remote's `owner-repo`; else the top-level directory name plus
/// the first 6 hex chars of sha1(`git rev-parse --git-common-dir`).
pub fn repo_slug(cwd: &str) -> String {
    if let Some(slug) =
        git_out(cwd, &["config", "--get", "remote.origin.url"]).and_then(|u| remote_slug(&u))
    {
        return slug;
    }
    let top = git_out(cwd, &["rev-parse", "--show-toplevel"]).unwrap_or_else(|| cwd.into());
    let common = git_out(cwd, &["rev-parse", "--git-common-dir"]).unwrap_or_else(|| top.clone());
    let base = sanitize(git::basename(&top));
    let hash = sha1_smol::Sha1::from(&common).digest().to_string();
    format!(
        "{}-{}",
        if base.is_empty() { "repo" } else { &base },
        &hash[..6]
    )
}

fn slugify(value: &str) -> String {
    let s = sanitize(value);
    if s.is_empty() { "default".into() } else { s }
}

pub fn repo_path(cwd: &str) -> String {
    let base = match std::env::var("XDG_CONFIG_HOME") {
        Ok(x) if !x.is_empty() => x.trim_end_matches(['/', '\\']).to_string(),
        _ => format!("{}{SEP}.config", home()),
    };
    format!("{base}{SEP}{APP}{SEP}{}.json", slugify(&repo_slug(cwd)))
}

pub fn global_path() -> String {
    format!("{}{SEP}.{APP}{SEP}config.json", home())
}

fn read(path: &str) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| match v {
            Value::Object(o) => Some(o),
            _ => None,
        })
        .unwrap_or_default()
}

/// PHP's pretty JSON (4 spaces, no trailing newline), dir 0700, file 0600.
fn write(path: &str, data: &Value) -> std::io::Result<()> {
    let path = Path::new(path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    serde::Serialize::serialize(data, &mut ser).map_err(std::io::Error::other)?;
    std::fs::write(path, buf)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// PHP truthiness of a decoded JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty() && s != "0",
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// PHP's cleanList: values cast to string, trimmed, empties dropped.
fn clean_list(values: Option<&Value>) -> Vec<String> {
    let items: Vec<&Value> = match values {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(o)) => o.values().collect(),
        _ => return Vec::new(),
    };
    items
        .into_iter()
        .map(|v| match v {
            Value::String(s) => git::php_trim(s).to_string(),
            Value::Number(n) => n.to_string(),
            Value::Bool(true) => "1".into(),
            Value::Bool(false) | Value::Null => String::new(),
            Value::Array(_) | Value::Object(_) => "Array".into(),
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// Unique + sorted (PHP array_unique + sort).
fn normalize(mut branches: Vec<String>) -> Vec<String> {
    branches.sort();
    branches.dedup();
    branches
}

#[derive(Debug, PartialEq)]
pub struct RepoConfig {
    pub enabled: bool,
    pub branches: Vec<String>,
    pub copy_on_add: Vec<String>,
    pub post_add: Vec<String>,
}

impl RepoConfig {
    pub fn from_map(data: &Map<String, Value>) -> Self {
        let empty = Map::new();
        let section = |key: &str| match data.get(key) {
            Some(Value::Object(o)) => o,
            _ => &empty,
        };
        let protect = section("protect");
        let add = section("add");
        Self {
            enabled: protect.get("enabled").is_none_or(truthy),
            branches: normalize(clean_list(protect.get("branches"))),
            copy_on_add: clean_list(add.get("copy")),
            post_add: clean_list(add.get("run")),
        }
    }

    pub fn to_value(&self) -> Value {
        let mut out = json!({
            "protect": { "enabled": self.enabled, "branches": self.branches },
        });
        if !self.copy_on_add.is_empty() || !self.post_add.is_empty() {
            out["add"] = json!({ "copy": self.copy_on_add, "run": self.post_add });
        }
        out
    }

    pub fn add_branch(&mut self, branch: &str) -> bool {
        let branch = git::php_trim(branch);
        if branch.is_empty() || self.branches.iter().any(|b| b == branch) {
            return false;
        }
        self.branches.push(branch.into());
        self.branches = normalize(std::mem::take(&mut self.branches));
        true
    }

    pub fn remove_branch(&mut self, branch: &str) -> bool {
        let branch = git::php_trim(branch);
        let before = self.branches.len();
        self.branches.retain(|b| b != branch);
        self.branches.len() != before
    }
}

pub fn load(cwd: &str) -> RepoConfig {
    RepoConfig::from_map(&read(&repo_path(cwd)))
}

pub fn save(cwd: &str, config: &RepoConfig) -> std::io::Result<()> {
    write(&repo_path(cwd), &config.to_value())
}

/// Protected patterns for a run: empty when skipped or disabled.
pub fn protected_branches(cwd: &str, use_config: bool) -> Vec<String> {
    if !use_config {
        return Vec::new();
    }
    let config = load(cwd);
    if config.enabled {
        config.branches
    } else {
        Vec::new()
    }
}

pub fn is_protected(branch: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| p == branch || fnmatch(p, branch))
}

/// `herd.unlink_on_remove` from the global config.
pub fn herd_unlink_on_remove() -> bool {
    match read(&global_path()).get("herd") {
        Some(Value::Object(h)) => h.get("unlink_on_remove").is_some_and(truthy),
        _ => false,
    }
}

pub fn save_herd_unlink_on_remove(enabled: bool) -> std::io::Result<()> {
    write(
        &global_path(),
        &json!({ "herd": { "unlink_on_remove": enabled } }),
    )
}

/// PHP `fnmatch()` without flags: `*` and `?` also match `/`, `[...]`
/// classes (`!`/`^` negate), `\` escapes.
pub fn fnmatch(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    matches(&p, &t)
}

fn matches(p: &[char], t: &[char]) -> bool {
    let Some((&c, rest)) = p.split_first() else {
        return t.is_empty();
    };
    match c {
        '*' => (0..=t.len()).any(|i| matches(rest, &t[i..])),
        '?' => !t.is_empty() && matches(rest, &t[1..]),
        '[' => {
            let Some((&ch, t_rest)) = t.split_first() else {
                return false;
            };
            let mut i = 0;
            let negate = matches!(rest.first(), Some('!' | '^'));
            if negate {
                i = 1;
            }
            let mut hit = false;
            let mut first = true;
            while i < rest.len() && (rest[i] != ']' || first) {
                first = false;
                if i + 2 < rest.len() && rest[i + 1] == '-' && rest[i + 2] != ']' {
                    hit |= rest[i] <= ch && ch <= rest[i + 2];
                    i += 3;
                } else {
                    hit |= rest[i] == ch;
                    i += 1;
                }
            }
            if i >= rest.len() {
                // No closing bracket: a literal `[`.
                return ch == '[' && matches(rest, t_rest);
            }
            hit != negate && matches(&rest[i + 1..], t_rest)
        }
        '\\' if !rest.is_empty() => t.first() == Some(&rest[0]) && matches(&rest[1..], &t[1..]),
        _ => t.first() == Some(&c) && matches(rest, &t[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remote_slugs() {
        for url in [
            "git@github.com:Owner/Repo.git",
            "ssh://git@github.com/owner/repo.git",
            "https://github.com/owner/repo.git",
            "https://user@github.com/owner/repo/",
        ] {
            assert_eq!(remote_slug(url).as_deref(), Some("owner-repo"), "{url}");
        }
        assert_eq!(remote_slug("/local/path"), None);
    }

    #[test]
    fn globs_like_php_fnmatch() {
        assert!(fnmatch("release/*", "release/1.0"));
        assert!(fnmatch("*", "a/b"));
        assert!(fnmatch("feat-?", "feat-1"));
        assert!(fnmatch("v[0-9].x", "v3.x"));
        assert!(!fnmatch("v[!0-9].x", "v3.x"));
        assert!(!fnmatch("release/*", "hotfix/1"));
        assert!(fnmatch("a\\*", "a*"));
    }

    #[test]
    fn reads_config_like_the_php_dto() {
        let data: Value = serde_json::from_str(
            r#"{"protect":{"enabled":0,"branches":[" staging ","develop","","develop"]},"add":{"copy":[".env"],"run":"x"}}"#,
        )
        .unwrap();
        let c = RepoConfig::from_map(data.as_object().unwrap());
        assert!(!c.enabled);
        assert_eq!(c.branches, ["develop", "staging"]);
        assert_eq!(c.copy_on_add, [".env"]);
        assert!(c.post_add.is_empty());
        assert_eq!(
            c.to_value(),
            json!({"protect":{"enabled":false,"branches":["develop","staging"]},"add":{"copy":[".env"],"run":[]}})
        );
        let empty = RepoConfig::from_map(&Map::new());
        assert!(empty.enabled);
        assert_eq!(
            empty.to_value(),
            json!({"protect":{"enabled":true,"branches":[]}})
        );
    }

    #[test]
    fn adds_and_removes_branches() {
        let mut c = RepoConfig::from_map(&Map::new());
        assert!(c.add_branch("develop"));
        assert!(c.add_branch("alpha"));
        assert!(!c.add_branch("develop"));
        assert!(!c.add_branch(" "));
        assert_eq!(c.branches, ["alpha", "develop"]);
        assert!(c.remove_branch("alpha"));
        assert!(!c.remove_branch("ghost"));
    }
}
