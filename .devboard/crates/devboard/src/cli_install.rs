//! Installing the harness agent wrappers into a host, and checking the copies.
//!
//! The package ships its wrappers as `.devboard/omp/` and its root-document
//! template as `.devboard/templates/host-AGENTS.md`. Both are embedded in the
//! binary, so an install never has to find the package on disk. The rules
//! mirror `install.sh` (the copy, the refusal, the ownership of
//! `skills/devboard-*`) and `syncAgents`/`ensureGitignore` in
//! `bin/devboard.mjs` (the `AGENTS.md` drift rule and the idempotent
//! `.gitignore` append).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{anyhow, bail, Context, Result};
use include_dir::{include_dir, Dir, DirEntry};

/// The package tree a host install copies into `<host>/.omp/`.
static OMP: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../../omp");

/// The agent-facing prompt tree the host's `.devboard/prompts/` receives.
static PROMPTS: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../../prompts");

/// The root-document template `syncAgents` copies to `<host>/AGENTS.md`.
static HOST_AGENTS: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../templates/host-AGENTS.md"
));

/// The name prefix that marks a skill directory as package-owned. The package
/// always wins a marked name; every unmarked skill belongs to the host and is
/// never read, rewritten, or deleted.
pub const MANAGED_SKILL_PREFIX: &str = "devboard-";

/// How `AGENTS.md` came out of an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentsOutcome {
    /// The file was absent, or was a symlink, and now holds the template.
    Installed,
    /// The file already held the template byte for byte.
    Current,
    /// The file holds host content; it was left exactly as it was.
    Drift,
    /// Something that is not a regular file sits at `<host>/AGENTS.md`.
    Skipped,
}

/// What one install did.
#[derive(Debug)]
pub struct InstallReport {
    /// The canonical host root the install wrote into.
    pub host: PathBuf,
    /// `<host>/.omp`, the tree the install owns.
    pub omp_dir: PathBuf,
    /// Files written under `.omp/`; unchanged files do not count.
    pub installed_files: usize,
    /// The shipped `devboard-*` skill names, sorted.
    pub skills: Vec<String>,
    /// What happened to `<host>/AGENTS.md`.
    pub agents: AgentsOutcome,
    /// The `.gitignore` entries this run appended.
    pub gitignore_added: Vec<String>,
    /// Git-tracked host content the package left as the host had it, one
    /// complete sentence per entry, printed and journaled verbatim.
    pub drift: Vec<String>,
    /// Package files the host no longer receives.
    pub removed: usize,
}

impl InstallReport {
    /// True when a git-tracked `AGENTS.md` is absent because the host deleted
    /// it: the install leaves it absent and reports the deletion as drift.
    pub fn agents_deleted(&self) -> bool {
        self.drift
            .iter()
            .any(|line| line.as_str() == AGENTS_DELETED_DRIFT)
    }
}

/// What one doctor run found.
#[derive(Debug)]
pub struct DoctorReport {
    /// The canonical host root the checks ran against.
    pub host: PathBuf,
    /// The shipped `devboard-*` skill names, sorted.
    pub skills: Vec<String>,
    /// Missing, differing, or extra managed files. Any entry fails the check.
    pub failures: Vec<String>,
    /// Host content that differs from the template but is not a failure.
    pub drift: Vec<String>,
}

impl DoctorReport {
    /// True when no managed file is missing, differs, or is unexpected.
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

/// One shipped skill directory and the files inside it.
struct ShippedSkill {
    name: String,
    files: Vec<(String, &'static [u8])>,
}

/// Everything the embedded package installs.
struct Package {
    /// Regular `.omp/` files: paths relative to `.omp/`, sorted.
    files: Vec<(String, &'static [u8])>,
    skills: Vec<ShippedSkill>,
    names: Vec<String>,
    /// The shipped command names (`commands/<name>.md`), sorted.
    commands: Vec<String>,
}

fn package() -> &'static Package {
    static PACKAGE: LazyLock<Package> = LazyLock::new(build_package);
    &PACKAGE
}

/// The shipped `devboard-*` skill names, sorted, for CLI help and listings.
pub fn managed_skill_names() -> &'static [String] {
    &package().names
}

/// The shipped OMP command names (`commands/<name>.md`), sorted. A command the
/// package does not ship is a host command and is never package-owned.
pub fn managed_command_names() -> &'static [String] {
    &package().commands
}

/// Writes the shipped `/discover-*` wrappers and the prompt documents they read into
/// `root`, so a checkout that never received a host install — the throwaway clone a
/// remote Discover target runs in — can expand the command itself. Returns the
/// root-relative paths it wrote.
pub fn install_discover_support(root: &Path) -> Result<Vec<String>> {
    let mut written = Vec::new();
    if let Some(commands) = OMP.get_dir("commands") {
        write_discover_files(commands, ".omp/commands", root, &mut written)?;
    }
    write_discover_files(&PROMPTS, ".devboard/prompts", root, &mut written)?;
    Ok(written)
}

