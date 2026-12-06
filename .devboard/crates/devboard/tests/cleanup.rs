//! Manual cleanup and legacy watchdog removal.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use devboard::instances::{
    acquire_host_guard, GuardAdmission, GuardOwner, GUARD_LOCK_FILE, GUARD_OWNER_FILE,
};
use devboard::providers::{agent_directory, ProviderId};
use devboard::supervision::{
    append_reaped_log, reaped_log_path, reaped_log_rotated_path, REAPED_LOG_MAX_BYTES,
};
use devboard::workers::builds::{
    run_build_cleanup_with, run_build_cleanup_with_build_root, BuildCandidateKind, TargetLock,
    RELEASE_SUITE_TARGET_MAX_BYTES, TARGET_DEBUG_MAX_BYTES, TARGET_RELEASE_MAX_BYTES,
};
use devboard::workers::watchdog::{
    apparent_tree_bytes, covered_state_dirs, epoch_ms, own_started_at, run_cleanup,
    run_cleanup_with, run_cleanup_with_sections, run_goal_cleanup, sweep_state_dir_with,
    CleanupSections, CleanupSource, CoveredStateDir, Instance, ProviderRetention,
    PROVIDER_FLOOR_MS, PROVIDER_RETENTION_MS,
};
use devboard::workers::worktrees::{
    run_worktree_cleanup, run_worktree_cleanup_with, WorktreeCandidateKind, WorktreeRetention,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn root(label: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".test-tmp")
        .join(format!("cleanup-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::canonicalize(&path).unwrap()
}

#[test]
fn a_dry_run_reports_and_a_real_pass_sweeps_with_retention_exceptions() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let directory = root("sweep");
    let state = directory.join("state");
    let repo = directory.join("repo");
    std::fs::create_dir_all(state.join("providers")).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let old = state.join("stale.log");
    std::fs::write(&old, b"old").unwrap();
    let credentials = state.join("providers/credentials.json");
    std::fs::write(&credentials, b"{}").unwrap();
    let ancient = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
    let file = std::fs::OpenOptions::new().write(true).open(&old).unwrap();
    file.set_modified(ancient).unwrap();

    let dry = devboard::workers::watchdog::run_cleanup(
        &repo,
        1_800_000_000_000,
        true,
        &[],
        Some(&[devboard::workers::watchdog::CoveredStateDir {
            state_dir: state.clone(),
            source: devboard::workers::watchdog::CleanupSource::Canonical,
        }]),
        None,
    );
    assert!(!dry.roots[0].candidates.is_empty());
    assert!(old.exists(), "a dry run changes nothing");

    let real = devboard::workers::watchdog::run_cleanup(
        &repo,
        1_800_000_000_000,
        false,
        &[],
        Some(&[devboard::workers::watchdog::CoveredStateDir {
            state_dir: state.clone(),
            source: devboard::workers::watchdog::CleanupSource::Canonical,
        }]),
        None,
    );
    assert!(!real.roots[0].removed.is_empty());
    assert!(!old.exists(), "an old file is swept");
    assert!(credentials.exists(), "provider credentials are retained");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn complexity_and_worker_state_survive_every_sweep() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let directory = root("durable");
    let state = directory.join("state");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let key = "0123456789abcdef01234567";
    let ancient = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
    let mut retained = Vec::new();
    for name in [
        "complexity",
        "api-standards",
        "dead-code",
        "single-responsibility",
        "consistent-naming",
        "mcp-optimizer",
        "release-train",
    ] {
        let file = state.join(name).join(key).join("2026-01-01.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{}").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(ancient)
            .unwrap();
        retained.push(file);
    }
    let covered = [devboard::workers::watchdog::CoveredStateDir {
        state_dir: state.clone(),
        source: devboard::workers::watchdog::CleanupSource::Canonical,
    }];
    let dry = devboard::workers::watchdog::run_cleanup(
        &repo,
        1_800_000_000_000,
        true,
        &[],
        Some(&covered),
        None,
    );
    for file in &retained {
        assert!(
            !dry.roots[0]
                .candidates
                .iter()
                .any(|candidate| &candidate.path == file),
            "{} is a cleanup candidate",
            file.display()
        );
    }
    devboard::workers::watchdog::run_cleanup(
        &repo,
        1_800_000_000_000,
        false,
        &[],
        Some(&covered),
        None,
    );
    for file in &retained {
        assert!(file.exists(), "{} was swept", file.display());
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn uninstall_removes_the_legacy_unit_and_timer() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let directory = root("units");
    std::env::set_var("DEVBOARD_SYSTEMD_USER_DIR", &directory);
    let timer = directory.join("devboard-watchdog.timer");
    let service = directory.join("devboard-watchdog.service");
    std::fs::write(&timer, "[Timer]\n").unwrap();
    std::fs::write(&service, "[Service]\n").unwrap();
    devboard::workers::watchdog::uninstall_legacy_units();
    std::env::remove_var("DEVBOARD_SYSTEMD_USER_DIR");
    assert!(!timer.exists(), "the timer is removed");
    assert!(!service.exists(), "the unit is removed");
    let _ = std::fs::remove_dir_all(&directory);
}

// ---------------------------------------------------------------------------
// Fixtures shared by the retention tests
// ---------------------------------------------------------------------------

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const HOUR_MS: i64 = 60 * 60 * 1000;

fn set_mtime(path: &Path, ms: i64) {
    use std::os::unix::ffi::OsStrExt;
    let times = [
        libc::timespec {
            tv_sec: (ms / 1000) as libc::time_t,
            tv_nsec: ((ms % 1000) * 1_000_000) as libc::c_long,
        },
        libc::timespec {
            tv_sec: (ms / 1000) as libc::time_t,
            tv_nsec: ((ms % 1000) * 1_000_000) as libc::c_long,
        },
    ];
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("a path");
    let result = unsafe { libc::utimensat(libc::AT_FDCWD, path.as_ptr(), times.as_ptr(), 0) };
    assert_eq!(result, 0, "utimensat");
}

fn write_bytes(path: &Path, bytes: usize) -> Vec<u8> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("a fixture parent");
    }
    let data = vec![b'x'; bytes];
    std::fs::write(path, &data).expect("a fixture file");
    data
}

fn write_text(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("a fixture parent");
    }
    std::fs::write(path, text).expect("a fixture file");
}

fn write_sparse(path: &Path, bytes: u64) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("a fixture parent");
    }
    let file = std::fs::File::create(path).expect("a fixture file");
    file.set_len(bytes).expect("a fixture length");
}

fn git(directory: &Path, args: &[&str]) -> String {
    git_with_env(directory, args, &[])
}

