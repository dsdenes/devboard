//! Flow Mode: one implementation agent in an isolated worktree, reviewable as
//! color-coded decisions, steered by an append-only feed and one read-only
//! decision board.
//!
//! The controller owns the session, its files under the harness state
//! directory, the worktree, the ACP peers, and the diff watcher. It never
//! writes `GOAL.md` or `adrs/`, never creates an issue or an epic, and never
//! applies an edit a read-only peer produced.
//!
//! `server/flow.ts` is the behavioral reference; every frame, refusal message,
//! durable file, child argv, and replay order matches it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;

use crate::acp::{
    AcpConnection, AcpConnectionOptions, AcpEvent, AcpId, AcpQuestion, AcpQuestionOption,
    PermissionPolicy,
};
use crate::app::{App, Conn};
use crate::command::Command;
use crate::detached_run::{DetachedPeer, DetachedPeerOptions, DetachedRunOutcome};
use crate::flow_forge::{
    checks_web_url, classify_origin, commit_web_url, stub_flow_forge, stub_flow_target,
    CommandFlowForge, FlowForge, ForgePrInput, ForgeTarget, COMMAND_TIMEOUT_MS,
};
use crate::git::{run_git, GitResult};
use crate::git_diff::{
    commit_diff_files, diff_files, normalize_diff, parse_status_z, untracked_file,
};

// ---------------------------------------------------------------------------
// Constants

/// The seven change categories a decision may name.
pub const FLOW_CATEGORIES: &[&str] = &[
    "contract",
    "entity",
    "naming",
    "data",
    "dependency",
    "irreversible",
    "structure",
];

/// The marker an implementation peer streams to report a blocker.
const BLOCKER_MARKER: &str = "DEVBOARD-BLOCKED:";
/// The file a flow root may hold to keep the connect-time restore open. The
/// contract corpus writes it so the row that pins a restoring read answers
/// before the restore finishes; a dashboard never creates one.
pub const RESTORE_HOLD_FILE: &str = "restore-hold";
/// The file a session directory holds while its `surgical change` checkbox is
/// on. The implementation prompt reads it, so the directive reaches the agent
/// without changing the `/flow-implement <session-dir>` invocation.
const SURGICAL_CHANGE_FILE: &str = "surgical-change.md";
/// The directive an enabled session's file carries.
const SURGICAL_CHANGE_DIRECTIVE: &str = concat!(
    "# Surgical change\n\n",
    "This session is a surgical change. Make the smallest modification that completes the goal.\n\n",
    "- Perform no small refactor, no large refactor, and no opportunistic cleanup.\n",
    "- Leave a refactor that could be done later for later.\n",
    "- Minimality is not permission for sloppy or lower-quality work, and the repository's quality\n",
    "  and architectural conventions still apply.\n\n",
    "This directive applies to every unit of work in this session.\n",
);
/// The bound on a connect-time restore: a command waits at most this long for
/// it, and a held restore never outlasts it.
const RESTORE_BOUND: Duration = Duration::from_secs(120);
const DEFAULT_WATCH_MS: u64 = 400;
const DEFAULT_ANALYST_TIMEOUT_MS: u64 = 60_000;
/// How long a failed classification waits before its one retry: the turn is
/// the only producer of the review list, and a starved host or a transient
/// spawn failure must not leave the change unclassified for the rest of the
/// session.
const ANALYST_RETRY_DELAY_MS: u64 = 2_000;
const OUTPUT_TAIL_MAX: usize = 4000;
const STALE_VERIFICATION: &str = "not-run";
/// How often a commit with no CI link is looked up again.
const CI_RETRY_MS: i64 = 15_000;
/// Attempts one commit gets before its checks page is the final link.
const CI_MAX_ATTEMPTS: u32 = 20;
/// The bound on one CI lookup, which is never allowed to stall a tick.
const CI_LOOKUP_TIMEOUT: Duration = Duration::from_secs(15);

fn git_env() -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("GIT_TERMINAL_PROMPT".to_string(), "0".to_string());
    env.insert("GIT_ASKPASS".to_string(), "true".to_string());
    env.insert("NO_COLOR".to_string(), "1".to_string());
    // The watcher only reads. Refreshing the index would take a lock an
    // agent's concurrent commit needs, making the agent's checkpoint fail.
    env.insert("GIT_OPTIONAL_LOCKS".to_string(), "0".to_string());
    env
}

// ---------------------------------------------------------------------------
// Wire types

/// One changed file as the review list shows it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowFile {
    pub path: String,
    pub status: String,
    pub insertions: u64,
    pub deletions: u64,
    pub diff: String,
    /// Why an untracked file's body was omitted; absent when `diff` holds it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omitted: Option<String>,
}

/// One reviewable group of changed files.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowDecision {
    /// Stable signature over the category, its file set, and their diff.
    pub id: String,
    pub category: String,
    pub concept: String,
    pub summary: String,
    pub files: Vec<String>,
    pub accepted: bool,
}

/// One developer steering note, appended and never rewritten.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowSteeringNote {
    pub id: String,
    pub timestamp: String,
    pub source: String,
    pub text: String,
    pub status: String,
}

/// One commit the implementation recorded, projected onto the view.
///
/// A checkpoint is one commit: the agent committed a coherent unit, ran a
/// check in its worktree, and recorded the result. The command and output are
/// the local check that ran; `commit_url`, `checks_url`, and `ci_url` are the
/// forge pages for that commit, filled once the branch is pushed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FlowCheckpoint {
    pub id: String,
    pub timestamp: String,
    pub summary: String,
    /// The commit's own changed files, from its parent to the commit itself.
    ///
    /// An older stored session names a file count here; that count is accepted
    /// on read and replaced by the commit's real file set on the next tick.
    #[serde(default, deserialize_with = "checkpoint_files")]
    pub files: Vec<FlowFile>,
    pub commit: String,
    pub verification: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub commit_url: String,
    #[serde(default)]
    pub checks_url: String,
    #[serde(default)]
    pub ci_url: String,
    /// Whether `files` was read from the commit. Never serialized: every
    /// restore reads it again from git, so a stale list cannot outlive a
    /// worktree.
    #[serde(skip)]
    pub files_loaded: bool,
}

/// Reads a checkpoint's `files`: the commit's file list, or a count an older
/// stored session wrote, which the next tick replaces with the real list.
fn checkpoint_files<'de, D>(deserializer: D) -> Result<Vec<FlowFile>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    #[allow(dead_code)] // The count is a legacy display value the next tick replaces.
    enum Stored {
        Count(u64),
        Files(Vec<FlowFile>),
    }
    Ok(match Option::<Stored>::deserialize(deserializer)? {
        Some(Stored::Files(files)) => files,
        Some(Stored::Count(_)) | None => Vec::new(),
    })
}

/// The newest recorded verification result.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowVerification {
    pub command: String,
    pub status: String,
    pub timestamp: String,
    pub output: String,
}

/// One reason the implementation could not continue.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowBlocker {
    pub id: String,
    pub timestamp: String,
    pub text: String,
    pub dismissed: bool,
}

/// The session's pull request as the forge last reported it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FlowPr {
    pub forge: String,
    pub number: u64,
    pub url: String,
    pub state: String,
    #[serde(default)]
    pub title: String,
    /// `mergeable`, `conflicting`, or `unknown`.
    #[serde(default)]
    pub mergeable: String,
    /// `passed`, `failed`, `pending`, `none`, or `unknown`.
    #[serde(default)]
    pub checks: String,
    #[serde(default)]
    pub failing_checks: Vec<String>,
    #[serde(default)]
    pub pending_checks: Vec<String>,
}

impl Default for FlowPr {
    fn default() -> Self {
        Self {
            forge: String::new(),
            number: 0,
            url: String::new(),
            state: "unknown".to_string(),
            title: String::new(),
            mergeable: "unknown".to_string(),
            checks: "unknown".to_string(),
            failing_checks: Vec::new(),
            pending_checks: Vec::new(),
        }
    }
}

impl FlowPr {
    fn from_forge(forge: &str, state: crate::flow_forge::ForgePrState) -> Self {
        let state_name = if state.state == "merged" {
            "merged"
        } else if state.state == "closed" {
            "closed"
        } else if state.draft {
            "draft"
        } else {
            "live"
        };
        Self {
            forge: forge.to_string(),
            number: state.number,
            url: state.url,
            state: state_name.to_string(),
            title: state.title,
            mergeable: if state.mergeable.is_empty() {
                "unknown".to_string()
            } else {
                state.mergeable
            },
            checks: if state.checks.is_empty() {
                "unknown".to_string()
            } else {
                state.checks
            },
            failing_checks: state.failing_checks,
            pending_checks: state.pending_checks,
        }
    }
}

/// One question a peer is waiting on.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowQuestion {
    pub id: AcpId,
    pub message: String,
    pub options: Vec<AcpQuestionOption>,
}

/// One turn of a decision conversation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConversationMessage {
    pub role: String,
    pub text: String,
}

/// One merged session, kept for the history list.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlowHistoryEntry {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub goal: String,
    pub pr: Option<FlowPr>,
}

/// The durable machine state of one Flow session.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    id: String,
    base_revision: Option<String>,
    worktree: String,
    branch: String,
    status: String,
    /// True while this session's implementation is a surgical change.
    #[serde(default)]
    surgical_change: bool,
    goal: String,
    decision_board: String,
    steering: Vec<FlowSteeringNote>,
    accepted: Vec<String>,
    decisions: Vec<FlowDecision>,
    files: Vec<FlowFile>,
    checkpoints: Vec<FlowCheckpoint>,
    verification: Option<FlowVerification>,
    blockers: Vec<FlowBlocker>,
    /// Every pull request this session holds, ordered bottom to top.
    #[serde(default)]
    prs: Vec<FlowPr>,
    /// The newest request, kept for an older reader's single-request field.
    pr: Option<FlowPr>,
    /// True once the implementation recorded its own stack; the server then
    /// creates and pushes no pull request of its own.
    #[serde(default)]
    agent_pull_requests: bool,
    pr_error: Option<String>,
    leftover: Option<String>,
    /// True from the merge's terminal write until a cleanup attempt finishes
    /// with no leftovers.
    cleanup_pending: bool,
    question: Option<FlowQuestion>,
    pushed_tip: Option<String>,
    pr_failed_tip: Option<String>,
    last_diff_hash: Option<String>,
    created_at: String,
    updated_at: String,
}

/// `session.json`: a version envelope around one session.
#[derive(Serialize)]
struct SessionFile<'a> {
    version: u32,
    #[serde(flatten)]
    session: &'a Session,
}

/// A decision as an analyst names it, before validation and reconciliation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RawDecision {
    pub(crate) category: String,
    pub(crate) concept: String,
    pub(crate) summary: String,
    pub(crate) files: Vec<String>,
}

fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    hex::encode(digest)
}

/// The whole-diff hash the watcher compares to decide whether to analyze.
pub fn diff_hash(files: &[FlowFile]) -> String {
    let mut parts: Vec<String> = files
        .iter()
        .map(|file| {
            format!(
                "{}\0{}\0{}",
                file.path,
                file.omitted.as_deref().unwrap_or(""),
                normalize_diff(&file.diff)
            )
        })
        .collect();
    parts.sort();
    sha256_hex(&parts.join("\0"))
}

/// A decision's identity: its category, its sorted file set, and the normalized
/// diff of those files. Concept text is display metadata and never part of it.
pub fn decision_signature(
    category: &str,
    paths: &[String],
    diffs: &HashMap<String, String>,
) -> String {
    let mut sorted: Vec<String> = paths.to_vec();
    sorted.sort();
    let body = [
        category.to_string(),
        sorted.join("\0"),
        sorted
            .iter()
            .map(|path| normalize_diff(diffs.get(path).map(String::as_str).unwrap_or("")))
            .collect::<Vec<_>>()
            .join("\0"),
    ]
    .join("\0");
    sha256_hex(&body)[..16].to_string()
}

/// The pull-request title: the goal's first non-empty line, bounded.
pub fn pr_title(goal: &str) -> String {
    let line = first_line(goal);
    if line.chars().count() > 120 {
        format!("{}...", line.chars().take(117).collect::<String>())
    } else {
        line
    }
}

/// The pull-request body: the goal and the decision board.
pub fn pr_body(goal: &str, decision_board: &str) -> String {
    let decision_board = decision_board.trim();
    [
        "## Goal",
        "",
        goal.trim(),
        "",
        "## Decisions",
        "",
        if decision_board.is_empty() {
            "No decisions recorded."
        } else {
            decision_board
        },
        "",
    ]
    .join("\n")
}

fn first_line(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|line| line.trim().trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .unwrap_or("Flow session")
        .to_string()
}

pub(crate) fn bounded_tail(text: &str) -> String {
    let count = text.chars().count();
    if count <= OUTPUT_TAIL_MAX {
        return text.to_string();
    }
    text.chars().skip(count - OUTPUT_TAIL_MAX).collect()
}

/// One checkpoint identity rule: the seven-character short commit the live
/// tick writes into the session and the client keys its list by.
fn short_commit(commit: &str) -> String {
    commit.chars().take(7).collect()
}

/// The id a checkpoint keeps: its own recorded id only while no other
/// checkpoint of the session holds it, otherwise one derived from the commit,
/// so the client's keyed list never sees a duplicate.
fn checkpoint_id(recorded: Option<&str>, short: &str, taken: impl Fn(&str) -> bool) -> String {
    let derived = format!("checkpoint-{short}");
    let wanted = recorded.unwrap_or(&derived);
    if !taken(wanted) {
        return wanted.to_string();
    }
    let mut candidate = derived;
    let mut suffix = 2u32;
    while taken(&candidate) {
        candidate = format!("checkpoint-{short}-{suffix}");
        suffix += 1;
    }
    candidate
}

/// One checkpoint list with the session's identity applied: one entry per
/// commit, each naming the short commit, and an id no other entry holds.
fn normalize_checkpoints(entries: Vec<FlowCheckpoint>) -> Vec<FlowCheckpoint> {
    let mut kept: Vec<FlowCheckpoint> = Vec::with_capacity(entries.len());
    for mut entry in entries {
        let short = short_commit(&entry.commit);
        if kept.iter().any(|candidate| candidate.commit == short) {
            continue;
        }
        entry.id = checkpoint_id(Some(&entry.id), &short, |id| {
            kept.iter().any(|candidate| candidate.id == id)
        });
        entry.commit = short;
        kept.push(entry);
    }
    kept
}

/// One stored checkpoint, with the defaults the reference applies to a record
/// that names only its commit.
fn checkpoint_from_value(entry: &Value) -> Option<FlowCheckpoint> {
    let commit = entry.get("commit").and_then(Value::as_str)?;
    let short = short_commit(commit);
    Some(FlowCheckpoint {
        id: entry
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("checkpoint-{short}")),
        timestamp: entry
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        summary: entry
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        files: Vec::new(),
        commit: short,
        verification: verification_status(entry.get("verification")),
        command: entry
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        output: entry
            .get("output")
            .and_then(Value::as_str)
            .map(bounded_tail)
            .unwrap_or_default(),
        // A record names only the local check. The forge links are projected
        // from the pushed branch, never stored in the agent's own log.
        commit_url: String::new(),
        checks_url: String::new(),
        ci_url: String::new(),
        files_loaded: false,
    })
}

fn verification_status(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str) {
        Some("passed") => "passed".to_string(),
        Some("failed") => "failed".to_string(),
        _ => STALE_VERIFICATION.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Small file helpers

fn now_iso() -> String {
    crate::providers::iso_timestamp(crate::providers::now_millis())
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    crate::state::write_state_file(path, text)
}

fn write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".to_string());
    write_text(path, &format!("{text}\n"))
}

fn read_json(path: &Path) -> Option<Value> {
    let text = read_text(path)?;
    serde_json::from_str(&text).ok()
}

/// Writes or removes one session's surgical-change directive, so the
/// implementation prompt's conditional rule reads exactly the stored value.
fn sync_surgical_change_document(directory: &Path, enabled: bool) -> std::io::Result<()> {
    let path = directory.join(SURGICAL_CHANGE_FILE);
    if enabled {
        write_text(&path, SURGICAL_CHANGE_DIRECTIVE)
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// Lines of a JSON-lines file; a malformed or absent file reads as none.
fn read_json_lines(path: &Path) -> Vec<Value> {
    let Some(source) = read_text(path) else {
        return Vec::new();
    };
    source
        .split('\n')
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                serde_json::from_str::<Value>(trimmed).ok()
            }
        })
        .collect()
}

fn append_line(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", crate::jsjson::stringify(value))
}

fn session_id() -> String {
    // `randomUUID().replace(/-/g, "").slice(0, 8)`.
    let digest = uuid::Uuid::new_v4().simple().to_string();
    digest[..8].to_string()
}

fn steering_id() -> String {
    format!("steer-{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

fn blocker_id() -> String {
    format!(
        "blocker-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    )
}

// ---------------------------------------------------------------------------
// In-memory controller state

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoalCreationRestore {
    session: Option<Session>,
    persisted_goal: Option<String>,
    /// The previous session's goal.md bytes, or `None` when the file was absent.
    goal_text: Option<String>,
    /// True when this Create opened the session directory itself.
    session_created: bool,
}

struct GoalCreation {
    token: u64,
    activity: Vec<String>,
    question: Option<FlowQuestion>,
    agent: Option<Arc<DetachedPeer>>,
    restore: GoalCreationRestore,
    /// Why the interview could not resume its OMP session, if it could not.
    error: Option<String>,
    /// True while a resume owner is being started or awaited, so a second
    /// retry can never start a second owner.
    resuming: bool,
}

/// The durable restore record beside a goal interview's session. It names the
/// session that held the goal before the interview opened and the exact goal
/// bytes, so Cancel after a restart restores them byte for byte.
const GOAL_INTERVIEW_FILE: &str = "goal-interview.json";

fn goal_interview_path(directory: &Path) -> PathBuf {
    directory.join(GOAL_INTERVIEW_FILE)
}

fn write_goal_interview(directory: &Path, restore: &GoalCreationRestore) {
    let value = json!({"version": 1, "restore": restore});
    if let Err(error) = write_json(&goal_interview_path(directory), &value) {
        eprintln!("flow: could not write the goal interview record: {error}");
    }
}

fn read_goal_interview(directory: &Path) -> Option<GoalCreationRestore> {
    let value = read_json(&goal_interview_path(directory))?;
    serde_json::from_value(value.get("restore")?.clone()).ok()
}

fn remove_goal_interview(directory: &Path) {
    let _ = std::fs::remove_file(goal_interview_path(directory));
}

/// The activity a journal holds, with append entries folded into their line
/// exactly as the live callback appends them.
fn merged_activity(entries: Vec<crate::detached_run::DetachedRunActivity>) -> Vec<String> {
    let mut activity: Vec<String> = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.append {
            if let Some(last) = activity.last_mut() {
                last.push_str(&entry.text);
                continue;
            }
        }
        activity.push(entry.text);
    }
    activity
}

struct Implementation {
    token: u64,
    activity: Vec<String>,
    agent: Option<Arc<DetachedPeer>>,
    #[allow(dead_code)]
    finished: bool,
}

struct Conversation {
    token: u64,
    decision_id: String,
    agent: Option<Arc<AcpConnection>>,
    messages: Vec<ConversationMessage>,
    activity: Vec<String>,
    question: Option<FlowQuestion>,
    busy: bool,
    queue: Vec<String>,
}

impl Conversation {
    /// Appends the developer's message and decides who runs it: `true` means
    /// the caller starts the prompt turn, and `false` means the text waits for
    /// the live turn — or the opening prompt — to finish and drain it. The
    /// decision and the enqueue belong to this one call so a turn that
    /// finishes concurrently can never drain an empty queue and strand a
    /// message that was read as queued.
    fn enqueue_message(&mut self, text: &str) -> bool {
        self.messages.push(ConversationMessage {
            role: "developer".to_string(),
            text: text.to_string(),
        });
        if self.busy {
            self.queue.push(text.to_string());
            false
        } else {
            self.busy = true;
            true
        }
    }

    /// Takes the next queued message and keeps the conversation busy in the
    /// same step, so the flag `enqueue_message` reads is never false while the
    /// drain holds a turn. `None` leaves the conversation idle, the one state a
    /// later message reads as free to prompt itself.
    fn claim_queued_message(&mut self) -> Option<String> {
        let text = if self.queue.is_empty() {
            None
        } else {
            Some(self.queue.remove(0))
        };
        self.busy = text.is_some();
        text
    }
}

struct Analyst {
    token: u64,
    agent: Option<Arc<AcpConnection>>,
}

/// A classification whose turn produced no usable widget list, waiting for its
/// one retry: the diff it failed on and when the next attempt is due. `due` is
/// cleared once the retry is consumed, so a second failure on the same diff
/// settles instead of spinning.
struct AnalystRetry {
    hash: String,
    due: Option<std::time::Instant>,
}

/// Why the checkout is unavailable: the mode that owns it, the subject it is
/// working on, and the exact sentence tail each Flow command prints.
pub struct CheckoutBlocker {
    /// The refusal's first sentence without its period.
    pub label: String,
    /// What a Flow start prints.
    pub start: String,
    /// What a pull-request merge prints.
    pub merge: String,
}

struct Inner {
    session: Option<Session>,
    history: Vec<FlowHistoryEntry>,
    /// The goal text already on disk, or `None` when goal.md may not match it.
    persisted_goal: Option<String>,
    implementation: Option<Implementation>,
    goal_creation: Option<GoalCreation>,
    analyst: Option<Analyst>,
    analyst_pending: bool,
    analyst_retry: Option<AnalystRetry>,
    conversation: Option<Conversation>,
    timer: Option<tokio::task::AbortHandle>,
    ticking: bool,
    tick_queued: bool,
    disposed: bool,
    begun: bool,
    restoring: bool,
    replay_waiters: Vec<Conn>,
    /// True until Start: a restored session never spawns an analyst by itself.
    quiet: bool,
    pr_busy: bool,
    /// The newest checkpoint tip a busy PR sync must pick up when it finishes.
    pr_pending_tip: Option<String>,
    /// True while a forge readiness read is in flight.
    readiness_busy: bool,
    /// The loadable skill names the Overview's skills drop-down lists.
    skills: Vec<String>,
    /// Full commits whose CI run lookup is in flight.
    ci_resolving: HashSet<String>,
    /// Last CI lookup and its count for each full commit.
    ci_attempts: HashMap<String, (i64, u32)>,
    restart_notice: Option<String>,
    started_at: String,
    forge: Arc<dyn FlowForge>,
    forge_target: Option<ForgeTarget>,
    checkout_blocker: Option<Arc<dyn Fn() -> Option<CheckoutBlocker> + Send + Sync>>,
    /// Publishes the restore's completion to waiting commands.
    restore_tx: tokio::sync::watch::Sender<bool>,
}

/// Flow Mode's controller for one dashboard.
pub struct FlowMode {
    app: Weak<App>,
    inner: Mutex<Inner>,
    decision_board_lock: tokio::sync::Mutex<()>,
    /// Signals that the durable session restore has finished.
    restored: tokio::sync::watch::Receiver<bool>,
}

static FLOW_MODES: LazyLock<Mutex<HashMap<String, Arc<FlowMode>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn registry() -> &'static Mutex<HashMap<String, Arc<FlowMode>>> {
    &FLOW_MODES
}

fn register(app: &Arc<App>, mode: Arc<FlowMode>) {
    registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(app.instance.clone(), mode);
}

/// The controller serving one dashboard, if it has one.
pub fn controller(app: &Arc<App>) -> Option<Arc<FlowMode>> {
    registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&app.instance)
        .cloned()
}

fn next_token() -> u64 {
    NEXT_TOKEN.fetch_add(1, Ordering::SeqCst)
}

/// The ACP peers this controller still holds directly. A detached goal or
/// implementation run belongs to its owner, which the replacement adopts.
pub fn capture_children(app: Arc<App>) -> Vec<crate::detached_run::RecordedChild> {
    let Some(mode) = controller(&app) else {
        return Vec::new();
    };
    let inner = mode.lock();
    let mut children = Vec::new();
    let conversation = inner
        .conversation
        .as_ref()
        .and_then(|conversation| conversation.agent.as_ref());
    let analyst = inner
        .analyst
        .as_ref()
        .and_then(|analyst| analyst.agent.as_ref());
    let cwd = inner
        .session
        .as_ref()
        .map(|session| session.worktree.clone())
        .unwrap_or_else(|| mode.repo_dir().display().to_string());
    for agent in [conversation, analyst].into_iter().flatten() {
        let Some(pid) = agent.pid() else {
            continue;
        };
        children.push(crate::detached_run::RecordedChild {
            pid,
            argv: agent.argv(),
            cwd: cwd.clone(),
            start_ticks: crate::process::start_ticks(pid),
        });
    }
    children
}

// ---------------------------------------------------------------------------
// Registration

/// Registers this mode's durable state with the dashboard.
pub fn init(app: &Arc<App>) {
    let mode = Arc::new(FlowMode::new(app));
    register(app, Arc::clone(&mode));
    app.shared.register_gate(
        "flow",
        Arc::new(FlowGate {
            mode: Arc::downgrade(&mode),
        }),
    );
    let weak = Arc::downgrade(app);
    install_checkout_blocker(
        app,
        Arc::new(move || {
            let app = weak.upgrade()?;
            default_checkout_blocker(&app)
        }),
    );
    mode.begin();
}

/// The checkout another mode holds, in the reference's sentences. Discover and
/// Goal Mode own the checkout while they work, so Flow refuses to start or
/// merge beside them.
fn default_checkout_blocker(app: &Arc<App>) -> Option<CheckoutBlocker> {
    if app.shared.gate_active("discover") {
        return Some(CheckoutBlocker {
            label: "Discover is active (a Discover run)".to_string(),
            start: "Stop it in Discover before starting Flow work.".to_string(),
            merge: "Stop it in Discover before starting Flow work.".to_string(),
        });
    }
    if app.shared.gate_active("goal-run") || app.shared.gate_active("goal-authoring") {
        return Some(CheckoutBlocker {
            label: "Goal Mode is active (a Goal Mode run)".to_string(),
            start: "Stop it before starting Flow work.".to_string(),
            merge: "Stop it before merging the Flow pull request.".to_string(),
        });
    }
    None
}

/// Flow's live-work gate: another mode's start refuses beside it, and the
/// replacement's preemption ends its peers exactly as `dispose` does.
struct FlowGate {
    mode: Weak<FlowMode>,
}

