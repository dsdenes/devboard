//! The background-agent registry, prompt pages, settings writes, and the
//! start/stop dispositions of the detached-worker dashboards.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use devboard::agents_mode::{ForgeAnswer, ForgeFact, ForgeProjection, ForgeReader, RepoFamilyId};
use devboard::app::{App, Conn};
use devboard::command::Command;
use devboard::config::Config;
use devboard::journal::Journal;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;

mod common;

#[cfg(target_os = "linux")]
use common::AccessCounter;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

type RecordedSpawns = Arc<Mutex<Vec<(Vec<String>, HashMap<String, String>)>>>;

fn scratch(label: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".test-tmp")
        .join(format!(
            "agents-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("repo/.devboard/prompts")).expect("a prompt root");
    std::fs::create_dir_all(root.join("repo/adrs")).expect("an adr root");
    std::fs::create_dir_all(root.join("state")).expect("a state root");
    // The fixture served repository is the harness source checkout: the
    // Release Train runs only there, and every start test expects it to run.
    std::fs::write(
        root.join("repo/.devboard/package.json"),
        "{\"name\":\"@dsdenes/devboard\",\"version\":\"0.1.0\"}\n",
    )
    .expect("a harness manifest");
    for prompt in [
        "scout-recommendations.md",
        "design-system.md",
        "dead-code-removal.md",
        "api-standards.md",
        "single-responsibility.md",
        "consistent-naming.md",
        "release-train.md",
        "deploy-on-main.md",
    ] {
        std::fs::write(
            root.join("repo/.devboard/prompts").join(prompt),
            format!("# {prompt}\n\nBytes.\n"),
        )
        .expect("a prompt file");
    }
    root
}

fn app_at(root: &Path) -> Arc<App> {
    let config = Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: root.join("repo/adrs"),
        repo_dir: root.join("repo"),
        goal_file: root.join("repo/GOAL.md"),
        static_dir: None,
        agent_command: "omp acp".to_string(),
        state_dir: root.join("state"),
        allowed_hosts: Vec::new(),
        feedback: None,
    };
    let journal = Journal::open(&config.state_dir, &config.repo_dir, 0);
    App::new(config, journal)
}

fn connection() -> (Conn, UnboundedReceiver<String>) {
    let (outbox, inbox) = tokio::sync::mpsc::unbounded_channel();
    (Conn::new(outbox), inbox)
}

async fn connection_for(app: &Arc<App>) -> (Conn, UnboundedReceiver<String>) {
    let (conn, inbox) = connection();
    app.register(conn.clone()).await;
    (conn, inbox)
}

fn frames(inbox: &mut UnboundedReceiver<String>) -> Vec<Value> {
    let mut result = Vec::new();
    while let Ok(text) = inbox.try_recv() {
        result.push(serde_json::from_str(&text).expect("a JSON frame"));
    }
    result
}

fn find<'a>(frames: &'a [Value], kind: &str) -> Vec<&'a Value> {
    frames
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some(kind))
        .collect()
}

fn agent<'a>(frames: &'a [Value], id: &str) -> Option<&'a Value> {
    frames
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("agentState"))
        .filter_map(|frame| frame.get("agent"))
        .filter(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
        .next_back()
}

async fn control_commands_until(directory: &Path, count: usize) -> Vec<Value> {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let commands: Vec<Value> = std::fs::read_dir(directory)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
                    .filter_map(|text| serde_json::from_str::<Value>(&text).ok())
                    .collect()
            })
            .unwrap_or_default();
        if commands.len() >= count {
            return commands;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} holds {} command(s), not {count}",
            directory.display(),
            commands.len()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn make_fifo(path: &Path) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let name = CString::new(path.as_os_str().as_bytes()).expect("an encoded fifo path");
    let status = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    assert_eq!(status, 0, "a fifo at {}", path.display());
}

async fn drain_fifo(path: PathBuf) {
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("a fifo writer");
        writer.write_all(b"{\"pid\":0}\n").expect("a fifo write");
    })
    .await
    .expect("the fifo writer");
}

fn repo_key(repo: &Path) -> String {
    devboard::journal::repo_key(repo)
}

fn write_json(path: &Path, value: Value) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    std::fs::write(path, format!("{value}\n")).expect("a state file");
}

fn dead_code_state(_root: &Path, repo: &Path, state_dir: &Path, pid: u32) -> Value {
    let started = devboard::journal::now_iso8601();
    json!({
        "version": 1,
        "repo": repo.to_string_lossy(),
        "root": repo.to_string_lossy(),
        "lifecycle": "idle",
        "enabled": true,
        "worker": {
            "pid": pid,
            "startedAt": started,
            "stateDir": state_dir.to_string_lossy(),
            "harnessVersion": null,
            "argv": ["devboard", "worker", "dead-code"],
        },
        "limits": {"maxPerHour": 10, "maxPending": 5},
        "intervalMinutes": 60,
        "lastCycleStartedAt": null,
        "issues": [],
        "releaseSignature": null,
        "sync": {"state": "stale", "at": null, "error": null},
        "newestCycleId": null,
        "nextAttemptAt": null,
        "lastError": null,
        "notice": null,
        "draining": false,
        "updatedAt": devboard::journal::now_iso8601(),
    })
}

fn write_lock(repo: &Path, state_dir: &Path, pid: u32) {
    write_lock_started_at(repo, state_dir, pid, &devboard::journal::now_iso8601());
}

/// A lock whose `startedAt` matches when the stand-in worker actually started:
/// the publish may land late, but the process it names did not.
fn write_lock_started_at(repo: &Path, state_dir: &Path, pid: u32, started_at: &str) {
    let path = repo.join(".devboard/.tmp/dead-code/lock");
    write_json(
        &path,
        json!({
            "pid": pid,
            "startedAt": started_at,
            "repo": repo.to_string_lossy(),
            "stateDir": state_dir.to_string_lossy(),
            "harnessVersion": null,
            "argv": ["devboard", "worker", "dead-code"],
        }),
    );
}

/// The machine-scoped Watchdog holds its lock under the repository's own
/// `.devboard/.tmp/watchdog`, not under a per-repository key.
fn write_watchdog_lock(repo: &Path, state_dir: &Path, pid: u32) {
    write_json(
        &repo.join(".devboard/.tmp/watchdog/lock"),
        json!({
            "pid": pid,
            "startedAt": devboard::journal::now_iso8601(),
            "repo": repo.to_string_lossy(),
            "stateDir": state_dir.to_string_lossy(),
            "harnessVersion": null,
            "argv": ["devboard", "worker", "watchdog"],
        }),
    );
}

/// A start preflight that never settles, so the only way its Start ends is the
/// command itself being dropped.
fn hanging_preflight() -> devboard::agents_mode::PreflightCallback {
    Arc::new(|_request| Box::pin(std::future::pending()))
}

/// A git checkout at the fixture repository, which the Release Train start
/// path requires before it resolves a worker program.
fn make_checkout(repo: &Path) {
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "base"]);
}

/// A persisted Release Train worker record that still asks to run, naming a
/// pid no live process holds.
fn enabled_dead_release_worker(repo: &Path, state: &Path, pid: u32) {
    let now = devboard::journal::now_iso8601();
    write_json(
        &state.join("release-train/workers/1.0.0/worker.json"),
        json!({
            "version": 1,
            "pid": pid,
            "startTicks": null,
            "startedAt": now,
            "root": repo.to_string_lossy(),
            "stateDir": state.to_string_lossy(),
            "lifecycle": "running",
            "enabled": true,
            "paused": false,
            "harnessVersion": "1.0.0",
            "argv": ["devboard", "worker", "release-train"],
            "lastRunAt": null,
            "nextRunAt": now,
            "lastError": null,
            "notice": null,
            "activeRun": null,
            "updatedAt": now,
        }),
    );
}

/// A live stand-in worker that outlives the call without being reaped.
fn stand_in_watchdog() -> u32 {
    let child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("a stand-in worker");
    let pid = child.id();
    std::mem::forget(child);
    pid
}

#[tokio::test]
async fn family_snapshots_and_prompts_replay_in_registry_order() {
    let root = scratch("snapshots");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);

    let all = frames(&mut inbox);
    let state = all
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .expect("an agentsState frame");
    let agents = state
        .get("agents")
        .and_then(Value::as_array)
        .expect("an agents list");
    let ids: Vec<&str> = agents
        .iter()
        .filter_map(|agent| agent.get("id").and_then(Value::as_str))
        .collect();
    assert_eq!(
        ids,
        vec![
            "scout",
            "watchdog",
            "design",
            "dead-code",
            "mcp-optimizer",
            "api-standards",
            "single-responsibility",
            "consistent-naming",
            "release-train",
            "release-flow",
            "deploy-on-main",
        ]
    );
    let scout = &agents[0];
    assert_eq!(scout["label"], "Auto Scout");
    assert_eq!(
        scout["description"],
        "Scans the repository and files significant findings as issues."
    );
    assert_eq!(scout["scope"], "repository");
    assert_eq!(scout["source"], "live");
    assert_eq!(
        scout["asOf"],
        Value::Null,
        "a live answer is current by construction"
    );
    assert_eq!(scout["lifecycle"], "stopped");
    assert_eq!(scout["paused"], false);
    assert_eq!(scout["cadence"]["minutes"], 1);
    assert_eq!(scout["cadence"]["defaultMinutes"], 1);
    assert_eq!(scout["limits"]["maxPerHour"], 10);
    assert_eq!(scout["limits"]["maxPending"], 5);
    assert_eq!(scout["detail"]["panel"], "activity");
    assert!(scout["issues"].as_array().expect("issues").is_empty());
    assert!(
        scout["deploys"].as_array().expect("deploys").is_empty(),
        "every non-deploy family carries an empty history"
    );
    assert_eq!(scout["notices"], json!([]));
    assert_eq!(scout["lastScan"], Value::Null);
    assert!(scout["workers"].as_array().expect("workers").is_empty());

    let watchdog = &agents[1];
    assert_eq!(watchdog["scope"], "machine");
    assert_eq!(watchdog["cadence"]["minutes"], 10);
    assert_eq!(watchdog["limits"]["maxPerHour"], Value::Null);
    assert_eq!(watchdog["detail"]["panel"], "cycles");

    let design = &agents[2];
    assert_eq!(design["cadence"]["minutes"], 60);
    assert!(design["documentation"]
        .as_array()
        .expect("documentation")
        .is_empty());

    let mcp = &agents[4];
    assert_eq!(mcp["cadence"]["defaultMinutes"], 60);
    assert_eq!(mcp["limits"]["maxPending"], 20);
    assert_eq!(mcp["detail"]["panel"], "cycles");

    let naming = &agents[7];
    assert_eq!(naming["label"], "Consistent Naming");
    assert_eq!(
        naming["description"],
        "Audits the repository's vocabulary against the project naming skill and files one capped vocabulary issue per concept and violation."
    );
    assert_eq!(naming["scope"], "repository");
    assert_eq!(naming["cadence"]["defaultMinutes"], 60);
    assert_eq!(naming["limits"]["maxPerHour"], 10);
    assert_eq!(naming["limits"]["maxPending"], 5);
    assert_eq!(naming["detail"]["panel"], "activity");

    let release = &agents[8];
    assert_eq!(release["cadence"]["minutes"], 10);
    assert_eq!(release["detail"]["scanId"], "idle:0");

    let prompts = find(&all, "agentPromptState");
    assert_eq!(prompts.len(), 11);
    assert_eq!(prompts[0]["id"], "scout");
    assert_eq!(prompts[0]["prompt"]["absent"], false);
    assert!(prompts[0]["prompt"]["text"]
        .as_str()
        .expect("scout prompt")
        .contains("# scout-recommendations.md"));
    assert_eq!(prompts[1]["id"], "watchdog");
    assert_eq!(prompts[1]["prompt"]["absent"], true);
    assert_eq!(prompts[1]["prompt"]["text"], Value::Null);
    let template = prompts[4]["prompt"]["template"]
        .as_str()
        .expect("the generated template");
    assert!(template.starts_with("## Manifesto"));
    assert!(template.contains("Family:\n<family>"));
    assert!(template
        .contains("Open MCP optimizer issues:\nOpen MCP optimizer issues could not be read."));
    assert!(template.contains("\"filingRoom\": \"<filingRoom>\""));
}

#[tokio::test]
async fn prompt_errors_and_unknown_agents_refuse_by_name() {
    let root = scratch("prompt-errors");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;

    assert!(
        devboard::agents_mode::handle(&app, &conn, &Command::GetAgentPrompt { id: None }).await
    );
    assert!(
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::GetAgentPrompt {
                id: Some(json!("not-an-agent")),
            }
        )
        .await
    );
    let all = frames(&mut inbox);
    assert_eq!(all[0]["message"], "An agent prompt needs its agent id.");
    assert_eq!(all[1]["type"], "agentPromptError");
    assert_eq!(all[1]["id"], "not-an-agent");
    assert_eq!(all[1]["message"], "Unknown background agent: not-an-agent.");

    let (conn, mut inbox) = connection_for(&app).await;
    assert!(devboard::agents_mode::handle(&app, &conn, &Command::StartAgent { id: None }).await);
    assert!(
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::DisableAgentTimer {
                id: Some(json!("scout")),
            }
        )
        .await
    );
    let all = frames(&mut inbox);
    assert_eq!(all[0]["message"], "An agent command needs its agent id.");
    assert_eq!(
        all[1]["message"],
        "Auto Scout has no legacy timer to disable."
    );
}

#[tokio::test]
async fn settings_round_trip_and_refusals() {
    let root = scratch("settings");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let (conn, mut inbox) = connection_for(&app).await;

    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::SetAgentSettings {
            id: Some(json!("scout")),
            minutes: Some(json!(30)),
            max_per_hour: Some(json!(20)),
            max_pending: Some(Value::Null),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty());
    let settings_path = state
        .join("scout")
        .join(repo_key(&repo))
        .join("settings.json");
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).expect("settings"))
            .expect("JSON settings");
    assert_eq!(
        written,
        json!({"maxPerHour": 20, "maxPending": null, "intervalMinutes": 30})
    );
    let scout = agent(&all, "scout").expect("a scout snapshot");
    assert_eq!(scout["cadence"]["minutes"], 30, "{scout}");
    assert_eq!(scout["limits"]["maxPerHour"], 20);
    assert_eq!(scout["limits"]["maxPending"], Value::Null);

    for (minutes, hourly, pending, message) in [
        (
            0,
            json!(20),
            json!(null),
            "The cadence must be an integer from 1 through 1440 minutes.",
        ),
        (
            1441,
            json!(20),
            json!(null),
            "The cadence must be an integer from 1 through 1440 minutes.",
        ),
        (
            30,
            json!(101),
            json!(null),
            "Both limits must be empty or integers from 1 through 100.",
        ),
        (
            30,
            Value::Null,
            json!(0),
            "Both limits must be empty or integers from 1 through 100.",
        ),
    ] {
        let (conn, mut inbox) = connection_for(&app).await;
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::SetAgentSettings {
                id: Some(json!("scout")),
                minutes: Some(json!(minutes)),
                max_per_hour: Some(hourly),
                max_pending: Some(pending),
            },
        )
        .await;
        let all = frames(&mut inbox);
        let errors = find(&all, "error");
        let error = errors.first().expect("a refusal");
        assert_eq!(error["message"], message);
    }

    // A missing limit is as invalid as an out-of-range one.
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::SetAgentSettings {
            id: Some(json!("scout")),
            minutes: Some(json!(30)),
            max_per_hour: None,
            max_pending: Some(json!(null)),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert_eq!(
        find(&all, "error")[0]["message"],
        "Both limits must be empty or integers from 1 through 100."
    );

    // The file survived every refusal.
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).expect("settings"))
            .expect("JSON settings");
    assert_eq!(written["intervalMinutes"], 30);
}

