//! Behavior proofs for the Goal-mode lifecycle, its lanes, a manual ADR run,
//! and the implementation reset, driven by the deterministic stub agent.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use devboard::app::{App, Conn};
use devboard::command::Command;
use devboard::config::Config;
use devboard::journal::Journal;
use devboard::providers::SaveProviderInput;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;

/// The tracker and reset tests share the process environment, so they run one
/// at a time.
fn serial() -> &'static tokio::sync::Mutex<()> {
    static LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));
    &LOCK
}

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock is after the epoch")
            .as_nanos();
        let root = common::harness_root().join(".test-tmp");
        std::fs::create_dir_all(&root).expect("scratch root exists");
        let path = root.join(format!(
            "goal-run-{label}-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).expect("scratch directory exists");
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

/// One local Gitea stub whose open issues mirror a fixture tracker file.
struct Tracker {
    base: String,
    handle: tokio::task::JoinHandle<()>,
}

impl Tracker {
    async fn start(fixture: PathBuf) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a tracker listener");
        let port = listener.local_addr().expect("a tracker address").port();
        let router = Router::new()
            .route("/api/v1/repos/owner/name/issues", get(tracker_issues))
            .with_state(fixture);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            handle,
        }
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn tracker_issues(State(fixture): State<PathBuf>) -> Json<Value> {
    let entries: Vec<Value> = std::fs::read_to_string(&fixture)
        .ok()
        .and_then(|source| serde_json::from_str(&source).ok())
        .unwrap_or_default();
    let issues: Vec<Value> = entries
        .iter()
        .filter_map(|entry| {
            let number = entry.get("number")?.as_i64()?;
            let title = entry.get("title")?.as_str()?;
            // A fixture without labels is a current epic; one that names its
            // labels or body is a legacy epic the migration still reads.
            let labels = entry
                .get("labels")
                .cloned()
                .unwrap_or_else(|| json!([{"name": "devboard:goal-mode"}]));
            let body = entry
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("An epic body.");
            Some(json!({
                "number": number,
                "title": title,
                "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
                "created_at": "2024-01-02T03:04:05Z",
                "closed_at": Value::Null,
                "state": "open",
                "body": body,
                "labels": labels,
            }))
        })
        .collect();
    Json(Value::Array(issues))
}

fn stub_command(scratch: &Scratch, arguments: &[&str]) -> String {
    let log = scratch.path().join("agent.log");
    let mut command = format!(
        "{} acp-stub --log={}",
        env!("CARGO_BIN_EXE_devboard"),
        log.display()
    );
    for argument in arguments {
        command.push(' ');
        command.push_str(argument);
    }
    command
}

fn config_at(scratch: &Scratch, command: String) -> Config {
    let root = scratch.path();
    Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: root.join("adrs"),
        repo_dir: root.to_path_buf(),
        goal_file: root.join("GOAL.md"),
        static_dir: None,
        agent_command: command,
        state_dir: root.join("state"),
        allowed_hosts: Vec::new(),
        feedback: None,
    }
}

async fn app_with(scratch: &Scratch, command: String) -> Arc<App> {
    std::fs::create_dir_all(scratch.path().join("adrs")).expect("adrs exist");
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    std::env::set_var("DEVBOARD_OPENROUTER_USAGE_BASE_URL", "http://127.0.0.1:1");
    let config = config_at(scratch, command);
    let journal = Journal::open(&config.state_dir, &config.repo_dir, 0);
    let app = App::new(config, journal);
    app.providers
        .save(SaveProviderInput {
            id: None,
            provider: Some(json!("opencode-go")),
            label: Some(json!("Fixture subscription")),
            key: Some(json!("fixture-key")),
        })
        .await
        .expect("the fixture subscription saves");
    app
}

/// A repository the lifecycle accepts: a git checkout, a goal, and one
/// managed skill.
fn prepare_repository(scratch: &Scratch, remote: Option<&str>) {
    let root = scratch.path();
    std::fs::create_dir_all(root.join("adrs")).expect("adrs exist");
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["init", "-q"])
        .status()
        .expect("git init");
    assert!(status.success(), "the fixture repository initializes");
    if let Some(remote) = remote {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["remote", "add", "origin", remote])
            .status()
            .expect("git remote add");
        assert!(status.success(), "the fixture origin exists");
    }
    std::fs::write(root.join("GOAL.md"), "# The goal\n\nShip the fixture.\n")
        .expect("goal written");
    let skill = root.join(".omp/skills/fixture-skill");
    std::fs::create_dir_all(&skill).expect("skill directory");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: fixture-skill\ndescription: A fixture skill\nmetadata:\n  \
devboard-managed: \"true\"\n  devboard-family: prepare\n---\n\nBody\n",
    )
    .expect("skill written");
}

async fn connected(app: &Arc<App>) -> (Conn, UnboundedReceiver<String>) {
    let (outbox, inbox) = tokio::sync::mpsc::unbounded_channel();
    let conn = Conn::new(outbox);
    app.register(conn.clone()).await;
    (conn, inbox)
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("a JSON frame")
}

async fn frame_matching(
    inbox: &mut UnboundedReceiver<String>,
    predicate: impl Fn(&Value) -> bool,
    millis: u64,
) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(millis);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "no frame matched before the deadline");
        let text = tokio::time::timeout(remaining, inbox.recv())
            .await
            .expect("a frame before the deadline")
            .expect("a live frame channel");
        let frame = parse(&text);
        if predicate(&frame) {
            return frame;
        }
    }
}

async fn collect_until(
    inbox: &mut UnboundedReceiver<String>,
    predicate: impl Fn(&Value) -> bool,
    millis: u64,
) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(millis);
    let mut frames = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "no frame matched before the deadline");
        let text = tokio::time::timeout(remaining, inbox.recv())
            .await
            .expect("a frame before the deadline")
            .expect("a live frame channel");
        let frame = parse(&text);
        let matched = predicate(&frame);
        frames.push(frame);
        if matched {
            return frames;
        }
    }
}

async fn until(predicate: impl Fn() -> bool, millis: u64) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(millis);
    while !predicate() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(predicate(), "the condition held before the deadline");
}

fn log_lines(scratch: &Scratch, prefix: &str) -> Vec<String> {
    let source = std::fs::read_to_string(scratch.path().join("agent.log")).unwrap_or_default();
    source
        .split('\n')
        .filter(|line| line.starts_with(prefix))
        .map(|line| line[prefix.len()..].to_string())
        .collect()
}

fn state_value(scratch: &Scratch) -> Value {
    let path = devboard::state::state_file(&scratch.path().join("state"), scratch.path());
    let source = std::fs::read_to_string(path).expect("the state file exists");
    let envelope: Value = serde_json::from_str(&source).expect("valid state JSON");
    envelope["state"].clone()
}

/// Writes one saved estimate into the state file a fresh app restores.
fn seed_estimate(scratch: &Scratch, summary: &str, percent: u64, pass: u64) {
    let state_dir = scratch.path().join("state");
    let path = devboard::state::state_file(&state_dir, scratch.path());
    std::fs::create_dir_all(path.parent().expect("the state directory path"))
        .expect("state directory");
    std::fs::write(
        &path,
        serde_json::to_string(&json!({
            "version": 1,
            "state": {
                "goalEstimate": {
                    "summary": summary,
                    "percent": percent,
                    "pass": pass,
                }
            }
        }))
        .expect("state JSON"),
    )
    .expect("state written");
}

/// Writes one estimate sentence to a file the stub reads whole, so its spaces
/// survive the whitespace-split agent command.
fn estimate_sentence(scratch: &Scratch, name: &str, text: &str) -> String {
    let path = scratch.path().join(name);
    std::fs::write(&path, text).expect("estimate sentence written");
    path.display().to_string()
}

fn has_frame(frames: &[Value], predicate: impl Fn(&Value) -> bool) -> bool {
    frames.iter().any(predicate)
}

