//! The Release Flow worker: one full cycle over a fixture checkout, its static
//! rule finding, its measured dominant stage, the eight-rule skill table, the
//! measured thresholds, the GitLab fallback, the no-surface skip, the title
//! guard, both caps, the preflight refusals, the bounded request and activity,
//! a checkout the cycle never writes, and single flight per checkout.
//!
//! Every forge, run reader, and agent is injected, so no test contacts a
//! network.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use devboard::workers::api_standards as api;
use devboard::workers::release_flow as rf;

const VERSION: &str = "test";

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    state_dir: PathBuf,
    bin: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let index = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("the crate sits inside the harness")
            .join(".test-tmp")
            .join(format!(
                "release-flow-{label}-{}-{index}",
                std::process::id()
            ));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        let state_dir = repo.join(".devboard").join(".tmp").join("state");
        let bin = root.join("bin");
        let home = root.join("home");
        std::fs::create_dir_all(&state_dir).expect("a fixture state directory");
        std::fs::create_dir_all(&bin).expect("a fixture bin directory");
        std::fs::create_dir_all(&home).expect("a fixture home directory");
        std::fs::create_dir_all(repo.join(".devboard")).expect("a harness directory");
        std::fs::write(repo.join(".gitignore"), "/.devboard/\n").expect("a gitignore");
        let fixture = Self {
            root,
            repo,
            state_dir,
            bin,
            home,
        };
        fixture.command();
        fixture.skill();
        git(&fixture.repo, &["init", "--quiet"]);
        fixture.git("config", &["user.email", "fixture@example.test"]);
        fixture.git("config", &["user.name", "Fixture"]);
        fixture.commit("fixture");
        fixture
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.repo.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a fixture directory");
        }
        std::fs::write(path, text).expect("a fixture file");
    }

    fn git(&self, name: &str, args: &[&str]) {
        let mut all = vec![name];
        all.extend(args.iter().copied());
        git(&self.repo, &all);
    }

    fn commit(&self, message: &str) {
        self.git("add", &["--all"]);
        self.git("commit", &["--quiet", "-m", message]);
    }

    fn skill(&self) {
        self.write(
            ".omp/skills/devboard-release-flow/SKILL.md",
            &canonical_skill(),
        );
    }

    fn command(&self) {
        self.write(
            ".omp/commands/background-agent-release-flow.md",
            "Read the release-flow prompt.\n",
        );
    }

    fn binaries(&self) {
        for name in ["omp", "gh", "git"] {
            let path = self.bin.join(name);
            std::fs::write(&path, "#!/bin/sh\n").expect("a fixture executable");
        }
    }

    fn environment(&self) -> HashMap<String, String> {
        HashMap::from([
            ("PATH".to_string(), self.bin.to_string_lossy().into_owned()),
            ("HOME".to_string(), self.home.to_string_lossy().into_owned()),
        ])
    }

    fn release_surface(&self) {
        self.write(
            ".github/workflows/ci.yml",
            "name: ci\non: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: make\n",
        );
        self.write(
            "package.json",
            "{\n  \"scripts\": {\n    \"build\": \"tsc\"\n  }\n}\n",
        );
    }

    fn head(&self) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn status(&self) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["status", "--porcelain"])
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn canonical_skill() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../omp/skills/devboard-release-flow/SKILL.md");
    std::fs::read_to_string(path).expect("the shipped release-flow skill")
}

fn github_remote() -> devboard::forge::ForgeRemote {
    devboard::forge::ForgeRemote {
        forge: devboard::forge::Forge::GitHub,
        host: "github.com".to_string(),
        project: "acme/fixture".to_string(),
        origin_url: None,
    }
}

fn gitlab_remote() -> devboard::forge::ForgeRemote {
    devboard::forge::ForgeRemote {
        forge: devboard::forge::Forge::GitLab,
        host: "gitlab.example".to_string(),
        project: "acme/fixture".to_string(),
        origin_url: None,
    }
}

type PeerAction =
    Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

struct FakePeer {
    action: PeerAction,
}

impl api::Peer for FakePeer {
    fn run(&self, prompt: String) -> api::PeerRunFuture<'_> {
        (self.action)(prompt)
    }

    fn close(&self) {}
}

fn fake_connect(
    action: impl Fn(String) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
        + Send
        + Sync
        + 'static,
) -> api::ConnectFn {
    let action = Arc::new(action);
    Arc::new(move |_options| {
        let action = Arc::clone(&action);
        Box::pin(async move { Ok(Arc::new(FakePeer { action }) as Arc<dyn api::Peer>) })
            as api::PeerConnectFuture
    })
}

fn prompt_directory(prompt: &str, prefix: &str) -> PathBuf {
    PathBuf::from(prompt.trim_start_matches(prefix).trim())
}

fn request_of(directory: &Path) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(directory.join("request.json")).expect("a request"),
    )
    .expect("request JSON")
}

fn write_tool_record(directory: &Path, number: i64, title: &str) {
    let path = directory.join("tool-log.jsonl");
    let line = json!({
        "tool": "issue_create",
        "ok": true,
        "value": {"number": number, "title": title},
    });
    std::fs::write(path, format!("{line}\n")).expect("a tool record");
}

fn write_tool_failure(directory: &Path, detail: &str) {
    let path = directory.join("tool-log.jsonl");
    let line = json!({
        "tool": "issue_create",
        "ok": false,
        "error": detail,
    });
    std::fs::write(path, format!("{line}\n")).expect("a tool record");
}

