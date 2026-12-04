//! A deterministic ACP peer for the interface's tests and verification.
//!
//! It answers the protocol handshake, streams a little activity, optionally
//! interviews the developer, writes `status: accepted` into the frontmatter of
//! the record named in the prompt, and ends the turn. With `--discover` it
//! instead stages the sheet, glossary, PR style profile, PR comment knowledge,
//! and five Discover skills named by the agent's `/discover-*` command.
//!
//! The port keeps the TypeScript fixture's observable behavior: the same
//! flags, the same frames, and the same staged bytes. It is a std-only peer
//! speaking newline-delimited JSON-RPC on stdin and stdout.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

#[path = "acp_stub/discover_document.rs"]
mod discover_document;
#[path = "acp_stub/support.rs"]
mod support;
#[path = "acp_stub/transport.rs"]
mod transport;
#[path = "acp_stub/turns/mod.rs"]
mod turns;

use support::{mark_accepted, path_basename, pending_count, sha256_hex, write_text};
use turns::implementation::implementation_epic;

/// Runs the stub with the peer's command-line arguments (without the program
/// name). The caller wires `acp-stub` to this function.
pub fn run_stub(args: &[String]) -> Result<()> {
    let stub = Arc::new(Stub::new(args));
    stub.serve();
    stub.log_exit();
    Ok(())
}

const SESSION_ID: &str = "stub-session";
const SETTLE_DELAY_MS: u64 = 400;
const CREATED_GOAL: &str = "# Created goal\n\nThe agent wrote this.";
const REVISED_GOAL: &str = "# Revised goal\n\nThe agent rewrote this.";
const DISCOVER_SECRET: &str = "ghp_0123456789abcdefghijklmnopqrstuvwxyz";
const ASK_INSTRUCTION: &str = "\nQuestion: ";
const ASK_ANSWER_ONE: &str =
    "The issues indicator shows the lifecycle the detached worker published for this repository. \
     It turns amber while a run is working and shows failed when the last run failed. \
     It sits in the status bar and opens the Issues mode.";
const ASK_ANSWER_TWO: &str =
    "The status bar renders that label in StatusBar.svelte from the issues snapshot the server \
     sends. The count is the open issues the tracker returned for the host repository. \
     No other status item opens a mode.";

/// The peer's raw arguments, read with the TypeScript fixture's helpers.
struct Arguments {
    values: Vec<String>,
}

impl Arguments {
    fn new(values: &[String]) -> Self {
        Self {
            values: values.to_vec(),
        }
    }

    /// The value of the first `--name=value`, exactly as the fixture reads it.
    fn argument(&self, name: &str) -> Option<&str> {
        let prefix = format!("--{name}=");
        self.values
            .iter()
            .find_map(|value| value.strip_prefix(prefix.as_str()))
    }

    /// Every value of `--name=value`, in argument order.
    fn argument_all(&self, name: &str) -> Vec<&str> {
        let prefix = format!("--{name}=");
        self.values
            .iter()
            .filter_map(|value| value.strip_prefix(prefix.as_str()))
            .collect()
    }

    /// True when the exact flag `--name` is present.
    fn contains(&self, name: &str) -> bool {
        let flag = format!("--{name}");
        self.values.iter().any(|value| value == &flag)
    }

    /// Parses repeated `--name=<id>:<value>` arguments into an id-keyed map.
    fn id_options(&self, name: &str) -> HashMap<String, String> {
        let mut options = HashMap::new();
        for entry in self.argument_all(name) {
            if let Some(split) = entry.find(':') {
                options.insert(entry[..split].to_string(), entry[split + 1..].to_string());
            }
        }
        options
    }
}

/// One prompt the worker must answer in arrival order.
struct PromptJob {
    id: Value,
    params: Value,
}

struct Stub {
    cwd: PathBuf,
    arguments: Arguments,
    log_path: Option<PathBuf>,
    transport: transport::Transport,
    announced: AtomicBool,
    logged_exit: AtomicBool,
    ask_turns: AtomicU64,
    busy_remaining: AtomicU64,
    /// The goal directory of the session this process loaded, so a resumed
    /// answer writes the goal the original interview was writing.
    resumed_goal_dir: std::sync::Mutex<Option<PathBuf>>,
    /// How many `session/load` requests this process still refuses.
    resume_refusals: AtomicU64,
    /// Refuse the first load once across every process that shares the log.
    resume_refuse_once: bool,
}