#[tokio::test]
async fn lifecycle_starts_lanes_relays_activity_and_finishes() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("lifecycle");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 7, "title": "Epic seven", "url": "https://gitea.test/7"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[&format!("--fixture-tracker={}", tracker_file.display())],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;

    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "finished",
        25_000,
    )
    .await;

    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "lifecycleState" && frame["stage"] == "epic" && frame["pass"] == 1
        }),
        "the run is reported active before the tracker answers: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "runStarted"
                && frame["kind"] == "implementation"
                && frame["file"] == ""
                && frame["title"] == "Epic seven"
                && frame["action"] == "implementing"
        }),
        "the epic lane starts: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "activity" && frame["text"] == "Working on epic 7"
        }),
        "the lane's activity is relayed: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "laneState"
                && frame["lanes"].as_array().is_some_and(|lanes| {
                    lanes.iter().any(|lane| {
                        lane["kind"] == "implementation"
                            && lane["epic"]["number"] == 7
                            && lane["status"] == "running"
                    })
                })
                && frame["openEpics"] == 1
        }),
        "the running lane and its open epic are published: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "runStopped"
                && frame["kind"].is_null()
                && frame["resolved"] == true
                && frame["status"] == "closed"
        }),
        "the closed epic lane reports its outcome: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "runStarted" && frame["kind"] == "generation"
        }) && has_frame(&frames, |frame| {
            frame["type"] == "activity" && frame["text"] == "Choosing the next epics"
        }),
        "the refill generation pass runs: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "lifecycleState" && frame["stage"] == "epic" && frame["pass"] == 2
        }),
        "a closed epic advances the pass: {frames:?}"
    );

    let prompts = log_lines(&scratch, "prompt ");
    assert!(prompts.contains(&"/implement-next-epic 7".to_string()));
    assert!(prompts.contains(&"/epic-next".to_string()));

    until(
        || {
            let state = state_value(&scratch);
            state["lifecycleRunning"] == false && state["lifecycle"]["stage"] == "finished"
        },
        5_000,
    )
    .await;
    let state = state_value(&scratch);
    assert_eq!(state["lastLifecycle"]["stage"], "finished");
    assert!(
        state["lanes"]
            .as_array()
            .is_some_and(|lanes| lanes.iter().all(|lane| lane["status"] == "closed")),
        "every lane is closed: {state:?}"
    );
}

/// An epic filed before the label rename must not fall between the two modes:
/// Goal mode still reads it, starts its lane, and adopts the new label in the
/// implementation run.
#[tokio::test]
async fn lifecycle_reads_a_legacy_epic_before_adoption() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("legacy-epic");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 7, "title": "Legacy epic", "labels": [{"name": "epic"}]}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));
    let command = stub_command(
        &scratch,
        &[&format!("--fixture-tracker={}", tracker_file.display())],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;

    let frames = collect_until(
        &mut inbox,
        |frame| {
            frame["type"] == "runStarted"
                && frame["kind"] == "implementation"
                && frame["title"] == "Legacy epic"
        },
        20_000,
    )
    .await;
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "runStarted"
                && frame["kind"] == "implementation"
                && frame["title"] == "Legacy epic"
        }),
        "the legacy epic starts a lane: {frames:?}"
    );
    app.command(&conn, Command::StopLifecycle).await;
}

/// Aborts the test binary when a lane deadlocks the runtime, so a regression
/// fails this suite instead of hanging it. The owning test clears the flag on
/// return; only a frozen runtime leaves it set for the whole bound.
struct StallGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for StallGuard {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn stall_guard(seconds: u64) -> StallGuard {
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watch = std::sync::Arc::clone(&done);
    let _ = std::thread::Builder::new()
        .name("goal-run-stall-guard".to_string())
        .spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
            while std::time::Instant::now() < deadline {
                if watch.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            eprintln!("the goal runtime stopped scheduling: aborting the test binary");
            std::process::abort();
        });
    StallGuard(done)
}

/// A lane whose peer ends with its epic still open must park and keep the
/// dashboard answering. The refresh of that lane's epic used to take `inner`
/// twice: the `if let` scrutinee kept its guard through the body, the second
/// lock deadlocked the thread while it held `inner`, and every task that
/// needed `inner` next — the I/O driver included — stopped with it.
#[tokio::test]
async fn a_blocked_lane_parks_without_freezing_the_runtime() {
    let _guard = serial().lock().await;
    let _stall = stall_guard(30);
    let scratch = Scratch::new("lane-park");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 7, "title": "Epic seven", "url": "https://gitea.test/7"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--blocker-epic=7",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;

    collect_until(
        &mut inbox,
        |frame| frame["type"] == "runStopped" && frame["status"] == "parked",
        25_000,
    )
    .await;
    // The lane snapshot follows the stop frame; reaching it proves the runtime
    // kept scheduling after the epic refresh.
    frame_matching(
        &mut inbox,
        |frame| {
            frame["type"] == "laneState"
                && frame["lanes"].as_array().is_some_and(|lanes| {
                    lanes
                        .iter()
                        .any(|lane| lane["kind"] == "implementation" && lane["status"] == "parked")
                })
        },
        5_000,
    )
    .await;

    // The runtime still schedules: the state file records the parked lane.
    let state = state_value(&scratch);
    assert_eq!(state["lifecycleRunning"], true, "{state:?}");
    assert!(
        state["lanes"]
            .as_array()
            .is_some_and(|lanes| lanes.iter().any(|lane| lane["status"] == "parked")),
        "the parked lane survives in the durable state: {state:?}"
    );

    app.command(&conn, Command::StopLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "goal",
        10_000,
    )
    .await;
}

/// A retry starts a new lane. The attempt that ended waiting must leave the
/// lane list when that retry starts, and a stopped run must keep none, so the
/// panel never reports a superseded attempt as work that is still retrying.
#[tokio::test]
async fn a_retrying_lane_leaves_when_its_retry_starts() {
    let _guard = serial().lock().await;
    let _stall = stall_guard(60);
    let scratch = Scratch::new("lane-retrying");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 7, "title": "Epic seven", "url": "https://gitea.test/7"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));
    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--no-close",
            "--lane-delay-ms=100",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "runStopped" && frame["status"] == "retrying",
        25_000,
    )
    .await;

    // The retry is a new lane: the snapshot published for it carries only that
    // lane, never the attempt that waited.
    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "runStarted" && frame["attempt"] == 2,
        25_000,
    )
    .await;
    let snapshot = frames
        .iter()
        .rev()
        .find(|frame| frame["type"] == "laneState")
        .expect("the retry publishes its lane snapshot");
    assert!(
        snapshot["lanes"].as_array().is_some_and(|lanes| {
            lanes.len() == 1
                && lanes[0]["status"] == "running"
                && lanes.iter().all(|lane| lane["status"] != "retrying")
        }),
        "only the running retry is on screen: {snapshot:?}"
    );
    assert_eq!(snapshot["runningLanes"], 1);

    app.command(&conn, Command::StopLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "goal",
        10_000,
    )
    .await;
    let state = state_value(&scratch);
    assert!(
        state["lanes"]
            .as_array()
            .is_some_and(|lanes| lanes.iter().all(|lane| lane["status"] != "retrying")),
        "a stopped run keeps no retrying row: {state:?}"
    );
}

