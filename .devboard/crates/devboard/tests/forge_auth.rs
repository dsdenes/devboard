//! The `forge-auth` command: target inference, credential selection, scope
//! refusal, JSON and human reports, and the `exec` child contract.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use devboard::forge::{self, Environment, Exec, ExecOptions, ExecResult};
use devboard::forge_auth::{self, Action, Context, Parsed, RunOutcome, Start};
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// Fixtures

#[derive(Clone, Debug)]
struct RecordedRequest {
    path: String,
    headers: HashMap<String, String>,
}

#[derive(Clone, Debug)]
struct StubResponse {
    status: u16,
    body: String,
}

type StubHandler = Arc<dyn Fn(&RecordedRequest) -> StubResponse + Send + Sync>;

#[derive(Clone)]
struct StubState {
    handler: StubHandler,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

async fn stub_entry(
    State(state): State<StubState>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let path = request.uri().path().to_string();
    let headers = request
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_ascii_lowercase(),
                value.to_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    let record = RecordedRequest { path, headers };
    state
        .requests
        .lock()
        .expect("requests")
        .push(record.clone());
    let answer = (state.handler)(&record);
    axum::response::Response::builder()
        .status(answer.status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(answer.body))
        .expect("a stub response")
}

struct StubServer {
    base: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl StubServer {
    async fn start(
        handler: impl Fn(&RecordedRequest) -> StubResponse + Send + Sync + 'static,
    ) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let state = StubState {
            handler: Arc::new(handler),
            requests: requests.clone(),
        };
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a stub listener");
        let port = listener.local_addr().expect("an address").port();
        let app = axum::Router::new().fallback(stub_entry).with_state(state);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            requests,
            handle,
        }
    }

    fn host(&self) -> String {
        self.base.trim_start_matches("http://").to_string()
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().expect("requests").clone()
    }

    fn authorization(&self, path: &str) -> Option<String> {
        self.requests()
            .into_iter()
            .find(|request| request.path == path)
            .and_then(|request| request.headers.get("authorization").cloned())
    }
}

impl Drop for StubServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn json_response(value: Value) -> StubResponse {
    StubResponse {
        status: 200,
        body: value.to_string(),
    }
}

fn text_response(status: u16, body: &str) -> StubResponse {
    StubResponse {
        status,
        body: body.to_string(),
    }
}

/// A Gitea stub answering the repository permission and the token's account.
fn gitea_handler(
    permissions: Value,
    login: &'static str,
) -> impl Fn(&RecordedRequest) -> StubResponse {
    move |request| match request.path.as_str() {
        "/api/v1/repos/owner/name" => json_response(json!({
            "permissions": permissions.clone(),
        })),
        "/api/v1/user" => json_response(json!({"login": login})),
        _ => text_response(500, "unexpected"),
    }
}

/// A Gitea stub whose repository view refuses every anonymous read, so only
/// the configured token can read it.
fn private_gitea_handler(
    permissions: Value,
    login: &'static str,
) -> impl Fn(&RecordedRequest) -> StubResponse {
    move |request| {
        if !request.headers.contains_key("authorization") {
            return text_response(401, r#"{"message":"invalid username, password or token"}"#);
        }
        match request.path.as_str() {
            "/api/v1/repos/owner/name" => json_response(json!({
                "permissions": permissions.clone(),
            })),
            "/api/v1/user" => json_response(json!({"login": login})),
            _ => text_response(500, "unexpected"),
        }
    }
}

/// An isolated scratch root. It is its own git repository with no remote, so a
/// run never inherits the enclosing checkout's origin.
fn temp_dir(label: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".test-tmp")
        .join(format!("forge-auth-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a fixture root");
    let status = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "-q"])
        .status()
        .expect("git init");
    assert!(status.success());
    root
}

fn git_repo(label: &str, remote: Option<&str>) -> PathBuf {
    let root = temp_dir(label);
    if let Some(remote) = remote {
        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["remote", "add", "origin", remote])
            .status()
            .expect("git remote add");
        assert!(status.success());
    }
    root
}

/// An `Exec` seam that answers every probe as unavailable, so the fallback
/// chain reaches Gitea without a real `gh` or `glab`.
fn unavailable_exec() -> Exec {
    Arc::new(
        |command: String, _args: Vec<String>, _options: ExecOptions| {
            Box::pin(async move {
                ExecResult {
                    stdout: String::new(),
                    stderr: format!("{command}: unavailable"),
                    code: 1,
                    killed: false,
                }
            })
        },
    )
}