#[tokio::test]
async fn start_spawns_the_rust_worker_argv_and_stop_writes_control() {
    let root = scratch("start-stop");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");

    let recorded: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let child_pid = Arc::new(Mutex::new(None::<u32>));
    let recorded_spawn = Arc::clone(&recorded);
    let child_for_spawn = Arc::clone(&child_pid);
    let repo_for_spawn = repo.clone();
    let state_for_spawn = state.clone();
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawn
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        let child = std::process::Command::new("sleep")
            .arg("60")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a stand-in worker");
        let pid = child.id();
        // The stand-in must outlive this call; nothing reaps it.
        std::mem::forget(child);
        *child_for_spawn.lock().expect("a pid") = Some(pid);
        write_lock(&repo_for_spawn, &state_for_spawn, pid);
        let path = state_for_spawn
            .join("dead-code")
            .join(repo_key(&repo_for_spawn))
            .join("state.json");
        write_json(
            &path,
            dead_code_state(&root, &repo_for_spawn, &state_for_spawn, pid),
        );
        Some(pid)
    });
    let preflight: devboard::agents_mode::PreflightCallback =
        Arc::new(|_request| Box::pin(async { Ok("owner/repository".to_string()) }));
    devboard::agents_mode::set_preflight(&app, "dead-code", preflight);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "start refused: {all:?}");
    // The spawn runs beside the answer, so the recorded argv is awaited.
    wait_until_spawned(&recorded, "dead-code").await;
    {
        let spawned = recorded.lock().expect("recorded spawns");
        assert_eq!(spawned.len(), 1);
        let (argv, environment) = &spawned[0];
        let executable = std::env::current_exe()
            .expect("the test binary")
            .to_string_lossy()
            .into_owned();
        assert_eq!(argv[0], executable);
        assert_eq!(
            &argv[1..6],
            &[
                "worker".to_string(),
                "dead-code".to_string(),
                "--repo".to_string(),
                repo.to_string_lossy().into_owned(),
                "--state-dir".to_string(),
            ]
        );
        assert_eq!(argv[6], state.to_string_lossy());
        assert_eq!(argv.len(), 7);
        assert_eq!(
            environment.get("REPO_DIR"),
            Some(&repo.to_string_lossy().into_owned())
        );
        assert_eq!(
            environment.get("STATE_DIR"),
            Some(&state.to_string_lossy().into_owned())
        );
        assert_eq!(
            environment.get("AGENT_COMMAND"),
            Some(&"omp acp".to_string())
        );
    }

    // The Start's own answer reports the start; the worker it spawned proves
    // its attachment through the projection the next read walks. The spawn runs
    // beside that answer, and the lock its closure writes lands after the
    // recorded argv, so attachment is awaited here instead of assumed.
    let lock_path = repo.join(".devboard/.tmp/dead-code/lock");
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2_000);
    while std::fs::read_to_string(&lock_path).is_err() {
        assert!(
            std::time::Instant::now() < deadline,
            "the spawned worker never published its lock"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let attached = agent(&all, "dead-code").expect("a dead-code snapshot");
    assert_eq!(attached["lifecycle"], "running", "{all:?}");
    assert_eq!(attached["attached"], true);
    assert_eq!(attached["owned"], true);
    assert_eq!(attached["enabled"], true);
    assert_eq!(
        attached["workers"][0]["pid"],
        child_pid.lock().expect("a pid").expect("a pid")
    );
    // The projection carries the lock's own start, the one instant that says how
    // long this worker has run; `lastRunAt` moves with every cycle instead.
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(&lock_path).expect("the lock"))
        .expect("JSON lock");
    assert_eq!(
        attached["workers"][0]["startedAt"], lock["startedAt"],
        "{attached:?}"
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StopAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "stop refused: {all:?}");
    let control = state
        .join("dead-code")
        .join(repo_key(&repo))
        .join("control");
    let mut names: Vec<String> = std::fs::read_dir(&control)
        .expect("a control directory")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1);
    let command: Value =
        serde_json::from_str(&std::fs::read_to_string(control.join(&names[0])).expect("a command"))
            .expect("JSON command");
    assert_eq!(command, json!({"type": "stop"}));

    let stand_in = *child_pid.lock().expect("a pid");
    if let Some(pid) = stand_in {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

#[tokio::test]
async fn a_stop_is_durable_and_a_live_worker_is_never_reported_stopped() {
    let root = scratch("durable-stop");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");
    let intent = state
        .join("families")
        .join(repo_key(&repo))
        .join("dead-code.json");

    // A Stop on a family that is already stopped records the command and
    // answers ok: the operator asked for the state it is already in.
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StopAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "stop refused: {all:?}");
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&intent).expect("the intent"))
            .expect("JSON intent");
    assert_eq!(written["enabled"], false, "{written:?}");

    // A live worker beside a state that says stopped reads stopping: the card
    // never claims a family is stopped while its process still lives.
    let pid = stand_in_worker();
    write_lock(&repo, &state, pid);
    let path = state
        .join("dead-code")
        .join(repo_key(&repo))
        .join("state.json");
    let mut document = dead_code_state(&root, &repo, &state, pid);
    document["lifecycle"] = json!("stopped");
    write_json(&path, document);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let snapshot = agent(&all, "dead-code").expect("a dead-code snapshot");
    assert_eq!(snapshot["lifecycle"], "stopping", "{all:?}");
    assert_eq!(snapshot["enabled"], false, "{all:?}");
    assert_eq!(snapshot["attached"], true, "{all:?}");
    assert_eq!(snapshot["workers"][0]["pid"], pid, "{all:?}");

    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[tokio::test]
async fn a_gated_start_records_no_intent() {
    let root = scratch("gated-start");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    // The fixture served repository is the harness source checkout, where
    // Deploy on main carries its own refusal and has no Start to record.
    let spawns: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&spawns);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        None
    });
    let intent = state
        .join("families")
        .join(repo_key(&repo))
        .join("deploy-on-main.json");

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("deploy-on-main")),
        },
    )
    .await;
    let _ = frames(&mut inbox);
    assert!(
        !intent.exists(),
        "a gated Start recorded a durable command it can never honour"
    );
    assert!(
        spawns.lock().expect("recorded spawns").is_empty(),
        "a gated Start spawned a worker"
    );
}

#[tokio::test]
async fn a_stop_answer_reads_each_cycle_summary_once() {
    let root = scratch("stop-cycle-reads");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");

    let pid = stand_in_watchdog();
    write_watchdog_lock(&repo, &state, pid);

    // A long-lived watchdog keeps one run per cycle. The family holds more runs
    // than its projection lists, so the bound is part of this test too.
    let runs = repo.join(".devboard/.tmp/watchdog/runs");
    for index in 0..120 {
        let hour = 10 + index / 60;
        let minute = index % 60;
        let at = format!("2026-11-09T{hour:02}:{minute:02}:00.000Z");
        write_json(
            &runs
                .join(format!("2026-11-09T{hour:02}-{minute:02}-00-000Z"))
                .join("cycle.json"),
            json!({
                "cycle": at,
                "window": {"start": at, "end": at},
                "action": "none",
                "findings": [{"fingerprint": format!("finding-{index}")}],
                "issues": [],
            }),
        );
    }
    devboard::sampling::reset_reads_under(&runs);

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StopAgent {
            id: Some(json!("watchdog")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "stop refused: {all:?}");
    let listed = devboard::sampling::reads_under(&runs);
    assert_eq!(
        listed, 100,
        "the Stop answer reads each listed cycle summary once, not per row"
    );

    // The same projection over an unchanged history reads no summary again, so
    // the answer is bounded by the state that changed, not by the history it
    // accumulated.
    let started = std::time::Instant::now();
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StopAgent {
            id: Some(json!("watchdog")),
        },
    )
    .await;
    let elapsed = started.elapsed();
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "stop refused: {all:?}");
    assert_eq!(
        devboard::sampling::reads_under(&runs),
        listed,
        "an unchanged cycle history is never read again"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "a Stop answer over an unchanged history took {elapsed:?}"
    );

    kill_stand_in(pid);
}

#[tokio::test]
async fn a_slow_preflight_never_trips_the_state_publication_proof() {
    let root = scratch("slow-preflight");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let child_pid = Arc::new(Mutex::new(None::<u32>));
    let child_for_spawn = Arc::clone(&child_pid);
    let started_at = Arc::new(Mutex::new(String::new()));
    let started_at_for_spawn = Arc::clone(&started_at);
    // The spawn answers at once and publishes no lock: a real worker's first
    // tick writes it, and the proof must measure that publish, not the click.
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let child = std::process::Command::new("sleep")
            .arg("60")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a stand-in worker");
        let pid = child.id();
        std::mem::forget(child);
        *child_for_spawn.lock().expect("a pid") = Some(pid);
        *started_at_for_spawn.lock().expect("a start time") = devboard::journal::now_iso8601();
        Some(pid)
    });
    // A forge preflight reads the repository and ensures its labels; on its own
    // it outlasts the five second window the proof allows.
    let preflight: devboard::agents_mode::PreflightCallback = Arc::new(|_request| {
        Box::pin(async {
            tokio::time::sleep(std::time::Duration::from_millis(5_400)).await;
            Ok("owner/repository".to_string())
        })
    });
    devboard::agents_mode::set_preflight(&app, "dead-code", preflight);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(
        find(&all, "error").is_empty(),
        "a slow preflight is not a start failure: {all:?}"
    );
    let pending = agent(&all, "dead-code").expect("a dead-code snapshot");
    assert_eq!(pending["lifecycle"], "starting", "{all:?}");
    assert_eq!(pending["error"], Value::Null, "{all:?}");

    // A live worker that has not published yet is not a failure, however long
    // the publish takes: the process is the proof, the lock only proves
    // attachment. The spawn runs beside the answer, so its pid is awaited.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let pid = loop {
        if let Some(pid) = *child_pid.lock().expect("a pid") {
            break pid;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the Start never spawned its worker"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    tokio::time::sleep(std::time::Duration::from_millis(5_400)).await;
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let quiet = agent(&all, "dead-code").expect("a dead-code snapshot");
    assert_eq!(quiet["lifecycle"], "starting", "{all:?}");
    assert_eq!(quiet["error"], Value::Null, "{all:?}");

    // The worker's own first publish then proves the start.
    let started = started_at.lock().expect("a start time").clone();
    write_lock_started_at(&repo, &state, pid, &started);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let running = agent(&all, "dead-code").expect("a dead-code snapshot");
    assert_eq!(running["lifecycle"], "running", "{all:?}");
    assert_eq!(running["error"], Value::Null, "{all:?}");

    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[tokio::test]
async fn a_worker_that_dies_without_publishing_reports_the_proof_failure() {
    let root = scratch("dead-worker");
    let app = app_at(&root);
    let dead_pid = Arc::new(Mutex::new(None::<u32>));
    let dead_for_spawn = Arc::clone(&dead_pid);
    // The spawn answers with a pid that has already exited and never writes a
    // lock: the honest failure the proof exists for.
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let mut child = std::process::Command::new("true")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a stand-in worker");
        let pid = child.id();
        let _ = child.wait();
        *dead_for_spawn.lock().expect("a pid") = Some(pid);
        Some(pid)
    });
    let preflight: devboard::agents_mode::PreflightCallback =
        Arc::new(|_request| Box::pin(async { Ok("owner/repository".to_string()) }));
    devboard::agents_mode::set_preflight(&app, "dead-code", preflight);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "start refused: {all:?}");

    tokio::time::sleep(std::time::Duration::from_millis(5_400)).await;
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let failed = agent(&all, "dead-code").expect("a dead-code snapshot");
    assert_eq!(
        failed["error"],
        json!("the Dead Code worker did not publish its state within 5 seconds"),
        "{all:?}"
    );
    assert_eq!(failed["lifecycle"], "stopped", "{all:?}");
}

/// A Start whose spawned worker exits before publishing a lock leaves no
/// worker behind. The next Start must spawn one instead of answering
/// `Start did nothing: … already starting`, which settled the family on the
/// five-second proof error while the operator's click did nothing.
#[tokio::test]
async fn a_start_after_a_worker_died_before_publishing_spawns_a_worker() {
    let root = scratch("start-after-dead-spawn");
    let app = app_at(&root);
    let spawned: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&spawned);
    // The worker the first Start forked exits at once without a lock or a
    // state: exactly what a worker that found a predecessor still holding its
    // version lock leaves behind.
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let mut child = std::process::Command::new("true")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a stand-in worker");
        let pid = child.id();
        let _ = child.wait();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });
    let preflight: devboard::agents_mode::PreflightCallback =
        Arc::new(|_request| Box::pin(async { Ok("owner/repository".to_string()) }));
    devboard::agents_mode::set_preflight(&app, "scout", preflight);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("scout")),
        },
    )
    .await;
    // The fork runs beside the answer; the second Start must reach a state in
    // which the first worker was already forked and recorded.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while spawned.lock().expect("pids").is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the first Start never forked its worker"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("scout")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while spawned.lock().expect("pids").len() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "the second Start did not spawn a worker: {all:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let snapshot = agent(&all, "scout").expect("a scout snapshot");
    assert!(
        snapshot["notice"].as_str().is_none()
            || !snapshot["notice"]
                .as_str()
                .unwrap_or_default()
                .starts_with("Start did nothing: the Auto Scout worker is already starting"),
        "{all:?}"
    );
}

#[tokio::test]
async fn an_attached_worker_clears_a_preview_its_own_start_still_shows() {
    let root = scratch("stale-preview");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    // A bound far past the test keeps the abandonment reset out of the way: the
    // attachment is the only thing that can retire the preview.
    devboard::agents_mode::set_preflight(&app, "watchdog", hanging_preflight());
    devboard::agents_mode::set_preflight_timeout(&app, "watchdog", 600_000);
    let spawned: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&spawned);
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let pid = stand_in_reapable();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });

    // A Start that is still in flight — its preflight has not answered — while a
    // worker of this root exists, which is exactly what a second dashboard's
    // start leaves behind for this one to read.
    let starting_app = Arc::clone(&app);
    let (start_conn, _start_inbox) = connection_for(&app).await;
    let start = tokio::spawn(async move {
        devboard::agents_mode::handle(
            &starting_app,
            &start_conn,
            &Command::StartAgent {
                id: Some(json!("watchdog")),
            },
        )
        .await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let pid = stand_in_watchdog();
    write_watchdog_lock(&repo, &state, pid);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("watchdog")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let attached = agent(&all, "watchdog").expect("a watchdog snapshot");
    assert_eq!(attached["lifecycle"], "running", "{all:?}");
    assert_eq!(attached["attached"], true, "{all:?}");

    start.abort();
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    kill_recorded(&spawned);
}

#[tokio::test]
async fn reconnect_replays_the_newest_scout_activity_and_sorted_issues() {
    let root = scratch("replay");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let scan = repo.join(".devboard/.tmp/scout/scans/scan-1");
    std::fs::create_dir_all(&scan).expect("a scan directory");
    write_json(
        &scan.join("activity.json"),
        json!(["first line", "second line"]),
    );
    write_json(
        &state.join("scout").join(repo_key(&repo)).join("state.json"),
        json!({
            "version": 2,
            "repo": repo.to_string_lossy(),
            "root": repo.to_string_lossy(),
            "lifecycle": "idle",
            "enabled": false,
            "worker": null,
            "limits": {"maxPerHour": 10, "maxPending": 5},
            "intervalMinutes": 1,
            "lastScanStartedAt": "2026-01-02T00:00:00.000Z",
            "issues": [
                {
                    "number": 1,
                    "title": "older",
                    "url": "https://example.test/owner/repo/issues/1",
                    "createdAt": "2026-01-01T00:00:00.000Z",
                    "state": "pending",
                    "category": "clarity",
                    "version": null,
                    "versionAttemptAt": null,
                    "versionError": null
                },
                {
                    "number": 2,
                    "title": "newer",
                    "url": "https://example.test/owner/repo/issues/2",
                    "createdAt": "2026-01-03T00:00:00.000Z",
                    "state": "implemented",
                    "category": "tests",
                    "version": "1.2.3",
                    "versionAttemptAt": null,
                    "versionError": null
                }
            ],
            "openTitles": [],
            "releaseSignature": null,
            "sync": {"state": "stale", "at": null, "error": null},
            "scan": {
                "scanId": "scan-1",
                "startedAt": "2026-01-02T00:00:00.000Z",
                "requested": 2
            },
            "newestScanId": "scan-1",
            "nextAttemptAt": null,
            "lastError": null,
            "notice": null,
            "updatedAt": "2026-01-03T00:00:00.000Z",
        }),
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let state_frame = all
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .expect("an agentsState frame");
    let scout = &state_frame["agents"][0];
    assert_eq!(scout["detail"]["scanId"], "scan-1");
    let issues = scout["issues"].as_array().expect("issues");
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0]["title"], "newer");
    assert_eq!(issues[0]["version"], "1.2.3");
    assert_eq!(issues[1]["title"], "older");
    assert_eq!(issues[1]["state"], "pending");
    assert_eq!(scout["pending"], 1);

    let activity = find(&all, "agentActivity")
        .into_iter()
        .find(|frame| frame.get("id").and_then(Value::as_str) == Some("scout"))
        .expect("scout activity");
    assert_eq!(activity["scanId"], "scan-1");
    assert_eq!(activity["replay"], true);
    assert_eq!(
        activity["entries"],
        json!([
            {"text": "first line", "append": false},
            {"text": "second line", "append": false}
        ])
    );
}

