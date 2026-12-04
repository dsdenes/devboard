//! Flow Mode's behavior, driven by the deterministic stub agent and the
//! injected stub forge: one goal interview, one implementation run, the
//! reviewable decisions, the steering feed, a read-only decision conversation, and
//! every refusal path's exact message.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use devboard::app::{App, Conn};
use devboard::command::Command;
use devboard::config::Config;
use devboard::flow_forge::{CommandFlowForge, FlowForge, ForgePrInput, ForgeTarget};
use devboard::forge::{
    Exec, ExecOptions, ExecResult, HttpError, HttpFuture, HttpRequest, Transport,
    GITLAB_DRAFT_PREFIX,
};
use devboard::journal::Journal;
use devboard::mcp_server::{call_tool, McpContext};
use serde_json::{json, Value};
use tokio::sync::mpsc;

/// A test directory under `.devboard/.test-tmp`, removed when the test ends.
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock is after the epoch")
            .as_nanos();
        let path = common::harness_root()
            .join(".test-tmp")
            .join(format!("flow-{label}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a scratch root");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = StdCommand::new("git")
        .args([
            "-c",
            "user.name=Flow Fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "commit.gpgsign=false",
        ])
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// One connected client: the frames the server sent it, in order.
struct Client {
    conn: Conn,
    frames: mpsc::UnboundedReceiver<String>,
    seen: Vec<Value>,
}

impl Client {
    async fn connect(app: &Arc<App>) -> Self {
        let (outbox, frames) = mpsc::unbounded_channel();
        let conn = Conn::new(outbox);
        app.register(conn.clone()).await;
        Self {
            conn,
            frames,
            seen: Vec::new(),
        }
    }

    fn drain(&mut self) {
        while let Ok(text) = self.frames.try_recv() {
            self.seen
                .push(serde_json::from_str(&text).expect("a JSON frame"));
        }
    }

    /// Waits for a frame matching `predicate`, scanning what already arrived.
    ///
    /// A frame follows an owner's turn, a stub answer, or a watcher tick, and a
    /// host running several suites at once starves every one of them; the
    /// budget bounds a stall above the slowest stage, never a deadline the
    /// product proves.
    async fn wait_for(&mut self, label: &str, predicate: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            self.drain();
            if let Some(found) = self.seen.iter().find(|frame| predicate(frame)) {
                return found.clone();
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!("{}", self.timeout_report(label));
            }
            match tokio::time::timeout(remaining, self.frames.recv()).await {
                Ok(Some(text)) => self
                    .seen
                    .push(serde_json::from_str(&text).expect("a JSON frame")),
                Ok(None) => panic!("the client closed while waiting for {label}"),
                Err(_) => panic!("{}", self.timeout_report(label)),
            }
        }
    }

    /// The stall a timeout reports: every frame type seen, and the message of
    /// each `flowError` — a starved host's failure is one error frame, and its
    /// text names which stage the budget ran out on.
    fn timeout_report(&self, label: &str) -> String {
        let types: Vec<&str> = self
            .seen
            .iter()
            .filter_map(|frame| frame.get("type").and_then(Value::as_str))
            .collect();
        let errors: Vec<&str> = self
            .seen
            .iter()
            .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("flowError"))
            .filter_map(|frame| frame.get("message").and_then(Value::as_str))
            .collect();
        format!("timed out waiting for {label}; saw {types:?}; errors {errors:?}")
    }
}

fn session_frames<'a>(frames: &'a [Value], kind: &str) -> Vec<&'a Value> {
    frames
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some(kind))
        .collect()
}

fn stub_agent_command_with(scratch: &Scratch, extra: &str) -> String {
    let log = scratch.path().join("agent.log");
    format!(
        "{} acp-stub --flow-goal --flow-implement --flow-change --flow-decision \
         --conversation-turn-delay-ms=300 --log={} {extra}",
        env!("CARGO_BIN_EXE_devboard"),
        log.display()
    )
}

fn write_credentials(state_dir: &Path) {
    let directory = state_dir.join("providers");
    std::fs::create_dir_all(&directory).expect("a providers directory");
    let document = json!({
        "version": 1,
        "subscriptions": [{
            "id": "sub-fixture",
            "provider": "opencode-go",
            "label": "Fixture key",
            "key": "fixture-secret",
            "enabled": true,
            "createdAt": "2026-01-01T00:00:00.000Z",
            "updatedAt": "2026-01-01T00:00:00.000Z",
        }],
    });
    std::fs::write(
        directory.join("credentials.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&document).expect("JSON")
        ),
    )
    .expect("credentials");
}

struct Fixture {
    app: Arc<App>,
    repo: PathBuf,
    state: PathBuf,
    forge_log: PathBuf,
    agent_log: PathBuf,
    _scratch: Scratch,
}

/// A dashboard this test stopped without its shutdown path. The repository
/// and state directory stay exactly as it left them, the way a killed process
/// or a replacement leaves them for the next one.
struct StoppedFixture {
    config: Config,
    #[allow(dead_code)]
    repo: PathBuf,
    #[allow(dead_code)]
    state: PathBuf,
    #[allow(dead_code)]
    forge_log: PathBuf,
    #[allow(dead_code)]
    agent_log: PathBuf,
    _scratch: Scratch,
}

impl StoppedFixture {
    /// Starts a new dashboard against the same repository and state directory.
    fn start(&self) -> Arc<App> {
        let journal = Journal::open(&self.config.state_dir, &self.config.repo_dir, 0);
        App::new(self.config.clone(), journal)
    }
}

impl Fixture {
    fn stop(self) -> StoppedFixture {
        let Fixture {
            app,
            repo,
            state,
            forge_log,
            agent_log,
            _scratch,
        } = self;
        let config = app.config().clone();
        drop(app);
        StoppedFixture {
            config,
            repo,
            state,
            forge_log,
            agent_log,
            _scratch,
        }
    }
}

fn fixture(label: &str) -> Fixture {
    fixture_with(label, |_, _| {})
}

/// Builds a fixture after `seed` writes the repository and state roots, so the
/// restore reads exactly what a stopped dashboard left behind.
fn fixture_with(label: &str, seed: impl FnOnce(&Path, &Path)) -> Fixture {
    fixture_with_agent(label, "", seed)
}

fn fixture_with_agent(label: &str, agent_extra: &str, seed: impl FnOnce(&Path, &Path)) -> Fixture {
    fixture_with_agent_env(label, agent_extra, false, "github", seed)
}

fn fixture_with_agent_env(
    label: &str,
    agent_extra: &str,
    stacking: bool,
    kind: &str,
    seed: impl FnOnce(&Path, &Path),
) -> Fixture {
    let scratch = Scratch::new(label);
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).expect("a repository");
    git(&repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "fixture\n").expect("a base file");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "fixture base"]);
    let origin = scratch.path().join("origin.git");
    let status = StdCommand::new("git")
        .args(["init", "--bare"])
        .arg(&origin)
        .output()
        .expect("git init --bare");
    assert!(status.status.success(), "the bare origin exists");
    git(
        &repo,
        &["remote", "add", "origin", origin.to_str().expect("a path")],
    );
    git(&repo, &["push", "-u", "origin", "main"]);

    let state = scratch.path().join("state");
    std::fs::create_dir_all(state.join("repo/adrs")).expect("a state root");
    write_credentials(&state);
    seed(&repo, &state);

    let forge_log = scratch.path().join("forge.log");
    // The recorded corpus enables the deterministic forge with the same
    // environment; the usage endpoints are pinned to a closed port so no peer
    // selection reaches the network.
    std::env::set_var("DEVBOARD_FLOW_FORGE", "stub");
    std::env::set_var("DEVBOARD_FLOW_FORGE_LOG", &forge_log);
    std::env::set_var("DEVBOARD_FLOW_FORGE_KIND", kind);
    std::env::set_var(
        "DEVBOARD_FLOW_FORGE_STACK",
        if stacking { "1" } else { "0" },
    );
    std::env::set_var("DEVBOARD_FLOW_WATCH_MS", "100");
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:9");
    std::env::set_var("DEVBOARD_OPENROUTER_USAGE_BASE_URL", "http://127.0.0.1:9");

    let config = Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: repo.join("adrs"),
        repo_dir: repo.clone(),
        goal_file: repo.join("GOAL.md"),
        static_dir: None,
        agent_command: stub_agent_command_with(&scratch, agent_extra),
        state_dir: state.clone(),
        allowed_hosts: Vec::new(),
        feedback: None,
    };
    let journal = Journal::open(&config.state_dir, &config.repo_dir, 0);
    let app = App::new(config, journal);
    Fixture {
        app,
        repo,
        state,
        forge_log,
        agent_log: scratch.path().join("agent.log"),
        _scratch: scratch,
    }
}

async fn send(app: &Arc<App>, conn: &Conn, command: Command) {
    app.command(conn, command).await;
}

/// The fixture writes process-wide environment variables, so its tests run one
/// at a time.
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn session_directory(fixture: &Fixture, session_id: &str) -> PathBuf {
    session_directory_at(&fixture.state, &fixture.repo, session_id)
}

fn session_directory_at(state: &Path, repo: &Path, session_id: &str) -> PathBuf {
    state
        .join("flow")
        .join(devboard::journal::repo_key(repo))
        .join(session_id)
}

fn registration_context(state: &Path, repo: &Path) -> McpContext {
    McpContext {
        repo_dir: repo.to_path_buf(),
        harness_dir: repo.join(".devboard"),
        state_dir: state.to_path_buf(),
        environment: HashMap::new(),
        dashboards: Some(Vec::new()),
    }
}

fn seed_registration_session(
    state: &Path,
    repo: &Path,
    session_id: &str,
    paths: &[&str],
) -> PathBuf {
    let directory = session_directory_at(state, repo, session_id);
    std::fs::create_dir_all(&directory).expect("a Flow session directory");
    let files: Vec<Value> = paths.iter().map(|path| json!({"path": path})).collect();
    std::fs::write(
        directory.join("request.json"),
        json!({"files": files}).to_string(),
    )
    .expect("request.json");
    directory
}

fn seed_restored_flow_session(
    repo: &Path,
    state: &Path,
    session_id: &str,
    decisions: Option<&Value>,
) -> PathBuf {
    let base = git(repo, &["rev-parse", "HEAD"]).trim().to_string();
    std::fs::write(repo.join("src/a.txt"), "a changed\n").expect("a change");
    std::fs::write(repo.join("src/b.txt"), "b changed\n").expect("a change");
    let directory = session_directory_at(state, repo, session_id);
    std::fs::create_dir_all(&directory).expect("a Flow session directory");
    std::fs::write(
        directory.join("session.json"),
        json!({
            "id": session_id,
            "version": 2,
            "worktree": repo.to_string_lossy(),
            "branch": "main",
            "status": "stopped",
            "goal": "The restored goal",
            "baseRevision": base,
        })
        .to_string(),
    )
    .expect("session.json");
    std::fs::write(directory.join("goal.md"), "The restored goal").expect("goal.md");
    if let Some(decisions) = decisions {
        std::fs::write(
            directory.join("decisions.json"),
            format!(
                "{}\n",
                serde_json::to_string_pretty(&json!({ "decisions": decisions }))
                    .expect("the stored list")
            ),
        )
        .expect("decisions.json");
    }
    directory
}

