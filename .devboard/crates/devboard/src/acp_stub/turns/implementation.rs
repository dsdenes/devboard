//! The implementation-lane turns and the fixture tracker they drive.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use super::super::support::{git, is_harness_checkout, with_lock};
use super::super::Stub;

impl Stub {
    /// One implementation lane: activity, optional interview, blocker, close.
    pub(crate) fn run_implementation_lane(&self, id: &str) -> std::result::Result<(), String> {
        let activity = self
            .arguments
            .id_options("lane-activity")
            .get(id)
            .cloned()
            .unwrap_or_else(|| format!("Working on epic {id}"));
        self.stream(&activity);

        let override_delay = self.arguments.id_options("lane-delay").get(id).cloned();
        let delay = match override_delay {
            Some(value) => value.parse::<f64>().unwrap_or(f64::NAN),
            None => {
                let lane_delay = self.number_argument("lane-delay-ms").unwrap_or(0.0);
                if lane_delay > 0.0 {
                    lane_delay
                } else {
                    self.number_argument("delay-ms").unwrap_or(0.0)
                }
            }
        };
        self.sleep_ms(Some(delay));

        let question_epics: BTreeSet<String> = self
            .arguments
            .argument_all("question-epic")
            .into_iter()
            .map(str::to_string)
            .collect();
        let question_count = if question_epics.contains(id) {
            1
        } else {
            self.number_argument("questions")
                .map(|value| value.max(0.0) as u64)
                .unwrap_or(0)
        };
        if question_count > 0 {
            self.ask_questions(question_count)?;
        }

        let blocker_epics: BTreeSet<String> = self
            .arguments
            .argument_all("blocker-epic")
            .into_iter()
            .map(str::to_string)
            .collect();
        if blocker_epics.contains(id) {
            self.log(&format!("blocked {id}"));
            self.stream(&format!("DEVBOARD-BLOCKED: fixture blocker for epic {id}"));
            return Ok(());
        }

        if self.arguments.contains("no-close") {
            return Ok(());
        }
        self.sleep_ms(self.number_argument("lane-settle-ms"));
        self.merge_fixture_lane(id);
        self.close_fixture_epic(id);
        Ok(())
    }

    /// The `/epic-next` turn: file the configured epics into the fixture list.
    pub(crate) fn run_generation_lane(&self) -> std::result::Result<(), String> {
        let pass = self.next_generation_pass();
        let fail_after = self
            .number_argument("fail-generation-after")
            .filter(|value| value.is_finite())
            .map(|value| value.max(0.0) as u64);
        if fail_after.is_some_and(|limit| pass > limit) {
            self.log(&format!("generation-failed {pass}"));
            return Err("fixture generation failure".to_string());
        }
        self.stream("Choosing the next epics");
        self.sleep_ms(self.number_argument("delay-ms"));
        let entries = if pass == 1 {
            self.arguments.argument_all("generate-epic")
        } else {
            let next = self.arguments.argument_all("generate-epic-next");
            if next.is_empty() {
                self.arguments.argument_all("generate-epic")
            } else {
                next
            }
        };
        for entry in entries {
            if self.file_fixture_epic(entry) {
                let number = entry.split(':').next().unwrap_or("");
                self.stream(&format!("Filed epic {number}"));
            }
        }
        self.stream_generation_estimate(pass);
        self.sleep_ms(self.number_argument("lane-settle-ms"));
        Ok(())
    }

    /// The number of this generation pass, shared by every stub process that
    /// drives the same fixture tracker or log.
    fn next_generation_pass(&self) -> u64 {
        let Some(base) = self
            .arguments
            .argument("fixture-tracker")
            .or_else(|| self.arguments.argument("log"))
        else {
            return 1;
        };
        let path = PathBuf::from(format!("{base}.generation-passes"));
        let lock = PathBuf::from(format!("{}.lock", path.display()));
        let mut pass = 1;
        with_lock(&lock, || {
            let count = fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(0);
            pass = count.saturating_add(1);
            let _ = fs::write(&path, format!("{pass}\n"));
        });
        pass
    }

