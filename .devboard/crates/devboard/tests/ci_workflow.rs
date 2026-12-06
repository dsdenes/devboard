//! The canonical forge's CI workflow contract.
//!
//! One commit runs one build. The workflow's `concurrency` block is what makes
//! that true on a forge that restarts a run or receives the same push twice;
//! this test parses the committed file rather than a copy.

use std::path::PathBuf;

fn workflow() -> serde_yaml::Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.gitea/workflows/devboard-ci.yml");
    let text = std::fs::read_to_string(&path).expect("the CI workflow is readable");
    serde_yaml::from_str(&text).expect("the CI workflow is YAML")
}

fn job_steps<'a>(workflow: &'a serde_yaml::Value, job: &str) -> &'a Vec<serde_yaml::Value> {
    workflow
        .get("jobs")
        .and_then(|jobs| jobs.get(job))
        .and_then(|job| job.get("steps"))
        .and_then(serde_yaml::Value::as_sequence)
        .unwrap_or_else(|| panic!("the {job} job has steps"))
}

fn step_names<'a>(workflow: &'a serde_yaml::Value, job: &str) -> Vec<&'a str> {
    job_steps(workflow, job)
        .iter()
        .filter_map(|step| step.get("name").and_then(serde_yaml::Value::as_str))
        .collect()
}

#[test]
fn a_duplicate_run_for_one_commit_cancels_the_older_one() {
    let workflow = workflow();
    let concurrency = workflow
        .get("concurrency")
        .and_then(serde_yaml::Value::as_mapping)
        .expect("the workflow declares a concurrency mapping");
    let group = concurrency
        .get(serde_yaml::Value::String("group".into()))
        .and_then(serde_yaml::Value::as_str)
        .expect("the concurrency group is a string");
    assert!(
        group.contains("github.sha"),
        "the group is per commit, not per workflow: {group}"
    );
    let cancel = concurrency
        .get(serde_yaml::Value::String("cancel-in-progress".into()))
        .and_then(serde_yaml::Value::as_bool)
        .expect("cancel-in-progress is a boolean");
    assert!(
        cancel,
        "an in-progress run for the same commit is cancelled"
    );
}

#[test]
fn the_workspace_gates_run_as_one_job() {
    let workflow = workflow();
    let names = step_names(&workflow, "rust");
    for gate in ["Format", "Lint", "Test"] {
        assert!(names.contains(&gate), "the {gate} step survives: {names:?}");
    }
}

#[test]
fn the_independent_stages_run_as_separate_jobs() {
    let workflow = workflow();
    let rust = step_names(&workflow, "rust");
    let client = step_names(&workflow, "client");
    let corpus = step_names(&workflow, "decision-corpus");
    for step in [
        "Install client dependencies",
        "Build the embedded client",
        "Check the embedded client is current",
    ] {
        assert!(
            client.contains(&step),
            "the client job runs {step}: {client:?}"
        );
        assert!(
            !rust.contains(&step),
            "the workspace job leaves {step} to the client job: {rust:?}"
        );
    }
    let build = client
        .iter()
        .position(|name| *name == "Build the embedded client");
    let current = client
        .iter()
        .position(|name| *name == "Check the embedded client is current");
    assert!(
        matches!((build, current), (Some(build), Some(current)) if build < current),
        "the client job builds before it checks the embed: {client:?}"
    );
    assert!(
        corpus.contains(&"Lint the decision corpus"),
        "the decision corpus stage has its own job: {corpus:?}"
    );
    for stages in [&rust, &client] {
        assert!(
            !stages.contains(&"Lint the decision corpus"),
            "the corpus lint does not wait behind another stage: {stages:?}"
        );
    }
}

/// The runner admits several jobs at once on one host, so the suite names the
/// share of the cores it may take; without it every suite runs one binary per
/// core and starves the wall-clock waits in the suites beside it.
#[test]
fn the_test_step_bounds_the_suite_to_a_share_of_the_host() {
    let workflow = workflow();
    let steps = job_steps(&workflow, "rust");
    let test = steps
        .iter()
        .find(|step| step.get("name").and_then(serde_yaml::Value::as_str) == Some("Test"))
        .expect("the Test step exists");
    let declared = test
        .get("env")
        .and_then(|env| env.get("DEVBOARD_TEST_CONCURRENCY"))
        .and_then(serde_yaml::Value::as_str)
        .expect("the Test step caps the suite's concurrency");
    let count: u32 = declared
        .parse()
        .unwrap_or_else(|error| panic!("DEVBOARD_TEST_CONCURRENCY is an integer: {error}"));
    assert!(count >= 1, "the cap admits at least one binary: {count}");
}

#[test]
fn one_cache_serves_every_commit_for_a_lock_and_toolchain() {
    let workflow = workflow();
    let steps = job_steps(&workflow, "rust");
    let prepare = steps
        .iter()
        .find(|step| {
            step.get("name").and_then(serde_yaml::Value::as_str)
                == Some("Prepare the cargo build cache")
        })
        .expect("the rust job prepares the cargo target directory");
    let script = prepare
        .get("run")
        .and_then(serde_yaml::Value::as_str)
        .expect("the prepare step runs a script");
    assert!(
        script.contains("sha256sum Cargo.lock rust-toolchain.toml"),
        "the cache is keyed by the lockfile and toolchain: {script}"
    );
    assert!(
        script.contains("cache=\"$base/$lock\""),
        "the cache path carries no commit: {script}"
    );
    assert!(
        !script.contains("git rev-parse HEAD") && !script.contains("cp -a"),
        "a later commit reuses the same cache instead of seeding a new one: {script}"
    );
    assert!(
        script.contains("CARGO_TARGET_DIR") && script.contains("$GITHUB_ENV"),
        "the prepare step exports the target directory to the gates: {script}"
    );
}