fn covered_paths(decisions: &[Value]) -> Vec<String> {
    let mut paths: Vec<String> = decisions
        .iter()
        .flat_map(|decision| decision["files"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn goal_run_directory_at(state: &Path, repo: &Path, session_id: &str) -> PathBuf {
    devboard::detached_run::detached_run_directory(state, repo, "flow-goal", session_id)
}

fn log_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

async fn wait_for_log(path: &Path, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if log_lines(path).iter().any(|line| line.contains(needle)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!(
        "timed out waiting for {needle:?} in {:?}; saw {:?}",
        path,
        log_lines(path)
    );
}

/// Ends one recorded owner with SIGKILL, the exit that writes no terminal
/// state, then waits until the kernel no longer names it.
async fn kill_owner(state: &Path, repo: &Path, session_id: &str) {
    let directory = goal_run_directory_at(state, repo, session_id);
    let owner = devboard::detached_run::read_detached_run_state(&directory)
        .and_then(|state| state.owner)
        .map(|owner| owner.pid)
        .expect("the run records its owner");
    unsafe {
        libc::kill(owner as libc::pid_t, libc::SIGKILL);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while devboard::process::live_process(owner) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(!devboard::process::live_process(owner), "the owner is gone");
}

/// One started goal interview: the Flow session, its pending question, and
/// the activity it had published by then.
async fn start_goal_interview(app: &Arc<App>, client: &mut Client) -> (String, Value, Vec<String>) {
    send(app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    client
        .wait_for("flowGoalStarted", |frame| {
            frame["type"] == "flowGoalStarted"
        })
        .await;
    let snapshot = client
        .wait_for("the goal interview snapshot", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"].is_string()
                && frame["goalCreation"].is_object()
        })
        .await;
    let session_id = snapshot["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    let question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    let activity = client
        .seen
        .iter()
        .rev()
        .find(|frame| frame["type"] == "flowSnapshot" && frame["sessionId"] == session_id.as_str())
        .and_then(|frame| frame["goalCreation"]["activity"].as_array())
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    (session_id, question, activity)
}

/// A record whose commit is longer than seven characters — the flow prompt asks
/// for at least seven — names the same checkpoint the live tick already wrote,
/// so a restart adds no second entry and the client's keyed list stays unique.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recorded_commit_longer_than_seven_characters_restores_one_checkpoint() {
    let _env = ENV_LOCK.lock().await;
    const SESSION: &str = "seeded-checkpoints";
    let mut recorded = None;
    let fixture = fixture_with("long-commit-checkpoint", |repo, state| {
        let base = git(repo, &["rev-parse", "HEAD"]).trim().to_string();
        std::fs::write(repo.join("src/recorded.txt"), "one\n").expect("a change");
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-m", "feat: the recorded unit"]);
        let hash = git(repo, &["rev-parse", "HEAD"]).trim().to_string();
        let short: String = hash.chars().take(7).collect();
        let long: String = hash.chars().take(8).collect();
        let directory = state
            .join("flow")
            .join(devboard::journal::repo_key(repo))
            .join(SESSION);
        std::fs::create_dir_all(&directory).expect("a Flow session directory");
        let stamp = "2026-01-01T00:00:00.000Z";
        // The live tick wrote the seven-character entry the view keys by; the
        // agent's own record beside it names eight characters.
        let session = json!({
            "id": SESSION,
            "version": 1,
            "worktree": repo.to_string_lossy(),
            "branch": "main",
            "status": "stopped",
            "goal": "The stored goal",
            "baseRevision": base,
            "checkpoints": [{
                "id": format!("checkpoint-{short}"),
                "timestamp": stamp,
                "summary": "feat: the recorded unit",
                "files": 1,
                "commit": short,
                "verification": "passed",
            }],
        });
        std::fs::write(directory.join("session.json"), session.to_string()).expect("session.json");
        let record = json!({
            "id": format!("checkpoint-{short}"),
            "timestamp": stamp,
            "summary": "the agent's own record",
            "files": 1,
            "commit": long,
            "verification": "passed",
        });
        std::fs::write(directory.join("checkpoints.jsonl"), format!("{record}\n"))
            .expect("checkpoints.jsonl");
        recorded = Some(short);
    });
    let short = recorded.expect("the seeded commit");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    send(&app, &client.conn, Command::GetFlow).await;
    let restored = client
        .wait_for("the restored checkpoints", |frame| {
            frame["type"] == "flowCheckpoints"
                && frame["checkpoints"]
                    .as_array()
                    .is_some_and(|checkpoints| !checkpoints.is_empty())
        })
        .await;
    let checkpoints = restored["checkpoints"].as_array().expect("checkpoints");
    assert_eq!(checkpoints.len(), 1, "{checkpoints:?}");
    assert_eq!(checkpoints[0]["commit"], short.as_str());
    assert_eq!(checkpoints[0]["id"], format!("checkpoint-{short}").as_str());

    // Ticks run every 100 ms: the commit the restored entry already names adds
    // no second checkpoint and changes no id.
    tokio::time::sleep(Duration::from_millis(500)).await;
    client.seen.clear();
    send(&app, &client.conn, Command::GetFlow).await;
    let after = client
        .wait_for("the checkpoints after a tick", |frame| {
            frame["type"] == "flowCheckpoints"
        })
        .await;
    let checkpoints = after["checkpoints"].as_array().expect("checkpoints");
    assert_eq!(checkpoints.len(), 1, "{checkpoints:?}");
    let ids: Vec<&str> = checkpoints
        .iter()
        .filter_map(|checkpoint| checkpoint["id"].as_str())
        .collect();
    assert_eq!(ids.len(), checkpoints.len(), "every checkpoint names an id");
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "checkpoint ids are unique");
}

/// The surgical-change checkbox is one session's durable choice: the snapshot
/// carries it, a second dashboard restores it, and the session directory holds
/// the directive exactly while it is on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_surgical_change_setting_belongs_to_its_session_and_reaches_the_directive() {
    let _env = ENV_LOCK.lock().await;
    const SESSION: &str = "seeded-surgical";
    let fixture = fixture_with("surgical-change", |repo, state| {
        let directory = state
            .join("flow")
            .join(devboard::journal::repo_key(repo))
            .join(SESSION);
        std::fs::create_dir_all(&directory).expect("a Flow session directory");
        let session = json!({
            "id": SESSION,
            "version": 2,
            "worktree": repo.to_string_lossy(),
            "branch": "flow/seeded",
            "status": "idle",
            "goal": "A stored goal",
        });
        std::fs::write(directory.join("session.json"), session.to_string()).expect("session.json");
    });
    let directory = session_directory(&fixture, SESSION);
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    send(&app, &client.conn, Command::GetFlow).await;
    let snapshot = client
        .wait_for("the restored snapshot", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == SESSION
                && frame["status"] == "idle"
        })
        .await;
    assert_eq!(snapshot["surgicalChange"], false);
    assert!(!directory.join("surgical-change.md").exists());

    send(
        &app,
        &client.conn,
        Command::SetFlowSurgicalChange {
            enabled: Some(json!(true)),
        },
    )
    .await;
    let checked = client
        .wait_for("the checked setting", |frame| {
            frame["type"] == "flowSnapshot" && frame["surgicalChange"] == true
        })
        .await;
    assert_eq!(checked["sessionId"], SESSION);
    let directive = std::fs::read_to_string(directory.join("surgical-change.md"))
        .expect("the surgical change directive");
    for clause in [
        "smallest modification",
        "no small refactor",
        "no large refactor",
        "no opportunistic cleanup",
        "could be done later",
        "sloppy or lower-quality",
        "architectural conventions",
    ] {
        assert!(
            directive.contains(clause),
            "{clause} is missing: {directive}"
        );
    }

    // The next dashboard restores the stored value rather than a default.
    let restarted = fixture.stop().start();
    let mut client = Client::connect(&restarted).await;
    send(&restarted, &client.conn, Command::GetFlow).await;
    let restored = client
        .wait_for("the restored setting", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == SESSION
                && frame["surgicalChange"] == true
        })
        .await;
    assert_eq!(restored["status"], "idle");

    // Unchecking stores false and leaves no directive behind.
    send(
        &restarted,
        &client.conn,
        Command::SetFlowSurgicalChange {
            enabled: Some(json!(false)),
        },
    )
    .await;
    client
        .wait_for("the unchecked setting", |frame| {
            frame["type"] == "flowSnapshot" && frame["surgicalChange"] == false
        })
        .await;
    assert!(!directory.join("surgical-change.md").exists());
}

/// The answer one decision acceptance request receives at the REST surface.
async fn patch_decision(app: &Arc<App>, id: &str, body: &str) -> (u16, Value) {
    let request = axum::http::Request::builder()
        .method("PATCH")
        .uri(format!("/flows/decisions/{id}"))
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .expect("a decision acceptance request");
    let response = devboard::rest::handle(app, request)
        .await
        .expect("the decision acceptance route");
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("the response body");
    let problem = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, problem)
}

/// The session's accepted decision signatures, in acceptance order.
fn accepted_signatures(directory: &Path) -> Vec<String> {
    let document: Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("accepted.json")).expect("accepted.json"),
    )
    .expect("accepted JSON");
    document["signatures"]
        .as_array()
        .expect("signatures")
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect()
}

/// The forge operations the stub recorded, in call order.
fn forge_operations(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).expect("a forge call"))
        .filter_map(|call| call["op"].as_str().map(str::to_string))
        .collect()
}