/// A stopped run's state can still carry a `retrying` row from an earlier
/// attempt. Restoring it must not put that row back on screen or keep it in
/// the durable state: nothing is working, so the panel shows no lane work.
#[tokio::test]
async fn a_stopped_run_restores_no_retrying_lane_rows() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("lane-restore");
    prepare_repository(&scratch, None);
    let state_dir = scratch.path().join("state");
    let path = devboard::state::state_file(&state_dir, scratch.path());
    std::fs::create_dir_all(path.parent().expect("the state directory path"))
        .expect("state directory");
    std::fs::write(
        &path,
        serde_json::to_string(&json!({
            "version": 1,
            "state": {
                "lifecycle": {"stage": "goal", "pass": 1, "work": null, "paused": false},
                "lastLifecycle": {"stage": "goal", "pass": 1, "work": null, "paused": false},
                "lifecycleRunning": false,
                "laneSequence": 1,
                "lanes": [{
                    "id": "lane-1",
                    "kind": "implementation",
                    "epic": {"number": 7, "title": "Epic seven", "url": "https://gitea.test/7"},
                    "record": null,
                    "attempt": 1,
                    "status": "retrying",
                    "activity": [],
                    "question": null,
                    "blocked": false,
                    "failure": null,
                    "retainUntil": null
                }],
                "epicStates": [],
                "parkedEpics": [],
                "knownEpics": [],
                "maxLanes": 4
            }
        }))
        .expect("state JSON"),
    )
    .expect("state written");

    let app = app_with(&scratch, stub_command(&scratch, &[])).await;
    let (conn, mut inbox) = connected(&app).await;
    app.command(&conn, Command::GetGoal).await;
    let frames = collect_until(&mut inbox, |frame| frame["type"] == "goal", 5_000).await;
    assert!(
        frames
            .iter()
            .filter(|frame| frame["type"] == "laneState")
            .all(|frame| {
                frame["lanes"]
                    .as_array()
                    .is_some_and(|lanes| lanes.iter().all(|lane| lane["status"] != "retrying"))
            }),
        "no snapshot carries the superseded retrying row: {frames:?}"
    );

    // The restore prune reaches the durable state on the next write.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let state = state_value(&scratch);
    assert!(
        state["lanes"]
            .as_array()
            .is_some_and(|lanes| lanes.iter().all(|lane| lane["status"] != "retrying")),
        "the restored state drops the row: {state:?}"
    );
}

/// The start gate reads `SKILL.md` through the same frontmatter rule as
/// `GET /skills`, so the one prepared skill counts even when an editor saved it
/// with a UTF-8 byte-order mark.
#[tokio::test]
async fn a_byte_order_marked_skill_still_starts_the_lifecycle() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("bom-skill");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 17, "title": "Epic seventeen", "url": "https://gitea.test/17"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    std::fs::remove_dir_all(scratch.path().join(".omp/skills/fixture-skill"))
        .expect("the fixture skill is replaced");
    let skill = scratch.path().join(".omp/skills/bom-skill");
    std::fs::create_dir_all(&skill).expect("skill directory");
    std::fs::write(
        skill.join("SKILL.md"),
        "\u{feff}---\nname: bom-skill\ndescription: A skill saved with a byte-order mark\n\
metadata:\n  devboard-managed: \"true\"\n  devboard-family: prepare\n---\n\nBody\n",
    )
    .expect("skill written");

    let command = stub_command(
        &scratch,
        &[&format!("--fixture-tracker={}", tracker_file.display())],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;

    let refusal = "No skills are prepared. Prepare skills before starting the lifecycle.";
    let frames = collect_until(
        &mut inbox,
        |frame| {
            (frame["type"] == "lifecycleState" && frame["stage"] == "finished")
                || (frame["type"] == "error" && frame["message"] == refusal)
        },
        25_000,
    )
    .await;
    assert!(
        !has_frame(&frames, |frame| frame["type"] == "error"
            && frame["message"] == refusal),
        "the byte-order-marked skill counts as prepared: {frames:?}"
    );
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "lifecycleState" && frame["stage"] == "finished"
        }),
        "the lifecycle runs to its end: {frames:?}"
    );
}

#[tokio::test]
async fn pause_holds_and_resume_continues_the_lifecycle() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("pause");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 11, "title": "Epic eleven", "url": "https://gitea.test/11"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--lane-delay-ms=1200",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "runStarted" && frame["kind"] == "implementation",
        10_000,
    )
    .await;

    app.command(&conn, Command::PauseLifecycle).await;
    let paused = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["paused"] == true,
        5_000,
    )
    .await;
    assert_eq!(paused["stage"], "implementation");
    let lanes = frame_matching(
        &mut inbox,
        |frame| {
            frame["type"] == "laneState"
                && frame["lanes"]
                    .as_array()
                    .is_some_and(|lanes| lanes.iter().any(|lane| lane["status"] == "paused"))
        },
        5_000,
    )
    .await;
    assert!(lanes["lanes"]
        .as_array()
        .is_some_and(|lanes| !lanes.is_empty()));

    app.command(&conn, Command::ResumeLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["paused"] == false,
        5_000,
    )
    .await;
    frame_matching(
        &mut inbox,
        |frame| {
            frame["type"] == "laneState"
                && frame["lanes"]
                    .as_array()
                    .is_some_and(|lanes| lanes.iter().any(|lane| lane["status"] == "running"))
        },
        5_000,
    )
    .await;

    collect_until(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "finished",
        30_000,
    )
    .await;
    until(|| state_value(&scratch)["lifecycleRunning"] == false, 5_000).await;
}

/// A pause accepted between the pause decision and the insert that admits a lane
/// must not leave that lane `Running` behind a SIGSTOPped peer: the lane is
/// inserted paused, resume continues it, and the run finishes. The admission
/// seam parks the generation lane before `add_lane`, so that ordering is
/// exercised rather than described.
#[tokio::test]
async fn a_lane_admitted_during_a_pause_is_resumed_with_the_run() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("admit-paused");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(&tracker_file, "[]").expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));
    std::fs::write(
        scratch.path().join("adrs/a.md"),
        "---\ntitle: Adopt the fixture decision\nstatus: proposed\n---\n\n## Decision\n\nUse it.\n",
    )
    .expect("record written");

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--questions=0",
        ],
    );
    let app = app_with(&scratch, command).await;
    devboard::goal_run::hold_admission(&app);
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    devboard::goal_run::await_admission(&app).await;

    // The pause lands while the generation lane waits before `add_lane`, so its
    // own decision sees no lane at all.
    app.command(&conn, Command::PauseLifecycle).await;
    let paused = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["paused"] == true,
        5_000,
    )
    .await;
    assert_eq!(
        paused["stage"], "epic",
        "the pause lands before the lane is admitted: {paused:?}"
    );

    devboard::goal_run::release_admission(&app);
    let admitted = frame_matching(
        &mut inbox,
        |frame| {
            frame["type"] == "laneState"
                && frame["lanes"]
                    .as_array()
                    .is_some_and(|lanes| lanes.iter().any(|lane| lane["kind"] == "generation"))
        },
        5_000,
    )
    .await;
    let lane = admitted["lanes"]
        .as_array()
        .and_then(|lanes| lanes.iter().find(|lane| lane["kind"] == "generation"))
        .unwrap_or_else(|| panic!("the generation lane is published: {admitted:?}"));
    assert_eq!(
        lane["status"], "paused",
        "a lane admitted while the run is paused is inserted paused: {admitted:?}"
    );

    app.command(&conn, Command::ResumeLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["paused"] == false,
        5_000,
    )
    .await;
    collect_until(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "finished",
        30_000,
    )
    .await;
    until(|| state_value(&scratch)["lifecycleRunning"] == false, 5_000).await;
    let state = state_value(&scratch);
    assert!(
        state["lanes"].as_array().is_some_and(|lanes| {
            lanes.iter().any(|lane| lane["kind"] == "generation")
                && lanes.iter().all(|lane| lane["status"] == "closed")
        }),
        "the admitted lane was continued and ran to its end: {state:?}"
    );
}

#[tokio::test]
async fn stop_refuses_while_idle_and_ends_a_running_lifecycle() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("stop");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 13, "title": "Epic thirteen", "url": "https://gitea.test/13"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--lane-delay-ms=1500",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StopLifecycle).await;
    let refused = frame_matching(&mut inbox, |frame| frame["type"] == "error", 5_000).await;
    assert_eq!(refused["message"], "No lifecycle run is active.");

    app.command(&conn, Command::StartLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "runStarted" && frame["kind"] == "implementation",
        10_000,
    )
    .await;

    app.command(&conn, Command::StopLifecycle).await;
    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "goal",
        5_000,
    )
    .await;
    let stopped = frames.last().expect("the goal stage frame");
    assert_eq!(stopped["paused"], false);
    let lanes = frames
        .iter()
        .find(|frame| frame["type"] == "laneState" && frame["runningLanes"] == 0)
        .expect("the lane snapshot after the stop");
    assert!(
        lanes["lanes"]
            .as_array()
            .is_some_and(|lanes| lanes.iter().any(|lane| lane["status"] == "failed")),
        "{lanes:?}"
    );

    until(
        || {
            let state = state_value(&scratch);
            state["lifecycleRunning"] == false && state["lifecycle"]["stage"] == "goal"
        },
        5_000,
    )
    .await;
}

