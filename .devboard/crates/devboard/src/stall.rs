//! The runtime stall watchdog.
//!
//! A thread that blocks on a non-reentrant mutex it already holds freezes every
//! task that needs that mutex next, including the worker that polls the I/O
//! driver. The process stays alive, accepts no connection, answers nothing, and
//! stops its updater and its workers: the dashboard is down while its pid still
//! exists, and nothing outside it notices.
//!
//! One dedicated OS thread watches a pulse the async runtime must keep beating.
//! When it stops, the thread writes the fact to the journal without taking the
//! journal's own lock (a frozen thread may hold it), records what the process's
//! other threads were doing, and replaces the process with itself: `execve` of
//! the same program and arguments. The frozen threads disappear, the listener
//! closes, and the new process restores the durable state. A second stall
//! inside the restart cooldown is not transient, so that one exits and leaves
//! the diagnosis behind instead of restarting forever.

use std::ffi::CString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the runtime task marks the pulse.
const BEAT_MS: u64 = 250;
/// How often the watchdog thread looks at it.
const CHECK_MS: u64 = 500;
/// The default silence that means the runtime stopped scheduling.
pub const DEFAULT_STALL_SECONDS: u64 = 20;
/// The shortest accepted threshold, so a misconfigured value never restarts a
/// healthy process.
pub const MIN_STALL_SECONDS: u64 = 5;
/// A stall this soon after a watchdog restart is not transient.
pub const RESTART_COOLDOWN_MS: u64 = 5 * 60 * 1_000;
/// The restart record counts as this process's own only when it was written
/// this close to the process start.
const PROCESS_BOOT_MATCH_MS: u64 = 60 * 1_000;
/// The record the watchdog leaves under the state directory.
pub const RECORD_FILE: &str = "stall-watchdog.json";
/// The readable diagnosis the watchdog leaves beside the record.
pub const REPORT_FILE: &str = "stall-watchdog-report.txt";

/// The runtime's pulse. The async task beats it; the watchdog thread reads it.
pub struct Heartbeat {
    started: Instant,
    last: AtomicU64,
}

impl Heartbeat {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            started: Instant::now(),
            last: AtomicU64::new(u64::MAX),
        })
    }

    /// Marks one scheduled turn of the runtime.
    pub fn beat(&self) {
        self.last
            .store(self.started.elapsed().as_millis() as u64, Ordering::SeqCst);
    }

    /// How long the pulse has been silent, or `None` before the first beat.
    pub fn silence_ms(&self) -> Option<u64> {
        let last = self.last.load(Ordering::SeqCst);
        if last == u64::MAX {
            return None;
        }
        Some((self.started.elapsed().as_millis() as u64).saturating_sub(last))
    }
}

/// What the watchdog does with one silent runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Restart,
    GiveUp,
}

/// The threshold the environment asks for, in milliseconds. `None` disables
/// the watchdog; an unreadable value keeps the default.
pub fn threshold_ms(value: Option<&str>) -> Option<u64> {
    let seconds = match value {
        None => DEFAULT_STALL_SECONDS,
        Some(text) => match text.trim().parse::<u64>() {
            Ok(0) => return None,
            Ok(seconds) => seconds.max(MIN_STALL_SECONDS),
            Err(_) => DEFAULT_STALL_SECONDS,
        },
    };
    Some(seconds * 1_000)
}

/// The decision for one stall: restart, or stop after a restart that did not
/// hold.
pub fn decide(now_ms: u64, restarted_at: Option<u64>) -> Action {
    match restarted_at {
        Some(at) if now_ms.saturating_sub(at) < RESTART_COOLDOWN_MS => Action::GiveUp,
        _ => Action::Restart,
    }
}

/// One process argument as a NUL-terminated C string. Unix keeps the exact
/// bytes; every other platform uses the lossy spelling.
fn encoded(value: &std::ffi::OsStr) -> Option<CString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        CString::new(value.as_bytes()).ok()
    }
    #[cfg(not(unix))]
    {
        CString::new(value.to_string_lossy().as_bytes()).ok()
    }
}

