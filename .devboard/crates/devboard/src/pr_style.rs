//! `devboard pr-style`: write a repository's PR style skill from its most
//! recently merged pull requests.
//!
//! The output is a portable Agent Skill (`SKILL.md` with YAML frontmatter) at
//! `<target>/.agents/skills/pr-style-profile/SKILL.md`, the directory the
//! skills.sh ecosystem discovers. Every number, rule, and exemplar comes from
//! merged pull requests; nothing is invented.
//!
//! Reads only. Every forge request is a `GET`. The analyzer runs no command from
//! the target project, so the target stack can be anything.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

const ANALYZER_NAME: &str = "pr-style";
/// The OMP command that runs the analyzer, which the produced skill names.
const COMMAND_NAME: &str = "discover-pr-style";
const PROFILE_NAME: &str = "pr-style-profile";
const OUT_NAME: &str = "SKILL.md";
const SKILLS_DIR: [&str; 2] = [".agents", "skills"];
const DEFAULT_LIMIT: usize = 100;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

const USAGE: &str = "\
Usage: devboard pr-style [options]

Read the most recent merged pull requests of a repository and write
.agents/skills/<profile-name>/SKILL.md, a portable PR style skill whose frontmatter
and body describe what this repository merges.

Options:
  --repo <path|url>   Repository checkout path (default: current directory),
                      GitHub owner/name shorthand, or forge URL,
                      e.g. https://github.com/owner/repo
  --out <file>        Output file. Defaults to <repo>/.agents/skills/pr-style-profile/SKILL.md
                      for a checkout, or ./.agents/skills/<profile-name>/SKILL.md for a URL
                      or owner/name target, where <profile-name> is pr-style-profile-<host>-<project>.
                      Keep the parent directory name equal to the frontmatter name.
  --forge <name>      Force the forge: github, gitlab, gitea, bitbucket, azure. Use for self-hosted hosts
                      whose name does not identify the forge.
  --limit <n>         Number of merged pull requests to sample (default 100).
  --json              Print the structured profile the Discover PR Style agent
                      stages, and write no file. The body and the facts are the
                      same analyzer output the skill file carries.
  -h, --help          Print this help.

Forge credentials are read from the environment only, never printed:
  GitHub     gh CLI session, else GH_TOKEN or GITHUB_TOKEN
  GitLab     glab CLI session, else GITLAB_TOKEN (PRIVATE-TOKEN) or GITLAB_OAUTH_TOKEN (Bearer)
  Gitea      GITEA_TOKEN (optional for public repositories)
  Bitbucket  BITBUCKET_ACCESS_TOKEN (Bearer), else BITBUCKET_USERNAME + BITBUCKET_API_TOKEN (Basic)
  Azure      AZURE_DEVOPS_EXT_PAT (Basic), else SYSTEM_ACCESSTOKEN (Bearer)
";

/// One forge the analyzer reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Forge {
    Github,
    Gitlab,
    Gitea,
    Bitbucket,
    Azure,
}

impl Forge {
    fn as_str(self) -> &'static str {
        match self {
            Forge::Github => "github",
            Forge::Gitlab => "gitlab",
            Forge::Gitea => "gitea",
            Forge::Bitbucket => "bitbucket",
            Forge::Azure => "azure",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "github" => Some(Forge::Github),
            "gitlab" => Some(Forge::Gitlab),
            "gitea" => Some(Forge::Gitea),
            "bitbucket" => Some(Forge::Bitbucket),
            "azure" => Some(Forge::Azure),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetKind {
    Path,
    Url,
}

/// A repository URL split into the parts a forge API needs.
#[derive(Clone, Debug)]
struct Remote {
    scheme: String,
    host: String,
    port: String,
    segments: Vec<String>,
    raw: String,
}

impl Remote {
    /// The origin's base URL, honoring the scheme it was cloned with.
    fn base(&self) -> String {
        if self.port.is_empty() {
            format!("{}://{}", self.scheme, self.host)
        } else {
            format!("{}://{}:{}", self.scheme, self.host, self.port)
        }
    }
}

#[derive(Clone, Debug)]
struct Project {
    owner: String,
    repo: String,
    project: String,
    azure_org: Option<String>,
    azure_project: Option<String>,
}

#[derive(Clone, Debug)]
struct Target {
    kind: TargetKind,
    path: Option<PathBuf>,
    remote: Option<Remote>,
    forge: Option<Forge>,
    project: Option<Project>,
}

#[derive(Clone, Debug)]
struct FileChange {
    path: String,
    additions: i64,
    deletions: i64,
}

#[derive(Clone, Debug, Default)]
struct Record {
    number: i64,
    title: String,
    body: String,
    url: String,
    merged_at: Option<String>,
    additions: Option<i64>,
    deletions: Option<i64>,
    changed_files: Option<i64>,
    files: Vec<FileChange>,
    labels: Vec<String>,
    draft: bool,
    head_ref: String,
    base_ref: String,
    author: String,
    author_is_bot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceKind {
    Forge,
    Git,
}

/// One analyzed sample and where it came from.
#[derive(Clone, Debug)]
struct Source {
    records: Vec<Record>,
    source_kind: SourceKind,
    auth_source: String,
    selection: String,
    unavailable: Option<String>,
}

#[derive(Clone, Debug)]
struct Options {
    repo: String,
    out: Option<PathBuf>,
    forge: Option<Forge>,
    limit: usize,
    json: bool,
}

/// Runs `devboard pr-style`. Usage errors exit 2; an analysis that writes
/// nothing exits 1; success prints two lines and returns.
pub async fn command(args: &[String]) -> Result<()> {
    let options = parse_args(args);
    let target = resolve_target(&options.repo, options.forge);
    let target = match target {
        Ok(target) => target,
        Err(error) => fail(&error.to_string(), 1),
    };
    let out_path = options
        .out
        .clone()
        .map(|path| absolute(&path))
        .unwrap_or_else(|| default_out_path(&target));

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(FETCH_TIMEOUT)
        .user_agent(ANALYZER_NAME)
        .build()
        .context("building the HTTP client")?;

    let source = match fetch_forge(&client, &target, options.limit).await {
        Ok(source) => source,
        Err(error) => {
            let reason = error.to_string();
            let records = git_fallback(&target, options.limit);
            if records.is_empty() {
                fail(
                    &format!(
                        "{reason}\nNo merged pull request could be recovered from git history either. Nothing was written."
                    ),
                    2,
                );
            }
            eprintln!("pr-style: warning: {reason}");
            eprintln!(
                "pr-style: warning: falling back to git history; descriptions and authors are unknown."
            );
            Source {
                records,
                source_kind: SourceKind::Git,
                auth_source: "git history".to_string(),
                selection: "`git log` (squash and merge commits)".to_string(),
                unavailable: Some(reason),
            }
        }
    };

    let mut sample = source.records.clone();
    sort_by_merged(&mut sample);
    sample.truncate(options.limit);
    if sample.is_empty() {
        fail(
            "No merged pull request found in the sample. Nothing was written.",
            2,
        );
    }
    if options.json {
        let parts = render_parts(&target, options.limit, &sample, &source);
        let facts = profile_facts(&target, options.limit, &sample, &source);
        let document = json!({
            "schemaVersion": 1,
            "name": PROFILE_NAME,
            "description": parts.description,
            "body": parts.body.trim_end(),
            "facts": facts,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).expect("the profile is JSON")
        );
        return Ok(());
    }
    if source.unavailable.is_some() {
        if let Ok(existing) = fs::read_to_string(&out_path) {
            if !is_degraded_profile(&existing) {
                fail(
                    &format!(
                        "{}\n{} already holds a forge-backed profile, so it was left untouched. Fix the credential above and rerun.",
                        source.unavailable.as_deref().unwrap_or("the forge sample was unavailable"),
                        out_path.display()
                    ),
                    2,
                );
            }
        }
    }

    let content = render(&target, options.limit, &sample, &source);
    let changed = write_output(&out_path, &content)
        .with_context(|| format!("writing {}", out_path.display()))?;
    println!(
        "{} {}",
        if changed { "wrote" } else { "unchanged" },
        out_path.display()
    );
    println!(
        "sample {} merged pull requests from {} ({})",
        sample.len(),
        display_project(&target),
        match source.source_kind {
            SourceKind::Forge => "forge",
            SourceKind::Git => "git",
        }
    );
    Ok(())
}

fn fail(message: &str, code: i32) -> ! {
    eprintln!("pr-style: {message}");
    std::process::exit(code);
}

fn parse_args(argv: &[String]) -> Options {
    let mut options = Options {
        repo: ".".to_string(),
        out: None,
        forge: None,
        limit: DEFAULT_LIMIT,
        json: false,
    };
    let mut index = 0;
    while index < argv.len() {
        let arg = &argv[index];
        if arg == "-h" || arg == "--help" {
            print!("{USAGE}");
            std::process::exit(0);
        }
        if arg == "--json" {
            options.json = true;
            index += 1;
            continue;
        }
        let Some(rest) = arg.strip_prefix("--") else {
            fail(&format!("unknown argument: {arg}\n\n{USAGE}"), 2);
        };
        let (flag, inline) = match rest.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (rest, None),
        };
        if !matches!(flag, "repo" | "out" | "forge" | "limit") {
            fail(&format!("unknown argument: {arg}\n\n{USAGE}"), 2);
        }
        let value = match inline {
            Some(value) => value,
            None => {
                index += 1;
                match argv.get(index) {
                    Some(value) => value.clone(),
                    None => fail(&format!("--{flag} needs a value"), 2),
                }
            }
        };
        if value.is_empty() {
            fail(&format!("--{flag} needs a value"), 2);
        }
        match flag {
            "repo" => options.repo = value,
            "out" => options.out = Some(PathBuf::from(value)),
            "forge" => match Forge::parse(&value) {
                Some(forge) => options.forge = Some(forge),
                None => fail(
                    "--forge must be one of: github, gitlab, gitea, bitbucket, azure",
                    2,
                ),
            },
            "limit" => match value.parse::<usize>() {
                Ok(limit) if (1..=500).contains(&limit) => options.limit = limit,
                _ => fail("--limit must be an integer from 1 to 500", 2),
            },
            _ => unreachable!("the flag set is checked above"),
        }
        index += 1;
    }
    options
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn run(
    command: &str,
    args: &[&str],
    cwd: Option<&Path>,
    environment: Option<&crate::forge::Environment>,
) -> Option<String> {
    let mut process = ProcessCommand::new(command);
    process.args(args);
    if let Some(cwd) = cwd {
        process.current_dir(cwd);
    }
    if let Some(environment) = environment {
        process.env_clear().envs(environment);
    }
    let output = process.output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

fn has_command(name: &str) -> bool {
    ProcessCommand::new("which")
        .arg(name)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn env(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn basic_auth(user: &str, secret: &str) -> String {
    let raw = format!("{user}:{secret}");
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(raw.as_bytes())
    )
}

static URL_SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*://").expect("the scheme pattern"));
static SCP_REMOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[^@/]+@)?([^:/]+):(.+)$").expect("the scp pattern"));
static GIT_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\.git$").expect("the git suffix pattern"));
static URL_ARGUMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(https?://|ssh://|git@|git://)").expect("the URL argument pattern")
});
static SHORTHAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").expect("the owner/name pattern")
});

fn parse_remote_url(raw: &str) -> Result<Remote> {
    let host;
    let scheme;
    let mut port = String::new();
    let mut segments;
    if !URL_SCHEME.is_match(raw) {
        match SCP_REMOTE.captures(raw) {
            Some(captures) => {
                scheme = "https".to_string();
                host = captures[1].to_string();
                segments = captures[2]
                    .split('/')
                    .map(str::to_string)
                    .collect::<Vec<_>>();
            }
            None => bail!("cannot parse repository URL: {raw}"),
        }
    } else {
        let url =
            url::Url::parse(raw).map_err(|_| anyhow!("cannot parse repository URL: {raw}"))?;
        scheme = url.scheme().to_string();
        host = url.host_str().unwrap_or_default().to_string();
        port = url.port().map(|port| port.to_string()).unwrap_or_default();
        segments = url
            .path_segments()
            .map(|segments| segments.map(str::to_string).collect())
            .unwrap_or_default();
    }
    segments = segments
        .into_iter()
        .filter(|segment| !segment.is_empty())
        .map(|segment| GIT_SUFFIX.replace(&segment, "").to_string())
        .collect();
    Ok(Remote {
        scheme,
        host,
        port,
        segments,
        raw: raw.to_string(),
    })
}

fn forge_from_host(host: &str) -> Option<Forge> {
    let host = host.to_lowercase();
    if host == "github.com"
        || host.starts_with("github.")
        || host.ends_with(".github.com")
        || host.contains("github")
    {
        return Some(Forge::Github);
    }
    if host == "gitlab.com" || host.contains("gitlab") {
        return Some(Forge::Gitlab);
    }
    if host == "bitbucket.org" || host.contains("bitbucket") {
        return Some(Forge::Bitbucket);
    }
    if host == "dev.azure.com"
        || host.ends_with(".dev.azure.com")
        || host.ends_with(".visualstudio.com")
    {
        return Some(Forge::Azure);
    }
    if host.contains("gitea") || host.contains("forgejo") || host == "codeberg.org" {
        return Some(Forge::Gitea);
    }
    None
}

fn project_of(forge: Forge, remote: &Remote) -> Result<Project> {
    let segments = &remote.segments;
    match forge {
        Forge::Gitlab => {
            if segments.len() < 2 {
                bail!("cannot derive a GitLab project from {}", remote.raw);
            }
            Ok(Project {
                owner: segments[0].clone(),
                repo: segments[segments.len() - 1].clone(),
                project: segments.join("/"),
                azure_org: None,
                azure_project: None,
            })
        }
        Forge::Azure => {
            if segments.first().map(String::as_str) == Some("v3") && segments.len() >= 4 {
                let org = segments[1].clone();
                let project = segments[2].clone();
                return Ok(Project {
                    owner: org.clone(),
                    repo: segments[3].clone(),
                    project: format!("{org}/{project}"),
                    azure_org: Some(org),
                    azure_project: Some(project),
                });
            }
            let Some(git_index) = segments.iter().position(|segment| segment == "_git") else {
                bail!(
                    "cannot derive an Azure DevOps repository from {}",
                    remote.raw
                );
            };
            if git_index < 1 {
                bail!(
                    "cannot derive an Azure DevOps repository from {}",
                    remote.raw
                );
            }
            let Some(repo) = segments.get(git_index + 1) else {
                bail!(
                    "cannot derive an Azure DevOps repository from {}",
                    remote.raw
                );
            };
            let (org, project) = if remote.host == "dev.azure.com" {
                (segments[0].clone(), segments[1..git_index].join("/"))
            } else {
                (
                    remote
                        .host
                        .split('.')
                        .next()
                        .unwrap_or_default()
                        .to_string(),
                    segments[..git_index].join("/"),
                )
            };
            Ok(Project {
                owner: org.clone(),
                repo: repo.clone(),
                project: format!("{org}/{project}"),
                azure_org: Some(org),
                azure_project: Some(project),
            })
        }
        _ => {
            if segments.len() < 2 {
                bail!("cannot derive owner and repository from {}", remote.raw);
            }
            Ok(Project {
                owner: segments[0].clone(),
                repo: segments[1].clone(),
                project: format!("{}/{}", segments[0], segments[1]),
                azure_org: None,
                azure_project: None,
            })
        }
    }
}

fn resolve_target(repo_arg: &str, forge_override: Option<Forge>) -> Result<Target> {
    if URL_ARGUMENT.is_match(repo_arg) {
        let remote = parse_remote_url(repo_arg)?;
        let forge = forge_override.or_else(|| forge_from_host(&remote.host));
        let project = match forge {
            Some(forge) => Some(project_of(forge, &remote)?),
            None => None,
        };
        return Ok(Target {
            kind: TargetKind::Url,
            path: None,
            remote: Some(remote),
            forge,
            project,
        });
    }
    if SHORTHAND.is_match(repo_arg) {
        if let Some(forge) = forge_override {
            if forge != Forge::Github {
                bail!(
                    "--repo owner/name targets github.com; pass a URL instead when using --forge {}.",
                    forge.as_str()
                );
            }
        }
        let remote = parse_remote_url(&format!("https://github.com/{repo_arg}"))?;
        let project = Some(project_of(Forge::Github, &remote)?);
        return Ok(Target {
            kind: TargetKind::Url,
            path: None,
            remote: Some(remote),
            forge: Some(Forge::Github),
            project,
        });
    }
    let top = run(
        "git",
        &["rev-parse", "--show-toplevel"],
        Some(Path::new(repo_arg)),
        None,
    )
    .map(|stdout| stdout.trim().to_string())
    .filter(|top| !top.is_empty())
    .ok_or_else(|| anyhow!("not a git checkout: {repo_arg}"))?;
    let top_path = PathBuf::from(&top);
    let remote_url = run(
        "git",
        &["remote", "get-url", "origin"],
        Some(top_path.as_path()),
        None,
    )
    .map(|stdout| stdout.trim().to_string())
    .unwrap_or_default();
    if remote_url.is_empty() {
        if let Some(forge) = forge_override {
            bail!(
                "--forge {} needs an origin remote that names the repository.",
                forge.as_str()
            );
        }
        return Ok(Target {
            kind: TargetKind::Path,
            path: Some(top_path),
            remote: None,
            forge: None,
            project: None,
        });
    }
    let remote = parse_remote_url(&remote_url)?;
    let forge = forge_override.or_else(|| forge_from_host(&remote.host));
    let project = match forge {
        Some(forge) => Some(project_of(forge, &remote)?),
        None => None,
    };
    Ok(Target {
        kind: TargetKind::Path,
        path: Some(top_path),
        remote: Some(remote),
        forge,
        project,
    })
}

fn display_project(target: &Target) -> String {
    if let Some(project) = &target.project {
        return project.project.clone();
    }
    if let Some(remote) = &target.remote {
        return remote.segments.join("/");
    }
    target
        .path
        .as_deref()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string())
}

