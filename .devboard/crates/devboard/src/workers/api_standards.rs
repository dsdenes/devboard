//! The detached API Standards worker.
//!
//! One worker per repository and harness version audits the HTTP surface the
//! dashboard server exposes against the project's REST skill, one cycle at a
//! time. It never edits the checkout and never files an issue itself: the
//! turn's only forge write is `issue_create`, and the worker records every
//! decision from the answer the peer writes.
//!
//! Durable surface: `<STATE_DIR>/api-standards/<repo key>/` carries the
//! versioned and legacy state, settings, and control channel; the checkout's
//! `.devboard/.tmp/api-standards/` carries the repository lock, the
//! cross-version cycle lease, and one directory per cycle.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::acp::{
    AcpActivity, AcpConnection, AcpConnectionOptions, AcpEvent, AcpQuestion, PermissionPolicy,
};
use crate::forge::{
    classify_forge_read_failure, is_forge_read_latency, is_forge_read_stall, Forge,
    ForgeReadFailureKind, ForgeReadRetry, ForgeRemote, RequiredAccess,
};
use crate::journal::repo_key;
use crate::providers::{
    create_worker_provider_environment, Env, ProviderOptions, WorkerProviderEnvironment,
};
use crate::workers::startup::{inherited_notice, inherited_state_path, versioned_state_files};

use super::mcp_optimizer::{iso, now_iso};
use super::watchdog::{
    acquire_lock, claim_cycle, live_lock_owner, live_lock_owners, versioned_lock_path, ClaimHandle,
    LockDetails, LockHandle, LockResult,
};
use super::WorkerInvocation;

/* ------------------------------------------------------------------------ */
/* Constants and paths                                                       */
/* ------------------------------------------------------------------------ */

pub const API_STANDARDS_DIRECTORY: &str = "api-standards";
pub const STATE_VERSION: i64 = 1;
pub const CYCLE_VERSION: i64 = 1;
pub const SYNC_INTERVAL_MS: u64 = 60_000;
pub const HOUR_MS: i64 = 60 * 60_000;
pub const DEFAULT_MAX_PER_HOUR: Option<i64> = Some(10);
pub const DEFAULT_MAX_PENDING: Option<i64> = Some(5);
pub const DEFAULT_INTERVAL_MINUTES: i64 = 60;
pub const CADENCE_MIN_MINUTES: i64 = 1;
pub const CADENCE_MAX_MINUTES: i64 = 1440;
pub const LIMIT_MIN: i64 = 1;
pub const LIMIT_MAX: i64 = 100;
pub const CYCLE_ISSUE_LIMIT: i64 = 100;
pub const TITLE_MAX: usize = 200;

pub const API_STANDARDS_LABEL: &str = "api-standards";
pub const LABEL_COLOR: &str = "0e8a16";
pub const LABEL_DESCRIPTION: &str = "HTTP API deviation from the project REST standard";

pub const DEFAULT_SKILL_DIRECTORY: &str = ".omp/skills/devboard-restful-api-implementation";
pub const SKILL_FILE: &str = "SKILL.md";
pub const RULES_FILE: &str = "references/zalando-rest-rules.md";

pub const TICK_MS: u64 = 250;
pub const DEFAULT_AGENT_COMMAND: &str = "omp acp";
pub const FIRST_LINE_MAX: usize = 400;
pub const READ_TIMEOUT_MS: u64 = 30_000;
pub const CYCLE_TIMEOUT_MS: u64 = 20 * 60_000;
pub const ACTIVITY_MAX_ENTRIES: usize = 1000;
pub const ACTIVITY_MAX_BYTES: usize = 1024 * 1024;
pub const ACTIVITY_TRIMMED_MARKER: &str = "Earlier activity was trimmed.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub skill_dir: String,
    pub skill_document: String,
    pub rules_document: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            skill_dir: DEFAULT_SKILL_DIRECTORY.to_string(),
            skill_document: format!("{DEFAULT_SKILL_DIRECTORY}/{SKILL_FILE}"),
            rules_document: format!("{DEFAULT_SKILL_DIRECTORY}/{RULES_FILE}"),
        }
    }
}

/// The fixed audit configuration. No environment variable is added.
pub fn api_standards_config() -> Config {
    Config::default()
}

/// `<state-dir>/api-standards`.
pub fn api_standards_root(state_dir: &Path) -> PathBuf {
    state_dir.join(API_STANDARDS_DIRECTORY)
}

pub fn repo_state_directory(state_dir: &Path, repo_dir: &Path) -> PathBuf {
    api_standards_root(state_dir).join(repo_key(repo_dir))
}

pub fn state_path(state_dir: &Path, repo_dir: &Path) -> PathBuf {
    repo_state_directory(state_dir, repo_dir).join("state.json")
}

/// One worker version's state beside the legacy state older harnesses write.
pub fn versioned_state_path(state_dir: &Path, repo_dir: &Path, version: Option<&str>) -> PathBuf {
    repo_state_directory(state_dir, repo_dir)
        .join("workers")
        .join(worker_version_key(version))
        .join("state.json")
}

pub fn versioned_control_directory(
    state_dir: &Path,
    repo_dir: &Path,
    version: Option<&str>,
) -> PathBuf {
    repo_state_directory(state_dir, repo_dir)
        .join("workers")
        .join(worker_version_key(version))
        .join("control")
}

/// Every versioned worker directory under one repository state, sorted.
pub fn worker_state_directories(state_dir: &Path, repo_dir: &Path) -> Vec<PathBuf> {
    let root = repo_state_directory(state_dir, repo_dir).join("workers");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut directories: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path())
        .collect();
    directories.sort();
    directories
}

pub fn settings_path(state_dir: &Path, repo_dir: &Path) -> PathBuf {
    repo_state_directory(state_dir, repo_dir).join("settings.json")
}

pub fn control_directory(state_dir: &Path, repo_dir: &Path) -> PathBuf {
    repo_state_directory(state_dir, repo_dir).join("control")
}

/// `<REPO_DIR>/.devboard/.tmp/api-standards`, the checkout-anchored work tree.
pub fn work_directory(repo_dir: &Path) -> PathBuf {
    absolute(repo_dir)
        .join(".devboard")
        .join(".tmp")
        .join(API_STANDARDS_DIRECTORY)
}

/// The repository-anchored lock: one audit cycle per checkout.
pub fn lock_path(repo_dir: &Path) -> PathBuf {
    work_directory(repo_dir).join("lock")
}

pub fn cycles_directory(repo_dir: &Path) -> PathBuf {
    work_directory(repo_dir).join("cycles")
}

pub fn cycle_claim_path(repo_dir: &Path) -> PathBuf {
    work_directory(repo_dir).join("cycle-claim")
}

pub fn cycle_directory(repo_dir: &Path, cycle_id: &str) -> PathBuf {
    cycles_directory(repo_dir).join(cycle_id)
}

pub fn request_path(directory: &Path) -> PathBuf {
    directory.join("request.json")
}

pub fn findings_path(directory: &Path) -> PathBuf {
    directory.join("findings.json")
}

pub fn input_path(directory: &Path) -> PathBuf {
    directory.join("input.json")
}

pub fn activity_path(directory: &Path) -> PathBuf {
    directory.join("activity.json")
}

/// A version-safe segment for a lock file or worker directory.
pub fn worker_version_key(version: Option<&str>) -> String {
    let text = match version {
        Some(value) if !value.is_empty() => value,
        _ => "unknown",
    };
    text.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

pub fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/* ------------------------------------------------------------------------ */
/* Time and JSON                                                             */
/* ------------------------------------------------------------------------ */

pub fn clock_now(clock: &Clock) -> i64 {
    clock()
}

pub fn parse_iso_millis(text: &str) -> Option<i64> {
    super::mcp_optimizer::parse_instant_millis(text)
}

pub fn iso_from_millis(millis: i64) -> String {
    iso(super::mcp_optimizer::from_millis(millis))
}

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

pub fn pretty_json_text(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".to_string());
    text.push('\n');
    text
}

pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/* ------------------------------------------------------------------------ */
/* Published state                                                           */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Stopped,
    Idle,
    Auditing,
    Failed,
}

impl Lifecycle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Idle => "idle",
            Self::Auditing => "auditing",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stopped" => Some(Self::Stopped),
            "idle" => Some(Self::Idle),
            "auditing" => Some(Self::Auditing),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueState {
    Pending,
    Implemented,
}

impl IssueState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Implemented => "implemented",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "implemented" => Some(Self::Implemented),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState {
    Ok,
    Error,
    Stale,
}

impl SyncState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Stale => "stale",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ok" => Some(Self::Ok),
            "error" => Some(Self::Error),
            "stale" => Some(Self::Stale),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerRecord {
    pub pid: u32,
    /// The pid's kernel start tick, the identity that tells this worker from
    /// a later process the kernel gave the same pid.
    pub start_ticks: Option<i64>,
    pub started_at: String,
    pub state_dir: String,
    pub harness_version: Option<String>,
    pub argv: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_per_hour: Option<i64>,
    pub max_pending: Option<i64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_per_hour: DEFAULT_MAX_PER_HOUR,
            max_pending: DEFAULT_MAX_PENDING,
        }
    }
}

impl Limits {
    pub fn to_json(&self) -> Value {
        json!({"maxPerHour": self.max_per_hour, "maxPending": self.max_pending})
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub max_per_hour: Option<i64>,
    pub max_pending: Option<i64>,
    pub interval_minutes: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_per_hour: DEFAULT_MAX_PER_HOUR,
            max_pending: DEFAULT_MAX_PENDING,
            interval_minutes: DEFAULT_INTERVAL_MINUTES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueRow {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub created_at: String,
    pub state: IssueState,
    pub category: Option<String>,
    pub version: Option<String>,
}

impl IssueRow {
    pub fn to_json(&self) -> Value {
        json!({
            "number": self.number,
            "title": self.title,
            "url": self.url,
            "createdAt": self.created_at,
            "state": self.state.as_str(),
            "category": self.category,
            "version": self.version,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncStatus {
    pub state: SyncState,
    pub at: Option<String>,
    pub error: Option<String>,
}

impl SyncStatus {
    pub fn stale() -> Self {
        Self {
            state: SyncState::Stale,
            at: None,
            error: None,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({"state": self.state.as_str(), "at": self.at, "error": self.error})
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i64,
    pub repo: String,
    pub root: String,
    pub lifecycle: Lifecycle,
    pub enabled: bool,
    pub worker: Option<WorkerRecord>,
    pub limits: Limits,
    pub interval_minutes: i64,
    pub last_cycle_started_at: Option<String>,
    pub issues: Vec<IssueRow>,
    pub sync: SyncStatus,
    pub newest_cycle_id: Option<String>,
    pub next_attempt_at: Option<String>,
    pub last_error: Option<String>,
    pub notice: Option<String>,
    pub draining: bool,
    pub updated_at: String,
}

impl State {
    pub fn to_json(&self) -> Value {
        let worker = match &self.worker {
            Some(record) => json!({
                "pid": record.pid,
                "startTicks": record.start_ticks,
                "startedAt": record.started_at,
                "stateDir": record.state_dir,
                "harnessVersion": record.harness_version,
                "argv": record.argv,
            }),
            None => Value::Null,
        };
        json!({
            "version": self.version,
            "repo": self.repo,
            "root": self.root,
            "lifecycle": self.lifecycle.as_str(),
            "enabled": self.enabled,
            "worker": worker,
            "limits": self.limits.to_json(),
            "intervalMinutes": self.interval_minutes,
            "lastCycleStartedAt": self.last_cycle_started_at,
            "issues": self.issues.iter().map(IssueRow::to_json).collect::<Vec<_>>(),
            "sync": self.sync.to_json(),
            "newestCycleId": self.newest_cycle_id,
            "nextAttemptAt": self.next_attempt_at,
            "lastError": self.last_error,
            "notice": self.notice,
            "draining": self.draining,
            "updatedAt": self.updated_at,
        })
    }
}

pub struct EmptyStateOptions {
    pub repo: String,
    pub root: String,
    pub lifecycle: Lifecycle,
    pub limit: Limits,
    pub interval_minutes: i64,
    pub now: String,
}

impl Default for EmptyStateOptions {
    fn default() -> Self {
        Self {
            repo: String::new(),
            root: String::new(),
            lifecycle: Lifecycle::Stopped,
            limit: Limits::default(),
            interval_minutes: DEFAULT_INTERVAL_MINUTES,
            now: now_iso(),
        }
    }
}

pub fn empty_state(options: EmptyStateOptions) -> State {
    State {
        version: STATE_VERSION,
        repo: options.repo,
        root: options.root,
        lifecycle: options.lifecycle,
        enabled: false,
        worker: None,
        limits: options.limit,
        interval_minutes: options.interval_minutes,
        last_cycle_started_at: None,
        issues: Vec::new(),
        sync: SyncStatus::stale(),
        newest_cycle_id: None,
        next_attempt_at: None,
        last_error: None,
        notice: None,
        draining: false,
        updated_at: options.now,
    }
}

fn integer(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64)
}

fn nullable_string(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Null) | Some(Value::String(_)) | None)
}

pub fn is_valid_limit(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Null) => true,
        Some(Value::Number(number)) => number
            .as_i64()
            .is_some_and(|amount| (LIMIT_MIN..=LIMIT_MAX).contains(&amount)),
        _ => false,
    }
}

pub fn is_valid_cadence(value: Option<&Value>) -> bool {
    integer(value)
        .is_some_and(|amount| (CADENCE_MIN_MINUTES..=CADENCE_MAX_MINUTES).contains(&amount))
}

fn parse_limits(value: Option<&Value>) -> Option<Limits> {
    let record = value?.as_object()?;
    if !is_valid_limit(record.get("maxPerHour")) || !is_valid_limit(record.get("maxPending")) {
        return None;
    }
    Some(Limits {
        max_per_hour: record.get("maxPerHour").and_then(Value::as_i64),
        max_pending: record.get("maxPending").and_then(Value::as_i64),
    })
}

fn parse_issue_row(value: &Value) -> Option<IssueRow> {
    let record = value.as_object()?;
    let number = integer(record.get("number"))?;
    if number <= 0 {
        return None;
    }
    Some(IssueRow {
        number,
        title: record.get("title")?.as_str()?.to_string(),
        url: record.get("url")?.as_str()?.to_string(),
        created_at: record.get("createdAt")?.as_str()?.to_string(),
        state: IssueState::parse(record.get("state")?.as_str()?)?,
        category: record
            .get("category")
            .and_then(Value::as_str)
            .map(str::to_string),
        version: record
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn parse_sync(value: Option<&Value>) -> Option<SyncStatus> {
    let record = value?.as_object()?;
    if !nullable_string(record.get("at")) || !nullable_string(record.get("error")) {
        return None;
    }
    Some(SyncStatus {
        state: SyncState::parse(record.get("state")?.as_str()?)?,
        at: record.get("at").and_then(Value::as_str).map(str::to_string),
        error: record
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn parse_worker(value: &Value) -> Option<WorkerRecord> {
    let record = value.as_object()?;
    let pid = integer(record.get("pid"))?;
    if pid <= 0 {
        return None;
    }
    if !nullable_string(record.get("harnessVersion")) {
        return None;
    }
    let argv = record.get("argv")?.as_array()?;
    Some(WorkerRecord {
        pid: pid as u32,
        start_ticks: record.get("startTicks").and_then(Value::as_i64),
        started_at: record.get("startedAt")?.as_str()?.to_string(),
        state_dir: record.get("stateDir")?.as_str()?.to_string(),
        harness_version: record
            .get("harnessVersion")
            .and_then(Value::as_str)
            .map(str::to_string),
        argv: argv
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    })
}

pub fn parse_state(text: &str) -> Option<State> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let record = parsed.as_object()?;
    if integer(record.get("version")) != Some(STATE_VERSION) {
        return None;
    }
    if !nullable_string(record.get("lastCycleStartedAt"))
        || !nullable_string(record.get("newestCycleId"))
        || !nullable_string(record.get("nextAttemptAt"))
        || !nullable_string(record.get("lastError"))
        || !nullable_string(record.get("notice"))
    {
        return None;
    }
    if record.get("draining").is_some() && record.get("draining").and_then(Value::as_bool).is_none()
    {
        return None;
    }
    let worker = match record.get("worker")? {
        Value::Null => None,
        other => Some(parse_worker(other)?),
    };
    let issues = record
        .get("issues")?
        .as_array()?
        .iter()
        .map(parse_issue_row)
        .collect::<Option<Vec<_>>>()?;
    Some(State {
        version: STATE_VERSION,
        repo: record.get("repo")?.as_str()?.to_string(),
        root: record.get("root")?.as_str()?.to_string(),
        lifecycle: Lifecycle::parse(record.get("lifecycle")?.as_str()?)?,
        enabled: record.get("enabled")?.as_bool()?,
        worker,
        limits: parse_limits(record.get("limits"))?,
        interval_minutes: integer(record.get("intervalMinutes"))?,
        last_cycle_started_at: record
            .get("lastCycleStartedAt")
            .and_then(Value::as_str)
            .map(str::to_string),
        issues,
        sync: parse_sync(record.get("sync"))?,
        newest_cycle_id: record
            .get("newestCycleId")
            .and_then(Value::as_str)
            .map(str::to_string),
        next_attempt_at: record
            .get("nextAttemptAt")
            .and_then(Value::as_str)
            .map(str::to_string),
        last_error: record
            .get("lastError")
            .and_then(Value::as_str)
            .map(str::to_string),
        notice: record
            .get("notice")
            .and_then(Value::as_str)
            .map(str::to_string),
        draining: record
            .get("draining")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        updated_at: record.get("updatedAt")?.as_str()?.to_string(),
    })
}

pub fn read_state(path: &Path) -> Option<State> {
    parse_state(&std::fs::read_to_string(path).ok()?)
}

/// Reads and moves an unusable file aside, preserved.
pub fn load_state(path: &Path) -> Option<State> {
    if !path.exists() {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let state = parse_state(&text);
    if state.is_some() {
        return state;
    }
    quarantine(path);
    None
}

pub fn quarantine(path: &Path) -> Option<PathBuf> {
    let stamp = now_iso().replace([':', '.'], "-");
    for attempt in 0..10 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let target = PathBuf::from(format!("{}.invalid-{stamp}{suffix}", path.display()));
        if target.exists() {
            continue;
        }
        if std::fs::rename(path, &target).is_ok() {
            return Some(target);
        }
        return None;
    }
    None
}

pub fn write_state(path: &Path, state: &State) -> std::io::Result<()> {
    write_atomic(path, &pretty_json_text(&state.to_json()))
}

pub fn read_settings(path: &Path) -> Option<Settings> {
    parse_settings(&std::fs::read_to_string(path).ok()?)
}

pub fn parse_settings(text: &str) -> Option<Settings> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let record = parsed.as_object()?;
    let limits = parse_limits(Some(&parsed))?;
    let interval_minutes = match record.get("intervalMinutes") {
        None => DEFAULT_INTERVAL_MINUTES,
        Some(value) if is_valid_cadence(Some(value)) => value.as_i64()?,
        Some(_) => return None,
    };
    Some(Settings {
        max_per_hour: limits.max_per_hour,
        max_pending: limits.max_pending,
        interval_minutes,
    })
}

pub fn write_settings(path: &Path, settings: &Settings) -> std::io::Result<()> {
    write_atomic(
        path,
        &pretty_json_text(&json!({
            "maxPerHour": settings.max_per_hour,
            "maxPending": settings.max_pending,
            "intervalMinutes": settings.interval_minutes,
        })),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub batch: i64,
    pub window_count: i64,
    pub open_count: i64,
    pub hourly_room: i64,
    pub pending_room: i64,
}

pub fn capacity_for(issues: &[IssueRow], limits: &Limits, now_millis: i64) -> Capacity {
    let window_start = now_millis - HOUR_MS;
    let mut window_count = 0_i64;
    let mut open_count = 0_i64;
    for issue in issues {
        if let Some(created) = parse_iso_millis(&issue.created_at) {
            if created > window_start {
                window_count += 1;
            }
        }
        if issue.state == IssueState::Pending {
            open_count += 1;
        }
    }
    let hourly_room = limits
        .max_per_hour
        .map(|limit| (limit - window_count).max(0))
        .unwrap_or(i64::MAX / 4);
    let pending_room = limits
        .max_pending
        .map(|limit| (limit - open_count).max(0))
        .unwrap_or(i64::MAX / 4);
    Capacity {
        batch: hourly_room.min(pending_room).min(CYCLE_ISSUE_LIMIT),
        window_count,
        open_count,
        hourly_room,
        pending_room,
    }
}

/// The `## Chapter` line of an api-standards issue body, for adopted rows.
pub fn category_from_body(body: &str) -> Option<String> {
    let lines: Vec<&str> = body.split('\n').collect();
    let heading = lines
        .iter()
        .position(|line| line.trim().eq_ignore_ascii_case("## chapter"))?;
    for line in lines.iter().skip(heading + 1) {
        let value = line.trim();
        if value.is_empty() {
            continue;
        }
        if value.starts_with('#') {
            return None;
        }
        return (value.chars().count() <= 200).then(|| value.to_string());
    }
    None
}

/* ------------------------------------------------------------------------ */
/* Control channel                                                           */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Stop,
    Drain,
    Limits {
        max_per_hour: Option<i64>,
        max_pending: Option<i64>,
    },
    Cadence {
        interval_minutes: i64,
    },
    Settings {
        interval_minutes: i64,
        max_per_hour: Option<i64>,
        max_pending: Option<i64>,
    },
}

static COMMAND_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn write_command(directory: &Path, command: &Command) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(directory)?;
    let sequence = COMMAND_SEQUENCE.fetch_add(1, Ordering::SeqCst) + 1;
    let millis = crate::forge::now_millis().max(0) as u128;
    let name = format!("{millis:014}-{sequence:06}.json");
    let path = directory.join(name);
    let temporary = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
    write_atomic(
        &temporary,
        &format!(
            "{}\n",
            serde_json::to_string(&command_json(command)).unwrap_or_default()
        ),
    )?;
    std::fs::rename(&temporary, &path)?;
    Ok(path)
}

pub fn command_json(command: &Command) -> Value {
    match command {
        Command::Stop => json!({"type": "stop"}),
        Command::Drain => json!({"type": "drain"}),
        Command::Limits {
            max_per_hour,
            max_pending,
        } => json!({
            "type": "limits",
            "maxPerHour": max_per_hour,
            "maxPending": max_pending,
        }),
        Command::Cadence { interval_minutes } => {
            json!({"type": "cadence", "intervalMinutes": interval_minutes})
        }
        Command::Settings {
            interval_minutes,
            max_per_hour,
            max_pending,
        } => json!({
            "type": "settings",
            "intervalMinutes": interval_minutes,
            "maxPerHour": max_per_hour,
            "maxPending": max_pending,
        }),
    }
}

pub fn parse_command(text: &str) -> Option<Command> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let record = parsed.as_object()?;
    match record.get("type")?.as_str()? {
        "stop" => Some(Command::Stop),
        "drain" => Some(Command::Drain),
        "limits" => {
            if !is_valid_limit(record.get("maxPerHour"))
                || !is_valid_limit(record.get("maxPending"))
            {
                return None;
            }
            Some(Command::Limits {
                max_per_hour: record.get("maxPerHour").and_then(Value::as_i64),
                max_pending: record.get("maxPending").and_then(Value::as_i64),
            })
        }
        "cadence" => {
            if !is_valid_cadence(record.get("intervalMinutes")) {
                return None;
            }
            Some(Command::Cadence {
                interval_minutes: record.get("intervalMinutes")?.as_i64()?,
            })
        }
        "settings" => {
            if !is_valid_cadence(record.get("intervalMinutes"))
                || !is_valid_limit(record.get("maxPerHour"))
                || !is_valid_limit(record.get("maxPending"))
            {
                return None;
            }
            Some(Command::Settings {
                interval_minutes: record.get("intervalMinutes")?.as_i64()?,
                max_per_hour: record.get("maxPerHour").and_then(Value::as_i64),
                max_pending: record.get("maxPending").and_then(Value::as_i64),
            })
        }
        _ => None,
    }
}

pub fn take_commands(directory: &Path) -> Vec<Command> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".json"))
        .collect();
    names.sort();
    let mut commands = Vec::new();
    for name in names {
        let path = directory.join(name);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let _ = std::fs::remove_file(&path);
        if let Some(command) = parse_command(&text) {
            commands.push(command);
        }
    }
    commands
}

/* ------------------------------------------------------------------------ */
/* Activity                                                                  */
/* ------------------------------------------------------------------------ */

pub fn read_activity(directory: &Path) -> Vec<String> {
    read_json(&activity_path(directory))
        .and_then(|value| value.as_array().cloned())
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn write_activity(directory: &Path, lines: &[String]) -> std::io::Result<()> {
    let value = Value::Array(
        lines
            .iter()
            .map(|line| Value::String(line.clone()))
            .collect(),
    );
    write_atomic(
        &activity_path(directory),
        &format!("{}\n", serde_json::to_string(&value)?),
    )
}

pub fn trim_activity(lines: &mut Vec<String>) {
    let bytes: usize = lines.iter().map(|line| line.len()).sum();
    if lines.len() <= ACTIVITY_MAX_ENTRIES && bytes <= ACTIVITY_MAX_BYTES {
        return;
    }
    let marker_bytes = ACTIVITY_TRIMMED_MARKER.len();
    let mut kept: Vec<String> = Vec::new();
    let mut kept_bytes = marker_bytes;
    for line in lines.iter().rev() {
        let entries = kept.len() + 2;
        if !kept.is_empty()
            && (entries > ACTIVITY_MAX_ENTRIES || kept_bytes + line.len() > ACTIVITY_MAX_BYTES)
        {
            break;
        }
        kept_bytes += line.len();
        kept.push(line.clone());
    }
    kept.reverse();
    kept.insert(0, ACTIVITY_TRIMMED_MARKER.to_string());
    *lines = kept;
}

pub fn append_activity_line(lines: &mut Vec<String>, text: &str, append: bool) {
    if append {
        if let Some(last) = lines.last_mut() {
            last.push_str(text);
        } else {
            lines.push(text.to_string());
        }
    } else {
        lines.push(text.to_string());
    }
    trim_activity(lines);
}

/* ------------------------------------------------------------------------ */
/* Rules                                                                     */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestRule {
    pub id: String,
    pub level: String,
    pub chapter: String,
    pub directive: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestSkill {
    pub skill_path: String,
    pub rules_path: String,
    pub skill_text: String,
    pub rules_text: String,
    pub rules: Vec<RestRule>,
    pub chapters: Vec<String>,
}

fn table_cells(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') || !trimmed.ends_with('|') || trimmed.len() < 2 {
        return None;
    }
    Some(
        trimmed[1..trimmed.len() - 1]
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect(),
    )
}

pub fn parse_rules(text: &str, path: &str) -> Result<(Vec<RestRule>, Vec<String>), String> {
    let mut rules = Vec::new();
    let mut chapters = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut chapter: Option<String> = None;
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix("## ") {
            let value = rest.trim();
            // A heading with no name opens no chapter: a row under it is not
            // part of a rule table, so the document is refused as empty.
            chapter = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            };
            if !value.is_empty() {
                chapters.push(value.to_string());
            }
            continue;
        }
        let Some(current) = &chapter else {
            continue;
        };
        let Some(cells) = table_cells(line) else {
            continue;
        };
        if cells.len() != 3 {
            continue;
        }
        let id = cells[0].clone();
        let level = cells[1].clone();
        let directive = cells[2].clone();
        if id.is_empty() || !id.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        if !matches!(level.as_str(), "MUST" | "SHOULD" | "MAY") {
            continue;
        }
        if directive.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        rules.push(RestRule {
            id,
            level,
            chapter: current.clone(),
            directive,
        });
    }
    if rules.is_empty() {
        return Err(format!(
            "{path} has no rule table; the skill must list | <rule id> | <MUST|SHOULD|MAY> | \
             <directive> | rows under its chapter headings"
        ));
    }
    Ok((rules, chapters))
}

pub fn read_rest_skill(repo_dir: &Path, config: &Config) -> Result<RestSkill, String> {
    let root = absolute(repo_dir);
    let skill_path = config.skill_document.replace('\\', "/");
    let rules_path = config.rules_document.replace('\\', "/");
    let read = |relative: &str| -> Result<String, String> {
        std::fs::read_to_string(root.join(relative))
            .map_err(|_| format!("{relative} is not readable"))
    };
    let skill_text = read(&skill_path)?;
    if skill_text.trim().is_empty() {
        return Err(format!("{skill_path} is empty"));
    }
    let rules_text = read(&rules_path)?;
    let (rules, chapters) = parse_rules(&rules_text, &rules_path)?;
    Ok(RestSkill {
        skill_path,
        rules_path,
        skill_text,
        rules_text,
        rules,
        chapters,
    })
}

/* ------------------------------------------------------------------------ */
/* Audit input                                                               */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditFile {
    pub path: String,
    pub lines: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteEntry {
    pub path: String,
    pub methods: Vec<String>,
    pub kind: String,
    pub source: String,
    pub line: usize,
}

impl RouteEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "path": self.path,
            "methods": self.methods,
            "kind": self.kind,
            "source": self.source,
            "line": self.line,
        })
    }
}

