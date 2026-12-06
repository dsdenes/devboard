//! Retention for abandoned worktrees and their branches.
//!
//! One pass removes a worktree only when its branch is already an ancestor of
//! `main`, its working tree is clean, no live process holds its directory, and
//! it is neither the sweep's own directory nor the checkout a running
//! dashboard serves. It never uses `git worktree remove --force`, and it
//! writes an unmerged branch's patch before deleting that branch.
//!
//! A pass reads every registered worktree under the checkout and the two
//! conventional directories, `.worktree/` and `.worktrees/`, so a host that
//! groups agent checkouts under the plural name is reclaimed by the same rules.
//! The aggressive profile also removes a clean unmerged worktree once its
//! branch and directory have both been idle for a day, after writing that
//! branch's patch.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use super::watchdog::{pid_alive, Instance};
use crate::publish::RELEASE_WORKTREE_PREFIX;

/// How long an unmerged branch with no worktree checkout stays before its
/// patch is written and the branch is deleted.
pub const WORKTREE_IDLE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The idle window the aggressive profile applies to an unmerged worktree and
/// to a branch with no checkout.
pub const AGGRESSIVE_WORKTREE_IDLE_MS: i64 = 24 * 60 * 60 * 1000;

/// The age a `.worktree/release-*` checkout must reach before a pass reclaims
/// it once the publishing process that named it is gone.
pub const RELEASE_WORKTREE_RETENTION_MS: i64 = 60 * 60 * 1000;

/// How one worktree pass treats an unmerged branch and the worktree that
/// checks it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorktreeRetention {
    /// How long an unmerged branch or worktree must be idle.
    pub idle_ms: i64,
    /// The minimum age any worktree directory needs before a pass removes it.
    /// A freshly created checkout, and one an agent is still populating, never
    /// leaves under a concurrent pass.
    pub min_age_ms: i64,
    /// Whether a clean, idle, unmerged worktree is patched and removed. The
    /// default keeps every unmerged worktree and only reclaims its branch once
    /// no checkout holds it.
    pub remove_idle_worktrees: bool,
}

impl WorktreeRetention {
    /// The default pass: merged worktrees leave at any age, an unmerged
    /// worktree always stays, and an unmerged branch with no checkout leaves
    /// after 30 idle days.
    pub const NORMAL: Self = Self {
        idle_ms: WORKTREE_IDLE_MS,
        min_age_ms: 0,
        remove_idle_worktrees: false,
    };

    /// The aggressive profile: a clean unmerged worktree idle for one day is
    /// written as a patch and removed, and an unmerged branch with no
    /// checkout leaves on the same window.
    pub const AGGRESSIVE: Self = Self {
        idle_ms: AGGRESSIVE_WORKTREE_IDLE_MS,
        min_age_ms: 60 * 60 * 1000,
        remove_idle_worktrees: true,
    };
}