impl crate::app::ModeGate for FlowGate {
    fn has_active_work(&self) -> bool {
        self.mode
            .upgrade()
            .is_some_and(|mode| mode.has_active_work())
    }

    fn busy_reason(&self) -> Option<String> {
        self.has_active_work()
            .then(|| "Flow Mode is active.".to_string())
    }

    fn abort_active_work(&self) {
        if let Some(mode) = self.mode.upgrade() {
            mode.dispose();
        }
    }
}

/// Injects the forge adapter Flow drives.
pub fn install_forge(app: &Arc<App>, forge: Arc<dyn FlowForge>) {
    if let Some(mode) = controller(app) {
        mode.lock().forge = forge;
    }
}

/// Injects the host's checkout blocker, so Flow never guesses which mode holds
/// the checkout.
pub fn install_checkout_blocker(
    app: &Arc<App>,
    blocker: Arc<dyn Fn() -> Option<CheckoutBlocker> + Send + Sync>,
) {
    if let Some(mode) = controller(app) {
        mode.lock().checkout_blocker = Some(blocker);
    }
}

/// Replays the frames a connecting client owes before its own replies.
pub fn replay(app: &Arc<App>, conn: &Conn) {
    if let Some(mode) = controller(app) {
        mode.replay_to(Some(conn));
        mode.schedule_readiness();
    }
}

/// The frame a read answers while the connect-time restore is still running:
/// one `flowSnapshot` whose status names the wait and whose content is empty,
/// because none of the stored state is settled yet. A dashboard that holds a
/// session is therefore never reported as no session during its restore. The
/// field set is exactly the one `snapshot` answers — a test pins the two equal —
/// so a field added to one cannot go missing from the other.
pub fn restoring_frame(app: &Arc<App>) -> Option<Value> {
    let mode = controller(app)?;
    let restoring = {
        let inner = mode.lock();
        inner.restoring
    };
    if !restoring {
        return None;
    }
    let frame = json!({
        "status": "restoring",
        "sessionId": null,
        "surgicalChange": false,
        "goal": "",
        "decisionBoard": "",
        "worktree": null,
        "branch": null,
        "baseRevision": null,
        "files": [],
        "decisions": [],
        "steering": [],
        "checkpoints": [],
        "verification": null,
        "blockers": [],
        "pr": null,
        "prs": [],
        "skills": [],
        "prError": null,
        "leftover": null,
        "question": null,
        "goalCreation": null,
        "conversation": null,
        "activity": [],
        "notice": null,
        "history": [],
    });
    let Value::Object(object) = frame else {
        return None;
    };
    Some(ordered_frame("flowSnapshot", object))
}

/// Whether a Flow session exists whose worktree or pull request is not
/// merged. A reset refuses while this is true.
pub fn has_unmerged_session(app: &Arc<App>) -> bool {
    controller(app).is_some_and(|mode| {
        let inner = mode.lock();
        inner
            .session
            .as_ref()
            .is_some_and(|session| session.status != "merged")
    })
}

/// The pull-request number a command names, when it names one.
fn pr_number(value: &Option<Value>) -> Option<u64> {
    value.as_ref().and_then(|value| {
        value.as_u64().or_else(|| {
            value
                .as_f64()
                .filter(|number| number.is_finite() && number.fract() == 0.0 && *number > 0.0)
                .map(|number| number as u64)
        })
    })
}

/// Every command this mode owns.
pub fn handles(command: &Command) -> bool {
    matches!(
        command,
        Command::GetFlow
            | Command::CreateFlowGoal { .. }
            | Command::CancelFlowGoal
            | Command::RetryFlowGoal
            | Command::StartFlowImplementation
            | Command::StopFlowImplementation
            | Command::SetFlowSurgicalChange { .. }
            | Command::RetryFlowPr { .. }
            | Command::MarkFlowPrReady { .. }
            | Command::MergeFlowPr { .. }
            | Command::SendFlowSteering { .. }
            | Command::AcceptFlowDecision { .. }
            | Command::RefuseFlowDecision { .. }
            | Command::OpenFlowDecision { .. }
            | Command::CloseFlowDecision
            | Command::SendFlowConversation { .. }
            | Command::SendFlowConclusion { .. }
            | Command::DismissFlowBlocker { .. }
            | Command::FlowAnswer { .. }
    )
}

/// Applies one command; `false` when it belongs to another mode.
pub async fn handle(app: &Arc<App>, _conn: &Conn, command: &Command) -> bool {
    let Some(mode) = controller(app) else {
        return false;
    };
    if !handles(command) {
        return false;
    }
    mode.wait_restored().await;
    match command {
        Command::GetFlow => {
            replay(app, _conn);
            return true;
        }
        Command::CreateFlowGoal { text } => mode.create_goal(text.clone()).await,
        Command::CancelFlowGoal => mode.cancel_goal(),
        Command::RetryFlowGoal => mode.retry_goal_resume(),
        Command::StartFlowImplementation => mode.start_implementation().await,
        Command::StopFlowImplementation => mode.stop_implementation(),
        Command::SetFlowSurgicalChange { enabled } => mode.set_surgical_change(enabled.clone()),
        Command::RetryFlowPr { number } => mode.retry_pr(number.clone()).await,
        Command::MarkFlowPrReady { number } => mode.mark_pr_ready(pr_number(number)).await,
        Command::MergeFlowPr { number } => mode.merge_pr(pr_number(number)).await,
        Command::SendFlowSteering { text } => {
            mode.send_steering(text.clone().unwrap_or(Value::Null), "developer");
        }
        Command::AcceptFlowDecision { id, accepted } => {
            mode.accept_decision(id.clone(), accepted.clone());
        }
        Command::RefuseFlowDecision { id, reason } => {
            mode.refuse_decision(id.clone(), reason.clone())
        }
        Command::OpenFlowDecision { id } => mode.open_conversation(id.clone()).await,
        Command::CloseFlowDecision => mode.close_conversation(false),
        Command::SendFlowConversation { text } => {
            mode.send_conversation_message(text.clone().unwrap_or(Value::Null));
        }
        Command::SendFlowConclusion { text } => {
            mode.send_conversation_conclusion(text.clone().unwrap_or(Value::Null))
                .await;
        }
        Command::DismissFlowBlocker { id } => mode.dismiss_blocker(id.clone()),
        Command::FlowAnswer { id, value, target } => {
            mode.answer(id.clone(), value.clone(), target.clone()).await;
        }
        _ => return false,
    }
    true
}

impl FlowMode {
    fn new(app: &Arc<App>) -> Self {
        let stub_target = stub_flow_target();
        let forge: Arc<dyn FlowForge> =
            stub_flow_forge().unwrap_or_else(|| Arc::new(CommandFlowForge::new()));
        let (restore_tx, restored) = tokio::sync::watch::channel(false);
        Self {
            app: Arc::downgrade(app),
            inner: Mutex::new(Inner {
                session: None,
                history: Vec::new(),
                persisted_goal: None,
                implementation: None,
                goal_creation: None,
                analyst: None,
                analyst_pending: false,
                analyst_retry: None,
                conversation: None,
                timer: None,
                ticking: false,
                tick_queued: false,
                disposed: false,
                begun: false,
                restoring: false,
                replay_waiters: Vec::new(),
                quiet: false,
                pr_busy: false,
                pr_pending_tip: None,
                readiness_busy: false,
                skills: Vec::new(),
                ci_resolving: HashSet::new(),
                ci_attempts: HashMap::new(),
                restart_notice: None,
                started_at: now_iso(),
                forge,
                forge_target: stub_target,
                checkout_blocker: None,
                restore_tx,
            }),
            decision_board_lock: tokio::sync::Mutex::new(()),
            restored,
        }
    }