/// The dashboard one watchdog protects, named so the diagnosis points at it.
pub struct StallContext {
    pub state_dir: PathBuf,
    pub repo_dir: PathBuf,
    pub port: u16,
}

/// The arguments of the process that must come back, captured before the
/// runtime can freeze so the restart allocates nothing.
struct RestartPlan {
    program: CString,
    args: Vec<CString>,
}

impl RestartPlan {
    fn capture() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let mut args = Vec::new();
        for argument in std::env::args_os() {
            args.push(encoded(&argument)?);
        }
        if args.is_empty() {
            return None;
        }
        Some(Self {
            program: encoded(program.as_os_str())?,
            args,
        })
    }

    /// Replaces this process with itself. Only returns when the replacement
    /// could not start, so every caller exits afterwards.
    fn exec(&self) -> ! {
        #[cfg(unix)]
        {
            const MAX_ARGS: usize = 64;
            if self.args.len() < MAX_ARGS {
                let mut pointers: [*const libc::c_char; MAX_ARGS] = [std::ptr::null(); MAX_ARGS];
                for (index, argument) in self.args.iter().enumerate() {
                    pointers[index] = argument.as_ptr();
                }
                unsafe {
                    libc::execv(self.program.as_ptr(), pointers.as_ptr());
                }
            }
        }
        exit_now();
    }
}

/// Leaves the process without running destructors: a frozen thread can hold a
/// libc or allocator lock that a normal exit would wait on.
fn exit_now() -> ! {
    #[cfg(unix)]
    unsafe {
        libc::_exit(70)
    };
    #[cfg(not(unix))]
    std::process::exit(70);
}

/// The restart record this state directory keeps across processes.
#[derive(Default)]
struct StallRecord {
    last_restart_at: Option<u64>,
    restarts: u64,
}

fn record_path(state_dir: &Path) -> PathBuf {
    state_dir.join(RECORD_FILE)
}

fn read_record(state_dir: &Path) -> StallRecord {
    let Some(text) = std::fs::read_to_string(record_path(state_dir)).ok() else {
        return StallRecord::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return StallRecord::default();
    };
    StallRecord {
        last_restart_at: value
            .get("lastRestartAt")
            .and_then(serde_json::Value::as_u64),
        restarts: value
            .get("restarts")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
    }
}

fn write_record(state_dir: &Path, record: &StallRecord, detail: &str) {
    let text = serde_json::json!({
        "lastRestartAt": record.last_restart_at,
        "restarts": record.restarts,
        "detail": detail,
    });
    let _ = crate::state::write_file_atomically_sync(&record_path(state_dir), &format!("{text}\n"));
}

/// Contributes one record to the project journal without the journal's mutex.
///
/// The shared writer may be held by the thread that froze the runtime, so this
/// opens the journal file directly and appends; a missing directory is
/// recreated.
fn append_journal(context: &StallContext, text: &str) {
    let path = crate::journal::journal_file(&context.state_dir, &context.repo_dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let line = crate::journal::journal_line(
        &crate::journal::now_iso8601(),
        &context.repo_dir,
        context.port,
        std::process::id(),
        "server-error",
        text,
        None,
    );
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

fn write_report(context: &StallContext, text: &str) {
    let _ = std::fs::write(
        context.state_dir.join(REPORT_FILE),
        format!("{}\n{text}\n", crate::journal::now_iso8601()),
    );
}

/// The process's threads and their kernel states, best effort.
fn thread_summary() -> String {
    let mut states: std::collections::BTreeMap<char, usize> = std::collections::BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir("/proc/self/task") {
        for entry in entries.flatten() {
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let Some((_, rest)) = stat.rsplit_once(')') else {
                continue;
            };
            if let Some(state) = rest.trim_start().chars().next() {
                *states.entry(state).or_default() += 1;
            }
        }
    }
    let total: usize = states.values().sum();
    if total == 0 {
        return "threads unknown".to_string();
    }
    let detail: Vec<String> = states
        .iter()
        .map(|(state, count)| format!("{state}:{count}"))
        .collect();
    format!("{total} threads ({})", detail.join(" "))
}

fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Keeps the pulse current from the async runtime. A task that stops running
/// is exactly what the watchdog detects.
pub fn start_runtime_beat(heartbeat: Arc<Heartbeat>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(BEAT_MS));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            heartbeat.beat();
        }
    });
}

