//! The stdio MCP server, driven through its newline-delimited JSON-RPC loop.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use serde_json::{json, Value};

use devboard::mcp_server::{run_stdio, LiveDashboard, McpContext};

fn private_root(label: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".test-tmp")
        .join(format!("mcp-server-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a fixture root");
    root
}

fn fixture(context_label: &str) -> McpContext {
    let root = private_root(context_label);
    let repo = root.join("repo");
    let harness = repo.join(".devboard");
    let state = root.join("state");
    std::fs::create_dir_all(&repo).expect("the repo");
    // The fixture is its own repository: the status tool runs `git -C` here,
    // and without a `.git` it would walk up into the checkout the test runs
    // from and report that checkout's branch and ahead count instead.
    let initialized = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .expect("git runs");
    assert!(initialized.success(), "the fixture repo is initialized");
    std::fs::create_dir_all(&harness).expect("the harness");
    std::fs::create_dir_all(&state).expect("the state");
    std::fs::write(repo.join("GOAL.md"), "the goal").expect("the goal document");
    std::fs::write(
        harness.join("package.json"),
        r#"{"name":"fixture","version":"0.0.0","scripts":{"verify:fixture":"printf 'hello'"}}"#,
    )
    .expect("the fixture package");
    McpContext {
        repo_dir: repo.clone(),
        harness_dir: harness,
        state_dir: state.clone(),
        environment: HashMap::new(),
        dashboards: Some(Vec::new()),
    }
}

fn write_transcript(context: &McpContext) {
    let directory = context
        .state_dir
        .join("providers")
        .join("agents")
        .join("scout")
        .join("sessions");
    std::fs::create_dir_all(&directory).expect("the transcript directory");
    let cwd = context.repo_dir.to_string_lossy().replace('\\', "/");
    let lines = [
        format!(r#"{{"type":"session","id":"session-1","timestamp":"2026-01-01T00:00:00.000Z","cwd":"{cwd}"}}"#),
        r#"{"type":"title","title":"A fixture session"}"#.to_string(),
        r#"{"type":"message","timestamp":"2026-01-01T00:00:01.000Z","message":{"role":"user","content":"hello world"}}"#.to_string(),
        r#"{"type":"message","timestamp":"2026-01-01T00:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"answer"}],"usage":{"input":3,"output":4,"cacheRead":1,"cacheWrite":0,"cost":{"total":0.01}}}}"#.to_string(),
        r#"{"type":"message","timestamp":"2026-01-01T00:00:03.000Z","message":{"role":"assistant","content":[{"type":"toolCall","id":"c1","name":"bash","arguments":{"command":"ls -la"}}],"usage":{"input":1,"output":1}}}"#.to_string(),
        r#"{"type":"message","timestamp":"2026-01-01T00:00:04.000Z","message":{"role":"toolResult","toolName":"bash","toolCallId":"c1","content":"boom failure","isError":true}}"#.to_string(),
        "not json".to_string(),
    ];
    std::fs::write(directory.join("a.jsonl"), lines.join("\n")).expect("the transcript");
}

fn write_journal(context: &McpContext) {
    let path = devboard::journal::journal_file(&context.state_dir, &context.repo_dir);
    std::fs::create_dir_all(path.parent().expect("a journal parent"))
        .expect("the journal directory");
    std::fs::write(
        &path,
        concat!(
            r#"{"ts":"2026-01-01T00:00:00.000Z","kind":"activity","text":"hello journal","scope":"run-a"}"#,
            "\n",
        ),
    )
    .expect("the journal");
}

async fn drive(context: &McpContext, requests: &[Value]) -> Vec<Value> {
    let mut input = String::new();
    for request in requests {
        input.push_str(&serde_json::to_string(request).expect("a request"));
        input.push('\n');
    }
    let mut output: Vec<u8> = Vec::new();
    let mut diagnostics: Vec<u8> = Vec::new();
    run_stdio(
        context.clone(),
        input.as_bytes(),
        &mut output,
        &mut diagnostics,
    )
    .await
    .expect("the stdio loop");
    String::from_utf8_lossy(&output)
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("a JSON-RPC frame"))
        .collect()
}

fn reply(frames: &[Value], id: i64) -> &Value {
    frames
        .iter()
        .find(|frame| frame.get("id").and_then(Value::as_i64) == Some(id))
        .unwrap_or_else(|| panic!("a reply for {id}"))
}

fn tool_result(frames: &[Value], id: i64) -> Value {
    let frame = reply(frames, id);
    let text = frame["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    serde_json::from_str::<Value>(text).expect("tool JSON")
}

fn git(directory: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["-c", "user.name=Land Test"])
        .args(["-c", "user.email=land@example.test"])
        .args(["-c", "commit.gpgsign=false"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A bare origin, the integration clone beside it, and one committed worktree
/// branch the land tool can merge and push.
fn landing_fixture(label: &str) -> McpContext {
    let root = private_root(label);
    let origin = root.join("origin.git");
    let origin_text = origin.to_str().expect("a fixture path").to_string();
    git(
        &root,
        &[
            "init",
            "--quiet",
            "--bare",
            "--initial-branch=main",
            &origin_text,
        ],
    );
    let repo = root.join("repo");
    git(&root, &["clone", "--quiet", &origin_text, "repo"]);
    std::fs::write(repo.join("README.md"), "seed\n").expect("a seed file");
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "--quiet", "-m", "chore: seed"]);
    git(&repo, &["push", "--quiet", "-u", "origin", "main"]);
    let worktree = root.join("issue-1");
    let worktree_text = worktree.to_str().expect("a fixture path").to_string();
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "issue-1",
            &worktree_text,
            "main",
        ],
    );
    std::fs::write(worktree.join("change.md"), "change\n").expect("a branch file");
    git(&worktree, &["add", "change.md"]);
    git(&worktree, &["commit", "--quiet", "-m", "feat: branch"]);
    let harness = repo.join(".devboard");
    let state = root.join("state");
    std::fs::create_dir_all(&harness).expect("the harness");
    std::fs::create_dir_all(&state).expect("the state");
    McpContext {
        repo_dir: repo,
        harness_dir: harness,
        state_dir: state,
        environment: HashMap::new(),
        dashboards: Some(Vec::new()),
    }
}

#[tokio::test]
async fn the_stdio_server_answers_initialize_list_and_the_core_tools() {
    let context = fixture("core");
    write_transcript(&context);
    write_journal(&context);
    let spec_slug = "the-objective";
    let requests = vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-01-01"}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "devboard_status", "arguments": {}}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "goal_get", "arguments": {}}}),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "goal_spec_write", "arguments": {
            "objective": "The objective",
            "successCriteria": "It works",
            "verification": "Run the test",
            "boundaries": "Only this file",
            "stopConditions": "When it passes",
            "slug": spec_slug,
        }}}),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "journal_search", "arguments": {"kind": "activity"}}}),
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "agent_sessions_list", "arguments": {}}}),
        json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {"name": "agent_session_read", "arguments": {"id": "session-1"}}}),
        json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "agent_session_search", "arguments": {"query": "BOOM"}}}),
        json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": {"name": "verification_run", "arguments": {"check": "verify:fixture"}}}),
    ];
    let frames = drive(&context, &requests).await;
    assert_eq!(
        frames.len(),
        10,
        "one reply per id, notifications stay silent"
    );

    let initialize = reply(&frames, 1);
    assert_eq!(initialize["jsonrpc"], "2.0");
    assert_eq!(initialize["id"], 1);
    assert_eq!(initialize["result"]["protocolVersion"], "2025-01-01");
    assert_eq!(initialize["result"]["serverInfo"]["name"], "devboard");
    assert_eq!(
        initialize["result"]["capabilities"]["tools"]["listChanged"],
        false
    );

    assert_eq!(
        reply(&frames, 2)["result"],
        devboard::mcp::tool_list_payload(),
        "tools/list equals the one catalog"
    );

    let status = tool_result(&frames, 3);
    assert_eq!(
        status["repositoryRoot"].as_str().expect("a root"),
        context.repo_dir.to_string_lossy()
    );
    assert_eq!(
        status["stateDirectory"].as_str().expect("a state root"),
        context.state_dir.to_string_lossy()
    );
    assert_eq!(status["dashboard"], Value::Null);
    assert_eq!(status["dashboardState"], "none");
    assert_eq!(status["dashboardCandidates"], json!([]));
    assert!(status["version"].is_object());
    assert_eq!(
        status["version"]["running"],
        Value::Null,
        "no dashboard proves which version a process loaded: {status}"
    );
    assert_eq!(status["git"]["ahead"], 0);

    let goal = tool_result(&frames, 4);
    assert_eq!(goal["goal"], "the goal");
    assert_eq!(goal["truncated"], false);

    let spec = tool_result(&frames, 5);
    assert_eq!(spec["path"], ".devboard/goals/the-objective.md");
    assert_eq!(spec["slug"], "the-objective");
    let written =
        std::fs::read_to_string(context.repo_dir.join(".devboard/goals/the-objective.md"))
            .expect("the written spec");
    assert!(written.starts_with("## Objective\n\nThe objective\n\n"));
    assert!(written.contains("## Stop conditions\n\nWhen it passes\n"));
    assert!(written.ends_with("When it passes\n"), "{written:?}");
    assert!(
        !written.ends_with("\n\n"),
        "exactly one newline ends the file"
    );

    let journal = tool_result(&frames, 6);
    assert_eq!(journal["total"], 1);
    assert_eq!(journal["records"][0]["text"], "hello journal");
    assert_eq!(journal["records"][0]["scope"], "run-a");

    let sessions = tool_result(&frames, 7);
    assert_eq!(sessions["total"], 1);
    assert_eq!(sessions["sessions"][0]["id"], "session-1");
    assert_eq!(sessions["sessions"][0]["title"], "A fixture session");
    assert_eq!(sessions["sessions"][0]["messageCount"], 4);
    assert_eq!(sessions["sessions"][0]["toolErrorCount"], 1);
    assert_eq!(sessions["sessions"][0]["tokens"]["input"], 4);
    assert_eq!(sessions["sessions"][0]["tokens"]["output"], 5);
    assert_eq!(sessions["sessions"][0]["tokens"]["total"], 10);
    assert_eq!(
        sessions["sessions"][0]["relativePath"],
        "providers/agents/scout/sessions/a.jsonl"
    );

    let page = tool_result(&frames, 8);
    assert_eq!(page["id"], "session-1");
    assert_eq!(page["total"], 4);
    assert_eq!(page["messages"][0]["role"], "user");
    assert_eq!(page["messages"][1]["text"], "answer");
    assert_eq!(page["messages"][2]["toolName"], "bash");
    assert_eq!(page["messages"][3]["isError"], true);
    assert_eq!(page["malformed"], 1);
    let fingerprint = page["messages"][3]["errorFingerprint"]
        .as_str()
        .expect("a fingerprint");
    assert_eq!(fingerprint.len(), 16);

    let search = tool_result(&frames, 9);
    assert_eq!(search["truncated"], false);
    assert_eq!(search["matches"][0]["sessionId"], "session-1");
    assert_eq!(search["matches"][0]["role"], "toolResult");
    assert_eq!(search["matches"][0]["snippet"], "boom failure");

    let verification = tool_result(&frames, 10);
    assert_eq!(verification["check"], "verify:fixture");
    assert_eq!(verification["exitCode"], 0);
    assert!(verification["output"]
        .as_str()
        .expect("the captured output")
        .contains("hello"));
    assert_eq!(verification["truncated"], false);
    let log = verification["log"].as_str().expect("the log path");
    assert!(log.ends_with(".log"));
    let absolute = context.repo_dir.join(log);
    assert!(absolute.exists(), "the relative log path resolves");

    let counts = devboard::mcp::tool_invocation_counts(&context.state_dir, &context.repo_dir);
    assert_eq!(counts["devboard_status"], 1);
    assert_eq!(counts["goal_spec_write"], 1);
    assert_eq!(counts["agent_sessions_list"], 1);
    assert_eq!(counts["verification_run"], 1);
}