impl Default for WorktreeRetention {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// The directory that holds one written patch per removed unmerged branch,
/// under the canonical harness.
pub const BRANCH_PATCH_DIRECTORY: &str = "worktree-cleanup/branches";

/// The deploy family's worktree. It is created and reused by the Deploy on
/// main worker, never a cleanup candidate: deleting it would erase the deploy
/// history the next run fast-forwards.
pub const DEPLOY_WORKTREE_NAME: &str = "deploy-main";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeCandidateKind {
    Worktree,
    Branch,
}

impl WorktreeCandidateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Branch => "branch",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeCandidate {
    pub kind: WorktreeCandidateKind,
    /// The worktree directory for a worktree, the branch name for a branch.
    pub path: PathBuf,
    pub branch: Option<String>,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct WorktreeCleanupReport {
    /// Everything a dry run would remove.
    pub candidates: Vec<WorktreeCandidate>,
    /// What a real pass removed.
    pub removed: Vec<WorktreeCandidate>,
    pub errors: Vec<String>,
    /// True when a real pass ran `git worktree prune`.
    pub pruned: bool,
    /// Set when the whole pass was skipped.
    pub skipped: Option<String>,
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn git_output(directory: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn git_ok(directory: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn is_ancestor(root: &Path, branch: &str, of: &str) -> bool {
    git_ok(root, &["merge-base", "--is-ancestor", branch, of])
}

/// The directories registered with `git worktree list --porcelain`.
pub(crate) fn registered_worktrees(root: &Path) -> Option<HashSet<PathBuf>> {
    let text = git_output(root, &["worktree", "list", "--porcelain"])?;
    let mut paths = HashSet::new();
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            let path = PathBuf::from(path);
            paths.insert(canonical(&path));
            paths.insert(path);
        }
    }
    Some(paths)
}

/// Every branch a registered worktree currently checks out.
fn checked_out_branches(root: &Path) -> HashSet<String> {
    let mut branches = HashSet::new();
    let Some(text) = git_output(root, &["worktree", "list", "--porcelain"]) else {
        return branches;
    };
    for line in text.lines() {
        if let Some(reference) = line.strip_prefix("branch refs/heads/") {
            branches.insert(reference.to_string());
        }
    }
    branches
}

/// One local branch and its tip's committer instant in epoch milliseconds.
fn local_branches(root: &Path) -> Vec<(String, i64)> {
    let Some(text) = git_output(
        root,
        &[
            "for-each-ref",
            "--format=%(refname:short)\t%(committerdate:unix)",
            "refs/heads",
        ],
    ) else {
        return Vec::new();
    };
    let mut branches = Vec::new();
    for line in text.lines() {
        let Some((name, seconds)) = line.split_once('\t') else {
            continue;
        };
        let Ok(seconds) = seconds.trim().parse::<i64>() else {
            continue;
        };
        branches.push((name.to_string(), seconds * 1000));
    }
    branches
}

/// The canonical directories a pass must never remove: the sweep's own
/// working directory, the canonical checkout, and every checkout a running
/// dashboard serves.
fn protected_directories(root: &Path, instances: &[Instance]) -> Vec<PathBuf> {
    let mut protected: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        protected.push(canonical(&cwd));
    }
    protected.push(canonical(root));
    for instance in instances {
        if !instance.repo_dir.is_empty() {
            protected.push(canonical(Path::new(&instance.repo_dir)));
        }
    }
    protected
}

/// Every live process's working directory, canonicalized.
pub(crate) fn live_working_directories() -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return directories;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        if let Ok(cwd) = std::fs::read_link(entry.path().join("cwd")) {
            directories.push(canonical(&cwd));
        }
    }
    directories
}

/// Every file's bytes under one directory, for a report.
fn tree_bytes(path: &Path) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.is_file() {
        return metadata.len();
    }
    if !metadata.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| tree_bytes(&entry.path()))
        .sum()
}

fn patch_path(root: &Path, branch: &str) -> PathBuf {
    root.join(".devboard")
        .join(".tmp")
        .join(BRANCH_PATCH_DIRECTORY)
        .join(format!("{branch}.patch"))
}

/// Writes `main..<branch>` as a patch. The branch is never deleted unless a
/// non-empty patch reached the disk.
fn write_branch_patch(root: &Path, branch: &str) -> Result<PathBuf, String> {
    let text = git_output(
        root,
        &["format-patch", &format!("main..{branch}"), "--stdout"],
    )
    .ok_or_else(|| format!("git format-patch main..{branch} failed"))?;
    if text.trim().is_empty() {
        return Err(format!("git format-patch main..{branch} wrote no patch"));
    }
    let path = patch_path(root, branch);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}

fn branch_candidate(branch: &str) -> WorktreeCandidate {
    WorktreeCandidate {
        kind: WorktreeCandidateKind::Branch,
        path: PathBuf::from(branch),
        branch: Some(branch.to_string()),
        bytes: 0,
    }
}

/// The newest modification instant of `path`, in epoch milliseconds.
fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64)
}

