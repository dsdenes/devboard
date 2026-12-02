//! Process introspection: the `/proc` reads that answer pid questions.
//!
//! A caller proves a process is alive, identifies which process holds a pid,
//! reads its argv or start instant, or walks the process table from here.
//! Supervision uses the same reads to reap an orphan, but nothing here writes
//! a record or signals a child.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Linux counts a process start in USER_HZ ticks per second, and that rate is
/// not always 100: arm64 kernels commonly report 250. The kernel's own answer
/// is read once and reused, so no module carries a copy of the rate that can
/// disagree with it.
pub(crate) fn clock_ticks_per_second() -> Option<f64> {
    static HZ: LazyLock<Option<f64>> = LazyLock::new(|| {
        #[cfg(unix)]
        {
            let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            if hz > 0 {
                return Some(hz as f64);
            }
        }
        None
    });
    *HZ
}

/// `/proc/<pid>/stat` fields this module needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessStat {
    pub pid: u32,
    pub ppid: i64,
    /// The process group id; equal to `pid` for a supervised child.
    pub pgid: i64,
    /// Field 22, in USER_HZ ticks since boot.
    pub start_ticks: i64,
    /// Field 3, e.g. `R`, `S`, or `Z`.
    pub state: String,
}

/// How long one liveness read is reused: half the worker tick, so a stopped
/// process is reported within that half tick. Every caller in one tick asks about
/// the same few pids within microseconds, and a sampler that checks its owners
/// several times per tick would otherwise read `/proc` several times; a dead
/// process is still reported within this bound.
const PROCESS_STAT_TTL: Duration = Duration::from_millis(500);

struct CachedStat {
    at: Instant,
    value: Option<ProcessStat>,
}

static PROCESS_STATS: LazyLock<Mutex<HashMap<u32, CachedStat>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static UPTIME: LazyLock<Mutex<Option<(Instant, f64)>>> = LazyLock::new(|| Mutex::new(None));

/// Reads the `/proc/<pid>/stat` fields supervision relies on.
pub fn process_stat(pid: u32) -> Option<ProcessStat> {
    if !cfg!(target_os = "linux") || pid == 0 {
        return None;
    }
    if let Ok(cache) = PROCESS_STATS.lock() {
        if let Some(entry) = cache.get(&pid) {
            if entry.at.elapsed() < PROCESS_STAT_TTL {
                return entry.value.clone();
            }
        }
    }
    let value = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|text| parse_stat(pid, &text));
    if let Ok(mut cache) = PROCESS_STATS.lock() {
        cache.retain(|_, entry| entry.at.elapsed() < PROCESS_STAT_TTL);
        cache.insert(
            pid,
            CachedStat {
                at: Instant::now(),
                value: value.clone(),
            },
        );
    }
    value
}

/// Drops one pid's memoized stat, so a just-signalled process is read again
/// the moment anyone asks whether it is still alive.
pub fn forget_process(pid: u32) {
    if let Ok(mut cache) = PROCESS_STATS.lock() {
        cache.remove(&pid);
    }
}

/// The kernel's uptime in seconds, reused for one liveness window.
pub(crate) fn uptime_seconds() -> Option<f64> {
    if let Ok(cache) = UPTIME.lock() {
        if let Some((at, value)) = cache.as_ref() {
            if at.elapsed() < PROCESS_STAT_TTL {
                return Some(*value);
            }
        }
    }
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    let value = text.split(' ').next()?.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    if let Ok(mut cache) = UPTIME.lock() {
        *cache = Some((Instant::now(), value));
    }
    Some(value)
}

/// Parses one `/proc/<pid>/stat` line.
///
/// The command name may contain spaces and parentheses; fields resume after
/// the last `)`. That suffix starts at field 3 (state), so ppid is index 1,
/// pgid index 2, and starttime index 19.
fn parse_stat(pid: u32, text: &str) -> Option<ProcessStat> {
    let close = text.rfind(')')?;
    let suffix = text.get(close + 2..)?;
    let fields: Vec<&str> = suffix.split(' ').collect();
    let state = fields.first().copied().unwrap_or_default().to_string();
    let ppid = fields.get(1)?.parse::<i64>().ok()?;
    let pgid = fields.get(2)?.parse::<i64>().ok()?;
    let start_ticks = fields.get(19)?.parse::<i64>().ok()?;
    Some(ProcessStat {
        pid,
        ppid,
        pgid,
        start_ticks,
        state,
    })
}