/// The land tool names only the branch: the server's own repository is the
/// checkout, and the returned proof carries the merged commit and the tip the
/// remote answered.
#[tokio::test]
async fn the_land_tool_lands_the_branch_and_returns_the_remote_proof() {
    let context = landing_fixture("land");
    let frames = drive(
        &context,
        &[json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "devboard_land", "arguments": {"branch": "issue-1"}},
        })],
    )
    .await;

    let landed = tool_result(&frames, 1);
    assert_eq!(landed["ok"], true);
    let merged = landed["mergedCommit"]
        .as_str()
        .expect("the merged commit")
        .to_string();
    assert_eq!(landed["remoteTip"], merged);
    assert_eq!(landed["ahead"], 0);
    assert_eq!(landed["behind"], 0);
    assert_eq!(
        landed["detail"], "landed issue-1 into main",
        "the detail is the command's first proof line"
    );

    assert_eq!(git(&context.repo_dir, &["rev-parse", "HEAD"]), merged);
    let remote = git(
        &context.repo_dir,
        &["ls-remote", "origin", "refs/heads/main"],
    );
    assert_eq!(remote.split_whitespace().next(), Some(merged.as_str()));
    assert_eq!(
        devboard::mcp::tool_invocation_counts(&context.state_dir, &context.repo_dir)
            ["devboard_land"],
        1
    );
}

/// A refused landing answers the land path's own first line as the tool error,
/// so a caller reads the cause instead of a transcript.
#[tokio::test]
async fn a_refused_landing_answers_its_first_line_as_the_tool_error() {
    let context = landing_fixture("land-refused");
    let frames = drive(
        &context,
        &[json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "devboard_land", "arguments": {"branch": "issue-absent"}},
        })],
    )
    .await;

    assert_eq!(reply(&frames, 1)["result"]["isError"], true);
    let error = tool_result(&frames, 1);
    let text = error["error"].as_str().expect("the tool error");
    assert!(
        text.starts_with("the branch issue-absent does not exist in "),
        "{text}"
    );
}

/// A credential holding a quote is JSON-escaped inside the encoded result, so
/// the redactor runs on the string leaves before encoding: both the raw and the
/// escaped form are absent and the replacement is present.
#[tokio::test]
async fn a_json_escaped_credential_is_redacted_in_tool_text() {
    let mut context = fixture("escaped-secret");
    let secret = "abc\"def-12345678";
    context.environment = HashMap::from([("GITEA_TOKEN".to_string(), secret.to_string())]);
    write_transcript(&context);
    let path = context
        .state_dir
        .join("providers")
        .join("agents")
        .join("scout")
        .join("sessions")
        .join("a.jsonl");
    let echo = json!({
        "type": "message",
        "timestamp": "2026-01-01T00:00:05.000Z",
        "message": {
            "role": "assistant",
            "content": [{"type": "text", "text": format!("token {secret} seen")}],
        },
    });
    let mut transcript = std::fs::read_to_string(&path).expect("the transcript");
    transcript.push('\n');
    transcript.push_str(&serde_json::to_string(&echo).expect("the echo line"));
    std::fs::write(&path, transcript).expect("the transcript");
    let requests = vec![json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": "agent_session_read", "arguments": {"id": "session-1"}}
    })];
    let frames = drive(&context, &requests).await;
    let encoded = reply(&frames, 1)["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text")
        .to_string();
    assert!(!encoded.contains(secret), "{encoded}");
    assert!(!encoded.contains("abc\\\"def-12345678"), "{encoded}");
    assert!(encoded.contains("token <redacted> seen"), "{encoded}");
}

/// The kinds the server validates are the kinds the reader keeps: a
/// `resource-kill` record the governor writes is findable by `journal_search`.
#[tokio::test]
async fn journal_search_finds_a_resource_kill_record() {
    let context = fixture("journal-resource-kill");
    write_journal(&context);
    let path = devboard::journal::journal_file(&context.state_dir, &context.repo_dir);
    let mut text = std::fs::read_to_string(&path).expect("the journal");
    text.push_str(
        r#"{"ts":"2026-01-01T00:00:01.000Z","kind":"resource-kill","text":"oom killed run-b","scope":"run-b"}"#,
    );
    text.push('\n');
    std::fs::write(&path, text).expect("the journal");
    let requests = vec![json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": "journal_search", "arguments": {"kind": "resource-kill"}}
    })];
    let frames = drive(&context, &requests).await;
    let journal = tool_result(&frames, 1);
    assert_eq!(journal["total"], 1, "{journal}");
    assert_eq!(journal["records"][0]["kind"], "resource-kill");
    assert_eq!(journal["records"][0]["text"], "oom killed run-b");
    assert_eq!(journal["records"][0]["scope"], "run-b");
}

/// Four peer loops write one counter at the same time: every `tools/call`
/// lands, so the shared table totals exactly the calls they sent. One lost
/// increment fails this test instead of silently under-reporting the count the
/// MCP tools panel renders.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_peers_lose_no_tool_invocation() {
    const PEERS: usize = 4;
    const CALLS_PER_PEER: usize = 10;
    let context = fixture("counter-race");
    let mut peers = Vec::new();
    for peer in 0..PEERS {
        let context = context.clone();
        peers.push(tokio::spawn(async move {
            let mut input = String::new();
            for call in 0..CALLS_PER_PEER {
                input.push_str(
                    &serde_json::to_string(&json!({
                        "jsonrpc": "2.0",
                        "id": call + 1,
                        "method": "tools/call",
                        "params": {"name": "devboard_status", "arguments": {}}
                    }))
                    .expect("a request"),
                );
                input.push('\n');
            }
            let mut output: Vec<u8> = Vec::new();
            let mut diagnostics: Vec<u8> = Vec::new();
            run_stdio(context, input.as_bytes(), &mut output, &mut diagnostics)
                .await
                .expect("the stdio loop");
            let answered = String::from_utf8_lossy(&output)
                .lines()
                .filter(|line| !line.is_empty())
                .count();
            assert_eq!(answered, CALLS_PER_PEER, "peer {peer} answered every call");
        }));
    }
    for peer in peers {
        peer.await.expect("a peer loop");
    }
    let counts = devboard::mcp::tool_invocation_counts(&context.state_dir, &context.repo_dir);
    assert_eq!(
        counts["devboard_status"],
        PEERS * CALLS_PER_PEER,
        "every concurrent tools/call increments the shared counter: {counts}"
    );
}

