//! Filesystem, JSON, git, hash, and time helpers the stub turns share.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

pub(super) fn path_basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// JavaScript's `String(value)` for a JSON value.
pub(super) fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub(super) fn write_text(path: &Path, text: &str) -> std::result::Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(path, text).map_err(|error| error.to_string())
}

/// The status field of a record's leading YAML frontmatter block, if it has one.
pub(super) fn frontmatter_status(source: &str) -> Option<String> {
    status_line(source).map(|(_, _, status)| status)
}

/// The byte range and value of the frontmatter `status:` line.
pub(super) fn status_line(source: &str) -> Option<(usize, usize, String)> {
    let mut offset = 0;
    let mut lines = source.split_inclusive('\n');
    let first = lines.next()?;
    let first_text = first.trim_end_matches(['\r', '\n']);
    if first_text != "---" {
        return None;
    }
    offset += first.len();
    let block_start = offset;
    for line in lines {
        let text = line.trim_end_matches(['\r', '\n']);
        if text == "---" {
            let block = &source[block_start..offset];
            let (line_start, line_end, value) = status_in_block(block)?;
            return Some((block_start + line_start, block_start + line_end, value));
        }
        offset += line.len();
    }
    None
}

pub(super) fn status_in_block(block: &str) -> Option<(usize, usize, String)> {
    let mut offset = 0;
    for line in block.split_inclusive('\n') {
        let text = line.trim_end_matches(['\r', '\n']);
        if let Some(rest) = text.strip_prefix("status:") {
            let value = rest.trim();
            if !value.is_empty() && value.chars().all(|c| c.is_ascii_lowercase()) {
                let start = offset;
                let end = offset + text.len();
                return Some((start, end, value.to_string()));
            }
        }
        offset += line.len();
    }
    None
}

pub(super) fn is_pending_status(status: &str) -> bool {
    status == "draft" || status == "proposed"
}

/// Counts pending `.md` records in one directory.
pub(super) fn pending_count(directory: &Path) -> usize {
    let Ok(entries) = fs::read_dir(directory) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".md"))
        .filter(|entry| {
            fs::read_to_string(entry.path())
                .ok()
                .and_then(|source| frontmatter_status(&source))
                .is_some_and(|status| is_pending_status(&status))
        })
        .count()
}

/// Rewrites the status field inside the frontmatter, leaving the rest of the
/// file untouched.
pub(super) fn mark_accepted(file: &str) -> std::result::Result<(), String> {
    let source = fs::read_to_string(file).map_err(|error| error.to_string())?;
    let Some((start, end, _)) = status_line(&source) else {
        return Ok(());
    };
    let mut updated = String::with_capacity(source.len());
    updated.push_str(&source[..start]);
    updated.push_str("status: accepted");
    updated.push_str(&source[end..]);
    fs::write(file, updated).map_err(|error| error.to_string())
}

pub(super) struct GitOutput {
    pub(super) code: i32,
    pub(super) stderr: String,
}

pub(super) fn git(repo: &Path, args: &[&str]) -> GitOutput {
    let output = Command::new("git").arg("-C").arg(repo).args(args).output();
    match output {
        Ok(output) => GitOutput {
            code: output.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        },
        Err(_) => GitOutput {
            code: -1,
            stderr: String::new(),
        },
    }
}

/// True when `repo` resolves to the harness's own source checkout.
/// True when `repo` is the canonical Devboard source checkout. The stub never
/// runs `git add -A` or a merge there; it would rewrite the harness itself.
pub(super) fn is_harness_checkout(repo: &Path) -> bool {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--show-toplevel"])
        .output();
    let Ok(output) = output else {
        return false;
    };
    let top = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if top.is_empty() {
        return false;
    }
    let prefix = Path::new(&top).join(".devboard");
    prefix.join("Cargo.toml").is_file() && prefix.join("crates/devboard/src").is_dir()
}

pub(super) struct FlowGitOutput {
    pub(super) code: i32,
    pub(super) stdout: String,
    pub(super) stderr: String,
}

/// One fixture git command with the identity flags the Flow fixture needs.
pub(super) fn flow_git(repo: &Path, args: &[&str]) -> FlowGitOutput {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=Flow Stub"])
        .args(["-c", "user.email=stub@example.test"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output();
    match output {
        Ok(output) => FlowGitOutput {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        },
        Err(_) => FlowGitOutput {
            code: -1,
            stdout: String::new(),
            stderr: String::new(),
        },
    }
}

/// The current UTC time in JavaScript's `toISOString` shape.
pub(super) fn iso_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs() as i64;
    let millis = now.subsec_millis();
    let days = seconds.div_euclid(86_400);
    let remainder = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        remainder / 3600,
        (remainder % 3600) / 60,
        remainder % 60
    )
}

pub(super) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (year + i64::from(month <= 2), month, day)
}

/// Writes pretty JSON with the fixture's trailing newline.
pub(super) fn write_json_file(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = fs::write(path, format!("{text}\n"));
    }
}

/// Appends one compact JSON line.
pub(super) fn append_json_line(path: &Path, value: &Value) {
    if let Ok(text) = serde_json::to_string(value) {
        append_line(path, &text);
    }
}

/// Appends one text line, creating the file when needed.
pub(super) fn append_line(path: &Path, text: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{text}");
    }
}

/// JSON lines of a Flow session file, tolerant of an absent or partial file.
pub(super) fn read_json_lines(path: &Path) -> Vec<Value> {
    let Ok(source) = fs::read_to_string(path) else {
        return Vec::new();
    };
    source
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(Value::is_object)
        .collect()
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// The lowercase hexadecimal SHA-256 digest the provider log fingerprints use.
pub(super) fn sha256_hex(value: &str) -> String {
    let mut message = value.as_bytes().to_vec();
    let bit_length = (message.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());

    let mut state = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    for chunk in message.chunks_exact(64) {
        let mut words = [0u32; 64];
        for (index, word) in words.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let s1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(s0)
                .wrapping_add(words[index - 7])
                .wrapping_add(s1);
        }
        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(choose)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(words[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

/// Serializes the stub's own tracker and merge writes across lane processes.
pub(super) fn with_lock<T>(lock_path: &Path, action: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    loop {
        match fs::create_dir(lock_path) {
            Ok(()) => break,
            Err(_) => {
                if started.elapsed() > Duration::from_secs(10) {
                    let _ = fs::remove_dir_all(lock_path);
                    continue;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    let outcome = action();
    let _ = fs::remove_dir_all(lock_path);
    outcome
}

/// Lexically normalizes a path without touching the filesystem.
pub(super) fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}