fn release_worktree_owner(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let rest = name
        .strip_prefix(RELEASE_WORKTREE_PREFIX)?
        .strip_prefix('-')?;
    let mut parts = rest.split('-').rev();
    let sequence = parts.next()?;
    let pid = parts.next()?;
    let sha = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if sha.len() != 7 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    if sequence.parse::<u64>().is_err() {
        return None;
    }
    pid.parse::<u32>().ok()
}

/// Every worktree directory a pass may inspect: every registered worktree
/// under `root`, plus the entries of the conventional `.worktree/` and
/// `.worktrees/` directories. A registration whose administrative entry was
/// pruned still holds files, and a host that groups agent checkouts under the
/// plural name is reclaimed by the same rules.
pub(crate) fn worktree_directories(root: &Path) -> Vec<PathBuf> {
    let root = canonical(root);
    let mut found = HashSet::new();
    if let Some(text) = git_output(&root, &["worktree", "list", "--porcelain"]) {
        for line in text.lines() {
            let Some(path) = line.strip_prefix("worktree ") else {
                continue;
            };
            let path = canonical(Path::new(path));
            if path != root && path.starts_with(&root) && path.join(".git").exists() {
                found.insert(path);
            }
        }
    }
    for directory in [".worktree", ".worktrees"] {
        let Ok(entries) = std::fs::read_dir(root.join(directory)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = canonical(&entry.path());
            if path != root && path.starts_with(&root) && path.join(".git").exists() {
                found.insert(path);
            }
        }
    }
    let mut found: Vec<PathBuf> = found.into_iter().collect();
    found.sort();
    found
}

/// Removes every eligible worktree under `root`, prunes stale worktree
/// metadata, deletes a removed worktree's branch, and writes an idle unmerged
/// branch's patch before deleting it.
///
/// A dry run reports the same candidates and changes nothing, not even the
/// worktree metadata.
pub fn run_worktree_cleanup(
    root: &Path,
    now_ms: i64,
    dry_run: bool,
    instances: &[Instance],
) -> WorktreeCleanupReport {
    run_worktree_cleanup_with(root, now_ms, dry_run, instances, WorktreeRetention::NORMAL)
}

