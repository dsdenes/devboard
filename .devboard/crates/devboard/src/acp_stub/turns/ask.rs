//! The Ask turn and the read-only prompt-chat turn.

use std::thread;
use std::time::Duration;

use std::sync::atomic::Ordering;

use serde_json::json;

use super::super::{Stub, ASK_ANSWER_ONE, ASK_ANSWER_TWO};

impl Stub {
    /// The read-only Ask turn: thought and tool noise, then the answer.
    pub(crate) fn run_ask(&self, text: &str) -> std::result::Result<(), String> {
        let turns = self.ask_turns.fetch_add(1, Ordering::SeqCst) + 1;
        let question = text
            .lines()
            .find_map(|line| line.strip_prefix("Question: "))
            .unwrap_or("");
        self.log(&format!("ask-prompt {turns} {question}"));
        let encoded = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string());
        self.log(&format!("ask-text {turns} {encoded}"));

        if self.arguments.contains("ask-stall") && self.first_ask_handshake("stall") {
            self.log("ask-stall");
            loop {
                thread::sleep(Duration::from_secs(3600));
            }
        }

        self.probe_permission();
        self.stream_update(json!({
            "sessionUpdate": "agent_thought_chunk",
            "content": {
                "type": "text",
                "text": "Considering the captured element before answering.",
            },
            "messageId": format!("ask-thought-{turns}"),
        }));
        self.stream_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": format!("ask-tool-{turns}"),
            "title": "Reading the captured element",
            "kind": "read",
            "status": "pending",
        }));

        let delay = self.number_argument("ask-delay-ms");
        self.sleep_ms(delay);
        let first_peer = !text.contains("Earlier in this conversation:");
        if self.arguments.contains("ask-exit") && first_peer {
            self.log("ask-exit");
            self.exit_stub(0);
        }
        if self.arguments.contains("ask-fail") && turns == 1 {
            return Err("The ask agent failed.".to_string());
        }

        let answer = if turns == 1 {
            ASK_ANSWER_ONE
        } else {
            ASK_ANSWER_TWO
        };
        let split = answer.find(". ").map(|index| index + 2).unwrap_or(0);
        self.stream(answer[..split].trim());
        self.sleep_ms(delay);
        self.stream(answer[split..].trim());
        Ok(())
    }

    /// The prompt-chat turn: reply with a complete replacement proposal.
    pub(crate) fn run_prompt_chat(&self, text: &str) -> std::result::Result<(), String> {
        self.log("prompt-chat");
        let marker = "<<<PROMPT\n";
        let start = text
            .find(marker)
            .map(|index| index + marker.len())
            .unwrap_or(0);
        let end = text[start..]
            .find("\nPROMPT>>>")
            .map(|index| start + index)
            .unwrap_or(start);
        let base = &text[start..end];
        self.stream("Here is the revision.");
        let proposal = format!(
            "{}\n\n<!-- revised by the verification peer -->\n",
            base.trim_end()
        );
        self.stream(&format!("\n\n<prompt-file>\n{proposal}</prompt-file>\n"));
        Ok(())
    }
}