#[derive(Default)]
struct ReleaseForge {
    issues: Mutex<Vec<rf::ForgeIssue>>,
    open_title_calls: AtomicU64,
}

impl rf::ForgeClient for ReleaseForge {
    fn list_issues(&self) -> rf::ForgeFuture<'_, Vec<rf::ForgeIssue>> {
        Box::pin(async move { Ok(self.issues.lock().expect("the fake").clone()) })
    }

    fn list_open_issue_titles(&self) -> rf::ForgeFuture<'_, Vec<String>> {
        self.open_title_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(self
                .issues
                .lock()
                .expect("the fake")
                .iter()
                .filter(|issue| issue.state == "open")
                .map(|issue| issue.title.clone())
                .collect())
        })
    }
}

#[derive(Default)]
struct FixedHistory {
    observations: Vec<rf::CiObservation>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl rf::HistoryClient for FixedHistory {
    fn observations<'a>(&'a self, workflow_paths: &'a [String]) -> rf::HistoryFuture<'a> {
        Box::pin(async move {
            self.calls
                .lock()
                .expect("the fake")
                .push(workflow_paths.to_vec());
            Ok(rf::HistoryRead {
                observations: self.observations.clone(),
                unread: Vec::new(),
            })
        })
    }
}

fn worker(
    fixture: &Fixture,
    forge: Arc<ReleaseForge>,
    history: Arc<FixedHistory>,
    remote: devboard::forge::ForgeRemote,
    connect: api::ConnectFn,
) -> Arc<rf::Worker> {
    let mut options = rf::WorkerOptions::new(&fixture.repo, &fixture.state_dir);
    options.harness_version = Some(VERSION.to_string());
    options.sync_ms = Some(60_000);
    options.cadence_ms = Some(60 * 60_000);
    options.manual_cycles = true;
    options.connect = Some(connect);
    options.forge = Some(forge as Arc<dyn rf::ForgeClient>);
    options.history = Some(history as Arc<dyn rf::HistoryClient>);
    options.remote = Some(remote);
    options.environment = fixture.environment();
    rf::Worker::new(options)
}

fn rule_directive(id: &str) -> String {
    rf::canonical_rules()
        .into_iter()
        .find(|rule| rule.id == id)
        .expect("a canonical rule")
        .directive
}

fn static_body(rule_id: &str, path: &str, lines: &str, quote: &str) -> String {
    let rule = rf::canonical_rules()
        .into_iter()
        .find(|rule| rule.id == rule_id);
    let level = rule
        .as_ref()
        .map(|rule| rule.level.clone())
        .unwrap_or_else(|| "MUST".to_string());
    let directive = rule
        .map(|rule| rule.directive)
        .unwrap_or_else(|| "An unpublished rule.".to_string());
    [
        "## Category".to_string(),
        String::new(),
        rule_id.to_string(),
        String::new(),
        "## Rule".to_string(),
        String::new(),
        format!("{rule_id} {level} — {directive}"),
        String::new(),
        "## Skill".to_string(),
        String::new(),
        rf::SKILL_PATH.to_string(),
        String::new(),
        "## Finding".to_string(),
        String::new(),
        "The release ignores the declared package cache.".to_string(),
        String::new(),
        "## Evidence".to_string(),
        String::new(),
        format!("- `{path}:{lines}`"),
        format!("  > {quote}"),
        String::new(),
        "## Target".to_string(),
        String::new(),
        "- The release reuses the declared package cache.".to_string(),
        String::new(),
    ]
    .join("\n")
}

fn measured_body(entry: &Value, target: u64) -> String {
    let field = |name: &str| -> String {
        match entry.get(name) {
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        }
    };
    [
        "## Category".to_string(),
        String::new(),
        "dominant-stage".to_string(),
        String::new(),
        "## Run".to_string(),
        String::new(),
        format!("- forge: {}", field("forge")),
        format!("- workflow: {}", field("workflow")),
        format!("- workflowPath: {}", field("workflowPath")),
        format!("- runId: {}", field("runId")),
        format!("- runUrl: {}", field("runUrl")),
        format!("- job: {}", field("job")),
        format!("- startedAt: {}", field("startedAt")),
        format!("- completedAt: {}", field("completedAt")),
        format!("- durationSeconds: {}", field("durationSeconds")),
        format!("- runDurationSeconds: {}", field("runDurationSeconds")),
        format!("- share: {}", field("share")),
        String::new(),
        "## Skill".to_string(),
        String::new(),
        rf::SKILL_PATH.to_string(),
        String::new(),
        "## Finding".to_string(),
        String::new(),
        "The build job dominates the run.".to_string(),
        String::new(),
        "## Target".to_string(),
        String::new(),
        format!("- targetSeconds: {target}"),
        "- The build job finishes inside the target.".to_string(),
        String::new(),
    ]
    .join("\n")
}

fn observation() -> rf::CiObservation {
    rf::CiObservation {
        forge: "github".to_string(),
        workflow: "ci".to_string(),
        workflow_path: ".github/workflows/ci.yml".to_string(),
        run_id: 4242,
        run_url: "https://github.com/acme/fixture/actions/runs/4242".to_string(),
        job: "build".to_string(),
        started_at: "2026-01-01T00:00:00.000Z".to_string(),
        completed_at: "2026-01-01T00:02:00.000Z".to_string(),
        run_started_at: "2026-01-01T00:00:00.000Z".to_string(),
        run_completed_at: "2026-01-01T00:03:20.000Z".to_string(),
    }
}

fn skill_rules(fixture: &Fixture) -> Vec<rf::Rule> {
    rf::read_skill_rules(&fixture.repo, rf::SKILL_PATH).expect("the fixture skill")
}

#[tokio::test]
async fn release_flow_files_one_proven_static_rule_issue() {
    let fixture = Fixture::new("static");
    fixture.release_surface();
    fixture.commit("surface");
    let forge = Arc::new(ReleaseForge::default());
    let history = Arc::new(FixedHistory::default());
    let forge_for_peer = Arc::clone(&forge);
    let history_for_peer = Arc::clone(&history);
    let connect = fake_connect(move |prompt| {
        let forge = Arc::clone(&forge_for_peer);
        let history = Arc::clone(&history_for_peer);
        Box::pin(async move {
            let directory = prompt_directory(&prompt, "/background-agent-release-flow ");
            let request = request_of(&directory);
            assert_eq!(request["surface"], "release-flow");
            assert_eq!(request["forge"], "github");
            assert_eq!(request["skillPath"], rf::SKILL_PATH);
            assert_eq!(request["issueRoom"], 5);
            assert_eq!(request["maxPerHour"], 10);
            assert_eq!(request["maxPending"], 5);
            let rules = request["rules"].as_array().expect("rules");
            assert_eq!(rules.len(), 8);
            assert_eq!(rules[0]["id"], "RF-1");
            assert_eq!(rules[7]["level"], "SHOULD");
            assert_eq!(
                history.calls.lock().expect("the fake").as_slice(),
                &[vec![".github/workflows/ci.yml".to_string()]]
            );
            let inventory = request["inventory"].as_array().expect("inventory");
            assert!(inventory.iter().any(|entry| entry["kind"] == "ci-workflow"
                && entry["path"] == ".github/workflows/ci.yml"));
            assert!(inventory
                .iter()
                .any(|entry| entry["kind"] == "build-manifest" && entry["path"] == "package.json"));
            assert_eq!(request["history"]["available"], true);
            assert!(request["history"]["reason"].is_null());
            assert_eq!(request["measuredJobs"].as_array().expect("jobs").len(), 0);
            let title = "Reuse the declared package cache";
            let body = static_body("RF-3", "package.json", "1-5", "\"build\": \"tsc\"");
            forge.issues.lock().expect("the fake").push(rf::ForgeIssue {
                number: 7,
                title: title.to_string(),
                url: "https://forge.test/acme/fixture/issues/7".to_string(),
                state: "open".to_string(),
                created_at: "2026-01-01T00:00:00.000Z".to_string(),
                body,
                labels: vec!["release-flow".to_string()],
            });
            write_tool_record(&directory, 7, title);
            Ok(())
        })
    });
    let worker = worker(
        &fixture,
        Arc::clone(&forge),
        history,
        github_remote(),
        connect,
    );
    assert!(worker.start("acme/fixture"));
    worker.refresh().await;
    worker.begin_cycle().await;
    worker.wait_for_cycle().await;
    let state = worker.current_state();
    assert_eq!(state.lifecycle, rf::Lifecycle::Idle);
    assert_eq!(state.issues.len(), 1);
    assert_eq!(state.issues[0].number, 7);
    assert_eq!(state.issues[0].category.as_deref(), Some("RF-3"));
    let directory = rf::cycle_directory(
        &fixture.repo,
        &state.newest_cycle_id.clone().expect("a cycle"),
    );
    let activity = api::read_activity(&directory).join("\n");
    assert!(activity.contains("filed #7"), "{activity}");
    let request = request_of(&directory);
    assert!(request["knownTitles"]
        .as_array()
        .expect("known titles")
        .is_empty());
    let rules = skill_rules(&fixture);
    let filing = rf::FilingProvenance {
        title: "Reuse the declared package cache".to_string(),
        body: static_body("RF-3", "package.json", "1-5", "\"build\": \"tsc\""),
        labels: vec!["release-flow".to_string()],
    };
    assert_eq!(
        rf::verify_filing(&fixture.repo, rf::SKILL_PATH, &rules, &filing),
        rf::ProvenanceResult::Ok("RF-3".to_string())
    );
    worker.stop().await;
}

#[tokio::test]
async fn release_flow_files_one_measured_dominant_stage() {
    let fixture = Fixture::new("measured");
    fixture.release_surface();
    fixture.commit("surface");
    let forge = Arc::new(ReleaseForge::default());
    let history = Arc::new(FixedHistory {
        observations: vec![observation()],
        calls: Mutex::new(Vec::new()),
    });
    let forge_for_peer = Arc::clone(&forge);
    let history_for_peer = Arc::clone(&history);
    let connect = fake_connect(move |prompt| {
        let forge = Arc::clone(&forge_for_peer);
        let history = Arc::clone(&history_for_peer);
        Box::pin(async move {
            let directory = prompt_directory(&prompt, "/background-agent-release-flow ");
            let request = request_of(&directory);
            assert_eq!(request["history"]["available"], true);
            let jobs = request["measuredJobs"].as_array().expect("measured jobs");
            assert_eq!(jobs.len(), 1);
            let entry = &jobs[0];
            assert_eq!(entry["dominant"], true);
            assert_eq!(entry["durationSeconds"], 120);
            assert_eq!(entry["runDurationSeconds"], 200);
            assert_eq!(entry["share"], 0.6);
            assert_eq!(entry["runId"], 4242);
            assert_eq!(entry["job"], "build");
            assert_eq!(entry["workflowPath"], ".github/workflows/ci.yml");
            assert_eq!(
                history.calls.lock().expect("the fake").as_slice(),
                &[vec![".github/workflows/ci.yml".to_string()]]
            );
            let body = measured_body(entry, 96);
            forge.issues.lock().expect("the fake").push(rf::ForgeIssue {
                number: 11,
                title: "Cut the dominant build stage to 96 seconds".to_string(),
                url: "https://forge.test/acme/fixture/issues/11".to_string(),
                state: "open".to_string(),
                created_at: "2026-01-01T00:00:00.000Z".to_string(),
                body,
                labels: vec!["release-flow".to_string()],
            });
            write_tool_record(&directory, 11, "Cut the dominant build stage to 96 seconds");
            Ok(())
        })
    });
    let worker = worker(
        &fixture,
        Arc::clone(&forge),
        Arc::clone(&history),
        github_remote(),
        connect,
    );
    assert!(worker.start("acme/fixture"));
    worker.refresh().await;
    worker.begin_cycle().await;
    worker.wait_for_cycle().await;
    let state = worker.current_state();
    assert_eq!(state.issues.len(), 1);
    assert_eq!(state.issues[0].category.as_deref(), Some("dominant-stage"));
    let directory = rf::cycle_directory(
        &fixture.repo,
        &state.newest_cycle_id.clone().expect("a cycle"),
    );
    let request = request_of(&directory);
    let entry = &request["measuredJobs"].as_array().expect("jobs")[0];
    let rules = skill_rules(&fixture);
    let accepted = rf::FilingProvenance {
        title: "Cut the dominant build stage to 96 seconds".to_string(),
        body: measured_body(entry, 96),
        labels: vec!["release-flow".to_string()],
    };
    assert_eq!(
        rf::verify_filing(&fixture.repo, rf::SKILL_PATH, &rules, &accepted),
        rf::ProvenanceResult::Ok("dominant-stage".to_string())
    );
    let over = rf::FilingProvenance {
        title: "Cut the dominant build stage to 97 seconds".to_string(),
        body: measured_body(entry, 97),
        labels: vec!["release-flow".to_string()],
    };
    match rf::verify_filing(&fixture.repo, rf::SKILL_PATH, &rules, &over) {
        rf::ProvenanceResult::Problem(detail) => {
            assert!(detail.contains("over 80 percent"), "{detail}")
        }
        other => panic!("an over-80-percent target was accepted: {other:?}"),
    }
    let mut altered = entry.clone();
    altered["runId"] = json!(9999);
    let mismatched = rf::FilingProvenance {
        title: "Cut the dominant build stage to 96 seconds".to_string(),
        body: measured_body(&altered, 96),
        labels: vec!["release-flow".to_string()],
    };
    match rf::verify_filing(&fixture.repo, rf::SKILL_PATH, &rules, &mismatched) {
        rf::ProvenanceResult::Problem(detail) => {
            assert!(detail.contains("equals no dominant entry"), "{detail}")
        }
        other => panic!("a fabricated run was accepted: {other:?}"),
    }
    worker.stop().await;
}

#[test]
fn the_dominant_threshold_is_exactly_thirty_percent_and_sixty_seconds() {
    assert!(!rf::is_dominant(59, 59));
    assert!(!rf::is_dominant(59, 100));
    assert!(rf::is_dominant(60, 200));
    assert!(!rf::is_dominant(60, 201));
    assert!(!rf::is_dominant(60, 0));
    assert!(rf::is_dominant(600, 1000));
    assert!(!rf::is_dominant(600, 2001));
    let measured = rf::measure(&[observation()]);
    assert_eq!(measured[0].share, 0.6);
    assert!(measured[0].dominant);
}

#[test]
fn the_shipped_skill_publishes_exactly_the_eight_rules() {
    let fixture = Fixture::new("skill");
    let rules = skill_rules(&fixture);
    let canonical = rf::canonical_rules();
    assert_eq!(rules.len(), 8);
    assert_eq!(rules, canonical);
    assert_eq!(rules[0].id, "RF-1");
    assert_eq!(rules[7].id, "RF-8");
    let text = canonical_skill();
    let ninth = text.replace(
        "| `RF-8` | SHOULD |",
        "| `RF-9` | SHOULD | A ninth rule. |\n| `RF-8` | SHOULD |",
    );
    fixture.write(".omp/skills/devboard-release-flow/SKILL.md", &ninth);
    assert!(rf::read_skill_rules(&fixture.repo, rf::SKILL_PATH).is_err());
    let duplicate = text.replace(
        "| `RF-8` | SHOULD |",
        "| `RF-1` | MUST | An unchanged source and toolchain reuse a persistent compilation or package cache; the release does not start from an empty target tree when that cache can serve it. |\n| `RF-8` | SHOULD |",
    );
    fixture.write(".omp/skills/devboard-release-flow/SKILL.md", &duplicate);
    assert!(rf::read_skill_rules(&fixture.repo, rf::SKILL_PATH).is_err());
}

#[test]
fn a_static_filing_refuses_every_unproved_body() {
    let fixture = Fixture::new("refusals");
    fixture.write(
        "package.json",
        "{\n  \"scripts\": {\n    \"build\": \"tsc\"\n  }\n}\n",
    );
    let rules = skill_rules(&fixture);
    let labels = vec!["release-flow".to_string()];
    let verify = |body: String| {
        rf::verify_filing(
            &fixture.repo,
            rf::SKILL_PATH,
            &rules,
            &rf::FilingProvenance {
                title: "A proved release-flow finding".to_string(),
                body,
                labels: labels.clone(),
            },
        )
    };
    let good = static_body("RF-3", "package.json", "1-5", "\"build\": \"tsc\"");
    assert!(matches!(verify(good), rf::ProvenanceResult::Ok(_)));
    let unknown = static_body("RF-9", "package.json", "1-5", "\"build\": \"tsc\"");
    assert!(matches!(verify(unknown), rf::ProvenanceResult::Problem(_)));
    let reworded = static_body("RF-3", "package.json", "1-5", "\"build\": \"tsc\"")
        .replace(&rule_directive("RF-3"), "Bound every cache somehow.");
    match verify(reworded) {
        rf::ProvenanceResult::Problem(detail) => assert!(detail.contains("verbatim"), "{detail}"),
        other => panic!("a reworded directive was accepted: {other:?}"),
    }
    let outside = static_body("RF-3", "../outside.json", "1-5", "\"build\": \"tsc\"");
    assert!(matches!(verify(outside), rf::ProvenanceResult::Problem(_)));
    let past = static_body("RF-3", "package.json", "1-99", "\"build\": \"tsc\"");
    match verify(past) {
        rf::ProvenanceResult::Problem(detail) => assert!(detail.contains("runs past"), "{detail}"),
        other => panic!("an out-of-range span was accepted: {other:?}"),
    }
    let misquoted = static_body("RF-3", "package.json", "1-5", "nothing like this line");
    match verify(misquoted) {
        rf::ProvenanceResult::Problem(detail) => {
            assert!(detail.contains("not copied from those lines"), "{detail}")
        }
        other => panic!("a non-verbatim quote was accepted: {other:?}"),
    }
    let two = format!(
        "{}\n{}\n",
        static_body("RF-3", "package.json", "1-5", "\"build\": \"tsc\""),
        "A second rule, RF-5, is named here."
    );
    match verify(two) {
        rf::ProvenanceResult::Problem(detail) => assert!(detail.contains("2 rule ids"), "{detail}"),
        other => panic!("two rules were accepted: {other:?}"),
    }
}

#[tokio::test]
async fn a_gitlab_origin_records_unavailable_history_and_files_static_findings() {
    let fixture = Fixture::new("gitlab");
    fixture.release_surface();
    fixture.commit("surface");
    let forge = Arc::new(ReleaseForge::default());
    let history = Arc::new(FixedHistory::default());
    let forge_for_peer = Arc::clone(&forge);
    let history_for_peer = Arc::clone(&history);
    let connect = fake_connect(move |prompt| {
        let forge = Arc::clone(&forge_for_peer);
        let history = Arc::clone(&history_for_peer);
        Box::pin(async move {
            let directory = prompt_directory(&prompt, "/background-agent-release-flow ");
            let request = request_of(&directory);
            assert_eq!(request["history"]["available"], false);
            assert_eq!(request["history"]["reason"], "unsupported-forge");
            assert_eq!(request["measuredJobs"].as_array().expect("jobs").len(), 0);
            assert!(history.calls.lock().expect("the fake").is_empty());
            let body = static_body("RF-5", "package.json", "1-5", "\"build\": \"tsc\"");
            forge.issues.lock().expect("the fake").push(rf::ForgeIssue {
                number: 3,
                title: "Pin the build toolchain".to_string(),
                url: "https://forge.test/acme/fixture/issues/3".to_string(),
                state: "open".to_string(),
                created_at: "2026-01-01T00:00:00.000Z".to_string(),
                body,
                labels: vec!["release-flow".to_string()],
            });
            write_tool_record(&directory, 3, "Pin the build toolchain");
            Ok(())
        })
    });
    let worker = worker(
        &fixture,
        Arc::clone(&forge),
        Arc::clone(&history),
        gitlab_remote(),
        connect,
    );
    assert!(worker.start("acme/fixture"));
    worker.refresh().await;
    worker.begin_cycle().await;
    worker.wait_for_cycle().await;
    let state = worker.current_state();
    assert_eq!(state.issues.len(), 1);
    assert_eq!(state.issues[0].category.as_deref(), Some("RF-5"));
    let directory = rf::cycle_directory(
        &fixture.repo,
        &state.newest_cycle_id.clone().expect("a cycle"),
    );
    let activity = api::read_activity(&directory).join("\n");
    assert!(
        activity.contains("history unavailable: unsupported-forge"),
        "{activity}"
    );
    worker.stop().await;
}

#[tokio::test]
async fn a_repository_without_a_release_surface_records_no_release_flow_and_writes_nothing() {
    let fixture = Fixture::new("no-surface");
    fixture.write("README.md", "# Fixture\n");
    fixture.commit("readme");
    let head = fixture.head();
    let status = fixture.status();
    let forge = Arc::new(ReleaseForge::default());
    let history = Arc::new(FixedHistory::default());
    let forge_for_peer = Arc::clone(&forge);
    let connect = fake_connect(move |prompt| {
        let forge = Arc::clone(&forge_for_peer);
        Box::pin(async move {
            let directory = prompt_directory(&prompt, "/background-agent-release-flow ");
            let request = request_of(&directory);
            assert_eq!(request["inventory"].as_array().expect("inventory").len(), 0);
            assert_eq!(
                request["workflowPaths"]
                    .as_array()
                    .expect("workflows")
                    .len(),
                0
            );
            assert!(forge.issues.lock().expect("the fake").is_empty());
            Ok(())
        })
    });
    let worker = worker(
        &fixture,
        Arc::clone(&forge),
        history,
        github_remote(),
        connect,
    );
    assert!(worker.start("acme/fixture"));
    worker.refresh().await;
    worker.begin_cycle().await;
    worker.wait_for_cycle().await;
    let state = worker.current_state();
    assert_eq!(state.issues.len(), 0);
    let cycle_id = state.newest_cycle_id.clone().expect("a cycle");
    let directory = rf::cycle_directory(&fixture.repo, &cycle_id);
    let activity = api::read_activity(&directory).join("\n");
    assert!(activity.contains("no-release-flow"), "{activity}");
    assert_eq!(fixture.head(), head, "the cycle never moves HEAD");
    assert_eq!(
        fixture.status(),
        status,
        "the cycle never writes the checkout"
    );
    let request_bytes = std::fs::metadata(directory.join("request.json"))
        .expect("a request")
        .len();
    let activity_bytes = std::fs::metadata(directory.join("activity.json"))
        .expect("an activity file")
        .len();
    let state_bytes = std::fs::metadata(rf::versioned_state_path(
        &fixture.state_dir,
        &fixture.repo,
        Some(VERSION),
    ))
    .expect("the state")
    .len();
    assert!(request_bytes + activity_bytes + state_bytes <= 256 * 1024);
    worker.stop().await;
}

#[tokio::test]
async fn release_flow_skips_a_title_the_tracker_already_carries() {
    let fixture = Fixture::new("dedupe");
    fixture.release_surface();
    fixture.commit("surface");
    let forge = Arc::new(ReleaseForge::default());
    let existing = "Reuse the declared package cache";
    forge.issues.lock().expect("the fake").push(rf::ForgeIssue {
        number: 1,
        title: "  REUSE the declared   package cache ".to_string(),
        url: "https://forge.test/acme/fixture/issues/1".to_string(),
        state: "open".to_string(),
        created_at: "2025-12-31T23:59:00.000Z".to_string(),
        body: static_body("RF-3", "package.json", "1-5", "\"build\": \"tsc\""),
        labels: vec!["release-flow".to_string()],
    });
    let history = Arc::new(FixedHistory::default());
    let forge_for_peer = Arc::clone(&forge);
    let connect = fake_connect(move |prompt| {
        let forge = Arc::clone(&forge_for_peer);
        Box::pin(async move {
            let directory = prompt_directory(&prompt, "/background-agent-release-flow ");
            let request = request_of(&directory);
            let known: Vec<String> = request["knownTitles"]
                .as_array()
                .expect("known titles")
                .iter()
                .filter_map(|entry| entry.as_str().map(str::to_string))
                .collect();
            assert!(
                rf::duplicate_title(existing, &known),
                "the normalized tracker title is in knownTitles: {known:?}"
            );
            assert!(rf::duplicate_title(
                "  REUSE the declared package CACHE ",
                &known
            ));
            assert!(!rf::duplicate_title("Cut the dominant build stage", &known));
            assert_eq!(forge.issues.lock().expect("the fake").len(), 1);
            write_tool_failure(
                &directory,
                "A release-flow finding titled \"Reuse the declared package cache\" already exists; nothing was filed.",
            );
            Ok(())
        })
    });
    let worker = worker(
        &fixture,
        Arc::clone(&forge),
        history,
        github_remote(),
        connect,
    );
    assert!(worker.start("acme/fixture"));
    worker.refresh().await;
    worker.begin_cycle().await;
    worker.wait_for_cycle().await;
    let state = worker.current_state();
    assert_eq!(
        state.issues.len(),
        1,
        "the duplicate guard files nothing new"
    );
    let directory = rf::cycle_directory(
        &fixture.repo,
        &state.newest_cycle_id.clone().expect("a cycle"),
    );
    let activity = api::read_activity(&directory).join("\n");
    assert!(activity.contains("already exists"), "{activity}");
    worker.stop().await;
}

#[test]
fn the_hourly_and_pending_caps_bound_one_cycle() {
    let now = 1_800_000_000_000_i64;
    let row = |number: i64, minutes_ago: i64, state: rf::IssueState| rf::IssueRow {
        number,
        title: format!("row {number}"),
        url: String::new(),
        created_at: devboard::workers::api_standards::iso_from_millis(now - minutes_ago * 60_000),
        state,
        category: None,
    };
    let limits = rf::Limits {
        max_per_hour: Some(10),
        max_pending: Some(5),
    };
    let open_rows: Vec<rf::IssueRow> = (1..=5)
        .map(|number| row(number, 600, rf::IssueState::Pending))
        .collect();
    let capacity = rf::capacity_for(&open_rows, &limits, now);
    assert_eq!(capacity.pending_room, 0);
    assert_eq!(capacity.batch, 0);
    let ten: Vec<rf::IssueRow> = (1..=10)
        .map(|number| row(number, 30, rf::IssueState::Implemented))
        .collect();
    let capacity = rf::capacity_for(&ten, &limits, now);
    assert_eq!(capacity.window_count, 10);
    assert_eq!(capacity.hourly_room, 0);
    assert_eq!(capacity.batch, 0);
    let mixed = vec![
        row(1, 30, rf::IssueState::Implemented),
        row(2, 30, rf::IssueState::Implemented),
        row(3, 90, rf::IssueState::Pending),
        row(4, 90, rf::IssueState::Pending),
        row(5, 90, rf::IssueState::Pending),
        row(6, 90, rf::IssueState::Pending),
    ];
    let capacity = rf::capacity_for(&mixed, &limits, now);
    assert_eq!(capacity.window_count, 2);
    assert_eq!(capacity.open_count, 4);
    assert_eq!(capacity.batch, 1);
    let unlimited = rf::Limits {
        max_per_hour: None,
        max_pending: None,
    };
    let capacity = rf::capacity_for(&mixed, &unlimited, now);
    assert_eq!(capacity.batch, rf::CYCLE_ISSUE_LIMIT);
}

struct RecordingProbe {
    calls: Mutex<Vec<(String, String)>>,
    outcome: Result<(), String>,
}

impl rf::ForgeProbe for RecordingProbe {
    fn ensure_label(&self, color: &str, description: &str) -> rf::PreflightFuture<'_> {
        self.calls
            .lock()
            .expect("the probe")
            .push((color.to_string(), description.to_string()));
        let outcome = self.outcome.clone();
        Box::pin(async move { outcome })
    }
}

