//! The pull-request transport Flow Mode drives: the forge target, the trait
//! the controller calls, the production `gh`/`glab`/Gitea adapter with its
//! credential cache, and the recorded-corpus stub.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use serde_json::{json, Map, Value};

/// The bound on one forge command.
pub(crate) const COMMAND_TIMEOUT_MS: u64 = 60_000;

// ---------------------------------------------------------------------------
// Forge seam

/// One forge target, classified from the origin remote or configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgeTarget {
    pub forge: String,
    pub host: String,
    pub project: String,
    pub base_url: Option<String>,
    /// A GitHub origin where the implementation agent owns the stack: the
    /// server creates and pushes no pull request of its own.
    pub stacking: bool,
}

/// One PR/MR as the forge reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgePrState {
    pub number: u64,
    pub url: String,
    pub state: String,
    pub draft: bool,
    pub title: String,
    /// `mergeable`, `conflicting`, or `unknown`.
    pub mergeable: String,
    /// `passed`, `failed`, `pending`, `none`, or `unknown`.
    pub checks: String,
    pub failing_checks: Vec<String>,
    pub pending_checks: Vec<String>,
}

/// The aggregate check verdict of one pull request.
fn checks_verdict(failing: &[String], pending: &[String], total: usize) -> String {
    if !failing.is_empty() {
        "failed".to_string()
    } else if !pending.is_empty() {
        "pending".to_string()
    } else if total > 0 {
        "passed".to_string()
    } else {
        "none".to_string()
    }
}

/// One GitHub `statusCheckRollup` entry's bucket.
fn github_rollup_state(entry: &Value) -> &'static str {
    let status = entry
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_uppercase();
    if !status.is_empty() && status != "COMPLETED" {
        return "pending";
    }
    let conclusion = entry
        .get("conclusion")
        .and_then(Value::as_str)
        .or_else(|| entry.get("state").and_then(Value::as_str))
        .unwrap_or("")
        .to_ascii_uppercase();
    match conclusion.as_str() {
        "SUCCESS" | "NEUTRAL" | "SKIPPED" | "PASS" | "PASSED" => "passed",
        "FAILURE" | "FAILED" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED" | "ERROR"
        | "STARTUP_FAILURE" => "failed",
        "PENDING" | "QUEUED" | "IN_PROGRESS" | "WAITING" | "EXPECTED" => "pending",
        _ => "unknown",
    }
}

fn github_check_name(entry: &Value) -> String {
    entry
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| entry.get("context").and_then(Value::as_str))
        .unwrap_or("check")
        .to_string()
}

/// Reads one GitHub `gh pr view` document into the state Flow renders.
fn github_pr_state(value: &Value, fallback_number: u64) -> ForgePrState {
    let mergeable = match value.get("mergeable").and_then(Value::as_str) {
        Some("CONFLICTING") => "conflicting",
        Some("MERGEABLE") => "mergeable",
        _ => match value.get("mergeStateStatus").and_then(Value::as_str) {
            Some("DIRTY") => "conflicting",
            Some("CLEAN") | Some("HAS_HOOKS") | Some("UNSTABLE") => "mergeable",
            _ => "unknown",
        },
    };
    let mut failing = Vec::new();
    let mut pending = Vec::new();
    let mut total = 0usize;
    for entry in value
        .get("statusCheckRollup")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        total += 1;
        match github_rollup_state(&entry) {
            "failed" => failing.push(github_check_name(&entry)),
            "pending" => pending.push(github_check_name(&entry)),
            _ => {}
        }
    }
    let state = match value.get("state").and_then(Value::as_str) {
        Some("MERGED") => "merged",
        Some("CLOSED") => "closed",
        _ => "open",
    };
    ForgePrState {
        number: value
            .get("number")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_number),
        url: value
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        state: state.to_string(),
        draft: value.get("isDraft").and_then(Value::as_bool) == Some(true),
        title: value
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        mergeable: mergeable.to_string(),
        checks: checks_verdict(&failing, &pending, total),
        failing_checks: failing,
        pending_checks: pending,
    }
}

/// One create or update request.
#[derive(Clone, Debug)]
pub struct ForgePrInput {
    pub cwd: PathBuf,
    pub target: ForgeTarget,
    pub head: String,
    pub base: String,
    pub title: String,
    pub body: String,
}

/// One async result on a trait object.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The pull-request lifecycle Flow drives.
///
/// The host forge is injected: the recorded corpus uses the deterministic
/// stub, and a production adapter implements the same operations.
pub trait FlowForge: Send + Sync {
    fn create_draft(&self, input: ForgePrInput) -> BoxFuture<'_, Result<ForgePrState, String>>;
    fn update(&self, input: ForgePrInput, number: u64) -> BoxFuture<'_, Result<(), String>>;
    fn mark_ready<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<(), String>>;
    fn merge<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<(), String>>;
    fn view<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<ForgePrState, String>>;
    fn delete_remote_branch<'a>(
        &'a self,
        cwd: &'a Path,
        branch: &'a str,
    ) -> BoxFuture<'a, Result<(), String>>;
    /// The forge page of the CI run the forge reports for one commit, when it
    /// reports one. A commit with no run is a successful `None`, not an error.
    fn ci_run_url<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        sha: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, String>>;
}