/// Copies every shipped `discover-*.md` in `dir` into `<root>/<target>`, leaving a
/// file that already holds the shipped bytes alone.
fn write_discover_files(
    dir: &Dir<'static>,
    target: &str,
    root: &Path,
    written: &mut Vec<String>,
) -> Result<()> {
    for file in dir.files() {
        let Some(name) = file.path().file_name().map(|name| name.to_string_lossy()) else {
            continue;
        };
        let shipped =
            name.starts_with("discover-") && (name.ends_with(".md") || name.ends_with(".sh"));
        // The two PR commands share their prompt document with the standalone
        // OMP command, so the clone receives the same bytes, never a copy.
        let shared = name == "pr-style.md" || name == "devboard-collect-pr-knowledge.md";
        if !shipped && !shared {
            continue;
        }
        let label = format!("{target}/{name}");
        let destination = root.join(&label);
        if is_identical_file(&destination, file.contents())? {
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(&destination) {
            if meta.file_type().is_symlink() || meta.is_dir() {
                remove_entry(&destination)?;
            }
        }
        let parent = destination.parent().unwrap_or(root);
        ensure_real_dir(parent)?;
        fs::write(&destination, file.contents())
            .with_context(|| format!("discover: writing {}", destination.display()))?;
        written.push(label);
    }
    Ok(())
}

fn build_package() -> Package {
    let mut all = Vec::new();
    collect_files(&OMP, &mut all);
    let mut files = Vec::new();
    let mut skills: BTreeMap<String, Vec<(String, &'static [u8])>> = BTreeMap::new();
    for (relative, contents) in all {
        if let Some(rest) = relative.strip_prefix("skills/") {
            if let Some((name, inside)) = rest.split_once('/') {
                if name.starts_with(MANAGED_SKILL_PREFIX) && !inside.is_empty() {
                    skills
                        .entry(name.to_string())
                        .or_default()
                        .push((inside.to_string(), contents));
                    continue;
                }
            }
        }
        files.push((relative, contents));
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    let skills: Vec<ShippedSkill> = skills
        .into_iter()
        .map(|(name, mut files)| {
            files.sort_by(|left, right| left.0.cmp(&right.0));
            ShippedSkill { name, files }
        })
        .collect();
    let names = skills.iter().map(|skill| skill.name.clone()).collect();
    let mut commands: Vec<String> = files
        .iter()
        .filter_map(|(relative, _)| {
            relative
                .strip_prefix("commands/")
                .and_then(|name| name.strip_suffix(".md"))
                .filter(|name| !name.is_empty() && !name.contains('/'))
                .map(str::to_string)
        })
        .collect();
    commands.sort();
    commands.dedup();
    Package {
        files,
        skills,
        names,
        commands,
    }
}

fn collect_files(dir: &Dir<'static>, out: &mut Vec<(String, &'static [u8])>) {
    for entry in dir.entries() {
        match entry {
            DirEntry::Dir(child) => collect_files(child, out),
            DirEntry::File(file) => out.push((relative_path(file.path()), file.contents())),
        }
    }
}

/// A path as `/`-joined components, independent of the host platform.
fn relative_path(path: &Path) -> String {
    let mut out = String::new();
    for component in path.components() {
        if let Component::Normal(part) = component {
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(&part.to_string_lossy());
        }
    }
    out
}

/// Resolve the host root: the argument when given, else the git work tree of
/// the working directory. Fails exactly where `install.sh` fails.
pub fn resolve_host(argument: Option<&Path>) -> Result<PathBuf> {
    match argument {
        Some(path) => fs::canonicalize(path)
            .map_err(|_| anyhow!("install: host path does not exist: {}", path.display())),
        None => {
            let top = std::process::Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .unwrap_or_default();
            if top.is_empty() {
                bail!(
                    "install: no host path given and the working directory is not a git work tree"
                );
            }
            fs::canonicalize(&top)
                .map_err(|error| anyhow!("install: host path does not exist: {top} ({error})"))
        }
    }
}

/// Install the embedded wrappers into `host` (or the git root when `None`).
///
/// Every `.omp/` file is written as a real file at the same relative path.
/// A differing file outside the managed `devboard-*` namespace stops the run
/// unless `force` is set, and every such conflict is collected before the
/// first write, so a refused run leaves the host byte-identical. The marked
/// skills are package-owned and always replaced; unmarked skills are never
/// read. `<host>/AGENTS.md` is copied only when it is absent, a symlink, or
/// absent content, and left alone on drift.
pub fn install(host: Option<&Path>, force: bool) -> Result<InstallReport> {
    let host = resolve_host(host)?;
    install_into(&host, force)
}

/// Runs the installed binary's own `install` so an update writes the host's
/// commands, extensions, prompts, and skills from the released payload before
/// it reports. A host without an installed binary, or one that fails, falls
/// back to this binary's embedded payload.
pub fn sync_from_installed_binary(host: &Path) -> Option<std::process::ExitStatus> {
    let program = host.join(".devboard").join("bin").join("devboard");
    if !program.is_file() {
        return None;
    }
    // A concurrent fork in this process can briefly hold the freshly written
    // binary open, which makes the first exec fail with ETXTBSY; retry it.
    for _ in 0..20 {
        match std::process::Command::new(&program)
            .arg("install")
            .arg(host)
            .arg("--force")
            .status()
        {
            Ok(status) => return Some(status),
            Err(error) if error.raw_os_error() == Some(libc::ETXTBSY) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
    None
}

/// `update` rewrites the installed prefix through the ordinary installer; a
/// symlinked prefix must be repaired with `install` first.
pub fn refuse_symlinked_prefix(host: &Path) -> Result<()> {
    let prefix = host.join(".devboard");
    if fs::symlink_metadata(&prefix).is_ok_and(|meta| meta.file_type().is_symlink()) {
        bail!(
            "update: {} is a symlink; run install to repair the prefix first",
            prefix.display()
        );
    }
    Ok(())
}

/// `update` never writes into the canonical harness source checkout; `install`
/// refuses that same host one step later, after the release has already landed.
pub fn refuse_source_checkout(host: &Path) -> Result<()> {
    if is_canonical_checkout(host) {
        bail!(
            "update: {} is the canonical harness source checkout; install into a host, never into the harness itself",
            host.display()
        );
    }
    Ok(())
}

/// True when `host/.devboard` is the canonical harness source checkout. Such a
/// checkout is never an install target: installing over it would rewrite the
/// source tree itself.
fn is_canonical_checkout(host: &Path) -> bool {
    let prefix = host.join(".devboard");
    // The canonical checkout keeps its checked-in `package.json`; an installed
    // prefix records `devboard.json` instead, even under the same package name.
    prefix.join("package.json").is_file()
}

/// Replaces a symlinked `.devboard` prefix with a real directory, moving every
/// entry the target holds into it. The `.tmp` journal, locks, run state, and
/// `source-refresh/applied.json` therefore survive the repair.
fn repair_prefix_symlink(host: &Path) -> Result<()> {
    let prefix = host.join(".devboard");
    let Ok(meta) = fs::symlink_metadata(&prefix) else {
        return Ok(());
    };
    if !meta.file_type().is_symlink() {
        return Ok(());
    }
    let target =
        fs::read_link(&prefix).with_context(|| format!("install: reading {}", prefix.display()))?;
    let target = if target.is_absolute() {
        target
    } else {
        host.join(target)
    };
    let target = fs::canonicalize(&target)
        .with_context(|| format!("install: the {} symlink does not resolve", prefix.display()))?;
    if crate::version::is_harness_source_checkout(host) {
        bail!(
            "install: {} resolves to the canonical source checkout; it is never an install target",
            prefix.display()
        );
    }
    let staging = host.join(format!(".devboard.repair-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .with_context(|| format!("install: creating {}", staging.display()))?;
    let entries =
        fs::read_dir(&target).with_context(|| format!("install: reading {}", target.display()))?;
    for entry in entries.flatten() {
        let destination = staging.join(entry.file_name());
        let _ = fs::remove_dir_all(&destination);
        let _ = fs::remove_file(&destination);
        move_entry(&entry.path(), &destination)
            .with_context(|| format!("install: preserving {}", entry.path().display()))?;
    }
    fs::remove_file(&prefix)
        .with_context(|| format!("install: replacing the {} symlink", prefix.display()))?;
    fs::rename(&staging, &prefix)
        .with_context(|| format!("install: publishing {}", prefix.display()))?;
    Ok(())
}

/// Renames one entry, falling back to a copy when the two are on different
/// filesystems.
fn move_entry(source: &Path, destination: &Path) -> Result<()> {
    if fs::rename(source, destination).is_ok() {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        let target = fs::read_link(source)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, destination)?;
        return Ok(());
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)?.flatten() {
            move_entry(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else {
        fs::copy(source, destination)?;
    }
    Ok(())
}

/// Every file under one path the host's git index tracks. A host outside a
/// work tree tracks nothing; a `git ls-files` failure refuses the install.
fn tracked_files_under(host: &Path, path: &str) -> Result<Vec<String>> {
    let work_tree = std::process::Command::new("git")
        .arg("-C")
        .arg(host)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output();
    match work_tree {
        Ok(output) if output.status.success() => {
            if String::from_utf8_lossy(&output.stdout).trim() != "true" {
                return Ok(Vec::new());
            }
        }
        _ => return Ok(Vec::new()),
    }
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(host)
        .args(["ls-files", "--", path])
        .output()
        .map_err(|error| anyhow!("install: git ls-files failed: {error}"))?;
    if !output.status.success() {
        bail!(
            "install: git ls-files -- {path} refused: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

/// The drift a git-tracked `AGENTS.md` the host deleted is reported with. The
/// install and doctor paths word it identically, and every consumer prints or
/// journals the entry verbatim.
pub const AGENTS_DELETED_DRIFT: &str = "AGENTS.md is tracked by the host; left deleted";

/// One drift entry: a host-tracked file the install left exactly as it was.
fn tracked_drift(label: &str) -> String {
    format!("{label} is tracked by the host; left unchanged")
}

fn install_into(host: &Path, force: bool) -> Result<InstallReport> {
    if is_canonical_checkout(host) {
        bail!(
            "install: {} is the canonical harness source checkout; install into a host, never into the harness itself",
            host.display()
        );
    }
    let tracked = tracked_files_under(host, ".devboard")?;
    if let Some(first) = tracked.first() {
        bail!(
            "install: {} tracks its .devboard tree ({first}); install into a host that keeps it untracked",
            host.display()
        );
    }
    let package = package();
    let omp = host.join(".omp");

    // `install.sh` gathers every conflict before it writes anything; the binary
    // must refuse the same input with the same untouched host tree. Every
    // `.omp/commands/*` entry sorts before `.omp/mcp.json`, so a bail inside
    // the write loop below would already have upgraded two dozen wrappers.
    // Both refusals live here, ahead of every write: an unusable host
    // `.gitignore` and a directory occupying a shipped `.omp` path, which the
    // write loop can never replace with a file.
    let host_gitignore = read_host_gitignore(host)?;
    let mut conflicts: Vec<String> = Vec::new();
    let mut obstructed: Vec<String> = Vec::new();
    for (relative, contents) in &package.files {
        let destination = omp.join(relative.as_str());
        if is_identical_file(&destination, contents)? {
            continue;
        }
        let label = format!(".omp/{relative}");
        if is_git_tracked(host, &label) {
            continue;
        }
        match fs::symlink_metadata(&destination) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("install: probing {}", destination.display()))
            }
            Ok(meta) if meta.is_dir() => obstructed.push(label),
            Ok(_) if !force => conflicts.push(label),
            Ok(_) => {}
        }
    }
    if !obstructed.is_empty() {
        bail!(
            "install: cannot replace a directory with a shipped file in {}:\n  {}\n\
             install: remove or rename each directory and rerun",
            omp.display(),
            obstructed.join("\n  ")
        );
    }
    if !conflicts.is_empty() {
        bail!(
            "install: refusing to overwrite differing files in {}:\n  {}\n\
             install: rerun with --force to replace them",
            omp.display(),
            conflicts.join("\n  ")
        );
    }

    repair_prefix_symlink(host)?;
    // Every write below resolves through `omp`: a symlinked component is
    // replaced with a real directory first, exactly as `ensure_real_dir` does
    // for the deeper paths, so nothing is written through a link.
    ensure_real_dir(&omp)?;
    let mut drift: Vec<String> = Vec::new();

    let mut installed_files = 0usize;
    for (relative, contents) in &package.files {
        let destination = omp.join(relative.as_str());
        if is_identical_file(&destination, contents)? {
            continue;
        }
        let label = format!(".omp/{relative}");
        if is_git_tracked(host, &label) {
            // A host-tracked file belongs to the host: leave its bytes and
            // report the drift instead of silently overwriting it.
            drift.push(tracked_drift(&label));
            continue;
        }
        if !force && fs::symlink_metadata(&destination).is_ok_and(|meta| !meta.is_dir()) {
            bail!(
                "install: {label} differs from the shipped file; rerun with --force to replace it"
            );
        }
        if let Ok(meta) = fs::symlink_metadata(&destination) {
            if meta.is_dir() {
                bail!(
                    "install: cannot replace the directory {} with a file",
                    destination.display()
                );
            }
            fs::remove_file(&destination)
                .with_context(|| format!("install: replacing {}", destination.display()))?;
        }
        let parent = destination.parent().unwrap_or(&omp);
        ensure_real_dir(parent)?;
        fs::write(&destination, contents)
            .with_context(|| format!("install: writing {}", destination.display()))?;
        installed_files += 1;
    }

    let skills_dir = omp.join("skills");
    // The marked skills are package-owned: a symlinked `skills` directory is
    // replaced before the first removal or copy, so no `rm -rf` and no write
    // ever reaches the link target.
    if !package.skills.is_empty() {
        ensure_real_dir(&skills_dir)?;
    }
    for skill in &package.skills {
        let destination = skills_dir.join(&skill.name);
        if skill_matches(skill, &destination)? {
            continue;
        }
        remove_entry(&destination)?;
        for (relative, contents) in &skill.files {
            let target = destination.join(relative.as_str());
            let parent = target.parent().unwrap_or(&destination);
            ensure_real_dir(parent)?;
            fs::write(&target, contents)
                .with_context(|| format!("install: writing {}", target.display()))?;
            installed_files += 1;
        }
    }

    let shipped: BTreeSet<&str> = package
        .skills
        .iter()
        .map(|skill| skill.name.as_str())
        .collect();
    if let Ok(entries) = fs::read_dir(&skills_dir) {
        for entry in entries {
            let entry =
                entry.with_context(|| format!("install: reading {}", skills_dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with(MANAGED_SKILL_PREFIX) || shipped.contains(name.as_str()) {
                continue;
            }
            remove_entry(&entry.path())?;
        }
    }

    installed_files += install_payload(
        &PROMPTS,
        &host.join(".devboard/prompts"),
        host,
        ".devboard/prompts",
        &mut drift,
    )?;
    let mut removed = 0usize;
    for (prefix, directory) in [
        ("commands/", omp.join("commands")),
        ("extensions/", omp.join("extensions")),
    ] {
        ensure_real_dir(&directory)?;
        removed += remove_stale_package_files(host, &omp, prefix, &directory, &mut drift)?;
    }
    // The harness no longer ships runtime extensions: every installed file
    // under `.devboard/extensions` is stale unless the host tracks it.
    let extensions_dir = host.join(".devboard/extensions");
    ensure_real_dir(&extensions_dir)?;
    let mut stale = Vec::new();
    collect_entries(&extensions_dir, "", &mut stale)?;
    for relative in stale {
        let label = format!(".devboard/extensions/{relative}");
        if is_git_tracked(host, &label) {
            drift.push(tracked_drift(&label));
            continue;
        }
        remove_entry(&extensions_dir.join(&relative))?;
        removed += 1;
    }

    let agents_target = host.join("AGENTS.md");
    let agents = match fs::symlink_metadata(&agents_target) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A tracked AGENTS.md the host deleted is the host's decision: it
            // stays absent and is reported as drift instead of being restored.
            if is_git_tracked(host, "AGENTS.md") {
                drift.push(AGENTS_DELETED_DRIFT.to_string());
                AgentsOutcome::Drift
            } else {
                fs::write(&agents_target, HOST_AGENTS)
                    .with_context(|| format!("install: writing {}", agents_target.display()))?;
                AgentsOutcome::Installed
            }
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("install: probing {}", agents_target.display()))
        }
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::remove_file(&agents_target)
                .with_context(|| format!("install: replacing {}", agents_target.display()))?;
            fs::write(&agents_target, HOST_AGENTS)
                .with_context(|| format!("install: writing {}", agents_target.display()))?;
            AgentsOutcome::Installed
        }
        Ok(meta) if !meta.is_file() => AgentsOutcome::Skipped,
        Ok(_) => {
            if fs::read(&agents_target)?.as_slice() == HOST_AGENTS {
                AgentsOutcome::Current
            } else {
                AgentsOutcome::Drift
            }
        }
    };

    install_manifest(host)?;
    let gitignore_added = ensure_gitignore(host, &package.names, host_gitignore)?;

    Ok(InstallReport {
        host: host.to_path_buf(),
        omp_dir: omp,
        installed_files,
        skills: package.names.clone(),
        agents,
        gitignore_added,
        drift,
        removed,
    })
}

/// Copies one embedded payload tree as real files, writing the files whose
/// bytes differ, preserving a git-tracked host file, and deleting an untracked
/// file the package no longer ships. Returns the number of files written.
fn install_payload(
    dir: &Dir<'static>,
    target: &Path,
    host: &Path,
    label: &str,
    drift: &mut Vec<String>,
) -> Result<usize> {
    let mut files = Vec::new();
    collect_files(dir, &mut files);
    // The payload is written and pruned below a real directory: a symlinked
    // payload directory is replaced before any entry is read or removed, so
    // neither a write nor a removal reaches the link target.
    if !files.is_empty() {
        ensure_real_dir(target)?;
    }
    let shipped: BTreeSet<String> = files.iter().map(|(relative, _)| relative.clone()).collect();
    let mut written = 0usize;
    for (relative, contents) in &files {
        let destination = target.join(relative.as_str());
        if is_identical_file(&destination, contents)? {
            continue;
        }
        let relative_label = format!("{label}/{relative}");
        if is_git_tracked(host, &relative_label) {
            drift.push(tracked_drift(&relative_label));
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(&destination) {
            if meta.file_type().is_symlink() || meta.is_dir() {
                remove_entry(&destination)?;
            }
        }
        let parent = destination.parent().unwrap_or(target);
        ensure_real_dir(parent)?;
        fs::write(&destination, contents)
            .with_context(|| format!("install: writing {}", destination.display()))?;
        written += 1;
    }
    let mut existing = Vec::new();
    collect_entries(target, "", &mut existing)?;
    for relative in existing {
        if shipped.contains(&relative) {
            continue;
        }
        let path = target.join(&relative);
        let relative_label = format!("{label}/{relative}");
        if is_git_tracked(host, &relative_label) {
            drift.push(tracked_drift(&relative_label));
            continue;
        }
        remove_entry(&path)?;
        written += 0;
    }
    Ok(written)
}

/// Deletes every untracked file under one `.omp` prefix that the package no
/// longer ships; a git-tracked file is preserved and reported as drift.
fn remove_stale_package_files(
    host: &Path,
    omp: &Path,
    prefix: &str,
    directory: &Path,
    drift: &mut Vec<String>,
) -> Result<usize> {
    let package = package();
    let shipped: BTreeSet<&str> = package
        .files
        .iter()
        .filter_map(|(relative, _)| relative.strip_prefix(prefix))
        .collect();
    let mut existing = Vec::new();
    collect_entries(directory, "", &mut existing)?;
    let mut removed = 0usize;
    for relative in existing {
        if shipped.contains(relative.as_str()) {
            continue;
        }
        let label = format!(".omp/{prefix}{relative}");
        if is_git_tracked(host, &label) {
            drift.push(tracked_drift(&label));
            continue;
        }
        remove_entry(&directory.join(&relative))?;
        removed += 1;
    }
    let _ = omp;
    Ok(removed)
}

/// Whether `relative` is a file in the host's git index. A host without git,
/// or outside a work tree, tracks nothing.
fn is_git_tracked(host: &Path, relative: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(host)
        .args(["ls-files", "--error-unmatch", "--", relative])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Records the installed version in `<host>/.devboard/devboard.json`.
///
/// A source checkout keeps its checked-in `package.json` marker instead; the
/// manifest is written only when no source marker is present, so a canonical
/// checkout is never mistaken for an installed prefix.
fn install_manifest(host: &Path) -> Result<()> {
    let prefix = host.join(".devboard");
    if prefix.join("package.json").is_file() {
        return Ok(());
    }
    let path = prefix.join("devboard.json");
    let text = format!(
        "{}\n",
        crate::jsjson::stringify(&serde_json::json!({
            "name": "@dsdenes/devboard",
            "version": env!("CARGO_PKG_VERSION"),
        }))
    );
    // A release install already wrote the version it installed; a source-tree
    // install must never downgrade it.
    if fs::symlink_metadata(&path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
    {
        return Ok(());
    }
    ensure_real_dir(&prefix)?;
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink() || meta.is_dir() {
            remove_entry(&path)?;
        }
    }
    fs::write(&path, text).with_context(|| format!("install: writing {}", path.display()))
}

/// The host ignore lines the installed tree needs. `/.devboard` covers
/// everything an install writes into a host prefix: the prompts and extensions
/// payload, the binary under `bin`, the version manifest, and the `.tmp` state
/// directory. A canonical source checkout is its own harness source, so it
/// never ignores that prefix; it ignores only the payload subpaths an install
/// creates there, and its prompts tree stays visible to git. The `.omp` entries
/// cover wrappers, extensions, and the MCP configuration. A rerun adds nothing.
fn baseline_ignore_lines(host: &Path, names: &[String]) -> Vec<String> {
    let mut lines = if is_canonical_checkout(host) {
        vec![
            "/.devboard/extensions".to_string(),
            "/.devboard/devboard.json".to_string(),
        ]
    } else {
        vec!["/.devboard".to_string()]
    };
    lines.push("/.omp/commands".to_string());
    lines.push("/.omp/extensions".to_string());
    lines.push("/.omp/mcp.json".to_string());
    for name in names {
        lines.push(format!("/.omp/skills/{name}"));
    }
    lines
}

/// Read the host `.gitignore` before the install's first write. A symlink is
/// followed to the regular file it names, exactly as `install.sh` treats it; a
/// missing file is an empty baseline. A dangling link, a directory, an
/// unreadable file, and any other non-regular entry are refused here, so the
/// run leaves the host untouched and the message names the fix.
fn read_host_gitignore(host: &Path) -> Result<Option<Vec<u8>>> {
    let path = host.join(".gitignore");
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("install: probing {}", path.display())),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                match fs::metadata(&path) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => bail!(
                        "install: {} is a dangling symlink; point it at a regular file or replace it",
                        path.display()
                    ),
                    Err(error) => {
                        return Err(error)
                            .with_context(|| format!("install: probing {}", path.display()))
                    }
                    Ok(resolved) if !resolved.is_file() => bail!(
                        "install: {} is a symlink to a non-regular file; point it at a regular file or replace it",
                        path.display()
                    ),
                    Ok(_) => {}
                }
            } else if !meta.is_file() {
                bail!(
                    "install: {} is not a regular file; replace it with one or a symlink to one",
                    path.display()
                );
            }
            fs::read(&path)
                .map(Some)
                .with_context(|| format!("install: reading {}", path.display()))
        }
    }
}

/// Append one ignore line per installed entry that the host `.gitignore` does
/// not already carry, writing through the preflight read. A rerun appends
/// nothing.
fn ensure_gitignore(
    host: &Path,
    names: &[String],
    existing: Option<Vec<u8>>,
) -> Result<Vec<String>> {
    let ignore_path = host.join(".gitignore");
    let existing = existing.unwrap_or_default();
    let lines: Vec<&[u8]> = existing.split(|byte| *byte == b'\n').collect();
    let mut added = Vec::new();
    for entry in baseline_ignore_lines(host, names) {
        if lines.contains(&entry.as_bytes()) {
            continue;
        }
        added.push(entry);
    }
    if added.is_empty() {
        return Ok(added);
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.push(b'\n');
    }
    for entry in &added {
        updated.extend_from_slice(entry.as_bytes());
        updated.push(b'\n');
    }
    fs::write(&ignore_path, &updated)
        .with_context(|| format!("install: writing {}", ignore_path.display()))?;
    Ok(added)
}

/// Probe one container a doctor comparison reads. A missing entry, a symlink,
/// and a non-directory are failures named by `label`; only a real directory
/// answers `true`, so no comparison ever follows a link out of the host.
fn probe_container(label: &str, path: &Path, failures: &mut Vec<String>) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            failures.push(format!("{label} is missing"));
            Ok(false)
        }
        Err(error) => Err(error).with_context(|| format!("doctor: probing {}", path.display())),
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            failures.push(format!("{label} is not a real directory"));
            Ok(false)
        }
        Ok(_) => Ok(true),
    }
}