/// An `Exec` seam answering the three `gh` calls a GitHub resolution makes.
fn github_exec(permissions: Value) -> (Exec, Arc<Mutex<Vec<Vec<String>>>>) {
    let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let exec: Exec = Arc::new(
        move |command: String, args: Vec<String>, _options: ExecOptions| {
            seen.lock().expect("calls").push(args.clone());
            let permissions = permissions.clone();
            Box::pin(async move {
                if command != "gh" {
                    return ExecResult {
                        stderr: format!("{command}: not found"),
                        code: 127,
                        ..ExecResult::default()
                    };
                }
                let first = args.first().map(String::as_str).unwrap_or("");
                let second = args.get(1).map(String::as_str).unwrap_or("");
                if first == "auth" && second == "status" {
                    return ExecResult {
                        stdout: json!({
                            "hosts": {
                                "github.test": [{
                                    "login": "alice",
                                    "active": true,
                                    "state": "success",
                                    "error": "",
                                }],
                            },
                        })
                        .to_string(),
                        code: 0,
                        ..ExecResult::default()
                    };
                }
                if first == "auth" && second == "token" {
                    return ExecResult {
                        stdout: "secret-gh\n".to_string(),
                        code: 0,
                        ..ExecResult::default()
                    };
                }
                if first == "api" && args.iter().any(|argument| argument == "user") {
                    return ExecResult {
                        stdout: "alice\n".to_string(),
                        code: 0,
                        ..ExecResult::default()
                    };
                }
                if first == "api" && args.iter().any(|argument| argument.starts_with("repos/")) {
                    return ExecResult {
                        stdout: permissions.to_string(),
                        code: 0,
                        ..ExecResult::default()
                    };
                }
                ExecResult {
                    stderr: format!("unexpected gh invocation: {args:?}"),
                    code: 1,
                    ..ExecResult::default()
                }
            })
        },
    );
    (exec, calls)
}

fn parse(
    args: &[&str],
    cwd: &Path,
    environment: &Environment,
) -> Result<Parsed, forge_auth::UsageError> {
    let owned: Vec<String> = args.iter().map(|value| value.to_string()).collect();
    match forge_auth::parse(&owned, cwd, environment)? {
        Start::Run(parsed) => Ok(parsed),
        Start::Help => panic!("expected a runnable command"),
    }
}

fn parsed_of(args: &[&str], cwd: &Path, environment: &Environment) -> Parsed {
    parse(args, cwd, environment).expect("a runnable command")
}

fn json_of(outcome: &RunOutcome) -> Value {
    serde_json::from_str(&outcome.stdout).expect("a JSON report")
}

fn assert_no_token(outcome: &RunOutcome, token: &str) {
    assert!(!outcome.stdout.contains(token), "token reached stdout");
    assert!(!outcome.stderr.contains(token), "token reached stderr");
}

// ---------------------------------------------------------------------------
// Target inference

#[tokio::test]
async fn check_defaults_to_the_origin_and_reports_the_identity_as_json() {
    let server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": false, "admin": false}),
        "alice",
    ))
    .await;
    let repo = git_repo("origin", Some("https://gitea.test/owner/name.git"));
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "gitea-secret-value"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(&["check", "--json"], &repo, &context.environment);
    assert_eq!(parsed.action, Action::Check);
    assert_eq!(parsed.host, server.host());
    assert_eq!(parsed.project, "owner/name");
    assert_eq!(parsed.required, forge::RequiredAccess::Read);
    assert_eq!(parsed.forge, None);

    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.stderr, "");
    assert_eq!(
        outcome.stdout,
        format!(
            "{}\n",
            json!({
                "forge": "gitea",
                "host": server.host(),
                "project": "owner/name",
                "login": "alice",
                "source": "GITEA_TOKEN",
                "active": true,
                "permission": "pull",
                "canWrite": false,
            })
        )
    );
    let document = json_of(&outcome);
    assert_eq!(
        document
            .as_object()
            .expect("an object")
            .keys()
            .cloned()
            .collect::<Vec<String>>(),
        vec![
            "forge",
            "host",
            "project",
            "login",
            "source",
            "active",
            "permission",
            "canWrite"
        ]
    );
    assert!(document.get("token").is_none());
    assert_no_token(&outcome, "gitea-secret-value");

    let human = forge_auth::execute(
        &parsed_of(&["check"], &repo, &context.environment),
        &context,
    )
    .await;
    assert_eq!(human.exit_code, 0);
    assert_eq!(
        human.stdout,
        format!(
            "{} owner/name: alice (pull, active) via GITEA_TOKEN\n",
            server.host()
        )
    );
    assert_no_token(&human, "gitea-secret-value");
}