#[tokio::test]
async fn the_stdio_server_refuses_bad_frames_and_tool_calls() {
    let context = fixture("refusals");
    let mut input = String::from("{not json}\n");
    input.push_str(
        &serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {"name": "designmd_get_design_kit", "arguments": {}}
        }))
        .expect("a request"),
    );
    input.push('\n');
    input.push_str(
        &serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {"name": "journal_search", "arguments": {"kind": "nonsense"}}
        }))
        .expect("a request"),
    );
    input.push('\n');
    input.push_str(
        &serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 22,
            "method": "tools/call",
            "params": {"name": "goal_spec_write", "arguments": {}}
        }))
        .expect("a request"),
    );
    input.push('\n');
    input.push_str(
        &serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 23,
            "method": "notifications/unknown"
        }))
        .expect("a request"),
    );
    input.push('\n');
    input.push_str(
        &serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 24,
            "method": "not/a_method"
        }))
        .expect("a request"),
    );
    input.push('\n');
    let mut output: Vec<u8> = Vec::new();
    let mut diagnostics: Vec<u8> = Vec::new();
    run_stdio(
        context.clone(),
        input.as_bytes(),
        &mut output,
        &mut diagnostics,
    )
    .await
    .expect("the stdio loop");
    let frames: Vec<Value> = String::from_utf8_lossy(&output)
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("a frame"))
        .collect();
    assert_eq!(frames.len(), 5, "the notification produces no reply");
    assert_eq!(frames[0]["id"], Value::Null);
    assert_eq!(frames[0]["error"]["code"], -32700);
    assert_eq!(frames[0]["error"]["message"], "Parse error");

    let unknown = reply(&frames, 20);
    assert_eq!(unknown["result"]["isError"], true);
    let text = unknown["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("Unknown tool: designmd_get_design_kit"));

    let journal = reply(&frames, 21);
    assert_eq!(journal["result"]["isError"], true);
    let text = journal["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("kind must be one of: activity"));

    let missing = reply(&frames, 22);
    assert_eq!(missing["result"]["isError"], true);
    let text = missing["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("arguments.objective is required."));

    let method = reply(&frames, 24);
    assert_eq!(method["error"]["code"], -32601);
    assert_eq!(method["error"]["message"], "Method not found: not/a_method");
}

#[tokio::test]
async fn a_malformed_line_is_counted_not_guessed() {
    let context = fixture("malformed");
    write_transcript(&context);
    let frames = drive(
        &context,
        &[json!({
            "jsonrpc": "2.0",
            "id": 30,
            "method": "tools/call",
            "params": {"name": "agent_session_read", "arguments": {"id": "session-1"}}
        })],
    )
    .await;
    let page = tool_result(&frames, 30);
    assert_eq!(page["malformed"], 1);
    assert_eq!(page["truncated"], false);
    assert_eq!(page["nextOffset"], Value::Null);
    assert_eq!(page["messages"][2]["toolName"], "bash");
    assert_eq!(
        page["messages"][3]["errorFingerprint"]
            .as_str()
            .unwrap()
            .len(),
        16
    );
    let missing = drive(
        &context,
        &[json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {"name": "agent_session_read", "arguments": {"id": "nope"}}
        })],
    )
    .await;
    let frame = reply(&missing, 31);
    assert_eq!(frame["result"]["isError"], true);
    assert!(frame["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text")
        .contains("No session nope in this repository's evidence."));
}

// ---------------------------------------------------------------------------
// Watchdog deduplication records
// ---------------------------------------------------------------------------

type StubCalls = Arc<Mutex<Vec<String>>>;