/// Compare every shipped managed skill with the host copy. A missing file, a
/// differing byte, an extra entry, or a symlink is a failure; a skill the
/// package does not ship is never inspected.
pub fn doctor(host: Option<&Path>) -> Result<DoctorReport> {
    doctor_with_env(host, &std::env::vars().collect())
}

/// Doctor against one explicit environment. Tests use it so an inherited
/// forge address cannot change what a fixture proves.
pub fn doctor_with_env(
    host: Option<&Path>,
    environment: &std::collections::HashMap<String, String>,
) -> Result<DoctorReport> {
    let host = resolve_host(host)?;
    let package = package();
    let omp = host.join(".omp");
    let mut report = DoctorReport {
        host: host.clone(),
        skills: package.names.clone(),
        failures: Vec::new(),
        drift: Vec::new(),
    };

    let skills_dir = omp.join("skills");
    if probe_container(".omp/skills", &skills_dir, &mut report.failures)? {
        for skill in &package.skills {
            let actual = skills_dir.join(&skill.name);
            let label = format!(".omp/skills/{}", skill.name);
            if !probe_container(&label, &actual, &mut report.failures)? {
                continue;
            }
            compare_tree(&label, &skill.files, &actual, &mut report.failures)?;
        }
        // The marked namespace is package-owned everywhere else, so a
        // `devboard-` entry the package no longer ships is the stale entry
        // install deletes. An unmarked skill belongs to the host and is never
        // inspected.
        let shipped: BTreeSet<&str> = package
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect();
        for entry in fs::read_dir(&skills_dir)
            .with_context(|| format!("doctor: reading {}", skills_dir.display()))?
        {
            let entry =
                entry.with_context(|| format!("doctor: reading {}", skills_dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with(MANAGED_SKILL_PREFIX) || shipped.contains(name.as_str()) {
                continue;
            }
            report
                .failures
                .push(format!(".omp/skills/{name} is not shipped by the package"));
        }
    }

    for (label, prefix) in [
        (".omp/commands", "commands/"),
        (".omp/extensions", "extensions/"),
    ] {
        let expected: Vec<(String, &'static [u8])> = package
            .files
            .iter()
            .filter_map(|(relative, contents)| {
                relative
                    .strip_prefix(prefix)
                    .map(|inside| (inside.to_string(), *contents))
            })
            .collect();
        let actual = omp.join(prefix.trim_end_matches('/'));
        if !probe_container(label, &actual, &mut report.failures)? {
            continue;
        }
        compare_tree(label, &expected, &actual, &mut report.failures)?;
    }

    for (label, dir, relative) in [(".devboard/prompts", &PROMPTS, "prompts")] {
        let mut expected = Vec::new();
        collect_files(dir, &mut expected);
        expected.sort_by(|left, right| left.0.cmp(&right.0));
        let actual = host.join(".devboard").join(relative);
        if !probe_container(label, &actual, &mut report.failures)? {
            continue;
        }
        compare_tree(label, &expected, &actual, &mut report.failures)?;
    }

    if let Some((_, contents)) = package
        .files
        .iter()
        .find(|(relative, _)| relative == "mcp.json")
    {
        let actual = omp.join("mcp.json");
        match fs::symlink_metadata(&actual) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                report.failures.push(".omp/mcp.json is missing".to_string());
            }
            Err(error) => {
                return Err(error).with_context(|| format!("doctor: probing {}", actual.display()))
            }
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
                report
                    .failures
                    .push(".omp/mcp.json is not a real file".to_string());
            }
            Ok(_) => {
                if fs::read(&actual)?.as_slice() != *contents {
                    report
                        .failures
                        .push(".omp/mcp.json differs from the installed copy".to_string());
                }
            }
        }
    }

    doctor_registration(&host, environment, &mut report);
    doctor_layout(&host, &mut report);
    doctor_git_root(&host, &mut report);
    doctor_omp(environment, &mut report);
    let release = doctor_release(environment, &mut report);
    doctor_version(
        &host,
        release.as_ref().map(|release| release.version.as_str()),
        &mut report,
    );
    doctor_dashboard(&host, &mut report);
    doctor_update_failure(&host, &mut report);

    // No runtime extension is shipped, so any entry left under
    // `.devboard/extensions` is stale.
    let legacy_extensions = host.join(".devboard/extensions");
    if let Ok(meta) = fs::symlink_metadata(&legacy_extensions) {
        if meta.file_type().is_symlink() {
            report
                .failures
                .push(".devboard/extensions is a symlink".to_string());
        } else if meta.is_dir() {
            let mut entries = Vec::new();
            collect_entries(&legacy_extensions, "", &mut entries)?;
            for relative in entries {
                report.failures.push(format!(
                    ".devboard/extensions/{relative} is not shipped by the package"
                ));
            }
        }
    }

    let agents = host.join("AGENTS.md");
    match fs::symlink_metadata(&agents) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if is_git_tracked(&host, "AGENTS.md") {
                report.drift.push(AGENTS_DELETED_DRIFT.to_string());
            } else {
                report
                    .failures
                    .push("AGENTS.md is missing; run install".to_string());
            }
        }
        Err(error) => {
            return Err(error).with_context(|| format!("doctor: probing {}", agents.display()))
        }
        Ok(meta) if meta.file_type().is_symlink() => {
            report
                .failures
                .push("AGENTS.md is a symlink; run install".to_string());
        }
        Ok(meta) if !meta.is_file() => {
            report
                .failures
                .push("AGENTS.md is not a regular file".to_string());
        }
        Ok(_) => {
            if fs::read(&agents)?.as_slice() != HOST_AGENTS {
                report
                    .drift
                    .push("AGENTS.md differs from the template (left unchanged)".to_string());
            }
        }
    }

    // A package file the host tracks is the host's content, not an install
    // failure: it is reported as drift, exactly like AGENTS.md. That covers an
    // entry the package no longer ships as well, because install preserves a
    // tracked one and removes only an untracked one, so the host's own stale
    // file is the same drift sentence install printed and never a broken
    // payload.
    let mut failures = Vec::new();
    for failure in std::mem::take(&mut report.failures) {
        let label = failure
            .strip_suffix(" differs from the installed copy")
            .or_else(|| failure.strip_suffix(" is not shipped by the package"));
        if let Some(label) = label {
            // The `devboard-` prefixed skills are package-owned: the package
            // always wins their name, so a tracked difference or a tracked
            // extra entry there is a failure, never host drift. Any other
            // package file a host tracks is the host's content and is
            // reported as drift.
            let marked_skill = label
                .strip_prefix(".omp/skills/")
                .is_some_and(|skill| skill.starts_with(MANAGED_SKILL_PREFIX));
            if !marked_skill && is_git_tracked(&host, label) {
                report.drift.push(tracked_drift(label));
                continue;
            }
        }
        failures.push(failure);
    }
    report.failures = failures;
    Ok(report)
}