fn skill_name_of(value: &str) -> String {
    let mut slug = String::new();
    let mut separator = false;
    for character in value.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            slug.push(character);
            separator = false;
        } else if !separator && !slug.is_empty() {
            slug.push('-');
            separator = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    let slug: String = slug.chars().take(64).collect();
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() {
        PROFILE_NAME.to_string()
    } else {
        slug
    }
}

fn profile_skill_name(target: &Target) -> String {
    if target.kind == TargetKind::Path {
        return PROFILE_NAME.to_string();
    }
    let remote = target.remote.as_ref();
    let mut parts = vec![PROFILE_NAME.to_string()];
    if let Some(remote) = remote {
        parts.push(remote.host.clone());
    }
    let project_segments: Vec<String> = match (&target.project, remote) {
        (Some(project), _) => project.project.split('/').map(str::to_string).collect(),
        (None, Some(remote)) => remote.segments.clone(),
        (None, None) => Vec::new(),
    };
    parts.extend(project_segments);
    skill_name_of(&parts.join("-"))
}

fn default_out_path(target: &Target) -> PathBuf {
    let root = match target.kind {
        TargetKind::Path => target.path.clone().unwrap_or_else(|| PathBuf::from(".")),
        TargetKind::Url => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    root.join(SKILLS_DIR[0])
        .join(SKILLS_DIR[1])
        .join(profile_skill_name(target))
        .join(OUT_NAME)
}

fn header_pairs(pairs: &[(&str, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), value.clone()))
        .collect()
}

fn url_host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| match (parsed.host_str(), parsed.port()) {
            (Some(host), Some(port)) => Some(format!("{host}:{port}")),
            (Some(host), None) => Some(host.to_string()),
            (None, _) => None,
        })
        .unwrap_or_default()
}

/// One JSON read from a forge. `with_headers` keeps the response headers, which
/// Azure needs for its continuation token.
async fn fetch_json(
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    with_headers: bool,
) -> Result<(Value, Vec<(String, String)>)> {
    let mut last_error = String::from("request failed");
    for attempt in 0..2 {
        let mut request = client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .header(reqwest::header::USER_AGENT, ANALYZER_NAME);
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                last_error = format!("{} from {}", error, url_host(url));
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(1_000)).await;
                }
                continue;
            }
        };
        let status = response.status();
        if status.is_success() {
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_string();
            if !content_type.contains("json") {
                let shown = if content_type.is_empty() {
                    "no content type".to_string()
                } else {
                    content_type
                };
                bail!(
                    "HTTP {} from {} returned {} instead of JSON; the forge likely redirected to a sign-in page, so credentials are required for this repository",
                    status.as_u16(),
                    url_host(url),
                    shown
                );
            }
            let headers_out = if with_headers {
                response
                    .headers()
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.as_str().to_lowercase(),
                            value.to_str().unwrap_or_default().to_string(),
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let data = response
                .json::<Value>()
                .await
                .with_context(|| format!("reading JSON from {}", url_host(url)))?;
            return Ok((data, headers_out));
        }
        if status.as_u16() == 429 || status.as_u16() >= 500 {
            last_error = format!("HTTP {} from {}", status.as_u16(), url_host(url));
            if attempt == 0 {
                tokio::time::sleep(Duration::from_millis(1_000)).await;
            }
            continue;
        }
        let body = response.text().await.unwrap_or_default();
        let detail = body.split_whitespace().collect::<Vec<_>>().join(" ");
        let detail: String = detail.chars().take(200).collect();
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(": {detail}")
        };
        bail!("HTTP {}{suffix}", status.as_u16());
    }
    Err(anyhow!(last_error))
}

fn json_str(value: &Value, path: &str) -> Option<String> {
    let mut current = value;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    match current {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

fn json_i64(value: &Value, path: &str) -> Option<i64> {
    let mut current = value;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    current.as_i64()
}

fn json_bool(value: &Value, path: &str) -> Option<bool> {
    let mut current = value;
    for part in path.split('.') {
        current = current.get(part)?;
    }
    current.as_bool()
}

fn json_array<'a>(value: &'a Value, path: &str) -> &'a [Value] {
    let mut current = value;
    for part in path.split('.') {
        match current.get(part) {
            Some(next) => current = next,
            None => return &[],
        }
    }
    current.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn json_strings(value: &Value, path: &str) -> Vec<String> {
    json_array(value, path)
        .iter()
        .filter_map(|entry| match entry {
            Value::String(text) => Some(text.clone()),
            Value::Object(_) => json_str(entry, "name"),
            _ => None,
        })
        .collect()
}

fn json_files(value: &Value, path: &str) -> Vec<FileChange> {
    json_array(value, path)
        .iter()
        .filter_map(|entry| {
            let path = json_str(entry, "path")?;
            if path.is_empty() {
                return None;
            }
            Some(FileChange {
                path,
                additions: json_i64(entry, "additions").unwrap_or(0),
                deletions: json_i64(entry, "deletions").unwrap_or(0),
            })
        })
        .collect()
}

fn parse_count(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => {
            let text = text.trim_start();
            let (sign, digits) = match text.chars().next() {
                Some('-') => (-1_i64, &text[1..]),
                Some('+') => (1_i64, &text[1..]),
                _ => (1_i64, text),
            };
            let digits: String = digits
                .chars()
                .take_while(|character| character.is_ascii_digit())
                .collect();
            if digits.is_empty() {
                None
            } else {
                digits.parse::<i64>().ok().map(|value| value * sign)
            }
        }
        _ => None,
    }
}

fn strip_html(value: &str) -> String {
    static BR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").expect("the line-break tag"));
    static BLOCK_END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</(p|div|li)>").expect("the block-end tag"));
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("a tag"));
    let text = BR.replace_all(value, "\n");
    let text = BLOCK_END.replace_all(&text, "\n");
    let text = TAG.replace_all(&text, "");
    let text = text.replace("&quot;", "\"");
    let text = text.replace("&amp;", "&");
    let text = text.replace("&lt;", "<");
    text.replace("&gt;", ">")
}

/// Fetches the newest merged pull requests from the target's forge.
async fn fetch_forge(client: &reqwest::Client, target: &Target, limit: usize) -> Result<Source> {
    let Some(forge) = target.forge else {
        bail!(
            "The origin remote does not identify a supported forge. Pass --forge github|gitlab|gitea|bitbucket|azure."
        );
    };
    let sample = match forge {
        Forge::Github => fetch_github(client, target, limit).await?,
        Forge::Gitlab => fetch_gitlab(client, target, limit).await?,
        Forge::Gitea => fetch_gitea(client, target, limit).await?,
        Forge::Bitbucket => fetch_bitbucket(client, target, limit).await?,
        Forge::Azure => fetch_azure(client, target, limit).await?,
    };
    Ok(Source {
        records: sample.records,
        source_kind: SourceKind::Forge,
        auth_source: sample.auth_source,
        selection: sample.selection,
        unavailable: None,
    })
}

struct ForgeSample {
    records: Vec<Record>,
    auth_source: String,
    selection: String,
}

fn project_of_target(target: &Target) -> Result<&Project> {
    target
        .project
        .as_ref()
        .ok_or_else(|| anyhow!("the target names no forge project"))
}

async fn fetch_github(
    client: &reqwest::Client,
    target: &Target,
    limit: usize,
) -> Result<ForgeSample> {
    let project = project_of_target(target)?;
    let (owner, repo) = (&project.owner, &project.repo);
    let remote = target.remote.as_ref().expect("a forge target has a remote");
    let repo_arg = if remote.host == "github.com" {
        format!("{owner}/{repo}")
    } else {
        format!("{}/{owner}/{repo}", remote.host)
    };

    if has_command("gh") {
        let project_slug = format!("{owner}/{repo}");
        let resolved = crate::forge::github_command_environment(
            &crate::forge::default_exec(),
            &crate::forge::process_environment(),
            target.path.as_deref().unwrap_or(Path::new(".")),
            &remote.host,
            &project_slug,
            crate::forge::RequiredAccess::Read,
        )
        .await;
        if let Ok(environment) = resolved {
            let fields = "number,url,title,body,mergedAt,createdAt,additions,deletions,changedFiles,files,labels,isDraft,headRefName,baseRefName,author";
            let limit_text = limit.to_string();
            let args = [
                "pr",
                "list",
                "--repo",
                repo_arg.as_str(),
                "--state",
                "merged",
                "--limit",
                limit_text.as_str(),
                "--json",
                fields,
            ];
            if let Some(stdout) = run("gh", &args, None, Some(&environment)) {
                if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&stdout) {
                    let records = rows
                        .iter()
                        .map(|row| Record {
                            number: json_i64(row, "number").unwrap_or(0),
                            title: json_str(row, "title").unwrap_or_default(),
                            body: json_str(row, "body").unwrap_or_default(),
                            url: json_str(row, "url").unwrap_or_default(),
                            merged_at: json_str(row, "mergedAt"),
                            additions: json_i64(row, "additions"),
                            deletions: json_i64(row, "deletions"),
                            changed_files: json_i64(row, "changedFiles"),
                            files: json_files(row, "files"),
                            labels: json_strings(row, "labels"),
                            draft: json_bool(row, "isDraft").unwrap_or(false),
                            head_ref: json_str(row, "headRefName").unwrap_or_default(),
                            base_ref: json_str(row, "baseRefName").unwrap_or_default(),
                            author: json_str(row, "author.login").unwrap_or_default(),
                            author_is_bot: json_bool(row, "author.is_bot").unwrap_or(false),
                        })
                        .collect();
                    return Ok(ForgeSample {
                        records,
                        auth_source: format!("gh CLI ({repo_arg})"),
                        selection: format!(
                            "`gh pr list --repo {repo_arg} --state merged --limit {limit}` (newest created first)"
                        ),
                    });
                }
            }
        }
    }

    let token = env("GH_TOKEN").or_else(|| env("GITHUB_TOKEN"));
    let Some(token) = token else {
        bail!(
            "GitHub returned no usable session for {repo_arg} (gh is not authenticated for it) and neither GH_TOKEN nor GITHUB_TOKEN is set."
        );
    };
    let api = if remote.host == "github.com" {
        "https://api.github.com".to_string()
    } else {
        format!("{}/api/v3", remote.base())
    };
    let headers = header_pairs(&[
        ("Authorization", format!("Bearer {token}")),
        ("X-GitHub-Api-Version", "2022-11-28".to_string()),
    ]);
    let mut merged: Vec<Value> = Vec::new();
    for page in 1..=5 {
        if merged.len() >= limit {
            break;
        }
        let url = format!(
            "{api}/repos/{owner}/{repo}/pulls?state=closed&sort=created&direction=desc&per_page=100&page={page}"
        );
        let (batch, _) = fetch_json(client, &url, &headers, false).await?;
        let batch = batch.as_array().cloned().unwrap_or_default();
        let length = batch.len();
        merged.extend(
            batch
                .into_iter()
                .filter(|row| json_str(row, "merged_at").is_some()),
        );
        if length < 100 {
            break;
        }
    }
    merged.truncate(limit);

    let details = stream::iter(merged.into_iter().enumerate().map(|(index, row)| {
        let api = api.clone();
        let headers = headers.clone();
        let number = json_i64(&row, "number").unwrap_or(0);
        async move {
            let (detail, _) = fetch_json(
                client,
                &format!("{api}/repos/{owner}/{repo}/pulls/{number}"),
                &headers,
                false,
            )
            .await?;
            let mut files = Vec::new();
            for page in 1..=3 {
                let (batch, _) = fetch_json(
                    client,
                    &format!(
                        "{api}/repos/{owner}/{repo}/pulls/{number}/files?per_page=100&page={page}"
                    ),
                    &headers,
                    false,
                )
                .await?;
                let batch = batch.as_array().cloned().unwrap_or_default();
                let length = batch.len();
                files.extend(batch);
                if length < 100 {
                    break;
                }
            }
            Ok::<_, anyhow::Error>((index, detail, files))
        }
    }))
    .buffer_unordered(8)
    .collect::<Vec<Result<(usize, Value, Vec<Value>)>>>()
    .await;

    let mut rows: Vec<Option<(Value, Vec<Value>)>> = vec![None; details.len()];
    for detail in details {
        let (index, row, files) = detail?;
        rows[index] = Some((row, files));
    }

    let records = rows
        .into_iter()
        .flatten()
        .map(|(detail, files)| {
            let mut collected = detail.clone();
            collected["files"] = Value::Array(files);
            Record {
                number: json_i64(&collected, "number").unwrap_or(0),
                title: json_str(&collected, "title").unwrap_or_default(),
                body: json_str(&collected, "body").unwrap_or_default(),
                url: json_str(&collected, "html_url").unwrap_or_default(),
                merged_at: json_str(&collected, "merged_at"),
                additions: json_i64(&collected, "additions"),
                deletions: json_i64(&collected, "deletions"),
                changed_files: json_i64(&collected, "changed_files"),
                files: json_files(&collected, "files"),
                labels: json_strings(&collected, "labels"),
                draft: json_bool(&collected, "draft").unwrap_or(false),
                head_ref: json_str(&collected, "head.ref").unwrap_or_default(),
                base_ref: json_str(&collected, "base.ref").unwrap_or_default(),
                author: json_str(&collected, "user.login").unwrap_or_default(),
                author_is_bot: json_str(&collected, "user.type").as_deref() == Some("Bot"),
            }
        })
        .collect();
    Ok(ForgeSample {
        records,
        auth_source: "GitHub REST API (token)".to_string(),
        selection: format!(
            "`GET {api}/repos/{owner}/{repo}/pulls?state=closed&sort=created&direction=desc` (merged only, limit {limit})"
        ),
    })
}