/// Starts the watchdog thread when the environment enables it.
pub fn start(context: StallContext, heartbeat: Arc<Heartbeat>) {
    let value = std::env::var("DEVBOARD_STALL_SECONDS").ok();
    let Some(threshold) = threshold_ms(value.as_deref()) else {
        return;
    };
    let plan = RestartPlan::capture();
    let process_started = epoch_ms();
    let record = read_record(&context.state_dir);
    let restarted_at = record
        .last_restart_at
        .filter(|at| process_started.saturating_sub(*at) <= PROCESS_BOOT_MATCH_MS);
    let _ = std::thread::Builder::new()
        .name("devboard-stall".to_string())
        .spawn(move || watch(context, heartbeat, threshold, plan, restarted_at, record));
}

fn watch(
    context: StallContext,
    heartbeat: Arc<Heartbeat>,
    threshold_ms: u64,
    plan: Option<RestartPlan>,
    restarted_at: Option<u64>,
    mut record: StallRecord,
) {
    loop {
        std::thread::sleep(Duration::from_millis(CHECK_MS));
        let Some(silence) = heartbeat.silence_ms() else {
            continue;
        };
        if silence < threshold_ms {
            continue;
        }
        let now = epoch_ms();
        let action = decide(now, restarted_at);
        let threads = thread_summary();
        let text = format!(
            "the dashboard runtime stopped scheduling for {silence} ms \
             (threshold {threshold_ms} ms, {threads}); {action:?}"
        );
        append_journal(&context, &text);
        write_report(&context, &text);
        match action {
            Action::Restart => {
                let Some(plan) = plan.as_ref() else {
                    append_journal(
                        &context,
                        "no restart plan was captured; leaving the process so an \
                         operator can start it",
                    );
                    exit_now();
                };
                record.last_restart_at = Some(now);
                record.restarts += 1;
                write_record(&context.state_dir, &record, &text);
                append_journal(
                    &context,
                    "re-executing this dashboard with its own arguments to recover",
                );
                plan.exec();
            }
            Action::GiveUp => {
                append_journal(
                    &context,
                    "the runtime stalled again inside the restart cooldown; \
                     exiting instead of restarting forever",
                );
                exit_now();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unset_threshold_is_the_default_and_zero_disables_it() {
        assert_eq!(threshold_ms(None), Some(20_000));
        assert_eq!(threshold_ms(Some("0")), None);
        assert_eq!(threshold_ms(Some("30")), Some(30_000));
    }

    #[test]
    fn a_misconfigured_threshold_keeps_the_default_and_a_tiny_one_is_raised() {
        assert_eq!(threshold_ms(Some("soon")), Some(20_000));
        assert_eq!(threshold_ms(Some("1")), Some(5_000));
    }

    #[test]
    fn a_first_stall_restarts_and_one_after_the_cooldown_restarts_again() {
        assert_eq!(decide(1_000_000, None), Action::Restart);
        assert_eq!(decide(RESTART_COOLDOWN_MS + 1, Some(0)), Action::Restart);
    }

    #[test]
    fn a_stall_inside_the_restart_cooldown_gives_up() {
        assert_eq!(decide(RESTART_COOLDOWN_MS - 1, Some(0)), Action::GiveUp);
    }

    #[test]
    fn the_pulse_is_unset_before_the_first_beat_and_ages_after_it() {
        let heartbeat = Heartbeat::new();
        assert_eq!(heartbeat.silence_ms(), None);
        heartbeat.beat();
        assert!(heartbeat
            .silence_ms()
            .is_some_and(|silence| silence < 1_000));
    }
}