/// Installs a pre-receive hook in the bare origin that refuses every push
/// with `detail`, so the next checkpoint stays local.
fn refuse_pushes(origin: &Path, detail: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let hook = origin.join("hooks/pre-receive");
    std::fs::write(&hook, format!("#!/bin/sh\necho {detail} >&2\nexit 1\n"))
        .expect("a pre-receive hook");
    let mut permissions = std::fs::metadata(&hook)
        .expect("the hook's metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&hook, permissions).expect("an executable hook");
}

/// The commit the remote branch names, or `None` when it does not exist.
fn remote_tip(origin: &Path, branch: &str) -> Option<String> {
    let output = StdCommand::new("git")
        .arg("-C")
        .arg(origin)
        .args(["rev-parse", "--verify", &format!("refs/heads/{branch}")])
        .output()
        .expect("git runs");
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_goal_decisions_steering_and_conversation_round_trip() {
    let _env = ENV_LOCK.lock().await;
    // The classification this test waits for runs one analyst turn, and a
    // sibling test in this binary shortens the budget for its own run: state
    // the budget this test needs instead of inheriting whatever ran before.
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    let fixture = fixture("round-trip");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;

    // --- the goal interview
    let brief = "Ship the flow brief field.\nSeed the interview from it.";
    send(
        &app,
        &client.conn,
        Command::CreateFlowGoal {
            text: Some(json!(brief)),
        },
    )
    .await;
    let started = client
        .wait_for("flowGoalStarted", |frame| {
            frame["type"] == "flowGoalStarted"
        })
        .await;
    assert_eq!(started["type"], "flowGoalStarted");
    let snapshot = client
        .wait_for("a new session's snapshot", |frame| {
            frame["type"] == "flowSnapshot" && frame["sessionId"].is_string()
        })
        .await;
    let session_id = snapshot["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    assert_eq!(snapshot["status"], "idle");
    assert_eq!(snapshot["branch"], format!("flow/{session_id}"));
    assert!(snapshot["goalCreation"].is_object());

    // The interview asks the developer before it writes the goal.
    let goal_question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    assert_eq!(goal_question["message"], "Choose an answer");
    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(goal_question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;

    // The answered question is confirmed by a snapshot that no longer carries
    // it: the client's answer path reads exactly that frame before it drops the
    // operator's draft.
    client
        .wait_for("the answered goal question", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["goalCreation"].is_object()
                && frame["goalCreation"]["question"].is_null()
        })
        .await;

    let goal_stopped = client
        .wait_for("flowGoalStopped", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;
    assert_eq!(goal_stopped["completed"], true);
    assert!(goal_stopped["text"]
        .as_str()
        .expect("goal text")
        .starts_with("# Flow goal"));
    let directory = session_directory(&fixture, &session_id);
    assert_eq!(
        std::fs::read_to_string(directory.join("goal.md")).expect("goal.md"),
        goal_stopped["text"].as_str().expect("goal text")
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("brief.md")).expect("brief.md"),
        brief
    );

    // --- the implementation turn
    send(&app, &client.conn, Command::StartFlowImplementation).await;
    let implementation = client
        .wait_for("flowImplementationStarted", |frame| {
            frame["type"] == "flowImplementationStarted"
        })
        .await;
    assert_eq!(implementation["sessionId"], session_id);
    assert_eq!(implementation["branch"], format!("flow/{session_id}"));
    let worktree = implementation["worktree"]
        .as_str()
        .expect("the session worktree")
        .to_string();

    let stopped = client
        .wait_for("flowStopped", |frame| frame["type"] == "flowStopped")
        .await;
    assert_eq!(stopped["type"], "flowStopped");

    let decisions_frame = client
        .wait_for("two classified decisions", |frame| {
            // Frames arrive before the analyst has classified the change, so
            // wait for the reconciled concept pair instead of counting
            // whatever the first frame carried.
            frame["type"] == "flowDecisions"
                && frame["decisions"].as_array().is_some_and(|decisions| {
                    decisions.len() >= 2
                        && decisions[0]["category"] == "contract"
                        && decisions[1]["category"] == "data"
                })
        })
        .await;
    let decisions = decisions_frame["decisions"]
        .as_array()
        .expect("decisions")
        .clone();
    let first = decisions[0].clone();
    let second = decisions[1].clone();
    let first_id = first["id"].as_str().expect("a decision id").to_string();
    let second_id = second["id"].as_str().expect("a decision id").to_string();
    assert_eq!(first["category"], "contract");
    assert_eq!(second["category"], "data");
    assert_eq!(first["accepted"], false);

    // The checkpoint and verification the stub recorded reach the view, with
    // the local check that produced the verdict. A tick that sees the commit
    // before the agent's own record lands publishes the checkpoint with no
    // command, so wait for the reconciled record instead of the first frame.
    let checkpoint_frame = client
        .wait_for("the recorded checkpoint", |frame| {
            frame["type"] == "flowCheckpoints"
                && frame["checkpoints"].as_array().is_some_and(|checkpoints| {
                    checkpoints.first().is_some_and(|checkpoint| {
                        checkpoint["command"].as_str() == Some("bun test")
                    })
                })
        })
        .await;
    let checkpoint = &checkpoint_frame["checkpoints"][0];
    assert_eq!(checkpoint["command"], json!("bun test"));
    let files = checkpoint["files"]
        .as_array()
        .expect("the commit's own changed files");
    assert_eq!(files.len(), 2, "{files:?}");
    let app_file = files
        .iter()
        .find(|file| file["path"] == "src/app.txt")
        .expect("the first commit's new app file");
    assert_eq!(app_file["status"], json!("added"));
    assert!(
        app_file["diff"]
            .as_str()
            .is_some_and(|diff| diff.contains("+version 1")),
        "{app_file:?}"
    );
    assert!(
        files.iter().any(|file| file["path"] == "src/config.json"),
        "{files:?}"
    );
    assert_eq!(
        checkpoint["output"],
        json!("0 failing tests: fixture verification passed\n")
    );
    client
        .wait_for("a verification", |frame| {
            frame["type"] == "flowVerification" && frame["verification"]["status"] == "passed"
        })
        .await;
    // The pushed tip becomes a draft pull request through the injected forge.
    let draft = client
        .wait_for("a draft pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "draft"
        })
        .await;
    assert_eq!(draft["pr"]["number"], json!(7));
    // The commit now has its forge pages, and the stub reports a CI run for it.
    let linked = client
        .wait_for("a checkpoint with forge links", |frame| {
            frame["type"] == "flowCheckpoints"
                && frame["checkpoints"].as_array().is_some_and(|checkpoints| {
                    checkpoints.first().is_some_and(|checkpoint| {
                        checkpoint["ciUrl"]
                            .as_str()
                            .is_some_and(|url| !url.is_empty())
                    })
                })
        })
        .await;
    let checkpoint = &linked["checkpoints"][0];
    let commit_url = checkpoint["commitUrl"].as_str().expect("the commit URL");
    let checks_url = checkpoint["checksUrl"].as_str().expect("the checks URL");
    let ci_url = checkpoint["ciUrl"].as_str().expect("the CI URL");
    assert!(
        commit_url.starts_with("https://forge.test/acme/fixture/commit/"),
        "{commit_url}"
    );
    assert_eq!(checks_url, format!("{commit_url}/checks"));
    assert!(
        ci_url.starts_with("https://forge.test/acme/fixture/actions/runs/"),
        "{ci_url}"
    );

    // --- decision acceptance is a required boolean at the REST surface
    assert_eq!(
        accepted_signatures(&directory),
        Vec::<String>::new(),
        "a decision list starts with nothing accepted"
    );
    for body in [
        "{}",
        r#"{"accepted": "false"}"#,
        r#"{"accepted": 0}"#,
        r#"{"accepted": null}"#,
    ] {
        let (status, problem) = patch_decision(&app, &first_id, body).await;
        assert_eq!(status, 400, "PATCH {body} is refused");
        assert!(
            problem["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("accepted")),
            "the refusal names the field: {problem}"
        );
        assert_eq!(
            accepted_signatures(&directory),
            Vec::<String>::new(),
            "PATCH {body} accepts nothing"
        );
    }
    let (status, _) = patch_decision(&app, &first_id, r#"{"accepted": true}"#).await;
    assert_eq!(status, 200);
    let accepted = client
        .wait_for("an accepted decision", |frame| {
            frame["type"] == "flowDecisions"
                && frame["decisions"].as_array().is_some_and(|decisions| {
                    decisions.iter().any(|decision| {
                        decision["id"] == first_id.as_str() && decision["accepted"] == true
                    })
                })
        })
        .await;
    assert_eq!(accepted["type"], "flowDecisions");
    assert_eq!(
        accepted_signatures(&directory),
        vec![first_id.clone()],
        "an accepted decision adds the decision signature"
    );
    let (status, _) = patch_decision(&app, &first_id, r#"{"accepted": false}"#).await;
    assert_eq!(status, 200);
    assert_eq!(
        accepted_signatures(&directory),
        Vec::<String>::new(),
        "a refused decision removes the decision signature"
    );
    let (status, _) = patch_decision(&app, &first_id, r#"{"accepted": true}"#).await;
    assert_eq!(status, 200);
    assert_eq!(
        accepted_signatures(&directory),
        vec![first_id.clone()],
        "the accepted decision stays accepted for the rest of the session"
    );

    // --- decision refusal becomes a steering note with the exact sentence
    send(
        &app,
        &client.conn,
        Command::RefuseFlowDecision {
            id: Some(json!(second_id)),
            reason: Some(json!("the stored shape is wrong")),
        },
    )
    .await;
    let refused = client
        .wait_for("the refusal steering note", |frame| {
            frame["type"] == "flowSteering"
                && frame["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note["source"] == format!("decision:{second_id}").as_str())
                })
        })
        .await;
    let note = refused["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .find(|note| note["source"] == format!("decision:{second_id}").as_str())
        .expect("the refusal note");
    assert_eq!(
        note["text"],
        format!(
            "Refuse decision {second_id}: the stored shape is wrong Abandon this change and implement another solution."
        )
    );
    assert_eq!(note["status"], "new");

    // --- developer steering
    send(
        &app,
        &client.conn,
        Command::SendFlowSteering {
            text: Some(json!("Prefer the smaller shape")),
        },
    )
    .await;
    client
        .wait_for("the developer steering note", |frame| {
            frame["type"] == "flowSteering"
                && frame["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note["source"] == "developer" && note["text"] == "Prefer the smaller shape"
                    })
                })
        })
        .await;

    // --- the read-only decision conversation
    send(
        &app,
        &client.conn,
        Command::OpenFlowDecision {
            id: Some(json!(first_id)),
        },
    )
    .await;
    let conversation = client
        .wait_for("flowConversationStarted", |frame| {
            frame["type"] == "flowConversationStarted"
        })
        .await;
    assert_eq!(conversation["decisionId"], first_id.as_str());
    let question = client
        .wait_for("a conversation question", |frame| {
            frame["type"] == "flowConversationQuestion"
        })
        .await;
    assert_eq!(question["message"], "Choose an answer");
    // The peers that explain the change read the tree that holds it. The served
    // checkout does not contain the change, so a peer started there describes
    // the base revision and reports a new file as absent.
    let agent_log = std::fs::read_to_string(&fixture.agent_log).expect("the agent log");
    for line in [
        format!(
            "flow-decision {} {first_id} cwd={worktree}",
            directory.display()
        ),
        format!("flow-change {} cwd={worktree}", directory.display()),
    ] {
        assert!(
            agent_log.lines().any(|entry| entry == line),
            "the peer reads the session worktree: {line}"
        );
    }
    let question_id = question["id"].clone();
    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question_id),
            value: Some(json!("Alpha")),
            target: Some(json!("conversation")),
        },
    )
    .await;
    client
        .wait_for("the answered conversation turn", |frame| {
            frame["type"] == "flowConversationActivity" && frame["text"] == "Answer received: Alpha"
        })
        .await;

    // Three messages in one burst: the second and third arrive while the stub
    // still holds the first turn, so only a drain that claims the next message
    // and keeps the conversation busy in the same step runs them one after
    // another instead of prompting two turns on one session.
    let first_text = "Which caller observes this?";
    send(
        &app,
        &client.conn,
        Command::SendFlowConversation {
            text: Some(json!(first_text)),
        },
    )
    .await;
    client
        .wait_for("the developer message frame", |frame| {
            frame["type"] == "flowConversationMessage"
                && frame["role"] == "developer"
                && frame["text"] == first_text
        })
        .await;
    let held = format!("conversation-turn-start {first_text}");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log = std::fs::read_to_string(&fixture.agent_log).unwrap_or_default();
        if log.lines().any(|line| line == held) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the stub holds the first conversation turn"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for text in ["And the stored shape?", "And the second caller?"] {
        send(
            &app,
            &client.conn,
            Command::SendFlowConversation {
                text: Some(json!(text)),
            },
        )
        .await;
    }
    for text in [
        "Which caller observes this?",
        "And the stored shape?",
        "And the second caller?",
    ] {
        let answer = format!("Developer: {text}");
        client
            .wait_for("the conversation's answer", |frame| {
                frame["type"] == "flowConversationActivity" && frame["text"] == answer
            })
            .await;
    }
    let turns: Vec<String> = std::fs::read_to_string(&fixture.agent_log)
        .expect("the agent log")
        .lines()
        .filter(|line| line.starts_with("conversation-turn-"))
        .map(str::to_string)
        .collect();
    assert_eq!(
        turns,
        [
            "conversation-turn-start Which caller observes this?",
            "conversation-turn-end Which caller observes this?",
            "conversation-turn-start And the stored shape?",
            "conversation-turn-end And the stored shape?",
            "conversation-turn-start And the second caller?",
            "conversation-turn-end And the second caller?",
        ]
        .map(str::to_string)
    );

    send(
        &app,
        &client.conn,
        Command::SendFlowConclusion {
            text: Some(json!("The caller contract is the observable one.")),
        },
    )
    .await;
    let decisions = client
        .wait_for("the decision board section", |frame| {
            frame["type"] == "flowDecisionBoard"
                && frame["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("Decision conversation"))
        })
        .await;
    assert!(decisions["text"]
        .as_str()
        .expect("decisions text")
        .contains("The caller contract is the observable one."));
    let conclusion = client
        .wait_for("the conclusion steering note", |frame| {
            frame["type"] == "flowSteering"
                && frame["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note["source"] == format!("decision-chat:{first_id}").as_str())
                })
        })
        .await;
    let note = conclusion["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .find(|note| note["source"] == format!("decision-chat:{first_id}").as_str())
        .expect("the conclusion note");
    assert_eq!(
        note["text"],
        format!(
            "Conclusion for decision {first_id} ({}): The caller contract is the observable one.",
            first["concept"].as_str().expect("a concept")
        )
    );

    send(&app, &client.conn, Command::CloseFlowDecision).await;
    let closed = client
        .wait_for("flowConversationStopped", |frame| {
            frame["type"] == "flowConversationStopped"
        })
        .await;
    assert_eq!(closed["decisionId"], first_id.as_str());

    // --- marking the draft ready drives the injected forge
    send(
        &app,
        &client.conn,
        Command::MarkFlowPrReady { number: None },
    )
    .await;
    let live = client
        .wait_for("a live pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "live"
        })
        .await;
    assert_eq!(live["pr"]["url"], "https://forge.test/acme/fixture/pull/7");

    // --- durable files
    let session_file =
        std::fs::read_to_string(directory.join("session.json")).expect("session.json");
    let session: Value = serde_json::from_str(&session_file).expect("session JSON");
    assert_eq!(session["version"], 2);
    assert_eq!(session["id"], session_id.as_str());
    assert_eq!(session["status"], "stopped");
    assert_eq!(session["pr"]["state"], "live");
    assert_eq!(session["pr"]["number"], json!(7));
    assert!(session["accepted"]
        .as_array()
        .expect("accepted")
        .iter()
        .any(|value| value == first_id.as_str()));
    let steering_sources: Vec<String> = session["steering"]
        .as_array()
        .expect("steering")
        .iter()
        .filter_map(|note| note["source"].as_str().map(str::to_string))
        .collect();
    assert!(steering_sources.contains(&"developer".to_string()));
    assert!(steering_sources.contains(&format!("decision:{second_id}")));
    assert!(steering_sources.contains(&format!("decision-chat:{first_id}")));

    let accepted_file: Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("accepted.json")).expect("accepted.json"),
    )
    .expect("accepted JSON");
    assert!(accepted_file["signatures"]
        .as_array()
        .expect("signatures")
        .iter()
        .any(|value| value == first_id.as_str()));

    let changes: Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("changes.json")).expect("changes.json"),
    )
    .expect("changes JSON");
    let changed_paths: Vec<&str> = changes
        .as_array()
        .expect("changes")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect();
    assert!(changed_paths.contains(&"src/app.txt"));
    assert!(changed_paths.contains(&"src/config.json"));

    // The decision registration and the frame that announces it are two writes
    // from two processes: a loaded host lands the durable document after the
    // frame, and a reader that opened it mid-write sees an empty file. Wait for
    // the document the round trip asserted instead of sampling it once.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let decisions_file: Value = loop {
        let raw = std::fs::read_to_string(directory.join("decisions.json")).unwrap_or_default();
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            if value["decisions"]
                .as_array()
                .is_some_and(|decisions| decisions.len() == 2)
            {
                break value;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "decisions.json holds the two registered decisions"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(
        decisions_file["decisions"]
            .as_array()
            .expect("decisions")
            .len(),
        2
    );

    // The board document is written by the dashboard after it reads the
    // registration the MCP server wrote, so it lags the file the loop above
    // proves. Wait for the board under the same deadline instead of sampling it
    // once.
    loop {
        let raw = std::fs::read_to_string(directory.join("decision-board.md")).unwrap_or_default();
        if raw.contains("The caller contract is the observable one.") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "decision-board.md holds the registered decisions"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let steering_lines: Vec<Value> = std::fs::read_to_string(directory.join("steering.jsonl"))
        .expect("steering.jsonl")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a steering line"))
        .collect();
    assert_eq!(steering_lines.len(), 3);
    assert_eq!(
        steering_lines.last().expect("the conclusion")["source"],
        format!("decision-chat:{first_id}").as_str()
    );

    let verification: Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("verification.json")).expect("verification.json"),
    )
    .expect("verification JSON");
    assert_eq!(verification["status"], "passed");
    assert_eq!(verification["command"], "bun test");

    let checkpoints: Vec<Value> = std::fs::read_to_string(directory.join("checkpoints.jsonl"))
        .expect("checkpoints.jsonl")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a checkpoint line"))
        .collect();
    assert_eq!(checkpoints.len(), 1);

    let forge_calls: Vec<Value> = std::fs::read_to_string(&fixture.forge_log)
        .expect("the forge log")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a forge call"))
        .collect();
    let operations: Vec<&str> = forge_calls
        .iter()
        .filter_map(|call| call["op"].as_str())
        .collect();
    assert!(operations.contains(&"createDraft"));
    assert!(operations.contains(&"markReady"));
    let created = forge_calls
        .iter()
        .find(|call| call["op"] == "createDraft")
        .expect("a createDraft call");
    assert_eq!(
        created["input"]["head"],
        format!("flow/{session_id}").as_str()
    );
    assert_eq!(created["input"]["base"], "main");
    assert_eq!(created["input"]["title"], "Flow goal");

    // --- refusal paths, each with its exact sentence
    send(
        &app,
        &client.conn,
        Command::AcceptFlowDecision {
            id: Some(json!("missing")),
            accepted: Some(json!(true)),
        },
    )
    .await;
    client
        .wait_for("the stale decision refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"] == "That Flow decision is no longer current."
        })
        .await;

    send(
        &app,
        &client.conn,
        Command::RefuseFlowDecision {
            id: None,
            reason: Some(json!("no id")),
        },
    )
    .await;
    client
        .wait_for("the missing decision id refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"] == "That Flow decision is no longer current."
        })
        .await;

    send(
        &app,
        &client.conn,
        Command::SendFlowSteering {
            text: Some(json!("  ")),
        },
    )
    .await;
    client
        .wait_for("the empty steering refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"] == "A steering note needs non-empty text."
        })
        .await;

    send(&app, &client.conn, Command::CloseFlowDecision).await;
    client
        .wait_for("the closed conversation refusal", |frame| {
            frame["type"] == "flowError" && frame["message"] == "No decision conversation is open."
        })
        .await;

    send(
        &app,
        &client.conn,
        Command::SendFlowConversation {
            text: Some(json!("still there?")),
        },
    )
    .await;
    client
        .wait_for("the missing conversation refusal", |frame| {
            frame["type"] == "flowError" && frame["message"] == "No decision conversation is open."
        })
        .await;

    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(json!(1)),
            value: Some(json!("yes")),
            target: Some(json!("conversation")),
        },
    )
    .await;
    client
        .wait_for("the missing conversation question refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"] == "No pending conversation question with that id."
        })
        .await;

    send(
        &app,
        &client.conn,
        Command::DismissFlowBlocker {
            id: Some(json!("blocker-missing")),
        },
    )
    .await;
    client
        .wait_for("the missing blocker refusal", |frame| {
            frame["type"] == "flowError" && frame["message"] == "That Flow blocker does not exist."
        })
        .await;

    send(&app, &client.conn, Command::RetryFlowPr { number: None }).await;
    client
        .wait_for("the retry refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"] == "There is no failed pull request to retry."
        })
        .await;

    send(&app, &client.conn, Command::StopFlowImplementation).await;
    client
        .wait_for("the stopped implementation refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"] == "The Flow implementation is not running."
        })
        .await;

    // --- a reconnect replays the session before its own replies
    let mut reconnect = Client::connect(&app).await;
    devboard::flow_mode::replay(&app, &reconnect.conn);
    reconnect.drain();
    assert_eq!(reconnect.seen[0]["type"], "flowSnapshot");
    assert_eq!(reconnect.seen[0]["sessionId"], session_id.as_str());
    assert_eq!(reconnect.seen[0]["status"], "stopped");
    let replay_types: Vec<&str> = reconnect
        .seen
        .iter()
        .filter_map(|frame| frame.get("type").and_then(Value::as_str))
        .collect();
    assert_eq!(replay_types[0], "flowSnapshot");
    assert!(replay_types.contains(&"flowFiles"));
    assert!(replay_types.contains(&"flowDecisions"));
    assert!(replay_types.contains(&"flowSteering"));
    assert!(replay_types.contains(&"flowDecisionBoard"));
    assert!(replay_types.contains(&"flowCheckpoints"));
    assert!(replay_types.contains(&"flowVerification"));
    assert!(replay_types.contains(&"flowBlockers"));
    assert!(replay_types.contains(&"flowPr"));
    assert_eq!(session_frames(&reconnect.seen, "flowSnapshot").len(), 1);
}