/// True when the pid names a running process that is not a zombie. A killed
/// child whose parent has not reaped it yet is dead for supervision's purpose.
///
/// This is an existence check, never proof of identity: the kernel reuses a
/// dead pid, so a caller that must prove which process holds a pid compares
/// the start tick with [`live_identity`] instead.
pub fn live_process(pid: u32) -> bool {
    if let Some(stat) = process_stat(pid) {
        return stat.state != "Z";
    }
    !cfg!(target_os = "linux") && pid_alive(pid)
}

/// The kernel start tick that identifies one process among the pids the
/// kernel hands out. `None` when the kernel exposes no start time, or when no
/// process holds the pid.
pub fn start_ticks(pid: u32) -> Option<i64> {
    process_stat(pid).map(|stat| stat.start_ticks)
}

/// True when the pid still names the process a record wrote: the kernel start
/// tick must equal the one recorded beside the pid, so a recycled pid never
/// proves a dead owner alive. A record without a tick predates the identity
/// and is never live on a kernel that reports one, because a bare pid cannot
/// say which process holds it.
pub fn live_identity(pid: u32, start_ticks: Option<i64>) -> bool {
    if pid == 0 {
        return false;
    }
    match process_stat(pid) {
        Some(stat) => stat.state != "Z" && start_ticks == Some(stat.start_ticks),
        None => !cfg!(target_os = "linux") && live_process(pid),
    }
}

/// True when a signal of zero would be delivered, `EPERM` included.
fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        if pid == 0 {
            return false;
        }
        if unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// The kernel's own argv for a process, which is what a record stores.
pub fn process_argv(pid: u32) -> Option<Vec<String>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let text = String::from_utf8_lossy(&raw);
    Some(
        text.split('\0')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// Milliseconds between boot and a process start, from the start tick the
/// kernel reports, the uptime that tick is counted against, and the USER_HZ
/// rate the tick is counted in.
pub fn boot_offset_ms(start_ticks: i64, uptime_seconds: f64, hz: f64) -> f64 {
    (uptime_seconds * 1000.0 - start_ticks as f64 * 1000.0 / hz).max(0.0)
}

/// True when a process started less than `ms` ago.
pub fn process_age_ms(pid: u32) -> Option<f64> {
    let stat = process_stat(pid)?;
    let hz = clock_ticks_per_second()?;
    Some(boot_offset_ms(stat.start_ticks, uptime_seconds()?, hz))
}

/// The instant a process started, in milliseconds since the epoch, converted
/// with the kernel's own USER_HZ rate.
pub fn process_started_at(pid: u32) -> Option<i64> {
    process_started_at_with_rate(pid, clock_ticks_per_second()?)
}

/// The instant a process started, converted with an explicit USER_HZ rate.
/// Production always reads the kernel's rate; a test pins the rate of a kernel
/// it does not run on.
pub(crate) fn process_started_at_with_rate(pid: u32, hz: f64) -> Option<i64> {
    if !hz.is_finite() || hz <= 0.0 {
        return None;
    }
    let stat = process_stat(pid)?;
    let age = boot_offset_ms(stat.start_ticks, uptime_seconds()?, hz) as i64;
    Some(now_millis() - age)
}

/// The current wall-clock instant in milliseconds since the epoch.
fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// One process on the machine, as the reaper sees it.
#[derive(Clone, Debug, Default)]
pub struct ProcessSnapshot {
    pub pid: u32,
    pub cmdline: String,
    pub env: HashMap<String, String>,
    pub cwd: Option<PathBuf>,
    /// The target of `/proc/<pid>/exe`. It names the running harness even when
    /// the program its command line presents is a transient link.
    pub exe: Option<PathBuf>,
    /// Process ids from the parent upward, nearest first.
    pub ancestors: Vec<u32>,
}

/// The parent id from `/proc/<pid>/status`.
fn parent_pid(pid: u32) -> Option<u32> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse::<u32>().ok();
        }
    }
    None
}