/// The HTTP API surface the checkout itself declares: the languages and
/// frameworks its manifests and sources name, the API specification documents
/// it carries, and the repository-relative roots that hold the surface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetectedEnvironment {
    pub languages: Vec<String>,
    pub frameworks: Vec<String>,
    pub specifications: Vec<String>,
    pub source_roots: Vec<String>,
}

impl DetectedEnvironment {
    pub fn to_json(&self) -> Value {
        json!({
            "languages": self.languages,
            "frameworks": self.frameworks,
            "specifications": self.specifications,
            "sourceRoots": self.source_roots,
        })
    }
}

#[derive(Clone, Debug)]
pub struct AuditInput {
    pub sources: Vec<AuditFile>,
    pub routes: Vec<RouteEntry>,
    pub skill: RestSkill,
    pub environment: DetectedEnvironment,
}

fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.strip_suffix('\n').unwrap_or(text).split('\n').count()
    }
}

fn line_at(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// The dispatcher's match over the request path. The path is read once from
/// `uri.path()`, decoded, and matched on the decoded value; the two forms are
/// the same dispatcher.
fn dispatches_request_path(line: &str) -> bool {
    line.contains("match uri.path()") || line.contains("match pathname.as_str()")
}

/// Whether a line begins a function declaration.
fn is_function_declaration(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with('*') {
        return false;
    }
    trimmed.starts_with("fn ") || trimmed.starts_with("async fn ") || trimmed.contains(" fn ")
}

/// The span of the function that reads `uri.path()`. Only that function
/// dispatches the request path; a helper that takes a path parameter declares
/// no route, so its lines are left out.
fn request_path_function(lines: &[&str]) -> Option<(usize, usize)> {
    let read = lines.iter().position(|line| line.contains("uri.path()"))?;
    let start = lines[..=read]
        .iter()
        .rposition(|line| is_function_declaration(line))?;
    Some((start, block_end(lines, start)))
}

/// A source language the checkout carries an HTTP surface in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceKind {
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
    Ruby,
    Java,
    CSharp,
    Kotlin,
    Php,
}

impl SourceKind {
    fn language(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::TypeScript => "TypeScript",
            Self::JavaScript => "JavaScript",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Ruby => "Ruby",
            Self::Java => "Java",
            Self::CSharp => "C#",
            Self::Kotlin => "Kotlin",
            Self::Php => "PHP",
        }
    }
}

fn source_kind(path: &Path) -> Option<SourceKind> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(".d.ts") {
        return None;
    }
    let extension = name.rsplit_once('.')?.1;
    match extension {
        "rs" => Some(SourceKind::Rust),
        "ts" | "tsx" | "mts" | "cts" => Some(SourceKind::TypeScript),
        "js" | "jsx" | "mjs" | "cjs" => Some(SourceKind::JavaScript),
        "py" => Some(SourceKind::Python),
        "go" => Some(SourceKind::Go),
        "rb" => Some(SourceKind::Ruby),
        "java" => Some(SourceKind::Java),
        "cs" => Some(SourceKind::CSharp),
        "kt" => Some(SourceKind::Kotlin),
        "php" => Some(SourceKind::Php),
        _ => None,
    }
}

fn is_manifest_file(name: &str) -> bool {
    matches!(
        name,
        "package.json"
            | "Cargo.toml"
            | "pyproject.toml"
            | "requirements.txt"
            | "setup.py"
            | "go.mod"
            | "Gemfile"
            | "pom.xml"
            | "composer.json"
    )
}

fn is_specification_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "openapi.yaml"
            | "openapi.yml"
            | "openapi.json"
            | "swagger.yaml"
            | "swagger.yml"
            | "swagger.json"
    ) || name.ends_with(".openapi.yaml")
        || name.ends_with(".openapi.yml")
        || name.ends_with(".openapi.json")
}

/// Build, dependency, generated, and fixture trees that never carry the
/// checkout's own served surface. An audit reads the repository it is given,
/// so the walk is rooted there and every skipped name is a conventional
/// non-source tree rather than a harness path.
fn skipped_directory(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".worktree"
            | ".tmp"
            | ".test-tmp"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | "vendor"
            | "published"
            | "fixtures"
            | "tests"
            | "test"
            | "e2e"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".tox"
            | ".mypy_cache"
            | ".pytest_cache"
            | "site-packages"
            | ".next"
            | ".nuxt"
            | ".svelte-kit"
    )
}

#[derive(Default)]
struct RepositoryFiles {
    sources: Vec<PathBuf>,
    manifests: Vec<PathBuf>,
    specifications: Vec<PathBuf>,
}

fn walk_repository(directory: &Path, found: &mut RepositoryFiles) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    children.sort_by(|left, right| left.file_name().cmp(&right.file_name()));
    for child in children {
        let Some(name) = child.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let Ok(metadata) = std::fs::symlink_metadata(&child) else {
            continue;
        };
        if metadata.is_dir() {
            if !skipped_directory(name) {
                walk_repository(&child, found);
            }
            continue;
        }
        // A symlinked file can point anywhere; the audit reads the checkout's
        // own regular files only.
        if !metadata.is_file() {
            continue;
        }
        if is_specification_file(name) {
            found.specifications.push(child.clone());
        } else if is_manifest_file(name) {
            found.manifests.push(child.clone());
        } else if source_kind(&child).is_some() {
            found.sources.push(child.clone());
        }
    }
}

fn scan_repository(root: &Path) -> RepositoryFiles {
    let mut found = RepositoryFiles::default();
    walk_repository(root, &mut found);
    found.sources.sort();
    found.manifests.sort();
    found.specifications.sort();
    found
}

fn repository_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"))
}

const RUST_API_MARKERS: &[&str] = &[
    "axum::",
    "actix_web::",
    "warp::",
    "rocket::",
    "poem::",
    "tide::",
    "hyper::server",
    "tiny_http::",
];

/// A Rust file belongs to the checkout's HTTP surface when it names a server
/// framework's request types or dispatches on the request path.
fn is_api_source(text: &str) -> bool {
    RUST_API_MARKERS.iter().any(|marker| text.contains(marker))
        || text.lines().any(dispatches_request_path)
}

fn rust_frameworks(text: &str) -> Vec<String> {
    let mut frameworks = Vec::new();
    for (marker, framework) in [
        ("axum::", "axum"),
        ("actix_web::", "actix-web"),
        ("warp::", "warp"),
        ("rocket::", "rocket"),
        ("poem::", "poem"),
        ("tide::", "tide"),
        ("hyper::server", "hyper"),
        ("tiny_http::", "tiny-http"),
    ] {
        if text.contains(marker) && !frameworks.iter().any(|entry| entry == framework) {
            frameworks.push(framework.to_string());
        }
    }
    frameworks
}

/// `app.get('/items', …)`, `router.post(…)`, and the other receiver names a
/// code-first JavaScript or TypeScript server uses for its route table.
fn web_route_pattern() -> &'static regex::Regex {
    static ROUTE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?m)^[ \t]*(?:app|router|server|api|fastify|routes?)[ \t]*\.[ \t]*(get|post|put|patch|delete|options|head)[ \t]*\([ \t]*['"]([^'"]+)['"]"#,
        )
        .expect("a web route pattern")
    });
    &ROUTE
}

/// A NestJS or similar decorator handlers surface.
fn web_decorator_pattern() -> &'static regex::Regex {
    static DECORATOR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?m)^[ \t]*@(Get|Post|Put|Patch|Delete|Options|Head)\s*\("#)
            .expect("a web decorator pattern")
    });
    &DECORATOR
}

fn is_web_api_source(text: &str) -> bool {
    web_route_pattern().is_match(text)
        || web_decorator_pattern().is_match(text)
        || text.contains("@nestjs/common")
}

fn python_decorator_pattern() -> &'static regex::Regex {
    static DECORATOR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?m)^[ \t]*@[ \t]*[A-Za-z_][A-Za-z0-9_]*[ \t]*\.[ \t]*(get|post|put|patch|delete|options|head)[ \t]*\([ \t]*['"]([^'"]+)['"]"#,
        )
        .expect("a Python route pattern")
    });
    &DECORATOR
}

fn python_route_pattern() -> &'static regex::Regex {
    static ROUTE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?m)^[ \t]*@[ \t]*[A-Za-z_][A-Za-z0-9_]*[ \t]*\.route[ \t]*\([ \t]*['"]([^'"]+)['"]([^)\n]*)"#,
        )
        .expect("a Flask route pattern")
    });
    &ROUTE
}

fn is_python_api_source(text: &str) -> bool {
    python_decorator_pattern().is_match(text)
        || python_route_pattern().is_match(text)
        || text.contains("FastAPI(")
        || text.contains("APIRouter(")
        || text.contains("Flask(")
        || text.contains("Blueprint(")
}

fn source_frameworks(kind: SourceKind, text: &str) -> Vec<String> {
    let mut frameworks = Vec::new();
    let mut add = |framework: &str| {
        if !frameworks.iter().any(|entry| entry == framework) {
            frameworks.push(framework.to_string());
        }
    };
    match kind {
        SourceKind::Rust => return rust_frameworks(text),
        SourceKind::TypeScript | SourceKind::JavaScript => {
            if text.contains("express") {
                add("express");
            }
            if text.contains("fastify") {
                add("fastify");
            }
            if text.contains("koa") {
                add("koa");
            }
            if text.contains("@nestjs/common") {
                add("nestjs");
            }
            if text.contains("hono") {
                add("hono");
            }
            if text.contains("restify") {
                add("restify");
            }
        }
        SourceKind::Python => {
            if text.contains("fastapi") || text.contains("FastAPI") {
                add("fastapi");
            }
            if text.contains("flask") || text.contains("Flask") {
                add("flask");
            }
            if text.contains("django") || text.contains("Django") {
                add("django");
            }
            if text.contains("starlette") || text.contains("Starlette") {
                add("starlette");
            }
        }
        _ => {}
    }
    frameworks
}