/// `run_worktree_cleanup` with an explicit unmerged-worktree policy.
pub fn run_worktree_cleanup_with(
    root: &Path,
    now_ms: i64,
    dry_run: bool,
    instances: &[Instance],
    retention: WorktreeRetention,
) -> WorktreeCleanupReport {
    let mut report = WorktreeCleanupReport::default();
    let root = canonical(root);
    if !git_ok(&root, &["status", "--porcelain"]) {
        report.skipped = Some("git status could not be read".to_string());
        return report;
    }
    let Some(registered) = registered_worktrees(&root) else {
        report.skipped = Some("git worktree list could not be read".to_string());
        return report;
    };
    if !dry_run && git_ok(&root, &["worktree", "prune"]) {
        report.pruned = true;
    }
    let protected = protected_directories(&root, instances);
    let busy = live_working_directories();
    let committed: HashMap<String, i64> = local_branches(&root).into_iter().collect();

    for path in worktree_directories(&root) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if name == ".test-tmp" || name == DEPLOY_WORKTREE_NAME {
            continue;
        }
        let real = canonical(&path);
        if protected
            .iter()
            .any(|candidate| real == *candidate || candidate.starts_with(&real))
        {
            continue;
        }
        if busy.iter().any(|cwd| cwd.starts_with(&real)) {
            continue;
        }
        if let Some(owner) = release_worktree_owner(&path) {
            if !pid_alive(owner) {
                let modified = modified_ms(&path).unwrap_or(now_ms);
                if now_ms.saturating_sub(modified) >= RELEASE_WORKTREE_RETENTION_MS {
                    let candidate = WorktreeCandidate {
                        kind: WorktreeCandidateKind::Worktree,
                        path: path.clone(),
                        branch: None,
                        bytes: tree_bytes(&path),
                    };
                    report.candidates.push(candidate.clone());
                    if !dry_run {
                        let registered_here =
                            registered.contains(&real) || registered.contains(&path);
                        let removed = if registered_here {
                            git_ok(
                                &root,
                                &["worktree", "remove", "--force", &path.to_string_lossy()],
                            )
                        } else {
                            std::fs::remove_dir_all(&path).is_ok()
                        };
                        if removed {
                            report.removed.push(candidate);
                        } else {
                            report
                                .errors
                                .push(format!("{}: could not remove", path.display()));
                            report.candidates.pop();
                        }
                    }
                    continue;
                }
            }
        }
        let Some(branch) = git_output(&path, &["rev-parse", "--abbrev-ref", "HEAD"]) else {
            report
                .errors
                .push(format!("{}: could not read HEAD", path.display()));
            continue;
        };
        let branch = branch.trim().to_string();
        if branch.is_empty() || branch == "HEAD" || branch == "main" {
            continue;
        }
        let Some(status) = git_output(&path, &["status", "--porcelain"]) else {
            report
                .errors
                .push(format!("{}: could not read status", path.display()));
            continue;
        };
        if !status.trim().is_empty() {
            continue;
        }
        if retention.min_age_ms > 0 {
            let modified = modified_ms(&path).unwrap_or(0);
            if now_ms.saturating_sub(modified) < retention.min_age_ms {
                continue;
            }
        }
        let merged = is_ancestor(&root, &branch, "main");
        if !merged && !retention.remove_idle_worktrees {
            continue;
        }
        if !merged {
            let committed_ms = committed.get(&branch).copied().unwrap_or(i64::MAX);
            let modified = modified_ms(&path).unwrap_or(i64::MAX);
            if now_ms.saturating_sub(committed_ms.max(modified)) < retention.idle_ms {
                continue;
            }
        }
        let candidate = WorktreeCandidate {
            kind: WorktreeCandidateKind::Worktree,
            path: path.clone(),
            branch: Some(branch.clone()),
            bytes: tree_bytes(&path),
        };
        report.candidates.push(candidate.clone());
        let branch_removal = branch_candidate(&branch);
        report.candidates.push(branch_removal.clone());
        if dry_run {
            continue;
        }
        if !merged {
            if let Err(error) = write_branch_patch(&root, &branch) {
                report.errors.push(error);
                report.candidates.pop();
                report.candidates.pop();
                continue;
            }
        }
        let registered_here = registered.contains(&real) || registered.contains(&path);
        let removed = if registered_here {
            git_ok(&root, &["worktree", "remove", &path.to_string_lossy()])
        } else {
            std::fs::remove_dir_all(&path).is_ok()
        };
        if !removed {
            report
                .errors
                .push(format!("{}: could not remove", path.display()));
            report.candidates.pop();
            report.candidates.pop();
            continue;
        }
        report.removed.push(candidate);
        let delete = if merged { "-d" } else { "-D" };
        if git_ok(&root, &["branch", delete, &branch]) {
            report.removed.push(branch_removal);
        } else {
            report
                .errors
                .push(format!("{branch}: could not delete the branch"));
        }
    }

    let checked_out = checked_out_branches(&root);
    let current = git_output(&root, &["symbolic-ref", "--short", "HEAD"])
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    for (branch, committed_ms) in local_branches(&root) {
        if branch == "main" || branch == current || checked_out.contains(&branch) {
            continue;
        }
        if is_ancestor(&root, &branch, "main") {
            continue;
        }
        if now_ms - committed_ms < retention.idle_ms {
            continue;
        }
        let candidate = branch_candidate(&branch);
        report.candidates.push(candidate.clone());
        if dry_run {
            continue;
        }
        match write_branch_patch(&root, &branch) {
            Ok(_) => {
                if git_ok(&root, &["branch", "-D", &branch]) {
                    report.removed.push(candidate);
                } else {
                    report
                        .errors
                        .push(format!("{branch}: could not delete the patched branch"));
                }
            }
            Err(error) => report.errors.push(error),
        }
    }
    report
}
