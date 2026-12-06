/**
 * Runs the Rust workspace suite with one test binary per available core.
 *
 * `cargo test --workspace` builds every test binary and then runs them one at
 * a time, leaving the host idle between binaries. This runner builds the same
 * set, runs up to `availableParallelism()` of them at once, and prints one
 * summary for the whole suite. The concurrency is derived from the host on
 * every run, so the same entry point is correct on any machine.
 *
 * `DEVBOARD_TEST_CONCURRENCY` caps that number. A forge runner that admits
 * several jobs at once shares one host, and a suite that takes every core
 * starves the wall-clock waits in every other suite, so the CI job names the
 * share it may take. An unset or unusable value keeps the host-derived count.
 *
 * The doc tests keep their own cargo invocation; they are not test binaries
 * and produce no per-binary concurrency to raise.
 *
 * A target tree that leaves while the suite runs — a host cache sweep, a
 * stray reclamation — surfaces far from its cause: cargo creates a unit's
 * fingerprint directory once and never recreates it, and a test binary that
 * is already gone cannot spawn. That attempt ran no test, so the whole suite
 * is retried once, the same rule `devboard release-suite` applies.
 *
 * A working tree that changes while the suite runs is the other half of the
 * same problem: every test that compares bytes compiled into its binary with
 * bytes it reads from the checkout — the shipped prompts, the contract corpus,
 * the `.omp` mirror — reports a divergence the source never had, because the
 * two sides name different revisions. A commit or a checkout landing in the
 * middle of a run therefore retries the whole suite once too, so the readings
 * it reports belong to one tree.
 *
 * Every child is bounded as well. A child that never finishes used to leave
 * this runner waiting forever, so the forge's `devboard-ci.yml` run stayed in
 * progress past every gate bound: the Release Train refused each attempt with
 * that run named and the release line never moved. A child that outlives
 * `DEVBOARD_TEST_TIMEOUT_SECS` is killed with its process group (a cargo
 * build starts rustc children) and reported as a failed binary, so the run
 * settles into a failure the gate can see and re-run.
 */
import { spawn, spawnSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { join } from "node:path";

const cores = Math.max(1, availableParallelism());
const declared = Number.parseInt(process.env.DEVBOARD_TEST_CONCURRENCY ?? "", 10);
const concurrency =
  Number.isFinite(declared) && declared > 0
    ? Math.min(cores, declared)
    : cores;
const timings_path = process.env.CARGO_TARGET_DIR
  ? join(process.env.CARGO_TARGET_DIR, "devboard-suite-timings.json")
  : null;
const cargo = process.env.CARGO ?? "cargo";

/// How long one child may run. The whole suite normally settles in minutes,
/// so a child still running after this bound is wedged. The gate that waits
/// for the forge's run refuses it after 1800 s; half of that lets a hung
/// child settle the job inside one gate bound instead of past every one.
const declared_timeout = Number.parseInt(
  process.env.DEVBOARD_TEST_TIMEOUT_SECS ?? "",
  10,
);
const TIMEOUT_MS =
  (Number.isFinite(declared_timeout) && declared_timeout > 0
    ? declared_timeout
    : 900) * 1000;

/// What a target tree that left under the suite leaves behind.
const VANISHED_TREE = [
  /posix_spawn '[^']*target\/debug\/deps\//,
  /could not parse\/generate dep info at: [^\n]*\.fingerprint\//,
  /failed to write [^\n]*\.fingerprint\//,
];

let vanished = false;

/// True when the checkout the suite reads moved under it: a different commit,
/// or a different set of tracked changes.
let moved = false;

function noteRun(text) {
  if (VANISHED_TREE.some((marker) => marker.test(text))) vanished = true;
}

/// The tree a suite proves: the checked-out commit and its tracked changes.
///
/// A test that compares compiled bytes with bytes on disk reads one revision
/// only while this identity holds. `git` may be absent (a source archive) and
/// then there is no identity to compare, so the check is skipped rather than
/// failing the run.
function treeIdentity() {
  const read = (args) => {
    try {
      const result = spawnSync("git", args, { encoding: "utf8" });
      return result.status === 0 ? result.stdout.trim() : null;
    } catch {
      return null;
    }
  };
  const head = read(["rev-parse", "HEAD"]);
  const status = read(["status", "--porcelain", "--untracked-files=no"]);
  if (head === null || status === null) return null;
  return { head, status };
}

/// Kills a child and everything it started. The child leads its own process
/// group, so a cargo build's rustc children die with it instead of holding
/// the target directory the suite must reuse.
function killTree(child) {
  try {
    if (process.platform === "win32") child.kill("SIGKILL");
    else process.kill(-child.pid, "SIGKILL");
  } catch {
    child.kill("SIGKILL");
  }
}

function run(command, args) {
  return new Promise((resolve) => {
    const child = spawn(command, args, {
      stdio: ["ignore", "pipe", "pipe"],
      env: process.env,
      detached: process.platform !== "win32",
    });
    let stdout = "";
    let stderr = "";
    let settled = false;
    // The bound resolves the run itself: a child that was removed under the
    // suite can exit without this process ever being told, and waiting for
    // that event is what left the forge's run in progress forever.
    const finish = (result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(result);
    };
    const timer = setTimeout(() => {
      killTree(child);
      // What the child printed before it wedged still names a vanished tree.
      noteRun(stdout);
      noteRun(stderr);
      const reason =
        `test-workspace: ${command} ${args.join(" ")} did not finish within ` +
        `${TIMEOUT_MS / 1000}s; its process group was killed`;
      finish({
        code: 1,
        stdout,
        stderr: `${stderr}${stderr && !stderr.endsWith("\n") ? "\n" : ""}${reason}\n`,
      });
    }, TIMEOUT_MS);
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", (error) => {
      noteRun(`${stdout}${stderr}${error.message}`);
      finish({ code: 1, stdout, stderr: `${stderr}${error.message}` });
    });
    child.on("close", (code) => {
      noteRun(stdout);
      noteRun(stderr);
      finish({ code: code ?? 1, stdout, stderr });
    });
  });
}

