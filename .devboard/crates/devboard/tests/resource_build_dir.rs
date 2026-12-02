//! The build directory reaches a spawned child as `CARGO_TARGET_DIR`.
//!
//! One test owns the process-wide governor, so it installs once and walks the
//! whole path: save the root, resolve a checkout's directory, spawn the
//! supervision primitive every worker and run owner uses, and read what the
//! child actually received.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use devboard::resources::{build_target_dir, install};
use devboard::supervision::{supervised_spawn, SupervisedSpawnOptions};

fn scratch(label: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../.test-tmp")
        .join(format!("resource-build-dir-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the scratch directory");
    root
}

/// Runs one child that writes its own `CARGO_TARGET_DIR` to `out`.
fn spawn_env_child(checkout: &Path, state: &Path, out: &Path) {
    let mut env = HashMap::new();
    env.insert(
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_default(),
    );
    env.insert("OUT".to_string(), out.display().to_string());
    let options = SupervisedSpawnOptions {
        cwd: checkout.to_path_buf(),
        env: Some(env),
        state_dir: Some(state.join("supervision")),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let mut child = supervised_spawn(
            &[
                "sh".to_string(),
                "-c".to_string(),
                "printf '%s' \"$CARGO_TARGET_DIR\" > \"$OUT\"".to_string(),
            ],
            options,
        )
        .expect("the child starts");
        child.wait().await.expect("the child ends");
    });
}

#[test]
fn a_spawned_child_receives_the_build_directory_of_its_checkout() {
    let root = scratch("child");
    let state = root.join("state");
    let builds = root.join("builds");
    let checkout = root.join("repo");
    std::fs::create_dir_all(&builds).expect("the build root");
    std::fs::create_dir_all(checkout.join(".devboard")).expect("the harness directory");
    let governor = install(&state, false);

    // The project directory is the default: nothing is exported.
    let out = root.join("default.txt");
    spawn_env_child(&checkout, &state, &out);
    assert_eq!(
        std::fs::read_to_string(&out).expect("the child wrote its environment"),
        "",
        "an unset build root keeps cargo's project directory"
    );

    // A saved root reaches the next spawn without a restart, and a harness
    // directory answers with the checkout that holds it.
    let mut settings = governor.settings();
    settings.build_dir = Some(builds.clone());
    governor.save(settings).expect("the build root saves");
    assert_eq!(build_target_dir(&checkout), Some(builds.join("repo")));
    assert_eq!(
        build_target_dir(&checkout.join(".devboard")),
        Some(builds.join("repo"))
    );
    let worktree = root.join(".worktree/agent 42");
    assert_eq!(build_target_dir(&worktree), Some(builds.join("agent-42")));

    let out = root.join("redirected.txt");
    spawn_env_child(&checkout, &state, &out);
    assert_eq!(
        std::fs::read_to_string(&out).expect("the child wrote its environment"),
        builds.join("repo").display().to_string(),
        "the child builds into its checkout's directory under the root"
    );

    // Clearing the field returns every spawn to the project directory.
    let mut settings = governor.settings();
    settings.build_dir = None;
    governor.save(settings).expect("the clear saves");
    let out = root.join("cleared.txt");
    spawn_env_child(&checkout, &state, &out);
    assert_eq!(
        std::fs::read_to_string(&out).expect("the child wrote its environment"),
        ""
    );
    let _ = std::fs::remove_dir_all(&root);
}