    /// Waits until the durable restore has finished, so a command never races
    /// the state it would act on. The bound is a last resort against a task
    /// that died before signalling; a restore's own git children are bounded
    /// well inside it.
    async fn wait_restored(&self) {
        let mut receiver = self.restored.clone();
        if *receiver.borrow() {
            return;
        }
        let _ = tokio::time::timeout(RESTORE_BOUND, receiver.wait_for(|value| *value)).await;
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn app(&self) -> Option<Arc<App>> {
        self.app.upgrade()
    }

    fn watch_ms(&self) -> u64 {
        std::env::var("DEVBOARD_FLOW_WATCH_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(DEFAULT_WATCH_MS)
            .max(10)
    }

    fn analyst_timeout_ms(&self) -> u64 {
        std::env::var("DEVBOARD_FLOW_ANALYST_TIMEOUT_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(DEFAULT_ANALYST_TIMEOUT_MS)
            .max(10)
    }

    // ---------------------------------------------------------- lifecycle

    fn begin(self: &Arc<Self>) {
        {
            let mut inner = self.lock();
            if inner.begun {
                return;
            }
            inner.begun = true;
        }
        // A dashboard that has never had a Flow session has nothing to
        // restore, so its commands must never wait on a scheduled task: the
        // signal is settled here, synchronously.
        let empty = self
            .live_flow_root()
            .map(|root| {
                std::fs::read_dir(root)
                    .map(|mut entries| entries.next().is_none())
                    .unwrap_or(true)
            })
            .unwrap_or(true);
        if empty {
            let mut inner = self.lock();
            inner.restoring = false;
            let _ = inner.restore_tx.send(true);
            return;
        }
        // The read that reaches this dashboard before the spawn below runs
        // already knows a restore is coming, so no request sees the empty
        // answer in the gap between the spawn and the task's first poll.
        self.lock().restoring = true;
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.restore().await;
        });
    }

    /// Starts one detached agent turn.
    fn spawn_goal_creation(self: &Arc<Self>, token: u64) {
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.run_goal_creation(token).await;
        });
    }

    fn has_active_work(&self) -> bool {
        let inner = self.lock();
        inner.goal_creation.is_some()
            || inner.implementation.is_some()
            || inner.analyst.is_some()
            || inner.conversation.is_some()
            || inner.pr_busy
    }

    /// Ends every live peer and the watcher. The durable session stays.
    fn dispose(&self) {
        let mut inner = self.lock();
        inner.disposed = true;
        if let Some(timer) = inner.timer.take() {
            timer.abort();
        }
        if let Some(implementation) = inner.implementation.take() {
            if let Some(agent) = &implementation.agent {
                agent.close();
            }
        }
        if let Some(creation) = inner.goal_creation.take() {
            if let Some(agent) = &creation.agent {
                agent.close();
            }
        }
        if let Some(conversation) = inner.conversation.take() {
            if let Some(agent) = &conversation.agent {
                agent.close();
            }
        }
        if let Some(analyst) = inner.analyst.take() {
            if let Some(agent) = &analyst.agent {
                agent.close();
            }
        }
    }

    fn refuse_checkout_blocked(&self, action: &str) -> bool {
        // The hook reads the other modes' gates; it runs without this mode's
        // lock held, so the two mutexes are never taken in both orders.
        let hook = {
            let inner = self.lock();
            inner.checkout_blocker.clone()
        };
        let blocker = hook.and_then(|hook| hook());
        let Some(blocker) = blocker else {
            return false;
        };
        let tail = if action == "start" {
            &blocker.start
        } else {
            &blocker.merge
        };
        self.error(&format!("{}. {}", blocker.label, tail));
        true
    }

    fn error(&self, message: &str) {
        self.broadcast(json!({"type": "flowError", "message": message}));
    }

    fn notice(&self, message: &str) {
        self.broadcast(json!({"type": "flowNotice", "message": message}));
    }

    fn broadcast(&self, event: Value) {
        if let Some(app) = self.app() {
            app.broadcast(event);
        }
    }

    // -------------------------------------------------------------- paths

    /// `<stateDir>/flow/<24-hex repository key>` while the server that owns the
    /// state directory is still alive. A torn-down mode has no root to write
    /// under, so it answers `None` rather than an empty path that would make
    /// every session directory relative to the process working directory.
    fn live_flow_root(&self) -> Option<PathBuf> {
        let app = self.app()?;
        let config = app.config();
        Some(
            config
                .state_dir
                .join("flow")
                .join(crate::journal::repo_key(&config.repo_dir)),
        )
    }

    fn repo_dir(&self) -> PathBuf {
        self.app()
            .map(|app| app.config().repo_dir.clone())
            .unwrap_or_default()
    }

    fn state_dir(&self) -> PathBuf {
        self.app()
            .map(|app| app.config().state_dir.clone())
            .unwrap_or_default()
    }

    fn instance(&self) -> String {
        self.app()
            .map(|app| app.instance.clone())
            .unwrap_or_default()
    }

    fn harness_version(&self) -> Option<String> {
        self.app().and_then(|app| app.running_version.clone())
    }

    fn session_dir(&self) -> Option<PathBuf> {
        let id = self
            .lock()
            .session
            .as_ref()
            .map(|session| session.id.clone())?;
        Some(self.live_flow_root()?.join(id))
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let directory = self
            .session_dir()
            .ok_or_else(|| "No Flow session exists.".to_string())?;
        Ok(directory.join(name))
    }

    fn worktree_path(&self, id: &str) -> PathBuf {
        self.repo_dir().join(".worktree").join(format!("flow-{id}"))
    }

    // ----------------------------------------------------------- snapshot

    fn snapshot(&self) -> Value {
        let inner = self.lock();
        let session = inner.session.as_ref();
        let conversation = inner.conversation.as_ref();
        let creation = inner.goal_creation.as_ref();
        let empty: Vec<Value> = Vec::new();
        let files = session
            .map(|session| serde_json::to_value(&session.files).unwrap_or_default())
            .unwrap_or_else(|| Value::Array(empty.clone()));
        let decisions = session
            .map(|session| serde_json::to_value(&session.decisions).unwrap_or_default())
            .unwrap_or_else(|| Value::Array(empty.clone()));
        let steering = session
            .map(|session| serde_json::to_value(&session.steering).unwrap_or_default())
            .unwrap_or_else(|| Value::Array(empty.clone()));
        let checkpoints = session
            .map(|session| serde_json::to_value(&session.checkpoints).unwrap_or_default())
            .unwrap_or_else(|| Value::Array(empty.clone()));
        let blockers = session
            .map(|session| serde_json::to_value(&session.blockers).unwrap_or_default())
            .unwrap_or_else(|| Value::Array(empty.clone()));
        let verification = session
            .and_then(|session| session.verification.as_ref())
            .map(|verification| serde_json::to_value(verification).unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        let pr = session
            .and_then(|session| session.pr.as_ref())
            .map(|pr| serde_json::to_value(pr).unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        let prs = session
            .map(|session| serde_json::to_value(&session.prs).unwrap_or_default())
            .unwrap_or_else(|| Value::Array(empty.clone()));
        let question = session
            .and_then(|session| session.question.as_ref())
            .map(|question| serde_json::to_value(question).unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        let goal_creation = creation.map(|creation| {
            json!({
                "activity": creation.activity,
                "question": creation.question.as_ref()
                    .map(|question| serde_json::to_value(question).unwrap_or(Value::Null))
                    .unwrap_or(Value::Null),
                "error": creation.error,
            })
        });
        let conversation_json = conversation.map(|conversation| {
            json!({
                "decisionId": conversation.decision_id,
                "messages": conversation.messages,
                "activity": conversation.activity,
                "question": conversation.question.as_ref()
                    .map(|question| serde_json::to_value(question).unwrap_or(Value::Null))
                    .unwrap_or(Value::Null),
            })
        });
        let activity: Vec<String> = inner
            .implementation
            .as_ref()
            .map(|implementation| implementation.activity.clone())
            .unwrap_or_default();
        json!({
            "sessionId": session.map(|session| session.id.clone()),
            "status": session.map(|session| session.status.clone()).unwrap_or_else(|| "none".to_string()),
            "surgicalChange": session.is_some_and(|session| session.surgical_change),
            "goal": session.map(|session| session.goal.clone()).unwrap_or_default(),
            "decisionBoard": session.map(|session| session.decision_board.clone()).unwrap_or_default(),
            "worktree": session.map(|session| session.worktree.clone()),
            "branch": session.map(|session| session.branch.clone()),
            "baseRevision": session.and_then(|session| session.base_revision.clone()),
            "files": files,
            "decisions": decisions,
            "steering": steering,
            "checkpoints": checkpoints,
            "verification": verification,
            "blockers": blockers,
            "pr": pr,
            "prs": prs,
            "skills": inner.skills,
            "prError": session.and_then(|session| session.pr_error.clone()),
            "leftover": session.and_then(|session| session.leftover.clone()),
            "question": question,
            "goalCreation": goal_creation,
            "conversation": conversation_json,
            "activity": activity,
            "notice": inner.restart_notice,
            "history": inner.history,
        })
    }

    /// Sends the complete current Flow state, then the markers and streamed
    /// lines a connecting client needs.
    fn replay_to(&self, target: Option<&Conn>) {
        {
            let mut inner = self.lock();
            if inner.restoring {
                if let Some(target) = target {
                    inner.replay_waiters.push(target.clone());
                }
                return;
            }
            // A server with no Flow work sends nothing: the view already
            // starts empty.
            if inner.session.is_none()
                && inner.goal_creation.is_none()
                && inner.conversation.is_none()
                && inner.implementation.is_none()
            {
                return;
            }
        }

        let deliver = |event: Value| match target {
            Some(conn) => conn.send(event),
            None => self.broadcast(event),
        };

        // The drop-down's list is determined at read time, so a directory
        // added or removed since the last view appears on this reload.
        self.refresh_skills();
        let snapshot = self.snapshot();
        let frame = match snapshot {
            Value::Object(object) => object,
            _ => Map::new(),
        };
        // `flowSnapshot` names its type first, exactly like the broadcast.
        let ordered = ordered_frame("flowSnapshot", frame);

        let (session, creation, implementation, conversation) = {
            let inner = self.lock();
            (
                inner.session.clone(),
                inner
                    .goal_creation
                    .as_ref()
                    .map(|creation| (creation.activity.clone(), creation.question.clone())),
                inner.implementation.as_ref().map(|implementation| {
                    (
                        implementation.activity.clone(),
                        inner
                            .session
                            .as_ref()
                            .and_then(|session| session.question.clone()),
                    )
                }),
                inner.conversation.as_ref().map(|conversation| {
                    (
                        conversation.decision_id.clone(),
                        conversation.messages.clone(),
                        conversation.activity.clone(),
                        conversation.question.clone(),
                    )
                }),
            )
        };

        deliver(ordered);
        if let Some(session) = session {
            if session.status == "running" {
                deliver(json!({
                    "type": "flowImplementationStarted",
                    "sessionId": session.id,
                    "worktree": session.worktree,
                    "branch": session.branch,
                    "baseRevision": session.base_revision,
                }));
            }
            deliver(json!({"type": "flowFiles", "files": session.files}));
            deliver(json!({"type": "flowDecisions", "decisions": session.decisions}));
            deliver(json!({"type": "flowSteering", "notes": session.steering}));
            deliver(json!({"type": "flowDecisionBoard", "text": session.decision_board}));
            deliver(json!({"type": "flowCheckpoints", "checkpoints": session.checkpoints}));
            deliver(json!({"type": "flowVerification", "verification": session.verification}));
            deliver(json!({"type": "flowBlockers", "blockers": session.blockers}));
            deliver(json!({"type": "flowPrs", "prs": session.prs}));
            deliver(json!({"type": "flowPr", "pr": session.pr}));
        }

        if let Some((activity, question)) = creation {
            deliver(json!({"type": "flowGoalStarted"}));
            for text in activity {
                deliver(json!({"type": "flowActivity", "text": text}));
            }
            if let Some(question) = question {
                deliver(json!({
                    "type": "flowQuestion",
                    "target": "goal",
                    "id": question.id,
                    "message": question.message,
                    "options": question.options,
                }));
            }
        }

        if let Some((activity, question)) = implementation {
            for text in activity {
                deliver(json!({"type": "flowActivity", "text": text}));
            }
            if let Some(question) = question {
                deliver(json!({
                    "type": "flowQuestion",
                    "target": "implementation",
                    "id": question.id,
                    "message": question.message,
                    "options": question.options,
                }));
            }
        }

        if let Some((decision_id, messages, activity, question)) = conversation {
            deliver(json!({"type": "flowConversationStarted", "decisionId": decision_id}));
            for message in messages {
                deliver(json!({
                    "type": "flowConversationMessage",
                    "role": message.role,
                    "text": message.text,
                }));
            }
            for text in activity {
                deliver(json!({"type": "flowConversationActivity", "text": text}));
            }
            if let Some(question) = question {
                deliver(json!({
                    "type": "flowConversationQuestion",
                    "id": question.id,
                    "message": question.message,
                    "options": question.options,
                }));
            }
        }
    }

    fn publish(&self) {
        let allowed = {
            let inner = self.lock();
            !(inner
                .session
                .as_ref()
                .is_some_and(|session| session.cleanup_pending && session.leftover.is_none()))
        };
        if !allowed {
            return;
        }
        let mut frame = match self.snapshot() {
            Value::Object(object) => object,
            _ => Map::new(),
        };
        frame.insert("type".into(), Value::String("flowSnapshot".into()));
        self.broadcast(ordered_frame("flowSnapshot", frame));
    }

    fn emit_sections(&self, files: bool, decisions: bool) {
        let session = self.lock().session.clone();
        let Some(session) = session else {
            return;
        };
        if files {
            self.broadcast(json!({"type": "flowFiles", "files": session.files}));
        }
        if decisions {
            self.broadcast(json!({"type": "flowDecisions", "decisions": session.decisions}));
        }
        self.broadcast(json!({"type": "flowSteering", "notes": session.steering}));
        self.broadcast(json!({"type": "flowDecisionBoard", "text": session.decision_board}));
        self.broadcast(json!({"type": "flowCheckpoints", "checkpoints": session.checkpoints}));
        self.broadcast(json!({"type": "flowVerification", "verification": session.verification}));
        self.broadcast(json!({"type": "flowBlockers", "blockers": session.blockers}));
        self.broadcast(json!({"type": "flowPrs", "prs": session.prs}));
        self.broadcast(json!({"type": "flowPr", "pr": session.pr}));
    }

    // -------------------------------------------------------- persistence

    fn persist(&self) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let mut inner = self.lock();
        let Some(session) = inner.session.as_mut() else {
            return;
        };
        session.updated_at = now_iso();
        let file = SessionFile {
            version: 2,
            session,
        };
        let directory = root.join(session.id.clone());
        let path = directory.join("session.json");
        let value = match serde_json::to_value(&file) {
            Ok(value) => value,
            Err(_) => return,
        };
        drop(inner);
        if let Err(error) = write_json(&path, &value) {
            if let Some(app) = self.app() {
                app.shared.journal.write(
                    "server-error",
                    &format!("flow: could not write session state: {error}"),
                    None,
                );
            }
        }
    }

    /// Writes the reviewable artifacts beside the session's machine state.
    fn persist_artifacts(&self) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let (directory, session, goal_creation_active, persisted_goal) = {
            let inner = self.lock();
            let Some(session) = inner.session.clone() else {
                return;
            };
            (
                root.join(session.id.clone()),
                session,
                inner.goal_creation.is_some(),
                inner.persisted_goal.clone(),
            )
        };
        let mut next_persisted_goal = persisted_goal.clone();
        if !goal_creation_active && persisted_goal.as_deref() != Some(session.goal.as_str()) {
            if let Err(error) = write_text(&directory.join("goal.md"), &session.goal) {
                self.journal_error(&format!("flow: could not write session files: {error}"));
            } else {
                next_persisted_goal = Some(session.goal.clone());
            }
        }
        if let Err(error) = write_text(
            &directory.join("decision-board.md"),
            &session.decision_board,
        ) {
            self.journal_error(&format!("flow: could not write session files: {error}"));
        }
        if let Err(error) = write_json(
            &directory.join("accepted.json"),
            &json!({"signatures": session.accepted}),
        ) {
            self.journal_error(&format!("flow: could not write session files: {error}"));
        }
        if let Err(error) = write_json(
            &directory.join("changes.json"),
            &serde_json::to_value(&session.files).unwrap_or(Value::Array(Vec::new())),
        ) {
            self.journal_error(&format!("flow: could not write session files: {error}"));
        }
        self.lock().persisted_goal = next_persisted_goal;
    }

    fn journal_error(&self, message: &str) {
        if let Some(app) = self.app() {
            app.shared.journal.write("server-error", message, None);
        }
    }

    fn append_steering(&self, note: &FlowSteeringNote) -> Result<(), String> {
        let path = self.path("steering.jsonl")?;
        append_line(&path, &serde_json::to_value(note).unwrap_or(Value::Null))
            .map_err(|error| error.to_string())?;
        if let Some(app) = self.app() {
            let text: String = note.text.chars().take(200).collect();
            app.shared.journal.write(
                "activity",
                &format!("flow steering [{}] {text}", note.source),
                None,
            );
        }
        Ok(())
    }

    fn register_history(&self) {
        let mut inner = self.lock();
        let Some(session) = inner.session.as_ref() else {
            return;
        };
        if session.status != "merged" {
            return;
        }
        let entry = FlowHistoryEntry {
            session_id: session.id.clone(),
            goal: session.goal.clone(),
            pr: session.pr.clone(),
        };
        let mut history = vec![entry];
        history.extend(
            inner
                .history
                .iter()
                .filter(|existing| existing.session_id != session.id)
                .cloned(),
        );
        inner.history = history;
    }

    // ------------------------------------------------------------ restore

    async fn restore(self: &Arc<Self>) {
        {
            let mut inner = self.lock();
            inner.restoring = true;
        }
        self.restore_sessions().await;
        self.hold_restore_open().await;
        let waiters = {
            let mut inner = self.lock();
            inner.restoring = false;
            let _ = inner.restore_tx.send(true);
            std::mem::take(&mut inner.replay_waiters)
        };
        for waiter in waiters {
            self.replay_to(Some(&waiter));
        }
    }

    /// Keeps the restore open while the flow root holds [`RESTORE_HOLD_FILE`],
    /// so the contract corpus can pin what a read answers mid-restore. The
    /// bound is the one `wait_restored` allows, so a marker left behind cannot
    /// hold a dashboard's restore past it.
    async fn hold_restore_open(&self) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let marker = root.join(RESTORE_HOLD_FILE);
        let deadline = tokio::time::Instant::now() + RESTORE_BOUND;
        while marker.exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Restores the goal interview a stopped dashboard left behind: the same
    /// question, activity, and restore record. A live owner is adopted; an
    /// owner that is gone is resumed from its recorded OMP session, never
    /// replaced by a fresh interview.
    async fn restore_goal_interview(self: &Arc<Self>, session: &Session, directory: &Path) {
        let run_directory = crate::detached_run::detached_run_directory(
            &self.state_dir(),
            &self.repo_dir(),
            "flow-goal",
            &session.id,
        );
        if crate::detached_run::detached_run_closed_path(&run_directory).exists() {
            return;
        }
        let Some(state) = crate::detached_run::read_detached_run_state(&run_directory) else {
            return;
        };
        let liveness = crate::detached_run::detached_run_liveness(&state);
        let failed_resume = state.status == crate::detached_run::DetachedRunStatus::Failed
            && state.session_id.is_some()
            && state.question.is_some();
        if state.status.terminal() && !liveness.live && !failed_resume {
            return;
        }
        let question = state.question.as_ref().map(flow_question);
        if question.is_none() && !liveness.live {
            return;
        }
        let activity = merged_activity(crate::detached_run::read_detached_run_activity(
            &run_directory,
        ));
        let restore = read_goal_interview(directory).unwrap_or_else(|| GoalCreationRestore {
            session: Some(session.clone()),
            persisted_goal: self.lock().persisted_goal.clone(),
            goal_text: Some(session.goal.clone()),
            session_created: false,
        });
        let token = next_token();
        {
            let mut inner = self.lock();
            inner.goal_creation = Some(GoalCreation {
                token,
                activity: activity.clone(),
                question: question.clone(),
                agent: None,
                restore,
                error: None,
                resuming: false,
            });
        }
        self.broadcast(json!({"type": "flowGoalStarted"}));
        for text in &activity {
            self.broadcast(json!({"type": "flowActivity", "text": text}));
        }
        if let Some(question) = &question {
            self.broadcast(json!({
                "type": "flowQuestion",
                "target": "goal",
                "id": question.id,
                "message": question.message,
                "options": question.options,
            }));
        }
        self.publish();
        if liveness.live {
            if let Some(creation) = self.lock().goal_creation.as_mut() {
                if creation.token == token {
                    creation.resuming = true;
                }
            }
            let mode = Arc::clone(self);
            tokio::spawn(async move {
                mode.run_goal_attachment(token).await;
            });
            return;
        }
        let Some(session_id) = state.session_id else {
            let message = "The goal interview cannot resume because its OMP session id was not \
                           recorded. Cancel the interview and create the goal again.";
            self.set_goal_failure(token, message);
            return;
        };
        if failed_resume {
            let detail = state
                .error
                .clone()
                .unwrap_or_else(|| "the agent rejected the session".to_string());
            let message = format!(
                "The goal interview could not resume OMP session {session_id}: {detail} The \
                 question and activity are kept; retry to continue this interview."
            );
            self.set_goal_failure(token, &message);
            return;
        }
        {
            let mut inner = self.lock();
            if let Some(creation) = inner.goal_creation.as_mut() {
                if creation.token == token {
                    creation.resuming = true;
                }
            }
        }
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.run_goal_resume(token, session_id).await;
        });
    }

    async fn restore_sessions(self: &Arc<Self>) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&root) else {
            return;
        };
        let started_at = self.lock().started_at.clone();
        let mut sessions: Vec<(Session, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let directory = root.join(&id);
            let Some(stored) = read_json(&directory.join("session.json")) else {
                continue;
            };
            if stored.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                continue;
            }
            let Some(session) = parse_session(&stored, &id, &started_at) else {
                continue;
            };
            sessions.push((session, directory));
        }
        if sessions.is_empty() {
            return;
        }
        sessions.sort_by(|left, right| right.0.created_at.cmp(&left.0.created_at));
        // A merge's terminal write makes `pr.state` and `status` agree, so a
        // stored merged request beside any other status can only be an older
        // revision's torn state: finish that merge's cleanup and record it.
        for entry in sessions.iter_mut() {
            let merged_pr = entry.0.pr.as_ref().is_some_and(|pr| pr.state == "merged");
            if !merged_pr || entry.0.status == "merged" {
                continue;
            }
            entry.0.status = "merged".to_string();
            entry.0.question = None;
            entry.0.cleanup_pending = true;
        }
        {
            let mut inner = self.lock();
            inner.history = sessions
                .iter()
                .filter(|entry| entry.0.status == "merged")
                .map(|entry| FlowHistoryEntry {
                    session_id: entry.0.id.clone(),
                    goal: entry.0.goal.clone(),
                    pr: entry.0.pr.clone(),
                })
                .collect();
        }
        for entry in sessions.iter_mut() {
            if !entry.0.cleanup_pending {
                continue;
            }
            let leftover = self.cleanup_after_merge(&entry.0).await;
            entry.0.leftover = leftover.clone();
            entry.0.cleanup_pending = leftover.is_some();
            entry.0.updated_at = now_iso();
            let file = SessionFile {
                version: 2,
                session: &entry.0,
            };
            if let Ok(value) = serde_json::to_value(&file) {
                let _ = write_json(&entry.1.join("session.json"), &value);
            }
        }

        let Some(current) = sessions.iter_mut().find(|entry| entry.0.status != "merged") else {
            return;
        };
        let directory = current.1.clone();
        let session = &mut current.0;

        // The files beside the machine state are authoritative for the text a
        // developer or agent may have appended while the process was down.
        let stored_goal = read_text(&directory.join("goal.md"));
        if let Some(goal) = &stored_goal {
            session.goal = goal.clone();
        }
        session.decision_board = read_text(&directory.join("decision-board.md"))
            .or_else(|| read_text(&directory.join("decisions.md")))
            .unwrap_or_else(|| session.decision_board.clone());
        let acks: HashSet<String> = read_json_lines(&directory.join("steering-ack.jsonl"))
            .into_iter()
            .map(|entry| match entry {
                Value::String(id) => id,
                other => other.get("id").map(js_string_of).unwrap_or_default(),
            })
            .collect();
        for note in session.steering.iter_mut() {
            if acks.contains(&note.id) {
                note.status = "read".to_string();
            }
        }
        if let Some(verification) = read_json(&directory.join("verification.json")) {
            if verification.get("status").and_then(Value::as_str).is_some() {
                if let Ok(parsed) = serde_json::from_value::<FlowVerification>(verification) {
                    session.verification = Some(parsed);
                }
            }
        }
        let mut stored = std::mem::take(&mut session.checkpoints);
        for entry in read_json_lines(&directory.join("checkpoints.jsonl")) {
            // The agent's own record is authoritative for its commit; only the
            // commit itself is required, exactly as the reference decides.
            if let Some(checkpoint) = checkpoint_from_value(&entry) {
                stored.push(checkpoint);
            }
        }
        session.checkpoints = normalize_checkpoints(stored);

        let was_running = session.status == "running";
        // A detached implementation owner outlives the dashboard. Attaching to
        // it keeps the same run, worktree, and peer; only a run with no live
        // owner stopped.
        let adopted = was_running
            && crate::detached_run::detached_run_live(
                &self.state_dir(),
                &self.repo_dir(),
                "flow-implement",
                &session.id,
                &self.instance(),
            );
        if was_running && !adopted {
            session.status = "stopped".to_string();
        }
        session.question = None;
        let session_snapshot = session.clone();
        let missing_goal = stored_goal.clone();
        {
            let mut inner = self.lock();
            inner.session = Some(session_snapshot.clone());
            inner.persisted_goal = missing_goal;
            inner.ci_resolving.clear();
            inner.ci_attempts.clear();
        }
        self.persist();

        self.restore_goal_interview(&session_snapshot, &directory)
            .await;

        if adopted {
            let activity: Vec<String> = Vec::new();
            let token = next_token();
            {
                let mut inner = self.lock();
                inner.implementation = Some(Implementation {
                    token,
                    activity: activity.clone(),
                    agent: None,
                    finished: false,
                });
            }
            self.broadcast(json!({
                "type": "flowImplementationStarted",
                "sessionId": session_snapshot.id,
                "worktree": session_snapshot.worktree,
                "branch": session_snapshot.branch,
                "baseRevision": session_snapshot.base_revision,
            }));
            self.publish();
            let mode = Arc::clone(self);
            let adopted_session = session_snapshot.clone();
            let directory = directory.clone();
            tokio::spawn(async move {
                mode.run_implementation_peers(adopted_session, token, directory, true)
                    .await;
            });
        }

        if was_running && !adopted {
            let message = "The server restarted, so the Flow implementation stopped. Start it again to resume.";
            self.lock().restart_notice = Some(message.to_string());
            self.notice(message);
        }

        // Decisions are recomputed from the worktree without spawning a peer.
        let worktree = PathBuf::from(&session_snapshot.worktree);
        if worktree.exists() {
            if let Some(files) = self.compute_diff(&session_snapshot).await {
                let raw = read_json(&directory.join("decisions.json"))
                    .and_then(|value| value.get("decisions").cloned())
                    .or_else(|| {
                        read_json(&directory.join("widgets.json"))
                            .and_then(|value| value.get("widgets").cloned())
                    })
                    .filter(Value::is_array)
                    .and_then(|value| serde_json::from_value::<Vec<RawDecision>>(value).ok())
                    .unwrap_or_else(|| decisions_as_raw(&session_snapshot.decisions));
                // A list the retired fallback wrote names one file per decision,
                // so it is never republished: the session classifies its current
                // diff once again, and the board stays empty until that answer
                // arrives instead of showing a file-named row.
                let reclassify =
                    is_retired_per_file_fallback(&raw) || raw.iter().any(raw_is_server_fallback);
                let mut inner = self.lock();
                let Some(session) = inner
                    .session
                    .as_mut()
                    .filter(|s| s.id == session_snapshot.id)
                else {
                    return;
                };
                session.files = files.clone();
                session.decisions = if reclassify {
                    Vec::new()
                } else {
                    reconcile(&raw, &files, session)
                };
                session.last_diff_hash = Some(diff_hash(&files));
                drop(inner);
                self.persist();
                self.persist_artifacts();
                if reclassify {
                    // The empty list is the state the board reads while the
                    // classification runs, so the file and the frame agree.
                    let _ =
                        write_json(&directory.join("decisions.json"), &json!({"decisions": []}));
                    self.schedule_analysis();
                }
            }
        }
        self.publish();
        self.emit_sections(true, true);
        self.lock().quiet = true;
        let merged = self
            .lock()
            .session
            .as_ref()
            .is_some_and(|session| session.status == "merged");
        if !merged {
            self.start_watchdog();
        }
    }

    // ----------------------------------------------------------- commands

    async fn create_goal(self: &Arc<Self>, brief: Option<Value>) {
        if self.refuse_checkout_blocked("start") {
            return;
        }
        {
            let inner = self.lock();
            if inner.implementation.is_some() {
                drop(inner);
                self.error(
                    "The Flow implementation is running. Stop it before creating a new goal.",
                );
                return;
            }
            if inner.goal_creation.is_some() {
                drop(inner);
                self.error("A Flow goal creation is already active.");
                return;
            }
        }

        let (previous, persisted_goal, goal_text, session_created) = {
            let inner = self.lock();
            let previous = inner.session.clone();
            let persisted = inner.persisted_goal.clone();
            let goal_text = previous.as_ref().and_then(|session| {
                let root = self.live_flow_root()?;
                read_text(&root.join(&session.id).join("goal.md"))
            });
            let created = previous
                .as_ref()
                .is_none_or(|session| session.status == "merged");
            (previous, persisted, goal_text, created)
        };
        let restore = GoalCreationRestore {
            session: previous,
            persisted_goal,
            goal_text,
            session_created,
        };

        if restore.session_created {
            self.new_session();
            if self.lock().session.is_none() {
                return;
            }
        }

        // The operator's own words seed the interview: the peer reads this
        // file before it asks anything. A start with no brief removes the
        // previous one, so a later session never inherits stale context.
        let brief = brief
            .as_ref()
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty());
        if let Some(directory) = self.session_dir() {
            let path = directory.join("brief.md");
            match brief {
                Some(text) => {
                    if let Err(error) = write_text(&path, text) {
                        self.error(&format!(
                            "The Flow goal brief could not be written: {error}"
                        ));
                        return;
                    }
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }

        let token = next_token();
        {
            let mut inner = self.lock();
            inner.persisted_goal = None;
            inner.goal_creation = Some(GoalCreation {
                token,
                activity: Vec::new(),
                question: None,
                agent: None,
                restore: restore.clone(),
                error: None,
                resuming: false,
            });
        }
        if let Some(directory) = self.session_dir() {
            write_goal_interview(&directory, &restore);
        }
        self.broadcast(json!({"type": "flowGoalStarted"}));
        self.publish();
        self.spawn_goal_creation(token);
    }

    fn new_session(&self) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        if std::fs::create_dir_all(&root).is_err() {
            return;
        }
        let mut id = session_id();
        while root.join(&id).exists() {
            id = session_id();
        }
        let directory = root.join(&id);
        if std::fs::create_dir_all(&directory).is_err() {
            return;
        }
        let now = now_iso();
        let session = Session {
            id: id.clone(),
            base_revision: None,
            worktree: self.worktree_path(&id).to_string_lossy().into_owned(),
            branch: format!("flow/{id}"),
            status: "idle".to_string(),
            surgical_change: false,
            goal: String::new(),
            decision_board: String::new(),
            steering: Vec::new(),
            accepted: Vec::new(),
            decisions: Vec::new(),
            files: Vec::new(),
            checkpoints: Vec::new(),
            verification: None,
            blockers: Vec::new(),
            prs: Vec::new(),
            pr: None,
            agent_pull_requests: false,
            pr_error: None,
            leftover: None,
            cleanup_pending: false,
            question: None,
            pushed_tip: None,
            pr_failed_tip: None,
            last_diff_hash: None,
            created_at: now.clone(),
            updated_at: now,
        };
        {
            let mut inner = self.lock();
            inner.session = Some(session);
            inner.persisted_goal = None;
            inner.ci_resolving.clear();
            inner.ci_attempts.clear();
        }
        // The drop-down's list is determined when the session opens, so a
        // skill directory added or removed since then shows on the next view.
        self.refresh_skills();
        self.persist();
        self.persist_artifacts();
    }

    fn cancel_goal(&self) {
        let (creation, current) = {
            let mut inner = self.lock();
            let Some(creation) = inner.goal_creation.take() else {
                drop(inner);
                self.error("No Flow goal interview is active.");
                return;
            };
            (creation, inner.session.clone())
        };
        let restore = creation.restore.clone();
        if let Some(agent) = &creation.agent {
            agent.close();
        }
        if let Some(session) = current.as_ref() {
            self.stop_goal_run(&session.id);
        }
        if let Some(root) = self.live_flow_root() {
            if let Some(session) = current.as_ref() {
                remove_goal_interview(&root.join(&session.id));
            }
        }
        self.restore_canceled_goal(&restore, current.as_ref());
        self.broadcast(json!({"type": "flowGoalStopped", "completed": false}));
        self.publish();
    }

    fn restore_canceled_goal(&self, restore: &GoalCreationRestore, current: Option<&Session>) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        if restore.session_created {
            if let Some(current) = current {
                let directory = root.join(&current.id);
                // A canceled interview never reached implementation, so an
                // idle session with no worktree, pull request, or checkpoint is
                // the only directory this path may remove.
                let untouched = current.status == "idle"
                    && current.pr.is_none()
                    && current.checkpoints.is_empty()
                    && !Path::new(&current.worktree).exists();
                if !untouched {
                    self.journal_error(&format!(
                        "flow: canceled goal interview left {} because it holds work",
                        directory.display()
                    ));
                    return;
                }
                if let Err(error) = std::fs::remove_dir_all(&directory) {
                    self.journal_error(&format!(
                        "flow: could not remove {}: {error}",
                        directory.display()
                    ));
                    return;
                }
            }
        }
        {
            let mut inner = self.lock();
            inner.session = restore.session.clone();
            inner.persisted_goal = restore.persisted_goal.clone();
        }
        let Some(session) = &restore.session else {
            return;
        };
        if restore.session_created {
            return;
        }
        let goal_path = root.join(&session.id).join("goal.md");
        let result = match &restore.goal_text {
            // The interview unlinked goal.md and may have written a draft into
            // it; the accepted goal file returns byte for byte.
            None => std::fs::remove_file(&goal_path),
            Some(text) => write_text(&goal_path, text),
        };
        if let Err(error) = result {
            self.journal_error(&format!(
                "flow: could not restore {}: {error}",
                goal_path.display()
            ));
        }
    }

    /// The activity, question, and stderr callbacks one goal interview's
    /// peer publishes through, shared by a fresh, attached, or resumed owner.
    fn goal_callbacks(
        self: &Arc<Self>,
        token: u64,
    ) -> (
        crate::detached_run::ActivityCallback,
        crate::detached_run::QuestionCallback,
        crate::detached_run::StderrCallback,
    ) {
        let mode = Arc::clone(self);
        let on_activity: crate::detached_run::ActivityCallback =
            Arc::new(move |activity: crate::acp::AcpActivity| {
                let append = {
                    let mut inner = mode.lock();
                    let Some(creation) = inner.goal_creation.as_mut() else {
                        return;
                    };
                    if creation.token != token {
                        return;
                    }
                    let append = activity.append && !creation.activity.is_empty();
                    if append {
                        if let Some(last) = creation.activity.last_mut() {
                            last.push_str(&activity.text);
                        }
                    } else {
                        creation.activity.push(activity.text.clone());
                    }
                    append
                };
                mode.broadcast(json!({
                    "type": "flowActivity",
                    "text": activity.text,
                    "append": append,
                }));
            });
        let question_mode = Arc::clone(self);
        let on_question: crate::detached_run::QuestionCallback =
            Arc::new(move |question: AcpQuestion| {
                let accepted = {
                    let mut inner = question_mode.lock();
                    let Some(creation) = inner.goal_creation.as_mut() else {
                        return;
                    };
                    if creation.token != token {
                        return;
                    }
                    creation.question = Some(flow_question(&question));
                    true
                };
                if accepted {
                    if let Some(app) = question_mode.app() {
                        app.shared
                            .journal
                            .write("question", &question.message, Some("flow:goal"));
                    }
                    question_mode.broadcast(json!({
                        "type": "flowQuestion",
                        "target": "goal",
                        "id": question.id,
                        "message": question.message,
                        "options": question.options,
                    }));
                }
            });
        let stderr_mode = Arc::clone(self);
        let on_stderr: crate::detached_run::StderrCallback = Arc::new(move |text: String| {
            if let Some(app) = stderr_mode.app() {
                app.shared.journal.write("acp-stderr", &text, None);
            }
        });
        (on_activity, on_question, on_stderr)
    }

    /// The peer options one goal interview owner starts, attaches, or resumes
    /// with. The run key is the Flow session id, so a stale interview can
    /// never be restored into another session.
    async fn goal_options(
        self: &Arc<Self>,
        token: u64,
        skip_activity: usize,
    ) -> Result<DetachedPeerOptions, String> {
        let environment = self.peer_environment().await?;
        let command = self.agent_command().ok_or_else(|| {
            "The goal interview cannot start because no agent command is configured.".to_string()
        })?;
        let session = self
            .lock()
            .session
            .clone()
            .ok_or_else(|| "No Flow session exists.".to_string())?;
        let repo_dir = self.repo_dir();
        let (activity, question, stderr) = self.goal_callbacks(token);
        let mut options = DetachedPeerOptions::new(
            repo_dir.clone(),
            self.state_dir(),
            "flow-goal",
            session.id,
            self.instance(),
            command,
            repo_dir.to_string_lossy().into_owned(),
        )
        .env(environment)
        .skip_activity(skip_activity)
        .activity(activity)
        .question(question)
        .stderr(stderr);
        options.harness_version = self.harness_version();
        Ok(options)
    }

    fn claim_goal_agent(&self, token: u64, agent: &Arc<DetachedPeer>) -> bool {
        let mut inner = self.lock();
        match inner.goal_creation.as_mut() {
            Some(creation) if creation.token == token => {
                creation.agent = Some(Arc::clone(agent));
                creation.resuming = false;
                true
            }
            _ => false,
        }
    }

    fn goal_current_activity(self: &Arc<Self>, token: u64) -> usize {
        self.lock()
            .goal_creation
            .as_ref()
            .filter(|creation| creation.token == token)
            .map(|creation| creation.activity.len())
            .unwrap_or(0)
    }

    async fn run_goal_creation(self: &Arc<Self>, token: u64) {
        let Some(directory) = self.session_dir() else {
            return;
        };
        // Drop the previous interview's goal first: only a file this turn
        // writes may be accepted, never a draft an interrupted peer or an
        // earlier interview left behind.
        let goal_path = directory.join("goal.md");
        let _ = std::fs::remove_file(&goal_path);

        let options = match self
            .goal_options(token, self.goal_current_activity(token))
            .await
        {
            Ok(options) => options,
            Err(message) => {
                if self.goal_creation_current(token) {
                    self.error(&message);
                    self.finish_goal_creation(false);
                }
                return;
            }
        };
        // A disposal during provider selection clears the interview; no peer
        // may be constructed for an owner that is gone.
        if !self.goal_creation_current(token) {
            return;
        }
        let agent = DetachedPeer::new(options);
        if !self.claim_goal_agent(token, &agent) {
            agent.close();
            return;
        }

        // The interview runs until the agent finishes, fails, or the operator
        // cancels it; no wall-clock limit ends it.
        let prompt = format!("/flow-goal {}", directory.display());
        let outcome = agent.run(&prompt).await;
        self.settle_goal_outcome(token, outcome);
    }

    /// Reattaches to the live owner a replacement found, keeping its journal
    /// and its pending question instead of starting a second interview.
    async fn run_goal_attachment(self: &Arc<Self>, token: u64) {
        let skip = self.goal_current_activity(token);
        let mut options = match self.goal_options(token, skip).await {
            Ok(options) => options,
            Err(message) => {
                self.goal_failure(token, &message);
                return;
            }
        };
        options.attach_only = true;
        let agent = DetachedPeer::new(options);
        if !self.claim_goal_agent(token, &agent) {
            agent.close();
            return;
        }
        let outcome = agent.run("").await;
        self.settle_goal_outcome(token, outcome);
    }

    /// Resumes the interview's own OMP session once its owner is gone. The
    /// run keeps its question and journal; only the peer is new.
    async fn run_goal_resume(self: &Arc<Self>, token: u64, session_id: String) {
        let skip = self.goal_current_activity(token);
        let options = match self.goal_options(token, skip).await {
            Ok(options) => options,
            Err(message) => {
                self.goal_resume_failure(token, &session_id, &message);
                return;
            }
        };
        let agent = DetachedPeer::new(options);
        if !self.claim_goal_agent(token, &agent) {
            agent.close();
            return;
        }
        let outcome = agent.resume_loaded(&session_id).await;
        if !self.goal_creation_current(token) {
            return;
        }
        match outcome {
            Ok(DetachedRunOutcome::Completed) => self.finish_goal_creation(true),
            Ok(DetachedRunOutcome::Preserved) | Ok(DetachedRunOutcome::Attached) => {}
            Ok(DetachedRunOutcome::Stopped) | Ok(DetachedRunOutcome::Cancelled) => {
                self.finish_goal_creation(false);
            }
            Err(error) => self.goal_resume_failure(token, &session_id, &error),
        }
    }

    fn settle_goal_outcome(
        self: &Arc<Self>,
        token: u64,
        outcome: Result<DetachedRunOutcome, String>,
    ) {
        if !self.goal_creation_current(token) {
            return;
        }
        match outcome {
            Ok(DetachedRunOutcome::Completed) => self.finish_goal_creation(true),
            Ok(DetachedRunOutcome::Preserved) | Ok(DetachedRunOutcome::Attached) => {}
            Ok(DetachedRunOutcome::Stopped) | Ok(DetachedRunOutcome::Cancelled) => {
                self.finish_goal_creation(false);
            }
            Err(error) => {
                let session = self
                    .lock()
                    .session
                    .as_ref()
                    .map(|session| session.id.clone());
                match session.and_then(|id| {
                    crate::detached_run::read_detached_run_state(
                        &crate::detached_run::detached_run_directory(
                            &self.state_dir(),
                            &self.repo_dir(),
                            "flow-goal",
                            &id,
                        ),
                    )
                    .and_then(|state| state.session_id)
                }) {
                    Some(session_id) => self.goal_resume_failure(token, &session_id, &error),
                    None => self.goal_failure(token, &error),
                }
            }
        }
    }

    fn goal_failure(self: &Arc<Self>, token: u64, error: &str) {
        let message = format!(
            "The goal interview was interrupted: {error} Retry to resume it; the question and \
             activity are kept."
        );
        self.set_goal_failure(token, &message);
    }

    fn goal_resume_failure(self: &Arc<Self>, token: u64, session_id: &str, error: &str) {
        let message = format!(
            "The goal interview could not resume OMP session {session_id}: {error} The question \
             and activity are kept; retry to continue this interview."
        );
        self.set_goal_failure(token, &message);
    }

    fn set_goal_failure(self: &Arc<Self>, token: u64, message: &str) {
        let accepted = {
            let mut inner = self.lock();
            match inner.goal_creation.as_mut() {
                Some(creation) if creation.token == token => {
                    creation.error = Some(message.to_string());
                    creation.resuming = false;
                    if let Some(agent) = creation.agent.take() {
                        agent.detach();
                    }
                    true
                }
                _ => false,
            }
        };
        if accepted {
            self.broadcast(json!({"type": "flowError", "message": message}));
            self.publish();
        }
    }

    /// Retries a failed resume with the session id the run recorded. It never
    /// opens a new session and never starts a second owner.
    fn retry_goal_resume(self: &Arc<Self>) {
        let session = self
            .lock()
            .session
            .as_ref()
            .map(|session| session.id.clone());
        let Some(session) = session else {
            self.error("No Flow session exists.");
            return;
        };
        let state = crate::detached_run::read_detached_run_state(
            &crate::detached_run::detached_run_directory(
                &self.state_dir(),
                &self.repo_dir(),
                "flow-goal",
                &session,
            ),
        );
        let Some(session_id) = state.and_then(|state| state.session_id) else {
            let message = "The goal interview cannot resume because its OMP session id was not \
                           recorded. Cancel the interview and create the goal again.";
            {
                let mut inner = self.lock();
                match inner.goal_creation.as_mut() {
                    Some(creation) => {
                        creation.error = Some(message.to_string());
                        creation.resuming = false;
                    }
                    None => {
                        drop(inner);
                        self.error("No Flow goal interview is active.");
                        return;
                    }
                }
            }
            self.broadcast(json!({"type": "flowError", "message": message}));
            self.publish();
            return;
        };
        let token = {
            let mut inner = self.lock();
            let Some(creation) = inner.goal_creation.as_mut() else {
                drop(inner);
                self.error("No Flow goal interview is active.");
                return;
            };
            if creation.resuming {
                drop(inner);
                self.error("The goal interview is already resuming its OMP session.");
                return;
            }
            if creation.agent.as_ref().is_some_and(|agent| !agent.closed()) {
                drop(inner);
                self.error("The goal interview is already attached to a live owner.");
                return;
            }
            creation.resuming = true;
            creation.error = None;
            creation.token
        };
        self.publish();
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.run_goal_resume(token, session_id).await;
        });
    }

    /// Ends the run a canceled interview owned, so no later restore revives it.
    fn stop_goal_run(&self, session_id: &str) {
        let directory = crate::detached_run::detached_run_directory(
            &self.state_dir(),
            &self.repo_dir(),
            "flow-goal",
            session_id,
        );
        if !directory.exists() {
            return;
        }
        let _ = std::fs::write(
            crate::detached_run::detached_run_closed_path(&directory),
            format!("{}\n", crate::providers::now_millis()),
        );
        crate::detached_run::write_detached_run_command(
            &crate::detached_run::detached_run_control_directory(&directory),
            &crate::detached_run::DetachedRunCommand::Stop,
        );
    }

    fn goal_creation_current(&self, token: u64) -> bool {
        self.lock()
            .goal_creation
            .as_ref()
            .is_some_and(|creation| creation.token == token)
    }

    fn finish_goal_creation(&self, read_file: bool) {
        let (creation, session) = {
            let mut inner = self.lock();
            let Some(creation) = inner.goal_creation.take() else {
                return;
            };
            let Some(session) = inner.session.clone() else {
                return;
            };
            (creation, session)
        };
        if let Some(agent) = &creation.agent {
            agent.close();
        }
        let Some(root) = self.live_flow_root() else {
            return;
        };
        remove_goal_interview(&root.join(&session.id));
        let goal_path = root.join(&session.id).join("goal.md");
        let text = if read_file {
            read_text(&goal_path)
        } else {
            None
        };
        let accepted = text.filter(|text| !text.trim().is_empty());
        let Some(text) = accepted else {
            if read_file {
                self.error("The Flow goal interview wrote no goal.");
            }
            // A failed or interrupted interview must not leave its truncated
            // draft where the session's accepted goal belongs.
            self.persist_artifacts();
            self.broadcast(json!({"type": "flowGoalStopped", "completed": false}));
            self.publish();
            return;
        };
        {
            let mut inner = self.lock();
            let Some(session) = inner.session.as_mut() else {
                return;
            };
            session.goal = text.clone();
        }
        self.persist();
        self.persist_artifacts();
        self.broadcast(json!({"type": "flowGoalStopped", "completed": true, "text": text}));
        self.publish();
    }

    async fn start_implementation(self: &Arc<Self>) {
        self.refresh_skills();
        if self.refuse_checkout_blocked("start") {
            return;
        }
        let (token, session) = {
            let mut inner = self.lock();
            let Some(session) = inner.session.clone() else {
                drop(inner);
                self.error("Create a Flow goal before starting the implementation.");
                return;
            };
            if session.status == "merged"
                || session.pr.as_ref().is_some_and(|pr| pr.state == "merged")
            {
                let merged_pr = session.pr.as_ref().filter(|pr| pr.state == "merged");
                let message = match merged_pr {
                    None => "This Flow session is merged. Create a new Flow goal to start again.".to_string(),
                    Some(pr) => format!(
                        "The pull request #{} ({}) is already merged, so this Flow session cannot start again. Create a new Flow goal.",
                        pr.number, pr.url
                    ),
                };
                drop(inner);
                self.error(&message);
                return;
            }
            if inner.goal_creation.is_some() {
                drop(inner);
                self.error("The Flow goal interview is active.");
                return;
            }
            if session.goal.trim().is_empty() {
                drop(inner);
                self.error("The Flow goal is empty.");
                return;
            }
            if inner.implementation.is_some() {
                drop(inner);
                self.error("The Flow implementation is already running.");
                return;
            }
            // Claim the slot before the first await. The base fetch and the
            // worktree check are asynchronous, and a second Start that lands
            // inside them would otherwise pass the guard and spawn a second
            // peer in the same worktree.
            let token = next_token();
            inner.implementation = Some(Implementation {
                token,
                activity: Vec::new(),
                agent: None,
                finished: false,
            });
            (token, session)
        };
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.run_start_implementation(token, session).await;
        });
    }

    async fn run_start_implementation(self: Arc<Self>, token: u64, mut session: Session) {
        let base = self.resolve_base().await;
        let Some(base) = base else {
            {
                let mut inner = self.lock();
                if inner
                    .implementation
                    .as_ref()
                    .is_some_and(|implementation| implementation.token == token)
                {
                    inner.implementation = None;
                }
            }
            self.error(
                "Could not start the Flow implementation: neither origin/main nor main exists.",
            );
            return;
        };
        if session.base_revision.is_none() {
            session.base_revision = Some(base.clone());
        }
        let created = self.ensure_worktree(&session, &base).await;
        if !created {
            let mut inner = self.lock();
            if inner
                .implementation
                .as_ref()
                .is_some_and(|implementation| implementation.token == token)
            {
                inner.implementation = None;
            }
            drop(inner);
            return;
        }
        // Stop or dispose released the claim while the worktree was being
        // prepared; no peer may start without holding the slot.
        let still_claimed = {
            let mut inner = self.lock();
            if inner
                .implementation
                .as_ref()
                .is_none_or(|implementation| implementation.token != token)
            {
                false
            } else {
                let Some(current) = inner
                    .session
                    .as_mut()
                    .filter(|current| current.id == session.id)
                else {
                    return;
                };
                current.base_revision = session.base_revision.clone();
                current.status = "running".to_string();
                session.status = "running".to_string();
                inner.quiet = false;
                inner.restart_notice = None;
                true
            }
        };
        if !still_claimed {
            return;
        }
        self.persist();
        self.broadcast(json!({
            "type": "flowImplementationStarted",
            "sessionId": session.id,
            "worktree": session.worktree,
            "branch": session.branch,
            "baseRevision": session.base_revision,
        }));
        self.publish();
        self.start_watchdog();
        {
            let mode = Arc::clone(&self);
            tokio::spawn(async move {
                mode.tick().await;
            });
        }
        let Some(directory) = self.session_dir() else {
            return;
        };
        if let Err(error) = sync_surgical_change_document(&directory, session.surgical_change) {
            self.journal_error(&format!(
                "flow: could not write the surgical change directive: {error}"
            ));
        }
        let mode = Arc::clone(&self);
        tokio::spawn(async move {
            mode.run_implementation_peers(session, token, directory, false)
                .await;
        });
    }

    async fn run_implementation_peers(
        self: &Arc<Self>,
        session: Session,
        token: u64,
        directory: PathBuf,
        attach: bool,
    ) {
        let environment = match self.peer_environment().await {
            Ok(environment) => environment,
            Err(message) => {
                if self.implementation_current(token) {
                    self.error(&message);
                    self.finish_implementation();
                }
                return;
            }
        };
        if !self.implementation_current(token) {
            return;
        }
        let Some(command) = self.agent_command() else {
            return;
        };
        let mode = Arc::clone(self);
        let on_activity: crate::detached_run::ActivityCallback =
            Arc::new(move |activity: crate::acp::AcpActivity| {
                let (append, markers) = {
                    let mut inner = mode.lock();
                    let Some(implementation) = inner.implementation.as_mut() else {
                        return;
                    };
                    if implementation.token != token {
                        return;
                    }
                    let append = activity.append && !implementation.activity.is_empty();
                    if append {
                        if let Some(last) = implementation.activity.last_mut() {
                            last.push_str(&activity.text);
                        }
                    } else {
                        implementation.activity.push(activity.text.clone());
                    }
                    let mut markers: Vec<String> = Vec::new();
                    if activity.text.contains(BLOCKER_MARKER) {
                        for line in implementation.activity.iter() {
                            if let Some(index) = line.find(BLOCKER_MARKER) {
                                markers
                                    .push(line[index + BLOCKER_MARKER.len()..].trim().to_string());
                            }
                        }
                    }
                    (append, markers)
                };
                mode.broadcast(json!({
                    "type": "flowActivity",
                    "text": activity.text,
                    "append": append,
                }));
                for marker in markers {
                    mode.add_blocker(&marker);
                }
            });
        let question_mode = Arc::clone(self);
        let on_question: crate::detached_run::QuestionCallback =
            Arc::new(move |question: AcpQuestion| {
                let accepted = {
                    let mut inner = question_mode.lock();
                    let Some(implementation) = inner.implementation.as_ref() else {
                        return;
                    };
                    if implementation.token != token {
                        return;
                    }
                    let Some(session) = inner.session.as_mut() else {
                        return;
                    };
                    session.question = Some(flow_question(&question));
                    true
                };
                if accepted {
                    question_mode.persist();
                    question_mode.broadcast(json!({
                        "type": "flowQuestion",
                        "target": "implementation",
                        "id": question.id,
                        "message": question.message,
                        "options": question.options,
                    }));
                }
            });
        let stderr_mode = Arc::clone(self);
        let on_stderr: crate::detached_run::StderrCallback = Arc::new(move |text: String| {
            if let Some(app) = stderr_mode.app() {
                app.shared.journal.write("acp-stderr", &text, None);
            }
        });
        let skip_activity = self
            .lock()
            .implementation
            .as_ref()
            .filter(|implementation| implementation.token == token)
            .map(|implementation| implementation.activity.len())
            .unwrap_or(0);
        let mut options = DetachedPeerOptions::new(
            self.repo_dir(),
            self.state_dir(),
            "flow-implement",
            session.id.clone(),
            self.instance(),
            command,
            session.worktree.clone(),
        )
        .env(environment)
        .skip_activity(skip_activity)
        .attach_only(attach)
        .activity(on_activity)
        .question(on_question)
        .stderr(on_stderr);
        options.harness_version = self.harness_version();
        let agent = DetachedPeer::new(options);
        let attached_question = if attach {
            agent.state().and_then(|state| state.question)
        } else {
            None
        };
        {
            let mut inner = self.lock();
            if let Some(question) = attached_question {
                if let Some(session) = inner.session.as_mut() {
                    session.question = Some(flow_question(&question));
                }
            }
            match inner.implementation.as_mut() {
                Some(implementation) if implementation.token == token => {
                    implementation.agent = Some(Arc::clone(&agent));
                }
                _ => {
                    drop(inner);
                    agent.close();
                    return;
                }
            }
        }
        if attach {
            self.persist();
        }

        let prompt = if attach {
            String::new()
        } else {
            format!("/flow-implement {}", directory.display())
        };
        let outcome = agent.run(&prompt).await;
        if !self.implementation_current(token) {
            agent.close();
            return;
        }
        match outcome {
            Ok(DetachedRunOutcome::Completed) => {
                if let Some(implementation) = self.lock().implementation.as_mut() {
                    implementation.finished = true;
                }
                self.finish_implementation();
            }
            Ok(DetachedRunOutcome::Preserved) => {}
            Ok(DetachedRunOutcome::Attached)
            | Ok(DetachedRunOutcome::Stopped)
            | Ok(DetachedRunOutcome::Cancelled) => {
                self.finish_implementation();
            }
            Err(error) => {
                self.error(&error);
                self.finish_implementation();
            }
        }
    }

    fn implementation_current(&self, token: u64) -> bool {
        self.lock()
            .implementation
            .as_ref()
            .is_some_and(|implementation| implementation.token == token)
    }

    fn finish_implementation(self: &Arc<Self>) {
        let mut inner = self.lock();
        let Some(implementation) = inner.implementation.take() else {
            return;
        };
        if let Some(agent) = &implementation.agent {
            agent.close();
        }
        let changed = if let Some(session) = inner.session.as_mut() {
            if session.status == "running" {
                session.status = "stopped".to_string();
                session.question = None;
                session.updated_at = now_iso();
                true
            } else {
                false
            }
        } else {
            false
        };
        drop(inner);
        if changed {
            self.persist();
        }
        self.broadcast(json!({"type": "flowStopped"}));
        self.publish();
        // The change set is complete, so its review list is classified now,
        // before a page can accept a decision the next analysis would rename.
        self.schedule_analysis();
        self.spawn_tick();
    }

    fn spawn_tick(self: &Arc<Self>) {
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.tick().await;
        });
    }

    fn stop_implementation(self: &Arc<Self>) {
        if self.lock().implementation.is_none() {
            self.error("The Flow implementation is not running.");
            return;
        }
        self.finish_implementation();
    }

    /// Stores one session's surgical-change choice. Only an idle session may
    /// change it: a live run already started from the value it read.
    fn set_surgical_change(&self, enabled: Option<Value>) {
        let enabled = match enabled {
            Some(Value::Bool(enabled)) => enabled,
            _ => {
                self.error("A surgical change setting needs a boolean value.");
                return;
            }
        };
        let directory = {
            let mut inner = self.lock();
            if inner.restoring {
                drop(inner);
                self.error("The Flow session is still restoring.");
                return;
            }
            if inner.implementation.is_some()
                || inner
                    .session
                    .as_ref()
                    .is_some_and(|session| session.status == "running")
            {
                drop(inner);
                self.error("Change the surgical change setting while the implementation is idle.");
                return;
            }
            let Some(session) = inner.session.as_mut() else {
                drop(inner);
                self.error("No Flow session exists.");
                return;
            };
            if session.surgical_change == enabled {
                return;
            }
            session.surgical_change = enabled;
            self.live_flow_root().map(|root| root.join(&session.id))
        };
        self.persist();
        if let Some(directory) = directory {
            if let Err(error) = sync_surgical_change_document(&directory, enabled) {
                self.journal_error(&format!(
                    "flow: could not write the surgical change directive: {error}"
                ));
            }
        }
        self.publish();
    }

    // ------------------------------------------------------------ worktree

    async fn git(&self, cwd: &Path, args: &[&str]) -> GitResult {
        run_git(cwd, args, &git_env(), COMMAND_TIMEOUT_MS).await
    }

    async fn resolve_base(&self) -> Option<String> {
        let repo = self.repo_dir();
        let _ = self.git(&repo, &["fetch", "origin", "main"]).await;
        for reference in ["origin/main", "main"] {
            let verify = format!("{reference}^{{commit}}");
            let result = self.git(&repo, &["rev-parse", "--verify", &verify]).await;
            let revision = result.stdout.trim().to_string();
            if result.code == 0 && !revision.is_empty() {
                return Some(revision);
            }
        }
        None
    }

    async fn ensure_worktree(&self, session: &Session, base: &str) -> bool {
        let repo = self.repo_dir();
        if Path::new(&session.worktree).exists() {
            let inside = self
                .git(
                    Path::new(&session.worktree),
                    &["rev-parse", "--show-toplevel"],
                )
                .await;
            if inside.code == 0 {
                return true;
            }
        }
        let _ = std::fs::create_dir_all(repo.join(".worktree"));
        let branch_ref = format!("refs/heads/{}", session.branch);
        let branch = self
            .git(&repo, &["rev-parse", "--verify", &branch_ref])
            .await;
        let added = if branch.code == 0 {
            self.git(
                &repo,
                &["worktree", "add", &session.worktree, &session.branch],
            )
            .await
        } else {
            self.git(
                &repo,
                &[
                    "worktree",
                    "add",
                    "-b",
                    &session.branch,
                    &session.worktree,
                    base,
                ],
            )
            .await
        };
        if added.code != 0 {
            let detail = added.stderr.trim();
            let detail = if detail.is_empty() {
                format!("exit code {}", added.code)
            } else {
                detail.to_string()
            };
            self.error(&format!("Could not create the Flow worktree: {detail}"));
            return false;
        }
        true
    }

    async fn is_clean(&self, worktree: &str) -> bool {
        let result = self
            .git(Path::new(worktree), &["status", "--porcelain"])
            .await;
        if result.code != 0 {
            return false;
        }
        result.stdout.trim().is_empty()
    }

    // ------------------------------------------------------------- watcher

    fn start_watchdog(self: &Arc<Self>) {
        let watch_ms = self.watch_ms();
        let mut inner = self.lock();
        if inner.timer.is_some() || inner.disposed {
            return;
        }
        let mode = Arc::clone(self);
        let handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(watch_ms));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // `setInterval` waits one period before its first tick.
            interval.tick().await;
            loop {
                interval.tick().await;
                if mode.lock().disposed || mode.lock().timer.is_none() {
                    break;
                }
                mode.tick().await;
            }
        });
        inner.timer = Some(handle.abort_handle());
    }

    fn stop_watchdog(&self) {
        let mut inner = self.lock();
        if let Some(timer) = inner.timer.take() {
            timer.abort();
        }
    }

    async fn tick(self: &Arc<Self>) {
        {
            let mut inner = self.lock();
            if inner.disposed {
                return;
            }
            if inner.ticking {
                inner.tick_queued = true;
                return;
            }
            inner.ticking = true;
        }
        loop {
            self.tick_once().await;
            let queued = {
                let mut inner = self.lock();
                if inner.tick_queued {
                    inner.tick_queued = false;
                    true
                } else {
                    inner.ticking = false;
                    false
                }
            };
            if !queued {
                break;
            }
        }
    }

    async fn tick_once(self: &Arc<Self>) {
        let session = {
            let inner = self.lock();
            if inner.disposed {
                return;
            }
            match inner.session.clone() {
                Some(session) => session,
                None => {
                    drop(inner);
                    self.stop_watchdog();
                    return;
                }
            }
        };
        if session.status == "merged" {
            self.stop_watchdog();
            return;
        }
        if !Path::new(&session.worktree).exists() {
            return;
        }

        if self.sync_recorded_pull_requests(&session) {
            self.schedule_readiness();
        }
        self.sync_checkpoints(&session).await;
        let Some(files) = self.compute_diff(&session).await else {
            return;
        };
        let hash = diff_hash(&files);
        let changed = session.last_diff_hash.as_deref() != Some(hash.as_str());
        let (files_changed, decisions_cleared) = {
            let mut inner = self.lock();
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session.id)
            else {
                return;
            };
            current.files = files.clone();
            let mut decisions_cleared = false;
            if changed && files.is_empty() {
                current.decisions = Vec::new();
                current.accepted = Vec::new();
                decisions_cleared = true;
            }
            if changed {
                current.last_diff_hash = Some(hash.clone());
            }
            if changed {
                // A new change set starts its own analysis; an armed retry for
                // the previous diff would classify files the session no longer
                // carries.
                inner.analyst_retry = None;
            }
            (changed, decisions_cleared)
        };
        if decisions_cleared {
            self.broadcast(json!({"type": "flowDecisions", "decisions": []}));
        }
        if files_changed {
            self.persist();
            self.broadcast(json!({"type": "flowFiles", "files": files}));
        }
        self.persist_artifacts();
        if files_changed && !files.is_empty() {
            let quiet = self.lock().quiet;
            if quiet {
                // A restored session recomputes its review list without
                // spawning a peer; the analyst runs again only after the
                // implementation starts. A review list the analyst already
                // produced stays: a tick that lands just after the final
                // checkpoint replays the same change set, and replacing the
                // decisions the page is reviewing would rename the ids under an
                // accepted decision, an open conversation, or a conclusion.
                let decisions = {
                    let mut inner = self.lock();
                    let Some(current) = inner
                        .session
                        .as_mut()
                        .filter(|current| current.id == session.id)
                    else {
                        return;
                    };
                    if current.decisions.is_empty() {
                        current.decisions = reconcile(&[], &files, current);
                    }
                    let decisions = current.decisions.clone();
                    current.accepted.retain(|signature| {
                        decisions.iter().any(|decision| &decision.id == signature)
                    });
                    decisions
                };
                self.persist();
                self.persist_artifacts();
                self.broadcast(json!({"type": "flowDecisions", "decisions": decisions}));
            } else if self
                .lock()
                .session
                .as_ref()
                .is_some_and(|current| current.status != "running")
            {
                // While the implementation keeps writing the change set, each
                // analysis would name a different diff and its ids would churn
                // under a page already reviewing them. The review list is
                // classified once the peer stops, over the completed diff.
                self.schedule_analysis();
            }
        } else {
            // The diff settled and its classification failed: this is the tick
            // that gives it the one retry.
            self.retry_analysis_if_due();
        }
        self.sync_steering_acks();
        self.sync_verification();
        self.sync_blockers();
        if files_changed {
            self.publish();
        }
    }

    async fn compute_diff(&self, session: &Session) -> Option<Vec<FlowFile>> {
        let base = session.base_revision.clone()?;
        let worktree = Path::new(&session.worktree);
        let tracked = self
            .git(
                worktree,
                &["diff", "--no-color", "--no-ext-diff", &base, "--"],
            )
            .await;
        if tracked.code != 0 {
            return None;
        }
        let status = self
            .git(
                worktree,
                &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
            )
            .await;
        if status.code != 0 {
            return None;
        }

        let mut files: Vec<FlowFile> = diff_files(&tracked.stdout);
        let mut by_path: HashMap<String, usize> = HashMap::new();
        for (index, file) in files.iter().enumerate() {
            by_path.insert(file.path.clone(), index);
        }
        for (status, path) in parse_status_z(&status.stdout) {
            if status == "untracked" {
                if by_path.contains_key(&path) {
                    continue;
                }
                let Some(file) = untracked_file(worktree, &path) else {
                    continue;
                };
                by_path.insert(path.clone(), files.len());
                files.push(file);
                continue;
            }
            let Some(index) = by_path.get(&path).copied() else {
                continue;
            };
            if matches!(status.as_str(), "added" | "deleted" | "renamed") {
                files[index].status = status;
            }
        }
        files.sort_by(|left, right| left.path.cmp(&right.path));
        Some(files)
    }

    fn schedule_analysis(self: &Arc<Self>) {
        let mut inner = self.lock();
        if inner.analyst_pending {
            return;
        }
        if inner.analyst.is_some() {
            inner.analyst_pending = true;
            return;
        }
        drop(inner);
        self.start_analyst();
    }

    /// Starts the one retry a failed classification is owed. The turn that
    /// produces the review list runs once per change set, and the diff stops
    /// changing when the implementation does, so a failed turn that is not
    /// retried leaves the session unclassified forever. A retry is
    /// due only while that same diff is current and no analyst is live; a
    /// turn that fails again settles on the one unclassified decision.
    fn retry_analysis_if_due(self: &Arc<Self>) {
        let ready = {
            let mut inner = self.lock();
            if inner.disposed || inner.quiet || inner.analyst.is_some() {
                return;
            }
            let due = {
                let Some(current) = inner.session.as_ref() else {
                    return;
                };
                if current.status == "running" {
                    return;
                }
                let Some(retry) = inner.analyst_retry.as_ref() else {
                    return;
                };
                if current.last_diff_hash.as_deref() != Some(retry.hash.as_str()) {
                    return;
                }
                retry.due
            };
            let Some(due) = due else {
                return;
            };
            if std::time::Instant::now() < due {
                return;
            }
            // The retry is spent here, so a second failed turn arms nothing.
            if let Some(retry) = inner.analyst_retry.as_mut() {
                retry.due = None;
            }
            true
        };
        if ready {
            self.schedule_analysis();
        }
    }

    fn start_analyst(self: &Arc<Self>) {
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(message) = mode.run_analyst().await {
                mode.journal_error(&format!("flow analyst failed: {message}"));
            }
        });
    }

    async fn run_analyst(self: &Arc<Self>) -> Result<(), String> {
        let (session, directory) = {
            let inner = self.lock();
            let Some(session) = inner.session.clone() else {
                return Ok(());
            };
            let Some(root) = self.live_flow_root() else {
                return Ok(());
            };
            let directory = root.join(&session.id);
            (session, directory)
        };
        let files = session.files.clone();
        if files.is_empty() {
            return Ok(());
        }

        let request = json!({
            "goal": session.goal,
            "decisionBoard": session.decision_board,
            "files": files.iter().map(|file| json!({
                "path": file.path,
                "status": file.status,
                "insertions": file.insertions,
                "deletions": file.deletions,
                "diff": file.diff,
            })).collect::<Vec<_>>(),
            "previous": session.decisions,
        });
        // Every file this turn reads and writes belongs to the session captured
        // at entry. A merge followed by createGoal replaces the session while
        // the turn is live; `path()` would then address the replacement.
        let request_path = directory.join("request.json");
        let decisions_path = directory.join("decisions.json");
        let _ = write_json(&request_path, &request);
        // A stale result must never be mistaken for this run's answer.
        let _ = std::fs::write(&decisions_path, "");

        let mut context_parts: Vec<String> = vec![
            "Session goal:".to_string(),
            session.goal.clone(),
            String::new(),
            "Decision board:".to_string(),
            session.decision_board.clone(),
            String::new(),
            "Previous decision list:".to_string(),
            crate::jsjson::stringify(
                &serde_json::to_value(&session.decisions).unwrap_or(Value::Null),
            ),
            String::new(),
            "Current diff:".to_string(),
        ];
        for file in files.iter() {
            context_parts.push(
                [
                    format!(
                        "--- {} ({}, +{} -{}) ---",
                        file.path, file.status, file.insertions, file.deletions
                    ),
                    file.diff.clone(),
                ]
                .join("\n"),
            );
        }
        context_parts.push(String::new());
        context_parts
            .push("The same data is in request.json in the session directory.".to_string());
        context_parts.push(
            "Register the complete decision list with the flow_decisions_register MCP tool, using this session directory and the complete decisions array."
                .to_string(),
        );
        let context = context_parts.join("\n");

        let started = std::time::Instant::now();
        let mut binding_failure: Option<String> = None;
        let environment = self.peer_environment().await;
        let token = next_token();
        let mut agent: Option<Arc<AcpConnection>> = None;
        match environment {
            Err(message) => binding_failure = Some(message),
            Ok(environment) => {
                if !self.lock().disposed {
                    if let Some(command) = self.agent_command() {
                        // The decisions classify a diff that exists only in the
                        // session's worktree, so the analysis peer reads that
                        // tree and never the served checkout.
                        let options = AcpConnectionOptions::new(command, session.worktree.clone())
                            .with_starter("Flow")
                            .with_env(environment);
                        match AcpConnection::connect(options).await {
                            Ok((connection, events)) => {
                                let connection = Arc::new(connection);
                                agent = Some(Arc::clone(&connection));
                                self.lock().analyst = Some(Analyst {
                                    token,
                                    agent: Some(Arc::clone(&connection)),
                                });
                                self.spawn_analyst_events(Arc::clone(&connection), events);
                            }
                            Err(error) => binding_failure = Some(error.to_string()),
                        }
                    }
                }
            }
        }
        if let Some(agent) = &agent {
            let prompt = format!("/flow-change {}\n\n{}", directory.display(), context);
            let timeout = Duration::from_millis(self.analyst_timeout_ms());
            match tokio::time::timeout(timeout, agent.run(&prompt)).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    if !self.lock().disposed {
                        self.journal_error(&format!("flow analyst failed: {error}"));
                    }
                }
                Err(_) => {}
            }
            agent.close();
        }
        {
            let mut inner = self.lock();
            if inner
                .analyst
                .as_ref()
                .is_some_and(|analyst| analyst.token == token)
            {
                inner.analyst = None;
            }
        }

        let elapsed = started.elapsed().as_millis() as u64;
        let timed_out = elapsed >= self.analyst_timeout_ms().saturating_sub(5);
        let answer = read_json(&decisions_path);
        let raw = answer
            .as_ref()
            .and_then(|value| value.get("decisions"))
            .filter(|value| value.is_array())
            .and_then(|value| serde_json::from_value::<Vec<RawDecision>>(value.clone()).ok());
        let same_session = {
            let inner = self.lock();
            inner
                .session
                .as_ref()
                .is_some_and(|current| current.id == session.id)
        };
        if !same_session {
            // The turn outlived its session. Its answer belongs to the session
            // it analyzed, so persisting or broadcasting it would attach stale
            // decisions to the replacement. The pending tick, if any, now belongs
            // to the new session and gets its own turn.
            if self.lock().analyst_pending {
                self.lock().analyst_pending = false;
                self.start_analyst();
            }
            return Ok(());
        }
        // The implementation kept committing while the analyst ran, so this
        // answer may describe a diff the session no longer carries. Applying
        // it would rename the decisions the page is reviewing under an accepted
        // decision, an open conversation, or a conclusion; analyze the current
        // diff instead. The worktree itself is read, not the last recorded
        // hash: a commit the watchdog has not seen yet is still a stale answer.
        let analyzed_hash = diff_hash(&files);
        let fresh = self.compute_diff(&session).await;
        let stale_diff = fresh
            .as_ref()
            .is_some_and(|fresh| diff_hash(fresh) != analyzed_hash);
        if stale_diff {
            // Record the newer diff so the retry analyzes it instead of
            // spinning on the snapshot this turn captured.
            let fresh = fresh.unwrap_or_default();
            let fresh_hash = diff_hash(&fresh);
            let retry = {
                let mut inner = self.lock();
                if let Some(current) = inner
                    .session
                    .as_mut()
                    .filter(|current| current.id == session.id)
                {
                    current.files = fresh;
                    current.last_diff_hash = Some(fresh_hash);
                }
                let pending = inner.analyst_pending;
                inner.analyst_pending = false;
                !pending
            };
            if retry {
                self.start_analyst();
            }
            return Ok(());
        }
        let validated = match raw.as_ref() {
            None => None,
            Some(raw) => validate_decisions(raw, &files),
        };
        if validated.is_none() {
            let message = match (&binding_failure, timed_out) {
                (Some(binding), _) => format!(
                    "The Flow analyst could not start: {binding}. The changed files are shown as one unclassified decision."
                ),
                (None, true) => "The Flow analyst timed out; the changed files are shown as one unclassified decision.".to_string(),
                (None, false) => "The Flow analyst returned no valid decision list; the changed files are shown as one unclassified decision.".to_string(),
            };
            self.error(&message);
            // The review list comes from this one turn, and the diff stops
            // changing when the implementation does, so no later tick would
            // classify it again: arm the one retry this diff is owed. A turn
            // that failed here already spent its retry when one was due.
            let mut inner = self.lock();
            let live = inner
                .session
                .as_ref()
                .is_some_and(|current| current.id == session.id);
            let armed = inner
                .analyst_retry
                .as_ref()
                .is_some_and(|retry| retry.hash.as_str() == analyzed_hash.as_str());
            if live && !inner.disposed && !inner.quiet && !armed {
                inner.analyst_retry = Some(AnalystRetry {
                    hash: analyzed_hash.clone(),
                    due: Some(
                        std::time::Instant::now() + Duration::from_millis(ANALYST_RETRY_DELAY_MS),
                    ),
                });
            }
        }
        let raw_decisions = match &validated {
            Some(validated) => validated.clone(),
            None => Vec::new(),
        };
        let decisions = {
            let mut inner = self.lock();
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session.id)
            else {
                return Ok(());
            };
            current.decisions = reconcile(&raw_decisions, &files, current);
            let decisions = current.decisions.clone();
            current
                .accepted
                .retain(|signature| decisions.iter().any(|decision| &decision.id == signature));
            decisions
        };
        if validated.is_some() {
            let mut inner = self.lock();
            if inner
                .analyst_retry
                .as_ref()
                .is_some_and(|retry| retry.hash.as_str() == analyzed_hash.as_str())
            {
                inner.analyst_retry = None;
            }
        }
        // The file, the frame, and the rendered list carry the same decisions:
        // the reconciled list with its ids and acceptance, so a reader of any
        // one surface sees what the other two showed for this session state.
        let _ = write_json(&decisions_path, &json!({"decisions": decisions}));
        self.persist();
        self.persist_artifacts();
        self.broadcast(json!({"type": "flowDecisions", "decisions": decisions}));
        self.publish();

        let pending = {
            let mut inner = self.lock();
            let pending = inner.analyst_pending;
            if pending {
                inner.analyst_pending = false;
            }
            pending
        };
        if pending {
            self.start_analyst();
        }
        Ok(())
    }

    fn spawn_analyst_events(
        self: &Arc<Self>,
        agent: Arc<AcpConnection>,
        mut events: mpsc::UnboundedReceiver<AcpEvent>,
    ) {
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                match event {
                    AcpEvent::Question(question) => {
                        let label = question
                            .options
                            .first()
                            .map(|option| option.label.clone())
                            .unwrap_or_else(|| "Continue".to_string());
                        let _ = agent.answer(&question.id, &label).await;
                    }
                    AcpEvent::Stderr(text) => {
                        if let Some(app) = mode.app() {
                            app.shared.journal.write("acp-stderr", &text, None);
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    // --------------------------------------------------------- checkpoints

    async fn sync_checkpoints(self: &Arc<Self>, session: &Session) {
        let Some(base) = session.base_revision.clone() else {
            return;
        };
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let worktree = Path::new(&session.worktree);
        let range = format!("{base}..HEAD");
        let log = self
            .git(
                worktree,
                &["log", "--reverse", "--format=%H%x1f%s%x1f%cI", &range],
            )
            .await;
        if log.code != 0 {
            return;
        }
        let commits: Vec<(String, String, String)> = log
            .stdout
            .split('\n')
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| {
                let mut parts = line.split('\u{1f}');
                (
                    parts.next().unwrap_or("").to_string(),
                    parts.next().unwrap_or("").to_string(),
                    parts.next().unwrap_or("").to_string(),
                )
            })
            .filter(|(hash, _, _)| !hash.is_empty())
            .collect();
        if commits.is_empty() {
            return;
        }
        let directory = root.join(&session.id);
        let recorded = read_json_lines(&directory.join("checkpoints.jsonl"));

        // The commit's own file list is read before the session lock, because
        // each read is a child process. A commit whose list is already loaded
        // is never read again: the diff cannot change after the commit exists.
        let mut commit_files: HashMap<String, Vec<FlowFile>> = HashMap::new();
        for (hash, _, _) in commits.iter() {
            let short = short_commit(hash);
            let already = session
                .checkpoints
                .iter()
                .find(|entry| short_commit(&entry.commit) == short)
                .is_some_and(|entry| entry.files_loaded);
            if already {
                continue;
            }
            let shown = self
                .git(
                    worktree,
                    &[
                        "show",
                        "--no-color",
                        "--no-ext-diff",
                        "--format=",
                        hash.as_str(),
                    ],
                )
                .await;
            if shown.code == 0 {
                commit_files.insert(hash.clone(), commit_diff_files(&shown.stdout));
            }
        }

        // A commit reaches the forge only when the server pushed the branch,
        // and the PR is the durable proof that it did.
        let target = if session.pr.is_some() {
            self.target().await
        } else {
            None
        };
        let links: HashMap<String, (String, String)> = match &target {
            Some(target) => commits
                .iter()
                .filter_map(|(hash, _, _)| {
                    Some((
                        short_commit(hash),
                        (commit_web_url(target, hash)?, checks_web_url(target, hash)?),
                    ))
                })
                .collect(),
            None => HashMap::new(),
        };

        let mut changed = false;
        let push_tip: Option<String>;
        let mut ci_candidates: Vec<(String, String)> = Vec::new();
        let checkpoints: Vec<FlowCheckpoint>;
        {
            let mut inner = self.lock();
            {
                let Some(current) = inner
                    .session
                    .as_mut()
                    .filter(|current| current.id == session.id)
                else {
                    return;
                };
                for (hash, subject, timestamp) in commits.iter() {
                    let short = short_commit(hash);
                    let index = current
                        .checkpoints
                        .iter()
                        .position(|entry| short_commit(&entry.commit) == short);
                    let record = recorded.iter().find(|entry| {
                        entry
                            .get("commit")
                            .and_then(Value::as_str)
                            .is_some_and(|commit| hash.starts_with(commit))
                    });
                    let id = checkpoint_id(
                        record
                            .and_then(|record| record.get("id"))
                            .and_then(Value::as_str),
                        &short,
                        |id| {
                            current
                                .checkpoints
                                .iter()
                                .enumerate()
                                .any(|(position, entry)| Some(position) != index && entry.id == id)
                        },
                    );
                    let (commit_url, checks_url) = links.get(&short).cloned().unwrap_or_default();
                    match record {
                        Some(record) => {
                            let existing = index.and_then(|index| current.checkpoints.get(index));
                            let command = record
                                .get("command")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let output = record
                                .get("output")
                                .and_then(Value::as_str)
                                .map(bounded_tail)
                                .unwrap_or_default();
                            let files = commit_files.get(hash).cloned().unwrap_or_else(|| {
                                existing
                                    .map(|entry| entry.files.clone())
                                    .unwrap_or_default()
                            });
                            let files_loaded = commit_files.contains_key(hash)
                                || existing.is_some_and(|entry| entry.files_loaded);
                            let entry = FlowCheckpoint {
                                id,
                                timestamp: record
                                    .get("timestamp")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .unwrap_or_else(|| timestamp.clone()),
                                summary: record
                                    .get("summary")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .unwrap_or_else(|| subject.clone()),
                                files,
                                commit: short.clone(),
                                verification: verification_status(record.get("verification")),
                                command: if command.is_empty() {
                                    existing
                                        .map(|entry| entry.command.clone())
                                        .unwrap_or_default()
                                } else {
                                    command
                                },
                                output: if output.is_empty() {
                                    existing
                                        .map(|entry| entry.output.clone())
                                        .unwrap_or_default()
                                } else {
                                    output
                                },
                                commit_url: if commit_url.is_empty() {
                                    existing
                                        .map(|entry| entry.commit_url.clone())
                                        .unwrap_or_default()
                                } else {
                                    commit_url
                                },
                                checks_url: if checks_url.is_empty() {
                                    existing
                                        .map(|entry| entry.checks_url.clone())
                                        .unwrap_or_default()
                                } else {
                                    checks_url
                                },
                                ci_url: existing
                                    .map(|entry| entry.ci_url.clone())
                                    .unwrap_or_default(),
                                files_loaded,
                            };
                            match index {
                                None => {
                                    current.checkpoints.push(entry);
                                    changed = true;
                                }
                                Some(index) => {
                                    if current.checkpoints[index] == entry {
                                        continue;
                                    }
                                    current.checkpoints[index] = entry;
                                    changed = true;
                                }
                            }
                        }
                        None => match index {
                            None => {
                                let verification = current
                                    .verification
                                    .as_ref()
                                    .map(|verification| verification.status.clone())
                                    .unwrap_or_else(|| STALE_VERIFICATION.to_string());
                                let files = commit_files.get(hash).cloned().unwrap_or_default();
                                let files_loaded = commit_files.contains_key(hash);
                                current.checkpoints.push(FlowCheckpoint {
                                    id,
                                    timestamp: timestamp.clone(),
                                    summary: subject.clone(),
                                    files,
                                    commit: short.clone(),
                                    verification,
                                    command: String::new(),
                                    output: String::new(),
                                    commit_url,
                                    checks_url,
                                    ci_url: String::new(),
                                    files_loaded,
                                });
                                changed = true;
                            }
                            Some(index) => {
                                let existing = &mut current.checkpoints[index];
                                let mut entry_changed = false;
                                if let Some(files) = commit_files.get(hash) {
                                    if existing.files.as_slice() != files.as_slice()
                                        || !existing.files_loaded
                                    {
                                        existing.files = files.clone();
                                        existing.files_loaded = true;
                                        entry_changed = true;
                                    }
                                }
                                if existing.commit_url.is_empty() && !commit_url.is_empty() {
                                    existing.commit_url = commit_url;
                                    entry_changed = true;
                                }
                                if existing.checks_url.is_empty() && !checks_url.is_empty() {
                                    existing.checks_url = checks_url;
                                    entry_changed = true;
                                }
                                changed |= entry_changed;
                            }
                        },
                    }
                }
                let tip = commits
                    .last()
                    .map(|(hash, _, _)| hash.clone())
                    .unwrap_or_default();
                let push = !tip.is_empty()
                    && current.pushed_tip.as_deref() != Some(tip.as_str())
                    && current.pr_failed_tip.as_deref() != Some(tip.as_str());
                push_tip = push.then_some(tip);
                checkpoints = current.checkpoints.clone();
            }

            if target.is_some() {
                let Inner {
                    session: current,
                    ci_attempts,
                    ci_resolving,
                    ..
                } = &mut *inner;
                let mut pending = Vec::new();
                if let Some(current) = current
                    .as_ref()
                    .filter(|current| current.id == session.id && current.pr.is_some())
                {
                    let now = crate::providers::now_millis();
                    for (hash, _, _) in commits.iter() {
                        let short = short_commit(hash);
                        let Some(checkpoint) = current
                            .checkpoints
                            .iter()
                            .find(|checkpoint| checkpoint.commit == short)
                        else {
                            continue;
                        };
                        if !checkpoint.ci_url.is_empty() {
                            continue;
                        }
                        if let Some((at, count)) = ci_attempts.get(hash).copied() {
                            if count >= CI_MAX_ATTEMPTS || now.saturating_sub(at) < CI_RETRY_MS {
                                continue;
                            }
                        }
                        pending.push((hash.clone(), short));
                    }
                }
                for (full, short) in pending {
                    if ci_resolving.contains(&full) {
                        continue;
                    }
                    ci_candidates.push((full, short));
                }
            }
        }
        if changed {
            self.persist();
            self.broadcast(json!({"type": "flowCheckpoints", "checkpoints": checkpoints}));
        }
        if let Some(tip) = push_tip {
            self.sync_pull_request(&session.id, &tip).await;
        }
        if let Some(target) = target {
            for (full, short) in ci_candidates {
                self.spawn_ci_lookup(target.clone(), session.id.clone(), full, short);
            }
        }
    }

    /// Resolves one commit's CI run without holding a tick open. A commit with
    /// no run keeps its checks page and is looked up again on a bounded retry.
    fn spawn_ci_lookup(
        self: &Arc<Self>,
        target: ForgeTarget,
        session_id: String,
        full: String,
        short: String,
    ) {
        {
            let mut inner = self.lock();
            if !inner.ci_resolving.insert(full.clone()) {
                return;
            }
            let attempt = inner.ci_attempts.entry(full.clone()).or_insert((0, 0));
            attempt.0 = crate::providers::now_millis();
            attempt.1 = attempt.1.saturating_add(1);
        }
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            let cwd = mode.repo_dir();
            let forge = Arc::clone(&mode.lock().forge);
            let found =
                tokio::time::timeout(CI_LOOKUP_TIMEOUT, forge.ci_run_url(&cwd, &target, &full))
                    .await;
            let url = match found {
                Ok(Ok(Some(url))) => Some(url),
                _ => None,
            };
            let mut inner = mode.lock();
            inner.ci_resolving.remove(&full);
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session_id)
            else {
                return;
            };
            let Some(checkpoint) = current
                .checkpoints
                .iter_mut()
                .find(|checkpoint| checkpoint.commit == short)
            else {
                return;
            };
            let Some(url) = url.filter(|_| checkpoint.ci_url.is_empty()) else {
                return;
            };
            checkpoint.ci_url = url;
            let checkpoints = current.checkpoints.clone();
            drop(inner);
            mode.persist();
            mode.broadcast(json!({"type": "flowCheckpoints", "checkpoints": checkpoints}));
        });
    }

    // --------------------------------------------------------------- forge

    async fn sync_pull_request(&self, session_id: &str, tip: &str) {
        {
            let mut inner = self.lock();
            if inner.pr_busy {
                // A checkpoint that lands during a push is not dropped: the
                // running sync picks up the newest tip when it finishes.
                inner.pr_pending_tip = Some(tip.to_string());
                return;
            }
            inner.pr_busy = true;
        }
        let mut tip = tip.to_string();
        loop {
            let Some(session) = self.session_by_id(session_id) else {
                break;
            };
            self.sync_pull_request_once(session_id, &session, &tip)
                .await;
            // A newer tip that landed during this sync is pushed before the
            // claim is released, exactly as the reference's finally retries.
            let pending = {
                let mut inner = self.lock();
                inner.pr_pending_tip.take()
            };
            let Some(pending) = pending else {
                break;
            };
            let pushed = self
                .session_by_id(session_id)
                .and_then(|session| session.pushed_tip);
            if pushed.as_deref() == Some(pending.as_str()) {
                break;
            }
            tip = pending;
        }
        self.lock().pr_busy = false;
    }

    async fn sync_pull_request_once(&self, session_id: &str, session: &Session, tip: &str) {
        // A GitHub stack belongs to the implementation agent: it creates and
        // pushes its own branches and records the requests, so the server
        // never publishes a second request beside them.
        if self.target().await.is_some_and(|target| target.stacking) {
            return;
        }
        let worktree = Path::new(&session.worktree);
        let pushed = self
            .git(worktree, &["push", "origin", &session.branch])
            .await;
        if pushed.code != 0 {
            let detail = pushed.stderr.trim();
            let detail = if detail.is_empty() {
                format!("exit code {}", pushed.code)
            } else {
                detail.to_string()
            };
            self.apply_pr_failure(
                session_id,
                tip,
                &detail,
                &format!("Could not push {}: {detail}", session.branch),
            );
            return;
        }
        let Some(target) = self.target().await else {
            let message = "The origin remote does not name a supported repository.";
            self.apply_pr_failure(session_id, tip, message, message);
            return;
        };
        let title = pr_title(&session.goal);
        let body = pr_body(&session.goal, &session.decision_board);
        let input = ForgePrInput {
            cwd: self.repo_dir(),
            target: target.clone(),
            head: session.branch.clone(),
            base: "main".to_string(),
            title,
            body,
        };
        let forge = Arc::clone(&self.lock().forge);
        if session.pr.as_ref().is_none_or(|pr| pr.state == "error") {
            match forge.create_draft(input).await {
                Ok(created) => {
                    let pr = FlowPr {
                        forge: target.forge.clone(),
                        number: created.number,
                        url: created.url,
                        state: "draft".to_string(),
                        title: created.title,
                        mergeable: "unknown".to_string(),
                        checks: "unknown".to_string(),
                        ..Default::default()
                    };
                    // The draft is published only after the push state names
                    // this tip, so no client ever sees a draft whose commit
                    // the remote branch does not carry.
                    self.set_pr(session_id, pr);
                }
                Err(message) => {
                    self.apply_pr_failure(session_id, tip, &message, &message);
                    return;
                }
            }
        } else if let Err(message) = forge
            .update(input, session.pr.as_ref().map(|pr| pr.number).unwrap_or(0))
            .await
        {
            self.apply_pr_failure(session_id, tip, &message, &message);
            return;
        }
        {
            let mut inner = self.lock();
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session_id)
            else {
                return;
            };
            current.pr_error = None;
            current.pr_failed_tip = None;
            current.pushed_tip = Some(tip.to_string());
            current.updated_at = now_iso();
        }
        self.persist();
        self.broadcast_prs();
        self.publish();
        self.schedule_readiness();
    }

    fn apply_pr_failure(&self, session_id: &str, tip: &str, error: &str, message: &str) {
        {
            let mut inner = self.lock();
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session_id)
            else {
                return;
            };
            current.pr_failed_tip = Some(tip.to_string());
            current.pr_error = Some(error.to_string());
            current.updated_at = now_iso();
        }
        self.persist();
        self.error(message);
        self.publish();
    }

    fn set_pr(&self, session_id: &str, pr: FlowPr) {
        let mut inner = self.lock();
        if let Some(current) = inner
            .session
            .as_mut()
            .filter(|current| current.id == session_id)
        {
            FlowMode::upsert_pr(current, pr);
        }
    }

    /// Sends the session's whole pull-request list and its older single field.
    fn broadcast_prs(&self) {
        let session = self.lock().session.clone();
        let Some(session) = session else {
            return;
        };
        self.broadcast(json!({"type": "flowPrs", "prs": session.prs}));
        self.broadcast(json!({"type": "flowPr", "pr": session.pr}));
    }

    /// Adds one request or replaces the row with its number, then refreshes
    /// the older single-request field every existing reader still reads.
    fn upsert_pr(session: &mut Session, pr: FlowPr) {
        match session
            .prs
            .iter_mut()
            .find(|entry| entry.number == pr.number)
        {
            Some(entry) => *entry = pr,
            None => session.prs.push(pr),
        }
        session.pr = session.prs.last().cloned();
    }

    /// Refreshes the cached loadable skill names from the repository's OMP
    /// roots, through the installed-skills scan and exclusions.
    fn refresh_skills(&self) {
        let names = crate::installed_skills::discoverable_skill_names(&self.repo_dir());
        self.lock().skills = names;
    }

    /// Reads the pull requests the implementation recorded for its own stack.
    /// The list is authoritative: once it holds one, the session is at the
    /// readiness stage and the server creates no request of its own.
    fn sync_recorded_pull_requests(&self, session: &Session) -> bool {
        let Some(root) = self.live_flow_root() else {
            return false;
        };
        let records = read_json_lines(&root.join(&session.id).join("pull-requests.jsonl"));
        if records.is_empty() {
            return false;
        }
        let mut inner = self.lock();
        let Some(current) = inner
            .session
            .as_mut()
            .filter(|current| current.id == session.id)
        else {
            return false;
        };
        let mut changed = false;
        for record in records {
            let Some(number) = record.get("number").and_then(Value::as_u64) else {
                continue;
            };
            if current.prs.iter().any(|pr| pr.number == number) {
                continue;
            }
            let state = record
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("draft");
            let state = match state {
                "merged" => "merged",
                "closed" => "closed",
                "live" => "live",
                _ => "draft",
            };
            current.prs.push(FlowPr {
                forge: record
                    .get("forge")
                    .and_then(Value::as_str)
                    .unwrap_or("github")
                    .to_string(),
                number,
                url: record
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                state: state.to_string(),
                title: record
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                mergeable: "unknown".to_string(),
                checks: "unknown".to_string(),
                failing_checks: Vec::new(),
                pending_checks: Vec::new(),
            });
            changed = true;
        }
        if !changed {
            return false;
        }
        current.agent_pull_requests = true;
        current.pr = current.prs.last().cloned();
        current.updated_at = now_iso();
        drop(inner);
        self.persist();
        self.broadcast_prs();
        self.publish();
        true
    }

    /// Re-reads every recorded request's title, state, mergeability, and
    /// checks from the forge. An unreadable forge renders unknown, never green.
    fn schedule_readiness(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if let Some(mode) = controller(&app) {
            mode.start_readiness();
        }
    }

    fn start_readiness(self: &Arc<Self>) {
        {
            let mut inner = self.lock();
            if inner.readiness_busy || inner.disposed {
                return;
            }
            let has_prs = inner
                .session
                .as_ref()
                .is_some_and(|session| !session.prs.is_empty());
            if !has_prs {
                return;
            }
            inner.readiness_busy = true;
        }
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.refresh_readiness().await;
        });
    }

    async fn refresh_readiness(self: &Arc<Self>) {
        let session = self.lock().session.clone();
        let Some(session) = session.filter(|session| !session.prs.is_empty()) else {
            self.lock().readiness_busy = false;
            return;
        };
        let target = self.target().await;
        let forge = Arc::clone(&self.lock().forge);
        let repo = self.repo_dir();
        let mut updates: Vec<FlowPr> = Vec::new();
        for pr in &session.prs {
            let Some(target) = &target else {
                let mut unknown = pr.clone();
                unknown.mergeable = "unknown".to_string();
                unknown.checks = "unknown".to_string();
                updates.push(unknown);
                continue;
            };
            match forge.view(&repo, target, pr.number).await {
                Ok(state) => {
                    let mut next = FlowPr::from_forge(&pr.forge, state);
                    if next.title.is_empty() {
                        next.title = pr.title.clone();
                    }
                    if next.url.is_empty() {
                        next.url = pr.url.clone();
                    }
                    updates.push(next);
                }
                Err(_) => {
                    let mut unknown = pr.clone();
                    unknown.mergeable = "unknown".to_string();
                    unknown.checks = "unknown".to_string();
                    unknown.failing_checks = Vec::new();
                    unknown.pending_checks = Vec::new();
                    updates.push(unknown);
                }
            }
        }
        {
            let mut inner = self.lock();
            inner.readiness_busy = false;
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session.id)
            else {
                return;
            };
            let mut changed = false;
            for update in updates {
                if let Some(row) = current
                    .prs
                    .iter_mut()
                    .find(|row| row.number == update.number)
                {
                    if *row != update {
                        *row = update;
                        changed = true;
                    }
                }
            }
            if !changed {
                return;
            }
            current.pr = current.prs.last().cloned();
            current.updated_at = now_iso();
        }
        self.persist();
        self.broadcast_prs();
        self.publish();
    }

    fn session_by_id(&self, session_id: &str) -> Option<Session> {
        self.lock()
            .session
            .clone()
            .filter(|session| session.id == session_id)
    }

    async fn target(&self) -> Option<ForgeTarget> {
        if let Some(target) = self.lock().forge_target.clone() {
            return Some(target);
        }
        let repo = self.repo_dir();
        let remote = self.git(&repo, &["remote", "get-url", "origin"]).await;
        if remote.code != 0 {
            return None;
        }
        let environment: HashMap<String, String> = std::env::vars().collect();
        let target = classify_origin(&remote.stdout, &environment);
        if let Some(target) = &target {
            // A session's origin does not change under it; one resolution
            // keeps every checkpoint tick off a git child process.
            self.lock().forge_target = Some(target.clone());
        }
        target
    }

    async fn retry_pr(&self, number: Option<Value>) {
        let _ = number;
        let session = self.lock().session.clone();
        let Some(session) = session else {
            self.error("No Flow session exists.");
            return;
        };
        let Some(tip) = session.pr_failed_tip.clone() else {
            self.error("There is no failed pull request to retry.");
            return;
        };
        {
            let mut inner = self.lock();
            if let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session.id)
            {
                current.pr_failed_tip = None;
            }
        }
        self.sync_pull_request(&session.id, &tip).await;
    }

    /// The Flow worktree's committed tip, or `None` when git cannot read it.
    async fn worktree_tip(&self, worktree: &str) -> Option<String> {
        let result = self.git(Path::new(worktree), &["rev-parse", "HEAD"]).await;
        let tip = result.stdout.trim().to_string();
        (result.code == 0 && !tip.is_empty()).then_some(tip)
    }

    /// Refuses a forge transition the remote branch would not carry.
    ///
    /// The forge merges the branch as the remote holds it, so the worktree tip
    /// must be the tip the last successful push published, with no failed push
    /// outstanding. Otherwise the last checkpoint is silently absent from the
    /// merged change while the session records it as merged.
    async fn refuse_unpushed_tip(&self, action: &str, session: &Session) -> bool {
        let (pushed_tip, pr_failed_tip) = {
            let inner = self.lock();
            inner
                .session
                .as_ref()
                .filter(|current| current.id == session.id)
                .map(|current| (current.pushed_tip.clone(), current.pr_failed_tip.clone()))
                .unwrap_or_default()
        };
        let Some(tip) = self.worktree_tip(&session.worktree).await else {
            self.error(
                "Could not read the Flow worktree's HEAD commit, so the unpushed checkpoint is unknown.",
            );
            return true;
        };
        if pushed_tip.as_deref() == Some(tip.as_str()) && pr_failed_tip.is_none() {
            return false;
        }
        self.error(&format!(
            "The Flow worktree commit {tip} is not pushed; run retryFlowPr before {action}."
        ));
        true
    }

    async fn mark_pr_ready(&self, number: Option<u64>) {
        let session = self.lock().session.clone();
        let Some(session) = session else {
            self.error("No Flow pull request exists.");
            return;
        };
        let pr = match number {
            Some(number) => session.prs.iter().find(|pr| pr.number == number).cloned(),
            None => session.pr.clone(),
        };
        let Some(pr) = pr else {
            self.error("No Flow pull request exists.");
            return;
        };
        if self.lock().implementation.is_some() {
            self.error("Stop the Flow implementation before marking the pull request ready.");
            return;
        }
        if pr.state != "draft" {
            self.error("Only a draft pull request can be marked ready.");
            return;
        }
        if !self.is_clean(&session.worktree).await {
            self.error("Commit or discard the Flow worktree changes before marking the pull request ready.");
            return;
        }
        if !session.agent_pull_requests
            && self
                .refuse_unpushed_tip("marking the pull request ready", &session)
                .await
        {
            return;
        }
        let Some(target) = self.target().await else {
            self.error("The origin remote does not name a supported repository.");
            return;
        };
        let forge = Arc::clone(&self.lock().forge);
        let repo = self.repo_dir();
        match forge.mark_ready(&repo, &target, pr.number).await {
            Ok(()) => {}
            Err(message) => {
                self.error(&message);
                return;
            }
        }
        let state = match forge.view(&repo, &target, pr.number).await {
            Ok(state) => state,
            Err(message) => {
                self.error(&message);
                return;
            }
        };
        let next = FlowPr::from_forge(&pr.forge, state);
        {
            let mut inner = self.lock();
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session.id)
            else {
                return;
            };
            FlowMode::upsert_pr(current, next);
            current.updated_at = now_iso();
        }
        self.persist();
        self.broadcast_prs();
        self.publish();
    }

    async fn merge_pr(&self, number: Option<u64>) {
        let session = self.lock().session.clone();
        let Some(session) = session else {
            self.error("No Flow pull request exists.");
            return;
        };
        let pr = match number {
            Some(number) => session.prs.iter().find(|pr| pr.number == number).cloned(),
            None => session.pr.clone(),
        };
        let Some(pr) = pr else {
            self.error("No Flow pull request exists.");
            return;
        };
        if self.lock().implementation.is_some() {
            self.error("Stop the Flow implementation before merging the pull request.");
            return;
        }
        if self.refuse_checkout_blocked("merge") {
            return;
        }
        if pr.state != "live" {
            self.error("Only a live pull request can be merged.");
            return;
        }
        if !self.is_clean(&session.worktree).await {
            self.error("Commit or discard the Flow worktree changes before merging.");
            return;
        }
        if !session.agent_pull_requests
            && self
                .refuse_unpushed_tip("merging the pull request", &session)
                .await
        {
            return;
        }
        let Some(target) = self.target().await else {
            self.error("The origin remote does not name a supported repository.");
            return;
        };
        let forge = Arc::clone(&self.lock().forge);
        let repo = self.repo_dir();

        // The forge is the authority on the request's current state: a request
        // closed or reopened elsewhere is never merged on stale local state.
        let current = match forge.view(&repo, &target, pr.number).await {
            Ok(current) => current,
            Err(message) => {
                self.error(&message);
                return;
            }
        };
        if current.state == "merged" {
            // A previous merge reached the forge but not this session's state:
            // adopt it instead of refusing the only local recovery path.
            self.adopt_merge(&session.id, &pr, &current.url);
        } else if current.state != "open" || current.draft {
            self.error("The pull request is not an open, live pull request.");
            return;
        } else {
            if let Err(message) = forge.merge(&repo, &target, pr.number).await {
                self.error(&message);
                return;
            }
            // The successful merge call is the authority. The confirming read
            // only refreshes the URL: a failed or lagging read must not leave
            // the forge merged while this session stays live and unmergeable.
            let mut url = pr.url.clone();
            if let Ok(state) = forge.view(&repo, &target, pr.number).await {
                url = state.url;
            }
            self.adopt_merge(&session.id, &pr, &url);
        }

        let merged = self.session_by_id(&session.id).unwrap_or(session);
        let Some(merged) = self
            .lock()
            .session
            .clone()
            .filter(|current| current.id == merged.id && current.status == "merged")
        else {
            // The stack still carries an unmerged request: the session keeps
            // working and its remaining rows stay mergeable.
            self.schedule_readiness();
            return;
        };
        let leftover = self.cleanup_after_merge(&merged).await;
        {
            let mut inner = self.lock();
            if let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == merged.id)
            {
                current.leftover = leftover.clone();
                // A cleanup that left something keeps the retry armed; only a
                // cleanup with nothing left releases it.
                current.cleanup_pending = leftover.is_some();
                current.updated_at = now_iso();
            }
        }
        self.persist();
        if let Some(leftover) = &leftover {
            self.error(&format!(
                "The merge completed, but cleanup left {leftover}. It will be retried at the next Flow start."
            ));
        }
        self.publish();
    }

    /// Records a merge the forge has confirmed. The session settles as merged
    /// only when every request in its stack is merged; a row merged earlier in
    /// a live stack leaves the session stopped and arm nothing.
    fn adopt_merge(&self, session_id: &str, pr: &FlowPr, url: &str) {
        let all_merged = {
            let mut inner = self.lock();
            let Some(current) = inner
                .session
                .as_mut()
                .filter(|current| current.id == session_id)
            else {
                return;
            };
            let mut merged = pr.clone();
            merged.url = url.to_string();
            merged.state = "merged".to_string();
            merged.checks = "passed".to_string();
            merged.failing_checks = Vec::new();
            merged.pending_checks = Vec::new();
            FlowMode::upsert_pr(current, merged);
            let all_merged = current.prs.iter().all(|pr| pr.state == "merged");
            if all_merged {
                current.status = "merged".to_string();
                current.leftover = None;
                current.cleanup_pending = true;
            }
            current.updated_at = now_iso();
            all_merged
        };
        self.persist();
        self.broadcast_prs();
        if all_merged {
            self.register_history();
            self.stop_watchdog();
        } else {
            self.publish();
            self.schedule_readiness();
        }
    }

    /// Removes the merged work, reporting what it could not clean up.
    async fn cleanup_after_merge(&self, session: &Session) -> Option<String> {
        let mut leftovers: Vec<String> = Vec::new();
        let repo = self.repo_dir();
        let fetched = self.git(&repo, &["fetch", "origin"]).await;
        if fetched.code != 0 {
            // Without a refreshed origin/main the ancestry check would blame
            // the branch for a stale remote view.
            let detail = fetched.stderr.trim();
            leftovers.push(if detail.is_empty() {
                "git fetch origin failed".to_string()
            } else {
                format!("git fetch origin failed ({detail})")
            });
            return Some(leftovers.join("; "));
        }
        let head = self.git(&repo, &["symbolic-ref", "--short", "HEAD"]).await;
        if head.code == 0 && head.stdout.trim() == "main" {
            let status = self.git(&repo, &["status", "--porcelain"]).await;
            if status.code == 0 && status.stdout.trim().is_empty() {
                let fast_forward = self
                    .git(&repo, &["merge", "--ff-only", "origin/main"])
                    .await;
                if fast_forward.code != 0 {
                    leftovers.push(
                        "the host checkout could not fast-forward to origin/main".to_string(),
                    );
                }
            }
        }

        let tip = if Path::new(&session.worktree).exists() {
            Some(
                self.git(Path::new(&session.worktree), &["rev-parse", "HEAD"])
                    .await,
            )
        } else {
            None
        };
        let tip_revision = tip
            .as_ref()
            .filter(|tip| tip.code == 0)
            .map(|tip| tip.stdout.trim().to_string())
            .unwrap_or_default();
        if tip.is_some() {
            let removed = self
                .git(&repo, &["worktree", "remove", &session.worktree])
                .await;
            if removed.code != 0 {
                leftovers.push(format!(
                    "the worktree at {} ({})",
                    session.worktree, session.branch
                ));
                return Some(leftovers.join("; "));
            }
        }
        // A resumed cleanup finds the worktree already removed; the branch's
        // own tip then stands in for the revision that had to reach origin/main.
        let branch_ref = format!("refs/heads/{}", session.branch);
        let branch = self
            .git(&repo, &["rev-parse", "--verify", &branch_ref])
            .await;
        let mut branch_gone = branch.code != 0;
        if !branch_gone {
            let revision = if tip_revision.is_empty() {
                branch.stdout.trim().to_string()
            } else {
                tip_revision
            };
            let ancestor = if revision.is_empty() {
                GitResult {
                    code: 1,
                    stdout: String::new(),
                    stderr: String::new(),
                }
            } else {
                self.git(
                    &repo,
                    &["merge-base", "--is-ancestor", &revision, "origin/main"],
                )
                .await
            };
            if ancestor.code != 0 {
                leftovers.push(format!(
                    "the branch {} (its tip is not an ancestor of origin/main)",
                    session.branch
                ));
            } else {
                let local = self.git(&repo, &["branch", "-d", &session.branch]).await;
                if local.code != 0 {
                    leftovers.push(format!("the local branch {}", session.branch));
                } else {
                    branch_gone = true;
                }
            }
        }
        if branch_gone {
            // Only a remote branch that still exists is a deletion candidate,
            // so finishing a cleanup that already deleted it stays silent.
            let remote = self
                .git(
                    &repo,
                    &[
                        "ls-remote",
                        "--exit-code",
                        "--heads",
                        "origin",
                        &session.branch,
                    ],
                )
                .await;
            if remote.code == 0 {
                let forge = Arc::clone(&self.lock().forge);
                if forge
                    .delete_remote_branch(&repo, &session.branch)
                    .await
                    .is_err()
                {
                    leftovers.push(format!("the remote branch {}", session.branch));
                }
            } else if remote.code != 2 {
                leftovers.push(format!(
                    "the remote branch {} (could not check it)",
                    session.branch
                ));
            }
        }
        if leftovers.is_empty() {
            None
        } else {
            Some(leftovers.join("; "))
        }
    }

    // --------------------------------------------------- steering/decisions

    fn send_steering(&self, text: Value, source: &str) -> bool {
        let session_id = {
            let inner = self.lock();
            match inner.session.as_ref() {
                Some(session) => session.id.clone(),
                None => {
                    drop(inner);
                    self.error("No Flow session exists.");
                    return false;
                }
            }
        };
        let Some(text) = text
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
        else {
            self.error("A steering note needs non-empty text.");
            return false;
        };
        let note = FlowSteeringNote {
            id: steering_id(),
            timestamp: now_iso(),
            source: source.to_string(),
            text,
            status: "new".to_string(),
        };
        let merged = {
            let mut inner = self.lock();
            let Some(session) = inner
                .session
                .as_mut()
                .filter(|session| session.id == session_id)
            else {
                return false;
            };
            // A merged session is never ticked again, so its note would stay
            // `new` forever and vanish with the session on the next restore.
            if session.status == "merged" {
                true
            } else {
                session.steering.push(note.clone());
                false
            }
        };
        if merged {
            self.error(&format!(
                "Flow session {session_id} is merged, so it no longer reads steering notes."
            ));
            return false;
        }
        if let Err(error) = self.append_steering(&note) {
            self.error(&format!("Could not record the steering note: {error}"));
        }
        self.persist();
        let notes = self
            .session_by_id(&session_id)
            .map(|session| session.steering)
            .unwrap_or_default();
        self.broadcast(json!({"type": "flowSteering", "notes": notes}));
        self.publish();
        true
    }

    fn sync_steering_acks(&self) {
        let Some(directory) = self.session_dir() else {
            return;
        };
        let acks: HashSet<String> = read_json_lines(&directory.join("steering-ack.jsonl"))
            .into_iter()
            .map(|entry| match entry {
                Value::String(id) => id,
                other => other.get("id").map(js_string_of).unwrap_or_default(),
            })
            .collect();
        let (changed, notes) = {
            let mut inner = self.lock();
            let Some(session) = inner.session.as_mut() else {
                return;
            };
            let mut changed = false;
            for note in session.steering.iter_mut() {
                if note.status == "new" && acks.contains(&note.id) {
                    note.status = "read".to_string();
                    changed = true;
                }
            }
            (changed, session.steering.clone())
        };
        if changed {
            self.persist();
            self.broadcast(json!({"type": "flowSteering", "notes": notes}));
        }
    }

    /// Appends a timestamped, source-named section without touching developer
    /// text.
    async fn append_decision_board(&self, source: &str, text: &str) {
        let _guard = self.decision_board_lock.lock().await;
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let Some(session_id) = self
            .lock()
            .session
            .as_ref()
            .map(|session| session.id.clone())
        else {
            return;
        };
        let section = format!(
            "\n\n## {} \u{2014} {source}\n\n{}\n",
            now_iso(),
            text.trim_end()
        );
        let (board, path) = {
            let mut inner = self.lock();
            let Some(session) = inner
                .session
                .as_mut()
                .filter(|session| session.id == session_id)
            else {
                return;
            };
            let previous = session.decision_board.trim_end();
            session.decision_board = format!("{previous}{section}");
            (
                session.decision_board.clone(),
                root.join(&session.id).join("decision-board.md"),
            )
        };
        if let Err(error) = write_text(&path, &board) {
            self.error(&format!("Could not write the decision board: {error}"));
        }
        self.persist();
        self.broadcast(json!({"type": "flowDecisionBoard", "text": board}));
        self.publish();
    }

    // ------------------------------------------------------- diff / decisions

    fn accept_decision(&self, id: Option<Value>, accepted: Option<Value>) {
        let Some(root) = self.live_flow_root() else {
            return;
        };
        let Some(session_id) = self
            .lock()
            .session
            .as_ref()
            .map(|session| session.id.clone())
        else {
            self.error("No Flow session exists.");
            return;
        };
        let Some(id) = id.and_then(|value| value.as_str().map(str::to_string)) else {
            self.error("A decision acceptance needs the decision id.");
            return;
        };
        let should_accept = match accepted {
            Some(Value::Bool(accepted)) => accepted,
            _ => {
                self.error("A decision acceptance needs a boolean decision.");
                return;
            }
        };
        let (decisions, signatures, path) = {
            let mut inner = self.lock();
            let Some(session) = inner
                .session
                .as_mut()
                .filter(|session| session.id == session_id)
            else {
                return;
            };
            if !session.decisions.iter().any(|decision| decision.id == id) {
                drop(inner);
                self.error("That Flow decision is no longer current.");
                return;
            }
            if should_accept {
                if !session.accepted.iter().any(|signature| signature == &id) {
                    session.accepted.push(id.clone());
                }
            } else {
                session.accepted.retain(|signature| signature != &id);
            }
            for decision in session.decisions.iter_mut() {
                if decision.id == id {
                    decision.accepted = should_accept;
                }
            }
            (
                session.decisions.clone(),
                session.accepted.clone(),
                root.join(&session.id).join("accepted.json"),
            )
        };
        self.persist();
        let _ = write_json(&path, &json!({"signatures": signatures}));
        self.broadcast(json!({"type": "flowDecisions", "decisions": decisions}));
        self.publish();
    }

    fn refuse_decision(&self, id: Option<Value>, reason: Option<Value>) {
        let Some(session_id) = self
            .lock()
            .session
            .as_ref()
            .map(|session| session.id.clone())
        else {
            self.error("No Flow session exists.");
            return;
        };
        let id = id.and_then(|value| value.as_str().map(str::to_string));
        let known = match &id {
            Some(id) => self
                .session_by_id(&session_id)
                .is_some_and(|session| session.decisions.iter().any(|decision| &decision.id == id)),
            None => false,
        };
        if !known {
            self.error("That Flow decision is no longer current.");
            return;
        }
        let id = id.unwrap_or_default();
        let detail = reason
            .and_then(|value| value.as_str().map(|text| text.trim().to_string()))
            .unwrap_or_default();
        let text = if detail.is_empty() {
            format!("Refuse decision {id}: abandon this change and implement another solution.")
        } else {
            format!(
                "Refuse decision {id}: {detail} Abandon this change and implement another solution."
            )
        };
        self.send_steering(Value::String(text), &format!("decision:{id}"));
    }

    // -------------------------------------------------------- conversation

    async fn open_conversation(self: &Arc<Self>, decision_id: Option<Value>) {
        let Some(session) = self.lock().session.clone() else {
            self.error("No Flow session exists.");
            return;
        };
        let Some(decision_id) = decision_id.and_then(|value| value.as_str().map(str::to_string))
        else {
            self.error("A decision conversation needs the decision id.");
            return;
        };
        let Some(decision) = session
            .decisions
            .iter()
            .find(|decision| decision.id == decision_id)
            .cloned()
        else {
            self.error("That Flow decision is no longer current.");
            return;
        };
        self.close_conversation(true);

        let token = next_token();
        {
            let mut inner = self.lock();
            inner.conversation = Some(Conversation {
                token,
                decision_id: decision_id.clone(),
                agent: None,
                messages: Vec::new(),
                activity: Vec::new(),
                question: None,
                // The opening prompt owns the turn from the moment the
                // conversation opens, so a message sent before the peer is
                // attached queues behind it instead of starting a second turn.
                busy: true,
                queue: Vec::new(),
            });
        }
        self.broadcast(json!({"type": "flowConversationStarted", "decisionId": decision_id}));
        self.publish();

        let Some(directory) = self.session_dir() else {
            return;
        };
        let files: Vec<FlowFile> = decision
            .files
            .iter()
            .filter_map(|path| {
                session
                    .files
                    .iter()
                    .find(|file| &file.path == path)
                    .cloned()
            })
            .collect();
        let mut context_parts = vec![
            format!("Decision category: {}", decision.category),
            format!("Decision concept: {}", decision.concept),
            format!("Decision summary: {}", decision.summary),
            String::new(),
            "Session goal:".to_string(),
            session.goal.clone(),
            String::new(),
            "Decision board:".to_string(),
            session.decision_board.clone(),
            String::new(),
            "Files and diffs:".to_string(),
        ];
        for file in files {
            context_parts.push(
                [
                    format!("--- {} ({}) ---", file.path, file.status),
                    file.diff,
                ]
                .join("\n"),
            );
        }
        context_parts.push(String::new());
        context_parts
            .push("This conversation is read-only. Never edit code or the worktree.".to_string());
        let context = context_parts.join("\n");

        let mode = Arc::clone(self);
        let worktree = session.worktree.clone();
        tokio::spawn(async move {
            mode.run_conversation_open(token, decision_id, directory, worktree, context)
                .await;
        });
    }

    async fn run_conversation_open(
        self: Arc<Self>,
        token: u64,
        decision_id: String,
        directory: PathBuf,
        worktree: String,
        context: String,
    ) {
        let environment = match self.peer_environment().await {
            Ok(environment) => environment,
            Err(message) => {
                if self.conversation_current(token) {
                    self.error(&message);
                    self.close_conversation(false);
                }
                return;
            }
        };
        // A close, a replacement, or a disposal during provider selection
        // clears the owner.
        if !self.conversation_current(token) {
            return;
        }
        let Some(command) = self.agent_command() else {
            return;
        };
        // The decision's change exists only in the session's worktree, so the
        // read-only peer explains that tree and never the served checkout.
        let options = AcpConnectionOptions::new(command, worktree)
            .with_starter("Flow")
            .with_env(environment)
            .with_permission_policy(PermissionPolicy::ReadOnly);
        let connected = AcpConnection::connect(options).await;
        let (connection, events) = match connected {
            Ok(connected) => connected,
            Err(error) => {
                if !self.conversation_current(token) {
                    return;
                }
                self.error(&error.to_string());
                self.close_conversation(false);
                return;
            }
        };
        if !self.conversation_current(token) {
            connection.close();
            return;
        }
        let agent = Arc::new(connection);
        {
            let mut inner = self.lock();
            match inner.conversation.as_mut() {
                Some(conversation) if conversation.token == token => {
                    conversation.agent = Some(Arc::clone(&agent));
                }
                _ => {
                    drop(inner);
                    agent.close();
                    return;
                }
            }
        }
        self.spawn_conversation_events(token, events);
        let prompt = format!(
            "/flow-decision {} {}\n\n{}",
            directory.display(),
            decision_id,
            context
        );
        self.pump_conversation(token, prompt).await;
    }

    fn conversation_current(&self, token: u64) -> bool {
        self.lock()
            .conversation
            .as_ref()
            .is_some_and(|conversation| conversation.token == token)
    }

    fn spawn_conversation_events(
        self: &Arc<Self>,
        token: u64,
        mut events: mpsc::UnboundedReceiver<AcpEvent>,
    ) {
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                match event {
                    AcpEvent::Activity(activity) => {
                        let append = {
                            let mut inner = mode.lock();
                            let Some(conversation) = inner.conversation.as_mut() else {
                                drop(inner);
                                break;
                            };
                            if conversation.token != token {
                                drop(inner);
                                break;
                            }
                            let append = activity.append && !conversation.activity.is_empty();
                            if append {
                                if let Some(last) = conversation.activity.last_mut() {
                                    last.push_str(&activity.text);
                                }
                            } else {
                                conversation.activity.push(activity.text.clone());
                            }
                            append
                        };
                        mode.broadcast(json!({
                            "type": "flowConversationActivity",
                            "text": activity.text,
                            "append": append,
                        }));
                    }
                    AcpEvent::Question(question) => {
                        let accepted = {
                            let mut inner = mode.lock();
                            let Some(conversation) = inner.conversation.as_mut() else {
                                drop(inner);
                                break;
                            };
                            if conversation.token != token {
                                drop(inner);
                                break;
                            }
                            conversation.question = Some(flow_question(&question));
                            true
                        };
                        if accepted {
                            mode.broadcast(json!({
                                "type": "flowConversationQuestion",
                                "id": question.id,
                                "message": question.message,
                                "options": question.options,
                            }));
                            mode.publish();
                        }
                    }
                    AcpEvent::Stderr(text) => {
                        if let Some(app) = mode.app() {
                            app.shared.journal.write("acp-stderr", &text, None);
                        }
                    }
                    AcpEvent::Text(_) | AcpEvent::SessionUpdate => {}
                }
            }
        });
    }

    /// One prompt at a time; a message sent while the peer answers waits its
    /// turn. The opening `run` creates the session, and every later turn
    /// prompts it so the queued text keeps the conversation's context.
    async fn pump_conversation(self: &Arc<Self>, token: u64, prompt: String) {
        let Some(agent) = self.conversation_agent(token) else {
            return;
        };
        self.set_conversation_busy(token, true);
        if let Err(error) = agent.run(&prompt).await {
            if self.conversation_current(token) {
                self.error(&error.to_string());
            }
        }
        self.finish_conversation_turn(token);
    }

    fn conversation_agent(&self, token: u64) -> Option<Arc<AcpConnection>> {
        self.lock()
            .conversation
            .as_ref()
            .filter(|conversation| conversation.token == token)
            .and_then(|conversation| conversation.agent.clone())
    }

    fn set_conversation_busy(&self, token: u64, busy: bool) {
        let mut inner = self.lock();
        if let Some(conversation) = inner.conversation.as_mut().filter(|c| c.token == token) {
            conversation.busy = busy;
        }
    }

    fn send_conversation_message(self: &Arc<Self>, text: Value) {
        let (token, exists) = {
            let inner = self.lock();
            match inner.conversation.as_ref() {
                Some(conversation) => (conversation.token, true),
                None => (0, false),
            }
        };
        if !exists {
            self.error("No decision conversation is open.");
            return;
        }
        let Some(text) = text
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
        else {
            self.error("A conversation message needs non-empty text.");
            return;
        };
        // The message and the turn decision are one step under one lock: a
        // turn that finishes between a separate check and the enqueue would
        // drain an empty queue and leave the text waiting forever.
        let start_turn = {
            let mut inner = self.lock();
            let Some(conversation) = inner.conversation.as_mut().filter(|c| c.token == token)
            else {
                return;
            };
            conversation.enqueue_message(&text)
        };
        self.broadcast(json!({
            "type": "flowConversationMessage",
            "role": "developer",
            "text": text,
        }));
        self.publish();
        if !start_turn {
            return;
        }
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            mode.prompt_conversation_turn(token, text).await;
        });
    }

    async fn prompt_conversation_turn(self: &Arc<Self>, token: u64, text: String) {
        let Some(agent) = self.conversation_agent(token) else {
            return;
        };
        self.set_conversation_busy(token, true);
        if let Err(error) = agent.prompt(&text).await {
            if self.conversation_current(token) {
                self.error(&error.to_string());
            }
        }
        self.finish_conversation_turn(token);
    }

    /// Hands the finished turn on: one lock takes the next queued message and
    /// keeps the conversation busy, so a message that arrives while a turn runs
    /// always queues behind it instead of starting a second prompt on the same
    /// session. The flag clears only when the queue is empty, at which point no
    /// turn is claimed. The queue is drained by a loop rather than a recursive
    /// spawn, so the whole conversation lives in one bounded future.
    fn finish_conversation_turn(self: &Arc<Self>, token: u64) {
        let mode = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let next = {
                    let mut inner = mode.lock();
                    match inner.conversation.as_mut().filter(|c| c.token == token) {
                        Some(conversation) => conversation.claim_queued_message(),
                        None => None,
                    }
                };
                let Some(text) = next else {
                    break;
                };
                let Some(agent) = mode.conversation_agent(token) else {
                    // The claimed turn has no peer to run it: release the flag
                    // so the next message prompts instead of waiting forever.
                    mode.set_conversation_busy(token, false);
                    break;
                };
                if let Err(error) = agent.prompt(&text).await {
                    if mode.conversation_current(token) {
                        mode.error(&error.to_string());
                    }
                }
                if !mode.conversation_current(token) {
                    break;
                }
            }
        });
    }

    fn close_conversation(&self, silent: bool) {
        let conversation = {
            let mut inner = self.lock();
            inner.conversation.take()
        };
        let Some(conversation) = conversation else {
            if !silent {
                self.error("No decision conversation is open.");
            }
            return;
        };
        if let Some(agent) = &conversation.agent {
            agent.close();
        }
        self.broadcast(json!({
            "type": "flowConversationStopped",
            "decisionId": conversation.decision_id,
        }));
        if !silent {
            self.publish();
        }
    }

    async fn send_conversation_conclusion(&self, text: Value) {
        let (conversation_decision, session) = {
            let inner = self.lock();
            (
                inner
                    .conversation
                    .as_ref()
                    .map(|conversation| conversation.decision_id.clone()),
                inner.session.clone(),
            )
        };
        let (Some(decision_id), Some(session)) = (conversation_decision, session) else {
            self.error("No decision conversation is open.");
            return;
        };
        let Some(text) = text
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
        else {
            self.error("A conclusion needs non-empty text.");
            return;
        };
        let decision = session
            .decisions
            .iter()
            .find(|decision| decision.id == decision_id);
        self.append_decision_board(&format!("Decision conversation {decision_id}"), &text)
            .await;
        let concept = decision
            .map(|decision| format!(" ({})", decision.concept))
            .unwrap_or_default();
        self.send_steering(
            Value::String(format!(
                "Conclusion for decision {decision_id}{concept}: {text}"
            )),
            &format!("decision-chat:{decision_id}"),
        );
    }

    // ------------------------------------------------------- verification

    fn sync_verification(&self) {
        let Ok(path) = self.path("verification.json") else {
            return;
        };
        let Some(stored) = read_json(&path) else {
            return;
        };
        if !stored.is_object() {
            return;
        }
        let status = match stored.get("status").and_then(Value::as_str) {
            Some("passed") => "passed",
            Some("failed") => "failed",
            Some("not-run") => "not-run",
            _ => return,
        };
        let verification = FlowVerification {
            command: stored
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            status: status.to_string(),
            timestamp: stored
                .get("timestamp")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(now_iso),
            output: stored
                .get("output")
                .and_then(Value::as_str)
                .map(bounded_tail)
                .unwrap_or_default(),
        };
        let unchanged = {
            let inner = self.lock();
            inner.session.as_ref().is_some_and(|session| {
                session.verification.as_ref().is_some_and(|existing| {
                    existing.command == verification.command
                        && existing.status == verification.status
                        && existing.timestamp == verification.timestamp
                })
            })
        };
        if unchanged {
            return;
        }
        {
            let mut inner = self.lock();
            let Some(session) = inner.session.as_mut() else {
                return;
            };
            session.verification = Some(verification.clone());
        }
        self.persist();
        self.broadcast(json!({"type": "flowVerification", "verification": verification}));
    }

    // ------------------------------------------------------------ blockers

    fn add_blocker(&self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let (session_id, duplicate) = {
            let inner = self.lock();
            match inner.session.as_ref() {
                None => return,
                Some(session) => (
                    session.id.clone(),
                    session
                        .blockers
                        .iter()
                        .any(|blocker| blocker.text == trimmed),
                ),
            }
        };
        if duplicate {
            return;
        }
        let blocker = FlowBlocker {
            id: blocker_id(),
            timestamp: now_iso(),
            text: trimmed.to_string(),
            dismissed: false,
        };
        {
            let mut inner = self.lock();
            let Some(session) = inner
                .session
                .as_mut()
                .filter(|session| session.id == session_id)
            else {
                return;
            };
            session.blockers.push(blocker.clone());
        }
        if let Ok(path) = self.path("blockers.jsonl") {
            let _ = append_line(
                &path,
                &json!({
                    "id": blocker.id,
                    "timestamp": blocker.timestamp,
                    "text": blocker.text,
                }),
            );
        }
        self.persist();
        let blockers = self
            .session_by_id(&session_id)
            .map(|session| session.blockers)
            .unwrap_or_default();
        self.broadcast(json!({"type": "flowBlockers", "blockers": blockers}));
        self.publish();
    }

    fn sync_blockers(&self) {
        let Some(directory) = self.session_dir() else {
            return;
        };
        let recorded = read_json_lines(&directory.join("blockers.jsonl"));
        let (changed, blockers) = {
            let mut inner = self.lock();
            let Some(session) = inner.session.as_mut() else {
                return;
            };
            let mut changed = false;
            for entry in recorded {
                let Some(text) = entry.get("text").and_then(Value::as_str) else {
                    continue;
                };
                if text.trim().is_empty()
                    || session.blockers.iter().any(|blocker| blocker.text == text)
                {
                    continue;
                }
                session.blockers.push(FlowBlocker {
                    id: entry
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            format!(
                                "blocker-{}",
                                &uuid::Uuid::new_v4().simple().to_string()[..8]
                            )
                        }),
                    timestamp: entry
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(now_iso),
                    text: text.to_string(),
                    dismissed: false,
                });
                changed = true;
            }
            (changed, session.blockers.clone())
        };
        if changed {
            self.persist();
            self.broadcast(json!({"type": "flowBlockers", "blockers": blockers}));
        }
    }

    fn dismiss_blocker(&self, id: Option<Value>) {
        let Some(session_id) = self
            .lock()
            .session
            .as_ref()
            .map(|session| session.id.clone())
        else {
            self.error("No Flow session exists.");
            return;
        };
        let Some(id) = id.and_then(|value| value.as_str().map(str::to_string)) else {
            self.error("A blocker dismissal needs the blocker id.");
            return;
        };
        let (blockers, exists) = {
            let mut inner = self.lock();
            let Some(session) = inner
                .session
                .as_mut()
                .filter(|session| session.id == session_id)
            else {
                return;
            };
            let exists = session.blockers.iter().any(|blocker| blocker.id == id);
            for blocker in session.blockers.iter_mut() {
                if blocker.id == id {
                    blocker.dismissed = true;
                }
            }
            (session.blockers.clone(), exists)
        };
        if !exists {
            self.error("That Flow blocker does not exist.");
            return;
        }
        self.persist();
        self.broadcast(json!({"type": "flowBlockers", "blockers": blockers}));
        self.publish();
    }

    // -------------------------------------------------------------- answer

    async fn answer(&self, id: Option<Value>, value: Option<Value>, target: Option<Value>) {
        let id = match &id {
            Some(Value::String(text)) => Some(Value::String(text.clone())),
            Some(Value::Number(number)) => Some(Value::String(number.to_string())),
            _ => None,
        };
        let Some(id) = id else {
            self.error("An answer needs the question id and a non-empty value.");
            return;
        };
        let Some(value) = value
            .as_ref()
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
        else {
            self.error("An answer needs the question id and a non-empty value.");
            return;
        };
        let value = value.to_string();
        let wanted = id.as_str().unwrap_or_default().to_string();

        if target.as_ref().and_then(Value::as_str) == Some("conversation") {
            let (question, agent, token) = {
                let inner = self.lock();
                match inner.conversation.as_ref() {
                    Some(conversation) => (
                        conversation.question.clone(),
                        conversation.agent.clone(),
                        conversation.token,
                    ),
                    None => (None, None, 0),
                }
            };
            let Some(question) = question else {
                self.error("No pending conversation question with that id.");
                return;
            };
            if question.id.as_key() != wanted {
                self.error("No pending conversation question with that id.");
                return;
            }
            let Some(agent) = agent else {
                self.error("No pending conversation question with that id.");
                return;
            };
            if !agent.answer(&question.id, &value).await {
                self.error("No pending conversation question with that id.");
                return;
            }
            let mut inner = self.lock();
            if let Some(conversation) = inner.conversation.as_mut().filter(|c| c.token == token) {
                conversation.question = None;
            }
            drop(inner);
            self.publish();
            return;
        }

        if target.as_ref().and_then(Value::as_str) == Some("goal") {
            // A restored interview publishes its question before its
            // attachment or resume owner has been created. The answer waits
            // for that owner instead of refusing the operator's answer.
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let (question, agent, token, waiting) = {
                    let inner = self.lock();
                    match inner.goal_creation.as_ref() {
                        Some(creation) => (
                            creation.question.clone(),
                            creation.agent.clone(),
                            creation.token,
                            creation.resuming,
                        ),
                        None => (None, None, 0, false),
                    }
                };
                let Some(question) = question else {
                    self.error("No pending Flow goal question with that id.");
                    return;
                };
                if question.id.as_key() != wanted {
                    self.error("No pending Flow goal question with that id.");
                    return;
                }
                let Some(agent) = agent else {
                    if waiting && tokio::time::Instant::now() < deadline {
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                        continue;
                    }
                    self.error("No pending Flow goal question with that id.");
                    return;
                };
                if !agent.answer(&question.id, &value) {
                    self.error("No pending Flow goal question with that id.");
                    return;
                }
                let mut inner = self.lock();
                if let Some(creation) = inner.goal_creation.as_mut().filter(|c| c.token == token) {
                    creation.question = None;
                }
                drop(inner);
                // The answered question is the confirming frame the client
                // reads: its snapshot no longer carries that goal question, so
                // the operator's draft leaves only once the server took it.
                self.publish();
                return;
            }
        }

        let (session_question, agent, session_id, token) = {
            let inner = self.lock();
            (
                inner
                    .session
                    .as_ref()
                    .and_then(|session| session.question.clone()),
                inner
                    .implementation
                    .as_ref()
                    .and_then(|implementation| implementation.agent.clone()),
                inner.session.as_ref().map(|session| session.id.clone()),
                inner
                    .implementation
                    .as_ref()
                    .map(|implementation| implementation.token),
            )
        };
        let (Some(question), Some(agent), Some(session_id), Some(token)) =
            (session_question, agent, session_id, token)
        else {
            self.error("No pending Flow question with that id.");
            return;
        };
        if question.id.as_key() != wanted || !agent.answer(&question.id, &value) {
            self.error("No pending Flow question with that id.");
            return;
        }
        {
            let mut inner = self.lock();
            if inner
                .implementation
                .as_ref()
                .is_some_and(|implementation| implementation.token == token)
            {
                if let Some(session) = inner
                    .session
                    .as_mut()
                    .filter(|session| session.id == session_id)
                {
                    session.question = None;
                }
            }
        }
        self.persist();
        self.publish();
    }

    // ---------------------------------------------------------- peer setup

    async fn peer_environment(&self) -> Result<HashMap<String, String>, String> {
        let Some(app) = self.app() else {
            return Err("The dashboard is no longer running.".to_string());
        };
        match app.providers.select_environment().await {
            Ok(environment) => Ok(environment
                .into_iter()
                .filter_map(|(key, value)| value.map(|value| (key, value)))
                .collect()),
            Err(error) => Err(error.message),
        }
    }

    fn agent_command(&self) -> Option<String> {
        let app = self.app()?;
        Some(app.config().agent_command.clone())
    }
}