/// The bound the managed registration gets before doctor reports it stuck.
const REGISTRATION_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

/// Runs the host's managed `mcpServers.devboard` registration once, so a
/// registration that resolves no harness fails doctor instead of passing.
///
/// The check applies to a host that carries a harness of its own: a source
/// checkout's `.devboard/Cargo.toml`, an installed `.devboard/bin/devboard`, or
/// a built `target/release|debug/devboard`. A plain installed payload carries
/// only `devboard.json` and reaches its harness through `PATH`, so it proves
/// nothing about the registration and is left alone.
fn doctor_registration(
    host: &Path,
    environment: &std::collections::HashMap<String, String>,
    report: &mut DoctorReport,
) {
    if !host_carries_harness(host) {
        return;
    }
    let path = host.join(".omp/mcp.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(config) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let Some(server) = config
        .get("mcpServers")
        .and_then(|servers| servers.get("devboard"))
    else {
        report
            .failures
            .push(".omp/mcp.json declares no mcpServers.devboard".to_string());
        return;
    };
    let Some(command) = server.get("command").and_then(|value| value.as_str()) else {
        report
            .failures
            .push(".omp/mcp.json mcpServers.devboard has no command".to_string());
        return;
    };
    let args: Vec<String> = server
        .get("args")
        .and_then(|value| value.as_array())
        .map(|args| {
            args.iter()
                .filter_map(|arg| arg.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    match run_registration(host, command, &args, environment) {
        Ok(RegistrationOutcome::Ready) => {}
        Ok(RegistrationOutcome::Failed(first)) => report.failures.push(format!(
            ".omp/mcp.json mcpServers.devboard does not start a harness: {first}"
        )),
        Ok(RegistrationOutcome::Stuck) => report.failures.push(format!(
            ".omp/mcp.json mcpServers.devboard did not answer within {} s",
            REGISTRATION_DEADLINE.as_secs()
        )),
        Err(error) => report.failures.push(format!(
            ".omp/mcp.json mcpServers.devboard could not run: {error}"
        )),
    }
}

/// True when the host owns a harness executable or a harness source tree.
fn host_carries_harness(host: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    let prefix = host.join(".devboard");
    let executable = |relative: &str| -> bool {
        let Ok(metadata) = fs::metadata(prefix.join(relative)) else {
            return false;
        };
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    };
    prefix.join("Cargo.toml").is_file()
        || executable("bin/devboard")
        || executable("target/release/devboard")
        || executable("target/debug/devboard")
}

/// What one registration run observed.
enum RegistrationOutcome {
    /// The registered command exited 0.
    Ready,
    /// The registered command exited nonzero; carries its first stderr line.
    Failed(String),
    /// The registered command outlived the doctor deadline.
    Stuck,
}

/// Runs one registered command with the host as cwd, no stdin, and no stdout,
/// and keeps its first stderr line.
fn run_registration(
    host: &Path,
    command: &str,
    args: &[String],
    environment: &std::collections::HashMap<String, String>,
) -> std::io::Result<RegistrationOutcome> {
    let mut child = std::process::Command::new(command)
        .args(args)
        .current_dir(host)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .env_clear()
        .envs(environment)
        .spawn()?;
    let deadline = std::time::Instant::now() + REGISTRATION_DEADLINE;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        use std::io::Read;
        let _ = pipe.read_to_string(&mut stderr);
    }
    match status {
        None => Ok(RegistrationOutcome::Stuck),
        Some(status) if status.success() => Ok(RegistrationOutcome::Ready),
        Some(_) => Ok(RegistrationOutcome::Failed(
            stderr
                .lines()
                .next()
                .unwrap_or("it printed no diagnostic")
                .trim()
                .to_string(),
        )),
    }
}

/// `.devboard` and `.omp` must be real directories, never symlinks into a
/// checkout.
fn doctor_layout(host: &Path, report: &mut DoctorReport) {
    for name in [".devboard", ".omp"] {
        let path = host.join(name);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                report.failures.push(format!("layout: {name} is missing"));
            }
            Err(error) => {
                report
                    .failures
                    .push(format!("layout: cannot read {name}: {error}"));
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                report.failures.push(format!("layout: {name} is a symlink"));
            }
            Ok(meta) if !meta.is_dir() => {
                report
                    .failures
                    .push(format!("layout: {name} is not a real directory"));
            }
            Ok(_) => {}
        }
    }
}

/// The host must be a git checkout root.
fn doctor_git_root(host: &Path, report: &mut DoctorReport) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(host)
        .args(["rev-parse", "--show-toplevel"])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let top = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let top = fs::canonicalize(&top).unwrap_or_else(|_| PathBuf::from(&top));
            if top != host {
                // A fixture host under a checkout is a real install target too;
                // the nested path is reported so an operator sees it, but it
                // does not fail an otherwise healthy payload.
                report.drift.push(format!(
                    "git: {} is not the checkout root ({} is)",
                    host.display(),
                    top.display()
                ));
            }
        }
        Ok(output) => report.failures.push(format!(
            "git: {} is not a git checkout root: {}",
            host.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(error) => report.failures.push(format!("git: {error}")),
    }
}

