//! Discover Mode: the project sheet, glossary, skills, and pull-request crawl.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use time::format_description::FormatItem;
use time::macros::format_description;
use time::OffsetDateTime;

use crate::acp::{AcpId, AcpQuestion};
use crate::app::{App, Conn, StateSection};
use crate::codebase_setup;
use crate::command::Command;
use crate::detached_run::{DetachedPeer, DetachedPeerOptions, DetachedRunOutcome};
use crate::skill_frontmatter;

/// One of the eight Discover agents, in sidebar order.
#[derive(Clone, Copy, Debug)]
pub struct AgentDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub command: &'static str,
    pub prompt_file: &'static str,
    pub skill: Option<&'static str>,
    pub glossary: bool,
}

pub const DISCOVER_AGENTS: &[AgentDescriptor] = &[
    AgentDescriptor {
        id: "sheet",
        label: "Data Sheet",
        command: "/discover-sheet",
        prompt_file: "discover-sheet.md",
        skill: None,
        glossary: false,
    },
    AgentDescriptor {
        id: "discover-testing-strategy",
        label: "Testing Strategy",
        command: "/discover-testing-strategy",
        prompt_file: "discover-testing-strategy.md",
        skill: Some("discover-testing-strategy"),
        glossary: false,
    },
    AgentDescriptor {
        id: "discover-naming-conventions",
        label: "Naming Conventions",
        command: "/discover-naming-conventions",
        prompt_file: "discover-naming-conventions.md",
        skill: Some("discover-naming-conventions"),
        glossary: false,
    },
    AgentDescriptor {
        id: "discover-coding-conventions",
        label: "Coding Conventions",
        command: "/discover-coding-conventions",
        prompt_file: "discover-coding-conventions.md",
        skill: Some("discover-coding-conventions"),
        glossary: false,
    },
    AgentDescriptor {
        id: "discover-architecture-boundaries",
        label: "Architecture & Boundaries",
        command: "/discover-architecture-boundaries",
        prompt_file: "discover-architecture-boundaries.md",
        skill: Some("discover-architecture-boundaries"),
        glossary: false,
    },
    AgentDescriptor {
        id: "discover-glossary",
        label: "Glossary Agent",
        command: "/discover-glossary",
        prompt_file: "discover-glossary.md",
        skill: Some("discover-glossary"),
        glossary: true,
    },
    AgentDescriptor {
        id: "discover-pr-style",
        label: "PR Style",
        command: "/discover-pr-style",
        prompt_file: "pr-style.md",
        skill: Some("pr-style-profile"),
        glossary: false,
    },
    AgentDescriptor {
        id: "discover-pr-knowledge",
        label: "PR Comment Knowledge",
        command: "/discover-pr-knowledge",
        prompt_file: "devboard-collect-pr-knowledge.md",
        skill: Some("pr-comment-knowledge"),
        glossary: false,
    },
];

/// The fixed Run all order: the sheet and glossary ground the skills that follow.
pub const DISCOVER_RUN_ORDER: &[&str] = &[
    "sheet",
    "discover-glossary",
    "discover-testing-strategy",
    "discover-naming-conventions",
    "discover-coding-conventions",
    "discover-architecture-boundaries",
    "discover-pr-style",
    "discover-pr-knowledge",
];

/// The longest skill description accepted, counted in characters.
pub const SKILL_DESCRIPTION_MAX_CHARS: usize = 1024;

/// The variable that names the Discover agent behind one peer. The MCP
/// staging tool reads it from its own environment, so a skill document the
/// agent does not own is refused in the agent's turn.
pub const DISCOVER_AGENT_ENV: &str = "DEVBOARD_DISCOVER_AGENT";

/// The seven project-local skills Discover publishes.
pub const DISCOVER_SKILLS: &[&str] = &[
    "discover-testing-strategy",
    "discover-naming-conventions",
    "discover-coding-conventions",
    "discover-architecture-boundaries",
    "discover-glossary",
    "pr-style-profile",
    "pr-comment-knowledge",
];

fn discover_agent(id: &str) -> Option<&'static AgentDescriptor> {
    DISCOVER_AGENTS
        .iter()
        .find(|descriptor| descriptor.id == id)
}

fn is_discover_skill(name: &str) -> bool {
    DISCOVER_SKILLS.contains(&name)
}

// ------------------------------------------------------------------ paths

fn codebase_root(repo_dir: &Path) -> PathBuf {
    repo_dir.join(".omp").join("codebase")
}

fn staging_root(repo_dir: &Path) -> PathBuf {
    codebase_root(repo_dir).join("staging")
}

fn staging_directory(repo_dir: &Path, run_id: &str) -> PathBuf {
    staging_root(repo_dir).join(run_id)
}

fn live_skills_root(repo_dir: &Path) -> PathBuf {
    repo_dir.join(".omp").join("skills")
}

fn baseline_path(repo_dir: &Path, name: &str) -> PathBuf {
    codebase_root(repo_dir)
        .join("skills")
        .join(name)
        .join("SKILL.md")
}

fn live_skill_path(repo_dir: &Path, name: &str) -> PathBuf {
    live_skills_root(repo_dir).join(name).join("SKILL.md")
}

fn glossary_path(repo_dir: &Path, context: &str) -> PathBuf {
    codebase_root(repo_dir)
        .join("glossary")
        .join(format!("{context}.glossary.yaml"))
}

fn significance_path(repo_dir: &Path) -> PathBuf {
    codebase_root(repo_dir).join("significance.json")
}

fn remove_staging(repo_dir: &Path, run_id: &str) {
    let _ = fs::remove_dir_all(staging_directory(repo_dir, run_id));
    remove_staging_root_if_empty(repo_dir);
}

/// Removes the staging a restored run left behind. The run is always restarted
/// with a fresh staging directory, so the interrupted one never outlives the
/// restore.
fn remove_interrupted_staging(staging_dir: &Path) {
    if staging_dir.as_os_str().is_empty() {
        return;
    }
    let _ = fs::remove_dir_all(staging_dir);
    if let Some(parent) = staging_dir.parent() {
        if let Ok(mut entries) = fs::read_dir(parent) {
            if entries.next().is_none() {
                let _ = fs::remove_dir(parent);
            }
        }
    }
}

fn remove_staging_root_if_empty(repo_dir: &Path) {
    let root = staging_root(repo_dir);
    if let Ok(mut entries) = fs::read_dir(&root) {
        if entries.next().is_none() {
            let _ = fs::remove_dir(&root);
        }
    }
}

// --------------------------------------------------------------- utility

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn iso_now() -> String {
    iso_time(OffsetDateTime::now_utc())
}

fn iso_time(time: OffsetDateTime) -> String {
    const FORMAT: &[FormatItem<'static>] =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");
    time.format(FORMAT)
        .unwrap_or_else(|_| "1970-01-01T00:00:00.000Z".to_string())
}

/// Parses one ISO 8601 timestamp into UTC milliseconds.
fn parse_iso_millis(text: &str) -> Option<i64> {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(\d{4})-(\d{2})-(\d{2})[Tt ](\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,9}))?(Z|z|[+-]\d{2}:\d{2})$",
        )
        .expect("an ISO timestamp")
    });
    let captures = PATTERN.captures(text.trim())?;
    let number = |index: usize| -> i64 {
        captures
            .get(index)
            .and_then(|capture| capture.as_str().parse().ok())
            .unwrap_or(0)
    };
    let mut year = number(1);
    let month = number(2);
    let day = number(3);
    let hour = number(4);
    let minute = number(5);
    let second = number(6);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let fraction = captures
        .get(7)
        .map(|capture| {
            let digits = capture.as_str();
            let mut padded = digits.to_string();
            while padded.len() < 3 {
                padded.push('0');
            }
            padded[..3].parse::<i64>().unwrap_or(0)
        })
        .unwrap_or(0);
    let zone = captures.get(8)?.as_str();
    let offset_minutes = if zone.eq_ignore_ascii_case("z") {
        0
    } else {
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let hours: i64 = zone.get(1..3)?.parse().ok()?;
        let minutes: i64 = zone.get(4..6)?.parse().ok()?;
        sign * (hours * 60 + minutes)
    };
    if month <= 2 {
        year -= 1;
    }
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_minutes * 60;
    Some(seconds * 1_000 + fraction)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn base36(mut value: u64) -> String {
    if value == 0 {
        return "0".to_string();
    }
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while value > 0 {
        out.push(DIGITS[(value % 36) as usize]);
        value /= 36;
    }
    out.iter().rev().map(|byte| *byte as char).collect()
}

/// The run id every Discover run names its staging directory with.
fn new_run_id() -> String {
    let random: u32 = rand::random();
    format!("run-{}-{:06x}", base36(now_millis()), random & 0x00ff_ffff)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

fn is_record(value: &Value) -> bool {
    value.is_object()
}

fn single_line(value: &str) -> bool {
    !value.contains('\n') && !value.contains('\r')
}

/// Sentence terminators, the way `[.!?](?=\s|$)` matches without lookahead.
fn sentence_terminators(text: &str) -> usize {
    let characters: Vec<char> = text.chars().collect();
    characters
        .iter()
        .enumerate()
        .filter(|(index, character)| {
            matches!(character, '.' | '!' | '?')
                && characters
                    .get(index + 1)
                    .map(|next| next.is_whitespace())
                    .unwrap_or(true)
        })
        .count()
}

fn secret_patterns() -> &'static Vec<Regex> {
    static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
            r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b",
            r"\bsk-[A-Za-z0-9_-]{16,}\b",
            r"\bAKIA[0-9A-Z]{16}\b",
            r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b",
            r":\/\/[^\s/@:]+:[^\s/@:]+@",
        ]
        .iter()
        .map(|pattern| Regex::new(pattern).expect("a secret pattern"))
        .collect()
    });
    &PATTERNS
}

fn has_secret(value: &str) -> bool {
    secret_patterns()
        .iter()
        .any(|pattern| pattern.is_match(value))
}

fn absolute_path_pattern() -> &'static Regex {
    static PATTERN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:/|[A-Za-z]:[\\/]|\\\\)").expect("an absolute path"));
    &PATTERN
}

fn is_absolute_path(value: &str) -> bool {
    absolute_path_pattern().is_match(value)
}

fn contains_absolute_host_path(text: &str) -> bool {
    if is_absolute_path(text) {
        return true;
    }
    static HOST_PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:^|[\s"'(=:])/(?:home|Users|etc|var|tmp|opt|usr|root|private)/[^\s]*"#)
            .expect("a host path")
    });
    // A drive path starts a token: `C:\` after prose or punctuation. A letter
    // that continues a word is a URL scheme, and `https://` carries the same
    // `s:/` this pattern would otherwise read as `C:/`.
    static DRIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^A-Za-z0-9+./-])[A-Za-z]:[\\/]").expect("a drive path")
    });
    static UNC: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?:^|[\s"'(=:])\\\\[^\s]+"#).expect("a UNC path"));
    let host = &*HOST_PATH;
    let drive = &*DRIVE;
    let unc = &*UNC;
    host.is_match(text) || drive.is_match(text) || unc.is_match(text)
}

fn invalid(path: &str, rule: impl AsRef<str>) -> String {
    format!("{path}: {}", rule.as_ref())
}

/// One bounded single-line string, refusing the shapes an artifact may not carry.
fn text_value(value: &Value, path: &str, max: usize) -> Result<String, String> {
    let Some(text) = value.as_str() else {
        return Err(invalid(path, "must be a string"));
    };
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid(path, "must not be empty"));
    }
    if !single_line(text) {
        return Err(invalid(path, "must be a single line"));
    }
    if text.chars().count() > max {
        return Err(invalid(path, format!("must be at most {max} characters")));
    }
    if is_absolute_path(text) {
        return Err(invalid(path, "must not be an absolute path"));
    }
    if text.starts_with("home/") || text.starts_with("Users/") {
        return Err(invalid(path, "must not carry an absolute host path"));
    }
    if text.contains(":\\") {
        return Err(invalid(path, "must not carry an absolute host path"));
    }
    if has_secret(text) {
        return Err(invalid(path, "must not carry a secret value"));
    }
    Ok(text.to_string())
}

fn evidence_list(value: &Value, path: &str) -> Result<Vec<String>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list of strings"));
    };
    let mut entries = std::collections::BTreeSet::new();
    for (index, entry) in items.iter().enumerate() {
        let entry_path = format!("{path}[{index}]");
        let text = text_value(entry, &entry_path, 160)?;
        if text.contains("://") {
            return Err(invalid(&entry_path, "must not be a URL"));
        }
        if text.split('/').any(|segment| segment == "..") {
            return Err(invalid(&entry_path, "must stay inside the host"));
        }
        entries.insert(text);
    }
    Ok(entries.into_iter().collect())
}

fn record_texts(value: &Value, path: &str) -> Result<Vec<String>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list of strings"));
    };
    if items.len() > 64 {
        return Err(invalid(path, "has too many entries"));
    }
    let mut entries = std::collections::BTreeSet::new();
    for (index, entry) in items.iter().enumerate() {
        entries.insert(text_value(entry, &format!("{path}[{index}]"), 160)?);
    }
    Ok(entries.into_iter().collect())
}

/// Fields one record may carry and the validators each requires.
type FieldValidator = fn(&Value, &str) -> Result<Value, String>;

/// Validates one record against its declared fields, refusing unknown keys.
fn record_fields(
    entry: &Value,
    path: &str,
    required: &[(&str, FieldValidator)],
    optional: &[(&str, FieldValidator)],
) -> Result<Map<String, Value>, String> {
    let Some(record) = entry.as_object() else {
        return Err(invalid(path, "must be an object"));
    };
    let known: HashSet<&str> = required
        .iter()
        .chain(optional.iter())
        .map(|(key, _)| *key)
        .collect();
    for key in record.keys() {
        if !known.contains(key.as_str()) {
            return Err(invalid(&format!("{path}.{key}"), "is not a declared field"));
        }
    }
    let mut result = Map::new();
    for (key, validate) in required {
        match record.get(*key) {
            Some(value) => {
                result.insert(key.to_string(), validate(value, &format!("{path}.{key}"))?);
            }
            None => return Err(invalid(&format!("{path}.{key}"), "is required")),
        }
    }
    for (key, validate) in optional {
        if let Some(value) = record.get(*key) {
            result.insert(key.to_string(), validate(value, &format!("{path}.{key}"))?);
        }
    }
    Ok(result)
}

fn plain_text(value: &Value, path: &str) -> Result<Value, String> {
    Ok(Value::String(text_value(value, path, 160)?))
}

fn plain_texts(value: &Value, path: &str) -> Result<Value, String> {
    Ok(Value::Array(
        record_texts(value, path)?
            .into_iter()
            .map(Value::String)
            .collect(),
    ))
}

// ------------------------------------------------------------------ leaves

#[derive(Clone, Copy)]
enum LeafKind {
    Text,
    Sentence,
    Texts,
    Routes,
    QualityGates,
    Enum(&'static [&'static str]),
}

const DEPLOYMENT_CLASSES: &[&str] = &[
    "package",
    "container",
    "static-site",
    "service",
    "cli",
    "library",
    "plugin",
    "none",
];
const BRANCH_MODELS: &[&str] = &["direct", "pull-request", "git-flow"];
const TEST_LEVELS: &[&str] = &["unit", "integration", "end-to-end", "contract", "other"];
const CONFIDENCES: &[&str] = &["observed", "declared", "inferred", "unknown"];

struct LeafBase {
    confidence: String,
    reason: Option<String>,
    evidence: Vec<Value>,
}

fn leaf_base(node: &Value, path: &str) -> Result<LeafBase, String> {
    let Some(record) = node.as_object() else {
        return Err(invalid(path, "must be a leaf object"));
    };
    let declared = record.get("confidence").and_then(Value::as_str);
    let Some(confidence) = declared else {
        return Err(invalid(
            &format!("{path}.confidence"),
            "must be observed, declared, inferred, or unknown",
        ));
    };
    if !CONFIDENCES.contains(&confidence) {
        return Err(invalid(
            &format!("{path}.confidence"),
            "must be observed, declared, inferred, or unknown",
        ));
    }
    if confidence == "unknown" {
        if !record.get("value").map(Value::is_null).unwrap_or(false) {
            return Err(invalid(
                &format!("{path}.value"),
                "must be null when confidence is unknown",
            ));
        }
        let evidence_empty = record
            .get("evidence")
            .and_then(Value::as_array)
            .map(|items| items.is_empty())
            .unwrap_or(false);
        if !evidence_empty {
            return Err(invalid(
                &format!("{path}.evidence"),
                "must be empty when confidence is unknown",
            ));
        }
        let Some(reason) = record.get("reason").and_then(Value::as_str) else {
            return Err(invalid(
                &format!("{path}.reason"),
                "must name why the value is unknown",
            ));
        };
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(invalid(
                &format!("{path}.reason"),
                "must name why the value is unknown",
            ));
        }
        if !single_line(reason) || reason.chars().count() > 200 {
            return Err(invalid(
                &format!("{path}.reason"),
                "must be one line of at most 200 characters",
            ));
        }
        if has_secret(reason) {
            return Err(invalid(
                &format!("{path}.reason"),
                "must not carry a secret value",
            ));
        }
        return Ok(LeafBase {
            confidence: "unknown".to_string(),
            reason: Some(reason.to_string()),
            evidence: Vec::new(),
        });
    }
    if record.contains_key("reason") {
        return Err(invalid(
            &format!("{path}.reason"),
            "is only allowed when confidence is unknown",
        ));
    }
    let Some(evidence) = record.get("evidence") else {
        return Err(invalid(
            &format!("{path}.evidence"),
            "must ground a non-unknown value",
        ));
    };
    let evidence = evidence_list(evidence, &format!("{path}.evidence"))?;
    if evidence.is_empty() {
        return Err(invalid(
            &format!("{path}.evidence"),
            "must ground a non-unknown value",
        ));
    }
    if evidence.len() > 32 {
        return Err(invalid(&format!("{path}.evidence"), "has too many entries"));
    }
    Ok(LeafBase {
        confidence: confidence.to_string(),
        reason: None,
        evidence: evidence.into_iter().map(Value::String).collect(),
    })
}

fn leaf_value(kind: LeafKind, node: &Value, path: &str) -> Result<Value, String> {
    let base = leaf_base(node, path)?;
    let unknown = base.confidence == "unknown";
    let raw = || node.get("value").cloned().unwrap_or(Value::Null);
    let value = if unknown {
        Value::Null
    } else {
        match kind {
            LeafKind::Text => Value::String(text_value(
                node.get("value").unwrap_or(&Value::Null),
                &format!("{path}.value"),
                160,
            )?),
            LeafKind::Sentence => Value::String(one_sentence(
                node.get("value").unwrap_or(&Value::Null),
                &format!("{path}.value"),
            )?),
            LeafKind::Texts => Value::Array(
                record_texts(
                    node.get("value").unwrap_or(&Value::Null),
                    &format!("{path}.value"),
                )?
                .into_iter()
                .map(Value::String)
                .collect(),
            ),
            LeafKind::Routes => Value::Array(
                route_texts(
                    node.get("value").unwrap_or(&Value::Null),
                    &format!("{path}.value"),
                )?
                .into_iter()
                .map(Value::String)
                .collect(),
            ),
            LeafKind::QualityGates => Value::Array(
                quality_gates(
                    node.get("value").unwrap_or(&Value::Null),
                    &format!("{path}.value"),
                )?
                .into_iter()
                .collect(),
            ),
            LeafKind::Enum(values) => {
                let value = raw();
                let text = value.as_str().unwrap_or_default();
                if !values.contains(&text) {
                    return Err(invalid(
                        &format!("{path}.value"),
                        format!("must be one of {}", values.join(", ")),
                    ));
                }
                Value::String(text.to_string())
            }
        }
    };
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    out.insert("confidence".to_string(), Value::String(base.confidence));
    if let Some(reason) = base.reason {
        out.insert("reason".to_string(), Value::String(reason));
    }
    out.insert("evidence".to_string(), Value::Array(base.evidence));
    Ok(Value::Object(out))
}

fn leaf_field(
    kind: LeafKind,
    node: Option<&Value>,
    section: &str,
    key: &str,
) -> Result<Value, String> {
    let path = format!("{section}.{key}");
    match node {
        Some(value) => leaf_value(kind, value, &path),
        None => Err(invalid(&path, "is required")),
    }
}

/// One HTTP route, optionally prefixed with its method.
fn route_text(value: &Value, path: &str) -> Result<String, String> {
    let Some(raw) = value.as_str() else {
        return Err(invalid(path, "must be a string"));
    };
    let text = raw.trim();
    if text.is_empty() {
        return Err(invalid(path, "must not be empty"));
    }
    if !single_line(text) {
        return Err(invalid(path, "must be a single line"));
    }
    if text.chars().count() > 160 {
        return Err(invalid(path, "must be at most 160 characters"));
    }
    if text.contains("://") {
        return Err(invalid(path, "must not be a URL"));
    }
    static METHOD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS|TRACE|CONNECT)\s+")
            .expect("a route method")
    });
    let method = &*METHOD;
    let route = method.replace(text, "");
    if route.starts_with('~') {
        return Err(invalid(path, "must not carry a home directory"));
    }
    if route.starts_with("//")
        || route.starts_with("\\\\")
        || Regex::new(r"^[A-Za-z]:[\\/]")
            .expect("a drive path")
            .is_match(&route)
    {
        return Err(invalid(path, "must not carry an absolute host path"));
    }
    static HOME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^/(?:home|Users)/[^/]+(?:/|$)").expect("a home path"));
    let home = &*HOME;
    if home.is_match(&route) {
        return Err(invalid(path, "must not carry an absolute host path"));
    }
    if route.split('/').any(|segment| segment == "..") {
        return Err(invalid(path, "must stay inside the host"));
    }
    if has_secret(text) {
        return Err(invalid(path, "must not carry a secret value"));
    }
    Ok(text.to_string())
}

fn route_texts(value: &Value, path: &str) -> Result<Vec<String>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list of strings"));
    };
    if items.len() > 64 {
        return Err(invalid(path, "has too many entries"));
    }
    let mut entries = std::collections::BTreeSet::new();
    for (index, entry) in items.iter().enumerate() {
        entries.insert(route_text(entry, &format!("{path}[{index}]"))?);
    }
    Ok(entries.into_iter().collect())
}

fn one_sentence(value: &Value, path: &str) -> Result<String, String> {
    let text = text_value(value, path, 240)?;
    let count = sentence_terminators(&text);
    if count != 1
        || !text
            .chars()
            .last()
            .map(|last| matches!(last, '.' | '!' | '?'))
            .unwrap_or(false)
    {
        return Err(invalid(path, "must be exactly one sentence"));
    }
    Ok(text)
}

fn quality_gates(value: &Value, path: &str) -> Result<Vec<Value>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list"));
    };
    if items.len() > 64 {
        return Err(invalid(path, "has too many entries"));
    }
    let mut gates: Vec<(String, Value)> = Vec::new();
    let mut seen = HashSet::new();
    for (index, entry) in items.iter().enumerate() {
        let entry_path = format!("{path}[{index}]");
        if entry.is_string() {
            return Err(invalid(
                &entry_path,
                "must be a {name, checks} record, not a string",
            ));
        }
        let fields = record_fields(
            entry,
            &entry_path,
            &[("name", plain_text), ("checks", plain_text)],
            &[],
        )?;
        let gate = Value::Object(fields);
        let name = gate
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !seen.insert(name.clone()) {
            return Err(invalid(&format!("{entry_path}.name"), "must be unique"));
        }
        gates.push((name, gate));
    }
    gates.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(gates.into_iter().map(|(_, gate)| gate).collect())
}

fn sorted_records(
    value: &Value,
    path: &str,
    validate: impl Fn(&Value, &str) -> Result<(String, Value), String>,
) -> Result<Value, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list"));
    };
    if items.len() > 64 {
        return Err(invalid(path, "has too many entries"));
    }
    let mut entries = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        entries.push(validate(entry, &format!("{path}[{index}]"))?);
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(Value::Array(
        entries.into_iter().map(|(_, entry)| entry).collect(),
    ))
}

fn context_entry(entry: &Value, path: &str) -> Result<(String, Value), String> {
    let fields = record_fields(
        entry,
        path,
        &[
            ("name", plain_text),
            ("path", plain_text),
            ("responsibility", plain_text),
            ("entryPoints", plain_texts),
        ],
        &[],
    )?;
    let name = fields
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((name, Value::Object(fields)))
}

fn environment_entry(entry: &Value, path: &str) -> Result<(String, Value), String> {
    let fields = record_fields(
        entry,
        path,
        &[("name", plain_text), ("purpose", plain_text)],
        &[],
    )?;
    let name = fields
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((name, Value::Object(fields)))
}

fn dependency_entry(entry: &Value, path: &str) -> Result<(String, Value), String> {
    let fields = record_fields(
        entry,
        path,
        &[("from", plain_text), ("to", plain_text)],
        &[],
    )?;
    let from = fields
        .get("from")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let to = fields
        .get("to")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((format!("{from}\u{0}{to}"), Value::Object(fields)))
}

fn level_entry(entry: &Value, path: &str) -> Result<(String, Value), String> {
    let fields = record_fields(
        entry,
        path,
        &[
            ("level", plain_text),
            ("tests", plain_text),
            ("paths", plain_texts),
            ("command", plain_text),
            ("fixtures", plain_texts),
        ],
        &[("happyPath", plain_text)],
    )?;
    let level = fields
        .get("level")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !TEST_LEVELS.contains(&level) {
        return Err(invalid(
            &format!("{path}.level"),
            format!("must be one of {}", TEST_LEVELS.join(", ")),
        ));
    }
    let tests = fields
        .get("tests")
        .and_then(Value::as_str)
        .and_then(|text| text.parse::<i64>().ok());
    let happy = fields
        .get("happyPath")
        .and_then(Value::as_str)
        .and_then(|text| text.parse::<i64>().ok());
    if let (Some(tests), Some(happy)) = (tests, happy) {
        if happy > tests {
            return Err(invalid(
                &format!("{path}.happyPath"),
                "must not exceed the level's test count",
            ));
        }
    }
    Ok((level.to_string(), Value::Object(fields)))
}

/// One exact count the sheet may carry: digits only, compared as a decimal string so a
/// count never overflows. An absent or non-string field is left to the schema's own check.
fn exact_count(value: Option<&Value>, path: &str) -> Result<Option<String>, String> {
    let Some(text) = value.and_then(Value::as_str) else {
        return Ok(None);
    };
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid(path, "must be an exact non-negative count"));
    }
    let trimmed = text.trim_start_matches('0');
    Ok(Some(if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }))
}

fn count_above(left: &str, right: &str) -> bool {
    (left.len(), left) > (right.len(), right)
}

/// Refuses a staged test level whose counts are not exact non-negative integers.
/// The published read path stays tolerant, so a sheet already on disk still renders.
fn staged_level_counts(sheet: &Value) -> Result<(), String> {
    let Some(entries) = sheet
        .get("testing")
        .and_then(|testing| testing.get("levels"))
        .and_then(|levels| levels.get("value"))
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    for (index, entry) in entries.iter().enumerate() {
        let path = format!("testing.levels[{index}]");
        let Some(tests) = exact_count(entry.get("tests"), &format!("{path}.tests"))? else {
            continue;
        };
        if let Some(happy) = exact_count(entry.get("happyPath"), &format!("{path}.happyPath"))? {
            if count_above(&happy, &tests) {
                return Err(invalid(
                    &format!("{path}.happyPath"),
                    "must not exceed the level's test count",
                ));
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- sheet

const DISCOVER_SHEET_SECTIONS: &[&str] = &[
    "definition",
    "stack",
    "deployment",
    "environments",
    "commands",
    "branching",
    "testing",
    "architecture",
    "ci",
    "runtime",
    "dependencyMap",
    "delivery",
];

const MANIFEST_COMMANDS: &[&str] = &[
    "install",
    "build",
    "test",
    "lint",
    "typecheck",
    "dev",
    "tryOut",
    "release",
];

fn section_record<'a>(raw: &'a Value, key: &str) -> Result<&'a Map<String, Value>, String> {
    match raw.get(key) {
        Some(Value::Object(section)) => Ok(section),
        _ => Err(invalid(key, "must be an object")),
    }
}

fn section_refuse_unknown(
    section: &Map<String, Value>,
    key: &str,
    known: &[&str],
) -> Result<(), String> {
    for field in section.keys() {
        if !known.contains(&field.as_str()) {
            return Err(invalid(
                &format!("{key}.{field}"),
                "is not a declared field",
            ));
        }
    }
    Ok(())
}

/// Validates one section of leaf fields, in the declared field order.
fn leaf_section(
    raw: &Value,
    key: &str,
    fields: &[(&str, LeafKind, bool)],
) -> Result<Map<String, Value>, String> {
    let section = section_record(raw, key)?;
    section_refuse_unknown(
        section,
        key,
        &fields.iter().map(|(name, _, _)| *name).collect::<Vec<_>>(),
    )?;
    let mut out = Map::new();
    for (name, kind, optional) in fields {
        match section.get(*name) {
            Some(value) => {
                out.insert(
                    name.to_string(),
                    leaf_value(*kind, value, &format!("{key}.{name}"))?,
                );
            }
            None => {
                if !optional {
                    return Err(invalid(&format!("{key}.{name}"), "is required"));
                }
            }
        }
    }
    Ok(out)
}

fn validate_dependency_edges(architecture: &Map<String, Value>) -> Result<(), String> {
    let Some(dependencies) = architecture.get("dependencies") else {
        return Ok(());
    };
    let unknown = dependencies
        .get("confidence")
        .and_then(Value::as_str)
        .map(|value| value == "unknown")
        .unwrap_or(false);
    if unknown {
        return Ok(());
    }
    let Some(contexts) = architecture.get("contexts") else {
        return Ok(());
    };
    let names: HashSet<String> = contexts
        .get("value")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let edges = dependencies
        .get("value")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut seen = HashSet::new();
    for (index, edge) in edges.iter().enumerate() {
        let (Some(from), Some(to)) = (
            edge.get("from").and_then(Value::as_str),
            edge.get("to").and_then(Value::as_str),
        ) else {
            return Err(invalid(
                &format!("architecture.dependencies.value[{index}]"),
                "must carry a from and a to context",
            ));
        };
        if from == to {
            return Err(invalid(
                &format!("architecture.dependencies.value[{index}].to"),
                "must differ from the source context",
            ));
        }
        for (field_name, name) in [("from", from), ("to", to)] {
            if !names.contains(name) {
                return Err(invalid(
                    &format!("architecture.dependencies.value[{index}].{field_name}"),
                    format!("must name a bounded context; \"{name}\" is not one"),
                ));
            }
        }
        if !seen.insert((from.to_string(), to.to_string())) {
            return Err(invalid(
                &format!("architecture.dependencies.value[{index}]"),
                format!("repeats the dependency {from} -> {to}"),
            ));
        }
    }
    Ok(())
}

/// Canonicalizes the staged sheet into the published shape.
pub fn normalize_sheet(raw: &Value, freshness: &Value) -> Result<Value, String> {
    if !is_record(raw) {
        return Err(invalid("sheet", "must be an object"));
    }
    let known: HashSet<&str> = std::iter::once("schemaVersion")
        .chain(DISCOVER_SHEET_SECTIONS.iter().copied())
        .collect();
    for key in raw
        .as_object()
        .map(|object| object.keys())
        .into_iter()
        .flatten()
    {
        if !known.contains(key.as_str()) {
            return Err(invalid(key, "is not a declared field"));
        }
    }
    if raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(invalid("schemaVersion", "must be 1"));
    }
    for section in DISCOVER_SHEET_SECTIONS {
        if raw.get(*section).is_none() {
            return Err(invalid(section, "is required"));
        }
    }

    let architecture = {
        let section = section_record(raw, "architecture")?;
        section_refuse_unknown(
            section,
            "architecture",
            &[
                "contexts",
                "dependencies",
                "dependencyDirection",
                "externalBoundaries",
                "sharedKernels",
            ],
        )?;
        let mut out = Map::new();
        for (name, kind, optional) in [
            ("contexts", LeafKind::Texts, false),
            ("dependencyDirection", LeafKind::Text, false),
            ("externalBoundaries", LeafKind::Texts, false),
            ("sharedKernels", LeafKind::Texts, false),
        ] {
            match section.get(name) {
                Some(node) if name == "contexts" => {
                    out.insert(
                        name.to_string(),
                        leaf_records_value(node, "architecture.contexts", context_entry)?,
                    );
                }
                Some(node) => {
                    out.insert(
                        name.to_string(),
                        leaf_value(kind, node, &format!("architecture.{name}"))?,
                    );
                }
                None if optional => {}
                None => return Err(invalid(&format!("architecture.{name}"), "is required")),
            }
        }
        if let Some(node) = section.get("dependencies") {
            out.insert(
                "dependencies".to_string(),
                leaf_records_value(node, "architecture.dependencies", dependency_entry)?,
            );
        }
        validate_dependency_edges(&out)?;
        out
    };

    let mut sheet = Map::new();
    sheet.insert("schemaVersion".to_string(), json!(1));
    sheet.insert("freshness".to_string(), freshness.clone());
    sheet.insert(
        "definition".to_string(),
        leaf_field(
            LeafKind::Sentence,
            raw.get("definition"),
            "definition",
            "definition",
        )
        .map_err(|error| error.replace("definition.definition", "definition"))?,
    );
    sheet.insert(
        "stack".to_string(),
        leaf_field(LeafKind::Texts, raw.get("stack"), "stack", "stack")
            .map_err(|error| error.replace("stack.stack", "stack"))?,
    );
    sheet.insert(
        "deployment".to_string(),
        Value::Object(leaf_section(
            raw,
            "deployment",
            &[
                ("class", LeafKind::Enum(DEPLOYMENT_CLASSES), false),
                ("artifact", LeafKind::Text, false),
                ("target", LeafKind::Text, false),
                ("pipelineSources", LeafKind::Texts, false),
            ],
        )?),
    );
    sheet.insert(
        "environments".to_string(),
        match raw.get("environments") {
            Some(node) => leaf_records_value(node, "environments", environment_entry)?,
            None => return Err(invalid("environments", "is required")),
        },
    );
    sheet.insert(
        "commands".to_string(),
        Value::Object({
            let mut out = Map::new();
            for name in MANIFEST_COMMANDS {
                out.insert(
                    name.to_string(),
                    leaf_field(
                        LeafKind::Text,
                        raw.get("commands").and_then(|section| section.get(*name)),
                        "commands",
                        name,
                    )?,
                );
            }
            let section = section_record(raw, "commands")?;
            section_refuse_unknown(section, "commands", MANIFEST_COMMANDS)?;
            out
        }),
    );
    sheet.insert(
        "branching".to_string(),
        Value::Object(leaf_section(
            raw,
            "branching",
            &[
                ("defaultBranch", LeafKind::Text, false),
                ("mergeMethod", LeafKind::Text, false),
                ("releaseBranches", LeafKind::Texts, false),
                ("model", LeafKind::Enum(BRANCH_MODELS), false),
            ],
        )?),
    );
    sheet.insert(
        "testing".to_string(),
        Value::Object({
            let section = section_record(raw, "testing")?;
            section_refuse_unknown(section, "testing", &["levels", "pyramid"])?;
            let mut out = Map::new();
            match section.get("levels") {
                Some(node) => out.insert(
                    "levels".to_string(),
                    leaf_records_value(node, "testing.levels", level_entry)?,
                ),
                None => return Err(invalid("testing.levels", "is required")),
            };
            match section.get("pyramid") {
                Some(node) => {
                    out.insert(
                        "pyramid".to_string(),
                        leaf_value(LeafKind::Text, node, "testing.pyramid")?,
                    );
                }
                None => return Err(invalid("testing.pyramid", "is required")),
            }
            out
        }),
    );
    sheet.insert("architecture".to_string(), Value::Object(architecture));
    sheet.insert(
        "ci".to_string(),
        Value::Object(leaf_section(
            raw,
            "ci",
            &[
                ("provider", LeafKind::Text, false),
                ("triggers", LeafKind::Texts, false),
                ("jobs", LeafKind::Texts, false),
                ("qualityGates", LeafKind::QualityGates, false),
                ("artifacts", LeafKind::Texts, false),
            ],
        )?),
    );
    sheet.insert(
        "runtime".to_string(),
        Value::Object(leaf_section(
            raw,
            "runtime",
            &[
                ("languages", LeafKind::Texts, false),
                ("runtimes", LeafKind::Texts, false),
                ("packageManagers", LeafKind::Texts, false),
                ("versions", LeafKind::Texts, false),
                ("manifests", LeafKind::Texts, false),
            ],
        )?),
    );
    sheet.insert(
        "dependencyMap".to_string(),
        Value::Object(leaf_section(
            raw,
            "dependencyMap",
            &[
                ("binaries", LeafKind::Texts, false),
                ("packages", LeafKind::Texts, false),
                ("routes", LeafKind::Routes, false),
                ("jobs", LeafKind::Texts, false),
                ("externalServices", LeafKind::Texts, false),
                ("dataStores", LeafKind::Texts, false),
                ("keyDependencies", LeafKind::Texts, false),
            ],
        )?),
    );
    sheet.insert(
        "delivery".to_string(),
        Value::Object(leaf_section(
            raw,
            "delivery",
            &[
                ("artifactTarget", LeafKind::Text, false),
                ("releaseChannels", LeafKind::Texts, false),
                ("versionScheme", LeafKind::Text, false),
                ("migrationPolicy", LeafKind::Text, false),
            ],
        )?),
    );
    Ok(Value::Object(sheet))
}

/// A leaf whose value is a list of records, sorted by identity.
fn leaf_records_value(
    node: &Value,
    path: &str,
    validate: impl Fn(&Value, &str) -> Result<(String, Value), String>,
) -> Result<Value, String> {
    let base = leaf_base(node, path)?;
    let unknown = base.confidence == "unknown";
    let value = if unknown {
        Value::Null
    } else {
        sorted_records(
            node.get("value").unwrap_or(&Value::Null),
            &format!("{path}.value"),
            validate,
        )?
    };
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    out.insert("confidence".to_string(), Value::String(base.confidence));
    if let Some(reason) = base.reason {
        out.insert("reason".to_string(), Value::String(reason));
    }
    out.insert("evidence".to_string(), Value::Array(base.evidence));
    Ok(Value::Object(out))
}
// ---------------------------------------------------------------- glossary

#[derive(Clone, Debug)]
pub struct Label {
    pub language: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct HiddenLabel {
    pub language: String,
    pub text: String,
    pub reason: String,
    pub rejected_on: String,
}

#[derive(Clone, Debug)]
pub struct Concept {
    pub id: String,
    pub pref_labels: Vec<Label>,
    pub alt_labels: Vec<Label>,
    pub hidden_labels: Vec<HiddenLabel>,
    pub definitions: Vec<Label>,
    pub scope_note: Option<String>,
    pub example: Option<String>,
    pub history_note: Option<String>,
    pub status: String,
    pub origin: String,
    pub standard_ref: Option<String>,
    pub kind: String,
    pub grounding: Vec<String>,
    pub broader: Option<String>,
    pub related: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Glossary {
    pub bounded_context: String,
    pub titles: Vec<Label>,
    pub concepts: Vec<Concept>,
}

const CONCEPT_STATUSES: &[&str] = &[
    "confirmed",
    "unconfirmed",
    "proposed",
    "deprecated",
    "invalidated",
];
const CONCEPT_ORIGINS: &[&str] = &["owner", "standard", "llm"];
const CONCEPT_KINDS: &[&str] = &["entity", "event", "field", "role", "actor", "value", "rule"];

fn kebab_pattern() -> &'static Regex {
    static PATTERN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").expect("kebab"));
    &PATTERN
}

fn date_pattern() -> &'static Regex {
    static PATTERN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$").expect("a date"));
    &PATTERN
}

fn label_value(value: &Value, path: &str) -> Result<Label, String> {
    let fields = record_fields(
        value,
        path,
        &[("language", plain_text), ("text", plain_text)],
        &[],
    )?;
    let language = fields
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if language != "en" && language != "de" {
        return Err(invalid(&format!("{path}.language"), "must be en or de"));
    }
    Ok(Label {
        language: language.to_string(),
        text: fields
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

fn label_list(value: &Value, path: &str) -> Result<Vec<Label>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list of labels"));
    };
    let mut labels = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        labels.push(label_value(entry, &format!("{path}[{index}]"))?);
    }
    labels.sort_by(|left, right| {
        left.language
            .cmp(&right.language)
            .then_with(|| left.text.cmp(&right.text))
    });
    let mut seen = HashSet::new();
    for label in &labels {
        if !seen.insert(label.language.clone()) {
            return Err(invalid(path, "carries two labels in one language"));
        }
    }
    Ok(labels)
}

/// Reads a glossary's `titles` block. The document contract is a list of
/// labels; a single label or one plain title an agent writes instead is read
/// as the same labels, so a malformed title block never discards a complete
/// glossary. A block of another shape carries no titles.
fn glossary_titles(value: Option<&Value>, source: &str) -> Result<Vec<Label>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Array(items) => {
            let mut titles = Vec::new();
            for (index, entry) in items.iter().enumerate() {
                titles.push(label_value(entry, &format!("{source}:titles[{index}]"))?);
            }
            Ok(titles)
        }
        Value::String(text) => {
            let label = json!({"language": "en", "text": text});
            Ok(vec![label_value(&label, &format!("{source}:titles"))?])
        }
        Value::Object(fields) if fields.contains_key("language") && fields.contains_key("text") => {
            Ok(vec![label_value(value, &format!("{source}:titles"))?])
        }
        _ => Ok(Vec::new()),
    }
}