#[tokio::test]
async fn a_hanging_start_preflight_refuses_within_the_bound() {
    let root = scratch("start-timeout");
    let app = app_at(&root);
    devboard::agents_mode::set_preflight_timeout(&app, "scout", 20);
    let preflight: devboard::agents_mode::PreflightCallback = Arc::new(|_request| {
        Box::pin(async { std::future::pending::<Result<String, String>>().await })
    });
    devboard::agents_mode::set_preflight(&app, "scout", preflight);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));
    let pids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&pids);
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let pid = stand_in_reapable();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });
    let (conn, mut inbox) = connection_for(&app).await;

    let started = std::time::Instant::now();
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("scout")),
        },
    )
    .await;
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "Start waited for its preflight"
    );
    // The preflight runs beside the spawned worker; its refusal lands on the
    // card. A budget refusal is latency: the notice states it and no error
    // frame reaches the page.
    let (scout, all) = wait_for_snapshot(&app, &conn, &mut inbox, "scout", |snapshot| {
        snapshot["notice"].as_str().is_some()
    })
    .await;
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert!(find(&all, "error").is_empty(), "{all:?}");
    assert_eq!(
        scout["notice"],
        "the start preflight did not finish within 20 ms; press Start to retry."
    );
    assert_eq!(scout["error"], Value::Null);
    assert_ne!(scout["lifecycle"], "starting");
    let pid = *pids.lock().expect("pids").first().expect("a pid");
    // The refusal publishes its notice before the killed worker is reaped: a
    // loaded host delays the reaper by seconds, so the death is waited for,
    // never sampled once.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !pid_dead(pid) {
        assert!(
            std::time::Instant::now() < deadline,
            "the refused start left its worker alive"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    kill_recorded(&pids);
}

#[tokio::test]
async fn a_slow_forge_start_refusal_stays_on_the_card_instead_of_raising_the_alarm() {
    let root = scratch("start-forge-latency");
    let app = app_at(&root);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));
    let pids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&pids);
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let pid = stand_in_reapable();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });
    let reason = "the Gitea repository acme/fixture could not be read before Start's deadline: \
                  GET /repos/acme/fixture failed: the request timed out after 19745 ms; \
                  press Start to retry.";
    // Every family whose Start preflight reads the forge: the shared repo
    // families — Design System among them, the family whose stalled repository
    // read raised the report — then Watchdog and MCP optimizer.
    for family in [
        "scout",
        "design",
        "dead-code",
        "api-standards",
        "single-responsibility",
        "consistent-naming",
        "watchdog",
        "mcp-optimizer",
    ] {
        let latency = reason.to_string();
        let preflight: devboard::agents_mode::PreflightCallback = Arc::new(move |_request| {
            let latency = latency.clone();
            Box::pin(async move { Err(latency) })
        });
        devboard::agents_mode::set_preflight(&app, family, preflight);
        let (conn, mut inbox) = connection_for(&app).await;
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::StartAgent {
                id: Some(json!(family)),
            },
        )
        .await;
        let (snapshot, all) = wait_for_snapshot(&app, &conn, &mut inbox, family, |snapshot| {
            snapshot["notice"].as_str().is_some()
        })
        .await;
        // A read that ran out of time against a forge that is slow, not broken:
        // the card states why the start refused, and no error frame reaches the
        // page, so nothing raises an error notification or files a board issue
        // against the same forge.
        assert_eq!(snapshot["notice"], json!(reason), "{family}");
        assert_eq!(snapshot["error"], Value::Null, "{family}");
        assert_ne!(snapshot["lifecycle"], json!("starting"), "{family}");
        assert!(find(&all, "error").is_empty(), "{family}: {all:?}");

        // A refusal that names a fault the operator must fix keeps startError,
        // so the page still raises its alert.
        let fault = "missing prerequisite: the Gitea token cannot write to acme/fixture on \
                     http://forge.test";
        let refusal = fault.to_string();
        let preflight: devboard::agents_mode::PreflightCallback = Arc::new(move |_request| {
            let refusal = refusal.clone();
            Box::pin(async move { Err(refusal) })
        });
        devboard::agents_mode::set_preflight(&app, family, preflight);
        let (conn, mut inbox) = connection_for(&app).await;
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::StartAgent {
                id: Some(json!(family)),
            },
        )
        .await;
        let (snapshot, all) = wait_for_snapshot(&app, &conn, &mut inbox, family, |snapshot| {
            snapshot["error"].as_str().is_some()
        })
        .await;
        assert_eq!(snapshot["error"], json!(fault), "{family}");
        assert_eq!(snapshot["notice"], Value::Null, "{family}");
        let refusals = find(&all, "error");
        assert_eq!(refusals.len(), 1, "{family}: {all:?}");
        assert_eq!(refusals[0]["message"], json!(fault), "{family}");
    }
    kill_recorded(&pids);
}

#[tokio::test]
async fn api_standards_start_refuses_an_unusable_rule_table_instead_of_panicking() {
    let root = scratch("api-standards-rule-table");
    let repo = root.join("repo");
    assert!(!repo.join(".devboard/crates").exists());
    std::fs::write(
        repo.join("server.ts"),
        "import express from 'express';\nconst app = express();\napp.get('/items', (_q, s) => s.json([]));\n",
    )
    .expect("a TypeScript API source");
    let skill_dir = repo.join(".omp/skills/devboard-restful-api-implementation");
    std::fs::create_dir_all(skill_dir.join("references")).expect("a skill root");
    std::fs::write(skill_dir.join("SKILL.md"), "# REST\n\nBytes.\n").expect("a skill file");
    let app = app_at(&root);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));
    let pids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&pids);
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let pid = stand_in_reapable();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });

    let documents = [
        // A line that trims to one `|`: the shared scan refuses it, while a
        // hand-rolled first-and-last-byte check would slice `[1..0]`.
        ("## URLs\n\n|\n", "a lone pipe"),
        // A heading with no name opens no chapter, so its row table is no
        // rule table for the preflight or for the worker's parser.
        ("## \n\n| 1 | MUST | Use a URL |\n", "a blank heading"),
    ];
    for (rules, label) in documents {
        std::fs::write(skill_dir.join("references/zalando-rest-rules.md"), rules)
            .expect("a rules file");
        let (conn, mut inbox) = connection_for(&app).await;
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::StartAgent {
                id: Some(json!("api-standards")),
            },
        )
        .await;
        let (snapshot, all) =
            wait_for_snapshot(&app, &conn, &mut inbox, "api-standards", |snapshot| {
                snapshot["error"].as_str().is_some()
            })
            .await;
        let error = snapshot["error"]
            .as_str()
            .unwrap_or_else(|| panic!("{label}: no refusal in {all:?}"));
        assert!(error.contains("no rule table"), "{label}: {error}");
        assert!(
            error.contains("zalando-rest-rules.md has no rule table"),
            "{label}: {error}"
        );
        assert_ne!(snapshot["lifecycle"], json!("starting"), "{label}");
        assert_eq!(find(&all, "error").len(), 1, "{label}: {all:?}");
    }
    kill_recorded(&pids);
}

#[cfg(unix)]
#[tokio::test]
async fn api_standards_start_accepts_a_typescript_checkout_without_harness_sources() {
    use std::os::unix::fs::PermissionsExt;

    let root = scratch("api-standards-typescript-start");
    let repo = root.join("repo");
    let state = repo.join(".devboard/.tmp/state");
    std::fs::create_dir_all(&state).expect("a state directory");
    assert!(!repo.join(".devboard/crates").exists());
    std::fs::write(
        repo.join("package.json"),
        "{\"name\":\"items\",\"dependencies\":{\"express\":\"^5.0.0\"}}\n",
    )
    .expect("a package manifest");
    std::fs::write(
        repo.join("server.ts"),
        "import express from 'express';\nconst app = express();\napp.get('/items', (_q, s) => s.json([]));\n",
    )
    .expect("a TypeScript API source");
    let skill_dir = repo.join(".omp/skills/devboard-restful-api-implementation");
    std::fs::create_dir_all(skill_dir.join("references")).expect("a skill root");
    std::fs::write(skill_dir.join("SKILL.md"), "# REST\n\nBytes.\n").expect("a skill file");
    std::fs::write(
        skill_dir.join("references/zalando-rest-rules.md"),
        "## HTTP requests\n\n| Rule | Level | Directive |\n| --- | --- | --- |\n| 148 | MUST | Use HTTP methods according to RFC 9110. |\n",
    )
    .expect("a rule table");

    git_checkout(&repo);
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args([
            "remote",
            "add",
            "origin",
            "https://github.com/acme/fixture.git",
        ])
        .status()
        .expect("git remote");
    assert!(status.success());

    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("a stub bin");
    let gh = bin.join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\ncase \"$*\" in\n  *\".permissions.push\"*) printf 'true\\n' ;;\n  *\"/labels/api-standards\"*) printf 'api-standards\\n' ;;\n  *) exit 0 ;;\nesac\n",
    )
    .expect("a gh stub");
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755))
        .expect("an executable stub");

    let config = Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: repo.join("adrs"),
        repo_dir: repo.clone(),
        goal_file: repo.join("GOAL.md"),
        static_dir: None,
        agent_command: "omp acp".to_string(),
        state_dir: state.clone(),
        allowed_hosts: Vec::new(),
        feedback: None,
    };
    let journal = Journal::open(&state, &repo, 0);
    let app = App::new(config, journal);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    devboard::agents_mode::set_agent_environment(&app, move || {
        let path = path.clone();
        Box::pin(async move {
            let mut environment = HashMap::new();
            environment.insert("PATH".to_string(), path);
            environment.insert("HOME".to_string(), "/home/test".to_string());
            Ok(environment)
        })
    });
    let pids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&pids);
    let spawns: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let recorded_spawns = Arc::clone(&spawns);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawns
            .lock()
            .expect("spawns")
            .push((argv.to_vec(), environment.clone()));
        let pid = stand_in_reapable();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("api-standards")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "start refused: {all:?}");
    wait_until_spawned(&spawns, "api-standards").await;
    let spawned = spawns.lock().expect("spawns");
    assert_eq!(spawned.len(), 1);
    assert!(spawned[0]
        .0
        .iter()
        .any(|argument| argument == "api-standards"));
    drop(spawned);
    kill_recorded(&pids);
}
#[tokio::test(start_paused = true)]
async fn a_shared_preflight_budget_bounds_every_step_and_names_the_slow_one() {
    use devboard::agents_mode::PreflightBudget;
    use std::time::{Duration, Instant};

    let budget = PreflightBudget::new(150);
    let first = budget
        .run("the first forge step", async {
            tokio::time::sleep(Duration::from_millis(80)).await;
            Ok(1_u32)
        })
        .await
        .expect("the first step fits the budget");
    assert_eq!(first, 1);

    // The second step overruns; it is cut by the remainder of the same budget
    // and names itself, so a chained slow read can no longer outlive the
    // twenty second preflight behind a generic refusal.
    let started = Instant::now();
    let error = budget
        .run::<()>("the second forge step", async {
            tokio::time::sleep(Duration::from_millis(5_000)).await;
            Ok(())
        })
        .await
        .expect_err("a step past the shared deadline fails");
    let elapsed = started.elapsed();
    assert!(
        error.starts_with("the second forge step did not finish within "),
        "{error}"
    );
    assert!(error.ends_with(" ms; press Start to retry."), "{error}");
    assert!(elapsed < Duration::from_millis(300), "{elapsed:?}");
    assert_eq!(budget.remaining_ms(), 1);
}

#[tokio::test]
async fn a_single_responsibility_page_open_pushes_the_worker_refresh() {
    let root = scratch("single-responsibility-refresh");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("a stand-in worker");
    let pid = child.id();
    std::mem::forget(child);
    let lock = devboard::workers::single_responsibility::lock_path(&repo);
    write_json(
        &lock,
        json!({
            "pid": pid,
            "startedAt": devboard::journal::now_iso8601(),
            "repo": repo.to_string_lossy(),
            "stateDir": state.to_string_lossy(),
            "harnessVersion": null,
            "argv": ["devboard", "worker", "single-responsibility"],
        }),
    );
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::RefreshAgent {
            id: Some(json!("single-responsibility")),
        },
    )
    .await;
    let control = devboard::workers::single_responsibility::control_directory(&state, &repo);
    let commands = control_commands_until(&control, 1).await;
    assert_eq!(commands, vec![json!({"type": "refresh"})]);
    let all = frames(&mut inbox);
    assert!(agent(&all, "single-responsibility").is_some());
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

/// The page open that asks for one fresh read answers the projection the poll
/// maintains. Reading the family's state tree on that request is what pushed
/// the action past the 1000 ms budget under load, so the read must not read it
/// at all: the projection survives the state directory disappearing, and only
/// the poll replaces it.
#[tokio::test]
async fn a_refresh_answers_the_polled_projection_without_walking_the_state_tree() {
    let root = scratch("refresh-projection");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let pid = stand_in_watchdog();
    write_lock(&repo, &state, pid);
    let directory = state.join("dead-code").join(repo_key(&repo));
    let mut seeded = dead_code_state(&root, &repo, &state, pid);
    seeded["issues"] = json!([{
        "number": 1,
        "title": "delete the unused helper",
        "url": "https://example.test/owner/repo/issues/1",
        "createdAt": "2026-01-01T00:00:00.000Z",
        "state": "pending",
        "category": "unreferenced-symbol",
        "version": null,
        "versionAttemptAt": null,
        "versionError": null
    }]);
    write_json(&directory.join("state.json"), seeded);

    // The poll is the one projection owner; it fills the cache this read answers.
    devboard::agents_mode::poll_once(&app);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::RefreshAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let warmed = agent(&frames(&mut inbox), "dead-code")
        .expect("a dead-code snapshot")
        .clone();
    assert_eq!(warmed["issues"][0]["title"], "delete the unused helper");

    // With the worker state gone, a fresh walk would answer no row at all; the
    // projection the poll already published answers them unchanged.
    let removed = root.join("dead-code-state-removed");
    std::fs::rename(&directory, &removed).expect("the state directory");
    assert!(
        !directory.join("state.json").exists(),
        "the worker state document is gone"
    );
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::RefreshAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let answered_frames = frames(&mut inbox);
    let answered = agent(&answered_frames, "dead-code").expect("the answering snapshot");
    assert_eq!(
        answered["issues"], warmed["issues"],
        "the refresh walked the family's state tree instead of answering its projection"
    );
    kill_stand_in(pid);
}

/// A Start's answer is the projection the poll already published. Rebuilding
/// that projection inside the command read the family's whole state tree on
/// the request path, which is what pushed `startAgent` past the client's
/// 1000 ms budget on a populated checkout, so the answer names the issue the
/// poll read rather than the one the document holds now.
#[tokio::test]
async fn a_start_answers_the_polled_projection_without_walking_the_state_tree() {
    let root = scratch("start-projection");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let pid = stand_in_watchdog();
    let directory = state.join("dead-code").join(repo_key(&repo));
    let mut seeded = dead_code_state(&root, &repo, &state, pid);
    seeded["issues"] = json!([{
        "number": 1,
        "title": "delete the unused helper",
        "url": "https://example.test/owner/repo/issues/1",
        "createdAt": "2026-01-01T00:00:00.000Z",
        "state": "pending",
        "category": "unreferenced-symbol",
        "version": null,
        "versionAttemptAt": null,
        "versionError": null
    }]);
    write_json(&directory.join("state.json"), seeded);

    // The poll is the one projection owner; the Start answers from it.
    devboard::agents_mode::poll_once(&app);

    let pids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&pids);
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        let pid = stand_in_reapable();
        recorded.lock().expect("pids").push(pid);
        Some(pid)
    });
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));
    // The preflight never settles, so no later publication can reach the
    // frames this Start answers with.
    let preflight: devboard::agents_mode::PreflightCallback = Arc::new(|_request| {
        Box::pin(async { std::future::pending::<Result<String, String>>().await })
    });
    devboard::agents_mode::set_preflight(&app, "dead-code", preflight);

    // The document is gone before the Start. A rebuild inside the command
    // would answer no row at all; the projection the poll published still
    // names the issue. The connect replay defers the poll, so no tick can
    // replace that projection between the removal and the command.
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let _ = frames(&mut inbox);
    std::fs::remove_dir_all(&directory).expect("the state directory");

    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let answered = frames(&mut inbox);
    let snapshots: Vec<&Value> = answered
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("agentState"))
        .filter_map(|frame| frame.get("agent"))
        .collect();
    assert_eq!(
        snapshots.len(),
        2,
        "a Start publishes its preview and its answer: {answered:?}"
    );
    for snapshot in &snapshots {
        assert_eq!(
            snapshot["issues"][0]["title"],
            json!("delete the unused helper"),
            "the Start rebuilt the projection instead of answering it: {answered:?}"
        );
    }
    let answer = snapshots.last().expect("an answer");
    assert_eq!(answer["lifecycle"], json!("starting"), "{answered:?}");
    assert!(
        answer["runId"].is_string(),
        "the spawned run is named: {answered:?}"
    );
    // The spawn runs beside the answer, so the pid it records is awaited.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while pids.lock().expect("pids").is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the Start never spawned its worker: {answered:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(pids.lock().expect("pids").len(), 1, "{answered:?}");
    kill_recorded(&pids);
    kill_stand_in(pid);
}