#[tokio::test]
async fn a_lane_question_is_answered_through_its_lane() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("lane-question");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 31, "title": "Epic thirty-one", "url": "https://gitea.test/31"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--question-epic=31",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    let question = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "question" && frame["lane"].is_string(),
        15_000,
    )
    .await;
    assert_eq!(question["message"], "Choose an answer");
    let lane_id = question["lane"].as_str().expect("a lane id").to_string();

    app.command(
        &conn,
        Command::Answer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            lane: Some(json!(lane_id.clone())),
        },
    )
    .await;
    let accepted = collect_until(
        &mut inbox,
        |frame| {
            frame["type"] == "activity"
                && frame["text"] == "Answer received: Alpha"
                && frame["lane"].is_string()
        },
        10_000,
    )
    .await;
    // The accepted answer is the only thing that clears the prompt: the page
    // keeps the question and its draft until this frame names both.
    assert!(
        accepted
            .iter()
            .any(|frame| frame["type"] == "questionCleared"
                && frame["id"] == question["id"]
                && frame["lane"] == Value::String(lane_id.clone())),
        "the accepted answer clears the lane's question: {accepted:?}"
    );
    let stopped = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "runStopped" && frame["lane"] == Value::String(lane_id.clone()),
        10_000,
    )
    .await;
    assert_eq!(stopped["resolved"], true);
    assert_eq!(stopped["status"], "closed");
    collect_until(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "finished",
        30_000,
    )
    .await;
}

#[tokio::test]
async fn replay_rebuilds_the_running_lifecycle_and_its_lanes() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("replay");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 21, "title": "Epic twenty-one", "url": "https://gitea.test/21"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--lane-delay-ms=3000",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "runStarted" && frame["kind"] == "implementation",
        10_000,
    )
    .await;

    let (conn2, mut inbox2) = connected(&app).await;
    app.open(&conn2).await;
    let frames = collect_until(&mut inbox2, |frame| frame["type"] == "laneState", 5_000).await;
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "lifecycleState" && frame["stage"] == "implementation"
        }),
        "the run's stage is replayed: {frames:?}"
    );
    let lanes = frames.last().expect("the lane snapshot");
    assert_eq!(lanes["openEpics"], 1);
    assert!(
        lanes["lanes"]
            .as_array()
            .is_some_and(|lanes| lanes.iter().any(|lane| {
                lane["kind"] == "implementation"
                    && lane["epic"]["number"] == 21
                    && lane["status"] == "running"
            })),
        "the running lane is replayed: {lanes:?}"
    );

    app.command(&conn, Command::StopLifecycle).await;
    until(|| state_value(&scratch)["lifecycleRunning"] == false, 5_000).await;
}

#[tokio::test]
async fn a_manual_run_resolves_a_pending_record_with_an_answer() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("manual");
    prepare_repository(&scratch, None);
    std::fs::write(
        scratch.path().join("adrs/a.md"),
        "---\ntitle: Adopt the fixture decision\nstatus: proposed\n---\n\n## Decision\n\nUse it.\n",
    )
    .expect("record written");

    let command = stub_command(&scratch, &[]);
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartRun { file: None }).await;

    let started = frame_matching(&mut inbox, |frame| frame["type"] == "runStarted", 10_000).await;
    assert_eq!(started["manual"], true);
    assert_eq!(started["file"], "a.md");
    assert_eq!(started["title"], "Adopt the fixture decision");
    assert_eq!(started["action"], "resolving");
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "activity" && frame["text"] == "Inspecting a.md",
        5_000,
    )
    .await;
    let question = frame_matching(&mut inbox, |frame| frame["type"] == "question", 5_000).await;
    assert_eq!(question["message"], "Choose an answer");
    assert_eq!(question["options"][0]["label"], "Alpha");

    app.command(
        &conn,
        Command::Answer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            lane: None,
        },
    )
    .await;
    let accepted = collect_until(
        &mut inbox,
        |frame| frame["type"] == "activity" && frame["text"] == "Answer received: Alpha",
        5_000,
    )
    .await;
    // The manual run publishes no lane snapshot, so this frame is what proves
    // the answer landed and clears the prompt on every open page.
    assert!(
        accepted
            .iter()
            .any(|frame| frame["type"] == "questionCleared"
                && frame["id"] == question["id"]
                && frame.get("lane").is_none()),
        "the accepted answer clears the run's question: {accepted:?}"
    );

    let stopped = frame_matching(&mut inbox, |frame| frame["type"] == "runStopped", 10_000).await;
    assert_eq!(stopped["file"], "a.md");
    assert_eq!(stopped["resolved"], true);
    assert_eq!(stopped["status"], "Accepted");
    let records = frame_matching(&mut inbox, |frame| frame["type"] == "records", 5_000).await;
    assert_eq!(records["records"][0]["file"], "a.md");
    assert_eq!(records["records"][0]["status"], "Accepted");
    assert_eq!(records["records"][0]["pending"], false);
    assert_eq!(records["next"], Value::Null);

    assert_eq!(log_lines(&scratch, "answer "), vec!["Alpha".to_string()]);
    assert!(log_lines(&scratch, "prompt ")
        .iter()
        .any(|line| line.starts_with("/adr-resolve ") && line.ends_with("a.md")));
    until(
        || {
            let state = state_value(&scratch);
            state["manualRun"] == Value::Null && state["manualSequencing"] == false
        },
        5_000,
    )
    .await;

    // The interface opens no socket, so the stop broadcast reached no page.
    // The next polled read has to carry the terminal state and the last
    // activity lines, or the page keeps a finished run live.
    let (conn2, mut inbox2) = connected(&app).await;
    app.command(&conn2, Command::GetGoal).await;
    let replayed = frame_matching(&mut inbox2, |frame| frame["type"] == "runStopped", 5_000).await;
    assert_eq!(replayed["file"], "a.md");
    assert_eq!(replayed["title"], "Adopt the fixture decision");
    assert_eq!(replayed["resolved"], true);
    assert_eq!(replayed["status"], "Accepted");
    let activity: String = replayed["activity"]
        .as_array()
        .map(|lines| {
            lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("|")
        })
        .unwrap_or_default();
    assert!(
        activity.contains("Answer received: Alpha"),
        "the finished run's activity is replayed: {replayed:?}"
    );
}