fn probe(outcome: Result<(), String>) -> Arc<RecordingProbe> {
    Arc::new(RecordingProbe {
        calls: Mutex::new(Vec::new()),
        outcome,
    })
}

fn preflight_options(
    fixture: &Fixture,
    remote: devboard::forge::ForgeRemote,
    probe: Arc<RecordingProbe>,
) -> rf::PreflightOptions {
    rf::PreflightOptions {
        repo_dir: fixture.repo.clone(),
        state_dir: fixture.state_dir.clone(),
        environment: fixture.environment(),
        config: rf::release_flow_config(),
        origin: Some(remote),
        probe: Some(probe as Arc<dyn rf::ForgeProbe>),
    }
}

#[tokio::test]
async fn start_preflight_refuses_every_missing_fact() {
    let fixture = Fixture::new("preflight");
    fixture.binaries();
    let recording = probe(Ok(()));
    let repository = rf::preflight_release_flow(&preflight_options(
        &fixture,
        github_remote(),
        Arc::clone(&recording),
    ))
    .await
    .expect("a complete fixture passes Start");
    assert_eq!(repository, "acme/fixture");
    assert_eq!(
        recording.calls.lock().expect("the probe").as_slice(),
        &[(
            rf::LABEL_COLOR.to_string(),
            rf::LABEL_DESCRIPTION.to_string()
        )]
    );

    let refused = probe(Err(
        "the \"release-flow\" label could not be created in acme/fixture: denied".to_string(),
    ));
    let error = rf::preflight_release_flow(&preflight_options(&fixture, github_remote(), refused))
        .await
        .expect_err("a label that cannot be created refuses Start");
    assert!(error.contains("label could not be created"), "{error}");

    let refused = probe(Err(
        "the selected account cannot write issues to acme/fixture: denied".to_string(),
    ));
    let error = rf::preflight_release_flow(&preflight_options(&fixture, github_remote(), refused))
        .await
        .expect_err("a read-only account refuses Start");
    assert!(error.contains("cannot write issues"), "{error}");

    let error =
        rf::preflight_release_flow(&preflight_options(&fixture, gitlab_remote(), probe(Ok(()))))
            .await
            .expect_err("a GitLab origin refuses Start");
    assert!(error.contains("not a GitLab one"), "{error}");

    let outside = fixture.root.join("outside-SKILL.md");
    std::fs::write(&outside, canonical_skill()).expect("an outside skill");
    let link = fixture.repo.join(rf::SKILL_PATH);
    std::fs::remove_file(&link).expect("the fixture skill");
    std::os::unix::fs::symlink(&outside, &link).expect("a symlinked skill");
    let error =
        rf::preflight_release_flow(&preflight_options(&fixture, github_remote(), probe(Ok(()))))
            .await
            .expect_err("a skill outside the checkout refuses Start");
    assert!(error.contains("resolves outside"), "{error}");
    std::fs::remove_file(&link).expect("the symlinked skill");
    let error =
        rf::preflight_release_flow(&preflight_options(&fixture, github_remote(), probe(Ok(()))))
            .await
            .expect_err("a missing skill refuses Start");
    assert!(error.contains("is not readable"), "{error}");
    fixture.skill();

    let mut commandless = preflight_options(&fixture, github_remote(), probe(Ok(())));
    std::fs::remove_file(
        fixture
            .repo
            .join(".omp/commands/background-agent-release-flow.md"),
    )
    .expect("the fixture command");
    let error = rf::preflight_release_flow(&commandless)
        .await
        .expect_err("a missing installed command refuses Start");
    assert!(error.contains("command is not installed"), "{error}");
    fixture.command();

    commandless.state_dir = fixture.root.join("state");
    let error = rf::preflight_release_flow(&commandless)
        .await
        .expect_err("a state directory outside the checkout refuses Start");
    assert!(error.contains("is not inside REPO_DIR"), "{error}");

    let mut without_omp = preflight_options(&fixture, github_remote(), probe(Ok(())));
    std::fs::remove_file(fixture.bin.join("omp")).expect("the fixture omp");
    let error = rf::preflight_release_flow(&without_omp)
        .await
        .expect_err("a missing omp refuses Start");
    assert!(error.contains("omp is not on PATH"), "{error}");
    without_omp.environment.insert(
        "PATH".to_string(),
        fixture.bin.to_string_lossy().into_owned(),
    );
    fixture.binaries();
}