fn gitlab_record(row: &Value) -> Record {
    let number = json_i64(row, "iid")
        .or_else(|| json_i64(row, "number"))
        .unwrap_or(0);
    Record {
        number,
        title: json_str(row, "title").unwrap_or_default(),
        body: json_str(row, "description")
            .or_else(|| json_str(row, "body"))
            .unwrap_or_default(),
        url: json_str(row, "web_url").unwrap_or_default(),
        merged_at: json_str(row, "merged_at").or_else(|| json_str(row, "mergedAt")),
        additions: None,
        deletions: None,
        changed_files: row.get("changes_count").and_then(parse_count),
        files: Vec::new(),
        labels: json_strings(row, "labels"),
        draft: json_bool(row, "draft")
            .or_else(|| json_bool(row, "work_in_progress"))
            .unwrap_or(false),
        head_ref: json_str(row, "source_branch").unwrap_or_default(),
        base_ref: json_str(row, "target_branch").unwrap_or_default(),
        author: json_str(row, "author.username").unwrap_or_default(),
        author_is_bot: json_bool(row, "author.bot").unwrap_or(false),
    }
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

async fn fetch_gitlab(
    client: &reqwest::Client,
    target: &Target,
    limit: usize,
) -> Result<ForgeSample> {
    let project = project_of_target(target)?;
    let remote = target.remote.as_ref().expect("a forge target has a remote");
    let project_path = &project.project;
    let glab_target = if remote.host == "gitlab.com" {
        project_path.clone()
    } else {
        format!("{}/{project_path}", remote.base())
    };

    if has_command("glab") {
        let limit_text = limit.to_string();
        let args = [
            "mr",
            "list",
            "--merged",
            "--output",
            "json",
            "--per-page",
            limit_text.as_str(),
            "-R",
            glab_target.as_str(),
        ];
        if let Some(stdout) = run("glab", &args, None, None) {
            if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&stdout) {
                return Ok(ForgeSample {
                    records: rows.iter().map(gitlab_record).collect(),
                    auth_source: format!("glab CLI ({glab_target})"),
                    selection: format!(
                        "`glab mr list --merged --per-page {limit} -R {glab_target}`"
                    ),
                });
            }
        }
    }

    let token = env("GITLAB_TOKEN");
    let oauth = env("GITLAB_OAUTH_TOKEN");
    let headers = match (&token, &oauth) {
        (Some(token), _) => header_pairs(&[("PRIVATE-TOKEN", token.clone())]),
        (None, Some(oauth)) => header_pairs(&[("Authorization", format!("Bearer {oauth}"))]),
        (None, None) => Vec::new(),
    };
    let base = format!("{}/api/v4", remote.base());
    let project_id = percent_encode(project_path);
    let mut rows = Vec::new();
    for page in 1..=3 {
        if rows.len() >= limit {
            break;
        }
        let url = format!(
            "{base}/projects/{project_id}/merge_requests?state=merged&order_by=created_at&sort=desc&per_page=100&page={page}"
        );
        let (batch, _) = fetch_json(client, &url, &headers, false).await?;
        let batch = batch.as_array().cloned().unwrap_or_default();
        let length = batch.len();
        rows.extend(batch);
        if length < 100 {
            break;
        }
    }
    rows.truncate(limit);
    let auth_source = if token.is_some() || oauth.is_some() {
        "GitLab REST API (token)"
    } else {
        "GitLab REST API (anonymous read)"
    };
    Ok(ForgeSample {
        records: rows.iter().map(gitlab_record).collect(),
        auth_source: auth_source.to_string(),
        selection: format!(
            "`GET {base}/projects/{project_id}/merge_requests?state=merged&order_by=created_at&sort=desc` (limit {limit})"
        ),
    })
}

async fn fetch_gitea(
    client: &reqwest::Client,
    target: &Target,
    limit: usize,
) -> Result<ForgeSample> {
    let project = project_of_target(target)?;
    let remote = target.remote.as_ref().expect("a forge target has a remote");
    let (owner, repo) = (&project.owner, &project.repo);
    let base = remote.base();
    let token = env("GITEA_TOKEN");
    let headers = match &token {
        Some(token) => header_pairs(&[("Authorization", format!("token {token}"))]),
        None => Vec::new(),
    };
    let mut merged: Vec<Value> = Vec::new();
    for page in 1..=20 {
        if merged.len() >= limit {
            break;
        }
        let url = format!(
            "{base}/api/v1/repos/{owner}/{repo}/pulls?state=closed&sort=recentupdate&limit=50&page={page}"
        );
        let (batch, _) = fetch_json(client, &url, &headers, false).await?;
        let batch = batch.as_array().cloned().unwrap_or_default();
        let length = batch.len();
        merged.extend(
            batch
                .into_iter()
                .filter(|row| json_str(row, "merged_at").is_some()),
        );
        if length < 50 {
            break;
        }
    }
    merged.truncate(limit);
    let records = merged
        .iter()
        .map(|row| Record {
            number: json_i64(row, "number").unwrap_or(0),
            title: json_str(row, "title").unwrap_or_default(),
            body: json_str(row, "body").unwrap_or_default(),
            url: json_str(row, "html_url").unwrap_or_default(),
            merged_at: json_str(row, "merged_at"),
            additions: json_i64(row, "additions"),
            deletions: json_i64(row, "deletions"),
            changed_files: json_i64(row, "changed_files"),
            files: Vec::new(),
            labels: json_strings(row, "labels"),
            draft: json_bool(row, "draft").unwrap_or(false),
            head_ref: json_str(row, "head.ref").unwrap_or_default(),
            base_ref: json_str(row, "base.ref").unwrap_or_default(),
            author: json_str(row, "user.login").unwrap_or_default(),
            author_is_bot: json_bool(row, "user.is_bot").unwrap_or(false),
        })
        .collect();
    Ok(ForgeSample {
        records,
        auth_source: if token.is_some() {
            "Gitea REST API (token)".to_string()
        } else {
            "Gitea REST API (anonymous read)".to_string()
        },
        selection: format!(
            "`GET {base}/api/v1/repos/{owner}/{repo}/pulls?state=closed&sort=recentupdate`, paged (limit {limit} merged)"
        ),
    })
}

async fn fetch_bitbucket(
    client: &reqwest::Client,
    target: &Target,
    limit: usize,
) -> Result<ForgeSample> {
    let project = project_of_target(target)?;
    let (owner, repo) = (&project.owner, &project.repo);
    let access_token = env("BITBUCKET_ACCESS_TOKEN");
    let username = env("BITBUCKET_USERNAME");
    let api_token = env("BITBUCKET_API_TOKEN");
    let headers = match (&access_token, &username, &api_token) {
        (Some(token), _, _) => header_pairs(&[("Authorization", format!("Bearer {token}"))]),
        (None, Some(username), Some(api_token)) => {
            header_pairs(&[("Authorization", basic_auth(username, api_token))])
        }
        _ => Vec::new(),
    };
    let mut rows = Vec::new();
    for page in 1..=4 {
        if rows.len() >= limit {
            break;
        }
        let url = format!(
            "https://api.bitbucket.org/2.0/repositories/{owner}/{repo}/pullrequests?state=MERGED&pagelen=50&sort=-updated_on&page={page}"
        );
        let (batch, _) = fetch_json(client, &url, &headers, false).await?;
        rows.extend(json_array(&batch, "values").iter().cloned());
        if json_str(&batch, "next").is_none() {
            break;
        }
    }
    rows.truncate(limit);
    let records = rows
        .iter()
        .map(|row| {
            let body = json_str(row, "description_raw")
                .unwrap_or_else(|| strip_html(&json_str(row, "description").unwrap_or_default()));
            let merged_at = json_str(row, "merged_on")
                .or_else(|| json_str(row, "closed_on"))
                .or_else(|| json_str(row, "updated_on"));
            Record {
                number: json_i64(row, "id").unwrap_or(0),
                title: json_str(row, "title").unwrap_or_default(),
                body,
                url: json_str(row, "links.html.href").unwrap_or_default(),
                merged_at,
                additions: None,
                deletions: None,
                changed_files: None,
                files: Vec::new(),
                labels: Vec::new(),
                draft: json_bool(row, "draft").unwrap_or(false),
                head_ref: json_str(row, "source.branch.name").unwrap_or_default(),
                base_ref: json_str(row, "destination.branch.name").unwrap_or_default(),
                author: json_str(row, "author.nickname")
                    .or_else(|| json_str(row, "author.display_name"))
                    .unwrap_or_default(),
                author_is_bot: false,
            }
        })
        .collect();
    let auth_source = if access_token.is_some() {
        "Bitbucket REST API (access token)"
    } else if username.is_some() && api_token.is_some() {
        "Bitbucket REST API (API token)"
    } else {
        "Bitbucket REST API (anonymous read)"
    };
    Ok(ForgeSample {
        records,
        auth_source: auth_source.to_string(),
        selection: format!(
            "`GET /repositories/{owner}/{repo}/pullrequests?state=MERGED&sort=-updated_on` (limit {limit})"
        ),
    })
}

async fn fetch_azure(
    client: &reqwest::Client,
    target: &Target,
    limit: usize,
) -> Result<ForgeSample> {
    let project = project_of_target(target)?;
    let org = project
        .azure_org
        .as_deref()
        .ok_or_else(|| anyhow!("the target names no Azure DevOps organization"))?;
    let azure_project = project
        .azure_project
        .as_deref()
        .ok_or_else(|| anyhow!("the target names no Azure DevOps project"))?;
    let repo = &project.repo;
    let pat = env("AZURE_DEVOPS_EXT_PAT");
    let system_token = env("SYSTEM_ACCESSTOKEN");
    let headers = match (&pat, &system_token) {
        (Some(pat), _) => header_pairs(&[("Authorization", basic_auth("", pat))]),
        (None, Some(token)) => header_pairs(&[("Authorization", format!("Bearer {token}"))]),
        (None, None) => Vec::new(),
    };
    let base = format!(
        "https://dev.azure.com/{}/{}/_apis/git/repositories/{}",
        percent_encode(org),
        percent_encode(azure_project),
        percent_encode(repo)
    );
    let top = limit.min(100);
    let mut rows = Vec::new();
    let mut continuation: Option<String> = None;
    for _ in 0..4 {
        if rows.len() >= limit {
            break;
        }
        let mut url = url::Url::parse(&format!("{base}/pullrequests"))
            .map_err(|error| anyhow!("cannot build the Azure DevOps URL: {error}"))?;
        url.query_pairs_mut()
            .append_pair("searchCriteria.status", "completed")
            .append_pair("$top", &top.to_string())
            .append_pair("api-version", "7.1");
        if let Some(token) = &continuation {
            url.query_pairs_mut()
                .append_pair("continuationToken", token);
        }
        let (batch, response_headers) = fetch_json(client, url.as_str(), &headers, true).await?;
        let values = json_array(&batch, "value");
        let length = values.len();
        rows.extend(values.iter().cloned());
        continuation = response_headers
            .iter()
            .find(|(name, _)| name == "x-ms-continuationtoken")
            .map(|(_, value)| value.clone());
        if continuation.is_none() || length == 0 {
            break;
        }
    }
    rows.truncate(limit);
    let records = rows
        .iter()
        .map(|row| Record {
            number: json_i64(row, "pullRequestId").unwrap_or(0),
            title: json_str(row, "title").unwrap_or_default(),
            body: json_str(row, "description").unwrap_or_default(),
            url: json_str(row, "_links.web.href").unwrap_or_default(),
            merged_at: json_str(row, "closedDate"),
            additions: None,
            deletions: None,
            changed_files: None,
            files: Vec::new(),
            labels: json_strings(row, "labels"),
            draft: json_bool(row, "isDraft").unwrap_or(false),
            head_ref: json_str(row, "sourceRefName")
                .unwrap_or_default()
                .trim_start_matches("refs/heads/")
                .to_string(),
            base_ref: json_str(row, "targetRefName")
                .unwrap_or_default()
                .trim_start_matches("refs/heads/")
                .to_string(),
            author: json_str(row, "createdBy.displayName")
                .or_else(|| json_str(row, "createdBy.uniqueName"))
                .unwrap_or_default(),
            author_is_bot: false,
        })
        .collect();
    let auth_source = if pat.is_some() {
        "Azure DevOps REST API (PAT)"
    } else if system_token.is_some() {
        "Azure DevOps REST API (system token)"
    } else {
        "Azure DevOps REST API (anonymous read)"
    };
    Ok(ForgeSample {
        records,
        auth_source: auth_source.to_string(),
        selection: format!("`GET /pullrequests?searchCriteria.status=completed&$top={limit}`"),
    })
}

static SQUASH_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.*?)\s*\((?:#|!)(\d+)\)\s*$").expect("the squash subject pattern")
});
static MERGE_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Merge pull request #(\d+) from \S+").expect("the merge pattern")
});

/// Recovers merged pull requests from git history when no forge credential can
/// read the repository. Titles and dates come from commits; authors, labels, and
/// merge mechanics are unknown.
fn git_fallback(target: &Target, limit: usize) -> Vec<Record> {
    let Some(path) = &target.path else {
        return Vec::new();
    };
    let path_text = path.to_string_lossy().into_owned();
    let max_count = format!("--max-count={}", (limit.saturating_mul(10)).max(1000));
    let format = "--format=%H\u{1f}%cI\u{1f}%s\u{1f}%b\u{1e}";
    let Some(raw) = run(
        "git",
        &["-C", path_text.as_str(), "log", max_count.as_str(), format],
        None,
        None,
    ) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for chunk in raw.split('\u{1e}') {
        let chunk = chunk.trim_start_matches('\n');
        let rest = chunk;
        let mut parts = rest.split('\u{1f}');
        let _hash = parts.next();
        let Some(date) = parts.next() else { continue };
        let Some(subject) = parts.next() else {
            continue;
        };
        if subject.is_empty() {
            continue;
        }
        let body = parts.next().unwrap_or("");
        if let Some(captures) = SQUASH_SUBJECT.captures(subject) {
            records.push(Record {
                number: captures[2].parse::<i64>().unwrap_or(0),
                title: captures[1].to_string(),
                body: body.to_string(),
                merged_at: Some(date.to_string()),
                ..Record::default()
            });
            continue;
        }
        if let Some(captures) = MERGE_SUBJECT.captures(subject) {
            records.push(Record {
                number: captures[1].parse::<i64>().unwrap_or(0),
                title: subject.to_string(),
                body: String::new(),
                merged_at: Some(date.to_string()),
                ..Record::default()
            });
        }
    }
    records
}

static RELEASE_PLEASE_AUTHOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^release-please").expect("the release-please author"));
static RELEASE_PLEASE_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^chore(?:\([^)]*\))?: release \d").expect("the release title")
});
static DEPENDENCY_AUTHOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:app/)?(?:dependabot|renovate)(?:\[bot\])?$")
        .expect("the dependency author")
});
static SNYK_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^chore\(snyk\): remediate dependencies$").expect("the snyk title")
});
static BOT_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[bot\]$").expect("the bot suffix"));
static SERVICE_AUTHOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^srv[-_]").expect("the service author"));

