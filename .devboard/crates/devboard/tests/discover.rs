//! Discover Mode: the crawl, its published artifacts, and the remote target.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devboard::app::{App, Conn};
use devboard::command::Command;
use devboard::config::Config;
use devboard::detached_run::{
    detached_run_directory, read_detached_run_state, DetachedRunState, DetachedRunStatus,
};
use devboard::journal::Journal;
use devboard::providers::{save_subscriptions, ProviderId, StoredSubscription};
use devboard::resources::{
    AdmissionError, CapGroup, DeferReason, Governor, GovernorOptions, MemoryReader,
};
use devboard::supervision::live_process;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;

fn devboard_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the devboard harness directory exists")
}

static CLONE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn stub_agent() -> String {
    format!("{} acp-stub", env!("CARGO_BIN_EXE_devboard"))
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
        let root = devboard_root().join(".test-tmp");
        std::fs::create_dir_all(&root).expect("scratch root exists");
        let path = root.join(format!(
            "discover-{label}-{}-{nanos}-{}",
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

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("a parent directory");
    }
    std::fs::write(path, text).expect("a fixture file");
}

fn copy_fixture(from: &Path, to: &Path) {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).expect("a parent directory");
    }
    std::fs::copy(from, to).expect("a copied fixture file");
}

fn git(repo: &Path, args: &[&str]) {
    let status = ProcessCommand::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

fn fixture_repo(scratch: &Scratch, label: &str, harness_source: bool) -> PathBuf {
    let repo = scratch.path().join(label);
    write(&repo.join("package.json"), "{\"name\":\"fixture-host\",\"version\":\"1.0.0\",\"scripts\":{\"test\":\"bun test\",\"build\":\"bun run build\"}}\n");
    write(
        &repo.join("README.md"),
        "# Fixture\n\nA fixture project for the discover crawl.\n",
    );
    write(
        &repo.join("src/order.ts"),
        "export function orderTotal(): number {\n  return 0;\n}\n",
    );
    write(&repo.join("test/order.test.ts"), "import { test, expect } from \"bun:test\";\n\ntest(\"order\", () => {\n  expect(1).toBe(1);\n});\n");
    write(
        &repo.join(".github/workflows/ci.yml"),
        "name: ci\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n",
    );
    write(&repo.join("GOAL.md"), "# Fixture goal\n");
    write(&repo.join(".gitignore"), "state/\n");
    // The page reads its cards' prompts from the host's `.devboard/prompts`.
    let prompts = devboard_root().join(".devboard").join("prompts");
    if let Ok(entries) = std::fs::read_dir(&prompts) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let shipped = name.starts_with("discover-") && name.ends_with(".md");
            let shared = name == "pr-style.md" || name == "devboard-collect-pr-knowledge.md";
            if !shipped && !shared {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                write(&repo.join(".devboard").join("prompts").join(&name), &text);
            }
        }
    }
    std::fs::create_dir_all(repo.join("adrs")).expect("an adr directory");
    if harness_source {
        write(
            &repo.join(".devboard/package.json"),
            "{\"name\":\"@dsdenes/devboard\",\"version\":\"0.1.0\"}\n",
        );
    }
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Discover Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-q",
            "-m",
            "fixture",
        ],
    );
    repo
}

/// The checkout a clone runner produces: a committed repository whose one host
/// file can ground a glossary.
fn clone_checkout(checkout: &Path) {
    std::fs::create_dir_all(checkout).expect("the clone directory");
    write(
        &checkout.join("README.md"),
        "# Fresh\n\nA freshly cloned fixture host.\n",
    );
    git(checkout, &["init", "-q"]);
    git(checkout, &["add", "-A"]);
    git(
        checkout,
        &[
            "-c",
            "user.name=Discover Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-q",
            "-m",
            "fixture",
        ],
    );
}

fn config(repo: &Path, state: &Path, command: String) -> Config {
    Config {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        adrs_dir: repo.join("adrs"),
        repo_dir: repo.to_path_buf(),
        goal_file: repo.join("GOAL.md"),
        static_dir: None,
        agent_command: command,
        state_dir: state.to_path_buf(),
        allowed_hosts: Vec::new(),
        feedback: None,
    }
}

fn provider(state: &Path) {
    save_subscriptions(
        state,
        &[StoredSubscription {
            id: "fixture-subscription".to_string(),
            provider: ProviderId::OpenCodeGo,
            label: "Fixture".to_string(),
            key: "sk-fixture-discover-key".to_string(),
            enabled: true,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
        }],
    )
    .expect("the fixture credentials are saved");
}

fn connect(_app: &Arc<App>) -> (Conn, UnboundedReceiver<String>) {
    let (outbox, inbox) = tokio::sync::mpsc::unbounded_channel();
    let conn = Conn::new(outbox);
    (conn, inbox)
}

async fn drain(inbox: &mut UnboundedReceiver<String>) -> Vec<Value> {
    let mut frames = Vec::new();
    while let Ok(text) = inbox.try_recv() {
        frames.push(serde_json::from_str(&text).expect("a JSON frame"));
    }
    frames
}

async fn next_frame(inbox: &mut UnboundedReceiver<String>, timeout: Duration) -> Value {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "a discover frame before the deadline");
        let text = tokio::time::timeout(remaining, inbox.recv())
            .await
            .expect("a frame before the deadline")
            .expect("an open outbox");
        let frame: Value = serde_json::from_str(&text).expect("a JSON frame");
        let kind = frame.get("type").and_then(Value::as_str).unwrap_or("");
        if kind.starts_with("discover") {
            return frame;
        }
    }
}

/// Collects frames until one satisfies `done`, keeping every frame seen.
async fn frames_until(
    inbox: &mut UnboundedReceiver<String>,
    done: impl Fn(&Value) -> bool,
    timeout: Duration,
) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut frames = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out; frames: {frames:?}");
        let frame = next_frame(inbox, remaining).await;
        let finished = done(&frame);
        frames.push(frame);
        if finished {
            return frames;
        }
    }
}

fn by_type<'a>(frames: &'a [Value], kind: &str) -> Vec<&'a Value> {
    frames
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some(kind))
        .collect()
}

fn state_of(frame: &Value) -> &Value {
    frame.get("state").expect("a discover state")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn discover_project_publishes_every_slice_and_replays() {
    let scratch = Scratch::new("publish");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    // An unusable usage endpoint answers at once instead of reaching a network.
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::DiscoverProject).await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(180),
    )
    .await;

    assert!(
        by_type(&frames, "discoverError").is_empty(),
        "no agent may fail: {frames:?}"
    );
    let started = by_type(&frames, "discoverStarted");
    let agents: Vec<&str> = started
        .iter()
        .map(|frame| frame.get("agent").and_then(Value::as_str).unwrap_or(""))
        .collect();
    assert_eq!(
        agents,
        vec![
            "sheet",
            "discover-glossary",
            "discover-testing-strategy",
            "discover-naming-conventions",
            "discover-coding-conventions",
            "discover-architecture-boundaries",
            "discover-pr-style",
            "discover-pr-knowledge",
        ]
    );
    let stopped = by_type(&frames, "discoverStopped");
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["completed"], json!(true));
    assert_eq!(stopped[0]["agent"], json!("discover-pr-knowledge"));
    assert_eq!(stopped[0]["mode"], json!("all"));

    let root = repo.join(".omp");
    for relative in [
        "discover/manifest.json",
        "discover/sheet.json",
        "discover/decisions.json",
        "discover/significance.json",
        "discover/glossary/orders.glossary.yaml",
        "discover/skills/discover-testing-strategy/SKILL.md",
        "discover/skills/discover-naming-conventions/SKILL.md",
        "discover/skills/discover-coding-conventions/SKILL.md",
        "discover/skills/discover-architecture-boundaries/SKILL.md",
        "discover/skills/discover-glossary/SKILL.md",
        "discover/skills/pr-style-profile/SKILL.md",
        "discover/skills/pr-comment-knowledge/SKILL.md",
        "discover/pr-style.json",
        "discover/pr-comment-knowledge.json",
        "skills/discover-testing-strategy/SKILL.md",
        "skills/discover-naming-conventions/SKILL.md",
        "skills/discover-coding-conventions/SKILL.md",
        "skills/discover-architecture-boundaries/SKILL.md",
        "skills/discover-glossary/SKILL.md",
        "skills/pr-style-profile/SKILL.md",
        "skills/pr-comment-knowledge/SKILL.md",
    ] {
        assert!(root.join(relative).is_file(), "{relative} is published");
    }
    assert!(
        !root.join("discover/staging").exists(),
        "staging is removed"
    );
    let pr_style_skill = std::fs::read_to_string(root.join("skills/pr-style-profile/SKILL.md"))
        .expect("the published PR style skill");
    assert!(
        pr_style_skill.contains("## Exemplars")
            && pr_style_skill.contains("## Sample")
            && pr_style_skill.contains("PR #12"),
        "the analyzer body publishes verbatim under the managed frontmatter: {pr_style_skill}"
    );
    let knowledge_skill =
        std::fs::read_to_string(root.join("skills/pr-comment-knowledge/SKILL.md"))
            .expect("the published knowledge skill");
    assert!(
        knowledge_skill.contains("## Rules")
            && knowledge_skill.contains("Treat an empty order total as zero"),
        "the merged knowledge publishes its rules: {knowledge_skill}"
    );
    let pr_style: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("discover/pr-style.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(pr_style["facts"]["sample"]["count"], json!(4));
    let knowledge: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("discover/pr-comment-knowledge.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(knowledge["requestedCount"], json!(100));
    assert_eq!(knowledge["processed"], json!([10, 11, 12]));
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("discover/manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["schemaVersion"], json!(1));
    assert_eq!(
        manifest["paths"]["significance"],
        json!(".omp/discover/significance.json")
    );
    assert_eq!(
        manifest["skills"].as_array().unwrap().len(),
        7,
        "seven baselines"
    );
    assert_eq!(
        manifest["paths"]["prStyle"],
        json!(".omp/discover/pr-style.json")
    );
    assert_eq!(
        manifest["paths"]["prKnowledge"],
        json!(".omp/discover/pr-comment-knowledge.json")
    );

    // The state the page reads names the published artifacts.
    app.command(&conn, Command::GetDiscover).await;
    let state_frame = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(state_frame["type"], json!("discoverState"));
    let payload = state_of(&state_frame);
    assert_eq!(payload["runningAll"], json!(false));
    assert_eq!(payload["allFailed"], Value::Null);
    assert!(payload["sheet"].is_object(), "the sheet is published");
    assert_eq!(payload["glossaries"].as_array().unwrap().len(), 1);
    assert_eq!(payload["glossaries"][0]["boundedContext"], json!("orders"));
    assert_eq!(payload["skills"].as_array().unwrap().len(), 7);
    assert_eq!(payload["prStyle"]["facts"]["sample"]["count"], json!(4));
    assert_eq!(
        payload["prKnowledge"]["reviewedRange"],
        json!({"from": 10, "to": 12})
    );
    assert_eq!(
        payload["glossarySignificance"]["orders"]["order-total"]["score"],
        json!(90)
    );
    for agent in payload["agents"].as_array().expect("the agent cards") {
        assert_eq!(agent["state"], json!("succeeded"), "{agent:?}");
        assert!(
            agent["endedAt"]
                .as_str()
                .is_some_and(|at| at.ends_with('Z')),
            "the success names when it finished: {agent:?}"
        );
    }

    // A reconnect replays the published state without starting a run.
    let (second, mut replay) = connect(&app);
    app.register(second.clone()).await;
    app.open(&second).await;
    let replayed = frames_until(
        &mut replay,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverState"),
        Duration::from_secs(10),
    )
    .await;
    let replay_state = state_of(replayed.last().expect("a discover state"));
    assert!(replay_state["sheet"].is_object());
    assert_eq!(replay_state["skills"].as_array().unwrap().len(), 7);
    let tail = drain(&mut replay).await;
    assert!(
        by_type(&tail, "discoverStarted").is_empty(),
        "a replay never starts a run"
    );
    assert_eq!(
        by_type(&tail, "discoverPromptState").len(),
        8,
        "every card's prompt follows"
    );
}

fn retained_project(scratch_root: &Path, owner: &str, repo: &str, url: &str) {
    let directory = scratch_root.join(format!("{owner}~{repo}").to_lowercase());
    write(
        &directory.join("project.json"),
        &format!(
            "{{\n  \"url\": \"{url}\",\n  \"owner\": \"{owner}\",\n  \"repo\": \"{repo}\",\n  \"completedAt\": \"2026-05-01T00:00:00.000Z\"\n}}\n"
        ),
    );
    std::fs::create_dir_all(directory.join(".omp/discover")).expect("a retained tree");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remote_targets_clone_switch_and_refuse() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("remote");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    retained_project(
        &scratch_root,
        "acme",
        "retained",
        "https://github.com/acme/retained",
    );
    // The host's prompt is the readable fallback a retained target lacks.
    write(
        &repo.join(".devboard/prompts/discover-sheet.md"),
        "# The host's copy\n",
    );
    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&clones);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    let switched = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(switched["type"], json!("discoverState"));
    let payload = state_of(&switched);
    assert_eq!(payload["target"]["kind"], json!("remote"));
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/retained")
    );
    assert_eq!(payload["target"]["owner"], json!("acme"));
    assert_eq!(payload["repository"], json!("acme/retained"));
    assert_eq!(payload["retained"].as_array().unwrap().len(), 1);
    // A retained project keeps only the published artifacts, so its card falls
    // back to the host's readable prompt instead of reporting a missing file.
    let sheet = payload["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == json!("sheet"))
        .expect("the sheet card");
    assert_eq!(sheet["prompt"]["error"], Value::Null);
    assert_eq!(
        sheet["prompt"]["text"],
        json!(
            std::fs::read_to_string(repo.join(".devboard/prompts/discover-sheet.md"))
                .expect("the host prompt")
        )
    );

    // Saving a repository URL clones it once and starts no discovery. The
    // repository becomes the active scope, with no published results yet.
    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    let saved = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(120),
    )
    .await;
    assert!(
        by_type(&saved, "discoverError").is_empty(),
        "the save clones without a failure: {saved:?}"
    );
    assert!(
        by_type(&saved, "discoverStarted").is_empty()
            && by_type(&saved, "discoverStopped").is_empty(),
        "a save starts no Discover run: {saved:?}"
    );
    let requests = clones.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    let expected: Vec<String> = [
        "git",
        "clone",
        "--depth",
        "1",
        "--single-branch",
        "--no-tags",
        "--",
        "https://github.com/acme/fresh",
    ]
    .iter()
    .map(|part| part.to_string())
    .collect();
    assert_eq!(&request.argv[..expected.len()], expected.as_slice());
    assert_eq!(request.argv.len(), expected.len() + 1);
    assert!(request.argv[expected.len()].starts_with(".staging-run-"));
    assert_eq!(request.cwd, scratch_root);
    assert_eq!(
        request.env.get("GIT_TERMINAL_PROMPT").map(String::as_str),
        Some("0")
    );
    assert_eq!(request.timeout_ms, 300_000);
    assert!(
        scratch_root.join("acme~fresh/.checkout/.git").is_dir(),
        "the save keeps its clone as the target's checkout instead of discarding it"
    );

    app.command(&conn, Command::GetDiscover).await;
    let after = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&after);
    assert_eq!(payload["cloning"], Value::Null);
    assert_eq!(payload["active"], json!(false));
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/fresh")
    );
    assert_eq!(payload["repository"], json!("acme/fresh"));
    assert_eq!(payload["sheet"], Value::Null);
    assert_eq!(payload["manifest"], Value::Null);
    assert_eq!(payload["retained"].as_array().unwrap().len(), 2);
    assert!(scratch_root.join("acme~fresh/project.json").is_file());
    assert!(
        !scratch_root.join("acme~fresh/.omp/discover").exists(),
        "a newly saved target has no published results yet"
    );
    let persisted = app.shared.state_value();
    assert_eq!(
        persisted["discoverTarget"]["url"],
        json!("https://github.com/acme/fresh"),
        "the active target is persisted for the next dashboard"
    );

    app.command(&conn, Command::ClearDiscoverRemote).await;
    let cleared = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(cleared["type"], json!("discoverState"));
    assert_eq!(state_of(&cleared)["target"]["kind"], json!("host"));

    app.command(&conn, Command::ClearDiscoverRemote).await;
    let refusal = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(refusal["type"], json!("discoverError"));
    assert_eq!(
        refusal["message"],
        json!("No remote Discover target is active.")
    );

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/unknown".to_string(),
        },
    )
    .await;
    let refusal = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(
        refusal["message"],
        json!("No saved Discover target matches https://github.com/acme/unknown.")
    );

    app.command(
        &conn,
        Command::RemoveDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    let removed = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(removed["type"], json!("discoverState"));
    assert_eq!(state_of(&removed)["retained"].as_array().unwrap().len(), 1);
    assert!(!scratch_root.join("acme~retained").exists());

    app.command(
        &conn,
        Command::RemoveDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    let refusal = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(
        refusal["message"],
        json!("No saved Discover target matches https://github.com/acme/retained.")
    );
}

/// Startup hygiene clears transient staging and keeps the checkout a saved
/// target reuses, so a restart never makes the next run clone again.
#[test]
fn startup_keeps_a_saved_checkout_and_removes_transient_staging() {
    let scratch = Scratch::new("remote-cleanup");
    let root = scratch.path().join("discover-remote");
    let saved = root.join("acme~kept");
    write(
        &saved.join("project.json"),
        "{\n  \"url\": \"https://github.com/acme/kept\",\n  \"owner\": \"acme\",\n  \"repo\": \"kept\",\n  \"completedAt\": \"2026-05-01T00:00:00.000Z\"\n}\n",
    );
    std::fs::create_dir_all(saved.join(".checkout/.git")).expect("a saved checkout");
    std::fs::create_dir_all(root.join(".staging-run-abandoned/.git"))
        .expect("an abandoned staging clone");
    devboard::discover_mode::cleanup_remote_scratch(&root);
    assert!(
        saved.join(".checkout/.git").is_dir(),
        "the saved checkout survives startup"
    );
    assert!(
        saved.join("project.json").is_file(),
        "the saved target stays listed"
    );
    assert!(
        !root.join(".staging-run-abandoned").exists(),
        "transient staging leaves on startup"
    );
}

/// Saving refuses a bad URL before any clone, and a failed clone leaves the
/// active scope and the saved-target list exactly as they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_target_save_refuses_bad_urls_and_keeps_the_scope_on_clone_failure() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("save-refusals");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    retained_project(
        &scratch_root,
        "acme",
        "kept",
        "https://github.com/acme/kept",
    );
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );

    let attempts = Arc::new(Mutex::new(0usize));
    let counted = Arc::clone(&attempts);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |_request| -> devboard::discover_mode::CloneFuture {
            *counted.lock().unwrap() += 1;
            Box::pin(async move {
                devboard::discover_mode::CloneResult {
                    code: 1,
                    stderr: "fatal: repository not found".to_string(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/kept".to_string(),
        },
    )
    .await;
    let switched = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(
        state_of(&switched)["target"]["url"],
        json!("https://github.com/acme/kept")
    );

    let overlong = format!("https://github.com/acme/{}", "a".repeat(2100));
    let refused = [
        ("".to_string(), "the URL is empty"),
        (
            "http://github.com/acme/repo".to_string(),
            "the URL must start with https://",
        ),
        (
            "https://gitlab.com/acme/repo".to_string(),
            "the URL must name github.com",
        ),
        (
            "https://github.com/acme/repo?tab=readme".to_string(),
            "must not carry a query or fragment",
        ),
        (
            "https://github.com/acme/repo#readme".to_string(),
            "must not carry a query or fragment",
        ),
        (
            "https://github.com/acme/repo/extra".to_string(),
            "exactly one owner and one repository",
        ),
        (overlong, "longer than 2048 bytes"),
    ];
    for (url, reason) in refused {
        app.command(&conn, Command::SaveDiscoverRemote { url: url.clone() })
            .await;
        let refusal = next_frame(&mut inbox, Duration::from_secs(10)).await;
        assert_eq!(refusal["type"], json!("discoverError"), "{refusal:?}");
        assert!(
            refusal["message"].as_str().unwrap_or("").contains(reason),
            "{url} names {reason}: {refusal:?}"
        );
    }
    assert_eq!(*attempts.lock().unwrap(), 0, "a refused URL never clones");

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/broken".to_string(),
        },
    )
    .await;
    let failed = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverError")
                && frame["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("The repository clone failed")
        },
        Duration::from_secs(30),
    )
    .await;
    let errors = by_type(&failed, "discoverError");
    assert_eq!(errors.len(), 1, "{failed:?}");
    let message = errors[0]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("The repository clone failed"),
        "{errors:?}"
    );
    assert!(
        message.contains("fatal: repository not found"),
        "the operator sees git's own reason: {errors:?}"
    );
    assert!(
        message.contains("git exited with status 1"),
        "the git exit status stays beside the reason: {errors:?}"
    );
    assert_eq!(*attempts.lock().unwrap(), 1);

    app.command(&conn, Command::GetDiscover).await;
    let after = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&after);
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/kept"),
        "a failed save leaves the previous scope active"
    );
    assert_eq!(payload["cloning"], Value::Null);
    assert_eq!(payload["retained"].as_array().unwrap().len(), 1);
    assert!(
        !scratch_root.join("acme~broken").exists(),
        "a failed clone adds no saved target"
    );
    devboard::discover_mode::set_clone_runner(None);
}