/// How long one resolved credential is reused before it is resolved again.
const AUTH_CACHE_TTL_MS: i64 = 60_000;

/// The forge commands run with these fixed environment entries.
fn forge_git_env() -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("GIT_TERMINAL_PROMPT".to_string(), "0".to_string());
    env.insert("GIT_ASKPASS".to_string(), "true".to_string());
    env.insert("NO_COLOR".to_string(), "1".to_string());
    env.insert("GH_PROMPT_DISABLED".to_string(), "1".to_string());
    env.insert("GH_NO_UPDATE_NOTIFIER".to_string(), "1".to_string());
    env
}

/// A credential the forge rejected after the command ran.
fn auth_diagnostic_pattern() -> &'static regex::Regex {
    static PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)\b401\b|\b403\b|unauthori[sz]ed|forbidden|bad credentials|invalid (?:token|credentials)|authentication (?:failed|required)",
        )
        .expect("a literal diagnostic pattern")
    });
    &PATTERN
}

fn is_auth_diagnostic(result: &crate::forge::ExecResult) -> bool {
    if result.code == 0 {
        return false;
    }
    auth_diagnostic_pattern().is_match(&format!("{}\n{}", result.stderr, result.stdout))
}

/// `forgeFailure(operation, result)`: the forge's own words, or its exit code.
fn forge_failure(operation: &str, result: &crate::forge::ExecResult) -> String {
    let detail = if !result.stderr.trim().is_empty() {
        result.stderr.trim()
    } else if !result.stdout.trim().is_empty() {
        result.stdout.trim()
    } else {
        return format!("Could not {operation}: exit code {}", result.code);
    };
    format!("Could not {operation}: {detail}")
}

/// The first `http(s)` word in a forge's output.
fn first_url(text: &str) -> Option<String> {
    static PATTERN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"https?://\S+").expect("a literal URL pattern"));
    PATTERN.find(text).map(|found| found.as_str().to_string())
}

/// The request number a forge URL names.
fn number_from_url(url: &str) -> Option<u64> {
    static PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"/(?:pulls?|merge_requests)/(\d+)/?$").expect("a literal number pattern")
    });
    let trimmed = url.trim();
    let captures = PATTERN.captures(trimmed)?;
    captures.get(1)?.as_str().parse::<u64>().ok()
}

/// Normalizes one forge's state spelling to the three states the view knows.
fn normalized_forge_state(value: Option<&Value>) -> Option<&'static str> {
    match value?.as_str()?.trim().to_ascii_lowercase().as_str() {
        "open" | "opened" => Some("open"),
        "merged" => Some("merged"),
        "closed" => Some("closed"),
        _ => None,
    }
}

fn forge_kind(target: &ForgeTarget) -> Option<crate::forge::Forge> {
    match target.forge.as_str() {
        "github" => Some(crate::forge::Forge::GitHub),
        "gitlab" => Some(crate::forge::Forge::GitLab),
        "gitea" => Some(crate::forge::Forge::Gitea),
        _ => None,
    }
}

struct CachedAuth {
    auth: crate::forge::ResolvedAuth,
    /// Epoch milliseconds when the credential is resolved again.
    expires: i64,
}

/// The production adapter: the host's `gh`/`glab` CLI after resolving a
/// write-capable account for the exact repository, and the Gitea REST API.
/// Every credential stays in the child environment; no token is ever placed in
/// argv or in an error message.
pub struct CommandFlowForge {
    exec: crate::forge::Exec,
    /// Extra environment merged into credential resolution.
    env: HashMap<String, String>,
    timeout_ms: u64,
    transport: crate::forge::Transport,
    auth: Mutex<HashMap<String, CachedAuth>>,
}

impl CommandFlowForge {
    pub fn new() -> Self {
        Self {
            exec: crate::forge::default_exec(),
            env: HashMap::new(),
            timeout_ms: COMMAND_TIMEOUT_MS,
            transport: crate::forge::default_transport(COMMAND_TIMEOUT_MS),
            auth: Mutex::new(HashMap::new()),
        }
    }

    /// An adapter with a bounded command and an injected runner/transport.
    pub fn with_seams(
        exec: crate::forge::Exec,
        transport: crate::forge::Transport,
        env: HashMap<String, String>,
        timeout_ms: u64,
    ) -> Self {
        Self {
            exec,
            env,
            timeout_ms: timeout_ms.max(1),
            transport,
            auth: Mutex::new(HashMap::new()),
        }
    }

    fn cache(&self) -> MutexGuard<'_, HashMap<String, CachedAuth>> {
        self.auth.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn auth_key(target: &ForgeTarget) -> String {
        format!("{}:{}:{}", target.forge, target.host, target.project)
    }

    fn forget(&self, target: &ForgeTarget) {
        self.cache().remove(&Self::auth_key(target));
    }