/// Builds a frame whose first key is `type`, matching `{ type, ...snapshot }`.
fn ordered_frame(kind: &str, object: Map<String, Value>) -> Value {
    let mut ordered = Map::new();
    ordered.insert("type".into(), Value::String(kind.to_string()));
    for (key, value) in object.into_iter() {
        if key == "type" {
            continue;
        }
        ordered.insert(key, value);
    }
    Value::Object(ordered)
}

fn js_string_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        other => crate::jsjson::stringify(other),
    }
}

fn flow_question(question: &AcpQuestion) -> FlowQuestion {
    FlowQuestion {
        id: question.id.clone(),
        message: question.message.clone(),
        options: question.options.clone(),
    }
}

fn decisions_as_raw(decisions: &[FlowDecision]) -> Vec<RawDecision> {
    decisions
        .iter()
        .map(|decision| RawDecision {
            category: decision.category.clone(),
            concept: decision.concept.clone(),
            summary: decision.summary.clone(),
            files: decision.files.clone(),
        })
        .collect()
}

/// The concept one `structure` decision carries for every changed file no
/// valid concept names. It is one decision for the whole remainder, never one
/// per file.
const UNCLASSIFIED_CONCEPT: &str = "Unclassified changes";
/// The one description that unclassified decision carries.
const UNCLASSIFIED_SUMMARY: &str = "These changes fall outside the classified concepts.";
/// The description the retired per-file fallback wrote. A stored list carrying
/// it, one decision per file, is re-analyzed once on restore instead of being
/// republished.
const RETIRED_PER_FILE_SUMMARY: &str = "Show this file as a structure change";
/// The longest description a decision may carry.
const DECISION_SUMMARY_MAX_CHARS: usize = 120;
/// The most words a decision's one-line description may carry.
const DECISION_SUMMARY_MAX_WORDS: usize = 15;
/// Connectors that turn the description into elaboration instead of one clause.
const DECISION_SUMMARY_CONNECTORS: [&str; 6] = [
    "because",
    "so that",
    "in order to",
    "which",
    "while",
    "to avoid",
];
/// Source suffixes that mark a token as a file name rather than a concept.
const DECISION_PATH_EXTENSIONS: [&str; 18] = [
    "rs", "ts", "tsx", "js", "jsx", "json", "md", "toml", "yaml", "yml", "svelte", "css", "html",
    "py", "go", "lock", "sh", "txt",
];