fn package_frameworks(text: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut frameworks = Vec::new();
    for section in ["dependencies", "devDependencies", "peerDependencies"] {
        let Some(entries) = value.get(section).and_then(Value::as_object) else {
            continue;
        };
        for name in entries.keys() {
            let framework = match name.as_str() {
                "express" => Some("express"),
                "fastify" => Some("fastify"),
                "@nestjs/core" => Some("nestjs"),
                "koa" => Some("koa"),
                "@hapi/hapi" => Some("hapi"),
                "hono" => Some("hono"),
                "restify" => Some("restify"),
                "polka" => Some("polka"),
                _ => None,
            };
            if let Some(framework) = framework {
                if !frameworks.iter().any(|entry| entry == framework) {
                    frameworks.push(framework.to_string());
                }
            }
        }
    }
    frameworks
}

fn manifest_frameworks(path: &Path, text: &str) -> Vec<String> {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return Vec::new();
    };
    let lower = text.to_ascii_lowercase();
    let found = match name {
        "package.json" => return package_frameworks(text),
        "Cargo.toml" => [
            ("axum", "axum"),
            ("actix-web", "actix-web"),
            ("warp", "warp"),
            ("rocket", "rocket"),
            ("poem-openapi", "poem"),
            ("tide", "tide"),
        ]
        .iter()
        .filter(|(token, _)| lower.contains(token))
        .map(|(_, framework)| (*framework).to_string())
        .collect(),
        "pyproject.toml" | "requirements.txt" | "setup.py" => [
            ("fastapi", "fastapi"),
            ("flask", "flask"),
            ("django", "django"),
            ("starlette", "starlette"),
            ("aiohttp", "aiohttp"),
            ("sanic", "sanic"),
            ("falcon", "falcon"),
            ("bottle", "bottle"),
            ("tornado", "tornado"),
        ]
        .iter()
        .filter(|(token, _)| lower.contains(token))
        .map(|(_, framework)| (*framework).to_string())
        .collect(),
        "go.mod" => [
            ("gin-gonic", "gin"),
            ("labstack/echo", "echo"),
            ("go-chi/chi", "chi"),
            ("gofiber/fiber", "fiber"),
        ]
        .iter()
        .filter(|(token, _)| lower.contains(token))
        .map(|(_, framework)| (*framework).to_string())
        .collect(),
        _ => Vec::new(),
    };
    found
}

fn manifest_language(path: &Path) -> Option<&'static str> {
    match path.file_name().and_then(|value| value.to_str())? {
        "Cargo.toml" => Some("Rust"),
        "pyproject.toml" | "requirements.txt" | "setup.py" => Some("Python"),
        "go.mod" => Some("Go"),
        "Gemfile" => Some("Ruby"),
        "pom.xml" => Some("Java"),
        "composer.json" => Some("PHP"),
        _ => None,
    }
}

fn normalize_route_path(path: &str) -> String {
    let segments: Vec<String> = path
        .split('/')
        .map(|segment| match segment.strip_prefix(':') {
            Some(name) => format!("{{{name}}}"),
            None => segment.to_string(),
        })
        .collect();
    let joined = segments.join("/");
    if joined.is_empty() {
        "/".to_string()
    } else if !joined.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

fn push_route(routes: &mut Vec<RouteEntry>, source: &str, line: usize, method: &str, path: &str) {
    let method = method.to_ascii_uppercase();
    let path = normalize_route_path(path);
    if let Some(existing) = routes
        .iter_mut()
        .find(|entry| entry.source == source && entry.path == path)
    {
        if !existing.methods.contains(&method) {
            existing.methods.push(method);
        }
        return;
    }
    routes.push(RouteEntry {
        path,
        methods: vec![method],
        kind: "endpoint".to_string(),
        source: source.to_string(),
        line,
    });
}

fn web_route_calls(source: &AuditFile) -> Vec<RouteEntry> {
    let mut routes = Vec::new();
    for capture in web_route_pattern().captures_iter(&source.text) {
        let (Some(method), Some(path), Some(whole)) =
            (capture.get(1), capture.get(2), capture.get(0))
        else {
            continue;
        };
        push_route(
            &mut routes,
            &source.path,
            line_at(&source.text, whole.start()),
            method.as_str(),
            path.as_str(),
        );
    }
    routes
}

fn python_route_calls(source: &AuditFile) -> Vec<RouteEntry> {
    let mut routes = Vec::new();
    for capture in python_decorator_pattern().captures_iter(&source.text) {
        let (Some(method), Some(path), Some(whole)) =
            (capture.get(1), capture.get(2), capture.get(0))
        else {
            continue;
        };
        push_route(
            &mut routes,
            &source.path,
            line_at(&source.text, whole.start()),
            method.as_str(),
            path.as_str(),
        );
    }
    static METHOD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(GET|POST|PUT|PATCH|DELETE|OPTIONS|HEAD)\b")
            .expect("a declared method pattern")
    });
    for capture in python_route_pattern().captures_iter(&source.text) {
        let (Some(path), Some(whole)) = (capture.get(1), capture.get(0)) else {
            continue;
        };
        let tail = capture.get(2).map(|value| value.as_str()).unwrap_or("");
        let mut methods: Vec<String> = METHOD
            .captures_iter(tail)
            .filter_map(|method| method.get(1).map(|value| value.as_str().to_string()))
            .collect();
        if methods.is_empty() {
            methods.push("GET".to_string());
        }
        for method in methods {
            push_route(
                &mut routes,
                &source.path,
                line_at(&source.text, whole.start()),
                &method,
                path.as_str(),
            );
        }
    }
    routes
}

fn declared_http_routes(sources: &[AuditFile]) -> Vec<RouteEntry> {
    let mut routes = Vec::new();
    for source in sources {
        let Some(kind) = source_kind(Path::new(&source.path)) else {
            continue;
        };
        match kind {
            SourceKind::TypeScript | SourceKind::JavaScript => {
                routes.extend(web_route_calls(source));
            }
            SourceKind::Python => routes.extend(python_route_calls(source)),
            _ => {}
        }
    }
    routes
}

const HTTP_METHODS: &[&str] = &[
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn specification_routes(source: &str, text: &str) -> Vec<RouteEntry> {
    if text.trim_start().starts_with('{') {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            return json_specification_routes(source, text, &value);
        }
    }
    yaml_specification_routes(source, text)
}

fn json_specification_routes(source: &str, text: &str, value: &Value) -> Vec<RouteEntry> {
    let Some(paths) = value.get("paths").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut routes = Vec::new();
    for (path, item) in paths {
        let Some(item) = item.as_object() else {
            continue;
        };
        let mut methods: Vec<String> = item
            .keys()
            .filter(|key| HTTP_METHODS.contains(&key.to_ascii_lowercase().as_str()))
            .map(|key| key.to_ascii_uppercase())
            .collect();
        if methods.is_empty() {
            continue;
        }
        methods.sort();
        methods.dedup();
        let needle = format!("\"{path}\"");
        let line = text
            .lines()
            .position(|line| line.contains(&needle))
            .map(|index| index + 1)
            .unwrap_or(1);
        routes.push(RouteEntry {
            path: normalize_route_path(path),
            methods,
            kind: "endpoint".to_string(),
            source: source.to_string(),
            line,
        });
    }
    routes.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.line.cmp(&right.line))
    });
    routes
}

/// Read one OpenAPI document's `paths` table without a YAML parser: a path key
/// sits at the first indentation under `paths:`, and each HTTP method key below
/// it names a method.
fn yaml_specification_routes(source: &str, text: &str) -> Vec<RouteEntry> {
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(start) = lines
        .iter()
        .position(|line| indentation(line) == 0 && line.trim_end() == "paths:")
    else {
        return Vec::new();
    };
    let mut base: Option<usize> = None;
    let mut current: Option<(String, usize, Vec<String>)> = None;
    let mut routes = Vec::new();
    let flush = |current: &mut Option<(String, usize, Vec<String>)>,
                 routes: &mut Vec<RouteEntry>| {
        if let Some((path, line, methods)) = current.take() {
            if methods.is_empty() {
                return;
            }
            routes.push(RouteEntry {
                path: normalize_route_path(&path),
                methods,
                kind: "endpoint".to_string(),
                source: source.to_string(),
                line,
            });
        }
    };
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = indentation(line);
        if indent == 0 {
            break;
        }
        let base_indent = *base.get_or_insert(indent);
        if indent == base_indent && trimmed.starts_with('/') {
            flush(&mut current, &mut routes);
            let key = trimmed.strip_suffix(':').unwrap_or(trimmed).trim();
            let key = key.trim_matches('"').trim_matches('\'');
            current = Some((key.to_string(), index + 1, Vec::new()));
            continue;
        }
        if indent > base_indent {
            if let Some((_, _, methods)) = current.as_mut() {
                let key = trimmed
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if HTTP_METHODS.contains(&key.as_str()) {
                    let method = key.to_ascii_uppercase();
                    if !methods.contains(&method) {
                        methods.push(method);
                    }
                }
            }
        }
    }
    flush(&mut current, &mut routes);
    routes.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.line.cmp(&right.line))
    });
    routes
}

fn source_roots(sources: &[AuditFile]) -> Vec<String> {
    let mut directories: Vec<String> = sources
        .iter()
        .map(|file| match file.path.rsplit_once('/') {
            Some((directory, _)) if !directory.is_empty() => directory.to_string(),
            _ => ".".to_string(),
        })
        .collect();
    directories.sort();
    directories.dedup();
    let mut roots: Vec<String> = Vec::new();
    for directory in directories {
        let covered = roots.iter().any(|root| {
            root == "." || directory == *root || directory.starts_with(&format!("{root}/"))
        });
        if !covered {
            roots.push(directory);
        }
    }
    roots
}

struct DetectedSurface {
    environment: DetectedEnvironment,
    sources: Vec<AuditFile>,
    routes: Vec<RouteEntry>,
}

/// Detect the checkout's HTTP API surface from the repository it is given.
/// Nothing here reads the harness, its manifest, or a fixed repository role:
/// the walk is rooted at `repo_dir` and every fact comes from that tree.
fn detect_surface(repo_dir: &Path) -> DetectedSurface {
    let root = absolute(repo_dir);
    let files = scan_repository(&root);
    let mut environment = DetectedEnvironment::default();
    for path in &files.manifests {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        environment
            .frameworks
            .extend(manifest_frameworks(path, &text));
        if let Some(language) = manifest_language(path) {
            environment.languages.push(language.to_string());
        }
    }
    let mut sources = Vec::new();
    for path in &files.sources {
        let Some(kind) = source_kind(path) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let selected = match kind {
            SourceKind::Rust => is_api_source(&text),
            SourceKind::TypeScript | SourceKind::JavaScript => is_web_api_source(&text),
            SourceKind::Python => is_python_api_source(&text),
            _ => false,
        };
        if !selected {
            continue;
        }
        environment.languages.push(kind.language().to_string());
        environment
            .frameworks
            .extend(source_frameworks(kind, &text));
        sources.push(AuditFile {
            path: repository_path(&root, path),
            lines: line_count(&text),
            text,
        });
    }
    sources.sort_by(|left, right| left.path.cmp(&right.path));
    let mut document_routes = Vec::new();
    for path in &files.specifications {
        let relative = repository_path(&root, path);
        environment.specifications.push(relative.clone());
        if let Ok(text) = std::fs::read_to_string(path) {
            document_routes.extend(specification_routes(&relative, &text));
        }
    }
    environment.source_roots = source_roots(&sources);
    environment.languages.sort();
    environment.languages.dedup();
    environment.frameworks.sort();
    environment.frameworks.dedup();
    environment.specifications.sort();
    environment.specifications.dedup();
    let mut routes = route_inventory(&sources);
    routes.extend(declared_http_routes(&sources));
    routes.extend(document_routes);
    DetectedSurface {
        environment,
        sources,
        routes: merged_routes(routes),
    }
}

/// The environment the checkout declares, without building the cycle's input.
pub fn detect_environment(repo_dir: &Path) -> DetectedEnvironment {
    detect_surface(repo_dir).environment
}

/// One function definition inside an audited source.
#[derive(Clone, Copy, Debug)]
struct HandlerSpan {
    source: usize,
    start: usize,
    end: usize,
}

fn function_name(line: &str) -> Option<&str> {
    static FUNCTION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^\s*(?:pub )?(?:async )?fn ([a-z][a-z0-9_]*)\s*\(")
            .expect("a function pattern")
    });
    FUNCTION
        .captures(line)
        .and_then(|capture| capture.get(1))
        .map(|value| value.as_str())
}

fn handler_index(sources: &[AuditFile]) -> HashMap<String, HandlerSpan> {
    let mut handlers = HashMap::new();
    for (source, file) in sources.iter().enumerate() {
        let lines: Vec<&str> = file.text.split('\n').collect();
        let module = Path::new(&file.path)
            .file_stem()
            .and_then(|value| value.to_str());
        let starts: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| function_name(line).is_some())
            .map(|(index, _)| index)
            .collect();
        for (position, start) in starts.iter().enumerate() {
            let Some(name) = function_name(lines[*start]) else {
                continue;
            };
            let end = starts.get(position + 1).copied().unwrap_or(lines.len());
            let span = HandlerSpan {
                source,
                start: *start,
                end,
            };
            // A branch that calls `crate::runs::handle(..)` names the module and
            // the handler, so a bare `handle` keeps the first file's body only.
            if let Some(module) = module {
                handlers.entry(format!("{module}::{name}")).or_insert(span);
            }
            handlers.entry(name.to_string()).or_insert(span);
        }
    }
    handlers
}

/// The methods a route answers, from its `Method::` comparisons and its
/// `Allow` headers.
fn methods_in(branch: &str) -> Vec<String> {
    static REQUEST_METHOD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"Method::([A-Z]+)").expect("a request-method pattern")
    });
    static ALLOW_METHOD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"\("Allow", "([A-Z]+)"\)"#).expect("an allow-header pattern")
    });
    let mut methods: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for capture in REQUEST_METHOD
        .captures_iter(branch)
        .chain(ALLOW_METHOD.captures_iter(branch))
    {
        if let Some(method) = capture.get(1) {
            let method = method.as_str().to_string();
            if seen.insert(method.clone()) {
                methods.push(method);
            }
        }
    }
    methods
}

/// The braces one line opens and closes, ignoring string literals and a
/// trailing line comment.
fn brace_delta(line: &str) -> (i32, i32) {
    let mut opens = 0i32;
    let mut closes = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        match character {
            '"' => in_string = true,
            '/' if characters.peek() == Some(&'/') => break,
            '{' => opens += 1,
            '}' => closes += 1,
            _ => {}
        }
    }
    (opens, closes)
}

/// One dispatcher block: the last line it covers and its arms.
fn dispatch_block(lines: &[&str], start: usize) -> Option<(usize, Vec<(usize, String)>)> {
    static ARM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^\s*"([^"]+)"\s*=>"#).expect("an arm pattern")
    });
    let mut depth = 0i32;
    let mut opened = false;
    let mut arms = Vec::new();
    for (index, line) in lines.iter().enumerate().skip(start) {
        if opened && depth == 1 && !line.trim_start().starts_with("//") {
            if let Some(capture) = ARM.captures(line) {
                if let Some(path) = capture.get(1) {
                    arms.push((index, path.as_str().to_string()));
                }
            }
        }
        let (opens, closes) = brace_delta(line);
        depth += opens - closes;
        if opens > 0 {
            opened = true;
        }
        if opened && depth <= 0 {
            return Some((index, arms));
        }
    }
    None
}

/// Each dispatcher arm: its line, its path, and the line its branch ends on.
fn dispatcher_arms(lines: &[&str]) -> Vec<(usize, String, usize)> {
    let mut routes = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        if !dispatches_request_path(line) {
            continue;
        }
        let Some((end, arms)) = dispatch_block(lines, start) else {
            continue;
        };
        for (position, (index, path)) in arms.iter().enumerate() {
            let stop = arms.get(position + 1).map(|(next, _)| *next).unwrap_or(end);
            routes.push((*index, path.clone(), stop));
        }
    }
    routes
}

/// The last line of the block one `if`/`if let` statement opens at `start`.
/// A guard without a block covers only its own line.
fn block_end(lines: &[&str], start: usize) -> usize {
    let mut depth = 0i32;
    let mut opened = false;
    for (index, line) in lines.iter().enumerate().skip(start) {
        let (opens, closes) = brace_delta(line);
        depth += opens - closes;
        if opens > 0 {
            opened = true;
        }
        if opened && depth <= 0 {
            return index;
        }
        if !opened && line.trim_end().ends_with(';') {
            return index;
        }
    }
    start
}

/// The first captured group of `pattern` in `line`.
fn captured(pattern: &regex::Regex, line: &str) -> Option<String> {
    pattern
        .captures(line)
        .and_then(|capture| capture.get(1))
        .map(|value| value.as_str().to_string())
}

/// Each `uri.path()` guard route — `==`, `starts_with`, and `strip_prefix` —
/// with its line, its path, and the line its own block ends on.
fn guard_routes(lines: &[&str]) -> Vec<(usize, String, usize)> {
    static STRIP_PREFIX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?:uri\.path\(\)|(?:^|[^.\w])pathname)\.strip_prefix\("([^"]+)"\)"#)
            .expect("a prefix-route pattern")
    });
    static EQUALS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?:uri\.path\(\)|(?:^|[^.\w])pathname)\s*==\s*"([^"]+)""#)
            .expect("an equality-route pattern")
    });
    static STARTS_WITH: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?:uri\.path\(\)|(?:^|[^.\w])pathname)\.starts_with\("([^"]+)"\)"#)
            .expect("a subtree-route pattern")
    });
    let mut routes = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let mut paths: Vec<String> = Vec::new();
        if let Some(prefix) = captured(&STRIP_PREFIX, line) {
            paths.push(format!("{prefix}{{name}}"));
        }
        if let Some(path) = captured(&EQUALS, line) {
            paths.push(path);
        }
        if let Some(path) = captured(&STARTS_WITH, line) {
            paths.push(path.trim_end_matches('/').to_string());
        }
        if paths.is_empty() {
            continue;
        }
        let end = block_end(lines, index);
        for path in paths {
            routes.push((index, path, end));
        }
    }
    routes
}

/// Each `route!("<command>", <METHOD>, "<path>", ...)` the REST table declares:
/// its line, its path, and its method.
fn declared_operations(text: &str) -> Vec<(usize, String, String)> {
    static DECLARED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"route!\s*\(\s*"[^"]+"\s*,\s*([A-Z]+)\s*,\s*"([^"]+)"\s*,"#)
            .expect("a declared-operation pattern")
    });
    let mut operations = Vec::new();
    for capture in DECLARED.captures_iter(text) {
        let (Some(method), Some(path)) = (capture.get(1), capture.get(2)) else {
            continue;
        };
        let offset = capture.get(0).map(|whole| whole.start()).unwrap_or(0);
        let line = text[..offset].matches('\n').count();
        operations.push((line, path.as_str().to_string(), method.as_str().to_string()));
    }
    operations
}