fn hidden_label_list(value: &Value, path: &str) -> Result<Vec<HiddenLabel>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list of hidden labels"));
    };
    let mut labels = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        let entry_path = format!("{path}[{index}]");
        let fields = record_fields(
            entry,
            &entry_path,
            &[
                ("language", plain_text),
                ("text", plain_text),
                ("reason", plain_text),
                ("rejectedOn", plain_text),
            ],
            &[],
        )?;
        let language = fields
            .get("language")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if language != "en" && language != "de" {
            return Err(invalid(
                &format!("{entry_path}.language"),
                "must be en or de",
            ));
        }
        let rejected_on = fields
            .get("rejectedOn")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !date_pattern().is_match(rejected_on) {
            return Err(invalid(
                &format!("{entry_path}.rejectedOn"),
                "must be a YYYY-MM-DD date",
            ));
        }
        labels.push(HiddenLabel {
            language: language.to_string(),
            text: fields
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            reason: fields
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            rejected_on: rejected_on.to_string(),
        });
    }
    labels.sort_by(|left, right| {
        format!("{}:{}", left.language, left.text)
            .cmp(&format!("{}:{}", right.language, right.text))
    });
    Ok(labels)
}

fn model_name_exists(files: &[String], repo_dir: &Path, name: &str) -> bool {
    let escaped = regex::escape(name);
    let pattern =
        Regex::new(&format!(r"(^|[^A-Za-z0-9_]){escaped}([^A-Za-z0-9_]|$)")).expect("a model name");
    let mut budget = 4096;
    for path in files {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let Ok(bytes) = fs::read(repo_dir.join(path)) else {
            continue;
        };
        if bytes.len() > 512 * 1024 || bytes.contains(&0) {
            continue;
        }
        if pattern.is_match(&String::from_utf8_lossy(&bytes)) {
            return true;
        }
    }
    false
}

fn grounding_list(
    value: &Value,
    path: &str,
    repo_dir: &Path,
    files: &[String],
    trust_grounding: bool,
) -> Result<Vec<String>, String> {
    let Some(items) = value.as_array() else {
        return Err(invalid(path, "must be a list of grounding entries"));
    };
    static MODEL_TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_.-]*$").expect("a model token"));
    let mut entries = std::collections::BTreeSet::new();
    for (index, entry) in items.iter().enumerate() {
        let entry_path = format!("{path}[{index}]");
        let text = text_value(entry, &entry_path, 300)?;
        if let Some(target) = text.strip_prefix("code:") {
            if is_absolute_path(target) || target.split('/').any(|segment| segment == "..") {
                return Err(invalid(&entry_path, "must name a repository-relative path"));
            }
            if !trust_grounding && !files.iter().any(|file| file == target) {
                return Err(invalid(
                    &entry_path,
                    format!("names {target}, which the host does not carry"),
                ));
            }
        } else if let Some(name) = text.strip_prefix("model:") {
            if !MODEL_TOKEN.is_match(name) {
                return Err(invalid(&entry_path, "must name a model element"));
            }
            if !trust_grounding && !model_name_exists(files, repo_dir, name) {
                return Err(invalid(
                    &entry_path,
                    format!("names {name}, which the host does not carry"),
                ));
            }
        } else {
            return Err(invalid(&entry_path, "must start with code: or model:"));
        }
        entries.insert(text);
    }
    Ok(entries.into_iter().collect())
}

fn optional_concept_text(
    raw: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<Option<String>, String> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => Ok(Some(text_value(value, &format!("{path}.{key}"), 500)?)),
    }
}

const CONCEPT_FIELDS: &[&str] = &[
    "id",
    "prefLabels",
    "altLabels",
    "hiddenLabels",
    "definitions",
    "scopeNote",
    "example",
    "historyNote",
    "status",
    "origin",
    "standardRef",
    "kind",
    "grounding",
    "broader",
    "related",
];

const REQUIRED_CONCEPT_FIELDS: &[&str] = &[
    "id",
    "prefLabels",
    "altLabels",
    "hiddenLabels",
    "definitions",
    "status",
    "origin",
    "kind",
    "grounding",
    "related",
];

fn concept_value(
    raw: &Value,
    path: &str,
    repo_dir: &Path,
    files: &[String],
    trust_grounding: bool,
) -> Result<Concept, String> {
    let Some(record) = raw.as_object() else {
        return Err(invalid(path, "must be an object"));
    };
    for key in record.keys() {
        if !CONCEPT_FIELDS.contains(&key.as_str()) {
            return Err(invalid(
                &format!("{path}.{key}"),
                "is not a UbiLang concept field",
            ));
        }
    }
    for required in REQUIRED_CONCEPT_FIELDS {
        if !record.contains_key(*required) {
            return Err(invalid(&format!("{path}.{required}"), "is required"));
        }
    }
    let id = text_value(
        record.get("id").unwrap_or(&Value::Null),
        &format!("{path}.id"),
        120,
    )?;
    if !kebab_pattern().is_match(&id) {
        return Err(invalid(&format!("{path}.id"), "must be kebab-case"));
    }
    let pref_labels = label_list(
        record.get("prefLabels").unwrap_or(&Value::Null),
        &format!("{path}.prefLabels"),
    )?;
    if pref_labels.is_empty() {
        return Err(invalid(
            &format!("{path}.prefLabels"),
            "must carry a preferred label",
        ));
    }
    if !pref_labels.iter().any(|label| label.language == "en") {
        return Err(invalid(
            &format!("{path}.prefLabels"),
            "must carry an English preferred label",
        ));
    }
    let alt_labels = label_list(
        record.get("altLabels").unwrap_or(&Value::Null),
        &format!("{path}.altLabels"),
    )?;
    let hidden_labels = hidden_label_list(
        record.get("hiddenLabels").unwrap_or(&Value::Null),
        &format!("{path}.hiddenLabels"),
    )?;
    let Some(definitions_raw) = record.get("definitions").and_then(Value::as_array) else {
        return Err(invalid(
            &format!("{path}.definitions"),
            "must be a list of labels",
        ));
    };
    let mut definitions = Vec::new();
    for (index, entry) in definitions_raw.iter().enumerate() {
        definitions.push(label_value(entry, &format!("{path}.definitions[{index}]"))?);
    }
    if definitions.is_empty() {
        return Err(invalid(
            &format!("{path}.definitions"),
            "must carry a definition",
        ));
    }
    if !definitions.iter().any(|label| label.language == "en") {
        return Err(invalid(
            &format!("{path}.definitions"),
            "must carry an English definition",
        ));
    }
    definitions.sort_by(|left, right| left.language.cmp(&right.language));
    let status = record
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !CONCEPT_STATUSES.contains(&status) {
        return Err(invalid(
            &format!("{path}.status"),
            format!("must be one of {}", CONCEPT_STATUSES.join(", ")),
        ));
    }
    let origin = record
        .get("origin")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !CONCEPT_ORIGINS.contains(&origin) {
        return Err(invalid(
            &format!("{path}.origin"),
            format!("must be one of {}", CONCEPT_ORIGINS.join(", ")),
        ));
    }
    let kind = record
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !CONCEPT_KINDS.contains(&kind) {
        return Err(invalid(
            &format!("{path}.kind"),
            format!("must be one of {}", CONCEPT_KINDS.join(", ")),
        ));
    }
    let standard_ref = optional_concept_text(record, "standardRef", path)?;
    if origin == "standard" && standard_ref.is_none() {
        return Err(invalid(
            &format!("{path}.standardRef"),
            "is required when origin is standard",
        ));
    }
    let grounding = grounding_list(
        record.get("grounding").unwrap_or(&Value::Null),
        &format!("{path}.grounding"),
        repo_dir,
        files,
        trust_grounding,
    )?;
    if grounding.is_empty() {
        return Err(invalid(
            &format!("{path}.grounding"),
            "must ground the concept",
        ));
    }
    let broader = match record.get("broader") {
        None | Some(Value::Null) => None,
        Some(value) => Some(text_value(value, &format!("{path}.broader"), 120)?),
    };
    let Some(related_raw) = record.get("related").and_then(Value::as_array) else {
        return Err(invalid(
            &format!("{path}.related"),
            "must be a list of concept ids",
        ));
    };
    let mut related = std::collections::BTreeSet::new();
    for (index, entry) in related_raw.iter().enumerate() {
        related.insert(text_value(entry, &format!("{path}.related[{index}]"), 120)?);
    }
    Ok(Concept {
        id,
        pref_labels,
        alt_labels,
        hidden_labels,
        definitions,
        scope_note: optional_concept_text(record, "scopeNote", path)?,
        example: optional_concept_text(record, "example", path)?,
        history_note: optional_concept_text(record, "historyNote", path)?,
        status: status.to_string(),
        origin: origin.to_string(),
        standard_ref,
        kind: kind.to_string(),
        grounding,
        broader,
        related: related.into_iter().collect(),
    })
}

// A YAML subset reader for the one document shape Discover writes.
struct YamlLine {
    indent: usize,
    content: String,
}

fn yaml_lines(text: &str) -> Vec<YamlLine> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let trimmed_end = raw.trim_end();
        if trimmed_end.trim().is_empty() || trimmed_end.trim_start().starts_with('#') {
            continue;
        }
        let indent = trimmed_end.len() - trimmed_end.trim_start().len();
        lines.push(YamlLine {
            indent,
            content: trimmed_end.trim_start().to_string(),
        });
    }
    lines
}

fn split_key(content: &str) -> Option<(String, String)> {
    let index = content.find(':')?;
    let key = content[..index].trim();
    if key.is_empty() || key.contains(char::is_whitespace) {
        return None;
    }
    Some((key.to_string(), content[index + 1..].trim().to_string()))
}

fn yaml_scalar(text: &str) -> Value {
    let text = text.trim();
    if text == "null" || text == "~" {
        return Value::Null;
    }
    if text == "[]" {
        return Value::Array(Vec::new());
    }
    if text == "{}" {
        return Value::Object(Map::new());
    }
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        if let Ok(value) = serde_json::from_str::<String>(text) {
            return Value::String(value);
        }
        return Value::String(text[1..text.len() - 1].to_string());
    }
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        return Value::String(text[1..text.len() - 1].replace("''", "'"));
    }
    Value::String(text.to_string())
}

fn parse_yaml_value(lines: &[YamlLine], index: &mut usize, indent: usize) -> Value {
    if *index < lines.len() && lines[*index].content.starts_with("- ") {
        return parse_yaml_sequence(lines, index, indent);
    }
    parse_yaml_mapping(lines, index, indent)
}

fn parse_yaml_mapping(lines: &[YamlLine], index: &mut usize, indent: usize) -> Value {
    let mut out = Map::new();
    while *index < lines.len() {
        let line = &lines[*index];
        if line.indent != indent || line.content.starts_with("- ") {
            break;
        }
        let Some((key, raw_value)) = split_key(&line.content) else {
            break;
        };
        *index += 1;
        if raw_value.is_empty() {
            let next_indent = lines.get(*index).map(|next| next.indent).unwrap_or(0);
            if *index < lines.len() && next_indent > indent {
                out.insert(key, parse_yaml_value(lines, index, next_indent));
            } else {
                out.insert(key, Value::Null);
            }
        } else {
            out.insert(key, yaml_scalar(&raw_value));
        }
    }
    Value::Object(out)
}

fn parse_yaml_sequence(lines: &[YamlLine], index: &mut usize, indent: usize) -> Value {
    let mut out = Vec::new();
    while *index < lines.len() {
        let line = &lines[*index];
        if line.indent != indent || !line.content.starts_with("- ") {
            break;
        }
        let rest = line.content[2..].trim().to_string();
        *index += 1;
        if rest.is_empty() {
            let next_indent = lines.get(*index).map(|next| next.indent).unwrap_or(0);
            if *index < lines.len() && next_indent > indent {
                out.push(parse_yaml_value(lines, index, next_indent));
            } else {
                out.push(Value::Null);
            }
            continue;
        }
        let quoted_scalar = rest.starts_with('"') || rest.starts_with('\'');
        if !quoted_scalar {
            if let Some((key, raw_value)) = split_key(&rest) {
                let mut object = Map::new();
                if raw_value.is_empty() {
                    let next_indent = lines.get(*index).map(|next| next.indent).unwrap_or(0);
                    if *index < lines.len() && next_indent > indent {
                        object.insert(key, parse_yaml_value(lines, index, next_indent));
                    } else {
                        object.insert(key, Value::Null);
                    }
                } else {
                    object.insert(key, yaml_scalar(&raw_value));
                }
                // The item's remaining fields share one indentation level.
                let field_indent = lines
                    .get(*index)
                    .filter(|next| next.indent > indent && !next.content.starts_with("- "))
                    .map(|next| next.indent);
                if let Some(field_indent) = field_indent {
                    if let Value::Object(rest_fields) =
                        parse_yaml_mapping(lines, index, field_indent)
                    {
                        for (field_key, field_value) in rest_fields {
                            object.insert(field_key, field_value);
                        }
                    }
                }
                out.push(Value::Object(object));
            }
        } else {
            out.push(yaml_scalar(&rest));
        }
    }
    Value::Array(out)
}

/// Parses one YAML document with the subset reader Discover's glossary uses.
/// A damaged document yields `Value::Null` rather than an error, so a caller
/// that only needs the record decides what an unusable document means.
pub fn parse_yaml_document(text: &str) -> Value {
    let lines = yaml_lines(text);
    let mut index = 0;
    if lines.is_empty() {
        Value::Null
    } else {
        parse_yaml_value(&lines, &mut index, lines[0].indent)
    }
}

pub fn parse_glossary(
    text: &str,
    source: &str,
    repo_dir: &Path,
    files: &[String],
    trust_grounding: bool,
    staged: bool,
) -> Result<Glossary, String> {
    let lines = yaml_lines(text);
    let mut index = 0;
    let parsed = if lines.is_empty() {
        Value::Null
    } else {
        parse_yaml_value(&lines, &mut index, lines[0].indent)
    };
    if !is_record(&parsed) {
        return Err(invalid(source, "must be one YAML document object"));
    }
    let record = parsed.as_object().expect("a record");
    let known = ["boundedContext", "titles", "concepts"];
    for key in record.keys() {
        if !known.contains(&key.as_str()) {
            return Err(invalid(
                &format!("{source}:{key}"),
                "is not a UbiLang glossary field",
            ));
        }
    }
    let Some(bounded_context) = record.get("boundedContext") else {
        return Err(invalid(&format!("{source}:boundedContext"), "is required"));
    };
    let bounded_context = text_value(bounded_context, &format!("{source}:boundedContext"), 120)?;
    if !kebab_pattern().is_match(&bounded_context) {
        return Err(invalid(
            &format!("{source}:boundedContext"),
            "must be kebab-case",
        ));
    }
    let file_name = Path::new(source)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if file_name != format!("{bounded_context}.glossary.yaml") {
        return Err(invalid(
            &format!("{source}:boundedContext"),
            format!("must match the file name {bounded_context}.glossary.yaml"),
        ));
    }
    let titles = glossary_titles(record.get("titles"), source)?;
    let Some(concepts_raw) = record.get("concepts").and_then(Value::as_array) else {
        return Err(invalid(&format!("{source}:concepts"), "must be a list"));
    };
    if concepts_raw.is_empty() {
        return Err(invalid(
            &format!("{source}:concepts"),
            "must carry at least one concept",
        ));
    }
    let mut concepts = Vec::new();
    for (index, entry) in concepts_raw.iter().enumerate() {
        concepts.push(concept_value(
            entry,
            &format!("{source}:concepts[{index}]"),
            repo_dir,
            files,
            trust_grounding,
        )?);
    }
    let mut ids = HashSet::new();
    for concept in &concepts {
        if !ids.insert(concept.id.clone()) {
            return Err(invalid(
                &format!("{source}:concepts"),
                format!("carries duplicate id {}", concept.id),
            ));
        }
        if staged {
            if ["confirmed", "deprecated", "invalidated"].contains(&concept.status.as_str()) {
                return Err(invalid(
                    &format!("{source}:concepts"),
                    format!("writes human status {} for {}", concept.status, concept.id),
                ));
            }
            if concept.status == "unconfirmed" && concept.origin == "llm" {
                return Err(invalid(
                    &format!("{source}:concepts"),
                    format!("cannot mark the llm coinage {} unconfirmed", concept.id),
                ));
            }
            if concept.status == "proposed" && concept.origin != "llm" {
                return Err(invalid(
                    &format!("{source}:concepts"),
                    format!(
                        "cannot propose {} with origin {}",
                        concept.id, concept.origin
                    ),
                ));
            }
        }
    }
    for concept in &concepts {
        if let Some(broader) = &concept.broader {
            if !ids.contains(broader) {
                return Err(invalid(
                    &format!("{source}:concepts.{}.broader", concept.id),
                    format!("names unknown concept {broader}"),
                ));
            }
        }
        for related in &concept.related {
            if !ids.contains(related) {
                return Err(invalid(
                    &format!("{source}:concepts.{}.related", concept.id),
                    format!("names unknown concept {related}"),
                ));
            }
        }
    }
    concepts.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(Glossary {
        bounded_context,
        titles,
        concepts,
    })
}

fn yaml_scalar_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn push_labels(lines: &mut Vec<String>, key: &str, values: &[Label]) {
    if values.is_empty() {
        lines.push(format!("    {key}: []"));
        return;
    }
    lines.push(format!("    {key}:"));
    for label in values {
        lines.push(format!(
            "      - language: {}",
            yaml_scalar_quoted(&label.language)
        ));
        lines.push(format!("        text: {}", yaml_scalar_quoted(&label.text)));
    }
}

/// Deterministic YAML rendering of one canonical glossary document.
pub fn render_glossary(glossary: &Glossary) -> String {
    fn scalar(value: &str) -> String {
        yaml_scalar_quoted(value)
    }
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "boundedContext: {}",
        scalar(&glossary.bounded_context)
    ));
    if glossary.titles.is_empty() {
        lines.push("titles: []".to_string());
    } else {
        lines.push("titles:".to_string());
        for title in &glossary.titles {
            lines.push(format!("  - language: {}", scalar(&title.language)));
            lines.push(format!("    text: {}", scalar(&title.text)));
        }
    }
    lines.push("concepts:".to_string());
    for concept in &glossary.concepts {
        lines.push(format!("  - id: {}", scalar(&concept.id)));
        push_labels(&mut lines, "prefLabels", &concept.pref_labels);
        push_labels(&mut lines, "altLabels", &concept.alt_labels);
        if concept.hidden_labels.is_empty() {
            lines.push("    hiddenLabels: []".to_string());
        } else {
            lines.push("    hiddenLabels:".to_string());
            for hidden in &concept.hidden_labels {
                lines.push(format!("      - language: {}", scalar(&hidden.language)));
                lines.push(format!("        text: {}", scalar(&hidden.text)));
                lines.push(format!("        reason: {}", scalar(&hidden.reason)));
                lines.push(format!(
                    "        rejectedOn: {}",
                    scalar(&hidden.rejected_on)
                ));
            }
        }
        push_labels(&mut lines, "definitions", &concept.definitions);
        let optional = |value: &Option<String>| match value {
            None => "null".to_string(),
            Some(text) => scalar(text),
        };
        lines.push(format!("    scopeNote: {}", optional(&concept.scope_note)));
        lines.push(format!("    example: {}", optional(&concept.example)));
        lines.push(format!(
            "    historyNote: {}",
            optional(&concept.history_note)
        ));
        lines.push(format!("    status: {}", scalar(&concept.status)));
        lines.push(format!("    origin: {}", scalar(&concept.origin)));
        lines.push(format!(
            "    standardRef: {}",
            optional(&concept.standard_ref)
        ));
        lines.push(format!("    kind: {}", scalar(&concept.kind)));
        if concept.grounding.is_empty() {
            lines.push("    grounding: []".to_string());
        } else {
            lines.push("    grounding:".to_string());
            for entry in &concept.grounding {
                lines.push(format!("      - {}", scalar(entry)));
            }
        }
        lines.push(format!("    broader: {}", optional(&concept.broader)));
        if concept.related.is_empty() {
            lines.push("    related: []".to_string());
        } else {
            lines.push("    related:".to_string());
            for entry in &concept.related {
                lines.push(format!("      - {}", scalar(entry)));
            }
        }
    }
    format!("{}\n", lines.join("\n"))
}

fn concept_json(concept: &Concept) -> Value {
    let labels = |values: &[Label]| {
        Value::Array(
            values
                .iter()
                .map(|label| json!({"language": label.language, "text": label.text}))
                .collect(),
        )
    };
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(concept.id.clone()));
    out.insert("prefLabels".to_string(), labels(&concept.pref_labels));
    out.insert("altLabels".to_string(), labels(&concept.alt_labels));
    out.insert(
        "hiddenLabels".to_string(),
        Value::Array(
            concept
                .hidden_labels
                .iter()
                .map(|hidden| {
                    json!({
                        "language": hidden.language,
                        "text": hidden.text,
                        "reason": hidden.reason,
                        "rejectedOn": hidden.rejected_on,
                    })
                })
                .collect(),
        ),
    );
    out.insert("definitions".to_string(), labels(&concept.definitions));
    out.insert(
        "scopeNote".to_string(),
        concept
            .scope_note
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    out.insert(
        "example".to_string(),
        concept
            .example
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    out.insert(
        "historyNote".to_string(),
        concept
            .history_note
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    out.insert("status".to_string(), Value::String(concept.status.clone()));
    out.insert("origin".to_string(), Value::String(concept.origin.clone()));
    out.insert(
        "standardRef".to_string(),
        concept
            .standard_ref
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    out.insert("kind".to_string(), Value::String(concept.kind.clone()));
    out.insert(
        "grounding".to_string(),
        Value::Array(
            concept
                .grounding
                .iter()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
    );
    out.insert(
        "broader".to_string(),
        concept
            .broader
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    out.insert(
        "related".to_string(),
        Value::Array(concept.related.iter().cloned().map(Value::String).collect()),
    );
    Value::Object(out)
}

pub fn glossary_json(glossary: &Glossary) -> Value {
    json!({
        "boundedContext": glossary.bounded_context,
        "titles": glossary.titles.iter().map(|label| json!({
            "language": label.language,
            "text": label.text,
        })).collect::<Vec<_>>(),
        "concepts": glossary.concepts.iter().map(concept_json).collect::<Vec<_>>(),
    })
}

fn glossary_skeleton(glossary: &Glossary) -> Value {
    json!({
        "boundedContext": glossary.bounded_context,
        "titles": glossary.titles.iter().map(|title| json!({
            "language": title.language,
            "text": "",
        })).collect::<Vec<_>>(),
        "concepts": glossary.concepts.iter().map(|concept| {
            let mut value = concept_json(concept);
            if let Some(object) = value.as_object_mut() {
                if let Some(definitions) = object.get_mut("definitions").and_then(Value::as_array_mut) {
                    for definition in definitions {
                        if let Some(entry) = definition.as_object_mut() {
                            entry.insert("text".to_string(), Value::String(String::new()));
                        }
                    }
                }
                object.insert("scopeNote".to_string(), Value::Null);
                object.insert("historyNote".to_string(), Value::Null);
            }
            value
        }).collect::<Vec<_>>(),
    })
}

pub fn glossary_digest(glossary: &Glossary) -> String {
    sha256_hex(crate::jsjson::stringify(&glossary_skeleton(glossary)).as_bytes())
}

// ------------------------------------------------------------ significance

pub fn parse_significance(
    raw: &Value,
    path: &str,
    glossaries: &[Glossary],
) -> Result<Value, String> {
    if !is_record(raw) {
        return Err(invalid(path, "must be an object"));
    }
    let record = raw.as_object().expect("a record");
    for key in record.keys() {
        if key != "schemaVersion" && key != "contexts" {
            return Err(invalid(path, format!("carries an undeclared key {key}")));
        }
    }
    if record.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(invalid(path, "schemaVersion must be 1"));
    }
    let Some(contexts) = record.get("contexts").and_then(Value::as_object) else {
        return Err(invalid(&format!("{path}.contexts"), "must be an object"));
    };
    let staged: HashMap<&str, &Glossary> = glossaries
        .iter()
        .map(|glossary| (glossary.bounded_context.as_str(), glossary))
        .collect();
    for context in contexts.keys() {
        if !staged.contains_key(context.as_str()) {
            return Err(invalid(
                &format!("{path}.contexts"),
                format!("names the unknown context {context}"),
            ));
        }
    }
    let mut parsed = Map::new();
    for glossary in glossaries {
        let context = glossary.bounded_context.as_str();
        let Some(entries) = contexts.get(context).and_then(Value::as_object) else {
            return Err(invalid(
                &format!("{path}.contexts"),
                format!("has no entry for {context}"),
            ));
        };
        let ids: HashSet<&str> = glossary
            .concepts
            .iter()
            .map(|concept| concept.id.as_str())
            .collect();
        for id in entries.keys() {
            if !ids.contains(id.as_str()) {
                return Err(invalid(
                    &format!("{path}.contexts.{context}"),
                    format!("names the unknown concept {id}"),
                ));
            }
        }
        let mut scored = Map::new();
        let mut sorted_ids: Vec<&str> = ids.into_iter().collect();
        sorted_ids.sort_unstable();
        for id in sorted_ids {
            let trail = format!("{path}.contexts.{context}.{id}");
            let Some(entry) = entries.get(id) else {
                return Err(invalid(&trail, "must be an object"));
            };
            let Some(entry) = entry.as_object() else {
                return Err(invalid(&trail, "must be an object"));
            };
            for key in entry.keys() {
                if key != "score" && key != "reason" {
                    return Err(invalid(&trail, format!("carries an undeclared key {key}")));
                }
            }
            let score = entry.get("score").and_then(Value::as_i64);
            let Some(score) = score.filter(|score| (0..=100).contains(score)) else {
                return Err(invalid(
                    &format!("{trail}.score"),
                    "must be an integer from 0 to 100",
                ));
            };
            let Some(reason) = entry.get("reason").and_then(Value::as_str) else {
                return Err(invalid(&format!("{trail}.reason"), "must be a string"));
            };
            let text = reason.trim();
            if text.is_empty() {
                return Err(invalid(&format!("{trail}.reason"), "must not be empty"));
            }
            if !single_line(text) {
                return Err(invalid(&format!("{trail}.reason"), "must be one line"));
            }
            if text.chars().count() > 160 {
                return Err(invalid(
                    &format!("{trail}.reason"),
                    "must be at most 160 characters",
                ));
            }
            if is_absolute_path(text) {
                return Err(invalid(
                    &format!("{trail}.reason"),
                    "must not be an absolute path",
                ));
            }
            if has_secret(text) {
                return Err(invalid(
                    &format!("{trail}.reason"),
                    "must not carry a secret",
                ));
            }
            scored.insert(id.to_string(), json!({"score": score, "reason": text}));
        }
        parsed.insert(context.to_string(), Value::Object(scored));
    }
    Ok(Value::Object(parsed))
}
// ------------------------------------------------------------------ skills

pub struct SkillFrontmatter {
    pub fields: HashMap<String, String>,
    pub body: String,
}

pub fn parse_skill(source: &str, path: &str) -> Result<SkillFrontmatter, String> {
    let (fields, body) = skill_frontmatter::block(source).map_err(|error| match error {
        skill_frontmatter::FenceError::Missing => invalid(path, "must start with YAML frontmatter"),
        skill_frontmatter::FenceError::Unclosed => invalid(path, "must close its frontmatter"),
    })?;
    Ok(SkillFrontmatter {
        fields,
        body: body.to_string(),
    })
}

#[derive(Clone)]
pub struct StagedSkill {
    pub name: String,
    pub text: String,
    pub body: String,
}

/// The single rule source for one composed Discover skill document. The MCP
/// staging tool calls this before it writes, so a document publication would
/// refuse is refused in the agent's own turn. `path` labels the document in an
/// error exactly as publication labels it.
pub(crate) fn validate_skill_text(
    name: &str,
    text: &str,
    path: &str,
) -> Result<StagedSkill, String> {
    let parsed = parse_skill(text, path)?;
    let declared = parsed.fields.get("name").cloned().unwrap_or_default();
    if declared != name {
        return Err(invalid(
            &format!("{path}:name"),
            format!("must equal the directory name {name}"),
        ));
    }
    if !kebab_pattern().is_match(&declared) {
        return Err(invalid(&format!("{path}:name"), "must be kebab-case"));
    }
    if declared.chars().count() > 64 {
        return Err(invalid(
            &format!("{path}:name"),
            "must be at most 64 characters",
        ));
    }
    let description = parsed
        .fields
        .get("description")
        .cloned()
        .unwrap_or_default();
    if description.trim().is_empty() {
        return Err(invalid(&format!("{path}:description"), "must not be empty"));
    }
    if description.chars().count() > SKILL_DESCRIPTION_MAX_CHARS {
        return Err(invalid(
            &format!("{path}:description"),
            format!("must be at most {SKILL_DESCRIPTION_MAX_CHARS} characters"),
        ));
    }
    if parsed
        .fields
        .get("metadata.devboard-managed")
        .map(String::as_str)
        != Some("true")
    {
        return Err(invalid(
            &format!("{path}:metadata.devboard-managed"),
            "must be \"true\"",
        ));
    }
    if parsed
        .fields
        .get("metadata.devboard-family")
        .map(String::as_str)
        != Some("discover")
    {
        return Err(invalid(
            &format!("{path}:metadata.devboard-family"),
            "must be \"discover\"",
        ));
    }
    let role = parsed
        .fields
        .get("metadata.devboard-skill")
        .cloned()
        .unwrap_or_default();
    if role.trim().is_empty() {
        return Err(invalid(
            &format!("{path}:metadata.devboard-skill"),
            "must name the skill's role",
        ));
    }
    let authored = authored_body(&parsed.body);
    if has_secret(&description) || has_secret(&role) || has_secret(&authored) {
        return Err(invalid(path, "must not carry a secret value"));
    }
    if contains_absolute_host_path(&authored) {
        return Err(invalid(path, "must not carry an absolute host path"));
    }
    if parsed.body.trim().is_empty() {
        return Err(invalid(path, "must carry a body"));
    }
    let lines: Vec<&str> = parsed.body.split('\n').collect();
    let mut bullets = 0;
    static BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[-*+]\s+").expect("a bullet"));
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !BULLET.is_match(line.trim_start()) {
            return Err(invalid(
                path,
                format!(
                    "body line {} must be an imperative bullet, not a paragraph: {trimmed}",
                    index + 1
                ),
            ));
        }
        bullets += 1;
    }
    if bullets == 0 {
        return Err(invalid(path, "must carry at least one imperative bullet"));
    }
    Ok(StagedSkill {
        name: name.to_string(),
        text: text.to_string(),
        body: parsed.body,
    })
}

/// The validation a prose skill gets: the same frontmatter, secret, and
/// absolute-path rules as a bullet skill, without requiring every body line to
/// be a directive. The PR style and PR comment knowledge documents carry
/// tables, paragraphs, and quoted pull-request text the analyzer produced.
pub(crate) fn validate_prose_skill_text(
    name: &str,
    text: &str,
    path: &str,
) -> Result<StagedSkill, String> {
    let parsed = parse_skill(text, path)?;
    let declared = parsed.fields.get("name").cloned().unwrap_or_default();
    if declared != name {
        return Err(invalid(
            &format!("{path}:name"),
            format!("must equal the directory name {name}"),
        ));
    }
    if !kebab_pattern().is_match(&declared) {
        return Err(invalid(&format!("{path}:name"), "must be kebab-case"));
    }
    if declared.chars().count() > 64 {
        return Err(invalid(
            &format!("{path}:name"),
            "must be at most 64 characters",
        ));
    }
    let description = parsed
        .fields
        .get("description")
        .cloned()
        .unwrap_or_default();
    if description.trim().is_empty() {
        return Err(invalid(&format!("{path}:description"), "must not be empty"));
    }
    if description.chars().count() > SKILL_DESCRIPTION_MAX_CHARS {
        return Err(invalid(
            &format!("{path}:description"),
            format!("must be at most {SKILL_DESCRIPTION_MAX_CHARS} characters"),
        ));
    }
    if parsed
        .fields
        .get("metadata.devboard-managed")
        .map(String::as_str)
        != Some("true")
    {
        return Err(invalid(
            &format!("{path}:metadata.devboard-managed"),
            "must be \"true\"",
        ));
    }
    if parsed
        .fields
        .get("metadata.devboard-family")
        .map(String::as_str)
        != Some("discover")
    {
        return Err(invalid(
            &format!("{path}:metadata.devboard-family"),
            "must be \"discover\"",
        ));
    }
    let role = parsed
        .fields
        .get("metadata.devboard-skill")
        .cloned()
        .unwrap_or_default();
    if role.trim().is_empty() {
        return Err(invalid(
            &format!("{path}:metadata.devboard-skill"),
            "must name the skill's role",
        ));
    }
    if parsed.body.trim().is_empty() {
        return Err(invalid(path, "must carry a body"));
    }
    let first = parsed
        .body
        .split('\n')
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim())
        .unwrap_or("");
    if !Regex::new(r"^# \S").expect("a heading").is_match(first) {
        return Err(invalid(path, "body must open with one # heading"));
    }
    let authored = authored_body(&parsed.body);
    if has_secret(&description) || has_secret(&role) || has_secret(&authored) {
        return Err(invalid(path, "must not carry a secret value"));
    }
    if contains_absolute_host_path(&authored) {
        return Err(invalid(path, "must not carry an absolute host path"));
    }
    Ok(StagedSkill {
        name: name.to_string(),
        text: text.to_string(),
        body: parsed.body,
    })
}

/// The authored part of a skill body: every line before the `## Exemplars`
/// heading, and every non-quoted line after it. The quoted exemplars — marker
/// titles and body lines alike — are forge text a prompt requires verbatim, so
/// the secret and absolute-path guards, which keep authored prose from leaking
/// a host path or credential, never read them.
/// A body with no exemplar heading is authored throughout.
fn authored_body(body: &str) -> String {
    static EXEMPLARS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^## Exemplars\s*$").expect("an exemplars heading"));
    let mut authored: Vec<&str> = Vec::new();
    let mut quoted = false;
    for line in body.split('\n') {
        if !quoted && EXEMPLARS.is_match(line) {
            quoted = true;
        }
        if quoted && (line == ">" || line.starts_with("> ")) {
            continue;
        }
        authored.push(line);
    }
    authored.join("\n")
}

#[derive(Clone, Copy)]
enum Polarity {
    Positive,
    Negative,
}

fn directive_text(line: &str) -> String {
    static BULLET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*[-*+]\s+").expect("a bullet"));
    BULLET.replace(line, "").trim().to_string()
}

fn directives_of(body: &str) -> Vec<(Polarity, String)> {
    static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(always|never|must not|must|should not|should|do not|don't|avoid|prefer|use)\s+(.+)$")
            .expect("a directive")
    });
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[`*_]").expect("markup"));
    static TRAILING_PUNCTUATION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[.:;]+$").expect("punctuation"));
    let mut directives = Vec::new();
    for line in body.split('\n') {
        let text = directive_text(line);
        let Some(captures) = DIRECTIVE.captures(&text) else {
            continue;
        };
        let keyword = captures
            .get(1)
            .map(|capture| capture.as_str().to_lowercase())
            .unwrap_or_default();
        let subject = captures
            .get(2)
            .map(|capture| capture.as_str())
            .unwrap_or("");
        let subject = MARKUP.replace_all(&subject.to_lowercase(), "").to_string();
        let subject = TRAILING_PUNCTUATION.replace(&subject, "").to_string();
        let subject = subject.split_whitespace().collect::<Vec<_>>().join(" ");
        if subject.is_empty() {
            continue;
        }
        let negative = [
            "never",
            "must not",
            "should not",
            "do not",
            "don't",
            "avoid",
        ]
        .contains(&keyword.as_str());
        directives.push((
            if negative {
                Polarity::Negative
            } else {
                Polarity::Positive
            },
            subject,
        ));
    }
    directives
}

/// Opposite policies about the same subject, across two skill bodies.
pub fn skill_contradictions(skills: &[(String, String)]) -> Vec<(String, String, String)> {
    let mut contradictions = Vec::new();
    let mut seen = HashSet::new();
    for left in 0..skills.len() {
        for right in left + 1..skills.len() {
            let (left_name, left_body) = &skills[left];
            let (right_name, right_body) = &skills[right];
            for (left_polarity, left_subject) in directives_of(left_body) {
                for (right_polarity, right_subject) in directives_of(right_body) {
                    if matches!(
                        (left_polarity, right_polarity),
                        (Polarity::Positive, Polarity::Positive)
                            | (Polarity::Negative, Polarity::Negative)
                    ) {
                        continue;
                    }
                    if left_subject != right_subject {
                        continue;
                    }
                    let key = format!("{left_name}\u{0}{right_name}\u{0}{left_subject}");
                    if !seen.insert(key) {
                        continue;
                    }
                    contradictions.push((
                        left_name.clone(),
                        right_name.clone(),
                        left_subject.clone(),
                    ));
                }
            }
        }
    }
    contradictions
}

// ----------------------------------------------------------------- remote

pub const REMOTE_SCRATCH_NAME: &str = "codebase-remote";
pub const REMOTE_URL_MAX_BYTES: usize = 2048;
pub const REMOTE_CLONE_TIMEOUT_MS: u64 = 300_000;
pub const REMOTE_RECORD_NAME: &str = "project.json";
/// The one checkout a saved target keeps between runs, under its directory.
pub const REMOTE_CHECKOUT_NAME: &str = ".checkout";
pub const REMOTE_TRANSIENT_PREFIX: &str = ".staging-";
const RUN_CLAIM_DIRECTORY: &str = ".runs";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRepository {
    pub url: String,
    pub owner: String,
    pub repo: String,
}

#[derive(Clone, Debug)]
pub struct RetainedRemoteProject {
    pub url: String,
    pub owner: String,
    pub repo: String,
    pub completed_at: String,
}

#[derive(Clone, Debug)]
pub struct CloneRequest {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    pub timeout_ms: u64,
}

#[derive(Clone, Debug)]
pub struct CloneResult {
    pub code: i32,
    pub stderr: String,
    pub timed_out: bool,
}

pub type CloneFuture = std::pin::Pin<Box<dyn Future<Output = CloneResult> + Send + 'static>>;
pub type CloneRunner = Arc<dyn Fn(CloneRequest) -> CloneFuture + Send + Sync>;

static CLONE_RUNNER: Mutex<Option<CloneRunner>> = Mutex::new(None);

/// Replaces the clone runner process-wide; tests inject one here.
pub fn set_clone_runner(runner: Option<CloneRunner>) {
    *lock(&CLONE_RUNNER) = runner;
}

fn clone_runner() -> CloneRunner {
    static DEFAULT: LazyLock<CloneRunner> = LazyLock::new(|| Arc::new(spawn_clone));
    if let Some(runner) = lock(&CLONE_RUNNER).clone() {
        return runner;
    }
    Arc::clone(&DEFAULT)
}

/// The command seam and base environment the clone's credential resolution
/// reads; a test supplies both so no real `gh` and no real account is needed.
#[derive(Clone)]
pub struct CloneCredentialContext {
    pub exec: crate::forge::Exec,
    pub environment: crate::forge::Environment,
}

static CLONE_CREDENTIAL_CONTEXT: Mutex<Option<CloneCredentialContext>> = Mutex::new(None);

/// Replaces the clone credential context process-wide; tests inject one here.
pub fn set_clone_credential_context(context: Option<CloneCredentialContext>) {
    *lock(&CLONE_CREDENTIAL_CONTEXT) = context;
}

fn clone_credential_context() -> CloneCredentialContext {
    if let Some(context) = lock(&CLONE_CREDENTIAL_CONTEXT).clone() {
        return context;
    }
    CloneCredentialContext {
        exec: crate::forge::default_exec(),
        environment: crate::forge::process_environment(),
    }
}

fn spawn_clone(request: CloneRequest) -> CloneFuture {
    Box::pin(async move {
        let mut command = tokio::process::Command::new(&request.argv[0]);
        command
            .args(&request.argv[1..])
            .current_dir(&request.cwd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        for (key, value) in &request.env {
            command.env(key, value);
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                return CloneResult {
                    code: -1,
                    stderr: error.to_string(),
                    timed_out: false,
                }
            }
        };
        match tokio::time::timeout(
            Duration::from_millis(request.timeout_ms.max(1)),
            child.wait_with_output(),
        )
        .await
        {
            Ok(Ok(output)) => CloneResult {
                code: output.status.code().unwrap_or(-1),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
                timed_out: false,
            },
            Ok(Err(error)) => CloneResult {
                code: -1,
                stderr: error.to_string(),
                timed_out: false,
            },
            Err(_) => CloneResult {
                code: -1,
                stderr: String::new(),
                timed_out: true,
            },
        }
    })
}

fn remote_segment() -> &'static Regex {
    static PATTERN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9](?:[A-Za-z0-9._-]{0,99})$").expect("a segment"));
    &PATTERN
}

/// Accepts exactly `https://github.com/<owner>/<repo>`, with an optional
/// trailing slash and an optional `.git` suffix.
pub fn parse_remote_url(raw: &str) -> Result<RemoteRepository, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("the URL is empty".to_string());
    }
    if url.len() > REMOTE_URL_MAX_BYTES {
        return Err(format!(
            "the URL is longer than {REMOTE_URL_MAX_BYTES} bytes"
        ));
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("the URL must start with https://".to_string());
    };
    if rest.contains('?') || rest.contains('#') {
        return Err("the URL must not carry a query or fragment".to_string());
    }
    let mut parts: Vec<&str> = rest.split('/').collect();
    if parts.len() == 4 && parts[3].is_empty() {
        parts.pop();
    }
    if parts.len() != 3 {
        return Err("the URL must name exactly one owner and one repository".to_string());
    }
    let host = parts[0];
    let owner = parts[1];
    let raw_repo = parts[2];
    if host.contains('@') {
        return Err("the URL must not carry user information".to_string());
    }
    if host.contains(':') {
        return Err("the URL must not carry a port".to_string());
    }
    if host.to_lowercase() != "github.com" {
        return Err("the URL must name github.com".to_string());
    }
    let repo = raw_repo.strip_suffix(".git").unwrap_or(raw_repo);
    if !remote_segment().is_match(owner) || !remote_segment().is_match(repo) {
        return Err(
            "the owner and repository must be 1-100 letters, digits, dots, underscores, or hyphens"
                .to_string(),
        );
    }
    Ok(RemoteRepository {
        url: url.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
    })
}

pub fn remote_scratch_root(state_dir: &Path) -> PathBuf {
    state_dir.join(REMOTE_SCRATCH_NAME)
}

/// The one clone directory name a repository gets; always lowercase.
pub fn remote_clone_name(owner: &str, repo: &str) -> String {
    format!("{owner}~{repo}").to_lowercase()
}

pub fn remote_project_directory(scratch_root: &Path, owner: &str, repo: &str) -> PathBuf {
    scratch_root.join(remote_clone_name(owner, repo))
}

/// The checkout a saved target reuses: one clone under the target's own
/// directory, beside the bytes that directory publishes.
pub fn remote_checkout_directory(scratch_root: &Path, owner: &str, repo: &str) -> PathBuf {
    remote_project_directory(scratch_root, owner, repo).join(REMOTE_CHECKOUT_NAME)
}

/// Whether a saved target already holds a checkout. The directory is named for
/// one target, so it cannot belong to another; a clone that is not a git
/// checkout is replaced, and a damaged one fails its reset and is replaced too.
fn reusable_remote_checkout(scratch_root: &Path, target: &RemoteRepository) -> Option<PathBuf> {
    let checkout = remote_checkout_directory(scratch_root, &target.owner, &target.repo);
    checkout.join(".git").is_dir().then_some(checkout)
}

/// Saves one validated repository as the manual target: the record that
/// survives a restart is written, and a target that is already saved keeps its
/// published artifacts.
pub fn save_target_record(directory: &Path, target: &RemoteRepository) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|error| {
        format!(
            "the saved target directory {} could not be created: {error}",
            directory.display()
        )
    })?;
    // A completed discovery dates the target, so re-saving an existing target
    // keeps that date instead of reordering the saved list.
    let completed_at = read_retained_project(directory)
        .map(|record| record.completed_at)
        .unwrap_or_else(iso_now);
    fs::write(
        directory.join(REMOTE_RECORD_NAME),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "url": target.url,
                "owner": target.owner,
                "repo": target.repo,
                "completedAt": completed_at,
            }))
            .unwrap_or_else(|_| "{}".to_string())
        ),
    )
    .map_err(|error| {
        format!(
            "the saved target record {} could not be written: {error}",
            directory.join(REMOTE_RECORD_NAME).display()
        )
    })
}