/// A Stop's answer is the projection the poll already published, with the one
/// fact the command changed. Rebuilding it inside the command walked the
/// family's whole state tree on the request path, which is the term that
/// pushed `stopAgent watchdog` past the client's 1000 ms budget on a populated
/// checkout, so the answer names the issue the poll read rather than the
/// document that replaced it.
#[tokio::test]
async fn a_stop_answers_the_polled_projection_without_walking_the_state_tree() {
    let root = scratch("stop-projection");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let pid = stand_in_watchdog();
    write_watchdog_lock(&repo, &state, pid);
    let directory = repo.join(".devboard").join(".tmp").join("watchdog");
    write_json(
        &directory.join("state.json"),
        json!({
            "findings": {
                "fingerprint-1": {
                    "disposition": "filed: https://example.test/owner/repo/issues/1",
                    "url": "https://example.test/owner/repo/issues/1",
                    "category": "stalled-lane",
                    "line": "run-2026",
                    "createdAt": "2026-01-01T00:00:00.000Z"
                }
            }
        }),
    );

    // The poll is the one projection owner; the Stop answers from it.
    devboard::agents_mode::poll_once(&app);
    let (conn, mut inbox) = connection_for(&app).await;
    // The connect replay defers the poll, so no tick can replace the
    // projection between the ledger rewrite and the command.
    devboard::agents_mode::replay(&app, &conn);
    let _ = frames(&mut inbox);

    // A rebuild would read this ledger now and answer no issue; the projection
    // the poll already published still names it.
    write_json(&directory.join("state.json"), json!({"findings": {}}));

    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StopAgent {
            id: Some(json!("watchdog")),
        },
    )
    .await;
    let answered = frames(&mut inbox);
    let snapshot = agent(&answered, "watchdog").expect("the answering snapshot");
    assert_eq!(
        snapshot["issues"][0]["title"],
        json!("[watchdog] stalled-lane: run-2026"),
        "the Stop walked the family's state tree instead of answering its projection: {answered:?}"
    );
    assert_eq!(snapshot["lifecycle"], json!("stopping"), "{answered:?}");
    assert!(snapshot["runId"].is_null(), "{answered:?}");
    kill_stand_in(pid);
}

#[tokio::test]
async fn a_changed_open_issue_read_republishes_the_prompt_template() {
    let root = scratch("prompt-refresh");
    let app = app_at(&root);
    let (_conn, mut inbox) = connection_for(&app).await;
    let first = vec![json!({
        "number": 11,
        "title": "[mcp-optimizer] aaamarker7",
        "url": "https://example.test/11",
        "body": "family: aaamarker7",
    })];
    devboard::agents_mode::publish_prompt_templates(&app, first);
    let all = frames(&mut inbox);
    let template = find(&all, "agentPromptState")
        .into_iter()
        .find(|frame| frame["id"] == "mcp-optimizer")
        .and_then(|frame| frame["prompt"]["template"].as_str())
        .expect("the republished template");
    assert!(template.contains("aaamarker7"), "{template}");

    let second = vec![json!({
        "number": 12,
        "title": "[mcp-optimizer] bbbmarker8",
        "url": "https://example.test/12",
        "body": "family: bbbmarker8",
    })];
    devboard::agents_mode::publish_prompt_templates(&app, second);
    let all = frames(&mut inbox);
    let template = find(&all, "agentPromptState")
        .into_iter()
        .find(|frame| frame["id"] == "mcp-optimizer")
        .and_then(|frame| frame["prompt"]["template"].as_str())
        .expect("the republished template");
    assert!(template.contains("bbbmarker8"), "{template}");
    assert!(!template.contains("aaamarker7"), "{template}");
}

#[tokio::test]
async fn the_prompt_page_serves_the_workers_synthesis_template() {
    let root = scratch("prompt-shared-source");
    let state = root.join("state");
    let coach = state.join("coach");
    // Exactly 200 characters but more than 200 bytes: the worker's allowlist
    // rule counts characters, so the page must show the allowlist the
    // synthesis call sends and a settings save must keep it.
    let entry = "é".repeat(200);
    std::fs::create_dir_all(&coach).expect("a coach root");
    std::fs::write(
        coach.join("settings.json"),
        serde_json::to_string(&json!({
            "intervalMinutes": 30,
            "maxPerHour": 5,
            "maxPending": 9,
            "maxIssuesPerCycle": 3,
            "allowlist": [entry],
        }))
        .expect("settings JSON"),
    )
    .expect("the settings file");

    let rows = vec![
        json!({
            "number": 12,
            "title": "[mcp-optimizer] later",
            "url": "https://example.test/12",
            "body": "family:later",
        }),
        json!({
            "number": 11,
            "title": "[mcp-optimizer] earlier",
            "url": "https://example.test/11",
            "body": "family:earlier",
        }),
        json!({
            "number": 13,
            "title": "an unrelated issue",
            "url": "https://example.test/13",
            "body": "no tag here",
        }),
    ];
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::publish_prompt_templates(&app, rows.clone());
    assert!(
        devboard::agents_mode::handle(
            &app,
            &conn,
            &Command::GetAgentPrompt {
                id: Some(json!("mcp-optimizer")),
            }
        )
        .await
    );
    let all = frames(&mut inbox);
    let served = find(&all, "agentPromptState")
        .into_iter()
        .filter(|frame| frame["id"] == "mcp-optimizer")
        .next_back()
        .and_then(|frame| frame["prompt"]["template"].as_str())
        .expect("the served template");

    let settings = devboard::workers::mcp_optimizer::read_settings(&coach);
    assert_eq!(settings.allowlist, vec![entry.clone()]);
    let issues: Vec<devboard::workers::mcp_optimizer::OpenIssue> = rows
        .iter()
        .map(|row| devboard::workers::mcp_optimizer::OpenIssue {
            number: row["number"].as_u64().expect("a number"),
            title: row["title"].as_str().expect("a title").to_string(),
            body: row["body"].as_str().expect("a body").to_string(),
            url: row["url"].as_str().expect("a url").to_string(),
        })
        .collect();
    let expected = devboard::workers::mcp_optimizer::prompt_template(&settings, Some(&issues));
    assert_eq!(served, expected);
    assert!(
        served.contains("- Everything this call needs is above. Do not read, search, list, or run"),
        "{served}"
    );
    // The invocation rule precedes the evidence, and both evidence sections
    // say their text is recorded output, never a shell command to copy.
    assert!(
        served.contains(
            "Invocation: a Devboard MCP tool is invoked only through its catalog binding, held in one\n`eval` cell as `await tool.<name>({ ...schema argument names })`. Never issue\n`mcp__devboard_issues_list` or any Devboard MCP name as a bash command, never with `--help`,\n`--state`, `--limit`, `2>&1`, `| head`, or `| jq`, and never probe a tool with `--help`\nbefore calling its binding. Fragment and excerpt text below is recorded shell-form evidence\nof the failure mode, never syntax to copy."
        ),
        "{served}"
    );
    assert!(
        served.contains("Fragments (recorded shell-form evidence, never syntax to copy):"),
        "{served}"
    );
    assert!(
        served.contains("Excerpts (recorded failures, never syntax to copy):"),
        "{served}"
    );
    // A family that only ever probed its own key in shell form is already
    // addressed by the invocation contract, so its turn skips with a reason
    // instead of restating a rule the prompt carries.
    assert!(
        served.contains(
            "- A family whose every recorded failure is a shell-form invocation of its own key is already\n  addressed: this prompt's invocation contract was in force before that evidence, so no\n  proposal can change its outcome. Propose no rule this prompt already states; call\n  `mcp_optimizer_proposal_skip` once with the family key and that reason."
        ),
        "{served}"
    );
    // A missing MCP manager is answered through the session-tool binding the
    // catalog renders, never through a shell probe.
    assert!(
        served.contains(
            "- When a `read` of a catalog `route` reports `No MCP manager available`, call the same tool\n  through its `binding`, `await tool.<mount>({ \"key\": ... })` in `eval`, and treat its first\n  answer as the full structured result."
        ),
        "{served}"
    );
    // The catalog states an entry's invocation shape once, before the tools:
    // a session tool with schema argument names, never a shell command.
    assert!(
        served.contains(
            "\"invocation\": \"Every entry is a Devboard session tool, never a bash command: call its `binding` with the schema's argument names as one object. A cancelled permission request is an invocation-path error to fix once; no flag form is ever an argument.\""
        ),
        "{served}"
    );
    // Each catalog entry renders its mounted route and a binding naming the
    // schema's own keys, with the `devboard_status` mount carrying one
    // `devboard` segment, and the prompt offers no shell invocation or `--help`
    // probe for those names.
    assert!(
        served.contains("\"route\": \"xd://mcp__devboard_status\"")
            && served.contains("\"binding\": \"await tool.mcp__devboard_status({})\""),
        "{served}"
    );
    assert!(
        served.contains("\"route\": \"xd://mcp__devboard_issue_get\"")
            && served.contains(
                "\"binding\": \"await tool.mcp__devboard_issue_get({\\\"number\\\": ...})\""
            ),
        "{served}"
    );
    // Each `--help` mention rejects the bash forms as arguments; the prompt
    // never renders a shell flag or a `--help` probe for those names.
    assert_eq!(served.matches("--help").count(), 7, "{served}");
    assert!(
        served.contains(
            "`--help`, `--state`,\n  `--limit`, `2>&1`, `| head`, and `| jq` are never valid on it"
        ),
        "{served}"
    );
    // The generic rule names every rejected shell form for every Devboard MCP
    // tool and fixes a cancelled permission request through the binding.
    assert!(
        served.contains(
            "`--help`, `--state`, `--limit`, `2>&1`, `| head`, and `| jq` are never valid on any\n  Devboard MCP tool. A cancelled permission request is an invocation-path error, not a\n  tool failure: fix the path by calling that tool's binding and issue the call once."
        ),
        "{served}"
    );
    // The one issues_list call names its mounted route, its binding, and the
    // single argument pair, so no shell form or second listing follows.
    assert!(
        served.contains(
            "- Invoke `issues_list` at most once in this turn as a tool call, never a bash command,\n  through its mounted route `xd://mcp__devboard_issues_list` or its binding\n  `await tool.mcp__devboard_issues_list({ \"state\": \"open\", \"limit\": 100 })`."
        ),
        "{served}"
    );
    assert!(
        served.contains("\"route\": \"xd://mcp__devboard_issues_list\"")
            && served.contains(
                "\"binding\": \"await tool.mcp__devboard_issues_list({\\\"state\\\": ..., \\\"limit\\\": ...})\""
            ),
        "{served}"
    );
    // The skip rule states that the runtime's generic MCP command section does
    // not apply, that the record is written only through the session-tool call
    // in `eval`, and that a bash line writes nothing.
    assert!(
        served.contains(
            "- The runtime's generic `MCP Tool Commands` section does not apply to\n  `mcp__devboard_mcp_optimizer_proposal_skip`: it has no shell form and no `--help`.\n- Record a skip only as the session-tool call\n  `await tool.mcp__devboard_mcp_optimizer_proposal_skip({\"family\": <descriptor key>,\"reason\": <one sentence>})`\n  inside `eval`. A line beginning with `mcp__devboard_mcp_optimizer_proposal_skip` in bash,\n  including any `--help`, `--family`, `--reason`, `cd … &&`, `2>&1`, or `| head` form, is an\n  invocation-path error: no record is written, so the cycle is not finished.\n  The `family` argument is the descriptor's `key` string verbatim; a route, a command prefix\n  with arguments, or a fragment of the evidence is never a family key."
        ),
        "{served}"
    );
    assert!(
        !served.contains("Call `mcp_optimizer_proposal_skip` only through its mounted route"),
        "{served}"
    );
    assert!(
        served.contains(
            "call `mcp_optimizer_proposal_skip` once with the family key and one reason sentence\n  that names the concrete blocking fact: the filing room or cap number, or the number of the\n  open issue that owns this family"
        ),
        "{served}"
    );
    // A zero-room turn skips first: no repository read, open-issue read, or
    // probe costs a call it cannot use, and filing room restores the reads.
    assert!(
        served.contains(
            "- When `filingRoom` is 0, make no repository read, no `issues_list`, `issue_get`, or\n  `journal_search` call, and no `--help` probe first: your first and only call for this\n  family is `mcp_optimizer_proposal_skip` with the family key and a reason that names the\n  zero `filingRoom` and the cap that produced it. The open-issue reads are required only\n  when `filingRoom` is greater than zero."
        ),
        "{served}"
    );
    assert!(
        served.contains(
            "- Spell every argument exactly as the tool's schema names it: `mcp_optimizer_proposal_skip`\n  takes `family` and `reason`, never `familyKey` or `family_key`."
        ),
        "{served}"
    );

    // A save through the page keeps the allowlist the synthesis call reads.
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::SetAgentSettings {
            id: Some(json!("mcp-optimizer")),
            minutes: Some(json!(30)),
            max_per_hour: Some(json!(5)),
            max_pending: Some(json!(9)),
        },
    )
    .await;
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(coach.join("settings.json")).expect("saved"))
            .expect("saved JSON");
    assert_eq!(saved["allowlist"], json!([entry]));
}

/// A resolved fact stays cached; the next cycle asks only for pending and
/// unreadable URLs, and one cycle never makes more than one reader call.
#[tokio::test]
async fn forge_projection_reads_only_unresolved_urls() {
    let resolved = "https://example.test/issues/1";
    let pending = "https://example.test/issues/2";
    let unreadable = "https://example.test/issues/3";
    let all = vec![
        resolved.to_string(),
        pending.to_string(),
        unreadable.to_string(),
    ];
    let batches: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let batches_for_reader = Arc::clone(&batches);
    let calls = Arc::new(AtomicU64::new(0));
    let calls_for_reader = Arc::clone(&calls);
    let reader: ForgeReader = Arc::new(move |urls: Vec<String>| {
        let batches = Arc::clone(&batches_for_reader);
        let calls = Arc::clone(&calls_for_reader);
        batches.lock().expect("batches").push(urls.clone());
        calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let facts = urls
                .into_iter()
                .filter_map(|url| match url.as_str() {
                    "https://example.test/issues/1" => Some(ForgeFact {
                        url,
                        state: "implemented".to_string(),
                        version: Some("1.2.3".to_string()),
                    }),
                    "https://example.test/issues/2" => Some(ForgeFact {
                        url,
                        state: "pending".to_string(),
                        version: None,
                    }),
                    "https://example.test/issues/3" => Some(ForgeFact {
                        url,
                        state: "unreadable".to_string(),
                        version: None,
                    }),
                    _ => None,
                })
                .collect();
            Ok(facts)
        })
    });
    let reader_for_test = Arc::clone(&reader);
    let projection = ForgeProjection::new(Some(reader), Vec::new());

    let first = projection.pending_urls(all.clone());
    assert_eq!(first, all, "the first cycle reads every unresolved URL");
    let facts = reader_for_test(first.clone())
        .await
        .expect("the first read answers");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one reader call per cycle");
    projection.apply(first, facts, 1_000);

    let second = projection.pending_urls(all.clone());
    assert_eq!(
        second,
        vec![pending.to_string(), unreadable.to_string()],
        "a resolved URL is never requested again"
    );
    let facts = reader_for_test(second.clone())
        .await
        .expect("the second read answers");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "the release list is read at most once per cycle"
    );
    projection.apply(second, facts, 2_000);

    let answer = projection
        .fact(resolved)
        .expect("the resolved fact is cached");
    assert_eq!(answer.state, "implemented");
    assert_eq!(answer.version.as_deref(), Some("1.2.3"));
    assert_eq!(
        projection.fact(pending).map(|answer| answer.state),
        Some("pending".to_string())
    );
    assert!(batches.lock().expect("batches").len() == 2);
    assert_eq!(
        projection.pending_urls(all.clone()),
        vec![pending.to_string(), unreadable.to_string()]
    );

    // A restart seeds the cache from persisted state, so even its first cycle
    // asks only for the rows that were not resolved before.
    let seeded = ForgeProjection::new(
        None,
        vec![ForgeFact {
            url: resolved.to_string(),
            state: "implemented".to_string(),
            version: Some("1.2.3".to_string()),
        }],
    );
    assert_eq!(
        seeded.pending_urls(all),
        vec![pending.to_string(), unreadable.to_string()]
    );
    assert_eq!(
        seeded
            .fact(resolved)
            .and_then(|answer| answer.version)
            .as_deref(),
        Some("1.2.3")
    );
}