/// The handler one route branch forwards to.
fn forwarded_handler(span: &str) -> Option<String> {
    static APP_CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\.app\s*\.\s*([a-z][a-z0-9_]*)\s*\(").expect("an app-call pattern")
    });
    static REPLY_CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"reply\(\s*([a-z][a-z0-9_]*)\s*\(").expect("a reply-call pattern")
    });
    static MODULE_CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|[^A-Za-z0-9_])([a-z][a-z0-9_]*)::([a-z][a-z0-9_]*)\s*\(")
            .expect("a module-call pattern")
    });
    if let Some(name) = APP_CALL
        .captures(span)
        .or_else(|| REPLY_CALL.captures(span))
        .and_then(|capture| capture.get(1))
    {
        return Some(name.as_str().to_string());
    }
    MODULE_CALL.captures(span).and_then(|capture| {
        let module = capture.get(1)?.as_str();
        let name = capture.get(2)?.as_str();
        Some(format!("{module}::{name}"))
    })
}

/// True when a branch upgrades the connection: it calls an upgrade helper or
/// builds a `WebSocketUpgrade`.
fn upgrades(branch: &str) -> bool {
    branch.contains("upgrade(") || branch.contains("WebSocketUpgrade")
}

/// The route's own branch names its methods and whether it upgrades; an arm
/// that forwards to a handler takes both from that handler's body.
fn route_reading(
    span: &str,
    sources: &[AuditFile],
    handlers: &HashMap<String, HandlerSpan>,
) -> (Vec<String>, bool) {
    let mut upgrade = upgrades(span);
    let methods = methods_in(span);
    let Some(name) = forwarded_handler(span) else {
        return (methods, upgrade);
    };
    let Some(handler) = handlers.get(&name) else {
        return (methods, upgrade);
    };
    let lines: Vec<&str> = sources[handler.source].text.split('\n').collect();
    let body = lines[handler.start..handler.end.min(lines.len())].join("\n");
    upgrade |= upgrades(&body);
    let methods = if methods.is_empty() {
        methods_in(&body)
    } else {
        methods
    };
    (methods, upgrade)
}

/// Merge entries that name the same path: one entry per path carries the union
/// of the methods, the strongest kind, and the source that first named a
/// method.
fn merged_routes(mut routes: Vec<RouteEntry>) -> Vec<RouteEntry> {
    routes.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| left.line.cmp(&right.line))
    });
    let mut merged: Vec<RouteEntry> = Vec::new();
    for route in routes {
        let Some(existing) = merged.last_mut().filter(|entry| entry.path == route.path) else {
            merged.push(route);
            continue;
        };
        let named_methods = !existing.methods.is_empty();
        let adds_methods = !route.methods.is_empty();
        for method in route.methods {
            if !existing.methods.contains(&method) {
                existing.methods.push(method);
            }
        }
        if route.kind == "upgrade" {
            existing.kind = route.kind;
        }
        if !named_methods && adds_methods {
            existing.source = route.source;
            existing.line = route.line;
        }
    }
    merged
}

/// Every route form the server declares: a `route!` operation, an arm of the
/// dispatcher's match over the decoded path, or a guard on that path. One
/// entry per path names the methods it answers, whether it upgrades, and where
/// it is declared.
pub fn route_inventory(sources: &[AuditFile]) -> Vec<RouteEntry> {
    let handlers = handler_index(sources);
    let mut routes = Vec::new();
    let mut serves_files = false;
    for source in sources {
        if source.text.contains("static_file(") {
            serves_files = true;
        }
        let lines: Vec<&str> = source.text.split('\n').collect();
        let (dispatch, offset) = match request_path_function(&lines) {
            Some((first, last)) => (
                &lines[first..=last.min(lines.len().saturating_sub(1))],
                first,
            ),
            None => (&lines[..], 0),
        };
        let mut found = dispatcher_arms(dispatch);
        found.extend(guard_routes(dispatch));
        found.sort_by_key(|(start, _, _)| *start);
        for (start, path, end) in found {
            let span = dispatch[start..=end.min(dispatch.len().saturating_sub(1))].join("\n");
            let (methods, upgrade) = route_reading(&span, sources, &handlers);
            routes.push(RouteEntry {
                path,
                methods,
                kind: if upgrade { "upgrade" } else { "endpoint" }.to_string(),
                source: source.path.clone(),
                line: offset + start + 1,
            });
        }
        for (line, path, method) in declared_operations(&source.text) {
            routes.push(RouteEntry {
                path,
                methods: vec![method],
                kind: "endpoint".to_string(),
                source: source.path.clone(),
                line: line + 1,
            });
        }
    }
    if serves_files {
        let methods = handlers
            .get("static_file")
            .map(|handler| {
                let lines: Vec<&str> = sources[handler.source].text.split('\n').collect();
                methods_in(&lines[handler.start..handler.end.min(lines.len())].join("\n"))
            })
            .filter(|methods| !methods.is_empty())
            .unwrap_or_else(|| vec!["GET".to_string(), "HEAD".to_string()]);
        routes.push(RouteEntry {
            path: "*".to_string(),
            methods,
            kind: "static-fallback".to_string(),
            source: sources
                .first()
                .map(|file| file.path.clone())
                .unwrap_or_default(),
            line: 1,
        });
    }
    merged_routes(routes)
}

pub fn read_audit_input(repo_dir: &Path, config: &Config) -> Result<AuditInput, String> {
    let root = absolute(repo_dir);
    let surface = detect_surface(&root);
    let skill = read_rest_skill(&root, config)?;
    Ok(AuditInput {
        routes: surface.routes,
        sources: surface.sources,
        skill,
        environment: surface.environment,
    })
}

/* ------------------------------------------------------------------------ */
/* One cycle's request and answer                                            */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleRequest {
    pub version: i64,
    pub cycle_id: String,
    pub repository: String,
    pub repo_dir: String,
    pub environment: DetectedEnvironment,
    pub skill_document: String,
    pub rules_document: String,
    pub chapters: Vec<String>,
    pub rules: Vec<RestRule>,
    pub routes: Vec<RouteEntry>,
    pub sources: Vec<(String, usize)>,
    pub known_titles: Vec<String>,
    pub issue_room: i64,
    pub created_at: String,
}

impl CycleRequest {
    pub fn to_json(&self) -> Value {
        json!({
            "version": self.version,
            "cycleId": self.cycle_id,
            "repository": self.repository,
            "repoDir": self.repo_dir,
            "environment": self.environment.to_json(),
            "skillDocument": self.skill_document,
            "rulesDocument": self.rules_document,
            "chapters": self.chapters,
            "rules": self.rules.iter().map(|rule| json!({
                "id": rule.id,
                "level": rule.level,
                "chapter": rule.chapter,
            })).collect::<Vec<_>>(),
            "routes": self.routes.iter().map(RouteEntry::to_json).collect::<Vec<_>>(),
            "sources": self.sources.iter().map(|(path, lines)| json!({
                "path": path,
                "lines": lines,
            })).collect::<Vec<_>>(),
            "knownTitles": self.known_titles,
            "issueRoom": self.issue_room,
            "createdAt": self.created_at,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingEndpoint {
    pub method: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingEvidence {
    pub path: String,
    pub lines: String,
    pub quote: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub title: String,
    pub rule_id: String,
    pub level: String,
    pub chapter: String,
    pub directive: String,
    pub endpoints: Vec<FindingEndpoint>,
    pub evidence: Vec<FindingEvidence>,
    pub proposed_change: String,
    pub acceptance_criteria: Vec<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub issue_number: Option<i64>,
    pub issue_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingsAnswer {
    pub findings: Vec<Finding>,
    pub no_http_surface: bool,
    /// Titles of entries whose `decision` named neither `filed` nor `skipped`,
    /// including an entry that carries no string `decision` at all. The cycle
    /// records each one as dropped, so a malformed entry stays visible without
    /// discarding the rest of the answer.
    pub undecided: Vec<String>,
}

fn stamp(millis: i64) -> String {
    iso_from_millis(millis)
        .replace(['-', ':', '.'], "")
        .replace('T', "-")
        .replace('Z', "")
}

static CYCLE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn create_cycle_directory(
    repo_dir: &Path,
    now_millis: i64,
) -> Result<(String, PathBuf), String> {
    let base = format!("{}-{:06}", stamp(now_millis), std::process::id());
    for _attempt in 0..100 {
        let sequence = CYCLE_SEQUENCE.fetch_add(1, Ordering::SeqCst) + 1;
        let cycle_id = format!("{base}-{sequence:04}");
        let directory = cycle_directory(repo_dir, &cycle_id);
        if directory.exists() {
            continue;
        }
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("could not create {}: {error}", directory.display()))?;
        return Ok((cycle_id, directory));
    }
    Err("could not allocate a unique api-standards cycle directory".to_string())
}

pub struct WriteCycleOptions<'a> {
    pub cycle_id: &'a str,
    pub repository: &'a str,
    pub repo_dir: &'a Path,
    pub input: &'a AuditInput,
    pub known_titles: Vec<String>,
    pub issue_room: i64,
    pub now_millis: i64,
}

pub fn write_cycle(
    directory: &Path,
    options: WriteCycleOptions<'_>,
) -> std::io::Result<CycleRequest> {
    let mut known = options.known_titles;
    known.sort();
    let request = CycleRequest {
        version: CYCLE_VERSION,
        cycle_id: options.cycle_id.to_string(),
        repository: options.repository.to_string(),
        repo_dir: options.repo_dir.to_string_lossy().into_owned(),
        environment: options.input.environment.clone(),
        skill_document: options.input.skill.skill_path.clone(),
        rules_document: options.input.skill.rules_path.clone(),
        chapters: options.input.skill.chapters.clone(),
        rules: options.input.skill.rules.clone(),
        routes: options.input.routes.clone(),
        sources: options
            .input
            .sources
            .iter()
            .map(|file| (file.path.clone(), file.lines))
            .collect(),
        known_titles: known,
        issue_room: options.issue_room,
        created_at: iso_from_millis(options.now_millis),
    };
    let input = json!({
        "environment": options.input.environment.to_json(),
        "sources": options.input.sources.iter().map(|file| json!({
            "path": file.path,
            "lines": file.lines,
            "text": file.text,
        })).collect::<Vec<_>>(),
        "routes": options.input.routes.iter().map(RouteEntry::to_json).collect::<Vec<_>>(),
        "documents": [
            {"path": options.input.skill.skill_path, "text": options.input.skill.skill_text},
            {"path": options.input.skill.rules_path, "text": options.input.skill.rules_text},
        ],
    });
    write_atomic(&input_path(directory), &pretty_json_text(&input))?;
    write_atomic(
        &request_path(directory),
        &pretty_json_text(&request.to_json()),
    )?;
    Ok(request)
}

pub fn prompt_for(directory: &Path) -> String {
    format!("/background-agent-api-standards {}", directory.display())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    MayLevel,
    Duplicate,
    NoRoom,
    OutsideHttp,
    MissingCitation,
    MissingEvidence,
    ToolError,
    NoHttpSurface,
}

impl SkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MayLevel => "may-level",
            Self::Duplicate => "duplicate",
            Self::NoRoom => "no-room",
            Self::OutsideHttp => "outside-http",
            Self::MissingCitation => "missing-citation",
            Self::MissingEvidence => "missing-evidence",
            Self::ToolError => "tool-error",
            Self::NoHttpSurface => "no-http-surface",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindingProblem {
    Ok(RestRule),
    Problem { reason: SkipReason, detail: String },
}

pub struct FindingContext<'a> {
    pub rules: &'a [RestRule],
    pub sources: &'a HashMap<String, String>,
    pub repo_dir: &'a Path,
}

fn line_span(value: &str) -> Option<(usize, usize)> {
    let trimmed = value.trim();
    let (start_text, end_text) = match trimmed.split_once('-') {
        Some((start, end)) => (start, Some(end)),
        None => (trimmed, None),
    };
    if start_text.is_empty()
        || !start_text
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        return None;
    }
    let start: usize = start_text.parse().ok()?;
    let end = match end_text {
        None => start,
        Some(text) => {
            if text.is_empty() || !text.chars().all(|character| character.is_ascii_digit()) {
                return None;
            }
            text.parse().ok()?
        }
    };
    (start >= 1 && end >= start).then_some((start, end))
}

fn evidence_json(entry: &FindingEvidence) -> Value {
    json!({"path": entry.path, "lines": entry.lines, "quote": entry.quote})
}

/// Resolves one cited path to the regular text file inside the checkout that
/// backs it. Any repository-relative path is admissible, not only the files the
/// detector pre-listed; a path outside, an escaping symlink, a directory, and a
/// non-file are refused.
fn evidence_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    if path.is_empty() {
        return Err("an evidence entry names no path".to_string());
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return Err(format!("{path} is not a repository-relative path"));
    }
    let mut relative = PathBuf::new();
    for component in candidate.components() {
        match component {
            std::path::Component::Normal(part) => relative.push(part),
            std::path::Component::CurDir => {}
            _ => return Err(format!("{path} is not a repository-relative path")),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(format!("{path} is not a repository-relative path"));
    }
    let root = absolute(root);
    let joined = root.join(&relative);
    let Ok(metadata) = std::fs::symlink_metadata(&joined) else {
        return Err(format!("{path} is not a readable file"));
    };
    if metadata.is_dir() {
        return Err(format!("{path} is a directory, not a file"));
    }
    let Ok(resolved) = std::fs::canonicalize(&joined) else {
        return Err(format!("{path} is not a readable file"));
    };
    let Ok(resolved_root) = std::fs::canonicalize(&root) else {
        return Err(format!("{path} is not inside the checkout"));
    };
    if !resolved.starts_with(&resolved_root) {
        return Err(format!("{path} is a symlink escaping the checkout"));
    }
    let Ok(target) = std::fs::metadata(&resolved) else {
        return Err(format!("{path} is not a readable file"));
    };
    if !target.is_file() {
        return Err(format!("{path} is not a regular file"));
    }
    Ok(resolved)
}

/// Reads one resolved evidence file as text. A file that is not UTF-8 or that
/// carries a NUL byte is binary and is refused.
fn evidence_text(resolved: &Path, path: &str) -> Result<String, String> {
    let Ok(bytes) = std::fs::read(resolved) else {
        return Err(format!("{path} is not a readable file"));
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Err(format!("{path} is a binary file"));
    };
    if text.contains('\0') {
        return Err(format!("{path} is a binary file"));
    }
    Ok(text)
}

impl Finding {
    pub fn to_json(&self) -> Value {
        let mut record = Map::new();
        record.insert("title".into(), Value::String(self.title.clone()));
        record.insert("ruleId".into(), Value::String(self.rule_id.clone()));
        record.insert("level".into(), Value::String(self.level.clone()));
        record.insert("chapter".into(), Value::String(self.chapter.clone()));
        record.insert("directive".into(), Value::String(self.directive.clone()));
        record.insert(
            "endpoints".into(),
            Value::Array(
                self.endpoints
                    .iter()
                    .map(|endpoint| json!({"method": endpoint.method, "path": endpoint.path}))
                    .collect(),
            ),
        );
        record.insert(
            "evidence".into(),
            Value::Array(self.evidence.iter().map(evidence_json).collect()),
        );
        record.insert(
            "proposedChange".into(),
            Value::String(self.proposed_change.clone()),
        );
        record.insert(
            "acceptanceCriteria".into(),
            Value::Array(
                self.acceptance_criteria
                    .iter()
                    .map(|criterion| Value::String(criterion.clone()))
                    .collect(),
            ),
        );
        record.insert("decision".into(), Value::String(self.decision.clone()));
        if let Some(reason) = &self.reason {
            record.insert("reason".into(), Value::String(reason.clone()));
        }
        if let Some(number) = self.issue_number {
            record.insert("issueNumber".into(), Value::from(number));
        }
        if let Some(url) = &self.issue_url {
            record.insert("issueUrl".into(), Value::String(url.clone()));
        }
        Value::Object(record)
    }
}

/// Proves one candidate finding before its decision is recorded.
pub fn validate_finding(finding: &Value, context: &FindingContext<'_>) -> FindingProblem {
    let Some(record) = finding.as_object() else {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: "the finding is not an object".to_string(),
        };
    };
    let title = record
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: format!("the title must be 1 through {TITLE_MAX} characters"),
        };
    }
    let rule_id = record
        .get("ruleId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let level = record
        .get("level")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if rule_id.is_empty()
        || !rule_id.chars().all(|character| character.is_ascii_digit())
        || !matches!(level, "MUST" | "SHOULD" | "MAY")
    {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: "the finding cites no numeric rule id with its MUST, SHOULD, or MAY level"
                .to_string(),
        };
    }
    if level == "MAY" {
        return FindingProblem::Problem {
            reason: SkipReason::MayLevel,
            detail: format!("rule {rule_id} is MAY"),
        };
    }
    let Some(rule) = context
        .rules
        .iter()
        .find(|entry| entry.id == rule_id && entry.level == level)
    else {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: format!("the skill publishes no rule {rule_id} at level {level}"),
        };
    };
    if record.get("chapter").and_then(Value::as_str) != Some(rule.chapter.as_str()) {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: format!(
                "rule {rule_id} sits under {}, not {}",
                rule.chapter,
                record.get("chapter").and_then(Value::as_str).unwrap_or("")
            ),
        };
    }
    if record.get("directive").and_then(Value::as_str) != Some(rule.directive.as_str()) {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: format!(
                "the quoted directive for rule {rule_id} is not the skill's verbatim directive"
            ),
        };
    }
    let endpoints = record.get("endpoints").and_then(Value::as_array);
    let Some(endpoints) = endpoints.filter(|entries| !entries.is_empty()) else {
        return FindingProblem::Problem {
            reason: SkipReason::OutsideHttp,
            detail: "the finding names no HTTP endpoint".to_string(),
        };
    };
    for endpoint in endpoints {
        let Some(endpoint) = endpoint.as_object() else {
            return FindingProblem::Problem {
                reason: SkipReason::OutsideHttp,
                detail: "an endpoint is not an object".to_string(),
            };
        };
        let method = endpoint.get("method").and_then(Value::as_str).unwrap_or("");
        if method.is_empty()
            || !method
                .chars()
                .all(|character| character.is_ascii_uppercase() || character == '*')
        {
            return FindingProblem::Problem {
                reason: SkipReason::OutsideHttp,
                detail: "an endpoint names no HTTP method".to_string(),
            };
        }
        let path = endpoint.get("path").and_then(Value::as_str).unwrap_or("");
        if !path.starts_with('/') {
            return FindingProblem::Problem {
                reason: SkipReason::OutsideHttp,
                detail: "an endpoint names no request path".to_string(),
            };
        }
    }
    let evidence = record.get("evidence").and_then(Value::as_array);
    let Some(evidence) = evidence.filter(|entries| !entries.is_empty()) else {
        return FindingProblem::Problem {
            reason: SkipReason::MissingEvidence,
            detail: "the finding carries no evidence".to_string(),
        };
    };
    for entry in evidence {
        let Some(item) = entry.as_object() else {
            return FindingProblem::Problem {
                reason: SkipReason::MissingEvidence,
                detail: "an evidence entry is not an object".to_string(),
            };
        };
        let path = item.get("path").and_then(Value::as_str).unwrap_or("");
        let resolved = match evidence_path(context.repo_dir, path) {
            Ok(resolved) => resolved,
            Err(detail) => {
                return FindingProblem::Problem {
                    reason: SkipReason::MissingEvidence,
                    detail,
                }
            }
        };
        let owned;
        let text = if let Some(text) = context.sources.get(path) {
            text.as_str()
        } else {
            match evidence_text(&resolved, path) {
                Ok(text) => {
                    owned = text;
                    owned.as_str()
                }
                Err(detail) => {
                    return FindingProblem::Problem {
                        reason: SkipReason::MissingEvidence,
                        detail,
                    }
                }
            }
        };
        let Some(span) = item
            .get("lines")
            .and_then(Value::as_str)
            .and_then(line_span)
        else {
            return FindingProblem::Problem {
                reason: SkipReason::MissingEvidence,
                detail: format!("{path} names no line range"),
            };
        };
        let quote = item
            .get("quote")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if quote.is_empty() {
            return FindingProblem::Problem {
                reason: SkipReason::MissingEvidence,
                detail: format!("{path} carries an empty quote"),
            };
        }
        let lines: Vec<&str> = text.split('\n').collect();
        let (start, end) = span;
        if end > lines.len() {
            return FindingProblem::Problem {
                reason: SkipReason::MissingEvidence,
                detail: format!("{path}:{start}-{end} runs past the file"),
            };
        }
        if !lines[start - 1..end].join("\n").contains(quote) {
            return FindingProblem::Problem {
                reason: SkipReason::MissingEvidence,
                detail: format!("the quote at {path}:{start}-{end} is not copied from those lines"),
            };
        }
    }
    let proposed = record
        .get("proposedChange")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if proposed.is_empty() {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: "the finding carries no proposed change".to_string(),
        };
    }
    let criteria = record.get("acceptanceCriteria").and_then(Value::as_array);
    let valid = criteria.is_some_and(|entries| {
        !entries.is_empty()
            && entries.iter().all(|entry| {
                entry
                    .as_str()
                    .map(|text| !text.trim().is_empty())
                    .unwrap_or(false)
            })
    });
    if !valid {
        return FindingProblem::Problem {
            reason: SkipReason::MissingCitation,
            detail: "the finding carries no acceptance criteria".to_string(),
        };
    }
    FindingProblem::Ok(rule.clone())
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn endpoints_of(value: Option<&Value>) -> Vec<FindingEndpoint> {
    value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let record = entry.as_object()?;
                    Some(FindingEndpoint {
                        method: record.get("method")?.as_str()?.to_string(),
                        path: record.get("path")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn evidence_of(value: Option<&Value>) -> Vec<FindingEvidence> {
    value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let record = entry.as_object()?;
                    Some(FindingEvidence {
                        path: record.get("path")?.as_str()?.to_string(),
                        lines: record.get("lines")?.as_str()?.to_string(),
                        quote: record.get("quote")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Reads the answer the peer wrote. A missing or malformed answer has none.
pub fn read_findings(directory: &Path) -> Option<FindingsAnswer> {
    let parsed = read_json(&findings_path(directory))?;
    let record = parsed.as_object()?;
    if integer(record.get("version")) != Some(1) {
        return None;
    }
    let entries = record.get("findings")?.as_array()?;
    let no_http_surface = record.get("noHttpSurface").and_then(Value::as_bool) == Some(true)
        || entries
            .iter()
            .any(|entry| entry.get("reason").and_then(Value::as_str) == Some("no-http-surface"));
    let mut findings = Vec::new();
    let mut undecided = Vec::new();
    for entry in entries {
        let Some(candidate) = entry.as_object() else {
            continue;
        };
        let decision = match candidate.get("decision").and_then(Value::as_str) {
            Some(decision @ ("filed" | "skipped")) => decision,
            _ => {
                undecided.push(
                    candidate
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
                continue;
            }
        };
        findings.push(Finding {
            title: candidate
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            rule_id: candidate
                .get("ruleId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            level: candidate
                .get("level")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            chapter: candidate
                .get("chapter")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            directive: candidate
                .get("directive")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            endpoints: endpoints_of(candidate.get("endpoints")),
            evidence: evidence_of(candidate.get("evidence")),
            proposed_change: candidate
                .get("proposedChange")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            acceptance_criteria: string_array(candidate.get("acceptanceCriteria")),
            decision: decision.to_string(),
            reason: candidate
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_string),
            issue_number: integer(candidate.get("issueNumber")),
            issue_url: candidate
                .get("issueUrl")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    Some(FindingsAnswer {
        findings,
        no_http_surface,
        undecided,
    })
}

/* ------------------------------------------------------------------------ */
/* Forge seam                                                                */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgeIssue {
    pub number: i64,
    pub title: String,
    pub url: String,
    /// `"open"` or `"closed"`.
    pub state: String,
    pub created_at: String,
    pub body: String,
    pub labels: Vec<String>,
}

pub type ForgeFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// The forge facts one API Standards read needs.
pub trait ForgeClient: Send + Sync {
    fn list_issues(&self) -> ForgeFuture<'_, Vec<ForgeIssue>>;
    fn list_open_issue_titles(&self) -> ForgeFuture<'_, Vec<String>>;
}

#[derive(Clone)]
struct RealForge {
    client: Arc<crate::forge::ForgeIssuesClient>,
}

impl RealForge {
    fn new(repo_dir: &Path) -> Result<Self, String> {
        let options = crate::forge::ForgeIssuesOptions::new(repo_dir);
        let client =
            crate::forge::ForgeIssuesClient::new(options).map_err(|error| error.message)?;
        Ok(Self {
            client: Arc::new(client),
        })
    }
}

impl ForgeClient for RealForge {
    fn list_issues(&self) -> ForgeFuture<'_, Vec<ForgeIssue>> {
        let client = Arc::clone(&self.client);
        Box::pin(async move {
            let documents = client
                .list_labelled(crate::forge::IssueQueryState::All, API_STANDARDS_LABEL)
                .await
                .map_err(|error| error.message)?;
            let mut issues = Vec::new();
            for document in documents {
                issues.push(ForgeIssue {
                    number: document.number,
                    title: document.title,
                    url: document.url,
                    state: match document.state {
                        crate::forge::IssueState::Closed => "closed".to_string(),
                        crate::forge::IssueState::Open => "open".to_string(),
                    },
                    created_at: document.created_at.unwrap_or_default(),
                    body: document.body,
                    labels: document.labels,
                });
            }
            Ok(issues)
        })
    }

    fn list_open_issue_titles(&self) -> ForgeFuture<'_, Vec<String>> {
        let client = Arc::clone(&self.client);
        Box::pin(async move {
            let rows = client
                .list(crate::forge::IssueQueryState::Open, Some(1000))
                .await
                .map_err(|error| error.message)?;
            Ok(rows.into_iter().map(|row| row.title).collect())
        })
    }
}

/// The production forge client for one checkout.
pub fn create_forge(repo_dir: &Path) -> Result<Arc<dyn ForgeClient>, String> {
    Ok(Arc::new(RealForge::new(repo_dir)?))
}

/* ------------------------------------------------------------------------ */
/* Peer seam                                                                 */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Default)]
pub struct PeerCallbacks {
    pub on_activity: Option<Arc<dyn Fn(AcpActivity) + Send + Sync>>,
    pub on_stderr: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_session_update: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub struct PeerOptions {
    pub command: String,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    /// The surface that starts this peer. The shared [`default_connect`] records
    /// it on the governor slot, so a cap deferral names the family that really
    /// holds the cap instead of whichever family wrote this seam.
    pub starter: String,
    pub callbacks: PeerCallbacks,
}

pub type PeerRunFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

/// One agent session. The cycle closes it on every terminal path.
pub trait Peer: Send + Sync {
    fn run(&self, prompt: String) -> PeerRunFuture<'_>;
    fn close(&self);
}

/// The progress beat one audit cycle shares between its peer callbacks and the
/// idle deadline that ends it. A cycle that keeps emitting activity or session
/// updates stays alive past the deadline; a peer that has emitted nothing for
/// the whole deadline fails the cycle.
pub struct CycleHeartbeat {
    last: Mutex<std::time::Instant>,
}

impl CycleHeartbeat {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            last: Mutex::new(std::time::Instant::now()),
        })
    }

    pub fn beat(&self) {
        if let Ok(mut last) = self.last.lock() {
            *last = std::time::Instant::now();
        }
    }

    pub fn idle(&self) -> Duration {
        self.last
            .lock()
            .map(|last| last.elapsed())
            .unwrap_or_default()
    }
}

/// Runs one turn until it finishes or stays silent for `timeout_ms`. Any
/// activity or session update recorded on the shared heartbeat restarts the
/// window, so a long turn that keeps reporting progress is never killed for
/// taking long.
pub async fn run_until_idle(
    run: impl Future<Output = Result<(), String>>,
    heartbeat: Arc<CycleHeartbeat>,
    timeout_ms: u64,
) -> Result<(), String> {
    let run = run;
    tokio::pin!(run);
    let poll = Duration::from_millis((timeout_ms / 8).clamp(10, 5_000));
    let deadline = Duration::from_millis(timeout_ms.max(1));
    loop {
        tokio::select! {
            outcome = &mut run => return outcome,
            _ = tokio::time::sleep(poll) => {
                if heartbeat.idle() >= deadline {
                    return Err("the cycle timed out".to_string());
                }
            }
        }
    }
}

/// Runs one peer until it finishes or stays silent for `timeout_ms`.
pub async fn run_peer_until_idle(
    peer: Arc<dyn Peer>,
    prompt: String,
    heartbeat: Arc<CycleHeartbeat>,
    timeout_ms: u64,
) -> Result<(), String> {
    run_until_idle(peer.run(prompt), heartbeat, timeout_ms).await
}

pub type PeerConnectFuture = Pin<Box<dyn Future<Output = Result<Arc<dyn Peer>, String>> + Send>>;
pub type ConnectFn = Arc<dyn Fn(PeerOptions) -> PeerConnectFuture + Send + Sync>;

struct AcpPeer {
    connection: Arc<AcpConnection>,
}

impl Peer for AcpPeer {
    fn run(&self, prompt: String) -> PeerRunFuture<'_> {
        let connection = Arc::clone(&self.connection);
        Box::pin(async move {
            connection
                .run(&prompt)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        })
    }

    fn close(&self) {
        self.connection.close();
    }
}

/// The connection options one peer starts with. The starter comes from the
/// worker that asked for the peer: every family shares this seam, so a literal
/// here would put one family's name on another family's slot.
fn connection_options(options: &PeerOptions) -> AcpConnectionOptions {
    AcpConnectionOptions::new(
        options.command.clone(),
        options.cwd.to_string_lossy().into_owned(),
    )
    .with_starter(options.starter.clone())
    .with_env(options.env.clone())
    .with_permission_policy(PermissionPolicy::Allow)
}

/// The production connection: one ACP peer with its event pump.
pub fn default_connect(options: PeerOptions) -> PeerConnectFuture {
    Box::pin(async move {
        let (connection, events) = AcpConnection::connect(connection_options(&options))
            .await
            .map_err(|error| error.message)?;
        let connection = Arc::new(connection);
        spawn_event_pump(Arc::downgrade(&connection), events, options.callbacks);
        Ok(Arc::new(AcpPeer { connection }) as Arc<dyn Peer>)
    })
}

/// Drains one peer's events into its callbacks.
///
/// The pump holds only a weak connection. A strong handle here would pair with
/// the sender the connection owns and form an arc cycle that outlives the peer:
/// the pump would wait for an event that never comes, and the governor slot the
/// connection holds would never be dropped, so the cap would stay full after
/// every cycle.
fn spawn_event_pump(
    connection: Weak<AcpConnection>,
    mut events: tokio::sync::mpsc::UnboundedReceiver<AcpEvent>,
    callbacks: PeerCallbacks,
) {
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            match event {
                AcpEvent::Activity(activity) => {
                    if let Some(callback) = &callbacks.on_activity {
                        callback(activity);
                    }
                }
                AcpEvent::Question(question) => {
                    if let Some(connection) = connection.upgrade() {
                        answer_question(&connection, &callbacks, &question).await;
                    }
                }
                AcpEvent::Stderr(text) => {
                    if let Some(callback) = &callbacks.on_stderr {
                        callback(text);
                    }
                }
                AcpEvent::SessionUpdate => {
                    if let Some(callback) = &callbacks.on_session_update {
                        callback();
                    }
                }
                AcpEvent::Text(_) => {}
            }
        }
    });
}