fn claim_path(scratch_root: &Path, name: &str) -> PathBuf {
    scratch_root
        .join(RUN_CLAIM_DIRECTORY)
        .join(format!("{name}.json"))
}

fn claim_alive(scratch_root: &Path, name: &str) -> bool {
    let Ok(source) = fs::read_to_string(claim_path(scratch_root, name)) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&source) else {
        return false;
    };
    let Some(pid) = value.get("pid").and_then(Value::as_i64) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    if pid as u32 == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let result = unsafe { libc::kill(pid as i32, 0) };
        if result == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn claim_scratch_entry(scratch_root: &Path, name: &str) -> bool {
    let claim = json!({"pid": std::process::id(), "claimedAt": iso_now()});
    let directory = scratch_root.join(RUN_CLAIM_DIRECTORY);
    (|| -> std::io::Result<()> {
        fs::create_dir_all(&directory)?;
        fs::write(claim_path(scratch_root, name), format!("{claim}\n"))
    })()
    .is_ok()
}

fn release_scratch_entry(scratch_root: &Path, name: &str) {
    let _ = fs::remove_file(claim_path(scratch_root, name));
    let _ = fs::remove_dir(scratch_root.join(RUN_CLAIM_DIRECTORY));
}

fn prune_scratch_claims(scratch_root: &Path) {
    let directory = scratch_root.join(RUN_CLAIM_DIRECTORY);
    let Ok(entries) = fs::read_dir(&directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.path().is_file() || !name.ends_with(".json") {
            continue;
        }
        let stem = name.trim_end_matches(".json").to_string();
        if claim_alive(scratch_root, &stem) {
            continue;
        }
        let _ = fs::remove_file(entry.path());
    }
    let _ = fs::remove_dir(&directory);
}

fn parse_retained_project(raw: &Value) -> Option<RetainedRemoteProject> {
    let url = raw.get("url")?.as_str()?;
    let owner = raw.get("owner")?.as_str()?;
    let repo = raw.get("repo")?.as_str()?;
    let completed_at = raw.get("completedAt")?.as_str()?;
    let parsed = parse_remote_url(url).ok()?;
    if parsed.owner != owner || parsed.repo != repo {
        return None;
    }
    parse_iso_millis(completed_at)?;
    Some(RetainedRemoteProject {
        url: url.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        completed_at: completed_at.to_string(),
    })
}

pub fn read_retained_project(directory: &Path) -> Option<RetainedRemoteProject> {
    let source = fs::read_to_string(directory.join(REMOTE_RECORD_NAME)).ok()?;
    let value: Value = serde_json::from_str(&source).ok()?;
    parse_retained_project(&value)
}

pub fn list_retained_projects(scratch_root: &Path) -> Vec<RetainedRemoteProject> {
    let Ok(entries) = fs::read_dir(scratch_root) else {
        return Vec::new();
    };
    let mut projects = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.path().is_dir() || name.starts_with('.') {
            continue;
        }
        let directory = scratch_root.join(&name);
        let Some(record) = read_retained_project(&directory) else {
            continue;
        };
        if remote_clone_name(&record.owner, &record.repo) != name {
            continue;
        }
        projects.push(record);
    }
    projects.sort_by(|left, right| {
        let left_time = parse_iso_millis(&left.completed_at).unwrap_or(0);
        let right_time = parse_iso_millis(&right.completed_at).unwrap_or(0);
        right_time
            .cmp(&left_time)
            .then_with(|| left.url.cmp(&right.url))
    });
    projects
}

/// Copies a finished run's published trees into the saved target's directory
/// and records the completion time; the previous publication survives a failed
/// rename, and the target's persistent checkout is left in place.
pub fn retain_remote_project(
    scratch_root: &Path,
    checkout_dir: &Path,
    record: &RetainedRemoteProject,
    run_id: &str,
) -> Result<(), String> {
    let published = checkout_dir.join(".omp");
    let codebase_source = published.join("codebase");
    let skills_source = published.join("skills");
    if !codebase_source.exists() {
        return Err("the agent published no Codebase artifacts to retain".to_string());
    }
    let staging = scratch_root.join(format!("{REMOTE_TRANSIENT_PREFIX}retain-{run_id}"));
    let previous = scratch_root.join(format!("{REMOTE_TRANSIENT_PREFIX}previous-{run_id}"));
    let staging_name = staging
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let previous_name = previous
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let destination = remote_project_directory(scratch_root, &record.owner, &record.repo);
    claim_scratch_entry(scratch_root, &staging_name);
    claim_scratch_entry(scratch_root, &previous_name);
    let outcome = (|| -> Result<(), String> {
        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_dir_all(&previous);
        fs::create_dir_all(staging.join(".omp")).map_err(|error| error.to_string())?;
        copy_directory(&codebase_source, &staging.join(".omp").join("codebase"))
            .map_err(|error| error.to_string())?;
        if skills_source.exists() {
            copy_directory(&skills_source, &staging.join(".omp").join("skills"))
                .map_err(|error| error.to_string())?;
        }
        fs::write(
            staging.join(REMOTE_RECORD_NAME),
            format!(
                "{}\n",
                serde_json::to_string_pretty(&json!({
                    "url": record.url,
                    "owner": record.owner,
                    "repo": record.repo,
                    "completedAt": record.completed_at,
                }))
                .unwrap_or_else(|_| "{}".to_string())
            ),
        )
        .map_err(|error| error.to_string())?;
        fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
        let destination_published = destination.join(".omp");
        let had_previous = destination_published.exists();
        if had_previous {
            fs::create_dir_all(&previous).map_err(|error| error.to_string())?;
            fs::rename(&destination_published, previous.join(".omp"))
                .map_err(|error| error.to_string())?;
        }
        if let Err(error) = fs::rename(staging.join(".omp"), &destination_published) {
            if had_previous {
                let _ = fs::rename(previous.join(".omp"), &destination_published);
            }
            return Err(error.to_string());
        }
        if let Err(error) = fs::rename(
            staging.join(REMOTE_RECORD_NAME),
            destination.join(REMOTE_RECORD_NAME),
        ) {
            let _ = fs::remove_dir_all(&destination_published);
            if had_previous {
                let _ = fs::rename(previous.join(".omp"), &destination_published);
            }
            return Err(error.to_string());
        }
        let _ = fs::remove_dir_all(&previous);
        Ok(())
    })();
    let _ = fs::remove_dir_all(&staging);
    release_scratch_entry(scratch_root, &staging_name);
    release_scratch_entry(scratch_root, &previous_name);
    outcome
}

pub fn remove_retained_project(
    scratch_root: &Path,
    record: &RetainedRemoteProject,
) -> Option<String> {
    match fs::remove_dir_all(remote_project_directory(
        scratch_root,
        &record.owner,
        &record.repo,
    )) {
        Ok(()) => None,
        Err(error) => Some(error.to_string()),
    }
}

fn copy_directory(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            copy_directory(&entry.path(), &target)?;
        } else if metadata.is_file() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn is_inside_repository(repo_dir: &Path, path: &Path) -> bool {
    let base = repo_dir
        .canonicalize()
        .unwrap_or_else(|_| repo_dir.to_path_buf());
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    target != base && target.starts_with(&base)
}

fn clone_environment() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.insert("GIT_TERMINAL_PROMPT".to_string(), "0".to_string());
    env.insert("GIT_ASKPASS".to_string(), "true".to_string());
    env.insert("NO_COLOR".to_string(), "1".to_string());
    env
}

/// The staging directory one clone attempt writes before it is committed.
pub fn remote_staging_directory(scratch_root: &Path, run_id: &str) -> PathBuf {
    scratch_root.join(format!(".staging-{run_id}"))
}

fn clone_argv(url: &str, run_id: &str) -> Vec<String> {
    vec![
        "git".to_string(),
        "clone".to_string(),
        "--depth".to_string(),
        "1".to_string(),
        "--single-branch".to_string(),
        "--no-tags".to_string(),
        "--".to_string(),
        url.to_string(),
        format!(".staging-{run_id}"),
    ]
}

pub fn remote_clone_request(url: &str, scratch_root: &Path, run_id: &str) -> CloneRequest {
    CloneRequest {
        argv: clone_argv(url, run_id),
        cwd: scratch_root.to_path_buf(),
        env: clone_environment(),
        timeout_ms: REMOTE_CLONE_TIMEOUT_MS,
    }
}

/// The one clone attempt a resolved credential makes for a target that
/// refused the anonymous attempt.
pub fn remote_credential_request(
    url: &str,
    scratch_root: &Path,
    run_id: &str,
    token: &str,
) -> CloneRequest {
    CloneRequest {
        argv: clone_argv(url, run_id),
        cwd: scratch_root.to_path_buf(),
        env: crate::forge::github_credential_environment(&clone_environment(), token),
        timeout_ms: REMOTE_CLONE_TIMEOUT_MS,
    }
}

/// Whether git's diagnostic names a credential the remote would accept, the
/// one cause a resolved identity can answer. A plain network failure, a missing
/// repository, and a timeout are never answered with a token.
fn clone_authentication_refused(stderr: &str) -> bool {
    const SIGNATURES: [&str; 8] = [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied",
        "invalid username or password",
        "http 401",
        "http 403",
    ];
    let lower = stderr.to_ascii_lowercase();
    SIGNATURES.iter().any(|signature| lower.contains(signature))
}

fn clone_timeout_seconds(request: &CloneRequest) -> i64 {
    request.timeout_ms.div_ceil(1000) as i64
}

/// One target's clone, in the order the remote decides: an anonymous attempt
/// first, then exactly one attempt with the harness's resolved GitHub identity
/// when the anonymous one was refused for want of a credential.
enum CloneOutcome {
    Cloned,
    TimedOut(i64),
    Failed { reason: String, code: i32 },
}

async fn clone_credential(repo_dir: &Path, project: &str) -> Option<String> {
    let context = clone_credential_context();
    crate::forge::github_repository_token(&context.exec, &context.environment, repo_dir, project)
        .await
}

async fn clone_target(
    target: &RemoteRepository,
    repo_dir: &Path,
    remote_root: &Path,
    run_id: &str,
) -> CloneOutcome {
    let runner = clone_runner();
    let anonymous = remote_clone_request(&target.url, remote_root, run_id);
    let result = runner(anonymous.clone()).await;
    if result.timed_out {
        return CloneOutcome::TimedOut(clone_timeout_seconds(&anonymous));
    }
    if result.code == 0 {
        return CloneOutcome::Cloned;
    }
    let refused = CloneOutcome::Failed {
        reason: clone_failure_reason(&result.stderr),
        code: result.code,
    };
    if !clone_authentication_refused(&result.stderr) {
        return refused;
    }
    let project = format!("{}/{}", target.owner, target.repo);
    let Some(token) = clone_credential(repo_dir, &project).await else {
        return refused;
    };
    // A refused attempt can leave a partial staging tree, and git never clones
    // into a directory that already exists.
    let staging = remote_staging_directory(remote_root, run_id);
    if let Err(error) = fs::remove_dir_all(&staging) {
        if error.kind() != io::ErrorKind::NotFound {
            return refused;
        }
    }
    let credentialed = remote_credential_request(&target.url, remote_root, run_id, &token);
    let result = runner(credentialed.clone()).await;
    if result.timed_out {
        return CloneOutcome::TimedOut(clone_timeout_seconds(&credentialed));
    }
    if result.code != 0 {
        return CloneOutcome::Failed {
            reason: clone_failure_reason(&result.stderr),
            code: result.code,
        };
    }
    CloneOutcome::Cloned
}

/// Startup hygiene: a run's checkout and staging never survive a restart.
pub fn cleanup_remote_scratch(scratch_root: &Path) {
    let Ok(entries) = fs::read_dir(scratch_root) else {
        prune_scratch_claims(scratch_root);
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.path().is_dir() || name == RUN_CLAIM_DIRECTORY {
            continue;
        }
        let directory = scratch_root.join(&name);
        let transient = name.starts_with(REMOTE_TRANSIENT_PREFIX);
        let checkout = directory.join(".git").exists();
        if !transient && !checkout {
            continue;
        }
        if transient && claim_alive(scratch_root, &name) {
            continue;
        }
        let _ = fs::remove_dir_all(&directory);
        release_scratch_entry(scratch_root, &name);
    }
    prune_scratch_claims(scratch_root);
}

// ------------------------------------------------------------- host facts

#[derive(Clone, Debug)]
pub struct HostFacts {
    pub fingerprint: String,
    pub commit: String,
    pub dirty: bool,
}

/// The trees no Discover crawl reads: the harness, the worktrees, git's
/// internals, and every installed wrapper under `.omp/`, which the crawl
/// contract calls this feature's published artifacts.
const EXCLUDED_ROOTS: &[&str] = &[".devboard", ".worktree", ".omp", ".git"];

pub(crate) fn excluded(relative_path: &str) -> bool {
    EXCLUDED_ROOTS
        .iter()
        .any(|root| relative_path == *root || relative_path.starts_with(&format!("{root}/")))
}

fn git_output(repo_dir: &Path, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Every file the fingerprint covers: tracked and untracked, never ignored.
pub fn host_files(repo_dir: &Path) -> Vec<String> {
    if let Some(listed) = git_output(
        repo_dir,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    ) {
        let mut files: Vec<String> = listed
            .split('\0')
            .filter(|entry| !entry.is_empty() && !excluded(entry) && !is_absolute_path(entry))
            .map(str::to_string)
            .collect();
        files.sort();
        return files;
    }
    let mut files = Vec::new();
    fn walk(repo_dir: &Path, directory: &Path, files: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let absolute = entry.path();
            let relative = absolute
                .strip_prefix(repo_dir)
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if excluded(&relative) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "node_modules" || name == ".git" {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                walk(repo_dir, &absolute, files);
            } else if metadata.is_file() {
                files.push(relative);
            }
        }
    }
    walk(repo_dir, repo_dir, &mut files);
    files.sort();
    files
}

#[cfg(unix)]
fn entry_signature(metadata: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!(
        "{}:{}:{}:{}:{}",
        metadata.mode(),
        metadata.size(),
        metadata.mtime_nsec(),
        metadata.ctime_nsec(),
        metadata.ino()
    )
}

#[cfg(not(unix))]
fn entry_signature(metadata: &fs::Metadata) -> String {
    format!(
        "{}:{}",
        metadata.len(),
        metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    )
}

fn entry_digest(path: &Path) -> String {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return "unreadable".to_string();
    };
    if metadata.file_type().is_symlink() {
        let target = fs::read_link(path)
            .map(|target| target.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "unreadable".to_string());
        return sha256_hex(format!("symlink\u{0}{target}").as_bytes());
    }
    if metadata.is_file() {
        return fs::read(path)
            .map(|bytes| sha256_hex(&bytes))
            .unwrap_or_else(|_| "unreadable".to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        sha256_hex(format!("special\u{0}{}", metadata.mode()).as_bytes())
    }
    #[cfg(not(unix))]
    {
        sha256_hex(b"special")
    }
}

/// The host fingerprint: `HEAD`, plus every tracked and untracked non-ignored
/// file outside the excluded directories.
pub fn host_facts(repo_dir: &Path) -> HostFacts {
    let entries = host_files(repo_dir);
    let mut listing = String::new();
    let mut digests = String::new();
    for path in &entries {
        let absolute = repo_dir.join(path);
        let signature = fs::symlink_metadata(&absolute)
            .map(|metadata| entry_signature(&metadata))
            .unwrap_or_else(|_| "missing".to_string());
        listing.push_str(path);
        listing.push('\u{0}');
        listing.push_str(&signature);
        listing.push('\u{0}');
        digests.push_str(path);
        digests.push('\u{0}');
        digests.push_str(&entry_digest(&absolute));
        digests.push('\u{0}');
    }
    let fingerprint = sha256_hex(digests.as_bytes());
    let commit = git_output(repo_dir, &["rev-parse", "--short=7", "HEAD"])
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    let dirty = git_output(
        repo_dir,
        &["status", "--porcelain", "--untracked-files=all"],
    )
    .map(|status| {
        status
            .split('\n')
            .filter(|line| !line.trim().is_empty())
            .filter(|line| {
                let mut path = line.chars().skip(3).collect::<String>();
                if let Some(index) = path.find(" -> ") {
                    path = path[index + 4..].to_string();
                }
                if path.starts_with('"') && path.ends_with('"') && path.len() >= 2 {
                    path = path[1..path.len() - 1].to_string();
                }
                !excluded(&path)
            })
            .count()
            > 0
    })
    .unwrap_or(false);
    HostFacts {
        fingerprint,
        commit,
        dirty,
    }
}
// ---------------------------------------------------------- staged slices

#[derive(Clone)]
pub struct Ownership {
    pub id: String,
    pub skills: Vec<String>,
    pub sheet: bool,
    pub glossary: bool,
    pub pr_style: bool,
    pub pr_knowledge: bool,
}

fn agent_ownership(id: &str) -> Option<Ownership> {
    let descriptor = discover_agent(id)?;
    let mut skills = Vec::new();
    if let Some(skill) = descriptor.skill {
        if is_discover_skill(skill) {
            skills.push(skill.to_string());
        }
    }
    Some(Ownership {
        id: descriptor.id.to_string(),
        skills,
        sheet: descriptor.skill.is_none(),
        glossary: descriptor.glossary,
        pr_style: descriptor.id == "discover-pr-style",
        pr_knowledge: descriptor.id == "discover-pr-knowledge",
    })
}

/// The Discover skill documents one agent owns. The MCP staging tool refuses a
/// name outside this set, so the refusal lands in the agent's own turn instead
/// of at publication, which judges the same set.
pub(crate) fn owned_skills(agent_id: &str) -> Option<Vec<String>> {
    agent_ownership(agent_id).map(|ownership| ownership.skills)
}

/// The one composition of a managed Discover skill document. The MCP staging
/// tool and the knowledge renderer both call it, so every Discover skill the
/// client shows carries the same frontmatter.
pub fn discover_skill_text(name: &str, description: &str, body: &str) -> String {
    let skill = name.strip_prefix("discover-").unwrap_or(name);
    let quoted = crate::jsjson::stringify(&Value::String(description.trim().to_string()));
    [
        "---",
        &format!("name: {name}"),
        &format!("description: {quoted}"),
        "metadata:",
        "  devboard-managed: \"true\"",
        "  devboard-family: \"discover\"",
        &format!("  devboard-skill: {skill}"),
        "---",
        "",
        body.trim_end(),
        "",
    ]
    .join("\n")
}

/// Reads the analyzer-shaped profile the PR Style agent staged. Every section
/// the result page renders must be present; nothing is recomputed here.
fn parse_pr_style_document(raw: &Value) -> Result<StagedPrStyle, String> {
    if !is_record(raw) || raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(invalid("pr-style.json", "must be a schemaVersion 1 object"));
    }
    let description = text_value(
        raw.get("description").unwrap_or(&Value::Null),
        "pr-style.json.description",
        1024,
    )?;
    let Some(body) = raw.get("body").and_then(Value::as_str) else {
        return Err(invalid("pr-style.json.body", "must be the analyzer body"));
    };
    if !body.trim_start().starts_with("# ") || !body.contains("## Sample") {
        return Err(invalid(
            "pr-style.json.body",
            "must be the analyzer's markdown body",
        ));
    }
    let Some(facts) = raw.get("facts").and_then(Value::as_object) else {
        return Err(invalid("pr-style.json.facts", "must be an object"));
    };
    for key in ["sample", "window", "size", "title", "description", "branch"] {
        if !facts.contains_key(key) {
            return Err(invalid(
                &format!("pr-style.json.facts.{key}"),
                "is required by the PR Style page",
            ));
        }
    }
    let Some(exemplars) = facts.get("exemplars").and_then(Value::as_array) else {
        return Err(invalid("pr-style.json.facts.exemplars", "must be a list"));
    };
    if exemplars.is_empty() {
        return Err(invalid(
            "pr-style.json.facts.exemplars",
            "must quote at least one merged description",
        ));
    }
    for (index, exemplar) in exemplars.iter().enumerate() {
        let path = format!("pr-style.json.facts.exemplars[{index}]");
        if !is_record(exemplar) {
            return Err(invalid(&path, "must be an object"));
        }
        if exemplar
            .get("number")
            .and_then(Value::as_i64)
            .filter(|number| *number > 0)
            .is_none()
        {
            return Err(invalid(
                &format!("{path}.number"),
                "must be a positive pull-request number",
            ));
        }
        // Quoted forge text: the analyzer already bounded it. A merged body may
        // legitimately start with a path or contain a token-shaped word, so the
        // authored-text guards do not read it.
        let Some(title) = exemplar.get("title").and_then(Value::as_str) else {
            return Err(invalid(&format!("{path}.title"), "must be a string"));
        };
        if title.trim().is_empty() || !single_line(title) || title.chars().count() > 400 {
            return Err(invalid(
                &format!("{path}.title"),
                "must be one non-empty line of at most 400 characters",
            ));
        }
        let Some(body) = exemplar.get("body").and_then(Value::as_str) else {
            return Err(invalid(&format!("{path}.body"), "must be a string"));
        };
        if body.trim().is_empty() || body.chars().count() > 20_000 {
            return Err(invalid(
                &format!("{path}.body"),
                "must be a non-empty quoted description",
            ));
        }
    }
    for (key, expected) in [
        ("sample", "object"),
        ("size", "object"),
        ("title", "object"),
        ("description", "object"),
        ("branch", "object"),
    ] {
        if !facts.get(key).map(Value::is_object).unwrap_or(false) {
            return Err(invalid(
                &format!("pr-style.json.facts.{key}"),
                format!("must be an {expected}"),
            ));
        }
    }
    let window = facts.get("window").unwrap_or(&Value::Null);
    if !window.is_null() && !window.is_object() {
        return Err(invalid(
            "pr-style.json.facts.window",
            "must be an object or null",
        ));
    }
    Ok(StagedPrStyle {
        description,
        body: body.trim().to_string(),
        facts: Value::Object(facts.clone()),
    })
}

/// One list of settled facts, normalized so the document never carries the
/// same bullet twice in two spellings. A URL or a date is what a fresh comment
/// would have to restate, so a durable fact may not carry one.
fn knowledge_facts(value: Option<&Value>, path: &str) -> Result<Vec<String>, String> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Err(invalid(path, "must be a list of facts"));
    };
    if items.len() > 500 {
        return Err(invalid(path, "has too many entries"));
    }
    let mut facts = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        let text = text_value(entry, &format!("{path}[{index}]"), 500)?;
        if text.contains("://") {
            return Err(invalid(&format!("{path}[{index}]"), "must not carry a URL"));
        }
        if date_pattern().is_match(&text) {
            return Err(invalid(
                &format!("{path}[{index}]"),
                "must not carry a date",
            ));
        }
        if text.starts_with("- ") || text.starts_with("* ") {
            return Err(invalid(
                &format!("{path}[{index}]"),
                "must not carry its own bullet marker",
            ));
        }
        facts.push(text);
    }
    Ok(facts)
}

fn knowledge_key(text: &str) -> String {
    text.trim()
        .trim_end_matches(['.', '!', '?'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn parse_pr_knowledge_document(raw: &Value) -> Result<StagedPrKnowledge, String> {
    if !is_record(raw) || raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(invalid(
            "pr-comment-knowledge.json",
            "must be a schemaVersion 1 object",
        ));
    }
    let requested_count = raw
        .get("requestedCount")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            invalid(
                "pr-comment-knowledge.json.requestedCount",
                "must be 0 (all) or a positive integer",
            )
        })?;
    let Some(items) = raw.get("pullRequests").and_then(Value::as_array) else {
        return Err(invalid(
            "pr-comment-knowledge.json.pullRequests",
            "must be the collected pull requests, newest first",
        ));
    };
    if items.is_empty() {
        return Err(
            "the agent collected no pull request, so no knowledge was published".to_string(),
        );
    }
    if items.len() > 5000 {
        return Err(invalid(
            "pr-comment-knowledge.json.pullRequests",
            "has too many entries",
        ));
    }
    let mut pull_requests: Vec<i64> = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        let path = format!("pr-comment-knowledge.json.pullRequests[{index}]");
        if !is_record(entry) {
            return Err(invalid(&path, "must be an object"));
        }
        let number = entry
            .get("number")
            .and_then(Value::as_i64)
            .filter(|number| *number > 0)
            .ok_or_else(|| invalid(&format!("{path}.number"), "must be a positive integer"))?;
        if let Some(previous) = pull_requests.last() {
            if number >= *previous {
                return Err(invalid(
                    &format!("{path}.number"),
                    format!("must be older than {previous}; pull requests arrive newest first"),
                ));
            }
        }
        if let Some(title) = entry.get("title") {
            if !title.is_null() {
                text_value(title, &format!("{path}.title"), 400)?;
            }
        }
        if let Some(merged_at) = entry.get("mergedAt") {
            if !merged_at.is_null() {
                let value = text_value(merged_at, &format!("{path}.mergedAt"), 64)?;
                if !date_pattern().is_match(&value) && !value.contains('T') {
                    return Err(invalid(
                        &format!("{path}.mergedAt"),
                        "must be an ISO timestamp",
                    ));
                }
            }
        }
        pull_requests.push(number);
    }
    let rules = knowledge_facts(raw.get("rules"), "pr-comment-knowledge.json.rules")?;
    let pitfalls = knowledge_facts(raw.get("pitfalls"), "pr-comment-knowledge.json.pitfalls")?;
    let open = knowledge_facts(raw.get("open"), "pr-comment-knowledge.json.open")?;
    let mut seen = HashSet::new();
    for (section, facts) in [("rules", &rules), ("pitfalls", &pitfalls), ("open", &open)] {
        for fact in facts {
            let key = knowledge_key(fact);
            if !seen.insert(key) {
                return Err(format!(
                    "pr-comment-knowledge.json.{section} repeats a fact already stated"
                ));
            }
        }
    }
    if rules.is_empty() && pitfalls.is_empty() && open.is_empty() {
        return Err("the agent settled no durable fact, so no knowledge was published".to_string());
    }
    Ok(StagedPrKnowledge {
        requested_count,
        pull_requests,
        rules,
        pitfalls,
        open,
    })
}

fn walk_files(root: &Path, prefix: &str, files: &mut Vec<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(root.join(prefix))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let next = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.path().is_dir() {
            walk_files(root, &next, files)?;
        } else {
            files.push(next);
        }
    }
    Ok(())
}

/// The analyzer's PR style profile as the agent staged it. Publication writes
/// it unchanged apart from its freshness header; nothing here is recomputed.
#[derive(Clone)]
pub struct StagedPrStyle {
    pub description: String,
    pub body: String,
    pub facts: Value,
}

/// One PR comment knowledge slice: the pull requests the agent collected,
/// newest first, and the facts it settled from their human comments.
#[derive(Clone)]
pub struct StagedPrKnowledge {
    pub requested_count: u64,
    pub pull_requests: Vec<i64>,
    pub rules: Vec<String>,
    pub pitfalls: Vec<String>,
    pub open: Vec<String>,
}

#[derive(Clone)]
pub struct AgentStaged {
    pub sheet: Option<Value>,
    pub glossaries: Vec<Glossary>,
    pub significance: Option<Value>,
    pub pr_style: Option<StagedPrStyle>,
    pub pr_knowledge: Option<StagedPrKnowledge>,
    pub skills: Vec<StagedSkill>,
}