#[tokio::test]
async fn a_reset_refuses_when_repo_dir_is_not_the_git_top_level() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("reset");
    std::fs::write(scratch.path().join("GOAL.md"), "# The goal\n").expect("goal written");

    let command = stub_command(&scratch, &[]);
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::ResetImplementation).await;

    let started = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "implementationResetStarted",
        5_000,
    )
    .await;
    assert_eq!(started, json!({"type": "implementationResetStarted"}));
    let error = frame_matching(&mut inbox, |frame| frame["type"] == "error", 10_000).await;
    let message = error["message"].as_str().expect("an error message");
    assert!(
        message.starts_with("Reset refused: REPO_DIR is not the repository top level."),
        "{message}"
    );
    let stopped = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "implementationResetStopped",
        5_000,
    )
    .await;
    assert_eq!(stopped["completed"], false);
    assert_eq!(state_value(&scratch)["resetActive"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_refuses_every_mutating_command_and_answers_reads() {
    let _serial = serial().lock().await;
    let scratch = Scratch::new("reset-gate");
    prepare_repository(&scratch, None);
    let app = App::new(
        config_at(&scratch, format!("{} --goal", stub_command(&scratch, &[]))),
        Journal::open(&scratch.path().join("state"), scratch.path(), 0),
    );
    let (conn, mut inbox) = connected(&app).await;
    devboard::goal_run::set_reset_active(&app, true);

    app.command(&conn, Command::GetGoal).await;
    // A reset app broadcasts its own frames; the goal answer is the frame this
    // read asked for, not whichever frame arrives first.
    let frame = frame_matching(&mut inbox, |frame| frame["type"] == "goal", 10_000).await;
    assert_eq!(frame["type"], "goal");

    app.command(&conn, Command::StartIssues).await;
    let mut refused = false;
    while let Ok(Some(text)) = tokio::time::timeout(Duration::from_millis(500), inbox.recv()).await
    {
        let frame: Value = serde_json::from_str(&text).expect("JSON");
        if frame["type"] == "error" {
            assert_eq!(frame["message"], "An implementation reset is active.");
            refused = true;
            break;
        }
    }
    assert!(refused, "a mutating command is refused during the reset");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_refusal_echoes_a_provider_changes_request_id() {
    let _serial = serial().lock().await;
    let scratch = Scratch::new("reset-gate-id");
    prepare_repository(&scratch, None);
    let app = App::new(
        config_at(&scratch, format!("{} --goal", stub_command(&scratch, &[]))),
        Journal::open(&scratch.path().join("state"), scratch.path(), 0),
    );
    let (conn, mut inbox) = connected(&app).await;
    devboard::goal_run::set_reset_active(&app, true);

    let changes = [
        Command::CreateProvider {
            request_id: Some(json!(41)),
            provider: Some(json!("openrouter")),
            label: None,
            key: Some(json!("sk-test")),
        },
        Command::SaveProvider {
            request_id: Some(json!(42)),
            id: Some(json!("subscription-1")),
            provider: Some(json!("openrouter")),
            label: None,
            key: None,
        },
        Command::DeleteProvider {
            request_id: Some(json!(43)),
            id: Some(json!("subscription-1")),
        },
        Command::SetProviderEnabled {
            request_id: Some(json!(44)),
            id: Some(json!("subscription-1")),
            enabled: Some(json!(false)),
        },
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let expected = json!(41 + index as u64);
        app.command(&conn, change).await;
        let frame = frame_matching(&mut inbox, |frame| frame["type"] == "error", 10_000).await;
        assert_eq!(frame["message"], "An implementation reset is active.");
        assert_eq!(
            frame["requestId"], expected,
            "the refusal answers under the id the page is waiting on"
        );
    }

    // A command that tracks no request answers the same frame without an id.
    app.command(&conn, Command::StartIssues).await;
    let frame = frame_matching(&mut inbox, |frame| frame["type"] == "error", 10_000).await;
    assert!(frame.get("requestId").is_none());
}

#[tokio::test]
async fn a_lifecycle_start_reports_an_unreadable_goal() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("lifecycle-unreadable-goal");
    let goal = scratch.path().join("GOAL.md");
    std::fs::create_dir(&goal).expect("a goal path that is a directory");

    let app = app_with(&scratch, stub_command(&scratch, &[])).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;

    let frame = frame_matching(&mut inbox, |frame| frame["type"] == "error", 10_000).await;
    let message = frame["message"].as_str().expect("an error message");
    assert!(
        message.starts_with(&format!("Could not read the goal at {}:", goal.display())),
        "the read failure names the path and the cause: {message}"
    );
    assert!(
        !message.contains("The goal is not set"),
        "an unreadable document is never reported as a missing goal: {message}"
    );
    // The refusal is the command's whole answer: no second error follows it and
    // no lifecycle run starts behind it.
    let mut trailing = Vec::new();
    while let Ok(Some(text)) = tokio::time::timeout(Duration::from_millis(300), inbox.recv()).await
    {
        trailing.push(parse(&text));
    }
    assert!(
        !trailing
            .iter()
            .any(|frame| frame["type"] == "error" || frame["type"] == "lifecycleState"),
        "a refused start answers exactly one error: {trailing:?}"
    );
}

fn git_in(dir: &Path, arguments: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(arguments)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {arguments:?} succeeds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completed_reset_never_broadcasts_an_unreadable_goal() {
    let _serial = serial().lock().await;
    let scratch = Scratch::new("reset-unreadable-goal");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("the fixture repository exists");
    git_in(&repo, &["init", "-q", "--initial-branch=main"]);
    git_in(&repo, &["config", "user.email", "fixture@example.test"]);
    git_in(&repo, &["config", "user.name", "Reset Fixture"]);
    git_in(&repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("README.md"), "# Fixture\n").expect("a tracked file");
    std::fs::write(repo.join("GOAL.md"), "# The goal\n").expect("goal written");
    git_in(&repo, &["add", "-A"]);
    git_in(&repo, &["commit", "-q", "-m", "chore: fixture"]);
    let origin = scratch.path().join("origin.git");
    git_in(
        &repo,
        &[
            "init",
            "-q",
            "--bare",
            origin.to_str().expect("a UTF-8 path"),
        ],
    );
    git_in(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            origin.to_str().expect("a UTF-8 path"),
        ],
    );
    git_in(&repo, &["push", "-q", "-u", "origin", "main"]);
    // The document the reset completes with is unreadable, not absent.
    std::fs::remove_file(repo.join("GOAL.md")).expect("the goal file is replaced");
    std::fs::create_dir(repo.join("GOAL.md")).expect("a goal path that is a directory");
    std::fs::write(repo.join("GOAL.md/inner.md"), "not a goal\n").expect("a fixture");

    let config = Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: repo.join("adrs"),
        repo_dir: repo.clone(),
        goal_file: repo.join("GOAL.md"),
        static_dir: None,
        agent_command: stub_command(&scratch, &[]),
        state_dir: scratch.path().join("state"),
        allowed_hosts: Vec::new(),
        feedback: None,
    };
    let app = App::new(
        config,
        Journal::open(&scratch.path().join("state"), &repo, 0),
    );
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::ResetImplementation).await;

    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "implementationResetStopped" && frame["completed"] == true,
        30_000,
    )
    .await;
    let error = frame_matching(&mut inbox, |frame| frame["type"] == "error", 10_000).await;
    let message = error["message"].as_str().expect("an error message");
    assert!(
        message.starts_with(&format!(
            "Could not read the goal at {}:",
            repo.join("GOAL.md").display()
        )),
        "the read failure names the path and the cause: {message}"
    );
    assert!(
        !frames.iter().any(|frame| {
            frame["type"] == "error" && frame["message"].as_str().unwrap_or("").contains("Reset")
        }),
        "the reset itself completed: {frames:?}"
    );
    let mut trailing = Vec::new();
    while let Ok(Some(text)) = tokio::time::timeout(Duration::from_millis(300), inbox.recv()).await
    {
        trailing.push(parse(&text));
    }
    assert!(
        !frames
            .iter()
            .chain(trailing.iter())
            .any(|frame| frame["type"] == "goal"),
        "an unreadable document is never broadcast as the goal: {trailing:?}"
    );
}

/// Collects whatever frames arrive in a window, then returns them. Used to
/// prove that a refused generation request starts no lane at all.
async fn collect_for(inbox: &mut UnboundedReceiver<String>, millis: u64) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(millis);
    let mut frames = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return frames;
        }
        match tokio::time::timeout(remaining, inbox.recv()).await {
            Ok(Some(text)) => frames.push(parse(&text)),
            _ => return frames,
        }
    }
}

fn running_implementations(state: &Value) -> usize {
    state["lanes"]
        .as_array()
        .map(|lanes| {
            lanes
                .iter()
                .filter(|lane| lane["kind"] == "implementation" && lane["status"] == "running")
                .count()
        })
        .unwrap_or(0)
}

fn frame_running_implementations(frame: &Value) -> usize {
    frame["lanes"]
        .as_array()
        .map(|lanes| {
            lanes
                .iter()
                .filter(|lane| lane["kind"] == "implementation" && lane["status"] == "running")
                .count()
        })
        .unwrap_or(0)
}