/// The token the stub `gh` hands the harness, and the value a clean clone
/// never repeats anywhere it could be read back.
const CLONE_TOKEN: &str = "ghs_discover2220token";
/// The header the credentialed attempt presents, as git receives it.
const CLONE_HEADER: &str = "AUTHORIZATION: basic eC1hY2Nlc3MtdG9rZW46Z2hzX2Rpc2NvdmVyMjIyMHRva2Vu";

/// A stub `gh` that answers the status, token, and permission probes the
/// harness's own GitHub resolution makes. `token: None` is a machine with no
/// authenticated account. It records every invocation, so a test can prove a
/// path resolved no credential at all.
fn write_gh_stub(directory: &Path, token: Option<&str>, calls: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    std::fs::create_dir_all(directory).expect("the stub gh directory");
    let status = if token.is_some() {
        r#"{"hosts":{"github.com":[{"login":"octo","active":true,"state":"success","error":""}]}}"#
    } else {
        r#"{"hosts":{}}"#
    };
    let reply = match token {
        Some(token) => format!("printf '%s\\n' '{token}'\nexit 0"),
        None => "exit 1".to_string(),
    };
    let api = r#"{"admin":false,"maintain":false,"push":true,"triage":false,"pull":true}"#;
    let script = r#"#!/bin/sh
printf '%s\n' "$*" >> '{calls}'
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  printf '%s\n' '{status}'
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "token" ]; then
  {reply}
fi
if [ "$1" = "api" ]; then
  printf '%s\n' '{api}'
  exit 0
fi
printf 'unexpected gh invocation: %s\n' "$*" >&2
exit 1
"#
    .replace("{calls}", &calls.display().to_string())
    .replace("{status}", status)
    .replace("{reply}", &reply)
    .replace("{api}", api);
    let path = directory.join("gh");
    std::fs::write(&path, script).expect("the stub gh script");
    let mut permissions = std::fs::metadata(&path)
        .expect("the stub gh metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("an executable stub");
    path
}

/// The clone's credential context over the stub `gh` alone: no environment
/// token is left for the resolution to prefer.
fn gh_credential_context(directory: &Path) -> devboard::discover_mode::CloneCredentialContext {
    let mut environment: HashMap<String, String> = std::env::vars().collect();
    let _ = environment.remove("GH_TOKEN");
    let _ = environment.remove("GITHUB_TOKEN");
    environment.insert(
        "PATH".to_string(),
        format!(
            "{}:{}",
            directory.display(),
            std::env::var("PATH").unwrap_or_default()
        ),
    );
    devboard::discover_mode::CloneCredentialContext {
        exec: devboard::forge::default_exec(),
        environment,
    }
}

fn recorded_requests() -> Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> {
    Arc::new(Mutex::new(Vec::new()))
}

fn presents_credential(request: &devboard::discover_mode::CloneRequest) -> bool {
    request.env.contains_key("GIT_CONFIG_COUNT")
}

/// The checkout a private clone produces once its credential is presented, with
/// the origin a real clone writes: the bare repository URL from argv.
fn credentialed_checkout(request: &devboard::discover_mode::CloneRequest) {
    let checkout = request
        .cwd
        .join(request.argv.last().cloned().unwrap_or_default());
    clone_checkout(&checkout);
    let url = request.argv[request.argv.len() - 2].clone();
    git(&checkout, &["remote", "add", "origin", &url]);
}

/// A clone runner for a private target: the anonymous attempt is refused for
/// want of a credential and the credentialed one produces the checkout.
fn private_clone_runner(
    clones: &Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>>,
) -> devboard::discover_mode::CloneRunner {
    let recorded = Arc::clone(clones);
    Arc::new(move |request| -> devboard::discover_mode::CloneFuture {
        recorded.lock().unwrap().push(request.clone());
        let credentialed = presents_credential(&request);
        Box::pin(async move {
            if !credentialed {
                return devboard::discover_mode::CloneResult {
                        code: 128,
                        stderr: "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
                            .to_string(),
                        timed_out: false,
                    };
            }
            credentialed_checkout(&request);
            devboard::discover_mode::CloneResult {
                code: 0,
                stderr: String::new(),
                timed_out: false,
            }
        })
    })
}

/// A private save clones anonymously first, then once with the identity the
/// harness's GitHub resolution selects; the token reaches neither argv nor any
/// file, and the saved target is active.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_save_clones_with_the_resolved_gh_identity() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("clone-credential-save");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let calls = scratch.path().join("gh-calls.log");
    let gh_dir = scratch.path().join("gh-bin");
    write_gh_stub(&gh_dir, Some(CLONE_TOKEN), &calls);
    devboard::discover_mode::set_clone_credential_context(Some(gh_credential_context(&gh_dir)));
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let clones = recorded_requests();
    devboard::discover_mode::set_clone_runner(Some(private_clone_runner(&clones)));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/private".to_string(),
        },
    )
    .await;
    let saved = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/private")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    assert!(by_type(&saved, "discoverError").is_empty(), "{saved:?}");

    let requests = clones.lock().unwrap().clone();
    assert_eq!(
        requests.len(),
        2,
        "one anonymous attempt, then one credential"
    );
    let anonymous = &requests[0];
    let credentialed = &requests[1];
    assert!(!presents_credential(anonymous), "{anonymous:?}");
    assert!(presents_credential(credentialed), "{credentialed:?}");
    assert_eq!(anonymous.argv, credentialed.argv);
    let url = "https://github.com/acme/private";
    assert!(
        credentialed.argv.iter().any(|part| part == url),
        "argv names the repository URL alone: {credentialed:?}"
    );
    for part in &credentialed.argv {
        assert!(!part.contains(CLONE_TOKEN), "no argv carries the token");
        assert!(
            !part.contains("AUTHORIZATION"),
            "no argv carries the header"
        );
    }
    assert_eq!(
        credentialed.env.get("GIT_CONFIG_KEY_0").map(String::as_str),
        Some("http.https://github.com/.extraheader")
    );
    assert_eq!(
        credentialed
            .env
            .get("GIT_CONFIG_VALUE_0")
            .map(String::as_str),
        Some(CLONE_HEADER)
    );
    assert_eq!(
        credentialed.env.get("GIT_CONFIG_KEY_1").map(String::as_str),
        Some("credential.helper")
    );
    assert_eq!(
        credentialed
            .env
            .get("GIT_CONFIG_VALUE_1")
            .map(String::as_str),
        Some("")
    );
    let gh_calls = std::fs::read_to_string(&calls).expect("the stub gh was asked");
    assert!(gh_calls.contains("auth status"), "{gh_calls}");
    assert!(gh_calls.contains("auth token"), "{gh_calls}");

    let record = std::fs::read_to_string(state.join("discover-remote/acme~private/project.json"))
        .expect("the saved target record");
    assert!(record.contains(url), "{record}");
    let frames = format!("{saved:?}");
    for artifact in [&record, &frames] {
        assert!(!artifact.contains(CLONE_TOKEN), "no token in {artifact}");
        assert!(
            !artifact.contains("AUTHORIZATION"),
            "no header in {artifact}"
        );
    }
    let journal = std::fs::read_to_string(devboard::journal::journal_file(&state, &repo))
        .expect("the journal");
    assert!(!journal.contains(CLONE_TOKEN), "no token in the journal");
    assert!(
        !journal.contains("AUTHORIZATION"),
        "no header in the journal"
    );

    app.command(&conn, Command::GetDiscover).await;
    let after = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&after);
    assert_eq!(payload["target"]["url"], json!(url));
    assert_eq!(payload["target"]["kind"], json!("remote"));
    assert_eq!(payload["retained"].as_array().unwrap().len(), 1);
    devboard::discover_mode::set_clone_credential_context(None);
    devboard::discover_mode::set_clone_runner(None);
}

/// A run on the saved private target reuses the checkout the save's
/// credentialed clone produced and never clones again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_run_reuses_the_saved_checkout() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("clone-credential-run");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let calls = scratch.path().join("gh-calls.log");
    let gh_dir = scratch.path().join("gh-bin");
    write_gh_stub(&gh_dir, Some(CLONE_TOKEN), &calls);
    devboard::discover_mode::set_clone_credential_context(Some(gh_credential_context(&gh_dir)));
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let clones = recorded_requests();
    devboard::discover_mode::set_clone_runner(Some(private_clone_runner(&clones)));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/private".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/private")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("discover-pr-style")),
            count: None,
        },
    )
    .await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(120),
    )
    .await;
    assert!(by_type(&frames, "discoverError").is_empty(), "{frames:?}");
    assert_eq!(
        by_type(&frames, "discoverStopped")[0]["completed"],
        json!(true)
    );
    assert_eq!(by_type(&frames, "discoverStarted").len(), 1);

    let requests = clones.lock().unwrap().clone();
    assert_eq!(
        requests.len(),
        2,
        "the save tries anonymously then with the credential; the run reuses the checkout"
    );
    let order: Vec<bool> = requests.iter().map(presents_credential).collect();
    assert_eq!(order, vec![false, true], "{order:?}");
    assert_eq!(requests[0].argv, requests[1].argv);
    assert_eq!(
        requests[1]
            .env
            .get("GIT_CONFIG_VALUE_0")
            .map(String::as_str),
        Some(CLONE_HEADER)
    );

    let target = state.join("discover-remote/acme~private");
    assert!(
        target.join(".omp/discover/pr-style.json").is_file(),
        "the run reached its publication"
    );
    assert!(
        target.join(".checkout/.git").is_dir(),
        "the saved checkout stays for the next run"
    );
    app.command(&conn, Command::GetDiscover).await;
    let read = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&read);
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/private")
    );
    assert!(payload["prStyle"].is_object(), "{payload:?}");
    devboard::discover_mode::set_clone_credential_context(None);
    devboard::discover_mode::set_clone_runner(None);
}

/// A public target and a refused URL resolve nothing: the successful anonymous
/// clone is the whole attempt, and `gh` is never run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_public_save_stays_anonymous_and_a_refused_url_resolves_nothing() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("clone-anonymous");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let calls = scratch.path().join("gh-calls.log");
    let gh_dir = scratch.path().join("gh-bin");
    write_gh_stub(&gh_dir, Some(CLONE_TOKEN), &calls);
    devboard::discover_mode::set_clone_credential_context(Some(gh_credential_context(&gh_dir)));
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let clones = recorded_requests();
    let recorded = Arc::clone(&clones);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            Box::pin(async move {
                credentialed_checkout(&request);
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://gitlab.com/acme/repo".to_string(),
        },
    )
    .await;
    let refused = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(refused["type"], json!("discoverError"));
    assert_eq!(
        clones.lock().unwrap().len(),
        0,
        "a refused URL never clones"
    );
    assert!(
        !calls.exists(),
        "a refused URL resolves no credential: {:?}",
        std::fs::read_to_string(&calls).ok()
    );

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/public".to_string(),
        },
    )
    .await;
    let saved = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/public")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    assert!(by_type(&saved, "discoverError").is_empty(), "{saved:?}");
    let requests = clones.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "the public clone succeeds anonymously");
    assert!(!presents_credential(&requests[0]), "{:?}", requests[0]);
    assert!(
        !calls.exists(),
        "an anonymous success resolves no credential: {:?}",
        std::fs::read_to_string(&calls).ok()
    );
    devboard::discover_mode::set_clone_credential_context(None);
    devboard::discover_mode::set_clone_runner(None);
}

/// With no account the resolution can use, a public target still clones and a
/// private one fails once, with the existing concrete line, leaving the scope
/// and the saved list untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_clone_without_an_identity_fails_once_and_keeps_the_scope() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("clone-no-identity");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let calls = scratch.path().join("gh-calls.log");
    let gh_dir = scratch.path().join("gh-bin");
    write_gh_stub(&gh_dir, None, &calls);
    devboard::discover_mode::set_clone_credential_context(Some(gh_credential_context(&gh_dir)));
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&attempts);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            let public = request.argv.iter().any(|part| part.ends_with("/public"));
            Box::pin(async move {
                if public {
                    credentialed_checkout(&request);
                    return devboard::discover_mode::CloneResult {
                        code: 0,
                        stderr: String::new(),
                        timed_out: false,
                    };
                }
                devboard::discover_mode::CloneResult {
                    code: 128,
                    stderr: "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
                        .to_string(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/public".to_string(),
        },
    )
    .await;
    let saved = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/public")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    assert!(by_type(&saved, "discoverError").is_empty(), "{saved:?}");

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/private".to_string(),
        },
    )
    .await;
    let failed = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverError")
                && frame["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("The repository clone failed")
        },
        Duration::from_secs(30),
    )
    .await;
    let errors = by_type(&failed, "discoverError");
    assert_eq!(errors.len(), 1, "{failed:?}");
    let message = errors[0]["message"].as_str().unwrap_or("");
    assert!(message.contains("could not read Username"), "{errors:?}");
    assert!(message.contains("git exited with status 128"), "{errors:?}");
    assert_eq!(
        attempts.lock().unwrap().len(),
        2,
        "the public target clones once and the private one fails once"
    );

    app.command(&conn, Command::GetDiscover).await;
    let after = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&after);
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/public"),
        "a failed save leaves the previous scope active"
    );
    assert_eq!(payload["retained"].as_array().unwrap().len(), 1);
    devboard::discover_mode::set_clone_credential_context(None);
    devboard::discover_mode::set_clone_runner(None);
}