/// Validates exactly the slice one agent owns.
pub fn validate_agent_staged(
    repo_dir: &Path,
    staging_dir: &Path,
    freshness: &Value,
    agent_id: &str,
) -> Result<AgentStaged, String> {
    let ownership =
        agent_ownership(agent_id).ok_or_else(|| format!("unknown Discover agent: {agent_id}"))?;
    if !staging_dir.exists() {
        return Err("the agent left no staging directory".to_string());
    }
    let mut files = Vec::new();
    walk_files(staging_dir, "", &mut files).map_err(|error| error.to_string())?;
    files.sort();
    let owned_skills: HashSet<&str> = ownership.skills.iter().map(String::as_str).collect();
    for file in &files {
        let parts: Vec<&str> = file.split('/').collect();
        let allowed = (ownership.sheet && file == "sheet.json")
            || (ownership.pr_style && file == "pr-style.json")
            || (ownership.pr_knowledge && file == "pr-comment-knowledge.json")
            || (ownership.glossary
                && (file == "glossary/significance.json"
                    || (parts.first() == Some(&"glossary")
                        && parts.len() == 2
                        && parts[1].ends_with(".glossary.yaml"))))
            || (parts.first() == Some(&"skills")
                && parts.len() == 3
                && parts[2] == "SKILL.md"
                && owned_skills.contains(parts[1]));
        if !allowed {
            return Err(format!(
                "the agent wrote {file}, which is not part of the {} staged set",
                ownership.id
            ));
        }
    }
    let files_set: HashSet<&str> = files.iter().map(String::as_str).collect();
    let host = host_files(repo_dir);
    let mut staged = AgentStaged {
        sheet: None,
        glossaries: Vec::new(),
        significance: None,
        pr_style: None,
        pr_knowledge: None,
        skills: Vec::new(),
    };
    if ownership.sheet {
        if !files_set.contains("sheet.json") {
            return Err("the agent left no sheet.json".to_string());
        }
        let source = fs::read_to_string(staging_dir.join("sheet.json"))
            .map_err(|error| format!("sheet.json is not valid JSON: {error}"))?;
        let raw: Value = serde_json::from_str(&source)
            .map_err(|error| format!("sheet.json is not valid JSON: {error}"))?;
        staged_level_counts(&raw)?;
        staged.sheet = Some(normalize_sheet(&raw, freshness)?);
    }
    if ownership.glossary {
        let glossary_files: Vec<&String> = files
            .iter()
            .filter(|file| file.starts_with("glossary/") && file.ends_with(".glossary.yaml"))
            .collect();
        if glossary_files.is_empty() {
            return Err("the agent left no glossary document".to_string());
        }
        let mut glossaries = Vec::new();
        let mut contexts = HashSet::new();
        for file in glossary_files {
            let text = fs::read_to_string(staging_dir.join(file))
                .map_err(|error| format!("could not read {file}: {error}"))?;
            let glossary = parse_glossary(&text, file, repo_dir, &host, false, true)?;
            if !contexts.insert(glossary.bounded_context.clone()) {
                return Err(format!("two glossaries name {}", glossary.bounded_context));
            }
            glossaries.push(glossary);
        }
        if !files_set.contains("glossary/significance.json") {
            return Err("the agent left no glossary/significance.json".to_string());
        }
        let source = fs::read_to_string(staging_dir.join("glossary/significance.json"))
            .map_err(|error| format!("glossary/significance.json is not valid JSON: {error}"))?;
        let raw: Value = serde_json::from_str(&source)
            .map_err(|error| format!("glossary/significance.json is not valid JSON: {error}"))?;
        staged.significance = Some(parse_significance(
            &raw,
            "glossary/significance.json",
            &glossaries,
        )?);
        staged.glossaries = glossaries;
    }
    if ownership.pr_style {
        if !files_set.contains("pr-style.json") {
            return Err("the agent left no pr-style.json".to_string());
        }
        let text = fs::read_to_string(staging_dir.join("pr-style.json"))
            .map_err(|error| format!("could not read pr-style.json: {error}"))?;
        let raw: Value = serde_json::from_str(&text)
            .map_err(|error| format!("pr-style.json is not valid JSON: {error}"))?;
        staged.pr_style = Some(parse_pr_style_document(&raw)?);
    }
    if ownership.pr_knowledge {
        if !files_set.contains("pr-comment-knowledge.json") {
            return Err("the agent left no pr-comment-knowledge.json".to_string());
        }
        let text = fs::read_to_string(staging_dir.join("pr-comment-knowledge.json"))
            .map_err(|error| format!("could not read pr-comment-knowledge.json: {error}"))?;
        let raw: Value = serde_json::from_str(&text)
            .map_err(|error| format!("pr-comment-knowledge.json is not valid JSON: {error}"))?;
        staged.pr_knowledge = Some(parse_pr_knowledge_document(&raw)?);
    }
    for name in &ownership.skills {
        // The knowledge skill is rendered from its merged document during
        // publication, so the agent stages the document alone.
        if ownership.pr_knowledge && name == "pr-comment-knowledge" {
            continue;
        }
        let file = format!("skills/{name}/SKILL.md");
        if !files_set.contains(file.as_str()) {
            return Err(format!("the agent left no {name} skill"));
        }
        let text = fs::read_to_string(staging_dir.join(&file))
            .map_err(|error| format!("could not read {file}: {error}"))?;
        let skill = if ownership.pr_style {
            validate_prose_skill_text(name, &text, &file)?
        } else {
            validate_skill_text(name, &text, &file)?
        };
        staged.skills.push(skill);
    }
    if let Some(pr_style) = &staged.pr_style {
        if ownership.pr_style {
            let skill = staged
                .skills
                .iter()
                .find(|skill| skill.name == "pr-style-profile")
                .ok_or_else(|| "the agent left no pr-style-profile skill".to_string())?;
            let parsed = parse_skill(&skill.text, "skills/pr-style-profile/SKILL.md")?;
            let description = parsed
                .fields
                .get("description")
                .cloned()
                .unwrap_or_default();
            if description != pr_style.description {
                return Err(
                    "skills/pr-style-profile/SKILL.md does not carry the analyzer description"
                        .to_string(),
                );
            }
            if parsed.body.trim() != pr_style.body.trim() {
                return Err(
                    "skills/pr-style-profile/SKILL.md does not carry the analyzer body".to_string(),
                );
            }
        }
    }
    let glossary_skill = staged
        .skills
        .iter()
        .find(|skill| skill.name == "discover-glossary");
    for glossary in &staged.glossaries {
        let path = format!(
            ".omp/codebase/glossary/{}.glossary.yaml",
            glossary.bounded_context
        );
        let names = glossary_skill
            .map(|skill| skill.body.contains(&path))
            .unwrap_or(false);
        if !names {
            return Err(format!("discover-glossary does not name {path}"));
        }
    }
    Ok(staged)
}

// ------------------------------------------------------------- publishing

#[derive(Clone)]
struct FileWrite {
    path: PathBuf,
    content: String,
}

/// Writes every file or restores every affected byte on a failure.
fn write_transaction(writes: &[FileWrite], deletions: &[PathBuf]) -> Result<(), String> {
    let mut snapshots: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut seen = HashSet::new();
    for path in writes
        .iter()
        .map(|write| write.path.clone())
        .chain(deletions.iter().cloned())
    {
        if !seen.insert(path.clone()) {
            continue;
        }
        snapshots.push((path.clone(), fs::read(&path).ok()));
    }
    let outcome = (|| -> Result<(), String> {
        for write in writes {
            if let Some(parent) = write.path.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            let temporary = PathBuf::from(format!(
                "{}.{}.tmp",
                write.path.display(),
                std::process::id()
            ));
            fs::write(&temporary, &write.content).map_err(|error| error.to_string())?;
            fs::rename(&temporary, &write.path).map_err(|error| error.to_string())?;
        }
        for path in deletions {
            let _ = fs::remove_file(path);
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        for (path, bytes) in snapshots {
            match bytes {
                Some(bytes) => {
                    let _ = fs::write(&path, bytes);
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        return Err(error);
    }
    Ok(())
}

fn render_json(value: &Value) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(value).unwrap_or_default()
    )
}

fn validated_manifest_path(repo_dir: &Path, value: &Value, field: &str) -> Result<String, String> {
    let Some(text) = value.as_str() else {
        return Err(invalid(field, "must be a string"));
    };
    if text.is_empty() {
        return Err(invalid(field, "must not be empty"));
    }
    if is_absolute_path(text) {
        return Err(invalid(field, "must be a repository-relative path"));
    }
    let segments: Vec<&str> = text.split(['/', '\\']).collect();
    if segments.contains(&"..") {
        return Err(invalid(field, "must not carry a .. segment"));
    }
    if segments.first() != Some(&".omp") || segments.len() < 2 {
        return Err(invalid(field, "must stay under .omp/"));
    }
    let _ = repo_dir;
    Ok(text.to_string())
}

fn validated_manifest_path_record(
    repo_dir: &Path,
    value: Option<&Value>,
    field: &str,
) -> Result<Map<String, Value>, String> {
    let Some(value) = value else {
        return Ok(Map::new());
    };
    let Some(record) = value.as_object() else {
        return Err(invalid(field, "must be an object of repository paths"));
    };
    let mut out = Map::new();
    for (name, entry) in record {
        out.insert(
            name.clone(),
            Value::String(validated_manifest_path(
                repo_dir,
                entry,
                &format!("{field}.{name}"),
            )?),
        );
    }
    Ok(out)
}

fn validated_manifest_paths(
    repo_dir: &Path,
    value: &Value,
    field: &str,
) -> Result<Map<String, Value>, String> {
    let Some(record) = value.as_object() else {
        return Err(invalid(field, "must be an object"));
    };
    let mut out = Map::new();
    out.insert(
        "manifest".to_string(),
        Value::String(validated_manifest_path(
            repo_dir,
            record.get("manifest").unwrap_or(&Value::Null),
            &format!("{field}.manifest"),
        )?),
    );
    out.insert(
        "sheet".to_string(),
        Value::String(validated_manifest_path(
            repo_dir,
            record.get("sheet").unwrap_or(&Value::Null),
            &format!("{field}.sheet"),
        )?),
    );
    out.insert(
        "decisions".to_string(),
        Value::String(validated_manifest_path(
            repo_dir,
            record.get("decisions").unwrap_or(&Value::Null),
            &format!("{field}.decisions"),
        )?),
    );
    let Some(glossaries) = record.get("glossaries").and_then(Value::as_array) else {
        return Err(invalid(
            &format!("{field}.glossaries"),
            "must be a list of repository paths",
        ));
    };
    let mut list = Vec::new();
    for (index, entry) in glossaries.iter().enumerate() {
        list.push(Value::String(validated_manifest_path(
            repo_dir,
            entry,
            &format!("{field}.glossaries[{index}]"),
        )?));
    }
    out.insert("glossaries".to_string(), Value::Array(list));
    out.insert(
        "baselines".to_string(),
        Value::Object(validated_manifest_path_record(
            repo_dir,
            record.get("baselines"),
            &format!("{field}.baselines"),
        )?),
    );
    out.insert(
        "live".to_string(),
        Value::Object(validated_manifest_path_record(
            repo_dir,
            record.get("live"),
            &format!("{field}.live"),
        )?),
    );
    if let Some(significance) = record.get("significance") {
        out.insert(
            "significance".to_string(),
            Value::String(validated_manifest_path(
                repo_dir,
                significance,
                &format!("{field}.significance"),
            )?),
        );
    }
    for (key, name) in [("prStyle", "prStyle"), ("prKnowledge", "prKnowledge")] {
        if let Some(path) = record.get(key) {
            out.insert(
                name.to_string(),
                Value::String(validated_manifest_path(
                    repo_dir,
                    path,
                    &format!("{field}.{name}"),
                )?),
            );
        }
    }
    Ok(out)
}

fn read_manifest(repo_dir: &Path) -> Result<Option<Value>, String> {
    let path = codebase_root(repo_dir).join("manifest.json");
    if !path.exists() {
        return Ok(None);
    }
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("manifest.json is not valid JSON: {error}"))?;
    let parsed: Value = serde_json::from_str(&source)
        .map_err(|error| format!("manifest.json is not valid JSON: {error}"))?;
    if !is_record(&parsed) || parsed.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err("manifest.json has an unsupported version".to_string());
    }
    let mut manifest = parsed.as_object().cloned().unwrap_or_default();
    manifest.insert(
        "paths".to_string(),
        Value::Object(validated_manifest_paths(
            repo_dir,
            parsed.get("paths").unwrap_or(&Value::Null),
            "manifest.json.paths",
        )?),
    );
    Ok(Some(Value::Object(manifest)))
}

fn read_decisions(repo_dir: &Path) -> Result<Vec<Value>, String> {
    let path = codebase_root(repo_dir).join("decisions.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("decisions.json is not valid JSON: {error}"))?;
    let parsed: Value = serde_json::from_str(&source)
        .map_err(|error| format!("decisions.json is not valid JSON: {error}"))?;
    let Some(items) = parsed.as_array() else {
        return Err("decisions.json is not a list".to_string());
    };
    let mut decisions = Vec::new();
    for (index, entry) in items.iter().enumerate() {
        let Some(record) = entry.as_object() else {
            return Err(invalid(&format!("decisions[{index}]"), "must be an object"));
        };
        let action = record
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if action != "confirm" && action != "reject" {
            return Err(invalid(
                &format!("decisions[{index}].action"),
                "must be confirm or reject",
            ));
        }
        let reason = match record.get("reason") {
            None | Some(Value::Null) => Value::Null,
            Some(Value::String(text)) => Value::String(text.clone()),
            Some(_) => {
                return Err(invalid(
                    &format!("decisions[{index}].reason"),
                    "must be a string or null",
                ))
            }
        };
        let date = record
            .get("date")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !date_pattern().is_match(date) {
            return Err(invalid(
                &format!("decisions[{index}].date"),
                "must be a YYYY-MM-DD date",
            ));
        }
        decisions.push(json!({
            "context": text_value(record.get("context").unwrap_or(&Value::Null), &format!("decisions[{index}].context"), 120)?,
            "id": text_value(record.get("id").unwrap_or(&Value::Null), &format!("decisions[{index}].id"), 120)?,
            "action": action,
            "reason": reason,
            "date": date,
        }));
    }
    Ok(decisions)
}

fn collision_at(repo_dir: &Path, name: &str) -> Option<String> {
    let path = live_skill_path(repo_dir, name);
    if !path.exists() {
        return None;
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return Some(format!(
            "{name} is unreadable, so Codebase will not replace it"
        ));
    };
    let parsed = match parse_skill(&text, name) {
        Ok(parsed) => parsed,
        Err(error) => {
            let cause = error.lines().next().unwrap_or_default();
            return Some(format!("{cause}, so Codebase will not replace it"));
        }
    };
    if parsed
        .fields
        .get("metadata.devboard-managed")
        .map(String::as_str)
        != Some("true")
    {
        return Some(format!(
            "{name} is an unmanaged skill, so Codebase will not replace it"
        ));
    }
    let family = parsed
        .fields
        .get("metadata.devboard-family")
        .cloned()
        .unwrap_or_else(|| "prepare".to_string());
    if family != "discover" {
        return Some(format!(
            "{name} belongs to the {family} family, so Codebase will not replace it"
        ));
    }
    None
}

/// Removes the artifacts and the managed skill the retired Contribution agent
/// wrote. An unmarked host skill of the same name belongs to the host and is
/// left alone.
fn contribution_cleanup(repo_dir: &Path, deletions: &mut Vec<PathBuf>) {
    let artifact = repo_dir.join(".omp/codebase/contribution.json");
    if artifact.is_file() {
        deletions.push(artifact);
    }
    let baseline = baseline_path(repo_dir, "discover-contribution");
    if baseline.is_file() {
        deletions.push(baseline);
    }
    let live = live_skill_path(repo_dir, "discover-contribution");
    let managed = fs::read_to_string(&live)
        .ok()
        .and_then(|text| parse_skill(&text, "discover-contribution").ok())
        .map(|parsed| {
            parsed
                .fields
                .get("metadata.devboard-managed")
                .map(String::as_str)
                == Some("true")
                && parsed
                    .fields
                    .get("metadata.devboard-family")
                    .map(String::as_str)
                    == Some("discover")
        })
        .unwrap_or(false);
    if managed {
        deletions.push(live);
    }
}

/// Reads the published knowledge document this checkout already holds, when
/// there is one. A damaged document is an error: a merge that cannot read what
/// it would extend must not overwrite it.
fn read_published_pr_knowledge(repo_dir: &Path) -> Result<Option<Value>, String> {
    let path = repo_dir.join(".omp/codebase/pr-comment-knowledge.json");
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("pr-comment-knowledge.json is unreadable: {error}"))?;
    let raw: Value = serde_json::from_str(&text)
        .map_err(|error| format!("pr-comment-knowledge.json is not valid JSON: {error}"))?;
    if !is_record(&raw) || raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err("pr-comment-knowledge.json has an unsupported version".to_string());
    }
    Ok(Some(raw))
}

fn previous_facts(previous: &Value, key: &str) -> Vec<String> {
    previous
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn knowledge_skill_body(
    project: &str,
    reviewed: Option<(i64, i64)>,
    rules: &[String],
    pitfalls: &[String],
    open: &[String],
) -> String {
    let range = reviewed
        .map(|(from, to)| format!("PRs #{from}–#{to}"))
        .unwrap_or_else(|| "no pull request".to_string());
    let mut out = vec![
        format!("# Pull request knowledge — {project}"),
        String::new(),
        format!(
            "Rules and pitfalls from human pull request comments only ({range}); no descriptions, diffs, commits, or bots. Generated by the `/discover-pr-knowledge` command; do not hand-edit."
        ),
        String::new(),
    ];
    for (heading, facts) in [("Rules", rules), ("Pitfalls", pitfalls), ("Open", open)] {
        if facts.is_empty() {
            continue;
        }
        out.push(format!("## {heading}"));
        out.push(String::new());
        for fact in facts {
            out.push(format!("- {fact}"));
        }
        out.push(String::new());
    }
    out.join("\n")
}

/// Merges one staged knowledge slice into the published document. The
/// processed set only grows, the reviewed range follows it, and a slice with
/// no new pull request leaves the facts exactly as they were. New evidence is
/// authoritative for the facts: the agent has already narrowed, replaced, or
/// removed whatever the new comments contradicted.
fn merge_pr_knowledge(
    previous: Option<&Value>,
    staged: &StagedPrKnowledge,
    project: &str,
    freshness: &Value,
) -> Result<(Value, StagedSkill), String> {
    let previous_processed: Vec<i64> = previous
        .map(|document| {
            document
                .get("processed")
                .and_then(Value::as_array)
                .map(|numbers| numbers.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let selected: Vec<i64> = if staged.requested_count == 0 {
        staged.pull_requests.clone()
    } else {
        staged
            .pull_requests
            .iter()
            .take(usize::try_from(staged.requested_count).unwrap_or(usize::MAX))
            .copied()
            .collect()
    };
    if selected.is_empty() {
        return Err("the requested count selected no pull request".to_string());
    }
    let mut processed: Vec<i64> = previous_processed.clone();
    for number in &selected {
        if !processed.contains(number) {
            processed.push(*number);
        }
    }
    processed.sort_unstable();
    let new_count = selected
        .iter()
        .filter(|number| !previous_processed.contains(number))
        .count();
    let (rules, pitfalls, open) = match previous {
        Some(document) if new_count == 0 => (
            previous_facts(document, "rules"),
            previous_facts(document, "pitfalls"),
            previous_facts(document, "open"),
        ),
        _ => (
            staged.rules.clone(),
            staged.pitfalls.clone(),
            staged.open.clone(),
        ),
    };
    let reviewed = processed
        .first()
        .zip(processed.last())
        .map(|(from, to)| (*from, *to));
    let selection = if staged.requested_count == 0 {
        json!({"kind": "all", "count": 0})
    } else {
        json!({"kind": "newest", "count": staged.requested_count})
    };
    let document = json!({
        "schemaVersion": 1,
        "freshness": freshness,
        "project": project,
        "requestedCount": staged.requested_count,
        "selection": selection,
        "processed": processed,
        "reviewedRange": reviewed
            .map(|(from, to)| json!({"from": from, "to": to}))
            .unwrap_or(Value::Null),
        "rules": rules,
        "pitfalls": pitfalls,
        "open": open,
    });
    let description = format!(
        "Read before implementing or reviewing a change in {project}: durable rules and pitfalls learned from human pull request comments there."
    );
    let body = knowledge_skill_body(project, reviewed, &rules, &pitfalls, &open);
    let text = discover_skill_text("pr-comment-knowledge", &description, &body);
    let skill = validate_prose_skill_text(
        "pr-comment-knowledge",
        &text,
        "skills/pr-comment-knowledge/SKILL.md",
    )?;
    Ok((document, skill))
}

fn merge_glossary(existing: Option<&Glossary>, staged: &Glossary) -> Glossary {
    let Some(existing) = existing else {
        return staged.clone();
    };
    let mut preserved: Vec<Concept> = Vec::new();
    for concept in &staged.concepts {
        let previous = existing
            .concepts
            .iter()
            .find(|entry| entry.id == concept.id);
        match previous {
            Some(previous)
                if previous.status == "confirmed" || previous.status == "invalidated" =>
            {
                let mut merged = previous.clone();
                merged.grounding = concept.grounding.clone();
                preserved.push(merged);
            }
            _ => preserved.push(concept.clone()),
        }
    }
    let seen: HashSet<String> = preserved.iter().map(|concept| concept.id.clone()).collect();
    for previous in &existing.concepts {
        if previous.status != "confirmed" && previous.status != "invalidated" {
            continue;
        }
        if seen.contains(&previous.id) {
            continue;
        }
        preserved.push(previous.clone());
    }
    preserved.sort_by(|left, right| left.id.cmp(&right.id));
    Glossary {
        bounded_context: staged.bounded_context.clone(),
        titles: staged.titles.clone(),
        concepts: preserved,
    }
}

fn read_published_glossaries(
    repo_dir: &Path,
    manifest: Option<&Value>,
) -> Result<Vec<Glossary>, String> {
    let Some(manifest) = manifest else {
        return Ok(Vec::new());
    };
    let host = host_files(repo_dir);
    let mut glossaries = Vec::new();
    if let Some(paths) = manifest
        .get("paths")
        .and_then(|paths| paths.get("glossaries"))
        .and_then(Value::as_array)
    {
        for entry in paths {
            let Some(relative) = entry.as_str() else {
                continue;
            };
            let text = fs::read_to_string(repo_dir.join(relative))
                .map_err(|error| format!("{relative} is unreadable: {error}"))?;
            glossaries.push(parse_glossary(
                &text, relative, repo_dir, &host, true, false,
            )?);
        }
    }
    Ok(glossaries)
}

struct SkillPublication {
    entry: Value,
    writes: Vec<FileWrite>,
}

fn publish_skill(
    repo_dir: &Path,
    staged: &StagedSkill,
    previous: Option<&Value>,
) -> SkillPublication {
    let name = staged.name.as_str();
    let baseline = staged.text.clone();
    let baseline_hash = sha256_hex(baseline.as_bytes());
    let live_path = live_skill_path(repo_dir, name);
    let mut writes = vec![FileWrite {
        path: baseline_path(repo_dir, name),
        content: baseline.clone(),
    }];
    let state;
    let mut current_hash: Value;
    if !live_path.exists() {
        if previous.is_none() {
            state = "generated";
            current_hash = Value::String(baseline_hash.clone());
            writes.push(FileWrite {
                path: live_path,
                content: baseline,
            });
        } else {
            state = "missing";
            current_hash = Value::Null;
        }
    } else {
        let live_text = fs::read_to_string(&live_path).unwrap_or_default();
        let live_hash = sha256_hex(live_text.as_bytes());
        current_hash = Value::String(live_hash.clone());
        let previous_baseline = previous
            .and_then(|entry| entry.get("baselineHash"))
            .and_then(Value::as_str);
        let decided = if previous.is_some() {
            live_hash != previous_baseline.unwrap_or_default()
        } else {
            live_hash != baseline_hash
        };
        if decided {
            state = "edited";
        } else {
            state = "generated";
            current_hash = Value::String(baseline_hash.clone());
            writes.push(FileWrite {
                path: live_path,
                content: baseline,
            });
        }
    }
    SkillPublication {
        entry: json!({
            "name": name,
            "baselineHash": baseline_hash,
            "currentHash": current_hash,
            "state": state,
        }),
        writes,
    }
}

pub struct PublishOutcome {
    pub manifest: Value,
    pub warnings: Vec<String>,
}

/// Validates and publishes exactly one agent's slice.
pub fn publish_agent_staged(
    repo_dir: &Path,
    run_id: &str,
    facts: &HostFacts,
    staging_dir: &Path,
    project: &str,
    agent: &str,
) -> Result<PublishOutcome, String> {
    let ownership =
        agent_ownership(agent).ok_or_else(|| format!("unknown Discover agent: {agent}"))?;
    let discovered_at = iso_now();
    let freshness = json!({
        "project": project,
        "commit": facts.commit,
        "dirty": facts.dirty,
        "discoveredAt": discovered_at,
        "fingerprint": facts.fingerprint,
    });
    let mut staged = validate_agent_staged(repo_dir, staging_dir, &freshness, agent)?;
    for name in &ownership.skills {
        if let Some(collision) = collision_at(repo_dir, name) {
            return Err(collision);
        }
    }
    let previous_manifest = read_manifest(repo_dir)?;
    let previous_paths = match &previous_manifest {
        Some(manifest) => Some(validated_manifest_paths(
            repo_dir,
            manifest.get("paths").unwrap_or(&Value::Null),
            "manifest.json.paths",
        )?),
        None => None,
    };
    let mut skill_entries: Map<String, Value> = Map::new();
    if let Some(manifest) = &previous_manifest {
        if let Some(skills) = manifest.get("skills").and_then(Value::as_array) {
            for entry in skills {
                if let Some(name) = entry.get("name").and_then(Value::as_str) {
                    skill_entries.insert(name.to_string(), entry.clone());
                }
            }
        }
    }
    let previous_skills = skill_entries.clone();
    let mut writes: Vec<FileWrite> = Vec::new();
    let mut deletions: Vec<PathBuf> = Vec::new();
    contribution_cleanup(repo_dir, &mut deletions);
    let mut merged_glossaries: Option<Vec<Glossary>> = None;
    if ownership.glossary {
        let previous_glossaries = read_published_glossaries(repo_dir, previous_manifest.as_ref())?;
        let mut merged: Vec<Glossary> = staged
            .glossaries
            .iter()
            .map(|glossary| {
                let previous = previous_glossaries
                    .iter()
                    .find(|candidate| candidate.bounded_context == glossary.bounded_context);
                merge_glossary(previous, glossary)
            })
            .collect();
        for previous in &previous_glossaries {
            if staged
                .glossaries
                .iter()
                .any(|glossary| glossary.bounded_context == previous.bounded_context)
            {
                continue;
            }
            if previous
                .concepts
                .iter()
                .any(|concept| concept.status == "confirmed" || concept.status == "invalidated")
            {
                merged.push(previous.clone());
            }
        }
        merged.sort_by(|left, right| left.bounded_context.cmp(&right.bounded_context));
        for glossary in &mut merged {
            for concept in &mut glossary.concepts {
                if concept.status == "proposed" || concept.status == "unconfirmed" {
                    concept.status = "confirmed".to_string();
                }
            }
        }
        let staged_significance = staged
            .significance
            .clone()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let previous_significance = previous_paths
            .as_ref()
            .and_then(|paths| paths.get("significance"))
            .and_then(Value::as_str)
            .map(|path| read_significance(repo_dir, path, &merged))
            .unwrap_or_else(|| Value::Object(Map::new()));
        let mut contexts = Map::new();
        for glossary in &merged {
            let context = &glossary.bounded_context;
            let entries = staged_significance
                .get(context)
                .or_else(|| previous_significance.get(context));
            if let Some(entries) = entries {
                contexts.insert(context.clone(), entries.clone());
            }
        }
        writes.push(FileWrite {
            path: significance_path(repo_dir),
            content: render_json(&json!({
                "schemaVersion": 1,
                "contexts": Value::Object(contexts),
            })),
        });
        for glossary in &merged {
            writes.push(FileWrite {
                path: glossary_path(repo_dir, &glossary.bounded_context),
                content: render_glossary(glossary),
            });
        }
        let desired: HashSet<PathBuf> = merged
            .iter()
            .map(|glossary| glossary_path(repo_dir, &glossary.bounded_context))
            .collect();
        let glossary_root = codebase_root(repo_dir).join("glossary");
        if let Ok(entries) = fs::read_dir(&glossary_root) {
            for entry in entries.flatten() {
                let absolute = entry.path();
                if !desired.contains(&absolute) && absolute.is_file() {
                    deletions.push(absolute);
                }
            }
        }
        merged_glossaries = Some(merged);
    }
    if ownership.pr_style {
        let Some(pr_style) = &staged.pr_style else {
            return Err("the agent left no pr-style.json".to_string());
        };
        writes.push(FileWrite {
            path: repo_dir.join(".omp/codebase/pr-style.json"),
            content: render_json(&json!({
                "schemaVersion": 1,
                "freshness": freshness,
                "description": pr_style.description,
                "body": pr_style.body,
                "facts": pr_style.facts,
            })),
        });
    }
    if ownership.pr_knowledge {
        let Some(knowledge) = &staged.pr_knowledge else {
            return Err("the agent left no pr-comment-knowledge.json".to_string());
        };
        let previous = read_published_pr_knowledge(repo_dir)?;
        let (document, skill) =
            merge_pr_knowledge(previous.as_ref(), knowledge, project, &freshness)?;
        writes.push(FileWrite {
            path: repo_dir.join(".omp/codebase/pr-comment-knowledge.json"),
            content: render_json(&document),
        });
        staged
            .skills
            .retain(|skill| skill.name != "pr-comment-knowledge");
        staged.skills.push(skill);
    }
    for staged_skill in &staged.skills {
        let publication = publish_skill(
            repo_dir,
            staged_skill,
            previous_skills.get(&staged_skill.name),
        );
        skill_entries.insert(staged_skill.name.clone(), publication.entry);
        writes.extend(publication.writes);
    }
    let mut sheet_digest = match &previous_manifest {
        Some(manifest) => manifest.get("sheetDigest").cloned().unwrap_or(Value::Null),
        None => Value::Null,
    };
    let mut sheet_path = previous_paths
        .as_ref()
        .and_then(|paths| paths.get("sheet").cloned());
    if ownership.sheet {
        let Some(sheet) = &staged.sheet else {
            return Err("the agent left no sheet.json".to_string());
        };
        sheet_digest = Value::String(sheet_digest_of(sheet));
        sheet_path = Some(Value::String(".omp/codebase/sheet.json".to_string()));
        writes.push(FileWrite {
            path: repo_dir.join(".omp/codebase/sheet.json"),
            content: render_json(sheet),
        });
    }
    let ordered_skills: Vec<Value> = DISCOVER_SKILLS
        .iter()
        .filter_map(|name| skill_entries.get(*name).cloned())
        .collect();
    let glossary_digests = match &merged_glossaries {
        Some(glossaries) => {
            let mut digests = Map::new();
            for glossary in glossaries {
                digests.insert(
                    glossary.bounded_context.clone(),
                    Value::String(glossary_digest(glossary)),
                );
            }
            Value::Object(digests)
        }
        None => previous_manifest
            .as_ref()
            .and_then(|manifest| manifest.get("glossaryDigests").cloned())
            .unwrap_or_else(|| Value::Object(Map::new())),
    };
    let mut paths = Map::new();
    paths.insert(
        "manifest".to_string(),
        Value::String(".omp/codebase/manifest.json".to_string()),
    );
    paths.insert(
        "sheet".to_string(),
        sheet_path.unwrap_or_else(|| Value::String(".omp/codebase/sheet.json".to_string())),
    );
    paths.insert(
        "decisions".to_string(),
        Value::String(".omp/codebase/decisions.json".to_string()),
    );
    if let Some(glossaries) = &merged_glossaries {
        paths.insert(
            "glossaries".to_string(),
            Value::Array(
                glossaries
                    .iter()
                    .map(|glossary| {
                        Value::String(format!(
                            ".omp/codebase/glossary/{}.glossary.yaml",
                            glossary.bounded_context
                        ))
                    })
                    .collect(),
            ),
        );
    } else {
        paths.insert(
            "glossaries".to_string(),
            previous_paths
                .as_ref()
                .and_then(|paths| paths.get("glossaries").cloned())
                .unwrap_or_else(|| Value::Array(Vec::new())),
        );
    }
    let mut baselines = Map::new();
    let mut live = Map::new();
    for entry in &ordered_skills {
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
        baselines.insert(
            name.to_string(),
            Value::String(format!(".omp/codebase/skills/{name}/SKILL.md")),
        );
        live.insert(
            name.to_string(),
            Value::String(format!(".omp/skills/{name}/SKILL.md")),
        );
    }
    paths.insert("baselines".to_string(), Value::Object(baselines));
    paths.insert("live".to_string(), Value::Object(live));
    let significance = if ownership.glossary || previous_paths.is_none() {
        Value::String(".omp/codebase/significance.json".to_string())
    } else {
        previous_paths
            .as_ref()
            .and_then(|paths| paths.get("significance").cloned())
            .unwrap_or(Value::Null)
    };
    if previous_paths.is_none() && !ownership.glossary {
        // A skill-only first publication carries no sidecar path at all.
    } else if significance.is_null() {
        // A host published before the sidecar existed keeps its manifest free
        // of the path until a glossary agent republishes.
    } else {
        paths.insert("significance".to_string(), significance);
    }
    let pr_style_path = if ownership.pr_style {
        Some(Value::String(".omp/codebase/pr-style.json".to_string()))
    } else {
        previous_paths
            .as_ref()
            .and_then(|paths| paths.get("prStyle").cloned())
    };
    if let Some(path) = pr_style_path {
        paths.insert("prStyle".to_string(), path);
    }
    let pr_knowledge_path = if ownership.pr_knowledge {
        Some(Value::String(
            ".omp/codebase/pr-comment-knowledge.json".to_string(),
        ))
    } else {
        previous_paths
            .as_ref()
            .and_then(|paths| paths.get("prKnowledge").cloned())
    };
    if let Some(path) = pr_knowledge_path {
        paths.insert("prKnowledge".to_string(), path);
    }
    let manifest = json!({
        "schemaVersion": 1,
        "fingerprint": facts.fingerprint,
        "publishedAt": iso_now(),
        "runId": run_id,
        "sheetDigest": sheet_digest,
        "glossaryDigests": glossary_digests,
        "skills": ordered_skills,
        "paths": Value::Object(paths),
    });
    let decisions = read_decisions(repo_dir)?;
    writes.push(FileWrite {
        path: repo_dir.join(".omp/codebase/manifest.json"),
        content: render_json(&manifest),
    });
    writes.push(FileWrite {
        path: repo_dir.join(".omp/codebase/decisions.json"),
        content: render_json(&Value::Array(decisions)),
    });
    write_transaction(&writes, &deletions)?;
    let warnings = live_skill_warnings(repo_dir, &manifest);
    Ok(PublishOutcome { manifest, warnings })
}

fn live_skill_warnings(repo_dir: &Path, manifest: &Value) -> Vec<String> {
    let Some(skills) = manifest.get("skills").and_then(Value::as_array) else {
        return Vec::new();
    };
    // Every skill with a live body is compared, edited or freshly generated:
    // a regeneration can contradict an edit that was made against the old
    // baseline, and an edited-versus-generated pair is exactly that case.
    let mut bodies = Vec::new();
    for entry in skills {
        let Some(name) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        if let Some(text) = crate::sampling::text_lossy(&live_skill_path(repo_dir, name)) {
            bodies.push((name.to_string(), text.to_string()));
        }
    }
    skill_contradictions(&bodies)
        .into_iter()
        .map(|(left, right, subject)| format!("{left} and {right} disagree about {subject}"))
        .collect()
}

/// The sheet with volatile fields, bounded prose, and unknown reasons removed.
fn sheet_structural_skeleton(sheet: &Value) -> Value {
    fn canonical_leaf(leaf: &Value, prose: bool) -> Value {
        let confidence = leaf.get("confidence").and_then(Value::as_str).unwrap_or("");
        let mut out = Map::new();
        let value = leaf.get("value").cloned().unwrap_or(Value::Null);
        out.insert(
            "value".to_string(),
            if prose && !value.is_null() {
                Value::String(String::new())
            } else {
                value
            },
        );
        out.insert(
            "evidence".to_string(),
            leaf.get("evidence")
                .cloned()
                .unwrap_or(Value::Array(Vec::new())),
        );
        out.insert(
            "confidence".to_string(),
            Value::String(confidence.to_string()),
        );
        if confidence == "unknown" {
            out.insert("reason".to_string(), Value::String(String::new()));
        }
        Value::Object(out)
    }
    let mut skeleton = Map::new();
    skeleton.insert(
        "schemaVersion".to_string(),
        sheet.get("schemaVersion").cloned().unwrap_or(Value::Null),
    );
    let freshness = sheet.get("freshness").cloned().unwrap_or(Value::Null);
    skeleton.insert(
        "freshness".to_string(),
        json!({
            "project": freshness.get("project").cloned().unwrap_or(Value::Null),
            "commit": freshness.get("commit").cloned().unwrap_or(Value::Null),
            "dirty": freshness.get("dirty").cloned().unwrap_or(Value::Null),
        }),
    );
    for section in DISCOVER_SHEET_SECTIONS {
        let Some(value) = sheet.get(*section) else {
            continue;
        };
        let prose = *section == "definition";
        if is_record(value) && value.get("confidence").is_some() {
            skeleton.insert(section.to_string(), canonical_leaf(value, prose));
            continue;
        }
        let Some(fields) = value.as_object() else {
            skeleton.insert(section.to_string(), value.clone());
            continue;
        };
        let mut out = Map::new();
        for (key, field) in fields {
            if is_record(field) && field.get("confidence").is_some() {
                out.insert(key.clone(), canonical_leaf(field, false));
            } else {
                out.insert(key.clone(), field.clone());
            }
        }
        skeleton.insert(section.to_string(), Value::Object(out));
    }
    Value::Object(skeleton)
}

fn sheet_digest_of(sheet: &Value) -> String {
    sha256_hex(crate::jsjson::stringify(&sheet_structural_skeleton(sheet)).as_bytes())
}

// ---------------------------------------------------------- published view

#[derive(Clone)]
pub struct SkillView {
    pub name: String,
    pub description: String,
    pub state: String,
    pub baseline: Option<String>,
    pub live: Option<String>,
    pub baseline_hash: Option<String>,
    pub current_hash: Option<String>,
}

impl SkillView {
    fn to_json(&self) -> Value {
        let optional =
            |value: &Option<String>| value.clone().map(Value::String).unwrap_or(Value::Null);
        json!({
            "name": self.name,
            "description": self.description,
            "state": self.state,
            "baseline": optional(&self.baseline),
            "live": optional(&self.live),
            "baselineHash": optional(&self.baseline_hash),
            "currentHash": optional(&self.current_hash),
        })
    }
}

#[derive(Clone)]
pub struct Artifacts {
    pub manifest: Value,
    pub sheet: Option<Value>,
    pub glossaries: Vec<Glossary>,
    pub usage: Value,
    pub significance: Value,
    pub decisions: Vec<Value>,
    pub skills: Vec<SkillView>,
    pub pr_style: Option<Value>,
    pub pr_knowledge: Option<Value>,
}

pub struct ArtifactsRead {
    pub artifacts: Option<Artifacts>,
    pub error: Option<String>,
}

struct PublishedRead {
    manifest: Value,
    sheet: Option<Value>,
    glossaries: Vec<Glossary>,
    significance: Value,
    decisions: Vec<Value>,
    pr_style: Option<Value>,
    pr_knowledge: Option<Value>,
}

fn read_significance(repo_dir: &Path, relative_path: &str, glossaries: &[Glossary]) -> Value {
    let Ok(source) = fs::read_to_string(repo_dir.join(relative_path)) else {
        return Value::Object(Map::new());
    };
    let Ok(raw) = serde_json::from_str::<Value>(&source) else {
        return Value::Object(Map::new());
    };
    if !is_record(&raw) || raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Value::Object(Map::new());
    }
    let contexts = raw.get("contexts").and_then(Value::as_object);
    let mut published = Map::new();
    for glossary in glossaries {
        let Some(entries) = contexts
            .and_then(|contexts| contexts.get(&glossary.bounded_context))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let mut scored = Map::new();
        for concept in &glossary.concepts {
            let Some(entry) = entries.get(&concept.id).and_then(Value::as_object) else {
                continue;
            };
            let Some(score) = entry
                .get("score")
                .and_then(Value::as_i64)
                .filter(|score| (0..=100).contains(score))
            else {
                continue;
            };
            let Some(reason) = entry
                .get("reason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|reason| !reason.is_empty())
            else {
                continue;
            };
            scored.insert(
                concept.id.clone(),
                json!({"score": score, "reason": reason}),
            );
        }
        if !scored.is_empty() {
            published.insert(glossary.bounded_context.clone(), Value::Object(scored));
        }
    }
    Value::Object(published)
}

fn read_pr_style_artifact(repo_dir: &Path, relative_path: &str) -> Result<Value, String> {
    let source = fs::read_to_string(repo_dir.join(relative_path))
        .map_err(|error| format!("{relative_path} is unreadable: {error}"))?;
    let raw: Value = serde_json::from_str(&source)
        .map_err(|error| format!("{relative_path} is not valid JSON: {error}"))?;
    if !is_record(&raw) || raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(format!("{relative_path} has an unsupported schemaVersion"));
    }
    if !raw.get("freshness").map(is_record).unwrap_or(false) {
        return Err(format!("{relative_path} has no freshness header"));
    }
    if !raw.get("facts").map(is_record).unwrap_or(false) {
        return Err(format!("{relative_path} has no facts object"));
    }
    if !raw.get("body").map(Value::is_string).unwrap_or(false) {
        return Err(format!("{relative_path} has no analyzer body"));
    }
    let Some(exemplars) = raw
        .get("facts")
        .and_then(|facts| facts.get("exemplars"))
        .and_then(Value::as_array)
    else {
        return Err(format!("{relative_path} has no exemplar list"));
    };
    if exemplars.is_empty() {
        return Err(format!("{relative_path} quotes no merged description"));
    }
    Ok(raw)
}

fn read_published_pr_knowledge_file(repo_dir: &Path, relative_path: &str) -> Result<Value, String> {
    let source = fs::read_to_string(repo_dir.join(relative_path))
        .map_err(|error| format!("{relative_path} is unreadable: {error}"))?;
    let raw: Value = serde_json::from_str(&source)
        .map_err(|error| format!("{relative_path} is not valid JSON: {error}"))?;
    if !is_record(&raw) || raw.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(format!("{relative_path} has an unsupported schemaVersion"));
    }
    if !raw.get("freshness").map(is_record).unwrap_or(false) {
        return Err(format!("{relative_path} has no freshness header"));
    }
    if !raw.get("processed").map(Value::is_array).unwrap_or(false) {
        return Err(format!("{relative_path} has no processed pull-request set"));
    }
    let range = raw.get("reviewedRange").unwrap_or(&Value::Null);
    if !range.is_null() && !range.is_object() {
        return Err(format!("{relative_path} has no reviewed range"));
    }
    for key in ["rules", "pitfalls", "open"] {
        if !raw.get(key).map(Value::is_array).unwrap_or(false) {
            return Err(format!("{relative_path} has no {key} list"));
        }
    }
    Ok(raw)
}

fn read_published(repo_dir: &Path) -> Result<Option<PublishedRead>, String> {
    let Some(manifest) = read_manifest(repo_dir)? else {
        return Ok(None);
    };
    let host = host_files(repo_dir);
    let mut sheet = None;
    if manifest
        .get("sheetDigest")
        .map(|digest| !digest.is_null())
        .unwrap_or(false)
    {
        let path = manifest
            .get("paths")
            .and_then(|paths| paths.get("sheet"))
            .and_then(Value::as_str)
            .unwrap_or("");
        match fs::read_to_string(repo_dir.join(path)) {
            Ok(source) => {
                let raw: Value = serde_json::from_str(&source)
                    .map_err(|error| format!("{path} is unreadable: {error}"))?;
                if !is_record(&raw) {
                    return Err(format!("{path} is not an object"));
                }
                let Some(freshness) = raw.get("freshness") else {
                    return Err(format!("{path} has no freshness header"));
                };
                if !is_record(freshness) {
                    return Err(format!("{path} has no freshness header"));
                }
                let mut content = raw.as_object().cloned().unwrap_or_default();
                content.remove("freshness");
                let header = json!({
                    "project": text_value(freshness.get("project").unwrap_or(&Value::Null), "freshness.project", 200)?,
                    "commit": text_value(freshness.get("commit").unwrap_or(&Value::Null), "freshness.commit", 64)?,
                    "dirty": freshness.get("dirty").and_then(Value::as_bool).unwrap_or(false),
                    "discoveredAt": text_value(freshness.get("discoveredAt").unwrap_or(&Value::Null), "freshness.discoveredAt", 64)?,
                    "fingerprint": text_value(freshness.get("fingerprint").unwrap_or(&Value::Null), "freshness.fingerprint", 128)?,
                });
                sheet = Some(normalize_sheet(&Value::Object(content), &header)?);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{path} is unreadable: {error}")),
        }
    }
    let mut glossaries = Vec::new();
    if let Some(paths) = manifest
        .get("paths")
        .and_then(|paths| paths.get("glossaries"))
        .and_then(Value::as_array)
    {
        for entry in paths {
            let Some(relative) = entry.as_str() else {
                continue;
            };
            let text = fs::read_to_string(repo_dir.join(relative))
                .map_err(|error| format!("{relative} is unreadable: {error}"))?;
            glossaries.push(parse_glossary(
                &text, relative, repo_dir, &host, true, false,
            )?);
        }
    }
    let significance = match manifest
        .get("paths")
        .and_then(|paths| paths.get("significance"))
        .and_then(Value::as_str)
    {
        Some(path) => read_significance(repo_dir, path, &glossaries),
        None => Value::Object(Map::new()),
    };
    let decisions = read_decisions(repo_dir)?;
    let pr_style = match manifest
        .get("paths")
        .and_then(|paths| paths.get("prStyle"))
        .and_then(Value::as_str)
    {
        Some(path) => Some(read_pr_style_artifact(repo_dir, path)?),
        None => None,
    };
    let pr_knowledge = match manifest
        .get("paths")
        .and_then(|paths| paths.get("prKnowledge"))
        .and_then(Value::as_str)
    {
        Some(path) => Some(read_published_pr_knowledge_file(repo_dir, path)?),
        None => None,
    };
    Ok(Some(PublishedRead {
        manifest,
        sheet,
        glossaries,
        significance,
        decisions,
        pr_style,
        pr_knowledge,
    }))
}

fn read_skill_view(repo_dir: &Path, manifest: &Value, name: &str) -> SkillView {
    let entry = manifest
        .get("skills")
        .and_then(Value::as_array)
        .and_then(|skills| {
            skills
                .iter()
                .find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
        });
    let baseline_file = baseline_path(repo_dir, name);
    let live_file = live_skill_path(repo_dir, name);
    let baseline = crate::sampling::text_lossy(&baseline_file).map(|text| text.to_string());
    let live = crate::sampling::text_lossy(&live_file).map(|text| text.to_string());
    let baseline_hash = baseline.as_ref().map(|text| sha256_hex(text.as_bytes()));
    let current_hash = live.as_ref().map(|text| sha256_hex(text.as_bytes()));
    let description = parse_skill(live.as_deref().or(baseline.as_deref()).unwrap_or(""), name)
        .ok()
        .and_then(|parsed| parsed.fields.get("description").cloned())
        .unwrap_or_default();
    let state = if live.is_none() {
        "missing"
    } else if (baseline_hash.is_some() && current_hash == baseline_hash)
        || entry
            .and_then(|entry| entry.get("baselineHash"))
            .and_then(Value::as_str)
            .map(|hash| Some(hash.to_string()) == current_hash)
            .unwrap_or(false)
    {
        "generated"
    } else {
        "edited"
    };
    SkillView {
        name: name.to_string(),
        description,
        state: state.to_string(),
        baseline,
        live,
        baseline_hash,
        current_hash,
    }
}

/// Reads the published artifacts from disk; never writes or repairs them.
pub fn read_artifacts(repo_dir: &Path) -> ArtifactsRead {
    match read_published(repo_dir) {
        Err(error) => ArtifactsRead {
            artifacts: None,
            error: Some(error),
        },
        Ok(None) => ArtifactsRead {
            artifacts: None,
            error: None,
        },
        Ok(Some(published)) => {
            let fingerprint = published
                .manifest
                .get("fingerprint")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let skills = DISCOVER_SKILLS
                .iter()
                .filter(|name| {
                    published
                        .manifest
                        .get("skills")
                        .and_then(Value::as_array)
                        .map(|entries| {
                            entries.iter().any(|entry| {
                                entry.get("name").and_then(Value::as_str) == Some(**name)
                            })
                        })
                        .unwrap_or(false)
                })
                .map(|name| read_skill_view(repo_dir, &published.manifest, name))
                .collect();
            let usage = glossary_usage(repo_dir, &published.glossaries, &fingerprint);
            ArtifactsRead {
                artifacts: Some(Artifacts {
                    manifest: published.manifest,
                    sheet: published.sheet,
                    glossaries: published.glossaries,
                    usage,
                    significance: published.significance,
                    decisions: published.decisions,
                    skills,
                    pr_style: published.pr_style,
                    pr_knowledge: published.pr_knowledge,
                }),
                error: None,
            }
        }
    }
}

pub fn live_warnings(repo_dir: &Path, artifacts: &Artifacts) -> Vec<String> {
    // Compare every skill whose live body exists, so an edited skill is still
    // compared with one a publication just regenerated.
    let bodies: Vec<(String, String)> = artifacts
        .skills
        .iter()
        .filter_map(|skill| skill.live.clone().map(|live| (skill.name.clone(), live)))
        .collect();
    if bodies.is_empty() {
        return Vec::new();
    }
    let _ = repo_dir;
    skill_contradictions(&bodies)
        .into_iter()
        .map(|(left, right, subject)| format!("{left} and {right} disagree about {subject}"))
        .collect()
}

// ------------------------------------------------------- workspace cache

/// One workspace read: the work it performed, so a caller can see that an
/// unchanged workspace was answered from the cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceRead {
    /// Files whose contents were read and hashed on this read.
    pub hashed: usize,
    /// Files whose digest was reused because its metadata signature held.
    pub reused: usize,
    /// Whether the published artifacts were parsed on this read.
    pub parsed: bool,
}

fn entry_signature_of(path: &Path) -> String {
    fs::symlink_metadata(path)
        .map(|metadata| entry_signature(&metadata))
        .unwrap_or_else(|_| "missing".to_string())
}

/// Every file `read_artifacts` reads, with the signature each held when the
/// cached snapshot was parsed. The manifest comes first: its own signature
/// decides whether the set still describes the publication.
fn artifact_signatures(root: &Path, artifacts: Option<&Artifacts>) -> Vec<(PathBuf, String)> {
    let mut paths = vec![
        codebase_root(root).join("manifest.json"),
        codebase_root(root).join("decisions.json"),
    ];
    if let Some(artifacts) = &artifacts {
        let manifest = &artifacts.manifest;
        let field = |name: &str| {
            manifest
                .get("paths")
                .and_then(|paths| paths.get(name))
                .and_then(Value::as_str)
        };
        if let Some(path) = field("sheet") {
            paths.push(root.join(path));
        }
        if let Some(entries) = manifest
            .get("paths")
            .and_then(|paths| paths.get("glossaries"))
            .and_then(Value::as_array)
        {
            paths.extend(
                entries
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|path| root.join(path)),
            );
        }
        for name in ["significance", "prStyle", "prKnowledge"] {
            if let Some(path) = field(name) {
                paths.push(root.join(path));
            }
        }
        for skill in &artifacts.skills {
            paths.push(baseline_path(root, &skill.name));
            paths.push(live_skill_path(root, &skill.name));
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let signature = entry_signature_of(&path);
            (path, signature)
        })
        .collect()
}

/// The parsed publication and the host fingerprint of one tree, each rebuilt
/// only when a file it covers changed. `GET /discoveries/workspace` polls this
/// on a timer, so a read with no change behind it must touch no file content.
#[derive(Default)]
pub struct WorkspaceCache {
    root: PathBuf,
    /// The signatures the cached artifacts were parsed from; `None` before the
    /// first read of this root.
    signatures: Option<Vec<(PathBuf, String)>>,
    artifacts: Option<Artifacts>,
    read_error: Option<String>,
    warnings: Vec<String>,
    stale: bool,
    /// The last content digest of each file, kept while its signature holds.
    digests: HashMap<String, (String, String)>,
    fingerprint: Option<String>,
}

impl WorkspaceCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    /// Re-reads `root`, reusing every digest and parsed artifact whose file
    /// signature still matches. The whole-tree fingerprint is computed only
    /// when `fingerprint` is set: staleness matters for the host target alone.
    pub fn read(&mut self, root: &Path, fingerprint: bool) -> WorkspaceRead {
        if self.root.as_path() != root {
            *self = WorkspaceCache::new(root.to_path_buf());
        }
        let mut read = WorkspaceRead::default();
        self.refresh_artifacts(&mut read);
        if fingerprint {
            let current = self.current_fingerprint(&mut read);
            self.stale = self.artifacts.as_ref().is_some_and(|artifacts| {
                artifacts
                    .manifest
                    .get("fingerprint")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    != current
            });
            self.fingerprint = Some(current);
        } else {
            self.stale = false;
            self.fingerprint = None;
        }
        read
    }

    fn refresh_artifacts(&mut self, read: &mut WorkspaceRead) {
        let manifest = codebase_root(&self.root).join("manifest.json");
        let manifest_signature = entry_signature_of(&manifest);
        if let Some(signatures) = &self.signatures {
            if signatures.first().map(|(_, signature)| signature) == Some(&manifest_signature)
                && signatures[1..]
                    .iter()
                    .all(|(path, signature)| entry_signature_of(path) == *signature)
            {
                return;
            }
        }
        read.parsed = true;
        let parsed = read_artifacts(&self.root);
        self.signatures = Some(artifact_signatures(&self.root, parsed.artifacts.as_ref()));
        self.warnings = parsed
            .artifacts
            .as_ref()
            .map(|artifacts| live_warnings(&self.root, artifacts))
            .unwrap_or_default();
        self.artifacts = parsed.artifacts;
        self.read_error = parsed.error;
    }

    fn current_fingerprint(&mut self, read: &mut WorkspaceRead) -> String {
        let files = host_files(&self.root);
        let mut digests = String::new();
        let mut entries = HashMap::with_capacity(files.len());
        for path in files {
            let absolute = self.root.join(&path);
            let signature = entry_signature_of(&absolute);
            let digest = match self.digests.get(&path) {
                Some((cached, digest)) if *cached == signature => {
                    read.reused += 1;
                    digest.clone()
                }
                _ => {
                    read.hashed += 1;
                    entry_digest(&absolute)
                }
            };
            digests.push_str(&path);
            digests.push('\u{0}');
            digests.push_str(&digest);
            digests.push('\u{0}');
            entries.insert(path, (signature, digest));
        }
        self.digests = entries;
        sha256_hex(digests.as_bytes())
    }

    pub fn artifacts(&self) -> Option<&Artifacts> {
        self.artifacts.as_ref()
    }

    pub fn read_error(&self) -> Option<&str> {
        self.read_error.as_deref()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn stale(&self) -> bool {
        self.stale
    }

    pub fn fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }
}