async fn answer_question(
    connection: &AcpConnection,
    callbacks: &PeerCallbacks,
    question: &AcpQuestion,
) {
    let record = |text: String| {
        if let Some(callback) = &callbacks.on_activity {
            callback(AcpActivity {
                text,
                append: false,
            });
        }
    };
    record(format!("question: {}", question.message));
    let option = question
        .options
        .iter()
        .find(|option| option.recommended)
        .or_else(|| question.options.first());
    let value = option
        .map(|option| option.label.clone())
        .unwrap_or_default();
    let answered = connection.answer(&question.id, &value).await;
    record(format!(
        "answer: {}",
        if !answered {
            "failed".to_string()
        } else if value.is_empty() {
            "(no options offered)".to_string()
        } else {
            value
        }
    ));
}

/* ------------------------------------------------------------------------ */
/* The worker                                                                */
/* ------------------------------------------------------------------------ */

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

struct ActiveCycle {
    cycle_id: String,
    directory: PathBuf,
    activity: Vec<String>,
    peer: Arc<dyn Peer>,
    heartbeat: Arc<CycleHeartbeat>,
    first_line: Option<String>,
    finished: bool,
    input: AuditInput,
}

struct Inner {
    state: State,
    forge: Option<Arc<dyn ForgeClient>>,
    open_titles: Vec<String>,
    active: Option<ActiveCycle>,
    starting: bool,
    stopping: bool,
    consuming: bool,
    syncing: bool,
    cycling: bool,
    draining: bool,
    retry: ForgeReadRetry,
    next_sync_at: i64,
    lock: Option<LockHandle>,
    cycle_claim: Option<ClaimHandle>,
    last_saved: String,
}

pub struct WorkerOptions {
    pub repo_dir: PathBuf,
    pub state_dir: PathBuf,
    pub agent_command: Option<String>,
    pub environment: HashMap<String, String>,
    pub sync_ms: Option<u64>,
    pub cadence_ms: Option<u64>,
    pub tick_ms: Option<u64>,
    pub read_timeout_ms: Option<u64>,
    pub timeout_ms: Option<u64>,
    pub clock: Option<Clock>,
    pub connect: Option<ConnectFn>,
    pub forge: Option<Arc<dyn ForgeClient>>,
    pub harness_version: Option<String>,
    pub config: Option<Config>,
    pub manual_cycles: bool,
    pub provider_environment: Option<Arc<WorkerProviderEnvironment>>,
    pub log: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

impl WorkerOptions {
    pub fn new(repo_dir: impl Into<PathBuf>, state_dir: impl Into<PathBuf>) -> Self {
        Self {
            repo_dir: repo_dir.into(),
            state_dir: state_dir.into(),
            agent_command: None,
            environment: crate::forge::process_environment(),
            sync_ms: None,
            cadence_ms: None,
            tick_ms: None,
            read_timeout_ms: None,
            timeout_ms: None,
            clock: None,
            connect: None,
            forge: None,
            harness_version: None,
            config: None,
            manual_cycles: false,
            provider_environment: None,
            log: None,
        }
    }
}

pub struct Worker {
    repo_dir: PathBuf,
    state_dir: PathBuf,
    sync_ms: u64,
    cadence_override_ms: Option<u64>,
    tick_ms: u64,
    read_timeout_ms: u64,
    timeout_ms: u64,
    agent_command: String,
    clock: Clock,
    connect: ConnectFn,
    provider_environment: Arc<WorkerProviderEnvironment>,
    harness_version: Option<String>,
    config: Config,
    manual_cycles: bool,
    log: Arc<dyn Fn(String) + Send + Sync>,
    inner: Mutex<Inner>,
    settled: tokio::sync::Notify,
    weak: std::sync::Weak<Worker>,
}

impl Worker {
    pub fn new(options: WorkerOptions) -> Arc<Self> {
        let repo_dir = absolute(&options.repo_dir);
        let state_dir = absolute(&options.state_dir);
        let now: Clock = options
            .clock
            .unwrap_or_else(|| Arc::new(crate::forge::now_millis));
        let environment = options.environment.clone();
        let provider_environment = options.provider_environment.unwrap_or_else(|| {
            let env: Env = environment
                .iter()
                .map(|(key, value)| (key.clone(), Some(value.clone())))
                .collect();
            Arc::new(create_worker_provider_environment(
                &state_dir,
                &repo_dir,
                env,
                ProviderOptions::default(),
            ))
        });
        let agent_command = options
            .agent_command
            .or_else(|| environment.get("AGENT_COMMAND").cloned())
            .unwrap_or_else(|| DEFAULT_AGENT_COMMAND.to_string());
        let initial = empty_state(EmptyStateOptions {
            root: repo_dir.to_string_lossy().into_owned(),
            now: iso_from_millis(now()),
            ..EmptyStateOptions::default()
        });
        Arc::new_cyclic(|weak| Self {
            repo_dir,
            state_dir,
            sync_ms: options.sync_ms.unwrap_or(SYNC_INTERVAL_MS).max(1000),
            cadence_override_ms: options.cadence_ms,
            tick_ms: options.tick_ms.unwrap_or(TICK_MS).max(1),
            read_timeout_ms: options.read_timeout_ms.unwrap_or(READ_TIMEOUT_MS).max(1),
            timeout_ms: options.timeout_ms.unwrap_or(CYCLE_TIMEOUT_MS).max(1000),
            agent_command,
            clock: now,
            connect: options.connect.unwrap_or_else(|| Arc::new(default_connect)),
            provider_environment,
            harness_version: options.harness_version,
            config: options.config.unwrap_or_default(),
            manual_cycles: options.manual_cycles,
            log: options.log.unwrap_or_else(|| Arc::new(|_line| {})),
            inner: Mutex::new(Inner {
                state: initial,
                forge: options.forge,
                open_titles: Vec::new(),
                active: None,
                starting: false,
                stopping: false,
                consuming: false,
                syncing: false,
                cycling: false,
                draining: false,
                retry: ForgeReadRetry::new(),
                next_sync_at: 0,
                lock: None,
                cycle_claim: None,
                last_saved: String::new(),
            }),
            settled: tokio::sync::Notify::new(),
            weak: weak.clone(),
        })
    }

    pub fn repo_dir(&self) -> &Path {
        &self.repo_dir
    }

    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub fn tick_ms(&self) -> u64 {
        self.tick_ms
    }

    pub fn current_state(&self) -> State {
        lock(&self.inner).state.clone()
    }

    pub fn cycling_now(&self) -> bool {
        lock(&self.inner).cycling
    }

    pub fn is_stopped(&self) -> bool {
        let inner = lock(&self.inner);
        inner.stopping || !inner.state.enabled
    }

    /// True when no cycle is starting, running, or settling.
    pub fn is_settled(&self) -> bool {
        let inner = lock(&self.inner);
        !inner.starting && !inner.cycling && inner.active.is_none()
    }

    /// The bound one cycle may take before its peer is closed.
    pub fn cycle_timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn lock_details(&self) -> LockDetails {
        LockDetails {
            repo: self.repo_dir.to_string_lossy().into_owned(),
            state_dir: self.state_dir.to_string_lossy().into_owned(),
            harness_version: self.harness_version.clone(),
            argv: std::env::args().collect(),
        }
    }

    fn versioned_state_path(&self) -> PathBuf {
        versioned_state_path(
            &self.state_dir,
            &self.repo_dir,
            self.harness_version.as_deref(),
        )
    }