/// True when `text` names a changed file instead of the behavior at stake.
fn decision_text_names_a_path(text: &str) -> bool {
    if text.contains('/') || text.contains('\\') {
        return true;
    }
    text.split_whitespace().any(|raw| {
        let token = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '-');
        let token = token.trim_end_matches('.');
        let Some((stem, extension)) = token.rsplit_once('.') else {
            return false;
        };
        !stem.is_empty()
            && DECISION_PATH_EXTENSIONS
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
    })
}

/// True when `text` carries a code identifier instead of prose.
fn decision_text_names_an_identifier(text: &str) -> bool {
    text.split_whitespace().any(|raw| {
        if raw.contains('`') {
            return true;
        }
        let token =
            raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '(' && c != ')');
        if token.contains('_') || token.contains("::") || token.contains('(') || token.contains(')')
        {
            return true;
        }
        let chars: Vec<char> = token.chars().collect();
        chars.windows(3).any(|window| {
            window[0].is_lowercase() && window[1].is_uppercase() && window[2].is_lowercase()
        })
    })
}

/// True when `text` quotes a diff count instead of describing the change.
fn decision_text_has_diff_statistic(text: &str) -> bool {
    let lower = text.to_lowercase();
    if ["insertions", "deletions", "files changed", "lines changed"]
        .iter()
        .any(|needle| lower.contains(needle))
    {
        return true;
    }
    let bytes = text.as_bytes();
    if bytes.iter().enumerate().any(|(index, byte)| {
        matches!(*byte, b'+' | b'-') && bytes.get(index + 1).is_some_and(u8::is_ascii_digit)
    }) {
        return true;
    }
    let words: Vec<String> = lower
        .split_whitespace()
        .map(|word| {
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .to_string()
        })
        .collect();
    words.windows(2).any(|pair| {
        !pair[0].is_empty()
            && pair[0].chars().all(|c| c.is_ascii_digit())
            && matches!(
                pair[1].as_str(),
                "file"
                    | "files"
                    | "line"
                    | "lines"
                    | "insertion"
                    | "insertions"
                    | "deletion"
                    | "deletions"
            )
    })
}

