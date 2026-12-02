//! The ACP peer's JSON-RPC transport: frames, request correlation, and logs.
//!
//! This module owns the stdin loop, the pending-request map, the request-id
//! counter, the log lock, and every newline-delimited frame the peer writes.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use super::{prompt_text, PromptJob, Stub, SESSION_ID};

/// The frame-level state every transport operation shares.
pub(super) struct Transport {
    pending: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    next_request_id: AtomicU64,
    log_lock: Mutex<()>,
}

impl Transport {
    pub(super) fn new() -> Self {
        Self {
            pending: Mutex::new(HashMap::new()),
            next_request_id: AtomicU64::new(1),
            log_lock: Mutex::new(()),
        }
    }
}

impl Stub {
    /// The session store beside the log. The original interview writes it and
    /// a resumed process loads it.
    pub(super) fn session_store_path(&self) -> Option<PathBuf> {
        let log = self.log_path.as_ref()?;
        Some(PathBuf::from(format!("{}.sessions", log.display())))
    }

    /// Reads protocol lines until stdin closes; prompt turns run in order on
    /// one worker so a queued message answers in order.
    pub(super) fn serve(self: &Arc<Self>) {
        let (sender, receiver) = mpsc::channel::<PromptJob>();
        let worker = Arc::clone(self);
        thread::spawn(move || {
            while let Ok(job) = receiver.recv() {
                worker.handle_prompt(job);
            }
        });

        let stdin = io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let Some(object) = message.as_object() else {
                continue;
            };
            if let Some(method) = object.get("method").and_then(Value::as_str) {
                let Some(id) = object.get("id").filter(|value| !value.is_null()) else {
                    continue;
                };
                let params = object.get("params").cloned().unwrap_or(Value::Null);
                match method {
                    "initialize" => self.handle_initialize(id, &params),
                    "session/new" => self.handle_session_new(id),
                    "session/load" => self.handle_session_load(id, &params),
                    "session/prompt" => {
                        let text = prompt_text(&params).unwrap_or_default();
                        if self.take_busy(id, &text) {
                            continue;
                        }
                        let _ = sender.send(PromptJob {
                            id: id.clone(),
                            params,
                        });
                    }
                    "session/cancel" => {}
                    other => self.write_error(id, -32601, &format!("Method not found: {other}")),
                }
                continue;
            }
            if let Some(id) = object.get("id") {
                let result = object.get("result").cloned().unwrap_or(Value::Null);
                self.resolve_response(id, result);
            }
        }
    }

    /// Answers one `session/prompt` with a busy failure while continuations
    /// remain, exactly as the fixture does.
    fn take_busy(&self, id: &Value, text: &str) -> bool {
        if self.busy_remaining.load(Ordering::SeqCst) == 0
            || !text.starts_with("The implementation turn ended")
        {
            return false;
        }
        self.busy_remaining.fetch_sub(1, Ordering::SeqCst);
        self.log("busy");
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32003,
                "message": "Session is busy",
                "data": { "reason": "session_busy", "hint": "steer|followUp|wait" },
            },
        }));
        true
    }

    fn handle_initialize(&self, id: &Value, _params: &Value) {
        if self.arguments.contains("ask-refuse-initialize")
            && self.first_ask_handshake("initialize")
        {
            self.write_error(id, -32603, "The Ask agent refused the handshake.");
            return;
        }
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": 1,
                "agentInfo": { "name": "stub-agent", "version": "0.1.0" },
            },
        }));
    }

    fn handle_session_new(&self, id: &Value) {
        if self.arguments.contains("ask-no-session") && self.first_ask_handshake("session") {
            self.write_frame(json!({ "jsonrpc": "2.0", "id": id, "result": {} }));
            return;
        }
        self.log("session-new");
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "sessionId": SESSION_ID },
        }));
    }

    /// Loads the session the original interview opened. The goal directory
    /// the session wrote is recorded beside the log, exactly as the agent's
    /// own store remembers the conversation it is loading.
    fn handle_session_load(&self, id: &Value, params: &Value) {
        let session_id = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cwd = params.get("cwd").and_then(Value::as_str).unwrap_or("");
        self.log(&format!("session-load {session_id} {cwd}"));
        let refused_once = || {
            if !self.resume_refuse_once {
                return false;
            }
            let Some(log) = &self.log_path else {
                return false;
            };
            let marker = PathBuf::from(format!("{}.resume-refused", log.display()));
            if marker.exists() {
                return false;
            }
            let _ = std::fs::write(&marker, format!("{session_id}\n"));
            true
        };
        if !session_id.is_empty() {
            let remaining = self.resume_refusals.load(Ordering::SeqCst);
            let refuse = refused_once() || remaining > 0;
            if remaining > 0 {
                self.resume_refusals.fetch_sub(1, Ordering::SeqCst);
            }
            if refuse {
                self.log(&format!("session-load-refused {session_id}"));
                self.write_error(id, -32000, &format!("Session {session_id} was not found."));
                return;
            }
        }
        let Some(directory) = self.session_directory(&session_id) else {
            self.log(&format!("session-load-missing {session_id}"));
            self.write_error(id, -32000, &format!("Session {session_id} was not found."));
            return;
        };
        *self
            .resumed_goal_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(directory);
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "sessionId": session_id },
        }));
    }

    fn handle_prompt(&self, job: PromptJob) {
        match self.prompt_turn(&job.params) {
            Ok(()) => self.write_frame(json!({
                "jsonrpc": "2.0",
                "id": job.id,
                "result": { "stopReason": "end_turn" },
            })),
            Err(error) => self.write_error(&job.id, -32603, &error),
        }
    }

    fn resolve_response(&self, id: &Value, result: Value) {
        let key = match id {
            Value::Number(number) => number.as_u64(),
            Value::String(text) => text.parse::<u64>().ok(),
            _ => None,
        };
        let Some(key) = key else {
            return;
        };
        let sender = self
            .transport
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&key);
        if let Some(sender) = sender {
            let _ = sender.send(result);
        }
    }

    /// Sends one request and waits for the client's response; a peer that
    /// never answers settles the request as null.
    pub(super) fn request(&self, method: &str, params: Value) -> Value {
        let id = self
            .transport
            .next_request_id
            .fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel();
        self.transport
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, sender);
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));
        receiver.recv().unwrap_or(Value::Null)
    }

    fn write_frame(&self, message: Value) {
        let Ok(text) = serde_json::to_string(&message) else {
            return;
        };
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.write_all(b"\n");
        let _ = stdout.flush();
    }

    fn write_error(&self, id: &Value, code: i64, message: &str) {
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message },
        }));
    }

    /// Appends one whole line to `--log=`, when the peer was given one.
    ///
    /// Peers that hand a log path from one process to the next append to the
    /// same file, so a record is formatted first and written with one call: a
    /// process leaving while its successor starts never embeds a line inside
    /// another one.
    pub(super) fn log(&self, line: &str) {
        let Some(path) = &self.log_path else {
            return;
        };
        let _guard = self
            .transport
            .log_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let mut record = String::with_capacity(line.len() + 1);
            record.push_str(line);
            record.push('\n');
            let _ = file.write_all(record.as_bytes());
        }
    }

    /// Records that the peer left exactly once, so a test can prove the close.
    pub(super) fn log_exit(&self) {
        if self.logged_exit.swap(true, Ordering::SeqCst) {
            return;
        }
        self.log(&format!("exit {}", std::process::id()));
    }

    pub(super) fn exit_stub(&self, code: i32) -> ! {
        self.log_exit();
        std::process::exit(code)
    }

    /// True once per flag, so only the first peer fails that handshake step.
    pub(super) fn first_ask_handshake(&self, flag: &str) -> bool {
        let Some(log) = &self.log_path else {
            return false;
        };
        let marker = PathBuf::from(format!("{}.{flag}", log.display()));
        if marker.exists() {
            return false;
        }
        let _ = fs::write(&marker, "");
        true
    }

    /// Streams one assistant message chunk.
    pub(super) fn stream(&self, text: &str) {
        self.stream_update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": text },
        }));
    }

    /// Streams one `session/update` payload the fixture shapes itself.
    pub(super) fn stream_update(&self, update: Value) {
        self.write_frame(json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "sessionId": SESSION_ID, "update": update },
        }));
    }
}
