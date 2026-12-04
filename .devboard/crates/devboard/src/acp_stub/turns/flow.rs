//! The Flow goal, implementation, change, and decision turns.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use super::super::support::{
    append_json_line, append_line, flow_git, is_harness_checkout, iso_now, js_string,
    read_json_lines, write_json_file,
};
use super::super::Stub;

impl Stub {
    /// The agent-side store a `session/load` reads: the session id and the goal
    /// directory it was interviewing. It is the stub's stand-in for the
    /// conversation the real agent persists.
    fn remember_session(&self, directory: &str) {
        let Some(path) = self.session_store_path() else {
            return;
        };
        let line = json!({
            "sessionId": super::super::SESSION_ID,
            "directory": directory,
        });
        append_json_line(&path, &line);
    }

    pub(crate) fn session_directory(&self, session_id: &str) -> Option<PathBuf> {
        let path = self.session_store_path()?;
        for entry in read_json_lines(&path) {
            if entry.get("sessionId").and_then(Value::as_str) == Some(session_id) {
                return entry
                    .get("directory")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
            }
        }
        None
    }

    pub(crate) fn resumed_goal_directory(&self) -> Option<PathBuf> {
        self.resumed_goal_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// A prompt that continues a loaded interview: the pending question was
    /// asked by the earlier process, so the answer itself writes the goal.
    pub(crate) fn run_flow_goal_resumed(
        &self,
        directory: &Path,
        answer: &str,
    ) -> std::result::Result<(), String> {
        self.log(&format!(
            "flow-goal-resumed {} answer={}",
            directory.display(),
            answer.lines().next().unwrap_or("")
        ));
        self.stream("Resuming the Flow goal interview");
        let _ = fs::create_dir_all(directory);
        let mut text = self
            .arguments
            .argument("flow-goal-text")
            .unwrap_or("# Flow goal\n\nMake the fixture behavior observable.")
            .to_string();
        if let Some(path) = self.arguments.argument("flow-goal-text-file") {
            if let Ok(read) = fs::read_to_string(path) {
                text = read;
            }
        }
        fs::write(directory.join("goal.md"), text).map_err(|error| error.to_string())?;
        self.log(&format!("flow-goal-written {}", directory.display()));
        self.sleep_ms(self.number_argument("flow-goal-settle"));
        self.stream("Wrote the Flow goal");
        Ok(())
    }

    pub(crate) fn run_flow_goal(&self, directory: &str) -> std::result::Result<(), String> {
        self.log(&format!("flow-goal {directory}"));
        self.remember_session(directory);
        self.stream("Interviewing the developer about the Flow goal");
        if let Some(path) = self.arguments.argument("flow-goal-hang") {
            if Path::new(path).exists() {
                self.log(&format!("flow-goal-hung {directory}"));
                loop {
                    thread::sleep(Duration::from_secs(3600));
                }
            }
        }
        if let Some(path) = self.arguments.argument("flow-goal-partial") {
            if Path::new(path).exists() {
                let goal_dir = PathBuf::from(directory);
                let _ = fs::create_dir_all(&goal_dir);
                let draft = self
                    .arguments
                    .argument("flow-goal-draft")
                    .unwrap_or("# Flow goal\n\nAn unfinished draft");
                let _ = fs::write(goal_dir.join("goal.md"), draft);
                self.log(&format!("flow-goal-partial {directory}"));
                loop {
                    thread::sleep(Duration::from_secs(3600));
                }
            }
        }
        self.sleep_ms(self.number_argument("delay-ms"));
        self.ask_questions(1)?;
        if self.arguments.contains("flow-goal-fail") {
            self.log("flow-goal-failed");
            self.exit_stub(1);
        }
        let goal_dir = PathBuf::from(directory);
        let _ = fs::create_dir_all(&goal_dir);
        let mut text = self
            .arguments
            .argument("flow-goal-text")
            .unwrap_or("# Flow goal\n\nMake the fixture behavior observable.")
            .to_string();
        if let Some(path) = self.arguments.argument("flow-goal-text-file") {
            if let Ok(read) = fs::read_to_string(path) {
                text = read;
            }
        }
        let text = if self.arguments.contains("flow-goal-empty") {
            String::new()
        } else {
            text
        };
        fs::write(goal_dir.join("goal.md"), text).map_err(|error| error.to_string())?;
        self.log(&format!("flow-goal-written {directory}"));
        self.sleep_ms(self.number_argument("flow-goal-settle"));
        self.stream("Wrote the Flow goal");
        Ok(())
    }

    pub(crate) fn run_flow_implementation(
        &self,
        directory: &str,
    ) -> std::result::Result<(), String> {
        // A fixture whose worktree could not be created must never commit the
        // harness checkout itself: `git add -A` there would rewrite the repo.
        if is_harness_checkout(&self.cwd) {
            self.log(&format!(
                "flow-implementation-refused-harness-root {}",
                self.cwd.display()
            ));
            return Ok(());
        }
        self.log(&format!(
            "flow-implement {directory} cwd={}",
            self.cwd.display()
        ));
        self.stream("Reading the plan");

        if self.arguments.contains("flow-question") {
            self.ask_questions(1)?;
        }
        self.sleep_ms(self.number_argument("flow-pre-commit-delay"));

        let raw_checkpoints = self.number_argument("flow-checkpoints").unwrap_or(1.0);
        let checkpoints = if raw_checkpoints.is_finite() {
            raw_checkpoints.max(1.0) as u64
        } else {
            0
        };
        let step_delay = self.number_argument("flow-step-delay");
        let verification = self
            .arguments
            .argument("flow-verification")
            .unwrap_or("passed");
        let goal_dir = PathBuf::from(directory);

        for index in 1..=checkpoints {
            let decisions =
                fs::read_to_string(goal_dir.join("decision-board.md")).unwrap_or_default();
            self.log(&format!(
                "flow-decisions-read {index} {}",
                decisions.chars().count()
            ));
            if index > 1 {
                if let Some(path) = self.arguments.argument("flow-wait-file") {
                    let deadline = Instant::now() + Duration::from_secs(30);
                    while !Path::new(path).exists() && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(25));
                    }
                    self.log(&format!(
                        "flow-wait-done {}",
                        if Path::new(path).exists() {
                            "yes"
                        } else {
                            "timeout"
                        }
                    ));
                }
                self.consume_steering(&goal_dir);
            }
            let _ = fs::create_dir_all(self.cwd.join("src"));
            let _ = fs::write(self.cwd.join("src/app.txt"), format!("version {index}\n"));
            write_json_file(
                &self.cwd.join("src/config.json"),
                &json!({ "version": index }),
            );
            if index > 1 {
                let _ = fs::write(
                    self.cwd.join(format!("src/extra-{index}.txt")),
                    format!("extra {index}\n"),
                );
            }

            // The server runs its own git commands on this worktree while the
            // peer commits, so an occasional index.lock makes the pair fail.
            let mut added_stderr = String::new();
            let mut commit_stderr = String::new();
            let mut committed = false;
            for attempt in 1..=5 {
                let added = flow_git(&self.cwd, &["add", "-A"]);
                added_stderr = added.stderr.trim().to_string();
                if added.code == 0 {
                    let committed_result = flow_git(
                        &self.cwd,
                        &[
                            "commit",
                            "-m",
                            &format!("checkpoint {index}: fixture change"),
                        ],
                    );
                    commit_stderr = committed_result.stderr.trim().to_string();
                    if committed_result.code == 0 {
                        committed = true;
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(50 * attempt));
            }
            if !committed {
                let add_json = serde_json::to_string(&added_stderr).unwrap_or_default();
                self.log(&format!(
                    "flow-commit-failed {commit_stderr} add={add_json}"
                ));
                return Ok(());
            }
            let revision = flow_git(&self.cwd, &["rev-parse", "--short=7", "HEAD"]);
            let commit = revision.stdout.trim().to_string();
            let verified_at = iso_now();
            if let Some(path) = self.arguments.argument("flow-record-wait-file") {
                let deadline = Instant::now() + Duration::from_secs(30);
                while !Path::new(path).exists() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(25));
                }
                self.log(&format!(
                    "flow-record-wait-done {}",
                    if Path::new(path).exists() {
                        "yes"
                    } else {
                        "timeout"
                    }
                ));
            }
            if !self.arguments.contains("flow-no-verification") {
                write_json_file(
                    &goal_dir.join("verification.json"),
                    &json!({
                        "command": "bun test",
                        "status": verification,
                        "timestamp": verified_at,
                        "output": if verification == "failed" {
                            "1 failing test: fixture verification failed\n"
                        } else {
                            "0 failing tests: fixture verification passed\n"
                        },
                    }),
                );
            }
            let _ = fs::create_dir_all(&goal_dir);
            if !self.arguments.contains("flow-silent-checkpoints") {
                let (command, output) = if self.arguments.contains("flow-no-verification") {
                    (String::new(), String::new())
                } else {
                    (
                        "bun test".to_string(),
                        if verification == "failed" {
                            "1 failing test: fixture verification failed\n".to_string()
                        } else {
                            "0 failing tests: fixture verification passed\n".to_string()
                        },
                    )
                };
                let line = json!({
                    "id": format!("cp-{index}"),
                    "timestamp": verified_at,
                    "summary": format!("checkpoint {index} — fixture change"),
                    "files": if index > 1 { 3 } else { 2 },
                    "commit": commit,
                    "verification": verification,
                    "command": command,
                    "output": output,
                });
                append_json_line(&goal_dir.join("checkpoints.jsonl"), &line);
            }
            self.log(&format!("flow-checkpoint {index} {commit}"));
            self.stream(&format!("Committed checkpoint {index}"));
            if index < checkpoints {
                self.sleep_ms(step_delay);
            }
        }

        if self.arguments.contains("flow-missing-gh-stack") {
            let message =
                "DEVBOARD-BLOCKED: the gh stack extension is not installed, so no stacked draft pull request can be created";
            self.log("flow-missing-gh-stack");
            self.stream(message);
            let _ = fs::create_dir_all(&goal_dir);
            append_json_line(
                &goal_dir.join("blockers.jsonl"),
                &json!({
                    "id": "blocker-gh-stack",
                    "timestamp": iso_now(),
                    "text": message.trim_start_matches("DEVBOARD-BLOCKED: "),
                }),
            );
        } else if let Some(count) = self.number_argument("flow-prs") {
            let count = if count.is_finite() {
                count.max(0.0) as u64
            } else {
                0
            };
            if count > 0 {
                let _ = fs::create_dir_all(&goal_dir);
                for index in 1..=count {
                    let number = 6 + index;
                    let branch = format!("flow-stack-{index}");
                    let _ = flow_git(&self.cwd, &["branch", &branch]);
                    append_json_line(
                        &goal_dir.join("pull-requests.jsonl"),
                        &json!({
                            "number": number,
                            "url": format!("https://forge.test/acme/fixture/pull/{number}"),
                            "title": format!("Stacked pull request {index}"),
                            "forge": "github",
                            "state": "draft",
                            "head": branch,
                            "base": "main",
                        }),
                    );
                    self.log(&format!("flow-pr {number} {branch}"));
                }
                self.stream(&format!("Recorded {count} stacked draft pull requests"));
            }
        }

        if self.arguments.contains("flow-blocked") {
            let message = "DEVBOARD-BLOCKED: the fixture cannot continue past this checkpoint";
            self.log("flow-blocked");
            self.stream(message);
            let _ = fs::create_dir_all(&goal_dir);
            append_json_line(
                &goal_dir.join("blockers.jsonl"),
                &json!({
                    "id": "blocker-fixture",
                    "timestamp": iso_now(),
                    "text": message.trim_start_matches("DEVBOARD-BLOCKED: "),
                }),
            );
        }

        for (index, text) in self
            .arguments
            .argument_all("flow-blocker-line")
            .iter()
            .enumerate()
        {
            if index > 0 {
                if let Some(path) = self.arguments.argument("flow-blocker-wait-file") {
                    let deadline = Instant::now() + Duration::from_secs(30);
                    while !Path::new(path).exists() && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(25));
                    }
                    self.log(&format!(
                        "flow-blocker-wait-done {}",
                        if Path::new(path).exists() {
                            "yes"
                        } else {
                            "timeout"
                        }
                    ));
                }
            }
            self.log(&format!("flow-blocker {} {text}", index + 1));
            self.stream(&format!("DEVBOARD-BLOCKED: {text}"));
        }
        Ok(())
    }

    pub(crate) fn run_flow_change(&self, directory: &str) -> std::result::Result<(), String> {
        self.log(&format!(
            "flow-change {directory} cwd={}",
            self.cwd.display()
        ));
        self.stream("Classifying the changed files");
        let goal_dir = PathBuf::from(directory);
        let source =
            fs::read_to_string(goal_dir.join("request.json")).map_err(|error| error.to_string())?;
        let request: Value = serde_json::from_str(&source).map_err(|error| error.to_string())?;
        let files: Vec<String> = request
            .get("files")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|file| file.get("path").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        if self.arguments.contains("flow-analyst-fail-once") {
            // The first classification of one session answers with an invalid
            // list; every later turn classifies normally. The marker belongs to
            // the session directory, so a test can prove the retry without
            // failing every attempt the way `flow-analyst-fail` does.
            let marker = goal_dir.join("analyst-failed-once");
            if !marker.exists() {
                let _ = fs::write(&marker, "");
                let _ = fs::write(goal_dir.join("decisions.json"), "this is not decision json");
                self.log("flow-decisions-failed-once");
                return Ok(());
            }
        }
        if self.arguments.contains("flow-analyst-fail") {
            let _ = fs::write(goal_dir.join("decisions.json"), "this is not decision json");
            self.log("flow-decisions-failed");
            return Ok(());
        }
        if self.arguments.contains("flow-analyst-empty") {
            write_json_file(
                &goal_dir.join("decisions.json"),
                &json!({ "decisions": [] }),
            );
            self.log("flow-decisions 0");
            return Ok(());
        }
        if self.arguments.contains("flow-analyst-concepts") {
            // One concept covers every changed file, beside one malformed
            // verbose entry. The server must keep the concept whole and drop
            // only the invalid entry, never split the concept by file.
            let mut decisions: Vec<Value> = Vec::new();
            if !files.is_empty() {
                decisions.push(json!({
                    "category": "contract",
                    "concept": "Request exclusion contract",
                    "summary": "Introduce a feature flag to control request exclusion from audit logs.",
                    "files": files.clone(),
                }));
                decisions.push(json!({
                    "category": "structure",
                    "concept": "Documentation",
                    "summary": "Document the flag because operators need the rollout order",
                    "files": [files[0].clone()],
                }));
            }
            write_json_file(
                &goal_dir.join("decisions.json"),
                &json!({ "decisions": decisions }),
            );
            self.log(&format!("flow-decisions {}", decisions.len()));
            return Ok(());
        }
        let selected: Vec<&String> = if self.arguments.contains("flow-analyst-partial") {
            files.iter().take(1).collect()
        } else {
            files.iter().collect()
        };
        let mut decisions: Vec<Value> = Vec::new();
        if let Some(first) = selected.first() {
            decisions.push(json!({
                "category": "contract",
                "concept": "Application contract",
                "summary": "The application's observable contract changed.",
                "files": [first],
            }));
        }
        if selected.len() > 1 {
            let rest: Vec<&String> = selected[1..].to_vec();
            decisions.push(json!({
                "category": "data",
                "concept": "Stored configuration",
                "summary": "The stored configuration changed.",
                "files": rest,
            }));
        }
        if self.arguments.contains("flow-analyst-foreign") {
            decisions.push(json!({
                "category": "entity",
                "concept": "A file outside the diff",
                "summary": "This decision invents a file.",
                "files": ["src/not-in-the-diff.txt"],
            }));
        }
        write_json_file(
            &goal_dir.join("decisions.json"),
            &json!({ "decisions": decisions }),
        );
        self.log(&format!("flow-decisions {}", decisions.len()));
        Ok(())
    }

    pub(crate) fn run_flow_decision(&self, rest: &str) -> std::result::Result<(), String> {
        let mut parts = rest.split_whitespace();
        let first = parts.next().unwrap_or("");
        let second = parts.next().unwrap_or("");
        self.log(&format!(
            "flow-decision {first} {second} cwd={}",
            self.cwd.display()
        ));
        self.stream("Reviewing the decision and its diff");
        self.probe_permission();
        self.ask_questions(1)?;
        self.stream("The decision conversation is read-only");
        Ok(())
    }

    /// Reads new steering notes and acknowledges each one before a checkpoint.
    fn consume_steering(&self, directory: &Path) {
        let notes = read_json_lines(&directory.join("steering.jsonl"));
        let acked: BTreeSet<String> = read_json_lines(&directory.join("steering-ack.jsonl"))
            .iter()
            .map(|entry| {
                entry
                    .get("id")
                    .filter(|value| !value.is_null())
                    .map(js_string)
                    .unwrap_or_default()
            })
            .collect();
        let fresh: Vec<&Value> = notes
            .iter()
            .filter(|note| {
                let id = note
                    .get("id")
                    .filter(|value| !value.is_null())
                    .map(js_string)
                    .unwrap_or_default();
                !acked.contains(&id)
            })
            .collect();
        for note in &fresh {
            let _ = fs::create_dir_all(directory);
            let mut ack = Map::new();
            if let Some(id) = note.get("id").filter(|value| !value.is_null()) {
                ack.insert("id".to_string(), id.clone());
            }
            append_line(
                &directory.join("steering-ack.jsonl"),
                &Value::Object(ack).to_string(),
            );
            let id = note
                .get("id")
                .filter(|value| !value.is_null())
                .map(js_string)
                .unwrap_or_default();
            self.log(&format!("flow-ack {id}"));
            let text = note
                .get("text")
                .filter(|value| !value.is_null())
                .map(js_string)
                .unwrap_or_default();
            append_line(&self.cwd.join("steering-applied.txt"), &text);
        }
        self.log(&format!("flow-steering-read {}", fresh.len()));
    }
}