/// Answers the three Gitea requests one filed candidate makes: the identity,
/// the checkout's push permission, and the created issue.
async fn stub_gitea_entry(
    State(calls): State<StubCalls>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    let host = request
        .headers()
        .get("host")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("127.0.0.1")
        .to_string();
    calls
        .lock()
        .expect("calls")
        .push(format!("{method} {path}"));
    let (status, body) = match (method.as_str(), path.as_str()) {
        ("GET", "/api/v1/user") => (200, json!({"login": "alice"}).to_string()),
        ("GET", "/api/v1/repos/owner/name") => (
            200,
            json!({"permissions": {"pull": true, "push": true, "admin": false}}).to_string(),
        ),
        ("POST", "/api/v1/repos/owner/name/issues") => (
            201,
            json!({
                "number": 101,
                "title": "[watchdog] update-error: boom",
                "html_url": format!("http://{host}/owner/name/issues/101"),
                "state": "open",
                "body": "the body",
                "labels": [],
                "created_at": "2026-01-01T00:00:00.000Z",
            })
            .to_string(),
        ),
        _ => (500, format!("unexpected {method} {path}")),
    };
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

#[tokio::test]
async fn a_dedup_run_records_the_issue_the_turn_files() {
    let calls: StubCalls = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new()
        .fallback(stub_gitea_entry)
        .with_state(calls.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("dedup-filed");
    let remote = format!("http://127.0.0.1:{port}/owner/name.git");
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&context.repo_dir)
        .args(["remote", "add", "origin", &remote])
        .status()
        .expect("git runs");
    assert!(added.success(), "the fixture origin is added");
    let run_dir = context
        .state_dir
        .join("watchdog")
        .join("runs")
        .join("cycle")
        .join("dedup");
    std::fs::create_dir_all(&run_dir).expect("the dedup run directory");
    context.environment = HashMap::from([
        ("GITEA_TOKEN".to_string(), "secret".to_string()),
        (
            "DEVBOARD_DEDUP_RUN_DIR".to_string(),
            run_dir.to_string_lossy().into_owned(),
        ),
    ]);

    let frames = drive(
        &context,
        &[
            json!({
                "jsonrpc": "2.0",
                "id": 40,
                "method": "tools/call",
                "params": {
                    "name": "issue_create",
                    "arguments": {
                        "title": "[watchdog] update-error: boom",
                        "body": "the body",
                        "fingerprint": "fp-1"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 41,
                "method": "tools/call",
                "params": {
                    "name": "issue_create",
                    "arguments": {
                        "title": "[watchdog] update-error: again",
                        "body": "the body"
                    }
                }
            }),
        ],
    )
    .await;

    let created = tool_result(&frames, 40);
    let url = format!("http://127.0.0.1:{port}/owner/name/issues/101");
    assert_eq!(created["number"], 101);
    assert_eq!(created["url"], url);

    let unattributed = reply(&frames, 41);
    assert_eq!(unattributed["result"]["isError"], true);
    assert!(unattributed["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text")
        .contains("fingerprint is required"));

    let records = devboard::workers::watchdog::read_dedup_records(&run_dir);
    assert_eq!(records.len(), 1, "one filed candidate, one record");
    assert_eq!(records[0].fingerprint, "fp-1");
    assert_eq!(records[0].action, "filed");
    assert_eq!(records[0].number, Some(101));
    assert_eq!(records[0].url.as_deref(), Some(url.as_str()));

    let posts = calls
        .lock()
        .expect("calls")
        .iter()
        .filter(|call| call.as_str() == "POST /api/v1/repos/owner/name/issues")
        .count();
    assert_eq!(posts, 1, "the refused call files nothing");
    server.abort();
}

// ---------------------------------------------------------------------------
// Filing provenance
// ---------------------------------------------------------------------------

fn naming_skill() -> String {
    [
        "# Consistent Naming",
        "",
        "## Architectural Violations",
        "",
        "- **Synonymous naming:** The same concept appears under two or more names, so a reader must learn that the names denote one thing.",
        "- **Semantic ambiguity:** One name denotes more than one concept, or its meaning depends on where it is read.",
        "- **Inconsistent vocabulary:** The same concept is named differently across layers, modules, tests, or documentation.",
        "- **Misleading naming:** A name suggests a meaning the concept does not have, such as behavior, ownership, or a scope it lacks.",
        "- **Unnecessary terminology:** A new term is introduced for a concept that already has a name, adding vocabulary without adding meaning.",
        "- **Conceptual collision:** Two distinct concepts share one name within a context, so the name no longer identifies either of them.",
        "- **Implementation-driven naming:** A concept is named after its current implementation detail (a table, a transport, a framework type, or an algorithm) instead of after the domain concept.",
        "",
    ]
    .join("\n")
}

/// A naming filing whose evidence quotes `quote` from `src/price.ts:1`.
fn naming_filing_body(quote: &str) -> String {
    let skill = naming_skill();
    let directive = skill
        .split('\n')
        .find(|line| line.starts_with("- **Synonymous naming:**"))
        .expect("a directive");
    [
        "## Category".to_string(),
        String::new(),
        "synonymous naming".to_string(),
        String::new(),
        "## Skill".to_string(),
        String::new(),
        devboard::workers::consistent_naming::consistent_naming_config().skill_document,
        String::new(),
        "## Directive".to_string(),
        String::new(),
        format!("> {directive}"),
        String::new(),
        "## Concept".to_string(),
        String::new(),
        "item price".to_string(),
        String::new(),
        "## Name in use".to_string(),
        String::new(),
        "price".to_string(),
        String::new(),
        "## Proposed name".to_string(),
        String::new(),
        "amount".to_string(),
        String::new(),
        "## Why the name is inconsistent".to_string(),
        String::new(),
        "One concept is named twice.".to_string(),
        String::new(),
        "## Rename".to_string(),
        String::new(),
        "Rename every occurrence to amount.".to_string(),
        String::new(),
        "## Evidence".to_string(),
        String::new(),
        "- `src/price.ts:1`".to_string(),
        format!("  > {quote}"),
        String::new(),
        "## Occurrences".to_string(),
        String::new(),
        "- `src/price.ts:1`".to_string(),
        String::new(),
        "## Acceptance criteria".to_string(),
        String::new(),
        "- No occurrence of price remains.".to_string(),
        String::new(),
    ]
    .join("\n")
}

fn srp_skill() -> String {
    [
        "# Single Responsibility Principle",
        "",
        "## Architectural Violations",
        "",
        "- **Mixed responsibilities:** A function, class, or module performs operations belonging to conceptually unrelated concerns.",
        "- **Divergent change:** A component requires modifications for multiple independent reasons.",
        "- **Accidental aggregation:** Unrelated functionality is grouped together for convenience rather than shared responsibility.",
        "- **Responsibility leakage:** A component implements behavior that belongs to another component's responsibility.",
        "- **Artificial fragmentation:** A cohesive responsibility is unnecessarily split into trivial components without establishing meaningful separation.",
        "",
    ]
    .join("\n")
}

/// A single-responsibility filing whose evidence quotes `quote` from
/// `src/handler.ts:1`.
fn srp_filing_body(quote: &str) -> String {
    let skill = srp_skill();
    let directive = skill
        .split('\n')
        .find(|line| line.starts_with("- **Mixed responsibilities:**"))
        .expect("a directive");
    [
        "## Category".to_string(),
        String::new(),
        "mixed-responsibilities".to_string(),
        String::new(),
        "## Component".to_string(),
        String::new(),
        "src/handler.ts — the fixture component".to_string(),
        String::new(),
        "## Skill".to_string(),
        String::new(),
        devboard::workers::single_responsibility::single_responsibility_config().skill_document,
        String::new(),
        "## Directive".to_string(),
        String::new(),
        format!("> {directive}"),
        String::new(),
        "## Why the responsibilities are mixed".to_string(),
        String::new(),
        "The fixture component parses and renders.".to_string(),
        String::new(),
        "## Evidence".to_string(),
        String::new(),
        "- `src/handler.ts:1-1`".to_string(),
        format!("  > {quote}"),
        String::new(),
        "## Refactor".to_string(),
        String::new(),
        "Move the unrelated behavior into its own component.".to_string(),
        String::new(),
        "## Acceptance criteria".to_string(),
        String::new(),
        "- The component no longer contains the moved behavior.".to_string(),
        String::new(),
    ]
    .join("\n")
}

/// Answers one filing's identity, label, tracker, and creation requests and
/// records every request it serves.
async fn stub_gitea_filing(
    State(calls): State<StubCalls>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    let host = request
        .headers()
        .get("host")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("127.0.0.1")
        .to_string();
    calls
        .lock()
        .expect("calls")
        .push(format!("{method} {path}"));
    let (status, body) = match (method.as_str(), path.as_str()) {
        ("GET", "/api/v1/user") => (200, json!({"login": "alice"}).to_string()),
        ("GET", "/api/v1/repos/owner/name") => (
            200,
            json!({"permissions": {"pull": true, "push": true, "admin": false}}).to_string(),
        ),
        ("GET", "/api/v1/repos/owner/name/labels") => (
            200,
            json!([
                {"id": 1, "name": "consistent-naming"},
                {"id": 2, "name": "single-responsibility"},
                {"id": 3, "name": "release-flow"},
            ])
            .to_string(),
        ),
        ("GET", "/api/v1/repos/owner/name/issues") => (200, "[]".to_string()),
        ("POST", "/api/v1/repos/owner/name/issues") => (
            201,
            json!({
                "number": 101,
                "title": "a filed issue",
                "html_url": format!("http://{host}/owner/name/issues/101"),
                "state": "open",
                "body": "the body",
                "labels": [],
                "created_at": "2026-01-01T00:00:00.000Z",
            })
            .to_string(),
        ),
        _ => (500, format!("unexpected {method} {path}")),
    };
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

#[tokio::test]
async fn issue_create_proves_a_filing_body_once_at_creation_time() {
    let calls: StubCalls = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new()
        .fallback(stub_gitea_filing)
        .with_state(calls.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("filing-provenance");
    std::fs::create_dir_all(
        context
            .repo_dir
            .join(".omp/skills/devboard-consistent-naming"),
    )
    .expect("the naming skill directory");
    std::fs::create_dir_all(
        context
            .repo_dir
            .join(".omp/skills/devboard-single-responsibility-principle"),
    )
    .expect("the single-responsibility skill directory");
    std::fs::write(
        context
            .repo_dir
            .join(".omp/skills/devboard-consistent-naming/SKILL.md"),
        naming_skill(),
    )
    .expect("the naming skill");
    std::fs::write(
        context
            .repo_dir
            .join(".omp/skills/devboard-single-responsibility-principle/SKILL.md"),
        srp_skill(),
    )
    .expect("the single-responsibility skill");
    std::fs::create_dir_all(context.repo_dir.join("src")).expect("the source directory");
    std::fs::write(
        context.repo_dir.join("src/price.ts"),
        "export const price = 1;\n",
    )
    .expect("the naming evidence");
    std::fs::write(
        context.repo_dir.join("src/handler.ts"),
        "export const handle = 1;\n",
    )
    .expect("the evidence");
    let remote = format!("http://127.0.0.1:{port}/owner/name.git");
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&context.repo_dir)
        .args(["remote", "add", "origin", &remote])
        .status()
        .expect("git runs");
    assert!(added.success(), "the fixture origin is added");
    context.environment = HashMap::from([("GITEA_TOKEN".to_string(), "secret".to_string())]);

    let call = |id: i64, label: &str, body: String| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "issue_create",
                "arguments": {
                    "title": "Rename price to amount",
                    "body": body,
                    "labels": [label],
                }
            }
        })
    };
    let frames = drive(
        &context,
        &[
            call(
                60,
                "consistent-naming",
                naming_filing_body("export const total = 1;"),
            ),
            call(
                61,
                "single-responsibility",
                srp_filing_body("export const handleDifferent = 1;"),
            ),
            call(
                62,
                "consistent-naming",
                naming_filing_body("export const price = 1;"),
            ),
            call(
                63,
                "single-responsibility",
                srp_filing_body("export const handle = 1;"),
            ),
        ],
    )
    .await;

    let refused_naming = reply(&frames, 60);
    assert_eq!(refused_naming["result"]["isError"], true);
    let refused_naming_text = refused_naming["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(
        refused_naming_text.contains("The consistent-naming body fails provenance"),
        "{refused_naming_text}"
    );
    assert!(
        refused_naming_text.contains("is not copied from those lines"),
        "{refused_naming_text}"
    );
    let refused_srp = reply(&frames, 61);
    assert_eq!(refused_srp["result"]["isError"], true);
    let refused_srp_text = refused_srp["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(
        refused_srp_text.contains("The single-responsibility body fails provenance"),
        "{refused_srp_text}"
    );
    assert!(
        refused_srp_text.contains("is not copied from those lines"),
        "{refused_srp_text}"
    );
    assert_eq!(tool_result(&frames, 62)["number"], 101);
    assert_eq!(tool_result(&frames, 63)["number"], 101);

    let posts = calls
        .lock()
        .expect("calls")
        .iter()
        .filter(|call| call.as_str() == "POST /api/v1/repos/owner/name/issues")
        .count();
    assert_eq!(posts, 2, "each refused body files nothing");
    server.abort();
}

/// Answers the two identity requests one Gitea read makes and refuses the
/// issue read itself the way a rejected credential does.
async fn stub_gitea_refused_read(request: axum::extract::Request) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    let (status, body) = match (method.as_str(), path.as_str()) {
        ("GET", "/api/v1/user") => (200, json!({"login": "alice"}).to_string()),
        ("GET", "/api/v1/repos/owner/name") => (
            200,
            json!({"permissions": {"pull": true, "push": false, "admin": false}}).to_string(),
        ),
        _ => (
            401,
            json!({"message": "invalid username, password or token"}).to_string(),
        ),
    };
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

#[tokio::test]
async fn a_refused_dedup_read_is_recorded_for_the_cycle() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new().fallback(stub_gitea_refused_read);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("dedup-refused-read");
    let remote = format!("http://127.0.0.1:{port}/owner/name.git");
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&context.repo_dir)
        .args(["remote", "add", "origin", &remote])
        .status()
        .expect("git runs");
    assert!(added.success(), "the fixture origin is added");
    let run_dir = context
        .state_dir
        .join("watchdog")
        .join("runs")
        .join("cycle")
        .join("dedup");
    std::fs::create_dir_all(&run_dir).expect("the dedup run directory");
    context.environment = HashMap::from([
        ("GITEA_TOKEN".to_string(), "secret".to_string()),
        (
            "DEVBOARD_DEDUP_RUN_DIR".to_string(),
            run_dir.to_string_lossy().into_owned(),
        ),
    ]);

    let frames = drive(
        &context,
        &[json!({
            "jsonrpc": "2.0",
            "id": 50,
            "method": "tools/call",
            "params": {
                "name": "issues_list",
                "arguments": {"state": "open"}
            }
        })],
    )
    .await;

    let refused = reply(&frames, 50);
    assert_eq!(refused["result"]["isError"], true);
    let text = refused["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text")
        .to_string();
    assert!(text.contains("HTTP 401"), "{text}");
    assert!(
        text.contains("Gitea list issues for owner/name failed: "),
        "the tool names the forge, the operation, and the cause: {text}"
    );

    let errors = devboard::workers::watchdog::read_dedup_errors(&run_dir);
    assert_eq!(errors.len(), 1, "the refused read is recorded once");
    assert!(
        errors[0].starts_with("issues_list: Gitea list issues for owner/name failed: GET "),
        "the record names the tool, the forge, the operation, and the request: {}",
        errors[0]
    );
    assert!(
        errors[0].contains("failed (HTTP 401): invalid username, password or token"),
        "the record carries the forge's refusal: {}",
        errors[0]
    );
    server.abort();
}

