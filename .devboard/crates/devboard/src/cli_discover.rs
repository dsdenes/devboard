//! Standalone Discover commands.
//!
//! A Discover agent normally runs inside the dashboard, which supplies a staging
//! directory and publishes the staged slice when the peer exits. The subcommands
//! here make the same agent runnable from an ordinary command: `staging` creates
//! the run's private staging directory, and `finalize` validates the staged slice
//! and writes the final artifacts into the checkout that invoked it. Nothing
//! here needs a live dashboard, a server port, or a pre-existing run id.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde_json::json;

use crate::delivery::project_label;
use crate::discover_mode::{host_facts, publish_agent_staged, DISCOVER_AGENTS};

const USAGE: &str = "\
usage: devboard discover staging [--repo-dir <dir>]
       devboard discover finalize --agent <id> --staging <dir> [--repo-dir <dir>] [--json]

staging  creates a fresh run directory under <repo>/.omp/discover/staging and prints its absolute path.
finalize validates the staged slice for one Discover agent and writes the final artifacts into <repo>.";

/// Runs one `discover` subcommand.
pub fn command(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("staging") => staging_command(&args[1..]),
        Some("finalize") => finalize_command(&args[1..]),
        None | Some("help") | Some("--help") | Some("-h") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown discover command {other}; expected staging or finalize"),
    }
}

fn staging_command(args: &[String]) -> Result<()> {
    let mut repo_dir: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--repo-dir" => {
                repo_dir =
                    Some(PathBuf::from(args.get(index + 1).ok_or_else(|| {
                        anyhow::anyhow!("--repo-dir needs a directory")
                    })?));
                index += 2;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("unknown staging option {other}"),
        }
    }
    let root = repo_root(repo_dir.as_deref())?;
    let directory = create_staging(&root)?;
    println!("{}", directory.display());
    Ok(())
}

fn finalize_command(args: &[String]) -> Result<()> {
    let mut agent: Option<String> = None;
    let mut staging: Option<PathBuf> = None;
    let mut repo_dir: Option<PathBuf> = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--agent" => {
                agent = Some(
                    args.get(index + 1)
                        .ok_or_else(|| anyhow::anyhow!("--agent needs a Discover agent id"))?
                        .clone(),
                );
                index += 2;
            }
            "--staging" => {
                staging =
                    Some(PathBuf::from(args.get(index + 1).ok_or_else(|| {
                        anyhow::anyhow!("--staging needs a directory")
                    })?));
                index += 2;
            }
            "--repo-dir" => {
                repo_dir =
                    Some(PathBuf::from(args.get(index + 1).ok_or_else(|| {
                        anyhow::anyhow!("--repo-dir needs a directory")
                    })?));
                index += 2;
            }
            "--json" => {
                json = true;
                index += 1;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("unknown finalize option {other}"),
        }
    }
    let agent = agent.ok_or_else(|| anyhow::anyhow!("finalize needs --agent"))?;
    if !DISCOVER_AGENTS
        .iter()
        .any(|descriptor| descriptor.id == agent)
    {
        bail!(
            "unknown Discover agent {agent}; expected one of {}",
            DISCOVER_AGENTS
                .iter()
                .map(|descriptor| descriptor.id)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let staging = staging.ok_or_else(|| anyhow::anyhow!("finalize needs --staging"))?;
    let root = repo_root(repo_dir.as_deref())?;
    let finalized = finalize_slice(&root, &agent, &staging)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&finalized)?);
    } else {
        println!("finalized {agent}");
        if let Some(manifest) = finalized.get("manifest").and_then(|value| value.as_str()) {
            println!("manifest {manifest}");
        }
        for warning in finalized
            .get("warnings")
            .and_then(|value| value.as_array())
            .into_iter()
            .flatten()
            .filter_map(|warning| warning.as_str())
        {
            println!("warning: {warning}");
        }
    }
    Ok(())
}

/// Validates one agent's staged slice and publishes it into `root`.
///
/// The staging directory must be a run directory at
/// `<some checkout>/.omp/discover/staging/<run>`, which lets a standalone run
/// crawl an isolated worktree while the MCP staging tools, rooted at the
/// invoking checkout, write the temporary slice beside that checkout. It is
/// removed after a successful publication, exactly as the dashboard removes it
/// after publishing a peer's slice.
pub(crate) fn finalize_slice(
    root: &Path,
    agent: &str,
    staging: &Path,
) -> Result<serde_json::Value> {
    let staging_real = staging
        .canonicalize()
        .with_context(|| format!("staging directory {}", staging.display()))?;
    let staging_parent = staging_real
        .parent()
        .ok_or_else(|| anyhow::anyhow!("staging directory names no run"))?;
    let discover_root = staging_parent
        .parent()
        .ok_or_else(|| anyhow::anyhow!("staging directory names no discover root"))?;
    if staging_parent.file_name().and_then(|name| name.to_str()) != Some("staging")
        || discover_root.file_name().and_then(|name| name.to_str()) != Some("discover")
    {
        bail!(
            "staging directory {} must end with .omp/discover/staging/<run>",
            staging.display()
        );
    }
    let run_id = staging_real
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| anyhow::anyhow!("staging directory names no run"))?;
    let facts = host_facts(root);
    let project = project_label(&canonical_checkout(root));
    let outcome = publish_agent_staged(root, &run_id, &facts, &staging_real, &project, agent)
        .map_err(anyhow::Error::msg)?;
    let _ = fs::remove_dir_all(&staging_real);
    if let Some(parent) = staging_real.parent() {
        if fs::read_dir(parent)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false)
        {
            let _ = fs::remove_dir(parent);
        }
    }
    Ok(json!({
        "agent": agent,
        "runId": run_id,
        "manifest": ".omp/discover/manifest.json",
        "warnings": outcome.warnings,
        "manifestDocument": outcome.manifest,
    }))
}