/// With more open epics than the default four-lane maximum, the lifecycle
/// never runs more than four implementation lanes at once, the extra epics
/// wait without a lane, and each starts only after a lane closes. The default
/// is visible in the durable state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lifecycle_admits_at_most_four_lanes_and_waits_open_epics() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("max-lanes");
    let tracker_file = scratch.path().join("tracker.json");
    let epics: Vec<Value> = (1..=6)
        .map(|number| {
            json!({
                "number": number,
                "title": format!("Epic {number}"),
                "url": format!("https://gitea.test/{number}")
            })
        })
        .collect();
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!(epics)).expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--lane-delay-ms=1000",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;

    // Mid-run, the durable state itself never holds more than four running
    // implementation lanes, and the two extra epics are still open.
    until(
        || {
            let state = state_value(&scratch);
            running_implementations(&state) == 4
                && state["knownEpics"]
                    .as_array()
                    .is_some_and(|known| known.len() == 6)
        },
        15_000,
    )
    .await;
    let mid_run = state_value(&scratch);
    assert_eq!(mid_run["maxLanes"], 4, "{mid_run:?}");
    assert_eq!(running_implementations(&mid_run), 4, "{mid_run:?}");

    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "lifecycleState" && frame["stage"] == "finished",
        60_000,
    )
    .await;

    let lane_states: Vec<&Value> = frames
        .iter()
        .filter(|frame| frame["type"] == "laneState")
        .collect();
    for frame in &lane_states {
        assert!(
            frame_running_implementations(frame) <= 4,
            "the lane frames never exceed the default maximum: {frame:?}"
        );
    }
    assert!(
        lane_states
            .iter()
            .any(|frame| frame_running_implementations(frame) == 4),
        "four lanes run together under the default maximum"
    );

    let started: Vec<String> = frames
        .iter()
        .filter(|frame| frame["type"] == "runStarted" && frame["kind"] == "implementation")
        .map(|frame| frame["title"].as_str().unwrap_or_default().to_string())
        .collect();
    for number in 1..=6 {
        assert!(
            started
                .iter()
                .any(|title| title == &format!("Epic {number}")),
            "every open epic is implemented: {started:?}"
        );
    }

    // The fifth and sixth epics start only after an implementation lane has
    // closed, never in the first round.
    let first_close = frames
        .iter()
        .position(|frame| {
            frame["type"] == "runStopped"
                && frame["status"] == "closed"
                && frame["title"]
                    .as_str()
                    .is_some_and(|title| title.starts_with("Epic "))
        })
        .expect("an implementation lane closes");
    for waiting in ["Epic 5", "Epic 6"] {
        let start = frames
            .iter()
            .position(|frame| {
                frame["type"] == "runStarted"
                    && frame["kind"] == "implementation"
                    && frame["title"] == waiting
            })
            .expect("a waiting epic starts");
        assert!(start > first_close, "{waiting} waited for a lane to close");
    }

    let final_state = state_value(&scratch);
    assert_eq!(final_state["maxLanes"], 4, "{final_state:?}");
    assert!(
        final_state["knownEpics"]
            .as_array()
            .is_some_and(|known| known.is_empty()),
        "the lifecycle finished with no open epics: {final_state:?}"
    );
}

/// Lowering the maximum never stops a running lane and admits no new one until
/// the running count is below it; raising it admits a waiting epic with no
/// lifecycle restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn raising_the_maximum_admits_a_waiting_epic_without_a_restart() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("max-lanes-raise");
    let tracker_file = scratch.path().join("tracker.json");
    let epics: Vec<Value> = (1..=6)
        .map(|number| {
            json!({
                "number": number,
                "title": format!("Epic {number}"),
                "url": format!("https://gitea.test/{number}")
            })
        })
        .collect();
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!(epics)).expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--lane-delay-ms=4000",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    let first = collect_until(
        &mut inbox,
        |frame| frame["type"] == "laneState" && frame["runningLanes"] == 4,
        15_000,
    )
    .await;
    assert!(
        first.iter().any(|frame| frame["type"] == "laneState"),
        "four lanes are live"
    );
    // Drain the first round's own frames; the assertions below read only what
    // the saved-limit change produced.
    let _ = collect_for(&mut inbox, 150).await;

    app.command(
        &conn,
        Command::SetGoalMaxLanes {
            max_lanes: Some(json!(1)),
        },
    )
    .await;
    let lowered = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalSettings" && frame["maxLanes"] == 1,
        5_000,
    )
    .await;
    assert_eq!(lowered["maxLanes"], 1);

    // The running lanes are not stopped by the new limit; the two waiting
    // epics start nothing while the count stays at or above it.
    let after = collect_for(&mut inbox, 500).await;
    assert_eq!(
        running_implementations(&state_value(&scratch)),
        4,
        "the four running lanes survive a lowered maximum: {after:?}"
    );
    assert!(
        !after.iter().any(|frame| {
            frame["type"] == "runStopped"
                && frame["title"]
                    .as_str()
                    .is_some_and(|title| title.starts_with("Epic "))
        }),
        "lowering the maximum stops no lane: {after:?}"
    );
    let immediate = after
        .iter()
        .filter(|frame| frame["type"] == "runStarted" && frame["kind"] == "implementation")
        .count();
    assert_eq!(
        immediate, 0,
        "no waiting epic starts above the new limit: {after:?}"
    );

    // Raising the limit admits the two waiting epics without a restart.
    app.command(
        &conn,
        Command::SetGoalMaxLanes {
            max_lanes: Some(json!(6)),
        },
    )
    .await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalSettings" && frame["maxLanes"] == 6,
        5_000,
    )
    .await;
    let raised = collect_until(
        &mut inbox,
        |frame| frame["type"] == "laneState" && frame["runningLanes"] == 6,
        10_000,
    )
    .await;
    assert!(
        has_frame(&raised, |frame| {
            frame["type"] == "laneState"
                && frame["runningLanes"] == 6
                && frame["lanes"].as_array().is_some_and(|lanes| {
                    lanes
                        .iter()
                        .any(|lane| lane["kind"] == "implementation" && lane["epic"]["number"] == 5)
                        && lanes.iter().any(|lane| {
                            lane["kind"] == "implementation" && lane["epic"]["number"] == 6
                        })
                })
        }),
        "the waiting epics start when the maximum is raised: {raised:?}"
    );

    app.command(&conn, Command::StopLifecycle).await;
}

/// At the saved maximum no generation lane starts; below it the same request
/// starts one. The gate is the live lane count in the goal-run state.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_epic_generation_pass_above_the_maximum_starts_no_lane() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("max-lanes-generation");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(
        &tracker_file,
        serde_json::to_string(&json!([
            {"number": 7, "title": "Epic seven", "url": "https://gitea.test/7"},
            {"number": 8, "title": "Epic eight", "url": "https://gitea.test/8"}
        ]))
        .expect("tracker JSON"),
    )
    .expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--lane-delay-ms=5000",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(
        &conn,
        Command::SetGoalMaxLanes {
            max_lanes: Some(json!(2)),
        },
    )
    .await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalSettings" && frame["maxLanes"] == 2,
        5_000,
    )
    .await;

    app.command(&conn, Command::StartLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "laneState" && frame["runningLanes"] == 2,
        15_000,
    )
    .await;

    devboard::goal_run::request_generation_for_test(&app);
    let at_max = collect_for(&mut inbox, 750).await;
    assert!(
        !at_max
            .iter()
            .any(|frame| frame["type"] == "runStarted" && frame["kind"] == "generation"),
        "a generation pass at the maximum starts no lane: {at_max:?}"
    );

    app.command(
        &conn,
        Command::SetGoalMaxLanes {
            max_lanes: Some(json!(3)),
        },
    )
    .await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalSettings" && frame["maxLanes"] == 3,
        5_000,
    )
    .await;

    devboard::goal_run::request_generation_for_test(&app);
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "runStarted" && frame["kind"] == "generation",
        10_000,
    )
    .await;

    app.command(&conn, Command::StopLifecycle).await;
}

