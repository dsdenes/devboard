//! Doctor coverage: a healthy host passes and each bad fixture names its check.

mod common;

use common::ReservedPort;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The environment is process-wide; these checks run one at a time.
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn package_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn host(label: &str) -> PathBuf {
    let root = package_dir()
        .join(".test-tmp")
        .join(format!("doctor-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".devboard")).unwrap();
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "--quiet"])
        .status()
        .unwrap();
    assert!(status.success(), "the fixture host is a git checkout");
    devboard::cli_install::install(Some(&root), false).unwrap();
    root
}

/// A directory holding a working `omp` stub, prepended to `PATH` while the
/// guard lives and restored when it drops. A test that asserts a healthy
/// report proves the payload's own checks, never the machine's installed
/// agent CLI.
struct OmpStub(Option<std::ffi::OsString>);

impl Drop for OmpStub {
    fn drop(&mut self) {
        match self.0.take() {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
    }
}

fn with_omp_stub(root: &Path) -> OmpStub {
    let bin = root.join("stub-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let stub = bin.join("omp");
    std::fs::write(
        &stub,
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo \"omp 0.0.0\" ;;\n  *) echo \"usage: omp\" ;;\nesac\nexit 0\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let previous = std::env::var_os("PATH");
    let mut entries = vec![bin];
    if let Some(previous) = &previous {
        entries.extend(std::env::split_paths(previous));
    }
    std::env::set_var("PATH", std::env::join_paths(entries).unwrap());
    OmpStub(previous)
}

fn failures(report: &devboard::cli_install::DoctorReport) -> Vec<String> {
    report.failures.clone()
}

/// A local release at the crate version `install` records, so a healthy host
/// proves the release it actually installs and `doctor_version` sees no newer
/// release to fail on.
fn local_release(root: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let release = root.join("release");
    std::fs::create_dir_all(&release).unwrap();
    let target = devboard::release::current_target().expect("a platform target");
    let bytes = b"the platform artifact";
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    std::fs::write(release.join(format!("devboard-{target}.tar.xz")), bytes).unwrap();
    std::fs::write(
        release.join("devboard-manifest.json"),
        serde_json::to_string(&serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "tag": format!("v{}", env!("CARGO_PKG_VERSION")),
            "assets": [{
                "target": target,
                "url": format!("https://github.test/devboard-{target}.tar.xz"),
                "sha256": digest,
            }],
        }))
        .unwrap(),
    )
    .unwrap();
    release
}

#[test]
fn a_healthy_host_passes() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("healthy");
    let _omp = with_omp_stub(&root);
    let release = local_release(&root);
    std::env::set_var("DEVBOARD_RELEASE_URL", &release);
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    std::env::remove_var("DEVBOARD_RELEASE_URL");
    assert!(report.ok(), "{:?}", report.failures);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_missing_release_names_the_release_check() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("release");
    let release = root.join("release");
    std::fs::create_dir_all(&release).unwrap();
    std::env::set_var("DEVBOARD_RELEASE_URL", &release);
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    std::env::remove_var("DEVBOARD_RELEASE_URL");
    assert!(
        failures(&report)
            .iter()
            .any(|failure| failure.starts_with("release:")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_stale_running_version_and_an_unresponsive_dashboard_both_name_themselves() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("stale");
    let state = root.join(".devboard/.tmp");
    std::fs::create_dir_all(&state).unwrap();
    let refused = ReservedPort::bind();
    let port = refused.port();
    std::fs::write(
        state.join("version.json"),
        serde_json::json!({
            "running": "0.0.1",
            "pid": std::process::id(),
            "port": port,
        })
        .to_string(),
    )
    .unwrap();
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    let text = report.failures.join("\n");
    assert!(text.contains("stale:"), "{text}");
    assert!(text.contains("dashboard: nothing answers"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_older_installed_version_names_the_version_check() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("version-older");
    let _omp = with_omp_stub(&root);
    let release = local_release(&root);
    std::env::set_var("DEVBOARD_RELEASE_URL", &release);
    std::fs::write(
        root.join(".devboard/devboard.json"),
        "{\"name\":\"@dsdenes/devboard\",\"version\":\"0.0.1\"}\n",
    )
    .unwrap();
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    std::env::remove_var("DEVBOARD_RELEASE_URL");
    let expected = format!(
        "version: installed 0.0.1 is older than the latest release {}",
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        failures(&report).contains(&expected),
        "expected {expected:?} in {:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_symlinked_harness_names_the_layout_check() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("symlink");
    let target = root.join("real-devboard");
    std::fs::rename(root.join(".devboard"), &target).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, root.join(".devboard")).unwrap();
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert!(
        failures(&report)
            .iter()
            .any(|failure| failure.contains("layout: .devboard is a symlink")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Writes one fixture journal for `root` from its JSONL records.
fn fixture_journal(root: &Path, records: &[&str]) {
    let state = root.join(".devboard/.tmp");
    std::fs::create_dir_all(&state).unwrap();
    let path = devboard::journal::journal_file(&state, root);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut text = String::new();
    for record in records {
        text.push_str(record);
        text.push('\n');
    }
    std::fs::write(&path, text).unwrap();
}

fn update_failure(report: &devboard::cli_install::DoctorReport) -> Option<String> {
    failures(report)
        .into_iter()
        .find(|failure| failure.starts_with("update: "))
}

#[test]
fn a_recorded_update_failure_names_the_update_check() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("update").canonicalize().unwrap();
    fixture_journal(
        &root,
        &[
            r#"{"ts":"2026-01-01T00:00:00.000Z","repo":"","port":0,"pid":1,"kind":"update-ok","text":"installed 1.2.3"}"#,
            r#"{"ts":"2026-01-01T00:00:01.000Z","repo":"","port":0,"pid":1,"kind":"update-error","text":"checksum mismatch"}"#,
        ],
    );
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert_eq!(
        update_failure(&report).as_deref(),
        Some("update: checksum mismatch"),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A journal record line of one kind.
fn journal_record(kind: &str, text: &str) -> String {
    format!(
        r#"{{"ts":"2026-01-01T00:00:00.000Z","repo":"","port":0,"pid":1,"kind":"{kind}","text":"{text}"}}"#
    )
}

/// One host whose journal holds `live` records, and one rotated file per
/// `(stamp, counter, records)` entry, named by the journal's own rotation rule.
fn journal_host(label: &str, live: &[String], rotated: &[(u128, u64, Vec<String>)]) -> PathBuf {
    let root = host(label).canonicalize().unwrap();
    let state = root.join(".devboard/.tmp");
    let path = devboard::journal::journal_file(&state, &root);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    if !live.is_empty() {
        std::fs::write(&path, format!("{}\n", live.join("\n"))).unwrap();
    }
    for (stamp, rotation, records) in rotated {
        let aside = devboard::journal::rotated_journal_file(&path, *stamp, *rotation);
        std::fs::write(&aside, format!("{}\n", records.join("\n"))).unwrap();
    }
    root
}

#[test]
fn an_update_failure_inside_a_rotated_journal_names_the_update_check() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = journal_host(
        "update-rotated",
        &[journal_record(
            "activity",
            "the live file holds no update record",
        )],
        &[
            (
                900,
                1,
                vec![journal_record("update-ok", "installed 1.58.3")],
            ),
            (
                1_000,
                1,
                vec![journal_record("update-error", "checksum mismatch")],
            ),
        ],
    );
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert!(
        failures(&report)
            .iter()
            .any(|failure| failure.starts_with("update: checksum mismatch")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_later_success_record_in_the_live_journal_clears_a_rotated_failure() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = journal_host(
        "update-cleared",
        &[journal_record("update-ok", "installed 1.58.4")],
        &[(
            1_000,
            1,
            vec![journal_record("update-error", "checksum mismatch")],
        )],
    );
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert!(
        !failures(&report)
            .iter()
            .any(|failure| failure.starts_with("update:")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_host_with_no_journal_reports_no_update_failure() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = journal_host("update-absent", &[], &[]);
    let journal = root.join(".devboard/.tmp/journal");
    match std::fs::remove_dir_all(&journal) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("the fixture journal is removable: {error}"),
    }
    assert!(!journal.exists());
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert!(
        !failures(&report)
            .iter()
            .any(|failure| failure.starts_with("update:")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_update_failure_with_no_later_record_still_fails() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("update-alone").canonicalize().unwrap();
    fixture_journal(
        &root,
        &[
            r#"{"ts":"2026-01-01T00:00:00.000Z","repo":"","port":0,"pid":1,"kind":"update-error","text":"update install failed: checksum mismatch"}"#,
        ],
    );
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert_eq!(
        update_failure(&report).as_deref(),
        Some("update: update install failed: checksum mismatch"),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_drift_note_does_not_clear_a_recorded_update_failure() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("update-drift").canonicalize().unwrap();
    fixture_journal(
        &root,
        &[
            r#"{"ts":"2026-01-01T00:00:00.000Z","repo":"","port":0,"pid":1,"kind":"update-error","text":"update install failed: checksum mismatch"}"#,
            r#"{"ts":"2026-01-01T00:00:01.000Z","repo":"","port":0,"pid":1,"kind":"update","text":"AGENTS.md differs from the template"}"#,
        ],
    );
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert_eq!(
        update_failure(&report).as_deref(),
        Some("update: update install failed: checksum mismatch"),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_explicit_success_record_clears_a_recorded_update_failure() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("update-success").canonicalize().unwrap();
    fixture_journal(
        &root,
        &[
            r#"{"ts":"2026-01-01T00:00:00.000Z","repo":"","port":0,"pid":1,"kind":"update-error","text":"update install failed: checksum mismatch"}"#,
            r#"{"ts":"2026-01-01T00:00:01.000Z","repo":"","port":0,"pid":1,"kind":"update-ok","text":"installed 1.2.4"}"#,
        ],
    );
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert_eq!(update_failure(&report), None, "{:?}", report.failures);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_tracked_package_file_differs_as_drift_not_failure() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("tracked-drift");
    std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "--quiet"])
        .status()
        .unwrap();
    let file = root.join(".omp/commands/setup-devboard.md");
    std::fs::write(&file, b"host edit\n").unwrap();
    std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["add", "-f", ".omp/commands/setup-devboard.md"])
        .status()
        .unwrap();
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert!(
        report
            .drift
            .iter()
            .any(|entry| entry.contains(".omp/commands/setup-devboard.md")),
        "{:?}",
        report.drift
    );
    assert!(
        !report
            .failures
            .iter()
            .any(|failure| failure.contains("setup-devboard.md")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_missing_omp_or_git_names_its_check() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("missing-tools");
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", "/nonexistent-devboard-doctor");
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    std::env::set_var("PATH", &path);
    let failures = failures(&report).join("\n");
    assert!(failures.contains("omp --version"), "{failures}");
    assert!(failures.contains("git:"), "{failures}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_local_release_artifact_is_downloaded_and_its_digest_checked() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let root = host("release-artifact");
    let _omp = with_omp_stub(&root);
    let release = local_release(&root);
    let target = devboard::release::current_target().expect("a platform target");
    std::env::set_var("DEVBOARD_RELEASE_URL", &release);
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    assert!(report.ok(), "{:?}", report.failures);

    std::fs::write(
        release.join(format!("devboard-{target}.tar.xz")),
        b"tampered",
    )
    .unwrap();
    let report = devboard::cli_install::doctor(Some(&root)).unwrap();
    std::env::remove_var("DEVBOARD_RELEASE_URL");
    assert!(
        failures(&report)
            .iter()
            .any(|failure| failure.starts_with("release artifact:")),
        "{:?}",
        report.failures
    );
    let _ = std::fs::remove_dir_all(&root);
}