#[test]
fn the_activity_and_each_cycle_json_stay_bounded() {
    let fixture = Fixture::new("bounds");
    for _index in 0..30 {
        rf::create_cycle_directory(&fixture.repo, 1_800_000_000_000).expect("a cycle directory");
    }
    let retained = std::fs::read_dir(rf::cycles_directory(&fixture.repo))
        .expect("the cycles")
        .flatten()
        .count();
    assert_eq!(retained, rf::CYCLE_KEEP);
    let mut lines: Vec<String> = Vec::new();
    for index in 0..500 {
        rf::append_activity(&mut lines, &format!("entry {index}"), false);
    }
    assert!(lines.len() <= rf::ACTIVITY_MAX_ENTRIES + 1);
    assert_eq!(lines[0], rf::ACTIVITY_TRIMMED_MARKER);
    let bytes: usize = lines.iter().map(|line| line.len()).sum();
    assert!(bytes <= rf::ACTIVITY_MAX_BYTES);
}

#[tokio::test]
async fn a_second_worker_for_the_same_checkout_refuses_to_start() {
    let fixture = Fixture::new("single-flight");
    let forge = Arc::new(ReleaseForge::default());
    let history = Arc::new(FixedHistory::default());
    let connect = fake_connect(|_prompt| Box::pin(async move { Ok(()) }));
    let first = worker(
        &fixture,
        Arc::clone(&forge),
        Arc::clone(&history),
        github_remote(),
        Arc::clone(&connect),
    );
    let second = worker(
        &fixture,
        Arc::clone(&forge),
        Arc::clone(&history),
        github_remote(),
        connect,
    );
    assert!(first.start("acme/fixture"));
    assert!(!second.start("acme/fixture"));
    let state = second.current_state();
    assert!(!state.enabled);
    first.stop().await;
    assert!(second.start("acme/fixture"));
    second.stop().await;
}