/// Delays the issue read past a deduplication deadline, so the read answers
/// with its own latency instead of the peer's client abandoning it.
async fn stub_gitea_slow_read(request: axum::extract::Request) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    if method == "GET" && path == "/api/v1/repos/owner/name/issues" {
        tokio::time::sleep(std::time::Duration::from_millis(3_000)).await;
        return axum::response::Response::builder()
            .status(200)
            .header("content-type", "application/json")
            .body(axum::body::Body::from("[]"))
            .expect("a stub response");
    }
    let (status, body) = match (method.as_str(), path.as_str()) {
        ("GET", "/api/v1/user") => (200, json!({"login": "alice"}).to_string()),
        ("GET", "/api/v1/repos/owner/name") => (
            200,
            json!({"permissions": {"pull": true, "push": false, "admin": false}}).to_string(),
        ),
        _ => (
            401,
            json!({"message": "invalid username, password or token"}).to_string(),
        ),
    };
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

#[tokio::test]
async fn a_dedup_read_that_outlives_its_deadline_answers_with_its_latency() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new().fallback(stub_gitea_slow_read);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("dedup-slow-read");
    let remote = format!("http://127.0.0.1:{port}/owner/name.git");
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&context.repo_dir)
        .args(["remote", "add", "origin", &remote])
        .status()
        .expect("git runs");
    assert!(added.success(), "the fixture origin is added");
    let run_dir = context
        .state_dir
        .join("watchdog")
        .join("runs")
        .join("cycle")
        .join("dedup");
    std::fs::create_dir_all(&run_dir).expect("the dedup run directory");
    context.environment = HashMap::from([
        ("GITEA_TOKEN".to_string(), "secret".to_string()),
        (
            "DEVBOARD_DEDUP_RUN_DIR".to_string(),
            run_dir.to_string_lossy().into_owned(),
        ),
        (
            "DEVBOARD_DEDUP_READ_DEADLINE_MS".to_string(),
            "1000".to_string(),
        ),
    ]);

    let frames = drive(
        &context,
        &[json!({
            "jsonrpc": "2.0",
            "id": 51,
            "method": "tools/call",
            "params": {
                "name": "issues_list",
                "arguments": {"state": "open"}
            }
        })],
    )
    .await;

    let slow = reply(&frames, 51);
    assert_eq!(slow["result"]["isError"], true);
    let text = slow["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text")
        .to_string();
    assert!(
        text.contains("Gitea list issues for owner/name failed: "),
        "the tool names the forge and the operation: {text}"
    );
    assert!(
        text.contains("reading the issue list timed out after 1000 ms"),
        "the read answers with the deadline it exceeded: {text}"
    );

    let errors = devboard::workers::watchdog::read_dedup_errors(&run_dir);
    assert_eq!(errors.len(), 1, "the slow read is recorded once");
    assert!(
        errors[0].starts_with("issues_list: Gitea list issues for owner/name failed: "),
        "the record names the tool, the forge, and the operation: {}",
        errors[0]
    );
    assert!(
        devboard::forge::is_forge_read_latency(&errors[0]),
        "the cycle reads this record as a slow forge, not a refusal: {}",
        errors[0]
    );
    assert!(
        devboard::workers::watchdog::read_dedup_reads(&run_dir).is_empty(),
        "a read that never answered records no open set"
    );
    server.abort();
}

/// How many issues the paged tracker below holds.
const PAGED_TRACKER_ISSUES: i64 = 260;

/// One row of the paged tracker: number `number`, created `number` minutes
/// after the epoch, so the newest row is the highest number.
fn paged_tracker_issue(number: i64) -> Value {
    json!({
        "number": number,
        "title": format!("Issue {number}"),
        "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
        "created_at": format!("2024-01-01T{:02}:{:02}:00Z", number / 60, number % 60),
        "state": "open",
        "body": format!("body {number}"),
        "labels": [],
    })
}

fn stub_query_value(query: &str, name: &str) -> String {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_string())
        .unwrap_or_default()
}

/// A Gitea tracker of `PAGED_TRACKER_ISSUES` issues that honors `limit`,
/// `page`, and the requested direction.
async fn stub_gitea_paged_tracker(
    State(calls): State<StubCalls>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let uri = request.uri().clone();
    calls
        .lock()
        .expect("calls")
        .push(format!("{method} {}", uri.path()));
    let query = uri.query().unwrap_or("").to_string();
    let (status, body) = match (method.as_str(), uri.path()) {
        ("GET", "/api/v1/user") => (200, json!({"login": "alice"}).to_string()),
        ("GET", "/api/v1/repos/owner/name") => (
            200,
            json!({"permissions": {"pull": true, "push": false, "admin": false}}).to_string(),
        ),
        ("GET", "/api/v1/repos/owner/name/issues") => {
            let page: usize = stub_query_value(&query, "page").parse().unwrap_or(1);
            let limit: usize = stub_query_value(&query, "limit").parse().unwrap_or(50);
            let mut numbers: Vec<i64> = (1..=PAGED_TRACKER_ISSUES).collect();
            if stub_query_value(&query, "direction") == "desc" {
                numbers.reverse();
            }
            let rows: Vec<Value> = numbers
                .into_iter()
                .skip((page - 1) * limit)
                .take(limit)
                .map(paged_tracker_issue)
                .collect();
            (200, Value::Array(rows).to_string())
        }
        _ => (500, format!("unexpected {method} {}", uri.path())),
    };
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

/// One `issues_list` read of a large tracker costs one newest-first page per
/// limit, and still reports the rows it returns as truncated.
#[tokio::test]
async fn issues_list_reads_one_bounded_page_from_a_large_tracker() {
    let calls: StubCalls = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new()
        .fallback(stub_gitea_paged_tracker)
        .with_state(calls.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("issues-list-bounded");
    let remote = format!("http://127.0.0.1:{port}/owner/name.git");
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&context.repo_dir)
        .args(["remote", "add", "origin", &remote])
        .status()
        .expect("git runs");
    assert!(added.success(), "the fixture origin is added");
    context.environment = HashMap::from([
        ("GITEA_TOKEN".to_string(), "secret".to_string()),
        (
            "DEVBOARD_GITEA_URL".to_string(),
            format!("http://127.0.0.1:{port}"),
        ),
    ]);

    let page_requests = || -> usize {
        calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|call| call.as_str() == "GET /api/v1/repos/owner/name/issues")
            .count()
    };

    for (id, limit) in [(60, 100usize), (61, 200usize)] {
        let frames = drive(
            &context,
            &[json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": "issues_list",
                    "arguments": {"state": "open", "limit": limit}
                }
            })],
        )
        .await;
        let listed = tool_result(&frames, id);
        let rows = listed["issues"].as_array().expect("issue rows");
        assert_eq!(rows.len(), limit, "the limit is the row count");
        assert_eq!(rows[0]["number"], PAGED_TRACKER_ISSUES);
        assert_eq!(
            rows[limit - 1]["number"],
            PAGED_TRACKER_ISSUES - limit as i64 + 1,
            "newest first across the returned rows"
        );
        assert_eq!(
            listed["truncated"], true,
            "a tracker larger than the limit is truncated"
        );
    }

    assert_eq!(
        page_requests(),
        2,
        "one newest-first page per issues_list read"
    );
    server.abort();
}

// ---------------------------------------------------------------------------
// Dashboard refusals
// ---------------------------------------------------------------------------