/// The `omp` CLI the installed commands need: a version and a readable usage
/// summary, resolved through the environment doctor was handed.
fn doctor_omp(environment: &std::collections::HashMap<String, String>, report: &mut DoctorReport) {
    let Some(omp) = crate::forge::find_on_path("omp", environment) else {
        report
            .failures
            .push("omp --version: omp is not on PATH".to_string());
        return;
    };
    for (label, args) in [
        ("omp --version", vec!["--version"]),
        ("omp usage", vec!["usage"]),
    ] {
        let output = std::process::Command::new(&omp)
            .args(&args)
            .env_clear()
            .envs(environment)
            .output();
        match output {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
                let first = detail.lines().next().unwrap_or("no diagnostic").to_string();
                report.failures.push(format!("{label}: {first}"));
            }
            Err(error) => report.failures.push(format!("{label}: {error}")),
        }
    }
}

/// Checks that a configured release source answers with a readable manifest
/// and an artifact that matches its SHA-256. No source configured means the
/// check is skipped.
fn doctor_release(
    environment: &std::collections::HashMap<String, String>,
    report: &mut DoctorReport,
) -> Option<crate::release::ReleaseInfo> {
    let local = environment
        .get("DEVBOARD_RELEASE_URL")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if let Some(local) = local {
        let path = PathBuf::from(local.strip_prefix("file://").unwrap_or(&local))
            .join(crate::release::MANIFEST_ASSET);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let parsed = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|value| crate::release::ReleaseInfo::from_manifest(&value));
                match parsed {
                    Some(release) => {
                        doctor_release_artifact(environment, report, &release);
                        return Some(release);
                    }
                    None => report.failures.push(format!(
                        "release: {} is not a release manifest",
                        path.display()
                    )),
                }
            }
            Err(error) => report
                .failures
                .push(format!("release: cannot read {}: {error}", path.display())),
        }
        return None;
    }
    let source = crate::updates::manifest_source(environment)?;
    // A default public GitHub read is opportunistic: until the first release
    // carries the manifest, a host with no forge configured still passes.
    let default_public = source.forge == crate::release::ReleaseForge::GitHub
        && !environment.contains_key("DEVBOARD_GITHUB_API_URL")
        && !environment.contains_key("DEVBOARD_GITHUB_DOWNLOAD_URL");
    let outcome = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok();
        runtime.map(|runtime| runtime.block_on(crate::release::latest_manifest(&source)))
    })
    .join()
    .ok()
    .flatten();
    match outcome {
        Some(Ok(release)) => {
            doctor_release_artifact(environment, report, &release);
            Some(release)
        }
        Some(Err(error)) => {
            if default_public && error.contains("HTTP 404") {
                report
                    .drift
                    .push("release: no public release manifest is published yet".to_string());
            } else {
                report.failures.push(format!("release: {error}"));
            }
            None
        }
        None => {
            report
                .failures
                .push("release: cannot start the release check".to_string());
            None
        }
    }
}