/// The credentialed attempt is the last one: a private clone that fails with a
/// credential reports that failure once and never retries.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_credentialed_clone_is_not_retried() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("clone-credential-failed");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let calls = scratch.path().join("gh-calls.log");
    let gh_dir = scratch.path().join("gh-bin");
    write_gh_stub(&gh_dir, Some(CLONE_TOKEN), &calls);
    devboard::discover_mode::set_clone_credential_context(Some(gh_credential_context(&gh_dir)));
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&attempts);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            Box::pin(async move {
                devboard::discover_mode::CloneResult {
                    code: 128,
                    stderr: "fatal: Authentication failed for 'https://github.com/acme/private/'"
                        .to_string(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/private".to_string(),
        },
    )
    .await;
    let failed = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverError")
                && frame["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("The repository clone failed")
        },
        Duration::from_secs(30),
    )
    .await;
    let errors = by_type(&failed, "discoverError");
    assert_eq!(errors.len(), 1, "{failed:?}");
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap_or("")
            .contains("git exited with status 128"),
        "{errors:?}"
    );
    let requests = attempts.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "exactly one credentialed attempt");
    assert!(!presents_credential(&requests[0]));
    assert!(presents_credential(&requests[1]));
    for request in &requests {
        assert!(!request.argv.iter().any(|part| part.contains(CLONE_TOKEN)));
    }
    devboard::discover_mode::set_clone_credential_context(None);
    devboard::discover_mode::set_clone_runner(None);
}

/// The HTTP answer for a save closes once its first state frame is quiet, not
/// when the clone it started ends. A clone that fails after that window must
/// leave its reason in the workspace state, so the next read shows it instead
/// of the page silently returning to the previous scope.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_clone_failure_reaches_the_next_workspace_read() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("late-clone-failure");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );

    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Notify::new());
    let recorded = Arc::clone(&clones);
    let parked = Arc::clone(&release);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            let parked = Arc::clone(&parked);
            Box::pin(async move {
                parked.notified().await;
                devboard::discover_mode::CloneResult {
                    code: 128,
                    stderr: "remote: Repository not found.\nfatal: Authentication failed for 'https://github.com/acme/private/'"
                        .to_string(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    let url = "https://github.com/acme/private".to_string();
    let answered = app
        .dispatch_captured(Command::SaveDiscoverRemote { url })
        .await;
    assert!(
        by_type(&answered, "discoverError").is_empty(),
        "the answer window closes before the clone does: {answered:?}"
    );
    wait_for_clones(&clones, 1).await;
    release.notify_one();
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;

    let read = app.dispatch_captured(Command::GetDiscover).await;
    let errors = by_type(&read, "discoverError");
    assert_eq!(
        errors.len(),
        1,
        "the next workspace read carries the failure once: {read:?}"
    );
    let message = errors[0]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("The repository clone failed"),
        "{errors:?}"
    );
    assert!(
        message.contains("fatal: Authentication failed"),
        "the operator sees git's own reason: {errors:?}"
    );
    let state_frame = read
        .iter()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("discoverState"))
        .expect("the read also answers the workspace state");
    assert_eq!(
        state_of(state_frame)["target"]["kind"],
        json!("host"),
        "a failed save leaves the previous scope active"
    );
    assert_eq!(state_of(state_frame)["cloning"], Value::Null);

    let after = app.dispatch_captured(Command::GetDiscover).await;
    assert!(
        by_type(&after, "discoverError").is_empty(),
        "the notice is delivered exactly once: {after:?}"
    );
    devboard::discover_mode::set_clone_runner(None);
}

/// A saved target keeps its published results when it is entered or re-saved,
/// while the served checkout's own results and cards stay untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_target_keeps_its_results_on_entry_and_resave() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("saved-entry");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        |request| -> devboard::discover_mode::CloneFuture {
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    // The served checkout publishes its own sheet first.
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("sheet")),
            count: None,
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(120),
    )
    .await;
    let host_manifest = repo.join(".omp/discover/manifest.json");
    assert!(host_manifest.is_file(), "the host publishes its sheet");
    let host_skill = repo.join(".omp/skills/host-only/SKILL.md");
    write(&host_skill, "# Host-only skill\n");

    app.command(&conn, Command::GetDiscover).await;
    let host = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let host_payload = state_of(&host);
    let host_sheet = host_payload["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == json!("sheet"))
        .expect("the host's sheet card");
    assert_eq!(host_sheet["state"], json!("succeeded"));
    assert!(host_payload["sheet"].is_object());

    let scratch_root = state.join("discover-remote");
    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    let target = scratch_root.join("acme~fresh");

    // The target publishes its own sheet; that publication is what a later
    // entry into the target must still show.
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("sheet")),
            count: None,
        },
    )
    .await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(120),
    )
    .await;
    assert!(by_type(&frames, "discoverError").is_empty(), "{frames:?}");
    let target_manifest = target.join(".omp/discover/manifest.json");
    assert!(
        target_manifest.is_file(),
        "the target publishes its own sheet"
    );
    let target_record =
        std::fs::read_to_string(target.join("project.json")).expect("the saved target record");
    let target_completed = serde_json::from_str::<Value>(&target_record)
        .expect("the saved target record is JSON")["completedAt"]
        .clone();

    // Entering the served checkout and the target again keeps the target's
    // published results instead of starting the UI empty.
    app.command(&conn, Command::ClearDiscoverRemote).await;
    let cleared = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(state_of(&cleared)["target"]["kind"], json!("host"));

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    let entered = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&entered);
    assert!(
        target_manifest.is_file(),
        "entering keeps the target's Discover results"
    );
    assert!(
        target.join(".omp/discover/sheet.json").is_file(),
        "entering keeps the target's sheet"
    );
    assert!(payload["manifest"].is_object(), "{payload:?}");
    assert!(payload["sheet"].is_object(), "{payload:?}");
    assert_eq!(payload["interrupted"], json!(false));
    let target_sheet = payload["agents"]
        .as_array()
        .expect("the agent cards")
        .iter()
        .find(|agent| agent["id"] == json!("sheet"))
        .expect("the target's sheet card");
    assert_eq!(
        target_sheet["state"],
        json!("succeeded"),
        "the published sheet dates the target's card"
    );

    // Saving the same URL again refreshes the checkout and still keeps the
    // target's publication and its completion record.
    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    assert!(
        target_manifest.is_file(),
        "a re-save keeps the target's Discover results"
    );
    let resaved_record =
        std::fs::read_to_string(target.join("project.json")).expect("the re-saved target record");
    assert_eq!(
        serde_json::from_str::<Value>(&resaved_record).expect("the re-saved target record is JSON")
            ["completedAt"],
        target_completed,
        "a re-save keeps the target's completion date"
    );

    assert!(host_manifest.is_file(), "the host's publication survives");
    assert!(host_skill.is_file(), "the host's skills survive");

    app.command(&conn, Command::ClearDiscoverRemote).await;
    let cleared = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let host_again = state_of(&cleared);
    assert_eq!(host_again["target"]["kind"], json!("host"));
    let sheet = host_again["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == json!("sheet"))
        .expect("the host's sheet card");
    assert_eq!(
        sheet["state"],
        json!("succeeded"),
        "clearing returns the host's own cards"
    );
    assert!(host_again["sheet"].is_object());
    devboard::discover_mode::set_clone_runner(None);
}

/// A restart restores the saved target and its list even when the target has no
/// published results, so the operator can start every discovery by hand.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_restores_a_saved_target_without_published_results() {
    let scratch = Scratch::new("saved-restore");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    let directory = scratch_root.join("acme~saved");
    write(
        &directory.join("project.json"),
        "{\n  \"url\": \"https://github.com/acme/saved\",\n  \"owner\": \"acme\",\n  \"repo\": \"saved\",\n  \"completedAt\": \"2026-05-01T00:00:00.000Z\"\n}\n",
    );
    assert!(
        !directory.join(".omp/discover").exists(),
        "the saved target has no published results"
    );

    let mut value = devboard::state::default_state();
    value["discoverTarget"] = json!({
        "url": "https://github.com/acme/saved",
        "owner": "acme",
        "repo": "saved",
    });
    let path = devboard::state::state_file(&state, &repo);
    devboard::state::write_state_file(&path, &devboard::state::state_envelope(&value))
        .expect("the restored state file");

    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::GetDiscover).await;
    let frame = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&frame);
    assert_eq!(payload["target"]["kind"], json!("remote"));
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/saved")
    );
    assert_eq!(payload["repository"], json!("acme/saved"));
    assert_eq!(payload["retained"].as_array().unwrap().len(), 1);
    assert_eq!(payload["sheet"], Value::Null);
    assert_eq!(payload["manifest"], Value::Null);
    for agent in payload["agents"].as_array().expect("the agent cards") {
        assert_eq!(agent["state"], json!("idle"), "{agent:?}");
    }
}

/// Every agent's last result and time survive a dashboard restart, and a run
/// that was live when the process ended is restored as a failure instead of a
/// run no peer owns.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_restores_each_agents_last_run() {
    let scratch = Scratch::new("last-run-restore");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let command = format!("{} --discover", stub_agent());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command.clone()),
        Journal::open(&state, &repo, 0),
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("sheet")),
            count: None,
        },
    )
    .await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(120),
    )
    .await;
    assert!(by_type(&frames, "discoverError").is_empty(), "{frames:?}");

    let path = devboard::state::state_file(&state, &repo);
    let mut saved: Value = serde_json::from_str(
        &std::fs::read_to_string(&path).expect("the dashboard state was written"),
    )
    .expect("the dashboard state is JSON");
    let sheet = saved["state"]["discoverStatuses"]["host"]["sheet"].clone();
    assert_eq!(sheet["state"], json!("succeeded"), "{saved:?}");
    let ended_at = sheet["endedAt"]
        .as_str()
        .expect("the sheet's finish time")
        .to_string();
    // A run that was live when the process died has no peer in the new
    // process, so it restores as a failure dated at its start.
    saved["state"]["discoverStatuses"]["host"]["discover-pr-style"] = json!({
        "state": "running",
        "startedAt": "2026-01-01T00:00:00.000Z",
        "endedAt": null,
        "error": null,
    });
    devboard::state::write_state_file(&path, &devboard::state::state_envelope(&saved["state"]))
        .expect("the state carries the interrupted status");

    let restarted = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    let (conn, mut inbox) = connect(&restarted);
    restarted.register(conn.clone()).await;
    restarted.open(&conn).await;
    let _ = drain(&mut inbox).await;
    restarted.command(&conn, Command::GetDiscover).await;
    let frame = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&frame);
    let agent = |id: &str| {
        payload["agents"]
            .as_array()
            .expect("the agent cards")
            .iter()
            .find(|agent| agent["id"] == json!(id))
            .cloned()
            .expect("the agent card")
    };
    let sheet = agent("sheet");
    assert_eq!(sheet["state"], json!("succeeded"), "{sheet:?}");
    assert_eq!(sheet["endedAt"], json!(ended_at), "{sheet:?}");
    let pr_style = agent("discover-pr-style");
    assert_eq!(pr_style["state"], json!("failed"), "{pr_style:?}");
    assert_eq!(
        pr_style["error"],
        json!("The dashboard restarted during this run."),
        "{pr_style:?}"
    );
}

/// Published artifacts date a success even when no run record exists, so a
/// project discovered before the record existed never reads as never run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn published_artifacts_date_a_success_without_a_run_record() {
    let scratch = Scratch::new("artifact-fallback");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    write(&repo.join(".omp/discover/sheet.json"), "{}\n");
    write(
        &repo.join(".omp/discover/skills/discover-testing-strategy/SKILL.md"),
        "# A published testing strategy\n",
    );
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::GetDiscover).await;
    let frame = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&frame);
    for id in ["sheet", "discover-testing-strategy"] {
        let agent = payload["agents"]
            .as_array()
            .expect("the agent cards")
            .iter()
            .find(|agent| agent["id"] == json!(id))
            .expect("the agent card");
        assert_eq!(agent["state"], json!("succeeded"), "{agent:?}");
        assert!(
            agent["endedAt"]
                .as_str()
                .is_some_and(|at| at.ends_with('Z')),
            "the artifact names when it was written: {agent:?}"
        );
    }
    let never = payload["agents"]
        .as_array()
        .expect("the agent cards")
        .iter()
        .find(|agent| agent["id"] == json!("discover-pr-style"))
        .expect("the PR Style card");
    assert_eq!(never["state"], json!("idle"), "{never:?}");
}

/// Saving, switching, and clearing are refused while a clone is live, and the
/// clone finishes into the scope it already claimed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_clone_refuses_every_scope_change() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("scope-clone-busy");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    for (owner, name) in [("acme", "kept"), ("acme", "other")] {
        retained_project(
            &scratch_root,
            owner,
            name,
            &format!("https://github.com/{owner}/{name}"),
        );
    }
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Notify::new());
    parked_clone_runner(&clones, &release);

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/kept".to_string(),
        },
    )
    .await;
    let _ = next_frame(&mut inbox, Duration::from_secs(10)).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["cloning"]["url"] == json!("https://github.com/acme/fresh")
        },
        Duration::from_secs(30),
    )
    .await;

    for command in [
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/other".to_string(),
        },
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/other".to_string(),
        },
        Command::ClearDiscoverRemote,
    ] {
        app.command(&conn, command).await;
        let refusal = next_frame(&mut inbox, Duration::from_secs(10)).await;
        assert_eq!(refusal["type"], json!("discoverError"));
        assert_eq!(
            refusal["message"],
            json!("A repository clone is active. Wait for it to finish.")
        );
    }
    wait_for_clones(&clones, 1).await;
    assert_eq!(clones.lock().unwrap().len(), 1, "only one clone runs");

    release.notify_one();
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    app.command(&conn, Command::GetDiscover).await;
    let after = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&after);
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/fresh"),
        "the refused changes never cancelled the live save"
    );
    assert_eq!(payload["retained"].as_array().unwrap().len(), 3);
    devboard::discover_mode::set_clone_runner(None);
}

/// Saving, switching, and clearing are refused while a Discover run is live,
/// and the run keeps running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_run_refuses_every_scope_change() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("scope-run-busy");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let command = format!("{} --discover --discover-delay-ms=20000", stub_agent());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        |request| -> devboard::discover_mode::CloneFuture {
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("sheet")),
            count: None,
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStarted"),
        Duration::from_secs(60),
    )
    .await;

    for (command, reason) in [
        (
            Command::SaveDiscoverRemote {
                url: "https://github.com/acme/other".to_string(),
            },
            "A Discover run is active. Stop it before saving a project.",
        ),
        (
            Command::SwitchDiscoverRemote {
                url: "https://github.com/acme/fresh".to_string(),
            },
            "A Discover run is active. Stop it before switching projects.",
        ),
        (
            Command::ClearDiscoverRemote,
            "A Discover run is active. Stop it before clearing the remote target.",
        ),
    ] {
        app.command(&conn, command).await;
        // The start's state broadcast can be queued after its
        // `discoverStarted` frame, so the refusal is read by type instead of
        // as the next frame the inbox holds.
        let refused = frames_until(
            &mut inbox,
            |frame| {
                frame.get("type").and_then(Value::as_str) == Some("discoverError")
                    && frame["message"] == json!(reason)
            },
            Duration::from_secs(10),
        )
        .await;
        assert_eq!(by_type(&refused, "discoverError").len(), 1, "{refused:?}");
    }

    app.command(&conn, Command::GetDiscover).await;
    let live = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&live);
    assert_eq!(payload["active"], json!(true));
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/fresh")
    );
    assert_eq!(payload["activeAgent"], json!("sheet"));
    assert_eq!(
        payload["retained"].as_array().unwrap().len(),
        1,
        "a refused save adds no target"
    );

    app.command(&conn, Command::StopDiscover).await;
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(60),
    )
    .await;
    devboard::discover_mode::set_clone_runner(None);
}

/// One agent's start runs exactly that agent against the saved repository, and
/// the PR Style page reads the target's publication.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_agent_runs_against_the_saved_target() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("saved-one-agent");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let command = format!("{} --discover", stub_agent());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&clones);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("discover-pr-style")),
            count: None,
        },
    )
    .await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(120),
    )
    .await;
    assert!(by_type(&frames, "discoverError").is_empty(), "{frames:?}");
    let stopped = by_type(&frames, "discoverStopped");
    assert_eq!(stopped[0]["completed"], json!(true));
    let started = by_type(&frames, "discoverStarted");
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["agent"], json!("discover-pr-style"));
    assert!(
        frames
            .iter()
            .filter(|frame| frame["type"] == json!("discoverState"))
            .all(|frame| frame["state"]["cloning"].is_null()),
        "starting PR Style reuses the saved checkout and never clones: {frames:?}"
    );
    assert_eq!(
        clones.lock().unwrap().len(),
        1,
        "the save clones once and the run reuses that checkout"
    );

    let target = state.join("discover-remote/acme~fresh");
    assert!(
        target.join(".omp/discover/pr-style.json").is_file(),
        "the target holds the PR Style publication"
    );
    assert!(
        target.join(".checkout/.git").is_dir(),
        "the run's checkout stays under the saved target"
    );
    assert!(
        !repo.join(".omp/discover").exists(),
        "the served checkout gets no remote results"
    );

    app.command(&conn, Command::GetDiscover).await;
    let read = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&read);
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/fresh")
    );
    assert!(payload["prStyle"].is_object(), "{payload:?}");
    let agent = payload["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == json!("discover-pr-style"))
        .expect("the PR Style card");
    assert_eq!(agent["state"], json!("succeeded"));
    devboard::discover_mode::set_clone_runner(None);
}