/// Answers a refused Issues control with the dashboard's `error` frame, an
/// accepted pause with the Issues snapshot, and a `getIssues` read with the
/// unchanged snapshot.
async fn stub_dashboard_issues_control(
    State(calls): State<StubCalls>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    calls
        .lock()
        .expect("calls")
        .push(format!("{method} {path}"));
    let (status, frames): (u16, Value) = match (method.as_str(), path.as_str()) {
        ("POST", "/issues/workers") => (
            201,
            json!([{"type": "error", "message": "No issues worker is running for this checkout."}]),
        ),
        ("PUT", "/issues/workers") => (
            200,
            json!([{"type": "error", "message": "No issues worker is running for this checkout."}]),
        ),
        ("PATCH", "/issues/workers") => (200, json!([{"type": "issuesState", "issues": []}])),
        ("GET", "/issues") => (
            200,
            json!([{"type": "issuesState", "issues": [], "worker": null}]),
        ),
        _ => (500, json!([{"type": "error", "message": "unexpected"}])),
    };
    let body = json!({"frames": frames}).to_string();
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

/// A control command the dashboard refuses with its `error` frame answers that
/// refusal, and a refused control sends no follow-up read.
#[tokio::test]
async fn a_refused_issues_control_answers_the_dashboards_error_frame() {
    let calls: StubCalls = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new()
        .fallback(stub_dashboard_issues_control)
        .with_state(calls.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("issues-refused-control");
    let repo_dir = context.repo_dir.to_string_lossy().into_owned();
    let harness = context.harness_dir.to_string_lossy().into_owned();
    let state_dir = context.state_dir.to_string_lossy().into_owned();
    context.dashboards = Some(vec![LiveDashboard {
        pid: std::process::id(),
        start_ticks: None,
        port,
        repo_dir,
        harness,
        state_dir,
    }]);

    let frames = drive(
        &context,
        &[
            json!({
                "jsonrpc": "2.0",
                "id": 70,
                "method": "tools/call",
                "params": {"name": "issues_control", "arguments": {"action": "resume"}}
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 71,
                "method": "tools/call",
                "params": {"name": "issues_control", "arguments": {"action": "start"}}
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 72,
                "method": "tools/call",
                "params": {"name": "issues_control", "arguments": {"action": "pause"}}
            }),
        ],
    )
    .await;

    for id in [70, 71] {
        let refused = reply(&frames, id);
        assert_eq!(refused["result"]["isError"], true, "call {id} is refused");
        let text = refused["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text");
        assert!(
            text.contains("No issues worker is running for this checkout."),
            "call {id} carries the dashboard's message: {text}"
        );
    }

    let accepted = tool_result(&frames, 72);
    assert_eq!(accepted["action"], "pause");
    assert_eq!(accepted["issues"]["issues"], json!([]));

    let reads = calls
        .lock()
        .expect("calls")
        .iter()
        .filter(|call| call.as_str() == "GET /issues")
        .count();
    assert_eq!(reads, 0, "a refused control sends no follow-up read");
    server.abort();
}

/// The description limit counts characters in the staging tool exactly as the
/// publication validator does: a CJK description longer than 1024 bytes stages,
/// and one character over the cap is refused in characters.
#[tokio::test]
async fn a_staged_skill_description_is_capped_in_characters() {
    let context = fixture("skill-description-cap");
    let staging = context
        .repo_dir
        .join(".omp")
        .join("codebase")
        .join("staging")
        .join("run-1");
    std::fs::create_dir_all(&staging).expect("the staging directory");
    let at_cap = "技".repeat(1024);
    assert!(at_cap.len() > 1024, "the description exceeds 1024 bytes");
    let over_cap = "技".repeat(1025);

    let frames = drive(
        &context,
        &[
            json!({
                "jsonrpc": "2.0",
                "id": 80,
                "method": "tools/call",
                "params": {
                    "name": "discover_skill_stage",
                    "arguments": {
                        "stagingDir": "run-1",
                        "name": "discover-testing-strategy",
                        "description": at_cap,
                        "body": "# Testing\n\n- Run the suite.",
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 81,
                "method": "tools/call",
                "params": {
                    "name": "discover_skill_stage",
                    "arguments": {
                        "stagingDir": "run-1",
                        "name": "discover-testing-strategy",
                        "description": over_cap,
                        "body": "# Testing\n\n- Run the suite.",
                    }
                }
            }),
        ],
    )
    .await;

    let staged = tool_result(&frames, 80);
    assert_eq!(staged["name"], "discover-testing-strategy");
    let document =
        std::fs::read_to_string(staging.join("skills/discover-testing-strategy/SKILL.md"))
            .expect("the staged skill");
    assert!(
        document.contains(&at_cap),
        "the staged skill carries the full description"
    );

    let refused = reply(&frames, 81);
    assert_eq!(refused["result"]["isError"], true);
    let message = refused["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(
        message.contains("description must be at most 1024 characters."),
        "{message}"
    );
}

/// The staging tool judges the composed skill document with the publication
/// validator before it writes, and refuses a name the running agent does not
/// own. Every refusal lands in the agent's turn and leaves nothing staged.
#[tokio::test]
async fn a_staged_skill_is_refused_exactly_as_publication_refuses_it() {
    let mut context = fixture("skill-staging-validation");
    context.environment.insert(
        devboard::codebase_mode::DISCOVER_AGENT_ENV.to_string(),
        "discover-glossary".to_string(),
    );
    let staging = context
        .repo_dir
        .join(".omp")
        .join("codebase")
        .join("staging")
        .join("run-1");
    std::fs::create_dir_all(&staging).expect("the staging directory");
    let call = |id: i64, name: &str, description: &str, body: &str| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "discover_skill_stage",
                "arguments": {
                    "stagingDir": "run-1",
                    "name": name,
                    "description": description,
                    "body": body,
                }
            }
        })
    };

    let frames = drive(
        &context,
        &[
            call(
                90,
                "discover-testing-strategy",
                "Names the testing strategy.",
                "# Testing\n\n- Run the suite.",
            ),
            call(
                91,
                "discover-glossary",
                "Names the glossary rules.",
                "# Glossary\n\nUse one term per concept.",
            ),
            call(
                92,
                "discover-glossary",
                "Names the glossary rules.",
                "# Glossary\n\n- Read /home/operator/project/file.rs before editing.",
            ),
            call(
                93,
                "discover-glossary",
                "Names the glossary rules.",
                "# Glossary\n\n- Use ghp_0123456789abcdefghij as the credential.",
            ),
        ],
    )
    .await;

    let message = |id: i64| {
        let refused = reply(&frames, id);
        assert_eq!(refused["result"]["isError"], true, "call {id} is refused");
        refused["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text")
            .to_string()
    };
    let unowned = message(90);
    assert!(
        unowned.contains(
            "the discover-glossary agent owns discover-glossary; \
             it cannot stage discover-testing-strategy."
        ),
        "{unowned}"
    );
    let paragraph = message(91);
    assert!(
        paragraph.contains(
            "skills/discover-glossary/SKILL.md: body line 4 must be an imperative bullet, \
             not a paragraph: Use one term per concept."
        ),
        "{paragraph}"
    );
    let host_path = message(92);
    assert!(
        host_path.contains("must not carry an absolute host path"),
        "{host_path}"
    );
    let secret = message(93);
    assert!(secret.contains("must not carry a secret value"), "{secret}");
    assert!(
        !staging.join("skills").exists(),
        "a refused document stages nothing"
    );

    context.environment.insert(
        devboard::codebase_mode::DISCOVER_AGENT_ENV.to_string(),
        "discover-pr-knowledge".to_string(),
    );
    let frames = drive(
        &context,
        &[
            call(
                95,
                "discover-testing-strategy",
                "Names the knowledge rules.",
                "# Knowledge\n\n- Owned by another agent.",
            ),
            call(
                96,
                "discover-glossary",
                "Names the knowledge rules.",
                "# Knowledge\n\n- Owned by another agent.",
            ),
            call(
                97,
                "pr-comment-knowledge",
                "Line one\nLine two",
                "# Knowledge\n\nA paragraph is allowed.",
            ),
        ],
    )
    .await;
    let message2 = |id: i64| {
        let refused = reply(&frames, id);
        assert_eq!(refused["result"]["isError"], true, "call {id} is refused");
        refused["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text")
            .to_string()
    };
    let unowned = message2(95);
    assert!(
        unowned.contains(
            "the discover-pr-knowledge agent owns pr-comment-knowledge; \
             it cannot stage discover-testing-strategy."
        ),
        "{unowned}"
    );
    let wrong_owner = message2(96);
    assert!(
        wrong_owner.contains("it cannot stage discover-glossary."),
        "{wrong_owner}"
    );
    let one_line = message2(97);
    assert!(
        one_line.contains("description must be one line."),
        "{one_line}"
    );
    assert!(
        !staging.join("skills").exists(),
        "a refused document stages nothing"
    );

    let frames = drive(
        &context,
        &[call(
            98,
            "pr-comment-knowledge",
            "Names the knowledge rules.",
            "# Knowledge\n\nA paragraph is allowed.\n\n- One durable fact.",
        )],
    )
    .await;
    let staged = tool_result(&frames, 98);
    assert_eq!(staged["name"], "pr-comment-knowledge");
    let document = std::fs::read_to_string(staging.join("skills/pr-comment-knowledge/SKILL.md"))
        .expect("the staged skill");
    assert!(
        document.contains("devboard-skill: pr-comment-knowledge"),
        "the staged document carries the knowledge role: {document}"
    );
    assert!(
        document.contains("A paragraph is allowed."),
        "prose is part of a knowledge skill: {document}"
    );

    let quote = "Wrote /etc/sysctl.d/99-io-tuning.conf and pasted \
                 ghp_0123456789abcdefghijklmnopqrstuvwxyz.";
    let frames = drive(
        &context,
        &[
            call(
                99,
                "pr-comment-knowledge",
                "Names the knowledge rules.",
                &format!(
                    "# Knowledge\n\nRead the facts.\n\n\
                     ## Exemplars\n\
                     > PR #42 — fix(sysctl): tune the dirty-page drop-in\n\
                     > {quote}"
                ),
            ),
            call(
                100,
                "pr-comment-knowledge",
                "Names the knowledge rules.",
                "# Knowledge\n\n- Use ghp_0123456789abcdefghijklmnopqrstuvwxyz as the \
                 credential.\n\n\
                 ## Exemplars\n\
                 > PR #42 — fix(sysctl): tune the dirty-page drop-in\n\
                 > The first body line.",
            ),
        ],
    )
    .await;
    let quoted = tool_result(&frames, 99);
    assert_eq!(quoted["name"], "pr-comment-knowledge");
    let document = std::fs::read_to_string(staging.join("skills/pr-comment-knowledge/SKILL.md"))
        .expect("the staged skill");
    assert!(
        document.contains(&format!("> {quote}")),
        "the quoted exemplar lands unchanged: {document}"
    );
    let refused_secret = reply(&frames, 100);
    assert_eq!(
        refused_secret["result"]["isError"], true,
        "an authored bullet carrying a secret is still refused"
    );
    let text = refused_secret["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("must not carry a secret value"), "{text}");
}

#[tokio::test]
async fn two_dashboards_report_ambiguous_instead_of_null() {
    let mut context = fixture("ambiguous");
    let dashboard = |pid: u32, port: u16| LiveDashboard {
        pid,
        start_ticks: None,
        port,
        repo_dir: context.repo_dir.to_string_lossy().into_owned(),
        harness: context.harness_dir.to_string_lossy().into_owned(),
        state_dir: context.state_dir.to_string_lossy().into_owned(),
    };
    context.dashboards = Some(vec![dashboard(4101, 18081), dashboard(4102, 18082)]);
    let frames = drive(
        &context,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-01-01"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "devboard_status", "arguments": {}}}),
        ],
    )
    .await;
    let status = tool_result(&frames, 2);
    assert_eq!(status["dashboard"], Value::Null);
    assert_eq!(status["dashboardState"], "ambiguous");
    assert_eq!(
        status["version"]["running"],
        Value::Null,
        "neither dashboard is live: {status}"
    );
    let candidates = status["dashboardCandidates"]
        .as_array()
        .expect("a candidate list");
    assert_eq!(candidates.len(), 2, "{status}");
    assert_eq!(candidates[0]["pid"], 4101);
    assert_eq!(candidates[0]["port"], 18081);
    assert_eq!(candidates[0]["ready"], true);
    assert_eq!(candidates[1]["pid"], 4102);
}