/// Classifies generated pull requests by the account that opened them and the
/// branch the tooling created. A branch or title that merely mentions a tool
/// stays in the sample.
fn automation_family(record: &Record) -> Option<&'static str> {
    let author = record.author.to_lowercase();
    let branch = record.head_ref.to_lowercase();
    if branch.starts_with("release-please--") || RELEASE_PLEASE_AUTHOR.is_match(&author) {
        return Some("release");
    }
    if RELEASE_PLEASE_TITLE.is_match(&record.title)
        || record.body.starts_with(":robot: I have created a release")
    {
        return Some("release");
    }
    if branch.starts_with("dependabot/") || branch.starts_with("renovate/") {
        return Some("dependency");
    }
    if DEPENDENCY_AUTHOR.is_match(&author) {
        return Some("dependency");
    }
    if SNYK_TITLE.is_match(&record.title) {
        return Some("security");
    }
    if branch.starts_with("copilot/") && branch.contains("snyk") {
        return Some("security");
    }
    let labels: Vec<String> = record
        .labels
        .iter()
        .map(|label| label.to_lowercase())
        .collect();
    if labels.iter().any(|label| label.contains("autorelease")) {
        return Some("release");
    }
    if labels.iter().any(|label| label == "dependencies") {
        return Some("dependency");
    }
    if record.author_is_bot
        || BOT_SUFFIX.is_match(&record.author)
        || author.starts_with("app/")
        || SERVICE_AUTHOR.is_match(&author)
    {
        return Some("bot");
    }
    None
}

#[derive(Clone, Copy, Debug, Default)]
struct Distribution {
    count: usize,
    mean: Option<f64>,
    p25: Option<f64>,
    p50: Option<f64>,
    p75: Option<f64>,
    p90: Option<f64>,
    max: Option<f64>,
}

fn quantile(sorted: &[f64], fraction: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let index = (sorted.len() - 1) as f64 * fraction;
    let low = index.floor() as usize;
    let high = index.ceil() as usize;
    if low == high {
        return Some(sorted[low]);
    }
    Some(sorted[low] + (sorted[high] - sorted[low]) * (index - low as f64))
}

fn distribution(values: &[Option<f64>]) -> Distribution {
    let mut sorted: Vec<f64> = values
        .iter()
        .filter_map(|value| *value)
        .filter(|value| value.is_finite())
        .collect();
    sorted.sort_by(|left, right| left.partial_cmp(right).expect("finite values"));
    if sorted.is_empty() {
        return Distribution::default();
    }
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    Distribution {
        count: sorted.len(),
        mean: Some(mean),
        p25: quantile(&sorted, 0.25),
        p50: quantile(&sorted, 0.5),
        p75: quantile(&sorted, 0.75),
        p90: quantile(&sorted, 0.9),
        max: sorted.last().copied(),
    }
}

/// `Math.round`: halves round toward positive infinity.
fn round_js(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

/// `Number(value.toFixed(digits))` rendered the way JavaScript renders a number:
/// grouping separators, no trailing fractional zeros, `n/a` for a missing value.
fn format_number(value: Option<f64>, digits: usize) -> String {
    let Some(value) = value else {
        return "n/a".to_string();
    };
    if !value.is_finite() {
        return "n/a".to_string();
    }
    let negative = value < 0.0;
    let expanded = format!("{:.*}", 40, value.abs());
    let (whole, fraction) = expanded.split_once('.').unwrap_or((expanded.as_str(), ""));
    let fraction_bytes = fraction.as_bytes();
    let mut characters: Vec<u8> = whole.as_bytes().to_vec();
    for index in 0..digits {
        characters.push(*fraction_bytes.get(index).unwrap_or(&b'0'));
    }
    if *fraction_bytes.get(digits).unwrap_or(&b'0') >= b'5' {
        let mut carried = false;
        for index in (0..characters.len()).rev() {
            if characters[index] == b'9' {
                characters[index] = b'0';
            } else {
                characters[index] += 1;
                carried = true;
                break;
            }
        }
        if !carried {
            characters.insert(0, b'1');
        }
    }
    let text = String::from_utf8(characters).expect("decimal digits");
    let (whole_part, fraction_part) = if digits == 0 {
        (text.as_str(), "")
    } else {
        text.split_at(text.len() - digits)
    };
    let fraction_part = fraction_part.trim_end_matches('0');
    let mut grouped = String::new();
    let digits_of_whole = whole_part.len();
    for (index, character) in whole_part.chars().enumerate() {
        if index > 0 && (digits_of_whole - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(character);
    }
    let sign = if negative { "-" } else { "" };
    if fraction_part.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{fraction_part}")
    }
}

/// Renders a rounded count; a missing value reads `n/a` rather than `null`.
fn format_round(value: Option<f64>) -> String {
    match value {
        Some(value) if value.is_finite() => round_js(value).to_string(),
        _ => "n/a".to_string(),
    }
}

fn percent(part: usize, total: usize) -> String {
    if total == 0 {
        return "0%".to_string();
    }
    let value = part as f64 / total as f64 * 100.0;
    if value >= 10.0 {
        return format!("{}%", round_js(value));
    }
    let rounded = round_js(value * 10.0) as f64 / 10.0;
    if rounded.fract() == 0.0 {
        format!("{}%", rounded as i64)
    } else {
        format!("{rounded}%")
    }
}

static TEST_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|/)(__tests__|__test|tests?|e2e|spec)/|\.(test|spec)\.[cm]?[jt]sx?$")
        .expect("the test-path pattern")
});
static DOC_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|/)(docs?|README|CHANGELOG|CONTRIBUTING|AGENTS|ARCHITECTURE|UBIQUITOUS_LANGUAGE|RFC)(\.|$|/)")
        .expect("the documentation-path pattern")
});

fn is_test_file(path: &str) -> bool {
    TEST_FILE.is_match(path)
}

fn is_doc_file(path: &str) -> bool {
    DOC_FILE.is_match(path)
}

fn lines_of(record: &Record) -> i64 {
    record.additions.unwrap_or(0) + record.deletions.unwrap_or(0)
}

fn file_paths(record: &Record) -> Vec<String> {
    record.files.iter().map(|file| file.path.clone()).collect()
}

fn top_level_area(file_path: &str) -> String {
    let parts: Vec<&str> = file_path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() > 1 {
        parts[0].to_string()
    } else {
        "(root)".to_string()
    }
}

fn areas_of(record: &Record) -> usize {
    let mut seen: Vec<String> = file_paths(record)
        .iter()
        .map(|path| top_level_area(path))
        .collect();
    seen.sort();
    seen.dedup();
    seen.len()
}

struct Hotspot {
    name: String,
    prs: usize,
    lines: i64,
}

fn hotspot_stats(records: &[&Record]) -> (Vec<Hotspot>, Vec<Hotspot>) {
    let mut areas: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    let mut files: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    for record in records {
        let mut record_areas: Vec<String> = file_paths(record)
            .iter()
            .map(|path| top_level_area(path))
            .collect();
        record_areas.sort();
        record_areas.dedup();
        for area in record_areas {
            let entry = areas.entry(area).or_default();
            entry.0 += 1;
            entry.1 += lines_of(record);
        }
        for file in &record.files {
            let entry = files.entry(file.path.clone()).or_default();
            entry.0 += 1;
            entry.1 += file.additions + file.deletions;
        }
    }
    let sorted = |map: BTreeMap<String, (usize, i64)>| {
        let mut entries: Vec<Hotspot> = map
            .into_iter()
            .map(|(name, (prs, lines))| Hotspot { name, prs, lines })
            .collect();
        entries.sort_by(|left, right| {
            right
                .prs
                .cmp(&left.prs)
                .then(right.lines.cmp(&left.lines))
                .then(left.name.cmp(&right.name))
        });
        entries
    };
    (sorted(areas), sorted(files))
}

struct TitleStats {
    value: String,
    count: usize,
    median_lines: Option<f64>,
    median_files: Option<f64>,
}

fn grouped_title_stats(records: &[&Record], key_of: impl Fn(&Record) -> String) -> Vec<TitleStats> {
    let mut groups: BTreeMap<String, Vec<&Record>> = BTreeMap::new();
    for record in records {
        groups.entry(key_of(record)).or_default().push(*record);
    }
    let mut stats: Vec<TitleStats> = groups
        .into_iter()
        .map(|(value, group)| {
            let mut measured: Vec<f64> = group
                .iter()
                .filter(|record| record.additions.is_some() && record.deletions.is_some())
                .map(|record| lines_of(record) as f64)
                .collect();
            measured.sort_by(|left, right| left.partial_cmp(right).expect("finite values"));
            let mut files: Vec<f64> = group
                .iter()
                .filter_map(|record| record.changed_files.map(|files| files as f64))
                .collect();
            files.sort_by(|left, right| left.partial_cmp(right).expect("finite values"));
            TitleStats {
                count: group.len(),
                median_lines: quantile(&measured, 0.5),
                median_files: quantile(&files, 0.5),
                value,
            }
        })
        .collect();
    stats.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then(left.value.cmp(&right.value))
    });
    stats
}

const SIZE_BANDS: [(&str, fn(i64) -> bool); 5] = [
    ("1-20 lines", |value| value <= 20),
    ("21-100 lines", |value| value > 20 && value <= 100),
    ("101-300 lines", |value| value > 100 && value <= 300),
    ("301-1,000 lines", |value| value > 300 && value <= 1000),
    (">1,000 lines", |value| value > 1000),
];

fn parse_time(value: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).ok()
}

fn merged_millis(record: &Record) -> i64 {
    record
        .merged_at
        .as_deref()
        .and_then(parse_time)
        .map(|time| time.unix_timestamp() * 1_000 + i64::from(time.millisecond()))
        .unwrap_or(0)
}

fn sort_by_merged(records: &mut [Record]) {
    records.sort_by(|left, right| {
        merged_millis(right)
            .cmp(&merged_millis(left))
            .then(right.number.cmp(&left.number))
    });
}

fn iso_date(value: Option<&str>) -> String {
    value
        .and_then(parse_time)
        .map(|time| {
            let time = time.to_offset(time::UtcOffset::UTC);
            format!(
                "{:04}-{:02}-{:02}",
                time.year(),
                time.month() as u8,
                time.day()
            )
        })
        .unwrap_or_else(|| "n/a".to_string())
}

fn pr_link(record: &Record) -> String {
    if record.url.is_empty() {
        format!("#{}", record.number)
    } else {
        format!("[#{}]({})", record.number, record.url)
    }
}

fn count_by(values: impl IntoIterator<Item = String>) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for value in values {
        if value.is_empty() {
            continue;
        }
        *counts.entry(value).or_default() += 1;
    }
    let mut entries: Vec<(String, usize)> = counts.into_iter().collect();
    entries.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    entries
}

fn inline_code(text: &str) -> String {
    let value = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        return String::new();
    }
    if value.contains('`') {
        format!("\"{}\"", value.replace('"', "'"))
    } else {
        format!("`{value}`")
    }
}

fn cell(text: &str) -> String {
    static NEWLINES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\n+").expect("the newline run"));
    NEWLINES
        .replace_all(&text.replace('|', "\\|"), " ")
        .trim()
        .to_string()
}

fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut lines = Vec::new();
    let head: Vec<String> = headers.iter().map(|header| cell(header)).collect();
    lines.push(format!("| {} |", head.join(" | ")));
    let separator: Vec<String> = headers.iter().map(|_| "---".to_string()).collect();
    lines.push(format!("| {} |", separator.join(" | ")));
    for row in rows {
        let cells: Vec<String> = row.iter().map(|value| cell(value)).collect();
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    lines.join("\n")
}

fn trim_body(body: &str) -> String {
    let start = body.len() - body.trim_start().len();
    let stripped = if start > 0 && body[..start].ends_with('\n') {
        &body[start..]
    } else {
        body
    };
    stripped.trim_end().to_string()
}

fn body_lines(body: &str) -> Vec<String> {
    let trimmed = trim_body(body);
    if trimmed.is_empty() {
        Vec::new()
    } else {
        trimmed.split('\n').map(str::to_string).collect()
    }
}

fn non_empty_lines(body: &str) -> Vec<String> {
    body_lines(body)
        .into_iter()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

static HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(#{1,4})\s+(.+?)\s*$").expect("the heading pattern"));

fn headings_of(body: &str) -> Vec<String> {
    let mut headings = Vec::new();
    let mut fenced = false;
    for raw_line in body.split('\n') {
        let line = raw_line.trim_start();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || raw_line.starts_with("    ") || raw_line.starts_with('\t') {
            continue;
        }
        if let Some(captures) = HEADING.captures(line) {
            let text = captures
                .get(2)
                .map(|text| text.as_str())
                .unwrap_or_default();
            headings.push(text.trim_end_matches([':', '#']).trim().to_string());
        }
    }
    headings
}

fn heading_key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

static TRACKER_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|[\s\[(])(?:[A-Z][A-Z0-9]{1,9}[#-]\d+|#\d+)\b").expect("the tracker pattern")
});
static HASH_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Z][A-Z0-9]{1,9})#\d+\b").expect("the hash-prefix pattern"));
static DASH_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Z][A-Z0-9]{1,9})-\d+\b").expect("the dash-prefix pattern"));

struct TrackerForm {
    label: String,
    pattern: Regex,
}

fn tracker_forms_of(records: &[Record]) -> Vec<TrackerForm> {
    let mut hash_prefixes: BTreeMap<String, usize> = BTreeMap::new();
    let mut dash_prefixes: BTreeMap<String, usize> = BTreeMap::new();
    for record in records {
        let text = format!("{}\n{}", record.title, record.body);
        for captures in HASH_PREFIX.captures_iter(&text) {
            *hash_prefixes.entry(captures[1].to_string()).or_default() += 1;
        }
        for captures in DASH_PREFIX.captures_iter(&text) {
            *dash_prefixes.entry(captures[1].to_string()).or_default() += 1;
        }
    }
    let mut forms = Vec::new();
    for prefix in hash_prefixes.keys() {
        forms.push(TrackerForm {
            label: format!("`{prefix}#<number>`"),
            pattern: Regex::new(&format!(r"\b{prefix}#\d+\b")).expect("a tracker form"),
        });
    }
    for (prefix, _count) in dash_prefixes.iter().filter(|(_, count)| **count >= 2) {
        forms.push(TrackerForm {
            label: format!("`{prefix}-<number>`"),
            pattern: Regex::new(&format!(r"\b{prefix}-\d+\b")).expect("a tracker form"),
        });
    }
    forms.push(TrackerForm {
        label: "`#<number>`".to_string(),
        pattern: Regex::new(r"(^|[^\w])#\d+").expect("the bare tracker form"),
    });
    forms
}

struct Opener {
    kind: String,
    example: String,
}

static HEADING_OPENER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(#{1,4})\s+").expect("the heading opener"));
static PROBLEM_OPENER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(Issue|Problem|Summary|Context)\b\s*:?").expect("the problem opener")
});