#[tokio::test]
async fn forge_gitea_defaults_the_host_to_the_configured_gitea_address() {
    let server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": true}),
        "alice",
    ))
    .await;
    let root = git_repo("configured-host", None);
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "configured-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "check",
            "--forge",
            "gitea",
            "--project",
            "owner/name",
            "--json",
        ],
        &root,
        &context.environment,
    );
    assert_eq!(parsed.host, server.host());
    assert_eq!(parsed.forge, Some(forge::Forge::Gitea));

    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0);
    let document = json_of(&outcome);
    assert_eq!(document["forge"], json!("gitea"));
    assert_eq!(document["host"], json!(server.host()));
    assert_eq!(document["project"], json!("owner/name"));
    assert_eq!(document["canWrite"], json!(true));
    assert_no_token(&outcome, "configured-secret");
}

#[tokio::test]
async fn a_foreign_explicit_host_is_refused_without_contacting_the_configured_gitea() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": true}), "alice")).await;
    let root = git_repo("foreign-host", None);
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "configured-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "check",
            "--host",
            "other.example",
            "--project",
            "owner/name",
            "--json",
        ],
        &root,
        &context.environment,
    );
    assert_eq!(parsed.host, "other.example");
    assert!(!parsed.host_inferred);

    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.stdout.is_empty());
    assert!(
        outcome.stderr.contains("other.example"),
        "the refusal names the requested host: {}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains(&server.host()),
        "the refusal names the configured address: {}",
        outcome.stderr
    );
    let requests = server.requests();
    assert!(
        requests.is_empty(),
        "the configured instance answered a request for a foreign host: {requests:?}"
    );
    assert_no_token(&outcome, "configured-secret");
}

#[tokio::test]
async fn gitea_token_precedence_follows_the_configured_order() {
    let server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": true}),
        "alice",
    ))
    .await;
    let root = git_repo("token-order", None);
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "preferred-token"),
        ("DEVBOARD_GITEA_TOKEN", "fallback-token"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "check",
            "--forge",
            "gitea",
            "--project",
            "owner/name",
            "--json",
        ],
        &root,
        &context.environment,
    );
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0);
    // The read first asks the anonymous view, which a private repository
    // refuses, then presents the configured credential in its documented
    // order. Both tokens never reach the wire at once.
    let presented: Vec<String> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name")
        .filter_map(|request| request.headers.get("authorization").cloned())
        .collect();
    assert_eq!(presented, vec!["token preferred-token".to_string()]);
    assert_eq!(json_of(&outcome)["source"], json!("GITEA_TOKEN"));
    assert_no_token(&outcome, "preferred-token");
    assert_no_token(&outcome, "fallback-token");

    let fallback_server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": true}),
        "alice",
    ))
    .await;
    let fallback_environment = forge::environment(&[
        ("DEVBOARD_GITEA_TOKEN", "fallback-token"),
        ("DEVBOARD_GITEA_URL", fallback_server.base.as_str()),
    ]);
    let fallback_context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment: fallback_environment,
    };
    let fallback = forge_auth::execute(
        &parsed_of(
            &[
                "check",
                "--forge",
                "gitea",
                "--project",
                "owner/name",
                "--json",
            ],
            &root,
            &fallback_context.environment,
        ),
        &fallback_context,
    )
    .await;
    assert_eq!(fallback.exit_code, 0);
    assert_eq!(
        fallback_server
            .requests()
            .iter()
            .filter(|request| request.path == "/api/v1/repos/owner/name")
            .filter_map(|request| request.headers.get("authorization"))
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["token fallback-token"]
    );
    assert_no_token(&fallback, "fallback-token");
}

#[tokio::test]
async fn a_public_repository_reports_an_anonymous_read_identity() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": false}), "alice")).await;
    let root = git_repo("anonymous", None);
    let environment = forge::environment(&[("DEVBOARD_GITEA_URL", server.base.as_str())]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "check",
            "--forge",
            "gitea",
            "--project",
            "owner/name",
            "--json",
        ],
        &root,
        &context.environment,
    );
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0);
    let document = json_of(&outcome);
    assert_eq!(document["login"], json!("anonymous"));
    assert_eq!(document["source"], json!("public repository"));
    assert_eq!(document["canWrite"], json!(false));
    assert_eq!(server.authorization("/api/v1/repos/owner/name"), None);
}