fn git_with_env(directory: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let mut command = Command::new("git");
    command.arg("-C").arg(directory).args(args);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command.output().expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn init_repo(root: &Path) {
    std::fs::create_dir_all(root).expect("a fixture root");
    git(root, &["init", "-q", "."]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    write_text(&root.join("tracked.txt"), "one\n");
    git(root, &["add", "tracked.txt"]);
    git(root, &["commit", "-qm", "initial"]);
    git(root, &["branch", "-m", "main"]);
}

fn add_worktree(root: &Path, name: &str, branch: &str) -> PathBuf {
    let path = root.join(".worktree").join(name);
    git(
        root,
        &[
            "worktree",
            "add",
            "-q",
            path.to_str().expect("a utf-8 path"),
            "-b",
            branch,
        ],
    );
    path
}

/// A worktree whose administrative entry has moved aside: `git worktree list`
/// no longer names it, while git commands inside it still work.
fn unregistered_worktree(root: &Path, name: &str, branch: &str) -> PathBuf {
    let path = add_worktree(root, name, branch);
    let admin = root.join(".git").join("worktrees").join(name);
    let moved = root
        .join(".devboard")
        .join(".test-tmp")
        .join(format!("{name}-admin"));
    std::fs::create_dir_all(moved.parent().expect("a parent")).expect("an admin parent");
    std::fs::rename(&admin, &moved).expect("a moved admin");
    std::fs::write(
        moved.join("gitdir"),
        format!("gitdir: {}\n", path.join(".git").display()),
    )
    .expect("a gitdir");
    std::fs::write(
        moved.join("commondir"),
        format!("{}\n", root.join(".git").display()),
    )
    .expect("a commondir");
    std::fs::write(path.join(".git"), format!("gitdir: {}\n", moved.display()))
        .expect("a worktree gitdir");
    path
}

fn instance(repo: &Path) -> Instance {
    Instance {
        pid: 4040,
        port: 4747,
        repo_dir: repo.to_string_lossy().into_owned(),
        host: "127.0.0.1".to_string(),
        harness: repo.join(".devboard").to_string_lossy().into_owned(),
        state_dir: repo.join(".devboard/.tmp").to_string_lossy().into_owned(),
        journal: String::new(),
        instrumented: true,
        legacy_log: None,
    }
}

fn credentials_with(id: &str) -> String {
    format!(
        "{{\"version\":1,\"subscriptions\":[{{\"id\":\"{id}\",\"provider\":\"opencode-go\",\"enabled\":true}}]}}\n"
    )
}

fn paths_of<'a>(
    candidates: impl Iterator<Item = &'a devboard::workers::watchdog::CleanupCandidate>,
) -> Vec<PathBuf> {
    candidates.map(|candidate| candidate.path.clone()).collect()
}

// ---------------------------------------------------------------------------
// State-directory retention
// ---------------------------------------------------------------------------

#[test]
fn worktree_state_directories_are_covered_and_swept_once() {
    let directory = root("worktree-state");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).expect("a repository");
    let now = epoch_ms();
    let old = now - 8 * DAY_MS;
    let alpha = repo.join(".worktree/alpha/.devboard/.tmp/old.log");
    let beta = repo.join(".worktree/beta/.devboard/.tmp/old.log");
    for path in [&alpha, &beta] {
        write_text(path, "old");
        set_mtime(path, old);
    }

    let covered = covered_state_dirs(&repo, &[]);
    let worktree_dirs: Vec<&CoveredStateDir> = covered
        .iter()
        .filter(|entry| entry.source == CleanupSource::Worktree)
        .collect();
    assert_eq!(worktree_dirs.len(), 2, "{covered:?}");
    let unique: std::collections::HashSet<&PathBuf> =
        worktree_dirs.iter().map(|entry| &entry.state_dir).collect();
    assert_eq!(unique.len(), 2, "each real path is listed once");

    let dry = run_cleanup(&repo, now, true, &[], Some(&covered), None);
    let candidates: Vec<PathBuf> = dry
        .roots
        .iter()
        .flat_map(|entry| paths_of(entry.candidates.iter()))
        .collect();
    assert!(candidates.contains(&alpha));
    assert!(candidates.contains(&beta));
    assert!(alpha.exists() && beta.exists(), "a dry run changes nothing");

    let real = run_cleanup(&repo, now, false, &[], Some(&covered), None);
    let removed: Vec<PathBuf> = real
        .roots
        .iter()
        .flat_map(|entry| paths_of(entry.removed.iter()))
        .collect();
    assert!(removed.contains(&alpha));
    assert!(removed.contains(&beta));
    assert!(
        !alpha.exists() && !beta.exists(),
        "a real pass removes them"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn provider_transcripts_sibling_directories_and_blobs_follow_the_retention_rule() {
    let directory = root("providers");
    let state = directory.join("state");
    let id = "11111111-2222-3333-4444-555555555555";
    let agents = state
        .join("providers/agents")
        .join(format!("opencode-go-{id}"));
    let project = agents.join("sessions/project");
    let now = epoch_ms();
    let old = now - 8 * DAY_MS;
    let fresh = now - HOUR_MS;

    let old_transcript = project.join("old.jsonl");
    let old_sibling = project.join("old");
    let old_payload = old_sibling.join("payload");
    let fresh_transcript = project.join("fresh.jsonl");
    let fresh_sibling = project.join("fresh");
    let fresh_payload = fresh_sibling.join("payload");
    let old_blob = agents.join("blobs/old.bin");
    let fresh_blob = agents.join("blobs/fresh.bin");
    for (path, mtime) in [
        (&old_transcript, old),
        (&old_payload, old),
        (&fresh_transcript, fresh),
        (&fresh_payload, fresh),
        (&old_blob, old),
        (&fresh_blob, fresh),
    ] {
        write_bytes(path, 8);
        set_mtime(path, mtime);
    }
    write_text(
        &state.join("providers/credentials.json"),
        &credentials_with(id),
    );

    let retention = ProviderRetention::default();
    let dry = sweep_state_dir_with(&state, now, true, None, &retention);
    let candidates: Vec<PathBuf> = paths_of(dry.candidates.iter());
    for path in [&old_transcript, &old_sibling, &old_blob] {
        assert!(
            candidates.contains(path),
            "{} is not a candidate",
            path.display()
        );
    }
    for path in [&fresh_transcript, &fresh_sibling, &fresh_blob] {
        assert!(
            !candidates.contains(path),
            "{} is a candidate",
            path.display()
        );
    }
    assert!(old_transcript.exists(), "a dry run changes nothing");

    let real = sweep_state_dir_with(&state, now, false, None, &retention);
    assert!(!old_transcript.exists());
    assert!(!old_sibling.exists());
    assert!(!old_blob.exists());
    assert!(fresh_transcript.exists());
    assert!(fresh_sibling.exists());
    assert!(fresh_blob.exists());
    assert!(real
        .removed
        .iter()
        .any(|entry| entry.path == old_transcript));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn provider_floors_keep_young_files_and_the_newest_thousand_transcripts() {
    let directory = root("providers-floors");
    let state = directory.join("state");
    let id = "22222222-3333-4444-5555-666666666666";
    let agents = state
        .join("providers/agents")
        .join(format!("opencode-go-{id}"));
    let project = agents.join("sessions/project");
    let now = epoch_ms();
    let mut transcripts = Vec::new();
    for index in 0..1005i64 {
        let path = project.join(format!("s{index:04}.jsonl"));
        write_bytes(&path, 2);
        // The newest 1,000 are indices 0..999.
        set_mtime(&path, now - PROVIDER_RETENTION_MS - 60_000 - index * 1000);
        transcripts.push(path);
    }
    let young_transcript = project.join("young.jsonl");
    let young_blob = agents.join("blobs/young.bin");
    write_bytes(&young_transcript, 2 * 1024 * 1024);
    set_mtime(&young_transcript, now - HOUR_MS);
    write_bytes(&young_blob, 2 * 1024 * 1024);
    set_mtime(&young_blob, now - HOUR_MS);
    write_text(
        &state.join("providers/credentials.json"),
        &credentials_with(id),
    );

    let retention = ProviderRetention {
        max_bytes: u64::MAX,
        ..ProviderRetention::default()
    };
    sweep_state_dir_with(&state, now, false, None, &retention);
    // The young transcript ranks first, so the newest 1,000 are `young` and
    // indices 0..998; indices 999..1004 are outside the floor.
    assert!(young_transcript.exists(), "the newest transcript stays");
    for (index, path) in transcripts.iter().enumerate().take(999) {
        assert!(
            path.exists(),
            "transcript {index} is inside the newest-1,000 floor"
        );
    }
    for (index, path) in transcripts.iter().enumerate().skip(999) {
        assert!(
            !path.exists(),
            "transcript {index} is older than the floor and the cutoff"
        );
    }
    assert!(young_blob.exists(), "the 24-hour floor holds for a blob");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn provider_cap_reclaims_floored_transcripts_but_never_a_live_session() {
    let directory = root("providers-live");
    let state = directory.join("state");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let id = "55555555-6666-7777-8888-999999999999";
    let agents = state
        .join("providers/agents")
        .join(format!("opencode-go-{id}"));
    let project = agents.join("sessions/project");
    let now = epoch_ms();
    let live_id = "s00";
    let mut live_transcript = PathBuf::new();
    let mut transcripts = Vec::new();
    for index in 0..6u32 {
        let session = format!("s{index:02}");
        let path = project.join(format!("{session}.jsonl"));
        write_text(
            &path,
            &format!(
                "{{\"type\":\"session\",\"version\":3,\"id\":\"{session}\",\
                 \"timestamp\":\"2026-12-01T00:00:{index:02}.000Z\",\
                 \"cwd\":\"{}\"}}\n",
                repo.to_string_lossy()
            ),
        );
        set_mtime(&path, now - 3 * DAY_MS + i64::from(index) * 1000);
        if session == live_id {
            live_transcript = path.clone();
        }
        transcripts.push(path);
    }
    write_text(
        &state.join("providers/credentials.json"),
        &credentials_with(id),
    );
    let _live = std::fs::OpenOptions::new()
        .append(true)
        .open(&live_transcript)
        .expect("the live transcript stays open");
    let agents_root = state.join("providers/agents");
    let before = apparent_tree_bytes(&agents_root);
    let unit = std::fs::metadata(&transcripts[1]).unwrap().len();
    let cap = before - 2 * unit - 1;
    let retention = ProviderRetention {
        max_bytes: cap,
        ..ProviderRetention::default()
    };
    let listing = |state: &Path| {
        devboard::agent_sessions::list_sessions(&devboard::agent_sessions::ListSessionsOptions {
            state_dir: state.to_path_buf(),
            repo_dir: repo.clone(),
            since: None,
            until: None,
            cwd: None,
            limit: None,
            offset: None,
            max_files: None,
            mtime_since: None,
        })["sessions"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.get("id").and_then(|id| id.as_str()))
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default()
    };
    let before_ids = listing(&state);
    assert_eq!(before_ids.len(), 6, "the listing names every transcript");

    let dry = sweep_state_dir_with(&state, now, true, None, &retention);
    let candidates = paths_of(dry.candidates.iter());
    assert!(
        !candidates.contains(&live_transcript),
        "a dry run reports no live transcript"
    );
    let report = sweep_state_dir_with(&state, now, false, None, &retention);
    assert!(
        live_transcript.exists(),
        "a live transcript is never a candidate"
    );
    for path in transcripts.iter().take(4).skip(1) {
        assert!(!path.exists(), "{} is evicted", path.display());
    }
    for path in transcripts.iter().skip(4) {
        assert!(path.exists(), "{} is inside the cap", path.display());
    }
    assert!(
        apparent_tree_bytes(&agents_root) <= cap,
        "a floored but unreferenced transcript still yields to the cap"
    );
    let after_ids = listing(&state);
    assert!(after_ids.contains(&live_id.to_string()));
    for (index, path) in transcripts.iter().enumerate() {
        let session = format!("s{index:02}");
        assert_eq!(
            after_ids.contains(&session),
            path.exists(),
            "the listing names exactly the transcripts that remain"
        );
    }
    assert!(report.removed.len() >= 3);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn provider_cap_reclaims_transcripts_inside_the_young_floor() {
    let directory = root("providers-young-cap");
    let state = directory.join("state");
    let id = "66666666-7777-8888-9999-000000000000";
    let agents = state
        .join("providers/agents")
        .join(format!("opencode-go-{id}"));
    let project = agents.join("sessions/project");
    let now = epoch_ms();
    let mut transcripts = Vec::new();
    for index in 0..4u32 {
        let path = project.join(format!("y{index:02}.jsonl"));
        write_bytes(&path, 1000);
        set_mtime(&path, now - HOUR_MS + i64::from(index) * 1000);
        transcripts.push(path);
    }
    write_text(
        &state.join("providers/credentials.json"),
        &credentials_with(id),
    );
    let _live = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcripts[0])
        .expect("the live transcript stays open");
    let agents_root = state.join("providers/agents");
    let before = apparent_tree_bytes(&agents_root);
    let unit = std::fs::metadata(&transcripts[1]).unwrap().len();
    let cap = before - unit - 1;
    let retention = ProviderRetention {
        max_bytes: cap,
        ..ProviderRetention::default()
    };
    sweep_state_dir_with(&state, now, false, None, &retention);
    assert!(
        transcripts[0].exists(),
        "the live transcript keeps its young unit"
    );
    assert!(!transcripts[1].exists());
    assert!(!transcripts[2].exists());
    assert!(
        transcripts[3].exists(),
        "the newest unreferenced transcript is inside the cap"
    );
    assert!(
        apparent_tree_bytes(&agents_root) <= cap,
        "the cap overrides the 24-hour floor"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn provider_cap_evicts_the_oldest_units_until_the_tree_fits() {
    let directory = root("providers-cap");
    let state = directory.join("state");
    let id = "33333333-4444-5555-6666-777777777777";
    let agents = state
        .join("providers/agents")
        .join(format!("opencode-go-{id}"));
    let project = agents.join("sessions/project");
    let now = epoch_ms();
    let mut transcripts = Vec::new();
    for index in 0..1005i64 {
        let path = project.join(format!("s{index:04}.jsonl"));
        write_bytes(&path, 1000);
        // Every unit is outside the 24-hour floor and inside the age window;
        // only ranks at or beyond 1,000 are evictable by the cap.
        set_mtime(&path, now - 2 * DAY_MS - index * 1000);
        transcripts.push(path);
    }
    write_text(
        &state.join("providers/credentials.json"),
        &credentials_with(id),
    );

    let agents_root = state.join("providers/agents");
    let before = apparent_tree_bytes(&agents_root);
    let cap = before - 2_500;
    let retention = ProviderRetention {
        max_bytes: cap,
        ..ProviderRetention::default()
    };
    let report = sweep_state_dir_with(&state, now, false, None, &retention);
    for (index, path) in transcripts.iter().enumerate().take(1002) {
        assert!(path.exists(), "the newest unit {index} must survive");
    }
    for path in transcripts.iter().skip(1002) {
        assert!(!path.exists(), "the oldest units are evicted");
    }
    assert!(apparent_tree_bytes(&agents_root) <= cap, "the cap holds");
    assert!(report.removed.len() >= 3);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn providers_orphan_selection_directories_follow_the_credentials_rule() {
    let directory = root("providers-orphans");
    let state = directory.join("state");
    let agents = state.join("providers/agents");
    let now = epoch_ms();
    let old = now - 8 * DAY_MS;
    let fresh = now - HOUR_MS;
    let known = "66666666-7777-8888-9999-aaaaaaaaaaaa";
    let known_dir = agents.join(format!("opencode-go-{known}"));
    let dedup_dir = agents.join(format!("opencode-go-{known}-watchdog-dedup"));
    let orphan = agents.join("opencode-go-unknown");
    let fresh_orphan = agents.join("opencode-go-fresh-orphan");
    for path in [&known_dir, &dedup_dir, &orphan, &fresh_orphan] {
        write_bytes(&path.join("config.yml"), 8);
    }
    set_mtime(&known_dir.join("config.yml"), old);
    set_mtime(&dedup_dir.join("config.yml"), old);
    set_mtime(&orphan.join("config.yml"), old);
    set_mtime(&fresh_orphan.join("config.yml"), fresh);
    write_text(
        &state.join("providers/credentials.json"),
        &credentials_with(known),
    );

    sweep_state_dir_with(&state, now, false, None, &ProviderRetention::default());
    assert!(
        known_dir.exists(),
        "a matching subscription is never removed"
    );
    assert!(
        dedup_dir.exists(),
        "a trailing -watchdog-dedup does not orphan a matching directory"
    );
    assert!(!orphan.exists(), "an old unmatched directory is removed");
    assert!(
        fresh_orphan.exists(),
        "a directory holding a file younger than 24 hours stays"
    );

    // The directory name is the sanitized id, so an id that needs sanitizing
    // still names its live selection directory.
    let sanitized = directory.join("sanitized");
    let sanitized_state = sanitized.join("state");
    let sanitized_id = "id+with/slash";
    let sanitized_dir = agent_directory(&sanitized_state, ProviderId::OpenCodeGo, sanitized_id);
    write_bytes(&sanitized_dir.join("config.yml"), 8);
    write_bytes(&sanitized_dir.join("agent.db"), 8);
    set_mtime(
        &sanitized_dir.join("config.yml"),
        now - PROVIDER_FLOOR_MS - HOUR_MS,
    );
    set_mtime(
        &sanitized_dir.join("agent.db"),
        now - PROVIDER_FLOOR_MS - HOUR_MS,
    );
    let sanitized_orphan = sanitized_state.join("providers/agents/opencode-go-unknown");
    write_bytes(&sanitized_orphan.join("config.yml"), 8);
    set_mtime(&sanitized_orphan.join("config.yml"), old);
    let sanitized_dedup = sanitized_state.join(format!(
        "{}-watchdog-dedup",
        sanitized_dir.file_name().unwrap().to_string_lossy()
    ));
    write_bytes(&sanitized_dedup.join("config.yml"), 8);
    set_mtime(&sanitized_dedup.join("config.yml"), old);
    write_text(
        &sanitized_state.join("providers/credentials.json"),
        &credentials_with(sanitized_id),
    );
    sweep_state_dir_with(
        &sanitized_state,
        now,
        false,
        None,
        &ProviderRetention::default(),
    );
    assert!(
        sanitized_dir.exists(),
        "a live subscription whose id needs sanitizing is never removed"
    );
    assert!(
        sanitized_dedup.exists(),
        "the dedup suffix strips before the sanitized id matches"
    );
    assert!(
        !sanitized_orphan.exists(),
        "an old unmatched directory is still removed"
    );

    // A missing credentials file removes none.
    let missing = directory.join("missing");
    let missing_orphan = missing.join("providers/agents/opencode-go-unknown/config.yml");
    write_bytes(&missing_orphan, 8);
    set_mtime(&missing_orphan, old);
    sweep_state_dir_with(&missing, now, false, None, &ProviderRetention::default());
    assert!(missing_orphan.exists(), "missing credentials remove none");

    // An unparseable credentials file removes none.
    let unparseable = directory.join("unparseable");
    let unparseable_orphan = unparseable.join("providers/agents/opencode-go-unknown/config.yml");
    write_bytes(&unparseable_orphan, 8);
    set_mtime(&unparseable_orphan, old);
    write_text(
        &unparseable.join("providers/credentials.json"),
        "not json\n",
    );
    sweep_state_dir_with(
        &unparseable,
        now,
        false,
        None,
        &ProviderRetention::default(),
    );
    assert!(
        unparseable_orphan.exists(),
        "unparseable credentials remove none"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn durable_provider_and_worker_state_survives_every_sweep() {
    let directory = root("durable-state");
    let repo = directory.join("repo");
    let state = repo.join("state");
    let id = "44444444-5555-6666-7777-888888888888";
    let selection = format!("providers/agents/opencode-go-{id}");
    let mut retained = Vec::new();
    let mut names = vec![
        format!("{selection}/agent.db"),
        format!("{selection}/agent.db-wal"),
        format!("{selection}/models.db"),
        format!("{selection}/models.db-wal"),
        format!("{selection}/skill-descriptions.db"),
        format!("{selection}/config.yml"),
        format!("{selection}/mcp.json"),
        format!("{selection}/devboard-mcp.ts"),
        "state/repository.json".to_string(),
        format!("journal/{}.jsonl.1000-1", "a".repeat(24)),
        "issues/1.json".to_string(),
        "flow/1.json".to_string(),
        "coach/state.json".to_string(),
        "goal-drafts/draft/status.json".to_string(),
        "watchdog/state.json".to_string(),
        "watchdog/latest.json".to_string(),
        "watchdog/control/0001.json".to_string(),
        "watchdog/workers/v1/worker.json".to_string(),
        "orchestrator/state.json".to_string(),
        "runs/run/report.json".to_string(),
    ];
    names.push("providers/selection.json".to_string());
    names.push("providers/credentials.backup.json".to_string());
    names.push("state/provider-credentials.json".to_string());
    for name in &names {
        let path = state.join(name);
        write_text(&path, "{}");
        set_mtime(&path, epoch_ms() - 30 * DAY_MS);
        retained.push(path);
    }
    let credentials = state.join("providers/credentials.json");
    write_text(&credentials, &credentials_with(id));
    set_mtime(&credentials, epoch_ms() - 30 * DAY_MS);
    retained.push(credentials);

    let covered = [CoveredStateDir {
        state_dir: state.clone(),
        source: CleanupSource::Canonical,
    }];
    let now = epoch_ms();
    run_cleanup(
        &repo,
        now,
        false,
        &[],
        Some(&covered),
        Some(&state.join("runs/run")),
    );
    for path in &retained {
        assert!(path.exists(), "{} was swept", path.display());
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_host_guard_its_owner_record_and_the_launcher_control_files_survive_every_sweep() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let directory = root("host-guard");
    let host = directory.join("host");
    let state = host.join(".devboard").join(".tmp");
    std::fs::create_dir_all(&state).unwrap();
    // The first start takes the host guard exactly as a dashboard does and
    // holds it for its whole lifetime.
    let admission = acquire_host_guard(
        &host,
        false,
        &GuardOwner {
            pid: std::process::id(),
            port: 8080,
            repo_dir: host.to_string_lossy().into_owned(),
            harness: host.join(".devboard").to_string_lossy().into_owned(),
            state_dir: state.to_string_lossy().into_owned(),
            started_at: own_started_at(),
        },
    )
    .expect("the first start reaches the guard");
    let GuardAdmission::Acquired(held) = admission else {
        panic!("the first start takes the guard");
    };
    let records = [
        state.join(GUARD_LOCK_FILE),
        state.join(GUARD_OWNER_FILE),
        state.join("version.json"),
        state.join("desktop").join("credentials.json"),
        state.join("desktop").join("published-bootstrap.json"),
    ];
    write_text(&records[2], "{\n  \"version\": \"1.0.0\"\n}\n");
    write_text(&records[3], "{\n  \"token\": \"fixture\"\n}\n");
    write_text(&records[4], "{\n  \"version\": \"1.0.0\"\n}\n");
    let ancient = epoch_ms() - 30 * DAY_MS;
    for path in &records {
        set_mtime(path, ancient);
    }
    // An ordinary record of the same age is the control: the sweep still
    // removes it, so retention is what keeps the five above, not a skipped
    // pass.
    let stale = state.join("stale.log");
    write_text(&stale, "old\n");
    set_mtime(&stale, ancient);

    let report = sweep_state_dir_with(
        &state,
        epoch_ms(),
        false,
        None,
        &ProviderRetention::default(),
    );
    for path in &records {
        assert!(
            !report
                .candidates
                .iter()
                .any(|candidate| &candidate.path == path),
            "{} is a cleanup candidate",
            path.display()
        );
        assert!(path.exists(), "{} was swept", path.display());
    }
    assert!(
        report
            .removed
            .iter()
            .any(|candidate| candidate.path == stale),
        "the control file of the same age shows the sweep still runs"
    );

    // The lock path still names the live inode, so a second start for this
    // host directory is admitted nowhere.
    let second = acquire_host_guard(&host, false, &GuardOwner::default())
        .expect("the second start reaches the guard");
    assert!(
        matches!(second, GuardAdmission::Refused(_)),
        "a second dashboard is admitted after the sweep"
    );
    drop(held);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cleanup_dry_run_names_no_host_control_record() {
    let directory = root("host-guard-cli");
    let host = directory.join("host");
    let state = host.join(".devboard").join(".tmp");
    std::fs::create_dir_all(&state).unwrap();
    let records = [
        state.join("dashboard-guard.lock"),
        state.join("dashboard-guard.json"),
        state.join("version.json"),
        state.join("desktop").join("credentials.json"),
    ];
    for path in &records {
        write_text(path, "{\n}\n");
        set_mtime(path, epoch_ms() - 30 * DAY_MS);
    }
    let stale = state.join("stale.log");
    write_text(&stale, "old\n");
    set_mtime(&stale, epoch_ms() - 30 * DAY_MS);

    let output = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--dry-run", "--root"])
        .arg(&host)
        .output()
        .expect("cleanup runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "cleanup --dry-run failed: {stderr}"
    );
    for path in &records {
        assert!(
            !stdout.contains(&path.to_string_lossy().into_owned()),
            "{} is a dry-run candidate: {stdout}",
            path.display()
        );
    }
    assert!(
        stdout.contains(&stale.to_string_lossy().into_owned()),
        "the dry run names the stale control file: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cleanup_cli_reclaims_an_oversized_redirected_release_suite() {
    let directory = root("cli-redirected-suite");
    let host = directory.join("host");
    let state = host.join(".devboard").join(".tmp");
    std::fs::create_dir_all(&state).unwrap();
    let build_root = directory.join("builds");
    let suite = build_root.join(devboard::resources::release_suite_build_name(&host));
    write_sparse(
        &suite.join("debug/deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        RELEASE_SUITE_TARGET_MAX_BYTES + 1,
    );
    write_text(
        &state.join("resources").join("settings.json"),
        &format!("{{\"buildDir\":\"{}\"}}", build_root.display()),
    );

    let dry = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--dry-run", "--only", "builds", "--root"])
        .arg(&host)
        .env_remove("STATE_DIR")
        .env_remove("DEVBOARD_BUILD_DIR")
        .output()
        .expect("cleanup runs");
    let stdout = String::from_utf8_lossy(&dry.stdout);
    let stderr = String::from_utf8_lossy(&dry.stderr);
    assert!(dry.status.success(), "cleanup --dry-run failed: {stderr}");
    assert!(
        stdout.contains(&suite.to_string_lossy().into_owned()),
        "the oversized redirected release suite is a candidate: {stdout}"
    );
    assert!(suite.exists(), "a dry run removes nothing");

    let real = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--once", "--only", "builds", "--root"])
        .arg(&host)
        .env_remove("STATE_DIR")
        .env_remove("DEVBOARD_BUILD_DIR")
        .output()
        .expect("cleanup runs");
    let stderr = String::from_utf8_lossy(&real.stderr);
    assert!(real.status.success(), "cleanup --once failed: {stderr}");
    assert!(
        !suite.exists(),
        "the oversized redirected release suite leaves"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cleanup_cli_reclaims_an_oversized_release_profile() {
    let directory = root("cli-release-profile");
    let host = directory.join("host");
    std::fs::create_dir_all(host.join(".devboard").join(".tmp")).unwrap();
    let release = host.join(".devboard").join("target").join("release");
    write_sparse(
        &release.join("deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        TARGET_RELEASE_MAX_BYTES + 1,
    );

    let dry = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--dry-run", "--only", "builds", "--root"])
        .arg(&host)
        .env_remove("STATE_DIR")
        .env_remove("DEVBOARD_BUILD_DIR")
        .output()
        .expect("cleanup runs");
    let stdout = String::from_utf8_lossy(&dry.stdout);
    let stderr = String::from_utf8_lossy(&dry.stderr);
    assert!(dry.status.success(), "cleanup --dry-run failed: {stderr}");
    assert!(
        stdout.contains(&release.to_string_lossy().into_owned()),
        "the oversized release profile is a candidate: {stdout}"
    );
    assert!(release.exists(), "a dry run removes nothing");

    let real = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--once", "--only", "builds", "--root"])
        .arg(&host)
        .env_remove("STATE_DIR")
        .env_remove("DEVBOARD_BUILD_DIR")
        .output()
        .expect("cleanup runs");
    let stderr = String::from_utf8_lossy(&real.stderr);
    assert!(real.status.success(), "cleanup --once failed: {stderr}");
    assert!(!release.exists(), "the oversized release profile leaves");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cleanup_cli_caps_a_live_checkout_redirected_build_directory() {
    let directory = root("cli-live-checkout-build-root");
    let host = directory.join("host");
    let state = host.join(".devboard").join(".tmp");
    std::fs::create_dir_all(&state).unwrap();
    let build_root = directory.join("builds");
    let target = build_root.join(devboard::resources::checkout_build_name(&host));
    write_sparse(
        &target.join("debug/deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        TARGET_DEBUG_MAX_BYTES + 1,
    );
    write_text(
        &state.join("resources").join("settings.json"),
        &format!("{{\"buildDir\":\"{}\"}}", build_root.display()),
    );

    let dry = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--dry-run", "--only", "builds", "--root"])
        .arg(&host)
        .env_remove("STATE_DIR")
        .env_remove("DEVBOARD_BUILD_DIR")
        .output()
        .expect("cleanup runs");
    let stdout = String::from_utf8_lossy(&dry.stdout);
    let stderr = String::from_utf8_lossy(&dry.stderr);
    assert!(dry.status.success(), "cleanup --dry-run failed: {stderr}");
    assert!(
        stdout.contains(&target.to_string_lossy().into_owned()),
        "the oversized live checkout directory is a cap candidate: {stdout}"
    );
    assert!(target.exists(), "a dry run removes nothing");

    let real = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["cleanup", "--once", "--only", "builds", "--root"])
        .arg(&host)
        .env_remove("STATE_DIR")
        .env_remove("DEVBOARD_BUILD_DIR")
        .output()
        .expect("cleanup runs");
    let stderr = String::from_utf8_lossy(&real.stderr);
    assert!(real.status.success(), "cleanup --once failed: {stderr}");
    assert!(
        !target.exists(),
        "the oversized live checkout directory leaves"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

// ---------------------------------------------------------------------------
// Worktree retention
// ---------------------------------------------------------------------------

#[test]
fn merged_clean_worktrees_are_removed_but_guarded_worktrees_stay() {
    let directory = root("worktree-guards");
    let repo = directory.join("repo");
    init_repo(&repo);

    let merged = add_worktree(&repo, "merged-clean", "merged-clean");
    let dirty = add_worktree(&repo, "dirty", "dirty-branch");
    write_text(&dirty.join("tracked.txt"), "dirty\n");
    let unmerged = add_worktree(&repo, "unmerged", "unmerged-branch");
    write_text(&unmerged.join("new.txt"), "new\n");
    git(&unmerged, &["add", "new.txt"]);
    git(&unmerged, &["commit", "-qm", "new"]);
    let detached = add_worktree(&repo, "detached", "detached-branch");
    git(&detached, &["checkout", "-q", "--detach", "HEAD"]);
    let busy = add_worktree(&repo, "busy", "busy-branch");
    let mut child = Command::new("sleep")
        .arg("60")
        .current_dir(&busy)
        .spawn()
        .expect("a live process");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let served = add_worktree(&repo, "served", "served-branch");
    let instances = vec![instance(&served)];
    let test_tmp = repo.join(".worktree/.test-tmp");
    std::fs::create_dir_all(&test_tmp).expect("a test tmp");
    let no_git = repo.join(".worktree/no-git");
    std::fs::create_dir_all(&no_git).expect("a plain directory");

    let report = run_worktree_cleanup(&repo, epoch_ms(), false, &instances);
    let _ = child.kill();
    let _ = child.wait();

    assert!(!merged.exists(), "a merged, clean worktree leaves");
    for path in [&dirty, &unmerged, &detached, &busy, &served] {
        assert!(path.exists(), "{} must stay", path.display());
    }
    assert!(test_tmp.exists());
    assert!(no_git.exists());
    assert!(report.removed.iter().any(|candidate| candidate.kind
        == WorktreeCandidateKind::Worktree
        && candidate.path == merged));
    assert!(git(&repo, &["branch", "--list", "merged-clean"])
        .trim()
        .is_empty());
    for branch in [
        "dirty-branch",
        "unmerged-branch",
        "detached-branch",
        "busy-branch",
        "served-branch",
    ] {
        assert!(
            !git(&repo, &["branch", "--list", branch]).trim().is_empty(),
            "{branch} must stay"
        );
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn unregistered_worktree_directories_follow_the_same_rule() {
    let directory = root("worktree-unregistered");
    let repo = directory.join("repo");
    init_repo(&repo);
    let unregistered = unregistered_worktree(&repo, "unregistered", "unregistered-branch");
    let dirty = unregistered_worktree(&repo, "unregistered-dirty", "unregistered-dirty-branch");
    write_text(&dirty.join("tracked.txt"), "dirty\n");
    let no_git = repo.join(".worktree/no-git");
    std::fs::create_dir_all(&no_git).expect("a plain directory");

    let report = run_worktree_cleanup(&repo, epoch_ms(), false, &[]);
    assert!(!unregistered.exists());
    assert!(dirty.exists());
    assert!(no_git.exists());
    assert!(report.pruned);
    assert!(git(&repo, &["branch", "--list", "unregistered-branch"])
        .trim()
        .is_empty());
    assert!(
        !git(&repo, &["branch", "--list", "unregistered-dirty-branch"])
            .trim()
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn idle_unmerged_branches_are_patched_before_they_are_deleted() {
    let directory = root("branch-patch");
    let repo = directory.join("repo");
    init_repo(&repo);
    git(&repo, &["checkout", "-q", "-b", "idle-feature"]);
    write_text(&repo.join("feature.txt"), "feature\n");
    git(&repo, &["add", "feature.txt"]);
    git_with_env(
        &repo,
        &["commit", "-qm", "feature"],
        &[
            ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
        ],
    );
    git(&repo, &["checkout", "-q", "main"]);

    let report = run_worktree_cleanup(&repo, epoch_ms(), false, &[]);
    let patch = repo.join(".devboard/.tmp/worktree-cleanup/branches/idle-feature.patch");
    assert!(patch.exists(), "the patch is written before the deletion");
    assert!(std::fs::read_to_string(&patch)
        .expect("the patch")
        .contains("feature.txt"));
    assert!(git(&repo, &["branch", "--list", "idle-feature"])
        .trim()
        .is_empty());
    assert!(report
        .removed
        .iter()
        .any(|candidate| candidate.branch.as_deref() == Some("idle-feature")));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_checked_out_branch_is_never_deleted() {
    let directory = root("branch-checked-out");
    let repo = directory.join("repo");
    init_repo(&repo);
    git(&repo, &["checkout", "-q", "-b", "held-feature"]);
    write_text(&repo.join("feature.txt"), "feature\n");
    git(&repo, &["add", "feature.txt"]);
    git_with_env(
        &repo,
        &["commit", "-qm", "feature"],
        &[
            ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
        ],
    );
    git(&repo, &["checkout", "-q", "main"]);
    let held = repo.join(".worktree/held");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            held.to_str().expect("a utf-8 path"),
            "held-feature",
        ],
    );
    write_text(&held.join("tracked.txt"), "dirty\n");

    run_worktree_cleanup(&repo, epoch_ms(), false, &[]);
    assert!(held.exists(), "a dirty worktree stays");
    assert!(!git(&repo, &["branch", "--list", "held-feature"])
        .trim()
        .is_empty());
    let patch = repo.join(".devboard/.tmp/worktree-cleanup/branches/held-feature.patch");
    assert!(
        !patch.exists(),
        "a checked-out branch is never patched away"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn aggressive_cleanup_patches_and_removes_an_idle_unmerged_worktree() {
    let directory = root("worktree-aggressive");
    let repo = directory.join("repo");
    init_repo(&repo);
    let path = repo.join(".worktrees").join("idle-agent");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            path.to_str().expect("a utf-8 path"),
            "-b",
            "idle-agent",
        ],
    );
    write_text(&path.join("feature.txt"), "feature\n");
    git(&path, &["add", "feature.txt"]);
    git_with_env(
        &path,
        &["commit", "-qm", "feature"],
        &[
            ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
        ],
    );
    set_mtime(&path, epoch_ms() - 2 * DAY_MS);

    let report = run_goal_cleanup(&repo, epoch_ms(), false, &[], true);

    assert!(!path.exists(), "the idle unmerged worktree leaves");
    assert!(
        report
            .worktrees
            .removed
            .iter()
            .any(|candidate| candidate.branch.as_deref() == Some("idle-agent")),
        "the pass reports the removed branch"
    );
    let patch = repo.join(".devboard/.tmp/worktree-cleanup/branches/idle-agent.patch");
    assert!(patch.exists(), "the attempt survives as a patch");
    assert!(std::fs::read_to_string(&patch)
        .expect("the patch")
        .contains("feature.txt"));
    assert!(git(&repo, &["branch", "--list", "idle-agent"])
        .trim()
        .is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_fresh_unmerged_worktree_survives_the_aggressive_pass() {
    let directory = root("worktree-aggressive-fresh");
    let repo = directory.join("repo");
    init_repo(&repo);
    let path = repo.join(".worktrees").join("fresh-agent");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            path.to_str().expect("a utf-8 path"),
            "-b",
            "fresh-agent",
        ],
    );
    write_text(&path.join("feature.txt"), "feature\n");
    git(&path, &["add", "feature.txt"]);
    git(&path, &["commit", "-qm", "feature"]);

    let report = run_goal_cleanup(&repo, epoch_ms(), false, &[], true);

    assert!(path.exists(), "a worktree touched today stays");
    assert!(report.worktrees.removed.is_empty());
    assert!(!git(&repo, &["branch", "--list", "fresh-agent"])
        .trim()
        .is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_aggressive_pass_leaves_a_just_created_worktree_and_its_build_output() {
    let directory = root("worktree-aggressive-new");
    let repo = directory.join("repo");
    init_repo(&repo);
    let path = add_worktree(&repo, "just-created", "just-created");
    let debug = path.join(".devboard").join("target").join("debug");
    write_bytes(
        &debug.join("deps").join("libfresh-cccccccccccccccc.rlib"),
        64,
    );

    let report = run_goal_cleanup(&repo, epoch_ms(), false, &[], true);

    assert!(path.exists(), "a worktree created this hour stays");
    assert!(debug.exists(), "its build output stays");
    assert!(report.worktrees.removed.is_empty());
    assert!(report.builds.removed.is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_default_pass_keeps_an_idle_unmerged_worktree() {
    let directory = root("worktree-default-unmerged");
    let repo = directory.join("repo");
    init_repo(&repo);
    let path = repo.join(".worktrees").join("idle-agent");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            path.to_str().expect("a utf-8 path"),
            "-b",
            "idle-agent",
        ],
    );
    write_text(&path.join("feature.txt"), "feature\n");
    git(&path, &["add", "feature.txt"]);
    git_with_env(
        &path,
        &["commit", "-qm", "feature"],
        &[
            ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
        ],
    );
    set_mtime(&path, epoch_ms() - 400 * DAY_MS);

    let report =
        run_worktree_cleanup_with(&repo, epoch_ms(), false, &[], WorktreeRetention::NORMAL);

    assert!(path.exists(), "the default pass keeps an unmerged worktree");
    assert!(report.removed.is_empty());
    assert!(!repo
        .join(".devboard/.tmp/worktree-cleanup/branches/idle-agent.patch")
        .exists());
    let _ = std::fs::remove_dir_all(&directory);
}

fn release_worktree(root: &Path, sha: &str, pid: u32, sequence: u32) -> PathBuf {
    let path = root
        .join(".worktree")
        .join(format!("release-{}-{pid}-{sequence}", &sha[..7]));
    git(
        root,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            path.to_str().expect("a utf-8 path"),
            sha,
        ],
    );
    path
}

fn exited_pid() -> u32 {
    let mut child = Command::new("true").spawn().expect("a short process");
    let pid = child.id();
    child.wait().expect("a short process");
    pid
}

#[test]
fn an_abandoned_release_worktree_is_reclaimed_once_its_owner_is_gone() {
    let directory = root("release-worktree-dead");
    let repo = directory.join("repo");
    init_repo(&repo);
    let sha = git(&repo, &["rev-parse", "HEAD"]).trim().to_string();
    let path = release_worktree(&repo, &sha, exited_pid(), 0);
    set_mtime(&path, epoch_ms() - 2 * HOUR_MS);

    let dry = run_worktree_cleanup(&repo, epoch_ms(), true, &[]);
    assert!(path.exists(), "a dry run changes nothing");
    assert!(dry
        .candidates
        .iter()
        .any(|candidate| candidate.path == path));

    let report = run_worktree_cleanup(&repo, epoch_ms(), false, &[]);
    assert!(!path.exists(), "a dead publish leaves no checkout behind");
    assert!(report
        .removed
        .iter()
        .any(|candidate| candidate.path == path));
    assert!(!git(&repo, &["worktree", "list", "--porcelain"])
        .contains(path.to_str().expect("a utf-8 path")));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_release_worktree_stays_while_fresh_or_while_its_owner_is_live() {
    let directory = root("release-worktree-kept");
    let repo = directory.join("repo");
    init_repo(&repo);
    let sha = git(&repo, &["rev-parse", "HEAD"]).trim().to_string();
    let fresh = release_worktree(&repo, &sha, exited_pid(), 0);
    let live = release_worktree(&repo, &sha, std::process::id(), 1);
    set_mtime(&live, epoch_ms() - 2 * HOUR_MS);

    let report = run_worktree_cleanup(&repo, epoch_ms(), false, &[]);

    assert!(fresh.exists(), "a just-cut release worktree stays");
    assert!(live.exists(), "a live publisher keeps its worktree");
    assert!(report.removed.is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn build_cleanup_reclaims_host_and_harness_output_under_dot_worktrees() {
    let directory = root("build-plural-worktrees");
    let repo = directory.join("repo");
    init_repo(&repo);
    let worktree = repo.join(".worktrees").join("agent");
    let host_debug = worktree.join("target").join("debug");
    let harness_debug = worktree.join(".devboard").join("target").join("debug");
    write_bytes(
        &host_debug
            .join("deps")
            .join("libhost-aaaaaaaaaaaaaaaa.rlib"),
        64,
    );
    write_bytes(
        &harness_debug
            .join("deps")
            .join("libharness-bbbbbbbbbbbbbbbb.rlib"),
        64,
    );
    write_text(&worktree.join(".git"), "gitdir: elsewhere\n");

    let report = run_build_cleanup_with(&repo, false, 0, &|_| false, &|| Vec::new());

    assert!(!host_debug.exists(), "the host build output leaves");
    assert!(!harness_debug.exists(), "the harness build output leaves");
    assert!(report
        .removed
        .iter()
        .any(|candidate| candidate.path == host_debug));
    assert!(report
        .removed
        .iter()
        .any(|candidate| candidate.path == harness_debug));
    let _ = std::fs::remove_dir_all(&directory);
}

// ---------------------------------------------------------------------------
// Build retention
// ---------------------------------------------------------------------------

#[test]
fn target_duplicates_keep_only_the_newest_and_the_cap_removes_the_rest() {
    let directory = root("target-dedup");
    let repo = directory.join("repo");
    let deps = repo.join(".devboard/target/debug/deps");
    std::fs::create_dir_all(&deps).expect("a deps directory");
    let now = epoch_ms();
    let old = deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib");
    let new = deps.join("libfoo-bbbbbbbbbbbbbbbb.rlib");
    let single = deps.join("libbar-cccccccccccccccc.rlib");
    for path in [&old, &new, &single] {
        write_bytes(path, 100);
    }
    set_mtime(&old, now - 2 * HOUR_MS);
    set_mtime(&new, now - HOUR_MS);
    set_mtime(&single, now - HOUR_MS);
    let binary = repo.join(".devboard/target/debug/devboard");
    write_bytes(&binary, 50);

    let report = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(!old.exists(), "the superseded duplicate leaves");
    assert!(new.exists(), "the newest duplicate survives");
    assert!(single.exists(), "a single artifact survives");
    assert!(binary.exists(), "the binary outside deps survives");
    assert!(report
        .removed
        .iter()
        .any(|candidate| candidate.kind == BuildCandidateKind::Duplicate && candidate.path == old));

    let capped = root("target-cap");
    let capped_repo = capped.join("repo");
    let debug = capped_repo.join(".devboard/target/debug");
    let capped_deps = debug.join("deps");
    std::fs::create_dir_all(&capped_deps).expect("a deps directory");
    write_bytes(&capped_deps.join("libx-dddddddddddddddd.rlib"), 100);
    write_bytes(&debug.join("devboard"), 100);
    let capped_report = run_build_cleanup_with(&capped_repo, false, 10, &|_| false, &|| Vec::new());
    assert!(!debug.exists(), "the cap removes the whole directory");
    assert!(capped_report.cap_removed);
    assert!(capped_report
        .candidates
        .iter()
        .any(|candidate| candidate.kind == BuildCandidateKind::TargetDebug));

    let busy = root("target-busy");
    let busy_repo = busy.join("repo");
    let busy_deps = busy_repo.join(".devboard/target/debug/deps");
    std::fs::create_dir_all(&busy_deps).expect("a deps directory");
    let busy_old = busy_deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib");
    let busy_new = busy_deps.join("libfoo-bbbbbbbbbbbbbbbb.rlib");
    write_bytes(&busy_old, 100);
    write_bytes(&busy_new, 100);
    let busy_report = run_build_cleanup_with(&busy_repo, false, 0, &|_| true, &|| Vec::new());
    assert!(busy_old.exists() && busy_new.exists());
    assert!(busy_report.skipped.is_some());
    assert!(busy_report.removed.is_empty());
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&capped);
    let _ = std::fs::remove_dir_all(&busy);
}

#[test]
fn a_worktree_build_directory_leaves_when_nothing_works_in_it() {
    let directory = root("worktree-target");
    let repo = directory.join("repo");
    init_repo(&repo);
    let abandoned = add_worktree(&repo, "abandoned", "abandoned-branch");
    let taken = add_worktree(&repo, "taken", "taken-branch");
    let abandoned_debug = abandoned.join(".devboard/target/debug");
    let abandoned_deps = abandoned_debug.join("deps");
    std::fs::create_dir_all(&abandoned_deps).expect("a deps directory");
    write_bytes(&abandoned_deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib"), 100);
    write_bytes(&abandoned_debug.join("devboard"), 50);
    let taken_debug = taken.join(".devboard/target/debug");
    let taken_artifact = taken_debug.join("deps/libfoo-bbbbbbbbbbbbbbbb.rlib");
    write_bytes(&taken_artifact, 100);
    let canonical_deps = repo.join(".devboard/target/debug/deps");
    std::fs::create_dir_all(&canonical_deps).expect("a deps directory");
    let canonical_artifact = canonical_deps.join("libbar-cccccccccccccccc.rlib");
    write_bytes(&canonical_artifact, 100);

    let busy = taken.clone();
    let dry = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| vec![busy.clone()]);
    assert!(
        abandoned_debug.exists() && taken_debug.exists(),
        "a dry run removes nothing"
    );
    assert!(
        dry.candidates.iter().any(|candidate| candidate.kind
            == BuildCandidateKind::WorktreeTargetDebug
            && candidate.path == abandoned_debug),
        "{:?}",
        dry.candidates
    );
    assert!(
        !dry.candidates
            .iter()
            .any(|candidate| candidate.path == taken_debug),
        "a worktree a live process works in keeps its build output"
    );

    let busy = taken.clone();
    let real = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| vec![busy.clone()]);
    assert!(
        !abandoned_debug.exists(),
        "the abandoned worktree's build output leaves"
    );
    assert!(abandoned.exists(), "the worktree itself stays");
    assert!(
        taken_artifact.exists(),
        "the worktree a live process works in keeps its artifact"
    );
    assert!(
        canonical_artifact.exists(),
        "the canonical checkout keeps its artifact"
    );
    assert!(
        real.removed.iter().any(|candidate| candidate.kind
            == BuildCandidateKind::WorktreeTargetDebug
            && candidate.path == abandoned_debug),
        "{:?}",
        real.removed
    );
    assert!(
        real.bytes_after < real.bytes_before,
        "the report accounts for the reclaimed bytes"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_build_elsewhere_never_holds_the_canonical_retention_back() {
    let directory = root("scoped-build-gate");
    let repo = directory.join("repo");
    init_repo(&repo);
    let worktree = add_worktree(&repo, "building", "building-branch");
    let deps = repo.join(".devboard/target/debug/deps");
    std::fs::create_dir_all(&deps).expect("a deps directory");
    let old = deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib");
    let new = deps.join("libfoo-bbbbbbbbbbbbbbbb.rlib");
    write_bytes(&old, 100);
    write_bytes(&new, 100);
    let now = epoch_ms();
    set_mtime(&old, now - 2 * HOUR_MS);
    set_mtime(&new, now - HOUR_MS);

    // The only build on the host runs inside the worktree, so the canonical
    // checkout's own pass still runs its dedup step.
    let building = worktree.clone();
    let elsewhere = run_build_cleanup_with(
        &repo,
        false,
        u64::MAX,
        &|checkout| checkout != repo.as_path(),
        &|| vec![building.clone()],
    );
    assert!(elsewhere.skipped.is_none(), "{:?}", elsewhere.skipped);
    assert!(!old.exists(), "the canonical duplicate leaves");
    assert!(new.exists());

    // The same rule keeps the directory when the build is its own.
    let busy_old = deps.join("libbar-dddddddddddddddd.rlib");
    let busy_new = deps.join("libbar-eeeeeeeeeeeeeeee.rlib");
    write_bytes(&busy_old, 100);
    write_bytes(&busy_new, 100);
    let local = run_build_cleanup_with(&repo, false, u64::MAX, &|_| true, &|| Vec::new());
    assert!(local.skipped.is_some());
    assert!(busy_old.exists() && busy_new.exists());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_held_build_lock_keeps_the_canonical_tree() {
    let directory = root("target-lock");
    let repo = directory.join("repo");
    let debug = repo.join(".devboard/target/debug");
    let deps = debug.join("deps");
    std::fs::create_dir_all(&deps).expect("a deps directory");
    let now = epoch_ms();
    let old = deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib");
    let new = deps.join("libfoo-bbbbbbbbbbbbbbbb.rlib");
    write_bytes(&old, 100);
    write_bytes(&new, 100);
    set_mtime(&old, now - 2 * HOUR_MS);
    set_mtime(&new, now - HOUR_MS);

    // Cargo holds this lock for a whole build and creates each unit's
    // fingerprint directory once, so a pass that unlinked a file under it would
    // fail the build instead of freeing space.
    let held = TargetLock::acquire(&debug)
        .expect("the lock file")
        .expect("the lock");

    let dry = run_build_cleanup_with(&repo, true, 0, &|_| false, &|| Vec::new());
    assert_eq!(
        dry.skipped.as_deref(),
        Some("a cargo build holds the target directory lock")
    );
    assert!(dry.candidates.is_empty(), "{:?}", dry.candidates);
    assert!(old.exists() && new.exists(), "a dry run removes nothing");

    let busy = run_build_cleanup_with(&repo, false, 0, &|_| false, &|| Vec::new());
    assert!(busy.removed.is_empty(), "{:?}", busy.removed);
    assert!(!busy.cap_removed);
    assert!(
        old.exists() && new.exists(),
        "a held lock keeps every artifact"
    );

    drop(held);

    // A child process that another test spawns while this lock is open
    // inherits its open file description until the child's `exec` closes it, so
    // the first sample after the drop can still see the lock held — exactly the
    // skip a live build's lock produces. Retry briefly, as the next cleanup
    // cycle would.
    let mut after = run_build_cleanup_with(&repo, false, 0, &|_| false, &|| Vec::new());
    for _ in 0..50 {
        if after.skipped.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        after = run_build_cleanup_with(&repo, false, 0, &|_| false, &|| Vec::new());
    }
    assert!(after.skipped.is_none(), "{:?}", after.skipped);
    assert!(!old.exists(), "the duplicate leaves once the lock is free");
    assert!(
        after.cap_removed,
        "the cap removes the tree once the lock is free"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_held_worktree_build_lock_keeps_its_build_output() {
    let directory = root("worktree-target-lock");
    let repo = directory.join("repo");
    init_repo(&repo);
    let worktree = add_worktree(&repo, "building-too", "building-too-branch");
    let debug = worktree.join(".devboard/target/debug");
    let deps = debug.join("deps");
    std::fs::create_dir_all(&deps).expect("a deps directory");
    write_bytes(&deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib"), 100);
    let held = TargetLock::acquire(&debug)
        .expect("the lock file")
        .expect("the lock");

    let busy = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(debug.exists(), "a build in the worktree keeps its output");
    assert!(
        !busy
            .candidates
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::WorktreeTargetDebug),
        "{:?}",
        busy.candidates
    );
    assert!(busy.removed.is_empty());

    drop(held);

    // Same inherited-description window as the canonical lock: retry briefly
    // before requiring the reclaim.
    let mut after = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    for _ in 0..50 {
        if debug.exists() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            after = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
        } else {
            break;
        }
    }
    assert!(
        !debug.exists(),
        "the abandoned worktree's output leaves once the lock is free"
    );
    assert!(after
        .removed
        .iter()
        .any(|candidate| candidate.kind == BuildCandidateKind::WorktreeTargetDebug));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_oversized_release_suite_target_leaves_and_a_bounded_one_stays() {
    let directory = root("release-suite-target");
    let repo = directory.join("repo");
    let target = repo.join(".devboard/target/release-suite");
    write_sparse(
        &target.join("debug/deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        RELEASE_SUITE_TARGET_MAX_BYTES + 1,
    );

    let dry = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| Vec::new());
    assert!(target.exists(), "a dry run removes nothing");
    assert!(
        dry.candidates.iter().any(|candidate| candidate.kind
            == BuildCandidateKind::ReleaseSuiteTarget
            && candidate.path == target),
        "{:?}",
        dry.candidates
    );
    assert!(
        dry.bytes_before > RELEASE_SUITE_TARGET_MAX_BYTES,
        "the release suite target's bytes are counted: {}",
        dry.bytes_before
    );
    assert_eq!(dry.bytes_after, 0, "the oversized target would leave");

    let real = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(!target.exists(), "the oversized target leaves");
    assert!(real.removed.iter().any(|candidate| candidate.kind
        == BuildCandidateKind::ReleaseSuiteTarget
        && candidate.path == target));

    let bounded = root("release-suite-bounded");
    let bounded_repo = bounded.join("repo");
    let bounded_target = bounded_repo.join(".devboard/target/release-suite");
    write_bytes(&bounded_target.join("debug/devboard"), 128);
    let kept = run_build_cleanup_with(&bounded_repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(bounded_target.exists(), "a target under the cap stays");
    assert!(!kept
        .candidates
        .iter()
        .any(|candidate| candidate.kind == BuildCandidateKind::ReleaseSuiteTarget));
    assert!(kept.bytes_before >= 128);
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&bounded);
}

#[test]
fn a_held_release_suite_lock_keeps_its_target() {
    let directory = root("release-suite-lock");
    let repo = directory.join("repo");
    let target = repo.join(".devboard/target/release-suite");
    let profile = target.join("debug");
    write_sparse(
        &profile.join("deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        RELEASE_SUITE_TARGET_MAX_BYTES + 1,
    );
    let held = TargetLock::acquire(&profile)
        .expect("the lock file")
        .expect("the lock");

    let busy = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(target.exists(), "a running suite keeps its target");
    assert!(
        !busy
            .candidates
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::ReleaseSuiteTarget),
        "{:?}",
        busy.candidates
    );
    assert!(busy.removed.is_empty());

    drop(held);

    let mut after = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    for _ in 0..50 {
        if target.exists() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            after = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
        } else {
            break;
        }
    }
    assert!(!target.exists(), "the target leaves once the lock is free");
    assert!(after
        .removed
        .iter()
        .any(|candidate| candidate.kind == BuildCandidateKind::ReleaseSuiteTarget));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_oversized_redirected_release_suite_target_leaves() {
    let directory = root("redirected-release-suite");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).expect("the checkout");
    let build_root = directory.join("builds");
    let suite = build_root.join(devboard::resources::release_suite_build_name(&repo));
    let profile = suite.join("debug");
    write_sparse(
        &profile.join("deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        RELEASE_SUITE_TARGET_MAX_BYTES + 1,
    );

    let dry = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        true,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(suite.exists(), "a dry run removes nothing");
    assert!(
        dry.candidates.iter().any(|candidate| candidate.kind
            == BuildCandidateKind::ReleaseSuiteTarget
            && candidate.path == suite),
        "{:?}",
        dry.candidates
    );
    assert!(
        !dry.candidates
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::RetiredCheckout),
        "the release suite is not a retired checkout: {:?}",
        dry.candidates
    );
    assert!(
        dry.bytes_before > RELEASE_SUITE_TARGET_MAX_BYTES,
        "the redirected target's bytes are counted: {}",
        dry.bytes_before
    );
    assert_eq!(dry.bytes_after, 0, "the oversized target would leave");

    let held = TargetLock::acquire(&profile)
        .expect("the lock file")
        .expect("the lock");
    let busy = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(suite.exists(), "a running suite keeps its target");
    assert!(
        !busy
            .candidates
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::ReleaseSuiteTarget),
        "{:?}",
        busy.candidates
    );
    drop(held);

    let mut real = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    for _ in 0..50 {
        if suite.exists() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            real = run_build_cleanup_with_build_root(
                &repo,
                Some(&build_root),
                false,
                u64::MAX,
                &|_| false,
                &|| Vec::new(),
                0,
            );
        } else {
            break;
        }
    }
    assert!(!suite.exists(), "the target leaves once the lock is free");
    assert!(real.removed.iter().any(|candidate| candidate.kind
        == BuildCandidateKind::ReleaseSuiteTarget
        && candidate.path == suite));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_worktree_release_suite_target_leaves_when_nothing_works_in_it() {
    let directory = root("worktree-release-suite");
    let repo = directory.join("repo");
    init_repo(&repo);
    let abandoned = add_worktree(&repo, "abandoned-suite", "abandoned-suite-branch");
    let taken = add_worktree(&repo, "taken-suite", "taken-suite-branch");
    let abandoned_target = abandoned.join(".devboard/target/release-suite");
    write_bytes(&abandoned_target.join("debug/devboard"), 96);
    let taken_target = taken.join(".devboard/target/release-suite");
    write_bytes(&taken_target.join("debug/devboard"), 96);

    let busy = taken.clone();
    let dry = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| vec![busy.clone()]);
    assert!(abandoned_target.exists() && taken_target.exists());
    assert!(
        dry.candidates.iter().any(|candidate| candidate.kind
            == BuildCandidateKind::ReleaseSuiteTarget
            && candidate.path == abandoned_target),
        "{:?}",
        dry.candidates
    );
    assert!(!dry
        .candidates
        .iter()
        .any(|candidate| candidate.path == taken_target));

    let busy = taken.clone();
    let real = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| vec![busy.clone()]);
    assert!(
        !abandoned_target.exists(),
        "the idle worktree's release suite target leaves"
    );
    assert!(real.removed.iter().any(|candidate| candidate.kind
        == BuildCandidateKind::ReleaseSuiteTarget
        && candidate.path == abandoned_target));
    assert!(
        taken_target.exists(),
        "the worktree a live process works in keeps its target"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_dry_run_predicts_the_real_state_worktree_and_build_candidates() {
    let directory = root("dry-predict");
    let repo = directory.join("repo");
    init_repo(&repo);
    let state = repo.join(".devboard/.tmp");
    std::fs::create_dir_all(&state).expect("a state directory");
    let now = epoch_ms();
    let old_state = state.join("old.log");
    write_text(&old_state, "old");
    set_mtime(&old_state, now - 8 * DAY_MS);
    let worktree = add_worktree(&repo, "merged", "merged-branch");
    let deps = repo.join(".devboard/target/debug/deps");
    std::fs::create_dir_all(&deps).expect("a deps directory");
    let old_artifact = deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib");
    let new_artifact = deps.join("libfoo-bbbbbbbbbbbbbbbb.rlib");
    write_bytes(&old_artifact, 100);
    write_bytes(&new_artifact, 100);
    set_mtime(&old_artifact, now - 2 * HOUR_MS);
    set_mtime(&new_artifact, now - HOUR_MS);

    let dry = run_cleanup_with(&repo, now, true, &[], None, None, &|_| false);
    let mut dry_paths: std::collections::BTreeSet<PathBuf> = dry
        .roots
        .iter()
        .flat_map(|entry| paths_of(entry.candidates.iter()))
        .collect();
    dry_paths.extend(
        dry.worktrees
            .candidates
            .iter()
            .map(|candidate| candidate.path.clone()),
    );
    dry_paths.extend(
        dry.builds
            .candidates
            .iter()
            .map(|candidate| candidate.path.clone()),
    );
    assert!(old_state.exists() && worktree.exists() && old_artifact.exists());

    let real = run_cleanup_with(&repo, now, false, &[], None, None, &|_| false);
    let mut real_paths: std::collections::BTreeSet<PathBuf> = real
        .roots
        .iter()
        .flat_map(|entry| paths_of(entry.removed.iter()))
        .collect();
    real_paths.extend(
        real.worktrees
            .removed
            .iter()
            .map(|candidate| candidate.path.clone()),
    );
    real_paths.extend(
        real.builds
            .removed
            .iter()
            .map(|candidate| candidate.path.clone()),
    );
    assert_eq!(dry_paths, real_paths, "the dry run predicts the real pass");
    assert!(!old_state.exists(), "the old state file is swept");
    assert!(!worktree.exists(), "the merged worktree is removed");
    assert!(!old_artifact.exists(), "the duplicate artifact is removed");
    assert!(new_artifact.exists());
    let _ = std::fs::remove_dir_all(&directory);
}

// ---------------------------------------------------------------------------
// Test scratch and transient scopes
// ---------------------------------------------------------------------------

use devboard::workers::scopes::{
    evaluate_scope, run_scope_cleanup, run_scratch_cleanup_with, ScopeContext, ScopeFacts,
    ScopeProcess,
};

fn empty_context(root: &Path, now: i64) -> ScopeContext {
    let mut registered = std::collections::HashSet::new();
    registered.insert(root.to_path_buf());
    ScopeContext {
        root: root.to_path_buf(),
        registered_worktrees: registered,
        dashboard_pids: std::collections::HashSet::new(),
        now_ms: now,
    }
}

fn process(exe: &str, cwd: Option<PathBuf>, argv: &[&str]) -> ScopeProcess {
    ScopeProcess {
        pid: 4242,
        executable: exe.to_string(),
        cwd,
        argv: argv.iter().map(|argument| argument.to_string()).collect(),
        age_ms: Some(4 * DAY_MS),
    }
}

fn active_scope(processes: Vec<ScopeProcess>) -> ScopeFacts {
    ScopeFacts {
        unit: "run-p4242-i1.scope".to_string(),
        active: true,
        failed: false,
        processes,
    }
}

#[test]
fn a_stale_test_tree_leaves_and_a_tree_with_a_live_process_stays() {
    let directory = root("scratch");
    let scratch = directory.join(".devboard/.test-tmp");
    let stale = scratch.join("stale-run");
    let busy = scratch.join("busy-run");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::create_dir_all(&busy).unwrap();
    let artifact = stale.join("artifact");
    std::fs::write(&artifact, b"x").unwrap();
    let now = epoch_ms();
    set_mtime(&artifact, now - 2 * DAY_MS);
    set_mtime(&stale, now - 2 * DAY_MS);
    let live = vec![std::fs::canonicalize(&busy).unwrap()];
    let live_dirs = || live.clone();

    let dry = run_scratch_cleanup_with(&directory, now, true, &live_dirs, true);
    assert!(
        dry.candidates
            .iter()
            .any(|candidate| candidate.path == stale),
        "a dry run names the stale tree: {:?}",
        dry.candidates
    );
    assert!(
        dry.candidates
            .iter()
            .all(|candidate| !candidate.path.starts_with(&busy)),
        "a live process keeps its tree: {:?}",
        dry.candidates
    );
    assert!(stale.exists(), "a dry run removes nothing");

    let real = run_scratch_cleanup_with(&directory, now, false, &live_dirs, true);
    assert!(
        real.removed.iter().any(|candidate| candidate.path == stale),
        "the real pass removes the dry run's candidate: {:?}",
        real.removed
    );
    let dry_paths: std::collections::BTreeSet<PathBuf> =
        dry.candidates.iter().map(|c| c.path.clone()).collect();
    let real_paths: std::collections::BTreeSet<PathBuf> =
        real.removed.iter().map(|c| c.path.clone()).collect();
    assert_eq!(dry_paths, real_paths, "the dry run predicts the real pass");
    assert!(
        !stale.exists(),
        "an old tree with no live process is removed"
    );
    assert!(busy.exists(), "a live process keeps its tree");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_scope_with_no_record_state_or_registered_worktree_is_stopped() {
    let directory = root("scope-dead");
    let now = epoch_ms();
    let facts = active_scope(vec![process("devboard", None, &["devboard", "serve"])]);
    let candidate = evaluate_scope(&facts, &empty_context(&directory, now))
        .expect("a scope nothing owns is a candidate");
    assert_eq!(candidate.unit, "run-p4242-i1.scope");
    assert_eq!(candidate.pids, vec![4242]);

    let mut failed = active_scope(vec![]);
    failed.active = false;
    failed.failed = true;
    assert!(evaluate_scope(&failed, &empty_context(&directory, now)).is_some());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_scope_holding_a_build_or_agent_child_is_kept() {
    let directory = root("scope-tools");
    let now = epoch_ms();
    for exe in ["cargo", "rustc", "ld", "clippy-driver", "omp"] {
        let facts = active_scope(vec![process(exe, None, &[exe, "test"])]);
        assert!(
            evaluate_scope(&facts, &empty_context(&directory, now)).is_none(),
            "a live {exe} keeps its scope"
        );
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_scope_serving_a_registered_worktree_or_a_live_record_is_kept() {
    let directory = root("scope-live");
    let now = epoch_ms();
    let worktree = directory.join(".worktree/live");
    std::fs::create_dir_all(worktree.join(".devboard")).unwrap();
    let state = directory.join(".devboard/.tmp");
    std::fs::create_dir_all(state.join("issues/workers/1.0.0")).unwrap();
    let pid = std::process::id();
    std::fs::write(
        state.join("issues/workers/1.0.0/worker.json"),
        format!("{{\"pid\":{pid},\"lifecycle\":\"running\"}}"),
    )
    .unwrap();

    let mut context = empty_context(&directory, now);
    context
        .registered_worktrees
        .insert(std::fs::canonicalize(&worktree).unwrap());
    let facts = active_scope(vec![process(
        "devboard",
        Some(std::fs::canonicalize(worktree.join(".devboard")).unwrap()),
        &["devboard", "serve"],
    )]);
    assert!(
        evaluate_scope(&facts, &context).is_none(),
        "a registered worktree keeps its scope"
    );

    let mut process = process(
        "devboard",
        None,
        &[
            "devboard",
            "worker",
            "issues",
            "--repo",
            directory.to_str().unwrap(),
            "--state-dir",
            state.to_str().unwrap(),
        ],
    );
    process.pid = pid;
    let facts = active_scope(vec![process]);
    let mut context = empty_context(&directory, now);
    context.dashboard_pids.insert(9999);
    assert!(
        evaluate_scope(&facts, &context).is_none(),
        "a live worker record keeps its scope"
    );
    std::fs::write(
        state.join("issues/workers/1.0.0/worker.json"),
        "{\"pid\":4242,\"lifecycle\":\"stopped\"}",
    )
    .unwrap();
    context.dashboard_pids.clear();
    assert!(
        evaluate_scope(&facts, &context).is_none(),
        "a terminal record still keeps a scope whose state directory and worktree are live"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_scope_holding_a_process_in_fresh_scratch_is_kept() {
    let directory = root("scope-fresh");
    let now = epoch_ms();
    let fresh = directory.join(".devboard/.test-tmp/fresh-run/repo");
    std::fs::create_dir_all(&fresh).unwrap();
    let facts = active_scope(vec![process(
        "devboard",
        Some(std::fs::canonicalize(&fresh).unwrap()),
        &["devboard", "serve"],
    )]);
    assert!(
        evaluate_scope(&facts, &empty_context(&directory, now)).is_none(),
        "a running test keeps its scope"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_dry_run_names_the_dead_scope_and_a_real_pass_stops_it() {
    let directory = root("scope-run");
    let now = epoch_ms();
    let facts = active_scope(vec![process("devboard", None, &["devboard", "serve"])]);
    let dry = run_scope_cleanup(&directory, now, true, &[], &[facts.clone()], &|_| Ok(()));
    assert_eq!(dry.candidates.len(), 1);
    assert!(dry.stopped.is_empty());
    let stopped = std::sync::Mutex::new(Vec::new());
    let record = |unit: &str| {
        stopped.lock().unwrap().push(unit.to_string());
        Ok(())
    };
    let real = run_scope_cleanup(&directory, now, false, &[], &[facts], &record);
    assert_eq!(real.stopped.len(), 1);
    assert_eq!(stopped.lock().unwrap().as_slice(), ["run-p4242-i1.scope"]);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_selected_section_never_reaches_the_others() {
    let directory = root("sections");
    let repo = directory.join("repo");
    let state = directory.join(".devboard/.tmp");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let old_state = state.join("old.log");
    std::fs::write(&old_state, b"x").unwrap();
    let now = epoch_ms();
    set_mtime(&old_state, now - 30 * DAY_MS);
    let scratch = directory.join(".devboard/.test-tmp/stale-run");
    std::fs::create_dir_all(&scratch).unwrap();
    let scratch_file = scratch.join("artifact");
    std::fs::write(&scratch_file, b"x").unwrap();
    set_mtime(&scratch_file, now - 2 * DAY_MS);
    set_mtime(&scratch, now - 2 * DAY_MS);

    let sections = CleanupSections::parse_list("scratch").expect("a section list");
    let report =
        run_cleanup_with_sections(&directory, now, false, &[], None, None, sections, &|_| {
            false
        });
    assert!(report.roots.is_empty(), "state is not selected");
    assert!(report.worktrees.removed.is_empty());
    assert!(report.builds.removed.is_empty());
    assert!(!scratch.exists(), "the selected section's tree leaves");
    assert!(old_state.exists(), "an unselected state file stays");

    assert!(CleanupSections::parse_list("state,scratch").is_some());
    assert!(CleanupSections::parse_list("nonsense").is_none());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_deploy_worktree_is_never_a_cleanup_candidate() {
    let directory = root("deploy-worktree");
    let repo = directory.join("repo");
    init_repo(&repo);
    let deploy = repo.join(".worktree").join("deploy-main");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            deploy.to_str().expect("a utf-8 path"),
            "HEAD",
        ],
    );

    let dry = run_worktree_cleanup(&repo, epoch_ms(), true, &[]);
    assert!(
        dry.candidates
            .iter()
            .all(|candidate| !candidate.path.to_string_lossy().contains("deploy-main")),
        "{:?}",
        dry.candidates
    );
    let real = run_worktree_cleanup(&repo, epoch_ms(), false, &[]);
    assert!(
        real.removed
            .iter()
            .all(|candidate| !candidate.path.to_string_lossy().contains("deploy-main")),
        "{:?}",
        real.removed
    );
    assert!(deploy.exists(), "the deploy worktree stays");
    assert!(deploy.join(".git").exists());

    // A live run's worktree is skipped by build-output reclamation.
    let target = deploy.join("target").join("debug");
    write_text(&target.join("artifact.bin"), "bytes\n");
    let held = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| vec![deploy.clone()]);
    assert!(
        held.candidates
            .iter()
            .all(|candidate| !candidate.path.starts_with(&target)),
        "{:?}",
        held.candidates
    );

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_retired_checkout_build_directory_leaves_and_a_live_one_stays() {
    let directory = root("retired-build-root");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).expect("the checkout");
    let build_root = directory.join("builds");
    let live = build_root.join("repo");
    let retired = build_root.join("abandoned");
    let suite = build_root.join(devboard::resources::release_suite_build_name(&repo));
    write_bytes(&live.join("debug/devboard"), 40);
    write_bytes(&retired.join("debug/devboard"), 120);
    write_bytes(&retired.join("debug/deps/libfoo-aaaaaaaaaaaaaaaa.rlib"), 80);
    write_bytes(&suite.join("debug/deps/libbar-bbbbbbbbbbbbbbbb.rlib"), 60);

    // A dry run reports what the real pass would remove and removes nothing.
    let dry = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        true,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(retired.exists());
    assert!(
        dry.candidates.iter().any(|candidate| candidate.kind
            == BuildCandidateKind::RetiredCheckout
            && candidate.path == retired),
        "the retired directory is a candidate: {:?}",
        dry.candidates
    );
    assert!(
        dry.candidates
            .iter()
            .all(|candidate| candidate.path != suite),
        "the release suite's cache stays: {:?}",
        dry.candidates
    );
    assert!(
        dry.bytes_before >= 300,
        "every byte is counted: {}",
        dry.bytes_before
    );
    assert_eq!(dry.bytes_after, dry.bytes_before);

    let report = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(!retired.exists(), "the retired checkout's build leaves");
    assert!(live.exists(), "the served checkout's build stays");
    assert!(
        suite.exists(),
        "the release suite's cache survives the pass"
    );
    assert!(report
        .removed
        .iter()
        .any(|candidate| candidate.path == retired));
    assert!(
        report.bytes_after < report.bytes_before,
        "the retired tree's bytes leave the report"
    );

    // A build root inside the checkout is the project directory, never swept.
    let inside = repo.join("builds");
    write_bytes(&inside.join("orphan/debug/devboard"), 10);
    let guarded = run_build_cleanup_with_build_root(
        &repo,
        Some(&inside),
        false,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(
        inside.join("orphan").exists(),
        "the project directory stays"
    );
    assert!(guarded.removed.is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_live_checkout_redirected_build_directory_is_deduped_and_capped() {
    let directory = root("live-checkout-build-root");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).expect("the checkout");
    let build_root = directory.join("builds");
    let target = build_root.join(devboard::resources::checkout_build_name(&repo));
    let deps = target.join("debug/deps");
    let old = deps.join("libfoo-aaaaaaaaaaaaaaaa.rlib");
    let new = deps.join("libfoo-bbbbbbbbbbbbbbbb.rlib");
    write_bytes(&old, 40);
    write_bytes(&new, 40);
    let now = epoch_ms();
    set_mtime(&old, now - DAY_MS);
    set_mtime(&new, now);

    let dry = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        true,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(old.exists() && new.exists(), "a dry run removes nothing");
    assert!(
        dry.candidates
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::Duplicate
                && candidate.path == old
                && candidate.bytes == 40),
        "the superseded artifact is a candidate: {:?}",
        dry.candidates
    );
    assert!(
        !dry.candidates
            .iter()
            .any(|candidate| candidate.path == target),
        "the live directory is under the cap: {:?}",
        dry.candidates
    );
    assert_eq!(dry.bytes_after, dry.bytes_before - 40);

    let real = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        u64::MAX,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(!old.exists(), "the superseded artifact leaves");
    assert!(new.exists(), "the newest artifact stays");
    assert!(
        real.removed
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::Duplicate
                && candidate.path == old),
        "{:?}",
        real.removed
    );

    write_sparse(
        &deps.join("libbar-cccccccccccccccc.rlib"),
        TARGET_DEBUG_MAX_BYTES + 1,
    );
    let held = TargetLock::acquire(&target.join("debug"))
        .expect("the lock file")
        .expect("the lock");
    let busy = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        TARGET_DEBUG_MAX_BYTES,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(
        target.exists(),
        "a build holding the lock keeps its directory"
    );
    assert!(
        !busy
            .candidates
            .iter()
            .any(|candidate| candidate.path == target),
        "{:?}",
        busy.candidates
    );
    drop(held);

    let capped = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        true,
        TARGET_DEBUG_MAX_BYTES,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(
        capped.candidates.iter().any(
            |candidate| candidate.kind == BuildCandidateKind::TargetDebug
                && candidate.path == target
        ),
        "the oversized live directory is a cap candidate: {:?}",
        capped.candidates
    );
    assert_eq!(capped.bytes_after, 0);
    assert!(target.exists(), "a dry run removes nothing");

    let removed = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        TARGET_DEBUG_MAX_BYTES,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(!target.exists(), "the oversized live directory leaves");
    assert!(removed.cap_removed);
    assert!(
        removed.removed.iter().any(
            |candidate| candidate.kind == BuildCandidateKind::TargetDebug
                && candidate.path == target
        ),
        "{:?}",
        removed.removed
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_live_worktree_redirected_build_directory_is_capped_not_retired() {
    let directory = root("live-worktree-build-root");
    let repo = directory.join("repo");
    init_repo(&repo);
    let worktree = add_worktree(&repo, "agent 42", "agent-42-branch");
    let build_root = directory.join("builds");
    let target = build_root.join(devboard::resources::checkout_build_name(&worktree));
    write_sparse(
        &target.join("debug/deps/libfoo-aaaaaaaaaaaaaaaa.rlib"),
        TARGET_DEBUG_MAX_BYTES + 1,
    );

    let dry = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        true,
        TARGET_DEBUG_MAX_BYTES,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(
        dry.candidates.iter().any(
            |candidate| candidate.kind == BuildCandidateKind::TargetDebug
                && candidate.path == target
        ),
        "the live worktree's oversized directory is a cap candidate: {:?}",
        dry.candidates
    );
    assert!(
        !dry.candidates
            .iter()
            .any(|candidate| candidate.kind == BuildCandidateKind::RetiredCheckout),
        "a live worktree is not a retired checkout: {:?}",
        dry.candidates
    );

    let report = run_build_cleanup_with_build_root(
        &repo,
        Some(&build_root),
        false,
        TARGET_DEBUG_MAX_BYTES,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(
        !target.exists(),
        "the live worktree's oversized directory leaves"
    );
    assert!(
        report
            .removed
            .iter()
            .any(|candidate| candidate.path == target),
        "{:?}",
        report.removed
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_thousand_sweeps_keep_the_supervision_log_bounded_and_cleanup_reclaims_it() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let directory = root("reaped-log");
    let state = directory.join("state");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let log = reaped_log_path(&state);
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let line = format!("{}\n", "x".repeat(399));
    for _ in 0..1000 {
        append_reaped_log(&log, &line).unwrap();
    }
    assert!(
        std::fs::metadata(&log).unwrap().len() <= REAPED_LOG_MAX_BYTES,
        "the live log stays under its bound"
    );
    let rotated = reaped_log_rotated_path(&log);
    assert!(rotated.exists(), "the rotation leaves one copy aside");
    set_mtime(&rotated, epoch_ms() - 30 * DAY_MS);

    let covered = [devboard::workers::watchdog::CoveredStateDir {
        state_dir: state.clone(),
        source: devboard::workers::watchdog::CleanupSource::Canonical,
    }];
    let report = run_cleanup(&repo, epoch_ms(), false, &[], Some(&covered), None);
    assert!(!rotated.exists(), "the rotated copy is reclaimed by age");
    assert!(
        report.roots[0]
            .removed
            .iter()
            .any(|candidate| candidate.path == rotated),
        "cleanup names the rotated copy it removes: {:?}",
        report.roots[0].removed
    );
    assert!(log.exists(), "the live log stays while it is fresh");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_live_build_directory_inside_the_checkout_is_never_capped() {
    let directory = root("live-build-root-inside");
    let repo = directory.join("repo");
    std::fs::create_dir_all(&repo).expect("the checkout");
    let inside = repo.join("builds");
    let target = inside.join(devboard::resources::checkout_build_name(&repo));
    write_sparse(
        &target.join("debug/deps/libfoo-aaaaaaaaaaaaaaaa.rlib"),
        TARGET_DEBUG_MAX_BYTES + 1,
    );

    let report = run_build_cleanup_with_build_root(
        &repo,
        Some(&inside),
        false,
        TARGET_DEBUG_MAX_BYTES,
        &|_| false,
        &|| Vec::new(),
        0,
    );
    assert!(target.exists(), "a build root inside the checkout stays");
    assert!(report.removed.is_empty(), "{:?}", report.removed);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_oversized_release_profile_leaves_and_a_bounded_one_stays() {
    let directory = root("release-profile");
    let repo = directory.join("repo");
    let release = repo.join(".devboard/target/release");
    write_sparse(
        &release.join("deps/libdevboard-aaaaaaaaaaaaaaaa.rlib"),
        TARGET_RELEASE_MAX_BYTES + 1,
    );

    let dry = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| Vec::new());
    assert!(release.exists(), "a dry run removes nothing");
    assert!(
        dry.candidates.iter().any(|candidate| {
            candidate.kind == BuildCandidateKind::TargetRelease
                && candidate.path.as_path() == release.as_path()
        }),
        "{:?}",
        dry.candidates
    );
    assert!(
        dry.bytes_before > TARGET_RELEASE_MAX_BYTES,
        "the release profile's bytes are counted: {}",
        dry.bytes_before
    );
    assert_eq!(dry.bytes_after, 0, "the oversized profile would leave");

    let real = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(!release.exists(), "the oversized release profile leaves");
    assert!(real.candidates.iter().any(|candidate| {
        candidate.kind == BuildCandidateKind::TargetRelease
            && candidate.path.as_path() == release.as_path()
    }));

    let triple = repo.join(".devboard/target/x86_64-unknown-linux-gnu/release");
    write_sparse(
        &triple.join("deps/libtriple-cccccccccccccccc.rlib"),
        TARGET_RELEASE_MAX_BYTES + 1,
    );
    let triple_dry = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| Vec::new());
    assert!(
        triple_dry.candidates.iter().any(|candidate| {
            candidate.kind == BuildCandidateKind::TargetRelease
                && candidate.path.as_path() == triple.as_path()
        }),
        "{:?}",
        triple_dry.candidates
    );
    let triple_real = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(
        !triple.exists(),
        "a release profile under a target triple leaves too"
    );
    assert!(triple_real.candidates.iter().any(|candidate| {
        candidate.kind == BuildCandidateKind::TargetRelease
            && candidate.path.as_path() == triple.as_path()
    }));

    let bounded = root("release-profile-bounded");
    let bounded_repo = bounded.join("repo");
    let bounded_release = bounded_repo.join(".devboard/target/release");
    write_bytes(&bounded_release.join("devboard"), 128);
    let kept = run_build_cleanup_with(&bounded_repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(bounded_release.exists(), "a profile under the cap stays");
    assert!(!kept.candidates.iter().any(|candidate| {
        candidate.kind == BuildCandidateKind::TargetRelease
            && candidate.path.as_path() == bounded_release.as_path()
    }));
    assert!(kept.bytes_before >= 128);

    let locked = root("release-profile-locked");
    let locked_repo = locked.join("repo");
    let locked_release = locked_repo.join(".devboard/target/release");
    write_sparse(
        &locked_release.join("deps/liblock-dddddddddddddddd.rlib"),
        TARGET_RELEASE_MAX_BYTES + 1,
    );
    let held = TargetLock::acquire(&locked_release)
        .expect("the lock file")
        .expect("the lock");
    let busy = run_build_cleanup_with(&locked_repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(
        locked_release.exists(),
        "a build holding the profile lock keeps its directory"
    );
    assert!(!busy.candidates.iter().any(|candidate| {
        candidate.kind == BuildCandidateKind::TargetRelease
            && candidate.path.as_path() == locked_release.as_path()
    }));
    drop(held);
    let after = run_build_cleanup_with(&locked_repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(
        !locked_release.exists(),
        "the oversized profile leaves once the lock is free"
    );
    assert!(after.candidates.iter().any(|candidate| {
        candidate.kind == BuildCandidateKind::TargetRelease
            && candidate.path.as_path() == locked_release.as_path()
    }));

    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&bounded);
    let _ = std::fs::remove_dir_all(&locked);
}

#[test]
fn oversized_worktree_release_profiles_leave_and_a_bounded_one_stays() {
    let directory = root("worktree-release-profile");
    let repo = directory.join("repo");
    init_repo(&repo);
    let abandoned = add_worktree(&repo, "abandoned-release", "abandoned-release-branch");
    let host_release = abandoned.join("target/release");
    let harness_release = abandoned.join(".devboard/target/release");
    write_sparse(
        &host_release.join("deps/libhost-aaaaaaaaaaaaaaaa.rlib"),
        TARGET_RELEASE_MAX_BYTES + 1,
    );
    write_sparse(
        &harness_release.join("deps/libharness-bbbbbbbbbbbbbbbb.rlib"),
        TARGET_RELEASE_MAX_BYTES + 1,
    );

    let dry = run_build_cleanup_with(&repo, true, u64::MAX, &|_| false, &|| Vec::new());
    for release in [&host_release, &harness_release] {
        assert!(release.exists(), "a dry run removes nothing");
        assert!(
            dry.candidates.iter().any(|candidate| {
                candidate.kind == BuildCandidateKind::WorktreeTargetRelease
                    && candidate.path.as_path() == release.as_path()
            }),
            "{:?}",
            dry.candidates
        );
    }

    let real = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(!host_release.exists(), "the host release profile leaves");
    assert!(
        !harness_release.exists(),
        "the harness release profile leaves"
    );
    for release in [&host_release, &harness_release] {
        assert!(real.candidates.iter().any(|candidate| {
            candidate.kind == BuildCandidateKind::WorktreeTargetRelease
                && candidate.path.as_path() == release.as_path()
        }));
    }

    let bounded = add_worktree(&repo, "bounded-release", "bounded-release-branch");
    let bounded_release = bounded.join("target/release");
    write_bytes(&bounded_release.join("devboard"), 128);
    let kept = run_build_cleanup_with(&repo, false, u64::MAX, &|_| false, &|| Vec::new());
    assert!(bounded_release.exists(), "a profile under the cap stays");
    assert!(!kept.candidates.iter().any(|candidate| {
        candidate.kind == BuildCandidateKind::WorktreeTargetRelease
            && candidate.path.as_path() == bounded_release.as_path()
    }));
    let _ = std::fs::remove_dir_all(&directory);
}
