//! The `git` binary as a subprocess (DESIGN §16: no libgit2).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Runs `git <args>` in `dir`. `Ok(None)` if git exits with an error; `Err` if
/// it could not even be run.
pub fn run(dir: &Path, args: &[&str]) -> Result<Option<String>> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .context("could not run git")?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Like [`run`], without the trailing newline, and `None` if the output is
/// empty.
pub fn line(dir: &Path, args: &[&str]) -> Option<String> {
    run(dir, args)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Like [`run`], but requires it to succeed.
pub fn must(dir: &Path, args: &[&str]) -> Result<String> {
    match run(dir, args)? {
        Some(s) => Ok(s),
        None => bail!("`git {}` failed in {}", args.join(" "), dir.display()),
    }
}

/// The root of the git repo that contains `dir`.
pub fn root(dir: &Path) -> Option<PathBuf> {
    line(dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}

/// The root of the git repo that contains `dir`, and whether it is a linked
/// worktree (`git worktree add`): its git dir is not the common one. One git
/// call. A submodule is not a linked worktree.
pub fn checkout(dir: &Path) -> Option<(PathBuf, bool)> {
    let out = line(
        dir,
        &[
            "rev-parse",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ],
    )?;
    let mut lines = out.lines();
    let root = PathBuf::from(lines.next()?.trim());
    // Both may come relative to `dir`.
    let abs = |p: &str| {
        let p = dir.join(p.trim());
        p.canonicalize().unwrap_or(p)
    };
    let git_dir = abs(lines.next()?);
    let common = abs(lines.next()?);
    Some((root, git_dir != common))
}

/// A checkout of `git worktree list --porcelain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// The main entry of a bare repository: no files checked out.
    pub bare: bool,
    /// Its folder is gone (`git worktree prune` would drop it).
    pub prunable: bool,
}

/// The checkouts of the repo that contains `dir`, the main one first (as git
/// lists them). Reads only.
pub fn worktrees(dir: &Path) -> Option<Vec<Worktree>> {
    let out = run(dir, &["worktree", "list", "--porcelain"])
        .ok()
        .flatten()?;
    let mut v: Vec<Worktree> = Vec::new();
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            v.push(Worktree {
                path: PathBuf::from(p),
                bare: false,
                prunable: false,
            });
        } else if let Some(w) = v.last_mut() {
            if line == "bare" {
                w.bare = true;
            } else if line == "prunable" || line.starts_with("prunable ") {
                w.prunable = true;
            }
        }
    }
    (!v.is_empty()).then_some(v)
}

/// The root of the main checkout of the repo that contains `dir` (the folder
/// that holds the common git dir), or `None` for a bare repository or when
/// it is not there.
pub fn main_checkout(dir: &Path) -> Option<PathBuf> {
    let main = worktrees(dir)?.into_iter().next()?;
    (!main.bare && main.path.is_dir()).then_some(main.path)
}

/// `true` if git tracks `path` (relative to `root`) in that checkout's index.
pub fn tracked(root: &Path, path: &str) -> bool {
    run(root, &["ls-files", "--error-unmatch", "--", path])
        .ok()
        .flatten()
        .is_some()
}

/// The sha of `HEAD`.
pub fn head(root: &Path) -> Option<String> {
    line(root, &["rev-parse", "--verify", "-q", "HEAD"])
}

/// The blob (or tree) of `path` at `rev`, or `None` if it is not there.
pub fn object_at(root: &Path, rev: &str, path: &str) -> Option<String> {
    line(
        root,
        &["rev-parse", "--verify", "-q", &format!("{rev}:{path}")],
    )
}

/// The `origin` remote, or the first remote there is, as the repo has it
/// written. `git remote get-url` applies the machine's `insteadOf`, so where
/// git goes through a local proxy (a sandbox) it names the proxy, not the
/// repo. Only a short form (`gh:owner/repo`), which needs that rule to mean
/// anything, is taken expanded.
pub fn remote_url(root: &Path) -> Option<String> {
    let url = |name: &str| {
        line(root, &["config", "--get", &format!("remote.{name}.url")])
            .filter(|u| u.contains("://") || u.contains('@'))
            .or_else(|| line(root, &["remote", "get-url", name]))
    };
    url("origin").or_else(|| url(line(root, &["remote"])?.lines().next()?.trim()))
}

/// If git neither tracks nor ignores `path` (relative to `dir`), the
/// repo's exclude file (`<common git dir>/info/exclude`, shared by every
/// worktree); `None` otherwise, or if git cannot tell.
pub fn untracked_unignored(dir: &Path, path: &str) -> Option<PathBuf> {
    if tracked(dir, path) {
        return None;
    }
    let status = Command::new("git")
        .args(["check-ignore", "-q", "--", path])
        .current_dir(dir)
        .status()
        .ok()?;
    // 0: ignored; 1: not ignored; anything else: an error.
    if status.code() != Some(1) {
        return None;
    }
    let common = PathBuf::from(line(dir, &["rev-parse", "--git-common-dir"])?);
    let common = dir.join(common);
    Some(
        common
            .canonicalize()
            .unwrap_or(common)
            .join("info")
            .join("exclude"),
    )
}

/// The files git tracks (`git ls-files`), relative to the root.
pub fn tracked_files(root: &Path) -> Option<Vec<String>> {
    let out = run(root, &["ls-files", "-z"]).ok().flatten()?;
    Some(
        out.split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// `true` if `path` has uncommitted changes (or git does not track it).
pub fn dirty(root: &Path, path: &str) -> bool {
    line(root, &["status", "--porcelain", "--", path]).is_some()
}

/// The first 7 characters of a sha.
pub fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}