/// True when `text` is one sentence: no terminator followed by more text.
fn decision_summary_is_one_sentence(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    !chars.iter().enumerate().any(|(index, ch)| {
        matches!(ch, '.' | '!' | '?')
            && chars
                .get(index + 1)
                .is_some_and(|next| next.is_whitespace())
    })
}

/// True when `summary` is the one minimal description a decision carries: one
/// line, one sentence, no elaboration. The line names the concept and the
/// choice it asks for; a file path, a code identifier, or a diff count is an
/// implementation detail the developer must not receive.
fn decision_summary_is_minimal(summary: &str) -> bool {
    if summary.contains('\n') || summary.contains('\r') {
        return false;
    }
    let text = summary.trim();
    if text.is_empty() || text.chars().count() > DECISION_SUMMARY_MAX_CHARS {
        return false;
    }
    if text.split_whitespace().count() > DECISION_SUMMARY_MAX_WORDS {
        return false;
    }
    if decision_text_names_a_path(text)
        || decision_text_names_an_identifier(text)
        || decision_text_has_diff_statistic(text)
        || !decision_summary_is_one_sentence(text)
    {
        return false;
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    !DECISION_SUMMARY_CONNECTORS.iter().any(|connector| {
        let parts: Vec<&str> = connector.split(' ').collect();
        words
            .windows(parts.len())
            .any(|window| window == parts.as_slice())
    })
}

/// True when `concept` names the concept or behavior at stake rather than a
/// file change.
fn decision_concept_is_meaningful(concept: &str) -> bool {
    let text = concept.trim();
    !text.is_empty()
        && !text.contains('\n')
        && !text.contains('\r')
        && text.chars().count() <= DECISION_SUMMARY_MAX_CHARS
        && !decision_text_names_a_path(text)
        && !decision_text_has_diff_statistic(text)
}

pub(crate) fn is_server_fallback(
    category: &str,
    concept: &str,
    summary: &str,
    files: &[String],
) -> bool {
    category == "structure"
        && summary == RETIRED_PER_FILE_SUMMARY
        && files.len() == 1
        && concept == files[0]
}

fn raw_is_server_fallback(entry: &RawDecision) -> bool {
    is_server_fallback(
        &entry.category,
        &entry.concept,
        &entry.summary,
        &entry.files,
    )
}

fn decision_entry_problems(entry: &RawDecision) -> Vec<&'static str> {
    let mut problems: Vec<&'static str> = Vec::new();
    if !FLOW_CATEGORIES.contains(&entry.category.as_str()) {
        problems.push(
            "category must be one of contract, entity, naming, data, dependency, \
             irreversible, structure",
        );
    }
    if !decision_concept_is_meaningful(&entry.concept) {
        problems.push("concept must name the concept or behavior at stake, never a file path or a diff statistic");
    }
    if !decision_summary_is_minimal(&entry.summary) {
        problems.push(
            "summary must be one minimal sentence of at most 120 characters and 15 words, \
             with no file path, code identifier, diff statistic, or connector",
        );
    }
    if entry.files.is_empty() {
        problems.push("files must name at least one changed file");
    }
    problems
}