    /// Streams the estimate the first or a later pass reports, when the
    /// fixture configured one.
    fn stream_generation_estimate(&self, pass: u64) {
        let (summary, percent) = if pass == 1 {
            (
                self.estimate_summary("goal-estimate"),
                self.arguments.argument("goal-percent"),
            )
        } else {
            (
                self.estimate_summary("goal-estimate-next"),
                self.arguments.argument("goal-percent-next"),
            )
        };
        let (Some(summary), Some(percent)) = (summary, percent) else {
            return;
        };
        let percent = percent
            .parse::<u64>()
            .map(|number| json!(number))
            .unwrap_or_else(|_| json!(percent));
        self.stream(&format!(
            "DEVBOARD-GOAL-ESTIMATE: {}",
            json!({"percent": percent, "summary": summary})
        ));
    }

    /// The configured summary, inline or read from `--<name>-file`. A file
    /// keeps the sentence's spaces intact, because the agent command splits on
    /// whitespace.
    fn estimate_summary(&self, name: &str) -> Option<String> {
        if let Some(path) = self.arguments.argument(&format!("{name}-file")) {
            return fs::read_to_string(path)
                .ok()
                .map(|text| text.trim().to_string());
        }
        self.arguments.argument(name).map(str::to_string)
    }

    fn read_fixture_tracker(&self, path: &Path) -> Vec<Value> {
        let Ok(source) = fs::read_to_string(path) else {
            return Vec::new();
        };
        let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&source) else {
            return Vec::new();
        };
        entries
            .into_iter()
            .filter(|entry| entry.get("number").is_some_and(Value::is_number))
            .collect()
    }

    fn write_fixture_tracker(&self, path: &Path, list: &[Value]) {
        let temporary = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
        let Ok(text) = serde_json::to_string_pretty(&Value::Array(list.to_vec())) else {
            return;
        };
        let _ = fs::write(&temporary, format!("{text}\n"));
        let _ = fs::rename(&temporary, path);
    }

    fn close_fixture_epic(&self, id: &str) {
        let Some(tracker) = self.arguments.argument("fixture-tracker") else {
            return;
        };
        let tracker = PathBuf::from(tracker);
        let lock = PathBuf::from(format!("{}.lock", tracker.display()));
        with_lock(&lock, || {
            let list: Vec<Value> = self
                .read_fixture_tracker(&tracker)
                .into_iter()
                .filter(|epic| epic_number(epic).as_deref() != Some(id))
                .collect();
            self.write_fixture_tracker(&tracker, &list);
        });
        self.log(&format!("closed {id}"));
    }

    fn file_fixture_epic(&self, entry: &str) -> bool {
        let Some(tracker) = self.arguments.argument("fixture-tracker") else {
            return false;
        };
        let Some(split) = entry.find(':') else {
            return false;
        };
        let head = entry[..split].trim();
        let parsed = if head.is_empty() {
            0.0
        } else {
            head.parse::<f64>().unwrap_or(f64::NAN)
        };
        if !parsed.is_finite() || parsed.fract() != 0.0 {
            return false;
        }
        let number = parsed as i64;
        let title = &entry[split + 1..];
        let tracker = PathBuf::from(tracker);
        let counter = PathBuf::from(format!("{}.generation-count", tracker.display()));
        let budget = self
            .arguments
            .argument("generation-budget")
            .map(|value| value.parse::<f64>().unwrap_or(f64::NAN))
            .unwrap_or_else(|| self.arguments.argument_all("generate-epic").len() as f64);

        let lock = PathBuf::from(format!("{}.lock", tracker.display()));
        let mut filed = false;
        with_lock(&lock, || {
            let count = fs::read_to_string(&counter)
                .ok()
                .and_then(|text| text.trim().parse::<f64>().ok())
                .unwrap_or(0.0);
            if !budget.is_nan() && count >= budget {
                return;
            }
            let mut list = self.read_fixture_tracker(&tracker);
            if list
                .iter()
                .any(|epic| epic_number(epic).as_deref() == Some(&number.to_string()))
            {
                return;
            }
            list.push(json!({
                "number": number,
                "title": title,
                "url": format!("https://fixture.test/issues/{number}"),
            }));
            self.write_fixture_tracker(&tracker, &list);
            let _ = fs::write(&counter, format!("{}\n", count + 1.0));
            filed = true;
        });
        if filed {
            self.log(&format!("filed {number}"));
        }
        filed
    }

    /// Simulates the peer's own merge: branch, sentinel commit, merge, cleanup.
    fn merge_fixture_lane(&self, id: &str) {
        let Some(repo) = self.arguments.argument("fixture-repo") else {
            return;
        };
        let repo = PathBuf::from(repo);
        if is_harness_checkout(&repo) {
            self.log(&format!("merge-refused-harness-root {}", repo.display()));
            return;
        }
        let worktree = repo.join(".worktree").join(format!("stub-epic-{id}"));
        let branch = format!("devboard/stub-epic-{id}");
        let _ = fs::create_dir_all(repo.join(".worktree"));
        let worktree_text = worktree.to_string_lossy().to_string();
        git(
            &repo,
            &["worktree", "remove", "--force", worktree_text.as_str()],
        );
        git(&repo, &["branch", "-D", branch.as_str()]);
        let added = git(
            &repo,
            &[
                "worktree",
                "add",
                worktree_text.as_str(),
                "-b",
                branch.as_str(),
                "main",
            ],
        );
        if added.code != 0 {
            self.log(&format!(
                "merge-failed {id} worktree {}",
                added.stderr.trim()
            ));
            return;
        }
        let _ = fs::write(
            worktree.join(format!("epic-{id}.txt")),
            format!("epic {id}\n"),
        );
        git(&worktree, &["add", "-A"]);
        git(&worktree, &["commit", "-m", &format!("feat: epic {id}")]);

        let lock = repo.join(".git").join("stub-merge.lock");
        with_lock(&lock, || {
            for _ in 0..40 {
                let merged = git(
                    &repo,
                    &[
                        "merge",
                        "--no-ff",
                        branch.as_str(),
                        "-m",
                        &format!("merge epic {id}"),
                    ],
                );
                if merged.code == 0 {
                    self.log(&format!("merged {id}"));
                    let pushed = git(&repo, &["push", "origin", "main"]);
                    if pushed.code == 0 {
                        self.log(&format!("pushed {id}"));
                    } else {
                        self.log(&format!("push-failed {id}"));
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(25));
            }
            self.log(&format!("merge-failed {id}"));
        });

        git(
            &repo,
            &["worktree", "remove", "--force", worktree_text.as_str()],
        );
        git(&repo, &["branch", "-D", branch.as_str()]);
    }
}

/// The implementation epic a lane prompt names, or the single open epic.
pub(crate) fn implementation_epic(text: &str, tracker: Option<&str>) -> Option<String> {
    let rest = text.strip_prefix("/implement-next-epic")?;
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if !digits.is_empty() {
        return Some(digits);
    }
    let tracker = tracker?;
    let source = fs::read_to_string(tracker).ok()?;
    let parsed: Value = serde_json::from_str(&source).ok()?;
    let list = parsed.as_array()?;
    if list.len() == 1 {
        epic_number(&list[0])
    } else {
        None
    }
}

fn epic_number(epic: &Value) -> Option<String> {
    match epic.get("number")? {
        Value::Number(number) => Some(
            number
                .as_i64()
                .map(|value| value.to_string())
                .unwrap_or_else(|| number.to_string()),
        ),
        _ => None,
    }
}