/// The saved maximum starts at four, refuses zero, negatives, fractions, and
/// empty input, persists in the goal-run durable state, and a replacement
/// dashboard reading that state reports it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saving_the_maximum_refuses_invalid_values_and_restores() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("max-lanes-save");
    prepare_repository(&scratch, None);
    let app = app_with(&scratch, stub_command(&scratch, &[])).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::GetGoal).await;
    let initial = frame_matching(&mut inbox, |frame| frame["type"] == "goal", 5_000).await;
    assert_eq!(initial["maxLanes"], 4, "the default is four lanes");

    app.command(
        &conn,
        Command::SetGoalMaxLanes {
            max_lanes: Some(json!(6)),
        },
    )
    .await;
    let saved = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalSettings" && frame["maxLanes"] == 6,
        5_000,
    )
    .await;
    assert_eq!(saved["maxLanes"], 6);
    assert_eq!(state_value(&scratch)["maxLanes"], 6);

    for invalid in [
        Some(json!(0)),
        Some(json!(-1)),
        Some(json!(2.5)),
        Some(json!("")),
        None,
    ] {
        app.command(&conn, Command::SetGoalMaxLanes { max_lanes: invalid })
            .await;
        let error = frame_matching(&mut inbox, |frame| frame["type"] == "error", 5_000).await;
        let message = error["message"].as_str().expect("an error message");
        assert!(
            message.contains("whole number of at least 1"),
            "the refusal names the rule: {message}"
        );
        assert_eq!(
            state_value(&scratch)["maxLanes"],
            6,
            "a refused value leaves the saved maximum in effect"
        );
    }

    // A replacement dashboard restores the same state directory and reports
    // the saved number instead of the default.
    let replacement = app_with(&scratch, stub_command(&scratch, &[])).await;
    let (second_conn, mut second_inbox) = connected(&replacement).await;
    replacement.command(&second_conn, Command::GetGoal).await;
    let restored = frame_matching(&mut second_inbox, |frame| frame["type"] == "goal", 5_000).await;
    assert_eq!(restored["maxLanes"], 6, "the saved maximum restores");
}

/* ------------------------------------------------------------------------ */
/* The goal surface's deploy status                                          */
/* ------------------------------------------------------------------------ */

/// The newest Deploy on main snapshot the app broadcast.
fn latest_deploy(inbox: &mut UnboundedReceiver<String>) -> Value {
    let mut latest = None;
    while let Ok(text) = inbox.try_recv() {
        let frame: Value = parse(&text);
        if frame.get("type").and_then(Value::as_str) != Some("agentsState") {
            continue;
        }
        if let Some(deploy) = frame
            .get("agents")
            .and_then(Value::as_array)
            .and_then(|agents| {
                agents
                    .iter()
                    .find(|agent| agent.get("id").and_then(Value::as_str) == Some("deploy-on-main"))
            })
            .cloned()
        {
            latest = Some(deploy);
        }
    }
    latest.expect("a Deploy on main snapshot")
}

#[tokio::test]
async fn the_goal_surface_reports_a_pending_deploy_and_its_blocking_cause() {
    let scratch = Scratch::new("deploy-surface");
    let command = stub_command(&scratch, &[]);
    prepare_repository(&scratch, None);
    let root = scratch.path().to_path_buf();
    let git = |args: &[&str]| -> String {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["-c", "user.name=Goal Fixture"])
            .args(["-c", "user.email=fixture@example.test"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
    std::fs::write(root.join("README.md"), "seed\n").expect("a seed file");
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "seed"]);
    let main = git(&["rev-parse", "refs/heads/main"]);
    git(&["checkout", "--quiet", "-b", "landed-tip"]);
    std::fs::write(root.join("landed.md"), "landed\n").expect("a landed file");
    git(&["add", "--all"]);
    git(&["commit", "--quiet", "-m", "feat: landed"]);
    let tip = git(&["rev-parse", "refs/heads/landed-tip"]);
    git(&["checkout", "--quiet", "main"]);
    assert_eq!(git(&["rev-parse", "refs/heads/main"]), main);

    let state = root.join("state");
    devboard::integrated_tip::record(&state, &root, &tip, 1_700_000_000_000)
        .expect("the integrated tip record");
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let pending = latest_deploy(&mut inbox);
    assert_eq!(pending["pending"], json!(1), "{pending}");
    assert_eq!(pending["error"], Value::Null);

    // A failed run for the same tip is a blocked deploy: the surface names the
    // cause, reports nothing pending, and lists no live run.
    let directory = devboard::workers::deploy_on_main::deploy_directory(&state);
    std::fs::create_dir_all(directory.join("workers/unknown")).expect("a worker directory");
    let worktree = devboard::workers::deploy_on_main::deploy_worktree_path(&root);
    let deploy_state = json!({
        "version": 1,
        "repo": root.to_string_lossy(),
        "root": root.to_string_lossy(),
        "updatedAt": "2026-12-01T00:00:01.000Z",
        "activity": ["deploy run run-1 failed"],
        "runs": [{
            "version": 1,
            "id": "run-1",
            "startedAt": "2026-12-01T00:00:00.000Z",
            "endedAt": "2026-12-01T00:00:01.000Z",
            "state": "failed",
            "commit": tip,
            "worktree": worktree.to_string_lossy(),
            "detail": "the host deploy failed: exit 1",
            "peer": null,
            "commits": 1,
        }],
        "issues": [],
        "issuedCommits": [tip],
        "lastCommit": tip,
    });
    std::fs::write(directory.join("state.json"), format!("{deploy_state}\n"))
        .expect("a blocked deploy state");
    let worker = json!({
        "version": 1,
        "pid": 424242,
        "startTicks": null,
        "startedAt": "2026-12-01T00:00:00.000Z",
        "root": root.to_string_lossy(),
        "stateDir": state.to_string_lossy(),
        "lifecycle": "failed",
        "enabled": false,
        "paused": false,
        "harnessVersion": null,
        "argv": ["devboard", "worker", "deploy-on-main"],
        "lastRunAt": "2026-12-01T00:00:01.000Z",
        "lastError": "the host deploy failed: exit 1",
        "notice": null,
        "activeRun": null,
        "baseline": main,
        "updatedAt": "2026-12-01T00:00:01.000Z",
    });
    std::fs::write(
        directory.join("workers/unknown/worker.json"),
        format!("{worker}\n"),
    )
    .expect("a blocked worker record");

    // A fresh dashboard process computes the projection from the new state
    // instead of serving this process's cached one.
    let blocked_app = app_with(&scratch, stub_command(&scratch, &[])).await;
    let (blocked_conn, mut blocked_inbox) = connected(&blocked_app).await;
    devboard::agents_mode::replay(&blocked_app, &blocked_conn);
    let blocked = latest_deploy(&mut blocked_inbox);
    let error = blocked["error"].as_str().unwrap_or_default();
    assert!(error.contains("the host deploy failed"), "{blocked}");
    assert_eq!(blocked["pending"], json!(0), "{blocked}");
    assert!(
        blocked["deploys"]
            .as_array()
            .expect("a deploys array")
            .iter()
            .all(|row| row["state"] != "running"),
        "no active run: {blocked}"
    );
}

/* ------------------------------------------------------------------------ */
/* The goal completeness estimate                                           */
/* ------------------------------------------------------------------------ */

/// A generation pass that files no epic still reports one estimate; the pair
/// is stored, persisted, and replayed to a new connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_zero_epic_generation_pass_stores_and_replays_one_estimate() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("estimate-zero-epic");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(&tracker_file, "[]\n").expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let sentence = estimate_sentence(
        &scratch,
        "estimate.txt",
        "About a quarter of the goal is delivered.",
    );
    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            &format!("--goal-estimate-file={sentence}"),
            "--goal-percent=25",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    let estimate = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 25,
        25_000,
    )
    .await;
    assert_eq!(
        estimate["estimate"]["summary"],
        "About a quarter of the goal is delivered."
    );
    assert_eq!(estimate["estimate"]["pass"], 1, "{estimate:?}");

    until(
        || state_value(&scratch)["goalEstimate"]["percent"] == 25,
        5_000,
    )
    .await;

    // A replacement dashboard restores the same pair from the state file.
    let replacement = app_with(&scratch, stub_command(&scratch, &[])).await;
    let (second_conn, mut second_inbox) = connected(&replacement).await;
    replacement.command(&second_conn, Command::GetGoal).await;
    let replayed = frame_matching(
        &mut second_inbox,
        |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 25,
        5_000,
    )
    .await;
    assert_eq!(
        replayed["estimate"]["summary"],
        "About a quarter of the goal is delivered."
    );
    assert_eq!(replayed["estimate"]["pass"], 1);
}