// ---------------------------------------------------------------------------
// Scope

#[tokio::test]
async fn write_against_a_read_only_identity_exits_nonzero_with_a_scope_message() {
    let server = StubServer::start(gitea_handler(
        json!({"pull": true, "push": false, "admin": false}),
        "alice",
    ))
    .await;
    let root = git_repo("read-only", None);
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "read-only-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "check",
            "--forge",
            "gitea",
            "--project",
            "owner/name",
            "--required",
            "write",
            "--json",
        ],
        &root,
        &context.environment,
    );
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(outcome.stdout, "");
    assert_eq!(
        outcome.stderr,
        format!(
            "the Gitea account alice cannot write to owner/name on {}\n",
            server.base
        )
    );
    assert_no_token(&outcome, "read-only-secret");
}

// ---------------------------------------------------------------------------
// exec

/// Writes a child named `gh` that records the credential it received.
#[cfg(unix)]
fn recording_gh(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let executable = root.join("gh");
    std::fs::write(
        &executable,
        concat!(
            "#!/bin/sh\n",
            "printf '%s' \"${GH_TOKEN-}\" > \"$MARKER_TOKEN_FILE\"\n",
            "printf '%s' \"${GH_HOST-}\" > \"$MARKER_HOST_FILE\"\n",
            "exit \"${MARKER_EXIT_CODE:-0}\"\n",
        ),
    )
    .expect("the child script");
    let mut permissions = std::fs::metadata(&executable)
        .expect("the child metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&executable, permissions).expect("an executable child");
    let token_file = root.join("token.txt");
    let host_file = root.join("host.txt");
    (executable, token_file, host_file)
}

#[cfg(unix)]
#[tokio::test]
async fn exec_runs_the_child_with_the_selected_token_in_its_environment() {
    let root = temp_dir("exec-env");
    let (executable, token_file, host_file) = recording_gh(&root);
    let (exec, calls) = github_exec(json!({"pull": true, "push": true, "admin": false}));
    let mut environment = forge::environment(&[("PATH", "/usr/bin:/bin")]);
    environment.insert(
        "MARKER_TOKEN_FILE".to_string(),
        token_file.to_string_lossy().into_owned(),
    );
    environment.insert(
        "MARKER_HOST_FILE".to_string(),
        host_file.to_string_lossy().into_owned(),
    );
    environment.insert("MARKER_EXIT_CODE".to_string(), "7".to_string());
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "exec",
            "--host",
            "github.test",
            "--project",
            "owner/name",
            "--required",
            "write",
            "--",
            &executable.to_string_lossy(),
            "api",
            "user",
        ],
        &root,
        &context.environment,
    );
    assert_eq!(parsed.action, Action::Exec);
    assert_eq!(
        parsed.command,
        vec![
            executable.to_string_lossy().into_owned(),
            "api".to_string(),
            "user".to_string()
        ]
    );

    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 7);
    assert_eq!(
        std::fs::read_to_string(&token_file).expect("the token marker"),
        "secret-gh"
    );
    assert_eq!(
        std::fs::read_to_string(&host_file).expect("the host marker"),
        "github.test"
    );
    assert_eq!(
        outcome.stderr,
        "forge-auth: using alice (push) for github.test/owner/name\n"
    );
    assert!(!outcome.stderr.contains("secret-gh"));
    assert!(!outcome.stdout.contains("secret-gh"));
    assert!(calls
        .lock()
        .expect("calls")
        .iter()
        .all(|args| !args.iter().any(|argument| argument.contains("secret-gh"))));
}