    /// One resolution per credential key, reused until its TTL expires. The
    /// selection the resolution returns wins over every ambient token.
    async fn resolve(
        &self,
        target: &ForgeTarget,
        cwd: &Path,
    ) -> Result<crate::forge::ResolvedAuth, String> {
        let key = Self::auth_key(target);
        let now = crate::providers::now_millis();
        {
            let cache = self.cache();
            if let Some(entry) = cache.get(&key) {
                if entry.expires > now {
                    return Ok(entry.auth.clone());
                }
            }
        }
        let forge = forge_kind(target)
            .ok_or_else(|| "The origin remote does not name a supported repository.".to_string())?;
        let mut environment: HashMap<String, String> = std::env::vars().collect();
        environment.extend(self.env.clone());
        let options = crate::forge::ResolveOptions {
            forge,
            host: target.host.clone(),
            project: target.project.clone(),
            cwd: cwd.to_path_buf(),
            required: crate::forge::RequiredAccess::Write,
            env: environment,
            deadline_ms: Some(now + self.timeout_ms as i64),
            base_url: target.base_url.clone(),
            gitea_transport: Some(self.transport.clone()),
        };
        match crate::forge::resolve_forge_auth(&self.exec, &options).await {
            crate::forge::AuthOutcome::Resolved(auth) => {
                self.cache().insert(
                    key,
                    CachedAuth {
                        auth: auth.clone(),
                        expires: now + AUTH_CACHE_TTL_MS,
                    },
                );
                Ok(auth)
            }
            crate::forge::AuthOutcome::Failure(failure) => Err(failure.error),
        }
    }

    /// Runs one forge CLI command with the resolved credential.
    async fn run(
        &self,
        cwd: &Path,
        target: &ForgeTarget,
        command: &str,
        args: Vec<String>,
    ) -> Result<crate::forge::ExecResult, String> {
        let auth = self.resolve(target, cwd).await?;
        let mut environment =
            crate::forge::auth_environment(&auth, &crate::forge::process_environment())
                .map_err(|error| error.message)?;
        environment.extend(forge_git_env());
        let result = (self.exec)(
            command.to_string(),
            args,
            crate::forge::ExecOptions {
                cwd: Some(cwd.to_path_buf()),
                env: environment,
                timeout_ms: Some(self.timeout_ms),
                stdin: None,
            },
        )
        .await;
        if is_auth_diagnostic(&result) {
            self.forget(target);
        }
        Ok(result)
    }