#[test]
fn the_title_guard_normalizes_case_and_whitespace() {
    assert_eq!(
        rf::normalize_title("  Reuse   THE cache "),
        "reuse the cache"
    );
    assert!(rf::duplicate_title(
        "reuse the cache",
        &["Reuse the cache".to_string()]
    ));
    assert!(!rf::duplicate_title(
        "reuse a cache",
        &["Reuse the cache".to_string()]
    ));
    let titles = rf::normalized_titles(vec![
        "B title".to_string(),
        "a  title".to_string(),
        "A title".to_string(),
    ]);
    assert_eq!(titles, vec!["a title".to_string(), "b title".to_string()]);
}

#[test]
fn a_run_section_round_trips_into_a_report() {
    let body = [
        "## Category",
        "",
        "dominant-stage",
        "",
        "## Run",
        "",
        "- forge: gitea",
        "- workflow: ci",
        "- workflowPath: .github/workflows/ci.yml",
        "- runId: 4242",
        "- runUrl: http://127.0.0.1/owner/name/actions/runs/4242",
        "- job: build",
        "- startedAt: 2026-01-01T00:00:00.000Z",
        "- completedAt: 2026-01-01T00:02:00.000Z",
        "- durationSeconds: 120",
        "- runDurationSeconds: 200",
        "- share: 0.6",
        "",
    ]
    .join("\n");
    let report = rf::RunReport::from_section(&body);
    assert!(report.is_some(), "no report: {body}");
}