    /// Takes the repository lock and publishes a fresh `idle` worker.
    pub fn start(&self, repository: &str) -> bool {
        let path = versioned_lock_path(&lock_path(&self.repo_dir), self.harness_version.as_deref());
        let details = self.lock_details();
        let lock_handle = match acquire_lock(&path, &details) {
            LockResult::Acquired(handle) => handle,
            LockResult::Busy(_) => {
                (self.log)(format!(
                    "already running for {} on {}",
                    self.repo_dir.display(),
                    self.harness_version
                        .as_deref()
                        .unwrap_or("an unknown version")
                ));
                return false;
            }
        };
        let previous = inherited_state_path(
            &self.versioned_state_path(),
            &versioned_state_files(&worker_state_directories(&self.state_dir, &self.repo_dir)),
            &state_path(&self.state_dir, &self.repo_dir),
        )
        .and_then(|path| load_state(&path));
        let settings = read_settings(&settings_path(&self.state_dir, &self.repo_dir))
            .unwrap_or_else(|| Settings {
                max_per_hour: previous
                    .as_ref()
                    .map(|state| state.limits.max_per_hour)
                    .unwrap_or(DEFAULT_MAX_PER_HOUR),
                max_pending: previous
                    .as_ref()
                    .map(|state| state.limits.max_pending)
                    .unwrap_or(DEFAULT_MAX_PENDING),
                interval_minutes: previous
                    .as_ref()
                    .map(|state| state.interval_minutes)
                    .unwrap_or(DEFAULT_INTERVAL_MINUTES),
            });
        let now_text = iso_from_millis(self.now());
        let mut state = empty_state(EmptyStateOptions {
            repo: repository.to_string(),
            root: self.repo_dir.to_string_lossy().into_owned(),
            lifecycle: Lifecycle::Idle,
            limit: Limits {
                max_per_hour: settings.max_per_hour,
                max_pending: settings.max_pending,
            },
            interval_minutes: settings.interval_minutes,
            now: now_text.clone(),
        });
        state.enabled = true;
        state.worker = Some(WorkerRecord {
            pid: std::process::id(),
            start_ticks: crate::supervision::start_ticks(std::process::id()),
            started_at: now_text,
            state_dir: self.state_dir.to_string_lossy().into_owned(),
            harness_version: self.harness_version.clone(),
            argv: std::env::args().collect(),
        });
        if let Some(previous) = previous {
            state.last_cycle_started_at = previous.last_cycle_started_at;
            state.issues = previous.issues;
            state.sync = previous.sync;
            state.newest_cycle_id = previous.newest_cycle_id;
            state.notice = inherited_notice(previous.notice);
        }
        {
            let mut inner = lock(&self.inner);
            inner.state = state;
            let forge = inner.forge.clone();
            inner.forge = match forge {
                Some(forge) => Some(forge),
                None => create_forge(&self.repo_dir).ok(),
            };
            inner.next_sync_at = 0;
            inner.lock = Some(lock_handle);
            inner.last_saved = String::new();
        }
        self.publish();
        true
    }

    fn publish(&self) {
        let (state, text) = {
            let mut inner = lock(&self.inner);
            inner.state.updated_at = iso_from_millis(self.now());
            let text = serde_json::to_string(&inner.state.to_json()).unwrap_or_default();
            if text == inner.last_saved {
                return;
            }
            (inner.state.clone(), text)
        };
        match write_state(&self.versioned_state_path(), &state) {
            Ok(()) => lock(&self.inner).last_saved = text,
            Err(error) => (self.log)(format!("could not write state: {error}")),
        }
    }

    fn cadence_ms(&self) -> u64 {
        self.cadence_override_ms
            .unwrap_or_else(|| (lock(&self.inner).state.interval_minutes.max(1) as u64) * 60_000)
    }

    fn cadence_remaining(&self) -> bool {
        let inner = lock(&self.inner);
        let Some(last) = inner.state.last_cycle_started_at.as_deref() else {
            return false;
        };
        let Some(started) = parse_iso_millis(last) else {
            return false;
        };
        self.now() < started + self.cadence_ms() as i64
    }

    fn cadence_ready_at(&self, now: i64) -> Option<String> {
        let last = lock(&self.inner).state.last_cycle_started_at.clone()?;
        let started = parse_iso_millis(&last)?;
        let ready = started + self.cadence_ms() as i64;
        (ready > now).then(|| iso_from_millis(ready))
    }

    fn mark_stale(&self) {
        let (state, should) = {
            let mut inner = lock(&self.inner);
            if inner.cycling || inner.state.sync.state != SyncState::Ok {
                return;
            }
            let Some(at) = inner.state.sync.at.clone() else {
                return;
            };
            let Some(last) = parse_iso_millis(&at) else {
                return;
            };
            if self.now() - last <= 2 * self.sync_ms as i64 {
                return;
            }
            inner.state.sync = SyncStatus {
                state: SyncState::Stale,
                at: Some(at),
                error: Some(format!(
                    "no forge read has succeeded for more than {} seconds",
                    (2 * self.sync_ms) / 1000
                )),
            };
            (inner.state.clone(), true)
        };
        if should {
            let _ = state;
            self.publish();
        }
    }

    async fn consume_commands(&self) {
        {
            let mut inner = lock(&self.inner);
            if inner.consuming {
                return;
            }
            inner.consuming = true;
        }
        let versioned = versioned_control_directory(
            &self.state_dir,
            &self.repo_dir,
            self.harness_version.as_deref(),
        );
        let mut directories = vec![versioned];
        let legacy_live = live_lock_owners(&lock_path(&self.repo_dir))
            .into_iter()
            .any(|owner| owner.harness_version.is_none() && owner.pid != std::process::id());
        if !legacy_live {
            directories.push(control_directory(&self.state_dir, &self.repo_dir));
        }
        for directory in directories {
            for command in take_commands(&directory) {
                if lock(&self.inner).stopping {
                    break;
                }
                self.apply(command).await;
            }
        }
        lock(&self.inner).consuming = false;
    }

    async fn apply(&self, command: Command) {
        match command {
            Command::Stop => self.stop().await,
            Command::Drain => {
                let mut inner = lock(&self.inner);
                inner.draining = true;
                inner.state.draining = true;
                inner.state.last_error = None;
                inner.state.notice =
                    Some("Draining: this worker exits after its in-flight cycle.".to_string());
                drop(inner);
                self.publish();
            }
            Command::Limits {
                max_per_hour,
                max_pending,
            } => {
                if !is_valid_limit(Some(&json!(max_per_hour)))
                    || !is_valid_limit(Some(&json!(max_pending)))
                {
                    self.set_error(
                        "API Standards limits must be empty or integers from 1 through 100.",
                    );
                    return;
                }
                {
                    let mut inner = lock(&self.inner);
                    inner.state.limits = Limits {
                        max_per_hour,
                        max_pending,
                    };
                    inner.state.last_error = None;
                    inner.state.notice = Some(format!(
                        "Limits saved: {} per hour, {} open.",
                        limit_label(max_per_hour),
                        limit_label(max_pending)
                    ));
                }
                self.persist_settings();
                self.publish();
            }
            Command::Cadence { interval_minutes } => {
                if !is_valid_cadence(Some(&json!(interval_minutes))) {
                    self.set_error("API Standards cadence must be 1 through 1440 minutes.");
                    return;
                }
                {
                    let mut inner = lock(&self.inner);
                    inner.state.interval_minutes = interval_minutes;
                    inner.state.last_error = None;
                    inner.state.notice = Some(format!(
                        "Cadence saved: every {interval_minutes} minute(s)."
                    ));
                }
                self.persist_settings();
                self.publish();
            }
            Command::Settings {
                interval_minutes,
                max_per_hour,
                max_pending,
            } => {
                if !is_valid_cadence(Some(&json!(interval_minutes)))
                    || !is_valid_limit(Some(&json!(max_per_hour)))
                    || !is_valid_limit(Some(&json!(max_pending)))
                {
                    self.set_error(
                        "API Standards settings must be 1 through 1440 minutes and nullable 1..100 caps.",
                    );
                    return;
                }
                {
                    let mut inner = lock(&self.inner);
                    inner.state.interval_minutes = interval_minutes;
                    inner.state.limits = Limits {
                        max_per_hour,
                        max_pending,
                    };
                    inner.state.last_error = None;
                    inner.state.notice = Some("Settings saved.".to_string());
                }
                self.persist_settings();
                self.publish();
            }
        }
    }

    fn set_error(&self, message: &str) {
        lock(&self.inner).state.last_error = Some(message.to_string());
        self.publish();
    }

    fn persist_settings(&self) {
        let settings = {
            let inner = lock(&self.inner);
            Settings {
                max_per_hour: inner.state.limits.max_per_hour,
                max_pending: inner.state.limits.max_pending,
                interval_minutes: inner.state.interval_minutes,
            }
        };
        if let Err(error) =
            write_settings(&settings_path(&self.state_dir, &self.repo_dir), &settings)
        {
            (self.log)(format!("could not persist settings: {error}"));
        }
    }

    /// The labelled issues, read on their own.
    ///
    /// The open-issue titles are not part of the periodic read: they are
    /// consumed once per cycle, so `begin_cycle` reads them where they are
    /// used. Keeping that whole-history walk out of every sync keeps one
    /// periodic read inside its deadline and keeps a stalled title page from
    /// discarding the labelled rows that did arrive.
    async fn read_forge(&self) -> Result<Vec<IssueRow>, String> {
        let forge = lock(&self.inner).forge.clone();
        let Some(forge) = forge else {
            return Err("no forge client is configured".to_string());
        };
        let issues = forge.list_issues().await?;
        let previous = lock(&self.inner).state.issues.clone();
        let mut rows: Vec<IssueRow> = issues
            .into_iter()
            .map(|issue| {
                let category = previous
                    .iter()
                    .find(|row| row.number == issue.number)
                    .and_then(|row| row.category.clone())
                    .or_else(|| category_from_body(&issue.body));
                IssueRow {
                    number: issue.number,
                    title: issue.title,
                    url: issue.url,
                    created_at: issue.created_at,
                    state: if issue.state == "closed" {
                        IssueState::Implemented
                    } else {
                        IssueState::Pending
                    },
                    category,
                    version: None,
                }
            })
            .collect();
        rows.sort_by(newest_first);
        Ok(rows)
    }

    async fn read_forge_within_deadline(&self) -> Result<Vec<IssueRow>, String> {
        match tokio::time::timeout(
            Duration::from_millis(self.read_timeout_ms),
            self.read_forge(),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(format!(
                "the forge read did not finish within {} ms",
                self.read_timeout_ms
            )),
        }
    }

    /// The open-issue titles a cycle needs for its duplicate check.
    ///
    /// Best effort: a failure is logged and the last known titles stay in use,
    /// so a slow forge never blocks a cycle.
    async fn refresh_open_titles(&self) {
        let forge = lock(&self.inner).forge.clone();
        let Some(forge) = forge else {
            return;
        };
        match tokio::time::timeout(
            Duration::from_millis(self.read_timeout_ms),
            forge.list_open_issue_titles(),
        )
        .await
        {
            Ok(Ok(titles)) => lock(&self.inner).open_titles = titles,
            Ok(Err(detail)) => (self.log)(format!("could not read open issue titles: {detail}")),
            Err(_) => (self.log)(format!(
                "could not read open issue titles: the forge read did not finish within {} ms",
                self.read_timeout_ms
            )),
        }
    }

    pub async fn refresh(&self) {
        {
            let inner = lock(&self.inner);
            if inner.stopping || !inner.state.enabled || inner.syncing || inner.cycling {
                return;
            }
        }
        lock(&self.inner).syncing = true;
        let read = self.read_forge_within_deadline().await;
        match read {
            Err(detail) => self.record_sync_failure(&detail),
            Ok(issues) => {
                self.apply_read(issues);
                lock(&self.inner).retry.succeed();
                lock(&self.inner).next_sync_at = self.now() + self.sync_ms as i64;
                self.publish();
            }
        }
        lock(&self.inner).syncing = false;
    }

    fn apply_read(&self, issues: Vec<IssueRow>) {
        {
            let mut inner = lock(&self.inner);
            inner.state.issues = issues;
            inner.state.sync = SyncStatus {
                state: SyncState::Ok,
                at: Some(iso_from_millis(self.now())),
                error: None,
            };
            if !is_forge_rate_limited(inner.state.last_error.as_deref().unwrap_or("")) {
                inner.state.last_error = None;
            }
        }
        self.publish();
    }

    fn record_sync_failure(&self, detail: &str) {
        let kind = classify_forge_read_failure(detail);
        // A read that ran out of time is a slow forge, not a broken one. The
        // last read's rows still describe the repository, the four short
        // retries only add walks of the pages that stalled, and the fifth
        // attempt would set `last_error`, which the page raises as an error
        // notification and which files a board issue back into the same forge.
        // Keep the card stale with no reason and read again on the normal
        // cadence; a read that actually failed still spends the schedule.
        if is_forge_read_stall(detail) {
            let inner_at = lock(&self.inner).state.sync.at.clone();
            {
                let mut inner = lock(&self.inner);
                inner.state.sync = SyncStatus {
                    state: SyncState::Stale,
                    at: inner_at,
                    error: None,
                };
                inner.next_sync_at = self.now() + self.sync_ms as i64;
            }
            self.publish();
            (self.log)(format!("the forge read is slow: {detail}"));
            return;
        }
        if kind == ForgeReadFailureKind::Transient {
            if let Some(delay) = lock(&self.inner).retry.record(kind) {
                let inner_at = lock(&self.inner).state.sync.at.clone();
                {
                    let mut inner = lock(&self.inner);
                    inner.state.sync = SyncStatus {
                        state: SyncState::Stale,
                        at: inner_at,
                        error: None,
                    };
                    inner.next_sync_at = self.now() + delay as i64;
                }
                self.publish();
                return;
            }
        } else {
            lock(&self.inner).retry.record(kind);
        }
        let at = lock(&self.inner).state.sync.at.clone();
        {
            let mut inner = lock(&self.inner);
            inner.state.sync = SyncStatus {
                state: SyncState::Error,
                at,
                error: Some(detail.to_string()),
            };
            inner.state.last_error =
                if kind == ForgeReadFailureKind::RateLimit || is_forge_rate_limited(detail) {
                    None
                } else {
                    Some(detail.to_string())
                };
            inner.state.notice = Some(format!("Could not read the forge: {detail}"));
            inner.next_sync_at = self.now() + self.sync_ms as i64;
        }
        self.publish();
    }

    /// Waits until the cycle in flight reaches a terminal state.
    pub async fn wait_for_cycle(&self) {
        loop {
            if !lock(&self.inner).cycling {
                return;
            }
            self.settled.notified().await;
        }
    }

    async fn tick(&self) {
        if lock(&self.inner).stopping {
            return;
        }
        self.consume_commands().await;
        if lock(&self.inner).stopping {
            return;
        }
        let draining = {
            let inner = lock(&self.inner);
            if !inner.state.enabled {
                return;
            }
            inner.draining
        };
        if draining {
            self.leave_if_idle().await;
            return;
        }
        self.mark_stale();
        {
            let inner = lock(&self.inner);
            if inner.syncing || inner.cycling {
                return;
            }
        }
        if self.now() >= lock(&self.inner).next_sync_at {
            self.refresh().await;
            if lock(&self.inner).stopping || !lock(&self.inner).state.enabled {
                return;
            }
            if lock(&self.inner).draining {
                self.leave_if_idle().await;
                return;
            }
        }
        {
            let inner = lock(&self.inner);
            if inner.active.is_some() || inner.starting {
                return;
            }
            if inner.state.sync.state != SyncState::Ok {
                return;
            }
        }
        if self.manual_cycles || self.cadence_remaining() {
            return;
        }
        self.begin_cycle().await;
    }

    pub async fn tick_now(&self) {
        self.tick().await;
    }

    async fn leave_if_idle(&self) {
        let idle = {
            let inner = lock(&self.inner);
            inner.active.is_none() && !inner.cycling && !inner.starting
        };
        if idle {
            self.stop().await;
        }
    }

    /// One tick, driven by the production loop.
    pub async fn run_once(&self) {
        self.tick().await;
    }

    fn can_begin(&self) -> bool {
        let inner = lock(&self.inner);
        !inner.stopping && inner.active.is_none() && !inner.cycling && inner.state.enabled
    }

    pub async fn begin_cycle(&self) {
        if !self.can_begin() {
            return;
        }
        // The duplicate-title check consumes the open titles, so they are read
        // here, once per cycle, instead of on every periodic sync.
        self.refresh_open_titles().await;
        if !self.can_begin() {
            return;
        }
        let Some(claim) = claim_cycle(
            &cycle_claim_path(&self.repo_dir),
            self.harness_version.as_deref(),
        ) else {
            return;
        };
        {
            let mut inner = lock(&self.inner);
            inner.cycle_claim = Some(claim);
            inner.starting = true;
            inner.cycling = true;
        }
        let now = self.now();
        let now_text = iso_from_millis(now);
        lock(&self.inner).state.last_cycle_started_at = Some(now_text.clone());
        let input = match read_audit_input(&self.repo_dir, &self.config) {
            Ok(input) => input,
            Err(detail) => {
                self.settle_with_failure(&detail, now);
                return;
            }
        };
        let (cycle_id, directory) = match create_cycle_directory(&self.repo_dir, now) {
            Ok(value) => value,
            Err(detail) => {
                self.settle_with_failure(&detail, now);
                return;
            }
        };
        let capacity = {
            let inner = lock(&self.inner);
            capacity_for(&inner.state.issues, &inner.state.limits, now)
        };
        let mut known_titles: Vec<String> = lock(&self.inner)
            .state
            .issues
            .iter()
            .map(|issue| issue.title.clone())
            .collect();
        known_titles.extend(lock(&self.inner).open_titles.clone());
        let room = capacity.batch;
        let repository = lock(&self.inner).state.repo.clone();
        let request = match write_cycle(
            &directory,
            WriteCycleOptions {
                cycle_id: &cycle_id,
                repository: &repository,
                repo_dir: &self.repo_dir,
                input: &input,
                known_titles,
                issue_room: room,
                now_millis: now,
            },
        ) {
            Ok(request) => request,
            Err(error) => {
                self.settle_with_failure(&error.to_string(), now);
                return;
            }
        };
        let prompt = prompt_for(&directory);
        let initial_activity = vec![format!(
            "cycle {cycle_id}: audited {} route(s) and {} source file(s); {} rule(s) from {} and {}; room {}",
            input.routes.len(),
            input.sources.len(),
            input.skill.rules.len(),
            input.skill.skill_path,
            input.skill.rules_path,
            room
        )];
        let _ = request;
        let _ = write_activity(&directory, &initial_activity);
        self.settle_record(&directory, &initial_activity[0]);
        let heartbeat = CycleHeartbeat::new();
        let peer = {
            let environment = match self.provider_environment.resolve().await {
                Ok(environment) => environment
                    .into_iter()
                    .filter_map(|(key, value)| value.map(|value| (key, value)))
                    .collect::<HashMap<_, _>>(),
                Err(error) => {
                    self.settle_with_failure(&error.message, now);
                    return;
                }
            };
            let mut env = environment;
            env.insert(
                "REPO_DIR".to_string(),
                self.repo_dir.to_string_lossy().into_owned(),
            );
            env.insert(
                "STATE_DIR".to_string(),
                self.state_dir.to_string_lossy().into_owned(),
            );
            env.insert(
                "DEVBOARD_TOOL_LOG".to_string(),
                directory
                    .join("tool-log.jsonl")
                    .to_string_lossy()
                    .into_owned(),
            );
            let weakness = Arc::downgrade(&Arc::new(()));
            let _ = weakness;
            let callbacks = self.callbacks_for(&cycle_id, Arc::clone(&heartbeat));
            (self.connect)(PeerOptions {
                command: self.agent_command.clone(),
                cwd: directory.clone(),
                env,
                starter: "API Standards".to_string(),
                callbacks,
            })
            .await
        };
        let peer = match peer {
            Ok(peer) => peer,
            Err(detail) => {
                self.settle_with_failure(&detail, now);
                return;
            }
        };
        let active = ActiveCycle {
            cycle_id: cycle_id.clone(),
            directory: directory.clone(),
            activity: initial_activity,
            peer,
            heartbeat,
            first_line: None,
            finished: false,
            input,
        };
        {
            let mut inner = lock(&self.inner);
            inner.active = Some(active);
            inner.state.newest_cycle_id = Some(cycle_id.clone());
            inner.state.lifecycle = Lifecycle::Auditing;
            inner.state.last_error = None;
            inner.state.next_attempt_at = None;
            inner.starting = false;
        }
        self.publish();
        self.spawn_cycle(cycle_id, prompt);
    }