    /// The Gitea HTTP target one resolved credential names.
    async fn gitea(
        &self,
        target: &ForgeTarget,
        cwd: &Path,
    ) -> Result<crate::forge::GiteaTarget, String> {
        let auth = self.resolve(target, cwd).await?;
        let base_url = auth
            .base_url
            .clone()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "Creating a Gitea pull request needs DEVBOARD_GITEA_URL.".to_string())?;
        Ok(crate::forge::GiteaTarget {
            base_url,
            project: target.project.clone(),
            token: auth.token.clone(),
        })
    }

    fn call_options(&self) -> crate::forge::GiteaCallOptions {
        crate::forge::GiteaCallOptions {
            flow_id: None,
            timeout_ms: Some(self.timeout_ms),
        }
    }

    /// The current title of one GitLab merge request.
    ///
    /// GitLab records draft state in the title, so a checkpoint reads it before
    /// it edits the title, exactly as the Gitea branch reads the pull request.
    async fn gitlab_title(
        &self,
        cwd: &Path,
        target: &ForgeTarget,
        number: u64,
    ) -> Result<String, String> {
        let result = self
            .run(
                cwd,
                target,
                "glab",
                vec![
                    "mr".to_string(),
                    "view".to_string(),
                    number.to_string(),
                    "--output".to_string(),
                    "json".to_string(),
                ],
            )
            .await?;
        if result.code != 0 {
            return Err(forge_failure("read the pull request", &result));
        }
        serde_json::from_str::<Value>(&result.stdout)
            .ok()
            .and_then(|document| {
                document
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .ok_or_else(|| "Could not read the pull request: unexpected forge output.".to_string())
    }
}

impl Default for CommandFlowForge {
    fn default() -> Self {
        Self::new()
    }
}

impl FlowForge for CommandFlowForge {
    fn create_draft(&self, input: ForgePrInput) -> BoxFuture<'_, Result<ForgePrState, String>> {
        Box::pin(async move {
            if input.target.forge == "gitea" {
                let target = self.gitea(&input.target, &input.cwd).await?;
                let pull = crate::forge::gitea_create_pull(
                    &target,
                    &crate::forge::CreatePullInput {
                        head: input.head,
                        base: input.base,
                        title: input.title,
                        body: input.body,
                    },
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                return Ok(ForgePrState {
                    number: pull.number.max(0) as u64,
                    url: pull.url,
                    state: "open".to_string(),
                    draft: true,
                    title: pull.title.clone(),
                    ..Default::default()
                });
            }
            let (command, args) = if input.target.forge == "github" {
                (
                    "gh",
                    vec![
                        "pr".to_string(),
                        "create".to_string(),
                        "--draft".to_string(),
                        "--base".to_string(),
                        input.base.clone(),
                        "--head".to_string(),
                        input.head.clone(),
                        "--title".to_string(),
                        input.title.clone(),
                        "--body".to_string(),
                        input.body.clone(),
                    ],
                )
            } else {
                (
                    "glab",
                    vec![
                        "mr".to_string(),
                        "create".to_string(),
                        "--draft".to_string(),
                        "--source-branch".to_string(),
                        input.head.clone(),
                        "--target-branch".to_string(),
                        input.base.clone(),
                        "--title".to_string(),
                        input.title.clone(),
                        "--description".to_string(),
                        input.body.clone(),
                        "--yes".to_string(),
                    ],
                )
            };
            let result = self.run(&input.cwd, &input.target, command, args).await?;
            if result.code != 0 {
                return Err(forge_failure("create the draft pull request", &result));
            }
            let url = first_url(&result.stdout).or_else(|| first_url(&result.stderr));
            let number = url.as_deref().and_then(number_from_url);
            let Some((url, number)) = url.zip(number) else {
                return Err(
                    "Could not create the draft pull request: the forge returned no URL."
                        .to_string(),
                );
            };
            Ok(ForgePrState {
                number,
                url,
                state: "open".to_string(),
                draft: true,
                ..Default::default()
            })
        })
    }

    fn update(&self, input: ForgePrInput, number: u64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if input.target.forge == "gitea" {
                let target = self.gitea(&input.target, &input.cwd).await?;
                // Gitea records draft state in the title. A checkpoint after
                // Ready must not send the WIP: prefix back and silently turn
                // the request into a draft again, so the current state decides
                // the title.
                let current = crate::forge::gitea_pull(
                    &target,
                    number as i64,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                let title = if current.draft {
                    crate::forge::draft_title(&input.title)
                } else {
                    crate::forge::ready_title(&input.title)
                };
                crate::forge::gitea_edit_pull(
                    &target,
                    number as i64,
                    Some(&title),
                    Some(&input.body),
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                return Ok(());
            }
            let (command, args) = if input.target.forge == "github" {
                (
                    "gh",
                    vec![
                        "pr".to_string(),
                        "edit".to_string(),
                        number.to_string(),
                        "--title".to_string(),
                        input.title.clone(),
                        "--body".to_string(),
                        input.body.clone(),
                    ],
                )
            } else {
                // GitLab records draft state in the title too. A checkpoint
                // after Ready must not send the Draft: prefix back, and a
                // checkpoint before it must not drop the prefix the request
                // was created with, so the forge's current title decides.
                let current = self.gitlab_title(&input.cwd, &input.target, number).await?;
                let title = if crate::forge::is_gitlab_draft_title(&current) {
                    crate::forge::gitlab_draft_title(&input.title)
                } else {
                    crate::forge::gitlab_ready_title(&input.title)
                };
                (
                    "glab",
                    vec![
                        "mr".to_string(),
                        "update".to_string(),
                        number.to_string(),
                        "--title".to_string(),
                        title,
                        "--description".to_string(),
                        input.body.clone(),
                    ],
                )
            };
            let result = self.run(&input.cwd, &input.target, command, args).await?;
            if result.code != 0 {
                return Err(forge_failure("update the pull request", &result));
            }
            Ok(())
        })
    }

    fn mark_ready<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if target.forge == "gitea" {
                let gitea = self.gitea(target, cwd).await?;
                let current = crate::forge::gitea_pull(
                    &gitea,
                    number as i64,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                let title = if crate::forge::is_draft_title(&current.title) {
                    crate::forge::ready_title(&current.title)
                } else {
                    current.title.clone()
                };
                crate::forge::gitea_edit_pull(
                    &gitea,
                    number as i64,
                    Some(&title),
                    None,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                return Ok(());
            }
            let (command, args) = if target.forge == "github" {
                (
                    "gh",
                    vec!["pr".to_string(), "ready".to_string(), number.to_string()],
                )
            } else {
                (
                    "glab",
                    vec![
                        "mr".to_string(),
                        "update".to_string(),
                        number.to_string(),
                        "--ready".to_string(),
                    ],
                )
            };
            let result = self.run(cwd, target, command, args).await?;
            if result.code != 0 {
                return Err(forge_failure("mark the pull request ready", &result));
            }
            Ok(())
        })
    }

    fn merge<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if target.forge == "gitea" {
                let gitea = self.gitea(target, cwd).await?;
                crate::forge::gitea_merge_pull(
                    &gitea,
                    number as i64,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                return Ok(());
            }
            // A merge commit is the only accepted method: never squash, never
            // rebase. glab has no flag that forces a merge commit; it is the
            // default when neither --squash nor --rebase is passed.
            let (command, args) = if target.forge == "github" {
                (
                    "gh",
                    vec![
                        "pr".to_string(),
                        "merge".to_string(),
                        number.to_string(),
                        "--merge".to_string(),
                    ],
                )
            } else {
                (
                    "glab",
                    vec![
                        "mr".to_string(),
                        "merge".to_string(),
                        number.to_string(),
                        "--yes".to_string(),
                    ],
                )
            };
            let result = self.run(cwd, target, command, args).await?;
            if result.code != 0 {
                return Err(forge_failure("merge the pull request", &result));
            }
            Ok(())
        })
    }

    fn view<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<ForgePrState, String>> {
        Box::pin(async move {
            if target.forge == "gitea" {
                let gitea = self.gitea(target, cwd).await?;
                let pull = crate::forge::gitea_pull(
                    &gitea,
                    number as i64,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                let document = crate::forge::gitea_json(
                    &gitea,
                    &format!("{}/pulls/{number}", crate::forge::repo_path(&gitea)),
                    None,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                let mergeable = if document.get("mergeable").and_then(Value::as_bool) == Some(false)
                {
                    "conflicting"
                } else if document.get("mergeable").and_then(Value::as_bool) == Some(true) {
                    "mergeable"
                } else {
                    "unknown"
                };
                let head = document
                    .pointer("/head/sha")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let mut failing = Vec::new();
                let mut pending = Vec::new();
                let mut total = 0usize;
                if !head.is_empty() {
                    if let Ok(statuses) = crate::forge::gitea_json(
                        &gitea,
                        &format!(
                            "{}/commits/{head}/statuses",
                            crate::forge::repo_path(&gitea)
                        ),
                        None,
                        &self.transport,
                        &self.call_options(),
                    )
                    .await
                    {
                        for row in statuses.as_array().cloned().unwrap_or_default() {
                            total += 1;
                            let name = row
                                .get("context")
                                .and_then(Value::as_str)
                                .or_else(|| row.get("description").and_then(Value::as_str))
                                .unwrap_or("status")
                                .to_string();
                            match github_rollup_state(&row) {
                                "failed" => failing.push(name),
                                "pending" => pending.push(name),
                                _ => {}
                            }
                        }
                    }
                }
                return Ok(ForgePrState {
                    number: pull.number.max(0) as u64,
                    url: pull.url,
                    state: pull.state.as_str().to_string(),
                    draft: pull.draft,
                    title: pull.title,
                    mergeable: mergeable.to_string(),
                    checks: checks_verdict(&failing, &pending, total),
                    failing_checks: failing,
                    pending_checks: pending,
                });
            }
            let (command, args) = if target.forge == "github" {
                (
                    "gh",
                    vec![
                        "pr".to_string(),
                        "view".to_string(),
                        number.to_string(),
                        "--json".to_string(),
                        "number,url,state,isDraft,title,mergeable,mergeStateStatus,statusCheckRollup"
                            .to_string(),
                    ],
                )
            } else {
                (
                    "glab",
                    vec![
                        "mr".to_string(),
                        "view".to_string(),
                        number.to_string(),
                        "--output".to_string(),
                        "json".to_string(),
                    ],
                )
            };
            let result = self.run(cwd, target, command, args).await?;
            if result.code != 0 {
                return Err(forge_failure("read the pull request", &result));
            }
            let parsed = serde_json::from_str::<Value>(&result.stdout)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| {
                    "Could not read the pull request: unexpected forge output.".to_string()
                })?;
            if target.forge == "github" {
                let state = github_pr_state(&parsed, number);
                if state.url.is_empty() {
                    return Err(
                        "Could not read the pull request: unexpected forge output.".to_string()
                    );
                }
                return Ok(state);
            }
            let state = normalized_forge_state(parsed.get("state"));
            let url = parsed
                .get("url")
                .and_then(Value::as_str)
                .or_else(|| parsed.get("web_url").and_then(Value::as_str));
            let (Some(state), Some(url)) = (state, url) else {
                return Err("Could not read the pull request: unexpected forge output.".to_string());
            };
            let draft = parsed.get("isDraft").and_then(Value::as_bool) == Some(true)
                || parsed.get("draft").and_then(Value::as_bool) == Some(true);
            let mergeable = match parsed
                .get("detailed_merge_status")
                .and_then(Value::as_str)
                .or_else(|| parsed.get("merge_status").and_then(Value::as_str))
            {
                Some("mergeable") | Some("can_be_merged") => "mergeable",
                Some("conflict") | Some("cannot_be_merged") => "conflicting",
                _ => "unknown",
            };
            let pipeline = parsed
                .get("head_pipeline")
                .and_then(|pipeline| pipeline.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let checks = match pipeline {
                "success" => "passed",
                "failed" | "canceled" => "failed",
                "running" | "pending" | "created" | "waiting_for_resource" | "preparing" => {
                    "pending"
                }
                "" | "skipped" => "none",
                _ => "unknown",
            };
            let failing = if checks == "failed" {
                vec!["pipeline".to_string()]
            } else {
                Vec::new()
            };
            let pending = if checks == "pending" {
                vec!["pipeline".to_string()]
            } else {
                Vec::new()
            };
            Ok(ForgePrState {
                number,
                url: url.to_string(),
                state: state.to_string(),
                draft,
                title: parsed
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                mergeable: mergeable.to_string(),
                checks: checks.to_string(),
                failing_checks: failing,
                pending_checks: pending,
            })
        })
    }

    fn delete_remote_branch<'a>(
        &'a self,
        cwd: &'a Path,
        branch: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let mut environment: HashMap<String, String> = std::env::vars().collect();
            environment.extend(forge_git_env());
            let result = (self.exec)(
                "git".to_string(),
                vec![
                    "push".to_string(),
                    "origin".to_string(),
                    "--delete".to_string(),
                    branch.to_string(),
                ],
                crate::forge::ExecOptions {
                    cwd: Some(cwd.to_path_buf()),
                    env: environment,
                    timeout_ms: Some(self.timeout_ms),
                    stdin: None,
                },
            )
            .await;
            if result.code != 0 {
                return Err(forge_failure(
                    &format!("delete the remote branch {branch}"),
                    &result,
                ));
            }
            Ok(())
        })
    }

    fn ci_run_url<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        sha: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            if target.forge == "gitea" {
                let gitea = self.gitea(target, cwd).await?;
                let document = crate::forge::gitea_json(
                    &gitea,
                    &format!("/repos/{}/commits/{sha}/statuses", target.project),
                    None,
                    &self.transport,
                    &self.call_options(),
                )
                .await
                .map_err(|error| error.message)?;
                return Ok(gitea_status_url(&document));
            }
            if target.forge == "github" {
                let project = &target.project;
                for (path, filter) in [
                    (
                        format!("repos/{project}/commits/{sha}/check-runs"),
                        ".check_runs[] | .html_url // empty",
                    ),
                    (
                        format!("repos/{project}/commits/{sha}/status"),
                        ".statuses[] | .target_url // empty",
                    ),
                ] {
                    let result = self
                        .run(
                            cwd,
                            target,
                            "gh",
                            vec![
                                "api".to_string(),
                                path,
                                "--jq".to_string(),
                                filter.to_string(),
                            ],
                        )
                        .await?;
                    if result.code == 0 {
                        if let Some(url) = first_ci_url(&result.stdout) {
                            return Ok(Some(url));
                        }
                    }
                }
                return Ok(None);
            }
            if target.forge == "gitlab" {
                // A project path is a nested group path; the API wants it as
                // one encoded path segment.
                let project: String =
                    url::form_urlencoded::byte_serialize(target.project.as_bytes()).collect();
                for (path, filter) in [
                    (
                        format!("projects/{project}/repository/commits/{sha}/pipelines"),
                        ".[] | .web_url // empty",
                    ),
                    (
                        format!("projects/{project}/repository/commits/{sha}/statuses"),
                        ".[] | .target_url // empty",
                    ),
                ] {
                    let result = self
                        .run(
                            cwd,
                            target,
                            "glab",
                            vec![
                                "api".to_string(),
                                path,
                                "--jq".to_string(),
                                filter.to_string(),
                            ],
                        )
                        .await?;
                    if result.code == 0 {
                        if let Some(url) = first_ci_url(&result.stdout) {
                            return Ok(Some(url));
                        }
                    }
                }
                return Ok(None);
            }
            Ok(None)
        })
    }
}

