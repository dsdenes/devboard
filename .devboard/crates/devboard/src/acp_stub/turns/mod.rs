//! Command turns and the turn mechanics they share.
//!
//! Each child owns one command family; this root owns the interview, the
//! permission probe, and the delay and argument helpers every turn uses.

pub(super) mod ask;
pub(super) mod discover;
pub(super) mod flow;
pub(super) mod goal;
pub(super) mod implementation;
pub(super) mod prepare_skills;
pub(super) mod setup;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::support::js_string;
use super::Stub;
use super::SESSION_ID;

impl Stub {
    /// A mutating action behind an ACP permission request. A read-only client
    /// must answer cancelled; only an explicit allow selection writes.
    pub(super) fn probe_permission(&self) {
        let Some(probe) = self.arguments.argument("permission-probe") else {
            return;
        };
        let response = self.request(
            "session/request_permission",
            json!({
                "sessionId": SESSION_ID,
                "toolCall": {
                    "toolCallId": "permission-probe",
                    "title": "Write the permission probe",
                    "kind": "edit",
                    "status": "pending",
                },
                "options": [
                    { "optionId": "reject", "name": "Reject", "kind": "reject_once" },
                    { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
                ],
            }),
        );
        let outcome_record = response.get("outcome").and_then(Value::as_object);
        let outcome = outcome_record
            .and_then(|record| record.get("outcome"))
            .and_then(Value::as_str)
            .unwrap_or("none");
        let option_id = outcome_record
            .and_then(|record| record.get("optionId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let suffix = if option_id.is_empty() {
            String::new()
        } else {
            format!(" {option_id}")
        };
        self.log(&format!("permission {outcome}{suffix}"));
        if outcome == "selected" && option_id == "allow" {
            let target = if Path::new(probe).is_absolute() {
                PathBuf::from(probe)
            } else {
                self.cwd.join(probe)
            };
            let _ = fs::write(target, "granted\n");
        }
    }

    /// Interviews the developer with the fixture's form schema.
    pub(super) fn ask_questions(&self, count: u64) -> std::result::Result<(), String> {
        let has_default = !self.arguments.contains("questions-unrecommended");
        self.ask_questions_with(count, has_default)
    }

    fn ask_questions_with(&self, count: u64, has_default: bool) -> std::result::Result<(), String> {
        for index in 0..count {
            let title = if index == 0 {
                "Choose an answer".to_string()
            } else {
                format!("Choose an answer {}", index + 1)
            };
            let mut property = Map::new();
            property.insert("type".to_string(), json!("string"));
            property.insert("title".to_string(), json!(title));
            property.insert(
                "oneOf".to_string(),
                json!([
                    {
                        "const": "Alpha",
                        "title": "Alpha",
                        "description": "Alpha leads to the first outcome.",
                    },
                    {
                        "const": "Beta",
                        "title": "Beta",
                        "description": "Beta leads to the second outcome.",
                    },
                ]),
            );
            if has_default {
                property.insert("default".to_string(), json!("Alpha"));
            }
            let mut properties = Map::new();
            properties.insert("value".to_string(), Value::Object(property));
            let response = self.request(
                "elicitation/create",
                json!({
                    "mode": "form",
                    "sessionId": SESSION_ID,
                    "message": title,
                    "requestedSchema": {
                        "type": "object",
                        "properties": properties,
                        "required": ["value"],
                    },
                }),
            );
            let value = response
                .get("content")
                .and_then(Value::as_object)
                .and_then(|content| content.get("value"))
                .map(js_string)
                .unwrap_or_default();
            self.log(&format!("answer {value}"));
            self.stream(&format!("Answer received: {value}"));
        }
        Ok(())
    }

    pub(super) fn number_argument(&self, name: &str) -> Option<f64> {
        self.arguments
            .argument(name)
            .map(|value| value.parse::<f64>().unwrap_or(f64::NAN))
    }

    pub(super) fn sleep_ms(&self, delay: Option<f64>) {
        if let Some(delay) = delay {
            if delay.is_finite() && delay > 0.0 {
                thread::sleep(Duration::from_millis(delay as u64));
            }
        }
    }

    /// Sleeps for the delay, streaming one assistant chunk every `--tick-ms`
    /// when the peer was given one. A test uses it to prove that a peer which
    /// keeps reporting progress is never treated as a stuck run.
    pub(super) fn sleep_ms_with_progress(&self, delay: Option<f64>) {
        let Some(delay) = delay.filter(|delay| delay.is_finite() && *delay > 0.0) else {
            return;
        };
        let tick = self
            .number_argument("tick-ms")
            .filter(|tick| tick.is_finite() && *tick > 0.0);
        let Some(tick) = tick else {
            self.sleep_ms(Some(delay));
            return;
        };
        let tick = Duration::from_millis(tick as u64).max(Duration::from_millis(1));
        let mut remaining = Duration::from_millis(delay as u64);
        let mut sent = 0;
        while remaining > Duration::ZERO {
            let slice = remaining.min(tick);
            thread::sleep(slice);
            remaining -= slice;
            sent += 1;
            self.stream(&format!("Still releasing ({sent})"));
        }
    }
}