/// Every string in `value` with its dotted path, so a test can prove where one
/// URL is named.
fn string_paths(value: &Value, path: &str, out: &mut Vec<(String, String)>) {
    match value {
        Value::String(text) => out.push((path.to_string(), text.clone())),
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                string_paths(item, &format!("{path}[{index}]"), out);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                let next = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                string_paths(item, &next, out);
            }
        }
        _ => {}
    }
}

/// The strip shows the selected target alone: a clone of another project names
/// itself in `cloning`, and the header's `repository` follows it, while
/// `target` keeps the retained selection the dropdown and rows compare against.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_in_flight_clone_keeps_the_selected_strip_target() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("in-flight");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    retained_project(
        &scratch_root,
        "acme",
        "retained",
        "https://github.com/acme/retained",
    );
    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    // The runner parks the clone until the test releases it, so the payload is
    // read while the clone is in flight.
    let release = Arc::new(tokio::sync::Notify::new());
    let parked = Arc::clone(&release);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            let parked = Arc::clone(&parked);
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                parked.notified().await;
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    let switched = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(
        state_of(&switched)["target"]["url"],
        json!("https://github.com/acme/retained")
    );

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["cloning"]["url"] == json!("https://github.com/acme/fresh")
        },
        Duration::from_secs(30),
    )
    .await;

    app.command(&conn, Command::GetDiscover).await;
    let read = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&read);
    assert_eq!(payload["target"]["kind"], json!("remote"));
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/retained")
    );
    assert_eq!(payload["target"]["checkout"], json!(false));
    let retained = payload["retained"].as_array().expect("the retained rows");
    assert_eq!(retained.len(), 1);
    assert_eq!(
        retained[0]["url"],
        json!("https://github.com/acme/retained")
    );
    assert_eq!(
        payload["cloning"]["url"],
        json!("https://github.com/acme/fresh")
    );
    assert_eq!(payload["running"], Value::Null);
    // The page header keeps naming the project being discovered.
    assert_eq!(payload["repository"], json!("acme/fresh"));

    // The parked URL appears only where the in-flight project is named.
    let mut strings = Vec::new();
    string_paths(payload, "", &mut strings);
    let mut parked_paths: Vec<String> = strings
        .into_iter()
        .filter(|(_, text)| text.contains("https://github.com/acme/fresh"))
        .map(|(path, _)| path)
        .collect();
    parked_paths.sort();
    assert_eq!(parked_paths, vec!["cloning.url".to_string()]);

    release.notify_one();
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(120),
    )
    .await;
}

/// Waits until the injected clone runner has been entered `expected` times.
async fn wait_for_clones(
    clones: &Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>>,
    expected: usize,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if clones.lock().unwrap().len() >= expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the clone runner is entered"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Every directory the scratch root holds besides the run-claim bookkeeping.
fn scratch_directories(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name != ".runs")
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Parks the clone until the test releases it, so two starts are dispatched
/// while the first one's clone is genuinely in flight.
fn parked_clone_runner(
    clones: &Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>>,
    release: &Arc<tokio::sync::Notify>,
) {
    let recorded = Arc::clone(clones);
    let parked = Arc::clone(release);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            let parked = Arc::clone(&parked);
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                parked.notified().await;
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));
}

/// The clone reservation is recorded under the same lock that refuses one, so
/// two `saveDiscoverRemote` frames dispatched back to back clone once and
/// refuse the second save instead of cloning twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn overlapping_remote_starts_clone_once_and_refuse_once() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("overlap-remote");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Notify::new());
    parked_clone_runner(&clones, &release);

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    let url = "https://github.com/acme/fresh".to_string();
    app.command(&conn, Command::SaveDiscoverRemote { url: url.clone() })
        .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["cloning"]["url"] == json!("https://github.com/acme/fresh")
        },
        Duration::from_secs(60),
    )
    .await;
    app.command(&conn, Command::SaveDiscoverRemote { url })
        .await;

    let frames = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverError")
                && frame["message"] == json!("A repository clone is active. Wait for it to finish.")
        },
        Duration::from_secs(60),
    )
    .await;
    eprintln!("OVERLAP saw refusal");
    assert_eq!(
        by_type(&frames, "discoverError").len(),
        1,
        "the second start is refused: {frames:?}"
    );
    wait_for_clones(&clones, 1).await;
    assert_eq!(
        clones.lock().unwrap().len(),
        1,
        "one requested discovery clones once"
    );

    release.notify_one();
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(120),
    )
    .await;
    assert_eq!(
        scratch_directories(&scratch_root),
        vec!["acme~fresh".to_string()],
        "the saved target is kept and its clone staging is released"
    );
    devboard::discover_mode::set_clone_runner(None);
}

/// The run slot is claimed under the same lock that refuses one, so two
/// `discoverProject` frames dispatched back to back clone once and refuse the
/// second start instead of interleaving two Run all sequences.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn overlapping_run_all_starts_clone_once_and_refuse_once() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("overlap-run-all");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");
    retained_project(
        &scratch_root,
        "acme",
        "retained",
        "https://github.com/acme/retained",
    );
    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Notify::new());
    parked_clone_runner(&clones, &release);

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    let switched = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(state_of(&switched)["target"]["kind"], json!("remote"));

    app.command(&conn, Command::DiscoverProject).await;
    app.command(&conn, Command::DiscoverProject).await;

    let frames = frames_until(
        &mut inbox,
        |frame| {
            // The winner holds the run claim, and its clone claim once the
            // checkout is cloning; either refusal is the one start slot.
            frame.get("type").and_then(Value::as_str) == Some("discoverError")
                && matches!(
                    frame["message"].as_str(),
                    Some("A repository clone is active. Wait for it to finish.")
                        | Some("A Discover run is already active.")
                )
        },
        Duration::from_secs(60),
    )
    .await;
    assert_eq!(
        by_type(&frames, "discoverError").len(),
        1,
        "the second start is refused: {frames:?}"
    );
    wait_for_clones(&clones, 1).await;
    assert_eq!(
        clones.lock().unwrap().len(),
        1,
        "one requested discovery clones once"
    );

    release.notify_one();
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(120),
    )
    .await;
    assert_eq!(
        scratch_directories(&scratch_root),
        vec!["acme~retained".to_string()],
        "no checkout is left behind"
    );
    devboard::discover_mode::set_clone_runner(None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discover_refusals_report_the_exact_messages() {
    let scratch = Scratch::new("refusals");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = App::new(
        config(&repo, &state, "bun stub.ts".to_string()),
        Journal::open(&state, &repo, 0),
    );
    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::StopDiscover).await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({"type": "discoverError", "message": "No Discover run is active."})
    );

    app.command(
        &conn,
        Command::AnswerDiscover {
            id: Some(json!(1)),
            value: Some(json!("yes")),
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({"type": "discoverError", "message": "No Discover run is active."})
    );

    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("scout")),
            count: None,
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({"type": "discoverError", "message": "Unknown Discover agent: scout."})
    );

    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: None,
            count: None,
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({"type": "discoverError", "message": "A Discover start needs an agent id."})
    );

    for (count, expected) in [
        (
            json!(""),
            "The PR Comment Knowledge count is blank. Use 0 for all pull requests or a positive integer.",
        ),
        (
            json!(-1),
            "PR Comment Knowledge count must be 0 (all pull requests) or a positive integer; got -1.",
        ),
        (
            json!(1.5),
            "PR Comment Knowledge count must be 0 (all pull requests) or a positive integer; got 1.5.",
        ),
    ] {
        app.command(
            &conn,
            Command::DiscoverAgent {
                agent: Some(json!("discover-pr-knowledge")),
                count: Some(count),
            },
        )
        .await;
        assert_eq!(
            next_frame(&mut inbox, Duration::from_secs(10)).await,
            json!({"type": "discoverError", "message": expected})
        );
    }

    app.command(
        &conn,
        Command::ConfirmGlossaryTerm {
            context: None,
            id: Some(json!("order")),
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({
            "type": "discoverError",
            "message": "Confirming a term needs its bounded context and id."
        })
    );

    app.command(
        &conn,
        Command::ConfirmGlossaryTerm {
            context: Some(json!("orders")),
            id: Some(json!("order")),
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({"type": "discoverError", "message": "no Discover artifacts are published"})
    );

    app.command(
        &conn,
        Command::RejectGlossaryTerm {
            context: Some(json!("orders")),
            id: Some(json!("order")),
            reason: None,
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({
            "type": "discoverError",
            "message": "Rejecting a term needs its bounded context, id, and reason."
        })
    );

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut inbox, Duration::from_secs(10)).await,
        json!({
            "type": "discoverError",
            "message": "Saving a repository URL is available only when the dashboard serves a harness source checkout."
        })
    );

    app.command(&conn, Command::GetDiscover).await;
    let state_frame = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&state_frame);
    assert_eq!(payload["active"], json!(false));
    assert_eq!(payload["interrupted"], json!(false));
    assert_eq!(payload["remoteAvailable"], json!(false));
    assert_eq!(payload["target"]["kind"], json!("host"));
    assert_eq!(payload["sheet"], Value::Null);
    assert_eq!(payload["manifest"], Value::Null);
}

/// Run all pushes its state before any agent's run exists; the remote strip's
/// disabled reason reads `runningAll` and the clone-to-first-run `starting` flag
/// from that very frame, so both must ship while `active` is still false.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_all_pushes_the_remote_strip_flag_before_any_run_exists() {
    let scratch = Scratch::new("run-all-first-state");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let log = scratch.path().join("agent.log");
    let command = format!(
        "{} --discover --discover-delay-ms=20000 --log={}",
        stub_agent(),
        log.display()
    );
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::DiscoverProject).await;
    let first = next_frame(&mut inbox, Duration::from_secs(30)).await;
    assert_eq!(first["type"], json!("discoverState"));
    let payload = state_of(&first);
    assert_eq!(payload["active"], json!(false), "no agent's run exists yet");
    assert_eq!(payload["runId"], Value::Null);
    assert_eq!(payload["runningAll"], json!(true));
    assert_eq!(
        payload["starting"],
        json!(false),
        "the handoff phase ships as a boolean"
    );

    app.command(&conn, Command::StopDiscover).await;
    let stopped = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(60),
    )
    .await;
    assert_eq!(
        by_type(&stopped, "discoverStopped")[0]["completed"],
        json!(false)
    );
}

/// The state Run all pushes between two agents says `active: false` and
/// `runningAll: true`, and that is the state Stop is accepted in. A stop
/// pressed there ends the sequence: no later agent of it succeeds, no state
/// keeps reporting the sequence running, and the loop publishes no completion.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_between_run_all_agents_ends_the_sequence() {
    let scratch = Scratch::new("run-all-stop-transition");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let command = format!("{} --discover", stub_agent());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::DiscoverProject).await;
    // The first agent's transition: its slice is published, its run is gone,
    // and the sequence still reports itself running.
    let before_stop = frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["active"] == json!(false)
                && frame["state"]["runningAll"] == json!(true)
                && frame["state"]["agents"][0]["state"] == json!("succeeded")
        },
        Duration::from_secs(120),
    )
    .await;
    assert!(
        by_type(&before_stop, "discoverStarted")
            .iter()
            .any(|frame| frame["agent"] == json!("sheet")),
        "the first agent ran before the transition: {before_stop:?}"
    );

    app.command(&conn, Command::StopDiscover).await;
    let stop = next_frame(&mut inbox, Duration::from_secs(10)).await;
    assert_eq!(stop["type"], json!("discoverStopped"));
    assert_eq!(stop["completed"], json!(false), "the stop owns the answer");

    // Nothing the stopped sequence owns may publish after the stop: no later
    // agent of it succeeds, no state keeps `runningAll` set, and no completion
    // is broadcast.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut after_stop = Vec::new();
    loop {
        match tokio::time::timeout_at(deadline, inbox.recv()).await {
            Err(_) | Ok(None) => break,
            Ok(Some(text)) => {
                after_stop.push(serde_json::from_str::<Value>(&text).expect("a JSON frame"));
            }
        }
    }
    assert!(
        by_type(&after_stop, "discoverStopped")
            .iter()
            .all(|frame| frame["completed"] == json!(false)),
        "a stopped sequence publishes no completion: {after_stop:?}"
    );
    for frame in by_type(&after_stop, "discoverState") {
        assert_eq!(
            frame["state"]["runningAll"],
            json!(false),
            "the sequence reports itself ended: {frame:?}"
        );
    }

    app.command(&conn, Command::GetDiscover).await;
    let last = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&last);
    assert_eq!(payload["runningAll"], json!(false));
    assert_eq!(payload["active"], json!(false));
    let succeeded: Vec<&str> = payload["agents"]
        .as_array()
        .expect("the agent rows")
        .iter()
        .filter(|row| row["state"] == json!("succeeded"))
        .map(|row| row["id"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        succeeded,
        vec!["sheet"],
        "the stopped sequence started no further agent: {payload:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_state_section_round_trips_a_target() {
    let scratch = Scratch::new("section");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = App::new(
        config(&repo, &state, "bun stub.ts".to_string()),
        Journal::open(&state, &repo, 0),
    );
    let value = app.shared.state_value();
    assert_eq!(value["discover"], Value::Null);
    assert_eq!(value["discoverInterrupted"], json!(false));
    assert_eq!(value["discoverTarget"], Value::Null);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_run_retains_its_published_snapshot() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("retain");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let log = scratch.path().join("agent.log");
    let command = format!(
        "{} --discover --discover-requires-wrappers --log={}",
        stub_agent(),
        log.display()
    );
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let clones: Arc<Mutex<Vec<devboard::discover_mode::CloneRequest>>> =
        Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&clones);
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        move |request| -> devboard::discover_mode::CloneFuture {
            recorded.lock().unwrap().push(request.clone());
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(120),
    )
    .await;
    app.command(&conn, Command::DiscoverProject).await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(240),
    )
    .await;
    assert!(
        by_type(&frames, "discoverError").is_empty(),
        "the remote crawl publishes every slice: {frames:?}"
    );
    let stopped = by_type(&frames, "discoverStopped");
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["completed"], json!(true));
    assert_eq!(
        clones.lock().unwrap().len(),
        1,
        "the save cloned once and every agent of the sequence reused that checkout"
    );

    let remote_root = state.join("discover-remote");
    let retained = remote_root.join("acme~fresh");
    assert!(
        retained.join(".checkout/.git").is_dir(),
        "the saved checkout survives the whole sequence"
    );
    assert!(retained.join("project.json").is_file());
    assert!(retained.join(".omp/discover/manifest.json").is_file());
    assert!(retained.join(".omp/discover/sheet.json").is_file());
    assert!(retained.join(".omp/discover/pr-style.json").is_file());
    assert!(retained
        .join(".omp/discover/pr-comment-knowledge.json")
        .is_file());
    assert!(retained
        .join(".omp/skills/discover-glossary/SKILL.md")
        .is_file());
    assert!(
        !retained.join(".omp/commands").exists(),
        "the retained project keeps no checkout scaffolding"
    );
    // The stub refuses a turn whose checkout holds no wrapper or prompt, and logs
    // the pair it found, so this proves both were in the clone when the first
    // prompt of each agent arrived.
    let agent_log = std::fs::read_to_string(&log).expect("the stub log");
    for command in [
        "discover-sheet",
        "discover-glossary",
        "discover-testing-strategy",
        "discover-naming-conventions",
        "discover-coding-conventions",
        "discover-architecture-boundaries",
        "discover-pr-style",
        "discover-pr-knowledge",
    ] {
        assert!(
            agent_log.contains(&format!("harness {command} wrapper,prompt")),
            "the {command} turn found its wrapper and prompt in the checkout: {agent_log}"
        );
    }
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(retained.join("project.json")).unwrap())
            .unwrap();
    assert_eq!(record["url"], json!("https://github.com/acme/fresh"));
    assert_eq!(record["owner"], json!("acme"));
    assert_eq!(record["repo"], json!("fresh"));
    let transient: Vec<String> = std::fs::read_dir(&remote_root)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert!(
        transient.is_empty(),
        "no checkout staging survives: {transient:?}"
    );

    app.command(&conn, Command::GetDiscover).await;
    let state_frame = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&state_frame);
    assert_eq!(payload["target"]["kind"], json!("remote"));
    assert_eq!(
        payload["target"]["url"],
        json!("https://github.com/acme/fresh")
    );
    assert_eq!(payload["target"]["checkout"], json!(false));
    assert_eq!(payload["repository"], json!("acme/fresh"));
    assert!(
        payload["manifest"].is_object(),
        "the published manifest reads back: {}",
        payload["error"]
    );
    assert!(payload["sheet"].is_object());
    assert!(
        payload["prStyle"].is_object(),
        "the PR Style page reads the target's publication"
    );
    assert!(
        payload["prKnowledge"].is_object(),
        "the PR Comment Knowledge page reads the target's publication"
    );
    assert_eq!(payload["retained"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_run_shows_the_prompt_its_live_checkout_holds() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("prompt-source");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    // The host edit differs from the compiled copy the checkout receives.
    write(
        &repo.join(".devboard/prompts/discover-sheet.md"),
        "# The host's edit\n",
    );
    let log = scratch.path().join("agent.log");
    let command = format!(
        "{} --discover --discover-delay-ms=20000 --log={}",
        stub_agent(),
        log.display()
    );
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    devboard::discover_mode::set_clone_runner(Some(Arc::new(
        |request| -> devboard::discover_mode::CloneFuture {
            let cwd = request.cwd.clone();
            let name = request.argv.last().cloned().unwrap_or_default();
            Box::pin(async move {
                clone_checkout(&cwd.join(name));
                devboard::discover_mode::CloneResult {
                    code: 0,
                    stderr: String::new(),
                    timed_out: false,
                }
            })
        },
    )));

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::SaveDiscoverRemote {
            url: "https://github.com/acme/fresh".to_string(),
        },
    )
    .await;
    frames_until(
        &mut inbox,
        |frame| {
            frame.get("type").and_then(Value::as_str) == Some("discoverState")
                && frame["state"]["target"]["url"] == json!("https://github.com/acme/fresh")
                && frame["state"]["cloning"].is_null()
        },
        Duration::from_secs(60),
    )
    .await;
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("sheet")),
            count: None,
        },
    )
    .await;
    // The run's checkout is live before its first turn starts, and the stub's
    // delay holds it while the page reads the prompts its agent will read.
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStarted"),
        Duration::from_secs(60),
    )
    .await;
    app.command(&conn, Command::GetDiscover).await;
    let states = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverState"),
        Duration::from_secs(30),
    )
    .await;
    let payload = state_of(states.last().expect("a discover state"));
    let sheet = payload["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == json!("sheet"))
        .expect("the sheet card");
    let shipped = std::fs::read_to_string(devboard_root().join("prompts/discover-sheet.md"))
        .expect("the shipped prompt");
    assert_eq!(sheet["prompt"]["error"], Value::Null);
    assert_eq!(
        sheet["prompt"]["text"],
        json!(shipped),
        "the card shows the file the checkout's agent reads"
    );

    app.command(&conn, Command::StopDiscover).await;
    let stopped = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(60),
    )
    .await;
    assert_eq!(
        by_type(&stopped, "discoverStopped")[0]["completed"],
        json!(false)
    );
}

