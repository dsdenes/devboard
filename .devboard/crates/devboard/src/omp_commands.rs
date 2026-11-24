//! The OMP slash commands a repository installs under `.omp/commands`.
//!
//! OMP's native project command root is `<repo>/.omp/commands`: one `<name>.md`
//! per command, whose frontmatter carries the description the command palette
//! shows and the optional `argument-hint`. The Devboard page lists them
//! read-only and marks the ones the package ships, so a host-authored command
//! is visible without being mistaken for a managed one.
//!
//! Nothing here runs a command: a slash command only exists inside a live OMP
//! session, so the page reports what that session would offer.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::cli_install;
use crate::skill_frontmatter;

/// The directory OMP loads a repository's commands from.
pub fn commands_root(repo_dir: &Path) -> PathBuf {
    repo_dir.join(".omp").join("commands")
}

/// The command-name prefix a background agent's wrapper carries.
pub const BACKGROUND_AGENT_PREFIX: &str = "background-agent-";
/// The command-name prefix a Discover wrapper carries.
pub const DISCOVER_PREFIX: &str = "discover-";
/// The command-name prefix a Flow-mode wrapper carries.
pub const FLOW_PREFIX: &str = "flow-";
/// The command-name prefix a Goal-mode wrapper carries.
pub const GOAL_PREFIX: &str = "goal-";

/// One command file under the commands root.
#[derive(Clone, Debug)]
pub struct OmpCommandFile {
    /// The file stem, which is the command's invocation name.
    pub name: String,
    /// The frontmatter description, verbatim, or an empty string.
    pub description: String,
    /// The frontmatter `argument-hint`, verbatim, or an empty string.
    pub argument_hint: String,
    /// The package ships a command with this name.
    pub managed: bool,
    /// The name carries the background-agent family prefix.
    pub background_agent: bool,
    /// The name carries the Discover family prefix.
    pub discover: bool,
    /// The name carries the Flow-mode family prefix.
    pub flow: bool,
    /// The name carries the Goal-mode family prefix.
    pub goal: bool,
}