    fn callbacks_for(&self, cycle_id: &str, heartbeat: Arc<CycleHeartbeat>) -> PeerCallbacks {
        let activity_id = cycle_id.to_string();
        let activity_worker: Arc<dyn WorkerHandle> = match self.weak.upgrade() {
            Some(worker) => worker,
            None => return PeerCallbacks::default(),
        };
        let stderr_id = cycle_id.to_string();
        let stderr_worker = match self.weak.upgrade() {
            Some(worker) => worker,
            None => return PeerCallbacks::default(),
        };
        let heartbeat_for_activity = Arc::clone(&heartbeat);
        let heartbeat_for_update = Arc::clone(&heartbeat);
        PeerCallbacks {
            on_activity: Some(Arc::new(move |entry: AcpActivity| {
                heartbeat_for_activity.beat();
                activity_worker.record_activity(&activity_id, entry);
            })),
            on_stderr: Some(Arc::new(move |text: String| {
                stderr_worker.record_stderr(&stderr_id, &text);
            })),
            on_session_update: Some(Arc::new(move || heartbeat_for_update.beat())),
        }
    }

    fn spawn_cycle(&self, cycle_id: String, prompt: String) {
        let Some(worker) = self.self_arc() else {
            return;
        };
        tokio::spawn(async move {
            let peer = {
                let inner = lock(&worker.inner);
                inner
                    .active
                    .as_ref()
                    .filter(|active| active.cycle_id == cycle_id)
                    .map(|active| Arc::clone(&active.peer))
            };
            let Some(peer) = peer else {
                return;
            };
            let heartbeat = {
                let inner = lock(&worker.inner);
                inner
                    .active
                    .as_ref()
                    .filter(|active| active.cycle_id == cycle_id)
                    .map(|active| Arc::clone(&active.heartbeat))
            };
            let Some(heartbeat) = heartbeat else {
                return;
            };
            let outcome = run_peer_until_idle(peer, prompt, heartbeat, worker.timeout_ms).await;
            match outcome {
                Ok(()) => worker.complete_cycle(&cycle_id).await,
                Err(detail) => {
                    let detail = if detail.is_empty() {
                        "the agent failed".to_string()
                    } else {
                        detail
                    };
                    worker.fail_cycle(&cycle_id, &detail);
                }
            }
        });
    }

    fn self_arc(&self) -> Option<Arc<Worker>> {
        self.weak.upgrade()
    }

    fn settle_record(&self, directory: &Path, line: &str) {
        let active = {
            let mut inner = lock(&self.inner);
            inner
                .active
                .as_mut()
                .filter(|active| active.directory == directory)
                .map(|active| {
                    append_activity_line(&mut active.activity, line, false);
                    active.activity.clone()
                })
        };
        if let Some(activity) = active {
            let _ = write_activity(directory, &activity);
        }
    }

    fn record_activity_line(&self, cycle_id: &str, line: &str) {
        let activity = {
            let mut inner = lock(&self.inner);
            inner.active.as_mut().and_then(|active| {
                if active.cycle_id != cycle_id {
                    return None;
                }
                append_activity_line(&mut active.activity, line, false);
                Some((active.directory.clone(), active.activity.clone()))
            })
        };
        if let Some((directory, activity)) = activity {
            let _ = write_activity(&directory, &activity);
        }
    }

    fn settle_with_failure(&self, detail: &str, now: i64) {
        {
            let mut inner = lock(&self.inner);
            inner.state.lifecycle = Lifecycle::Idle;
            inner.state.last_error = Some(detail.to_string());
            inner.state.notice = Some(format!("Audit failed: {detail}"));
            inner.state.next_attempt_at = Some(iso_from_millis(now + self.sync_ms as i64));
            inner.cycling = false;
            inner.starting = false;
            if let Some(claim) = inner.cycle_claim.take() {
                claim.release();
            }
        }
        self.publish();
        self.settled.notify_one();
        if lock(&self.inner).draining {
            if let Some(worker) = self.self_arc() {
                tokio::spawn(async move {
                    worker.stop().await;
                });
            }
        }
    }

    async fn complete_cycle(&self, cycle_id: &str) {
        let active = {
            let mut inner = lock(&self.inner);
            let matches = inner
                .active
                .as_ref()
                .is_some_and(|active| active.cycle_id == cycle_id && !active.finished);
            if !matches {
                return;
            }
            if let Some(active) = inner.active.as_mut() {
                active.finished = true;
                Some((
                    active.directory.clone(),
                    active.input.clone(),
                    Arc::clone(&active.peer),
                ))
            } else {
                None
            }
        };
        let Some((directory, input, peer)) = active else {
            return;
        };
        peer.close();
        let mut error: Option<String> = None;
        let mut no_http_surface = false;
        let record = |text: String| self.record_activity_line(cycle_id, &text);
        let filed = self.filed_issues(&directory, &mut error, &record);
        match read_findings(&directory) {
            None => {
                if filed.is_empty() {
                    record("finished without a findings answer".to_string());
                }
            }
            Some(answer) => {
                no_http_surface = answer.no_http_surface;
                for title in &answer.undecided {
                    record(format!(
                        "dropped (no decision): {}",
                        if title.is_empty() {
                            "(no title)"
                        } else {
                            title
                        }
                    ));
                }
                let sources: HashMap<String, String> = input
                    .sources
                    .iter()
                    .map(|file| (file.path.clone(), file.text.clone()))
                    .collect();
                let context = FindingContext {
                    rules: &input.skill.rules,
                    sources: &sources,
                    repo_dir: &self.repo_dir,
                };
                let mut claimed: HashSet<String> = HashSet::new();
                for finding in answer.findings {
                    let key = crate::forge::normalize_issue_title(&finding.title);
                    if finding.decision == "skipped" {
                        let reason = finding.reason.unwrap_or_else(|| "skipped".to_string());
                        record(format!(
                            "skipped ({reason}) rule {} {}: {}",
                            if finding.rule_id.is_empty() {
                                "—"
                            } else {
                                &finding.rule_id
                            },
                            if finding.level.is_empty() {
                                "—"
                            } else {
                                &finding.level
                            },
                            finding.title
                        ));
                        continue;
                    }
                    let problem = validate_finding(&finding.to_json(), &context);
                    let rule = match problem {
                        FindingProblem::Ok(rule) => rule,
                        FindingProblem::Problem { reason, detail } => {
                            record(format!(
                                "dropped ({}): {} — {}",
                                reason.as_str(),
                                if finding.title.is_empty() {
                                    "(no title)"
                                } else {
                                    &finding.title
                                },
                                detail
                            ));
                            continue;
                        }
                    };
                    let Some(created) = filed.get(&key) else {
                        record(format!(
                            "failed: no issue was created for “{}”",
                            finding.title
                        ));
                        if error.is_none() {
                            error = Some(format!(
                                "the issue-creation tool recorded no filing for “{}”",
                                finding.title
                            ));
                        }
                        continue;
                    };
                    claimed.insert(key);
                    record(format!(
                        "admissible rule {} {} · {}: {}",
                        rule.id, rule.level, rule.chapter, created.title
                    ));
                    record(format!("filed #{} {}", created.number, created.url));
                }
                for (key, created) in &filed {
                    if claimed.contains(key) {
                        continue;
                    }
                    record(format!(
                        "filed #{} {} “{}”",
                        created.number, created.url, created.title
                    ));
                }
            }
        }
        if no_http_surface && filed.is_empty() {
            record("no HTTP API surface detected".to_string());
            self.finish_cycle(
                cycle_id,
                None,
                Some(
                    "no HTTP API surface detected; the peer surveyed the checkout and found none."
                        .to_string(),
                ),
            );
            return;
        }
        if !filed.is_empty() || !lock(&self.inner).state.issues.is_empty() {
            match self.read_forge_within_deadline().await {
                Ok(issues) => self.apply_read(issues),
                Err(failure) => record(format!("could not re-read the forge: {failure}")),
            }
        }
        // A filing that failed because the forge ran out of time is latency,
        // not a fault: the request was still in flight, the next cycle files
        // again, and keeping the reason would raise an error notification that
        // returns as a new board issue for the forge already behind. A tool
        // error that names no latency still spends the cycle's reason.
        let error = match error {
            Some(detail) if is_forge_read_latency(&detail) => {
                record("the forge is slow: the next cycle files again".to_string());
                None
            }
            other => other,
        };
        self.finish_cycle(cycle_id, error, None);
    }

    fn filed_issues(
        &self,
        directory: &Path,
        error: &mut Option<String>,
        record: &dyn Fn(String),
    ) -> HashMap<String, FiledIssue> {
        let mut filed = HashMap::new();
        let path = directory.join("tool-log.jsonl");
        for entry in super::mcp_optimizer::read_tool_log(&path) {
            if entry.get("tool").and_then(Value::as_str) != Some("issue_create") {
                continue;
            }
            let number = tool_value_number(entry.get("value"), "number");
            let title = tool_value_string(entry.get("value"), "title");
            let url = tool_value_string(entry.get("value"), "url");
            if entry.get("ok").and_then(Value::as_bool) == Some(true)
                && number.is_some()
                && title.is_some()
            {
                let number = number.unwrap_or(0);
                let title = title.unwrap_or_default();
                filed.insert(
                    crate::forge::normalize_issue_title(&title),
                    FiledIssue {
                        number,
                        url: url.unwrap_or_default(),
                        title,
                    },
                );
                continue;
            }
            let detail = entry
                .get("error")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .unwrap_or("the issue-creation tool failed")
                .to_string();
            if error.is_none() {
                *error = Some(detail.clone());
            }
            record(format!("failed: {detail}"));
        }
        filed
    }

    fn fail_cycle(&self, cycle_id: &str, detail: &str) {
        let (directory, first_line) = {
            let mut inner = lock(&self.inner);
            let Some(active) = inner.active.as_mut() else {
                return;
            };
            if active.cycle_id != cycle_id || active.finished {
                return;
            }
            active.finished = true;
            let first = active.first_line.clone();
            if let Some(peer) = Some(Arc::clone(&active.peer)) {
                peer.close();
            }
            (active.directory.clone(), first)
        };
        let error = first_line.unwrap_or_else(|| detail.to_string());
        self.record_activity_line(cycle_id, &format!("failed: {error}"));
        let now = self.now();
        {
            let mut inner = lock(&self.inner);
            if inner
                .active
                .as_ref()
                .is_some_and(|active| active.cycle_id == cycle_id)
            {
                inner.active = None;
            }
            inner.cycling = false;
            inner.starting = false;
            if let Some(claim) = inner.cycle_claim.take() {
                claim.release();
            }
            if inner.stopping {
                return;
            }
            inner.state.lifecycle = Lifecycle::Idle;
            inner.state.last_error = Some(error.clone());
            inner.state.notice = Some(format!("Audit failed: {error}"));
            inner.state.next_attempt_at = Some(iso_from_millis(now + self.sync_ms as i64));
        }
        let _ = directory;
        self.publish();
        self.settled.notify_one();
        if lock(&self.inner).draining {
            if let Some(worker) = self.self_arc() {
                tokio::spawn(async move {
                    worker.stop().await;
                });
            }
        }
    }

    fn finish_cycle(&self, cycle_id: &str, error: Option<String>, notice: Option<String>) {
        let now = self.now();
        let cadence_at = self.cadence_ready_at(now);
        let cooldown_at = iso_from_millis(now + self.sync_ms as i64);
        {
            let mut inner = lock(&self.inner);
            if inner
                .active
                .as_ref()
                .is_some_and(|active| active.cycle_id == cycle_id)
            {
                inner.active = None;
            }
            inner.cycling = false;
            inner.starting = false;
            if let Some(claim) = inner.cycle_claim.take() {
                claim.release();
            }
            if inner.stopping {
                return;
            }
            inner.state.lifecycle = Lifecycle::Idle;
            inner.state.last_error = error.clone();
            if let Some(notice) = notice {
                inner.state.notice = Some(notice);
            } else if let Some(error) = &error {
                inner.state.notice = Some(format!("API Standards cycle failed: {error}"));
            }
            inner.state.next_attempt_at = match (cadence_at, cooldown_at.as_str()) {
                (Some(cadence), cooldown) => {
                    if parse_iso_millis(&cadence) >= parse_iso_millis(cooldown) {
                        Some(cadence)
                    } else {
                        Some(cooldown.to_string())
                    }
                }
                (None, cooldown) => Some(cooldown.to_string()),
            };
        }
        self.publish();
        self.settled.notify_one();
        if lock(&self.inner).draining {
            if let Some(worker) = self.self_arc() {
                tokio::spawn(async move {
                    worker.stop().await;
                });
            }
        }
    }

    /// Stop: end the peer, keep the rows, limits, and last read.
    pub async fn stop(&self) {
        {
            let inner = lock(&self.inner);
            if inner.stopping {
                return;
            }
        }
        let stopped = {
            let mut inner = lock(&self.inner);
            inner.stopping = true;
            inner.active.take().map(|mut active| {
                active.finished = true;
                append_activity_line(&mut active.activity, "stopped", false);
                (
                    Arc::clone(&active.peer),
                    active.directory.clone(),
                    active.activity,
                )
            })
        };
        if let Some((peer, directory, activity)) = stopped {
            peer.close();
            let _ = write_activity(&directory, &activity);
        }
        {
            let mut inner = lock(&self.inner);
            inner.cycling = false;
            inner.starting = false;
            if let Some(claim) = inner.cycle_claim.take() {
                claim.release();
            }
            inner.state.enabled = false;
            inner.state.lifecycle = Lifecycle::Stopped;
            inner.state.next_attempt_at = None;
            inner.state.last_error = None;
            inner.state.notice = if inner.draining {
                Some("Drained: exited after its in-flight cycle.".to_string())
            } else {
                None
            };
            if let Some(lock) = inner.lock.take() {
                lock.release();
            }
        }
        self.publish();
        self.settled.notify_one();
    }

    pub async fn shutdown(&self) {
        self.stop().await;
    }
}

/* ------------------------------------------------------------------------ */
/* Activity callbacks without a second allocation                            */
/* ------------------------------------------------------------------------ */

trait WorkerHandle: Send + Sync {
    fn record_activity(&self, cycle_id: &str, entry: AcpActivity);
    fn record_stderr(&self, cycle_id: &str, text: &str);
}

impl WorkerHandle for Worker {
    fn record_activity(&self, cycle_id: &str, entry: AcpActivity) {
        let activity = {
            let mut inner = lock(&self.inner);
            inner.active.as_mut().and_then(|active| {
                if active.cycle_id != cycle_id || active.finished {
                    return None;
                }
                append_activity_line(&mut active.activity, &entry.text, entry.append);
                Some((active.directory.clone(), active.activity.clone()))
            })
        };
        if let Some((directory, activity)) = activity {
            let _ = write_activity(&directory, &activity);
        }
    }

    fn record_stderr(&self, cycle_id: &str, text: &str) {
        let mut inner = lock(&self.inner);
        let Some(active) = inner.active.as_mut() else {
            return;
        };
        if active.cycle_id != cycle_id || active.finished || active.first_line.is_some() {
            return;
        }
        let line = bounded_line(text);
        if !line.is_empty() {
            active.first_line = Some(line);
        }
    }
}

/* ------------------------------------------------------------------------ */
/* Small shared helpers                                                      */
/* ------------------------------------------------------------------------ */

#[derive(Clone, Debug)]
struct FiledIssue {
    number: i64,
    url: String,
    title: String,
}

fn newest_first(left: &IssueRow, right: &IssueRow) -> std::cmp::Ordering {
    match (
        parse_iso_millis(&left.created_at),
        parse_iso_millis(&right.created_at),
    ) {
        (Some(left_at), Some(right_at)) if left_at != right_at => right_at.cmp(&left_at),
        _ => right.number.cmp(&left.number),
    }
}

pub fn limit_label(value: Option<i64>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "unlimited".to_string())
}

fn bounded_line(text: &str) -> String {
    let line = text
        .split('\n')
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if line.chars().count() <= FIRST_LINE_MAX {
        line.to_string()
    } else {
        let mut bounded: String = line.chars().take(FIRST_LINE_MAX - 1).collect();
        bounded.push('…');
        bounded
    }
}

fn tool_value_number(value: Option<&Value>, field: &str) -> Option<i64> {
    let record = value?.as_object()?;
    record
        .get(field)
        .and_then(Value::as_i64)
        .filter(|number| *number > 0)
}

fn tool_value_string(value: Option<&Value>, field: &str) -> Option<String> {
    value?.as_object()?.get(field)?.as_str().map(str::to_string)
}

const RATE_LIMIT_PATTERNS: [&str; 5] = [
    "rate limit exceeded",
    "secondary rate limit",
    "abuse detection",
    "too many requests",
    "http 429",
];

pub fn is_forge_rate_limited(text: &str) -> bool {
    let message = text.to_ascii_lowercase();
    RATE_LIMIT_PATTERNS
        .iter()
        .any(|pattern| message.contains(pattern))
}

/* ------------------------------------------------------------------------ */
/* CLI                                                                       */
/* ------------------------------------------------------------------------ */

fn parse_arguments(invocation: &WorkerInvocation) -> Option<(PathBuf, PathBuf, Option<u64>, bool)> {
    let repo_dir =
        (!invocation.repo_dir.as_os_str().is_empty()).then(|| invocation.repo_dir.clone())?;
    let state_dir =
        (!invocation.state_dir.as_os_str().is_empty()).then(|| invocation.state_dir.clone())?;
    let mut sync_ms = None;
    let mut once = false;
    let mut index = 0;
    while index < invocation.rest.len() {
        let argument = invocation.rest[index].as_str();
        if argument == "--sync" {
            let value = invocation.rest.get(index + 1)?;
            index += 2;
            match value.parse::<u64>() {
                Ok(parsed) if parsed >= 1000 => sync_ms = Some(parsed),
                Ok(_) => {}
                Err(_) => return None,
            }
            continue;
        }
        if argument == "--once" {
            once = true;
            index += 1;
            continue;
        }
        index += 1;
    }
    Some((absolute(&repo_dir), absolute(&state_dir), sync_ms, once))
}