static PREFIX_BEFORE_HASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z]#").expect("a hash prefix"));
static BARE_ISSUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#\d").expect("a bare issue"));
static PREFIX_TRACKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9]{1,9}[#-]\d").expect("a prefixed tracker"));

fn opener_of(body: &str) -> Opener {
    let lines = non_empty_lines(body);
    let Some(first) = lines.first() else {
        return Opener {
            kind: "empty".to_string(),
            example: String::new(),
        };
    };
    if first.starts_with("<!--") {
        return Opener {
            kind: "template comment".to_string(),
            example: first.clone(),
        };
    }
    if HEADING_OPENER.is_match(first) {
        return Opener {
            kind: format!("heading: {}", HEADING_OPENER.replace(first, "")),
            example: first.clone(),
        };
    }
    let looks_like_tracker = first.starts_with('[')
        || PREFIX_BEFORE_HASH.is_match(first)
        || BARE_ISSUE.is_match(first)
        || PREFIX_TRACKER.is_match(first);
    if looks_like_tracker && TRACKER_LINE.is_match(first) {
        return Opener {
            kind: "work-item/issue link".to_string(),
            example: first.clone(),
        };
    }
    if PROBLEM_OPENER.is_match(first) {
        return Opener {
            kind: "problem statement".to_string(),
            example: first.clone(),
        };
    }
    Opener {
        kind: "prose".to_string(),
        example: first.clone(),
    }
}

static FILE_FENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```.*?```").expect("a code fence"));
static INLINE_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`[^`]*`").expect("inline code"));
static URL_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://\S+").expect("a URL"));
static LIST_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*[-*]\s+").expect("a list marker"));
static HEADING_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^#+\s+").expect("a heading marker"));

fn sentence_stats(body: &str) -> (usize, usize) {
    let prose = FILE_FENCE.replace_all(body, " ");
    let prose = INLINE_CODE.replace_all(&prose, " ");
    let prose = URL_PATTERN.replace_all(&prose, " ");
    let prose = LIST_MARKER.replace_all(&prose, " ");
    let prose = HEADING_MARKER.replace_all(&prose, " ");
    let sentences = split_sentences(&prose).len();
    let words = prose
        .split_whitespace()
        .filter(|word| word.chars().any(counted_word_character))
        .count();
    (sentences, words)
}

fn split_sentences(prose: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    let mut characters = prose.chars().peekable();
    while let Some(character) = characters.next() {
        current.push(character);
        if matches!(character, '.' | '!' | '?') {
            let mut consumed = false;
            while let Some(next) = characters.peek() {
                if next.is_whitespace() {
                    characters.next();
                    consumed = true;
                } else {
                    break;
                }
            }
            if consumed {
                sentences.push(std::mem::take(&mut current));
            }
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current);
    }
    sentences.retain(|sentence| !sentence.trim().is_empty());
    sentences
}

fn counted_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || "ÁÉÍÓÖŐÚÜŰáéíóöőúüű".contains(character)
}

static COMMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").expect("a comment"));
static VOCABULARY_HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*#{1,4}\s+.*$").expect("a heading line"));
static VOCABULARY_QUOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*>\s?").expect("a quote marker"));

const STOP_WORDS: &[&str] = &[
    "about", "above", "after", "again", "against", "all", "also", "an", "and", "any", "are", "as",
    "at", "be", "because", "been", "before", "being", "below", "between", "both", "but", "by",
    "can", "could", "did", "do", "does", "doing", "done", "down", "during", "each", "else", "few",
    "for", "from", "further", "had", "has", "have", "having", "here", "how", "if", "in", "into",
    "is", "it", "its", "itself", "just", "like", "made", "make", "many", "may", "me", "might",
    "more", "most", "much", "must", "my", "no", "nor", "not", "now", "of", "off", "on", "once",
    "only", "or", "other", "our", "out", "over", "own", "same", "she", "should", "so", "some",
    "such", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this",
    "those", "through", "to", "too", "under", "until", "up", "very", "was", "we", "were", "what",
    "when", "where", "which", "while", "who", "whom", "why", "will", "with", "would", "you",
    "your",
];

fn vocabulary(records: &[Record]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for record in records {
        let prose = FILE_FENCE.replace_all(&record.body, " ");
        let prose = INLINE_CODE.replace_all(&prose, " ");
        let prose = COMMENT.replace_all(&prose, " ");
        let prose = URL_PATTERN.replace_all(&prose, " ");
        let prose = VOCABULARY_HEADING.replace_all(&prose, " ");
        let prose = LIST_MARKER.replace_all(&prose, " ");
        let prose = VOCABULARY_QUOTE.replace_all(&prose, " ");
        for word in words_of(&prose.to_lowercase()) {
            if STOP_WORDS.contains(&word.as_str()) {
                continue;
            }
            *counts.entry(word).or_default() += 1;
        }
    }
    let mut entries: Vec<(String, usize)> = counts.into_iter().collect();
    entries.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    entries.truncate(12);
    entries
}

fn words_of(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut run = String::new();
    let flush = |run: &mut String, words: &mut Vec<String>| {
        if run.is_empty() {
            return;
        }
        if let Some(start) = run.find(|character: char| character.is_ascii_lowercase()) {
            let candidate = &run[start..];
            if candidate.chars().count() >= 4 {
                words.push(candidate.to_string());
            }
        }
        run.clear();
    };
    for character in text.chars() {
        if character.is_ascii_lowercase() || character == '-' {
            run.push(character);
        } else {
            flush(&mut run, &mut words);
        }
    }
    flush(&mut run, &mut words);
    words
}

static TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(feat|fix|chore|docs|style|refactor|test|ci|perf|build|revert)(?:\(([^)]+)\))?(!)?:\s+(.+)$")
        .expect("the title pattern")
});

struct TitleInfo {
    conventional: bool,
    kind: Option<String>,
    scope: Option<String>,
    breaking: bool,
}

fn title_info(title: &str) -> TitleInfo {
    match TITLE.captures(title) {
        Some(captures) => TitleInfo {
            conventional: true,
            kind: captures.get(1).map(|value| value.as_str().to_string()),
            scope: captures.get(2).map(|value| value.as_str().to_string()),
            breaking: captures.get(3).is_some(),
        },
        None => TitleInfo {
            conventional: false,
            kind: None,
            scope: None,
            breaking: false,
        },
    }
}

fn pick_exemplars(primary: &[&Record], median_lines: f64) -> Vec<Record> {
    let mut dated: Vec<&Record> = primary.to_vec();
    dated.sort_by(|left, right| {
        merged_millis(right)
            .cmp(&merged_millis(left))
            .then(right.number.cmp(&left.number))
    });
    let mut chosen: Vec<Record> = Vec::new();
    let mut seen: Vec<i64> = Vec::new();
    let add = |record: &Record, chosen: &mut Vec<Record>, seen: &mut Vec<i64>| {
        if seen.contains(&record.number) {
            return;
        }
        let body = trim_body(&record.body);
        if body.is_empty() || body.contains("<!--") {
            return;
        }
        seen.push(record.number);
        chosen.push(record.clone());
    };
    for record in dated.iter().take(20) {
        if chosen.len() == 3 {
            break;
        }
        add(record, &mut chosen, &mut seen);
    }
    let mut by_closeness: Vec<&Record> = primary
        .iter()
        .copied()
        .filter(|record| !trim_body(&record.body).is_empty() && !record.body.contains("<!--"))
        .collect();
    by_closeness.sort_by(|left, right| {
        let left_distance = (body_lines(&left.body).len() as f64 - median_lines).abs();
        let right_distance = (body_lines(&right.body).len() as f64 - median_lines).abs();
        left_distance
            .partial_cmp(&right_distance)
            .expect("finite distances")
            .then(right.number.cmp(&left.number))
    });
    for record in by_closeness {
        if chosen.len() == 5 {
            break;
        }
        add(record, &mut chosen, &mut seen);
    }
    chosen
}

fn render_exemplars(records: &[Record]) -> String {
    let blocks: Vec<String> = records
        .iter()
        .map(|record| {
            let mut quoted = vec![format!("> PR #{} — {}", record.number, record.title)];
            let lines = body_lines(&record.body);
            if lines.is_empty() {
                quoted.push(">".to_string());
            } else {
                for line in lines {
                    if line.trim().is_empty() {
                        quoted.push(">".to_string());
                    } else {
                        quoted.push(format!("> {}", line.trim_end()));
                    }
                }
            }
            quoted.join("\n")
        })
        .collect();
    blocks.join("\n\n")
}

fn yaml_string(value: &str) -> String {
    let compact = value.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("'{}'", compact.replace('\'', "''"))
}

fn is_degraded_profile(content: &str) -> bool {
    content.contains("Degraded pull request style profile for ")
}

fn profile_description(project: &str, degraded: bool) -> String {
    if degraded {
        return format!(
            "Degraded pull request style profile for {project}, built from git history only. Not a style or acceptance reference until the forge sample is readable."
        );
    }
    format!(
        "Author or review a pull request in {project}. Use before opening, sizing, titling, or describing a pull request, and when reviewing one against local convention: it states the measured merge size envelope, title and branch grammar, description structure, and verbatim merged descriptions from the repository's most recently merged pull requests."
    )
}

static CLOSING_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(Closes|Fixes|Resolves)\b").expect("the closing pattern"));
static BRANCH_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([^/]+)/").expect("the branch prefix"));
static WORK_ITEM_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{4,}").expect("the work-item pattern"));
static BULLET_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*[-*]\s+").expect("a bullet line"));
static CHECKLIST_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*[-*]\s+\[[ x]\]").expect("a checklist line"));

struct RenderedProfile {
    description: String,
    body: String,
}

fn distribution_json(distribution: &Distribution) -> Value {
    json!({
        "count": distribution.count,
        "mean": distribution.mean,
        "p25": distribution.p25,
        "p50": distribution.p50,
        "p75": distribution.p75,
        "p90": distribution.p90,
        "max": distribution.max,
    })
}

/// The structured facts the Discover PR Style page renders. Every value is the
/// analyzer's own measurement of the same sample the skill body describes; no
/// consumer computes a statistic of its own.
fn profile_facts(target: &Target, limit: usize, sample: &[Record], source: &Source) -> Value {
    let automation: Vec<&Record> = sample
        .iter()
        .filter(|record| automation_family(record).is_some())
        .collect();
    let families = count_by(
        automation
            .iter()
            .filter_map(|record| automation_family(record).map(str::to_string))
            .collect::<Vec<_>>(),
    );
    let primary: Vec<&Record> = sample
        .iter()
        .filter(|record| automation_family(record).is_none())
        .collect();
    let n = primary.len();
    let bodies: Vec<&Record> = primary
        .iter()
        .copied()
        .filter(|record| !trim_body(&record.body).is_empty())
        .collect();
    let body_texts: Vec<String> = bodies.iter().map(|record| record.body.clone()).collect();
    let mut window: Vec<&String> = sample
        .iter()
        .filter_map(|record| record.merged_at.as_ref())
        .collect();
    window.sort();

    let line_counted: Vec<&Record> = primary
        .iter()
        .copied()
        .filter(|record| record.additions.is_some() && record.deletions.is_some())
        .collect();
    let lines = distribution(
        &line_counted
            .iter()
            .map(|record| Some(lines_of(record) as f64))
            .collect::<Vec<_>>(),
    );
    let additions = distribution(
        &line_counted
            .iter()
            .map(|record| record.additions.map(|value| value as f64))
            .collect::<Vec<_>>(),
    );
    let deletions = distribution(
        &line_counted
            .iter()
            .map(|record| record.deletions.map(|value| value as f64))
            .collect::<Vec<_>>(),
    );
    let files = distribution(
        &primary
            .iter()
            .map(|record| record.changed_files.map(|value| value as f64))
            .collect::<Vec<_>>(),
    );
    let bands: Vec<Value> = SIZE_BANDS
        .iter()
        .map(|(label, test)| {
            let count = line_counted
                .iter()
                .filter(|record| test(lines_of(record)))
                .count();
            json!({
                "label": label,
                "count": count,
                "share": if line_counted.is_empty() { 0.0 } else { count as f64 / line_counted.len() as f64 },
            })
        })
        .collect();

    let titles: Vec<TitleInfo> = primary
        .iter()
        .map(|record| title_info(&record.title))
        .collect();
    let conventional = titles.iter().filter(|info| info.conventional).count();
    let scopes = count_by(
        titles
            .iter()
            .filter_map(|info| info.scope.clone())
            .collect::<Vec<_>>(),
    );
    let title_lengths = distribution(
        &primary
            .iter()
            .map(|record| Some(record.title.chars().count() as f64))
            .collect::<Vec<_>>(),
    );
    let type_stats = grouped_title_stats(&primary, |record| {
        title_info(&record.title)
            .kind
            .unwrap_or_else(|| "unconventional".to_string())
    });
    let dominant_type = type_stats
        .iter()
        .find(|entry| entry.value != "unconventional")
        .map(|entry| Value::String(entry.value.clone()))
        .unwrap_or(Value::Null);

    let opener_counts = count_by(
        body_texts
            .iter()
            .map(|body| opener_of(body).kind)
            .collect::<Vec<_>>(),
    );
    let mut heading_presence: BTreeMap<String, usize> = BTreeMap::new();
    for body in &body_texts {
        let mut keys: Vec<String> = headings_of(body)
            .iter()
            .map(|text| heading_key(text))
            .collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            *heading_presence.entry(key).or_default() += 1;
        }
    }
    let mut headings: Vec<(String, usize)> = heading_presence
        .into_iter()
        .collect::<Vec<(String, usize)>>();
    headings.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    let body_lines = distribution(
        &body_texts
            .iter()
            .map(|body| Some(body_lines(body).len() as f64))
            .collect::<Vec<_>>(),
    );
    let body_chars = distribution(
        &body_texts
            .iter()
            .map(|body| Some(trim_body(body).chars().count() as f64))
            .collect::<Vec<_>>(),
    );

    let branch_prefixes = count_by(
        primary
            .iter()
            .filter_map(|record| {
                BRANCH_PREFIX
                    .captures(&record.head_ref)
                    .map(|captures| captures[1].to_string())
            })
            .collect::<Vec<_>>(),
    );
    let branch_work_items = primary
        .iter()
        .filter(|record| WORK_ITEM_PATTERN.is_match(&record.head_ref))
        .count();
    let exemplars = pick_exemplars(&primary, lines.p50.unwrap_or(0.0));
    let project = display_project(target);
    let host = target
        .remote
        .as_ref()
        .map(|remote| remote.host.clone())
        .unwrap_or_else(|| "no origin remote".to_string());
    json!({
        "project": project,
        "forge": target.forge.map(Forge::as_str).unwrap_or("unknown"),
        "host": host,
        "source": if source.source_kind == SourceKind::Forge { "forge" } else { "git" },
        "degraded": source.source_kind != SourceKind::Forge,
        "unavailable": source.unavailable,
        "selection": source.selection,
        "sample": {
            "count": sample.len(),
            "limit": limit,
            "primary": n,
            "automation": automation.len(),
            "automationFamilies": families
                .iter()
                .map(|(family, count)| json!({"family": family, "count": count}))
                .collect::<Vec<Value>>(),
        },
        "window": match (window.first(), window.last()) {
            (Some(from), Some(to)) => json!({"from": from, "to": to}),
            _ => Value::Null,
        },
        "size": {
            "lines": distribution_json(&lines),
            "additions": distribution_json(&additions),
            "deletions": distribution_json(&deletions),
            "files": distribution_json(&files),
            "bands": bands,
            "ceilingLines": lines.p90,
            "ceilingFiles": files.p90,
            "counted": line_counted.len(),
        },
        "title": {
            "conventional": conventional,
            "of": n,
            "dominantType": dominant_type,
            "scopes": scopes
                .iter()
                .map(|(scope, count)| json!({"scope": scope, "count": count}))
                .collect::<Vec<Value>>(),
            "medianChars": title_lengths.p50,
            "types": type_stats
                .iter()
                .map(|entry| json!({
                    "type": entry.value,
                    "count": entry.count,
                    "share": if n == 0 { 0.0 } else { entry.count as f64 / n as f64 },
                }))
                .collect::<Vec<Value>>(),
        },
        "description": {
            "withBody": bodies.len(),
            "empty": n.saturating_sub(bodies.len()),
            "medianLines": body_lines.p50,
            "medianChars": body_chars.p50,
            "openers": opener_counts
                .iter()
                .map(|(kind, count)| json!({"kind": kind, "count": count}))
                .collect::<Vec<Value>>(),
            "headings": headings
                .iter()
                .take(12)
                .map(|(heading, count)| json!({"heading": heading, "count": count}))
                .collect::<Vec<Value>>(),
        },
        "branch": {
            "of": n,
            "withWorkItem": branch_work_items,
            "prefixes": branch_prefixes
                .iter()
                .map(|(prefix, count)| json!({"prefix": prefix, "count": count}))
                .collect::<Vec<Value>>(),
        },
        "exemplars": exemplars
            .iter()
            .map(|record| json!({
                "number": record.number,
                "title": record.title,
                "body": trim_body(&record.body),
            }))
            .collect::<Vec<Value>>(),
    })
}

/// Builds the whole portable skill from the sample.
fn render(target: &Target, limit: usize, sample: &[Record], source: &Source) -> String {
    let parts = render_parts(target, limit, sample, source);
    format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}",
        profile_skill_name(target),
        yaml_string(&parts.description),
        parts.body
    )
}

/// Builds the analyzer's description and markdown body, the bytes the Discover
/// staging tool wraps in its managed frontmatter.
fn render_parts(
    target: &Target,
    limit: usize,
    sample: &[Record],
    source: &Source,
) -> RenderedProfile {
    let automation: Vec<&Record> = sample
        .iter()
        .filter(|record| automation_family(record).is_some())
        .collect();
    let families = count_by(
        automation
            .iter()
            .filter_map(|record| automation_family(record).map(str::to_string))
            .collect::<Vec<_>>(),
    );
    let primary: Vec<&Record> = sample
        .iter()
        .filter(|record| automation_family(record).is_none())
        .collect();
    let n = primary.len();
    let mut sample_window: Vec<&String> = sample
        .iter()
        .filter_map(|record| record.merged_at.as_ref())
        .collect();
    sample_window.sort();
    let project = display_project(target);
    let with_paths = primary
        .iter()
        .filter(|record| !record.files.is_empty())
        .count();
    let tracker_forms = tracker_forms_of(
        &primary
            .iter()
            .map(|record| (*record).clone())
            .collect::<Vec<_>>(),
    );
    let degraded = source.source_kind != SourceKind::Forge;
    let mut out: Vec<String> = Vec::new();

    out.push(format!("# Pull request style — {project}"));
    out.push(String::new());
    out.push(if degraded {
        "Degraded profile. The forge sample was unavailable, so this file describes git history only. Never use it as a style or acceptance reference; fix the credential and regenerate.".to_string()
    } else {
        "Read this before writing or reviewing a pull request in this repository. It states the merge size envelope, the ceiling that needs a split or a mechanical explanation, the title and branch grammar, the description structure, and verbatim merged descriptions to match.".to_string()
    });
    out.push(String::new());
    out.push(format!(
        "Generated by the `/{COMMAND_NAME}` command from the merged pull request sample below. Every run rewrites this file in full; do not hand-edit the measured numbers."
    ));
    out.push(String::new());
    out.push("## Sample".to_string());
    out.push(String::new());
    let forge_name = target.forge.map(Forge::as_str).unwrap_or("unknown");
    let host = target
        .remote
        .as_ref()
        .map(|remote| remote.host.clone())
        .unwrap_or_else(|| "no origin remote".to_string());
    let mut source_rows = vec![
        vec!["Repository".to_string(), format!("`{project}`")],
        vec![
            "Forge".to_string(),
            match target.forge {
                Some(forge) => format!("`{}` on `{host}`", forge.as_str()),
                None => "`unknown`".to_string(),
            },
        ],
        vec![
            "Source".to_string(),
            if source.source_kind == SourceKind::Forge {
                source.auth_source.clone()
            } else {
                format!(
                    "{} (degraded: forge sample unavailable)",
                    source.auth_source
                )
            },
        ],
        vec!["Selection".to_string(), source.selection.clone()],
        vec![
            "Sample".to_string(),
            format!(
                "{} merged pull requests, sorted newest merge first",
                sample.len()
            ),
        ],
    ];
    if !sample_window.is_empty() {
        source_rows.push(vec![
            if source.source_kind == SourceKind::Forge {
                "Merged window".to_string()
            } else {
                "Commit window".to_string()
            },
            format!(
                "{} → {}",
                sample_window[0],
                sample_window[sample_window.len() - 1]
            ),
        ]);
    }
    source_rows.push(vec![
        "Primary sample".to_string(),
        format!("{n} of {} non-automation pull requests", sample.len()),
    ]);
    source_rows.push(vec![
        "Automation excluded".to_string(),
        if automation.is_empty() {
            "none".to_string()
        } else {
            format!(
                "{} ({})",
                automation.len(),
                families
                    .iter()
                    .map(|(family, count)| format!("{family} {count}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        },
    ]);
    out.push(table(&["Field", "Value"], &source_rows));
    out.push(String::new());
    out.push("- Percentiles use linear interpolation over sorted values; the mean is arithmetic. Changed lines are additions plus deletions.".to_string());
    out.push("- An excluded automation pull request is one whose author is a bot, whose branch or title belongs to a release/dependency/Snyk-remediation tool, or whose labels include `autorelease` or `dependencies`.".to_string());
    out.push(format!(
        "- Not measured: approvals, review rounds, CI duration, and merge method{}.",
        if source.source_kind == SourceKind::Forge {
            format!("; the forge's bulk list query cannot return them for {limit} pull requests without per-request calls")
        } else {
            String::new()
        }
    ));
    out.push(
        "- The distributions describe what this repository has merged, not a quality guarantee."
            .to_string(),
    );
    out.push(if with_paths > 0 {
        format!("- File paths are available for `{with_paths} of {n}` primary pull requests, so area, hotspot, and test-path statistics cover that subset.")
    } else {
        "- File paths are unavailable for this forge sample, so area, hotspot, and test-path statistics are omitted.".to_string()
    });
    out.push(String::new());
    if let Some(reason) = &source.unavailable {
        out.push(format!("> Forge sample unavailable: {reason}"));
        out.push("> The facts below describe git history only: bodies come from commit messages where present; authors, labels, and merge mechanics are unknown.".to_string());
        out.push(String::new());
    }

    let bodies: Vec<&Record> = primary
        .iter()
        .copied()
        .filter(|record| !trim_body(&record.body).is_empty())
        .collect();
    let body_texts: Vec<String> = bodies.iter().map(|record| record.body.clone()).collect();
    let empty_bodies = n.saturating_sub(bodies.len());

    if n > 0 {
        let titles: Vec<TitleInfo> = primary
            .iter()
            .map(|record| title_info(&record.title))
            .collect();
        let conventional = titles.iter().filter(|info| info.conventional).count();
        let scopes = count_by(
            titles
                .iter()
                .filter_map(|info| info.scope.clone())
                .collect::<Vec<_>>(),
        );
        let title_lengths = distribution(
            &primary
                .iter()
                .map(|record| Some(record.title.chars().count() as f64))
                .collect::<Vec<_>>(),
        );
        let title_forms: Vec<(&TrackerForm, usize)> = tracker_forms
            .iter()
            .map(|form| {
                (
                    form,
                    primary
                        .iter()
                        .filter(|record| form.pattern.is_match(&record.title))
                        .count(),
                )
            })
            .filter(|(_, count)| *count > 0)
            .collect();

        let line_counted: Vec<&Record> = primary
            .iter()
            .copied()
            .filter(|record| record.additions.is_some() && record.deletions.is_some())
            .collect();
        let lines = distribution(
            &line_counted
                .iter()
                .map(|record| Some(lines_of(record) as f64))
                .collect::<Vec<_>>(),
        );
        let additions = distribution(
            &line_counted
                .iter()
                .map(|record| record.additions.map(|value| value as f64))
                .collect::<Vec<_>>(),
        );
        let deletions = distribution(
            &line_counted
                .iter()
                .map(|record| record.deletions.map(|value| value as f64))
                .collect::<Vec<_>>(),
        );
        let changed_files = distribution(
            &primary
                .iter()
                .map(|record| record.changed_files.map(|value| value as f64))
                .collect::<Vec<_>>(),
        );
        let all_lines = distribution(
            &sample
                .iter()
                .filter(|record| record.additions.is_some() && record.deletions.is_some())
                .map(|record| Some(lines_of(record) as f64))
                .collect::<Vec<_>>(),
        );
        let all_files = distribution(
            &sample
                .iter()
                .map(|record| record.changed_files.map(|value| value as f64))
                .collect::<Vec<_>>(),
        );
        let areas = distribution(
            &primary
                .iter()
                .map(|record| Some(areas_of(record) as f64))
                .collect::<Vec<_>>(),
        );
        let all_areas = distribution(
            &sample
                .iter()
                .map(|record| Some(areas_of(record) as f64))
                .collect::<Vec<_>>(),
        );
        let deletion_share = distribution(
            &line_counted
                .iter()
                .map(|record| {
                    let added = record.additions.unwrap_or(0);
                    let removed = record.deletions.unwrap_or(0);
                    Some(if added + removed == 0 {
                        0.0
                    } else {
                        removed as f64 / (added + removed) as f64
                    })
                })
                .collect::<Vec<_>>(),
        )
        .p50;

        out.push("## Size".to_string());
        out.push(String::new());
        if line_counted.is_empty() && changed_files.count == 0 {
            out.push("This forge sample reports neither changed-line nor changed-file counts, so the size envelope is unavailable. Use the description and convention sections; do not infer a size target.".to_string());
            out.push(String::new());
        } else {
            let row = |label: &str, values: &[Option<f64>]| {
                let mut cells = vec![label.to_string()];
                cells.extend(values.iter().map(|value| format_number(*value, 1)));
                cells
            };
            out.push(table(
                &["Measure", "Mean", "p25", "Median", "p75", "p90", "Max"],
                &[
                    row(
                        "Changed lines (primary)",
                        &[
                            lines.mean, lines.p25, lines.p50, lines.p75, lines.p90, lines.max,
                        ],
                    ),
                    row(
                        "Additions (primary)",
                        &[
                            additions.mean,
                            additions.p25,
                            additions.p50,
                            additions.p75,
                            additions.p90,
                            additions.max,
                        ],
                    ),
                    row(
                        "Deletions (primary)",
                        &[
                            deletions.mean,
                            deletions.p25,
                            deletions.p50,
                            deletions.p75,
                            deletions.p90,
                            deletions.max,
                        ],
                    ),
                    row(
                        "Changed files (primary)",
                        &[
                            changed_files.mean,
                            changed_files.p25,
                            changed_files.p50,
                            changed_files.p75,
                            changed_files.p90,
                            changed_files.max,
                        ],
                    ),
                    row(
                        "Changed lines (all)",
                        &[
                            all_lines.mean,
                            all_lines.p25,
                            all_lines.p50,
                            all_lines.p75,
                            all_lines.p90,
                            all_lines.max,
                        ],
                    ),
                    row(
                        "Changed files (all)",
                        &[
                            all_files.mean,
                            all_files.p25,
                            all_files.p50,
                            all_files.p75,
                            all_files.p90,
                            all_files.max,
                        ],
                    ),
                ],
            ));
            out.push(String::new());
            out.push(format!(
                "Line counts are available for `{} of {n}` primary pull requests.",
                line_counted.len()
            ));
            out.push(String::new());
        }
        if let Some(median) = lines.p50 {
            if median != 0.0 {
                out.push(format!(
                    "The mean is {}x the median, so a few very large merges pull it up. Use the median and the middle half for authoring decisions.",
                    format_number(lines.mean.map(|mean| mean / median), 1)
                ));
                out.push(String::new());
            }
        }
        if !line_counted.is_empty() {
            out.push("### Size bands".to_string());
            out.push(String::new());
            let bands: Vec<Vec<String>> = SIZE_BANDS
                .iter()
                .map(|(label, test)| {
                    let count = line_counted
                        .iter()
                        .filter(|record| test(lines_of(record)))
                        .count();
                    vec![
                        (*label).to_string(),
                        count.to_string(),
                        percent(count, line_counted.len()),
                    ]
                })
                .collect();
            out.push(table(&["Changed lines", "Pull requests", "Share"], &bands));
            out.push(String::new());
            out.push(format!(
                "Median deletions share of changed lines: `{}`%. A high share means replacement or removal, not only additive work.",
                format_number(deletion_share.map(|share| share * 100.0), 0)
            ));
            out.push(String::new());
        }

        let with_tests = primary
            .iter()
            .filter(|record| record.files.iter().any(|file| is_test_file(&file.path)))
            .count();
        let with_docs = primary
            .iter()
            .filter(|record| record.files.iter().any(|file| is_doc_file(&file.path)))
            .count();
        let multi_area = primary
            .iter()
            .filter(|record| areas_of(record) >= 3)
            .count();
        let one_file = primary
            .iter()
            .filter(|record| record.changed_files == Some(1))
            .count();
        let to_main = primary
            .iter()
            .filter(|record| record.base_ref == "main")
            .count();
        let drafts = primary.iter().filter(|record| record.draft).count();
        let median_test_files = {
            let mut counts: Vec<f64> = primary
                .iter()
                .map(|record| {
                    record
                        .files
                        .iter()
                        .filter(|file| is_test_file(&file.path))
                        .count() as f64
                })
                .collect();
            counts.sort_by(|left, right| left.partial_cmp(right).expect("finite counts"));
            quantile(&counts, 0.5)
        };

        out.push("## Complexity".to_string());
        out.push(String::new());
        if with_paths == 0 {
            out.push("- File paths are unavailable for this forge sample, so area, hotspot, test-path, and documentation statistics are not reported.".to_string());
            out.push(String::new());
        } else {
            out.push(table(
                &["Measure", "Mean", "Median", "p75", "p90"],
                &[
                    vec![
                        "Top-level areas touched (primary)".to_string(),
                        format_number(areas.mean, 1),
                        format_number(areas.p50, 1),
                        format_number(areas.p75, 1),
                        format_number(areas.p90, 1),
                    ],
                    vec![
                        "Top-level areas touched (all)".to_string(),
                        format_number(all_areas.mean, 1),
                        format_number(all_areas.p50, 1),
                        format_number(all_areas.p75, 1),
                        format_number(all_areas.p90, 1),
                    ],
                ],
            ));
            out.push(String::new());
            out.push(format!(
                "- `{with_tests} of {n}` change at least one test file; the median is `{}` test files per pull request.",
                format_number(median_test_files, 0)
            ));
            out.push(format!(
                "- `{with_docs} of {n}` change at least one documentation, changelog, or release-note path."
            ));
            out.push(format!(
                "- `{multi_area} of {n}` touch three or more top-level areas; `{one_file} of {n}` touch exactly one file."
            ));
            out.push(String::new());
        }
        out.push(format!(
            "- `{drafts} of {n}` were merged while marked as drafts."
        ));
        out.push(format!(
            "- `{to_main} of {n}` target `main`{}.",
            if to_main == n {
                ""
            } else {
                "; the rest target another base branch"
            }
        ));
        out.push(String::new());

        if with_paths > 0 {
            let (hotspot_areas, hotspot_files) = hotspot_stats(&primary);
            out.push("### Hotspot top-level areas".to_string());
            out.push(String::new());
            let area_rows: Vec<Vec<String>> = hotspot_areas
                .iter()
                .take(8)
                .map(|entry| {
                    vec![
                        inline_code(&entry.name),
                        entry.prs.to_string(),
                        format_number(Some(entry.lines as f64), 0),
                    ]
                })
                .collect();
            out.push(table(
                &["Area", "Pull requests", "Changed lines in those PRs"],
                &area_rows,
            ));
            out.push(String::new());
            out.push("### Hotspot files".to_string());
            out.push(String::new());
            let file_rows: Vec<Vec<String>> = hotspot_files
                .iter()
                .take(8)
                .map(|entry| {
                    vec![
                        inline_code(&entry.name),
                        entry.prs.to_string(),
                        format_number(Some(entry.lines as f64), 0),
                    ]
                })
                .collect();
            out.push(table(
                &["File", "Pull requests", "Changed lines"],
                &file_rows,
            ));
            out.push(String::new());
        }

        let type_stats = grouped_title_stats(&primary, |record| {
            title_info(&record.title)
                .kind
                .unwrap_or_else(|| "unconventional".to_string())
        });
        out.push("## Title".to_string());
        out.push(String::new());
        let type_rows: Vec<Vec<String>> = type_stats
            .iter()
            .map(|entry| {
                vec![
                    if entry.value == "unconventional" {
                        "unconventional".to_string()
                    } else {
                        inline_code(&entry.value)
                    },
                    entry.count.to_string(),
                    percent(entry.count, n),
                    entry
                        .median_lines
                        .map(|value| format_number(Some(value), 0))
                        .unwrap_or_else(|| "n/a".to_string()),
                    entry
                        .median_files
                        .map(|value| format_number(Some(value), 0))
                        .unwrap_or_else(|| "n/a".to_string()),
                ]
            })
            .collect();
        out.push(table(
            &[
                "Type",
                "Pull requests",
                "Share",
                "Median lines",
                "Median files",
            ],
            &type_rows,
        ));
        out.push(String::new());
        let scope_text = if scopes.is_empty() {
            "none".to_string()
        } else {
            let mut text = scopes
                .iter()
                .take(6)
                .map(|(scope, count)| format!("`{scope}` {count}"))
                .collect::<Vec<_>>()
                .join(", ");
            if scopes.len() > 6 {
                text.push_str(&format!(", plus {} more", scopes.len() - 6));
            }
            text
        };
        out.push(format!(
            "- Conventional Commit prefix: `{conventional} of {n}`; scopes: {scope_text}."
        ));
        out.push(format!(
            "- Breaking marker `!`: `{}` titles.",
            titles.iter().filter(|info| info.breaking).count()
        ));
        out.push(if title_forms.is_empty() {
            "- Work-item/issue token in the title: none.".to_string()
        } else {
            format!(
                "- Work-item/issue token in the title: {}.",
                title_forms
                    .iter()
                    .map(|(form, count)| format!("{} in `{count}`", form.label))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        });
        out.push(format!(
            "- Title length: median `{}` characters (p25 `{}`, p75 `{}`).",
            format_round(title_lengths.p50),
            format_round(title_lengths.p25),
            format_round(title_lengths.p75)
        ));
        out.push(String::new());
        out.push("Recent titles:".to_string());
        out.push(String::new());
        let mut recent: Vec<&Record> = primary.to_vec();
        recent.sort_by(|left, right| {
            merged_millis(right)
                .cmp(&merged_millis(left))
                .then(right.number.cmp(&left.number))
        });
        for record in recent.iter().take(5) {
            out.push(format!("- {}", inline_code(&record.title)));
        }
        out.push(String::new());

        let opener_counts = count_by(
            body_texts
                .iter()
                .map(|body| opener_of(body).kind)
                .collect::<Vec<_>>(),
        );
        let opener_example =
            opener_of(body_texts.first().map(String::as_str).unwrap_or("")).example;
        let mut heading_presence: BTreeMap<String, usize> = BTreeMap::new();
        for body in &body_texts {
            let mut keys: Vec<String> = headings_of(body)
                .iter()
                .map(|text| heading_key(text))
                .collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                *heading_presence.entry(key).or_default() += 1;
            }
        }
        let sequences = count_by(
            body_texts
                .iter()
                .map(|body| {
                    headings_of(body)
                        .iter()
                        .map(|text| heading_key(text))
                        .collect::<Vec<_>>()
                        .join(" → ")
                })
                .filter(|sequence| !sequence.is_empty())
                .collect::<Vec<_>>(),
        );

        out.push("## Body".to_string());
        out.push(String::new());
        out.push("### How descriptions open".to_string());
        out.push(String::new());
        let opener_rows: Vec<Vec<String>> = opener_counts
            .iter()
            .map(|(kind, count)| {
                vec![
                    kind.clone(),
                    count.to_string(),
                    percent(*count, body_texts.len()),
                ]
            })
            .collect();
        out.push(table(&["Opener", "Descriptions", "Share"], &opener_rows));
        out.push(String::new());
        if !opener_example.is_empty() {
            let example: String = opener_example.chars().take(200).collect();
            out.push(format!("Most recent opener: {}", inline_code(&example)));
            out.push(String::new());
        }
        out.push("### Headings".to_string());
        out.push(String::new());
        let mut heading_rows: Vec<(String, usize)> = heading_presence
            .iter()
            .map(|(key, count)| (key.clone(), *count))
            .collect();
        heading_rows.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
        let heading_table: Vec<Vec<String>> = heading_rows
            .iter()
            .take(12)
            .map(|(heading, count)| {
                vec![
                    format!("`{heading}`"),
                    count.to_string(),
                    percent(*count, body_texts.len()),
                ]
            })
            .collect();
        out.push(table(&["Heading", "Descriptions", "Share"], &heading_table));
        out.push(String::new());
        if heading_rows.len() > 12 {
            out.push(format!(
                "Plus `{}` headings used less often: {}.",
                heading_rows.len() - 12,
                heading_rows
                    .iter()
                    .skip(12)
                    .map(|(heading, _)| inline_code(heading))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            out.push(String::new());
        }
        if !sequences.is_empty() {
            out.push("Heading order:".to_string());
            out.push(String::new());
            let sequence_rows: Vec<Vec<String>> = sequences
                .iter()
                .take(6)
                .map(|(sequence, count)| vec![format!("`{sequence}`"), count.to_string()])
                .collect();
            out.push(table(&["Sequence", "Descriptions"], &sequence_rows));
            out.push(String::new());
        }

        let line_stats = distribution(
            &body_texts
                .iter()
                .map(|body| Some(body_lines(body).len() as f64))
                .collect::<Vec<_>>(),
        );
        let char_stats = distribution(
            &body_texts
                .iter()
                .map(|body| Some(trim_body(body).chars().count() as f64))
                .collect::<Vec<_>>(),
        );
        let bullet_counts: Vec<f64> = body_texts
            .iter()
            .map(|body| {
                body.split('\n')
                    .filter(|line| BULLET_LINE.is_match(line))
                    .count() as f64
            })
            .collect();
        let sentence_counts: Vec<f64> = body_texts
            .iter()
            .map(|body| sentence_stats(body).0 as f64)
            .collect();
        let mut sentence_sorted = sentence_counts.clone();
        sentence_sorted.sort_by(|left, right| left.partial_cmp(right).expect("finite counts"));
        let sentence_median = quantile(&sentence_sorted, 0.5);
        let word_counts: Vec<f64> = body_texts
            .iter()
            .map(|body| sentence_stats(body).1 as f64)
            .collect();
        let total_sentences: f64 = sentence_counts.iter().sum();
        let total_words: f64 = word_counts.iter().sum();
        let mut bullet_sorted = bullet_counts.clone();
        bullet_sorted.sort_by(|left, right| left.partial_cmp(right).expect("finite counts"));
        let bullet_median = quantile(&bullet_sorted, 0.5);

        out.push("## Length and density".to_string());
        out.push(String::new());
        out.push(table(
            &["Measure", "p25", "Median", "p75", "Max"],
            &[
                vec![
                    "Body lines".to_string(),
                    format_round(line_stats.p25),
                    format_round(line_stats.p50),
                    format_round(line_stats.p75),
                    format_round(line_stats.max),
                ],
                vec![
                    "Body characters".to_string(),
                    format_round(char_stats.p25),
                    format_round(char_stats.p50),
                    format_round(char_stats.p75),
                    format_round(char_stats.max),
                ],
            ],
        ));
        out.push(String::new());
        out.push(format!(
            "- Sentences per description: median `{}`; words per sentence: median `{}`.",
            format_round(sentence_median),
            if total_sentences == 0.0 {
                0
            } else {
                round_js(total_words / total_sentences)
            }
        ));
        out.push(format!(
            "- Bullet lines per description: median `{}`.",
            format_round(bullet_median)
        ));
        out.push(format!(
            "- Fenced code blocks: `{} of {}`; checklists: `{}`.",
            body_texts
                .iter()
                .filter(|body| body.contains("```"))
                .count(),
            body_texts.len(),
            body_texts
                .iter()
                .filter(|body| CHECKLIST_LINE.is_match(body))
                .count()
        ));
        out.push(format!(
            "- Empty descriptions: `{empty_bodies} of {n}`; template comments left in: `{}`.",
            body_texts
                .iter()
                .filter(|body| body.contains("<!--"))
                .count()
        ));
        out.push(format!(
            "- Non-ASCII characters: `{} of {}` descriptions.",
            body_texts.iter().filter(|body| !body.is_ascii()).count(),
            body_texts.len()
        ));
        out.push(String::new());
        let non_ascii_bodies = body_texts.iter().filter(|body| !body.is_ascii()).count();
        let scaffold_bodies = body_texts
            .iter()
            .filter(|body| body.contains("<!--"))
            .count();

        let mut link_forms: Vec<(&TrackerForm, usize)> = tracker_forms
            .iter()
            .map(|form| {
                (
                    form,
                    body_texts
                        .iter()
                        .filter(|body| form.pattern.is_match(body))
                        .count(),
                )
            })
            .filter(|(_, count)| *count > 0)
            .collect();
        link_forms.sort_by(|left, right| right.1.cmp(&left.1));
        let closing_count = body_texts
            .iter()
            .filter(|body| CLOSING_PATTERN.is_match(body))
            .count();
        let url_count = body_texts
            .iter()
            .filter(|body| URL_PATTERN.is_match(body))
            .count();
        let link_example = body_texts
            .iter()
            .flat_map(|body| non_empty_lines(body))
            .find(|line| TRACKER_LINE.is_match(line));

        out.push("## Work-item and issue links".to_string());
        out.push(String::new());
        let mut link_rows: Vec<Vec<String>> = link_forms
            .iter()
            .map(|(form, count)| {
                vec![
                    form.label.clone(),
                    count.to_string(),
                    percent(*count, body_texts.len()),
                ]
            })
            .collect();
        if closing_count > 0 {
            link_rows.push(vec![
                "`Closes`/`Fixes`/`Resolves`".to_string(),
                closing_count.to_string(),
                percent(closing_count, body_texts.len()),
            ]);
        }
        if url_count > 0 {
            link_rows.push(vec![
                "Full URL".to_string(),
                url_count.to_string(),
                percent(url_count, body_texts.len()),
            ]);
        }
        if link_rows.is_empty() {
            out.push("- No work-item, issue, closing keyword, or URL reference appears in the sample descriptions.".to_string());
            out.push(String::new());
        } else {
            out.push(table(&["Reference", "Descriptions", "Share"], &link_rows));
            out.push(String::new());
        }
        if let Some(example) = link_example {
            let example: String = example.chars().take(200).collect();
            out.push(format!("Link form used: {}", inline_code(&example)));
        }
        out.push(String::new());

        let branch_prefixes = count_by(
            primary
                .iter()
                .filter_map(|record| {
                    BRANCH_PREFIX
                        .captures(&record.head_ref)
                        .map(|captures| captures[1].to_string())
                })
                .collect::<Vec<_>>(),
        );
        let branch_work_items = primary
            .iter()
            .filter(|record| WORK_ITEM_PATTERN.is_match(&record.head_ref))
            .count();
        out.push("## Branch names".to_string());
        out.push(String::new());
        let branch_rows: Vec<Vec<String>> = branch_prefixes
            .iter()
            .map(|(prefix, count)| vec![format!("`{prefix}/`"), count.to_string()])
            .collect();
        out.push(table(&["Prefix", "Pull requests"], &branch_rows));
        out.push(String::new());
        out.push(format!(
            "- Work-item number in the branch name: `{branch_work_items} of {n}`."
        ));
        let mut branch_examples: Vec<&Record> = primary.to_vec();
        branch_examples.sort_by(|left, right| {
            merged_millis(right)
                .cmp(&merged_millis(left))
                .then(right.number.cmp(&left.number))
        });
        out.push(format!(
            "- Examples: {}",
            branch_examples
                .iter()
                .take(3)
                .map(|record| inline_code(&record.head_ref))
                .filter(|example| !example.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        out.push(String::new());

        let label_counts = count_by(
            primary
                .iter()
                .flat_map(|record| record.labels.clone())
                .collect::<Vec<_>>(),
        );
        out.push("## Labels and review".to_string());
        out.push(String::new());
        if label_counts.is_empty() {
            out.push("- The sample carries no labels.".to_string());
            out.push(String::new());
        } else {
            let label_rows: Vec<Vec<String>> = label_counts
                .iter()
                .take(10)
                .map(|(label, count)| vec![inline_code(label), count.to_string()])
                .collect();
            out.push(table(&["Label", "Pull requests"], &label_rows));
            out.push(String::new());
        }
        out.push(format!("- Drafts at merge time: `{drafts} of {n}`."));
        out.push(format!("- Base branch `main`: `{to_main} of {n}`."));
        out.push(String::new());

        if !line_counted.is_empty() {
            let median_lines = lines.p50.unwrap_or(0.0);
            let mut typical: Vec<&Record> = line_counted.clone();
            typical.sort_by(|left, right| {
                let left_distance = (lines_of(left) as f64 - median_lines).abs();
                let right_distance = (lines_of(right) as f64 - median_lines).abs();
                left_distance
                    .partial_cmp(&right_distance)
                    .expect("finite distances")
                    .then(merged_millis(right).cmp(&merged_millis(left)))
                    .then(right.number.cmp(&left.number))
            });
            typical.truncate(3);
            let mut largest: Vec<&Record> = line_counted.clone();
            largest.sort_by(|left, right| {
                lines_of(right)
                    .cmp(&lines_of(left))
                    .then(right.number.cmp(&left.number))
            });
            largest.truncate(3);
            let rows_for = |records: &[&Record]| -> Vec<Vec<String>> {
                records
                    .iter()
                    .map(|record| {
                        let mut values = vec![
                            pr_link(record),
                            record.title.clone(),
                            format_number(Some(lines_of(record) as f64), 0),
                            format_number(record.additions.map(|value| value as f64), 0),
                            format_number(record.deletions.map(|value| value as f64), 0),
                            format_number(record.changed_files.map(|value| value as f64), 0),
                        ];
                        if with_paths > 0 {
                            values.push(format_number(Some(areas_of(record) as f64), 0));
                            values.push(format_number(
                                Some(
                                    record
                                        .files
                                        .iter()
                                        .filter(|file| is_test_file(&file.path))
                                        .count() as f64,
                                ),
                                0,
                            ));
                        }
                        values.push(iso_date(record.merged_at.as_deref()));
                        values
                    })
                    .collect()
            };
            let headers: &[&str] = if with_paths > 0 {
                &[
                    "PR",
                    "Title",
                    "Lines",
                    "Added",
                    "Deleted",
                    "Files",
                    "Areas",
                    "Test files",
                    "Merged",
                ]
            } else {
                &[
                    "PR", "Title", "Lines", "Added", "Deleted", "Files", "Merged",
                ]
            };
            out.push("## Typical accepted pull requests".to_string());
            out.push(String::new());
            out.push(format!(
                "Three non-automation merges nearest the median size of {} changed lines.",
                format_number(Some(median_lines), 0)
            ));
            out.push(String::new());
            out.push(table(headers, &rows_for(&typical)));
            out.push(String::new());
            out.push("## Above-p90 pull requests".to_string());
            out.push(String::new());
            out.push("Three largest non-automation merges. These were accepted, but they are the tail a new change should normally split to avoid.".to_string());
            out.push(String::new());
            out.push(table(headers, &rows_for(&largest)));
            out.push(String::new());
        }

        let words = vocabulary(
            &primary
                .iter()
                .map(|record| (*record).clone())
                .collect::<Vec<_>>(),
        );
        out.push("## Voice".to_string());
        out.push(String::new());
        out.push(format!(
            "- Terse: median `{}` body lines and `{}` characters.",
            format_round(line_stats.p50),
            format_round(char_stats.p50)
        ));
        out.push(format!(
            "- ASCII-only text: `{} of {}` descriptions; the rest contain accented or non-ASCII characters.",
            body_texts.len() - non_ascii_bodies,
            body_texts.len()
        ));
        out.push(format!(
            "- Recurring body vocabulary: {}.",
            words
                .iter()
                .map(|(word, count)| format!("`{word}` {count}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        out.push(String::new());

        let exemplars = pick_exemplars(&primary, line_stats.p50.unwrap_or(0.0));
        out.push("## Exemplars".to_string());
        out.push(String::new());
        out.push("Quoted verbatim from merged pull requests. The first three are the most recent non-automation descriptions; the rest sit closest to the median length.".to_string());
        out.push(String::new());
        if exemplars.is_empty() {
            out.push("No non-automation description in the sample carries body text.".to_string());
            out.push(String::new());
        } else {
            out.push(render_exemplars(&exemplars));
            out.push(String::new());
        }

        out.push("## Target shape".to_string());
        out.push(String::new());
        let top_type = type_stats
            .iter()
            .find(|entry| entry.value != "unconventional")
            .map(|entry| entry.value.clone());
        if !line_counted.is_empty() {
            out.push(format!(
                "- Target the middle half: `{}-{}` changed lines across `{}-{}` files; the median is `{}` lines in `{}` files.",
                format_number(lines.p25, 0),
                format_number(lines.p75, 0),
                format_number(changed_files.p25, 0),
                format_number(changed_files.p75, 0),
                format_number(lines.p50, 0),
                format_number(changed_files.p50, 0)
            ));
            out.push(format!(
                "- Treat `{}` changed lines and `{}` files as the practical ceiling; a larger change needs a mechanical explanation (generated code, codemod, rename, release artifact) or a split.",
                format_number(lines.p90, 0),
                format_number(changed_files.p90, 0)
            ));
        }
        if with_paths > 0 {
            if let Some(area_p90) = areas.p90 {
                out.push(format!(
                    "- Keep the change within `{}` top-level areas unless the split would be artificial; `{multi_area} of {n}` merges cross three or more.",
                    format_number(Some(area_p90), 0)
                ));
            }
        }
        if let Some(top_type) = &top_type {
            let template = if scopes.is_empty() {
                "<type>: <summary>"
            } else {
                "<type>(<scope>): <summary>"
            };
            out.push(format!(
                "- Title as `{template}`; `{conventional} of {n}` titles use a Conventional Commit prefix, most often `{top_type}`."
            ));
        } else {
            out.push(format!(
                "- Mirror the title examples; only `{conventional} of {n}` titles use a Conventional Commit prefix."
            ));
        }
        if let Some((prefix, _)) = branch_prefixes.first() {
            out.push(format!(
                "- Name the branch `{prefix}/<work-item>-<slug>`; `{branch_work_items} of {n}` branches carry a work-item number."
            ));
        }
        if let Some((kind, count)) = opener_counts.first() {
            if kind == "work-item/issue link" {
                out.push(format!(
                    "- Open the body with the work-item or issue reference on its own line; `{count} of {}` descriptions do.",
                    body_texts.len()
                ));
            }
        }
        let description_heads = heading_presence.get("description").copied().unwrap_or(0);
        if description_heads > 0 {
            out.push(format!(
                "- Follow it with `## Description`; the heading appears in `{description_heads} of {}` descriptions.",
                body_texts.len()
            ));
        }
        let notes_heads = heading_presence
            .get("additional notes")
            .copied()
            .unwrap_or(0);
        if notes_heads > 0 {
            out.push(format!(
                "- Add `## Additional Notes` only for operational context; `{notes_heads} of {}` descriptions carry it.",
                body_texts.len()
            ));
        }
        out.push(format!(
            "- Keep the body near the median of `{}` lines and `{}` characters (p75 `{}`).",
            format_round(line_stats.p50),
            format_round(char_stats.p50),
            format_round(char_stats.p75)
        ));
        if let Some((form, count)) = link_forms.first() {
            out.push(format!(
                "- Reference the work item or issue as {}; `{count} of {}` descriptions do.",
                form.label,
                body_texts.len()
            ));
        }
        if closing_count > 0 {
            out.push(format!(
                "- Close an issue with `Closes #<number>` when one exists; `{closing_count} of {}` descriptions do.",
                body_texts.len()
            ));
        }
        if with_paths > 0 {
            out.push(format!(
                "- Add or update tests when behavior changes; `{with_tests} of {n}` merges change at least one test file."
            ));
        }
        out.push("- Read the exemplars before writing and match their sentence length and heading order.".to_string());
        out.push(String::new());

        out.push("## Do not imitate".to_string());
        out.push(String::new());
        if automation.is_empty() {
            out.push("- No automation pull requests were detected in the sample.".to_string());
        } else {
            out.push(format!(
                "- `{} of {}` sampled pull requests are generated by tooling ({}) and are excluded from every statistic.",
                automation.len(),
                sample.len(),
                families
                    .iter()
                    .map(|(family, count)| format!("{family} {count}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            out.push(
                "- Their titles and bodies follow tooling templates, not authorial style."
                    .to_string(),
            );
        }
        if empty_bodies > 0 {
            out.push(format!(
                "- `{empty_bodies}` descriptions are empty; do not use them as a model."
            ));
        }
        if scaffold_bodies > 0 {
            out.push(format!(
                "- `{scaffold_bodies}` descriptions still carry an unfilled template comment; delete it before opening the pull request."
            ));
        }
        out.push(String::new());
    } else {
        out.push("## Style".to_string());
        out.push(String::new());
        out.push("The sample contains no non-automation pull request, so no style or acceptance shape can be derived.".to_string());
        out.push(String::new());
    }

    out.push("## Provenance".to_string());
    out.push(String::new());
    out.push(format!(
        "- Sample size: `{}` (limit `{limit}`), on `{forge_name}` at `{host}`.",
        sample.len()
    ));
    out.push(format!("- Selection: {}.", source.selection));
    out.push(format!("- Forge access: {}.", source.auth_source));
    out.push("- Every forge request was a read; nothing was written to the forge.".to_string());
    out.push(String::new());
    RenderedProfile {
        description: profile_description(&project, degraded),
        body: format!("{}\n", out.join("\n")),
    }
}

fn write_output(path: &Path, content: &str) -> Result<bool> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| OUT_NAME.to_string());
    let temporary = path.with_file_name(format!("{file_name}.tmp-{}", std::process::id()));
    fs::write(&temporary, content).with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("renaming into {}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(number: i64, title: &str, body: &str) -> Record {
        Record {
            number,
            title: title.to_string(),
            body: body.to_string(),
            ..Record::default()
        }
    }

    fn path_target(name: &str) -> Target {
        Target {
            kind: TargetKind::Path,
            path: Some(PathBuf::from(name)),
            remote: None,
            forge: None,
            project: None,
        }
    }

    #[test]
    fn quantiles_interpolate_and_ignore_missing_values() {
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 4.0], 0.5), Some(2.5));
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 4.0], 0.25), Some(1.75));
        assert_eq!(quantile(&[], 0.5), None);
        let spread = distribution(&[Some(10.0), None, Some(20.0), Some(f64::NAN)]);
        assert_eq!(spread.count, 2);
        assert_eq!(spread.mean, Some(15.0));
        assert_eq!(spread.p50, Some(15.0));
        assert_eq!(spread.max, Some(20.0));
    }

    #[test]
    fn numbers_round_like_javascript_to_fixed() {
        assert_eq!(format_number(Some(2249.5), 1), "2,249.5");
        assert_eq!(format_number(Some(0.25), 1), "0.3");
        assert_eq!(format_number(Some(1.005), 2), "1");
        assert_eq!(format_number(Some(-1234.5), 0), "-1,235");
        assert_eq!(format_number(Some(1_000_000.0), 0), "1,000,000");
        assert_eq!(format_number(None, 0), "n/a");
        assert_eq!(round_js(2.5), 3);
        assert_eq!(round_js(-2.5), -2);
    }

    #[test]
    fn shares_render_as_javascript_renders_them() {
        assert_eq!(percent(1, 3), "33%");
        assert_eq!(percent(1, 9), "11%");
        assert_eq!(percent(1, 40), "2.5%");
        assert_eq!(percent(1, 1000), "0.1%");
        assert_eq!(percent(0, 0), "0%");
    }

    #[test]
    fn automation_families_separate_tooling_from_authoring() {
        let mut dependency = record(1, "chore(deps): bump x", "");
        dependency.head_ref = "dependabot/npm/axios".to_string();
        assert_eq!(automation_family(&dependency), Some("dependency"));

        let mut snyk = record(2, "chore(snyk): remediate dependencies", "");
        snyk.head_ref = "copilot/snyk-fix".to_string();
        assert_eq!(automation_family(&snyk), Some("security"));

        let mut bot = record(3, "feat: add thing", "");
        bot.author = "srv-automation".to_string();
        assert_eq!(automation_family(&bot), Some("bot"));

        let mut labelled = record(4, "feat: add thing", "");
        labelled.labels = vec!["autorelease".to_string()];
        assert_eq!(automation_family(&labelled), Some("release"));

        let mut author = record(5, "fix(snyk): keep the workflow working", "");
        author.head_ref = "feat/snyk-workflow".to_string();
        assert_eq!(automation_family(&author), None);
    }

    #[test]
    fn conventional_titles_parse_into_type_scope_and_breaking() {
        let parsed = title_info("feat(api)!: expose the endpoint");
        assert!(parsed.conventional);
        assert_eq!(parsed.kind.as_deref(), Some("feat"));
        assert_eq!(parsed.scope.as_deref(), Some("api"));
        assert!(parsed.breaking);
        let plain = title_info("Expose the endpoint");
        assert!(!plain.conventional);
        assert_eq!(plain.kind, None);
    }

    #[test]
    fn bodies_trim_leading_blank_lines_and_keep_interior_ones() {
        assert_eq!(trim_body("\n\nalpha\n\nbeta \n"), "alpha\n\nbeta");
        assert_eq!(trim_body("  alpha"), "  alpha");
        assert_eq!(body_lines("\n\nalpha\n\n"), vec!["alpha"]);
        assert!(body_lines("\n  \n").is_empty());
    }

    #[test]
    fn headings_skip_fences_and_indented_code() {
        let body = "## Description\n\ntext\n\n```\n## fenced\n```\n\n    ## indented\n\n### Additional Notes:  \n";
        assert_eq!(headings_of(body), vec!["Description", "Additional Notes"]);
        assert_eq!(heading_key("  Additional   Notes "), "additional notes");
    }

    #[test]
    fn openers_classify_the_first_description_line() {
        assert_eq!(opener_of("").kind, "empty");
        assert_eq!(opener_of("<!-- template -->").kind, "template comment");
        assert_eq!(opener_of("## What changed").kind, "heading: What changed");
        assert_eq!(
            opener_of("ABC#12 fixes the parser").kind,
            "work-item/issue link"
        );
        assert_eq!(
            opener_of("#12 fixes the parser").kind,
            "work-item/issue link"
        );
        assert_eq!(opener_of("Closes #12").kind, "prose");
        assert_eq!(
            opener_of("Problem: the cache never expires").kind,
            "problem statement"
        );
        assert_eq!(opener_of("The cache never expires.").kind, "prose");
    }

    #[test]
    fn tracker_forms_require_two_dash_prefixed_uses() {
        let mut first = record(1, "PROJ-77 and ABC#12", "");
        first.body = "PROJ-78 again, UTF-8 mentioned once".to_string();
        let records = vec![first, record(2, "ABC#13", "#9 was closed")];
        let forms = tracker_forms_of(&records);
        let labels: Vec<&str> = forms.iter().map(|form| form.label.as_str()).collect();
        assert!(labels.contains(&"`ABC#<number>`"));
        assert!(labels.contains(&"`PROJ-<number>`"));
        assert!(labels.contains(&"`#<number>`"));
        assert!(!labels.iter().any(|label| label.contains("UTF")));
    }

    #[test]
    fn sentence_and_vocabulary_counts_ignore_markup() {
        assert_eq!(sentence_stats("One. Two! Three?"), (3, 3));
        assert_eq!(
            sentence_stats("```\ncode block\n```\nRead `code` at https://example.com now."),
            (1, 3)
        );
        let words = vocabulary(&[record(1, "t", "## Heading\n\nThe cache is the cache.")]);
        assert_eq!(words, vec![("cache".to_string(), 2)]);
    }

    #[test]
    fn remotes_and_projects_split_by_forge() {
        let scp = parse_remote_url("git@github.com:owner/repo.git").expect("an scp remote");
        assert_eq!(scp.host, "github.com");
        assert_eq!(scp.segments, vec!["owner", "repo"]);
        assert_eq!(forge_from_host("git.example.com"), None);
        assert_eq!(forge_from_host("codeberg.org"), Some(Forge::Gitea));

        let url = parse_remote_url("https://gitlab.example.com/group/sub/repo.git")
            .expect("a URL remote");
        let project = project_of(Forge::Gitlab, &url).expect("a GitLab project");
        assert_eq!(project.project, "group/sub/repo");
        assert_eq!(project.repo, "repo");

        let local = parse_remote_url("http://localhost:3001/dsdenes/devboard")
            .expect("a local Gitea remote");
        assert_eq!(local.scheme, "http");
        assert_eq!(local.base(), "http://localhost:3001");
        assert_eq!(local.segments, vec!["dsdenes", "devboard"]);

        let azure = parse_remote_url("https://dev.azure.com/org/project/_git/repo")
            .expect("an Azure remote");
        let project = project_of(Forge::Azure, &azure).expect("an Azure project");
        assert_eq!(project.project, "org/project");
        assert_eq!(project.azure_org.as_deref(), Some("org"));
        assert_eq!(project.azure_project.as_deref(), Some("project"));
    }

    #[test]
    fn dates_render_as_iso_days() {
        assert_eq!(iso_date(Some("2026-11-18T19:15:23Z")), "2026-11-18");
        assert_eq!(iso_date(Some("2026-11-18T19:15:23+01:00")), "2026-11-18");
        assert_eq!(iso_date(Some("2026-11-18T00:30:00+01:00")), "2026-11-17");
        assert_eq!(iso_date(None), "n/a");
        assert_eq!(iso_date(Some("not a date")), "n/a");
    }

    #[test]
    fn a_degraded_sample_writes_a_profile_without_a_null() {
        let target = path_target("host");
        let mut automated = record(3, "chore(deps): bump x", "");
        automated.head_ref = "dependabot/npm/axios".to_string();
        let mut measured = record(1, "feat(api): add the widget", "");
        measured.additions = Some(120);
        measured.deletions = Some(30);
        measured.changed_files = Some(4);
        measured.base_ref = "main".to_string();
        let mut repair = record(2, "fix: repair the cache", "");
        repair.additions = Some(10);
        repair.deletions = Some(2);
        repair.changed_files = Some(2);
        repair.base_ref = "main".to_string();
        let sample = vec![measured, repair, automated];
        let source = Source {
            records: sample.clone(),
            source_kind: SourceKind::Git,
            auth_source: "git history".to_string(),
            selection: "`git log` (squash and merge commits)".to_string(),
            unavailable: Some("the forge was unreachable".to_string()),
        };
        let rendered = render(&target, 100, &sample, &source);
        assert!(rendered.starts_with("---\nname: pr-style-profile\n"));
        assert!(rendered.contains("Degraded pull request style profile for host"));
        assert!(rendered.contains("| Forge | `unknown` |"));
        assert!(rendered.contains("| Primary sample | 2 of 3 non-automation pull requests |"));
        assert!(rendered.contains("| Automation excluded | 1 (dependency 1) |"));
        assert!(rendered.contains("Generated by the `/discover-pr-style` command"));
        assert!(rendered.contains("Three non-automation merges"));
        assert!(!rendered.contains("null"));
    }
}
