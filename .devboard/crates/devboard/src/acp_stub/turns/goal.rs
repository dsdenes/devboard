//! The `/goal-draft` turn.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use super::super::support::write_text;
use super::super::Stub;

impl Stub {
    /// The `/goal-draft` turn. The draft's own bytes choose the scenario:
    /// `STUB-QUESTION` asks one question first, `STUB-HANG` waits for Stop,
    /// `STUB-FAIL` reports a failed label verification, and `STUB-KEEP`
    /// reports the same failure the way the contract tells the agent to — as
    /// its last activity line, with the draft left on disk — and ends the turn
    /// green. A successful turn writes the five-section spec and removes the
    /// draft.
    pub(crate) fn run_goal_draft(&self, relative: &str) -> std::result::Result<(), String> {
        self.log(&format!("goal-draft {relative}"));
        let draft_path = self.cwd.join(relative);
        let source = fs::read_to_string(&draft_path).unwrap_or_default();
        self.stream(&format!(
            "Reading the draft and researching the repository {relative}"
        ));

        if source.contains("STUB-QUESTION") {
            self.ask_questions_with(1, false)?;
        }
        if source.contains("STUB-KEEP") {
            self.stream(
                "The read-back failed: the issue body differs from the spec; the draft is kept",
            );
            return Ok(());
        }
        if source.contains("STUB-FAIL") {
            return Err("goal label verification failed".to_string());
        }
        if source.contains("STUB-HANG") {
            let finish = self
                .arguments
                .argument("goal-draft-finish")
                .map(PathBuf::from);
            loop {
                if finish.as_ref().is_some_and(|path| path.exists()) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }

        let name = draft_path
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_default();
        let name = name.strip_suffix(".md").unwrap_or(&name).to_string();
        let spec = self
            .cwd
            .join(".devboard")
            .join("goals")
            .join(format!("{name}.md"));
        let text = [
            "## Objective".to_string(),
            String::new(),
            format!("Finalized {name}."),
            String::new(),
            "## Success criteria".to_string(),
            String::new(),
            "- The stub wrote this spec.".to_string(),
            String::new(),
            "## Verification".to_string(),
            String::new(),
            "- Read this file.".to_string(),
            String::new(),
            "## Boundaries".to_string(),
            String::new(),
            "- The fixture only.".to_string(),
            String::new(),
            "## Stop conditions".to_string(),
            String::new(),
            "- Halt on a missing prerequisite.".to_string(),
            String::new(),
        ]
        .join("\n");
        write_text(&spec, &text)?;
        self.log(&format!("goal-draft-verified {relative}"));
        let _ = fs::remove_file(&draft_path);
        self.stream("Filed the goal issue and verified the goal label");
        Ok(())
    }
}
