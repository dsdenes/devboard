//! The integrated tip: the commit a landing published, recorded durably.
//!
//! A landing can publish a commit while the shared integration checkout keeps
//! uncommitted work its fast-forward would overwrite. That landing leaves the
//! checkout untouched, so its `refs/heads/main` stays behind the remote and the
//! Deploy on main family cannot learn the advance from a ref. The landing
//! writes this record under the harness state directory instead, and the worker
//! reads it without a git ref, so the advance survives a worker or dashboard
//! restart and a dirty checkout never hides it.
//!
//! The record is keyed by repository: two checkouts that share one state
//! directory never deploy each other's tip. It names only the repository root,
//! the landed commit, and the time it was recorded, so no host path, project
//! name, remote, or secret is added to the harness.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Envelope version. A record with another version is preserved, never read.
pub const RECORD_VERSION: i64 = 1;

/// One landed commit, as the state directory remembers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegratedTip {
    /// The commit the landing pushed to the integration branch's upstream.
    pub commit: String,
}

fn repository_root(repo_dir: &Path) -> PathBuf {
    std::fs::canonicalize(repo_dir).unwrap_or_else(|_| repo_dir.to_path_buf())
}

/// `<state-dir>/landing`, the directory the deploy watcher observes.
pub fn record_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("landing")
}

/// `<state-dir>/landing/<repository key>.json`.
pub fn record_path(state_dir: &Path, repo_dir: &Path) -> PathBuf {
    record_dir(state_dir).join(format!(
        "{}.json",
        crate::journal::repo_key(&repository_root(repo_dir))
    ))
}

/// The recorded tip for this repository, or `None` when none is readable.
///
/// A missing, malformed, versioned-differently, or other-repository record is
/// not a tip: the caller falls back to the ref it can read.
pub fn read(state_dir: &Path, repo_dir: &Path) -> Option<IntegratedTip> {
    let value: Value = (*crate::sampling::json(&record_path(state_dir, repo_dir))?).clone();
    let object = value.as_object()?;
    if object.get("version").and_then(Value::as_u64) != Some(RECORD_VERSION as u64) {
        return None;
    }
    let commit = object
        .get("commit")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|commit| !commit.is_empty())?;
    let repository = object.get("repository").and_then(Value::as_str)?;
    if repository_root(repo_dir).as_path() != Path::new(repository) {
        return None;
    }
    Some(IntegratedTip {
        commit: commit.to_string(),
    })
}

/// Records `commit` as this repository's integrated tip, atomically.
///
/// The write is staged beside the record and renamed into place, so a worker
/// observing the directory never reads a half-written document. The returned
/// path is the record a caller names in a refusal.
pub fn record(
    state_dir: &Path,
    repo_dir: &Path,
    commit: &str,
    now_ms: i64,
) -> std::io::Result<PathBuf> {
    let commit = commit.trim();
    if commit.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the integrated tip names no commit",
        ));
    }
    let path = record_path(state_dir, repo_dir);
    let Some(parent) = path.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the integrated tip record has no directory",
        ));
    };
    std::fs::create_dir_all(parent)?;
    let value = json!({
        "version": RECORD_VERSION,
        "repository": repository_root(repo_dir).to_string_lossy(),
        "commit": commit,
        "recordedAtMs": now_ms,
    });
    let temporary = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&temporary, format!("{value}\n"))?;
    std::fs::rename(&temporary, &path)?;
    Ok(path)
}