/// A cloned repository can commit a shipped path as a symlink, and the support
/// install must replace it instead of writing through it.
#[test]
fn install_discover_support_replaces_symlinks_in_the_cloned_checkout() {
    let scratch = Scratch::new("discover-symlink");
    let checkout = scratch.path().join("checkout");
    std::fs::create_dir_all(&checkout).expect("the checkout directory");
    let sentinel = scratch.path().join("sentinel.txt");
    write(&sentinel, "the operator's own file");
    let links = [
        ".omp/commands/discover-sheet.md",
        ".devboard/prompts/discover-sheet.md",
    ];
    for link in links {
        let destination = checkout.join(link);
        std::fs::create_dir_all(destination.parent().expect("a link parent"))
            .expect("the link parent directory");
        std::os::unix::fs::symlink(&sentinel, &destination).expect("the committed link");
    }

    let written = devboard::cli_install::install_discover_support(&checkout)
        .expect("the discover support files install");

    assert_eq!(
        std::fs::read_to_string(&sentinel).expect("the sentinel is still readable"),
        "the operator's own file",
        "the write never follows a committed link"
    );
    let shipped = [
        (
            ".omp/commands/discover-sheet.md",
            devboard_root().join("omp/commands/discover-sheet.md"),
        ),
        (
            ".devboard/prompts/discover-sheet.md",
            devboard_root().join("prompts/discover-sheet.md"),
        ),
    ];
    for (link, source) in shipped {
        assert!(
            written.iter().any(|path| path == link),
            "the install names {link}: {written:?}"
        );
        let destination = checkout.join(link);
        let meta = std::fs::symlink_metadata(&destination).expect("the installed file");
        assert!(
            meta.is_file() && !meta.file_type().is_symlink(),
            "{link} is a regular file"
        );
        assert_eq!(
            std::fs::read(&destination).expect("the installed bytes"),
            std::fs::read(&source).expect("the shipped bytes"),
            "{link} holds the shipped bytes"
        );
    }
}

fn write_state_file(state: &Path, repo: &Path, discover: Value) {
    let mut value = devboard::state::default_state();
    value["discover"] = discover.clone();
    value["discoverInterrupted"] = json!(true);
    let path = devboard::state::state_file(state, repo);
    devboard::state::write_state_file(&path, &devboard::state::state_envelope(&value))
        .expect("the restored state file");
}

fn failing_clone_runner() -> Arc<
    dyn Fn(devboard::discover_mode::CloneRequest) -> devboard::discover_mode::CloneFuture
        + Send
        + Sync,
> {
    Arc::new(|_request| -> devboard::discover_mode::CloneFuture {
        Box::pin(async move {
            devboard::discover_mode::CloneResult {
                code: 1,
                stderr: "fatal: repository not found".to_string(),
                timed_out: false,
            }
        })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resumed_clone_failure_reports_and_removes_the_interrupted_staging() {
    let _clone_guard = CLONE_LOCK.lock().await;
    let scratch = Scratch::new("resume-clone");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let interrupted = repo.join(".omp/discover/staging/run-interrupted");
    write(&interrupted.join("sheet.json"), "{\"values\":{}}\n");
    write_state_file(
        &state,
        &repo,
        json!({
            "runId": "run-interrupted",
            "stagingDir": interrupted.to_string_lossy(),
            "startedAt": "2026-01-01T00:00:00.000Z",
            "agent": "discover-testing-strategy",
            "activity": [],
            "question": null,
            "remote": {"url": "https://github.com/acme/fresh", "owner": "acme", "repo": "fresh"},
        }),
    );
    devboard::discover_mode::set_clone_runner(Some(failing_clone_runner()));

    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    assert!(
        !interrupted.exists(),
        "restore removes the interrupted run's staging"
    );
    assert!(
        !repo.join(".omp/discover/staging").exists(),
        "an empty staging root goes too"
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverError"),
        Duration::from_secs(30),
    )
    .await;
    let error = by_type(&frames, "discoverError");
    assert_eq!(error.len(), 1, "one clone failure frame: {frames:?}");
    assert!(
        error[0]["message"]
            .as_str()
            .unwrap_or("")
            .contains("The repository clone failed"),
        "{error:?}"
    );
    devboard::discover_mode::set_clone_runner(None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resumed_provider_failure_reaches_the_page() {
    let scratch = Scratch::new("resume-provider");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let interrupted = repo.join(".omp/discover/staging/run-interrupted");
    write(&interrupted.join("sheet.json"), "{\"values\":{}}\n");
    write_state_file(
        &state,
        &repo,
        json!({
            "runId": "run-interrupted",
            "stagingDir": interrupted.to_string_lossy(),
            "startedAt": "2026-01-01T00:00:00.000Z",
            "agent": "discover-testing-strategy",
            "activity": [],
            "question": null,
            "remote": null,
        }),
    );
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, format!("{} --discover", stub_agent())),
        Journal::open(&state, &repo, 0),
    );
    assert!(
        !interrupted.exists(),
        "restore removes the interrupted staging"
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let frames = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverError"),
        Duration::from_secs(30),
    )
    .await;
    let error = by_type(&frames, "discoverError");
    assert_eq!(error.len(), 1, "one provider failure frame: {frames:?}");
    assert!(
        error[0]["message"]
            .as_str()
            .unwrap_or("")
            .contains("Could not start the Testing Strategy agent"),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_graceful_shutdown_removes_the_active_staging() {
    let scratch = Scratch::new("shutdown");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = repo.join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let command = format!("{} --discover --discover-delay-ms=30000", stub_agent());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("discover-testing-strategy")),
            count: None,
        },
    )
    .await;
    let started = next_frame(&mut inbox, Duration::from_secs(30)).await;
    assert_eq!(started["type"], json!("discoverStarted"));
    let run_id = started["runId"].as_str().expect("a run id").to_string();
    let staging = repo.join(".omp/discover/staging").join(&run_id);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !staging.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the run prepared its staging directory"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    app.shared.shutdown.signal();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while staging.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "shutdown removed the staging directory"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn usage_glossary() -> devboard::discover_mode::Glossary {
    devboard::discover_mode::Glossary {
        bounded_context: "orders".to_string(),
        titles: Vec::new(),
        concepts: vec![devboard::discover_mode::Concept {
            id: "order-total".to_string(),
            pref_labels: vec![devboard::discover_mode::Label {
                language: "en".to_string(),
                text: "order total".to_string(),
            }],
            alt_labels: Vec::new(),
            hidden_labels: Vec::new(),
            definitions: Vec::new(),
            scope_note: None,
            example: None,
            history_note: None,
            status: "confirmed".to_string(),
            origin: "owner".to_string(),
            standard_ref: None,
            kind: "entity".to_string(),
            grounding: Vec::new(),
            broader: None,
            related: Vec::new(),
        }],
    }
}

#[test]
fn a_second_usage_analysis_reuses_the_cached_fingerprint() {
    let scratch = Scratch::new("usage-cache");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("a repository");
    git(&repo, &["init", "-q"]);
    write(&repo.join("src/order.ts"), "orderTotal\norderTotal\n");
    let glossaries = vec![usage_glossary()];
    let first = devboard::discover_mode::glossary_usage(&repo, &glossaries, "fingerprint-one");
    assert_eq!(first["orders"]["order-total"]["count"], json!(2));

    // The same fingerprint and glossary must not read the tree again.
    write(
        &repo.join("src/order.ts"),
        "orderTotal\norderTotal\norderTotal\norderTotal\norderTotal\n",
    );
    let cached = devboard::discover_mode::glossary_usage(&repo, &glossaries, "fingerprint-one");
    assert_eq!(cached, first, "the cached analysis is returned unchanged");

    let fresh = devboard::discover_mode::glossary_usage(&repo, &glossaries, "fingerprint-two");
    assert_eq!(fresh["orders"]["order-total"]["count"], json!(5));
}

#[test]
fn symlinked_usage_files_are_counted() {
    let scratch = Scratch::new("usage-symlink");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).expect("a repository");
    git(&repo, &["init", "-q"]);
    let target = scratch.path().join("linked-source.ts");
    write(&target, "orderTotal\n");
    std::os::unix::fs::symlink("../../linked-source.ts", repo.join("src/order.ts"))
        .expect("a symlink");

    let usage =
        devboard::discover_mode::glossary_usage(&repo, &[usage_glossary()], "fingerprint-symlink");
    assert_eq!(usage["orders"]["order-total"]["files"], json!(1));
    assert_eq!(usage["orders"]["order-total"]["count"], json!(1));
    assert_eq!(
        usage["orders"]["order-total"]["examples"],
        json!(["orderTotal"])
    );
}

#[test]
fn overview_links_percent_encode_every_reserved_character() {
    let scratch = Scratch::new("overview-encode");
    let repo = scratch.path().join("repo");
    write(&repo.join("src/a b!'()~.ts"), "export {};\n");
    let sheet = json!({
        "architecture": {"sharedKernels": {"value": ["src/a b!'()~.ts"]}},
    });
    let links = devboard::discover_mode::overview_path_links(&repo, Some(&sheet), true);
    let href = links["src/a b!'()~.ts"]
        .as_str()
        .expect("the overview link");
    assert!(href.starts_with("vscode://file/"));
    for raw in [" ", "!", "'", "(", ")", "~"] {
        assert!(!href.contains(raw), "{raw:?} stays encoded in {href}");
    }
    for encoded in ["%20", "%21", "%27", "%28", "%29", "%7E"] {
        assert!(href.contains(encoded), "{encoded} in {href}");
    }
}

/// The shown remote target gets no link map: its sheet names paths that exist
/// in the retained project, so a published map would open the wrong checkout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shown_remote_target_publishes_no_overview_links() {
    let scratch = Scratch::new("overview-remote");
    let repo = fixture_repo(&scratch, "repo", true);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    let scratch_root = state.join("discover-remote");
    std::fs::create_dir_all(&scratch_root).expect("a scratch root");

    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet(json!([{
            "name": "bun test",
            "checks": "Runs the whole fixture test suite in CI.",
        }])))
        .expect("a staged sheet"),
    );
    let facts = devboard::discover_mode::host_facts(&repo);
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-overview",
        &facts,
        &staging,
        "fixture",
        "sheet",
    )
    .expect("the sheet publishes into the host");

    // A retained project is a clone of the same host carrying the same
    // publication, so every path the sheet names resolves in it too.
    retained_project(
        &scratch_root,
        "acme",
        "retained",
        "https://github.com/acme/retained",
    );
    let project = scratch_root.join("acme~retained");
    for relative in [
        "package.json",
        "src/order.ts",
        ".omp/discover/manifest.json",
        ".omp/discover/sheet.json",
    ] {
        copy_fixture(&repo.join(relative), &project.join(relative));
    }

    let log = scratch.path().join("agent.log");
    let command = format!("{} --discover --log={}", stub_agent(), log.display());
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    // The host target links every path its checkout holds.
    app.command(&conn, Command::GetDiscover).await;
    let host = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let host_payload = state_of(&host);
    let host_links = host_payload["overviewLinks"]
        .as_object()
        .unwrap_or_else(|| panic!("the host link map: {host_payload:?}"));
    for reference in ["package.json", "src", "src/order.ts"] {
        assert!(
            host_links.contains_key(reference),
            "{reference} in {host_links:?}"
        );
    }
    assert_eq!(
        host_payload["sheet"]["architecture"]["contexts"]["value"][0]["entryPoints"],
        json!(["src/order.ts"])
    );

    app.command(
        &conn,
        Command::SwitchDiscoverRemote {
            url: "https://github.com/acme/retained".to_string(),
        },
    )
    .await;
    let switched = next_frame(&mut inbox, Duration::from_secs(10)).await;
    let payload = state_of(&switched);
    assert_eq!(payload["target"]["kind"], json!("remote"));
    assert!(
        payload["sheet"].is_object(),
        "entering the target keeps its published results: {payload:?}"
    );
    // Unguarded, the same sheet over the retained root resolves every path.
    let unguarded =
        devboard::discover_mode::overview_path_links(&project, payload.get("sheet"), true);
    assert_eq!(
        unguarded.as_object().map(|links| links.len()),
        Some(3),
        "the retained project holds every path the sheet names: {unguarded:?}"
    );
    assert_eq!(payload["overviewLinks"], json!({}));
}

#[test]
fn an_unreadable_skill_fails_the_publishing_run() {
    let scratch = Scratch::new("unreadable-skill");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    std::fs::create_dir_all(staging.join("skills/discover-testing-strategy"))
        .expect("a skill directory");
    std::os::unix::fs::symlink(
        staging.join("missing-skill-target.md"),
        staging.join("skills/discover-testing-strategy/SKILL.md"),
    )
    .expect("a dangling skill link");

    let facts = devboard::discover_mode::host_facts(&repo);
    let error = match devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-unreadable",
        &facts,
        &staging,
        "fixture",
        "discover-testing-strategy",
    ) {
        Ok(_) => panic!("an unreadable skill stops publication"),
        Err(error) => error,
    };
    assert!(
        error.contains("could not read skills/discover-testing-strategy/SKILL.md"),
        "{error}"
    );
}

#[test]
fn a_staged_skill_description_is_published_by_character_count() {
    let scratch = Scratch::new("skill-description-chars");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    let description = "技".repeat(1024);
    assert!(
        description.len() > 1024,
        "the description exceeds 1024 bytes"
    );
    write(
        &staging.join("skills/discover-testing-strategy/SKILL.md"),
        &format!(
            concat!(
                "---\n",
                "name: discover-testing-strategy\n",
                "description: \"{}\"\n",
                "metadata:\n",
                "  devboard-managed: \"true\"\n",
                "  devboard-family: \"discover\"\n",
                "  devboard-skill: testing-strategy\n",
                "---\n\n",
                "# Testing\n\n",
                "- Run the suite.\n",
            ),
            description
        ),
    );

    let facts = devboard::discover_mode::host_facts(&repo);
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-description-chars",
        &facts,
        &staging,
        "fixture",
        "discover-testing-strategy",
    )
    .expect("a 1024-character description publishes");
    let published =
        std::fs::read_to_string(repo.join(".omp/skills/discover-testing-strategy/SKILL.md"))
            .expect("the published skill");
    assert!(published.contains(&description), "{published}");
}

fn bound(value: Value, evidence: &str, confidence: &str) -> Value {
    json!({"value": value, "evidence": [evidence], "confidence": confidence})
}

fn unbound(reason: &str) -> Value {
    json!({"value": null, "evidence": [], "confidence": "unknown", "reason": reason})
}

