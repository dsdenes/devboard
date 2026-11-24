//! Benchmarks: REST read latency, and the idle CPU and state-file I/O one
//! dashboard serving the shipped page and its family workers spend.
//!
//! `bench cpu` builds a scratch host under `<harness>/.test-tmp`, starts a
//! scratch `devboard serve --port 0`, drives one scenario, and prints the
//! dashboard's and the workers' CPU and read bytes per second. Nothing it
//! touches is the operator's state directory, and every process it starts is
//! ended before the command returns.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// The families whose worker takes a `--sync` cadence. The others own their
/// cadence in their settings file and refuse an unknown flag.
const SYNCED_FAMILIES: [&str; 6] = [
    "scout",
    "design",
    "dead-code",
    "api-standards",
    "single-responsibility",
    "consistent-naming",
];

/// How long a scenario warms up before its measurement window opens. The
/// warmup lets every worker finish its start and its first due pass, so the
/// window measures the idle steady state the criterion names.
const WARMUP: Duration = Duration::from_secs(45);
/// The default measurement window. Warmup and window together stay under the
/// watchdog's 30 s supervision sweep and a minute boundary, and the warmup
/// outlasts a family's transient forge-read backoff, so the window measures
/// idle work rather than a start, a retry, or one machine-wide `/proc` scan.
const DEFAULT_SECONDS: u64 = 10;