// ------------------------------------------------------- derived payloads

/// A recorded command paired with the installed invocation that runs it.
pub fn declared_command_aliases(root: &Path) -> Value {
    let Ok(source) = fs::read_to_string(root.join("package.json")) else {
        return Value::Array(Vec::new());
    };
    let Ok(manifest) = serde_json::from_str::<Value>(&source) else {
        return Value::Array(Vec::new());
    };
    let Some(scripts) = manifest.get("scripts").and_then(Value::as_object) else {
        return Value::Array(Vec::new());
    };
    let mut names: Vec<&String> = scripts.keys().collect();
    names.sort_by(|left, right| {
        if left.as_str() == "test" {
            std::cmp::Ordering::Less
        } else if right.as_str() == "test" {
            std::cmp::Ordering::Greater
        } else {
            left.cmp(right)
        }
    });
    let mut aliases: Vec<(String, String)> = Vec::new();
    for name in names {
        let Some(body) = scripts.get(name).and_then(Value::as_str) else {
            continue;
        };
        let command = body.split_whitespace().collect::<Vec<_>>().join(" ");
        if command.is_empty() || aliases.iter().any(|(existing, _)| existing == &command) {
            continue;
        }
        let alias = if name == "test" {
            "npm test".to_string()
        } else {
            format!("npm run {name}")
        };
        aliases.push((command, alias));
    }
    aliases.sort_by(|left, right| left.0.cmp(&right.0));
    Value::Array(
        aliases
            .into_iter()
            .map(|(command, alias)| json!({"command": command, "alias": alias}))
            .collect(),
    )
}

fn dependency_name(line: &str) -> String {
    let token = line.split_whitespace().next().unwrap_or("");
    match token.rfind('@') {
        Some(index) if index > 0 => token[..index].to_string(),
        _ => token.to_string(),
    }
}

fn dependency_candidates(node: &Value, names: &mut std::collections::BTreeSet<String>) {
    match node {
        Value::String(text) => {
            let name = dependency_name(text);
            if !name.is_empty() {
                names.insert(name);
            }
        }
        Value::Array(items) => {
            for entry in items {
                dependency_candidates(entry, names);
            }
        }
        Value::Object(record) => {
            if record.contains_key("confidence") && record.contains_key("evidence") {
                if let Some(value) = record.get("value") {
                    dependency_candidates(value, names);
                }
                return;
            }
            for value in record.values() {
                dependency_candidates(value, names);
            }
        }
        _ => {}
    }
}

fn normalize_repository_url(raw: &str, directory: Option<&str>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    static SHORTHAND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^github:([\w.-]+)/([\w.-]+?)(?:\.git)?$").expect("a shorthand")
    });
    if let Some(captures) = SHORTHAND.captures(trimmed) {
        return Some(format!(
            "https://github.com/{}/{}",
            captures.get(1)?.as_str(),
            captures.get(2)?.as_str()
        ));
    }
    let mut candidate = trimmed.strip_prefix("git+").unwrap_or(trimmed).to_string();
    static SCP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^git@([^:\s]+):(.+)$").expect("an scp URL"));
    if let Some(captures) = SCP.captures(&candidate) {
        candidate = format!(
            "https://{}/{}",
            captures.get(1)?.as_str(),
            captures.get(2)?.as_str()
        );
    }
    candidate = candidate
        .strip_prefix("ssh://git@")
        .map(|rest| format!("https://{rest}"))
        .unwrap_or(candidate);
    candidate = candidate
        .strip_prefix("git://")
        .map(|rest| format!("https://{rest}"))
        .unwrap_or(candidate);
    let url = url::Url::parse(&candidate).ok()?;
    if url.scheme() != "https" && url.scheme() != "http" {
        return None;
    }
    let path = url
        .path()
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .trim_start_matches('/')
        .to_string();
    if path.is_empty() {
        return None;
    }
    let base = format!(
        "{}://{}{}/{path}",
        url.scheme(),
        url.host_str().unwrap_or(""),
        url.port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default()
    );
    let Some(directory) = directory.filter(|directory| !directory.is_empty()) else {
        return Some(base);
    };
    if url.host_str() != Some("github.com") {
        return Some(base);
    }
    let web = directory
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            url::form_urlencoded::byte_serialize(segment.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        })
        .collect::<Vec<_>>()
        .join("/");
    Some(format!("{base}/tree/HEAD/{web}"))
}

/// Directories whose `node_modules` may hold an installed package: the
/// repository root first, then the directory of every manifest the sheet
/// records. A manifest path that is absolute or escapes the repository
/// contributes nothing.
fn install_roots(repo_dir: &Path, sheet: &Value) -> Vec<PathBuf> {
    let mut roots = vec![repo_dir.to_path_buf()];
    let manifests = sheet
        .get("runtime")
        .and_then(|runtime| runtime.get("manifests"))
        .and_then(|leaf| leaf.get("value"))
        .and_then(Value::as_array);
    for manifest in manifests.into_iter().flatten() {
        let Some(text) = manifest.as_str().map(str::trim) else {
            continue;
        };
        if text.is_empty() || is_absolute_path(text) {
            continue;
        }
        if text.split(['/', '\\']).any(|segment| segment == "..") {
            continue;
        }
        let Some(parent) = Path::new(text).parent() else {
            continue;
        };
        if parent.as_os_str().is_empty() {
            continue;
        }
        let root = repo_dir.join(parent);
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

fn package_repository(roots: &[PathBuf], name: &str) -> Option<String> {
    static PACKAGE_NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:@[a-z0-9][a-z0-9._-]*/)?[a-z0-9][a-z0-9._-]*$")
            .expect("a package name")
    });
    if !PACKAGE_NAME.is_match(name) || name.contains("..") {
        return None;
    }
    roots.iter().find_map(|root| {
        let mut path = root.join("node_modules");
        for segment in name.split('/') {
            path = path.join(segment);
        }
        let source = fs::read_to_string(path.join("package.json")).ok()?;
        let manifest: Value = serde_json::from_str(&source).ok()?;
        let repository = manifest.get("repository")?;
        let (raw, directory) = if let Some(text) = repository.as_str() {
            (text.to_string(), None)
        } else {
            let record = repository.as_object()?;
            (
                record.get("url").and_then(Value::as_str)?.to_string(),
                record.get("directory").and_then(Value::as_str),
            )
        };
        normalize_repository_url(&raw, directory)
    })
}

pub fn dependency_repositories(repo_dir: &Path, sheet: Option<&Value>) -> Value {
    let Some(sheet) = sheet else {
        return Value::Object(Map::new());
    };
    let mut names = std::collections::BTreeSet::new();
    if let Some(stack) = sheet.get("stack") {
        dependency_candidates(stack, &mut names);
    }
    let mut links = Map::new();
    let roots = install_roots(repo_dir, sheet);
    for name in names {
        let url = package_repository(&roots, &name)
            .or_else(|| package_repository(&roots, &name.to_lowercase()));
        if let Some(url) = url {
            links.insert(name, Value::String(url));
        }
    }
    Value::Object(links)
}

fn overview_path_link(root: &Path, reference: &Value, host: bool) -> Option<String> {
    if !host {
        return None;
    }
    let value = reference.as_str().map(str::trim).unwrap_or("");
    if value.is_empty() || is_absolute_path(value) {
        return None;
    }
    if value.split(['/', '\\']).any(|segment| segment == "..") {
        return None;
    }
    let checkout = root.canonicalize().ok()?;
    let absolute = checkout.join(value);
    let real = absolute.canonicalize().ok()?;
    if real != checkout && !real.starts_with(&checkout) {
        return None;
    }
    let encoded = absolute
        .to_string_lossy()
        .split('/')
        .map(|segment| {
            url::form_urlencoded::byte_serialize(segment.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        })
        .collect::<Vec<_>>()
        .join("/");
    Some(format!("vscode://file/{encoded}"))
}

pub fn overview_path_links(root: &Path, sheet: Option<&Value>, host: bool) -> Value {
    let Some(sheet) = sheet else {
        return Value::Object(Map::new());
    };
    if !host {
        return Value::Object(Map::new());
    }
    let mut references: Vec<String> = Vec::new();
    let leaf_value = |section: &str, field: &str| -> Option<&Vec<Value>> {
        sheet.get(section)?.get(field)?.get("value")?.as_array()
    };
    if let Some(contexts) = leaf_value("architecture", "contexts") {
        for context in contexts {
            if let Some(entry_points) = context.get("entryPoints").and_then(Value::as_array) {
                for entry in entry_points {
                    if let Some(text) = entry.as_str() {
                        references.push(text.trim().to_string());
                    }
                }
            }
        }
    }
    for (section, field) in [("architecture", "sharedKernels"), ("runtime", "manifests")] {
        if let Some(values) = leaf_value(section, field) {
            for value in values {
                if let Some(text) = value.as_str() {
                    references.push(text.trim().to_string());
                }
            }
        }
    }
    references.retain(|reference| !reference.is_empty());
    references.sort();
    references.dedup();
    let mut links = Map::new();
    for reference in references {
        if let Some(href) = overview_path_link(root, &Value::String(reference.clone()), host) {
            links.insert(reference, Value::String(href));
        }
    }
    Value::Object(links)
}

// --------------------------------------------------------- glossary usage

fn usage_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn usage_variants(labels: &[String]) -> Vec<String> {
    let mut variants = std::collections::BTreeSet::new();
    for label in labels {
        let words = usage_words(label);
        if words.is_empty() {
            continue;
        }
        let phrase = words.join(" ");
        if phrase.len() >= 2 {
            variants.insert(phrase);
        }
        if words.len() > 1 {
            variants.insert(words.join(""));
            variants.insert(words.join("_"));
            variants.insert(words.join("-"));
        }
    }
    let mut variants: Vec<String> = variants.into_iter().collect();
    variants.sort_by(|left, right| {
        if left.len() == right.len() {
            left.cmp(right)
        } else {
            right.len().cmp(&left.len())
        }
    });
    variants
}

fn count_occurrences(text: &str, term: &str) -> i64 {
    let mut count = 0;
    let mut index = 0;
    while let Some(found) = text[index..].find(term) {
        count += 1;
        index += found + term.len();
    }
    count
}

fn usage_files(repo_dir: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for path in host_files(repo_dir) {
        let absolute = repo_dir.join(&path);
        // `metadata` follows a symlink: a tracked link to a readable file is
        // host documentation and counts, exactly as the crawl reads it.
        let Ok(metadata) = fs::metadata(&absolute) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > 512 * 1024 {
            continue;
        }
        let Ok(bytes) = fs::read(&absolute) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        files.push((path, String::from_utf8_lossy(&bytes).into_owned()));
    }
    files
}

/// How many usage analyses stay cached, keyed by host revision and glossary
/// shape.
const USAGE_CACHE_MAX: usize = 8;

static USAGE_CACHE: LazyLock<Mutex<VecDeque<(String, Value)>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));