/// One discovered dashboard that never answers `getVersion` is `silent`: the
/// status read names its pid and port, and never lends the checkout's version
/// to a process that did not answer.
#[tokio::test]
async fn one_silent_dashboard_names_its_pid_and_port_without_a_running_version() {
    // A bound-then-released port refuses every connection, so `getVersion`
    // never answers even though the injected test seam counts the single
    // candidate ready.
    let bound = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a listener");
    let port = bound.local_addr().expect("an address").port();
    drop(bound);
    let mut context = fixture("silent");
    let pid = 4310;
    context.dashboards = Some(vec![LiveDashboard {
        pid,
        start_ticks: None,
        port,
        repo_dir: context.repo_dir.to_string_lossy().into_owned(),
        harness: context.harness_dir.to_string_lossy().into_owned(),
        state_dir: context.state_dir.to_string_lossy().into_owned(),
    }]);
    let frames = drive(
        &context,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-01-01"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "devboard_status", "arguments": {}}}),
        ],
    )
    .await;
    let status = tool_result(&frames, 2);
    assert_eq!(status["dashboardState"], "silent", "{status}");
    assert_eq!(status["dashboard"], json!({"port": port, "pid": pid}));
    let candidates = status["dashboardCandidates"]
        .as_array()
        .expect("a candidate list");
    assert_eq!(candidates.len(), 1, "{status}");
    assert_eq!(candidates[0]["pid"], pid);
    assert_eq!(candidates[0]["port"], port);
    assert_eq!(
        status["version"]["running"],
        Value::Null,
        "the checkout's version is not the silent process's: {status}"
    );
}

async fn stub_dashboard_version(_request: axum::extract::Request) -> axum::response::Response {
    let body = json!({
        "frames": [{
            "type": "versionState",
            "running": "9.9.9",
            "installed": "9.9.9",
            "latest": "9.9.9",
            "stale": false,
            "source": false,
        }],
    })
    .to_string();
    axum::response::Response::builder()
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("a stub response")
}

/// The dashboard that answers `getVersion` is `live`, and its own version is
/// the only one the status read may report as `running`.
#[tokio::test]
async fn one_answering_dashboard_reports_live_with_its_own_running_version() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new().fallback(stub_dashboard_version);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let mut context = fixture("live");
    let pid = 4311;
    context.dashboards = Some(vec![LiveDashboard {
        pid,
        start_ticks: None,
        port,
        repo_dir: context.repo_dir.to_string_lossy().into_owned(),
        harness: context.harness_dir.to_string_lossy().into_owned(),
        state_dir: context.state_dir.to_string_lossy().into_owned(),
    }]);
    let frames = drive(
        &context,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-01-01"}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "devboard_status", "arguments": {}}}),
        ],
    )
    .await;
    server.abort();
    let status = tool_result(&frames, 2);
    assert_eq!(status["dashboardState"], "live", "{status}");
    assert_eq!(status["dashboard"], json!({"port": port, "pid": pid}));
    assert_eq!(status["version"]["running"], "9.9.9");
    assert_eq!(status["version"]["installed"], "9.9.9");
    assert_eq!(status["versionState"], "latest");
}

/// `flow_checkpoint_record` writes the file count as an integer, so every
/// reader's `as_u64` extraction keeps it. A whole-valued float reaches the
/// tool through the schema's integer rule and is stored as an integer too;
/// a fractional or negative count is refused and appends nothing.
#[tokio::test]
async fn a_recorded_checkpoint_writes_its_file_count_as_an_integer() {
    let context = fixture("checkpoint-files");
    let session_directory = context.state_dir.join("flow").join("session-a");
    std::fs::create_dir_all(&session_directory).expect("the flow session directory");
    let requests = vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "flow_checkpoint_record", "arguments": {
            "sessionDir": "session-a",
            "commit": "0123456789abcdef",
            "summary": "one unit",
            "files": 2,
            "verification": "passed",
        }}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "flow_checkpoint_record", "arguments": {
            "sessionDir": "session-a",
            "commit": "fedcba9876543210",
            "summary": "a whole-valued float",
            "files": 2.0,
        }}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "flow_checkpoint_record", "arguments": {
            "sessionDir": "session-a",
            "commit": "0123456789abcdef",
            "summary": "a fractional count",
            "files": 2.5,
        }}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "flow_checkpoint_record", "arguments": {
            "sessionDir": "session-a",
            "commit": "0123456789abcdef",
            "summary": "a negative count",
            "files": -1,
        }}}),
    ];
    let frames = drive(&context, &requests).await;
    let recorded = tool_result(&frames, 1);
    assert_eq!(recorded["id"], "checkpoint-0123456", "{recorded}");
    let path = session_directory.join("checkpoints.jsonl");
    let text = std::fs::read_to_string(&path).expect("the checkpoint log");
    let lines: Vec<Value> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a checkpoint line"))
        .collect();
    assert_eq!(lines.len(), 2, "the refusals append nothing");
    for line in &lines {
        assert_eq!(line["files"], json!(2), "{line}");
        assert_eq!(line["files"].as_u64(), Some(2), "{line}");
    }

    for id in [3, 4] {
        let refused = reply(&frames, id);
        assert_eq!(refused["result"]["isError"], true, "id {id} is refused");
        let text = refused["result"]["content"][0]["text"]
            .as_str()
            .expect("tool text");
        assert!(text.contains("files"), "id {id} names the field: {text}");
    }
}

/// The checkpoint carries the check that produced its verdict: the command
/// and bounded output the agent recorded immediately before it. A verdict that
/// does not match the recorded file belongs to another unit and is not
/// attached.
#[tokio::test]
async fn a_recorded_checkpoint_carries_the_verification_it_names() {
    let context = fixture("checkpoint-verification");
    let session_directory = context.state_dir.join("flow").join("session-a");
    std::fs::create_dir_all(&session_directory).expect("the flow session directory");
    std::fs::write(
        session_directory.join("verification.json"),
        json!({
            "command": "cargo test --workspace",
            "status": "passed",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "output": "test result: ok. 1 passed; 0 failed\n",
        })
        .to_string(),
    )
    .expect("the recorded verification");
    let requests = vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "flow_checkpoint_record", "arguments": {
            "sessionDir": "session-a",
            "commit": "0123456789abcdef",
            "summary": "a verified unit",
            "verification": "passed",
        }}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "flow_checkpoint_record", "arguments": {
            "sessionDir": "session-a",
            "commit": "fedcba9876543210",
            "summary": "another unit's result",
            "verification": "failed",
        }}}),
    ];
    let frames = drive(&context, &requests).await;
    for id in [1, 2] {
        let response = reply(&frames, id);
        assert!(response.get("error").is_none(), "id {id}: {response}");
        assert_ne!(
            response["result"]["isError"],
            json!(true),
            "id {id} records: {response}"
        );
    }
    let path = session_directory.join("checkpoints.jsonl");
    let text = std::fs::read_to_string(&path).expect("the checkpoint log");
    let lines: Vec<Value> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a checkpoint line"))
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["command"], "cargo test --workspace");
    assert_eq!(lines[0]["output"], "test result: ok. 1 passed; 0 failed\n");
    assert_eq!(lines[1]["command"], "");
    assert_eq!(lines[1]["output"], "");
}