#[test]
fn a_gitea_run_path_matches_the_workflow_file_it_names() {
    let run = json!({"path": "devboard-ci.yml@refs/heads/main"});
    assert!(rf::run_matches_workflow(
        devboard::forge::Forge::Gitea,
        &run,
        ".gitea/workflows/devboard-ci.yml"
    ));
    let qualified = json!({"path": ".gitea/workflows/devboard-ci.yml@refs/heads/main"});
    assert!(rf::run_matches_workflow(
        devboard::forge::Forge::Gitea,
        &qualified,
        ".gitea/workflows/devboard-ci.yml"
    ));
    let other = json!({"path": "devboard-build.yml@refs/heads/main"});
    assert!(!rf::run_matches_workflow(
        devboard::forge::Forge::Gitea,
        &other,
        ".gitea/workflows/devboard-ci.yml"
    ));
}

#[test]
fn a_github_run_path_matches_the_workflow_file_it_names() {
    let run = json!({"path": ".github/workflows/devboard-build.yml"});
    assert!(rf::run_matches_workflow(
        devboard::forge::Forge::GitHub,
        &run,
        ".github/workflows/devboard-build.yml"
    ));
    let other = json!({"path": ".github/workflows/release.yml"});
    assert!(!rf::run_matches_workflow(
        devboard::forge::Forge::GitHub,
        &other,
        ".github/workflows/devboard-build.yml"
    ));
}

#[test]
fn each_workflow_directory_names_its_forge() {
    assert_eq!(
        rf::workflow_forge(".github/workflows/release.yml"),
        Some(devboard::forge::Forge::GitHub)
    );
    assert_eq!(
        rf::workflow_forge(".gitea/workflows/devboard-ci.yml"),
        Some(devboard::forge::Forge::Gitea)
    );
    assert_eq!(
        rf::workflow_forge(".gitlab-ci.yml"),
        Some(devboard::forge::Forge::GitLab)
    );
    assert_eq!(rf::workflow_forge("scripts/release.sh"), None);
}
