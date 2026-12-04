//! Git's diff and status text, decoded for the Flow decisions.
//!
//! One module owns this decoding: the tracked diff chunks, the untracked-file
//! diffs the watcher builds itself, and the porcelain status records. It reads
//! git text and the worktree only, and knows nothing about the Flow session or
//! the forge.

use std::path::Path;

use crate::flow_mode::FlowFile;

/// Bound on the text the watcher keeps for one untracked file.
pub const UNTRACKED_BODY_MAX_BYTES: u64 = 1_048_576;

/// A diff without the volatile index line and trailing spaces.
pub fn normalize_diff(diff: &str) -> String {
    diff.replace("\r\n", "\n")
        .split('\n')
        .filter(|line| !line.starts_with("index "))
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n")
}

fn count_diff_lines(chunk: &str) -> (u64, u64) {
    let mut insertions = 0;
    let mut deletions = 0;
    for line in chunk.split('\n') {
        if line.starts_with('+') && !line.starts_with("+++") {
            insertions += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            deletions += 1;
        }
    }
    (insertions, deletions)
}

/// Decodes one path token of a `diff --git` header.
fn unquote_git_path(token: &str) -> String {
    if token.len() < 2 || !token.starts_with('"') || !token.ends_with('"') {
        return token.to_string();
    }
    let end = token.len() - 1;
    let mut bytes: Vec<u8> = Vec::new();
    let escapes: [(char, u8); 9] = [
        ('a', 7),
        ('b', 8),
        ('f', 12),
        ('n', 10),
        ('r', 13),
        ('t', 9),
        ('v', 11),
        ('"', 34),
        ('\\', 92),
    ];
    let chars: Vec<char> = token.chars().collect();
    let mut index = 1;
    while index < end {
        let character = chars[index];
        if character != '\\' {
            let mut buffer = [0u8; 4];
            bytes.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            index += 1;
            continue;
        }
        let Some(next) = chars.get(index + 1).copied() else {
            bytes.push(92);
            break;
        };
        if let Some((_, byte)) = escapes.iter().find(|(name, _)| *name == next) {
            bytes.push(*byte);
            index += 2;
            continue;
        }
        if ('0'..='7').contains(&next) {
            let mut octal = String::new();
            let mut cursor = index + 1;
            while cursor < end && octal.len() < 3 {
                let candidate = chars[cursor];
                if !('0'..='7').contains(&candidate) {
                    break;
                }
                octal.push(candidate);
                cursor += 1;
            }
            let value = u32::from_str_radix(&octal, 8).unwrap_or(0);
            bytes.push(value as u8);
            index += 1 + octal.len();
            continue;
        }
        bytes.push(92);
        index += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The two paths of a `diff --git` header, without the `a/` and `b/` prefixes.
fn diff_header_paths(rest: &str) -> Option<(String, String)> {
    let chars: Vec<char> = rest.chars().collect();
    if rest.starts_with('"') {
        let mut index = 1;
        while index < chars.len() && chars[index] != '"' {
            index += if chars[index] == '\\' { 2 } else { 1 };
        }
        if chars.get(index) != Some(&'"') || chars.get(index + 1) != Some(&' ') {
            return None;
        }
        let first = unquote_git_path(&chars[..index + 1].iter().collect::<String>());
        let second = unquote_git_path(&chars[index + 2..].iter().collect::<String>());
        if !first.starts_with("a/") || !second.starts_with("b/") {
            return None;
        }
        return Some((first[2..].to_string(), second[2..].to_string()));
    }
    if !rest.starts_with("a/") {
        return None;
    }
    // Git quotes a path only for the characters it must escape, never for a
    // space, so an unquoted path may itself carry the ` b/` that separates the
    // header's two paths. Every such boundary yields a syntactically valid
    // pair, so the split is chosen among them: a change that renames nothing
    // names the same path on both sides, which identifies its boundary exactly,
    // and a rename keeps the pair whose paths are closest in length.
    let mut best: Option<(String, String)> = None;
    let mut best_skew = usize::MAX;
    for (separator, _) in rest.match_indices(" b/") {
        if separator < 2 {
            continue;
        }
        let first = &rest[2..separator];
        let second = &rest[separator + 3..];
        if first.is_empty() || second.is_empty() {
            continue;
        }
        if first == second {
            return Some((first.to_string(), second.to_string()));
        }
        let skew = first.len().abs_diff(second.len());
        if skew < best_skew {
            best_skew = skew;
            best = Some((first.to_string(), second.to_string()));
        }
    }
    best
}

/// Splits one `git diff` result into per-path chunks.
pub fn split_diff_files(text: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut current: Option<String> = None;
    let mut lines: Vec<String> = Vec::new();
    let flush = |current: &mut Option<String>,
                 lines: &mut Vec<String>,
                 files: &mut Vec<(String, String)>| {
        if let Some(path) = current.take() {
            files.push((path, lines.join("\n").trim_end_matches('\n').to_string()));
        }
        lines.clear();
    };
    for line in text.split('\n') {
        if !line.starts_with("diff --git ") {
            if current.is_some() {
                lines.push(line.to_string());
            }
            continue;
        }
        // A file head always ends the previous chunk, so an unreadable header
        // can never fold its body into another file's diff.
        flush(&mut current, &mut lines, &mut files);
        let Some((_, second)) = diff_header_paths(&line["diff --git ".len()..]) else {
            continue;
        };
        current = Some(second);
        lines.push(line.to_string());
    }
    flush(&mut current, &mut lines, &mut files);
    files
}

fn file_status(chunk: &str) -> &'static str {
    if chunk.lines().any(|line| line.starts_with("new file mode ")) {
        return "added";
    }
    if chunk
        .lines()
        .any(|line| line.starts_with("deleted file mode "))
    {
        return "deleted";
    }
    if chunk.lines().any(|line| line.starts_with("rename from ")) {
        return "renamed";
    }
    "modified"
}

/// The tracked files one `git diff` result touches, with per-file counts.
pub fn diff_files(text: &str) -> Vec<FlowFile> {
    split_diff_files(text)
        .into_iter()
        .map(|(path, chunk)| {
            let (insertions, deletions) = count_diff_lines(&chunk);
            FlowFile {
                path,
                status: file_status(&chunk).to_string(),
                insertions,
                deletions,
                diff: chunk,
                omitted: None,
            }
        })
        .collect()
}

/// The files one commit changed, decoded from `git show --format=`.
///
/// A binary file's body is metadata, not a hunk: the view keeps the file, its
/// status, and its path, and marks the body omitted so no renderer receives a
/// diff it cannot draw.
pub fn commit_diff_files(text: &str) -> Vec<FlowFile> {
    diff_files(text)
        .into_iter()
        .map(|mut file| {
            if is_binary_diff(&file.diff) {
                file.insertions = 0;
                file.deletions = 0;
                file.diff = String::new();
                file.omitted = Some("binary".to_string());
            }
            file
        })
        .collect()
}

fn is_binary_diff(chunk: &str) -> bool {
    chunk.lines().any(|line| {
        (line.starts_with("Binary files ") && line.ends_with(" differ"))
            || line == "GIT binary patch"
    })
}

/// One new file's unified diff, built rather than shelled out to git.
fn untracked_diff(path: &str, content: &str, mode: &str) -> String {
    let header = [
        format!("diff --git a/{path} b/{path}"),
        format!("new file mode {mode}"),
        "--- /dev/null".to_string(),
        format!("+++ b/{path}"),
    ];
    if content.is_empty() {
        return header.join("\n");
    }
    let mut lines: Vec<&str> = content.split('\n').collect();
    if lines.len() > 1 && lines.last() == Some(&"") {
        lines.pop();
    }
    let mut body = vec![format!("@@ -0,0 +1,{} @@", lines.len())];
    body.extend(lines.into_iter().map(|line| format!("+{line}")));
    let mut all: Vec<String> = header.into();
    all.extend(body);
    all.join("\n")
}

fn omitted_file(path: &str, omitted: &str) -> FlowFile {
    FlowFile {
        path: path.to_string(),
        status: "added".to_string(),
        insertions: 0,
        deletions: 0,
        diff: String::new(),
        omitted: Some(omitted.to_string()),
    }
}

fn added_file(path: &str, diff: String) -> FlowFile {
    let (insertions, deletions) = count_diff_lines(&diff);
    FlowFile {
        path: path.to_string(),
        status: "added".to_string(),
        insertions,
        deletions,
        diff,
        omitted: None,
    }
}

/// One untracked file as a bounded [`FlowFile`].
pub fn untracked_file(worktree: &Path, path: &str) -> Option<FlowFile> {
    let absolute = worktree.join(path);
    let stats = std::fs::symlink_metadata(&absolute).ok()?;
    if stats.file_type().is_symlink() {
        let Ok(target) = std::fs::read_link(&absolute) else {
            return Some(omitted_file(path, "unreadable"));
        };
        let target = target.to_string_lossy().into_owned();
        if target.len() as u64 > UNTRACKED_BODY_MAX_BYTES {
            return Some(omitted_file(path, "large"));
        }
        return Some(added_file(path, untracked_diff(path, &target, "120000")));
    }
    if !stats.is_file() {
        return None;
    }
    if stats.len() > UNTRACKED_BODY_MAX_BYTES {
        return Some(omitted_file(path, "large"));
    }
    let bytes = std::fs::read(&absolute).ok()?;
    // The file may have grown between the stat and the read.
    if bytes.len() as u64 > UNTRACKED_BODY_MAX_BYTES {
        return Some(omitted_file(path, "large"));
    }
    if bytes.contains(&0) {
        return Some(omitted_file(path, "binary"));
    }
    let content = String::from_utf8_lossy(&bytes).into_owned();
    Some(added_file(path, untracked_diff(path, &content, "100644")))
}

/// Parses `git status --porcelain=v1 -z`.
pub fn parse_status_z(text: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = text.split('\0').collect();
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < parts.len() {
        let part = parts[index];
        index += 1;
        if part.chars().count() < 4 {
            continue;
        }
        let code: String = part.chars().take(2).collect();
        let path: String = part.chars().skip(3).collect();
        if code == "??" {
            entries.push(("untracked".to_string(), path));
            continue;
        }
        if code.starts_with('R') || code.starts_with('C') {
            // The source path follows as its own NUL-terminated field.
            index += 1;
            entries.push(("renamed".to_string(), path));
            continue;
        }
        if code.contains('D') {
            entries.push(("deleted".to_string(), path));
            continue;
        }
        if code.contains('A') {
            entries.push(("added".to_string(), path));
            continue;
        }
        entries.push(("modified".to_string(), path));
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_splits_into_per_file_chunks() {
        let text = "diff --git a/src/a.txt b/src/a.txt\nnew file mode 100644\n--- /dev/null\n+++ b/src/a.txt\n@@ -0,0 +1,2 @@\n+one\n+two\n";
        let files = diff_files(text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "src/a.txt");
        assert_eq!(files[0].status, "added");
        assert_eq!(files[0].insertions, 2);
        assert_eq!(files[0].deletions, 0);
    }

    #[test]
    fn a_quoted_header_path_is_decoded() {
        let text = "diff --git \"a/caf\\303\\251.txt\" \"b/caf\\303\\251.txt\"\n--- a/caf\\303\\251.txt\n+++ b/caf\\303\\251.txt\n@@ -1 +1 @@\n-old\n+new\n";
        let files = diff_files(text);
        assert_eq!(files[0].path, "café.txt");
    }

    #[test]
    fn a_header_path_containing_a_separator_is_not_split() {
        let text = "diff --git a/docs b/guide.md b/docs b/guide.md\n--- a/docs b/guide.md\n+++ b/docs b/guide.md\n@@ -1 +1 @@\n-old\n+new\n";
        let files = diff_files(text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "docs b/guide.md");
        assert_eq!(files[0].status, "modified");
        assert_eq!(files[0].insertions, 1);
    }

    #[test]
    fn a_header_path_containing_a_space_keeps_its_name() {
        let text = "diff --git a/docs guide.md b/docs guide.md\n--- a/docs guide.md\n+++ b/docs guide.md\n@@ -1 +1 @@\n-old\n+new\n";
        let files = diff_files(text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "docs guide.md");
    }

    #[test]
    fn a_renamed_header_keeps_both_paths_whole() {
        let text = "diff --git a/docs b/old.md b/src b/new.md\nsimilarity index 100%\nrename from docs b/old.md\nrename to src b/new.md\n";
        let files = diff_files(text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "src b/new.md");
        assert_eq!(files[0].status, "renamed");
    }

    #[test]
    fn a_commit_diff_keeps_text_bodies_and_omits_binary_ones() {
        let text = concat!(
            "diff --git a/src/app.ts b/src/app.ts\n",
            "--- a/src/app.ts\n",
            "+++ b/src/app.ts\n",
            "@@ -1 +1 @@\n",
            "-const count = 1;\n",
            "+const count = 2;\n",
            "diff --git a/assets/logo.png b/assets/logo.png\n",
            "new file mode 100644\n",
            "Binary files /dev/null and b/assets/logo.png differ\n",
        );
        let files = commit_diff_files(text);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "src/app.ts");
        assert_eq!(files[0].insertions, 1);
        assert_eq!(files[0].deletions, 1);
        assert!(files[0].diff.contains("@@ -1 +1 @@"));
        assert_eq!(files[1].path, "assets/logo.png");
        assert_eq!(files[1].status, "added");
        assert_eq!(files[1].insertions, 0);
        assert_eq!(files[1].deletions, 0);
        assert_eq!(files[1].diff, "");
        assert_eq!(files[1].omitted.as_deref(), Some("binary"));
    }

    #[test]
    fn a_commit_with_no_diff_has_no_files() {
        assert!(commit_diff_files("").is_empty());
    }

    #[test]
    fn a_status_line_parses_into_its_entries() {
        let entries = parse_status_z("?? one.txt\0R  new name\0old name\0 M two.txt\0");
        assert_eq!(
            entries,
            vec![
                ("untracked".to_string(), "one.txt".to_string()),
                ("renamed".to_string(), "new name".to_string()),
                ("modified".to_string(), "two.txt".to_string()),
            ]
        );
    }
}