#[cfg(unix)]
#[tokio::test]
async fn exec_never_starts_the_child_when_the_scope_check_fails() {
    let root = temp_dir("exec-refused");
    let (executable, token_file, host_file) = recording_gh(&root);
    let (exec, _calls) = github_exec(json!({"pull": true, "push": false, "admin": false}));
    let mut environment = forge::environment(&[("PATH", "/usr/bin:/bin")]);
    environment.insert(
        "MARKER_TOKEN_FILE".to_string(),
        token_file.to_string_lossy().into_owned(),
    );
    environment.insert(
        "MARKER_HOST_FILE".to_string(),
        host_file.to_string_lossy().into_owned(),
    );
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "exec",
            "--host",
            "github.test",
            "--project",
            "owner/name",
            "--required",
            "write",
            "--",
            &executable.to_string_lossy(),
            "api",
            "user",
        ],
        &root,
        &context.environment,
    );
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(outcome.stdout, "");
    assert!(
        outcome.stderr.contains(
            "no authenticated GitHub account has write access to owner/name on github.test"
        ),
        "unexpected refusal: {}",
        outcome.stderr
    );
    assert!(outcome.stderr.contains("pull access only"));
    assert!(!token_file.exists(), "the child wrote its marker");
    assert!(!host_file.exists(), "the child wrote its marker");
    assert!(!outcome.stderr.contains("secret-gh"));
}

#[cfg(unix)]
#[tokio::test]
async fn exec_refuses_a_child_that_is_not_the_forge_cli() {
    let root = temp_dir("exec-name");
    let environment = forge::environment(&[]);
    let (exec, _calls) = github_exec(json!({"pull": true, "push": true}));
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };
    let parsed = parsed_of(
        &[
            "exec",
            "--host",
            "github.test",
            "--project",
            "owner/name",
            "--",
            "/bin/sh",
            "-c",
            "exit 0",
        ],
        &root,
        &context.environment,
    );
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 2);
    assert_eq!(
        outcome.stderr,
        "forge-auth: github requires gh, got /bin/sh\n"
    );
}

// ---------------------------------------------------------------------------
// Usage

#[test]
fn usage_errors_name_the_flag_and_never_run_a_probe() {
    let root = git_repo("usage", None);
    let environment = forge::environment(&[]);

    let missing = parse(&["check"], &root, &environment).expect_err("no target");
    assert_eq!(
        missing.message,
        "--host is required when neither DEVBOARD_GITEA_URL nor the origin remote names one"
    );

    let project =
        parse(&["check", "--host", "gitea.test"], &root, &environment).expect_err("no project");
    assert_eq!(
        project.message,
        "--project is required when the origin remote does not name a repository"
    );

    let forge =
        parse(&["check", "--forge", "bitbucket"], &root, &environment).expect_err("bad forge");
    assert_eq!(
        forge.message,
        "--forge must be github, gitlab, or gitea, got: bitbucket"
    );

    let required =
        parse(&["check", "--required", "admin"], &root, &environment).expect_err("bad access");
    assert_eq!(
        required.message,
        "--required must be read or write, got: admin"
    );

    let action = parse(&["frobnicate"], &root, &environment).expect_err("bad action");
    assert_eq!(action.message, "unknown action: frobnicate");

    let option = parse(
        &["check", "--host", "h", "--project", "o/n", "--bogus"],
        &root,
        &environment,
    )
    .expect_err("bad option");
    assert_eq!(option.message, "unknown option: --bogus");

    let argument = parse(
        &["check", "--host", "h", "--project", "o/n", "extra"],
        &root,
        &environment,
    )
    .expect_err("bad argument");
    assert_eq!(argument.message, "unexpected argument: extra");

    let empty = parse(
        &["exec", "--host", "h", "--project", "o/n"],
        &root,
        &environment,
    )
    .expect_err("no command");
    assert_eq!(empty.message, "exec requires a command after --");

    let trimmed = parse(
        &["check", "--host", " h ", "--project", "/o/n/"],
        &root,
        &environment,
    )
    .expect("a target");
    assert_eq!(trimmed.host, "h");
    assert_eq!(trimmed.project, "o/n");

    let owned: Vec<String> = Vec::new();
    assert_eq!(
        forge_auth::parse(&owned, &root, &environment).expect("help"),
        Start::Help
    );
    let help = vec!["check".to_string(), "--help".to_string()];
    assert_eq!(
        forge_auth::parse(&help, &root, &environment).expect("help"),
        Start::Help
    );
}

// ---------------------------------------------------------------------------
// The shipped binary