impl Stub {
    fn new(args: &[String]) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let arguments = Arguments::new(args);
        let log_path = arguments.argument("log").map(PathBuf::from);
        let busy_remaining = arguments
            .argument("busy-continuations")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let resume_refusals = arguments
            .argument("refuse-resume")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let resume_refuse_once = arguments.argument("refuse-resume") == Some("once");
        let stub = Self {
            cwd,
            arguments,
            log_path,
            transport: transport::Transport::new(),
            announced: AtomicBool::new(false),
            logged_exit: AtomicBool::new(false),
            ask_turns: AtomicU64::new(0),
            busy_remaining: AtomicU64::new(busy_remaining),
            resumed_goal_dir: std::sync::Mutex::new(None),
            resume_refusals: AtomicU64::new(resume_refusals),
            resume_refuse_once,
        };
        if stub.arguments.contains("ask") {
            stub.log(&format!("ask-start {}", std::process::id()));
        }
        if stub.arguments.contains("goal-draft") {
            stub.log(&format!("goal-draft-start {}", std::process::id()));
        }
        if let Some(path) = stub.arguments.argument("provider-env") {
            stub.write_provider_environment(Path::new(path));
        }
        stub
    }

    /// Records the provider environment a peer received, without the keys.
    fn write_provider_environment(&self, path: &Path) {
        let fingerprint = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| sha256_hex(&value)[..16].to_string())
        };
        let agent_dir = std::env::var("PI_CODING_AGENT_DIR").ok();
        let line = json!({
            "pid": std::process::id(),
            "argv": self.arguments.values.clone(),
            "cwd": self.cwd.to_string_lossy(),
            "agentDir": agent_dir,
            "opencode": fingerprint("OPENCODE_API_KEY"),
            "openrouter": fingerprint("OPENROUTER_API_KEY"),
        });
        let Ok(text) = serde_json::to_string(&line) else {
            return;
        };
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{text}");
        }
    }
}