#[test]
fn a_gate_holds_the_shared_cache_while_it_writes_or_runs() {
    let workflow = workflow();
    let steps = job_steps(&workflow, "rust");
    for name in ["Lint", "Test"] {
        let step = steps
            .iter()
            .find(|step| step.get("name").and_then(serde_yaml::Value::as_str) == Some(name))
            .unwrap_or_else(|| panic!("the {name} step exists"));
        let script = step
            .get("run")
            .and_then(serde_yaml::Value::as_str)
            .expect("the gate runs a script");
        assert!(
            script.contains("flock \"$CARGO_TARGET_DIR.lock\""),
            "the {name} step holds the shared cache: {script}"
        );
    }
}

fn pinned_channel() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rust-toolchain.toml");
    let text = std::fs::read_to_string(&path).expect("the toolchain pin is readable");
    text.lines()
        .find_map(|line| line.strip_prefix("channel = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .map(str::to_owned)
        .expect("the toolchain pin names a channel")
}

#[test]
fn the_toolchain_pin_names_an_exact_compiler_version() {
    let channel = pinned_channel();
    let parts: Vec<&str> = channel.split('.').collect();
    assert_eq!(
        parts.len(),
        3,
        "the pin is an exact x.y.z version, not a channel or a range: {channel}"
    );
    assert!(
        parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|digit| digit.is_ascii_digit())),
        "the pin carries no channel name and no range: {channel}"
    );
}

#[test]
fn the_gate_installs_the_toolchain_the_commit_pins_before_it_gates() {
    let workflow = workflow();
    let steps = job_steps(&workflow, "rust");
    let names: Vec<&str> = steps
        .iter()
        .filter_map(|step| step.get("name").and_then(serde_yaml::Value::as_str))
        .collect();
    let install = steps
        .iter()
        .position(|step| {
            step.get("name").and_then(serde_yaml::Value::as_str)
                == Some("Install the pinned Rust toolchain")
        })
        .expect("the gate installs the pinned toolchain");
    let format = steps
        .iter()
        .position(|step| step.get("name").and_then(serde_yaml::Value::as_str) == Some("Format"))
        .expect("the Format step exists");
    assert!(
        install < format,
        "the pinned toolchain is resolved before the gates: {names:?}"
    );
    let script = steps[install]
        .get("run")
        .and_then(serde_yaml::Value::as_str)
        .expect("the install step runs a script");
    assert!(
        script.contains("rust-toolchain.toml") && script.contains("rustup toolchain install"),
        "the step installs the pin the commit carries: {script}"
    );
    assert!(
        script.contains("for tool in cargo rustc") && script.contains("--version"),
        "the step proves both tools run the pinned version: {script}"
    );
}

fn is_exact_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|digit| digit.is_ascii_digit()))
}

#[test]
fn every_bun_job_pins_the_runtime_before_it_runs_bun() {
    let workflow = workflow();
    for job in ["rust", "client", "decision-corpus"] {
        let steps = job_steps(&workflow, job);
        let setup = steps
            .iter()
            .position(|step| {
                step.get("uses")
                    .and_then(serde_yaml::Value::as_str)
                    .is_some_and(|uses| uses.starts_with("oven-sh/setup-bun@"))
            })
            .unwrap_or_else(|| panic!("the {job} job installs a pinned Bun runtime"));
        let uses = steps[setup]
            .get("uses")
            .and_then(serde_yaml::Value::as_str)
            .expect("the setup step names an action");
        let revision = uses
            .strip_prefix("oven-sh/setup-bun@")
            .expect("the setup action is setup-bun");
        assert!(
            revision.len() == 40 && revision.chars().all(|c| c.is_ascii_hexdigit()),
            "the setup action is pinned to a commit, not a tag: {uses}"
        );
        let version = steps[setup]
            .get("with")
            .and_then(|with| with.get("bun-version"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or_else(|| panic!("the {job} job names an exact Bun version"));
        assert!(
            is_exact_version(version),
            "the Bun pin is an exact x.y.z version: {version}"
        );
        let assertion = steps
            .iter()
            .position(|step| {
                step.get("name").and_then(serde_yaml::Value::as_str)
                    == Some("Assert the pinned Bun runtime")
            })
            .unwrap_or_else(|| panic!("the {job} job asserts the Bun version"));
        assert!(
            setup < assertion,
            "the runtime is installed before it is asserted: {job}"
        );
        let script = steps[assertion]
            .get("run")
            .and_then(serde_yaml::Value::as_str)
            .expect("the assertion step runs a script");
        assert!(
            script.contains("bun --version") && script.contains(version),
            "the assertion names the pinned version it checks: {script}"
        );
        let first_bun = steps
            .iter()
            .position(|step| {
                step.get("run")
                    .and_then(serde_yaml::Value::as_str)
                    .is_some_and(|run| run.contains("bun "))
            })
            .unwrap_or_else(|| panic!("the {job} job invokes bun"));
        assert!(
            setup < first_bun,
            "no step runs bun before the pinned runtime is installed: {job}"
        );
    }
}