pub(crate) fn validate_decision_registration(
    raw: &[RawDecision],
    changed: &[String],
) -> Result<(), Vec<String>> {
    let known: HashSet<&str> = changed.iter().map(String::as_str).collect();
    let mut problems: Vec<String> = Vec::new();
    let mut covered: HashSet<&str> = HashSet::new();
    let mut identities: Vec<(String, Vec<String>, usize)> = Vec::new();
    for (index, entry) in raw.iter().enumerate() {
        let number = index + 1;
        for rule in decision_entry_problems(entry) {
            problems.push(format!("decision {number}: {rule}."));
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut unknown = false;
        for path in &entry.files {
            if !seen.insert(path.as_str()) {
                problems.push(format!("decision {number}: path \"{path}\" is repeated."));
            }
            if !known.contains(path.as_str()) {
                unknown = true;
                problems.push(format!(
                    "decision {number}: path \"{path}\" is not in request.json."
                ));
            } else {
                covered.insert(path.as_str());
            }
        }
        if !unknown && !entry.files.is_empty() {
            let mut key = entry.files.clone();
            key.sort();
            key.dedup();
            if let Some((_, _, first)) = identities
                .iter()
                .find(|(category, files, _)| category == &entry.category && files == &key)
            {
                problems.push(format!(
                    "decision {number}: category and file set repeat decision {first}; \
                     merge the concepts into one decision."
                ));
            } else {
                identities.push((entry.category.clone(), key, number));
            }
        }
    }
    for path in changed {
        if !covered.contains(path.as_str()) {
            problems.push(format!(
                "request.json path \"{path}\" is covered by no decision."
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Keeps every registered entry that can stand as a decision: a valid
/// category, a concept, a minimal description, and files from the current
/// diff. One malformed entry is dropped by itself, never the whole list: a
/// verbose description must not collapse a concept grouping into one decision
/// per file. `None` means no entry survived, so the diff has no classification.
fn validate_decisions(raw: &[RawDecision], files: &[FlowFile]) -> Option<Vec<RawDecision>> {
    let paths: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let mut decisions: Vec<RawDecision> = Vec::new();
    for entry in raw {
        if !decision_entry_problems(entry).is_empty() {
            continue;
        }
        let mut seen: Vec<String> = Vec::new();
        for path in entry.files.iter() {
            if !paths.contains(path.as_str()) {
                continue;
            }
            if !seen.iter().any(|existing| existing == path) {
                seen.push(path.clone());
            }
        }
        if seen.is_empty() {
            continue;
        }
        decisions.push(RawDecision {
            category: entry.category.clone(),
            concept: entry.concept.clone(),
            summary: entry.summary.clone(),
            files: seen,
        });
    }
    if decisions.is_empty() {
        None
    } else {
        Some(decisions)
    }
}

/// True when a stored decision list is the retired per-file fallback: one
/// `structure` decision per changed file, its concept the file path and its
/// description the retired sentence. Such a list is never republished; the
/// session re-analyzes its current diff once instead.
fn is_retired_per_file_fallback(raw: &[RawDecision]) -> bool {
    !raw.is_empty()
        && raw.iter().all(|entry| {
            entry.category == "structure"
                && entry.summary == RETIRED_PER_FILE_SUMMARY
                && entry.files.len() == 1
                && entry.concept == entry.files[0]
        })
}

fn reconcile(raw: &[RawDecision], files: &[FlowFile], session: &Session) -> Vec<FlowDecision> {
    let diffs: HashMap<String, String> = files
        .iter()
        .map(|file| (file.path.clone(), file.diff.clone()))
        .collect();
    let by_path: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let accepted: HashSet<&str> = session.accepted.iter().map(String::as_str).collect();
    let mut decisions: Vec<FlowDecision> = Vec::new();
    let mut covered: HashSet<String> = HashSet::new();

    for entry in raw {
        // A restored list can predate this validation. A malformed entry is
        // dropped alone, and the files it would have named still reach the
        // board through the fallback below.
        if !decision_entry_problems(entry).is_empty() {
            continue;
        }
        let paths: Vec<String> = entry
            .files
            .iter()
            .filter(|path| by_path.contains(path.as_str()))
            .cloned()
            .collect();
        if paths.is_empty() {
            continue;
        }
        let signature = decision_signature(&entry.category, &paths, &diffs);
        for path in paths.iter() {
            covered.insert(path.clone());
        }
        if decisions.iter().any(|decision| decision.id == signature) {
            continue;
        }
        let mut sorted = paths.clone();
        sorted.sort();
        sorted.dedup();
        decisions.push(FlowDecision {
            id: signature.clone(),
            category: entry.category.clone(),
            concept: entry.concept.clone(),
            summary: entry.summary.clone(),
            files: sorted,
            accepted: accepted.contains(signature.as_str()),
        });
    }

    // Every changed file no valid concept names is covered by exactly one
    // unclassified decision. Splitting the remainder per file would make a
    // changed file a review unit of its own, which the board never shows.
    let mut unclassified: Vec<String> = files
        .iter()
        .filter(|file| !covered.contains(&file.path))
        .map(|file| file.path.clone())
        .collect();
    unclassified.sort();
    unclassified.dedup();
    if !unclassified.is_empty() {
        let signature = decision_signature("structure", &unclassified, &diffs);
        if !decisions.iter().any(|decision| decision.id == signature) {
            decisions.push(FlowDecision {
                id: signature.clone(),
                category: "structure".to_string(),
                concept: UNCLASSIFIED_CONCEPT.to_string(),
                summary: UNCLASSIFIED_SUMMARY.to_string(),
                files: unclassified,
                accepted: accepted.contains(signature.as_str()),
            });
        }
    }

    decisions
}

fn parse_session(stored: &Value, id: &str, started_at: &str) -> Option<Session> {
    let worktree = stored.get("worktree").and_then(Value::as_str)?;
    let branch = stored.get("branch").and_then(Value::as_str)?;
    let status = stored.get("status").and_then(Value::as_str)?;
    if !matches!(status, "idle" | "running" | "stopped" | "merged") {
        return None;
    }
    let array = |name: &str| stored.get(name).cloned().filter(Value::is_array);
    let strings = |name: &str| -> Vec<String> {
        array(name)
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    };
    let typed = |name: &str| -> Vec<Value> {
        array(name)
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default()
    };
    let stored_decisions = stored
        .get("decisions")
        .filter(|value| value.is_array())
        .or_else(|| stored.get("widgets").filter(|value| value.is_array()))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut decisions = Vec::new();
    for value in stored_decisions {
        if let Ok(decision) = serde_json::from_value::<FlowDecision>(value) {
            decisions.push(decision);
        }
    }
    let mut files = Vec::new();
    for value in typed("files") {
        if let Ok(file) = serde_json::from_value::<FlowFile>(value) {
            files.push(file);
        }
    }
    let mut steering = Vec::new();
    for value in typed("steering") {
        if let Ok(note) = serde_json::from_value::<FlowSteeringNote>(value) {
            steering.push(note);
        }
    }
    let mut checkpoints = Vec::new();
    for value in typed("checkpoints") {
        if let Ok(checkpoint) = serde_json::from_value::<FlowCheckpoint>(value) {
            checkpoints.push(checkpoint);
        }
    }
    let mut blockers = Vec::new();
    for value in typed("blockers") {
        if let Ok(blocker) = serde_json::from_value::<FlowBlocker>(value) {
            blockers.push(blocker);
        }
    }
    let mut session = Session {
        id: id.to_string(),
        base_revision: stored
            .get("baseRevision")
            .and_then(Value::as_str)
            .map(str::to_string),
        worktree: worktree.to_string(),
        branch: branch.to_string(),
        status: status.to_string(),
        surgical_change: stored.get("surgicalChange") == Some(&Value::Bool(true)),
        goal: stored
            .get("goal")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        decision_board: stored
            .get("decisionBoard")
            .or_else(|| stored.get("decisions").filter(|value| value.is_string()))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        steering,
        accepted: strings("accepted"),
        decisions,
        files,
        checkpoints: normalize_checkpoints(checkpoints),
        verification: stored
            .get("verification")
            .filter(|value| value.is_object())
            .and_then(|value| serde_json::from_value(value.clone()).ok()),
        blockers,
        prs: {
            let mut parsed: Vec<FlowPr> = typed("prs")
                .into_iter()
                .filter_map(|value| serde_json::from_value(value).ok())
                .collect();
            if parsed.is_empty() {
                if let Some(pr) = stored
                    .get("pr")
                    .filter(|value| value.is_object())
                    .and_then(|value| serde_json::from_value::<FlowPr>(value.clone()).ok())
                {
                    parsed.push(pr);
                }
            }
            parsed
        },
        pr: stored
            .get("pr")
            .filter(|value| value.is_object())
            .and_then(|value| serde_json::from_value(value.clone()).ok()),
        agent_pull_requests: stored.get("agentPullRequests") == Some(&Value::Bool(true)),
        pr_error: stored
            .get("prError")
            .and_then(Value::as_str)
            .map(str::to_string),
        leftover: stored
            .get("leftover")
            .and_then(Value::as_str)
            .map(str::to_string),
        cleanup_pending: stored.get("cleanupPending") == Some(&Value::Bool(true)),
        question: None,
        pushed_tip: stored
            .get("pushedTip")
            .and_then(Value::as_str)
            .map(str::to_string),
        pr_failed_tip: stored
            .get("prFailedTip")
            .and_then(Value::as_str)
            .map(str::to_string),
        last_diff_hash: stored
            .get("lastDiffHash")
            .and_then(Value::as_str)
            .map(str::to_string),
        created_at: stored
            .get("createdAt")
            .and_then(Value::as_str)
            .unwrap_or(started_at)
            .to_string(),
        updated_at: stored
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or(started_at)
            .to_string(),
    };
    if !session.prs.is_empty() {
        session.pr = session.prs.last().cloned();
    }
    Some(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_one_session_restores_legacy_widgets_as_decisions() {
        // The stored widget still carries the retired `rationale` field; an
        // existing session.json must restore and render without it.
        let stored = json!({
            "worktree": "/worktree",
            "branch": "flow/deadbeef",
            "status": "idle",
            "goal": "a goal",
            "decisions": "the stored board",
            "widgets": [{
                "id": "decision-1",
                "category": "structure",
                "concept": "One decision",
                "summary": "One short decision sentence.",
                "rationale": "The longer detail.",
                "files": ["src/a.ts"],
                "accepted": true,
            }],
        });
        let session = parse_session(&stored, "deadbeef", &now_iso()).expect("a session");
        assert_eq!(session.decision_board, "the stored board");
        assert_eq!(session.decisions.len(), 1);
        assert_eq!(session.decisions[0].concept, "One decision");
        assert_eq!(session.decisions[0].summary, "One short decision sentence.");
        assert!(session.decisions[0].accepted);
    }

    fn test_file(path: &str, diff: &str) -> FlowFile {
        FlowFile {
            path: path.to_string(),
            status: "modified".to_string(),
            insertions: 1,
            deletions: 0,
            diff: diff.to_string(),
            omitted: None,
        }
    }

    fn idle_session() -> Session {
        parse_session(
            &json!({"worktree": "/worktree", "branch": "flow/id", "status": "idle"}),
            "id",
            &now_iso(),
        )
        .expect("a session")
    }

    #[test]
    fn a_decision_summary_is_one_minimal_parseable_line() {
        // The target form the flow prompt asks for.
        assert!(decision_summary_is_minimal(
            "Introduce a feature flag to control request exclusion from audit logs."
        ));
        assert!(decision_summary_is_minimal(
            "Forge client: accept one shared HTTP client"
        ));
        assert!(!decision_summary_is_minimal(""));
        assert!(!decision_summary_is_minimal("   "));
        assert!(!decision_summary_is_minimal("Accept it\nand move on"));
        assert!(!decision_summary_is_minimal(&"word ".repeat(16)));
        assert!(!decision_summary_is_minimal(&"a".repeat(121)));
        for prose in [
            "Accept the client because callers share it",
            "Accept the client so that callers share it",
            "Accept the client in order to share it",
            "Accept the client which callers share",
            "Accept the client while callers share it",
            "Accept the client to avoid a second pool",
        ] {
            assert!(!decision_summary_is_minimal(prose), "{prose}");
        }
        // A path, a code identifier, a diff count, or a second sentence is an
        // implementation detail, not a decision.
        for detail in [
            "Accept the change in src/a.ts",
            "Accept the flow_mode grouping",
            "Accept the sessionDecisions shape",
            "Accept the change (+12 -3)",
            "Accept 3 files changed",
            "Accept it. Then move on.",
        ] {
            assert!(!decision_summary_is_minimal(detail), "{detail}");
        }
    }

    #[test]
    fn one_malformed_entry_keeps_the_valid_concept_and_its_files() {
        let files = vec![
            test_file("src/config.ts", "+flag\n"),
            test_file("src/feature.ts", "+feature\n"),
            test_file("src/feature.test.ts", "+test\n"),
            test_file("README.md", "+docs\n"),
        ];
        let raw = vec![
            RawDecision {
                category: "contract".to_string(),
                concept: "Feature flag".to_string(),
                summary: "Introduce a feature flag to control request exclusion from audit logs."
                    .to_string(),
                // The same path twice never repeats in the kept decision.
                files: vec![
                    "src/config.ts".to_string(),
                    "src/feature.ts".to_string(),
                    "src/config.ts".to_string(),
                    "src/feature.test.ts".to_string(),
                ],
            },
            RawDecision {
                category: "contract".to_string(),
                concept: "Rollout docs".to_string(),
                summary: "Document the flag because operators need the rollout order".to_string(),
                files: vec!["README.md".to_string()],
            },
        ];
        let validated = validate_decisions(&raw, &files).expect("the valid concept survives");
        assert_eq!(validated.len(), 1);
        assert_eq!(
            validated[0].files,
            vec![
                "src/config.ts".to_string(),
                "src/feature.ts".to_string(),
                "src/feature.test.ts".to_string(),
            ]
        );
        let decisions = reconcile(&validated, &files, &idle_session());
        // The concept survives whole and the dropped entry's file is the only
        // unclassified decision; no concept file is split off by itself.
        assert_eq!(decisions.len(), 2);
        assert_eq!(decisions[0].category, "contract");
        let mut kept = decisions[0].files.clone();
        kept.sort();
        let mut expected = vec![
            "src/config.ts".to_string(),
            "src/feature.ts".to_string(),
            "src/feature.test.ts".to_string(),
        ];
        expected.sort();
        assert_eq!(kept, expected);
        assert_eq!(decisions[1].category, "structure");
        assert_eq!(decisions[1].concept, "Unclassified changes");
        assert_eq!(decisions[1].files, vec!["README.md".to_string()]);
    }

    #[test]
    fn a_list_with_no_valid_entry_is_no_classification() {
        let files = vec![test_file("src/a.ts", "+a\n")];
        let verbose = RawDecision {
            category: "contract".to_string(),
            concept: "One grouping".to_string(),
            summary: "Show one grouping because it fits".to_string(),
            files: vec!["src/a.ts".to_string()],
        };
        assert!(validate_decisions(&[verbose], &files).is_none());
        let foreign = RawDecision {
            category: "contract".to_string(),
            concept: "One grouping".to_string(),
            summary: "Show one grouping".to_string(),
            files: vec!["src/other.ts".to_string()],
        };
        assert!(validate_decisions(&[foreign], &files).is_none());
    }

    #[test]
    fn an_unchanged_accepted_decision_keeps_its_signature_and_acceptance() {
        let files = vec![test_file("src/a.ts", "+a\n"), test_file("src/b.ts", "+b\n")];
        let raw = vec![RawDecision {
            category: "data".to_string(),
            concept: "Stored configuration".to_string(),
            summary: "Store the configuration in one typed record".to_string(),
            files: vec!["src/a.ts".to_string(), "src/b.ts".to_string()],
        }];
        let mut session = idle_session();
        let before = reconcile(&raw, &files, &session);
        assert_eq!(before.len(), 1);
        session.accepted = vec![before[0].id.clone()];
        let again = reconcile(&raw, &files, &session);
        assert_eq!(again[0].id, before[0].id);
        assert!(again[0].accepted);

        // An edit to any covered file is a new change and a new decision.
        let edited = vec![
            test_file("src/a.ts", "+a\n"),
            test_file("src/b.ts", "+b changed\n"),
        ];
        let changed = reconcile(&raw, &edited, &session);
        assert_ne!(changed[0].id, before[0].id);
        assert!(!changed[0].accepted);
    }

    #[test]
    fn uncovered_files_fall_back_to_one_unclassified_decision() {
        let files = vec![test_file("src/a.ts", "+a\n"), test_file("src/b.ts", "+b\n")];
        let session = parse_session(
            &json!({"worktree": "/worktree", "branch": "flow/id", "status": "idle"}),
            "id",
            &now_iso(),
        )
        .expect("a session");
        let decisions = reconcile(&[], &files, &session);
        assert_eq!(
            decisions.len(),
            1,
            "one decision covers the whole remainder"
        );
        assert_eq!(decisions[0].category, "structure");
        assert_eq!(decisions[0].concept, "Unclassified changes");
        assert_eq!(decisions[0].summary, UNCLASSIFIED_SUMMARY);
        assert_eq!(
            decisions[0].files,
            vec!["src/a.ts".to_string(), "src/b.ts".to_string()]
        );
        assert!(decision_concept_is_meaningful(&decisions[0].concept));
        assert!(decision_summary_is_minimal(&decisions[0].summary));
    }

    #[test]
    fn a_partial_classification_keeps_each_concept_and_groups_the_rest() {
        let files = vec![
            test_file("src/a.ts", "+a\n"),
            test_file("src/b.ts", "+b\n"),
            test_file("src/c.ts", "+c\n"),
        ];
        let raw = vec![RawDecision {
            category: "data".to_string(),
            concept: "Stored configuration".to_string(),
            summary: "Store the configuration in one typed record".to_string(),
            files: vec!["src/a.ts".to_string(), "src/b.ts".to_string()],
        }];
        let decisions = reconcile(&raw, &files, &idle_session());
        assert_eq!(decisions.len(), 2);
        assert_eq!(decisions[0].concept, "Stored configuration");
        assert_eq!(
            decisions[0].files,
            vec!["src/a.ts".to_string(), "src/b.ts".to_string()],
            "a valid concept stays whole"
        );
        assert_eq!(decisions[1].concept, "Unclassified changes");
        assert_eq!(
            decisions[1].files,
            vec!["src/c.ts".to_string()],
            "the uncovered files arrive as one decision, never one per file"
        );
    }

    #[test]
    fn a_retired_per_file_fallback_is_recognized_and_a_concept_list_is_not() {
        let legacy = vec![
            RawDecision {
                category: "structure".to_string(),
                concept: "src/a.ts".to_string(),
                summary: RETIRED_PER_FILE_SUMMARY.to_string(),
                files: vec!["src/a.ts".to_string()],
            },
            RawDecision {
                category: "structure".to_string(),
                concept: "src/b.ts".to_string(),
                summary: RETIRED_PER_FILE_SUMMARY.to_string(),
                files: vec!["src/b.ts".to_string()],
            },
        ];
        assert!(is_retired_per_file_fallback(&legacy));
        assert!(!is_retired_per_file_fallback(&[]));
        let concept = vec![RawDecision {
            category: "structure".to_string(),
            concept: "Unclassified changes".to_string(),
            summary: UNCLASSIFIED_SUMMARY.to_string(),
            files: vec!["src/a.ts".to_string(), "src/b.ts".to_string()],
        }];
        assert!(!is_retired_per_file_fallback(&concept));
        let mixed = vec![legacy[0].clone(), concept[0].clone()];
        assert!(!is_retired_per_file_fallback(&mixed));
    }

    #[test]
    fn a_decision_concept_names_behavior_never_a_path_or_a_diff_count() {
        for concept in [
            "Unclassified changes",
            "Request exclusion contract",
            "Stored configuration",
        ] {
            assert!(decision_concept_is_meaningful(concept), "{concept}");
        }
        for concept in [
            "",
            "src/a.ts",
            "a.ts",
            "3 files changed",
            "The change (+12 -3)",
        ] {
            assert!(!decision_concept_is_meaningful(concept), "{concept}");
        }
    }

    #[test]
    fn a_checkpoint_record_keeps_its_check_not_a_stale_file_count() {
        let record = json!({"commit": "0123456789abcdef", "files": 2});
        let checkpoint = checkpoint_from_value(&record).expect("a checkpoint");
        // The record's count is display metadata; the commit's real file list is
        // read from git on the next tick.
        assert!(checkpoint.files.is_empty());
        assert!(!checkpoint.files_loaded);

        // An older stored session wrote a count where the view now expects the
        // file list; it reads without dropping the checkpoint.
        let legacy: FlowCheckpoint = serde_json::from_value(json!({
            "id": "checkpoint-0123456",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "summary": "the recorded unit",
            "commit": "0123456",
            "files": 2,
            "verification": "passed",
        }))
        .expect("a legacy checkpoint");
        assert!(legacy.files.is_empty());
        assert!(!legacy.files_loaded);

        // A stored file list survives the read; only its loaded flag is reset.
        let file = FlowFile {
            path: "src/app.ts".to_string(),
            status: "modified".to_string(),
            insertions: 1,
            deletions: 0,
            diff: "diff --git a/src/app.ts b/src/app.ts\n@@ -1 +1 @@\n-old\n+new".to_string(),
            omitted: None,
        };
        let stored: FlowCheckpoint = serde_json::from_value(json!({
            "id": "checkpoint-0123456",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "summary": "the recorded unit",
            "commit": "0123456",
            "files": [file],
            "verification": "passed",
        }))
        .expect("a stored checkpoint");
        assert_eq!(stored.files.len(), 1);
        assert_eq!(stored.files[0].path, "src/app.ts");
        assert!(!stored.files_loaded);

        // The checkpoint carries the local check that produced its verdict.
        let checked = checkpoint_from_value(&json!({
            "commit": "0123456789abcdef",
            "files": 2,
            "verification": "passed",
            "command": "cargo test --workspace",
            "output": "test result: ok. 1 passed\n",
        }))
        .expect("a checked checkpoint");
        assert_eq!(checked.command, "cargo test --workspace");
        assert_eq!(checked.output, "test result: ok. 1 passed\n");
    }

    #[test]
    fn one_commit_holds_one_checkpoint_however_long_its_record_names_it() {
        // The prompt asks for at least seven characters, so an eight-character
        // record is legal input and must name the entry the live tick wrote.
        let live = checkpoint_from_value(&json!({
            "id": "checkpoint-0123456",
            "commit": "0123456",
            "summary": "the live entry",
        }))
        .expect("the live entry");
        let record = checkpoint_from_value(&json!({
            "id": "checkpoint-0123456",
            "commit": "01234567",
            "summary": "the agent's record",
        }))
        .expect("the record");
        assert_eq!(record.commit, "0123456");
        let kept = normalize_checkpoints(vec![live, record]);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].commit, "0123456");
        assert_eq!(kept[0].summary, "the live entry");

        // A record id another checkpoint already holds never reaches the client
        // twice: the second commit keeps the id its commit derives.
        let first = checkpoint_from_value(&json!({"id": "shared", "commit": "1111111"}))
            .expect("the first checkpoint");
        let second = checkpoint_from_value(&json!({"id": "shared", "commit": "2222222"}))
            .expect("the second checkpoint");
        let kept = normalize_checkpoints(vec![first, second]);
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert_eq!(kept[0].id, "shared");
        assert_eq!(kept[1].id, "checkpoint-2222222");
    }

    #[test]
    fn a_decision_signature_ignores_file_order_and_concept() {
        let diffs = HashMap::from([
            (
                "a".to_string(),
                "diff --git a/a b/a\nindex 1..2\n+x".to_string(),
            ),
            ("b".to_string(), "diff --git a/b b/b\n+y".to_string()),
        ]);
        let forward = decision_signature("data", &["a".to_string(), "b".to_string()], &diffs);
        let reverse = decision_signature("data", &["b".to_string(), "a".to_string()], &diffs);
        assert_eq!(forward, reverse);
        assert_eq!(forward.len(), 16);
    }

    #[test]
    fn every_flow_command_is_handled() {
        let names = [
            "createFlowGoal",
            "cancelFlowGoal",
            "startFlowImplementation",
            "stopFlowImplementation",
            "retryFlowPr",
            "markFlowPrReady",
            "mergeFlowPr",
            "sendFlowSteering",
            "acceptFlowDecision",
            "refuseFlowDecision",
            "openFlowDecision",
            "closeFlowDecision",
            "sendFlowConversation",
            "sendFlowConclusion",
            "dismissFlowBlocker",
            "flowAnswer",
        ];
        for name in names {
            let frame = format!("{{\"type\":\"{name}\"}}");
            let command = crate::command::command_from_json(&frame)
                .unwrap_or_else(|| panic!("{name} parses"));
            assert!(handles(&command), "{name} belongs to Flow");
        }
        let goal = crate::command::command_from_json("{\"type\":\"getGoal\"}").expect("getGoal");
        assert!(!handles(&goal));
    }

    #[test]
    fn a_pr_title_is_the_goals_first_line() {
        assert_eq!(pr_title("# Flow goal\n\nMake it work."), "Flow goal");
        assert_eq!(pr_title(""), "Flow session");
        let long = "x".repeat(200);
        assert_eq!(pr_title(&long).chars().count(), 120);
    }

    #[test]
    fn a_conversation_message_starts_one_turn_and_queues_the_next() {
        let mut conversation = Conversation {
            token: 1,
            decision_id: "decision-1".to_string(),
            agent: None,
            messages: Vec::new(),
            activity: Vec::new(),
            question: None,
            busy: false,
            queue: Vec::new(),
        };
        assert!(conversation.enqueue_message("Which caller observes this?"));
        assert!(conversation.busy);
        assert!(conversation.queue.is_empty());
        assert_eq!(
            conversation.messages,
            vec![ConversationMessage {
                role: "developer".to_string(),
                text: "Which caller observes this?".to_string(),
            }]
        );

        // A message that arrives while the turn runs waits for that turn's
        // finish to drain it, and the same call never drops it.
        assert!(!conversation.enqueue_message("And the stored shape?"));
        assert_eq!(
            conversation.queue,
            vec!["And the stored shape?".to_string()]
        );
        assert_eq!(conversation.messages.len(), 2);
    }

    #[test]
    fn a_drained_turn_never_leaves_the_conversation_idle() {
        let mut conversation = Conversation {
            token: 1,
            decision_id: "decision-1".to_string(),
            agent: None,
            messages: Vec::new(),
            activity: Vec::new(),
            question: None,
            busy: false,
            queue: Vec::new(),
        };
        assert!(conversation.enqueue_message("first"));
        assert!(!conversation.enqueue_message("second"));
        assert!(!conversation.enqueue_message("third"));

        // Each claim takes one message and keeps the flag set: a message that
        // arrives between two drained turns queues behind the claimed one
        // instead of starting a second prompt on the same session.
        assert_eq!(
            conversation.claim_queued_message().as_deref(),
            Some("second")
        );
        assert!(conversation.busy);
        assert!(!conversation.enqueue_message("fourth"));
        assert_eq!(
            conversation.claim_queued_message().as_deref(),
            Some("third")
        );
        assert!(conversation.busy);
        assert_eq!(
            conversation.claim_queued_message().as_deref(),
            Some("fourth")
        );
        assert!(conversation.busy);

        // The flag clears only on an empty queue, where no turn is claimed.
        assert_eq!(conversation.claim_queued_message(), None);
        assert!(!conversation.busy);
        assert!(conversation.enqueue_message("fifth"));
        assert!(conversation.busy);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_torn_down_mode_writes_no_session_directory_into_the_working_directory() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is after the epoch")
            .as_nanos();
        let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("flow-torn-down-{}-{nanos}", std::process::id()));
        let repo = scratch.join("repo");
        std::fs::create_dir_all(&repo).expect("a repository");
        let state = scratch.join("state");
        std::fs::create_dir_all(&state).expect("a state root");
        let config = crate::config::Config {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            adrs_dir: repo.join("adrs"),
            repo_dir: repo.clone(),
            goal_file: repo.join("GOAL.md"),
            static_dir: None,
            agent_command: "false".to_string(),
            state_dir: state,
            allowed_hosts: Vec::new(),
            feedback: None,
        };
        let journal = crate::journal::Journal::open(&config.state_dir, &config.repo_dir, 0);
        let app = crate::app::App::new(config, journal);
        let mode = Arc::new(FlowMode::new(&app));
        let stored = json!({
            "worktree": scratch.join("worktree").display().to_string(),
            "branch": "flow/deadbeef",
            "status": "running",
            "goal": "a torn-down goal",
            "files": [{
                "path": "src/a.txt",
                "status": "modified",
                "insertions": 1,
                "deletions": 0,
                "diff": "@@ -1 +1 @@\n-old\n+new\n",
            }],
        });
        let session = parse_session(&stored, "deadbeef", &now_iso()).expect("a session");
        mode.lock().session = Some(session);

        let working_directory = std::env::current_dir().expect("a working directory");
        let leaked = working_directory.join("deadbeef");
        assert!(
            !leaked.exists(),
            "the fixture's session directory already exists at {leaked:?}"
        );

        drop(app);
        assert!(
            mode.live_flow_root().is_none(),
            "a torn-down mode has no root"
        );
        assert!(
            mode.session_dir().is_none(),
            "a torn-down mode addresses no session directory"
        );
        mode.run_analyst()
            .await
            .expect("a torn-down analyst turn is a no-op");
        assert!(
            !leaked.exists(),
            "a torn-down analyst turn wrote into the process working directory"
        );
        std::fs::remove_dir_all(&scratch).expect("the scratch root is removed");
    }

    #[test]
    fn a_server_fallback_is_identified_by_its_whole_entry() {
        let path = "src/a.ts".to_string();
        assert!(is_server_fallback(
            "structure",
            &path,
            RETIRED_PER_FILE_SUMMARY,
            &[path.clone()]
        ));
        assert!(!is_server_fallback(
            "contract",
            &path,
            RETIRED_PER_FILE_SUMMARY,
            &[path.clone()]
        ));
        assert!(!is_server_fallback(
            "structure",
            "Feature flag",
            RETIRED_PER_FILE_SUMMARY,
            &[path.clone()]
        ));
        assert!(!is_server_fallback(
            "structure",
            &path,
            "Show this file as a structure change.",
            &[path.clone()]
        ));
        assert!(!is_server_fallback(
            "structure",
            &path,
            RETIRED_PER_FILE_SUMMARY,
            &[path.clone(), "src/b.ts".to_string()]
        ));
        assert!(!is_server_fallback(
            "structure",
            "Feature flag",
            "Show the file as structure",
            &[]
        ));
    }

    #[test]
    fn a_registered_list_survives_the_analyst_validation_whole() {
        let files = vec![test_file("src/a.ts", "+a\n"), test_file("src/b.ts", "+b\n")];
        let raw = vec![
            RawDecision {
                category: "contract".to_string(),
                concept: "Application contract".to_string(),
                summary: "The application's observable contract changed.".to_string(),
                files: vec!["src/a.ts".to_string()],
            },
            RawDecision {
                category: "data".to_string(),
                concept: "Stored configuration".to_string(),
                summary: "The stored configuration changed.".to_string(),
                files: vec!["src/b.ts".to_string()],
            },
        ];
        let changed: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        assert!(validate_decision_registration(&raw, &changed).is_ok());
        let validated = validate_decisions(&raw, &files).expect("the registered list stands");
        assert_eq!(validated.len(), 2);
        let decisions = reconcile(&validated, &files, &idle_session());
        assert_eq!(decisions.len(), 2);
        assert!(
            decisions
                .iter()
                .all(|decision| decision.category != "structure"),
            "{decisions:?}"
        );
    }

    #[test]
    fn a_registration_names_every_rule_and_every_missing_path() {
        let raw = vec![
            RawDecision {
                category: "misc".to_string(),
                concept: "src/a.ts".to_string(),
                summary: "Accept it because it is easier.".to_string(),
                files: vec!["src/a.ts".to_string()],
            },
            RawDecision {
                category: "contract".to_string(),
                concept: "Application contract".to_string(),
                summary: "The contract changed.".to_string(),
                files: Vec::new(),
            },
            RawDecision {
                category: "data".to_string(),
                concept: "Stored configuration".to_string(),
                summary: "The stored configuration changed.".to_string(),
                files: vec!["src/a.ts".to_string(), "src/a.ts".to_string()],
            },
            RawDecision {
                category: "entity".to_string(),
                concept: "Foreign file".to_string(),
                summary: "Name a foreign path.".to_string(),
                files: vec!["src/outside.ts".to_string()],
            },
        ];
        let errors =
            validate_decision_registration(&raw, &["src/a.ts".to_string(), "src/b.ts".to_string()])
                .expect_err("the list is refused");
        let text = errors.join("\n");
        for needle in [
            "decision 1: category must be one of",
            "decision 1: concept must name",
            "decision 1: summary must be one minimal",
            "decision 2: files must name at least one",
            "decision 3: path \"src/a.ts\" is repeated",
            "decision 4: path \"src/outside.ts\" is not in request.json",
            "request.json path \"src/b.ts\" is covered by no decision",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in\n{text}");
        }
    }
}