/// One staged `sheet.json` whose `ci.qualityGates` leaf carries `gates`.
fn staged_sheet(gates: Value) -> Value {
    let ci = ".github/workflows/ci.yml";
    json!({
        "schemaVersion": 1,
        "definition": bound(
            json!("A fixture host with a small order domain."),
            "README.md",
            "declared",
        ),
        "stack": bound(json!(["Bun", "TypeScript"]), "package.json", "declared"),
        "deployment": {
            "class": bound(json!("package"), "package.json", "observed"),
            "artifact": bound(json!("fixture-host"), "package.json", "declared"),
            "target": unbound("No publication target was found in the fixture."),
            "pipelineSources": bound(json!([ci]), ci, "observed"),
        },
        "environments": bound(
            json!([{
                "name": "production",
                "purpose": "Changes reach production through a direct push.",
            }]),
            "README.md",
            "inferred",
        ),
        "commands": {
            "install": bound(json!("bun install"), "package.json", "declared"),
            "build": bound(json!("bun run build"), "package.json", "declared"),
            "test": bound(json!("bun test"), "package.json", "declared"),
            "lint": unbound("No lint command was found in the fixture."),
            "typecheck": unbound("No typecheck command was found in the fixture."),
            "dev": unbound("No dev command was found in the fixture."),
            "tryOut": unbound("No try-out command was found in the fixture."),
            "release": unbound("No release command was found in the fixture."),
        },
        "branching": {
            "defaultBranch": bound(json!("main"), "package.json", "observed"),
            "mergeMethod": bound(json!("merge commit"), "package.json", "inferred"),
            "releaseBranches": bound(json!([]), "package.json", "observed"),
            "model": bound(json!("pull-request"), "package.json", "inferred"),
        },
        "testing": {
            "levels": bound(
                json!([{
                    "level": "unit",
                    "tests": "1",
                    "happyPath": "1",
                    "paths": ["test/order.test.ts"],
                    "command": "bun test",
                    "fixtures": [],
                }]),
                "test/order.test.ts",
                "observed",
            ),
            "pyramid": bound(
                json!("Unit tests are the only observed level."),
                "test/order.test.ts",
                "inferred",
            ),
        },
        "architecture": {
            "contexts": bound(
                json!([{
                    "name": "Orders",
                    "path": "src",
                    "responsibility": "Owns order records.",
                    "entryPoints": ["src/order.ts"],
                }]),
                "src/order.ts",
                "observed",
            ),
            "dependencies": bound(json!([]), "src/order.ts", "observed"),
            "dependencyDirection": bound(
                json!("Dependencies point inward toward the Orders code."),
                "src/order.ts",
                "inferred",
            ),
            "externalBoundaries": bound(json!(["PostgreSQL"]), "src/order.ts", "observed"),
            "sharedKernels": bound(json!(["src"]), "src/order.ts", "observed"),
        },
        "ci": {
            "provider": bound(json!("GitHub Actions"), ci, "observed"),
            "triggers": bound(json!(["push"]), ci, "observed"),
            "jobs": bound(json!(["test"]), ci, "observed"),
            "qualityGates": bound(gates, ci, "declared"),
            "artifacts": bound(json!([]), ci, "observed"),
        },
        "runtime": {
            "languages": bound(json!(["TypeScript"]), "package.json", "declared"),
            "runtimes": bound(json!(["Bun"]), "package.json", "declared"),
            "packageManagers": bound(json!(["bun"]), "package.json", "declared"),
            "versions": bound(json!([]), "package.json", "observed"),
            "manifests": bound(json!(["package.json"]), "package.json", "observed"),
        },
        "dependencyMap": {
            "binaries": bound(json!([]), "package.json", "observed"),
            "packages": bound(json!([]), "package.json", "observed"),
            "routes": bound(json!([]), "package.json", "observed"),
            "jobs": bound(json!([]), "package.json", "observed"),
            "externalServices": bound(json!([]), "package.json", "observed"),
            "dataStores": bound(json!([]), "package.json", "observed"),
            "keyDependencies": bound(json!([]), "package.json", "declared"),
        },
        "delivery": {
            "artifactTarget": bound(json!("package"), "package.json", "declared"),
            "releaseChannels": bound(json!([]), "package.json", "declared"),
            "versionScheme": unbound("No versioning scheme was found in the fixture."),
            "migrationPolicy": unbound("No migration policy was found in the fixture."),
        },
    })
}

#[test]
fn a_staged_quality_gate_record_reads_back_after_publication() {
    let scratch = Scratch::new("quality-gate-roundtrip");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet(json!([{
            "name": "bun test",
            "checks": "Runs the whole fixture test suite in CI.",
        }])))
        .expect("a staged sheet"),
    );

    let facts = devboard::discover_mode::host_facts(&repo);
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-gate-record",
        &facts,
        &staging,
        "fixture",
        "sheet",
    )
    .expect("a record gate publishes");

    let published: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".omp/discover/sheet.json"))
            .expect("the published sheet"),
    )
    .expect("a JSON sheet");
    assert_eq!(
        published["ci"]["qualityGates"]["value"][0]["checks"],
        json!("Runs the whole fixture test suite in CI."),
        "the published gate keeps its non-empty checks"
    );

    let read = devboard::discover_mode::read_artifacts(&repo);
    assert_eq!(read.error, None, "the published sheet reads back");
    let artifacts = read.artifacts.expect("the publication is readable");
    let sheet = artifacts.sheet.expect("the published sheet");
    assert_eq!(
        sheet["ci"]["qualityGates"]["value"][0]["checks"],
        json!("Runs the whole fixture test suite in CI.")
    );
}

fn publish_fixture_sheet(repo: &Path, staging: &Path, run_id: &str, gate: &str) {
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet(json!([{
            "name": gate,
            "checks": "Runs the fixture suite in CI.",
        }])))
        .expect("a staged sheet"),
    );
    let facts = devboard::discover_mode::host_facts(repo);
    devboard::discover_mode::publish_agent_staged(
        repo, run_id, &facts, staging, "fixture", "sheet",
    )
    .expect("the sheet publishes");
}

fn published_fingerprint(cache: &devboard::discover_mode::WorkspaceCache) -> String {
    cache
        .artifacts()
        .expect("the published artifacts")
        .manifest
        .get("fingerprint")
        .and_then(Value::as_str)
        .expect("the publication records the host fingerprint")
        .to_string()
}

#[test]
fn an_unchanged_workspace_read_reuses_the_cached_snapshot() {
    let scratch = Scratch::new("workspace-cache");
    let repo = fixture_repo(&scratch, "repo", false);
    publish_fixture_sheet(
        &repo,
        &scratch.path().join("staging"),
        "run-cache",
        "bun test",
    );

    let mut cache = devboard::discover_mode::WorkspaceCache::new(repo.clone());
    let first = cache.read(&repo, true);
    assert!(first.parsed, "the first read parses the publication");
    assert!(first.hashed > 0, "the first read hashes the host tree");
    assert_eq!(first.reused, 0);
    assert!(!cache.stale(), "the publication matches the host tree");
    let published = published_fingerprint(&cache);
    assert_eq!(cache.fingerprint(), Some(published.as_str()));

    let second = cache.read(&repo, true);
    assert_eq!(second.hashed, 0, "an unchanged read reads no file content");
    assert!(second.reused > 0, "every unchanged digest is reused");
    assert!(
        !second.parsed,
        "the parsed artifacts come from the cached snapshot"
    );
    assert_eq!(cache.fingerprint(), Some(published.as_str()));
    assert!(!cache.stale());

    write(&repo.join("README.md"), "# Fixture\n\nAn edited readme.\n");
    let third = cache.read(&repo, true);
    assert!(third.hashed > 0, "the edited file is hashed again");
    assert!(!third.parsed, "a host edit parses no artifact");
    assert_ne!(cache.fingerprint(), Some(published.as_str()));
    assert!(cache.stale(), "an edited host file is stale");

    publish_fixture_sheet(
        &repo,
        &scratch.path().join("staging-second"),
        "run-cache-second",
        "bun run verify",
    );
    let fourth = cache.read(&repo, true);
    assert!(fourth.parsed, "a finished run's publication is parsed");
    assert!(!cache.stale(), "the new publication matches the host tree");
    assert_eq!(
        cache
            .artifacts()
            .expect("the artifacts")
            .sheet
            .as_ref()
            .expect("the sheet")["ci"]["qualityGates"]["value"][0]["name"],
        json!("bun run verify"),
        "the read answers with the newly published sheet"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workspace_poll_answers_from_the_cached_snapshot_until_a_host_file_changes() {
    let scratch = Scratch::new("workspace-poll");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    publish_fixture_sheet(
        &repo,
        &scratch.path().join("staging"),
        "run-poll",
        "bun test",
    );

    let command = format!("{} --discover", stub_agent());
    let app = App::new(
        config(&repo, &state, command),
        Journal::open(&state, &repo, 0),
    );
    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    app.command(&conn, Command::GetDiscover).await;
    let first = state_of(&next_frame(&mut inbox, Duration::from_secs(10)).await).clone();
    assert_eq!(first["stale"], json!(false));
    assert!(first["sheet"].is_object(), "the publication is served");

    app.command(&conn, Command::GetDiscover).await;
    let second = state_of(&next_frame(&mut inbox, Duration::from_secs(10)).await).clone();
    assert_eq!(second["stale"], json!(false));
    assert_eq!(
        second["sheet"], first["sheet"],
        "an unchanged poll serves the cached snapshot"
    );

    write(&repo.join("README.md"), "# Fixture\n\nAn edited readme.\n");
    app.command(&conn, Command::GetDiscover).await;
    let third = state_of(&next_frame(&mut inbox, Duration::from_secs(10)).await).clone();
    assert_eq!(third["stale"], json!(true), "an edited host file is stale");
    assert_eq!(
        third["sheet"], first["sheet"],
        "the publication itself is unchanged"
    );
}

#[test]
fn a_staged_string_quality_gate_is_refused_and_publishes_nothing() {
    let scratch = Scratch::new("quality-gate-string");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet(json!(["bun test"]))).expect("a staged sheet"),
    );

    let facts = devboard::discover_mode::host_facts(&repo);
    let error = match devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-gate-string",
        &facts,
        &staging,
        "fixture",
        "sheet",
    ) {
        Ok(_) => panic!("a bare string gate is refused"),
        Err(error) => error,
    };
    assert_eq!(
        error,
        "ci.qualityGates.value[0]: must be a {name, checks} record, not a string"
    );
    assert!(
        !repo.join(".omp/discover/sheet.json").exists(),
        "a refused sheet publishes nothing"
    );
}

/// One staged sheet whose single test level carries `tests` and an optional `happyPath`.
fn staged_sheet_with_counts(tests: Value, happy: Option<Value>) -> Value {
    let mut sheet = staged_sheet(json!([{
        "name": "bun test",
        "checks": "Runs the whole fixture test suite in CI.",
    }]));
    let level = sheet["testing"]["levels"]["value"][0]
        .as_object_mut()
        .expect("a level record");
    level.insert("tests".to_string(), tests);
    match happy {
        Some(happy) => {
            level.insert("happyPath".to_string(), happy);
        }
        None => {
            level.remove("happyPath");
        }
    }
    sheet
}

fn staged_count_error(sheet: &Value) -> String {
    let scratch = Scratch::new("level-counts");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(sheet).expect("a staged sheet"),
    );
    let facts = devboard::discover_mode::host_facts(&repo);
    let error = match devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-level-counts",
        &facts,
        &staging,
        "fixture",
        "sheet",
    ) {
        Ok(_) => panic!("a non-integer count is refused"),
        Err(error) => error,
    };
    assert!(
        !repo.join(".omp/discover/sheet.json").exists(),
        "a refused sheet publishes nothing"
    );
    error
}

#[test]
fn a_staged_non_numeric_test_count_is_refused() {
    for tests in ["unknown", "~120", "50%", "1-3"] {
        assert_eq!(
            staged_count_error(&staged_sheet_with_counts(json!(tests), None)),
            "testing.levels[0].tests: must be an exact non-negative count",
            "{tests} is never a count"
        );
    }
}

#[test]
fn a_staged_non_integer_happy_path_is_refused() {
    assert_eq!(
        staged_count_error(&staged_sheet_with_counts(json!("3"), Some(json!("50%")))),
        "testing.levels[0].happyPath: must be an exact non-negative count"
    );
    assert_eq!(
        staged_count_error(&staged_sheet_with_counts(json!("3"), Some(json!("1-3")))),
        "testing.levels[0].happyPath: must be an exact non-negative count"
    );
}

#[test]
fn a_staged_happy_path_above_the_test_count_is_refused() {
    assert_eq!(
        staged_count_error(&staged_sheet_with_counts(json!("1"), Some(json!("2")))),
        "testing.levels[0].happyPath: must not exceed the level's test count"
    );
}

#[test]
fn a_staged_zero_count_level_publishes_and_reads_back() {
    let scratch = Scratch::new("zero-count-level");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet_with_counts(json!("0"), Some(json!("0"))))
            .expect("a staged sheet"),
    );
    let facts = devboard::discover_mode::host_facts(&repo);
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-zero-count",
        &facts,
        &staging,
        "fixture",
        "sheet",
    )
    .expect("a zero count publishes");

    let read = devboard::discover_mode::read_artifacts(&repo);
    assert_eq!(read.error, None, "the published sheet reads back");
    let sheet = read
        .artifacts
        .expect("the publication is readable")
        .sheet
        .expect("the published sheet");
    assert_eq!(sheet["testing"]["levels"]["value"][0]["tests"], json!("0"));
    assert_eq!(
        sheet["testing"]["levels"]["value"][0]["happyPath"],
        json!("0")
    );
}

#[test]
fn a_published_sheet_with_a_non_numeric_count_still_reads_back() {
    let scratch = Scratch::new("legacy-non-numeric-count");
    let repo = fixture_repo(&scratch, "repo", false);
    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet_with_counts(json!("4"), Some(json!("2"))))
            .expect("a staged sheet"),
    );
    let facts = devboard::discover_mode::host_facts(&repo);
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-legacy-count",
        &facts,
        &staging,
        "fixture",
        "sheet",
    )
    .expect("a valid count publishes");

    let published_path = repo.join(".omp/discover/sheet.json");
    let mut published: Value = serde_json::from_str(
        &std::fs::read_to_string(&published_path).expect("the published sheet"),
    )
    .expect("a JSON sheet");
    published["testing"]["levels"]["value"][0]["tests"] = json!("unknown");
    write(
        &published_path,
        &serde_json::to_string(&published).expect("a legacy sheet"),
    );

    let read = devboard::discover_mode::read_artifacts(&repo);
    assert_eq!(
        read.error, None,
        "a sheet already on disk with a non-numeric count still reads"
    );
    let sheet = read
        .artifacts
        .expect("the publication is readable")
        .sheet
        .expect("the published sheet");
    assert_eq!(
        sheet["testing"]["levels"]["value"][0]["tests"],
        json!("unknown")
    );
}

#[test]
fn usage_examples_order_case_insensitively() {
    let scratch = Scratch::new("usage-order");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("a repository");
    git(&repo, &["init", "-q"]);
    write(&repo.join("a.ts"), "const Zebra = 1;\n");
    write(&repo.join("b.ts"), "const appleZebra = 2;\n");
    let mut glossary = usage_glossary();
    glossary.concepts[0].pref_labels[0].text = "zebra".to_string();
    let usage = devboard::discover_mode::glossary_usage(&repo, &[glossary], "fingerprint-examples");
    assert_eq!(
        usage["orders"]["order-total"]["examples"],
        json!(["appleZebra", "Zebra"])
    );
}

#[test]
fn dependency_repositories_resolve_a_workspace_install() {
    let scratch = Scratch::new("workspace-deps");
    let repo = scratch.path().join("repo");
    write(
        &repo.join("node_modules/root-pkg/package.json"),
        r#"{"name":"root-pkg","repository":"https://github.com/acme/root-pkg.git"}"#,
    );
    write(
        &repo.join("packages/app/package.json"),
        r#"{"name":"app","dependencies":{"left-pad":"1.3.0"}}"#,
    );
    write(
        &repo.join("packages/app/node_modules/left-pad/package.json"),
        r#"{"name":"left-pad","repository":{"type":"git","url":"git+https://github.com/stevemao/left-pad.git"}}"#,
    );
    let sheet = json!({
        "stack": {"dependencies": {"value": ["left-pad@1.3.0", "root-pkg@2.0.0"]}},
        "runtime": {"manifests": {"value": ["package.json", "packages/app/package.json"]}},
    });
    let links = devboard::discover_mode::dependency_repositories(&repo, Some(&sheet));
    assert_eq!(
        links["left-pad"],
        json!("https://github.com/stevemao/left-pad")
    );
    assert_eq!(links["root-pkg"], json!("https://github.com/acme/root-pkg"));
}

#[test]
fn an_escaping_manifest_contributes_no_install_root() {
    let scratch = Scratch::new("escaping-manifest");
    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).expect("a repository");
    write(
        &scratch
            .path()
            .join("outside/node_modules/left-pad/package.json"),
        r#"{"name":"left-pad","repository":"https://github.com/stevemao/left-pad.git"}"#,
    );
    let stack = json!({"dependencies": {"value": ["left-pad@1.3.0"]}});
    for manifest in ["../outside/package.json", "/outside/package.json"] {
        let sheet = json!({
            "stack": stack,
            "runtime": {"manifests": {"value": [manifest]}},
        });
        let links = devboard::discover_mode::dependency_repositories(&repo, Some(&sheet));
        assert_eq!(links, json!({}), "{manifest} contributes no install root");
    }
}

fn glossary_document(context: &str, concepts: &[(&str, &str)]) -> String {
    let mut lines = vec![
        format!("boundedContext: {context}"),
        "titles:".to_string(),
        "  - language: en".to_string(),
        format!("    text: {}", json!(format!("{context} fixture terms"))),
        "concepts:".to_string(),
    ];
    for (id, label) in concepts {
        lines.push(format!("  - id: {id}"));
        lines.push("    prefLabels:".to_string());
        lines.push("      - language: en".to_string());
        lines.push(format!("        text: {}", json!(label)));
        lines.push("    altLabels: []".to_string());
        lines.push("    hiddenLabels: []".to_string());
        lines.push("    definitions:".to_string());
        lines.push("      - language: en".to_string());
        lines.push(format!(
            "        text: {}",
            json!(format!("{label} is a fixture term."))
        ));
        lines.push("    status: unconfirmed".to_string());
        lines.push("    origin: owner".to_string());
        lines.push("    kind: entity".to_string());
        lines.push("    grounding:".to_string());
        lines.push("      - \"code:src/order.ts\"".to_string());
        lines.push("    related: []".to_string());
    }
    format!("{}\n", lines.join("\n"))
}