/// A later pass may report a lower number, and the page receives it as
/// reported. A pass that fails afterwards leaves that pair in place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lower_estimate_replaces_a_higher_one_and_a_failed_pass_keeps_it() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("estimate-lower");
    let tracker_file = scratch.path().join("tracker.json");
    std::fs::write(&tracker_file, "[]\n").expect("tracker written");
    let tracker = Tracker::start(tracker_file.clone()).await;
    std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
    prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

    let first = estimate_sentence(
        &scratch,
        "estimate-first.txt",
        "About a quarter of the goal is delivered.",
    );
    let next = estimate_sentence(
        &scratch,
        "estimate-next.txt",
        "Less of the goal is delivered than the last pass said.",
    );
    let command = stub_command(
        &scratch,
        &[
            &format!("--fixture-tracker={}", tracker_file.display()),
            "--generate-epic=7:Epic seven",
            "--generate-epic-next=8:Epic eight",
            "--generation-budget=2",
            &format!("--goal-estimate-file={first}"),
            "--goal-percent=25",
            &format!("--goal-estimate-next-file={next}"),
            "--goal-percent-next=15",
            "--fail-generation-after=2",
        ],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::StartLifecycle).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 25,
        25_000,
    )
    .await;
    let lower = frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 15,
        25_000,
    )
    .await;
    assert_eq!(lower["estimate"]["pass"], 2, "{lower:?}");
    assert_eq!(
        lower["estimate"]["summary"],
        "Less of the goal is delivered than the last pass said."
    );

    until(
        || !log_lines(&scratch, "generation-failed ").is_empty(),
        25_000,
    )
    .await;

    // The failed pass published no estimate, so the last good pair stands.
    let state = state_value(&scratch);
    assert_eq!(state["goalEstimate"]["percent"], 15, "{state:?}");
    assert_eq!(state["goalEstimate"]["pass"], 2, "{state:?}");
    assert_eq!(
        state["goalEstimate"]["summary"],
        "Less of the goal is delivered than the last pass said."
    );

    let mut estimates = Vec::new();
    while let Ok(text) = inbox.try_recv() {
        let frame = parse(&text);
        if frame["type"] == "goalEstimate" {
            estimates.push(frame);
        }
    }
    assert!(
        estimates
            .iter()
            .all(|frame| frame["estimate"]["percent"] == 15),
        "no failed pass replaced the pair: {estimates:?}"
    );

    app.command(&conn, Command::StopLifecycle).await;
}

/// An out-of-range or malformed first estimate is rejected without changing
/// the stored pair, and a later well-formed pass still stores its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bad_first_estimate_is_rejected_and_a_later_pass_still_stores() {
    let _guard = serial().lock().await;
    for (label, bad_percent) in [("range", "150"), ("malformed", "not-a-number")] {
        let scratch = Scratch::new(&format!("estimate-bad-{label}"));
        let tracker_file = scratch.path().join("tracker.json");
        std::fs::write(&tracker_file, "[]\n").expect("tracker written");
        let tracker = Tracker::start(tracker_file.clone()).await;
        std::env::set_var("DEVBOARD_GITEA_URL", &tracker.base);
        prepare_repository(&scratch, Some(&format!("{}/owner/name", tracker.base)));

        let first = estimate_sentence(
            &scratch,
            "estimate-first.txt",
            "This first estimate must be rejected.",
        );
        let next = estimate_sentence(
            &scratch,
            "estimate-next.txt",
            "A later pass reports an honest estimate.",
        );
        let command = stub_command(
            &scratch,
            &[
                &format!("--fixture-tracker={}", tracker_file.display()),
                "--generate-epic=7:Epic seven",
                "--generate-epic-next=8:Epic eight",
                "--generation-budget=2",
                &format!("--goal-estimate-file={first}"),
                &format!("--goal-percent={bad_percent}"),
                &format!("--goal-estimate-next-file={next}"),
                "--goal-percent-next=15",
            ],
        );
        let app = app_with(&scratch, command).await;
        let (conn, mut inbox) = connected(&app).await;

        app.command(&conn, Command::StartLifecycle).await;
        let stored = frame_matching(
            &mut inbox,
            |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 15,
            25_000,
        )
        .await;
        assert_eq!(
            stored["estimate"]["pass"], 2,
            "the bad first estimate was rejected: {stored:?}"
        );
        assert_eq!(
            stored["estimate"]["summary"],
            "A later pass reports an honest estimate."
        );
        assert_eq!(
            state_value(&scratch)["goalEstimate"]["pass"],
            2,
            "the later pass is the stored pair"
        );

        app.command(&conn, Command::StopLifecycle).await;
    }
}

/// Creating a new goal drops the estimate the old goal carried.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn goal_creation_clears_the_previous_estimate() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("estimate-creation");
    prepare_repository(&scratch, None);
    seed_estimate(&scratch, "Most of the old goal is delivered.", 80, 4);
    let goal = scratch.path().join("GOAL.md");
    let command = stub_command(
        &scratch,
        &["--create-goal", &format!("--goal={}", goal.display())],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::GetGoal).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 80,
        5_000,
    )
    .await;

    app.command(&conn, Command::CreateGoal).await;
    let question = frame_matching(&mut inbox, |frame| frame["type"] == "question", 10_000).await;
    app.command(
        &conn,
        Command::Answer {
            id: Some(question["id"].clone()),
            value: Some(json!("Alpha")),
            lane: None,
        },
    )
    .await;

    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "goalCreationStopped",
        10_000,
    )
    .await;
    assert_eq!(frames.last().expect("the stop frame")["completed"], true);
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "goalEstimate" && frame["estimate"].is_null()
        }),
        "goal creation clears the old estimate: {frames:?}"
    );
    assert!(
        state_value(&scratch)["goalEstimate"].is_null(),
        "the cleared estimate persists"
    );
}

/// Revising the goal drops the estimate the old goal carried.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn goal_revision_clears_the_previous_estimate() {
    let _guard = serial().lock().await;
    let scratch = Scratch::new("estimate-revision");
    prepare_repository(&scratch, None);
    seed_estimate(&scratch, "Most of the old goal is delivered.", 80, 4);
    let goal = scratch.path().join("GOAL.md");
    let command = stub_command(
        &scratch,
        &["--revise-goal", &format!("--goal={}", goal.display())],
    );
    let app = app_with(&scratch, command).await;
    let (conn, mut inbox) = connected(&app).await;

    app.command(&conn, Command::GetGoal).await;
    frame_matching(
        &mut inbox,
        |frame| frame["type"] == "goalEstimate" && frame["estimate"]["percent"] == 80,
        5_000,
    )
    .await;

    app.command(
        &conn,
        Command::ReviseGoal {
            request: Some(json!("Tighten the goal")),
        },
    )
    .await;
    let question = frame_matching(&mut inbox, |frame| frame["type"] == "question", 10_000).await;
    app.command(
        &conn,
        Command::Answer {
            id: Some(question["id"].clone()),
            value: Some(json!("Beta")),
            lane: None,
        },
    )
    .await;

    let frames = collect_until(
        &mut inbox,
        |frame| frame["type"] == "goalRevisionStopped",
        10_000,
    )
    .await;
    assert_eq!(frames.last().expect("the stop frame")["completed"], true);
    assert!(
        has_frame(&frames, |frame| {
            frame["type"] == "goalEstimate" && frame["estimate"].is_null()
        }),
        "goal revision clears the old estimate: {frames:?}"
    );
    assert!(
        state_value(&scratch)["goalEstimate"].is_null(),
        "the cleared estimate persists"
    );
}
