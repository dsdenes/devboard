use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

pub struct SetupStepDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub prompt_file: &'static str,
}

pub const SETUP_STEPS: &[SetupStepDescriptor] = &[
    SetupStepDescriptor {
        id: "design",
        label: "Design system",
        prompt_file: "codebase-setup-design.md",
    },
    SetupStepDescriptor {
        id: "ast-grep",
        label: "ast-grep rules",
        prompt_file: "codebase-setup-ast-grep.md",
    },
];

#[derive(Clone, Debug)]
pub struct SetupStatus {
    pub id: &'static str,
    pub label: &'static str,
    pub satisfied: bool,
    pub reasons: Vec<String>,
}

impl SetupStatus {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "label": self.label,
            "satisfied": self.satisfied,
            "reasons": self.reasons,
        })
    }
}

pub fn descriptor(id: &str) -> Option<&'static SetupStepDescriptor> {
    SETUP_STEPS.iter().find(|step| step.id == id)
}

pub fn statuses(root: &Path) -> Vec<SetupStatus> {
    statuses_with_ast_grep(root, "ast-grep")
}

pub fn statuses_with_ast_grep(root: &Path, program: &str) -> Vec<SetupStatus> {
    SETUP_STEPS
        .iter()
        .map(|step| match step.id {
            "design" => design_status(root),
            _ => ast_grep_status(root, program),
        })
        .collect()
}

pub fn status(root: &Path, id: &str) -> Option<SetupStatus> {
    statuses(root).into_iter().find(|status| status.id == id)
}

fn satisfied(step: &'static SetupStepDescriptor, reasons: Vec<String>) -> SetupStatus {
    SetupStatus {
        id: step.id,
        label: step.label,
        satisfied: reasons.is_empty(),
        reasons,
    }
}

fn design_status(root: &Path) -> SetupStatus {
    let step = descriptor("design").expect("the design step is declared");
    let mut reasons = Vec::new();
    for relative in ["DESIGN.md", "design/tokens.json"] {
        if !root.join(relative).is_file() {
            reasons.push(format!("{relative} is missing."));
        }
    }
    let report = crate::ui_preflight::preflight(root);
    let checks = report.get("checks").and_then(Value::as_object);
    for id in ["designMd", "dtcg"] {
        let status = checks
            .and_then(|checks| checks.get(id))
            .and_then(|check| check.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("missing");
        if status == "pass" {
            continue;
        }
        let detail = design_detail(&report, id).unwrap_or_else(|| {
            format!(
                "{} is {status}.",
                if id == "designMd" {
                    "DESIGN.md"
                } else {
                    "design/tokens.json"
                }
            )
        });
        if !reasons.iter().any(|reason| reason == &detail) {
            reasons.push(detail);
        }
    }
    satisfied(step, reasons)
}

fn design_detail(report: &Value, id: &str) -> Option<String> {
    let missing = report.get("missing")?.as_array()?;
    let entry = missing
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))?;
    let requirement = entry
        .get("requirement")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let remediation = entry
        .get("remediation")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let detail = entry.get("detail").and_then(Value::as_str).unwrap_or("");
    let mut text = format!("{requirement}: {remediation}");
    if !detail.is_empty() {
        text.push(' ');
        text.push_str(detail);
    }
    Some(text)
}

fn ast_grep_status(root: &Path, program: &str) -> SetupStatus {
    let step = descriptor("ast-grep").expect("the ast-grep step is declared");
    let mut reasons = Vec::new();
    if !ast_grep_available(root, program) {
        return satisfied(
            step,
            vec!["The ast-grep binary is not installed or not on PATH.".to_string()],
        );
    }
    let config = root.join("sgconfig.yml");
    let text = match std::fs::read_to_string(&config) {
        Ok(text) => Some(text),
        Err(error) => {
            reasons.push(format!("sgconfig.yml is unreadable: {error}"));
            None
        }
    };
    let dirs = text.as_deref().map(rule_dirs).unwrap_or_default();
    if text.is_some() && dirs.is_empty() {
        reasons.push("sgconfig.yml declares no ruleDirs.".to_string());
    }
    let mut rule_files = Vec::new();
    for dir in &dirs {
        let path = root.join(dir);
        if !path.is_dir() {
            reasons.push(format!("The rule directory {dir} does not exist."));
            continue;
        }
        let rules = rule_files_in(&path);
        if rules.is_empty() {
            reasons.push(format!(
                "The rule directory {dir} holds no .yml or .yaml rule."
            ));
        }
        rule_files.extend(rules);
    }
    let test_dirs = text.as_deref().map(test_dirs).unwrap_or_default();
    let tested = test_dirs
        .iter()
        .map(|dir| root.join(dir))
        .any(|dir| !rule_files_in(&dir).is_empty());
    if !tested && !rule_files.is_empty() {
        reasons.push("No ast-grep rule carries a test configuration.".to_string());
    } else if tested {
        match run_ast_grep(root, program, &["test"]) {
            Ok(()) => {}
            Err(error) => reasons.push(error),
        }
    }
    match ci_gate(root) {
        Ok(()) => {}
        Err(error) => reasons.push(error),
    }
    match run_ast_grep(root, program, &["scan"]) {
        Ok(()) => {}
        Err(error) => reasons.push(error),
    }
    satisfied(step, reasons)
}