/// A `PATH` holding unauthenticated `gh` and `glab` stubs, so the fallback
/// chain is deterministic without touching a real credential store.
#[cfg(unix)]
fn placeholder_cli_path(root: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;

    let directory = root.join("bin");
    std::fs::create_dir_all(&directory).expect("a PATH directory");
    for name in ["gh", "glab"] {
        let executable = directory.join(name);
        std::fs::write(&executable, "#!/bin/sh\nexit 1\n").expect("a CLI stub");
        let mut permissions = std::fs::metadata(&executable)
            .expect("the stub metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&executable, permissions).expect("an executable stub");
    }
    format!(
        "{}:{}",
        directory.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

#[cfg(unix)]
#[tokio::test]
async fn the_binary_exits_with_the_check_verdict_and_prints_no_token() {
    let server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": false, "admin": false}),
        "alice",
    ))
    .await;
    let repo = git_repo("binary", Some("https://gitea.test/owner/name.git"));
    let path = placeholder_cli_path(&repo);
    let binary = env!("CARGO_BIN_EXE_devboard");

    let read = tokio::process::Command::new(binary)
        .args(["forge-auth", "check", "--required", "read", "--json"])
        .current_dir(&repo)
        .env("DEVBOARD_GITEA_URL", server.base.as_str())
        .env("GITEA_TOKEN", "binary-secret")
        .env("PATH", &path)
        .output()
        .await
        .expect("the binary");
    assert!(read.status.success());
    let stdout = String::from_utf8_lossy(&read.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&read.stderr).into_owned();
    assert_eq!(stderr, "");
    assert!(!stdout.contains("binary-secret"));
    let document: Value = serde_json::from_str(&stdout).expect("the check report");
    assert_eq!(document["forge"], json!("gitea"));
    assert_eq!(document["host"], json!(server.host()));
    assert_eq!(document["project"], json!("owner/name"));
    assert_eq!(document["source"], json!("GITEA_TOKEN"));

    let write = tokio::process::Command::new(binary)
        .args(["forge-auth", "check", "--required", "write"])
        .current_dir(&repo)
        .env("DEVBOARD_GITEA_URL", server.base.as_str())
        .env("GITEA_TOKEN", "binary-secret")
        .env("PATH", &path)
        .output()
        .await
        .expect("the binary");
    assert_eq!(write.status.code(), Some(1));
    let refusal = String::from_utf8_lossy(&write.stderr).into_owned();
    assert!(refusal.contains("cannot write to owner/name"));
    assert!(!refusal.contains("binary-secret"));
    assert!(write.stdout.is_empty());
}

// ---------------------------------------------------------------------------
// A Gitea origin never probes a forge CLI

/// An `Exec` seam that records every command it is asked to run and fails, so
/// a probe chain shows itself and cannot answer from a real credential store.
fn recording_unavailable_exec() -> (Exec, Arc<Mutex<Vec<String>>>) {
    let calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let exec: Exec = Arc::new(move |command: String, args: Vec<String>, _| {
        seen.lock()
            .expect("calls")
            .push(format!("{command} {}", args.join(" ")));
        Box::pin(async move {
            ExecResult {
                stdout: String::new(),
                stderr: format!("{command}: unavailable"),
                code: 1,
                killed: false,
            }
        })
    });
    (exec, calls)
}

#[tokio::test]
async fn an_inferred_gitea_host_starts_no_forge_cli() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": true}), "alice")).await;
    let repo = git_repo("inferred-gitea", Some("https://gitea.test/owner/name.git"));
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "inferred-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let (exec, calls) = recording_unavailable_exec();
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &["check", "--required", "write", "--json"],
        &repo,
        &context.environment,
    );
    assert!(parsed.host_inferred);
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let document = json_of(&outcome);
    assert_eq!(document["forge"], json!("gitea"));
    assert_eq!(document["canWrite"], json!(true));
    let recorded = calls.lock().expect("calls").clone();
    assert!(
        recorded.is_empty(),
        "a Gitea origin starts no gh or glab probe: {recorded:?}"
    );
    assert_no_token(&outcome, "inferred-secret");
}

// ---------------------------------------------------------------------------
// The HTTP(S) origin supplies the Gitea address

#[tokio::test]
async fn the_https_origin_supplies_the_gitea_address_when_none_is_configured() {
    let server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": true}),
        "alice",
    ))
    .await;
    let remote = format!("{}/owner/name.git", server.base);
    let repo = git_repo("origin-address", Some(remote.as_str()));
    let environment = forge::environment(&[("GITEA_TOKEN", "origin-secret")]);
    let (exec, calls) = recording_unavailable_exec();
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(&["check", "--json"], &repo, &context.environment);
    assert!(parsed.host_inferred);
    assert_eq!(parsed.host, server.host());

    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    let document = json_of(&outcome);
    assert_eq!(document["forge"], json!("gitea"));
    assert_eq!(document["host"], json!(server.host()));
    assert_eq!(document["project"], json!("owner/name"));
    assert_eq!(document["login"], json!("alice"));
    assert_eq!(document["source"], json!("GITEA_TOKEN"));
    assert_eq!(document["canWrite"], json!(true));
    assert!(
        calls.lock().expect("calls").is_empty(),
        "an origin address starts no gh or glab probe"
    );
    assert_no_token(&outcome, "origin-secret");
}