/// Downloads the platform artifact and proves its digest.
fn doctor_release_artifact(
    environment: &std::collections::HashMap<String, String>,
    report: &mut DoctorReport,
    release: &crate::release::ReleaseInfo,
) {
    let Some(source) = crate::updates::manifest_source(environment) else {
        return;
    };
    let asset = match release.asset_for_this_platform() {
        Ok(Some(asset)) => asset.clone(),
        Ok(None) => {
            report.failures.push(format!(
                "release artifact: {} carries no artifact for this platform",
                release.version
            ));
            return;
        }
        Err(error) => {
            report.failures.push(format!("release artifact: {error}"));
            return;
        }
    };
    let expected = asset.sha256.clone();
    let release = release.clone();
    let outcome = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok();
        runtime.map(|runtime| {
            runtime.block_on(crate::release::download_release_asset(
                &source, &release, &asset,
            ))
        })
    })
    .join()
    .ok()
    .flatten();
    match outcome {
        Some(Ok(bytes)) => {
            if !crate::release::verify_sha256(&bytes, &expected) {
                report.failures.push(
                    "release artifact: the downloaded bytes do not match their SHA-256".to_string(),
                );
            }
        }
        Some(Err(error)) => report.failures.push(format!("release artifact: {error}")),
        None => report
            .failures
            .push("release artifact: cannot start the download".to_string()),
    }
}