/// Runs one API Standards worker until Stop or drain.
pub async fn run(invocation: &WorkerInvocation) -> anyhow::Result<()> {
    let Some((repo_dir, state_dir, sync_ms, once)) = parse_arguments(invocation) else {
        eprintln!(
            "usage: devboard worker api-standards --repo <checkout> --state-dir <dir> [--sync <ms>] [--once]"
        );
        std::process::exit(2);
    };
    let environment = crate::forge::process_environment();
    let repository =
        crate::forge::origin_repository_with(&repo_dir, &environment).unwrap_or_default();
    if repository.is_empty() {
        eprintln!("api-standards worker: the checkout's origin does not name a repository");
        std::process::exit(2);
    }
    let harness_version = crate::version::worker_harness_version();
    if live_lock_owner(&versioned_lock_path(
        &lock_path(&repo_dir),
        harness_version.as_deref(),
    ))
    .is_some()
    {
        eprintln!(
            "api-standards worker: this checkout already has a live api-standards agent for this version"
        );
        std::process::exit(0);
    }
    let mut options = WorkerOptions::new(&repo_dir, &state_dir);
    options.harness_version = harness_version;
    options.sync_ms = sync_ms;
    options.manual_cycles = once;
    options.log = Some(Arc::new(|line: String| eprintln!("api-standards: {line}")));
    let worker = Worker::new(options);
    if !worker.start(&repository) {
        std::process::exit(0);
    }
    if once {
        // One cycle, settled before the process exits: `request.json` and the
        // filed issues are on disk when `--once` returns.
        worker.run_once().await;
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(worker.cycle_timeout_ms() + 10_000);
        while !worker.is_settled() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        worker.shutdown().await;
        return Ok(());
    }
    let mut ticker = tokio::time::interval(Duration::from_millis(worker.tick_ms()));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                worker.run_once().await;
            }
            _ = shutdown_signal() => {
                eprintln!("api-standards: received a shutdown signal");
                worker.shutdown().await;
                return Ok(());
            }
        }
        if worker.is_stopped() {
            return Ok(());
        }
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/* ------------------------------------------------------------------------ */
/* Preflight                                                                 */
/* ------------------------------------------------------------------------ */

#[derive(Clone)]
pub struct PreflightOptions {
    pub repo_dir: PathBuf,
    pub state_dir: PathBuf,
    pub environment: HashMap<String, String>,
    pub config: Config,
    pub origin: Option<ForgeRemote>,
    pub run: Option<
        Arc<
            dyn Fn(Vec<String>) -> Pin<Box<dyn Future<Output = crate::forge::ExecResult> + Send>>
                + Send
                + Sync,
        >,
    >,
    pub gitea_transport: Option<crate::forge::Transport>,
}

impl Default for PreflightOptions {
    fn default() -> Self {
        Self {
            repo_dir: PathBuf::new(),
            state_dir: PathBuf::new(),
            environment: crate::forge::process_environment(),
            config: Config::default(),
            origin: None,
            run: None,
            gitea_transport: None,
        }
    }
}

fn first_line(text: &str) -> Option<String> {
    text.split('\n')
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn inside(root: &Path, path: &Path) -> bool {
    let root = absolute(root);
    let path = absolute(path);
    let relative = path.strip_prefix(&root).ok();
    match relative {
        None => false,
        Some(local) => {
            let text = local.to_string_lossy();
            !text.is_empty() && !text.starts_with("..")
        }
    }
}

/// Everything Start proves before it spawns the worker.
pub async fn preflight_api_standards(options: &PreflightOptions) -> Result<String, String> {
    let environment = &options.environment;
    let config = &options.config;
    let root = absolute(&options.repo_dir);

    if let Err(detail) = read_rest_skill(&root, config) {
        return Err(format!(
            "missing prerequisite: the REST skill is unusable: {detail}"
        ));
    }
    if !inside(&options.repo_dir, &options.state_dir) {
        return Err(format!(
            "STATE_DIR {} is not inside REPO_DIR {}; the api-standards worker keeps its state beside the checkout",
            absolute(&options.state_dir).display(),
            root.display()
        ));
    }
    let remote = options
        .origin
        .clone()
        .or_else(|| crate::forge::origin_forge_with(&root, environment));
    let Some(remote) = remote else {
        return Err("the checkout's origin does not name a supported repository".to_string());
    };
    if remote.forge == Forge::GitLab {
        return Err(format!(
            "the API Standards agent supports a GitHub or Gitea origin, not a GitLab one: {}",
            remote.host
        ));
    }
    let repository = remote.project.clone();
    if remote.forge == Forge::Gitea {
        return preflight_gitea(options, &remote, &repository).await;
    }
    type RunFn = dyn Fn(Vec<String>) -> Pin<Box<dyn Future<Output = crate::forge::ExecResult> + Send>>
        + Send
        + Sync;
    let run: Arc<RunFn> = match options.run.clone() {
        Some(run) => run,
        None => {
            let environment = crate::forge::github_command_environment(
                &crate::forge::default_exec(),
                environment,
                &root,
                &remote.host,
                &remote.project,
                RequiredAccess::Write,
            )
            .await
            .map_err(|message| format!("missing prerequisite: {message}"))?;
            let exec = crate::forge::default_exec();
            Arc::new(move |argv: Vec<String>| {
                let exec = exec.clone();
                let environment = environment.clone();
                Box::pin(async move {
                    exec(
                        "gh".to_string(),
                        argv,
                        crate::forge::ExecOptions {
                            env: environment,
                            ..Default::default()
                        },
                    )
                    .await
                })
            })
        }
    };
    let permission = run(vec![
        "api".to_string(),
        format!("repos/{repository}"),
        "--jq".to_string(),
        ".permissions.push".to_string(),
    ])
    .await;
    if permission.code != 0 || permission.stdout.trim() != "true" {
        let detail = first_line(&permission.stderr)
            .or_else(|| first_line(&permission.stdout))
            .unwrap_or_else(|| format!("gh exited with code {}", permission.code));
        return Err(format!(
            "missing prerequisite: 'gh api repos/{repository} --jq .permissions.push' did not return true: {detail}"
        ));
    }
    let label = run(vec![
        "api".to_string(),
        format!("repos/{repository}/labels/{API_STANDARDS_LABEL}"),
        "--jq".to_string(),
        ".name".to_string(),
    ])
    .await;
    if label.code != 0 || label.stdout.trim() != API_STANDARDS_LABEL {
        let created = run(vec![
            "label".to_string(),
            "create".to_string(),
            API_STANDARDS_LABEL.to_string(),
            "--repo".to_string(),
            repository.clone(),
            "--color".to_string(),
            LABEL_COLOR.to_string(),
            "--description".to_string(),
            LABEL_DESCRIPTION.to_string(),
            "--force".to_string(),
        ])
        .await;
        if created.code != 0 {
            return Err(format!(
                "missing prerequisite: the \"{API_STANDARDS_LABEL}\" label could not be created in {repository}: {}",
                first_line(&created.stderr).unwrap_or_else(|| format!("gh exited with code {}", created.code))
            ));
        }
    }
    Ok(repository)
}

async fn preflight_gitea(
    options: &PreflightOptions,
    remote: &ForgeRemote,
    repository: &str,
) -> Result<String, String> {
    let Some(base_url) = crate::forge::gitea_base_url(Some(remote), &options.environment) else {
        return Err("missing prerequisite: the Gitea address is not configured \
             (set DEVBOARD_GITEA_URL or use an HTTP(S) origin)"
            .to_string());
    };
    let Some(token) = crate::forge::configured_gitea_token(&options.environment) else {
        return Err("missing prerequisite: GITEA_TOKEN is not set".to_string());
    };
    let transport = options
        .gitea_transport
        .clone()
        .unwrap_or_else(|| crate::forge::default_transport(30_000));
    let target = crate::forge::GiteaTarget {
        base_url: base_url.clone(),
        project: repository.to_string(),
        token: Some(token),
    };
    let call_options = crate::forge::GiteaCallOptions::default();
    let document = crate::forge::gitea_repository(&target, &transport, &call_options)
        .await
        .map_err(|error| {
            format!(
                "missing prerequisite: the Gitea repository {repository} could not be read: {}",
                error.message
            )
        })?;
    let writable = document
        .permissions()
        .and_then(Value::as_object)
        .map(|permissions| {
            permissions.get("push").and_then(Value::as_bool) == Some(true)
                || permissions.get("admin").and_then(Value::as_bool) == Some(true)
        })
        .unwrap_or(false);
    if !writable {
        return Err(format!(
            "missing prerequisite: the Gitea token cannot write to {repository} on {base_url}"
        ));
    }
    let labels = crate::forge::gitea_labels(&target, &transport, &call_options)
        .await
        .map_err(|error| {
            format!(
                "missing prerequisite: the Gitea repository {repository} could not be read: {}",
                error.message
            )
        })?;
    if !labels.iter().any(|label| label.name == API_STANDARDS_LABEL) {
        match crate::forge::gitea_create_label(
            &target,
            API_STANDARDS_LABEL,
            LABEL_COLOR,
            LABEL_DESCRIPTION,
            &transport,
            &call_options,
        )
        .await
        {
            Ok(_) => {}
            Err(error) => {
                let after = crate::forge::gitea_labels(&target, &transport, &call_options).await;
                let present = after
                    .map(|labels| labels.iter().any(|label| label.name == API_STANDARDS_LABEL))
                    .unwrap_or(false);
                if !present {
                    return Err(format!(
                        "missing prerequisite: the \"{API_STANDARDS_LABEL}\" label could not be created in {repository}: {}",
                        error.message
                    ));
                }
            }
        }
    }
    Ok(repository.to_string())
}

#[cfg(test)]
mod length_tests {
    use super::*;

    fn title_problem(title: &str) -> String {
        let rules: Vec<RestRule> = Vec::new();
        let sources: HashMap<String, String> = HashMap::new();
        let context = FindingContext {
            rules: &rules,
            sources: &sources,
            repo_dir: Path::new("."),
        };
        match validate_finding(&json!({"title": title}), &context) {
            FindingProblem::Problem { detail, .. } => detail,
            FindingProblem::Ok(_) => String::new(),
        }
    }

    #[test]
    fn the_finding_title_cap_counts_code_points() {
        let emoji_at_cap = "😀".repeat(TITLE_MAX);
        assert_eq!(emoji_at_cap.chars().count(), TITLE_MAX);
        assert!(!title_problem(&emoji_at_cap).contains("title must be"));
        let emoji_over = "😀".repeat(TITLE_MAX + 1);
        assert!(title_problem(&emoji_over).contains("title must be"));
        let plain_at_cap = "a".repeat(TITLE_MAX);
        assert!(!title_problem(&plain_at_cap).contains("title must be"));
        let plain_over = "a".repeat(TITLE_MAX + 1);
        assert!(title_problem(&plain_over).contains("title must be"));
    }
}

#[cfg(test)]
mod detection_tests {
    use super::*;

    #[test]
    fn route_parameters_are_normalized() {
        assert_eq!(normalize_route_path("/items/:id"), "/items/{id}");
        assert_eq!(normalize_route_path("/items/{item_id}"), "/items/{item_id}");
        assert_eq!(normalize_route_path("items"), "/items");
        assert_eq!(normalize_route_path("/"), "/");
        assert_eq!(normalize_route_path("/a/:id/b/:name"), "/a/{id}/b/{name}");
    }

    #[test]
    fn yaml_openapi_paths_carry_the_declared_methods() {
        let document = concat!(
            "openapi: 3.0.0\n",
            "paths:\n",
            "  /items:\n",
            "    get:\n",
            "      responses: {}\n",
            "    post:\n",
            "      responses: {}\n",
            "  /items/{item_id}:\n",
            "    get:\n",
            "      responses: {}\n",
            "components:\n",
            "  schemas: {}\n",
        );
        let routes = yaml_specification_routes("openapi.yaml", document);
        let table: Vec<(&str, Vec<&str>, usize)> = routes
            .iter()
            .map(|route| {
                (
                    route.path.as_str(),
                    route.methods.iter().map(String::as_str).collect(),
                    route.line,
                )
            })
            .collect();
        assert_eq!(
            table,
            vec![
                ("/items", vec!["GET", "POST"], 3),
                ("/items/{item_id}", vec!["GET"], 8),
            ]
        );
    }

    #[test]
    fn json_openapi_paths_carry_the_declared_methods() {
        let document = concat!(
            "{\"openapi\":\"3.0.0\",\"paths\":{",
            "\"/items\":{\"get\":{},\"post\":{}},",
            "\"/items/{item_id}\":{\"get\":{}}}}\n",
        );
        let routes = specification_routes("openapi.json", document);
        let table: Vec<(&str, Vec<&str>)> = routes
            .iter()
            .map(|route| {
                (
                    route.path.as_str(),
                    route.methods.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            table,
            vec![
                ("/items", vec!["GET", "POST"]),
                ("/items/{item_id}", vec!["GET"]),
            ]
        );
    }

    #[test]
    fn manifests_name_the_web_frameworks_they_depend_on() {
        let package = package_frameworks(
            "{\"dependencies\":{\"express\":\"^5\"},\"devDependencies\":{\"fastify\":\"^5\"}}",
        );
        assert_eq!(package, ["express", "fastify"]);
        assert_eq!(
            manifest_frameworks(Path::new("pyproject.toml"), "dependencies = [\"fastapi\"]"),
            ["fastapi"]
        );
        assert_eq!(
            manifest_frameworks(
                Path::new("Cargo.toml"),
                "[dependencies]\naxum.workspace = true\n"
            ),
            ["axum"]
        );
    }

    #[test]
    fn source_roots_collapse_a_nested_tree() {
        let nested = [
            AuditFile {
                path: "src/http.rs".to_string(),
                lines: 1,
                text: String::new(),
            },
            AuditFile {
                path: "src/workers/api_standards.rs".to_string(),
                lines: 1,
                text: String::new(),
            },
        ];
        assert_eq!(source_roots(&nested), ["src"]);
        let at_root = [
            AuditFile {
                path: "server.ts".to_string(),
                lines: 1,
                text: String::new(),
            },
            AuditFile {
                path: "app/main.py".to_string(),
                lines: 1,
                text: String::new(),
            },
        ];
        assert_eq!(source_roots(&at_root), ["."]);
        let siblings = [
            AuditFile {
                path: "app/main.py".to_string(),
                lines: 1,
                text: String::new(),
            },
            AuditFile {
                path: "lib/server.py".to_string(),
                lines: 1,
                text: String::new(),
            },
        ];
        assert_eq!(source_roots(&siblings), ["app", "lib"]);
    }

    #[test]
    fn evidence_paths_are_repository_relative() {
        assert!(evidence_path(Path::new("."), "/etc/hostname")
            .expect_err("an absolute path")
            .contains("repository-relative"));
        assert!(evidence_path(Path::new("."), "../outside.txt")
            .expect_err("an escaping path")
            .contains("repository-relative"));
        assert!(evidence_path(Path::new("."), "")
            .expect_err("an empty path")
            .contains("names no path"));
    }
}

#[cfg(test)]
mod findings_tests {
    //! One undecided entry must not discard the rest of the peer's answer: the
    //! cycle would then read as a silent no-answer cycle with no proof of the
    //! rule it filed.

    use super::*;

    fn answer_directory(label: &str, document: &Value) -> PathBuf {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("findings-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("a cycle directory");
        std::fs::write(findings_path(&directory), document.to_string())
            .expect("a findings document");
        directory
    }

    fn filed_entry() -> Value {
        json!({
            "title": "List endpoints return a bare array",
            "ruleId": "101",
            "level": "SHOULD",
            "chapter": "Filtering",
            "directive": "Filtered collections SHOULD be wrapped in an object",
            "endpoints": [{ "method": "GET", "path": "/items" }],
            "evidence": [{ "path": "src/server.ts", "lines": "1-2", "quote": "app.get('/items'" }],
            "proposedChange": "Return an envelope",
            "acceptanceCriteria": ["GET /items returns an object"],
            "decision": "filed",
            "issueNumber": 12,
            "issueUrl": "https://forge/dsdenes/devboard/issues/12"
        })
    }

    #[test]
    fn an_entry_without_a_decision_keeps_the_rest_of_the_answer() {
        let directory = answer_directory(
            "undecided",
            &json!({
                "version": 1,
                "findings": [
                    filed_entry(),
                    { "title": "An undecided candidate", "reason": "no-room" }
                ]
            }),
        );
        let answer = read_findings(&directory).expect("the answer is not discarded");
        assert_eq!(answer.findings.len(), 1);
        assert_eq!(
            answer.findings[0].title,
            "List endpoints return a bare array"
        );
        assert_eq!(answer.findings[0].decision, "filed");
        assert_eq!(answer.findings[0].issue_number, Some(12));
        assert_eq!(answer.undecided, vec!["An undecided candidate".to_string()]);
    }

    #[test]
    fn a_document_without_findings_is_no_answer() {
        let directory = answer_directory("no-findings", &json!({ "version": 1 }));
        assert_eq!(read_findings(&directory), None);
    }
}

#[cfg(test)]
mod tick_bounds {
    //! The worker's control tick is a housekeeping cadence: at most four
    //! observations a second, never a busy loop.

    #[test]
    fn the_control_tick_is_at_least_250_ms() {
        // Read through a binding so the guard runs at test time: the point is
        // that a later edit to the constant cannot quietly restore a 100 ms
        // poll.
        let tick = super::TICK_MS;
        assert!(tick >= 250, "the control tick is {tick} ms");
    }
}

#[cfg(test)]
mod peer_tests {
    //! The shared peer seam belongs to four audit families. These tests hold
    //! its two invariants: the slot names the family that asked for the peer,
    //! and the slot returns to the pool when that peer ends.

    use super::*;
    use crate::resources::{Governor, GovernorOptions, MemoryReader};

    struct FlatMemory;

    impl MemoryReader for FlatMemory {
        fn total_mb(&self) -> Result<u64, String> {
            Ok(65_536)
        }

        fn available_mb(&self) -> Option<u64> {
            Some(60_000)
        }

        fn cpu_count(&self) -> u32 {
            8
        }
    }

    fn test_root(label: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("peer-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a test root");
        root
    }

    fn slot_files(state_dir: &Path) -> usize {
        std::fs::read_dir(state_dir.join("resources").join("slots"))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }

    fn options(starter: &str, cwd: &Path) -> PeerOptions {
        PeerOptions {
            command: "/bin/true".to_string(),
            cwd: cwd.to_path_buf(),
            env: HashMap::new(),
            starter: starter.to_string(),
            callbacks: PeerCallbacks::default(),
        }
    }

    #[test]
    fn the_shared_seam_records_the_family_that_asked_for_the_peer() {
        // A literal in the seam labeled every audit family's slot "API
        // Standards", so a deferral credited one family for another's peers.
        let dead_code = options("Dead Code", Path::new("/"));
        assert_eq!(connection_options(&dead_code).starter, "Dead Code");
        let naming = options("Consistent Naming", Path::new("/"));
        assert_eq!(connection_options(&naming).starter, "Consistent Naming");
    }

    #[tokio::test]
    async fn an_ended_peer_returns_its_slot_while_its_pump_still_waits() {
        // The pump used to own a strong connection handle while the connection
        // owned the event sender: the pump could never see the channel close,
        // and the slot stayed on disk after every cycle. Four finished
        // dead-code cycles filled the cap.
        let root = test_root("slot-release");
        let state = root.join("state");
        let governor = Governor::new(
            &state,
            GovernorOptions::in_memory(
                Arc::new(FlatMemory),
                std::collections::BTreeMap::from([(
                    "DEVBOARD_MAX_AGENT_PEERS".to_string(),
                    "2".to_string(),
                )]),
            ),
        );
        let slot = governor
            .try_acquire("peer", "Dead Code", "omp acp (test)")
            .expect("a free slot");
        assert_eq!(slot_files(&state), 1);
        let (connection, events) = AcpConnection::connect(
            AcpConnectionOptions::new("/bin/true", root.to_string_lossy())
                .with_starter("Dead Code")
                .with_permit(slot),
        )
        .await
        .expect("a peer");
        let connection = Arc::new(connection);
        spawn_event_pump(
            Arc::downgrade(&connection),
            events,
            PeerCallbacks::default(),
        );
        drop(connection);
        assert_eq!(
            slot_files(&state),
            0,
            "the ended peer still holds a cap slot"
        );
    }
}