fn ast_grep_available(root: &Path, program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .current_dir(root)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn run_ast_grep(root: &Path, program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|error| format!("ast-grep {} could not start: {error}", args.join(" ")))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no output");
    Err(format!("ast-grep {} failed: {line}", args.join(" ")))
}

fn rule_dirs(text: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut collecting = false;
    for line in text.lines() {
        let content = line.trim_end();
        let trimmed = content.trim_start();
        if let Some(rest) = trimmed.strip_prefix("ruleDirs:") {
            let rest = rest.trim();
            if rest.starts_with('[') {
                let inner = rest.trim_start_matches('[').trim_end_matches(']');
                for entry in inner.split(',') {
                    push_rule_dir(&mut dirs, entry);
                }
                collecting = false;
            } else if rest.is_empty() {
                collecting = true;
            } else {
                push_rule_dir(&mut dirs, rest);
                collecting = false;
            }
            continue;
        }
        if collecting {
            if let Some(entry) = trimmed.strip_prefix("- ") {
                push_rule_dir(&mut dirs, entry);
            } else if !trimmed.is_empty() {
                collecting = false;
            }
        }
    }
    dirs
}

fn push_rule_dir(dirs: &mut Vec<String>, value: &str) {
    let value = value
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim_end_matches(',')
        .trim();
    if !value.is_empty() {
        dirs.push(value.to_string());
    }
}

fn rule_files_in(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    children.sort();
    for path in children {
        if path.is_dir() {
            files.extend(rule_files_in(&path));
            continue;
        }
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension == "yml" || extension == "yaml")
        {
            files.push(path);
        }
    }
    files
}

fn test_dirs(text: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut collecting = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("testConfigs:") {
            collecting = !rest.trim().is_empty();
            continue;
        }
        if collecting {
            if let Some(rest) = trimmed.strip_prefix("- testDir:") {
                push_rule_dir(&mut dirs, rest);
            } else if let Some(rest) = trimmed.strip_prefix("testDir:") {
                push_rule_dir(&mut dirs, rest);
            } else if !trimmed.is_empty() && !trimmed.starts_with('-') {
                collecting = false;
            }
        }
    }
    if dirs.is_empty() {
        dirs.push("rule-tests".to_string());
    }
    dirs
}

fn ci_gate(root: &Path) -> Result<(), String> {
    let files = committed_workflow_files(root);
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        if workflow_runs_scan(&text) {
            return Ok(());
        }
    }
    Err("No committed CI workflow step runs `ast-grep scan` and fails the job on an error-severity \
         finding."
        .to_string())
}

fn committed_workflow_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--", ".github/workflows", ".gitea/workflows"])
        .output()
    {
        if output.status.success() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                if line.ends_with(".yml") || line.ends_with(".yaml") {
                    files.push(root.join(line));
                }
            }
        }
    }
    if files.is_empty() {
        for directory in [".github/workflows", ".gitea/workflows"] {
            let path = root.join(directory);
            let Ok(entries) = std::fs::read_dir(&path) else {
                continue;
            };
            let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            children.sort();
            for entry in children {
                if entry
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension == "yml" || extension == "yaml")
                {
                    files.push(entry);
                }
            }
        }
    }
    files
}

fn workflow_runs_scan(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if !line.contains("ast-grep scan") {
            continue;
        }
        if line.contains("|| true") || line.contains("|| :") {
            continue;
        }
        let start = index.saturating_sub(3);
        let end = (index + 4).min(lines.len());
        let window = lines[start..end].join("\n");
        if window.contains("continue-on-error: true") {
            continue;
        }
        return true;
    }
    false
}

pub fn landed(root: &Path) -> Result<(), String> {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain", "--untracked-files=all"])
        .output()
        .map_err(|error| format!("git status could not run: {error}"))?;
    if !status.status.success() {
        return Err("the served checkout's git status failed.".to_string());
    }
    if let Some(entry) = String::from_utf8_lossy(&status.stdout)
        .lines()
        .find(|line| hosted_change(line))
    {
        return Err(format!(
            "the served checkout still holds uncommitted changes: {}",
            entry.trim()
        ));
    }
    let branch = git_capture(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok_or_else(|| "the served checkout's branch could not be read.".to_string())?;
    if branch.trim() != "main" {
        return Err(format!(
            "the served checkout is on {}, not main.",
            branch.trim()
        ));
    }
    let head = git_capture(root, &["rev-parse", "HEAD"])
        .ok_or_else(|| "the served checkout's commit could not be read.".to_string())?;
    if let Some(upstream) = git_capture(root, &["rev-parse", "--verify", "--quiet", "origin/main"])
    {
        if upstream.trim() != head.trim() {
            return Err("the served checkout's main does not match origin/main.".to_string());
        }
    }
    Ok(())
}

fn hosted_change(line: &str) -> bool {
    let Some(path) = line.strip_prefix("?? ") else {
        return !line.trim().is_empty();
    };
    !crate::codebase_mode::excluded(path)
}

fn git_capture(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}