/// The canonical checkout for a linked worktree. `--git-common-dir` names the
/// main checkout's git directory from inside a worktree, so the project label
/// stays the host's label instead of the worktree path.
fn canonical_checkout(root: &Path) -> PathBuf {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output();
    if let Ok(output) = output {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !text.is_empty() {
                let git_dir = PathBuf::from(text);
                if let Some(parent) = git_dir.parent() {
                    return parent.to_path_buf();
                }
            }
        }
    }
    root.to_path_buf()
}

fn create_staging(root: &Path) -> Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("the system clock is before the Unix epoch")?
        .as_nanos();
    let directory = root
        .join(".omp/discover/staging")
        .join(format!("manual-{nanos}-{}", std::process::id()));
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    Ok(directory)
}

/// Resolves the checkout root for a command. A `--repo-dir` is made absolute;
/// without one the current directory is used. When git is available, the top
/// level wins so a command invoked from a subdirectory still writes the
/// checkout's artifacts.
fn repo_root(explicit: Option<&Path>) -> Result<PathBuf> {
    let start = explicit
        .map(Path::to_path_buf)
        .unwrap_or(std::env::current_dir().context("resolving the current directory")?);
    let start = start
        .canonicalize()
        .with_context(|| format!("resolving {}", start.display()))?;
    let output = Command::new("git")
        .arg("-C")
        .arg(&start)
        .args(["rev-parse", "--show-toplevel"])
        .output();
    if let Ok(output) = output {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !text.is_empty() {
                return Ok(PathBuf::from(text));
            }
        }
    }
    Ok(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Scratch {
        path: PathBuf,
    }

    impl Scratch {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(".test-tmp");
            fs::create_dir_all(&root).expect("scratch root exists");
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock is after the epoch")
                .as_nanos();
            let path = root.join(format!(
                "discover-cli-{label}-{}-{nanos}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            fs::create_dir_all(&path).expect("scratch directory exists");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_skill(staging: &Path, name: &str, role: &str) {
        let directory = staging.join("skills").join(name);
        fs::create_dir_all(&directory).expect("skill directory exists");
        fs::write(
            directory.join("SKILL.md"),
            format!(
                "---\nname: {name}\ndescription: Name the project's policy.\nmetadata:\n  devboard-managed: \"true\"\n  devboard-family: \"discover\"\n  devboard-skill: {role}\n---\n\n# Policy\n\n- Follow the project.\n"
            ),
        )
        .expect("skill written");
    }

    #[test]
    fn staging_is_a_fresh_directory_below_the_checkout() {
        let scratch = Scratch::new("staging");
        let first = create_staging(scratch.path()).expect("first staging");
        let second = create_staging(scratch.path()).expect("second staging");
        assert!(first.starts_with(scratch.path().join(".omp/discover/staging")));
        assert!(second.starts_with(scratch.path().join(".omp/discover/staging")));
        assert_ne!(first, second);
    }

    #[test]
    fn finalize_writes_the_baseline_live_skill_and_manifest_and_removes_staging() {
        let scratch = Scratch::new("finalize");
        let staging = create_staging(scratch.path()).expect("staging");
        write_skill(&staging, "discover-testing-strategy", "testing-strategy");

        let finalized = finalize_slice(scratch.path(), "discover-testing-strategy", &staging)
            .expect("published");

        assert_eq!(finalized["agent"], json!("discover-testing-strategy"));
        assert_eq!(finalized["manifest"], json!(".omp/discover/manifest.json"));
        assert!(!staging.exists(), "the staging directory is removed");
        assert!(scratch
            .path()
            .join(".omp/discover/skills/discover-testing-strategy/SKILL.md")
            .is_file());
        assert!(scratch
            .path()
            .join(".omp/skills/discover-testing-strategy/SKILL.md")
            .is_file());
        let manifest: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(scratch.path().join(".omp/discover/manifest.json"))
                .expect("manifest exists"),
        )
        .expect("manifest is JSON");
        assert_eq!(manifest["schemaVersion"], json!(1));
        assert_eq!(
            manifest["skills"][0]["name"],
            json!("discover-testing-strategy")
        );
    }

    #[test]
    fn finalize_accepts_staging_beside_the_invoking_checkout_and_writes_the_worktree() {
        let staging_root = Scratch::new("split-staging");
        let worktree = Scratch::new("split-worktree");
        let staging = create_staging(staging_root.path()).expect("staging");
        write_skill(
            &staging,
            "discover-coding-conventions",
            "coding-conventions",
        );

        finalize_slice(worktree.path(), "discover-coding-conventions", &staging)
            .expect("split publication");

        assert!(!staging.exists());
        assert!(worktree
            .path()
            .join(".omp/discover/skills/discover-coding-conventions/SKILL.md")
            .is_file());
        assert!(worktree
            .path()
            .join(".omp/skills/discover-coding-conventions/SKILL.md")
            .is_file());
        assert!(!staging_root
            .path()
            .join(".omp/discover/skills/discover-coding-conventions/SKILL.md")
            .exists());
    }

    #[test]
    fn finalize_refuses_a_directory_outside_a_discover_staging_root() {
        let scratch = Scratch::new("outside");
        let outside = Scratch::new("outside-staging");
        let staging = outside.path().join("not-staging");
        fs::create_dir_all(&staging).expect("directory exists");
        write_skill(&staging, "discover-sheet", "sheet");
        let error = finalize_slice(scratch.path(), "discover-sheet", &staging)
            .expect_err("outside staging is refused");
        assert!(error
            .to_string()
            .contains("must end with .omp/discover/staging"));
    }
}