impl Stub {
    fn prompt_turn(&self, params: &Value) -> std::result::Result<(), String> {
        if !self.announced.swap(true, Ordering::SeqCst) {
            self.log(&format!("spawn {}", std::process::id()));
            self.log(&format!("argv {}", self.arguments.values.join(" ")));
        }
        let text = prompt_text(params);
        let file = text.as_deref().and_then(record_file);
        let first_line = text
            .as_deref()
            .and_then(|text| text.split('\n').next())
            .unwrap_or("");

        // A prompt-chat turn: the base prompt travels between the two markers,
        // and the reply proposes a complete replacement without writing files.
        if text.as_deref().is_some_and(|text| {
            text.contains("## Operator request") && text.contains("<<<PROMPT\n")
        }) {
            return self.run_prompt_chat(text.as_deref().unwrap_or(""));
        }

        if self.arguments.contains("ask")
            && text
                .as_deref()
                .is_some_and(|text| text.contains(ASK_INSTRUCTION))
        {
            return self.run_ask(text.as_deref().unwrap_or(""));
        }

        if self.arguments.contains("goal-draft") && first_line.starts_with("/goal-draft ") {
            return self.run_goal_draft(first_line["/goal-draft ".len()..].trim());
        }

        if self.arguments.contains("flow-goal") && first_line.starts_with("/flow-goal ") {
            self.log(&format!("prompt {first_line}"));
            return self.run_flow_goal(first_line["/flow-goal ".len()..].trim());
        }
        if self.arguments.contains("flow-goal") {
            if let Some(directory) = self.resumed_goal_directory() {
                return self.run_flow_goal_resumed(&directory, text.as_deref().unwrap_or(""));
            }
        }
        if self.arguments.contains("flow-implement") && first_line.starts_with("/flow-implement ") {
            self.log(&format!("prompt {first_line}"));
            return self.run_flow_implementation(first_line["/flow-implement ".len()..].trim());
        }
        if self.arguments.contains("flow-change") && first_line.starts_with("/flow-change ") {
            self.log(&format!("prompt {first_line}"));
            return self.run_flow_change(first_line["/flow-change ".len()..].trim());
        }
        if self.arguments.contains("flow-decision") && first_line.starts_with("/flow-decision ") {
            self.log(&format!("prompt {first_line}"));
            return self.run_flow_decision(first_line["/flow-decision ".len()..].trim());
        }

        let revising = self.arguments.contains("revise-goal")
            && text
                .as_deref()
                .is_some_and(|text| text.contains("Revise the goal"));
        if self.arguments.contains("flow-decision")
            && text.is_some()
            && !first_line.starts_with('/')
            && !revising
        {
            // A turn is held for the fixture's delay, so a test can prove the
            // next prompt starts only after this one ended.
            self.log(&format!("flow-conversation {first_line}"));
            self.log(&format!("conversation-turn-start {first_line}"));
            self.sleep_ms(self.number_argument("conversation-turn-delay-ms"));
            self.log(&format!("conversation-turn-end {first_line}"));
            self.stream(&format!("Developer: {first_line}"));
            return Ok(());
        }

        if self.arguments.contains("setup")
            && text
                .as_deref()
                .is_some_and(|text| text.contains("codebase-setup-"))
        {
            self.log(&format!("prompt {first_line}"));
            return self.run_setup_step(text.as_deref().unwrap_or(""));
        }

        if self.arguments.contains("discover") {
            let commands = [
                "/discover-sheet",
                "/discover-testing-strategy",
                "/discover-naming-conventions",
                "/discover-coding-conventions",
                "/discover-architecture-boundaries",
                "/discover-glossary",
                "/discover-pr-style",
                "/discover-pr-knowledge",
            ];
            if let Some(command) = commands
                .iter()
                .find(|command| first_line.starts_with(&format!("{command} ")))
            {
                self.log(&format!("prompt {first_line}"));
                let agent = if *command == "/discover-sheet" {
                    "sheet".to_string()
                } else {
                    command.trim_start_matches('/').to_string()
                };
                let mut arguments = first_line[command.len()..].split_whitespace();
                let staging = arguments.next().unwrap_or("");
                let count = arguments.next().map(str::to_string);
                if self.arguments.contains("discover-requires-wrappers") {
                    self.require_discover_wrappers(&command[1..])?;
                }
                return self.run_discover_agent(&agent, staging, count.as_deref());
            }
        }

        let creating = self.arguments.contains("create-goal") && first_line == "/goal-outcome";
        self.log(&format!("prompt {first_line}"));
        if revising {
            self.log(&format!("request {}", text.as_deref().unwrap_or("")));
        }

        if self.arguments.contains("prepare-skills")
            && first_line.split_whitespace().next() == Some("/prepare-skills")
        {
            return self.run_prepare_skills();
        }

        let lane_epic = if first_line.starts_with("/implement-next-epic") && !creating && !revising
        {
            implementation_epic(first_line, self.arguments.argument("fixture-tracker"))
        } else {
            None
        };
        if let Some(epic) = lane_epic {
            return self.run_implementation_lane(&epic);
        }

        if first_line == "/epic-next" && !creating && !revising {
            return self.run_generation_lane();
        }

        // A remaining conversation turn probes the mutating action first, so a
        // read-only client's cancelled answer is observable.
        self.probe_permission();

        if creating {
            self.stream("Creating the goal");
        } else if revising {
            self.stream("Revising the goal");
        } else if file.is_none() {
            self.stream(&format!("Working on {first_line}"));
        }

        self.sleep_ms_with_progress(self.number_argument("delay-ms"));

        if let Some(file) = &file {
            if !revising {
                let name = path_basename(file);
                self.stream(&format!("Inspecting {name}"));
            }
        }

        let question_count = if creating || revising {
            1
        } else if let Some(forced) = self.number_argument("questions") {
            forced.max(0.0) as u64
        } else if let Some(file) = &file {
            let parent = Path::new(file).parent().unwrap_or_else(|| Path::new("."));
            let directory = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            if pending_count(directory) == 1 {
                1
            } else {
                0
            }
        } else {
            0
        };
        self.ask_questions(question_count)?;

        if creating {
            if let Some(goal_file) = self.arguments.argument("goal") {
                if !self.arguments.contains("no-create-goal-write") {
                    write_text(Path::new(goal_file), CREATED_GOAL)?;
                    self.log(&format!("created {goal_file}"));
                    self.stream("Created the goal");
                }
            }
            return Ok(());
        }

        if revising {
            if let Some(goal_file) = self.arguments.argument("goal") {
                let text = if self.arguments.contains("revise-goal-blank") {
                    "  \n\t\n"
                } else {
                    REVISED_GOAL
                };
                write_text(Path::new(goal_file), text)?;
                self.log(&format!("revised {goal_file}"));
                self.stream("Revised the goal");
            }
            return Ok(());
        }

        if let Some(file) = file {
            thread::sleep(Duration::from_millis(SETTLE_DELAY_MS));
            if self.arguments.contains("remove-record") {
                fs::remove_file(&file).map_err(|error| error.to_string())?;
                self.log(&format!("removed {file}"));
            } else if !self.arguments.contains("no-resolve") {
                mark_accepted(&file)?;
                self.log(&format!("resolved {file}"));
                self.stream(&format!("Updated {}", path_basename(&file)));
            }
        }
        Ok(())
    }
}

/// Extracts the first prompt text block.
fn prompt_text(params: &Value) -> Option<String> {
    let blocks = params.get("prompt")?.as_array()?;
    blocks.iter().find_map(|block| {
        block
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

/// The first whitespace-delimited token ending in `.md`, as the fixture's
/// record regex finds it.
fn record_file(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|token| token.ends_with(".md"))
        .map(str::to_string)
}

#[cfg(test)]
mod guard_tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::support::is_harness_checkout;

    #[test]
    fn the_harness_checkout_is_recognised_and_the_fixture_is_not() {
        let harness = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("the harness root");
        assert!(is_harness_checkout(&harness));
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("stub-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&fixture);
        std::fs::create_dir_all(&fixture).expect("a fixture");
        let status = Command::new("git")
            .arg("-C")
            .arg(&fixture)
            .args(["init", "--quiet"])
            .status()
            .expect("git runs");
        assert!(status.success());
        assert!(!is_harness_checkout(&fixture));
        let _ = std::fs::remove_dir_all(&fixture);
    }
}