function buildDiagnostics(stdout) {
  for (const line of stdout.split("\n")) {
    if (!line.trim()) continue;
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      process.stdout.write(`${line}\n`);
      continue;
    }
    if (message.reason === "compiler-message" && message.message?.rendered) {
      process.stdout.write(message.message.rendered);
    }
  }
}

function testBinaries(stdout) {
  const executables = [];
  const seen = new Set();
  for (const line of stdout.split("\n")) {
    if (!line.trim()) continue;
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      continue;
    }
    if (message.reason !== "compiler-artifact") continue;
    if (!message.profile?.test) continue;
    if (!message.executable) continue;
    if (seen.has(message.executable)) continue;
    seen.add(message.executable);
    executables.push(message.executable);
  }
  return executables;
}

function targetName(executable) {
  return executable.split("/").pop().replace(/-[0-9a-f]{16}$/, "");
}

function storedTimings() {
  if (timings_path === null) return {};
  try {
    const parsed = JSON.parse(readFileSync(timings_path, "utf8"));
    return parsed !== null && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

function threadsFor(pending) {
  return pending < concurrency
    ? Math.max(1, Math.floor(concurrency / pending))
    : 1;
}

async function main() {
  console.log(`concurrency: ${concurrency}`);
  const before = treeIdentity();

  const build = await run(cargo, ["test", "--workspace", "--no-run", "--message-format=json"]);
  if (build.code !== 0) {
    buildDiagnostics(build.stdout);
    process.stderr.write(build.stderr);
    return build.code;
  }
  const executables = testBinaries(build.stdout);
  if (executables.length === 0) {
    console.error("test-workspace: cargo produced no test binary");
    return 1;
  }

  const stored = storedTimings();
  const expected = (executable) => {
    const remembered = Number(stored[targetName(executable)]);
    return Number.isFinite(remembered) ? remembered : 0;
  };
  executables.sort((a, b) => expected(a) - expected(b));
  const durations = {};

  let next = 0;
  let active = 0;
  const wakeups = [];
  const totals = { passed: 0, failed: 0, ignored: 0 };
  const failedBinaries = [];

  async function worker() {
    for (;;) {
      const pending = executables.length - next;
      if (pending <= 0) return;
      const threads = threadsFor(pending);
      const lanes = Math.max(1, Math.floor(concurrency / threads));
      if (active >= lanes) {
        await new Promise((resolve) => wakeups.push(resolve));
        continue;
      }
      const executable = executables[next++];
      active += 1;
      const name = executable.split("/").pop();
      // A child that never finishes is killed by its bound and named here;
      // its own output appears only once it settles.
      console.log(`test-workspace: running ${name}`);
      const began = Date.now();
      const result = await run(executable, [`--test-threads=${threads}`]);
      durations[targetName(executable)] = Date.now() - began;
      process.stdout.write(result.stdout);
      if (result.stderr) process.stdout.write(result.stderr);
      for (const line of result.stdout.split("\n")) {
        const match = line.match(/test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored/);
        if (!match) continue;
        totals.passed += Number(match[1]);
        totals.failed += Number(match[2]);
        totals.ignored += Number(match[3]);
      }
      if (result.code !== 0) {
        failedBinaries.push(name);
        // A binary the build named and the tree no longer holds is the
        // vanished tree, even when nothing it printed carried a marker.
        if (!existsSync(executable)) vanished = true;
      }
      active -= 1;
      for (const wake of wakeups.splice(0)) wake();
    }
  }

  const pool = Array.from({ length: concurrency }, () => worker());
  await Promise.all(pool);
  if (timings_path !== null) {
    try {
      writeFileSync(timings_path, `${JSON.stringify(durations)}\n`);
    } catch {
      console.log(`test-workspace: no timings written to ${timings_path}`);
    }
  }

  const doc = await run(cargo, ["test", "--workspace", "--doc"]);
  process.stdout.write(doc.stdout);
  process.stderr.write(doc.stderr);

  const after = treeIdentity();
  if (
    before !== null &&
    after !== null &&
    (before.head !== after.head || before.status !== after.status)
  ) {
    moved = true;
    console.log(
      `test-workspace: the tree moved under the suite, ${before.head} -> ${after.head}`,
    );
  }

  console.log(
    `test-workspace: ${executables.length} test binaries, concurrency ${concurrency}, ` +
      `${totals.passed} passed, ${totals.failed} failed, ${totals.ignored} ignored`,
  );
  if (failedBinaries.length > 0) {
    console.log(`test-workspace: failing binaries: ${failedBinaries.join(", ")}`);
  }
  if (doc.code !== 0) console.log("test-workspace: the doc tests failed");
  const clean = totals.failed === 0 && failedBinaries.length === 0 && doc.code === 0;
  return clean ? 0 : 1;
}

const first = await main();
if (first === 0 || !(vanished || moved)) {
  process.exitCode = first;
} else {
  const cause = vanished
    ? "the build tree vanished under the suite"
    : "the tree moved under the suite";
  console.error(`test-workspace: ${cause}; retrying it whole`);
  vanished = false;
  moved = false;
  process.exitCode = await main();
}