/// A deterministic forge for Flow Mode's tests and browser verification.
///
/// It records every operation as one JSON line and answers as a forge would,
/// so a test proves the draft to live to merged transitions without a network.
pub struct StubForge {
    log_path: Option<PathBuf>,
    number: u64,
    base_url: String,
    inner: Mutex<StubForgeState>,
}

#[derive(Default)]
struct StubForgeState {
    pr: Option<ForgePrState>,
}

impl StubForge {
    pub fn new(log_path: Option<PathBuf>) -> Self {
        Self {
            log_path,
            number: 7,
            base_url: "https://forge.test/acme/fixture".to_string(),
            inner: Mutex::new(StubForgeState::default()),
        }
    }

    fn record(&self, value: Value) {
        let Some(path) = &self.log_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{}", crate::jsjson::stringify(&value));
        }
    }

    fn lock(&self) -> MutexGuard<'_, StubForgeState> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// The readiness a recorded corpus PR reports for its number: odd numbers
    /// carry one failing check, even numbers pass, and no read is green when
    /// the state itself is unknown.
    fn readiness(mut state: ForgePrState) -> ForgePrState {
        if state.title.is_empty() {
            state.title = format!("Pull request #{}", state.number);
        }
        state.mergeable = "mergeable".to_string();
        if state.number % 2 == 1 {
            state.checks = "failed".to_string();
            state.failing_checks = vec!["unit tests".to_string()];
            state.pending_checks = Vec::new();
        } else {
            state.checks = "passed".to_string();
            state.failing_checks = Vec::new();
            state.pending_checks = Vec::new();
        }
        state
    }

    fn target_json(target: &ForgeTarget) -> Value {
        let mut object = Map::new();
        object.insert("forge".into(), Value::String(target.forge.clone()));
        object.insert("host".into(), Value::String(target.host.clone()));
        object.insert("project".into(), Value::String(target.project.clone()));
        if let Some(base_url) = &target.base_url {
            object.insert("baseUrl".into(), Value::String(base_url.clone()));
        }
        Value::Object(object)
    }
}