/// The version recorded beside the installed binary, and whether the recorded
/// dashboard runs it.
fn doctor_version(host: &Path, latest: Option<&str>, report: &mut DoctorReport) {
    let prefix = host.join(".devboard");
    if prefix.join("package.json").is_file() {
        // A source checkout records its version in the checked-in marker.
        return;
    }
    let installed = crate::release::installed_version(&prefix);
    let Some(installed) = installed else {
        report
            .failures
            .push("installed version: .devboard/devboard.json is missing; run install".to_string());
        return;
    };
    if let Some(latest) = latest {
        if crate::release::is_newer_version(latest, Some(installed.as_str())) {
            report.failures.push(format!(
                "version: installed {installed} is older than the latest release {latest}"
            ));
        }
    }
    let state_dir = host.join(".devboard").join(".tmp");
    let Ok(text) = fs::read_to_string(state_dir.join("version.json")) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        report
            .failures
            .push("installed version: .devboard/.tmp/version.json is invalid".to_string());
        return;
    };
    let running = value.get("running").and_then(|value| value.as_str());
    if let Some(running) = running {
        if running != installed {
            report.failures.push(format!(
                "stale: the dashboard runs {running} but {installed} is installed"
            ));
        }
    }
}

/// A recorded dashboard must have a live pid and an answering port.
fn doctor_dashboard(host: &Path, report: &mut DoctorReport) {
    let state_dir = host.join(".devboard").join(".tmp");
    let Ok(text) = fs::read_to_string(state_dir.join("version.json")) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    if let Some(pid) = value.get("pid").and_then(|value| value.as_u64()) {
        let pid = pid as u32;
        if !crate::supervision::live_process(pid) {
            report
                .failures
                .push(format!("dashboard: recorded pid {pid} is not running"));
            return;
        }
    }
    if let Some(port) = value.get("port").and_then(|value| value.as_u64()) {
        let port = port as u16;
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        if std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(500))
            .is_err()
        {
            report
                .failures
                .push(format!("dashboard: nothing answers on port {port}"));
        }
    }
}