fn glossary_skill_document(contexts: &[&str]) -> String {
    let mut lines = vec![
        "---".to_string(),
        "name: discover-glossary".to_string(),
        "description: Use the canonical glossary, honor human decisions, and propose new terms explicitly."
            .to_string(),
        "metadata:".to_string(),
        "  devboard-managed: \"true\"".to_string(),
        "  devboard-family: \"discover\"".to_string(),
        "  devboard-skill: glossary".to_string(),
        "---".to_string(),
        String::new(),
        "# Glossary".to_string(),
        String::new(),
    ];
    for context in contexts {
        lines.push(format!(
            "- Treat .omp/discover/glossary/{context}.glossary.yaml as canonical for {context}."
        ));
    }
    format!("{}\n", lines.join("\n"))
}

fn stage_glossary_run(
    staging: &Path,
    glossaries: &[(&str, &[(&str, &str)])],
    significance: &Value,
) {
    for (context, concepts) in glossaries {
        write(
            &staging.join(format!("glossary/{context}.glossary.yaml")),
            &glossary_document(context, concepts),
        );
    }
    write(
        &staging.join("glossary/significance.json"),
        &serde_json::to_string(significance).expect("a sidecar"),
    );
    let contexts: Vec<&str> = glossaries.iter().map(|(context, _)| *context).collect();
    write(
        &staging.join("skills/discover-glossary/SKILL.md"),
        &glossary_skill_document(&contexts),
    );
}

#[test]
fn a_second_publication_keeps_unstaged_context_scores() {
    let scratch = Scratch::new("second-publish");
    let repo = fixture_repo(&scratch, "repo", false);
    let facts = devboard::discover_mode::host_facts(&repo);
    let first = scratch.path().join("staging-one");
    stage_glossary_run(
        &first,
        &[
            (
                "orders",
                &[("order-line", "Order Line"), ("order-total", "Order Total")],
            ),
            ("billing", &[("invoice-total", "Invoice Total")]),
        ],
        &json!({
            "schemaVersion": 1,
            "contexts": {
                "orders": {
                    "order-line": {"score": 40, "reason": "One line of an order."},
                    "order-total": {"score": 90, "reason": "The domain's central summed value."},
                },
                "billing": {
                    "invoice-total": {"score": 70, "reason": "Billing's central summed value."},
                },
            },
        }),
    );
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-one",
        &facts,
        &first,
        "fixture",
        "discover-glossary",
    )
    .expect("the first publication succeeds");

    // The second run re-crawls only the orders context.
    let second = scratch.path().join("staging-two");
    stage_glossary_run(
        &second,
        &[("orders", &[("order-total", "Order Total")])],
        &json!({
            "schemaVersion": 1,
            "contexts": {
                "orders": {
                    "order-total": {"score": 95, "reason": "Restaged at the current score."},
                },
            },
        }),
    );
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-two",
        &facts,
        &second,
        "fixture",
        "discover-glossary",
    )
    .expect("the second publication succeeds");

    let sidecar_path = repo.join(".omp/discover/significance.json");
    let sidecar: Value = serde_json::from_str(
        &std::fs::read_to_string(&sidecar_path).expect("the published sidecar"),
    )
    .expect("a JSON sidecar");
    assert_eq!(
        sidecar["contexts"]["orders"]["order-total"]["score"],
        json!(95)
    );
    assert_eq!(
        sidecar["contexts"]["orders"]["order-line"],
        Value::Null,
        "a preserved concept absent from the staged sidecar stays unscored"
    );
    assert_eq!(
        sidecar["contexts"]["billing"]["invoice-total"]["score"],
        json!(70),
        "the unstaged context keeps every score it had"
    );

    let artifacts = devboard::discover_mode::read_artifacts(&repo);
    let artifacts = artifacts.artifacts.expect("the publication is readable");
    assert_eq!(
        artifacts.significance["billing"]["invoice-total"]["score"],
        json!(70)
    );
    assert_eq!(
        artifacts.significance["orders"]["order-total"]["score"],
        json!(95)
    );
    assert_eq!(artifacts.significance["orders"]["order-line"], Value::Null);

    // A context whose concepts are no longer confirmed drops out entirely.
    let billing_path = repo.join(".omp/discover/glossary/billing.glossary.yaml");
    let billing = std::fs::read_to_string(&billing_path).expect("the billing glossary");
    write(
        &billing_path,
        &billing.replace("status: 'confirmed'", "status: 'deprecated'"),
    );
    let third = scratch.path().join("staging-three");
    stage_glossary_run(
        &third,
        &[("orders", &[("order-total", "Order Total")])],
        &json!({
            "schemaVersion": 1,
            "contexts": {
                "orders": {
                    "order-total": {"score": 95, "reason": "Restaged at the current score."},
                },
            },
        }),
    );
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-three",
        &facts,
        &third,
        "fixture",
        "discover-glossary",
    )
    .expect("the third publication succeeds");
    let sidecar: Value = serde_json::from_str(
        &std::fs::read_to_string(&sidecar_path).expect("the published sidecar"),
    )
    .expect("a JSON sidecar");
    assert_eq!(
        sidecar["contexts"]["billing"],
        Value::Null,
        "a dropped context leaves no sidecar entries"
    );
    assert_eq!(
        sidecar["contexts"]["orders"]["order-total"]["score"],
        json!(95)
    );
    assert!(!billing_path.exists(), "the dropped glossary is deleted");
}

/// One staged glossary whose single concept grounds on `grounding`.
fn grounded_glossary(grounding: &str) -> String {
    format!(
        "boundedContext: orders
titles:
  - language: en
    text: \"Orders\"
concepts:
  - id: order
    prefLabels:
      - language: en
        text: \"Order\"
    altLabels: []
    hiddenLabels: []
    definitions:
      - language: en
        text: \"One customer order request.\"
    status: unconfirmed
    origin: owner
    kind: entity
    grounding:
      - \"{grounding}\"
    related: []
"
    )
}

fn staged_grounding_error(repo: &Path, grounding: &str) -> String {
    let files = devboard::discover_mode::host_files(repo);
    devboard::discover_mode::parse_glossary(
        &grounded_glossary(grounding),
        "orders.glossary.yaml",
        repo,
        &files,
        false,
        true,
    )
    .expect_err("the staged glossary is refused")
}

#[test]
fn a_directory_grounding_is_refused() {
    let scratch = Scratch::new("grounding-directory");
    let repo = fixture_repo(&scratch, "repo", false);
    assert!(
        repo.join("src").is_dir(),
        "the fixture carries a src directory"
    );
    let files = devboard::discover_mode::host_files(&repo);
    assert!(
        !files.iter().any(|file| file == "src"),
        "the host list carries files only"
    );
    assert_eq!(
        staged_grounding_error(&repo, "code:src"),
        "orders.glossary.yaml:concepts[0].grounding[0]: names src, which the host does not carry"
    );
}

#[test]
fn an_excluded_tree_grounding_is_refused() {
    let scratch = Scratch::new("grounding-excluded");
    let repo = fixture_repo(&scratch, "repo", true);
    assert!(
        repo.join(".devboard/package.json").is_file(),
        "the excluded tree exists on disk"
    );
    assert_eq!(
        staged_grounding_error(&repo, "code:.devboard/package.json"),
        "orders.glossary.yaml:concepts[0].grounding[0]: names .devboard/package.json, \
         which the host does not carry"
    );
}

/// A tracked installed wrapper is not a host fact: the crawl prompts exclude
/// every path under `<host>/.omp/`, and the grounding check agrees with them.
#[test]
fn an_installed_wrapper_grounding_is_refused() {
    let scratch = Scratch::new("grounding-installed-wrapper");
    let repo = fixture_repo(&scratch, "repo", false);
    write(
        &repo.join(".omp/commands/discover-sheet.md"),
        "Read `.devboard/prompts/discover-sheet.md`.\n",
    );
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Discover Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-q",
            "-m",
            "the installed wrapper",
        ],
    );
    assert!(
        repo.join(".omp/commands/discover-sheet.md").is_file(),
        "the installed wrapper is tracked"
    );
    assert_eq!(
        staged_grounding_error(&repo, "code:.omp/commands/discover-sheet.md"),
        "orders.glossary.yaml:concepts[0].grounding[0]: names .omp/commands/discover-sheet.md, \
         which the host does not carry"
    );
}

/// A rewritten wrapper is harness-install noise, so it never moves the host
/// fingerprint and never leaves a publication stale.
#[test]
fn an_installed_wrapper_edit_keeps_the_host_fingerprint() {
    let scratch = Scratch::new("fingerprint-installed-wrapper");
    let repo = fixture_repo(&scratch, "repo", false);
    let wrapper = repo.join(".omp/commands/discover-sheet.md");
    write(&wrapper, "Read `.devboard/prompts/discover-sheet.md`.\n");
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Discover Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-q",
            "-m",
            "the installed wrapper",
        ],
    );

    let staging = scratch.path().join("staging");
    write(
        &staging.join("sheet.json"),
        &serde_json::to_string(&staged_sheet(json!([{
            "name": "bun test",
            "checks": "Runs the whole fixture test suite in CI.",
        }])))
        .expect("a staged sheet"),
    );
    let facts = devboard::discover_mode::host_facts(&repo);
    devboard::discover_mode::publish_agent_staged(
        &repo,
        "run-installed-wrapper",
        &facts,
        &staging,
        "fixture",
        "sheet",
    )
    .expect("the sheet publishes into the host");
    assert!(
        devboard::discover_mode::read_artifacts(&repo)
            .artifacts
            .is_some(),
        "the publication is readable"
    );
    let before = devboard::discover_mode::host_facts(&repo);
    assert!(
        !before.dirty,
        "a publication into `.omp/` leaves the host clean"
    );
    let mut cache = devboard::discover_mode::WorkspaceCache::new(repo.clone());
    cache.read(&repo, true);
    assert!(
        !cache.stale(),
        "the freshly published artifacts are current"
    );

    write(
        &wrapper,
        "# Rewritten wrapper\n\nA later install rewrote it.\n",
    );
    let after = devboard::discover_mode::host_facts(&repo);
    assert_eq!(
        after.fingerprint, before.fingerprint,
        "an installed wrapper edit is not a host fact"
    );
    assert!(!after.dirty, "an installed wrapper edit is not dirt");
    cache.read(&repo, true);
    assert!(
        !cache.stale(),
        "an installed wrapper edit leaves the publication current"
    );
}

#[test]
fn a_tracked_host_file_grounds_a_concept() {
    let scratch = Scratch::new("grounding-tracked");
    let repo = fixture_repo(&scratch, "repo", false);
    let files = devboard::discover_mode::host_files(&repo);
    let glossary = devboard::discover_mode::parse_glossary(
        &grounded_glossary("code:src/order.ts"),
        "orders.glossary.yaml",
        &repo,
        &files,
        false,
        true,
    )
    .expect("a tracked host file grounds the concept");
    assert_eq!(
        glossary.concepts[0].grounding,
        vec!["code:src/order.ts".to_string()]
    );
}

#[test]
fn a_plain_glossary_title_is_read_as_one_label() {
    let scratch = Scratch::new("glossary-title");
    let repo = fixture_repo(&scratch, "repo", false);
    let files = devboard::discover_mode::host_files(&repo);
    let document = glossary_document("orders", &[("order-total", "Order total")]).replace(
        "titles:\n  - language: en\n    text: \"orders fixture terms\"",
        "titles: \"Orders fixture terms\"",
    );
    assert!(document.contains("titles: \"Orders fixture terms\""));
    let glossary = devboard::discover_mode::parse_glossary(
        &document,
        "orders.glossary.yaml",
        &repo,
        &files,
        false,
        true,
    )
    .expect("a plain title is read");
    assert_eq!(glossary.titles.len(), 1);
    assert_eq!(glossary.titles[0].language, "en");
    assert_eq!(glossary.titles[0].text, "Orders fixture terms");
}

/// A memory reader a test can hold below the reserve.
struct FixedMemory {
    total_mb: u64,
    available_mb: u64,
    cpus: u32,
}

impl MemoryReader for FixedMemory {
    fn total_mb(&self) -> Result<u64, String> {
        Ok(self.total_mb)
    }

    fn available_mb(&self) -> Option<u64> {
        Some(self.available_mb)
    }

    fn cpu_count(&self) -> u32 {
        self.cpus
    }
}

/// The detached state once it reports `running`, or `None` when the deadline
/// passes first. The caller keeps its own bounds so a deferred start fails the
/// test instead of hanging it.
async fn wait_for_detached_running(
    state_dir: &Path,
    repo: &Path,
    run_id: &str,
    timeout: Duration,
) -> Option<DetachedRunState> {
    let directory = detached_run_directory(state_dir, repo, "discover", run_id);
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(state) = read_detached_run_state(&directory) {
            if state.status == DetachedRunStatus::Running {
                return Some(state);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A Discover start is outside the agent cap: with every cap slot held by a
/// non-Discover peer, both a single agent and Run all reach a live running
/// peer without a cap deferral, while a non-Discover start at that same
/// moment is still deferred with the cap's own grouped message. The memory
/// reserve keeps deferring every kind of start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_discover_start_is_admitted_at_the_agent_cap() {
    let scratch = Scratch::new("agent-cap");
    let repo = fixture_repo(&scratch, "repo", false);
    let state = scratch.path().join("state");
    std::fs::create_dir_all(&state).expect("a state directory");
    provider(&state);
    let command = format!("{} --discover --discover-delay-ms=30000", stub_agent());
    std::env::set_var("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1");
    let app = App::new(
        config(&repo, &state, command.clone()),
        Journal::open(&state, &repo, 0),
    );

    // One cap slot, held by a non-Discover starter: the cap is full.
    let mut settings = app.resources.settings();
    settings.max_agent_peers = 1;
    app.resources
        .save(settings)
        .expect("the cap of one is saved");
    let _held = app
        .resources
        .try_acquire("issue", "Issues", "issue #1")
        .expect("the holder takes the only cap slot");

    // The same moment, a non-Discover start is deferred with the cap's own
    // grouped message naming its holder.
    match app.resources.try_acquire("issue", "Issues", "issue #2") {
        Err(AdmissionError::Deferred(DeferReason::Cap(deferral))) => {
            assert_eq!((deferral.active(), deferral.cap()), (1, 1));
            assert_eq!(
                deferral.groups(),
                [CapGroup {
                    starter: "Issues".to_string(),
                    count: 1,
                }]
            );
        }
        other => panic!("a non-Discover start at the cap must defer: {other:?}"),
    }

    let (conn, mut inbox) = connect(&app);
    app.register(conn.clone()).await;
    app.open(&conn).await;
    let _ = drain(&mut inbox).await;

    let peer_label = format!("{command} --no-skills ({})", repo.display());

    // A single agent is admitted at the full cap.
    app.command(
        &conn,
        Command::DiscoverAgent {
            agent: Some(json!("sheet")),
            count: None,
        },
    )
    .await;
    let started = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStarted"),
        Duration::from_secs(10),
    )
    .await;
    let started = started.last().expect("a discoverStarted frame");
    let run_id = started["runId"].as_str().expect("a run id").to_string();
    let running = wait_for_detached_running(&state, &repo, &run_id, Duration::from_secs(5)).await;
    if running.is_none() {
        app.command(&conn, Command::StopDiscover).await;
    }
    let running = running.expect("a single Discover agent runs at the full cap");
    let pid = running.peer.expect("the admitted run records its peer").pid;
    assert!(live_process(pid), "the admitted peer is live");
    let live = app.resources.state_event()["state"]["live"].clone();
    assert_eq!(
        live["activeAgents"],
        json!(1),
        "the cap counts only its slot"
    );
    assert_eq!(
        live["exemptAgents"],
        json!(1),
        "the Discover peer is outside the cap"
    );
    assert_eq!(
        app.resources.active_by_starter(),
        BTreeMap::from([("Issues".to_string(), 1)]),
        "a Discover peer is never a cap holder"
    );
    assert_eq!(
        app.resources.status_json()["slots"]
            .as_array()
            .expect("the live slots")
            .len(),
        2,
        "the cap count and the exempt count cover every live peer"
    );
    assert!(
        app.resources
            .read_deferrals()
            .iter()
            .all(|line| line["label"] != json!(peer_label)),
        "no deferral names the admitted Discover peer"
    );
    app.command(&conn, Command::StopDiscover).await;
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(10),
    )
    .await;
    // The stopped owner releases its slot only after its peer is proven gone.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let exempt = app.resources.state_event()["state"]["live"]["exemptAgents"]
            .as_u64()
            .unwrap_or(1);
        if exempt == 0 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the stopped peer released its slot"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Run all is admitted at the same full cap.
    app.command(&conn, Command::DiscoverProject).await;
    let started = frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStarted"),
        Duration::from_secs(10),
    )
    .await;
    let started = started.last().expect("a discoverStarted frame");
    assert_eq!(started["agent"], json!("sheet"));
    assert_eq!(started["mode"], json!("all"));
    let run_id = started["runId"].as_str().expect("a run id").to_string();
    let running = wait_for_detached_running(&state, &repo, &run_id, Duration::from_secs(5)).await;
    if running.is_none() {
        app.command(&conn, Command::StopDiscover).await;
    }
    let running = running.expect("Run all runs its first agent at the full cap");
    let pid = running.peer.expect("the admitted run records its peer").pid;
    assert!(live_process(pid), "the Run all peer is live");
    let live = app.resources.state_event()["state"]["live"].clone();
    assert_eq!(live["activeAgents"], json!(1));
    assert_eq!(live["exemptAgents"], json!(1));
    assert!(
        app.resources
            .read_deferrals()
            .iter()
            .all(|line| line["label"] != json!(peer_label)),
        "no deferral names the Run all peer"
    );
    app.command(&conn, Command::StopDiscover).await;
    frames_until(
        &mut inbox,
        |frame| frame.get("type").and_then(Value::as_str) == Some("discoverStopped"),
        Duration::from_secs(10),
    )
    .await;

    // The memory reserve still defers a Discover start exactly like any other.
    let reserve_state = scratch.path().join("reserve-state");
    std::fs::create_dir_all(&reserve_state).expect("a reserve state directory");
    let governor = Governor::new(
        &reserve_state,
        GovernorOptions {
            memory: Arc::new(FixedMemory {
                total_mb: 96_000,
                available_mb: 1_000,
                cpus: 32,
            }),
            env: BTreeMap::new(),
            slice: false,
        },
    );
    for kind in ["discover", "issue"] {
        match governor.try_acquire(kind, "Run owner", "omp acp (repo)") {
            Err(AdmissionError::Deferred(DeferReason::Memory {
                available_mb,
                reserve_mb,
            })) => {
                assert_eq!((available_mb, reserve_mb), (1_000, 24_000));
            }
            other => panic!("{kind} below the reserve must defer on memory: {other:?}"),
        }
    }
}