/// Every `.md` file under the commands root, sorted by name. A directory, a
/// non-Markdown file, and a broken entry contribute no row; an unreadable
/// command file fails the whole read so the page can name it.
pub async fn omp_command_files(root: &Path) -> Result<Vec<OmpCommandFile>, String> {
    let mut entries = Vec::new();
    let mut reader = match tokio::fs::read_dir(root).await {
        Ok(reader) => reader,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    while let Some(entry) = reader
        .next_entry()
        .await
        .map_err(|error| error.to_string())?
    {
        entries.push(entry);
    }

    let mut files = Vec::new();
    for entry in entries {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Some(name) = file_name.strip_suffix(".md") else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let path = entry.path();
        // A directory named `x.md` is not a command; a symlink to a regular
        // file is the operator's entry and lists the bytes it names.
        match tokio::fs::metadata(&path).await {
            Ok(metadata) if metadata.is_file() => {}
            _ => continue,
        }
        let content = match crate::sampling::text_lossy(&path) {
            Some(text) => (*text).clone(),
            None if path.exists() => {
                return Err(format!(
                    "the command document {} could not be read",
                    path.display()
                ))
            }
            None => continue,
        };
        let fields = skill_frontmatter::fields(&content).unwrap_or_default();
        let field = |key: &str| fields.get(key).cloned().unwrap_or_default();
        files.push(OmpCommandFile {
            name: name.to_string(),
            description: field("description"),
            argument_hint: field("argument-hint"),
            managed: cli_install::managed_command_names()
                .iter()
                .any(|shipped| shipped == name),
            background_agent: name.starts_with(BACKGROUND_AGENT_PREFIX),
            discover: name.starts_with(DISCOVER_PREFIX),
            flow: name.starts_with(FLOW_PREFIX),
            goal: name.starts_with(GOAL_PREFIX),
        });
    }
    files.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(files)
}

/// The command rows as `getOmpCommands` reports them.
pub async fn omp_command_rows(repo_dir: &Path) -> Result<Vec<Value>, String> {
    let files = omp_command_files(&commands_root(repo_dir)).await?;
    Ok(files
        .into_iter()
        .map(|file| {
            let mut row = Map::new();
            row.insert("name".to_string(), Value::String(file.name));
            row.insert("description".to_string(), Value::String(file.description));
            row.insert(
                "argumentHint".to_string(),
                Value::String(file.argument_hint),
            );
            row.insert("managed".to_string(), Value::Bool(file.managed));
            row.insert(
                "backgroundAgent".to_string(),
                Value::Bool(file.background_agent),
            );
            row.insert("discover".to_string(), Value::Bool(file.discover));
            row.insert("flow".to_string(), Value::Bool(file.flow));
            row.insert("goal".to_string(), Value::Bool(file.goal));
            Value::Object(row)
        })
        .collect())
}

/// The `ompCommands` frame, or the `error` frame the page receives instead
/// when the commands cannot be read.
pub async fn omp_commands_payload(repo_dir: &Path) -> Value {
    match omp_command_rows(repo_dir).await {
        Ok(commands) => omp_commands_frame(commands),
        Err(message) => error_frame(format!("Could not read the OMP commands: {message}")),
    }
}

fn omp_commands_frame(commands: Vec<Value>) -> Value {
    let mut frame = Map::new();
    frame.insert("type".to_string(), Value::String("ompCommands".into()));
    frame.insert("commands".to_string(), Value::Array(commands));
    Value::Object(frame)
}

fn error_frame(message: impl Into<String>) -> Value {
    let mut frame = Map::new();
    frame.insert("type".to_string(), Value::String("error".into()));
    frame.insert("message".to_string(), Value::String(message.into()));
    Value::Object(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("omp-commands-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".omp/commands")).expect("a fixture commands root");
        root
    }

    fn write_command(repo: &Path, name: &str, source: &str) {
        std::fs::write(
            repo.join(".omp/commands").join(format!("{name}.md")),
            source,
        )
        .expect("a command file");
    }

    #[tokio::test]
    async fn rows_follow_the_commands_root_and_classify_package_names_and_families() {
        let repo = scratch("rows");
        write_command(
            &repo,
            "discover-pr-style",
            "---\ndescription: Write the style profile.\nargument-hint: \"[repo]\"\n---\n\nBody.\n",
        );
        write_command(
            &repo,
            "background-agent-dead-code",
            "---\ndescription: Find dead code.\n---\n\nBody.\n",
        );
        write_command(
            &repo,
            "flow-implement",
            "---\ndescription: Implement the Flow goal.\n---\n\nBody.\n",
        );
        write_command(
            &repo,
            "goal-draft",
            "---\ndescription: Elaborate a goal draft.\n---\n\nBody.\n",
        );
        write_command(
            &repo,
            "house-rule",
            "---\ndescription: House rule.\n---\n\nBody.\n",
        );
        // A non-Markdown file and a directory named like a command add no row.
        std::fs::write(repo.join(".omp/commands/helper.sh"), "#!/bin/sh\n").expect("a helper");
        std::fs::create_dir_all(repo.join(".omp/commands/folder.md")).expect("a directory");

        let payload = omp_commands_payload(&repo).await;

        assert_eq!(payload["type"], "ompCommands");
        assert_eq!(
            payload["commands"],
            serde_json::json!([
                {
                    "name": "background-agent-dead-code",
                    "description": "Find dead code.",
                    "argumentHint": "",
                    "managed": true,
                    "backgroundAgent": true,
                    "discover": false,
                    "flow": false,
                    "goal": false,
                },
                {
                    "name": "discover-pr-style",
                    "description": "Write the style profile.",
                    "argumentHint": "[repo]",
                    "managed": true,
                    "backgroundAgent": false,
                    "discover": true,
                    "flow": false,
                    "goal": false,
                },
                {
                    "name": "flow-implement",
                    "description": "Implement the Flow goal.",
                    "argumentHint": "",
                    "managed": true,
                    "backgroundAgent": false,
                    "discover": false,
                    "flow": true,
                    "goal": false,
                },
                {
                    "name": "goal-draft",
                    "description": "Elaborate a goal draft.",
                    "argumentHint": "",
                    "managed": true,
                    "backgroundAgent": false,
                    "discover": false,
                    "flow": false,
                    "goal": true,
                },
                {
                    "name": "house-rule",
                    "description": "House rule.",
                    "argumentHint": "",
                    "managed": false,
                    "backgroundAgent": false,
                    "discover": false,
                    "flow": false,
                    "goal": false,
                },
            ])
        );
    }

    #[tokio::test]
    async fn a_missing_commands_root_reports_no_rows() {
        let repo = scratch("missing");
        std::fs::remove_dir_all(repo.join(".omp/commands")).expect("the fixture root");

        let payload = omp_commands_payload(&repo).await;

        assert_eq!(
            payload,
            serde_json::json!({"type": "ompCommands", "commands": []})
        );
    }
}