#[tokio::test]
async fn the_url_flag_then_the_configured_address_decide_over_the_origin_address() {
    let origin_server = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": true}),
        "origin-user",
    ))
    .await;
    let configured = StubServer::start(private_gitea_handler(
        json!({"pull": true, "push": true}),
        "configured-user",
    ))
    .await;
    let remote = format!("{}/owner/name.git", origin_server.base);
    let repo = git_repo("address-precedence", Some(remote.as_str()));
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "precedence-secret"),
        ("DEVBOARD_GITEA_URL", configured.base.as_str()),
    ]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let configured_outcome = forge_auth::execute(
        &parsed_of(&["check", "--json"], &repo, &context.environment),
        &context,
    )
    .await;
    assert_eq!(
        configured_outcome.exit_code, 0,
        "{}",
        configured_outcome.stderr
    );
    let document = json_of(&configured_outcome);
    assert_eq!(document["host"], json!(configured.host()));
    assert_eq!(document["login"], json!("configured-user"));
    assert!(
        origin_server.requests().is_empty(),
        "the configured address decides over the origin: {:?}",
        origin_server.requests()
    );

    let flagged = forge_auth::execute(
        &parsed_of(
            &["check", "--url", origin_server.base.as_str(), "--json"],
            &repo,
            &context.environment,
        ),
        &context,
    )
    .await;
    assert_eq!(flagged.exit_code, 0, "{}", flagged.stderr);
    let document = json_of(&flagged);
    assert_eq!(document["host"], json!(origin_server.host()));
    assert_eq!(document["login"], json!("origin-user"));
    assert_no_token(&flagged, "precedence-secret");
}

#[tokio::test]
async fn an_origin_without_an_http_address_still_needs_a_configured_gitea_url() {
    let repo = git_repo("origin-ssh", Some("git@gitea.test:owner/name.git"));
    let environment = forge::environment(&[("GITEA_TOKEN", "ssh-secret")]);
    let context = Context {
        exec: unavailable_exec(),
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(&["check", "--json"], &repo, &context.environment);
    assert_eq!(parsed.host, "gitea.test");

    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(
        outcome.stderr,
        "no Gitea address is configured for gitea.test; set DEVBOARD_GITEA_URL\n"
    );
    assert!(outcome.stdout.is_empty());
    assert_no_token(&outcome, "ssh-secret");
}

#[cfg(unix)]
#[tokio::test]
async fn exec_puts_the_gitea_token_in_the_child_environment_without_a_forge_cli() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": true}), "alice")).await;
    let repo = git_repo("exec-gitea", Some("https://gitea.test/owner/name.git"));
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "exec-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
        ("PATH", "/usr/bin:/bin"),
    ]);
    let (exec, calls) = recording_unavailable_exec();
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let parsed = parsed_of(
        &[
            "exec",
            "--required",
            "write",
            "--quiet",
            "--",
            "/bin/sh",
            "-c",
            "test -n \"$GITEA_TOKEN\"",
        ],
        &repo,
        &context.environment,
    );
    let outcome = forge_auth::execute(&parsed, &context).await;
    assert_eq!(outcome.exit_code, 0, "{}", outcome.stderr);
    assert!(
        calls.lock().expect("calls").is_empty(),
        "the child ran without a forge CLI probe"
    );
}

// ---------------------------------------------------------------------------
// The published host is an accepted --host