// ------------------------------------------------- Discover PR agents

const PR_AGENT_IDS: &[&str] = &[
    "sheet",
    "discover-testing-strategy",
    "discover-naming-conventions",
    "discover-coding-conventions",
    "discover-architecture-boundaries",
    "discover-glossary",
    "discover-pr-style",
    "discover-pr-knowledge",
];

const PR_RUN_ORDER: &[&str] = &[
    "sheet",
    "discover-glossary",
    "discover-testing-strategy",
    "discover-naming-conventions",
    "discover-coding-conventions",
    "discover-architecture-boundaries",
    "discover-pr-style",
    "discover-pr-knowledge",
];

const PR_SKILLS: &[&str] = &[
    "discover-testing-strategy",
    "discover-naming-conventions",
    "discover-coding-conventions",
    "discover-architecture-boundaries",
    "discover-glossary",
    "pr-style-profile",
    "pr-comment-knowledge",
];

fn client_file(relative: &str) -> String {
    std::fs::read_to_string(devboard_root().join(relative))
        .unwrap_or_else(|error| panic!("{relative} is readable: {error}"))
}

fn stage_directory(repo: &Path, label: &str) -> PathBuf {
    let staging = repo.join(".omp/discover/staging").join(label);
    std::fs::create_dir_all(&staging).expect("a staging directory");
    staging
}

fn publish_directory(repo: &Path, staging: &Path, agent: &str) {
    let facts = devboard::discover_mode::host_facts(repo);
    devboard::discover_mode::publish_agent_staged(
        repo,
        &format!("run-{}", std::process::id()),
        &facts,
        staging,
        "fixture-host",
        agent,
    )
    .unwrap_or_else(|error| panic!("{agent} publishes: {error}"));
}

fn stage_knowledge(
    repo: &Path,
    label: &str,
    count: u64,
    pull_requests: &[i64],
    rules: &[&str],
    pitfalls: &[&str],
    open: &[&str],
) -> PathBuf {
    let staging = stage_directory(repo, label);
    let items: Vec<Value> = pull_requests
        .iter()
        .map(|number| json!({"number": number, "title": format!("PR {number}")}))
        .collect();
    write(
        &staging.join("pr-comment-knowledge.json"),
        &serde_json::to_string_pretty(&json!({
            "schemaVersion": 1,
            "requestedCount": count,
            "pullRequests": items,
            "rules": rules,
            "pitfalls": pitfalls,
            "open": open,
        }))
        .expect("the knowledge document is JSON"),
    );
    staging
}

fn publish_knowledge(repo: &Path, staging: &Path) -> Value {
    publish_directory(repo, staging, "discover-pr-knowledge");
    std::fs::read_to_string(repo.join(".omp/discover/pr-comment-knowledge.json"))
        .map(|text| serde_json::from_str(&text).expect("the published knowledge is JSON"))
        .expect("the published knowledge exists")
}

fn knowledge_numbers(document: &Value, key: &str) -> Vec<i64> {
    document[key]
        .as_array()
        .expect("a number list")
        .iter()
        .map(|number| number.as_i64().expect("a pull-request number"))
        .collect()
}

#[test]
fn discover_pr_agents_replace_contribution() {
    let agent_ids: Vec<&str> = devboard::discover_mode::DISCOVER_AGENTS
        .iter()
        .map(|agent| agent.id)
        .collect();
    assert_eq!(agent_ids, PR_AGENT_IDS);
    assert_eq!(devboard::discover_mode::DISCOVER_RUN_ORDER, PR_RUN_ORDER);
    assert_eq!(devboard::discover_mode::DISCOVER_SKILLS, PR_SKILLS);

    let format = client_file("client/lib/discover-format.ts");
    for section in ["overview", "glossary", "pr-style", "pr-comment-knowledge"] {
        assert!(
            format.contains(&format!("id: \"{section}\"")),
            "the section tab {section} is registered"
        );
    }
    for skill in PR_SKILLS {
        assert!(
            format.contains(&format!("\"{skill}\"")),
            "the skill tab {skill} is registered"
        );
    }
    let registry = client_file("lib/agent-registry.ts");
    for agent in PR_AGENT_IDS {
        assert!(
            registry.contains(&format!("\"{agent}\"")),
            "the registry lists {agent}"
        );
    }
    for forbidden in [
        "DiscoverContribution",
        "contribution-skill",
        "Contribution Agent",
        "data-tab=\"contribution\"",
        "discover_contribution_stage",
    ] {
        let mut roots = vec!["client/lib".to_string(), "contract".to_string()];
        roots.push("lib/agent-registry.ts".to_string());
        for root in roots {
            let path = devboard_root().join(&root);
            if path.is_file() {
                assert!(
                    !std::fs::read_to_string(&path)
                        .expect("a readable file")
                        .contains(forbidden),
                    "{root} still carries {forbidden}"
                );
                continue;
            }
            let mut stack = vec![path];
            while let Some(directory) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        if path.file_name().is_none_or(|name| name != "node_modules") {
                            stack.push(path);
                        }
                        continue;
                    }
                    if path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().ends_with(".test.ts"))
                    {
                        continue;
                    }
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    assert!(
                        !text.contains(forbidden),
                        "{} still carries {forbidden}",
                        path.display()
                    );
                }
            }
        }
    }
}

#[test]
fn pr_comment_knowledge_is_incremental() {
    let scratch = Scratch::new("pr-knowledge");
    let repo = fixture_repo(&scratch, "repo", false);

    let first = stage_knowledge(
        &repo,
        "run-1",
        3,
        &[12, 11, 10],
        &["Treat an empty order total as zero, never as a missing value."],
        &["A missing total is not the same as a zero total."],
        &[],
    );
    let document = publish_knowledge(&repo, &first);
    assert_eq!(document["requestedCount"], json!(3));
    assert_eq!(document["selection"], json!({"kind": "newest", "count": 3}));
    assert_eq!(knowledge_numbers(&document, "processed"), vec![10, 11, 12]);
    assert_eq!(document["reviewedRange"], json!({"from": 10, "to": 12}));
    assert_eq!(
        document["rules"],
        json!(["Treat an empty order total as zero, never as a missing value."])
    );

    let second = stage_knowledge(
        &repo,
        "run-2",
        3,
        &[13, 12, 11, 10],
        &[
            "Treat an empty order total as zero, never as a missing value.",
            "Reject a blank option before it reaches the order.",
        ],
        &["A missing total is not the same as a zero total."],
        &[],
    );
    let document = publish_knowledge(&repo, &second);
    assert_eq!(
        knowledge_numbers(&document, "processed"),
        vec![10, 11, 12, 13]
    );
    assert_eq!(document["reviewedRange"], json!({"from": 10, "to": 13}));
    assert_eq!(
        document["rules"],
        json!([
            "Treat an empty order total as zero, never as a missing value.",
            "Reject a blank option before it reaches the order."
        ]),
        "the second slice adds only the new fact"
    );

    let third = stage_knowledge(
        &repo,
        "run-3",
        3,
        &[13, 12, 11, 10],
        &[
            "Treat an empty order total as zero, never as a missing value.",
            "Reject a blank option before it reaches the order.",
        ],
        &["A missing total is not the same as a zero total."],
        &[],
    );
    let before: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".omp/discover/pr-comment-knowledge.json"))
            .expect("the second document"),
    )
    .expect("the second document is JSON");
    let document = publish_knowledge(&repo, &third);
    let after: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".omp/discover/pr-comment-knowledge.json"))
            .expect("the third document"),
    )
    .expect("the third document is JSON");
    let without_freshness = |mut document: Value| {
        document
            .as_object_mut()
            .expect("a document")
            .remove("freshness");
        document
    };
    assert_eq!(
        without_freshness(before),
        without_freshness(after),
        "an identical rerun adds nothing"
    );
    assert_eq!(document["rules"].as_array().unwrap().len(), 2);
    assert_eq!(
        document["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|fact| {
                fact.as_str()
                    == Some("Treat an empty order total as zero, never as a missing value.")
            })
            .count(),
        1,
        "no fact is duplicated"
    );

    let all = stage_knowledge(
        &repo,
        "run-4",
        0,
        &[15, 14, 13, 12, 11, 10],
        &[
            "Treat an empty order total as zero, never as a missing value.",
            "Reject a blank option before it reaches the order.",
        ],
        &["A missing total is not the same as a zero total."],
        &[],
    );
    let document = publish_knowledge(&repo, &all);
    assert_eq!(
        knowledge_numbers(&document, "processed"),
        vec![10, 11, 12, 13, 14, 15],
        "count 0 processes all history"
    );
    assert_eq!(document["selection"], json!({"kind": "all", "count": 0}));

    let selection_scratch = Scratch::new("pr-knowledge-count");
    let selection_repo = fixture_repo(&selection_scratch, "repo", false);
    let newest = stage_knowledge(
        &selection_repo,
        "run-newest",
        3,
        &[20, 19, 18, 17, 16],
        &["Reject a blank option before it reaches the order."],
        &[],
        &[],
    );
    let document = publish_knowledge(&selection_repo, &newest);
    assert_eq!(
        knowledge_numbers(&document, "processed"),
        vec![18, 19, 20],
        "count 3 processes only the newest three"
    );
    assert_eq!(document["reviewedRange"], json!({"from": 18, "to": 20}));
}

#[test]
fn pr_style_reuses_the_analyzer_profile() {
    let scratch = Scratch::new("pr-style");
    let repo = fixture_repo(&scratch, "repo", false);
    for (subject, body) in [
        (
            "feat(orders): keep empty totals at zero (#12)",
            "## Summary\n- Return zero for an empty order.",
        ),
        (
            "fix(orders): reject a blank option (#11)",
            "## Summary\n- Reject a blank option.",
        ),
        (
            "chore(ci): cache the test job (#10)",
            "## Summary\n- Cache the test job.",
        ),
    ] {
        git(
            &repo,
            &[
                "-c",
                "user.name=PR Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                subject,
                "-m",
                body,
            ],
        );
    }
    let output = ProcessCommand::new(env!("CARGO_BIN_EXE_devboard"))
        .args([
            "pr-style",
            "--repo",
            &repo.to_string_lossy(),
            "--limit",
            "25",
            "--json",
        ])
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .output()
        .expect("the analyzer runs");
    assert!(
        output.status.success(),
        "the analyzer prints a profile: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let document: Value =
        serde_json::from_slice(&output.stdout).expect("the analyzer output is JSON");
    assert_eq!(document["schemaVersion"], json!(1));
    assert_eq!(document["name"], json!("pr-style-profile"));
    let facts = document["facts"].clone();
    assert!(!facts["exemplars"].as_array().unwrap().is_empty());

    let staging = stage_directory(&repo, "pr-style-run");
    write(
        &staging.join("pr-style.json"),
        &serde_json::to_string_pretty(&json!({
            "schemaVersion": 1,
            "description": document["description"],
            "body": document["body"],
            "facts": facts,
        }))
        .expect("the staged profile is JSON"),
    );
    let description = document["description"].as_str().expect("a description");
    let body = document["body"].as_str().expect("a body");
    let expected_skill =
        devboard::discover_mode::discover_skill_text("pr-style-profile", description, body);
    write(
        &staging.join("skills/pr-style-profile/SKILL.md"),
        &expected_skill,
    );
    publish_directory(&repo, &staging, "discover-pr-style");

    let published: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".omp/discover/pr-style.json"))
            .expect("the profile publishes"),
    )
    .expect("the published profile is JSON");
    assert_eq!(
        published["facts"], facts,
        "publication copies the analyzer facts without recomputing a statistic"
    );
    assert_eq!(published["description"], json!(description));
    assert_eq!(published["body"], json!(body));
    let skill = std::fs::read_to_string(repo.join(".omp/skills/pr-style-profile/SKILL.md"))
        .expect("the skill publishes");
    assert_eq!(
        skill, expected_skill,
        "the skill bytes are the analyzer body under the managed frontmatter"
    );
}

#[test]
fn publish_removes_contribution_artifacts() {
    let scratch = Scratch::new("contribution-cleanup");
    let repo = fixture_repo(&scratch, "repo", false);
    write(
        &repo.join(".omp/discover/contribution.json"),
        "{\"schemaVersion\":1}\n",
    );
    write(
        &repo.join(".omp/skills/discover-contribution/SKILL.md"),
        "---\nname: discover-contribution\ndescription: The retired agent.\nmetadata:\n  devboard-managed: \"true\"\n  devboard-family: \"discover\"\n  devboard-skill: contribution\n---\n\n# Contribution\n\n- Retired.\n",
    );
    write(
        &repo.join(".omp/discover/manifest.json"),
        &serde_json::to_string_pretty(&json!({
            "schemaVersion": 1,
            "fingerprint": "fingerprint",
            "publishedAt": "2026-01-01T00:00:00Z",
            "runId": "old",
            "sheetDigest": Value::Null,
            "glossaryDigests": {},
            "skills": [{"name": "discover-contribution", "baselineHash": "x", "currentHash": "x", "state": "generated"}],
            "paths": {
                "manifest": ".omp/discover/manifest.json",
                "sheet": ".omp/discover/sheet.json",
                "decisions": ".omp/discover/decisions.json",
                "glossaries": [],
                "contribution": ".omp/discover/contribution.json",
            },
        }))
        .unwrap(),
    );
    let staging = stage_directory(&repo, "cleanup");
    write(
        &staging.join("skills/discover-testing-strategy/SKILL.md"),
        "---\nname: discover-testing-strategy\ndescription: Keep test evidence.\nmetadata:\n  devboard-managed: \"true\"\n  devboard-family: \"discover\"\n  devboard-skill: testing-strategy\n---\n\n# Testing\n\n- Run the suite before review.\n",
    );
    publish_directory(&repo, &staging, "discover-testing-strategy");

    assert!(
        !repo.join(".omp/discover/contribution.json").exists(),
        "the retired artifact is removed"
    );
    assert!(
        !repo
            .join(".omp/skills/discover-contribution/SKILL.md")
            .exists(),
        "the managed retired skill is removed"
    );
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".omp/discover/manifest.json")).unwrap(),
    )
    .unwrap();
    assert!(
        manifest["paths"].get("contribution").is_none(),
        "the manifest loses the retired path"
    );
    assert!(
        !std::fs::read_to_string(repo.join(".omp/discover/manifest.json"))
            .unwrap()
            .contains("discover-contribution"),
        "no published entry names the retired skill"
    );

    let unmarked_scratch = Scratch::new("contribution-unmarked");
    let unmarked_repo = fixture_repo(&unmarked_scratch, "repo", false);
    write(
        &unmarked_repo.join(".omp/discover/contribution.json"),
        "{\"schemaVersion\":1}\n",
    );
    write(
        &unmarked_repo.join(".omp/skills/discover-contribution/SKILL.md"),
        "---\nname: discover-contribution\ndescription: The host's own skill.\n---\n\n# Host contribution\n\n- Keep it.\n",
    );
    let staging = stage_directory(&unmarked_repo, "cleanup");
    write(
        &staging.join("skills/discover-testing-strategy/SKILL.md"),
        "---\nname: discover-testing-strategy\ndescription: Keep test evidence.\nmetadata:\n  devboard-managed: \"true\"\n  devboard-family: \"discover\"\n  devboard-skill: testing-strategy\n---\n\n# Testing\n\n- Run the suite before review.\n",
    );
    publish_directory(&unmarked_repo, &staging, "discover-testing-strategy");
    assert!(
        unmarked_repo
            .join(".omp/skills/discover-contribution/SKILL.md")
            .exists(),
        "an unmarked host skill survives"
    );
    assert!(
        !unmarked_repo
            .join(".omp/discover/contribution.json")
            .exists(),
        "the retired artifact is removed beside an unmarked skill"
    );
}