fn release_worker_state(pid: u32, state_dir: &Path) -> Value {
    json!({
        "version": 1,
        "pid": pid,
        "startedAt": devboard::journal::now_iso8601(),
        "root": "",
        "stateDir": state_dir.to_string_lossy(),
        "lifecycle": "running",
        "enabled": true,
        "paused": false,
        "argv": ["devboard", "worker", "release-train"],
        "lastRunAt": null,
        "nextRunAt": null,
        "lastError": null,
        "notice": null,
        "updatedAt": devboard::journal::now_iso8601(),
    })
}

/// Starts a stand-in worker process and returns its pid; the caller kills it.
fn stand_in_worker() -> u32 {
    let child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("a stand-in worker");
    let pid = child.id();
    // The stand-in must outlive this call; nothing reaps it.
    std::mem::forget(child);
    pid
}

fn kill_stand_in(pid: u32) {
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

fn write_release_worker(state: &Path, pid: u32, owner_state: &Path) {
    let directory = state.join("release-train");
    write_json(
        &directory.join("lock.1.41.5"),
        json!({
            "pid": pid,
            "startedAt": devboard::journal::now_iso8601(),
            "repo": "",
            "stateDir": owner_state.to_string_lossy(),
            "harnessVersion": "1.41.5",
            "argv": ["devboard", "worker", "release-train"],
        }),
    );
    write_json(
        &directory.join("workers/1.41.5/worker.json"),
        release_worker_state(pid, owner_state),
    );
}

#[tokio::test]
async fn a_release_worker_of_another_state_dir_reads_running_and_start_is_a_noop() {
    let root = scratch("release-foreign");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let foreign = root.join("foreign-state");
    std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");
    std::fs::create_dir_all(&foreign).expect("a foreign state directory");

    let recorded: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let recorded_spawn = Arc::clone(&recorded);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawn
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        None
    });

    let pid = stand_in_worker();
    write_release_worker(&state, pid, &foreign);

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("release-train")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    assert!(find(&all, "error").is_empty(), "start refused: {all:?}");
    assert!(
        recorded.lock().expect("recorded spawns").is_empty(),
        "a second release worker started: {all:?}"
    );
    let snapshot = agent(&all, "release-train").expect("a release-train snapshot");
    assert_eq!(snapshot["lifecycle"], "running", "{all:?}");
    assert_eq!(snapshot["attached"], true);
    assert_eq!(snapshot["owned"], false, "{all:?}");
    let notice = snapshot["notice"].as_str().unwrap_or_default();
    assert!(
        notice.contains("another dashboard")
            && notice.contains(&foreign.to_string_lossy().into_owned()),
        "the page does not say which dashboard owns the worker: {all:?}"
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StopAgent {
            id: Some(json!("release-train")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let errors = find(&all, "error");
    assert_eq!(errors.len(), 1, "stop did not name the owner: {all:?}");
    let message = errors[0]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("another dashboard") && message.contains("cannot stop it"),
        "stop did not name the owner: {all:?}"
    );

    kill_stand_in(pid);
}

#[tokio::test]
async fn a_release_worker_of_this_state_dir_is_owned() {
    let root = scratch("release-own");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");

    let pid = stand_in_worker();
    write_release_worker(&state, pid, &state);

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let state_frame = all
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .expect("an agentsState frame");
    let snapshot = state_frame
        .get("agents")
        .and_then(Value::as_array)
        .expect("an agents list")
        .iter()
        .find(|agent| agent.get("id").and_then(Value::as_str) == Some("release-train"))
        .expect("a release-train snapshot");
    assert_eq!(snapshot["lifecycle"], "running", "{all:?}");
    assert_eq!(snapshot["attached"], true);
    assert_eq!(snapshot["owned"], true);
    assert_eq!(snapshot["notice"], Value::Null);

    kill_stand_in(pid);
}

#[tokio::test]
async fn the_release_list_names_the_newest_release_whose_run_is_not_settled() {
    let root = scratch("release-history");
    let app = app_at(&root);
    let state = root.join("state");
    let target = "a".repeat(40);
    write_json(
        &state.join("release-train/state.json"),
        json!({
            "version": 1,
            "repo": "",
            "root": "",
            "release": {
                "version": "1.42.1",
                "url": "https://forge.test/releases/tag/v1.42.1",
                "at": "2026-11-07T19:51:42.111Z",
                "sha": target,
                "range": format!("v1.42.0..{target}"),
            },
            "failure": null,
            "gate": null,
            "runs": [
                {
                    "id": "new",
                    "startedAt": "2026-11-07T19:18:10.515Z",
                    "endedAt": null,
                    "state": "running",
                    "range": format!("v1.42.0..{target}"),
                    "target": target,
                    "version": "1.42.1",
                    "url": null,
                    "detail": null,
                    "commits": 1,
                    "peer": null,
                },
                {
                    "id": "old",
                    "startedAt": "2026-11-07T01:01:40.570Z",
                    "endedAt": "2026-11-07T01:27:12.552Z",
                    "state": "released",
                    "range": format!("v1.41.4..{target}"),
                    "target": target,
                    "version": "1.41.5",
                    "url": "https://forge.test/releases/tag/v1.41.5",
                    "detail": null,
                    "commits": 4,
                    "peer": null,
                },
            ],
            "activity": [],
            "updatedAt": "2026-11-07T19:51:42.111Z",
        }),
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let snapshot = all
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .and_then(|frame| frame.get("agents"))
        .and_then(Value::as_array)
        .and_then(|agents| {
            agents
                .iter()
                .find(|agent| agent.get("id").and_then(Value::as_str) == Some("release-train"))
        })
        .unwrap_or_else(|| panic!("a release-train snapshot: {all:?}"));
    let releases = snapshot["releases"]
        .as_array()
        .unwrap_or_else(|| panic!("no releases: {all:?}"));
    assert_eq!(releases.len(), 2, "{all:?}");
    assert_eq!(releases[0]["version"], json!("1.42.1"), "{all:?}");
    assert_eq!(
        releases[0]["at"],
        json!("2026-11-07T19:51:42.111Z"),
        "the newest release keeps the shared record's time"
    );
    assert_eq!(
        releases[0]["url"],
        json!("https://forge.test/releases/tag/v1.42.1")
    );
    assert_eq!(releases[0]["commits"], json!(1));
    assert_eq!(releases[1]["version"], json!("1.41.5"));
}

/// The Release Train's snapshot as the `agentsState` frame carries it.
fn release_train_snapshot(frames: &[Value]) -> Value {
    frames
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .and_then(|frame| frame.get("agents"))
        .and_then(Value::as_array)
        .and_then(|agents| {
            agents
                .iter()
                .find(|agent| agent.get("id").and_then(Value::as_str) == Some("release-train"))
        })
        .cloned()
        .unwrap_or_else(|| panic!("a release-train snapshot: {frames:?}"))
}

/// The Release Train's snapshot as a freshly opened page reads it. A test that
/// reads the same state twice uses this for its second read, because a live
/// mode serves the projection it cached at its last rebuild.
async fn release_run_at(root: &Path) -> Value {
    let app = app_at(root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    release_train_snapshot(&frames(&mut inbox))
}

/// The release-train shared state one failure record produces, with the run
/// that settled it the way that record's cause settles runs.
fn write_release_failure(state: &Path, failure: Value, run_state: &str, run_detail: &str) {
    let target = "a".repeat(40);
    write_json(
        &state.join("release-train/state.json"),
        json!({
            "version": 1,
            "repo": "",
            "root": "",
            "release": null,
            "failure": failure,
            "gate": null,
            "runs": [
                {
                    "id": "only",
                    "startedAt": "2026-11-12T17:45:38.055Z",
                    "endedAt": "2026-11-12T18:08:03.869Z",
                    "state": run_state,
                    "range": format!("v1.46.13..{target}"),
                    "target": target,
                    "version": "1.47.0",
                    "url": null,
                    "detail": run_detail,
                    "commits": 5,
                    "peer": null,
                },
            ],
            "activity": [],
            "updatedAt": "2026-11-12T18:08:03.869Z",
        }),
    );
}

/// A stopped run keeps its unverified record as the retry handle a tag the
/// stop left pushed still needs, and the operator's stop is not a release
/// error, so the page shows none.
#[tokio::test]
async fn a_stopped_release_record_raises_no_page_error() {
    let root = scratch("release-stopped");
    let app = app_at(&root);
    let state = root.join("state");
    let target = "a".repeat(40);
    write_release_failure(
        &state,
        json!({
            "at": "2026-11-12T18:08:03.869Z",
            "detail": "stopped during the release run; GitHub assets: the release v1.47.0 does not exist",
            "sha": target,
            "range": format!("v1.46.13..{target}"),
            "version": "1.47.0",
            "stopped": true,
        }),
        "stopped",
        "stopped during the release run",
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let snapshot = release_train_snapshot(&all);
    assert_eq!(snapshot["error"], Value::Null, "{all:?}");
}

/// The other side of that rule: a record that a release failed still reads as
/// the error it is.
#[tokio::test]
async fn a_failed_release_record_still_raises_the_page_error() {
    let root = scratch("release-failed");
    let app = app_at(&root);
    let state = root.join("state");
    let target = "a".repeat(40);
    let detail = "GitHub assets: the release v1.47.0 does not exist";
    write_release_failure(
        &state,
        json!({
            "at": "2026-11-12T18:08:03.869Z",
            "detail": detail,
            "sha": target,
            "range": format!("v1.46.13..{target}"),
            "version": "1.47.0",
            "stopped": false,
        }),
        "failed",
        detail,
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let snapshot = release_train_snapshot(&all);
    assert_eq!(snapshot["error"], json!(detail), "{all:?}");
}

/// An integration refusal is publish's forward-only repair: the run records
/// failed to keep the detail, but `main` now carries the release and the next
/// tick re-gates there, so the page raises no error for it. The error it raised
/// before was an auto-filed issue for a repaired range.
#[tokio::test]
async fn an_integration_refusal_raises_no_page_error() {
    let root = scratch("release-integration-refusal");
    let app = app_at(&root);
    let state = root.join("state");
    let target = "a".repeat(40);
    let detail = format!(
        "v1.47.0 is already released for the range before the pinned target {}; \
         integrated its release commit {} into main so the next tick re-gates there; \
         nothing was tagged or dispatched",
        &target[..7],
        "b".repeat(7)
    );
    write_release_failure(
        &state,
        json!({
            "at": "2026-11-12T18:08:03.869Z",
            "detail": detail,
            "sha": target,
            "range": format!("v1.46.13..{target}"),
            "version": "1.47.0",
            "stopped": false,
        }),
        "failed",
        &detail,
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let snapshot = release_train_snapshot(&all);
    assert_eq!(snapshot["error"], Value::Null, "{all:?}");
}

/// The snapshot carries the active run first-class: which range, target,
/// version, and peer it releases, the phase publish recorded, the elapsed
/// times, and the retained records. The gate carries its verdict and the range
/// it decided it for.
#[tokio::test]
async fn the_release_snapshot_carries_the_active_run_and_its_phase() {
    let root = scratch("release-run-view");
    let app = app_at(&root);
    let state = root.join("state");
    let target = "b".repeat(40);
    let range = format!("v1.46.13..{target}");
    let started = devboard::journal::now_iso8601();
    write_json(
        &state.join("release-train/state.json"),
        json!({
            "version": 1,
            "repo": "",
            "root": "",
            "release": null,
            "failure": null,
            "gate": {
                "at": started,
                "state": "unreleased",
                "detail": null,
                "target": target,
                "range": range.clone(),
                "version": "1.47.0",
            },
            "runs": [
                {
                    "id": "run-1",
                    "startedAt": started,
                    "endedAt": null,
                    "state": "running",
                    "range": range.clone(),
                    "target": target,
                    "version": "1.47.0",
                    "url": null,
                    "detail": null,
                    "commits": 2,
                    "peer": {
                        "command": "omp acp",
                        "pid": 4242,
                        "argv": ["omp", "acp"],
                        "startedAt": started,
                    },
                },
            ],
            "activity": [],
            "updatedAt": started,
        }),
    );
    let run_dir = state.join("release-train/runs/run-1");
    std::fs::create_dir_all(&run_dir).expect("a run directory");
    let records = [
        json!({
            "at": "2026-11-13T10:00:00.000Z",
            "phase": "fetch",
            "detail": "fetched origin/main at bbbbbbb",
        }),
        json!({
            "at": "2026-11-13T10:01:00.000Z",
            "phase": "suite",
            "detail": "attempt 1/9: 2 fail, 98 pass, 0 skip",
            "attempt": 1,
            "passed": 98,
            "failed": 2,
        }),
    ];
    std::fs::write(
        run_dir.join(devboard::publish::PUBLISH_PROGRESS_FILE),
        records
            .iter()
            .map(|record| record.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .expect("a progress record");

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let snapshot = release_train_snapshot(&all);
    let run = &snapshot["run"];
    assert_eq!(run["id"], json!("run-1"), "{all:?}");
    assert_eq!(run["range"], json!(range));
    assert_eq!(run["target"], json!(target));
    assert_eq!(run["version"], json!("1.47.0"));
    assert_eq!(run["peerPid"], json!(4242));
    assert!(run["startedAt"].is_string(), "{run:?}");
    assert!(run["elapsedMs"].is_i64(), "{run:?}");
    assert_eq!(run["phase"], json!("suite"));
    assert_eq!(run["phaseStartedAt"], json!("2026-11-13T10:01:00.000Z"));
    assert!(run["phaseElapsedMs"].is_i64(), "{run:?}");
    assert_eq!(run["records"].as_array().map(Vec::len), Some(2));
    assert_eq!(run["records"][1]["attempt"], json!(1));
    assert_eq!(run["records"][1]["passed"], json!(98));
    assert_eq!(run["records"][1]["failed"], json!(2));
    assert_eq!(snapshot["gate"]["state"], json!("unreleased"));
    assert_eq!(snapshot["gate"]["target"], json!(target));
    assert_eq!(snapshot["gate"]["range"], json!(range));
    assert_eq!(snapshot["gate"]["version"], json!("1.47.0"));
}

/// A running release run at the given start instant, with progress records as
/// `devboard publish` writes them.
fn write_release_run(state: &Path, started: &str, records: &[(&str, &str)]) {
    let target = "d".repeat(40);
    write_json(
        &state.join("release-train/state.json"),
        json!({
            "version": 1,
            "repo": "",
            "root": "",
            "release": null,
            "failure": null,
            "gate": null,
            "runs": [
                {
                    "id": "run-1",
                    "startedAt": started,
                    "endedAt": null,
                    "state": "running",
                    "range": format!("v1.46.13..{target}"),
                    "target": target,
                    "version": "1.47.0",
                    "url": null,
                    "detail": null,
                    "commits": 1,
                    "peer": null,
                },
            ],
            "activity": [],
            "updatedAt": started,
        }),
    );
    let run_dir = state.join("release-train/runs/run-1");
    std::fs::create_dir_all(&run_dir).expect("a run directory");
    std::fs::write(
        run_dir.join(devboard::publish::PUBLISH_PROGRESS_FILE),
        records
            .iter()
            .map(|(at, phase)| json!({"at": at, "phase": phase, "detail": "recorded"}).to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .expect("a progress record");
}

/// The phase elapsed is measured from the record that opened the phase, so a
/// phase that records several times reports its whole duration, and the value
/// follows the clock while no file changes.
#[tokio::test]
async fn the_release_phase_elapsed_measures_from_the_record_that_opened_the_phase() {
    let root = scratch("release-phase-start");
    let state = root.join("state");
    let started = "2026-11-13T09:59:00.000Z";
    write_release_run(
        &state,
        started,
        &[
            ("2026-11-13T10:00:00.000Z", "fetch"),
            ("2026-11-13T10:01:00.000Z", "suite"),
            ("2026-11-13T10:02:00.000Z", "suite"),
        ],
    );

    let first = release_run_at(&root).await;
    let run = &first["run"];
    assert_eq!(run["phase"], json!("suite"), "{first:?}");
    assert_eq!(
        run["phaseStartedAt"],
        json!("2026-11-13T10:01:00.000Z"),
        "the phase start is the suite record that opened it, not the newest one: {first:?}"
    );
    // One snapshot reads one clock, so the two durations differ by exactly the
    // distance from the run's start to the phase's start.
    let elapsed = run["elapsedMs"].as_i64().expect("a run elapsed");
    let phase_elapsed = run["phaseElapsedMs"].as_i64().expect("a phase elapsed");
    assert_eq!(elapsed - phase_elapsed, 120_000, "{run:?}");

    // No file is rewritten between the reads, so only the clock moved both.
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    let second = release_run_at(&root).await;
    let grown = second["run"]["phaseElapsedMs"]
        .as_i64()
        .expect("a phase elapsed");
    assert!(
        grown >= phase_elapsed + 900,
        "the phase elapsed stayed at {phase_elapsed} ms: {second:?}"
    );
}

/// A phase holding the run's only record opened the run, so its elapsed counts
/// from the run's start and agrees with the run elapsed.
#[tokio::test]
async fn the_release_phase_elapsed_measures_from_the_run_start_when_the_phase_opened_it() {
    let root = scratch("release-phase-single");
    let state = root.join("state");
    let started = "2026-11-13T09:59:00.000Z";
    write_release_run(&state, started, &[("2026-11-13T10:01:00.000Z", "suite")]);

    let snapshot = release_run_at(&root).await;
    let run = &snapshot["run"];
    assert_eq!(run["phase"], json!("suite"), "{snapshot:?}");
    assert_eq!(run["phaseStartedAt"], json!(started), "{snapshot:?}");
    assert_eq!(run["phaseElapsedMs"], run["elapsedMs"], "{run:?}");
}

/// The other side of that shape: a train with no running run carries no run at
/// all, so the page never renders a stale phase.
#[tokio::test]
async fn the_release_snapshot_has_no_run_when_none_is_active() {
    let root = scratch("release-run-idle");
    let app = app_at(&root);
    let state = root.join("state");
    let target = "c".repeat(40);
    write_json(
        &state.join("release-train/state.json"),
        json!({
            "version": 1,
            "repo": "",
            "root": "",
            "release": null,
            "failure": null,
            "gate": null,
            "runs": [
                {
                    "id": "settled",
                    "startedAt": "2026-11-12T17:45:38.055Z",
                    "endedAt": "2026-11-12T18:08:03.869Z",
                    "state": "released",
                    "range": format!("v1.46.13..{target}"),
                    "target": target,
                    "version": "1.47.0",
                    "url": "https://forge.test/releases/tag/v1.47.0",
                    "detail": null,
                    "commits": 1,
                    "peer": null,
                },
            ],
            "activity": [],
            "updatedAt": "2026-11-12T18:08:03.869Z",
        }),
    );

    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let snapshot = release_train_snapshot(&all);
    assert_eq!(snapshot["run"], Value::Null, "{all:?}");
    assert_eq!(snapshot["gate"], Value::Null, "{all:?}");
}

#[tokio::test]
async fn a_start_that_spawns_nothing_still_answers() {
    let root = scratch("start-refusal");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let foreign = root.join("foreign-state");
    std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");
    std::fs::create_dir_all(&foreign).expect("a foreign state directory");

    let recorded: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let recorded_spawn = Arc::clone(&recorded);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawn
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        None
    });

    let pid = stand_in_worker();
    // A live worker another STATE_DIR owns: this dashboard refuses to start a
    // second one, and the refusal is the answer to the Start.
    write_lock(&repo, &foreign, pid);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let before = agent(&frames(&mut inbox), "dead-code")
        .expect("a dead-code snapshot")
        .clone();
    assert!(
        before["notice"]
            .as_str()
            .unwrap_or_default()
            .contains("another dashboard")
            || before["notice"]
                .as_str()
                .unwrap_or_default()
                .contains("STATE_DIR"),
        "{before:?}"
    );

    let started = std::time::Instant::now();
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "a Start that spawns nothing waited for the ceiling"
    );
    let all = frames(&mut inbox);
    let after = agent(&all, "dead-code").expect("the answering snapshot");
    assert!(
        recorded.lock().expect("recorded spawns").is_empty(),
        "a foreign worker's dashboard spawned a second worker: {all:?}"
    );
    assert_ne!(
        after["notice"], before["notice"],
        "the Start that spawned nothing answered with the snapshot the client already had: {all:?}"
    );
    assert!(
        after["notice"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Start did nothing:"),
        "{all:?}"
    );

    // A worker this dashboard owns and that is already running: Start still
    // answers with the reason instead of leaving the control waiting.
    write_lock(&repo, &state, pid);
    let state_path = state
        .join("dead-code")
        .join(repo_key(&repo))
        .join("state.json");
    write_json(&state_path, dead_code_state(&root, &repo, &state, pid));
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let before = agent(&frames(&mut inbox), "dead-code")
        .expect("a dead-code snapshot")
        .clone();
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("dead-code")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let after = agent(&all, "dead-code").expect("the answering snapshot");
    assert_ne!(
        after["notice"], before["notice"],
        "a running family's Start answered with the unchanged snapshot: {all:?}"
    );
    assert!(
        after["notice"]
            .as_str()
            .unwrap_or_default()
            .contains("already running"),
        "{all:?}"
    );
    assert!(recorded.lock().expect("recorded spawns").is_empty());

    kill_stand_in(pid);
}

#[tokio::test]
async fn a_start_refused_at_the_program_resolution_settles_on_the_refusal() {
    let root = scratch("start-program-refusal");
    let app = app_at(&root);
    let missing = root.join("missing/devboard");
    devboard::agents_mode::set_program_link(&app, "scout", Some(missing.clone()));
    let (conn, mut inbox) = connection_for(&app).await;
    // The poll owns the projection a Start's answer restates.
    devboard::agents_mode::poll_once(&app);
    let _ = frames(&mut inbox);

    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("scout")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let answered = agent(&all, "scout")
        .expect("the answering snapshot")
        .clone();
    assert_ne!(answered["lifecycle"], json!("starting"), "{all:?}");
    let refusal = answered["error"]
        .as_str()
        .expect("the refusal on the card")
        .to_string();
    assert!(refusal.contains("missing prerequisite"), "{refusal}");
    assert!(
        refusal.contains(&missing.to_string_lossy().into_owned()),
        "{refusal}"
    );

    // `/agents` answers from the cache the command wrote, and must not keep
    // the preview's `starting` the refusal never reached.
    devboard::agents_mode::handle(&app, &conn, &Command::GetAgents).await;
    let all = frames(&mut inbox);
    let listed = all
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .filter_map(|frame| frame.get("agents").and_then(Value::as_array))
        .flatten()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some("scout"))
        .expect("the cached scout projection")
        .clone();
    assert_eq!(
        listed["lifecycle"], answered["lifecycle"],
        "the cached read and the Start's answer disagree: {listed:?}"
    );
    assert_eq!(listed["error"], answered["error"], "{listed:?}");

    // `/agents/{id}` reads the family fresh, and it must agree.
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgent {
            id: Some(json!("scout")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let fresh = agent(&all, "scout").expect("the fresh scout projection");
    assert_eq!(fresh["lifecycle"], listed["lifecycle"], "{all:?}");
    assert_eq!(fresh["error"], listed["error"], "{all:?}");

    // Pressing Start again settles on the new attempt's own state instead of
    // replaying the previous preview.
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("scout")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let again = agent(&all, "scout").expect("the second answer");
    assert_ne!(again["lifecycle"], json!("starting"), "{all:?}");
    assert!(
        again["error"]
            .as_str()
            .is_some_and(|error| error.contains("missing prerequisite")),
        "{all:?}"
    );
}

#[tokio::test]
async fn an_unchanged_snapshot_is_not_rebroadcast() {
    let root = scratch("quiet-poll");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let _ = frames(&mut inbox);

    // The replay opens its settle window; every tick after it must find the
    // same state and publish nothing.
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    for _ in 0..4 {
        devboard::agents_mode::poll_once(&app);
    }

    let all = frames(&mut inbox);
    assert!(
        find(&all, "agentState").is_empty(),
        "an unchanged snapshot was rebroadcast: {all:?}"
    );
}

/// One governor slot file as a live peer of its starter would write it.
fn write_slot(directory: &Path, id: &str, starter: &str) {
    let pid = std::process::id();
    write_json(
        &directory.join(format!("{id}.json")),
        json!({
            "id": id,
            "pid": pid,
            "pidStart": devboard::resources::process_start_ticks(pid),
            "kind": "peer",
            "starter": starter,
            "label": "omp acp",
            "startedAt": "2026-11-14T00:00:00.000Z",
        }),
    );
}

#[tokio::test]
async fn a_family_snapshot_carries_its_live_peer_count() {
    // `lifecycle` is the worker process: a family between cadence ticks reads
    // `running` while it holds no cap slot. The snapshot's `peers` is the
    // count the deferral line groups by starter, so the page can state it.
    let root = scratch("family-peers");
    let app = app_at(&root);
    let slots = root.join("state").join("resources").join("slots");
    std::fs::create_dir_all(&slots).expect("a slots directory");
    write_slot(&slots, "a", "Auto Scout");
    write_slot(&slots, "b", "Auto Scout");
    write_slot(&slots, "c", "MCP optimizer");

    let (conn, mut inbox) = connection_for(&app).await;
    app.open(&conn).await;
    let initial = frames(&mut inbox);
    let listed = initial
        .iter()
        .rev()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .and_then(|frame| frame.get("agents"))
        .and_then(Value::as_array)
        .expect("the connect replay's agents frame");
    let count = |id: &str| {
        listed
            .iter()
            .find(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
            .map(|agent| agent["peers"].clone())
            .expect("a listed family")
    };
    assert_eq!(count("scout"), json!(2), "{listed:?}");
    assert_eq!(count("mcp-optimizer"), json!(1), "{listed:?}");
    assert_eq!(count("dead-code"), json!(0), "{listed:?}");

    // A peer ending changes the projection while the family's own state stands
    // still: the poll owes the page this update, and only this family's.
    std::fs::remove_file(slots.join("b.json")).expect("the ended slot");
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    devboard::agents_mode::poll_once(&app);
    let after = frames(&mut inbox);
    let scout = agent(&after, "scout").expect("the republished scout snapshot");
    assert_eq!(scout["peers"], 1, "{scout:?}");
    assert!(
        agent(&after, "dead-code").is_none(),
        "an unchanged family was rebroadcast: {after:?}"
    );
}

#[tokio::test]
async fn a_get_agents_read_never_starves_the_poll() {
    let root = scratch("read-poll");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let scan = repo.join(".devboard/.tmp/scout/scans/scan-1");
    std::fs::create_dir_all(&scan).expect("a scan directory");
    write_json(&scan.join("activity.json"), json!(["first line"]));
    write_json(
        &state.join("scout").join(repo_key(&repo)).join("state.json"),
        json!({
            "version": 2,
            "repo": "owner/repo",
            "root": repo.to_string_lossy(),
            "lifecycle": "scanning",
            "enabled": true,
            "worker": null,
            "limits": {"maxPerHour": 10, "maxPending": 5},
            "intervalMinutes": 1,
            "lastScanStartedAt": "2026-01-02T00:00:00.000Z",
            "issues": [],
            "openTitles": [],
            "releaseSignature": null,
            "sync": {"state": "ok", "at": "2026-01-02T00:00:00.000Z", "error": null},
            "scan": {
                "scanId": "scan-1",
                "startedAt": "2026-01-02T00:00:00.000Z",
                "requested": 1
            },
            "newestScanId": "scan-1",
            "nextAttemptAt": null,
            "lastError": null,
            "notice": null,
            "updatedAt": "2026-01-02T00:00:01.000Z",
        }),
    );
    let (conn, mut inbox) = connection_for(&app).await;

    // A running family's page reads `getAgents` every second; that read is
    // answered from the poll's projection and must leave the poll its tick.
    devboard::agents_mode::handle(&app, &conn, &Command::GetAgents).await;
    let _ = frames(&mut inbox);
    write_json(
        &scan.join("activity.json"),
        json!(["first line", "second line"]),
    );
    devboard::agents_mode::handle(&app, &conn, &Command::GetAgents).await;
    let _ = frames(&mut inbox);
    devboard::agents_mode::poll_once(&app);
    let _ = frames(&mut inbox);

    devboard::agents_mode::handle(&app, &conn, &Command::GetAgents).await;
    let all = frames(&mut inbox);
    let scout = all
        .iter()
        .rev()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .and_then(|frame| frame.get("agents"))
        .and_then(Value::as_array)
        .and_then(|agents| {
            agents
                .iter()
                .find(|agent| agent.get("id").and_then(Value::as_str) == Some("scout"))
        })
        .expect("a scout snapshot");
    assert_eq!(scout["detail"]["scanId"], "scan-1");
    assert_eq!(
        scout["detail"]["entries"],
        json!(["first line", "second line"]),
        "a read deferred the poll, so the activity log froze: {scout:?}"
    );
}

/// One versioned worker state in a family's tree.
fn versioned_worker_state(repo: &Path, state_dir: &Path, version: &str, worker_pid: u32) -> Value {
    let mut value = dead_code_state(&repo.join(".."), repo, state_dir, worker_pid);
    value["version"] = json!(1);
    value["harnessVersion"] = json!(version);
    value
}

fn versioned_state_path(state_dir: &Path, family: &str, repo: &Path, version: &str) -> PathBuf {
    state_dir
        .join(family)
        .join(repo_key(repo))
        .join("workers")
        .join(version)
        .join("state.json")
}

#[tokio::test]
async fn an_unchanged_family_is_not_read_and_history_does_not_matter() {
    let root = scratch("history");
    let repo = root.join("repo");
    let state = root.join("state");
    let five = state.join("dead-code").join(repo_key(&repo));
    let fifty = state.join("consistent-naming").join(repo_key(&repo));
    for index in 0..5 {
        let version = format!("1.0.{index}");
        write_json(
            &versioned_state_path(&state, "dead-code", &repo, &version),
            versioned_worker_state(&repo, &state, &version, 9_000 + index),
        );
    }
    let mut changed_path = PathBuf::new();
    for index in 0..50 {
        let version = format!("1.1.{index}");
        let path = versioned_state_path(&state, "consistent-naming", &repo, &version);
        write_json(
            &path,
            versioned_worker_state(&repo, &state, &version, 8_000 + index),
        );
        if index == 7 {
            changed_path = path;
        }
    }

    let app = app_at(&root);
    // One interval warms the projections; the next one is the measured
    // interval, and it reads nothing at all.
    devboard::agents_mode::poll_once(&app);
    let watcher = AccessCounter::watch(&state);
    devboard::agents_mode::poll_once(&app);
    let counts = watcher.take();
    let reads_under = |root: &Path| -> u64 {
        counts
            .iter()
            .filter(|(path, _)| path.starts_with(root))
            .map(|(_, count)| *count)
            .sum()
    };
    let five_reads = reads_under(&five);
    let fifty_reads = reads_under(&fifty);
    assert_eq!(
        five_reads, 0,
        "an unchanged five-worker family is not read: {counts:?}"
    );
    assert_eq!(
        fifty_reads, five_reads,
        "history does not change an unchanged interval's reads"
    );

    // A changed family reads exactly the changed file.
    let mut changed = versioned_worker_state(&repo, &state, "1.1.7", 8_007);
    changed["updatedAt"] = json!("2026-11-10T01:00:00.000Z");
    write_json(&changed_path, changed);
    devboard::agents_mode::poll_once(&app);
    let counts = watcher.take();
    assert_eq!(
        counts.get(&changed_path).copied().unwrap_or(0),
        1,
        "the changed record is read once"
    );
    assert_eq!(
        counts
            .iter()
            .filter(|(path, _)| path.starts_with(&five))
            .map(|(_, count)| *count)
            .sum::<u64>(),
        0,
        "the unchanged family stays unread"
    );
}

#[tokio::test]
async fn a_changed_family_reaches_a_client_within_one_second() {
    let root = scratch("freshness");
    let repo = root.join("repo");
    let state = root.join("state");
    let family = state.join("dead-code").join(repo_key(&repo));
    let path = family.join("workers").join("1.0.0").join("state.json");
    write_json(&path, versioned_worker_state(&repo, &state, "1.0.0", 9_001));
    let app = app_at(&root);
    let (_conn, mut inbox) = connection_for(&app).await;
    // The first poll builds the projection; the change is what the measured
    // tick has to notice.
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let _ = frames(&mut inbox);

    let mut changed = versioned_worker_state(&repo, &state, "1.0.0", 9_001);
    changed["lifecycle"] = json!("failed");
    write_json(&path, changed);

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        let all = frames(&mut inbox);
        if let Some(agent) = agent(&all, "dead-code") {
            if agent["lifecycle"] == json!("failed") {
                return;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "a changed family reaches the client within one second"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

const NINE_FAMILIES: [&str; 9] = [
    "scout",
    "watchdog",
    "design",
    "dead-code",
    "mcp-optimizer",
    "api-standards",
    "single-responsibility",
    "consistent-naming",
    "release-train",
];

/// A live stand-in whose exit a waiter reaps, so killing it makes the pid
/// observably dead instead of leaving a zombie the kernel still reports.
fn stand_in_reapable() -> u32 {
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("a stand-in worker");
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    pid
}

/// The lock each family's snapshot reads as an attached worker.
fn family_lock_path(root: &Path, family: &str) -> PathBuf {
    let repo = root.join("repo");
    let state = root.join("state");
    match family {
        "watchdog" => repo.join(".devboard/.tmp/watchdog/lock"),
        "mcp-optimizer" => state.join("coach/lock"),
        "release-train" => state.join("release-train/lock"),
        other => repo.join(".devboard/.tmp").join(other).join("lock"),
    }
}

fn write_family_lock(root: &Path, family: &str, pid: u32, version: Option<&str>) {
    let repo = root.join("repo");
    let state = root.join("state");
    let lock = json!({
        "pid": pid,
        "startedAt": devboard::journal::now_iso8601(),
        "repo": repo.to_string_lossy(),
        "stateDir": state.to_string_lossy(),
        "harnessVersion": version,
        "argv": ["devboard", "worker", family],
    });
    if family == "release-train" {
        // Release attachment is a published worker record, not only a lock.
        let directory = state.join("release-train");
        let key = version.unwrap_or("0");
        write_json(&directory.join(format!("lock.{key}")), lock);
        write_json(
            &directory.join("workers").join(key).join("worker.json"),
            release_worker_state(pid, &state),
        );
        return;
    }
    write_json(&family_lock_path(root, family), lock);
}

/// The release family refuses a root that is not a canonical git checkout.
fn git_checkout(repo: &Path) {
    let status = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(repo)
        .status()
        .expect("git init");
    assert!(status.success());
}

fn kill_recorded(recorded: &Arc<Mutex<Vec<u32>>>) {
    for pid in recorded.lock().expect("stand-ins").iter() {
        kill_stand_in(*pid);
    }
}

struct FamilyHarness {
    app: Arc<App>,
    conn: Conn,
    inbox: UnboundedReceiver<String>,
    pids: Arc<Mutex<Vec<u32>>>,
    spawns: RecordedSpawns,
}

/// The pid a family's spawn recorded. The spawn runs on the blocking pool, so
/// a Start that returned has not necessarily recorded its pid yet: wait for it
/// instead of assuming the ordering.
async fn recorded_pid(harness: &FamilyHarness, family: &str) -> u32 {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(pid) = harness.pids.lock().expect("pids").first().copied() {
            return pid;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{family}: no pid was recorded before the deadline"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

async fn family_harness(
    root: &Path,
    family: &str,
    preflight: devboard::agents_mode::PreflightCallback,
    publishes_lock: bool,
) -> FamilyHarness {
    let app = app_at(root);
    if family == "release-train" {
        git_checkout(&root.join("repo"));
    }
    devboard::agents_mode::set_preflight(&app, family, preflight);
    devboard::agents_mode::set_agent_environment(&app, || Box::pin(async { Ok(HashMap::new()) }));
    let pids: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let spawns: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let pids_for_spawn = Arc::clone(&pids);
    let spawns_for_spawn = Arc::clone(&spawns);
    let root_for_spawn = root.to_path_buf();
    let family_for_spawn = family.to_string();
    let version_for_spawn = app.running_version.clone();
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        spawns_for_spawn
            .lock()
            .expect("spawns")
            .push((argv.to_vec(), environment.clone()));
        let pid = stand_in_reapable();
        pids_for_spawn.lock().expect("pids").push(pid);
        if publishes_lock {
            write_family_lock(
                &root_for_spawn,
                &family_for_spawn,
                pid,
                version_for_spawn.as_deref(),
            );
        }
        Some(pid)
    });
    let (conn, inbox) = connection_for(&app).await;
    FamilyHarness {
        app,
        conn,
        inbox,
        pids,
        spawns,
    }
}

/// Waits for the spawn an armed Start runs beside its answer.
///
/// A repo family answers its Start from the armed state and forks the worker on
/// a task of its own, so a test that inspects the spawn or the pid it recorded
/// waits for it instead of reading an empty list.
async fn wait_until_spawned(spawns: &RecordedSpawns, family: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while spawns.lock().expect("spawns").is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "{family}: Start never spawned its worker"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

async fn wait_for_spawn(harness: &FamilyHarness, family: &str) {
    wait_until_spawned(&harness.spawns, family).await;
}

async fn start_family(
    harness: &mut FamilyHarness,
    family: &str,
) -> (Vec<Value>, std::time::Duration) {
    let started = std::time::Instant::now();
    devboard::agents_mode::handle(
        &harness.app,
        &harness.conn,
        &Command::StartAgent {
            id: Some(json!(family)),
        },
    )
    .await;
    let elapsed = started.elapsed();
    wait_for_spawn(harness, family).await;
    (frames(&mut harness.inbox), elapsed)
}

/// The newest snapshot a targeted read answers, draining the connection first.
async fn read_agent(harness: &mut FamilyHarness, family: &str) -> Value {
    let _ = frames(&mut harness.inbox);
    devboard::agents_mode::handle(
        &harness.app,
        &harness.conn,
        &Command::GetAgent {
            id: Some(json!(family)),
        },
    )
    .await;
    agent(&frames(&mut harness.inbox), family)
        .cloned()
        .unwrap_or(Value::Null)
}

fn assert_spawned_program(harness: &FamilyHarness, family: &str) {
    let spawns = harness.spawns.lock().expect("spawns");
    assert_eq!(spawns.len(), 1, "{family}: one spawn");
    let argv = &spawns[0].0;
    assert!(
        !argv[0].contains(" (deleted)"),
        "{family}: a deleted executable reached argv: {argv:?}"
    );
    assert!(
        Path::new(&argv[0]).is_file(),
        "{family}: argv[0] is not an existing regular file: {argv:?}"
    );
}

#[tokio::test]
async fn a_slow_preflight_does_not_delay_the_spawn() {
    for family in NINE_FAMILIES {
        let root = scratch(&format!("slow-spawn-{family}"));
        let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let completed_for = Arc::clone(&completed);
        let preflight: devboard::agents_mode::PreflightCallback = Arc::new(move |_request| {
            let completed = Arc::clone(&completed_for);
            Box::pin(async move {
                std::future::pending::<()>().await;
                completed.store(true, Ordering::SeqCst);
                Ok("owner/repository".to_string())
            })
        });
        let mut harness = family_harness(&root, family, preflight, false).await;
        let (all, elapsed) = start_family(&mut harness, family).await;
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "{family}: Start waited for its pending preflight ({elapsed:?})"
        );
        assert_spawned_program(&harness, family);
        let snapshot = agent(&all, family).expect("a family snapshot");
        assert_eq!(snapshot["lifecycle"], "starting", "{family}: {all:?}");
        assert!(
            !completed.load(Ordering::SeqCst),
            "{family}: the preflight completed before Start answered"
        );
        kill_recorded(&harness.pids);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[tokio::test]
async fn every_family_reaches_running_inside_two_seconds() {
    for family in NINE_FAMILIES {
        let root = scratch(&format!("running-{family}"));
        let preflight: devboard::agents_mode::PreflightCallback =
            Arc::new(|_request| Box::pin(async { Ok("owner/repository".to_string()) }));
        let mut harness = family_harness(&root, family, preflight, true).await;
        let started = std::time::Instant::now();
        devboard::agents_mode::handle(
            &harness.app,
            &harness.conn,
            &Command::StartAgent {
                id: Some(json!(family)),
            },
        )
        .await;
        wait_for_spawn(&harness, family).await;
        assert_spawned_program(&harness, family);
        let deadline = started + std::time::Duration::from_millis(2_000);
        let snapshot = loop {
            let snapshot = read_agent(&mut harness, family).await;
            let running = snapshot["lifecycle"] == json!("running");
            let workers = snapshot["workers"]
                .as_array()
                .map(|workers| !workers.is_empty())
                .unwrap_or(false);
            if running && workers {
                break snapshot;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{family}: never reached running with a worker: {snapshot:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        };
        assert_eq!(snapshot["lifecycle"], json!("running"), "{family}");
        kill_recorded(&harness.pids);
        let _ = std::fs::remove_dir_all(&root);
    }
}

fn refused_after_release(
    release: tokio::sync::oneshot::Receiver<()>,
    message: String,
) -> devboard::agents_mode::PreflightCallback {
    let release = Arc::new(Mutex::new(Some(release)));
    Arc::new(move |_request| {
        let release = Arc::clone(&release);
        let message = message.clone();
        Box::pin(async move {
            let receiver = release.lock().expect("release").take();
            if let Some(receiver) = receiver {
                let _ = receiver.await;
            }
            Err(message)
        })
    })
}

async fn wait_for_refusal(harness: &mut FamilyHarness, family: &str, pid: u32) -> Value {
    // The refusal lands on the card and the killed worker is reaped on its own
    // schedule; a loaded host starves both by seconds, so the budget bounds the
    // pair, never the latency the product proves.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let snapshot = read_agent(harness, family).await;
        let refused = snapshot["error"].as_str().is_some() || snapshot["notice"].as_str().is_some();
        let workers = snapshot["workers"].as_array().cloned().unwrap_or_default();
        if refused && pid_dead(pid) && workers.is_empty() {
            return snapshot;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{family}: the refusal never landed with a dead worker: {snapshot:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

fn pid_dead(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) != 0 }
}

#[tokio::test]
async fn a_failed_preflight_stops_the_spawned_worker() {
    let fault = "missing prerequisite: the Gitea token cannot write to acme/fixture on \
                 http://forge.test";
    for family in NINE_FAMILIES {
        let root = scratch(&format!("refused-{family}"));
        let (release, held) = tokio::sync::oneshot::channel();
        let preflight = refused_after_release(held, fault.to_string());
        let mut harness = family_harness(&root, family, preflight, true).await;
        let (all, _) = start_family(&mut harness, family).await;
        assert!(find(&all, "error").is_empty(), "{family}: {all:?}");
        assert_spawned_program(&harness, family);
        let pid = recorded_pid(&harness, family).await;
        release.send(()).expect("release the preflight");
        let snapshot = wait_for_refusal(&mut harness, family, pid).await;
        assert_eq!(snapshot["error"], json!(fault), "{family}: {snapshot:?}");
        assert_eq!(snapshot["notice"], Value::Null, "{family}: {snapshot:?}");
        kill_recorded(&harness.pids);
        let _ = std::fs::remove_dir_all(&root);
    }

    // A latency refusal stays on the card and is never answered as a generic
    // error frame.
    let root = scratch("refused-latency");
    let latency = "the Gitea repository acme/fixture could not be read before Start's deadline: \
                   GET /repos/acme/fixture failed: the request timed out after 19745 ms; \
                   press Start to retry.";
    let (release, held) = tokio::sync::oneshot::channel();
    let preflight = refused_after_release(held, latency.to_string());
    let mut harness = family_harness(&root, "scout", preflight, true).await;
    let (all, _) = start_family(&mut harness, "scout").await;
    assert!(find(&all, "error").is_empty(), "{all:?}");
    let pid = recorded_pid(&harness, "scout").await;
    release.send(()).expect("release the preflight");
    let snapshot = wait_for_refusal(&mut harness, "scout", pid).await;
    assert_eq!(snapshot["notice"], json!(latency), "{snapshot:?}");
    assert_eq!(snapshot["error"], Value::Null, "{snapshot:?}");
    kill_recorded(&harness.pids);
    let _ = std::fs::remove_dir_all(&root);
}

/// Polls targeted reads until the family publishes a snapshot the caller
/// accepts, returning it with every frame observed while waiting.
async fn wait_for_snapshot(
    app: &Arc<App>,
    conn: &Conn,
    inbox: &mut UnboundedReceiver<String>,
    id: &str,
    mut ready: impl FnMut(&Value) -> bool,
) -> (Value, Vec<Value>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2_000);
    let mut collected: Vec<Value> = Vec::new();
    loop {
        devboard::agents_mode::handle(
            app,
            conn,
            &Command::GetAgent {
                id: Some(json!(id)),
            },
        )
        .await;
        collected.extend(frames(inbox));
        if let Some(snapshot) = collected
            .iter()
            .filter_map(|frame| frame.get("agent"))
            .filter(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
            .next_back()
        {
            if ready(snapshot) {
                return (snapshot.clone(), collected);
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{id}: no matching snapshot within two seconds"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// A page can ask twice inside the coalescing interval: the second command must
/// answer the same projection without starting a second worker refresh, and a
/// request past the interval starts the next one.
#[tokio::test]
async fn a_repeated_page_open_refresh_is_coalesced_for_the_family() {
    use std::time::Duration;

    let root = scratch("refresh-coalescing");
    let app = app_at(&root);
    let repo = root.join("repo");
    let state = root.join("state");
    let child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("a stand-in worker");
    let pid = child.id();
    std::mem::forget(child);
    let lock = devboard::workers::single_responsibility::lock_path(&repo);
    write_json(
        &lock,
        json!({
            "pid": pid,
            "startedAt": devboard::journal::now_iso8601(),
            "repo": repo.to_string_lossy(),
            "stateDir": state.to_string_lossy(),
            "harnessVersion": null,
            "argv": ["devboard", "worker", "single-responsibility"],
        }),
    );
    let control = devboard::workers::single_responsibility::control_directory(&state, &repo);
    let (conn, mut inbox) = connection_for(&app).await;

    let first = Command::RefreshAgent {
        id: Some(json!("single-responsibility")),
    };
    devboard::agents_mode::handle(&app, &conn, &first).await;
    let answered = frames(&mut inbox);
    let opened = agent(&answered, "single-responsibility")
        .expect("the first refresh answers a snapshot")
        .clone();
    assert_eq!(
        control_commands_until(&control, 1).await,
        vec![json!({"type": "refresh"})]
    );

    // One millisecond later, inside the interval: the answer repeats and no
    // worker refresh command is written.
    tokio::time::sleep(Duration::from_millis(1)).await;
    devboard::agents_mode::handle(&app, &conn, &first).await;
    let repeated = frames(&mut inbox);
    assert_eq!(
        agent(&repeated, "single-responsibility"),
        Some(&opened),
        "a coalesced refresh answers the same agentState frame"
    );
    assert!(find(&repeated, "error").is_empty(), "{repeated:?}");
    assert_eq!(
        control_commands_until(&control, 1).await.len(),
        1,
        "a coalesced refresh writes no worker refresh command"
    );

    // Past the interval, the next page open starts the next refresh.
    tokio::time::sleep(Duration::from_millis(5_001)).await;
    devboard::agents_mode::handle(&app, &conn, &first).await;
    let next = frames(&mut inbox);
    assert!(agent(&next, "single-responsibility").is_some());
    assert_eq!(
        control_commands_until(&control, 2).await,
        vec![json!({"type": "refresh"}), json!({"type": "refresh"})]
    );
    kill_stand_in(pid);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refresh_answers_before_the_worker_nudge_reads_the_lock_directory() {
    let root = scratch("refresh-answer-first");
    let app = app_at(&root);
    let repo = root.join("repo");
    devboard::agents_mode::poll_once(&app);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(&app, &conn, &Command::GetAgents).await;
    let _ = frames(&mut inbox);

    let lock_directory = repo.join(".devboard").join(".tmp").join("release-flow");
    std::fs::create_dir_all(&lock_directory).expect("a lock directory");
    let fifo = lock_directory.join("lock.pending");
    make_fifo(&fifo);

    let answering = {
        let app = Arc::clone(&app);
        let conn = conn.clone();
        tokio::spawn(async move {
            devboard::agents_mode::handle(
                &app,
                &conn,
                &Command::RefreshAgent {
                    id: Some(json!("release-flow")),
                },
            )
            .await;
        })
    };
    let answered = tokio::time::timeout(Duration::from_secs(2), inbox.recv()).await;
    drain_fifo(fifo).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), answering).await;
    let text = answered
        .expect("the refresh answer must not wait for the worker nudge")
        .expect("an answered frame");
    let frame: Value = serde_json::from_str(&text).expect("a JSON frame");
    assert_eq!(frame["type"], json!("agentState"));
    assert_eq!(frame["agent"]["id"], json!("release-flow"));
}

/* ------------------------------------------------------------------------ */
/* Project-kind gates                                                        */
/* ------------------------------------------------------------------------ */

const RELEASE_HOST_REASON: &str =
    "Release Train runs only in a harness source checkout; this project is a host project.";
const DEPLOY_SOURCE_REASON: &str =
    "Deploy on main runs only on host projects; this project is the harness source checkout.";

/// The canonical fixture with its harness manifest removed: a host project.
fn host_scratch(label: &str) -> PathBuf {
    let root = scratch(label);
    std::fs::remove_file(root.join("repo/.devboard/package.json"))
        .expect("the harness manifest is the source marker");
    root
}

/// One agent inside the replay's single `agentsState` frame.
fn state_agent<'a>(frames: &'a [Value], id: &str) -> Option<&'a Value> {
    frames
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))?
        .get("agents")?
        .as_array()?
        .iter()
        .find(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
}

#[tokio::test]
async fn both_registries_carry_the_same_agent_ids_and_labels() {
    let rust: Vec<(String, String)> = devboard::agents_mode::descriptor_ids_and_labels()
        .into_iter()
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .collect();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/agent-registry.ts");
    let text = std::fs::read_to_string(&path).expect("the TypeScript registry");
    let table = &text[text
        .find("export const DEFAULT_AGENT_DESCRIPTORS")
        .expect("the default descriptors")..];
    let mut typescript: Vec<(String, String)> = Vec::new();
    for block in table.split("validateAgentDescriptor({").skip(1) {
        let field = |name: &str| -> String {
            let marker = format!("\n    {name}: \"");
            block
                .split(&marker)
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .unwrap_or_else(|| panic!("{name} in {block}"))
                .to_string()
        };
        typescript.push((field("id"), field("label")));
    }
    assert_eq!(rust, typescript, "the two registries must agree");
    assert!(
        rust.iter().any(|(id, _)| id == "deploy-on-main"),
        "both registries carry the deploy family: {rust:?}"
    );
}

#[tokio::test]
async fn a_source_checkout_enables_the_release_train_and_gates_the_deploy_family() {
    let root = scratch("gates-source");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);

    let release = state_agent(&all, "release-train").expect("a release-train snapshot");
    assert_eq!(
        release["availability"],
        json!({"state": "enabled", "reason": null}),
        "{release}"
    );

    let deploy = state_agent(&all, "deploy-on-main").expect("a deploy-on-main snapshot");
    assert_eq!(deploy["label"], "Deploy on main");
    assert_eq!(deploy["scope"], "repository");
    assert_eq!(
        deploy["availability"],
        json!({"state": "disabled", "reason": DEPLOY_SOURCE_REASON}),
        "{deploy}"
    );
    assert_eq!(
        deploy["cadence"],
        Value::Null,
        "a push-triggered family carries no interval"
    );
}

#[tokio::test]
async fn a_host_project_enables_deploy_and_gates_the_release_train() {
    let root = host_scratch("gates-host");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);

    let deploy = state_agent(&all, "deploy-on-main").expect("a deploy-on-main snapshot");
    assert_eq!(
        deploy["availability"],
        json!({"state": "enabled", "reason": null}),
        "{deploy}"
    );
    assert_eq!(
        deploy["deploys"],
        json!([]),
        "a family with no recorded run lists no deploy"
    );

    let release = state_agent(&all, "release-train").expect("a release-train snapshot");
    assert_eq!(
        release["availability"],
        json!({"state": "disabled", "reason": RELEASE_HOST_REASON}),
        "{release}"
    );
}

#[tokio::test]
async fn a_gated_off_start_refuses_with_its_reason_and_spawns_nothing() {
    let root = host_scratch("gate-start-host");
    let app = app_at(&root);
    let recorded: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let recorded_spawn = Arc::clone(&recorded);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawn
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        None
    });
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("release-train")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let errors: Vec<&str> = find(&all, "error")
        .iter()
        .filter_map(|frame| frame.get("message").and_then(Value::as_str))
        .collect();
    assert_eq!(errors.len(), 1, "{all:?}");
    assert!(errors[0].contains(RELEASE_HOST_REASON), "{errors:?}");
    assert!(
        recorded.lock().expect("recorded spawns").is_empty(),
        "a gated-off Start starts no worker"
    );
}

#[tokio::test]
async fn a_deploy_start_on_the_source_checkout_refuses_and_spawns_nothing() {
    let root = scratch("gate-start-source");
    let app = app_at(&root);
    let recorded: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let recorded_spawn = Arc::clone(&recorded);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawn
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        None
    });
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::StartAgent {
            id: Some(json!("deploy-on-main")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let errors: Vec<&str> = find(&all, "error")
        .iter()
        .filter_map(|frame| frame.get("message").and_then(Value::as_str))
        .collect();
    assert_eq!(errors.len(), 1, "{all:?}");
    assert!(errors[0].contains(DEPLOY_SOURCE_REASON), "{errors:?}");
    assert!(recorded.lock().expect("recorded spawns").is_empty());
}

#[tokio::test]
async fn a_deploy_settings_save_is_refused_because_the_family_has_none() {
    let root = host_scratch("deploy-settings");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::SetAgentSettings {
            id: Some(json!("deploy-on-main")),
            minutes: Some(json!(5)),
            max_per_hour: Some(Value::Null),
            max_pending: Some(Value::Null),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let errors: Vec<&str> = find(&all, "error")
        .iter()
        .filter_map(|frame| frame.get("message").and_then(Value::as_str))
        .collect();
    assert_eq!(errors.len(), 1, "{all:?}");
    assert_eq!(errors[0], "Deploy on main has no settings.", "{errors:?}");
    assert!(
        !root.join("state/deploy-on-main/settings.json").exists(),
        "no deploy settings file is written"
    );
}

#[tokio::test]
async fn the_deploy_prompt_loads_through_the_family_prompt_kind() {
    let root = scratch("deploy-prompt");
    let repo = common::harness_root()
        .parent()
        .expect("the harness root has a parent")
        .to_path_buf();
    let config = Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: repo.join("adrs"),
        repo_dir: repo.clone(),
        goal_file: repo.join("GOAL.md"),
        static_dir: None,
        agent_command: "omp acp".to_string(),
        state_dir: root.join("state"),
        allowed_hosts: Vec::new(),
        feedback: None,
    };
    let journal = Journal::open(&config.state_dir, &config.repo_dir, 0);
    let app = App::new(config, journal);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::handle(
        &app,
        &conn,
        &Command::GetAgentPrompt {
            id: Some(json!("deploy-on-main")),
        },
    )
    .await;
    let all = frames(&mut inbox);
    let prompt = all
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentPromptState"))
        .expect("a prompt frame");
    let text = prompt["prompt"]["text"].as_str().expect("the prompt text");
    assert!(
        text.starts_with("## Manifesto"),
        "the deploy prompt begins with its manifesto: {text:.80}"
    );
    assert!(text.contains(".worktree/deploy-main"), "{text:.200}");
}

#[tokio::test]
async fn an_installed_host_inverts_the_two_project_gates() {
    let root = scratch("gates-installed");
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".devboard/bin")).expect("a bin directory");
    std::fs::write(repo.join(".devboard/bin/devboard"), "").expect("a harness binary");
    std::fs::write(
        repo.join(".devboard/devboard.json"),
        "{\"name\":\"@dsdenes/devboard\",\"version\":\"9.9.9\"}\n",
    )
    .expect("a release manifest");
    assert!(devboard::version::is_installed_host(&repo));

    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let deploy = state_agent(&all, "deploy-on-main").expect("a deploy-on-main snapshot");
    assert_eq!(
        deploy["availability"],
        json!({"state": "enabled", "reason": null}),
        "{deploy}"
    );
    let release = state_agent(&all, "release-train").expect("a release-train snapshot");
    assert_eq!(
        release["availability"],
        json!({"state": "disabled", "reason": RELEASE_HOST_REASON}),
        "{release}"
    );
}

#[tokio::test]
async fn an_enabled_dead_release_worker_is_started_without_a_start_click() {
    let root = scratch("release-auto-start");
    let repo = root.join("repo");
    let state = root.join("state");
    make_checkout(&repo);
    enabled_dead_release_worker(&repo, &state, 999_999_999);
    let app = app_at(&root);

    let recorded: RecordedSpawns = Arc::new(Mutex::new(Vec::new()));
    let child_pid = Arc::new(Mutex::new(None::<u32>));
    let recorded_spawn = Arc::clone(&recorded);
    let child_for_spawn = Arc::clone(&child_pid);
    devboard::agents_mode::set_spawn(&app, move |argv, environment| {
        recorded_spawn
            .lock()
            .expect("recorded spawns")
            .push((argv.to_vec(), environment.clone()));
        let child = std::process::Command::new("sleep")
            .arg("5")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("a stand-in worker");
        let pid = child.id();
        std::mem::forget(child);
        *child_for_spawn.lock().expect("a pid") = Some(pid);
        Some(pid)
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if !recorded.lock().expect("recorded spawns").is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "an enabled dead worker was never restarted"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let spawned = recorded.lock().expect("recorded spawns");
    assert_eq!(spawned[0].0[1..3], ["worker", "release-train"]);
    let pid = *child_pid.lock().expect("a pid");
    if let Some(pid) = pid {
        let _ = std::process::Command::new("kill")
            .arg("-9")
            .arg(pid.to_string())
            .status();
    }
}

#[tokio::test]
async fn a_failing_release_auto_start_retries_on_a_bounded_backoff() {
    let root = scratch("release-auto-start-backoff");
    let repo = root.join("repo");
    let state = root.join("state");
    make_checkout(&repo);
    enabled_dead_release_worker(&repo, &state, 999_999_998);
    let app = app_at(&root);

    let attempts: Arc<Mutex<Vec<std::time::Instant>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&attempts);
    devboard::agents_mode::set_spawn(&app, move |_argv, _environment| {
        recorded
            .lock()
            .expect("attempts")
            .push(std::time::Instant::now());
        None
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        if attempts.lock().expect("attempts").len() >= 2 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "a failing automatic start was not retried"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let times = attempts.lock().expect("attempts").clone();
    let gap = times[1].duration_since(times[0]);
    assert!(
        gap >= std::time::Duration::from_millis(5_000),
        "the retry came back after only {gap:?}"
    );
    assert!(
        gap <= std::time::Duration::from_millis(60_000),
        "the retry waited {gap:?}"
    );
    let journal = std::fs::read_to_string(devboard::journal::journal_file(&state, &repo))
        .expect("the dashboard journal");
    let failures = journal
        .lines()
        .filter(|line| line.contains("automatic start failed"))
        .count();
    assert_eq!(failures, times.len(), "one journal line per attempt");
}

#[tokio::test]
async fn a_project_kind_flip_republishes_both_gated_families() {
    let root = scratch("gate-flip");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    assert_eq!(
        state_agent(&all, "release-train").expect("release")["availability"]["state"],
        "enabled"
    );

    std::fs::remove_file(root.join("repo/.devboard/package.json")).expect("the source marker");
    // The connect replay arms a one-second settle window; the poll owes
    // nothing until it closes.
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    devboard::agents_mode::poll_once(&app);
    let all = frames(&mut inbox);
    let release = agent(&all, "release-train").expect("a release snapshot");
    assert_eq!(
        release["availability"],
        json!({"state": "disabled", "reason": RELEASE_HOST_REASON}),
        "{release}"
    );
    let deploy = agent(&all, "deploy-on-main").expect("a deploy snapshot");
    assert_eq!(
        deploy["availability"],
        json!({"state": "enabled", "reason": null}),
        "{deploy}"
    );
}

/* ------------------------------------------------------------------------ */
/* Best-effort release metadata in the dashboard read                        */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug)]
struct StubResponse {
    status: u16,
    body: String,
}

fn json_response(value: Value) -> StubResponse {
    StubResponse {
        status: 200,
        body: value.to_string(),
    }
}

fn text_response(status: u16, body: &str) -> StubResponse {
    StubResponse {
        status,
        body: body.to_string(),
    }
}

type StubFuture = std::pin::Pin<Box<dyn std::future::Future<Output = StubResponse> + Send>>;

#[derive(Clone)]
struct StubState {
    handler: Arc<dyn Fn(String) -> StubFuture + Send + Sync>,
}

async fn stub_entry(
    State(state): State<StubState>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let path = request.uri().path().to_string();
    let answer = (state.handler)(path).await;
    axum::response::Response::builder()
        .status(answer.status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(answer.body))
        .expect("a stub response")
}

struct StubServer {
    base: String,
    handle: tokio::task::JoinHandle<()>,
}

impl StubServer {
    async fn start(handler: impl Fn(String) -> StubFuture + Send + Sync + 'static) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a stub listener");
        let port = listener.local_addr().expect("an address").port();
        let app = axum::Router::new()
            .fallback(stub_entry)
            .with_state(StubState {
                handler: Arc::new(handler),
            });
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            handle,
        }
    }
}

impl Drop for StubServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn gitea_checkout(root: &Path, base: &str) -> PathBuf {
    let repo = root.join("repo");
    for args in [
        vec!["init", "-q"],
        vec!["remote", "add", "origin", &format!("{base}/owner/name.git")],
    ] {
        let output = std::process::Command::new("git")
            .args(&args)
            .current_dir(&repo)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    repo
}

/// 0 answers the release read with a failure, 1 never answers it.
const RELEASE_FAILS: u64 = 0;
const RELEASE_HANGS: u64 = 1;

async fn filed_issue_read(mode: &Arc<AtomicU64>) -> (Vec<ForgeFact>, Duration, String) {
    let mode = Arc::clone(mode);
    let server = StubServer::start(move |path| {
        let mode = Arc::clone(&mode);
        Box::pin(async move {
            match path.as_str() {
                "/api/v1/repos/owner/name" => json_response(json!({
                    "full_name": "owner/name",
                    "private": false,
                    "permissions": {"pull": true, "push": false, "admin": false},
                })),
                "/api/v1/repos/owner/name/issues/1" => json_response(json!({
                    "number": 1,
                    "state": "closed",
                    "created_at": "2026-01-01T00:00:00Z",
                    "closed_at": "2026-01-02T00:00:00Z",
                })),
                "/api/v1/repos/owner/name/releases" => {
                    if mode.load(Ordering::SeqCst) == RELEASE_HANGS {
                        std::future::pending::<()>().await;
                    }
                    text_response(500, "the release endpoint failed")
                }
                _ => text_response(404, "unexpected"),
            }
        })
    })
    .await;
    let root = scratch("filed-release");
    let repo = gitea_checkout(&root, &server.base);
    let environment = HashMap::from([("DEVBOARD_GITEA_URL".to_string(), server.base.clone())]);
    let reader = devboard::agents_mode::live_forge_reader_within(repo, environment, 150);
    let url = format!("{}/owner/name/issues/1", server.base);
    let started = std::time::Instant::now();
    let facts = tokio::time::timeout(Duration::from_secs(2), reader(vec![url.clone()]))
        .await
        .expect("the issue read finishes under its deadline")
        .expect("the issue read answers");
    (facts, started.elapsed(), url)
}

#[tokio::test]
async fn a_release_read_failure_keeps_closed_issues_implemented() {
    let mode = Arc::new(AtomicU64::new(RELEASE_FAILS));
    let (facts, _, url) = filed_issue_read(&mode).await;
    assert_eq!(facts.len(), 1, "no row is dropped: {facts:?}");
    assert_eq!(facts[0].url, url);
    assert_eq!(facts[0].state, "implemented");
    assert!(facts[0].version.is_none());

    // The same read against a release endpoint that never answers still lands
    // the closed row, and finishes well before the release read would.
    mode.store(RELEASE_HANGS, Ordering::SeqCst);
    let (facts, elapsed, _) = filed_issue_read(&mode).await;
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].state, "implemented");
    assert!(facts[0].version.is_none());
    assert!(
        elapsed < Duration::from_secs(2),
        "the read kept its deadline: {elapsed:?}"
    );

    // A worker state's resolved version fills a dashboard fact with none.
    let issue = json!({
        "number": 1,
        "title": "A closed finding",
        "url": url,
        "createdAt": "2026-01-01T00:00:00Z",
        "state": "implemented",
        "category": null,
        "version": "1.2.3",
        "versionError": null,
    });
    let row = devboard::agents_mode::project_filed_issue(
        RepoFamilyId::Scout,
        &issue,
        Some(&ForgeAnswer {
            state: "implemented".to_string(),
            version: None,
        }),
        false,
    );
    assert_eq!(row["state"], "implemented");
    assert_eq!(row["version"], "1.2.3");
}

#[tokio::test]
async fn every_host_family_is_enabled_without_a_release_train() {
    let root = scratch("host-families");
    std::fs::remove_file(root.join("repo/.devboard/package.json"))
        .expect("a host checkout has no harness manifest");
    let app = app_at(&root);
    let (conn, mut inbox) = connection_for(&app).await;
    devboard::agents_mode::replay(&app, &conn);
    let all = frames(&mut inbox);
    let state = all
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("agentsState"))
        .expect("an agentsState frame");
    let agents = state
        .get("agents")
        .and_then(Value::as_array)
        .expect("an agents list");
    assert_eq!(agents.len(), 11);
    for agent in agents {
        let id = agent.get("id").and_then(Value::as_str).expect("an id");
        let availability = &agent["availability"];
        if id == "release-train" {
            assert_eq!(availability["state"], "disabled", "{agent}");
            assert!(
                availability["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("host project")),
                "{agent}"
            );
        } else {
            assert_eq!(
                availability["state"], "enabled",
                "{id} is available on a host project: {agent}"
            );
            assert!(availability["reason"].is_null(), "{id}: {agent}");
        }
    }
}