impl FlowForge for StubForge {
    fn create_draft(&self, input: ForgePrInput) -> BoxFuture<'_, Result<ForgePrState, String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "createDraft",
                "input": {
                    "head": input.head,
                    "base": input.base,
                    "title": input.title,
                    "body": input.body,
                },
            }));
            let url = if input.target.forge == "github" {
                format!("{}/pull/{}", self.base_url, self.number)
            } else {
                format!("{}/-/merge_requests/{}", self.base_url, self.number)
            };
            let state = ForgePrState {
                number: self.number,
                url,
                state: "open".to_string(),
                draft: true,
                title: input.title.clone(),
                ..Default::default()
            };
            self.lock().pr = Some(state.clone());
            Ok(Self::readiness(state))
        })
    }

    fn update(&self, input: ForgePrInput, number: u64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "update",
                "number": number,
                "input": { "title": input.title, "body": input.body },
            }));
            Ok(())
        })
    }

    fn mark_ready<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "markReady",
                "number": number,
                "input": { "cwd": cwd.to_string_lossy(), "target": Self::target_json(target) },
            }));
            let mut inner = self.lock();
            match inner.pr.as_mut() {
                Some(pr) if pr.number == number => pr.draft = false,
                _ => {
                    inner.pr = Some(ForgePrState {
                        number,
                        state: "open".to_string(),
                        draft: false,
                        ..Default::default()
                    })
                }
            }
            Ok(())
        })
    }

    fn merge<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "merge",
                "number": number,
                "input": {
                    "cwd": cwd.to_string_lossy(),
                    "target": Self::target_json(target),
                    "method": "merge",
                },
            }));
            let mut inner = self.lock();
            match inner.pr.as_mut() {
                Some(pr) if pr.number == number => {
                    pr.state = "merged".to_string();
                    pr.draft = false;
                }
                _ => {
                    inner.pr = Some(ForgePrState {
                        number,
                        state: "merged".to_string(),
                        draft: false,
                        ..Default::default()
                    })
                }
            }
            Ok(())
        })
    }

    fn view<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        number: u64,
    ) -> BoxFuture<'a, Result<ForgePrState, String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "view",
                "number": number,
                "input": { "cwd": cwd.to_string_lossy(), "target": Self::target_json(target) },
            }));
            let known = self.lock().pr.clone().filter(|pr| pr.number == number);
            let state = known.unwrap_or_else(|| ForgePrState {
                number,
                state: "open".to_string(),
                draft: true,
                ..Default::default()
            });
            Ok(Self::readiness(state))
        })
    }

    fn delete_remote_branch<'a>(
        &'a self,
        cwd: &'a Path,
        branch: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "deleteRemoteBranch",
                "branch": branch,
                "input": { "cwd": cwd.to_string_lossy() },
            }));
            Ok(())
        })
    }

    fn ci_run_url<'a>(
        &'a self,
        cwd: &'a Path,
        target: &'a ForgeTarget,
        sha: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            self.record(json!({
                "op": "ciRunUrl",
                "sha": sha,
                "input": { "cwd": cwd.to_string_lossy(), "target": Self::target_json(target) },
            }));
            let base = format!("https://{}/{}", target.host, target.project);
            Ok(Some(if target.forge == "gitlab" {
                format!("{base}/-/pipelines/{sha}")
            } else {
                format!("{base}/actions/runs/{sha}")
            }))
        })
    }
}