/// The most recent update outcome in this host's journal. A trailing failure
/// fails doctor; a later success clears it. The live journal rotates aside past
/// its size bound, so the newest record may sit in a rotated file.
fn doctor_update_failure(host: &Path, report: &mut DoctorReport) {
    let state_dir = host.join(".devboard").join(".tmp");
    if let Some(failure) = crate::journal::last_update_failure(&state_dir, host) {
        report.failures.push(format!("update: {failure}"));
    }
}

/// Record every expected file that is missing, differing, or not a real file,
/// then every existing entry the package does not ship.
fn compare_tree(
    label: &str,
    expected: &[(String, &'static [u8])],
    root: &Path,
    failures: &mut Vec<String>,
) -> Result<()> {
    let mut expected_set: BTreeSet<&str> = BTreeSet::new();
    for (relative, contents) in expected {
        expected_set.insert(relative.as_str());
        let target = root.join(relative.as_str());
        match fs::symlink_metadata(&target) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                failures.push(format!("{label}/{relative} is missing"));
            }
            Err(error) => {
                return Err(error).with_context(|| format!("doctor: probing {}", target.display()))
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                failures.push(format!("{label}/{relative} is a symlink"));
            }
            Ok(meta) if !meta.is_file() => {
                failures.push(format!("{label}/{relative} is not a real file"));
            }
            Ok(_) => {
                if fs::read(&target)?.as_slice() != *contents {
                    failures.push(format!(
                        "{label}/{relative} differs from the installed copy"
                    ));
                }
            }
        }
    }
    let expected_dirs = expected_dirs(expected_set.iter().copied());
    let mut actual = Vec::new();
    walk_entries(root, "", &mut actual)?;
    for (relative, _) in actual {
        if !expected_set.contains(relative.as_str()) && !expected_dirs.contains(&relative) {
            failures.push(format!("{label}/{relative} is not shipped by the package"));
        }
    }
    Ok(())
}

/// The containers an expected file list needs: every parent component of
/// every file, as `/`-joined relative paths. `install` and `doctor` share it,
/// so an entry the package does not ship is the same mismatch in both.
fn expected_dirs<'a>(files: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let mut dirs = BTreeSet::new();
    for relative in files {
        let mut parts: Vec<&str> = relative.split('/').collect();
        parts.pop();
        let mut accumulated = String::new();
        for part in parts {
            if !accumulated.is_empty() {
                accumulated.push('/');
            }
            accumulated.push_str(part);
            dirs.insert(accumulated.clone());
        }
    }
    dirs
}

/// Every entry below `root` as a `/`-joined relative path and whether it is a
/// directory.
fn walk_entries(root: &Path, prefix: &str, out: &mut Vec<(String, bool)>) -> Result<()> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("doctor: reading {}", root.display()))
        }
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("doctor: reading {}", root.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let file_type = entry
            .file_type()
            .with_context(|| format!("doctor: probing {}", entry.path().display()))?;
        let is_dir = file_type.is_dir();
        out.push((relative.clone(), is_dir));
        if is_dir {
            walk_entries(&entry.path(), &relative, out)?;
        }
    }
    Ok(())
}

/// Every non-directory entry below `root`, as `/`-joined relative paths.
fn collect_entries(root: &Path, prefix: &str, out: &mut Vec<String>) -> Result<()> {
    let mut entries = Vec::new();
    walk_entries(root, prefix, &mut entries)?;
    out.extend(
        entries
            .into_iter()
            .filter(|(_, is_dir)| !is_dir)
            .map(|(relative, _)| relative),
    );
    Ok(())
}

/// True when `destination` is exactly the package tree `skill`: every shipped
/// file present with identical bytes, no extra entry, no symlink.
fn skill_matches(skill: &ShippedSkill, destination: &Path) -> Result<bool> {
    match fs::symlink_metadata(destination) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("install: probing {}", destination.display()))
        }
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => return Ok(false),
        Ok(_) => {}
    }
    let files: BTreeSet<&str> = skill
        .files
        .iter()
        .map(|(relative, _)| relative.as_str())
        .collect();
    let dirs = expected_dirs(files.iter().copied());
    for (relative, contents) in &skill.files {
        let target = destination.join(relative.as_str());
        match fs::symlink_metadata(&target) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => {
                return Err(error).with_context(|| format!("install: probing {}", target.display()))
            }
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => return Ok(false),
            Ok(_) => {
                if fs::read(&target)?.as_slice() != *contents {
                    return Ok(false);
                }
            }
        }
    }
    entries_are_expected(destination, "", &files, &dirs)
}

fn entries_are_expected(
    root: &Path,
    prefix: &str,
    files: &BTreeSet<&str>,
    dirs: &BTreeSet<String>,
) -> Result<bool> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("install: reading {}", root.display()))
        }
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("install: reading {}", root.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let file_type = entry
            .file_type()
            .with_context(|| format!("install: probing {}", entry.path().display()))?;
        if file_type.is_symlink() {
            return Ok(false);
        }
        if file_type.is_dir() {
            if !dirs.contains(&relative) {
                return Ok(false);
            }
            if !entries_are_expected(&entry.path(), &relative, files, dirs)? {
                return Ok(false);
            }
            continue;
        }
        if !files.contains(relative.as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Remove a file, symlink, or directory without ever following a symlink.
fn remove_entry(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("install: probing {}", path.display())),
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)
            .with_context(|| format!("install: removing {}", path.display())),
        Ok(_) => {
            fs::remove_file(path).with_context(|| format!("install: removing {}", path.display()))
        }
    }
}

/// True when `path` is a regular, non-symlink file holding `contents`.
fn is_identical_file(path: &Path, contents: &[u8]) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("install: probing {}", path.display())),
        Ok(meta) if meta.is_file() => Ok(fs::read(path)
            .with_context(|| format!("install: reading {}", path.display()))?
            .as_slice()
            == contents),
        Ok(_) => Ok(false),
    }
}

/// Create `path` and every missing ancestor as real directories. A symlink or
/// a file in the way is replaced, so a write can never escape the host root.
fn ensure_real_dir(path: &Path) -> Result<()> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => continue,
            Ok(_) => {
                fs::remove_file(&current)
                    .with_context(|| format!("install: replacing {}", current.display()))?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("install: probing {}", current.display()))
            }
        }
        fs::create_dir(&current)
            .with_context(|| format!("install: creating {}", current.display()))?;
    }
    Ok(())
}
