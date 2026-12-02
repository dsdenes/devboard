//! The shipped MCP registration and UI/UX preflight resolve a real harness
//! executable on a source checkout and on an installed host, and doctor fails
//! a managed registration that resolves none.
//!
//! Every probe assertion runs the bytes under `.devboard/omp/` against a
//! fixture under `.devboard/.test-tmp/` that is its own git checkout, with a
//! cleared environment so the developer's PATH cannot change what a fixture
//! proves.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// The harness workspace whose shipped files this test proves.
///
/// `cargo test` runs a package's test binary with the package root as its
/// working directory, while the workspace runner (`bun run test`) executes the
/// same binary from the harness directory. The compile-time manifest path
/// names the checkout the binary was built in, and a target directory shared
/// with another checkout can hand this test a binary whose checkout is gone.
/// Each candidate is therefore probed for the shipped `omp/mcp.json`, so the
/// test reads the tree it actually runs in.
fn package_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors() {
            if ancestor.join("omp/mcp.json").is_file() {
                return ancestor.to_path_buf();
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_root() -> PathBuf {
    fs::canonicalize(package_dir().join("..")).expect("the repo root")
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The registered `command` and `args` for `mcpServers.devboard`.
fn registration() -> (String, Vec<String>) {
    let text =
        fs::read_to_string(package_dir().join("omp/mcp.json")).expect("the shipped mcp.json");
    let config: serde_json::Value = serde_json::from_str(&text).expect("mcp.json is JSON");
    let server = &config["mcpServers"]["devboard"];
    let command = server["command"].as_str().expect("a command").to_string();
    let args = server["args"]
        .as_array()
        .expect("args")
        .iter()
        .map(|arg| arg.as_str().expect("a string argument").to_string())
        .collect();
    (command, args)
}

fn preflight_script() -> PathBuf {
    package_dir().join("omp/skills/devboard-ui-ux/scripts/preflight.sh")
}

/// The directory every fixture lives under. It is the git ceiling a fixture
/// that must not resolve a checkout sets, so no probe walks up into the repo.
fn fixture_base() -> PathBuf {
    package_dir().join(".test-tmp")
}

/// The attempts one probe run makes while the kernel refuses its exec of a
/// freshly written stub.
const EXEC_BUSY_ATTEMPTS: usize = 20;
/// The pause between a refused exec and the rerun.
const EXEC_BUSY_PAUSE: std::time::Duration = std::time::Duration::from_millis(10);

/// Whether a probe's `exec` of its stub was refused because the stub was still
/// open for writing elsewhere.
///
/// A concurrent fork in this test process can inherit a stub's write handle
/// and keep it across the probe's exec; the kernel answers `Text file busy` and
/// the shell exits 126 without running the stub.
fn exec_was_busy(output: &Output) -> bool {
    output.status.code() == Some(126) && stderr_text(output).contains("Text file busy")
}

/// Runs a probe, rerunning it while the kernel refuses its exec of the stub.
///
/// The exec happens inside the probe's shell, which cannot retry a refused
/// exec, so the whole run is repeated. Bounded: a probe that keeps failing is
/// returned for its assertion to report instead of spinning.
fn retry_exec_busy(mut run: impl FnMut() -> Output) -> Output {
    let mut output = run();
    for _ in 1..EXEC_BUSY_ATTEMPTS {
        if !exec_was_busy(&output) {
            break;
        }
        std::thread::sleep(EXEC_BUSY_PAUSE);
        output = run();
    }
    output
}

/// Runs the shipped registration probe in `cwd` with a cleared environment and
/// the given extra variables, feeding `stdin`.
fn run_probe(cwd: &Path, environment: &[(&str, &str)], stdin: &[u8]) -> Output {
    retry_exec_busy(|| {
        let (command, args) = registration();
        let mut child = Command::new(command)
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .envs(environment.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the shipped probe starts");
        let mut pipe = child.stdin.take().expect("a stdin pipe");
        match pipe.write_all(stdin) {
            Ok(()) => {}
            // A probe that resolved a stand-in executable exits without reading
            // a byte, so the pipe can already be closed; the handshake
            // assertions read the answers a probe that did serve the protocol
            // writes.
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(error) => panic!("the probe accepts its input: {error}"),
        }
        // A probe serving the protocol reads until its input ends, so the write
        // end closes before the probe is awaited.
        drop(pipe);
        child.wait_with_output().expect("the probe finishes")
    })
}

/// Runs the shipped registration probe under `sh -x` with no input, so its
/// stderr carries every command the probe expanded.
fn run_probe_traced(cwd: &Path, environment: &[(&str, &str)]) -> Output {
    retry_exec_busy(|| {
        let (command, args) = registration();
        let mut traced = args;
        traced.insert(0, "-x".to_string());
        Command::new(command)
            .args(traced)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .envs(environment.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("the shipped probe traces")
    })
}

/// Runs the shipped preflight script in `cwd` with a cleared environment.
fn run_preflight(cwd: &Path, args: &[&str], environment: &[(&str, &str)]) -> Output {
    retry_exec_busy(|| {
        Command::new("sh")
            .arg(preflight_script())
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .envs(environment.iter().copied())
            .output()
            .expect("the shipped preflight runs")
    })
}

const HANDSHAKE: &[u8] =
    b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n\
{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";

/// The initialize and tools/list answers, when the probe served the protocol.
fn handshake(output: &Output) -> Option<(String, String, Vec<String>)> {
    let mut name = None;
    let mut version = None;
    let mut tools = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message["result"]["serverInfo"]["name"].is_string() {
            name = message["result"]["serverInfo"]["name"]
                .as_str()
                .map(str::to_string);
            version = message["result"]["serverInfo"]["version"]
                .as_str()
                .map(str::to_string);
        }
        if let Some(list) = message["result"]["tools"].as_array() {
            tools = list
                .iter()
                .filter_map(|tool| tool["name"].as_str().map(str::to_string))
                .collect();
        }
    }
    Some((name?, version?, tools))
}

/// One git-checkout fixture under `.test-tmp/`.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let root = Self::root(label);
        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["init", "--quiet"])
            .status()
            .expect("git starts");
        assert!(status.success(), "the fixture is its own git checkout");
        Self { root }
    }

    /// A fixture directory that is no git checkout of its own, so a probe run
    /// with the fixture base as its ceiling resolves no git top level.
    fn unversioned(label: &str) -> Self {
        Self {
            root: Self::root(label),
        }
    }

    fn root(label: &str) -> PathBuf {
        let base = fixture_base();
        fs::create_dir_all(&base).expect("the fixture base");
        let root = fs::canonicalize(&base)
            .expect("a canonical fixture base")
            .join(format!("mcp-registration-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("the fixture root");
        root
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("the fixture parent");
        }
        fs::write(&path, contents).expect("the fixture file");
        path
    }

    /// An executable stub that prints its label and every argument.
    fn stub(&self, relative: &str, label: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = self.write(
            relative,
            &format!(
                "#!/bin/sh\nprintf '%s' '{label}'; for a in \"$@\"; do printf ' %s' \"$a\"; done; printf '\\n'\n"
            ),
        );
        let mut permissions = fs::metadata(&path).expect("the stub").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("an executable stub");
        path
    }

    fn mkdir(&self, relative: &str) -> PathBuf {
        let path = self.root.join(relative);
        fs::create_dir_all(&path).expect("the fixture directory");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A local release at the installed version, so doctor proves the manifest and
/// artifact digest from the fixture instead of reading the public GitHub
/// release over the network.
fn local_release(fixture: &Fixture) -> PathBuf {
    use sha2::{Digest, Sha256};

    let release = fixture.mkdir("release");
    let target = devboard::release::current_target().unwrap();
    let bytes = b"the platform artifact";
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    fs::write(release.join(format!("devboard-{target}.tar.xz")), bytes).unwrap();
    fs::write(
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

/// The doctor environment a fixture proves itself against: only the tools a
/// probe needs and a local release directory, so no inherited forge address,
/// no PATH `devboard`, and no network decides.
fn clean_environment(fixture: &Fixture) -> HashMap<String, String> {
    let tools = fixture.mkdir("tools");
    fixture.stub("tools/omp", "omp");
    HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", tools.display()),
        ),
        (
            "DEVBOARD_RELEASE_URL".to_string(),
            local_release(fixture).display().to_string(),
        ),
    ])
}

fn stub_stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn the_real_registration_answers_initialize_and_tools_list_from_the_repo_root() {
    let root = repo_root();
    // The configured build directory keeps the harness binary outside the
    // checkout, so the registered probe's ambient search cannot find it; the
    // compiled binary is handed to the probe and its protocol stays the subject.
    let devboard = env!("CARGO_BIN_EXE_devboard");
    for cwd in [
        root.clone(),
        root.join(".devboard"),
        root.join(".devboard/crates"),
    ] {
        assert!(cwd.is_dir(), "{} is a directory", cwd.display());
        let output = run_probe(&cwd, &[("DEVBOARD_BIN", devboard)], HANDSHAKE);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{} exited with {}: {}",
            cwd.display(),
            output.status,
            stderr_text(&output)
        );
        assert_eq!(
            stderr_text(&output),
            "",
            "{} wrote a diagnostic",
            cwd.display()
        );
        let (name, version, tools) =
            handshake(&output).unwrap_or_else(|| panic!("{} served the protocol", cwd.display()));
        assert_eq!(name, "devboard", "from {}", cwd.display());
        // The probe must report a real release version, not a placeholder.
        assert!(
            version.split('.').count() == 3
                && version.split('.').all(|part| part.parse::<u64>().is_ok()),
            "{} reported version {version}",
            cwd.display()
        );
        assert!(
            tools.iter().any(|tool| tool == "devboard_status"),
            "the full catalog from {}: {tools:?}",
            cwd.display()
        );
    }
}

#[test]
fn the_registration_arguments_carry_no_client_placeholder_syntax_the_client_would_expand() {
    // The client expands `${NAME}` and `${NAME:-default}` inside a registered
    // argument before it spawns the process. A shell construct of that form is
    // rewritten, not passed through: `b=${b:-$(command -v devboard)}` reached
    // the harness as `b=$(command -v devboard)` and emptied the resolved path,
    // which failed the server at spawn with no diagnostic. The probe therefore
    // uses plain `$NAME` variables only.
    let (command, args) = registration();
    assert_eq!(command, "sh");
    assert_eq!(args.first().map(String::as_str), Some("-c"));
    for argument in &args {
        assert!(
            !argument.contains("${"),
            "a registered argument carries a client placeholder: {argument}"
        );
    }
}

#[test]
fn a_harness_directory_prefers_bin_then_release_then_debug() {
    let fixture = Fixture::new("candidates");
    let bin = fixture.stub(".devboard/bin/devboard", "bin");
    let release = fixture.stub(".devboard/target/release/devboard", "release");
    let debug = fixture.stub(".devboard/target/debug/devboard", "debug");

    let output = run_probe(fixture.path(), &[], HANDSHAKE);
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "bin mcp");

    fs::remove_file(&bin).expect("removing bin");
    let output = run_probe(fixture.path(), &[], HANDSHAKE);
    assert_eq!(stub_stdout(&output), "release mcp");

    fs::remove_file(&release).expect("removing release");
    let output = run_probe(fixture.path(), &[], HANDSHAKE);
    assert_eq!(stub_stdout(&output), "debug mcp");
    assert!(debug.is_file());
}

#[test]
fn devboard_harness_dir_wins_over_the_checkout() {
    let fixture = Fixture::new("harness-dir");
    fixture.stub(".devboard/target/debug/devboard", "checkout");
    let harness = fixture.mkdir("alt");
    fixture.stub("alt/bin/devboard", "env");
    let harness_text = harness.to_string_lossy().to_string();

    let output = run_probe(
        fixture.path(),
        &[("DEVBOARD_HARNESS_DIR", &harness_text)],
        HANDSHAKE,
    );
    assert_eq!(stub_stdout(&output), "env mcp", "{}", stderr_text(&output));
}

#[test]
fn the_build_directory_resolves_the_harness_beside_the_checkout() {
    let fixture = Fixture::new("cargo-target-dir");
    let builds = canonical(&fixture.mkdir("builds"));
    let release = fixture.stub("builds/release/devboard", "release");
    fixture.stub("builds/debug/devboard", "debug");
    let builds_text = builds.to_string_lossy().to_string();

    let output = run_probe(
        fixture.path(),
        &[("CARGO_TARGET_DIR", &builds_text)],
        HANDSHAKE,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "release mcp");

    fs::remove_file(&release).expect("removing release");
    let output = run_probe(
        fixture.path(),
        &[("CARGO_TARGET_DIR", &builds_text)],
        HANDSHAKE,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "debug mcp");
}

#[test]
fn devboard_bin_wins_over_a_harness_directory() {
    let fixture = Fixture::new("bin-env");
    fixture.stub(".devboard/bin/devboard", "checkout");
    fixture.stub("explicit/devboard", "explicit");
    let explicit = canonical(&fixture.path().join("explicit/devboard"));
    let explicit_text = explicit.to_string_lossy().to_string();

    let output = run_probe(
        fixture.path(),
        &[("DEVBOARD_BIN", &explicit_text)],
        HANDSHAKE,
    );
    assert_eq!(
        stub_stdout(&output),
        "explicit mcp",
        "{}",
        stderr_text(&output)
    );
}

/// The stderr a probe writes when the kernel refused its exec of the stub.
const BUSY_EXEC_LINE: &str = "sh: 14: exec: /fixture/explicit/devboard: Text file busy\n";

fn fabricated_output(code: i32, stdout: &str, stderr: &str) -> Output {
    use std::os::unix::process::ExitStatusExt;

    Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

#[test]
fn a_probe_whose_exec_was_busy_is_run_again() {
    let mut attempts = 0;
    let output = retry_exec_busy(|| {
        attempts += 1;
        if attempts == 1 {
            fabricated_output(126, "", BUSY_EXEC_LINE)
        } else {
            fabricated_output(0, "explicit mcp\n", "")
        }
    });

    assert_eq!(attempts, 2, "the refused attempt is rerun");
    assert_eq!(stub_stdout(&output), "explicit mcp");
}

#[test]
fn a_probe_that_failed_for_another_cause_is_not_run_again() {
    let mut attempts = 0;
    let output = retry_exec_busy(|| {
        attempts += 1;
        fabricated_output(127, "", "devboard-mcp: no devboard\n")
    });

    assert_eq!(attempts, 1, "only a refused exec is rerun");
    assert_eq!(output.status.code(), Some(127));
}

#[test]
fn the_git_top_level_finds_the_checkout_from_a_nested_subdirectory() {
    let fixture = Fixture::new("nested");
    fixture.stub(".devboard/target/debug/devboard", "nested");
    let nested = fixture.mkdir("one/two");

    let output = run_probe(&nested, &[], HANDSHAKE);
    assert_eq!(
        stub_stdout(&output),
        "nested mcp",
        "{}",
        stderr_text(&output)
    );
}

#[test]
fn the_pi_coding_agent_prefix_resolves_before_path() {
    let fixture = Fixture::new("pi-prefix");
    fixture.stub("bin/devboard", "prefix");
    fixture.stub("pathbin/devboard", "path");
    let agent = fixture.mkdir("agent");
    let agent_text = agent.to_string_lossy().to_string();
    let path = format!("{}:/usr/bin:/bin", fixture.path().join("pathbin").display());

    let output = run_probe(
        fixture.path(),
        &[("PI_CODING_AGENT_DIR", &agent_text), ("PATH", &path)],
        HANDSHAKE,
    );
    assert_eq!(
        stub_stdout(&output),
        "prefix mcp",
        "{}",
        stderr_text(&output)
    );
}

#[test]
fn a_path_devboard_is_used_only_when_no_harness_directory_yields_a_candidate() {
    let fixture = Fixture::new("path");
    fixture.stub("pathbin/devboard", "path");
    let path = format!("{}:/usr/bin:/bin", fixture.path().join("pathbin").display());

    let output = run_probe(fixture.path(), &[("PATH", &path)], HANDSHAKE);
    assert_eq!(stub_stdout(&output), "path mcp", "{}", stderr_text(&output));

    // A harness directory beats PATH even when the PATH entry comes first.
    fixture.stub(".devboard/bin/devboard", "checkout");
    let output = run_probe(fixture.path(), &[("PATH", &path)], HANDSHAKE);
    assert_eq!(
        stub_stdout(&output),
        "checkout mcp",
        "{}",
        stderr_text(&output)
    );
}

#[test]
fn with_no_candidate_the_probe_names_the_build_tree_and_exits_127() {
    let fixture = Fixture::new("no-match");
    let output = run_probe(fixture.path(), &[], b"");

    assert_eq!(output.status.code(), Some(127));
    assert!(output.stdout.is_empty(), "the probe wrote no stdout");
    let stderr = stderr_text(&output);
    assert_eq!(
        stderr.lines().count(),
        1,
        "exactly one diagnostic line: {stderr:?}"
    );
    let line = stderr.trim_end();
    for expected in [
        ".devboard/target/debug",
        ".devboard/target/release",
        ".devboard/bin/devboard",
        "DEVBOARD_HARNESS_DIR",
        "cargo build",
    ] {
        assert!(line.contains(expected), "{expected} in {line:?}");
    }
}

/// The commands the probe expanded, each without its `+ ` trace prefix.
fn traced_commands(output: &Output) -> Vec<String> {
    stderr_text(output)
        .lines()
        .filter_map(|line| line.strip_prefix("+ ").map(str::to_string))
        .collect()
}

/// No expanded command may test a candidate outside the working tree, which an
/// empty harness candidate or a failed git read used to produce.
fn assert_no_root_candidate(commands: &[String]) {
    for command in commands {
        for root in [
            "/.devboard",
            " /bin/devboard",
            " /target/release/devboard",
            " /target/debug/devboard",
        ] {
            assert!(
                !command.contains(root),
                "{root} reached from an unresolved candidate: {command:?}"
            );
        }
        assert!(
            command != "[ -d ]" && command != "[ ! -d ]",
            "an empty candidate became a path test: {command:?}"
        );
    }
}

#[test]
fn a_failed_git_read_leaves_the_git_candidate_empty() {
    let fixture = Fixture::unversioned("no-git");
    // The fixture base is the ceiling, so `git rev-parse --show-toplevel`
    // fails here; the git candidate must stay empty rather than become
    // `/.devboard`.
    let base = fixture_base();
    let base_text = base.to_string_lossy().to_string();
    let output = run_probe_traced(fixture.path(), &[("GIT_CEILING_DIRECTORIES", &base_text)]);

    assert_eq!(output.status.code(), Some(127), "{}", stderr_text(&output));
    let commands = traced_commands(&output);
    assert!(
        commands
            .iter()
            .any(|command| command == "[ -x .devboard/bin/devboard ]"),
        "the relative checkout candidate is still consulted: {commands:?}"
    );
    assert_no_root_candidate(&commands);
}

#[test]
fn an_unset_or_empty_harness_variable_never_expands_to_the_root() {
    let fixture = Fixture::unversioned("empty-harness-dir");
    let base = fixture_base();
    let base_text = base.to_string_lossy().to_string();
    for environment in [
        vec![("GIT_CEILING_DIRECTORIES", base_text.as_str())],
        vec![
            ("GIT_CEILING_DIRECTORIES", base_text.as_str()),
            ("DEVBOARD_HARNESS_DIR", ""),
            ("PI_CODING_AGENT_DIR", ""),
        ],
    ] {
        let output = run_probe_traced(fixture.path(), &environment);
        assert_eq!(output.status.code(), Some(127), "{}", stderr_text(&output));
        let commands = traced_commands(&output);
        assert!(
            commands
                .iter()
                .any(|command| command == "[ -x .devboard/bin/devboard ]"),
            "the relative checkout candidate is still consulted: {commands:?}"
        );
        assert_no_root_candidate(&commands);
    }
}

#[test]
fn the_preflight_resolves_the_checkout_from_the_repo_root_and_its_project_argument() {
    let root = repo_root();
    // The configured build directory keeps the harness binary outside the
    // checkout, so the script's ambient search cannot find it; the compiled
    // binary is handed to the script and the root resolution stays the subject.
    let devboard = env!("CARGO_BIN_EXE_devboard");
    let cases = [
        (root.clone(), ".".to_string()),
        (root.join(".devboard"), ".".to_string()),
        (root.clone(), root.to_string_lossy().to_string()),
    ];
    for (cwd, argument) in cases {
        let output = run_preflight(&cwd, &[argument.as_str()], &[("DEVBOARD_BIN", devboard)]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{} {argument}: {}",
            cwd.display(),
            stderr_text(&output)
        );
        assert_eq!(
            stderr_text(&output),
            "",
            "{} wrote a diagnostic",
            cwd.display()
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{} printed JSON: {error}", cwd.display()));
        let expected = canonical(&cwd.join(&argument));
        assert_eq!(
            result["root"],
            serde_json::json!(expected.to_string_lossy()),
            "from {}",
            cwd.display()
        );
    }
}

#[test]
fn the_preflight_passes_the_project_argument_to_the_build_tree_stub() {
    let fixture = Fixture::new("preflight-tree");
    fixture.stub(".devboard/target/debug/devboard", "debug");

    let output = run_preflight(fixture.path(), &["sub"], &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "debug preflight ui-ux sub");
}

#[test]
fn the_preflight_resolves_the_harness_under_the_build_directory() {
    let fixture = Fixture::new("preflight-build-dir");
    let builds = canonical(&fixture.mkdir("builds"));
    let release = fixture.stub("builds/release/devboard", "release");
    fixture.stub("builds/debug/devboard", "debug");
    let builds_text = builds.to_string_lossy().to_string();

    let output = run_preflight(
        fixture.path(),
        &["."],
        &[("CARGO_TARGET_DIR", &builds_text)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "release preflight ui-ux .");

    fs::remove_file(&release).expect("removing release");
    let output = run_preflight(
        fixture.path(),
        &["."],
        &[("CARGO_TARGET_DIR", &builds_text)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "debug preflight ui-ux .");
}

#[test]
fn devboard_bin_wins_over_a_path_devboard_in_the_preflight() {
    let fixture = Fixture::new("preflight-bin");
    fixture.stub("pathbin/devboard", "path");
    fixture.stub("explicit/devboard", "explicit");
    let explicit = canonical(&fixture.path().join("explicit/devboard"));
    let explicit_text = explicit.to_string_lossy().to_string();
    let path = format!("{}:/usr/bin:/bin", fixture.path().join("pathbin").display());

    let output = run_preflight(
        fixture.path(),
        &["."],
        &[("DEVBOARD_BIN", &explicit_text), ("PATH", &path)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(stub_stdout(&output), "explicit preflight ui-ux .");
}

#[test]
fn with_nothing_resolvable_the_preflight_exits_127_with_one_line() {
    let fixture = Fixture::new("preflight-no-match");
    let output = run_preflight(fixture.path(), &["."], &[]);

    assert_eq!(output.status.code(), Some(127));
    assert!(output.stdout.is_empty(), "the probe wrote no stdout");
    let stderr = stderr_text(&output);
    assert_eq!(
        stderr.lines().count(),
        1,
        "exactly one diagnostic line: {stderr:?}"
    );
    let line = stderr.trim_end();
    for expected in [
        "DEVBOARD_BIN",
        ".devboard/bin/devboard",
        ".devboard/target/debug",
        "cargo build",
    ] {
        assert!(line.contains(expected), "{expected} in {line:?}");
    }
}

#[test]
fn doctor_fails_a_harness_host_whose_registration_resolves_nothing() {
    use devboard::cli_install;

    let fixture = Fixture::new("doctor-unresolvable");
    fixture.write(
        ".devboard/Cargo.toml",
        "[package]\nname = \"fixture-harness\"\nversion = \"0.1.0\"\n",
    );
    cli_install::install(Some(fixture.path()), false).expect("the fixture host installs");

    let report = cli_install::doctor_with_env(Some(fixture.path()), &clean_environment(&fixture))
        .expect("doctor runs");
    assert!(!report.ok(), "{:?}", report.drift);
    let failures = report.failures.join("\n");
    assert!(failures.contains(".omp/mcp.json"), "{failures}");
    assert!(failures.contains("DEVBOARD_HARNESS_DIR"), "{failures}");
    assert!(
        failures.contains(".devboard/target/debug"),
        "the probe's first stderr line: {failures}"
    );
}

#[test]
fn doctor_passes_a_host_that_carries_no_harness_of_its_own() {
    use devboard::cli_install;

    let fixture = Fixture::new("doctor-no-harness");
    cli_install::install(Some(fixture.path()), false).expect("the fixture host installs");
    assert!(
        fixture.path().join(".devboard/devboard.json").is_file(),
        "the installed payload records its version"
    );

    let report = cli_install::doctor_with_env(Some(fixture.path()), &clean_environment(&fixture))
        .expect("doctor runs");
    assert!(report.ok(), "{:?}", report.failures);
}