/// The target the recorded corpus injects with `DEVBOARD_FLOW_FORGE=stub`.
pub(crate) fn stub_flow_target() -> Option<ForgeTarget> {
    if std::env::var("DEVBOARD_FLOW_FORGE").ok().as_deref() != Some("stub") {
        return None;
    }
    let forge = if std::env::var("DEVBOARD_FLOW_FORGE_KIND").ok().as_deref() == Some("gitlab") {
        "gitlab"
    } else {
        "github"
    };
    Some(ForgeTarget {
        forge: forge.to_string(),
        host: "forge.test".to_string(),
        project: "acme/fixture".to_string(),
        base_url: None,
        stacking: std::env::var("DEVBOARD_FLOW_FORGE_STACK").ok().as_deref() == Some("1"),
    })
}

pub(crate) fn stub_flow_forge() -> Option<Arc<dyn FlowForge>> {
    if std::env::var("DEVBOARD_FLOW_FORGE").ok().as_deref() != Some("stub") {
        return None;
    }
    let log_path = std::env::var("DEVBOARD_FLOW_FORGE_LOG")
        .ok()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    Some(Arc::new(StubForge::new(log_path)))
}

// ---------------------------------------------------------------------------
// Forge remote classification

/// The forge named by an origin URL, reusing the tracker's classification.
pub fn classify_origin(remote: &str, environment: &HashMap<String, String>) -> Option<ForgeTarget> {
    let parsed = crate::forge::parse_forge_remote(remote, environment)?;
    let base_url = if parsed.forge == crate::forge::Forge::Gitea {
        crate::forge::gitea_base_url(Some(&parsed), environment)
    } else {
        None
    };
    Some(ForgeTarget {
        stacking: parsed.forge == crate::forge::Forge::GitHub,
        forge: parsed.forge.as_str().to_string(),
        host: parsed.host,
        project: parsed.project,
        base_url,
    })
}