/// The PR Style tool stages the analyzer's own body. Forge links in its
/// authored tables and provenance line are Markdown, not host paths, and the
/// staging root follows the checkout the run serves.
#[tokio::test]
async fn a_pr_style_profile_with_forge_links_stages_under_its_checkout() {
    let mut context = fixture("pr-style-links");
    context.environment.insert(
        devboard::codebase_mode::DISCOVER_AGENT_ENV.to_string(),
        "discover-pr-style".to_string(),
    );
    let staging = context
        .repo_dir
        .join(".omp")
        .join("codebase")
        .join("staging")
        .join("run-1");
    std::fs::create_dir_all(&staging).expect("the staging directory");
    let body = "# Pull request style profile\n\n\
                | [#12](https://github.com/acme/repo/pull/12) | feat: one behavior |\n\
                | [#11](https://gitlab.example.test/acme/repo/-/merge_requests/11) | fix: two |\n\n\
                ## Sample\n\nThe forge is https://github.com/acme/repo.\n";
    let profile = json!({
        "description": "Author or review a pull request in acme/repo.",
        "body": body,
        "facts": {"sample": {}, "window": Value::Null, "size": {}, "title": {},
                  "description": {}, "branch": {}, "exemplars": []},
    });
    let stage = |id: i64, profile: &Value| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "discover_pr_style_stage",
                "arguments": {"stagingDir": "run-1", "profile": profile},
            }
        })
    };
    let frames = drive(&context, &[stage(120, &profile)]).await;
    let staged = tool_result(&frames, 120);
    assert_eq!(staged["name"], "pr-style-profile");
    let document: Value = serde_json::from_str(
        &std::fs::read_to_string(staging.join("pr-style.json")).expect("the staged document"),
    )
    .expect("the staged document is JSON");
    assert_eq!(document["body"], json!(body.trim()));
    let skill = std::fs::read_to_string(staging.join("skills/pr-style-profile/SKILL.md"))
        .expect("the staged skill");
    assert!(
        skill.contains("https://github.com/acme/repo/pull/12"),
        "the analyzer body stages verbatim: {skill}"
    );

    let refused_profile = json!({
        "description": "Author or review a pull request in acme/repo.",
        "body": "# Pull request style profile\n\nCopied from C:\\Users\\me\\repo.\n",
        "facts": {},
    });
    let frames = drive(&context, &[stage(121, &refused_profile)]).await;
    let refused = reply(&frames, 121);
    assert_eq!(refused["result"]["isError"], true);
    let message = refused["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(
        message.contains("must not carry an absolute host path"),
        "{message}"
    );
}

fn release_flow_skill() -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../omp/skills/devboard-release-flow/SKILL.md"),
    )
    .expect("the shipped release-flow skill")
}

fn release_flow_static_body(quote: &str) -> String {
    let rule = devboard::workers::release_flow::canonical_rules()
        .into_iter()
        .find(|rule| rule.id == "RF-3")
        .expect("the cache rule");
    [
        "## Category".to_string(),
        String::new(),
        "RF-3".to_string(),
        String::new(),
        "## Rule".to_string(),
        String::new(),
        format!("{} {} — {}", rule.id, rule.level, rule.directive),
        String::new(),
        "## Skill".to_string(),
        String::new(),
        devboard::workers::release_flow::SKILL_PATH.to_string(),
        String::new(),
        "## Finding".to_string(),
        String::new(),
        "The cache has no bound.".to_string(),
        String::new(),
        "## Evidence".to_string(),
        String::new(),
        "- `package.json:3-3`".to_string(),
        format!("  > {quote}"),
        String::new(),
        "## Target".to_string(),
        String::new(),
        "- The cache carries an age bound.".to_string(),
        String::new(),
    ]
    .join("\n")
}

fn release_flow_measured_body(entry: &Value, target: u64) -> String {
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
        devboard::workers::release_flow::SKILL_PATH.to_string(),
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

fn release_flow_dominant_entry() -> Value {
    json!({
        "forge": "gitea",
        "workflow": "ci",
        "workflowPath": ".github/workflows/ci.yml",
        "runId": 4242,
        "runUrl": "http://127.0.0.1/owner/name/actions/runs/4242",
        "job": "build",
        "startedAt": "2026-01-01T00:00:00.000Z",
        "completedAt": "2026-01-01T00:02:00.000Z",
        "durationSeconds": 120,
        "runDurationSeconds": 200,
        "share": 0.6,
        "dominant": true,
    })
}

#[tokio::test]
async fn background_agents_list_carries_the_release_flow_snapshot() {
    let context = fixture("release-flow-snapshot");
    let directory = context
        .state_dir
        .join("release-flow")
        .join(devboard::journal::repo_key(&context.repo_dir))
        .join("workers")
        .join("test");
    std::fs::create_dir_all(&directory).expect("the release-flow state directory");
    std::fs::write(
        directory.join("state.json"),
        json!({
            "version": 1,
            "repo": "owner/name",
            "root": context.repo_dir.to_string_lossy(),
            "lifecycle": "stopped",
            "enabled": false,
            "worker": null,
            "limits": {"maxPerHour": 10, "maxPending": 5},
            "intervalMinutes": 60,
            "issues": [],
            "sync": {"state": "stale", "at": null, "error": null},
            "newestCycleId": null,
            "updatedAt": "2026-01-01T00:00:00.000Z",
        })
        .to_string(),
    )
    .expect("the persisted state");
    let frames = drive(
        &context,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "background_agents_list", "arguments": {}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "background_agent_get", "arguments": {"id": "release-flow"}}}),
        ],
    )
    .await;
    let listed = tool_result(&frames, 1);
    let agents = listed["agents"].as_array().expect("the agent list");
    let flow = agents
        .iter()
        .find(|agent| agent["id"] == "release-flow")
        .expect("the release-flow snapshot");
    assert_eq!(flow["label"], "Release Flow");
    assert_eq!(flow["scope"], "repository");
    assert_eq!(flow["detail"]["panel"], "activity");
    assert_eq!(flow["cadence"]["defaultMinutes"], 60);
    assert_eq!(flow["limits"]["maxPerHour"], 10);
    assert_eq!(flow["limits"]["maxPending"], 5);
    let one = tool_result(&frames, 2);
    assert_eq!(one["id"], "release-flow");
    assert_eq!(one["label"], "Release Flow");
}

#[tokio::test]
async fn issue_create_proves_a_release_flow_body_before_the_forge_write() {
    let calls: StubCalls = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("a stub listener");
    let port = listener.local_addr().expect("an address").port();
    let app = axum::Router::new()
        .fallback(stub_gitea_filing)
        .with_state(calls.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut context = fixture("release-flow-provenance");
    let skill = context.repo_dir.join(".omp/skills/devboard-release-flow");
    std::fs::create_dir_all(&skill).expect("the release-flow skill directory");
    std::fs::write(skill.join("SKILL.md"), release_flow_skill()).expect("the release-flow skill");
    std::fs::write(
        context.repo_dir.join("package.json"),
        "{\n  \"scripts\": {\n    \"build\": \"tsc\"\n  }\n}\n",
    )
    .expect("the evidence file");
    let cycle = context
        .repo_dir
        .join(".devboard/.tmp/release-flow/cycles/20260101-000000-1-0001");
    std::fs::create_dir_all(&cycle).expect("the cycle directory");
    let entry = release_flow_dominant_entry();
    std::fs::write(
        cycle.join("request.json"),
        json!({
            "version": 1,
            "surface": "release-flow",
            "measuredJobs": [entry],
            "history": {"available": true, "reason": null},
        })
        .to_string(),
    )
    .expect("the cycle request");
    let drafts = context.repo_dir.join(".devboard/goal-proposals");
    std::fs::create_dir_all(&drafts).expect("the draft directory");
    std::fs::write(
        drafts.join("duplicate.md"),
        "# A duplicate release-flow title\n",
    )
    .expect("the draft goal");
    let remote = format!("http://127.0.0.1:{port}/owner/name.git");
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&context.repo_dir)
        .args(["remote", "add", "origin", &remote])
        .status()
        .expect("git runs");
    assert!(added.success(), "the fixture origin is added");
    context.environment = HashMap::from([("GITEA_TOKEN".to_string(), "secret".to_string())]);

    let call = |id: i64, title: &str, body: String| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "issue_create",
                "arguments": {
                    "title": title,
                    "body": body,
                    "labels": ["release-flow"],
                }
            }
        })
    };
    let frames = drive(
        &context,
        &[
            call(
                70,
                "Bound the release cache",
                release_flow_static_body("nothing here"),
            ),
            call(
                71,
                "A Duplicate release-flow title",
                release_flow_static_body("\"build\": \"tsc\""),
            ),
            call(
                72,
                "Bound the release cache",
                release_flow_static_body("\"build\": \"tsc\""),
            ),
            call(
                73,
                "Shrink the build job",
                release_flow_measured_body(&entry, 96),
            ),
            call(
                74,
                "Shrink the build job",
                release_flow_measured_body(&entry, 97),
            ),
            call(
                75,
                "Shrink the build job",
                release_flow_measured_body(
                    &{
                        let mut altered = entry.clone();
                        altered["runId"] = json!(9999);
                        altered
                    },
                    96,
                ),
            ),
        ],
    )
    .await;

    let refused = reply(&frames, 70);
    assert_eq!(refused["result"]["isError"], true);
    let text = refused["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(
        text.contains("The release-flow body fails provenance"),
        "{text}"
    );
    assert!(text.contains("not copied from those lines"), "{text}");

    let duplicate = reply(&frames, 71);
    assert_eq!(duplicate["result"]["isError"], true);
    let text = duplicate["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("already exists"), "{text}");

    assert_eq!(tool_result(&frames, 72)["number"], 101);
    assert_eq!(tool_result(&frames, 73)["number"], 101);

    let over = reply(&frames, 74);
    assert_eq!(over["result"]["isError"], true);
    let text = over["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("over 80 percent"), "{text}");

    let fabricated = reply(&frames, 75);
    assert_eq!(fabricated["result"]["isError"], true);
    let text = fabricated["result"]["content"][0]["text"]
        .as_str()
        .expect("tool text");
    assert!(text.contains("equals no dominant entry"), "{text}");

    let posts = calls
        .lock()
        .expect("calls")
        .iter()
        .filter(|call| call.as_str() == "POST /api/v1/repos/owner/name/issues")
        .count();
    assert_eq!(posts, 2, "the refused bodies never reach the forge");
    server.abort();
}