#[tokio::test]
async fn a_reported_gitea_host_is_accepted_back_as_the_target() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": true}), "alice")).await;
    let repo = git_repo(
        "host-round-trip",
        Some("ssh://ds@127.0.0.1:2223/owner/name.git"),
    );
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "round-trip-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let (exec, calls) = recording_unavailable_exec();
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let first = forge_auth::execute(
        &parsed_of(
            &["check", "--required", "read", "--json"],
            &repo,
            &context.environment,
        ),
        &context,
    )
    .await;
    assert_eq!(first.exit_code, 0, "{}", first.stderr);
    let reported = json_of(&first);
    assert_eq!(reported["host"], json!(server.host()));
    assert_eq!(reported["project"], json!("owner/name"));
    let host = reported["host"]
        .as_str()
        .expect("a reported host")
        .to_string();
    let project = reported["project"]
        .as_str()
        .expect("a reported project")
        .to_string();

    let round_trip = forge_auth::execute(
        &parsed_of(
            &[
                "check",
                "--host",
                host.as_str(),
                "--project",
                project.as_str(),
                "--required",
                "read",
                "--json",
            ],
            &repo,
            &context.environment,
        ),
        &context,
    )
    .await;
    assert_eq!(round_trip.exit_code, 0, "{}", round_trip.stderr);
    let echoed = json_of(&round_trip);
    for field in ["forge", "host", "login", "permission", "canWrite"] {
        assert_eq!(echoed[field], reported[field], "{field} changed");
    }

    // The origin remote drops its port, so a caller reusing the bare host name
    // still reaches the configured address and reports it back.
    let bare = host
        .rsplit_once(':')
        .map(|(name, _)| name)
        .unwrap_or(host.as_str());
    let bare_outcome = forge_auth::execute(
        &parsed_of(
            &[
                "check",
                "--host",
                bare,
                "--project",
                project.as_str(),
                "--json",
            ],
            &repo,
            &context.environment,
        ),
        &context,
    )
    .await;
    assert_eq!(bare_outcome.exit_code, 0, "{}", bare_outcome.stderr);
    assert_eq!(json_of(&bare_outcome)["host"], reported["host"]);

    let recorded = calls.lock().expect("calls").clone();
    assert!(
        recorded.is_empty(),
        "a Gitea round trip started a gh or glab probe: {recorded:?}"
    );
    assert_no_token(&first, "round-trip-secret");
    assert_no_token(&round_trip, "round-trip-secret");
}

#[tokio::test]
async fn an_explicit_foreign_host_on_a_gitea_checkout_starts_no_forge_cli() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": true}), "alice")).await;
    let repo = git_repo("foreign-gitea", Some("https://gitea.test/owner/name.git"));
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "foreign-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let (exec, calls) = recording_unavailable_exec();
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let outcome = forge_auth::execute(
        &parsed_of(
            &[
                "check",
                "--host",
                "other.example",
                "--project",
                "owner/name",
                "--json",
            ],
            &repo,
            &context.environment,
        ),
        &context,
    )
    .await;
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.stdout.is_empty());
    assert!(
        outcome.stderr.contains("other.example"),
        "the refusal names the requested host: {}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains(&server.host()),
        "the refusal names the configured address: {}",
        outcome.stderr
    );
    let recorded = calls.lock().expect("calls").clone();
    assert!(
        recorded.is_empty(),
        "a Gitea checkout started a gh or glab probe: {recorded:?}"
    );
    assert!(
        server.requests().is_empty(),
        "the configured instance answered a request for a foreign host"
    );
    assert_no_token(&outcome, "foreign-secret");
}

#[tokio::test]
async fn a_wrong_port_is_refused_as_a_foreign_gitea_address() {
    let server =
        StubServer::start(gitea_handler(json!({"pull": true, "push": true}), "alice")).await;
    let repo = git_repo("wrong-port", Some("ssh://ds@127.0.0.1:2223/owner/name.git"));
    let environment = forge::environment(&[
        ("GITEA_TOKEN", "wrong-port-secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let (exec, calls) = recording_unavailable_exec();
    let context = Context {
        exec,
        transport: forge::default_transport(5_000),
        environment,
    };

    let requested = "127.0.0.1:1";
    let outcome = forge_auth::execute(
        &parsed_of(
            &[
                "check",
                "--host",
                requested,
                "--project",
                "owner/name",
                "--json",
            ],
            &repo,
            &context.environment,
        ),
        &context,
    )
    .await;
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.stdout.is_empty());
    assert!(
        outcome.stderr.contains(requested),
        "the refusal names the requested host: {}",
        outcome.stderr
    );
    assert!(
        outcome.stderr.contains(&server.host()),
        "the refusal names the configured address: {}",
        outcome.stderr
    );
    assert!(calls.lock().expect("calls").is_empty());
    assert!(server.requests().is_empty());
    assert_no_token(&outcome, "wrong-port-secret");
}