/// The web page of one commit on the forge.
pub fn commit_web_url(target: &ForgeTarget, sha: &str) -> Option<String> {
    let sha = sha.trim();
    if sha.is_empty() {
        return None;
    }
    let base = match target.forge.as_str() {
        "github" | "gitlab" => format!("https://{}", target.host),
        "gitea" => target
            .base_url
            .clone()
            .unwrap_or_else(|| format!("https://{}", target.host)),
        _ => return None,
    };
    let base = base.trim_end_matches('/');
    if base.is_empty() || target.project.is_empty() {
        return None;
    }
    Some(match target.forge.as_str() {
        "gitlab" => format!("{base}/{}/-/commit/{sha}", target.project),
        _ => format!("{base}/{}/commit/{sha}", target.project),
    })
}

/// The commit's checks or pipelines page: the link every pushed commit has,
/// whether or not the forge reports a run for it yet.
pub fn checks_web_url(target: &ForgeTarget, sha: &str) -> Option<String> {
    let commit = commit_web_url(target, sha)?;
    Some(match target.forge.as_str() {
        "github" => format!("{commit}/checks"),
        "gitlab" => format!("{commit}/pipelines"),
        "gitea" => commit,
        _ => return None,
    })
}

/// The first page a forge's status API reported. `gh` and `glab` print one URL
/// per line through `--jq`; Gitea answers a JSON status array.
fn first_ci_url(text: &str) -> Option<String> {
    text.lines()
        .filter_map(first_url)
        .find(|url| url.starts_with("http://") || url.starts_with("https://"))
}

fn gitea_status_url(document: &Value) -> Option<String> {
    document
        .as_array()?
        .iter()
        .filter_map(|row| row.get("target_url").and_then(Value::as_str))
        .find(|url| url.starts_with("http://") || url.starts_with("https://"))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_remote_classifies() {
        let environment = HashMap::new();
        let github =
            classify_origin("git@github.com:acme/fixture.git", &environment).expect("github");
        assert_eq!(github.forge, "github");
        assert_eq!(github.project, "acme/fixture");
        let gitlab =
            classify_origin("https://gitlab.com/group/sub/repo.git", &environment).expect("gitlab");
        assert_eq!(gitlab.forge, "gitlab");
        assert_eq!(gitlab.project, "group/sub/repo");
        // This checkout's Gitea origin is a Gitea target, never a GitHub one.
        let gitea = classify_origin("ssh://git@localhost:2223/owner/name.git", &environment)
            .expect("gitea");
        assert_eq!(gitea.forge, "gitea");
        assert_eq!(gitea.host, "localhost");
        assert_eq!(gitea.project, "owner/name");
        assert!(classify_origin("/home/me/repo", &environment).is_none());
    }

    #[test]
    fn commit_and_checks_pages_follow_each_forge() {
        let github = ForgeTarget {
            forge: "github".to_string(),
            host: "github.com".to_string(),
            project: "acme/fixture".to_string(),
            base_url: None,
            stacking: false,
        };
        assert_eq!(
            commit_web_url(&github, "abc123").as_deref(),
            Some("https://github.com/acme/fixture/commit/abc123")
        );
        assert_eq!(
            checks_web_url(&github, "abc123").as_deref(),
            Some("https://github.com/acme/fixture/commit/abc123/checks")
        );

        let gitlab = ForgeTarget {
            forge: "gitlab".to_string(),
            host: "gitlab.example".to_string(),
            project: "group/sub/repo".to_string(),
            base_url: None,
            stacking: false,
        };
        assert_eq!(
            commit_web_url(&gitlab, "abc123").as_deref(),
            Some("https://gitlab.example/group/sub/repo/-/commit/abc123")
        );
        assert_eq!(
            checks_web_url(&gitlab, "abc123").as_deref(),
            Some("https://gitlab.example/group/sub/repo/-/commit/abc123/pipelines")
        );

        let gitea = ForgeTarget {
            forge: "gitea".to_string(),
            host: "gitea.example".to_string(),
            project: "owner/name".to_string(),
            base_url: Some("http://gitea.example:3000/prefix/".to_string()),
            stacking: false,
        };
        assert_eq!(
            commit_web_url(&gitea, "abc123").as_deref(),
            Some("http://gitea.example:3000/prefix/owner/name/commit/abc123")
        );
        assert_eq!(
            checks_web_url(&gitea, "abc123").as_deref(),
            Some("http://gitea.example:3000/prefix/owner/name/commit/abc123")
        );
        assert!(commit_web_url(&gitea, "  ").is_none());
    }

    #[test]
    fn a_ci_run_is_read_from_the_forge_output() {
        assert_eq!(
            first_ci_url("https://github.com/acme/fixture/actions/runs/42\n").as_deref(),
            Some("https://github.com/acme/fixture/actions/runs/42")
        );
        assert!(first_ci_url("\n").is_none());

        let statuses = json!([
            {"target_url": ""},
            {"target_url": "https://gitea.example/owner/name/actions/runs/7"},
        ]);
        assert_eq!(
            gitea_status_url(&statuses).as_deref(),
            Some("https://gitea.example/owner/name/actions/runs/7")
        );
        assert!(gitea_status_url(&json!([])).is_none());
    }
}