/// The cache key: the repository, the fingerprint, and every concept's id,
/// labels, and grounding. A second publish of an unchanged host with the same
/// glossary reuses the analysis instead of walking the tree again.
fn usage_key(repo_dir: &Path, fingerprint: &str, glossaries: &[Glossary]) -> String {
    let shape: Vec<Value> = glossaries
        .iter()
        .map(|glossary| {
            json!({
                "context": glossary.bounded_context,
                "concepts": glossary.concepts.iter().map(|concept| {
                    json!({
                        "id": concept.id,
                        "labels": concept
                            .pref_labels
                            .iter()
                            .chain(concept.alt_labels.iter())
                            .map(|label| label.text.clone())
                            .collect::<Vec<_>>(),
                        "grounding": concept.grounding,
                    })
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    let digest = format!(
        "{}\u{0}{fingerprint}\u{0}{}",
        repo_dir.to_string_lossy(),
        crate::jsjson::stringify(&Value::Array(shape))
    );
    sha256_hex(digest.as_bytes())
}

fn identifier_pattern() -> &'static Regex {
    static PATTERN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[A-Za-z_$][A-Za-z0-9_$]*").expect("an identifier"));
    &PATTERN
}

pub fn glossary_usage(repo_dir: &Path, glossaries: &[Glossary], fingerprint: &str) -> Value {
    let key = usage_key(repo_dir, fingerprint, glossaries);
    let cached = {
        let cache = lock(&USAGE_CACHE);
        cache
            .iter()
            .find(|(existing, _)| existing == &key)
            .map(|(_, value)| value.clone())
    };
    if let Some(cached) = cached {
        return cached;
    }
    let files = usage_files(repo_dir);
    let mut usage = Map::new();
    for glossary in glossaries {
        let mut contexts = Map::new();
        for concept in &glossary.concepts {
            let labels: Vec<String> = concept
                .pref_labels
                .iter()
                .chain(concept.alt_labels.iter())
                .map(|label| label.text.clone())
                .collect();
            let variants = usage_variants(&labels);
            let word_sets: Vec<(Vec<String>, String)> = labels
                .iter()
                .map(|label| usage_words(label))
                .filter(|words| !words.is_empty())
                .map(|words| (words.clone(), words.join("")))
                .collect();
            let grounding: HashSet<&str> = concept
                .grounding
                .iter()
                .filter_map(|entry| entry.strip_prefix("code:"))
                .collect();
            let mut count = 0;
            let mut files_with = 0;
            let mut examples: HashMap<String, (i64, bool)> = HashMap::new();
            for (path, text) in &files {
                let haystack = text.to_lowercase();
                let mut in_file = 0;
                for variant in &variants {
                    in_file += count_occurrences(&haystack, variant);
                }
                if in_file > 0 {
                    count += in_file;
                    files_with += 1;
                }
                if word_sets.is_empty() {
                    continue;
                }
                let grounded = grounding.contains(path.as_str());
                for name in identifier_pattern().find_iter(text) {
                    let name = name.as_str();
                    if name.len() < 3 || name.len() > 80 {
                        continue;
                    }
                    let lower = name.to_lowercase();
                    let matches = word_sets.iter().any(|(words, compact)| {
                        if words.len() == 1 {
                            lower.contains(&words[0])
                        } else {
                            words.iter().all(|word| lower.contains(word)) || lower.contains(compact)
                        }
                    });
                    if !matches {
                        continue;
                    }
                    let entry = examples.entry(name.to_string()).or_insert((0, false));
                    entry.0 += 1;
                    entry.1 = entry.1 || grounded;
                }
            }
            for entry in &concept.grounding {
                if let Some(name) = entry.strip_prefix("model:") {
                    let value = examples.entry(name.to_string()).or_insert((0, false));
                    value.1 = true;
                }
            }
            let mut ranked: Vec<(String, i64, bool)> = examples
                .into_iter()
                .map(|(name, (count, grounded))| (name, count, grounded))
                .collect();
            ranked.sort_by(|left, right| {
                right
                    .2
                    .cmp(&left.2)
                    .then_with(|| right.1.cmp(&left.1))
                    .then_with(|| {
                        left.0
                            .to_lowercase()
                            .cmp(&right.0.to_lowercase())
                            .then_with(|| left.0.cmp(&right.0))
                    })
            });
            let examples: Vec<Value> = ranked
                .into_iter()
                .take(8)
                .map(|(name, _, _)| Value::String(name))
                .collect();
            contexts.insert(
                concept.id.clone(),
                json!({"count": count, "files": files_with, "examples": examples}),
            );
        }
        usage.insert(glossary.bounded_context.clone(), Value::Object(contexts));
    }
    let usage = Value::Object(usage);
    {
        let mut cache = lock(&USAGE_CACHE);
        if !cache.iter().any(|(existing, _)| existing == &key) {
            cache.push_back((key, usage.clone()));
        }
        while cache.len() > USAGE_CACHE_MAX {
            cache.pop_front();
        }
    }
    usage
}
// ------------------------------------------------------------- mode state

#[derive(Clone)]
struct AgentStatus {
    state: &'static str,
    started_at: Option<String>,
    ended_at: Option<String>,
    error: Option<String>,
}

impl AgentStatus {
    fn idle() -> Self {
        Self {
            state: "idle",
            started_at: None,
            ended_at: None,
            error: None,
        }
    }

    /// The durable form of one agent's last run. Every field is needed to tell
    /// "never run" from a success and to date a failure after a restart.
    fn to_json(&self) -> Value {
        json!({
            "state": self.state,
            "startedAt": self.started_at,
            "endedAt": self.ended_at,
            "error": self.error,
        })
    }

    /// Reads one saved status. An unknown word or a non-object is refused, so a
    /// damaged entry leaves that agent at its idle default instead of inventing
    /// a result.
    fn from_json(value: &Value) -> Option<Self> {
        let record = value.as_object()?;
        let state = status_word(record.get("state")?.as_str()?)?;
        Some(Self {
            state,
            started_at: record
                .get("startedAt")
                .and_then(Value::as_str)
                .map(str::to_string),
            ended_at: record
                .get("endedAt")
                .and_then(Value::as_str)
                .map(str::to_string),
            error: record
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    /// A saved status after a restart. A run that was live when the process
    /// ended did not finish, so it is restored as a failure rather than as a
    /// live run no peer owns.
    fn restored(value: &Value) -> Option<Self> {
        let mut status = Self::from_json(value)?;
        if status.state == "running" {
            status.state = "failed";
            status.ended_at = None;
            status.error = Some("The dashboard restarted during this run.".to_string());
        }
        Some(status)
    }
}

fn status_word(value: &str) -> Option<&'static str> {
    match value {
        "idle" => Some("idle"),
        "running" => Some("running"),
        "succeeded" => Some("succeeded"),
        "failed" => Some("failed"),
        _ => None,
    }
}

/// The ISO time a published artifact was written. It answers "when did this
/// agent last succeed" for artifacts that predate the run record, and for a
/// checkout whose dashboard state was never saved.
fn iso_system_time(value: SystemTime) -> String {
    iso_time(OffsetDateTime::from(value))
}

fn file_modified_iso(path: &Path) -> Option<String> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .map(iso_system_time)
}

/// The newest glossary file's write time, the glossary agent's publication.
fn glossary_modified_iso(root: &Path) -> Option<String> {
    let directory = codebase_root(root).join("glossary");
    let entries = fs::read_dir(directory).ok()?;
    let mut newest: Option<SystemTime> = None;
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .ends_with(".glossary.yaml")
        {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else {
            continue;
        };
        if newest.is_none_or(|current| modified > current) {
            newest = Some(modified);
        }
    }
    newest.map(iso_system_time)
}

/// The artifact one agent publishes, as evidence of its last success. The
/// sheet and PR documents carry their own time, the glossary files are the
/// agent's own writes, and every skill agent owns one baseline file.
fn artifact_modified_iso(root: &Path, descriptor: &AgentDescriptor) -> Option<String> {
    match descriptor.id {
        "sheet" => file_modified_iso(&codebase_root(root).join("sheet.json")),
        "discover-glossary" => glossary_modified_iso(root),
        "discover-pr-style" => file_modified_iso(&codebase_root(root).join("pr-style.json")),
        "discover-pr-knowledge" => {
            file_modified_iso(&codebase_root(root).join("pr-comment-knowledge.json"))
        }
        _ => descriptor
            .skill
            .and_then(|skill| file_modified_iso(&baseline_path(root, skill))),
    }
}

/// One agent's last-run record as the page reads it. A status the process
/// recorded wins; an idle status falls back to the artifact the agent last
/// published, so a project discovered before this record existed does not read
/// as never run.
fn last_run_status(root: &Path, descriptor: &AgentDescriptor, status: AgentStatus) -> AgentStatus {
    if status.state != "idle" {
        return status;
    }
    match artifact_modified_iso(root, descriptor) {
        Some(at) => AgentStatus {
            state: "succeeded",
            started_at: None,
            ended_at: Some(at),
            error: None,
        },
        None => status,
    }
}

/// The saved statuses of one scope, keyed by agent id so a descriptor reorder
/// never moves a result onto the wrong agent.
fn scope_statuses_json(scope: &ScopeStatus) -> Value {
    let mut agents = Map::new();
    for (index, descriptor) in DISCOVER_AGENTS.iter().enumerate() {
        if let Some(status) = scope.statuses.get(index) {
            agents.insert(descriptor.id.to_string(), status.to_json());
        }
    }
    Value::Object(agents)
}

fn restore_scope_statuses(scope: &mut ScopeStatus, value: &Value) {
    let Some(agents) = value.as_object() else {
        return;
    };
    for (index, descriptor) in DISCOVER_AGENTS.iter().enumerate() {
        if let Some(status) = agents.get(descriptor.id).and_then(AgentStatus::restored) {
            scope.statuses[index] = status;
        }
    }
}

#[derive(Clone)]
struct Checkout {
    run_id: String,
    dir: PathBuf,
    target: RemoteRepository,
}

/// The one clone the mode allows at a time. It is recorded in the same locked
/// section that refuses a second clone, before any filesystem work or URL
/// parse, so no start can pass the check while another is still setting up.
#[derive(Clone)]
struct Cloning {
    url: String,
    /// The parsed target, known once the URL parses.
    target: Option<RemoteRepository>,
    /// The staging directory, known once this process names it.
    staging: Option<PathBuf>,
}

#[derive(Clone)]
struct Run {
    run_id: String,
    staging_dir: PathBuf,
    cwd: PathBuf,
    started_at: String,
    agent: String,
    mode: &'static str,
    activity: Vec<String>,
    question: Option<AcpQuestion>,
    remote: Option<RemoteRepository>,
    resumed: bool,
    peer: Option<Arc<DetachedPeer>>,
}

/// One scope's agent cards and its halted Run all step. The host checkout and
/// the active saved target each keep one, so a remote action never rewrites the
/// host's cards and clearing the target restores them unchanged.
#[derive(Clone)]
struct ScopeStatus {
    statuses: Vec<AgentStatus>,
    all_failed: Option<String>,
}

impl ScopeStatus {
    fn idle() -> Self {
        ScopeStatus {
            statuses: DISCOVER_AGENTS
                .iter()
                .map(|_| AgentStatus::idle())
                .collect(),
            all_failed: None,
        }
    }

    fn reset(&mut self) {
        self.all_failed = None;
        self.statuses = DISCOVER_AGENTS
            .iter()
            .map(|_| AgentStatus::idle())
            .collect();
    }
}

struct ModeState {
    run: Option<Run>,
    interrupted: bool,
    /// The target's published artifacts and host fingerprint, cached per file
    /// signature so the workspace poll parses nothing that did not change.
    snapshot: WorkspaceCache,
    /// The host checkout's own run state. A remote target never writes it, so
    /// clearing the manual target returns the host's cards untouched.
    host_status: ScopeStatus,
    /// The active saved target's run state, reset whenever a target is entered.
    remote_status: ScopeStatus,
    all_active: bool,
    /// The generation of the Run all sequence that owns the mode. A stop, an
    /// abort, and a newer claim each end the sequence holding the previous
    /// generation, so its loop can tell a cancelled sequence from its own.
    all_generation: u64,
    target: Option<RemoteRepository>,
    checkout: Option<Checkout>,
    cloning: Option<Cloning>,
    starting: bool,
    request: u64,
    restored: Option<StoredCodebase>,
    notice: Option<String>,
    host_repository: Option<String>,
    remote_available: bool,
    remote_root: PathBuf,
    /// The busy reason the last pushed state carried; `None` inside means idle.
    last_busy: Option<Option<String>>,
    setup: Vec<codebase_setup::SetupStatus>,
    setup_fingerprint: Option<String>,
    setup_errors: HashMap<String, String>,
    setup_run: Option<SetupRun>,
}

#[derive(Clone)]
struct SetupRun {
    step: &'static str,
    run_id: String,
    started_at: String,
    activity: Vec<String>,
    peer: Option<Arc<DetachedPeer>>,
}

#[derive(Clone)]
struct StoredCodebase {
    run_id: String,
    staging_dir: String,
    started_at: String,
    agent: String,
    activity: Vec<String>,
    remote: Option<RemoteRepository>,
}

impl ModeState {
    fn new(repo_dir: &Path, state_dir: &Path) -> Self {
        ModeState {
            run: None,
            interrupted: false,
            snapshot: WorkspaceCache::new(repo_dir.to_path_buf()),
            host_status: ScopeStatus::idle(),
            remote_status: ScopeStatus::idle(),
            all_active: false,
            all_generation: 0,
            target: None,
            checkout: None,
            cloning: None,
            starting: false,
            request: 0,
            restored: None,
            notice: None,
            host_repository: origin_repository(repo_dir),
            remote_available: crate::version::is_harness_source_checkout(repo_dir),
            remote_root: remote_scratch_root(state_dir),
            last_busy: Some(None),
            setup: Vec::new(),
            setup_fingerprint: None,
            setup_errors: HashMap::new(),
            setup_run: None,
        }
    }

    /// Claims the mode for one Run all sequence and returns its generation.
    /// The previous run states stay readable: each agent's own result is
    /// replaced when its turn starts, so a new suite never erases the last
    /// result of an agent it has not reached yet.
    fn claim_all_sequence(&mut self) -> u64 {
        self.set_all_failed(None);
        self.all_active = true;
        self.all_generation += 1;
        self.all_generation
    }

    /// True while the Run all sequence claimed under `generation` still owns
    /// the mode. The transition between two agents leaves `all_active` true
    /// and the run slot empty, so a stop that arrives there is visible only
    /// here: `still_current` names one agent's run and says nothing about the
    /// sequence that run belonged to.
    fn all_sequence_current(&self, generation: u64) -> bool {
        self.all_active && self.all_generation == generation
    }

    fn active_status(&self) -> &ScopeStatus {
        if self.target.is_some() {
            &self.remote_status
        } else {
            &self.host_status
        }
    }

    fn active_status_mut(&mut self) -> &mut ScopeStatus {
        if self.target.is_some() {
            &mut self.remote_status
        } else {
            &mut self.host_status
        }
    }

    fn status(&self, id: &str) -> AgentStatus {
        self.active_status()
            .statuses
            .get(
                DISCOVER_AGENTS
                    .iter()
                    .position(|descriptor| descriptor.id == id)
                    .unwrap_or(0),
            )
            .cloned()
            .unwrap_or_else(AgentStatus::idle)
    }

    fn set_status(&mut self, id: &str, status: AgentStatus) {
        if let Some(index) = DISCOVER_AGENTS
            .iter()
            .position(|descriptor| descriptor.id == id)
        {
            self.active_status_mut().statuses[index] = status;
        }
    }

    fn all_failed(&self) -> Option<&String> {
        self.active_status().all_failed.as_ref()
    }

    fn set_all_failed(&mut self, value: Option<String>) {
        self.active_status_mut().all_failed = value;
    }
}

pub struct Mode {
    app: Weak<App>,
    state: Mutex<ModeState>,
}

static MODES: Mutex<Vec<(Weak<App>, Arc<Mode>)>> = Mutex::new(Vec::new());

fn mode_for(app: &Arc<App>) -> Arc<Mode> {
    {
        let mut modes = lock(&MODES);
        modes.retain(|(weak, _)| weak.strong_count() > 0);
        for (weak, mode) in modes.iter() {
            if weak.ptr_eq(&Arc::downgrade(app)) {
                return Arc::clone(mode);
            }
        }
    }
    let config = app.config();
    let mode = Arc::new(Mode {
        app: Arc::downgrade(app),
        state: Mutex::new(ModeState::new(&config.repo_dir, &config.state_dir)),
    });
    lock(&MODES).push((Arc::downgrade(app), Arc::clone(&mode)));
    mode
}

fn origin_repository(repo_dir: &Path) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["remote", "get-url", "origin"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if url.is_empty() {
        return None;
    }
    static SCP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[^@/\s]+@([^:/\s]+):(.+)$").expect("an scp remote"));
    let (host, path) = if let Some(captures) = SCP.captures(&url) {
        (
            captures.get(1)?.as_str().to_lowercase(),
            captures.get(2)?.as_str().to_string(),
        )
    } else {
        let parsed = url::Url::parse(&url).ok()?;
        (
            parsed.host_str()?.to_lowercase(),
            parsed.path().trim_start_matches('/').to_string(),
        )
    };
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.len() < 2 {
        return None;
    }
    if host.contains("gitlab") {
        return Some(segments.join("/"));
    }
    Some(format!(
        "{}/{}",
        segments[segments.len() - 2],
        segments[segments.len() - 1]
    ))
}

// ---------------------------------------------------------------- gate

struct CodebaseGate {
    mode: Arc<Mode>,
}

impl crate::app::ModeGate for CodebaseGate {
    fn has_active_work(&self) -> bool {
        let state = lock(&self.mode.state);
        state.run.is_some()
            || state.all_active
            || state.cloning.is_some()
            || state.starting
            || state.setup_run.is_some()
    }

    fn busy_reason(&self) -> Option<String> {
        let state = lock(&self.mode.state);
        if state.cloning.is_some() {
            return Some(GATE_CLONE_REASON.to_string());
        }
        if state.setup_run.is_some() {
            return Some(GATE_SETUP_REASON.to_string());
        }
        if state.run.is_some() || state.all_active || state.starting {
            return Some(GATE_RUN_REASON.to_string());
        }
        None
    }

    fn abort_active_work(&self) {
        let app = mode_app(&self.mode);
        let setup = lock(&self.mode.state).setup_run.take();
        if let Some(setup) = setup {
            if let Some(peer) = &setup.peer {
                peer.close();
            }
            app.shared.broadcast(json!({
                "type": "codebaseSetupStopped",
                "completed": false,
                "step": setup.step,
            }));
        }
        let run = {
            let mut state = lock(&self.mode.state);
            state.request += 1;
            let run = state.run.take();
            state.all_active = false;
            state.set_all_failed(None);
            if let Some(run) = &run {
                if let Some(peer) = &run.peer {
                    peer.close();
                }
                remove_staging(&run.cwd, &run.run_id);
                let started = state
                    .status(&run.agent)
                    .started_at
                    .unwrap_or_else(|| run.started_at.clone());
                state.set_status(
                    &run.agent,
                    AgentStatus {
                        state: "failed",
                        started_at: Some(started),
                        ended_at: Some(iso_now()),
                        error: Some("Stopped by the implementation reset.".to_string()),
                    },
                );
            }
            run
        };
        if run.is_some() {
            release_remote_checkout(&app, &self.mode);
            if let Some(run) = run {
                app.shared.broadcast(json!({
                    "type": "codebaseStopped",
                    "completed": false,
                    "agent": run.agent,
                    "mode": run.mode,
                }));
            }
        }
    }
}

const GATE_CLONE_REASON: &str =
    "A repository clone is active. Wait for it before starting other work.";
const GATE_RUN_REASON: &str =
    "A Codebase run is active. Finish or stop it before starting other work.";
const GATE_SETUP_REASON: &str =
    "A Codebase setup run is active. Finish or stop it before starting other work.";

fn busy_reason(app: &Arc<App>) -> Option<String> {
    app.shared
        .busy_reason()
        .filter(|reason| reason.as_str() != GATE_CLONE_REASON && reason.as_str() != GATE_RUN_REASON)
}

// ------------------------------------------------------------- snapshots

/// The app this mode belongs to.
fn mode_app(mode: &Arc<Mode>) -> Arc<App> {
    mode.app
        .upgrade()
        .unwrap_or_else(|| unreachable!("the application outlives its modes"))
}

fn target_root(state: &ModeState, repo_dir: &Path) -> PathBuf {
    match &state.target {
        None => repo_dir.to_path_buf(),
        Some(target) => remote_project_directory(&state.remote_root, &target.owner, &target.repo),
    }
}

fn same_remote_target(left: Option<&RemoteRepository>, right: Option<&RemoteRepository>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            remote_clone_name(&left.owner, &left.repo)
                == remote_clone_name(&right.owner, &right.repo)
        }
        _ => false,
    }
}

fn project_name(repo_dir: &Path, remote: Option<&RemoteRepository>) -> String {
    match remote {
        Some(remote) => format!("{}/{}", remote.owner, remote.repo),
        None => crate::delivery::project_label(repo_dir),
    }
}

#[derive(Clone)]
struct CodebaseTarget {
    root: PathBuf,
    remote: Option<RemoteRepository>,
    project: String,
}

// ---------------------------------------------------------------- prompts

/// The target whose clone is live: its checkout while it runs, the cloning
/// target while it clones.
fn in_flight_target(state: &ModeState) -> Option<&RemoteRepository> {
    state
        .cloning
        .as_ref()
        .and_then(|cloning| cloning.target.as_ref())
        .or_else(|| state.checkout.as_ref().map(|checkout| &checkout.target))
}

/// The target the page's header, prompts, and sheet follow: a live clone of
/// another project wins over the selected target. The remote strip never reads
/// it, because that strip shows the selected target alone.
fn shown_remote(state: &ModeState) -> Option<&RemoteRepository> {
    let in_flight = in_flight_target(state);
    if in_flight.is_some() && !same_remote_target(in_flight, state.target.as_ref()) {
        in_flight
    } else {
        state.target.as_ref()
    }
}

/// The root whose prompt files the shown target's agent reads: its live
/// checkout, the retained project when no checkout is live, and the host
/// checkout for the host target.
fn prompt_root(state: &ModeState, repo_dir: &Path) -> PathBuf {
    match shown_remote(state) {
        None => repo_dir.to_path_buf(),
        Some(remote) => state
            .checkout
            .as_ref()
            .filter(|checkout| same_remote_target(Some(&checkout.target), Some(remote)))
            .map(|checkout| checkout.dir.clone())
            .unwrap_or_else(|| {
                remote_project_directory(&state.remote_root, &remote.owner, &remote.repo)
            }),
    }
}

fn read_prompt(root: &Path, descriptor: &AgentDescriptor) -> Result<String, (PathBuf, io::Error)> {
    let path = root
        .join(".devboard")
        .join("prompts")
        .join(descriptor.prompt_file);
    fs::read_to_string(&path).map_err(|error| (path, error))
}

fn prompt_snapshot(root: &Path, host_root: &Path, descriptor: &AgentDescriptor) -> Value {
    let mut read = read_prompt(root, descriptor);
    // A retained remote project keeps only the published artifacts, so the
    // host's copy is the readable fallback when the target holds none.
    if matches!(&read, Err((_, error)) if error.kind() == io::ErrorKind::NotFound)
        && root != host_root
    {
        read = read_prompt(host_root, descriptor);
    }
    match read {
        Ok(text) => json!({
            "agent": descriptor.id,
            "text": text,
            "error": Value::Null,
        }),
        Err((path, error)) => {
            let reason = if error.kind() == io::ErrorKind::NotFound {
                format!(
                    "ENOENT: no such file or directory, open '{}'",
                    path.display()
                )
            } else if error.kind() == io::ErrorKind::PermissionDenied {
                format!("EACCES: permission denied, open '{}'", path.display())
            } else {
                error.to_string()
            };
            json!({
                "agent": descriptor.id,
                "text": Value::Null,
                "error": format!("Could not read the {} prompt: {reason}", descriptor.label),
            })
        }
    }
}

fn prompts_replay(repo_dir: &Path, state: &ModeState, conn: &Conn) {
    let root = prompt_root(state, repo_dir);
    for descriptor in DISCOVER_AGENTS {
        conn.send(json!({
            "type": "codebasePromptState",
            "agent": descriptor.id,
            "prompt": prompt_snapshot(&root, repo_dir, descriptor),
        }));
    }
}

// ---------------------------------------------------------------- payload

fn refresh_snapshot(app: &Arc<App>, state: &mut ModeState) {
    let repo_dir = app.config().repo_dir.clone();
    let root = target_root(state, &repo_dir);
    // Staleness compares the host tree with the publication, so the whole-tree
    // fingerprint is walked for the host target alone.
    let host_target = state.target.is_none();
    state.snapshot.read(&root, host_target);
    refresh_setup(app, state);
}

fn refresh_setup(app: &Arc<App>, state: &mut ModeState) {
    if state.target.is_some() {
        state.setup.clear();
        state.setup_fingerprint = None;
        return;
    }
    let fingerprint = state
        .snapshot
        .fingerprint()
        .map(str::to_string)
        .unwrap_or_default();
    if state.setup_fingerprint.as_deref() == Some(fingerprint.as_str()) && !state.setup.is_empty() {
        return;
    }
    let repo_dir = app.config().repo_dir.clone();
    state.setup = codebase_setup::statuses(&repo_dir);
    state.setup_fingerprint = Some(fingerprint);
}

fn setup_payload(state: &ModeState, showing_in_flight: bool) -> Value {
    if state.target.is_some() || showing_in_flight {
        return Value::Array(Vec::new());
    }
    let running = state
        .setup_run
        .as_ref()
        .map(|run| run.step)
        .unwrap_or_default();
    let steps: Vec<Value> = state
        .setup
        .iter()
        .map(|status| {
            let mut value = status.to_json();
            let object = value.as_object_mut().expect("a setup step is an object");
            object.insert("running".to_string(), Value::Bool(running == status.id));
            let error = if status.satisfied {
                Value::Null
            } else {
                state
                    .setup_errors
                    .get(status.id)
                    .cloned()
                    .map(Value::String)
                    .unwrap_or(Value::Null)
            };
            object.insert("error".to_string(), error);
            value
        })
        .collect();
    Value::Array(steps)
}

fn setup_run_payload(state: &ModeState) -> Value {
    match &state.setup_run {
        None => Value::Null,
        Some(run) => json!({
            "step": run.step,
            "runId": run.run_id,
            "startedAt": run.started_at,
            "activity": run.activity,
        }),
    }
}

fn agent_artifact(descriptor: &AgentDescriptor, artifacts: Option<&Artifacts>) -> Value {
    let entry = artifacts.and_then(|artifacts| match descriptor.id {
        "sheet" => Some(("sheet.json", artifacts.sheet.is_some())),
        "discover-glossary" => Some(("glossary/", !artifacts.glossaries.is_empty())),
        "discover-pr-style" => Some(("pr-style.json", artifacts.pr_style.is_some())),
        "discover-pr-knowledge" => Some((
            "pr-comment-knowledge.json",
            artifacts.pr_knowledge.is_some(),
        )),
        _ => descriptor.skill.map(|skill| {
            (
                skill,
                artifacts.skills.iter().any(|view| view.name == skill),
            )
        }),
    });
    let (name, exists) = entry.unwrap_or(("", false));
    let path = if name.ends_with(".json") || name.ends_with('/') {
        Some(format!(".omp/codebase/{name}"))
    } else if name.is_empty() {
        None
    } else {
        Some(format!(".omp/skills/{name}/SKILL.md"))
    };
    json!({
        "name": if name.is_empty() { Value::Null } else { Value::String(name.to_string()) },
        "path": path.map(Value::String).unwrap_or(Value::Null),
        "exists": exists,
    })
}

fn codebase_state_payload(app: &Arc<App>, state: &ModeState, busy: Option<String>) -> Value {
    let repo_dir = app.config().repo_dir.clone();
    let showing_in_flight = in_flight_target(state)
        .is_some_and(|target| !same_remote_target(Some(target), state.target.as_ref()));
    let shown_remote = shown_remote(state);
    let artifacts = if showing_in_flight {
        None
    } else {
        state.snapshot.artifacts()
    };
    let root = target_root(state, &repo_dir);
    let prompt_root = prompt_root(state, &repo_dir);

    let question_agent = state
        .run
        .as_ref()
        .filter(|run| run.question.is_some())
        .map(|run| run.agent.as_str());
    let agents: Vec<Value> = DISCOVER_AGENTS
        .iter()
        .map(|descriptor| {
            let status = last_run_status(&root, descriptor, state.status(descriptor.id));
            let artifact = agent_artifact(descriptor, artifacts);
            let state_word = if question_agent == Some(descriptor.id) {
                "answer"
            } else if status.state == "idle"
                && !artifact
                    .get("exists")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            {
                "never run"
            } else {
                status.state
            };
            json!({
                "id": descriptor.id,
                "label": descriptor.label,
                "command": descriptor.command,
                "state": state_word,
                "startedAt": status.started_at,
                "endedAt": status.ended_at,
                "error": status.error,
                "artifact": artifact,
                "prompt": prompt_snapshot(&prompt_root, &repo_dir, descriptor),
            })
        })
        .collect();

    let retained: Vec<Value> = if state.remote_available {
        list_retained_projects(&state.remote_root)
            .into_iter()
            .map(|project| {
                json!({
                    "url": project.url,
                    "owner": project.owner,
                    "repo": project.repo,
                    "completedAt": project.completed_at,
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    // The strip's target is the selected project alone: its URL always names a
    // retained row, so one selected option and one `Active` row stay rendered
    // while another project clones or runs. `repository`, the header, and the
    // sheet follow `shown_remote` instead.
    let target = match state.target.as_ref() {
        None => json!({"kind": "host"}),
        Some(remote) => json!({
            "kind": "remote",
            "url": remote.url,
            "owner": remote.owner,
            "repo": remote.repo,
            "checkout": state
                .checkout
                .as_ref()
                .map(|checkout| same_remote_target(Some(&checkout.target), Some(remote)))
                .unwrap_or(false),
        }),
    };
    let repository: Value = match shown_remote {
        None => state
            .host_repository
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
        Some(remote) => Value::String(format!("{}/{}", remote.owner, remote.repo)),
    };
    let manifest = artifacts
        .map(|artifacts| artifacts.manifest.clone())
        .unwrap_or(Value::Null);
    let sheet = artifacts.and_then(|artifacts| artifacts.sheet.clone());
    let freshness = sheet
        .as_ref()
        .and_then(|sheet| sheet.get("freshness").cloned())
        .unwrap_or(Value::Null);
    let glossaries: Vec<Value> = artifacts
        .map(|artifacts| artifacts.glossaries.iter().map(glossary_json).collect())
        .unwrap_or_default();
    let skills: Vec<Value> = artifacts
        .map(|artifacts| artifacts.skills.iter().map(SkillView::to_json).collect())
        .unwrap_or_default();
    let usage = artifacts
        .map(|artifacts| artifacts.usage.clone())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let significance = artifacts
        .map(|artifacts| artifacts.significance.clone())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let decisions = artifacts
        .map(|artifacts| Value::Array(artifacts.decisions.clone()))
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let pr_style = artifacts
        .and_then(|artifacts| artifacts.pr_style.clone())
        .unwrap_or(Value::Null);
    let pr_knowledge = artifacts
        .and_then(|artifacts| artifacts.pr_knowledge.clone())
        .unwrap_or(Value::Null);
    let command_aliases = if artifacts.is_some() {
        declared_command_aliases(&root)
    } else {
        Value::Array(Vec::new())
    };
    let dependency_repositories_value = if artifacts.is_none() || sheet.is_none() {
        Value::Object(Map::new())
    } else {
        dependency_repositories(&root, sheet.as_ref())
    };
    let overview_links = if artifacts.is_none() || sheet.is_none() || shown_remote.is_some() {
        Value::Object(Map::new())
    } else {
        overview_path_links(&root, sheet.as_ref(), true)
    };

    let mut payload = Map::new();
    payload.insert("active".to_string(), Value::Bool(state.run.is_some()));
    // `codebase_active` also holds through the clone-to-first-run handoff, so
    // the page needs that phase to disable what the server would refuse.
    payload.insert("starting".to_string(), Value::Bool(state.starting));
    payload.insert(
        "runId".to_string(),
        state
            .run
            .as_ref()
            .map(|run| Value::String(run.run_id.clone()))
            .unwrap_or(Value::Null),
    );
    payload.insert(
        "startedAt".to_string(),
        state
            .run
            .as_ref()
            .map(|run| Value::String(run.started_at.clone()))
            .unwrap_or(Value::Null),
    );
    payload.insert(
        "activeAgent".to_string(),
        state
            .run
            .as_ref()
            .map(|run| Value::String(run.agent.clone()))
            .unwrap_or(Value::Null),
    );
    // The snapshot is the page's authority on whether a decision is still
    // pending: a page that already showed a question another page answered
    // keeps it until this id stops naming it.
    payload.insert(
        "questionId".to_string(),
        state
            .run
            .as_ref()
            .and_then(|run| run.question.as_ref())
            .map(|question| acp_id_json(&question.id))
            .unwrap_or(Value::Null),
    );
    payload.insert("runningAll".to_string(), Value::Bool(state.all_active));
    payload.insert(
        "allFailed".to_string(),
        state
            .all_failed()
            .cloned()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    payload.insert("agents".to_string(), Value::Array(agents));
    payload.insert("interrupted".to_string(), Value::Bool(state.interrupted));
    payload.insert(
        "stale".to_string(),
        Value::Bool(if showing_in_flight {
            false
        } else {
            state.snapshot.stale()
        }),
    );
    payload.insert(
        "warnings".to_string(),
        Value::Array(if showing_in_flight {
            Vec::new()
        } else {
            state
                .snapshot
                .warnings()
                .iter()
                .cloned()
                .map(Value::String)
                .collect()
        }),
    );
    payload.insert(
        "busy".to_string(),
        busy.map(Value::String).unwrap_or(Value::Null),
    );
    payload.insert(
        "error".to_string(),
        if showing_in_flight {
            Value::Null
        } else {
            state
                .snapshot
                .read_error()
                .map(|error| Value::String(error.to_string()))
                .unwrap_or(Value::Null)
        },
    );
    payload.insert(
        "remoteAvailable".to_string(),
        Value::Bool(state.remote_available),
    );
    payload.insert("retained".to_string(), Value::Array(retained));
    payload.insert("repository".to_string(), repository);
    payload.insert("target".to_string(), target);
    payload.insert(
        "cloning".to_string(),
        state
            .cloning
            .as_ref()
            .map(|cloning| json!({"url": cloning.url}))
            .unwrap_or(Value::Null),
    );
    // The live checkout's project while it differs from the selected target:
    // the header names it, and the strip keeps its own selection.
    payload.insert(
        "running".to_string(),
        if showing_in_flight {
            state
                .checkout
                .as_ref()
                .map(|checkout| json!({"url": checkout.target.url}))
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    payload.insert("manifest".to_string(), manifest);
    payload.insert("freshness".to_string(), freshness);
    payload.insert("sheet".to_string(), sheet.unwrap_or(Value::Null));
    payload.insert("commandAliases".to_string(), command_aliases);
    payload.insert(
        "dependencyRepositories".to_string(),
        dependency_repositories_value,
    );
    payload.insert("overviewLinks".to_string(), overview_links);
    payload.insert("glossaries".to_string(), Value::Array(glossaries));
    payload.insert("prStyle".to_string(), pr_style);
    payload.insert("prKnowledge".to_string(), pr_knowledge);
    payload.insert("glossaryUsage".to_string(), usage);
    payload.insert("glossarySignificance".to_string(), significance);
    payload.insert("decisions".to_string(), decisions);
    payload.insert("skills".to_string(), Value::Array(skills));
    payload.insert("setup".to_string(), setup_payload(state, showing_in_flight));
    payload.insert("setupRun".to_string(), setup_run_payload(state));
    Value::Object(payload)
}

fn push_state(app: &Arc<App>, mode: &Arc<Mode>) {
    let busy = busy_reason(app);
    {
        let mut state = lock(&mode.state);
        refresh_snapshot(app, &mut state);
    }
    let state = lock(&mode.state);
    let payload = codebase_state_payload(app, &state, busy);
    drop(state);
    app.shared
        .broadcast(json!({"type": "codebaseState", "state": payload}));
}

fn notify_codebase_failure(conn: Option<&Conn>, message: &str) {
    if let Some(conn) = conn {
        conn.send(json!({"type": "codebaseError", "message": message}));
    }
}

/// Reports a failure that may arrive after the command's answer window.
///
/// A durable socket receives the frame at once. An HTTP request handle is gone
/// when its answer returns, so its frame would be dropped: the notice queue
/// carries the failure into the next workspace read instead, where
/// `replay_resource` sends it once and the page that polls it always sees it.
/// With no connection at all, the frame also goes to the pages connected now,
/// and the queue keeps it for the first page that attaches later.
fn report_codebase_failure(app: &Arc<App>, mode: &Arc<Mode>, conn: Option<&Conn>, message: &str) {
    if let Some(conn) = conn {
        if conn.is_request() {
            lock(&mode.state).notice = Some(message.to_string());
            return;
        }
        notify_codebase_failure(Some(conn), message);
        return;
    }
    lock(&mode.state).notice = Some(message.to_string());
    app.shared
        .broadcast(json!({"type": "codebaseError", "message": message}));
}

// ------------------------------------------------------------ state parts

enum SectionPart {
    Run,
    Interrupted,
    Target,
    Statuses,
}

struct ModeSection {
    mode: Arc<Mode>,
    part: SectionPart,
}

impl StateSection for ModeSection {
    fn snapshot(&self) -> Option<Value> {
        let state = lock(&self.mode.state);
        match self.part {
            SectionPart::Run => Some(
                state
                    .run
                    .as_ref()
                    .map(stored_codebase_json)
                    .unwrap_or(Value::Null),
            ),
            SectionPart::Interrupted => Some(Value::Bool(state.interrupted)),
            SectionPart::Target => Some(
                state
                    .target
                    .as_ref()
                    .map(remote_target_json)
                    .unwrap_or(Value::Null),
            ),
            SectionPart::Statuses => Some(json!({
                "host": scope_statuses_json(&state.host_status),
                "remote": state
                    .target
                    .as_ref()
                    .map(|target| json!({
                        "url": target.url,
                        "agents": scope_statuses_json(&state.remote_status),
                    }))
                    .unwrap_or(Value::Null),
            })),
        }
    }

    fn restore(&self, value: &Value) {
        let app = match self.mode.app.upgrade() {
            Some(app) => app,
            None => return,
        };
        match self.part {
            SectionPart::Run => {
                let stored = parse_stored_codebase(value);
                if let Some(stored) = &stored {
                    remove_interrupted_staging(Path::new(&stored.staging_dir));
                }
                let mut state = lock(&self.mode.state);
                if let Some(stored) = &stored {
                    // Build the run the reconnecting page owes before the
                    // asynchronous attach runs; its owner's journals then
                    // extend the same activity stream. The question is not
                    // carried over: only an attached peer can route an answer,
                    // and the attach reports the pending question it finds, so
                    // a page never offers a question this process cannot answer.
                    state.run = Some(Run {
                        run_id: stored.run_id.clone(),
                        staging_dir: PathBuf::from(&stored.staging_dir),
                        cwd: self
                            .mode
                            .app
                            .upgrade()
                            .map(|app| app.config().repo_dir.clone())
                            .unwrap_or_default(),
                        started_at: stored.started_at.clone(),
                        agent: stored.agent.clone(),
                        mode: "single",
                        activity: stored.activity.clone(),
                        question: None,
                        remote: stored.remote.clone(),
                        resumed: true,
                        peer: None,
                    });
                    state.interrupted = true;
                }
                state.restored = stored;
            }
            SectionPart::Interrupted => {
                lock(&self.mode.state).interrupted = value.as_bool().unwrap_or(false);
            }
            SectionPart::Target => {
                let remote_available = self
                    .mode
                    .state
                    .lock()
                    .map(|state| state.remote_available)
                    .unwrap_or(false);
                let remote_root = lock(&self.mode.state).remote_root.clone();
                if remote_available {
                    cleanup_remote_scratch(&remote_root);
                }
                let stored = if remote_available {
                    parse_stored_target(value)
                } else {
                    None
                };
                let mut state = lock(&self.mode.state);
                if let Some(target) = stored {
                    let directory =
                        remote_project_directory(&remote_root, &target.owner, &target.repo);
                    if read_retained_project(&directory).is_some() {
                        state.target = Some(target);
                    } else {
                        state.notice = Some(format!(
                            "The saved Codebase target for {} is missing, so the host target is active.",
                            target.url
                        ));
                    }
                }
                let restored = state.restored.clone();
                drop(state);
                if let Some(restored) = restored {
                    if let Ok(handle) = tokio::runtime::Handle::try_current() {
                        handle.spawn(resume_codebase_run(app, self.mode.clone(), restored));
                    }
                }
            }
            SectionPart::Statuses => {
                let mut state = lock(&self.mode.state);
                if let Some(host) = value.get("host") {
                    restore_scope_statuses(&mut state.host_status, host);
                }
                let matching_remote = match (&state.target, value.get("remote")) {
                    (Some(target), Some(remote)) => {
                        remote.get("url").and_then(Value::as_str) == Some(target.url.as_str())
                    }
                    _ => false,
                };
                if matching_remote {
                    if let Some(agents) =
                        value.get("remote").and_then(|remote| remote.get("agents"))
                    {
                        restore_scope_statuses(&mut state.remote_status, agents);
                    }
                }
            }
        }
    }
}

fn stored_codebase_json(run: &Run) -> Value {
    json!({
        "runId": run.run_id,
        "stagingDir": run.staging_dir.to_string_lossy(),
        "stagingDir": run.staging_dir.to_string_lossy(),
        "startedAt": run.started_at,
        "agent": run.agent,
        "activity": run.activity,
        "question": run.question.as_ref().map(question_json).unwrap_or(Value::Null),
        "remote": run
            .remote
            .as_ref()
            .map(remote_target_json)
            .unwrap_or(Value::Null),
    })
}

fn question_json(question: &AcpQuestion) -> Value {
    json!({
        "id": acp_id_json(&question.id),
        "message": question.message,
        "options": serde_json::to_value(&question.options).unwrap_or(Value::Array(Vec::new())),
    })
}

fn acp_id_json(id: &AcpId) -> Value {
    match id {
        AcpId::Number(number) => Value::Number((*number).into()),
        AcpId::String(text) => Value::String(text.clone()),
    }
}

fn remote_target_json(target: &RemoteRepository) -> Value {
    json!({"url": target.url, "owner": target.owner, "repo": target.repo})
}

fn parse_stored_codebase(value: &Value) -> Option<StoredCodebase> {
    let run_id = value.get("runId")?.as_str()?.to_string();
    let staging_dir = value.get("stagingDir")?.as_str()?.to_string();
    let started_at = value.get("startedAt")?.as_str()?.to_string();
    let activity: Vec<String> = value
        .get("activity")?
        .as_array()?
        .iter()
        .filter_map(|entry| entry.as_str().map(str::to_string))
        .collect();
    let agent = value.get("agent")?.as_str()?.to_string();
    discover_agent(&agent)?;
    let remote = match value.get("remote") {
        None | Some(Value::Null) => {
            if staging_dir.contains("/codebase-remote/") {
                return None;
            }
            None
        }
        Some(remote) => Some(parse_stored_target(remote)?),
    };
    Some(StoredCodebase {
        run_id,
        staging_dir,
        started_at,
        agent,
        activity,
        remote,
    })
}

fn parse_stored_target(value: &Value) -> Option<RemoteRepository> {
    let url = value.get("url")?.as_str()?;
    let owner = value.get("owner")?.as_str()?;
    let repo = value.get("repo")?.as_str()?;
    let parsed = parse_remote_url(url).ok()?;
    if parsed.owner != owner || parsed.repo != repo {
        return None;
    }
    Some(parsed)
}

/// Pushes the start control's disabled reason once per change.
fn sync_codebase_busy(app: &Arc<App>, mode: &Arc<Mode>) {
    let busy = busy_reason(app);
    {
        let mut state = lock(&mode.state);
        if state.last_busy.as_ref() == Some(&busy) {
            return;
        }
        state.last_busy = Some(busy.clone());
    }
    let state = lock(&mode.state);
    let payload = codebase_state_payload(app, &state, busy);
    drop(state);
    app.shared
        .send_all(json!({"type": "codebaseState", "state": payload}), None);
}

fn migrated_manifest_path(root: &Path, text: &str) -> Option<String> {
    let rest = text.strip_prefix(".omp/discover/")?;
    if root.join(text).exists() {
        return None;
    }
    let current = format!(".omp/codebase/{rest}");
    root.join(&current).exists().then_some(current)
}

fn repair_legacy_manifest_value(root: &Path, value: &mut Value) -> bool {
    match value {
        Value::String(text) => match migrated_manifest_path(root, text) {
            Some(current) => {
                *text = current;
                true
            }
            None => false,
        },
        Value::Array(entries) => {
            let mut changed = false;
            for entry in entries {
                changed |= repair_legacy_manifest_value(root, entry);
            }
            changed
        }
        Value::Object(entries) => {
            let mut changed = false;
            for entry in entries.values_mut() {
                changed |= repair_legacy_manifest_value(root, entry);
            }
            changed
        }
        _ => false,
    }
}

fn repair_legacy_manifest_paths(root: &Path) {
    let path = root.join(".omp").join("codebase").join("manifest.json");
    let Ok(source) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(mut manifest) = serde_json::from_str::<Value>(&source) else {
        return;
    };
    let Some(paths) = manifest.get_mut("paths") else {
        return;
    };
    if !repair_legacy_manifest_value(root, paths) {
        return;
    }
    let temporary = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
    if fs::write(&temporary, render_json(&manifest)).is_err() {
        return;
    }
    if fs::rename(&temporary, &path).is_err() {
        let _ = fs::remove_file(&temporary);
    }
}

fn migrate_legacy_paths(repo_dir: &Path, state_dir: &Path) {
    let legacy = repo_dir.join(".omp").join("discover");
    let current = repo_dir.join(".omp").join("codebase");
    if legacy.exists() && !current.exists() {
        let _ = fs::rename(&legacy, &current);
    }
    repair_legacy_manifest_paths(repo_dir);
    let legacy_remote = state_dir.join("discover-remote");
    let current_remote = state_dir.join("codebase-remote");
    if legacy_remote.exists() && !current_remote.exists() {
        let _ = fs::rename(&legacy_remote, &current_remote);
    }
    for root in [legacy_remote, current_remote] {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let old = entry.path().join(".omp").join("discover");
            let new = entry.path().join(".omp").join("codebase");
            if old.exists() && !new.exists() {
                let _ = fs::rename(&old, &new);
            }
            repair_legacy_manifest_paths(&entry.path());
        }
    }
}

/// Registers this mode's durable state with the dashboard.
pub fn init(app: &Arc<App>) {
    let config = app.config();
    migrate_legacy_paths(&config.repo_dir, &config.state_dir);
    let mode = mode_for(app);
    app.shared.register_gate(
        "codebase",
        Arc::new(CodebaseGate {
            mode: Arc::clone(&mode),
        }),
    );
    {
        let weak = Arc::downgrade(app);
        let hook_mode = Arc::clone(&mode);
        app.shared.add_broadcast_hook(Arc::new(move || {
            if let Some(app) = weak.upgrade() {
                sync_codebase_busy(&app, &hook_mode);
            }
        }));
    }
    app.shared.register_section(
        "codebaseInterrupted",
        Arc::new(ModeSection {
            mode: Arc::clone(&mode),
            part: SectionPart::Interrupted,
        }),
    );
    app.shared.register_section(
        "codebase",
        Arc::new(ModeSection {
            mode: Arc::clone(&mode),
            part: SectionPart::Run,
        }),
    );
    app.shared.register_section(
        "codebaseTarget",
        Arc::new(ModeSection {
            mode: Arc::clone(&mode),
            part: SectionPart::Target,
        }),
    );
    // Registered after the target: the saved statuses are scoped to the
    // target the restore selected, so the target must exist before they can be
    // matched against it.
    app.shared.register_section(
        "codebaseStatuses",
        Arc::new(ModeSection {
            mode,
            part: SectionPart::Statuses,
        }),
    );
    {
        // A graceful stop leaves no run's staging behind. The watcher owns only
        // the shared signal; a dropped app simply skips its cleanup.
        let weak = Arc::downgrade(app);
        let shared = Arc::clone(&app.shared);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                shared.shutdown.wait().await;
                drop(shared);
                if let Some(app) = weak.upgrade() {
                    shutdown(&app);
                }
            });
        }
    }
}

/// Replays the frames a connecting client owes before its own replies.
pub fn replay(app: &Arc<App>, conn: &Conn) {
    replay_resource(app, conn);
    let repo_dir = app.config().repo_dir.clone();
    let mode = mode_for(app);
    let state = lock(&mode.state);
    prompts_replay(&repo_dir, &state, conn);
}

/// The state and run frames a `GET /discoveries/workspace` answers, without
/// the prompt catalog a socket connect also carries.
pub fn replay_resource(app: &Arc<App>, conn: &Conn) {
    let mode = mode_for(app);
    let notice = {
        let mut state = lock(&mode.state);
        refresh_snapshot(app, &mut state);
        state.notice.take()
    };
    if let Some(notice) = notice {
        conn.send(json!({"type": "codebaseError", "message": notice}));
    }
    let busy = busy_reason(app);
    let (payload, read_error, started, activity, question) = {
        let state = lock(&mode.state);
        let payload = codebase_state_payload(app, &state, busy);
        let read_error = state.snapshot.read_error().map(str::to_string);
        let started = state.run.as_ref().map(|run| {
            json!({
                "type": "codebaseStarted",
                "runId": run.run_id,
                "startedAt": run.started_at,
                "agent": run.agent,
                "mode": run.mode,
            })
        });
        let activity = state
            .run
            .as_ref()
            .map(|run| {
                run.activity
                    .iter()
                    .map(|text| json!({"type": "codebaseActivity", "agent": run.agent, "text": text}))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let question = state.run.as_ref().and_then(|run| {
            run.question.as_ref().map(|question| {
                json!({
                    "type": "codebaseQuestion",
                    "agent": run.agent,
                    "id": acp_id_json(&question.id),
                    "message": question.message,
                    "options": serde_json::to_value(&question.options).unwrap_or(Value::Array(Vec::new())),
                })
            })
        });
        (payload, read_error, started, activity, question)
    };
    conn.send(json!({"type": "codebaseState", "state": payload}));
    if let Some(error) = read_error {
        conn.send(json!({"type": "codebaseError", "message": error}));
    }
    if let Some(started) = started {
        conn.send(started);
    }
    for frame in activity {
        conn.send(frame);
    }
    if let Some(question) = question {
        conn.send(question);
    }
}
// ----------------------------------------------------------- orchestration

/// Ends this dashboard's hold on a saved target's checkout. The clone stays
/// under the target, so the next run reuses it instead of cloning again.
fn release_remote_checkout(app: &Arc<App>, mode: &Arc<Mode>) {
    {
        let mut state = lock(&mode.state);
        state.checkout = None;
        state.starting = false;
    }
    let _ = app;
}

fn release_orphaned_checkout(app: &Arc<App>, mode: &Arc<Mode>) {
    {
        let state = lock(&mode.state);
        if state.checkout.is_none() {
            return;
        }
        if state.run.is_some() || state.all_active || state.cloning.is_some() || state.starting {
            return;
        }
    }
    release_remote_checkout(app, mode);
    push_state(app, mode);
}

fn codebase_active(state: &ModeState) -> bool {
    state.run.is_some() || state.all_active || state.starting
}

/// Claims the mode's one run slot in the locked section that refuses it, so a
/// second start can never pass the check before this one records its claim.
/// The claim is released by `run_agent` when it installs the run, and by every
/// caller's early return.
fn start_refusal(app: &Arc<App>, mode: &Arc<Mode>, conn: Option<&Conn>) -> bool {
    let mut state = lock(&mode.state);
    if state.cloning.is_some() {
        drop(state);
        report_codebase_failure(
            app,
            mode,
            conn,
            "A repository clone is active. Wait for it to finish.",
        );
        return true;
    }
    if state.all_active {
        drop(state);
        report_codebase_failure(
            app,
            mode,
            conn,
            "Run all is active. Wait for it to finish or stop it.",
        );
        return true;
    }
    // A restored interrupted run is the run this request resumes; its
    // placeholder must not refuse its own resume.
    let resuming = state.interrupted && state.run.is_some();
    if state.starting || (state.run.is_some() && !resuming) {
        drop(state);
        report_codebase_failure(app, mode, conn, "A Codebase run is already active.");
        return true;
    }
    state.starting = true;
    drop(state);
    if let Some(busy) = busy_reason(app) {
        release_run_claim(mode);
        report_codebase_failure(
            app,
            mode,
            conn,
            &format!("A Codebase run cannot start: {busy}"),
        );
        return true;
    }
    false
}

/// Releases a run claim whose start returned before installing the run.
fn release_run_claim(mode: &Arc<Mode>) {
    lock(&mode.state).starting = false;
}

fn remote_unavailable(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn) -> bool {
    if lock(&mode.state).remote_available {
        return false;
    }
    let _ = app;
    notify_codebase_failure(
        Some(conn),
        "Saving a repository URL is available only when the dashboard serves a harness source checkout.",
    );
    true
}

fn fail_codebase(app: &Arc<App>, mode: &Arc<Mode>, run: &Run, message: &str) {
    {
        let mut state = lock(&mode.state);
        let current = state
            .run
            .as_ref()
            .map(|current| current.run_id == run.run_id)
            .unwrap_or(false);
        if !current {
            return;
        }
        state.run = None;
        state.all_active = false;
        if run.mode == "all" {
            state.set_all_failed(Some(run.agent.clone()));
        }
        if let Some(peer) = &run.peer {
            peer.close();
        }
        if run.resumed {
            state.notice = Some(message.to_string());
        }
        remove_staging(&run.cwd, &run.run_id);
        let started = state
            .status(&run.agent)
            .started_at
            .unwrap_or_else(|| run.started_at.clone());
        state.set_status(
            &run.agent,
            AgentStatus {
                state: "failed",
                started_at: Some(started),
                ended_at: Some(iso_now()),
                error: Some(message.to_string()),
            },
        );
    }
    release_remote_checkout(app, mode);
    app.shared.broadcast(json!({
        "type": "codebaseError",
        "message": message,
        "agent": run.agent,
    }));
    push_state(app, mode);
    app.shared.broadcast(json!({
        "type": "codebaseStopped",
        "completed": false,
        "agent": run.agent,
        "mode": run.mode,
    }));
}

fn append_activity(run: &mut Run, text: &str, append: bool) {
    if append {
        if let Some(last) = run.activity.last_mut() {
            last.push_str(text);
            return;
        }
    }
    run.activity.push(text.to_string());
}

/// True while this run is still the one the mode owns.
fn still_current(mode: &Arc<Mode>, run_id: &str, request: u64) -> bool {
    let state = lock(&mode.state);
    state.request == request
        && state
            .run
            .as_ref()
            .map(|run| run.run_id == run_id)
            .unwrap_or(false)
}

/// Runs exactly one agent against one root: one detached owner, one staging
/// directory, one validated slice, one publication. Returns true only when the
/// slice was published; a failure or a stop reports itself and returns false.
async fn run_agent(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    conn: Option<&Conn>,
    agent: &str,
    run_mode: &'static str,
    sequence: Option<u64>,
    target: &CodebaseTarget,
    resumed: Option<&StoredCodebase>,
    attach: bool,
    pr_count: Option<u64>,
) -> bool {
    let Some(descriptor) = discover_agent(agent) else {
        report_codebase_failure(
            app,
            mode,
            conn,
            &format!("Unknown Discover agent: {agent}."),
        );
        return false;
    };
    let repo_dir = app.config().repo_dir.clone();
    let facts_before = host_facts(&target.root);
    let run_id = if attach {
        resumed
            .map(|stored| stored.run_id.clone())
            .unwrap_or_else(new_run_id)
    } else {
        new_run_id()
    };
    let staging_dir = if attach {
        resumed
            .map(|stored| stored.staging_dir.clone())
            .map(PathBuf::from)
            .unwrap_or_else(|| staging_directory(&target.root, &run_id))
    } else {
        staging_directory(&target.root, &run_id)
    };
    if !attach {
        if let Err(error) = fs::create_dir_all(&staging_dir) {
            report_codebase_failure(
                app,
                mode,
                conn,
                &format!(
                    "Could not prepare the {} staging directory: {error}",
                    descriptor.label
                ),
            );
            {
                let mut state = lock(&mode.state);
                state.starting = false;
                state.all_active = false;
            }
            if target.remote.is_some() {
                release_remote_checkout(app, mode);
            }
            push_state(app, mode);
            return false;
        }
    }
    let started_at = resumed
        .map(|stored| stored.started_at.clone())
        .unwrap_or_else(iso_now);
    let activity = resumed
        .map(|stored| stored.activity.clone())
        .unwrap_or_default();
    let request = {
        let mut state = lock(&mode.state);
        if sequence.is_some_and(|generation| !state.all_sequence_current(generation)) {
            drop(state);
            remove_staging(&target.root, &run_id);
            return false;
        }
        state.request += 1;
        let request = state.request;
        state.set_status(
            agent,
            AgentStatus {
                state: "running",
                started_at: Some(started_at.clone()),
                ended_at: None,
                error: None,
            },
        );
        state.run = Some(Run {
            run_id: run_id.clone(),
            staging_dir: staging_dir.clone(),
            cwd: target.root.clone(),
            started_at: started_at.clone(),
            agent: descriptor.id.to_string(),
            mode: run_mode,
            activity,
            question: None,
            remote: target.remote.clone(),
            resumed: resumed.is_some(),
            peer: None,
        });
        state.starting = false;
        state.interrupted = false;
        request
    };
    app.shared
        .journal
        .write("lifecycle", "codebase-start", None);
    app.shared.broadcast(json!({
        "type": "codebaseStarted",
        "runId": run_id,
        "startedAt": started_at,
        "agent": descriptor.id,
        "mode": run_mode,
    }));
    push_state(app, mode);

    let mut environment = match app.providers.select_environment().await {
        Ok(environment) => environment
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect::<HashMap<String, String>>(),
        Err(error) => {
            let run = lock(&mode.state).run.clone();
            if let Some(run) = run.filter(|run| still_current(mode, &run.run_id, request)) {
                fail_codebase(
                    app,
                    mode,
                    &run,
                    &format!("Could not start the {} agent: {error}", descriptor.label),
                );
            }
            return false;
        }
    };
    // The peer's MCP server judges a staged skill against this agent's owned
    // set, so it needs the identity before its first tool call.
    environment.insert(DISCOVER_AGENT_ENV.to_string(), descriptor.id.to_string());
    // A remote run stages inside its clone, so every staging tool must resolve
    // its root there while the harness and its binary stay the dashboard's.
    environment.insert(
        "REPO_DIR".to_string(),
        target.root.to_string_lossy().into_owned(),
    );
    let harness = crate::version::running_harness_dir();
    environment.insert(
        "DEVBOARD_HARNESS_DIR".to_string(),
        harness.to_string_lossy().into_owned(),
    );
    environment.insert(
        "DEVBOARD_BIN".to_string(),
        crate::relaunch::own_program()
            .to_string_lossy()
            .into_owned(),
    );
    if !still_current(mode, &run_id, request) {
        return false;
    }

    let activity_run = run_id.clone();
    let activity_app = Arc::clone(app);
    let activity_mode = Arc::clone(mode);
    let on_activity: crate::detached_run::ActivityCallback =
        Arc::new(move |activity: crate::acp::AcpActivity| {
            let frame = {
                let mut state = lock(&activity_mode.state);
                let Some(run) = state.run.as_mut().filter(|run| run.run_id == activity_run) else {
                    return;
                };
                activity_app
                    .shared
                    .journal
                    .write("activity", &activity.text, None);
                let append = activity.append && !run.activity.is_empty();
                append_activity(run, &activity.text, append);
                let mut frame = json!({
                    "type": "codebaseActivity",
                    "agent": run.agent,
                    "text": activity.text,
                });
                if append {
                    frame["append"] = Value::Bool(true);
                }
                frame
            };
            activity_app.shared.send_all(frame, None);
        });
    let question_run = run_id.clone();
    let question_app = Arc::clone(app);
    let question_mode = Arc::clone(mode);
    let on_question: crate::detached_run::QuestionCallback =
        Arc::new(move |question: AcpQuestion| {
            let frame = {
                let mut state = lock(&question_mode.state);
                let Some(run) = state.run.as_mut().filter(|run| run.run_id == question_run) else {
                    return;
                };
                question_app
                    .shared
                    .journal
                    .write("question", &question.message, Some("codebase"));
                run.question = Some(question.clone());
                json!({
                    "type": "codebaseQuestion",
                    "agent": run.agent,
                    "id": acp_id_json(&question.id),
                    "message": question.message,
                    "options": serde_json::to_value(&question.options)
                        .unwrap_or(Value::Array(Vec::new())),
                })
            };
            question_app.shared.send_all(frame, None);
        });
    let stderr_app = Arc::clone(app);
    let on_stderr: crate::detached_run::StderrCallback = Arc::new(move |text: String| {
        stderr_app.shared.journal.write("acp-stderr", &text, None);
        eprint!("{text}");
    });

    let skip_activity = lock(&mode.state)
        .run
        .as_ref()
        .filter(|run| run.run_id == run_id)
        .map(|run| run.activity.len())
        .unwrap_or(0);
    let mut options = DetachedPeerOptions::new(
        repo_dir.clone(),
        app.config().state_dir.clone(),
        "codebase",
        run_id.clone(),
        app.instance.clone(),
        format!("{} --no-skills", app.config().agent_command),
        target.root.to_string_lossy().into_owned(),
    )
    .env(environment)
    .skip_activity(skip_activity)
    .attach_only(attach)
    .activity(on_activity)
    .question(on_question)
    .stderr(on_stderr);
    options.harness_version = app.running_version.clone();
    let peer = DetachedPeer::new(options);
    {
        let mut state = lock(&mode.state);
        match state.run.as_mut().filter(|run| run.run_id == run_id) {
            Some(run) => {
                if attach {
                    if let Some(stored) = peer.state() {
                        if let Some(question) = stored.question {
                            run.question = Some(question);
                        }
                    }
                }
                run.peer = Some(Arc::clone(&peer));
            }
            None => {
                peer.close();
                return false;
            }
        }
    }
    if attach {
        push_state(app, mode);
    }

    let pr_count = if descriptor.id == "discover-pr-knowledge" {
        Some(pr_count.unwrap_or(100))
    } else {
        None
    };
    let prompt = match pr_count {
        Some(count) => format!("{} {} {}", descriptor.command, staging_dir.display(), count),
        None => format!("{} {}", descriptor.command, staging_dir.display()),
    };
    let outcome = peer.run(&prompt).await;
    if !still_current(mode, &run_id, request) {
        return false;
    }
    match outcome {
        Ok(DetachedRunOutcome::Completed) | Ok(DetachedRunOutcome::Attached) => {}
        Ok(DetachedRunOutcome::Stopped)
        | Ok(DetachedRunOutcome::Preserved)
        | Ok(DetachedRunOutcome::Cancelled) => return false,
        Err(message) => {
            let run = lock(&mode.state).run.clone();
            if let Some(run) = run.filter(|run| still_current(mode, &run.run_id, request)) {
                fail_codebase(
                    app,
                    mode,
                    &run,
                    &format!("The {} run failed: {message}", descriptor.label),
                );
            }
            return false;
        }
    }
    let published = (|| -> Result<(), String> {
        if !target.root.is_dir() {
            return Err(if target.remote.is_none() {
                "the host directory disappeared during the run".to_string()
            } else {
                "the run's checkout was removed during the run".to_string()
            });
        }
        let facts = host_facts(&target.root);
        if facts.fingerprint != facts_before.fingerprint {
            return Err("the agent changed host files outside its staging directory".to_string());
        }
        publish_agent_staged(
            &target.root,
            &run_id,
            &facts,
            &staging_dir,
            &target.project,
            descriptor.id,
        )
        .map(|_| ())
    })();
    if let Err(error) = published {
        let run = lock(&mode.state).run.clone();
        if let Some(run) = run.filter(|run| still_current(mode, &run.run_id, request)) {
            fail_codebase(
                app,
                mode,
                &run,
                &format!("{} failed: {error}", descriptor.label),
            );
        }
        return false;
    }
    remove_staging(&target.root, &run_id);
    {
        let mut state = lock(&mode.state);
        if let Some(run) = state.run.take() {
            if let Some(peer) = &run.peer {
                peer.close();
            }
        }
        state.set_status(
            agent,
            AgentStatus {
                state: "succeeded",
                started_at: Some(started_at),
                ended_at: Some(iso_now()),
                error: None,
            },
        );
    }
    push_state(app, mode);
    let _ = repo_dir;
    true
}

fn finish_codebase_command(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    target: &CodebaseTarget,
    run_mode: &'static str,
    agent: &str,
) {
    if let Some(remote) = &target.remote {
        let run_id = lock(&mode.state)
            .checkout
            .as_ref()
            .map(|checkout| checkout.run_id.clone())
            .unwrap_or_else(|| now_millis().to_string());
        let record = RetainedRemoteProject {
            url: remote.url.clone(),
            owner: remote.owner.clone(),
            repo: remote.repo.clone(),
            completed_at: iso_now(),
        };
        let remote_root = lock(&mode.state).remote_root.clone();
        match retain_remote_project(&remote_root, &target.root, &record, &run_id) {
            Err(retained) => {
                let mut state = lock(&mode.state);
                state.all_active = false;
                let started = state.status(agent).started_at;
                state.set_status(
                    agent,
                    AgentStatus {
                        state: "failed",
                        started_at: started,
                        ended_at: Some(iso_now()),
                        error: Some(format!("Codebase failed: {retained}")),
                    },
                );
                drop(state);
                release_remote_checkout(app, mode);
                app.shared.broadcast(json!({
                    "type": "codebaseError",
                    "message": format!("Codebase failed: {retained}"),
                    "agent": agent,
                }));
                push_state(app, mode);
                app.shared.broadcast(json!({
                    "type": "codebaseStopped",
                    "completed": false,
                    "agent": agent,
                    "mode": run_mode,
                }));
                return;
            }
            Ok(()) => {
                lock(&mode.state).target = Some(remote.clone());
            }
        }
    }
    release_remote_checkout(app, mode);
    {
        let mut state = lock(&mode.state);
        state.interrupted = false;
        state.all_active = false;
    }
    push_state(app, mode);
    app.shared.broadcast(json!({
        "type": "codebaseStopped",
        "completed": true,
        "agent": agent,
        "mode": run_mode,
    }));
}

/// The one concrete line git printed for the operator: the last fatal or
/// error line when there is one, otherwise the last non-empty line. Bounded
/// so a notice stays readable.
fn clone_failure_reason(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let line = lines
        .iter()
        .rev()
        .find(|line| line.starts_with("fatal:") || line.starts_with("error:"))
        .or_else(|| lines.last())
        .copied()
        .unwrap_or("git reported no diagnostic");
    line.chars().take(400).collect()
}

/// Drops a clone reservation and everything it named, then reports why.
fn fail_clone(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    conn: Option<&Conn>,
    remote_root: &Path,
    staging: &Path,
    staging_name: &str,
    message: String,
) -> bool {
    lock(&mode.state).cloning = None;
    let _ = fs::remove_dir_all(staging);
    release_scratch_entry(remote_root, staging_name);
    report_codebase_failure(app, mode, conn, &message);
    push_state(app, mode);
    false
}

/// Restores a reused checkout to the commit it was cloned at, drops whatever a
/// stopped or failed run left behind, and applies the saved publication and the
/// Discover wrappers the peer reads. No network access happens here.
fn prepare_reused_checkout(
    scratch_root: &Path,
    target: &RemoteRepository,
    checkout: &Path,
) -> Result<(), String> {
    git_output(checkout, &["reset", "--hard", "HEAD"])
        .ok_or_else(|| "the saved checkout could not be reset".to_string())?;
    git_output(checkout, &["clean", "-fdx"])
        .ok_or_else(|| "the saved checkout could not be cleaned".to_string())?;
    let retained = remote_project_directory(scratch_root, &target.owner, &target.repo);
    for tree in ["codebase", "skills"] {
        let from = retained.join(".omp").join(tree);
        if !from.exists() {
            continue;
        }
        let destination = checkout.join(".omp").join(tree);
        copy_directory(&from, &destination).map_err(|error| {
            format!(
                "the retained Codebase artifacts could not be copied into the checkout: {error}"
            )
        })?;
    }
    crate::cli_install::install_discover_support(checkout).map_err(|error| {
        format!("the Codebase command wrappers could not be written into the checkout: {error}")
    })?;
    Ok(())
}

/// Moves one finished staging clone into the target's persistent checkout,
/// keeping the previous checkout until the new one is in place.
fn promote_remote_checkout(
    scratch_root: &Path,
    target: &RemoteRepository,
    staging: &Path,
    run_id: &str,
) -> Result<(), String> {
    let directory = remote_project_directory(scratch_root, &target.owner, &target.repo);
    let checkout = directory.join(REMOTE_CHECKOUT_NAME);
    let previous = scratch_root.join(format!("{REMOTE_TRANSIENT_PREFIX}checkout-{run_id}"));
    let previous_name = previous
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    claim_scratch_entry(scratch_root, &previous_name);
    let outcome = (|| -> Result<(), String> {
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let _ = fs::remove_dir_all(&previous);
        let had_previous = checkout.exists();
        if had_previous {
            fs::rename(&checkout, &previous).map_err(|error| error.to_string())?;
        }
        if let Err(error) = fs::rename(staging, &checkout) {
            if had_previous {
                let _ = fs::rename(&previous, &checkout);
            }
            return Err(error.to_string());
        }
        let _ = fs::remove_dir_all(&previous);
        Ok(())
    })();
    release_scratch_entry(scratch_root, &previous_name);
    outcome
}

async fn ensure_remote_checkout(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    conn: Option<&Conn>,
    target: &RemoteRepository,
) -> bool {
    let run_id = new_run_id();
    let remote_root = lock(&mode.state).remote_root.clone();
    // A saved target keeps the clone its save produced: a run reuses it instead
    // of cloning again, and only restores it to the commit the save recorded.
    if let Some(checkout) = reusable_remote_checkout(&remote_root, target) {
        match prepare_reused_checkout(&remote_root, target, &checkout) {
            Ok(()) => {
                {
                    let mut state = lock(&mode.state);
                    state.cloning = None;
                    state.checkout = Some(Checkout {
                        run_id,
                        dir: checkout,
                        target: target.clone(),
                    });
                    state.starting = true;
                }
                push_state(app, mode);
                return true;
            }
            Err(_) => {
                // A checkout that cannot be restored is replaced once, so one
                // damaged tree never blocks every later run.
                let _ = fs::remove_dir_all(&checkout);
            }
        }
    }
    let staging = remote_staging_directory(&remote_root, &run_id);
    let staging_name = staging
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Name the clone in the locked section that owns the mode's start slot,
    // before any scratch work: a claim taken by `start_remote` is filled in
    // here, and a claim taken by a run start is this clone's alone, because
    // that start already holds `starting`.
    {
        let mut state = lock(&mode.state);
        state.cloning = Some(Cloning {
            url: target.url.clone(),
            target: Some(target.clone()),
            staging: Some(staging.clone()),
        });
    }
    if let Err(error) = fs::create_dir_all(&remote_root) {
        return fail_clone(
            app,
            mode,
            conn,
            &remote_root,
            &staging,
            &staging_name,
            format!("Could not prepare the Codebase scratch root: {error}"),
        );
    }
    if !claim_scratch_entry(&remote_root, &staging_name) {
        return fail_clone(
            app,
            mode,
            conn,
            &remote_root,
            &staging,
            &staging_name,
            format!(
                "Could not prepare the Codebase scratch root: the scratch root is not writable: {}",
                remote_root.display()
            ),
        );
    }
    app.shared
        .journal
        .write("lifecycle", "codebase-remote-clone", None);
    push_state(app, mode);

    let clone_failed = |message: String| -> bool {
        fail_clone(
            app,
            mode,
            conn,
            &remote_root,
            &staging,
            &staging_name,
            message,
        )
    };
    let repo_dir = app.config().repo_dir.clone();
    match clone_target(target, &repo_dir, &remote_root, &run_id).await {
        CloneOutcome::Cloned => {}
        CloneOutcome::TimedOut(seconds) => {
            return clone_failed(format!(
                "The repository clone timed out after {seconds} seconds."
            ));
        }
        CloneOutcome::Failed { reason, code } => {
            return clone_failed(format!(
                "The repository clone failed: {reason} (git exited with status {code})."
            ));
        }
    }
    if !staging.is_dir() {
        return clone_failed("The repository clone produced no readable directory.".to_string());
    }
    if let Err(error) = promote_remote_checkout(&remote_root, target, &staging, &run_id) {
        return clone_failed(format!(
            "The repository clone could not be kept for later runs: {error}"
        ));
    }
    release_scratch_entry(&remote_root, &staging_name);
    let checkout = remote_checkout_directory(&remote_root, &target.owner, &target.repo);
    if let Err(error) = prepare_reused_checkout(&remote_root, target, &checkout) {
        let _ = fs::remove_dir_all(&checkout);
        return clone_failed(format!("The saved checkout could not be prepared: {error}"));
    }
    {
        let mut state = lock(&mode.state);
        state.cloning = None;
        state.checkout = Some(Checkout {
            run_id,
            dir: checkout,
            target: target.clone(),
        });
        state.starting = true;
    }
    push_state(app, mode);
    true
}

async fn resolve_codebase_root(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    conn: Option<&Conn>,
) -> Option<CodebaseTarget> {
    let repo_dir = app.config().repo_dir.clone();
    let target = lock(&mode.state).target.clone();
    let has_checkout = lock(&mode.state).checkout.is_some();
    if let (Some(target), false) = (target.as_ref(), has_checkout) {
        if !ensure_remote_checkout(app, mode, conn, target).await {
            return None;
        }
    }
    let checkout = lock(&mode.state).checkout.clone();
    let remote = checkout.as_ref().map(|checkout| checkout.target.clone());
    let root = match &checkout {
        Some(checkout) => checkout.dir.clone(),
        None => repo_dir.clone(),
    };
    Some(CodebaseTarget {
        root,
        project: project_name(&repo_dir, remote.as_ref()),
        remote,
    })
}

async fn start_all(app: &Arc<App>, mode: &Arc<Mode>, conn: Option<&Conn>, claimed: bool) {
    if !claimed && start_refusal(app, mode, conn) {
        return;
    }
    let Some(target) = resolve_codebase_root(app, mode, conn).await else {
        release_run_claim(mode);
        return;
    };
    let generation = {
        let mut state = lock(&mode.state);
        let generation = state.claim_all_sequence();
        // The run-all marker now owns the start slot; `starting` means only
        // the clone-to-first-run handoff from here on.
        state.starting = false;
        generation
    };
    push_state(app, mode);
    let mut last = DISCOVER_RUN_ORDER[0];
    for id in DISCOVER_RUN_ORDER {
        // A stop, an abort, or a newer claim between two agents ends this
        // sequence: the transition state it pushes is `active: false` and
        // `runningAll: true`, which is exactly the state Stop accepts.
        if !lock(&mode.state).all_sequence_current(generation) {
            return;
        }
        last = id;
        let published = run_agent(
            app,
            mode,
            conn,
            id,
            "all",
            Some(generation),
            &target,
            None,
            false,
            None,
        )
        .await;
        if !published {
            return;
        }
    }
    if !lock(&mode.state).all_sequence_current(generation) {
        return;
    }
    finish_codebase_command(app, mode, &target, "all", last);
}

/// The PR Comment Knowledge count a start control sent. `0` means all history;
/// a blank or non-integer value is refused with the concrete problem.
fn discover_pr_count(value: &Value) -> Result<u64, String> {
    let refuse = |text: &str| {
        format!(
            "PR Comment Knowledge count must be 0 (all pull requests) or a positive integer; got {text}."
        )
    };
    match value {
        Value::Null => Ok(100),
        Value::Number(number) => {
            if let Some(count) = number.as_u64() {
                return Ok(count);
            }
            match number.as_i64() {
                Some(negative) => Err(refuse(&negative.to_string())),
                None => Err(refuse(&number.to_string())),
            }
        }
        Value::String(text) => {
            let text = text.trim();
            if text.is_empty() {
                return Err(
                    "The PR Comment Knowledge count is blank. Use 0 for all pull requests or a positive integer."
                        .to_string(),
                );
            }
            match text.parse::<u64>() {
                Ok(count) => Ok(count),
                Err(_) => Err(refuse(text)),
            }
        }
        other => Err(refuse(&other.to_string())),
    }
}

async fn start_agent(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, agent: &Value, count: &Value) {
    let Some(id) = agent.as_str() else {
        notify_codebase_failure(Some(conn), "A Codebase start needs an agent id.");
        return;
    };
    if discover_agent(id).is_none() {
        notify_codebase_failure(Some(conn), &format!("Unknown Discover agent: {id}."));
        return;
    }
    let pr_count = if id == "discover-pr-knowledge" {
        match discover_pr_count(count) {
            Ok(count) => Some(count),
            Err(error) => {
                notify_codebase_failure(Some(conn), &error);
                return;
            }
        }
    } else {
        None
    };
    if start_refusal(app, mode, Some(conn)) {
        return;
    }
    let Some(target) = resolve_codebase_root(app, mode, Some(conn)).await else {
        release_run_claim(mode);
        return;
    };
    let published = run_agent(
        app,
        mode,
        Some(conn),
        id,
        "single",
        None,
        &target,
        None,
        false,
        pr_count,
    )
    .await;
    if !published {
        return;
    }
    finish_codebase_command(app, mode, &target, "single", id);
}

fn retained_project_for(mode: &Arc<Mode>, url: &str) -> Option<RetainedRemoteProject> {
    let parsed = parse_remote_url(url).ok()?;
    let name = remote_clone_name(&parsed.owner, &parsed.repo);
    let remote_root = lock(&mode.state).remote_root.clone();
    list_retained_projects(&remote_root)
        .into_iter()
        .find(|project| remote_clone_name(&project.owner, &project.repo) == name)
}

fn remote_change_refusal(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, action: &str) -> bool {
    let (cloning, active) = {
        let state = lock(&mode.state);
        (state.cloning.is_some(), codebase_active(&state))
    };
    if cloning {
        notify_codebase_failure(
            Some(conn),
            "A repository clone is active. Wait for it to finish.",
        );
        return true;
    }
    if active {
        notify_codebase_failure(
            Some(conn),
            &format!("A Codebase run is active. Stop it before {action}."),
        );
        return true;
    }
    if let Some(busy) = busy_reason(app) {
        notify_codebase_failure(
            Some(conn),
            &format!("The remote target cannot be changed: {busy}"),
        );
        return true;
    }
    false
}

/// Makes one saved target the active scope: its cards start idle, the previous
/// run's notices are gone, and the host checkout's own cards stay untouched.
fn enter_saved_target(state: &mut ModeState, target: RemoteRepository) {
    state.target = Some(target);
    state.remote_status.reset();
    state.interrupted = false;
    state.notice = None;
}

fn switch_codebase_remote(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, url: &str) {
    if remote_unavailable(app, mode, conn) {
        return;
    }
    release_orphaned_checkout(app, mode);
    if remote_change_refusal(app, mode, conn, "switching projects") {
        return;
    }
    let Some(retained) = retained_project_for(mode, url) else {
        notify_codebase_failure(
            Some(conn),
            &format!("No saved Codebase target matches {}.", url.trim()),
        );
        return;
    };
    {
        let mut state = lock(&mode.state);
        enter_saved_target(
            &mut state,
            RemoteRepository {
                url: retained.url,
                owner: retained.owner,
                repo: retained.repo,
            },
        );
    }
    app.shared
        .journal
        .write("lifecycle", "codebase-remote-switch", None);
    push_state(app, mode);
}

fn remove_codebase_remote(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, url: &str) {
    if remote_unavailable(app, mode, conn) {
        return;
    }
    release_orphaned_checkout(app, mode);
    if remote_change_refusal(app, mode, conn, "removing a project") {
        return;
    }
    let Some(retained) = retained_project_for(mode, url) else {
        notify_codebase_failure(
            Some(conn),
            &format!("No saved Codebase target matches {}.", url.trim()),
        );
        return;
    };
    let remote_root = lock(&mode.state).remote_root.clone();
    if let Some(error) = remove_retained_project(&remote_root, &retained) {
        notify_codebase_failure(
            Some(conn),
            &format!("The saved Codebase target could not be removed: {error}"),
        );
        return;
    }
    let mut state = lock(&mode.state);
    if let Some(target) = &state.target {
        if remote_clone_name(&target.owner, &target.repo)
            == remote_clone_name(&retained.owner, &retained.repo)
        {
            state.target = None;
        }
    }
    drop(state);
    app.shared
        .journal
        .write("lifecycle", "codebase-remote-remove", None);
    push_state(app, mode);
}

fn clear_codebase_remote(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn) {
    if remote_unavailable(app, mode, conn) {
        return;
    }
    release_orphaned_checkout(app, mode);
    {
        let state = lock(&mode.state);
        if state.cloning.is_some() {
            drop(state);
            notify_codebase_failure(
                Some(conn),
                "A repository clone is active. Wait for it to finish.",
            );
            return;
        }
        if codebase_active(&state) {
            drop(state);
            notify_codebase_failure(
                Some(conn),
                "A Codebase run is active. Stop it before clearing the remote target.",
            );
            return;
        }
    }
    if let Some(busy) = busy_reason(app) {
        notify_codebase_failure(
            Some(conn),
            &format!("The remote target cannot be cleared: {busy}"),
        );
        return;
    }
    {
        let mut state = lock(&mode.state);
        if state.target.is_none() {
            drop(state);
            notify_codebase_failure(Some(conn), "No remote Codebase target is active.");
            return;
        }
        state.target = None;
    }
    app.shared
        .journal
        .write("lifecycle", "codebase-remote-clear", None);
    push_state(app, mode);
}

async fn save_codebase_remote(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, url: &str) {
    if remote_unavailable(app, mode, conn) {
        return;
    }
    release_orphaned_checkout(app, mode);
    if remote_change_refusal(app, mode, conn, "saving a project") {
        return;
    }
    let parsed = match parse_remote_url(url) {
        Ok(parsed) => parsed,
        Err(reason) => {
            notify_codebase_failure(
                Some(conn),
                &format!("Could not save the repository: {reason}."),
            );
            return;
        }
    };
    // Claim the clone in the locked section that refuses one, so no start can
    // pass the check while this save is still validating.
    {
        let mut state = lock(&mode.state);
        if state.cloning.is_some() {
            drop(state);
            notify_codebase_failure(
                Some(conn),
                "A repository clone is active. Wait for it to finish.",
            );
            return;
        }
        if codebase_active(&state) {
            drop(state);
            notify_codebase_failure(
                Some(conn),
                "A Codebase run is active. Stop it before saving a project.",
            );
            return;
        }
        state.cloning = Some(Cloning {
            url: parsed.url.clone(),
            target: Some(parsed.clone()),
            staging: None,
        });
    }
    let abandon = |message: String| {
        lock(&mode.state).cloning = None;
        notify_codebase_failure(Some(conn), &message);
        push_state(app, mode);
    };
    let repo_dir = app.config().repo_dir.clone();
    let remote_root = lock(&mode.state).remote_root.clone();
    if !is_inside_repository(&repo_dir, &remote_root) {
        abandon(
            "The Codebase scratch root is outside the repository. STATE_DIR must name a directory inside the repository."
                .to_string(),
        );
        return;
    }
    if let Some(busy) = busy_reason(app) {
        abandon(format!("A repository cannot be saved: {busy}"));
        return;
    }
    let run_id = new_run_id();
    let staging = remote_staging_directory(&remote_root, &run_id);
    let staging_name = staging
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(cloning) = lock(&mode.state).cloning.as_mut() {
        cloning.staging = Some(staging.clone());
    }
    if let Err(error) = fs::create_dir_all(&remote_root) {
        fail_clone(
            app,
            mode,
            Some(conn),
            &remote_root,
            &staging,
            &staging_name,
            format!("Could not prepare the Codebase scratch root: {error}"),
        );
        return;
    }
    if !claim_scratch_entry(&remote_root, &staging_name) {
        fail_clone(
            app,
            mode,
            Some(conn),
            &remote_root,
            &staging,
            &staging_name,
            format!(
                "Could not prepare the Codebase scratch root: the scratch root is not writable: {}",
                remote_root.display()
            ),
        );
        return;
    }
    app.shared
        .journal
        .write("lifecycle", "codebase-remote-save", None);
    push_state(app, mode);

    match clone_target(&parsed, &repo_dir, &remote_root, &run_id).await {
        CloneOutcome::Cloned => {}
        CloneOutcome::TimedOut(seconds) => {
            fail_clone(
                app,
                mode,
                Some(conn),
                &remote_root,
                &staging,
                &staging_name,
                format!("The repository clone timed out after {seconds} seconds."),
            );
            return;
        }
        CloneOutcome::Failed { reason, code } => {
            fail_clone(
                app,
                mode,
                Some(conn),
                &remote_root,
                &staging,
                &staging_name,
                format!("The repository clone failed: {reason} (git exited with status {code})."),
            );
            return;
        }
    }
    if !staging.is_dir() {
        fail_clone(
            app,
            mode,
            Some(conn),
            &remote_root,
            &staging,
            &staging_name,
            "The repository clone produced no readable directory.".to_string(),
        );
        return;
    }
    let directory = remote_project_directory(&remote_root, &parsed.owner, &parsed.repo);
    let had_record = directory.join(REMOTE_RECORD_NAME).is_file();
    // The save's clone is the checkout its runs reuse. Keep it under the saved
    // target instead of discarding it, so no run clones the repository again.
    if let Err(error) = promote_remote_checkout(&remote_root, &parsed, &staging, &run_id) {
        fail_clone(
            app,
            mode,
            Some(conn),
            &remote_root,
            &staging,
            &staging_name,
            format!("The repository clone could not be kept for later runs: {error}."),
        );
        return;
    }
    release_scratch_entry(&remote_root, &staging_name);
    if let Err(error) = save_target_record(&directory, &parsed) {
        if !had_record {
            let _ = fs::remove_dir_all(&directory);
        }
        fail_clone(
            app,
            mode,
            Some(conn),
            &remote_root,
            &staging,
            &staging_name,
            format!("The repository could not be saved: {error}."),
        );
        return;
    }
    {
        let mut state = lock(&mode.state);
        state.cloning = None;
        enter_saved_target(&mut state, parsed);
    }
    app.shared
        .journal
        .write("lifecycle", "codebase-remote-saved", None);
    push_state(app, mode);
}

/// Resumes one interrupted remote run. A remote URL a page enters is saved,
/// never run: this path exists only for a run the dashboard already owned.
async fn start_remote(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    conn: Option<&Conn>,
    url: &str,
    resumed: StoredCodebase,
) {
    if let Some(conn) = conn {
        if remote_unavailable(app, mode, conn) {
            return;
        }
    } else if !lock(&mode.state).remote_available {
        return;
    }
    // Record the clone in the same locked section that refuses one. The URL's
    // target and staging are filled in before the scratch-root work starts, so
    // no second start can pass this check while the first is still parsing.
    {
        let mut state = lock(&mode.state);
        if state.cloning.is_some() {
            drop(state);
            report_codebase_failure(app, mode, conn, "A repository clone is already active.");
            return;
        }
        let resuming = state.interrupted;
        if codebase_active(&state) && !resuming {
            drop(state);
            report_codebase_failure(app, mode, conn, "A Codebase run is already active.");
            return;
        }
        state.cloning = Some(Cloning {
            url: url.to_string(),
            target: None,
            staging: None,
        });
    }
    let abandon = |message: String| {
        lock(&mode.state).cloning = None;
        report_codebase_failure(app, mode, conn, &message);
    };
    if let Some(busy) = busy_reason(app) {
        abandon(format!("A repository clone cannot start: {busy}"));
        return;
    }
    let repo_dir = app.config().repo_dir.clone();
    let remote_root = lock(&mode.state).remote_root.clone();
    if !is_inside_repository(&repo_dir, &remote_root) {
        abandon(
            "The Codebase scratch root is outside the repository. STATE_DIR must name a directory inside the repository."
                .to_string(),
        );
        return;
    }
    let parsed = match parse_remote_url(url) {
        Ok(parsed) => parsed,
        Err(reason) => {
            abandon(format!("Could not clone the repository: {reason}."));
            return;
        }
    };
    if !ensure_remote_checkout(app, mode, conn, &parsed).await {
        return;
    }
    if discover_agent(&resumed.agent).is_none() {
        release_remote_checkout(app, mode);
        push_state(app, mode);
        return;
    }
    let Some(target) = resolve_codebase_root(app, mode, conn).await else {
        release_run_claim(mode);
        return;
    };
    let published = run_agent(
        app,
        mode,
        conn,
        &resumed.agent,
        "single",
        None,
        &target,
        Some(&resumed),
        false,
        None,
    )
    .await;
    if published {
        let agent = resumed.agent.clone();
        finish_codebase_command(app, mode, &target, "single", &agent);
    }
}

async fn resume_codebase_run(app: Arc<App>, mode: Arc<Mode>, stored: StoredCodebase) {
    if discover_agent(&stored.agent).is_none() {
        return;
    }
    let config = app.config();
    let attach = crate::detached_run::detached_run_live(
        &config.state_dir,
        &config.repo_dir,
        "codebase",
        &stored.run_id,
        &app.instance,
    );
    if !attach {
        let staging = PathBuf::from(&stored.staging_dir);
        let _ = fs::remove_dir_all(&staging);
        if let Some(parent) = staging.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
    if stored.remote.is_none() {
        {
            let state = lock(&mode.state);
            if state.cloning.is_some() || state.all_active || state.starting {
                return;
            }
        }
        if busy_reason(&app).is_some() {
            return;
        }
        let repo_dir = app.config().repo_dir.clone();
        let target = CodebaseTarget {
            root: repo_dir.clone(),
            remote: None,
            project: project_name(&repo_dir, None),
        };
        let published = run_agent(
            &app,
            &mode,
            None,
            &stored.agent,
            "single",
            None,
            &target,
            Some(&stored),
            attach,
            None,
        )
        .await;
        if published {
            let agent = stored.agent.clone();
            finish_codebase_command(&app, &mode, &target, "single", &agent);
        }
        return;
    }
    if !lock(&mode.state).remote_available {
        report_codebase_failure(
            &app,
            &mode,
            None,
            &format!(
                "The Codebase run started at {} was interrupted when the server restarted, and a remote run cannot be resumed in this installation.",
                stored.started_at
            ),
        );
        push_state(&app, &mode);
        return;
    }
    let Some(remote) = stored.remote.clone() else {
        return;
    };
    start_remote(&app, &mode, None, &remote.url, stored).await;
}

/// Ends the work a graceful stop would abandon. The run's peer closes, its
/// staging goes, and a clone or checkout no successor owns is released. This
/// is a filesystem cleanup only: a stopping dashboard publishes nothing.
pub fn shutdown(app: &Arc<App>) {
    let mode = mode_for(app);
    let (run, setup, cloning, remote_root) = {
        let mut state = lock(&mode.state);
        state.request += 1;
        let run = state.run.take();
        let setup = state.setup_run.take();
        let cloning = state.cloning.take();
        state.checkout = None;
        state.all_active = false;
        state.starting = false;
        let remote_root = state.remote_root.clone();
        (run, setup, cloning, remote_root)
    };
    if let Some(setup) = setup {
        if let Some(peer) = &setup.peer {
            peer.close();
        }
    }
    if let Some(run) = run {
        if let Some(peer) = &run.peer {
            peer.close();
        }
        remove_staging(&run.cwd, &run.run_id);
    }
    if let Some(cloning) = cloning {
        if let Some(staging) = &cloning.staging {
            let _ = fs::remove_dir_all(staging);
            let name = staging
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            release_scratch_entry(&remote_root, &name);
        }
    }
}

fn stop_codebase(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn) {
    let run = {
        let mut state = lock(&mode.state);
        if state.run.is_none() && !state.all_active {
            drop(state);
            notify_codebase_failure(Some(conn), "No Codebase run is active.");
            return;
        }
        state.request += 1;
        let run = state.run.take();
        state.all_active = false;
        if let Some(run) = &run {
            match &run.peer {
                Some(peer) => peer.close(),
                None => {
                    let directory = crate::detached_run::detached_run_directory(
                        &app.config().state_dir,
                        &app.config().repo_dir,
                        "codebase",
                        &run.run_id,
                    );
                    crate::detached_run::write_detached_run_command(
                        &crate::detached_run::detached_run_control_directory(&directory),
                        &crate::detached_run::DetachedRunCommand::Stop,
                    );
                }
            }
            remove_staging(&run.cwd, &run.run_id);
            let started = state
                .status(&run.agent)
                .started_at
                .unwrap_or_else(|| run.started_at.clone());
            state.set_status(
                &run.agent,
                AgentStatus {
                    state: "failed",
                    started_at: Some(started),
                    ended_at: Some(iso_now()),
                    error: Some("Stopped by the operator.".to_string()),
                },
            );
        }
        run
    };
    release_remote_checkout(app, mode);
    app.shared.broadcast(json!({
        "type": "codebaseStopped",
        "completed": false,
        "agent": run.as_ref().map(|run| run.agent.clone()),
        "mode": run.as_ref().map(|run| run.mode).unwrap_or("all"),
    }));
    push_state(app, mode);
}

async fn answer_codebase(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, id: &Value, value: &Value) {
    let question = {
        let state = lock(&mode.state);
        let Some(run) = &state.run else {
            drop(state);
            notify_codebase_failure(Some(conn), "No Codebase run is active.");
            return;
        };
        run.question.clone()
    };
    let id_text = match id {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    };
    let value_text = value.as_str().map(str::trim).unwrap_or("");
    let Some(id_text) = id_text.filter(|text| !text.is_empty()) else {
        notify_codebase_failure(
            Some(conn),
            "An answer needs the question id and a non-empty value.",
        );
        return;
    };
    if value_text.is_empty() {
        notify_codebase_failure(
            Some(conn),
            "An answer needs the question id and a non-empty value.",
        );
        return;
    }
    let Some(question) = question else {
        notify_codebase_failure(Some(conn), "No pending Codebase question with that id.");
        return;
    };
    if question.id.as_key() != id_text {
        notify_codebase_failure(Some(conn), "No pending Codebase question with that id.");
        return;
    }
    let peer = lock(&mode.state)
        .run
        .as_ref()
        .and_then(|run| run.peer.clone());
    let Some(peer) = peer else {
        notify_codebase_failure(Some(conn), "The Codebase question is no longer pending.");
        return;
    };
    let answered = peer.answer(&question.id, value_text);
    if !answered {
        notify_codebase_failure(Some(conn), "The Codebase question is no longer pending.");
        return;
    }
    if let Some(run) = lock(&mode.state).run.as_mut() {
        run.question = None;
    }
    let _ = app;
}

fn discover_term_request(context: &Value, id: &Value) -> Option<(String, String)> {
    let context = context.as_str().filter(|text| !text.is_empty())?;
    let id = id.as_str().filter(|text| !text.is_empty())?;
    Some((context.to_string(), id.to_string()))
}

fn today() -> String {
    let now = OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day()
    )
}

fn update_term(
    repo_dir: &Path,
    context: &str,
    id: &str,
    update: impl Fn(&mut Concept) -> Option<String>,
    action: &str,
    reason: Option<String>,
) -> Result<(), String> {
    if read_manifest(repo_dir)?.is_none() {
        return Err("no Codebase artifacts are published".to_string());
    }
    if !kebab_pattern().is_match(context) {
        return Err(invalid("context", "must be a bounded context name"));
    }
    let file = glossary_path(repo_dir, context);
    if !file.exists() {
        return Err(invalid(
            "context",
            format!("has no glossary at {context}.glossary.yaml"),
        ));
    }
    let host = host_files(repo_dir);
    let source = fs::read_to_string(&file).map_err(|error| error.to_string())?;
    let mut glossary = parse_glossary(
        &source,
        &format!("{context}.glossary.yaml"),
        repo_dir,
        &host,
        true,
        false,
    )?;
    let Some(concept) = glossary
        .concepts
        .iter_mut()
        .find(|concept| concept.id == id)
    else {
        return Err(format!("{id} is not a term of {context}"));
    };
    if let Some(refusal) = update(concept) {
        return Err(refusal);
    }
    let mut decisions = read_decisions(repo_dir)?;
    decisions.push(json!({
        "context": context,
        "id": id,
        "action": action,
        "reason": reason,
        "date": today(),
    }));
    let manifest = read_manifest(repo_dir)?
        .ok_or_else(|| "no Codebase artifacts are published".to_string())?;
    let mut next_manifest = manifest.as_object().cloned().unwrap_or_default();
    let mut digests = next_manifest
        .get("glossaryDigests")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    digests.insert(
        context.to_string(),
        Value::String(glossary_digest(&glossary)),
    );
    next_manifest.insert("glossaryDigests".to_string(), Value::Object(digests));
    let decisions_path = manifest
        .get("paths")
        .and_then(|paths| paths.get("decisions"))
        .and_then(Value::as_str)
        .unwrap_or(".omp/codebase/decisions.json")
        .to_string();
    write_transaction(
        &[
            FileWrite {
                path: glossary_path(repo_dir, context),
                content: render_glossary(&glossary),
            },
            FileWrite {
                path: repo_dir.join(decisions_path),
                content: render_json(&Value::Array(decisions)),
            },
            FileWrite {
                path: repo_dir.join(".omp/codebase/manifest.json"),
                content: render_json(&Value::Object(next_manifest)),
            },
        ],
        &[],
    )
}

fn confirm_glossary(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn, context: &Value, id: &Value) {
    let Some((context, id)) = discover_term_request(context, id) else {
        notify_codebase_failure(
            Some(conn),
            "Confirming a term needs its bounded context and id.",
        );
        return;
    };
    let repo_dir = app.config().repo_dir.clone();
    let root = target_root(&lock(&mode.state), &repo_dir);
    let outcome = update_term(
        &root,
        &context,
        &id,
        |concept| {
            if concept.status != "proposed" && concept.status != "unconfirmed" {
                return Some(format!("{id} is {}, not confirmable", concept.status));
            }
            concept.status = "confirmed".to_string();
            None
        },
        "confirm",
        None,
    );
    match outcome {
        Err(error) => notify_codebase_failure(Some(conn), &error),
        Ok(()) => push_state(app, mode),
    }
}

fn reject_glossary(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    conn: &Conn,
    context: &Value,
    id: &Value,
    reason: &Value,
) {
    let Some((context, id)) = discover_term_request(context, id) else {
        notify_codebase_failure(
            Some(conn),
            "Rejecting a term needs its bounded context, id, and reason.",
        );
        return;
    };
    let Some(reason) = reason.as_str() else {
        notify_codebase_failure(
            Some(conn),
            "Rejecting a term needs its bounded context, id, and reason.",
        );
        return;
    };
    let trimmed = reason.trim().to_string();
    if trimmed.is_empty() {
        notify_codebase_failure(Some(conn), "a rejection requires a non-empty reason");
        return;
    }
    let repo_dir = app.config().repo_dir.clone();
    let root = target_root(&lock(&mode.state), &repo_dir);
    let rejection = trimmed.clone();
    let outcome = update_term(
        &root,
        &context,
        &id,
        |concept| {
            if concept.status != "proposed"
                && concept.status != "unconfirmed"
                && concept.status != "confirmed"
            {
                return Some(format!(
                    "{id} is {}, so it cannot be rejected",
                    concept.status
                ));
            }
            concept.status = "invalidated".to_string();
            None
        },
        "reject",
        Some(rejection),
    );
    match outcome {
        Err(error) => notify_codebase_failure(Some(conn), &error),
        Ok(()) => push_state(app, mode),
    }
}

async fn start_setup(app: &Arc<App>, mode: &Arc<Mode>, conn: Option<&Conn>, step: &Value) {
    let id = step.as_str().unwrap_or("").trim().to_string();
    let Some(descriptor) = codebase_setup::descriptor(&id) else {
        report_codebase_failure(app, mode, conn, "A Codebase setup start needs a step id.");
        return;
    };
    let repo_dir = app.config().repo_dir.clone();
    {
        let state = lock(&mode.state);
        if state.target.is_some() {
            drop(state);
            report_codebase_failure(
                app,
                mode,
                conn,
                "Setup steps belong to the served checkout. Clear the saved target first.",
            );
            return;
        }
        if state.setup_run.is_some() {
            drop(state);
            report_codebase_failure(
                app,
                mode,
                conn,
                "A Codebase setup run is already active. Stop it before starting another.",
            );
            return;
        }
        if codebase_active(&state) || state.cloning.is_some() {
            drop(state);
            report_codebase_failure(app, mode, conn, "A Codebase run is already active.");
            return;
        }
    }
    if let Some(busy) = busy_reason(app) {
        report_codebase_failure(
            app,
            mode,
            conn,
            &format!("A Codebase setup run cannot start: {busy}"),
        );
        return;
    }
    if codebase_setup::status(&repo_dir, descriptor.id).is_some_and(|status| status.satisfied) {
        report_codebase_failure(
            app,
            mode,
            conn,
            &format!("The {} setup step is already satisfied.", descriptor.label),
        );
        return;
    }
    let run_id = new_run_id();
    let started_at = iso_now();
    {
        let mut state = lock(&mode.state);
        state.setup_errors.remove(descriptor.id);
        state.setup_run = Some(SetupRun {
            step: descriptor.id,
            run_id: run_id.clone(),
            started_at: started_at.clone(),
            activity: Vec::new(),
            peer: None,
        });
    }
    app.shared
        .journal
        .write("lifecycle", "codebase-setup-start", None);
    app.shared.broadcast(json!({
        "type": "codebaseSetupStarted",
        "runId": run_id,
        "step": descriptor.id,
        "startedAt": started_at,
    }));
    push_state(app, mode);

    let mut environment = match app.providers.select_environment().await {
        Ok(environment) => environment
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect::<HashMap<String, String>>(),
        Err(error) => {
            fail_setup(
                app,
                mode,
                descriptor.id,
                &format!("Could not start the {} setup: {error}", descriptor.label),
            );
            return;
        }
    };
    environment.insert(
        "REPO_DIR".to_string(),
        repo_dir.to_string_lossy().into_owned(),
    );
    let harness = crate::version::running_harness_dir();
    environment.insert(
        "DEVBOARD_HARNESS_DIR".to_string(),
        harness.to_string_lossy().into_owned(),
    );
    environment.insert(
        "DEVBOARD_BIN".to_string(),
        crate::relaunch::own_program()
            .to_string_lossy()
            .into_owned(),
    );

    let activity_run = run_id.clone();
    let activity_app = Arc::clone(app);
    let activity_mode = Arc::clone(mode);
    let on_activity: crate::detached_run::ActivityCallback =
        Arc::new(move |activity: crate::acp::AcpActivity| {
            let frame = {
                let mut state = lock(&activity_mode.state);
                let Some(run) = state
                    .setup_run
                    .as_mut()
                    .filter(|run| run.run_id == activity_run)
                else {
                    return;
                };
                activity_app
                    .shared
                    .journal
                    .write("activity", &activity.text, None);
                let append = activity.append && !run.activity.is_empty();
                if append {
                    if let Some(last) = run.activity.last_mut() {
                        last.push_str(&activity.text);
                    }
                } else {
                    run.activity.push(activity.text.clone());
                }
                let mut frame = json!({
                    "type": "codebaseSetupActivity",
                    "step": run.step,
                    "text": activity.text,
                });
                if append {
                    frame["append"] = Value::Bool(true);
                }
                frame
            };
            activity_app.shared.send_all(frame, None);
        });
    let stderr_app = Arc::clone(app);
    let on_stderr: crate::detached_run::StderrCallback = Arc::new(move |text: String| {
        stderr_app.shared.journal.write("acp-stderr", &text, None);
        eprint!("{text}");
    });
    let options = DetachedPeerOptions::new(
        repo_dir.clone(),
        app.config().state_dir.clone(),
        "codebase-setup",
        run_id.clone(),
        app.instance.clone(),
        format!("{} --no-skills", app.config().agent_command),
        repo_dir.to_string_lossy().into_owned(),
    )
    .env(environment)
    .activity(on_activity)
    .stderr(on_stderr);
    let peer = DetachedPeer::new(options);
    {
        let mut state = lock(&mode.state);
        match state.setup_run.as_mut().filter(|run| run.run_id == run_id) {
            Some(run) => run.peer = Some(Arc::clone(&peer)),
            None => {
                peer.close();
                return;
            }
        }
    }
    let prompt = format!(
        "Run the {} setup described in .devboard/prompts/{} and land it in the served checkout.",
        descriptor.label, descriptor.prompt_file
    );
    let outcome = peer.run(&prompt).await;
    settle_setup(app, mode, descriptor, &run_id, outcome);
}

fn settle_setup(
    app: &Arc<App>,
    mode: &Arc<Mode>,
    descriptor: &'static codebase_setup::SetupStepDescriptor,
    run_id: &str,
    outcome: Result<crate::detached_run::DetachedRunOutcome, String>,
) {
    {
        let mut state = lock(&mode.state);
        let Some(run) = state.setup_run.take().filter(|run| run.run_id == run_id) else {
            return;
        };
        if let Some(peer) = &run.peer {
            peer.close();
        }
        state.setup_fingerprint = None;
    }
    let repo_dir = app.config().repo_dir.clone();
    match outcome {
        Ok(crate::detached_run::DetachedRunOutcome::Completed) => {
            let statuses = codebase_setup::statuses(&repo_dir);
            let status = statuses
                .iter()
                .find(|status| status.id == descriptor.id)
                .cloned();
            let landed: Result<(), String> = codebase_setup::landed(&repo_dir);
            {
                let mut state = lock(&mode.state);
                state.setup = statuses;
            }
            match (status, landed) {
                (Some(status), Ok(())) if status.satisfied => {
                    app.shared.broadcast(json!({
                        "type": "codebaseSetupStopped",
                        "completed": true,
                        "step": descriptor.id,
                    }));
                    push_state(app, mode);
                }
                (Some(status), Err(error)) if status.satisfied => {
                    fail_setup(app, mode, descriptor.id, &error);
                }
                (status, _) => {
                    let reason = status
                        .and_then(|status| status.reasons.first().cloned())
                        .unwrap_or_else(|| {
                            format!("The {} setup step is not satisfied.", descriptor.label)
                        });
                    fail_setup(app, mode, descriptor.id, &reason);
                }
            }
        }
        Ok(crate::detached_run::DetachedRunOutcome::Stopped)
        | Ok(crate::detached_run::DetachedRunOutcome::Attached)
        | Ok(crate::detached_run::DetachedRunOutcome::Preserved)
        | Ok(crate::detached_run::DetachedRunOutcome::Cancelled) => {
            app.shared.broadcast(json!({
                "type": "codebaseSetupStopped",
                "completed": false,
                "step": descriptor.id,
            }));
            push_state(app, mode);
        }
        Err(message) => fail_setup(app, mode, descriptor.id, &message),
    }
}

fn fail_setup(app: &Arc<App>, mode: &Arc<Mode>, step: &str, message: &str) {
    {
        let mut state = lock(&mode.state);
        state.setup_run = None;
        state
            .setup_errors
            .insert(step.to_string(), message.to_string());
        state.setup.clear();
        state.setup_fingerprint = None;
    }
    app.shared.broadcast(json!({
        "type": "codebaseSetupError",
        "step": step,
        "message": message,
    }));
    app.shared.broadcast(json!({
        "type": "codebaseSetupStopped",
        "completed": false,
        "step": step,
    }));
    push_state(app, mode);
}

fn stop_setup(app: &Arc<App>, mode: &Arc<Mode>, conn: &Conn) {
    let run = {
        let mut state = lock(&mode.state);
        let Some(run) = state.setup_run.take() else {
            drop(state);
            notify_codebase_failure(Some(conn), "No Codebase setup run is active.");
            return;
        };
        if let Some(peer) = &run.peer {
            peer.close();
        }
        run
    };
    app.shared.broadcast(json!({
        "type": "codebaseSetupStopped",
        "completed": false,
        "step": run.step,
    }));
    push_state(app, mode);
}

/// Applies one command; `false` when it belongs to another mode.
pub async fn handle(app: &Arc<App>, conn: &Conn, command: &Command) -> bool {
    let mode = mode_for(app);
    match command {
        Command::GetCodebase => {
            replay_resource(app, conn);
            true
        }
        Command::StartCodebaseSetup { step } => {
            let app = Arc::clone(app);
            let mode = Arc::clone(&mode);
            let conn = conn.clone();
            let step = step.clone().unwrap_or(Value::Null);
            tokio::spawn(async move {
                start_setup(&app, &mode, Some(&conn), &step).await;
            });
            true
        }
        Command::StopCodebaseSetup => {
            stop_setup(app, &mode, conn);
            true
        }
        Command::CodebaseProject => {
            let app = Arc::clone(app);
            let mode = Arc::clone(&mode);
            let conn = conn.clone();
            tokio::spawn(async move {
                start_all(&app, &mode, Some(&conn), false).await;
            });
            true
        }
        Command::CodebaseAgent { agent, count } => {
            let app = Arc::clone(app);
            let mode = Arc::clone(&mode);
            let conn = conn.clone();
            let agent = agent.clone().unwrap_or(Value::Null);
            let count = count.clone().unwrap_or(Value::Null);
            tokio::spawn(async move {
                start_agent(&app, &mode, &conn, &agent, &count).await;
            });
            true
        }
        Command::SaveCodebaseRemote { url } => {
            let app = Arc::clone(app);
            let mode = Arc::clone(&mode);
            let conn = conn.clone();
            let url = url.clone();
            tokio::spawn(async move {
                save_codebase_remote(&app, &mode, &conn, &url).await;
            });
            true
        }
        Command::SwitchCodebaseRemote { url } => {
            switch_codebase_remote(app, &mode, conn, url);
            true
        }
        Command::RemoveCodebaseRemote { url } => {
            remove_codebase_remote(app, &mode, conn, url);
            true
        }
        Command::ClearCodebaseRemote => {
            clear_codebase_remote(app, &mode, conn);
            true
        }
        Command::StopCodebase => {
            stop_codebase(app, &mode, conn);
            true
        }
        Command::AnswerCodebase { id, value } => {
            answer_codebase(
                app,
                &mode,
                conn,
                id.as_ref().unwrap_or(&Value::Null),
                value.as_ref().unwrap_or(&Value::Null),
            )
            .await;
            true
        }
        Command::ConfirmGlossaryTerm { context, id } => {
            confirm_glossary(
                app,
                &mode,
                conn,
                context.as_ref().unwrap_or(&Value::Null),
                id.as_ref().unwrap_or(&Value::Null),
            );
            true
        }
        Command::RejectGlossaryTerm {
            context,
            id,
            reason,
        } => {
            reject_glossary(
                app,
                &mode,
                conn,
                context.as_ref().unwrap_or(&Value::Null),
                id.as_ref().unwrap_or(&Value::Null),
                reason.as_ref().unwrap_or(&Value::Null),
            );
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("discover-prompt-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a scratch root");
        root
    }

    fn write_prompt(root: &Path, text: &str) {
        let path = root.join(".devboard/prompts").join(sheet().prompt_file);
        std::fs::create_dir_all(path.parent().expect("a prompt directory"))
            .expect("the prompt directory");
        std::fs::write(path, text).expect("a prompt file");
    }

    fn sheet() -> &'static AgentDescriptor {
        DISCOVER_AGENTS
            .iter()
            .find(|descriptor| descriptor.prompt_file == "discover-sheet.md")
            .expect("the sheet descriptor")
    }

    #[test]
    fn a_target_prompt_wins_over_the_host_copy() {
        let target = scratch("target");
        let host = scratch("host");
        write_prompt(&target, "# The shipped copy\n");
        write_prompt(&host, "# The host's edit\n");
        let snapshot = prompt_snapshot(&target, &host, sheet());
        assert_eq!(snapshot["text"], json!("# The shipped copy\n"));
        assert_eq!(snapshot["error"], Value::Null);
    }

    #[test]
    fn a_target_without_a_prompt_reads_the_host_copy() {
        let target = scratch("absent");
        let host = scratch("fallback");
        write_prompt(&host, "# The host's edit\n");
        let snapshot = prompt_snapshot(&target, &host, sheet());
        assert_eq!(snapshot["text"], json!("# The host's edit\n"));
        assert_eq!(snapshot["error"], Value::Null);
    }

    #[test]
    fn a_host_target_without_a_prompt_reports_the_read_error() {
        let host = scratch("missing-host");
        let snapshot = prompt_snapshot(&host, &host, sheet());
        assert_eq!(snapshot["text"], Value::Null);
        let error = snapshot["error"].as_str().expect("a read error");
        assert!(
            error.starts_with("Could not read the Data Sheet prompt: ENOENT"),
            "{error}"
        );
        assert!(
            error.contains(
                &host
                    .join(".devboard/prompts/discover-sheet.md")
                    .display()
                    .to_string()
            ),
            "{error}"
        );
    }
}

#[cfg(test)]
mod warning_tests {
    use super::*;

    const GENERATED: &str = "discover-testing-strategy";
    const EDITED: &str = "discover-naming-conventions";

    fn scratch(label: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("discover-warning-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a scratch root");
        root
    }

    fn write_file(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a parent directory"))
            .expect("the parent directory");
        std::fs::write(path, text).expect("a skill body");
    }

    /// One publication rewrote `GENERATED` to its new baseline while `EDITED`
    /// keeps a live body that says the opposite thing about the same subject.
    fn published_pair(label: &str) -> (PathBuf, Value) {
        let root = scratch(label);
        let baseline = "- Never write tests first.\n";
        write_file(baseline_path(&root, GENERATED), baseline);
        write_file(live_skill_path(&root, GENERATED), baseline);
        write_file(
            baseline_path(&root, EDITED),
            "- Prefer tables for examples.\n",
        );
        write_file(
            live_skill_path(&root, EDITED),
            "- Always write tests first.\n",
        );
        let manifest = json!({
            "schemaVersion": 1,
            "skills": [
                {"name": GENERATED, "state": "generated"},
                {"name": EDITED, "state": "edited"},
            ],
            "paths": {
                "manifest": ".omp/codebase/manifest.json",
                "sheet": ".omp/codebase/sheet.json",
                "decisions": ".omp/codebase/decisions.json",
                "glossaries": [],
            },
        });
        write_file(
            codebase_root(&root).join("manifest.json"),
            &render_json(&manifest),
        );
        (root, manifest)
    }

    fn warning(left: &str, right: &str) -> String {
        format!("{left} and {right} disagree about write tests first")
    }

    #[test]
    fn publication_warns_about_an_edited_skill_against_a_regenerated_one() {
        let (root, manifest) = published_pair("publish");
        assert_eq!(
            live_skill_warnings(&root, &manifest),
            vec![warning(GENERATED, EDITED)]
        );
    }

    #[test]
    fn the_live_state_warns_about_an_edited_skill_against_a_regenerated_one() {
        let (root, _) = published_pair("state");
        let artifacts = read_artifacts(&root)
            .artifacts
            .expect("published artifacts");
        assert_eq!(
            artifacts
                .skills
                .iter()
                .map(|skill| (skill.name.as_str(), skill.state.as_str()))
                .collect::<Vec<_>>(),
            vec![(GENERATED, "generated"), (EDITED, "edited")]
        );
        assert_eq!(
            live_warnings(&root, &artifacts),
            vec![warning(GENERATED, EDITED)]
        );
    }

    /// One undecodable byte is a decode problem, never an absent file: the
    /// view keeps lossy text, a hash, and an edited state, so the header shows
    /// the bytes on disk instead of `Live file missing`.
    #[test]
    fn an_undecodable_live_skill_keeps_its_text_and_its_contrast() {
        let (root, manifest) = published_pair("undecodable");
        let live = live_skill_path(&root, EDITED);
        let mut bytes = std::fs::read(&live).expect("the live body");
        bytes.push(0xff);
        std::fs::write(&live, bytes).expect("the undecodable live body");
        let artifacts = read_artifacts(&root)
            .artifacts
            .expect("published artifacts");
        let edited = artifacts
            .skills
            .iter()
            .find(|skill| skill.name == EDITED)
            .expect("the edited skill");
        assert_ne!(edited.state, "missing");
        assert_eq!(
            edited.live.as_deref(),
            Some("- Always write tests first.\n\u{fffd}")
        );
        assert_eq!(
            live_warnings(&root, &artifacts),
            vec![warning(GENERATED, EDITED)]
        );
        assert_eq!(
            live_skill_warnings(&root, &manifest),
            vec![warning(GENERATED, EDITED)]
        );
    }

    #[test]
    fn a_live_skill_path_that_does_not_exist_still_reads_as_missing() {
        let (root, _) = published_pair("absent");
        std::fs::remove_file(live_skill_path(&root, EDITED)).expect("the live file is gone");
        let artifacts = read_artifacts(&root)
            .artifacts
            .expect("published artifacts");
        let edited = artifacts
            .skills
            .iter()
            .find(|skill| skill.name == EDITED)
            .expect("the edited skill");
        assert_eq!(edited.state, "missing");
        assert_eq!(edited.live, None);
    }
}

#[cfg(test)]
mod sequence_tests {
    use super::*;

    fn state(label: &str) -> ModeState {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("discover-sequence-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a scratch root");
        ModeState::new(&root, &root)
    }

    /// The state the agent transition pushes is `active: false` and
    /// `runningAll: true` — the last moment a Stop is accepted with no run to
    /// close. The sequence keeps the mode until that stop lands, and the loop
    /// that only read its agent's run used to step into the next agent there.
    #[test]
    fn a_stop_at_the_agent_transition_ends_the_sequence() {
        let mut state = state("stop");
        let generation = state.claim_all_sequence();
        assert!(state.run.is_none(), "the transition holds no agent run");
        assert!(
            state.all_sequence_current(generation),
            "the sequence steps on while it still owns the mode"
        );

        state.request += 1;
        state.all_active = false; // what StopCodebase does
        assert!(
            !state.all_sequence_current(generation),
            "the stop ends the sequence before its next agent"
        );
    }

    /// A stop leaves the generation behind, so a new Run all claimed while the
    /// cancelled loop sits between two agents owns the mode: that loop must not
    /// start an agent into the sequence it no longer owns.
    #[test]
    fn a_newer_claim_supersedes_the_stopped_sequence() {
        let mut state = state("claim");
        let stopped = state.claim_all_sequence();
        state.all_active = false;
        let claimed = state.claim_all_sequence();
        assert!(state.all_sequence_current(claimed));
        assert!(!state.all_sequence_current(stopped));
    }
}

#[cfg(test)]
mod skill_frontmatter_read_tests {
    use super::*;

    const NAME: &str = "discover-testing-strategy";

    fn scratch(label: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!(
                "discover-frontmatter-{label}-{}",
                std::process::id()
            ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a scratch root");
        root
    }

    fn write_skill(root: &Path, text: &str) {
        let path = live_skill_path(root, NAME);
        std::fs::create_dir_all(path.parent().expect("a skill directory"))
            .expect("the skill directory");
        std::fs::write(path, text).expect("a skill document");
    }

    fn folded() -> String {
        [
            "---",
            "name: discover-testing-strategy",
            "description: >",
            "  Names how a test-backed change should be proposed here.",
            "  It quotes the merged exemplars.",
            "metadata:",
            "  devboard-managed: \"true\"",
            "  devboard-family: \"discover\"",
            "---",
            "",
            "# Test the change",
            "",
        ]
        .join("\n")
    }

    /// The editor's byte-order mark and CRLF save the frontmatter reader
    /// already accepts, so publication and the Skills page must agree that the
    /// document is a managed Discover skill.
    #[test]
    fn a_byte_order_mark_and_crlf_keep_a_managed_discover_skill() {
        let root = scratch("bom-crlf");
        write_skill(
            &root,
            &format!("\u{feff}{}", folded().replace('\n', "\r\n")),
        );

        assert_eq!(
            collision_at(&root, NAME),
            None,
            "the managed document has no collision"
        );
        let manifest = json!({"skills": [{"name": NAME}]});
        assert_eq!(
            read_skill_view(&root, &manifest, NAME).description,
            "Names how a test-backed change should be proposed here. \
             It quotes the merged exemplars."
        );
    }

    #[test]
    fn a_folded_description_reads_as_its_joined_sentence() {
        let parsed = parse_skill(&folded(), NAME).expect("the document parses");
        assert_eq!(
            parsed.fields.get("description").map(String::as_str),
            Some(
                "Names how a test-backed change should be proposed here. \
                 It quotes the merged exemplars."
            )
        );
    }

    #[test]
    fn a_document_outside_the_fence_keeps_its_path_qualified_error() {
        let missing = parse_skill("# Test the change\n", "skills/x/SKILL.md")
            .map(|_| ())
            .expect_err("no frontmatter is refused");
        assert_eq!(
            missing,
            "skills/x/SKILL.md: must start with YAML frontmatter"
        );
        let unclosed = parse_skill("---\nname: x\n\n# Test the change\n", "skills/x/SKILL.md")
            .map(|_| ())
            .expect_err("an unclosed fence is refused");
        assert_eq!(unclosed, "skills/x/SKILL.md: must close its frontmatter");
    }

    /// A live document no reader can accept names the concrete cause, so the
    /// operator sees the real defect instead of an unmanaged-skill verdict.
    #[test]
    fn an_unparseable_live_skill_names_the_cause() {
        let root = scratch("cause");
        write_skill(&root, "# Test the change\n");
        assert_eq!(
            collision_at(&root, NAME),
            Some(format!(
                "{NAME}: must start with YAML frontmatter, so Codebase will not replace it"
            ))
        );
    }
}

#[cfg(test)]
mod host_path_guard_tests {
    use super::*;

    /// Forge links are ordinary Markdown: no URL scheme is a drive path, even
    /// though `https://` carries an `s:/` on its way to the host name.
    #[test]
    fn urls_are_not_absolute_host_paths() {
        for text in [
            "See https://github.com/acme/repo/pull/12 for the change.",
            "| [#12](https://github.com/acme/repo/pull/12) | feat: one behavior |",
            "Link form: [AB#7](http://dev.azure.com/acme/_workitems/edit/7)",
            "Read https://gitlab.example.test/group/repo/-/merge_requests/3.",
        ] {
            assert!(
                !contains_absolute_host_path(text),
                "{text} carries a URL, not a host path"
            );
        }
    }

    #[test]
    fn absolute_host_paths_are_still_refused() {
        for text in [
            "Copied from C:\\Users\\me\\repo",
            "Open C:/Users/me/repo",
            "The checkout is /home/me/repo",
            "See \\\\server\\share\\repo",
        ] {
            assert!(contains_absolute_host_path(text), "{text} is a host path");
        }
    }

    /// The analyzer's body quotes merged pull requests as Markdown links in
    /// authored prose, so the prose skill guard must accept it unchanged.
    #[test]
    fn a_prose_skill_carries_urls_but_no_host_paths() {
        let description = "Author or review a pull request in acme/repo.";
        let accepted = discover_skill_text(
            "pr-style-profile",
            description,
            "# Pull request style profile\n\n\
             | [#12](https://github.com/acme/repo/pull/12) | feat: one behavior |\n\n\
             ## Sample\n\nThe forge is https://github.com/acme/repo.\n",
        );
        validate_prose_skill_text(
            "pr-style-profile",
            &accepted,
            "skills/pr-style-profile/SKILL.md",
        )
        .expect("a forge URL is not an absolute host path");

        let refused = discover_skill_text(
            "pr-style-profile",
            description,
            "# Pull request style profile\n\nCopied from C:\\Users\\me\\repo.\n",
        );
        assert_eq!(
            validate_prose_skill_text(
                "pr-style-profile",
                &refused,
                "skills/pr-style-profile/SKILL.md",
            )
            .map(|_| ())
            .expect_err("a drive path is a host path"),
            "skills/pr-style-profile/SKILL.md: must not carry an absolute host path"
        );
    }
}