/// One concept expressed by several changed files reaches the board as one
/// decision carrying all of them. A malformed verbose entry beside it is
/// dropped alone: it never collapses the concept into one decision per file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_concept_decisions_keep_every_file_of_one_concept() {
    let _env = ENV_LOCK.lock().await;
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    let fixture = fixture_with_agent("concept-decisions", "--flow-analyst-concepts", |_, _| {});
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;

    send(&app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    let question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    client
        .wait_for("flowGoalStopped", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    let implementation = client
        .wait_for("flowImplementationStarted", |frame| {
            frame["type"] == "flowImplementationStarted"
        })
        .await;
    let session_id = implementation["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    client
        .wait_for("flowStopped", |frame| frame["type"] == "flowStopped")
        .await;

    let frame = client
        .wait_for("one concept decision", |frame| {
            frame["type"] == "flowDecisions"
                && frame["decisions"].as_array().is_some_and(|decisions| {
                    decisions.len() == 1
                        && decisions[0]["category"] == "contract"
                        && decisions[0]["files"]
                            .as_array()
                            .is_some_and(|files| files.len() >= 2)
                })
        })
        .await;
    let decisions = frame["decisions"].as_array().expect("decisions").clone();
    assert_eq!(
        decisions.len(),
        1,
        "no per-file decision splits the concept"
    );
    assert_eq!(decisions[0]["concept"], "Request exclusion contract");
    assert_eq!(
        decisions[0]["summary"],
        "Introduce a feature flag to control request exclusion from audit logs."
    );
    let files: Vec<&str> = decisions[0]["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(files.contains(&"src/app.txt"), "{files:?}");
    assert!(files.contains(&"src/config.json"), "{files:?}");
    assert_eq!(decisions[0]["accepted"], false);

    // The frame, the rendered list, and decisions.json carry the same list.
    let directory = session_directory(&fixture, &session_id);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let raw = std::fs::read_to_string(directory.join("decisions.json")).unwrap_or_default();
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            if value["decisions"]
                .as_array()
                .is_some_and(|stored| stored.as_slice() == decisions.as_slice())
            {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "decisions.json holds the decision the frame published: {raw}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A classification whose turn returns no usable list is retried once on the
/// same change set. The turn is the only producer of the review list, and the
/// diff stops changing when the implementation does, so without the retry a
/// starved host leaves the change unclassified for the rest of the session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transient_analyst_failure_is_retried_on_the_settled_change_set() {
    let _env = ENV_LOCK.lock().await;
    // The failure this test injects is the invalid list, not the product's
    // timeout: a loaded host slows the turn, but the analyst budget is far
    // above it so a slow spawn can never be mistaken for the retry's cause.
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    // A loaded host can have a tick record the worktree just before the last
    // commit, and the classification that then starts on that snapshot is
    // dropped as stale before it names its failure. Hold the implementation
    // after its commit until the settled file list has reached the page, so
    // the first turn classifies exactly the change set it fails on.
    let release = Scratch::new("analyst-retry-release");
    let release_file = release.path().join("release");
    let fixture = fixture_with_agent(
        "analyst-retry",
        &format!(
            "--flow-analyst-fail-once --flow-record-wait-file={}",
            release_file.display()
        ),
        |_, _| {},
    );
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;

    send(&app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    let goal_question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(goal_question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    client
        .wait_for("flowGoalStopped", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    client
        .wait_for("flowImplementationStarted", |frame| {
            frame["type"] == "flowImplementationStarted"
        })
        .await;
    client
        .wait_for("the settled change set", |frame| {
            frame["type"] == "flowFiles"
                && frame["files"].as_array().is_some_and(|files| {
                    files.iter().any(|file| file["path"] == "src/app.txt")
                        && files.iter().any(|file| file["path"] == "src/config.json")
                })
        })
        .await;
    std::fs::write(&release_file, "").expect("the release marker");
    client
        .wait_for("flowStopped", |frame| frame["type"] == "flowStopped")
        .await;

    // The first turn answers with an invalid list, so the fallback reaches the
    // page, and one retry then classifies the change set it failed on.
    client
        .wait_for("the failed classification", |frame| {
            frame["type"] == "flowError"
                && frame["message"].as_str().is_some_and(|message| {
                    message.starts_with("The Flow analyst returned no valid decision list")
                })
        })
        .await;
    let classified = client
        .wait_for("the retried classification", |frame| {
            frame["type"] == "flowDecisions"
                && frame["decisions"].as_array().is_some_and(|decisions| {
                    decisions.len() >= 2
                        && decisions[0]["category"] == "contract"
                        && decisions[1]["category"] == "data"
                })
        })
        .await;
    let decisions = classified["decisions"]
        .as_array()
        .expect("decisions")
        .clone();
    assert_eq!(decisions[0]["category"], "contract");
    assert_eq!(decisions[1]["category"], "data");
}

/// A push the remote refused leaves the remote branch behind the worktree
/// tip, and the forge merges the branch as the remote holds it. Mark-ready and
/// merge therefore refuse an unpushed checkpoint, and the retry publishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forge_transition_refuses_a_tip_the_push_never_reached() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture("unpushed-tip");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;

    send(&app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    client
        .wait_for("flowGoalStarted", |frame| {
            frame["type"] == "flowGoalStarted"
        })
        .await;
    let snapshot = client
        .wait_for("a new session's snapshot", |frame| {
            frame["type"] == "flowSnapshot" && frame["sessionId"].is_string()
        })
        .await;
    let session_id = snapshot["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    let goal_question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(goal_question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    client
        .wait_for("flowGoalStopped", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    client
        .wait_for("flowImplementationStarted", |frame| {
            frame["type"] == "flowImplementationStarted"
        })
        .await;
    client
        .wait_for("flowStopped", |frame| frame["type"] == "flowStopped")
        .await;
    client
        .wait_for("a draft pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "draft"
        })
        .await;

    let directory = session_directory(&fixture, &session_id);
    let session: Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("session.json")).expect("session.json"),
    )
    .expect("session JSON");
    let worktree = PathBuf::from(session["worktree"].as_str().expect("a worktree"));
    let origin = fixture._scratch.path().join("origin.git");
    let hook = origin.join("hooks/pre-receive");
    let branch = format!("flow/{session_id}");

    // --- the remote refuses the next checkpoint's push
    refuse_pushes(&origin, "ready-refused");
    std::fs::write(worktree.join("src/unpushed.txt"), "one\n").expect("a checkpoint file");
    git(&worktree, &["add", "-A"]);
    git(
        &worktree,
        &["commit", "-m", "feat: the unpushed checkpoint"],
    );
    let unpushed = git(&worktree, &["rev-parse", "HEAD"]).trim().to_string();
    client
        .wait_for("the refused ready push", |frame| {
            frame["type"] == "flowError"
                && frame["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("ready-refused"))
        })
        .await;
    assert_ne!(
        remote_tip(&origin, &branch).as_deref(),
        Some(unpushed.as_str())
    );

    send(
        &app,
        &client.conn,
        Command::MarkFlowPrReady { number: None },
    )
    .await;
    let refused = client
        .wait_for("the unpushed mark-ready refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"].as_str().is_some_and(|message| {
                    message.contains(&unpushed) && message.contains("retryFlowPr")
                })
        })
        .await;
    assert!(refused["message"]
        .as_str()
        .expect("a refusal")
        .contains("marking the pull request ready"));
    assert!(!forge_operations(&fixture.forge_log).contains(&"markReady".to_string()));

    // --- the retry publishes the tip, and the same command then proceeds
    std::fs::remove_file(&hook).expect("the hook is removed");
    send(&app, &client.conn, Command::RetryFlowPr { number: None }).await;
    assert_eq!(
        remote_tip(&origin, &branch),
        Some(unpushed.clone()),
        "the retry pushed the worktree tip"
    );
    send(
        &app,
        &client.conn,
        Command::MarkFlowPrReady { number: None },
    )
    .await;
    client
        .wait_for("a live pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "live"
        })
        .await;
    assert!(forge_operations(&fixture.forge_log).contains(&"markReady".to_string()));

    // --- the same guard refuses a merge of the next unpushed checkpoint
    refuse_pushes(&origin, "merge-refused");
    std::fs::write(worktree.join("src/unpushed.txt"), "two\n").expect("a checkpoint file");
    git(&worktree, &["add", "-A"]);
    git(
        &worktree,
        &["commit", "-m", "feat: the second unpushed checkpoint"],
    );
    let second = git(&worktree, &["rev-parse", "HEAD"]).trim().to_string();
    client
        .wait_for("the refused merge push", |frame| {
            frame["type"] == "flowError"
                && frame["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("merge-refused"))
        })
        .await;
    assert_eq!(
        remote_tip(&origin, &branch),
        Some(unpushed),
        "the refused push left the remote branch behind"
    );

    send(&app, &client.conn, Command::MergeFlowPr { number: None }).await;
    let refused = client
        .wait_for("the unpushed merge refusal", |frame| {
            frame["type"] == "flowError"
                && frame["message"].as_str().is_some_and(|message| {
                    message.contains(&second) && message.contains("retryFlowPr")
                })
        })
        .await;
    assert!(refused["message"]
        .as_str()
        .expect("a refusal")
        .contains("merging the pull request"));
    assert!(
        !forge_operations(&fixture.forge_log).contains(&"merge".to_string()),
        "an unpushed tip never reaches the forge merge"
    );

    std::fs::remove_file(&hook).expect("the hook is removed");
    send(&app, &client.conn, Command::RetryFlowPr { number: None }).await;
    assert_eq!(
        remote_tip(&origin, &branch),
        Some(second.clone()),
        "the retry pushed the worktree tip"
    );
    send(&app, &client.conn, Command::MergeFlowPr { number: None }).await;
    client
        .wait_for("a merged pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "merged"
        })
        .await;
    assert!(forge_operations(&fixture.forge_log).contains(&"merge".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_flow_refusal_frames_reach_a_fresh_page() {
    let _env = ENV_LOCK.lock().await;

    let scratch = Scratch::new("socket");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(repo.join("adrs")).expect("a repository");
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let config = Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: repo.join("adrs"),
        repo_dir: repo.clone(),
        goal_file: repo.join("GOAL.md"),
        static_dir: None,
        agent_command: "true".to_string(),
        state_dir: state.clone(),
        allowed_hosts: Vec::new(),
        feedback: None,
    };
    let listener = devboard::http::bind(&config.hostname, 0)
        .await
        .expect("a listener");
    let port = listener.local_addr().expect("an address").port();
    let mut config = config;
    config.port = port;
    let journal = Journal::open(&config.state_dir, &config.repo_dir, port);
    let server = devboard::http::Server::new(config, journal);
    let running = Arc::clone(&server);
    let task = tokio::spawn(async move {
        let _ = devboard::http::serve_on(listener, running).await;
    });

    let client = reqwest::Client::new();
    let invalid = client
        .get(format!("http://127.0.0.1:{port}/not-a-contract-command"))
        .header("accept", "application/json")
        .send()
        .await
        .expect("a response");
    assert_eq!(invalid.status().as_u16(), 404);
    assert_eq!(
        invalid
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/problem+json")
    );

    let stopped = client
        .delete(format!("http://127.0.0.1:{port}/flows/implementations"))
        .header("accept", "application/json")
        .send()
        .await
        .expect("a response");
    let stopped: Value = stopped.json().await.expect("JSON");
    assert_eq!(
        stopped["frames"],
        json!([{
            "type": "flowError",
            "message": "The Flow implementation is not running.",
            "command": "stopFlowImplementation",
        }])
    );

    let opened = client
        .post(format!("http://127.0.0.1:{port}/flows/decision-opens"))
        .header("accept", "application/json")
        .json(&json!({"id": "missing"}))
        .send()
        .await
        .expect("a response");
    let opened: Value = opened.json().await.expect("JSON");
    assert_eq!(
        opened["frames"],
        json!([{
            "type": "flowError",
            "message": "No Flow session exists.",
            "command": "openFlowDecision",
        }])
    );

    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_steering_write_surfaces_a_flow_error() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture("steering-write");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;

    send(&app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    let snapshot = client
        .wait_for("a session snapshot", |frame| {
            frame["type"] == "flowSnapshot" && frame["sessionId"].is_string()
        })
        .await;
    let session_id = snapshot["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    let directory = session_directory(&fixture, &session_id);
    // A directory where the steering log belongs makes the append fail.
    std::fs::create_dir(directory.join("steering.jsonl")).expect("an unwritable steering path");

    send(
        &app,
        &client.conn,
        Command::SendFlowSteering {
            text: Some(json!("prefer a smaller configuration")),
        },
    )
    .await;
    let error = client
        .wait_for("the failed steering write", |frame| {
            frame["type"] == "flowError"
                && frame["message"].as_str().is_some_and(|message| {
                    message.starts_with("Could not record the steering note: ")
                })
        })
        .await;
    assert!(
        error["message"]
            .as_str()
            .expect("a message")
            .starts_with("Could not record the steering note: "),
        "{error}"
    );
}

/// A merged session stays on screen with its steering list, but its tick
/// returns before acknowledgements, so a note written there is never read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merged_session_refuses_a_steering_note() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture("merged-steering");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;

    send(&app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    let snapshot = client
        .wait_for("a session snapshot", |frame| {
            frame["type"] == "flowSnapshot" && frame["sessionId"].is_string()
        })
        .await;
    let session_id = snapshot["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    let directory = session_directory(&fixture, &session_id);
    let goal_question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(goal_question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    client
        .wait_for("flowGoalStopped", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    client
        .wait_for("flowStopped", |frame| frame["type"] == "flowStopped")
        .await;
    client
        .wait_for("a draft pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "draft"
        })
        .await;
    send(
        &app,
        &client.conn,
        Command::MarkFlowPrReady { number: None },
    )
    .await;
    client
        .wait_for("a live pull request", |frame| {
            frame["type"] == "flowPr" && frame["pr"]["state"] == "live"
        })
        .await;

    // A stopped implementation is still accepted: a restart reads the note at
    // its next checkpoint.
    send(
        &app,
        &client.conn,
        Command::SendFlowSteering {
            text: Some(json!("Prefer the smaller shape")),
        },
    )
    .await;
    client
        .wait_for("the stopped session's steering note", |frame| {
            frame["type"] == "flowSteering"
                && frame["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note["source"] == "developer" && note["text"] == "Prefer the smaller shape"
                    })
                })
        })
        .await;
    let before = std::fs::read_to_string(directory.join("steering.jsonl"))
        .expect("steering.jsonl")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    assert_eq!(before, 1);

    send(&app, &client.conn, Command::MergeFlowPr { number: None }).await;
    client
        .wait_for("the merged snapshot", |frame| {
            frame["type"] == "flowSnapshot" && frame["status"] == "merged"
        })
        .await;

    let expected =
        format!("Flow session {session_id} is merged, so it no longer reads steering notes.");
    send(
        &app,
        &client.conn,
        Command::SendFlowSteering {
            text: Some(json!("One last note")),
        },
    )
    .await;
    let refused = client
        .wait_for("the merged steering refusal", |frame| {
            frame["type"] == "flowError" && frame["message"] == expected.as_str()
        })
        .await;
    assert_eq!(refused["message"], expected.as_str());
    let after = std::fs::read_to_string(directory.join("steering.jsonl"))
        .expect("steering.jsonl")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    assert_eq!(after, before, "a refused note appends no line");
}

// ---------------------------------------------------------------------------
// The command adapter's GitLab draft state

/// One recorded `glab` call set and the merge request the stub keeps.
#[derive(Default)]
struct RecordedGitlab {
    calls: Vec<Vec<String>>,
    title: String,
}

/// The merge request URL the recorded `glab mr create` answers with.
const GITLAB_MR_URL: &str = "https://gitlab.test/acme/fixture/-/merge_requests/7";

/// The value one recorded call passed after `flag`.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let index = args.iter().position(|argument| argument == flag)?;
    args.get(index + 1).cloned()
}

/// A recorded `glab` runner: it answers credential resolution, and it keeps one
/// merge request whose title carries GitLab's draft marker, so the calls a
/// checkpoint makes can be read back.
fn recorded_gitlab() -> (Exec, Arc<Mutex<RecordedGitlab>>) {
    let state: Arc<Mutex<RecordedGitlab>> = Arc::new(Mutex::new(RecordedGitlab::default()));
    let inner = state.clone();
    let exec: Exec = Arc::new(
        move |command: String, args: Vec<String>, _options: ExecOptions| {
            let inner = inner.clone();
            Box::pin(async move {
                if command != "glab" {
                    return ExecResult {
                        stderr: format!("{command}: not found"),
                        code: 127,
                        ..ExecResult::default()
                    };
                }
                let mut state = inner.lock().expect("the recorded glab state");
                state.calls.push(args.clone());
                let first = args.first().map(String::as_str).unwrap_or("");
                let second = args.get(1).map(String::as_str).unwrap_or("");
                match (first, second) {
                    ("auth", "status") => ExecResult {
                        code: 0,
                        ..ExecResult::default()
                    },
                    ("api", _) if args.last().map(String::as_str) == Some("user") => ExecResult {
                        stdout: json!({"username": "alice"}).to_string(),
                        code: 0,
                        ..ExecResult::default()
                    },
                    ("api", _)
                        if args.iter().any(|argument| {
                            argument.contains("repository/commits/")
                                && argument.contains("/pipelines")
                        }) =>
                    {
                        ExecResult {
                            stdout: "https://gitlab.test/acme/fixture/-/pipelines/9\n".to_string(),
                            code: 0,
                            ..ExecResult::default()
                        }
                    }
                    ("api", _) => ExecResult {
                        stdout: json!({"permissions": {"project_access": {"access_level": 40}}})
                            .to_string(),
                        code: 0,
                        ..ExecResult::default()
                    },
                    ("mr", "create") => {
                        // GitLab itself prefixes the title of a draft MR.
                        let title = flag_value(&args, "--title").unwrap_or_default();
                        state.title = format!("{GITLAB_DRAFT_PREFIX}{title}");
                        ExecResult {
                            stdout: format!("{GITLAB_MR_URL}\n"),
                            code: 0,
                            ..ExecResult::default()
                        }
                    }
                    ("mr", "view") => ExecResult {
                        stdout: json!({
                            "title": state.title,
                            "state": "opened",
                            "web_url": GITLAB_MR_URL,
                        })
                        .to_string(),
                        code: 0,
                        ..ExecResult::default()
                    },
                    ("mr", "update") => {
                        if args.iter().any(|argument| argument == "--ready") {
                            // `--ready` is the call that clears the marker.
                            state.title = state.title.trim_start_matches("Draft: ").to_string();
                        } else if let Some(title) = flag_value(&args, "--title") {
                            state.title = title;
                        }
                        ExecResult {
                            code: 0,
                            ..ExecResult::default()
                        }
                    }
                    _ => ExecResult {
                        stderr: format!("glab {first} {second}: unexpected"),
                        code: 2,
                        ..ExecResult::default()
                    },
                }
            })
        },
    );
    (exec, state)
}

/// A transport that never runs: the command adapter's GitLab path is CLI only.
fn unreachable_transport() -> Transport {
    Arc::new(|request: HttpRequest| -> HttpFuture {
        Box::pin(async move {
            Err(HttpError::Unreachable(format!(
                "no transport for {}",
                request.url
            )))
        })
    })
}

/// Every recorded `glab mr update` call.
fn recorded_updates(state: &Arc<Mutex<RecordedGitlab>>) -> Vec<Vec<String>> {
    state
        .lock()
        .expect("the recorded glab state")
        .calls
        .iter()
        .filter(|args| {
            args.first().map(String::as_str) == Some("mr")
                && args.get(1).map(String::as_str) == Some("update")
        })
        .cloned()
        .collect()
}

/// A GitLab commit's CI link is its pipeline page, read from the commit's
/// own pipelines through `glab api`.
#[tokio::test]
async fn a_gitlab_commit_reads_its_ci_run_from_its_pipelines() {
    let scratch = Scratch::new("gitlab-ci");
    let (exec, state) = recorded_gitlab();
    let forge = CommandFlowForge::with_seams(exec, unreachable_transport(), HashMap::new(), 5_000);
    let target = ForgeTarget {
        forge: "gitlab".to_string(),
        host: "gitlab.test".to_string(),
        project: "acme/fixture".to_string(),
        base_url: None,
        stacking: false,
    };
    let url = forge
        .ci_run_url(scratch.path(), &target, "abc1234deadbeef")
        .await
        .expect("the pipeline lookup");
    assert_eq!(
        url.as_deref(),
        Some("https://gitlab.test/acme/fixture/-/pipelines/9")
    );
    let calls = state.lock().expect("the recorded glab state").calls.clone();
    let pipeline = calls
        .iter()
        .find(|args| {
            args.iter()
                .any(|argument| argument.contains("repository/commits/abc1234deadbeef/pipelines"))
        })
        .expect("the commit pipeline call");
    assert!(
        pipeline.iter().any(|argument| argument == "--jq"),
        "{pipeline:?}"
    );
}

#[tokio::test]
async fn a_gitlab_checkpoint_keeps_the_draft_prefix_until_the_ready_call() {
    let scratch = Scratch::new("gitlab-draft");
    let (exec, state) = recorded_gitlab();
    let forge = CommandFlowForge::with_seams(exec, unreachable_transport(), HashMap::new(), 5_000);
    let target = ForgeTarget {
        forge: "gitlab".to_string(),
        host: "gitlab.test".to_string(),
        project: "acme/fixture".to_string(),
        base_url: None,
        stacking: false,
    };
    let input = ForgePrInput {
        cwd: scratch.path().to_path_buf(),
        target: target.clone(),
        head: "flow/goal".to_string(),
        base: "main".to_string(),
        title: "Flow goal".to_string(),
        body: "The goal body.".to_string(),
    };

    let created = forge
        .create_draft(input.clone())
        .await
        .expect("the draft merge request");
    assert!(created.draft, "the local PR state is draft");
    assert_eq!(created.number, 7);
    let created_calls = state.lock().expect("the recorded glab state").calls.clone();
    let create = created_calls
        .iter()
        .find(|args| args.get(1).map(String::as_str) == Some("create"))
        .expect("the recorded create call");
    assert!(create.iter().any(|argument| argument == "--draft"));

    // The second checkpoint runs while the local PR state is still draft.
    forge
        .update(input.clone(), created.number)
        .await
        .expect("the checkpoint update");
    let updates = recorded_updates(&state);
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(
        flag_value(&updates[0], "--title").as_deref(),
        Some("Draft: Flow goal"),
        "{:?}",
        updates[0]
    );

    forge
        .mark_ready(scratch.path(), &target, created.number)
        .await
        .expect("the ready call");
    let updates = recorded_updates(&state);
    let ready: Vec<&Vec<String>> = updates
        .iter()
        .filter(|args| args.iter().any(|argument| argument == "--ready"))
        .collect();
    assert_eq!(ready.len(), 1, "one ready call: {updates:?}");
    assert!(
        !ready[0].iter().any(|argument| argument == "--title"),
        "the ready call sends no title: {:?}",
        ready[0]
    );
    for update in &updates {
        if update.iter().any(|argument| argument == "--ready") {
            continue;
        }
        let title = flag_value(update, "--title").expect("an update carries a title");
        assert!(
            title.starts_with(GITLAB_DRAFT_PREFIX),
            "{update:?} drops the draft prefix"
        );
    }

    // A checkpoint after the ready call sends the plain title again.
    forge
        .update(input, created.number)
        .await
        .expect("the checkpoint after ready");
    let updates = recorded_updates(&state);
    let last = updates.last().expect("the last update");
    assert_eq!(
        flag_value(last, "--title").as_deref(),
        Some("Flow goal"),
        "{last:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_goal_interview_survives_a_dashboard_restart() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture("goal-restart");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    let (session_id, question, _) = start_goal_interview(&app, &mut client).await;
    let question_id = question["id"].clone();
    let message = question["message"].clone();
    let state = fixture.state.clone();
    let repo = fixture.repo.clone();
    let log = fixture.agent_log.clone();

    // The dashboard goes away without cleanup; the next one starts on the
    // same repository and state directory.
    let stopped = fixture.stop();
    let second = stopped.start();
    let mut client = Client::connect(&second).await;
    send(&second, &client.conn, Command::GetFlow).await;
    let restored = client
        .wait_for("the restored goal interview", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == session_id.as_str()
                && frame["goalCreation"]["question"]["id"] == question_id
        })
        .await;
    assert_eq!(
        restored["goalCreation"]["question"]["message"], message,
        "the same question"
    );
    assert_eq!(restored["status"], "idle", "the session is not stopped");
    let activity = restored["goalCreation"]["activity"]
        .as_array()
        .expect("activity");
    assert!(
        activity
            .iter()
            .filter_map(Value::as_str)
            .any(|line| line.contains("Interviewing the developer")),
        "{activity:?}"
    );
    assert!(
        client
            .seen
            .iter()
            .all(|frame| frame["type"] != "flowGoalStopped"),
        "a live interview is never stopped"
    );

    // The restored answer reaches the same interview and finishes it.
    send(
        &second,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question_id),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    let stopped_frame = client
        .wait_for("the completed goal", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;
    assert_eq!(stopped_frame["completed"], true);
    let goal = stopped_frame["text"].as_str().expect("goal text");
    assert_eq!(
        std::fs::read_to_string(session_directory_at(&state, &repo, &session_id).join("goal.md"))
            .expect("goal.md"),
        goal
    );
    assert_eq!(
        log_lines(&log)
            .iter()
            .filter(|line| line.starts_with("flow-goal "))
            .count(),
        1,
        "one goal-creation interview ran"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_goal_interview_resumes_the_same_acp_session() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture("goal-resume-session");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    let (session_id, question, _) = start_goal_interview(&app, &mut client).await;
    let state = fixture.state.clone();
    let repo = fixture.repo.clone();
    let log = fixture.agent_log.clone();

    // The detached owner dies without writing a terminal state, so the next
    // dashboard meets a running record with no live owner.
    kill_owner(&state, &repo, &session_id).await;
    let stopped = fixture.stop();
    let second = stopped.start();
    let mut client = Client::connect(&second).await;
    send(&second, &client.conn, Command::GetFlow).await;
    let restored = client
        .wait_for("the restored question", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == session_id.as_str()
                && frame["goalCreation"]["question"]["id"] == question["id"]
        })
        .await;
    assert!(
        restored["goalCreation"]["activity"]
            .as_array()
            .is_some_and(|entries| entries
                .iter()
                .filter_map(Value::as_str)
                .any(|line| line.contains("Interviewing the developer"))),
        "{restored}"
    );
    wait_for_log(&log, "session-load stub-session").await;

    send(
        &second,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    let stopped_frame = client
        .wait_for("the completed goal", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;
    assert_eq!(stopped_frame["completed"], true);
    let lines = log_lines(&log);
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("session-new"))
            .count(),
        1,
        "no second ACP session was opened: {lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("session-load stub-session"))
            .count(),
        1,
        "the recorded session was loaded once: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("flow-goal-resumed") && line.contains("Alpha")),
        "the answer continued the loaded session: {lines:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_goal_interview_keeps_its_question_when_resume_fails() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture_with_agent("goal-resume-fail", "--refuse-resume=once", |_, _| {});
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    let (session_id, question, _) = start_goal_interview(&app, &mut client).await;
    let state = fixture.state.clone();
    let repo = fixture.repo.clone();
    let log = fixture.agent_log.clone();

    kill_owner(&state, &repo, &session_id).await;
    let stopped = fixture.stop();
    let second = stopped.start();
    let mut client = Client::connect(&second).await;
    send(&second, &client.conn, Command::GetFlow).await;
    let failed = client
        .wait_for("the failed resume", |frame| {
            frame["type"] == "flowSnapshot" && frame["goalCreation"]["error"].is_string()
        })
        .await;
    assert_eq!(failed["sessionId"], session_id.as_str());
    assert_eq!(failed["goalCreation"]["question"]["id"], question["id"]);
    assert!(
        failed["goalCreation"]["activity"]
            .as_array()
            .is_some_and(|entries| entries
                .iter()
                .filter_map(Value::as_str)
                .any(|line| line.contains("Interviewing the developer"))),
        "the activity is preserved: {failed}"
    );
    let error = failed["goalCreation"]["error"]
        .as_str()
        .expect("a concrete error");
    assert!(
        error.contains("could not resume OMP session stub-session"),
        "{error}"
    );
    wait_for_log(&log, "session-load-refused stub-session").await;
    assert!(
        client
            .seen
            .iter()
            .all(|frame| frame["type"] != "flowGoalStopped"),
        "a resume failure never stops the interview"
    );

    // The retry re-attempts the same session id; the question is still there.
    send(&second, &client.conn, Command::RetryFlowGoal).await;
    client
        .wait_for("the retried resume", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["goalCreation"].is_object()
                && frame["goalCreation"]["error"].is_null()
        })
        .await;
    let deadline = Instant::now() + Duration::from_secs(60);
    let loaded = loop {
        let loaded = log_lines(&log)
            .iter()
            .filter(|line| line.starts_with("session-load stub-session"))
            .count();
        if loaded >= 2 || Instant::now() >= deadline {
            break loaded;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    if loaded < 2 {
        let errors: Vec<&Value> = client
            .seen
            .iter()
            .filter(|frame| frame["type"] == "flowError")
            .collect();
        panic!(
            "the retry loaded the session again: {loaded}; errors {errors:?}; log {:?}",
            log_lines(&log)
        );
    }

    send(
        &second,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    let stopped_frame = client
        .wait_for("the completed goal", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;
    assert_eq!(stopped_frame["completed"], true);
    let lines = log_lines(&log);
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("session-new"))
            .count(),
        1,
        "no fresh interview started: {lines:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_goal_interview_never_expires_while_idle() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture("goal-idle");
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "10");
    std::env::set_var("DEVBOARD_FLOW_WATCH_MS", "10");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    let (session_id, question, _) = start_goal_interview(&app, &mut client).await;

    tokio::time::sleep(Duration::from_millis(1_500)).await;
    client.drain();
    send(&app, &client.conn, Command::GetFlow).await;
    let snapshot = client
        .wait_for("the idle interview", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == session_id.as_str()
                && frame["goalCreation"]["question"].is_object()
        })
        .await;
    assert_eq!(snapshot["status"], "idle");
    assert_eq!(snapshot["goalCreation"]["question"]["id"], question["id"]);
    assert!(
        snapshot["goalCreation"]["activity"]
            .as_array()
            .is_some_and(|entries| entries
                .iter()
                .filter_map(Value::as_str)
                .any(|line| line.contains("Interviewing the developer"))),
        "{snapshot}"
    );
    assert!(snapshot["goalCreation"]["error"].is_null());
    assert!(
        client
            .seen
            .iter()
            .all(|frame| frame["type"] != "flowError" && frame["type"] != "flowGoalStopped"),
        "no timeout or stop appears"
    );

    send(
        &app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    client
        .wait_for("the completed goal", |frame| {
            frame["type"] == "flowGoalStopped"
        })
        .await;
}

/// Starts a Flow goal and answers its one interview question, leaving the
/// session ready for an implementation start.
async fn complete_goal_interview(app: &Arc<App>, client: &mut Client) -> String {
    send(app, &client.conn, Command::CreateFlowGoal { text: None }).await;
    let snapshot = client
        .wait_for("a goal session", |frame| {
            frame["type"] == "flowSnapshot" && frame["sessionId"].is_string()
        })
        .await;
    let session_id = snapshot["sessionId"]
        .as_str()
        .expect("a session id")
        .to_string();
    let question = client
        .wait_for("the goal question", |frame| {
            frame["type"] == "flowQuestion" && frame["target"] == "goal"
        })
        .await;
    send(
        app,
        &client.conn,
        Command::FlowAnswer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            target: Some(json!("goal")),
        },
    )
    .await;
    client
        .wait_for("the completed goal", |frame| {
            frame["type"] == "flowGoalStopped" && frame["completed"] == true
        })
        .await;
    session_id
}

/// A GitHub stack belongs to the implementation: two recorded requests reach
/// the readiness view, the server creates none of its own, and the list
/// survives a dashboard restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_records_and_restores_a_stacked_github_pull_request_list() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture_with_agent_env("stacked-prs", "--flow-prs=2", true, "github", |_, _| {});
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    let session_id = complete_goal_interview(&app, &mut client).await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    let rows = client
        .wait_for("two readiness rows read from the forge", |frame| {
            frame["type"] == "flowPrs"
                && frame["prs"].as_array().is_some_and(|prs| {
                    prs.len() == 2
                        && prs.iter().all(|pr| pr["mergeable"] == "mergeable")
                        && prs[0]["checks"] == "failed"
                        && prs[1]["checks"] == "passed"
                })
        })
        .await;
    let prs = rows["prs"].as_array().expect("rows").clone();
    assert_eq!(prs[0]["number"], json!(7));
    assert_eq!(prs[1]["number"], json!(8));
    assert_eq!(prs[0]["failingChecks"], json!(["unit tests"]));
    assert_eq!(prs[1]["state"], json!("draft"));
    assert!(
        !forge_operations(&fixture.forge_log).contains(&"createDraft".to_string()),
        "the server creates no second pull request for the agent's stack"
    );

    let stopped = fixture.stop();
    drop(client);
    let app = stopped.start();
    let mut client = Client::connect(&app).await;
    devboard::flow_mode::replay(&app, &client.conn);
    let restored = client
        .wait_for("the restored stack", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == session_id.as_str()
                && frame["prs"].as_array().is_some_and(|prs| prs.len() == 2)
        })
        .await;
    assert_eq!(restored["prs"][0]["number"], json!(7));
    assert_eq!(restored["prs"][1]["number"], json!(8));
}

/// A GitHub origin without `gh stack` reports one concrete blocker and never
/// falls back to a single server-created request.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_missing_gh_stack_is_a_blocker_not_a_single_pull_request() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture_with_agent_env(
        "missing-gh-stack",
        "--flow-missing-gh-stack",
        true,
        "github",
        |_, _| {},
    );
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    complete_goal_interview(&app, &mut client).await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    client
        .wait_for("the gh stack blocker", |frame| {
            frame["type"] == "flowBlockers"
                && frame["blockers"].as_array().is_some_and(|blockers| {
                    blockers.iter().any(|blocker| {
                        blocker["text"]
                            .as_str()
                            .is_some_and(|text| text.contains("gh stack"))
                    })
                })
        })
        .await;
    let snapshot = client
        .wait_for("a stackless session", |frame| {
            frame["type"] == "flowSnapshot" && frame["status"] == "stopped"
        })
        .await;
    assert_eq!(snapshot["prs"], json!([]));
    assert!(
        !forge_operations(&fixture.forge_log).contains(&"createDraft".to_string()),
        "no silent single pull request is created"
    );
}

/// A GitLab origin keeps the server-owned single pull request and its
/// readiness row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flow_gitlab_keeps_one_server_created_pull_request() {
    let _env = ENV_LOCK.lock().await;
    let fixture = fixture_with_agent_env("gitlab-single-pr", "", false, "gitlab", |_, _| {});
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    complete_goal_interview(&app, &mut client).await;

    send(&app, &client.conn, Command::StartFlowImplementation).await;
    let row = client
        .wait_for("the server's single pull request", |frame| {
            frame["type"] == "flowPrs"
                && frame["prs"].as_array().is_some_and(|prs| {
                    prs.len() == 1
                        && prs[0]["number"] == json!(7)
                        && prs[0]["mergeable"] == "mergeable"
                })
        })
        .await;
    assert_eq!(row["prs"][0]["forge"], json!("gitlab"));
    assert!(forge_operations(&fixture.forge_log).contains(&"createDraft".to_string()));
}

#[tokio::test]
async fn a_rejected_decision_registration_writes_nothing_and_names_every_offense() {
    let _env = ENV_LOCK.lock().await;
    let scratch = Scratch::new("rejected-registration");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("a repository");
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state root");
    let directory =
        seed_registration_session(&state, &repo, "session-a", &["src/a.ts", "src/b.ts"]);
    let original = "{\n  \"decisions\": []\n}\n";
    std::fs::write(directory.join("decisions.json"), original).expect("the previous list");
    let result = call_tool(
        &registration_context(&state, &repo),
        Some(&json!("flow_decisions_register")),
        Some(&json!({
            "sessionDir": directory.to_string_lossy(),
            "decisions": [
                {
                    "category": "misc",
                    "concept": "src/a.ts",
                    "summary": "Accept it because it is easier.",
                    "files": ["src/a.ts"],
                },
                {
                    "category": "contract",
                    "concept": "Application contract",
                    "summary": "The contract changed.",
                    "files": [],
                },
                {
                    "category": "data",
                    "concept": "Stored configuration",
                    "summary": "The stored configuration changed.",
                    "files": ["src/a.ts", "src/a.ts"],
                },
                {
                    "category": "entity",
                    "concept": "Foreign file",
                    "summary": "Name a foreign path.",
                    "files": ["src/outside.ts"],
                },
            ],
        })),
    )
    .await;
    let error = result
        .get("error")
        .and_then(Value::as_str)
        .expect("the registration is refused");
    for needle in [
        "decision 1: category must be one of",
        "decision 1: concept must name",
        "decision 1: summary must be one minimal",
        "decision 2: files must name at least one",
        "decision 3: path \"src/a.ts\" is repeated",
        "decision 4: path \"src/outside.ts\" is not in request.json",
        "request.json path \"src/b.ts\" is covered by no decision",
    ] {
        assert!(error.contains(needle), "missing {needle:?} in\n{error}");
    }
    assert_eq!(
        std::fs::read(directory.join("decisions.json")).expect("the previous list"),
        original.as_bytes(),
        "a refused registration writes nothing"
    );
}

#[tokio::test]
async fn a_complete_decision_registration_is_published_unchanged() {
    let _env = ENV_LOCK.lock().await;
    let scratch = Scratch::new("accepted-registration");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("a repository");
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state root");
    let directory =
        seed_registration_session(&state, &repo, "session-a", &["src/a.ts", "src/b.ts"]);
    let decisions = json!([
        {
            "category": "contract",
            "concept": "Application contract",
            "summary": "The application's observable contract changed.",
            "files": ["src/a.ts"],
        },
        {
            "category": "data",
            "concept": "Stored configuration",
            "summary": "The stored configuration changed.",
            "files": ["src/b.ts"],
        },
    ]);
    let result = call_tool(
        &registration_context(&state, &repo),
        Some(&json!("flow_decisions_register")),
        Some(&json!({
            "sessionDir": directory.to_string_lossy(),
            "decisions": decisions,
        })),
    )
    .await;
    let value = result.get("value").expect("the registration is accepted");
    assert_eq!(value["decisions"], json!(2));
    assert!(
        value["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("decisions.json")),
        "{value:?}"
    );
    let stored: Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("decisions.json")).expect("the written list"),
    )
    .expect("decisions JSON");
    assert_eq!(stored, json!({ "decisions": decisions }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restored_fallback_list_is_analyzed_for_the_current_diff() {
    let _env = ENV_LOCK.lock().await;
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    const SESSION: &str = "restored-fallback";
    let fixture = fixture_with("restored-fallback", |repo, state| {
        let fallback = json!([
            {
                "category": "structure",
                "concept": "src/a.txt",
                "summary": "Show this file as a structure change",
                "files": ["src/a.txt"],
            },
            {
                "category": "structure",
                "concept": "src/b.txt",
                "summary": "Show this file as a structure change",
                "files": ["src/b.txt"],
            },
        ]);
        seed_restored_flow_session(repo, state, SESSION, Some(&fallback));
    });
    let directory = session_directory(&fixture, SESSION);
    let app = fixture.app.clone();
    let client = Client::connect(&app).await;
    send(&app, &client.conn, Command::GetFlow).await;
    let deadline = Instant::now() + Duration::from_secs(120);
    let decisions: Vec<Value> = loop {
        let stored = std::fs::read_to_string(directory.join("decisions.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value["decisions"].as_array().cloned())
            .unwrap_or_default();
        let analyzed = !stored.is_empty()
            && stored
                .iter()
                .all(|decision| decision["summary"] != "Show this file as a structure change")
            && covered_paths(&stored) == vec!["src/a.txt".to_string(), "src/b.txt".to_string()];
        if analyzed {
            break stored;
        }
        assert!(
            Instant::now() < deadline,
            "the restored fallback list is replaced: {stored:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(!decisions.is_empty());
    assert!(
        log_lines(&fixture.agent_log)
            .iter()
            .any(|line| line.starts_with("flow-change")),
        "the restored fallback list started an analysis: {:?}",
        log_lines(&fixture.agent_log)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restored_analyst_list_starts_no_analyst_peer() {
    let _env = ENV_LOCK.lock().await;
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    const SESSION: &str = "restored-analyst";
    let fixture = fixture_with("restored-analyst", |repo, state| {
        let decisions = json!([
            {
                "category": "contract",
                "concept": "Application contract",
                "summary": "The application's observable contract changed.",
                "files": ["src/a.txt"],
            },
            {
                "category": "data",
                "concept": "Stored configuration",
                "summary": "The stored configuration changed.",
                "files": ["src/b.txt"],
            },
        ]);
        seed_restored_flow_session(repo, state, SESSION, Some(&decisions));
    });
    let directory = session_directory(&fixture, SESSION);
    let stored_before = std::fs::read(directory.join("decisions.json")).expect("the stored list");
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    send(&app, &client.conn, Command::GetFlow).await;
    let snapshot = client
        .wait_for("the restored snapshot", |frame| {
            frame["type"] == "flowSnapshot"
                && frame["sessionId"] == SESSION
                && frame["decisions"]
                    .as_array()
                    .is_some_and(|decisions| decisions.len() == 2)
        })
        .await;
    assert_eq!(
        covered_paths(snapshot["decisions"].as_array().expect("decisions")),
        vec!["src/a.txt".to_string(), "src/b.txt".to_string()]
    );
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        !log_lines(&fixture.agent_log)
            .iter()
            .any(|line| line.starts_with("flow-change")),
        "no analyst peer starts for a restored analyst list: {:?}",
        log_lines(&fixture.agent_log)
    );
    assert_eq!(
        std::fs::read(directory.join("decisions.json")).expect("the stored list"),
        stored_before,
        "the restored list is not rewritten"
    );
}

/// Runs one stub goal interview and its implementation to the end, returning
/// the session id. The analyst runs on the settled diff that follows.
async fn run_stub_session(fixture: &Fixture, client: &mut Client) -> String {
    let session_id = complete_goal_interview(&fixture.app, client).await;
    send(&fixture.app, &client.conn, Command::StartFlowImplementation).await;
    client
        .wait_for("flowImplementationStarted", |frame| {
            frame["type"] == "flowImplementationStarted"
        })
        .await;
    client
        .wait_for("flowStopped", |frame| frame["type"] == "flowStopped")
        .await;
    session_id
}

/// The one decision the board must carry when no valid concept arrived: a
/// `structure` decision named `Unclassified changes` covering every changed
/// file, beside the notice naming the failure.
fn unclassified_decision(frame: &Value) -> Option<&Vec<Value>> {
    let decisions = frame["decisions"].as_array()?;
    if decisions.len() != 1 {
        return None;
    }
    let decision = &decisions[0];
    if decision["category"] != "structure" || decision["concept"] != "Unclassified changes" {
        return None;
    }
    Some(decisions)
}

fn decision_paths(decisions: &[Value]) -> Vec<String> {
    let mut files: Vec<String> = decisions
        .iter()
        .flat_map(|decision| decision["files"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    files.sort();
    files.dedup();
    files
}

/// An empty analyst list is no classification, never one decision per file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_analyst_list_becomes_one_unclassified_decision() {
    let _env = ENV_LOCK.lock().await;
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    let fixture = fixture_with_agent("unclassified-empty", "--flow-analyst-empty", |_, _| {});
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    let session_id = run_stub_session(&fixture, &mut client).await;

    let failure = client
        .wait_for("the classification failure", |frame| {
            frame["type"] == "flowError"
                && frame["message"].as_str().is_some_and(|message| {
                    message.starts_with("The Flow analyst returned no valid decision list")
                })
        })
        .await;
    assert!(
        failure["message"]
            .as_str()
            .expect("a failure message")
            .contains("one unclassified decision"),
        "{failure}"
    );

    let frame = client
        .wait_for("one unclassified decision", |frame| {
            frame["type"] == "flowDecisions" && unclassified_decision(frame).is_some()
        })
        .await;
    let decisions = unclassified_decision(&frame).expect("the unclassified decision");
    assert_eq!(
        decision_paths(decisions),
        vec!["src/app.txt".to_string(), "src/config.json".to_string()],
        "the one decision covers every changed file"
    );

    // No frame ever carried a decision named after a changed file.
    for frame in session_frames(&client.seen, "flowDecisions") {
        for decision in frame["decisions"].as_array().into_iter().flatten() {
            let concept = decision["concept"].as_str().unwrap_or("");
            assert!(
                !["src/app.txt", "src/config.json"].contains(&concept),
                "a file-named decision reached the board: {concept}"
            );
        }
    }

    // The published frame and decisions.json carry the same list.
    let directory = session_directory(&fixture, &session_id);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let raw = std::fs::read_to_string(directory.join("decisions.json")).unwrap_or_default();
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            if value["decisions"].as_array().is_some_and(|stored| {
                stored
                    .iter()
                    .map(|decision| decision["id"].clone())
                    .eq(decisions.iter().map(|decision| decision["id"].clone()))
            }) {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "decisions.json holds the published unclassified decision: {raw}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A malformed analyst answer is the same failure: one unclassified decision
/// carries the change, and no per-file row is ever produced.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_analyst_turn_becomes_one_unclassified_decision() {
    let _env = ENV_LOCK.lock().await;
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    let fixture = fixture_with_agent("unclassified-failed", "--flow-analyst-fail", |_, _| {});
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    run_stub_session(&fixture, &mut client).await;

    client
        .wait_for("the classification failure", |frame| {
            frame["type"] == "flowError"
                && frame["message"].as_str().is_some_and(|message| {
                    message.starts_with("The Flow analyst returned no valid decision list")
                })
        })
        .await;
    let frame = client
        .wait_for("one unclassified decision", |frame| {
            frame["type"] == "flowDecisions" && unclassified_decision(frame).is_some()
        })
        .await;
    let decisions = unclassified_decision(&frame).expect("the unclassified decision");
    assert_eq!(
        decision_paths(decisions),
        vec!["src/app.txt".to_string(), "src/config.json".to_string()]
    );
    for frame in session_frames(&client.seen, "flowDecisions") {
        for decision in frame["decisions"].as_array().into_iter().flatten() {
            let concept = decision["concept"].as_str().unwrap_or("");
            assert!(
                !["src/app.txt", "src/config.json"].contains(&concept),
                "a file-named decision reached the board: {concept}"
            );
        }
    }
}

/// Opening a stored session whose decision list is the retired per-file
/// fallback re-analyzes the current diff once, without an operator Start, and
/// never republishes a file-named row while that answer is pending.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restored_per_file_fallback_is_reclassified_once() {
    let _env = ENV_LOCK.lock().await;
    std::env::set_var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS", "300000");
    const SESSION: &str = "seeded-legacy-decisions";
    let fixture = fixture_with_agent("restore-legacy-decisions", "", |repo, state| {
        let base = git(repo, &["rev-parse", "HEAD"]).trim().to_string();
        std::fs::write(repo.join("src/app.txt"), "version 1\n").expect("a change");
        std::fs::write(repo.join("src/config.json"), "{\"version\":1}\n").expect("a change");
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-m", "checkpoint 1: fixture change"]);
        let directory = state
            .join("flow")
            .join(devboard::journal::repo_key(repo))
            .join(SESSION);
        std::fs::create_dir_all(&directory).expect("a Flow session directory");
        let session = json!({
            "id": SESSION,
            "version": 2,
            "worktree": repo.to_string_lossy(),
            "branch": "main",
            "status": "stopped",
            "goal": "The stored goal",
            "baseRevision": base,
        });
        std::fs::write(directory.join("session.json"), session.to_string()).expect("session.json");
        let decisions = json!({"decisions": [
            {
                "id": "legacy-app",
                "category": "structure",
                "concept": "src/app.txt",
                "summary": "Show this file as a structure change",
                "files": ["src/app.txt"],
                "accepted": false,
            },
            {
                "id": "legacy-config",
                "category": "structure",
                "concept": "src/config.json",
                "summary": "Show this file as a structure change",
                "files": ["src/config.json"],
                "accepted": false,
            },
        ]});
        std::fs::write(directory.join("decisions.json"), decisions.to_string())
            .expect("decisions.json");
    });
    let app = fixture.app.clone();
    let mut client = Client::connect(&app).await;
    send(&app, &client.conn, Command::GetFlow).await;

    let classified = client
        .wait_for("the re-analyzed concepts", |frame| {
            frame["type"] == "flowDecisions"
                && frame["decisions"].as_array().is_some_and(|decisions| {
                    decisions.len() == 2
                        && decisions[0]["concept"] == "Application contract"
                        && decisions[1]["concept"] == "Stored configuration"
                })
        })
        .await;
    let decisions = classified["decisions"].as_array().expect("decisions");
    for decision in decisions {
        let concept = decision["concept"].as_str().expect("a concept");
        assert!(
            !["src/app.txt", "src/config.json"].contains(&concept),
            "no decision is named after a changed file: {concept}"
        );
    }
    for frame in session_frames(&client.seen, "flowDecisions") {
        for decision in frame["decisions"].as_array().into_iter().flatten() {
            let concept = decision["concept"].as_str().unwrap_or("");
            assert!(
                !["src/app.txt", "src/config.json"].contains(&concept),
                "the retired file-named row was never republished: {concept}"
            );
        }
    }

    // The retired fallback is classified once, never once per tick.
    wait_for_log(&fixture.agent_log, "flow-change ").await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let turns = log_lines(&fixture.agent_log)
        .iter()
        .filter(|line| line.starts_with("flow-change "))
        .count();
    assert_eq!(
        turns,
        1,
        "one re-analysis, not one per tick: {:?}",
        log_lines(&fixture.agent_log)
    );
}