/// Measures round-trip latency for one named read operation and returns the
/// summary, naming the HTTP method and path it measured.
pub async fn measure(port: u16, iterations: u64, command: &str) -> anyhow::Result<Value> {
    let (method, path, _body) =
        crate::rest::request_for_command(&json!({"type": command})).map_err(anyhow::Error::msg)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_gzip()
        .build()?;
    let url = format!("http://127.0.0.1:{port}{path}");
    let mut samples: Vec<f64> = Vec::with_capacity(iterations as usize);
    for _ in 0..iterations {
        let started = Instant::now();
        let response = client
            .request(method.clone(), &url)
            .header("accept", "application/json")
            .send()
            .await?;
        if !response.status().is_success() {
            anyhow::bail!(
                "{} {} answered HTTP {}",
                method.as_str(),
                path,
                response.status().as_u16()
            );
        }
        let _ = response.bytes().await?;
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    Ok(json!({
        "command": command,
        "method": method.as_str(),
        "path": path,
        "iterations": iterations,
        "p50Ms": percentile(&samples, 50.0),
        "p95Ms": percentile(&samples, 95.0),
    }))
}

fn percentile(samples: &[f64], percentile: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let index = ((percentile / 100.0) * (samples.len() as f64 - 1.0)).round() as usize;
    samples[index.min(samples.len() - 1)]
}

/// One `bench cpu` invocation.
pub struct CpuOptions {
    pub scenario: String,
    /// The measurement window. Zero asks for [`DEFAULT_SECONDS`].
    pub seconds: u64,
}

/// Runs one CPU and I/O scenario and returns its measurements.
///
/// `runs-view` measures one dashboard serving the shipped page: that page opens
/// no `/agent-runs` request and no per-run output socket, so this scenario
/// opens neither, and the seeded run records are only the state the dashboard
/// holds while the window runs.
pub async fn cpu(options: &CpuOptions) -> anyhow::Result<Value> {
    let scenario = options.scenario.as_str();
    if scenario != "runs-view" && scenario != "all-workers" {
        anyhow::bail!("unknown bench scenario {scenario}; expected runs-view or all-workers");
    }
    let seconds = if options.seconds == 0 {
        DEFAULT_SECONDS
    } else {
        options.seconds
    };
    let root = scratch(scenario)?;
    let repo = root.join("repo");
    let state = root.join("state");
    fixture(&repo)?;
    std::fs::create_dir_all(&state)?;
    if scenario == "runs-view" {
        seed_runs(&repo, &state)?;
    }

    let dashboard = Scratch::start(&repo, &state, &root)?;
    let base = format!("http://127.0.0.1:{}", dashboard.port);
    wait_ready(&base, Duration::from_secs(30)).await?;
    let (workers, skipped) = if scenario == "all-workers" {
        start_workers(&repo, &state, &root)?
    } else {
        (Vec::new(), Vec::new())
    };

    tokio::time::sleep(WARMUP).await;
    for worker in &workers {
        worker.require_live()?;
    }

    let mut baseline: Vec<ProcSample> = vec![dashboard.sample()?];
    for worker in &workers {
        baseline.push(worker.sample()?);
    }
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    let after: Vec<ProcSample> = {
        let mut samples = vec![dashboard.sample()?];
        for worker in &workers {
            samples.push(worker.sample()?);
        }
        samples
    };
    for worker in &workers {
        worker.require_live()?;
    }
    let elapsed = seconds as f64;
    let dashboard_sample = delta(&baseline[0], &after[0], elapsed);
    let mut worker_rows = Vec::new();
    let mut worker_cpu = 0.0;
    let mut worker_reads = 0.0;
    for (index, worker) in workers.iter().enumerate() {
        let sample = delta(&baseline[index + 1], &after[index + 1], elapsed);
        worker_cpu += sample.cpu_percent;
        worker_reads += sample.read_bytes_per_second;
        worker_rows.push(json!({
            "family": worker.family,
            "pid": worker.child.id(),
            "cpuPercent": sample.cpu_percent,
            "readBytesPerSecond": sample.read_bytes_per_second,
        }));
    }
    let is_runs_view = scenario == "runs-view";
    Ok(json!({
        "scenario": scenario,
        "seconds": seconds,
        "scratch": root.display().to_string(),
        "dashboard": {
            "pid": dashboard.child.id(),
            "cpuPercent": dashboard_sample.cpu_percent,
            "readBytesPerSecond": dashboard_sample.read_bytes_per_second,
        },
        "workers": worker_rows,
        "skipped": skipped,
        "cpuPercent": if is_runs_view { dashboard_sample.cpu_percent } else { worker_cpu },
        "readBytesPerSecond": if is_runs_view {
            dashboard_sample.read_bytes_per_second
        } else {
            worker_reads
        },
    }))
}

/// The harness directory a working directory belongs to.
///
/// The harness is the nearest ancestor named `.devboard` — a working directory
/// that is itself a harness root resolves to itself — or the `.devboard`
/// directory of the nearest ancestor that holds one. The walk never descends,
/// so a stray `<harness>/.devboard` cannot become the harness, and
/// `<harness>/crates/devboard` resolves to the harness rather than to the crate
/// directory. A directory with no harness above it is an error, never a
/// scratch location where the working directory happens to be.
fn harness_root(cwd: &Path) -> anyhow::Result<PathBuf> {
    for ancestor in cwd.ancestors() {
        if ancestor.file_name().and_then(|name| name.to_str()) == Some(".devboard") {
            return Ok(ancestor.to_path_buf());
        }
        let harness = ancestor.join(".devboard");
        if harness.is_dir() {
            return Ok(harness);
        }
    }
    anyhow::bail!(
        "no .devboard harness directory at or above {}",
        cwd.display()
    )
}

/// The harness directory's scratch root: always `<harness>/.test-tmp`, so a
/// benchmark run never writes scratch state inside the harness tree itself.
fn scratch_root(cwd: &Path) -> anyhow::Result<PathBuf> {
    Ok(harness_root(cwd)?.join(".test-tmp"))
}

fn scratch(label: &str) -> anyhow::Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let root =
        scratch_root(&cwd)?.join(format!("bench-cpu-{label}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    Ok(root)
}

fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}

/// A scratch host every background family accepts: a checkout with an origin,
/// one commit on `main`, and a harness directory, a goal file, and an ADR
/// directory.
fn fixture(repo: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(repo.join(".devboard/prompts"))?;
    std::fs::create_dir_all(repo.join("adrs"))?;
    write(&repo.join("README.md"), "# Bench fixture\n")?;
    write(&repo.join("GOAL.md"), "# Bench goal\n")?;
    write(
        &repo.join("src/order.ts"),
        "export function orderTotal(): number {\n  return 0;\n}\n",
    )?;
    for name in [
        "discover-sheet.md",
        "discover-standalone.md",
        "pr-style.md",
        "devboard-collect-pr-knowledge.md",
        "discover-testing-strategy.md",
        "discover-naming-conventions.md",
        "discover-coding-conventions.md",
        "discover-architecture-boundaries.md",
        "discover-glossary.md",
    ] {
        write(
            &repo.join(".devboard/prompts").join(name),
            "Fixture prompt.\n",
        )?;
    }
    let mut git = Command::new("git");
    git.arg("init")
        .arg("--quiet")
        .arg("--initial-branch=main")
        .arg(repo);
    git.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = git.status();
    let mut remote = Command::new("git");
    remote
        .arg("-C")
        .arg(repo)
        .args(["remote", "add", "origin"])
        .arg("http://127.0.0.1:1/devboard-fixture/fixture.git");
    remote
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = remote.status();
    // Deploy on main refuses a checkout whose `main` names no commit, so the
    // fixture records one and the worker watches a branch instead of exiting.
    let mut commit = Command::new("git");
    commit
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=Bench"])
        .args(["-c", "user.email=bench@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(["commit", "--allow-empty", "--quiet", "-m", "fixture"]);
    commit
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !commit.status()?.success() {
        anyhow::bail!("the fixture checkout could not record its main commit");
    }
    Ok(())
}

/// One run record's status and recorded worker pid.
fn seed_run(
    repo: &Path,
    directory: &Path,
    id: &str,
    status: &str,
    worker_pid: u32,
    activity: usize,
) -> anyhow::Result<()> {
    let record = json!({
        "version": 1,
        "runId": id,
        "repo": "fixture",
        "status": status,
        "argv": ["omp", "worker", "issues"],
        "cwd": repo.display().to_string(),
        "workerPid": worker_pid,
        "startTicks": crate::supervision::start_ticks(worker_pid),
        "startedAt": "2026-11-10T00:00:00.000Z",
        "finishedAt": if status == "running" { Value::Null } else { json!("2026-11-10T00:05:00.000Z") },
        "issues": [{
            "number": 1,
            "title": "Fixture issue",
            "url": "http://127.0.0.1:1/devboard-fixture/fixture/issues/1",
            "createdAt": "2026-11-10T00:00:00.000Z",
            "labels": []
        }],
        "harnessVersion": "1.0.0",
    });
    write(
        &directory.join("run.json"),
        &format!("{}\n", crate::jsjson::stringify(&record)),
    )?;
    let lines: Vec<String> = (0..activity)
        .map(|index| format!("worker line {index}"))
        .collect();
    write(
        &directory.join("activity.json"),
        &format!("{}\n", crate::jsjson::stringify(&json!(lines))),
    )?;
    Ok(())
}

/// The collection the runs-view dashboard holds: finished records, orphaned
/// `running` records whose worker died, and exactly one live run.
fn seed_runs(repo: &Path, state: &Path) -> anyhow::Result<()> {
    let runs = state
        .join("issues")
        .join(crate::journal::repo_key(repo))
        .join("runs");
    std::fs::create_dir_all(&runs)?;
    for index in 0..150 {
        let status = match index % 3 {
            0 => "succeeded",
            1 => "stopped",
            _ => "failed",
        };
        seed_run(
            repo,
            &runs.join(format!("2026-11-0{}T00-00-{index:02}Z", 1 + index % 9)),
            &format!("finished-{index}"),
            status,
            999_999,
            8,
        )?;
    }
    for index in 0..50 {
        seed_run(
            repo,
            &runs.join(format!("2026-11-0{}T01-00-{index:02}Z", 1 + index % 9)),
            &format!("orphan-{index}"),
            "running",
            999_998,
            8,
        )?;
    }
    seed_run(
        repo,
        &runs.join("2026-11-10T02-00-00Z"),
        "live-run",
        "running",
        std::process::id(),
        8,
    )?;
    Ok(())
}

/// One scratch dashboard.
struct Scratch {
    child: Child,
    port: u16,
}

impl Scratch {
    fn start(repo: &Path, state: &Path, root: &Path) -> anyhow::Result<Self> {
        let binary = std::env::current_exe()?;
        // The fixture is its own release source. The empty directory answers a
        // check as a release still being written, so no published artifact
        // installs a newer binary and replaces the process this window samples.
        let releases = root.join("releases");
        std::fs::create_dir_all(&releases)?;
        let log = root.join("dashboard.log");
        let output = std::fs::File::create(&log)?;
        let child = Command::new(&binary)
            .arg("serve")
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", std::env::var("HOME").unwrap_or_default())
            .env("HOST", "127.0.0.1")
            .env("PORT", "0")
            .env("ADRS_DIR", repo.join("adrs"))
            .env("REPO_DIR", repo)
            .env("GOAL_FILE", repo.join("GOAL.md"))
            .env("STATE_DIR", state)
            .env("AGENT_COMMAND", "true")
            .env("DEVBOARD_UPDATE_INTERVAL_MS", "3600000")
            .env("DEVBOARD_SOURCE_REFRESH_INTERVAL_MS", "3600000")
            .env("DEVBOARD_RELEASE_URL", &releases)
            .env("DEVBOARD_OPENCODE_GO_USAGE_BASE_URL", "http://127.0.0.1:1")
            // A caller that asked for a request log reads the scratch
            // dashboard's requests too; an empty value writes nothing.
            .env(
                "DEVBOARD_ACCESS_LOG",
                std::env::var_os("DEVBOARD_ACCESS_LOG").unwrap_or_default(),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::from(output.try_clone()?))
            .stderr(Stdio::from(output))
            .spawn()?;
        let port = read_port(&log, Duration::from_secs(30))?;
        Ok(Self { child, port })
    }

    fn sample(&self) -> anyhow::Result<ProcSample> {
        let state = proc_state(self.child.id())?;
        if matches!(state.as_deref(), None | Some("Z") | Some("X")) {
            anyhow::bail!("the scratch dashboard exited before its measurement window");
        }
        sample_proc(self.child.id())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One directly started family worker.
struct WorkerProcess {
    family: &'static str,
    child: Child,
}

impl WorkerProcess {
    fn sample(&self) -> anyhow::Result<ProcSample> {
        self.require_live()?;
        sample_proc(self.child.id())
    }

    /// Fails the measurement when a family exited before its window.
    fn require_live(&self) -> anyhow::Result<()> {
        let state = proc_state(self.child.id())?;
        if matches!(state.as_deref(), None | Some("Z") | Some("X")) {
            anyhow::bail!(
                "the {} worker exited before its measurement window",
                self.family
            );
        }
        Ok(())
    }
}

impl Drop for WorkerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The families `all-workers` starts on one checkout, and the gated-off families
/// it reports instead.
///
/// No fixture shape starts every family: the Release Train runs only in the
/// harness source checkout and Deploy on main only on a host project, so the
/// scenario selects by the same verdict the `worker` command refuses with. A
/// refused family would exit 2 before its measurement window, so it is reported
/// with that refusal line and never started.
fn select_families(repo: &Path) -> (Vec<&'static str>, Vec<(&'static str, String)>) {
    let mut selected = Vec::new();
    let mut skipped = Vec::new();
    for family in crate::workers::FAMILIES {
        match crate::project_kind::refusal(
            family,
            crate::project_kind::gate_for_family(family),
            repo,
        ) {
            None => selected.push(family),
            Some(refusal) => skipped.push((family, refusal)),
        }
    }
    (selected, skipped)
}

fn start_workers(
    repo: &Path,
    state: &Path,
    root: &Path,
) -> anyhow::Result<(Vec<WorkerProcess>, Vec<Value>)> {
    let binary = std::env::current_exe()?;
    let watchdog = repo.join(".devboard/.tmp/watchdog");
    seed_idle_watchdog(&watchdog)?;
    let (families, skipped) = select_families(repo);
    let mut workers = Vec::new();
    for family in families {
        let log = std::fs::File::create(root.join(format!("worker-{family}.log")))?;
        let mut command = Command::new(&binary);
        command
            .args(["worker", family, "--repo"])
            .arg(repo)
            .arg("--state-dir")
            .arg(if family == "watchdog" {
                &watchdog
            } else {
                state
            });
        if family == "watchdog" {
            command.arg("--owner-state-dir").arg(state);
        }
        if SYNCED_FAMILIES.contains(&family) {
            // The measurement window is the idle steady state: the family's
            // next due sync is an hour out, so the window holds no due work.
            command.args(["--sync", "3600000"]);
        }
        let child = command
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", std::env::var("HOME").unwrap_or_default())
            .env("REPO_DIR", repo)
            .env("STATE_DIR", state)
            .env("ADRS_DIR", repo.join("adrs"))
            .env("GOAL_FILE", repo.join("GOAL.md"))
            .env("AGENT_COMMAND", "true")
            .env("DESIGN_CADENCE_MS", "3600000")
            .env("DEAD_CODE_CADENCE_MS", "3600000")
            .env("SINGLE_RESPONSIBILITY_CADENCE_MS", "3600000")
            .env("CONSISTENT_NAMING_CADENCE_MS", "3600000")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log))
            .spawn()?;
        workers.push(WorkerProcess { family, child });
    }
    let skipped = skipped
        .into_iter()
        .map(|(family, refusal)| json!({ "family": family, "refusal": refusal }))
        .collect();
    Ok((workers, skipped))
}

/// A watchdog that is idle from its first tick: the previous run is now and
/// its next is an hour out, so the window holds no due cycle.
fn seed_idle_watchdog(directory: &Path) -> anyhow::Result<()> {
    write(
        &directory.join("settings.json"),
        &format!(
            "{}\n",
            crate::jsjson::stringify(&json!({
                "intervalMinutes": 60,
                "maxPerHour": 10,
                "maxPending": 5,
            }))
        ),
    )?;
    let now = time::OffsetDateTime::now_utc();
    let later = now + time::Duration::hours(1);
    let format = time::format_description::well_known::Rfc3339;
    let format_now = || now.format(&format).unwrap_or_default();
    let pid = std::process::id();
    let worker = json!({
        "version": 1,
        "pid": pid,
        // The identity the liveness rule compares: the kernel start tick of the
        // process this record names, so the record reads live while it runs and
        // never survives a recycled pid.
        "startTicks": crate::supervision::start_ticks(pid),
        "startedAt": format_now(),
        "root": directory.parent().map(|path| path.display().to_string()).unwrap_or_default(),
        "stateDir": directory.display().to_string(),
        // A worker idle between cycles is still serving its family, which is
        // what the published lifecycle says.
        "lifecycle": "running",
        "enabled": true,
        "harnessVersion": "bench",
        "argv": [],
        "lastRunAt": format_now(),
        "nextRunAt": later.format(&format).unwrap_or_default(),
        "lastError": null,
        "notice": null,
        "updatedAt": format_now(),
    });
    write(
        &directory.join("workers").join("bench").join("worker.json"),
        &format!("{}\n", crate::jsjson::stringify(&worker)),
    )?;
    Ok(())
}

fn read_port(log: &Path, timeout: Duration) -> anyhow::Result<u16> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(text) = std::fs::read_to_string(log) {
            if let Some(index) = text.rfind("127.0.0.1:") {
                let rest = &text[index + "127.0.0.1:".len()..];
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(port) = digits.parse::<u16>() {
                    return Ok(port);
                }
            }
        }
        if Instant::now() >= deadline {
            anyhow::bail!("the scratch dashboard never reported its port");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

async fn wait_ready(base: &str, timeout: Duration) -> anyhow::Result<()> {
    let client = reqwest::Client::new();
    let deadline = Instant::now() + timeout;
    loop {
        let ready = client
            .get(format!("{base}/ready"))
            .send()
            .await
            .map(|response| response.status().is_success())
            .unwrap_or(false);
        if ready {
            return Ok(());
        }
        if Instant::now() >= deadline {
            anyhow::bail!("the scratch dashboard never became ready");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// One process sample: rchar and the user plus system CPU ticks.
#[derive(Clone, Copy)]
struct ProcSample {
    pid: u32,
    rchar: u64,
    ticks: u64,
}

struct Delta {
    cpu_percent: f64,
    read_bytes_per_second: f64,
}

fn sample_proc(pid: u32) -> anyhow::Result<ProcSample> {
    let io = std::fs::read_to_string(format!("/proc/{pid}/io"))?;
    let rchar = field(&io, "rchar:").unwrap_or(0);
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let ticks = stat_ticks(&stat).unwrap_or(0);
    Ok(ProcSample { pid, rchar, ticks })
}

fn field(text: &str, name: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(name))
        .and_then(|value| value.trim().parse().ok())
}

/// The CPU ticks a `/proc/<pid>/stat` line reports, after the parenthesized
/// command name (which may itself contain spaces).
fn stat_ticks(stat: &str) -> Option<u64> {
    let close = stat.rfind(')')?;
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // utime and stime are fields 14 and 15 of the whole line: 11 and 12
    // after the command name.
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

fn proc_state(pid: u32) -> anyhow::Result<Option<String>> {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return Ok(None);
    };
    let close = stat
        .rfind(')')
        .ok_or_else(|| anyhow::anyhow!("a stat line"))?;
    Ok(stat[close + 1..]
        .split_whitespace()
        .next()
        .map(str::to_string))
}

fn delta(before: &ProcSample, after: &ProcSample, seconds: f64) -> Delta {
    let _ = (before.pid, after.pid);
    let ticks = after.ticks.saturating_sub(before.ticks) as f64;
    let bytes = after.rchar.saturating_sub(before.rchar) as f64;
    Delta {
        // One clock tick is ten milliseconds: a full core spends 100 ticks a
        // second, so ticks per second is the percentage of one core.
        cpu_percent: round2(ticks / seconds),
        read_bytes_per_second: round2(bytes / seconds),
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Writes the report to stdout: JSON when asked, one line per figure when not.
pub fn print(result: &Value, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(result).unwrap_or_default()
        );
        return;
    }
    let mut out = std::io::stdout();
    let _ = writeln!(
        out,
        "{}: cpu {:.2}%  reads {:.0} B/s",
        result["scenario"].as_str().unwrap_or("scenario"),
        result["cpuPercent"].as_f64().unwrap_or(0.0),
        result["readBytesPerSecond"].as_f64().unwrap_or(0.0),
    );
    if let Some(workers) = result["workers"].as_array() {
        for worker in workers {
            let _ = writeln!(
                out,
                "  {}: cpu {:.2}%  reads {:.0} B/s",
                worker["family"].as_str().unwrap_or("?"),
                worker["cpuPercent"].as_f64().unwrap_or(0.0),
                worker["readBytesPerSecond"].as_f64().unwrap_or(0.0),
            );
        }
    }
    if let Some(skipped) = result["skipped"].as_array() {
        for entry in skipped {
            let _ = writeln!(
                out,
                "  skipped: {}",
                entry["refusal"].as_str().unwrap_or("")
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// A fixture checkout under the ignored scratch root: a repository holding
    /// a harness directory, and the crate directory inside that harness.
    fn fixture(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.test-tmp")
            .join(format!("bench-scratch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("repo/.devboard/crates/devboard"))
            .expect("a fixture harness");
        root
    }

    #[test]
    fn a_working_directory_resolves_to_the_harness_scratch_root() {
        let root = fixture("resolve");
        let repo = root.join("repo");
        let harness = repo.join(".devboard");
        let crate_dir = harness.join("crates/devboard");
        // The leaked `<harness>/.devboard` tree this resolver must never
        // descend into.
        std::fs::create_dir_all(harness.join(".devboard/.test-tmp")).expect("a stray harness");
        let expected = harness.join(".test-tmp");

        assert_eq!(scratch_root(&harness).expect("the harness root"), expected);
        assert_eq!(scratch_root(&repo).expect("the repository root"), expected);
        assert_eq!(
            scratch_root(&crate_dir).expect("the crate directory"),
            expected
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The seeded record is the window's only watchdog state, so it must read
    /// the way both readers read a worker's own record: parseable, and live
    /// while the pid it names still holds the start tick written beside it.
    #[test]
    fn the_seeded_watchdog_record_parses_and_reads_live() {
        let root = fixture("watchdog-record");
        let directory = root.join("repo/.devboard/.tmp/watchdog");
        seed_idle_watchdog(&directory).expect("the seeded watchdog");

        let versions = crate::workers::watchdog::worker_state_directories(&directory);
        assert_eq!(versions.len(), 1, "one published worker version");
        let state = crate::workers::watchdog::read_worker_state(&versions[0])
            .expect("the seeded record parses");
        assert_eq!(
            state.lifecycle,
            crate::workers::watchdog::AgentLifecycle::Running
        );
        assert_eq!(state.harness_version.as_deref(), Some("bench"));
        assert!(
            crate::supervision::live_identity(state.pid, state.start_ticks),
            "the seeded record names a live pid beside its kernel start tick"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The Runs view measures a collection the product accepts: every seeded
    /// record passes the Issues reader's rule, and exactly one of them names
    /// the live worker.
    #[test]
    fn the_seeded_run_records_parse_and_one_names_the_live_worker() {
        let root = fixture("run-records");
        let repo = root.join("repo");
        let state = root.join("state");
        std::fs::create_dir_all(&state).expect("a state directory");
        seed_runs(&repo, &state).expect("the seeded runs");

        let runs = state
            .join("issues")
            .join(crate::journal::repo_key(&repo))
            .join("runs");
        let mut total = 0;
        let mut live = Vec::new();
        for entry in std::fs::read_dir(&runs).expect("the runs root").flatten() {
            let record = crate::sampling::json(&entry.path().join("run.json"))
                .and_then(|value| crate::issues_mode::parse_run_value(&value))
                .expect("the Issues reader accepts the seeded record");
            total += 1;
            if record.status == "running" && record.worker_pid == std::process::id() {
                live.push(record.run_id);
            }
        }
        assert_eq!(total, 201, "150 finished, 50 orphaned, and one live run");
        assert_eq!(live, vec!["live-run".to_string()], "one seeded live run");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// No fixture shape starts every family: `all-workers` starts what the
    /// fixture's project kind accepts and reports the gated-off family with the
    /// refusal line the `worker` command answers instead of starting it.
    #[test]
    fn all_workers_selects_the_families_its_fixture_shape_accepts() {
        let root = fixture("family-selection");
        let repo = root.join("repo");

        let (selected, skipped) = select_families(&repo);
        for family in &selected {
            assert!(
                crate::project_kind::refusal(
                    family,
                    crate::project_kind::gate_for_family(family),
                    &repo
                )
                .is_none(),
                "{family} was selected on a fixture that refuses it"
            );
        }
        assert!(
            selected.contains(&"deploy-on-main"),
            "a host fixture starts the host-only family"
        );
        assert!(
            !selected.contains(&"release-train"),
            "a refused family is never started"
        );
        let release_train = skipped
            .iter()
            .find(|(family, _)| *family == "release-train")
            .expect("release-train is reported as skipped");
        assert!(
            release_train
                .1
                .starts_with("release-train: Release Train runs only in a harness source checkout"),
            "{}",
            release_train.1
        );

        write(
            &repo.join(".devboard/package.json"),
            &format!(
                "{{\"name\":\"{}\",\"version\":\"1.0.0\"}}\n",
                crate::version::HARNESS_NAME
            ),
        )
        .expect("a harness source marker");
        let (selected, skipped) = select_families(&repo);
        assert!(
            selected.contains(&"release-train"),
            "a harness source fixture starts the harness-only family"
        );
        let deploy = skipped
            .iter()
            .find(|(family, _)| *family == "deploy-on-main")
            .expect("deploy-on-main is reported as skipped");
        assert!(
            deploy
                .1
                .starts_with("deploy-on-main: Deploy on main runs only on host projects"),
            "{}",
            deploy.1
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_outside_any_harness_is_an_error() {
        let outside = Path::new("/bench-scratch-outside-any-harness");
        let error = scratch_root(outside).expect_err("no harness above the directory");
        assert!(
            error
                .to_string()
                .contains(outside.to_str().expect("a utf-8 path")),
            "{error}"
        );
    }
}