/// The parent chain of a pid, nearest first, stopping at pid 1 or a cycle.
pub fn ancestry(pid: u32, limit: usize) -> Vec<u32> {
    let mut chain = Vec::new();
    let mut seen = HashSet::from([pid]);
    let mut current = parent_pid(pid);
    while let Some(value) = current {
        if value <= 1 || seen.contains(&value) || chain.len() >= limit {
            break;
        }
        chain.push(value);
        seen.insert(value);
        current = parent_pid(value);
    }
    chain
}

/// One process, read from `/proc`.
pub fn process_snapshot(pid: u32) -> Option<ProcessSnapshot> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let cmdline = String::from_utf8_lossy(&raw).replace('\0', " ");
    let env = read_environ(pid).unwrap_or_default();
    let cwd = std::fs::canonicalize(format!("/proc/{pid}/cwd")).ok();
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    Some(ProcessSnapshot {
        pid,
        cmdline,
        env,
        cwd,
        exe,
        ancestors: ancestry(pid, 64),
    })
}

/// The environment `/proc/<pid>/environ` reports.
fn read_environ(pid: u32) -> Option<HashMap<String, String>> {
    let raw = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let mut env = HashMap::new();
    for entry in String::from_utf8_lossy(&raw).split('\0') {
        if let Some((key, value)) = entry.split_once('=') {
            if !key.is_empty() {
                env.insert(key.to_string(), value.to_string());
            }
        }
    }
    Some(env)
}

/// Every process on the machine, read from `/proc`.
pub fn process_table() -> Vec<ProcessSnapshot> {
    let mut processes = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return processes;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if let Some(snapshot) = process_snapshot(pid) {
            processes.push(snapshot);
        }
    }
    processes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One `/proc/<pid>/stat` line whose starttime field is `start_ticks`, so
    /// the conversion sees the same field layout the kernel writes. The suffix
    /// after the command starts at field 3, so state is index 0 and starttime,
    /// field 22, is index 19.
    fn stat_line(start_ticks: i64) -> String {
        format!(
            "4242 (devboard worker) S {}{start_ticks} 0 0 0\n",
            "0 ".repeat(18)
        )
    }

    #[test]
    fn a_start_tick_converts_with_the_kernel_rate_not_a_constant() {
        // The kernel has been up 100_000 s and the process started 10_000 ms
        // before that reading. The starttime field counts USER_HZ ticks, so the
        // same instant is a different number at 100 Hz and at 250 Hz.
        let uptime_text = "100000.00 1234.56\n";
        let uptime: f64 = uptime_text
            .split(' ')
            .next()
            .expect("the uptime field")
            .parse()
            .expect("a parsed uptime");
        let start_ticks_at = |hz: f64| ((uptime - 10.0) * hz) as i64;
        let now = 1_700_000_000_000_i64;
        let real_start = now - 10_000;

        for hz in [100.0, 250.0] {
            let ticks = start_ticks_at(hz);
            let stat = parse_stat(4242, &stat_line(ticks)).expect("a parsed stat line");
            assert_eq!(
                stat.start_ticks, ticks,
                "the fixture names its own start tick"
            );
            let started = now - boot_offset_ms(stat.start_ticks, uptime, hz) as i64;
            assert!(
                (started - real_start).abs() <= 2_000,
                "{hz} Hz converts {ticks} ticks to {started}, not {real_start}"
            );
        }

        // The retired constant read the 250 Hz line as 100 Hz and projected a
        // start the lock's two-second tolerance must reject.
        let ticks = start_ticks_at(250.0);
        let stat = parse_stat(4242, &stat_line(ticks)).expect("a parsed stat line");
        let wrong = now - boot_offset_ms(stat.start_ticks, uptime, 100.0) as i64;
        assert!(
            (wrong - real_start).abs() > 2_000,
            "a hardcoded 100 Hz must not pass for a 250 Hz kernel: {wrong} vs {real_start}"
        );
    }

    #[test]
    fn process_stat_resumes_after_the_last_parenthesis() {
        let text =
            "42 (a ) tricky name) R 7 42 42 0 -1 4194560 1 0 0 0 0 0 0 0 0 20 0 1 987654 0 0";
        let stat = parse_stat(42, text).expect("a stat");
        assert_eq!(stat.pid, 42);
        assert_eq!(stat.ppid, 7);
        assert_eq!(stat.pgid, 42);
        assert_eq!(stat.start_ticks, 987_654);
        assert_eq!(stat.state, "R");
        assert!(parse_stat(42, "42 without a close parenthesis").is_none());
    }
}
