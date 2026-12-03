//! The forge contract: origin parsing, Gitea REST paths and headers, auth,
//! retry delays, tracker polling, release reads, and local discovery.

mod common;

use common::ReservedPort;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use devboard::forge::*;
use devboard::issues_mode::{CloseIssueRequest, IssuesOptions};
use devboard::workers::scout::{GiteaScoutForge, ScoutForge};
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// Fixtures

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

#[derive(Clone, Debug)]
struct StubResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

type StubHandler = Arc<dyn Fn(&RecordedRequest) -> StubResponse + Send + Sync>;
type RecordedCommands = Arc<Mutex<Vec<(Vec<String>, Environment)>>>;

#[derive(Clone)]
struct StubState {
    handler: StubHandler,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

async fn stub_entry(
    State(state): State<StubState>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let method = request.method().as_str().to_string();
    let uri = request.uri().clone();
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
    let body = axum::body::to_bytes(request.into_body(), usize::MAX)
        .await
        .unwrap_or_default()
        .to_vec();
    let record = RecordedRequest {
        method,
        path: uri.path().to_string(),
        query: uri.query().unwrap_or("").to_string(),
        headers,
        body,
    };
    state
        .requests
        .lock()
        .expect("requests")
        .push(record.clone());
    let answer = (state.handler)(&record);
    let mut builder = axum::response::Response::builder().status(answer.status);
    for (name, value) in &answer.headers {
        builder = builder.header(name, value);
    }
    builder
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

    fn port(&self) -> u16 {
        self.base
            .rsplit(':')
            .next()
            .and_then(|value| value.parse().ok())
            .expect("a port")
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().expect("requests").clone()
    }

    fn find(&self, method: &str, path: &str) -> Option<RecordedRequest> {
        self.requests()
            .into_iter()
            .find(|request| request.method == method && request.path == path)
    }

    fn count(&self) -> usize {
        self.requests.lock().expect("requests").len()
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
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: value.to_string(),
    }
}

fn text_response(status: u16, body: &str) -> StubResponse {
    StubResponse {
        status,
        headers: vec![("content-type".to_string(), "text/plain".to_string())],
        body: body.to_string(),
    }
}

/// One query parameter's value, empty when the request omits it.
fn query_value(query: &str, name: &str) -> String {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_string())
        .unwrap_or_default()
}

fn temp_dir(label: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".test-tmp")
        .join(format!("forge-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a fixture root");
    root
}

fn git_repo(label: &str, remote: &str) -> PathBuf {
    let root = temp_dir(label);
    let status = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "-q"])
        .status()
        .expect("git init");
    assert!(status.success());
    let status = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["remote", "add", "origin", remote])
        .status()
        .expect("git remote add");
    assert!(status.success());
    root
}

fn issue_value(number: i64, title: &str, state: &str) -> Value {
    json!({
        "number": number,
        "title": title,
        "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
        "created_at": "2024-01-02T03:04:05Z",
        "closed_at": if state == "closed" { Value::String("2024-01-03T03:04:05Z".to_string()) } else { Value::Null },
        "state": state,
        "body": format!("body {number}"),
        "labels": [{"name": "processing"}, "bug"],
    })
}

// ---------------------------------------------------------------------------
// Origin parsing

#[test]
fn origin_parsing_covers_github_gitlab_and_gitea_forms() {
    let env = environment(&[]);

    let github = parse_forge_remote("git@github.com:owner/name.git", &env).expect("github scp");
    assert_eq!(github.forge, Forge::GitHub);
    assert_eq!(github.host, "github.com");
    assert_eq!(github.project, "owner/name");
    assert_eq!(github.origin_url, None);

    let https =
        parse_forge_remote("https://github.com/owner/name.git", &env).expect("github https");
    assert_eq!(https.origin_url.as_deref(), Some("https://github.com"));

    let gitlab =
        parse_forge_remote("https://gitlab.com/group/sub/project.git", &env).expect("gitlab https");
    assert_eq!(gitlab.forge, Forge::GitLab);
    assert_eq!(gitlab.project, "group/sub/project");
    assert_eq!(gitlab.origin_url.as_deref(), Some("https://gitlab.com"));

    let gitlab_ssh = parse_forge_remote("ssh://git@gitlab.example.com/group/sub/project.git", &env)
        .expect("gitlab ssh");
    assert_eq!(gitlab_ssh.forge, Forge::GitLab);
    assert_eq!(gitlab_ssh.project, "group/sub/project");
    assert_eq!(gitlab_ssh.origin_url, None);

    let gitea =
        parse_forge_remote("git@gitea.example.com:owner/name.git", &env).expect("gitea scp");
    assert_eq!(gitea.forge, Forge::Gitea);
    assert_eq!(gitea.host, "gitea.example.com");
    assert_eq!(gitea.project, "owner/name");

    let nested = parse_forge_remote("https://host.example.com/gitea/owner/name.git", &env)
        .expect("gitea prefix");
    assert_eq!(
        nested.origin_url.as_deref(),
        Some("https://host.example.com/gitea")
    );
    assert_eq!(nested.project, "owner/name");

    assert!(parse_forge_remote("/srv/repos/name", &env).is_none());
    assert!(parse_forge_remote("./name", &env).is_none());
    assert!(parse_forge_remote("https://github.com/owner", &env).is_none());
    assert!(parse_forge_remote("https://github.com/own er/name", &env).is_none());
    assert!(parse_forge_remote("file:///srv/name", &env).is_none());

    let forced = environment(&[("DEVBOARD_FORGE", "gitea")]);
    let pinned = parse_forge_remote("git@github.com:owner/name.git", &forced).expect("forced");
    assert_eq!(pinned.forge, Forge::Gitea);

    let gitlab_host = environment(&[]);
    assert_eq!(
        parse_forge_remote("https://code.gitlab.example.com/o/n.git", &gitlab_host)
            .expect("gitlab host")
            .forge,
        Forge::GitLab
    );
    assert_eq!(
        project_from_path("/owner/name.git", Forge::GitHub).as_deref(),
        Some("owner/name")
    );
    assert_eq!(
        project_from_path("/a/b/c", Forge::GitLab).as_deref(),
        Some("a/b/c")
    );
}

#[test]
fn issue_links_name_their_repository_not_their_issue_path() {
    let env = environment(&[]);
    assert_eq!(
        repository_from_url("https://github.com/dsdenes/arbinv/issues/264", &env).as_deref(),
        Some("dsdenes/arbinv")
    );
    assert_eq!(
        repository_from_url("https://github.com/dsdenes/arbinv/issues/264/", &env).as_deref(),
        Some("dsdenes/arbinv")
    );
    assert_eq!(
        repository_from_url("https://gitea.test/gitea/owner/name/issues/7", &env).as_deref(),
        Some("owner/name")
    );
    assert_eq!(
        repository_from_url("https://gitlab.com/group/sub/project/-/issues/7", &env).as_deref(),
        Some("group/sub/project")
    );
    // A remote URL keeps the last-two rule for GitHub.
    assert_eq!(
        repository_from_url("git@github.com:owner/name.git", &env).as_deref(),
        Some("owner/name")
    );
}

#[test]
fn configured_gitea_address_and_token_follow_the_documented_order() {
    let env = environment(&[
        ("DEVBOARD_GITEA_URL", " https://configured.test/// "),
        ("GITEA_URL", "https://ignored.test"),
        ("GITEA_TOKEN", " first "),
        ("DEVBOARD_GITEA_TOKEN", "second"),
    ]);
    assert_eq!(
        configured_gitea_url(&env).as_deref(),
        Some("https://configured.test")
    );
    assert_eq!(configured_gitea_token(&env).as_deref(), Some("first"));

    let fallback = environment(&[("GITEA_URL", "https://fallback.test/")]);
    assert_eq!(
        configured_gitea_url(&fallback).as_deref(),
        Some("https://fallback.test")
    );

    let remote =
        parse_forge_remote("https://gitea.test/owner/name.git", &environment(&[])).expect("remote");
    assert_eq!(
        gitea_base_url(Some(&remote), &environment(&[])).as_deref(),
        Some("https://gitea.test")
    );
    let ssh = parse_forge_remote("git@gitea.test:owner/name.git", &environment(&[])).expect("ssh");
    assert_eq!(gitea_base_url(Some(&ssh), &environment(&[])), None);
    let configured = environment(&[("DEVBOARD_GITEA_URL", "https://override.test")]);
    assert_eq!(
        gitea_base_url(Some(&remote), &configured).as_deref(),
        Some("https://override.test")
    );
}

#[test]
fn origin_forge_reads_the_checkout_origin_and_refuses_a_subdirectory() {
    let repo = git_repo("origin", "git@github.com:owner/name.git");
    let env = environment(&[]);
    let remote = origin_forge_with(&repo, &env).expect("origin forge");
    assert_eq!(remote.forge, Forge::GitHub);
    assert_eq!(remote.project, "owner/name");
    assert_eq!(
        origin_repository_with(&repo, &env).as_deref(),
        Some("owner/name")
    );

    let nested = repo.join("nested");
    std::fs::create_dir_all(&nested).expect("a nested directory");
    assert!(origin_forge_with(&nested, &env).is_none());
    // `originRepository` reads the remote URL alone; git still finds it from a
    // subdirectory. Only `originForge` refuses to inherit the checkout root.
    assert_eq!(origin_repository(&nested).as_deref(), Some("owner/name"));
}

fn ssh_gitea_credential() -> GiteaGitCredential {
    GiteaGitCredential {
        url: "http://localhost:3001/dsdenes/devboard.git".to_string(),
        remote_url: "ssh://ds@localhost:2223/dsdenes/devboard.git".to_string(),
        base_url: "http://localhost:3001".to_string(),
        header: "Authorization: token secret-token".to_string(),
    }
}

#[test]
fn the_anonymous_git_environment_carries_the_rewrite_but_not_the_token() {
    let credential = ssh_gitea_credential();
    let entry = |environment: &[(String, String)], key: &str| {
        environment
            .iter()
            .find(|(entry, _)| entry == key)
            .map(|(_, value)| value.clone())
    };
    let anonymous = gitea_git_anonymous_environment(Some(&credential));
    assert_eq!(
        entry(&anonymous, "GIT_TERMINAL_PROMPT").as_deref(),
        Some("0")
    );
    assert_eq!(entry(&anonymous, "GIT_CONFIG_COUNT").as_deref(), Some("1"));
    assert_eq!(
        entry(&anonymous, "GIT_CONFIG_KEY_0").as_deref(),
        Some("url.http://localhost:3001/dsdenes/devboard.git.insteadOf")
    );
    assert_eq!(
        entry(&anonymous, "GIT_CONFIG_VALUE_0").as_deref(),
        Some("ssh://ds@localhost:2223/dsdenes/devboard.git")
    );
    assert!(entry(&anonymous, "GIT_CONFIG_KEY_1").is_none());
    assert!(!anonymous
        .iter()
        .any(|(_, value)| value.contains("secret-token")));
    let credentialed = gitea_git_environment(Some(&credential));
    assert_eq!(
        entry(&credentialed, "GIT_CONFIG_COUNT").as_deref(),
        Some("2")
    );
    assert_eq!(
        entry(&credentialed, "GIT_CONFIG_KEY_1").as_deref(),
        Some("http.http://localhost:3001.extraHeader")
    );
    assert_eq!(
        entry(&credentialed, "GIT_CONFIG_VALUE_1").as_deref(),
        Some("Authorization: token secret-token")
    );
    assert_eq!(
        gitea_git_anonymous_environment(None),
        vec![("GIT_TERMINAL_PROMPT".to_string(), "0".to_string())]
    );
}

#[test]
fn a_release_falls_back_to_the_configured_gitea_address_only_for_an_ssh_origin() {
    let configured = environment(&[
        ("DEVBOARD_GITEA_URL", "http://localhost:3001"),
        ("GITEA_TOKEN", "secret-token"),
    ]);
    let ssh = git_repo(
        "fallback-ssh",
        "ssh://ds@localhost:2223/dsdenes/devboard.git",
    );
    let fallback =
        gitea_git_process_environment(&ssh, &configured).expect("an ssh origin has a fallback");
    assert_eq!(
        fallback.get("GIT_CONFIG_VALUE_0").map(String::as_str),
        Some("ssh://ds@localhost:2223/dsdenes/devboard.git")
    );
    assert_eq!(
        fallback.get("GIT_CONFIG_KEY_0").map(String::as_str),
        Some("url.http://localhost:3001/dsdenes/devboard.git.insteadOf")
    );
    assert_eq!(
        fallback.get("GIT_CONFIG_VALUE_1").map(String::as_str),
        Some("Authorization: token secret-token")
    );
    // The configured coordinates stay readable to the caller that adopted it.
    assert_eq!(
        fallback.get("DEVBOARD_GITEA_URL").map(String::as_str),
        Some("http://localhost:3001")
    );

    let http = git_repo(
        "fallback-http",
        "http://localhost:3001/dsdenes/devboard.git",
    );
    assert!(
        gitea_git_process_environment(&http, &configured).is_none(),
        "an HTTP origin already reaches the repository"
    );
    let no_token = environment(&[("DEVBOARD_GITEA_URL", "http://localhost:3001")]);
    assert!(
        gitea_git_process_environment(&ssh, &no_token).is_none(),
        "no token can read no private repository over HTTP"
    );
}

// ---------------------------------------------------------------------------
// Gitea REST

#[test]
fn gitea_target_requires_project_and_address_and_trims() {
    let env = environment(&[
        ("DEVBOARD_GITEA_URL", "https://gitea.test/"),
        ("GITEA_TOKEN", " tok "),
    ]);
    let target = gitea_target(None, Some("owner/name"), None, None, &env).expect("target");
    assert_eq!(target.base_url, "https://gitea.test");
    assert_eq!(target.project, "owner/name");
    assert_eq!(target.token.as_deref(), Some("tok"));

    let missing_project = gitea_target(None, Some("  "), Some("https://gitea.test"), None, &env)
        .expect_err("project");
    assert_eq!(
        missing_project.message,
        "the Gitea repository is not configured"
    );

    let missing_address =
        gitea_target(None, Some("owner/name"), None, None, &environment(&[])).expect_err("address");
    assert_eq!(
        missing_address.message,
        "the Gitea address (set DEVBOARD_GITEA_URL) is not configured"
    );

    let remote =
        parse_forge_remote("https://gitea.test/owner/name.git", &environment(&[])).expect("remote");
    let from_remote = gitea_target(
        Some(&remote),
        None,
        None,
        Some("explicit"),
        &environment(&[]),
    )
    .expect("remote target");
    assert_eq!(from_remote.project, "owner/name");
    assert_eq!(from_remote.token.as_deref(), Some("explicit"));
    assert_eq!(gitea_authorization("abc"), "token abc");
}

#[tokio::test]
async fn gitea_requests_carry_the_default_timeout_and_flow_id() {
    let seen: Arc<Mutex<Vec<HttpRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = seen.clone();
    let transport: Transport = Arc::new(move |request| {
        captured.lock().expect("requests").push(request);
        Box::pin(async {
            Ok(HttpResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "application/json".to_string())],
                body: b"{}".to_vec(),
            })
        })
    });
    let target = GiteaTarget {
        base_url: "http://gitea.test".to_string(),
        project: "owner/name".to_string(),
        token: Some("t".to_string()),
    };
    gitea_json(
        &target,
        "/probe",
        None,
        &transport,
        &GiteaCallOptions::with_flow_id("flow"),
    )
    .await
    .expect("json");
    let requests = seen.lock().expect("requests");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].url, "http://gitea.test/api/v1/probe");
    assert_eq!(requests[0].timeout_ms, Some(GITEA_REQUEST_TIMEOUT_MS));
    assert_eq!(
        requests[0]
            .headers
            .iter()
            .find(|(name, _)| name == "X-Flow-ID")
            .map(|(_, value)| value.as_str()),
        Some("flow")
    );
    assert_eq!(
        requests[0]
            .headers
            .iter()
            .find(|(name, _)| name == "Authorization")
            .map(|(_, value)| value.as_str()),
        Some("token t")
    );
}

#[tokio::test]
async fn gitea_transport_failures_name_the_request_and_stay_transient() {
    let target = GiteaTarget {
        base_url: "http://gitea.test".to_string(),
        project: "owner/name".to_string(),
        token: Some("t".to_string()),
    };
    let timed_out: Transport = Arc::new(|_| Box::pin(async { Err(HttpError::Timeout) }));
    let error = gitea_json(
        &target,
        "/repos/owner/name/issues",
        None,
        &timed_out,
        &GiteaCallOptions::default(),
    )
    .await
    .expect_err("timeout");
    assert_eq!(error.status, None);
    assert_eq!(
        error.message,
        "GET /repos/owner/name/issues failed: the request timed out after 30000 ms"
    );
    // The page publishes this reason, so it must still classify as a transport
    // failure the shared retry schedule retries rather than a permanent one.
    assert_eq!(
        classify_forge_read_failure(&error.message),
        ForgeReadFailureKind::Transient
    );

    let unreachable: Transport = Arc::new(|_| {
        Box::pin(async {
            Err(HttpError::Unreachable(
                "error sending request for url (http://gitea.test/api/v1/x)".to_string(),
            ))
        })
    });
    let error = gitea_json(
        &target,
        "/repos/owner/name/x",
        None,
        &unreachable,
        &GiteaCallOptions::default(),
    )
    .await
    .expect_err("unreachable");
    assert_eq!(
        error.message,
        "GET /repos/owner/name/x failed: error sending request for url \
         (http://gitea.test/api/v1/x)"
    );
}

/// A read that ran out of time is latency, not a fault: its requests were still
/// in flight, and a periodic read must keep its last rows and read again on its
/// normal cadence instead of raising the error notification that files a board
/// issue.
#[test]
fn a_read_that_ran_out_of_time_is_latency_rather_than_a_fault() {
    assert!(is_forge_read_latency(
        "the forge read did not finish within 30000 ms"
    ));
    assert!(is_forge_read_latency(
        "GET /repos/owner/name/issues failed: the request timed out after 30000 ms"
    ));
    assert!(!is_forge_read_latency(
        "GET /repos/owner/name/issues failed: error sending request for url \
         (http://gitea.test/api/v1/x)"
    ));
    assert!(!is_forge_read_latency(
        "GET /repos/owner/name/issues failed: HTTP 500 internal server error"
    ));
    assert!(!is_forge_read_latency("bad credentials"));
}

/// Only a transient diagnostic that ran out of time is latency a periodic read
/// tolerates: a refusal the forge answered still spends the retry schedule and
/// is reported, even when its text also names a timeout.
#[test]
fn a_refusal_is_not_latency_even_when_its_text_names_a_timeout() {
    assert!(is_forge_read_stall(
        "the forge read did not finish within 30000 ms"
    ));
    assert!(is_forge_read_stall(
        "GET /repos/owner/name/issues failed: the request timed out after 30000 ms"
    ));
    assert!(!is_forge_read_stall(
        "GET /repos/owner/name/issues failed (HTTP 401): bad credentials, request timed out"
    ));
    assert!(!is_forge_read_stall(
        "GET /repos/owner/name/issues failed (HTTP 500): internal server error"
    ));
}

/// A read the forge could not answer — a `5xx`, a reset connection, or nothing
/// at all — is an unavailable forge, not a refused read. The cycle defers on it
/// instead of raising the error notification that files a board issue, while a
/// `4xx` refusal the forge actually answered still fails.
#[test]
fn a_read_the_forge_could_not_answer_is_an_outage_rather_than_a_refusal() {
    assert!(is_forge_read_outage(
        "GET /repos/owner/name/issues?state=open&type=issues&limit=50&page=1 failed (HTTP 500): \
         {\"message\":\"\",\"url\":\"http://gitea.test/api/swagger\"}"
    ));
    assert!(is_forge_read_outage(
        "GET /repos/owner/name/issues failed: the request timed out after 30000 ms"
    ));
    assert!(is_forge_read_outage(
        "GET /repos/owner/name/issues failed: error sending request for url \
         (http://gitea.test/api/v1/x)"
    ));
    assert!(!is_forge_read_outage(
        "GET /repos/owner/name/issues failed (HTTP 401): invalid username, password or token"
    ));
    assert!(!is_forge_read_outage(
        "GET /repos/owner/name/issues/404 failed (HTTP 404): not found"
    ));
    assert!(!is_forge_read_outage(
        "GET /repos/owner/name/issues failed (HTTP 429): Too Many Requests"
    ));
}

#[tokio::test]
async fn gitea_rest_uses_the_contract_paths_headers_and_bodies() {
    let server = StubServer::start(|request| {
        let path = request.path.as_str();
        match (request.method.as_str(), path) {
            ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                "full_name": "owner/name",
                "private": false,
                "permissions": {"pull": true, "push": true, "admin": false},
            })),
            ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
            ("GET", "/api/v1/repos/owner/name/issues") => {
                // A page shorter than the requested size is the last page, so
                // one answer ends the walk.
                if request.query.contains("page=1") {
                    json_response(json!([
                        issue_value(1, "One", "open"),
                        issue_value(2, "Two", "open")
                    ]))
                } else {
                    json_response(json!([]))
                }
            }
            ("GET", "/api/v1/repos/owner/name/issues/7") => {
                json_response(issue_value(7, "Seven", "closed"))
            }
            ("GET", "/api/v1/repos/owner/name/issues/404") => StubResponse {
                status: 404,
                headers: vec![("content-type".to_string(), "application/json".to_string())],
                body: json!({"message": "not found"}).to_string(),
            },
            ("POST", "/api/v1/repos/owner/name/issues") => {
                json_response(issue_value(11, "Created", "open"))
            }
            ("PATCH", "/api/v1/repos/owner/name/issues/7") => {
                json_response(issue_value(7, "Seven", "closed"))
            }
            ("POST", "/api/v1/repos/owner/name/issues/7/labels") => json_response(json!({})),
            ("DELETE", "/api/v1/repos/owner/name/issues/7/labels/3") => json_response(json!({})),
            ("GET", "/api/v1/repos/owner/name/labels") => {
                if request.query.contains("page=1") {
                    json_response(json!([{"id": 3, "name": "processing"}]))
                } else {
                    json_response(json!([]))
                }
            }
            ("POST", "/api/v1/repos/owner/name/labels") => {
                json_response(json!({"id": 12, "name": "new"}))
            }
            ("GET", "/api/v1/repos/owner/name/pulls/9") => json_response(json!({
                "number": 9,
                "html_url": "https://gitea.test/owner/name/pulls/9",
                "state": "open",
                "merged": false,
                "merged_at": null,
                "title": "WIP: Ready",
            })),
            ("PATCH", "/api/v1/repos/owner/name/pulls/9") => json_response(json!({})),
            ("POST", "/api/v1/repos/owner/name/pulls/9/merge") => json_response(json!({})),
            ("GET", "/api/v1/repos/owner/name/pulls/10") => json_response(json!({
                "number": 10,
                "html_url": "https://gitea.test/owner/name/pulls/10",
                "state": "open",
                "merged": false,
                "merged_at": null,
                "title": "[wip] Ready",
            })),
            ("PATCH", "/api/v1/repos/owner/name/pulls/10") => json_response(json!({})),
            ("GET", "/api/v1/repos/owner/name/pulls/11") => json_response(json!({
                "number": 11,
                "html_url": "https://gitea.test/owner/name/pulls/11",
                "state": "open",
                "merged": false,
                "merged_at": null,
                "title": "WIP: wip: goal",
            })),
            ("PATCH", "/api/v1/repos/owner/name/pulls/11") => json_response(json!({})),
            ("GET", "/api/v1/repos/owner/name/bad") => text_response(200, "not json"),
            ("GET", "/api/v1/repos/owner/name/outage") => text_response(
                500,
                r#"{"message":"","url":"http://gitea.test/api/swagger"}"#,
            ),
            _ => text_response(500, "unexpected"),
        }
    })
    .await;
    let target = GiteaTarget {
        base_url: server.base.clone(),
        project: "owner/name".to_string(),
        token: Some("secret".to_string()),
    };
    let transport = default_transport(5_000);
    let options = GiteaCallOptions::default();

    let repository = gitea_repository(&target, &transport, &options)
        .await
        .expect("repo");
    assert_eq!(repository.full_name(), Some("owner/name"));
    assert!(!repository.private());
    let repo_request = server
        .find("GET", "/api/v1/repos/owner/name")
        .expect("repo request");
    assert_eq!(
        repo_request
            .headers
            .get("authorization")
            .map(String::as_str),
        Some("token secret")
    );
    assert_eq!(
        repo_request.headers.get("accept").map(String::as_str),
        Some("application/json")
    );

    assert_eq!(
        gitea_user(&target, &transport, &options)
            .await
            .expect("user"),
        "alice"
    );

    let issues = gitea_list_issues(&target, IssueQueryState::Open, &transport, &options)
        .await
        .expect("issues");
    assert_eq!(
        issues.iter().map(|issue| issue.number).collect::<Vec<_>>(),
        vec![1, 2]
    );
    let first_page = server
        .find("GET", "/api/v1/repos/owner/name/issues")
        .expect("issue page");
    assert_eq!(first_page.query, "state=open&type=issues&limit=50&page=1");

    let issue = gitea_issue(&target, 7, &transport, &options)
        .await
        .expect("issue");
    assert_eq!(issue.title, "Seven");
    assert_eq!(issue.state, IssueState::Closed);
    assert_eq!(
        issue.labels,
        vec!["processing".to_string(), "bug".to_string()]
    );
    assert_eq!(issue.closed_at.as_deref(), Some("2024-01-03T03:04:05Z"));

    let created = gitea_create_issue(
        &target,
        &CreateIssueInput {
            title: "T".to_string(),
            body: "B".to_string(),
            labels: Some(vec![3]),
        },
        &transport,
        &options,
    )
    .await
    .expect("create");
    assert_eq!(created.number, 11);
    let create_request = server
        .find("POST", "/api/v1/repos/owner/name/issues")
        .expect("create request");
    assert_eq!(
        create_request
            .headers
            .get("content-type")
            .map(String::as_str),
        Some("application/json")
    );
    assert_eq!(
        String::from_utf8(create_request.body).expect("utf8"),
        r#"{"title":"T","body":"B","labels":[3]}"#
    );

    let closed = gitea_close_issue(&target, 7, &transport, &options)
        .await
        .expect("close")
        .expect("the close answers with the closed issue");
    assert_eq!(closed.state, IssueState::Closed);
    let close_request = server
        .find("PATCH", "/api/v1/repos/owner/name/issues/7")
        .expect("close request");
    assert_eq!(
        String::from_utf8(close_request.body).expect("utf8"),
        r#"{"state":"closed"}"#
    );

    gitea_add_issue_label(&target, 7, 3, &transport, &options)
        .await
        .expect("add label");
    let add = server
        .find("POST", "/api/v1/repos/owner/name/issues/7/labels")
        .expect("add label request");
    assert_eq!(
        String::from_utf8(add.body).expect("utf8"),
        r#"{"labels":[3]}"#
    );

    let flow = GiteaCallOptions::with_flow_id("flow-1");
    gitea_add_issue_label(&target, 7, 3, &transport, &flow)
        .await
        .expect("add label with flow id");
    let flowed = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name/issues/7/labels")
        .next_back()
        .expect("flowed request");
    assert_eq!(
        flowed.headers.get("x-flow-id").map(String::as_str),
        Some("flow-1")
    );

    gitea_remove_issue_label(&target, 7, 3, &transport, &options)
        .await
        .expect("remove label");
    let remove = server
        .find("DELETE", "/api/v1/repos/owner/name/issues/7/labels/3")
        .expect("remove label request");
    assert!(remove.body.is_empty());

    assert_eq!(
        gitea_ensure_label(
            &target,
            &target,
            "processing",
            "color",
            "description",
            &transport,
            &options
        )
        .await
        .expect("existing label"),
        3
    );
    assert!(server
        .find("POST", "/api/v1/repos/owner/name/labels")
        .is_none());
    assert_eq!(
        gitea_ensure_label(
            &target,
            &target,
            "new",
            "color",
            "description",
            &transport,
            &options
        )
        .await
        .expect("created label"),
        12
    );
    let label_create = server
        .find("POST", "/api/v1/repos/owner/name/labels")
        .expect("label create");
    assert_eq!(
        String::from_utf8(label_create.body).expect("utf8"),
        r#"{"name":"new","color":"color","description":"description"}"#
    );

    let pull = gitea_pull(&target, 9, &transport, &options)
        .await
        .expect("pull");
    assert_eq!(pull.state, PullState::Open);
    assert!(pull.draft);
    assert_eq!(pull.title, "WIP: Ready");
    gitea_merge_pull(&target, 9, &transport, &options)
        .await
        .expect("merge");
    let merge = server
        .find("POST", "/api/v1/repos/owner/name/pulls/9/merge")
        .expect("merge request");
    assert_eq!(
        String::from_utf8(merge.body).expect("utf8"),
        r#"{"Do":"merge"}"#
    );
    gitea_ready_pull(&target, 9, &transport, &options)
        .await
        .expect("ready");
    let edit = server
        .find("PATCH", "/api/v1/repos/owner/name/pulls/9")
        .expect("ready request");
    assert_eq!(
        String::from_utf8(edit.body).expect("utf8"),
        r#"{"title":"Ready"}"#
    );

    let bracketed = gitea_pull(&target, 10, &transport, &options)
        .await
        .expect("bracketed draft pull");
    assert!(bracketed.draft);
    gitea_ready_pull(&target, 10, &transport, &options)
        .await
        .expect("ready bracketed");
    let bracketed_edit = server
        .find("PATCH", "/api/v1/repos/owner/name/pulls/10")
        .expect("bracketed ready request");
    assert_eq!(
        String::from_utf8(bracketed_edit.body).expect("utf8"),
        r#"{"title":"Ready"}"#
    );

    // A goal whose own text starts with a marker: Devboard prepended its own,
    // so Mark ready strips both or Gitea keeps the pull request a draft.
    let doubled = gitea_pull(&target, 11, &transport, &options)
        .await
        .expect("doubled draft pull");
    assert!(doubled.draft);
    gitea_ready_pull(&target, 11, &transport, &options)
        .await
        .expect("ready doubled");
    let doubled_edit = server
        .find("PATCH", "/api/v1/repos/owner/name/pulls/11")
        .expect("doubled ready request");
    assert_eq!(
        String::from_utf8(doubled_edit.body).expect("utf8"),
        r#"{"title":"goal"}"#
    );

    let missing = gitea_issue(&target, 404, &transport, &options)
        .await
        .expect_err("missing");
    assert_eq!(missing.status, Some(404));
    assert_eq!(
        missing.message,
        "GET /repos/owner/name/issues/404 failed (HTTP 404): not found"
    );

    let bad = gitea_json(&target, "/repos/owner/name/bad", None, &transport, &options)
        .await
        .expect_err("invalid json");
    assert_eq!(
        bad.message,
        "GET /repos/owner/name/bad returned invalid JSON: not json"
    );

    // A Gitea internal failure answers `{"message":"",...}`: the diagnostic must
    // not end at its colon with the fault unnamed.
    let outage = gitea_json(
        &target,
        "/repos/owner/name/outage",
        None,
        &transport,
        &options,
    )
    .await
    .expect_err("a forge failure");
    assert_eq!(outage.status, Some(500));
    assert_eq!(
        outage.message,
        "GET /repos/owner/name/outage failed (HTTP 500): \
         {\"message\":\"\",\"url\":\"http://gitea.test/api/swagger\"}"
    );
}

#[test]
fn gitea_origin_and_issue_urls_fold_loopback_aliases() {
    let target = GiteaTarget {
        base_url: "http://localhost:3000".to_string(),
        project: "owner/name".to_string(),
        token: None,
    };
    assert_eq!(
        gitea_origin("http://127.0.0.1:3000/"),
        Some("http://loopback:3000".to_string())
    );
    assert_eq!(
        gitea_issue_number(&target, "http://127.0.0.1:3000/owner/name/issues/5"),
        Some(5)
    );
    assert_eq!(
        gitea_issue_number(&target, "https://127.0.0.1:3000/owner/name/issues/5"),
        None
    );
    assert_eq!(
        gitea_issue_number(&target, "http://localhost:3000/other/name/issues/5"),
        None
    );
    assert_eq!(
        gitea_issue_number(&target, "http://localhost:3000/owner/name/issues/5/"),
        Some(5)
    );
    assert_eq!(issue_number_from_url("https://host/x/issues/0"), None);
    assert_eq!(issue_number_from_url("https://host/x/pull/5"), None);
}

// ---------------------------------------------------------------------------
// Credentials

#[tokio::test]
async fn gitea_auth_resolves_through_the_api_and_refuses_with_the_contract_text() {
    let server = StubServer::start(|request| match request.path.as_str() {
        "/api/v1/repos/owner/name" => json_response(json!({
            "permissions": {"pull": true, "push": false, "admin": false},
        })),
        "/api/v1/user" => json_response(json!({"login": "alice"})),
        _ => text_response(500, "unexpected"),
    })
    .await;
    let exec = default_exec();
    let mut options =
        ResolveOptions::new(Forge::Gitea, "localhost", "owner/name", temp_dir("auth"));
    options.env = environment(&[("GITEA_TOKEN", "secret")]);
    options.base_url = Some(server.base.clone());
    options.gitea_transport = Some(default_transport(5_000));

    // A public repository is read anonymously even when a credential is
    // configured: the anonymous view answers, so the read presents no token.
    let auth = resolve_forge_auth(&exec, &options)
        .await
        .into_result()
        .expect("resolved auth");
    assert_eq!(auth.login, "anonymous");
    assert_eq!(auth.token, None);
    assert_eq!(auth.source, "public repository");
    assert_eq!(auth.permission, Permission::Pull);
    assert!(!auth.can_write);
    assert_eq!(auth.base_url.as_deref(), Some(server.base.as_str()));
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|request| request.path == "/api/v1/repos/owner/name")
            .count(),
        1,
        "the anonymous view is the read"
    );
    assert!(!server
        .requests()
        .iter()
        .any(|request| request.headers.contains_key("authorization")));

    let mut write = options.clone();
    write.required = RequiredAccess::Write;
    let refused = resolve_forge_auth(&exec, &write)
        .await
        .into_result()
        .expect_err("write refusal");
    assert_eq!(
        refused.error,
        format!(
            "the Gitea account alice cannot write to owner/name on {}",
            server.base
        )
    );

    let mut anonymous = options.clone();
    anonymous.env = environment(&[]);
    let public = resolve_forge_auth(&exec, &anonymous)
        .await
        .into_result()
        .expect("anonymous read");
    assert_eq!(public.login, "anonymous");
    assert_eq!(public.source, "public repository");
    assert_eq!(public.token, None);

    anonymous.required = RequiredAccess::Write;
    let refused = resolve_forge_auth(&exec, &anonymous)
        .await
        .into_result()
        .expect_err("anonymous write");
    assert_eq!(
        refused.error,
        format!(
            "no Gitea credential is configured for owner/name on {}; writing needs GITEA_TOKEN",
            server.base
        )
    );

    let mut missing = options.clone();
    missing.base_url = None;
    missing.env = environment(&[]);
    let refused = resolve_forge_auth(&exec, &missing)
        .await
        .into_result()
        .expect_err("missing address");
    assert_eq!(
        refused.error,
        "no Gitea address is configured for localhost; set DEVBOARD_GITEA_URL"
    );
}

#[tokio::test]
async fn a_refused_credential_resolves_a_public_repository_anonymously() {
    let server = StubServer::start(|request| {
        if request.headers.contains_key("authorization") {
            return text_response(401, r#"{"message":"invalid username, password or token"}"#);
        }
        match request.path.as_str() {
            "/api/v1/repos/owner/name" => json_response(json!({
                "permissions": {"pull": true, "push": false, "admin": false},
            })),
            _ => text_response(500, "unexpected anonymous request"),
        }
    })
    .await;
    let exec = default_exec();
    let mut options = ResolveOptions::new(
        Forge::Gitea,
        "localhost",
        "owner/name",
        temp_dir("auth-refused"),
    );
    options.env = environment(&[("GITEA_TOKEN", "secret")]);
    options.base_url = Some(server.base.clone());
    options.gitea_transport = Some(default_transport(5_000));

    // The anonymous view answers the read, so the refused credential is never
    // presented and the account probe never runs.
    let auth = resolve_forge_auth(&exec, &options)
        .await
        .into_result()
        .expect("the public view resolves");
    assert_eq!(auth.login, "anonymous");
    assert_eq!(auth.token, None);
    assert_eq!(auth.source, "public repository");
    assert_eq!(auth.permission, Permission::Pull);
    assert!(!auth.can_write);
    let probes: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name")
        .collect();
    assert_eq!(probes.len(), 1);
    assert!(!probes[0].headers.contains_key("authorization"));
    assert!(!server
        .requests()
        .iter()
        .any(|request| request.path == "/api/v1/user"));

    // A write has no anonymous form: the refusal is named, never a missing
    // credential, because one was configured and the forge refused it.
    options.required = RequiredAccess::Write;
    let refused = resolve_forge_auth(&exec, &options)
        .await
        .into_result()
        .expect_err("write refusal");
    assert_eq!(
        refused.error,
        format!(
            "the Gitea credential was refused for owner/name on {}: GET /repos/owner/name failed (HTTP 401): invalid username, password or token; writing needs a token the forge accepts",
            server.base
        )
    );
}

#[tokio::test]
async fn a_refused_account_probe_resolves_a_public_repository_anonymously() {
    let server = StubServer::start(|request| match request.path.as_str() {
        // The repository view answers the credential and the public view
        // alike, while the same credential is refused at the account probe:
        // what a token sees while Gitea's access-token store cannot answer.
        "/api/v1/repos/owner/name" => json_response(json!({
            "permissions": {"pull": true, "push": false, "admin": false},
        })),
        "/api/v1/user" => {
            text_response(401, r#"{"message":"invalid username, password or token"}"#)
        }
        _ => text_response(500, "unexpected"),
    })
    .await;
    let exec = default_exec();
    let mut options = ResolveOptions::new(
        Forge::Gitea,
        "localhost",
        "owner/name",
        temp_dir("auth-refused-account"),
    );
    options.env = environment(&[("GITEA_TOKEN", "secret")]);
    options.base_url = Some(server.base.clone());
    options.gitea_transport = Some(default_transport(5_000));

    // A read resolves from the anonymous view alone, so no credential — and
    // therefore no refused account probe — takes part in it.
    let auth = resolve_forge_auth(&exec, &options)
        .await
        .into_result()
        .expect("the public view resolves");
    assert_eq!(auth.login, "anonymous");
    assert_eq!(auth.token, None);
    assert_eq!(auth.source, "public repository");
    assert_eq!(auth.permission, Permission::Pull);
    assert!(!auth.can_write);
    let probes: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name")
        .collect();
    assert_eq!(probes.len(), 1, "one anonymous read");
    assert!(!probes[0].headers.contains_key("authorization"));
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|request| request.path == "/api/v1/user")
            .count(),
        0,
        "a read never probes the account"
    );

    // A write has no anonymous form: the account refusal is named.
    options.required = RequiredAccess::Write;
    let refused = resolve_forge_auth(&exec, &options)
        .await
        .into_result()
        .expect_err("write refusal");
    assert_eq!(
        refused.error,
        format!(
            "the Gitea credential was refused for owner/name on {}: GET /user failed (HTTP 401): invalid username, password or token; writing needs a token the forge accepts",
            server.base
        )
    );
}

/// One repository document with the requested permissions.
fn repository_document(permissions: Value) -> Value {
    json!({"full_name": "owner/name", "private": false, "permissions": permissions})
}

fn pull_permissions() -> Value {
    json!({"pull": true, "push": false, "admin": false})
}

#[tokio::test]
async fn public_reads_present_no_credential_and_every_write_presents_it() {
    let server =
        StubServer::start(
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => {
                    json_response(repository_document(pull_permissions()))
                }
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => json_response(json!([])),
                ("GET", "/api/v1/repos/owner/name/issues/1") => {
                    json_response(issue_value(1, "One", "open"))
                }
                ("GET", "/api/v1/repos/owner/name/issues/1/timeline") => json_response(json!([])),
                ("GET", "/api/v1/repos/owner/name/issues/1/comments") => json_response(json!([])),
                ("GET", "/api/v1/repos/owner/name/labels") => {
                    json_response(json!([{"id": 7, "name": "bug"}]))
                }
                ("GET", "/api/v1/repos/owner/name/releases") => json_response(json!([])),
                ("GET", "/api/v1/repos/owner/name/releases/latest") => json_response(json!({
                    "tag_name": "v9.9.9",
                    "draft": false,
                    "published_at": "2026-01-01T00:00:00Z",
                })),
                ("POST", "/api/v1/repos/owner/name/issues") => {
                    json_response(issue_value(2, "Two", "open"))
                }
                ("PATCH", "/api/v1/repos/owner/name/issues/1") => {
                    json_response(issue_value(1, "One", "closed"))
                }
                ("POST", "/api/v1/repos/owner/name/labels") => {
                    json_response(json!({"id": 8, "name": "goal"}))
                }
                ("POST", "/api/v1/repos/owner/name/issues/1/labels") => json_response(json!([])),
                ("POST", "/api/v1/repos/owner/name/releases") => json_response(json!({
                    "tag_name": "v1.0.0",
                    "published_at": "2026-01-01T00:00:00Z",
                })),
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let transport = default_transport(5_000);
    let options = GiteaCallOptions::default();
    let environment = environment(&[
        ("GITEA_TOKEN", "secret"),
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
    ]);
    let mut resolve = ResolveOptions::new(
        Forge::Gitea,
        "localhost",
        "owner/name",
        temp_dir("public-read"),
    );
    resolve.env = environment.clone();
    resolve.base_url = Some(server.base.clone());
    resolve.gitea_transport = Some(transport.clone());
    let auth = resolve_forge_auth(&default_exec(), &resolve)
        .await
        .into_result()
        .expect("a public read resolves");
    assert_eq!(auth.login, "anonymous");
    assert_eq!(auth.token, None);

    let read_target = GiteaTarget {
        base_url: server.base.clone(),
        project: "owner/name".to_string(),
        token: auth.token.clone(),
    };
    let write_target = GiteaTarget {
        base_url: server.base.clone(),
        project: "owner/name".to_string(),
        token: Some("secret".to_string()),
    };
    gitea_list_issues(&read_target, IssueQueryState::All, &transport, &options)
        .await
        .expect("list issues");
    gitea_list_labelled_issues(
        &read_target,
        IssueQueryState::All,
        "bug",
        &transport,
        &options,
    )
    .await
    .expect("list labelled");
    gitea_issue(&read_target, 1, &transport, &options)
        .await
        .expect("one issue");
    gitea_closing_commits(&read_target, 1, &transport, &options)
        .await
        .expect("timeline");
    gitea_labels(&read_target, &transport, &options)
        .await
        .expect("labels");
    gitea_list_releases(&read_target, &transport, &options)
        .await
        .expect("releases");
    gitea_latest_release(&read_target, &transport, &options)
        .await
        .expect("latest release");
    // The tracker reads resolve their own target and stay anonymous too.
    let tracker = TrackerOptions {
        forge: Forge::Gitea,
        repository: "owner/name".to_string(),
        etag: None,
        run: None,
        environment: environment.clone(),
        timeout_ms: None,
        base_url: Some(server.base.clone()),
        transport: Some(transport.clone()),
    };
    match poll_open_issues(&tracker).await {
        PollResult::Issues { .. } => {}
        other => panic!("the tracker read failed: {other:?}"),
    }
    match fetch_issue_state(&tracker, 1).await {
        IssueStateResult::State(IssueState::Open) => {}
        other => panic!("the issue state read failed: {other:?}"),
    }
    let reads: Vec<RecordedRequest> = server.requests();
    let sent_credentials: Vec<RecordedRequest> = reads
        .iter()
        .filter(|request| request.headers.contains_key("authorization"))
        .cloned()
        .collect();
    assert!(
        sent_credentials.is_empty(),
        "a read presented a credential: {sent_credentials:?}"
    );

    gitea_create_issue(
        &write_target,
        &CreateIssueInput {
            title: "Two".to_string(),
            body: String::new(),
            labels: None,
        },
        &transport,
        &options,
    )
    .await
    .expect("create issue");
    let closed = gitea_close_issue(&write_target, 1, &transport, &options)
        .await
        .expect("close issue")
        .expect("the close answers with the closed issue");
    assert_eq!(closed.number, 1);
    assert_eq!(closed.state, IssueState::Closed);
    gitea_create_label(&write_target, "goal", "1d76db", "", &transport, &options)
        .await
        .expect("create label");
    gitea_add_issue_label(&write_target, 1, 7, &transport, &options)
        .await
        .expect("add label");
    gitea_create_release(
        &write_target,
        &CreateReleaseInput {
            tag: "v1.0.0".to_string(),
            title: "v1.0.0".to_string(),
            notes: String::new(),
            target_commitish: None,
        },
        &transport,
        &options,
    )
    .await
    .expect("create release");
    let writes: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.method != "GET")
        .collect();
    assert_eq!(writes.len(), 5);
    for write in &writes {
        assert_eq!(
            write.headers.get("authorization").map(String::as_str),
            Some("token secret"),
            "{} {} presented no credential",
            write.method,
            write.path
        );
    }
}

#[tokio::test]
async fn a_private_repository_resolves_the_token_and_reads_with_it() {
    let server = StubServer::start(|request| {
        let authorized = request.headers.contains_key("authorization");
        match request.path.as_str() {
            "/api/v1/repos/owner/name" => {
                if authorized {
                    json_response(repository_document(pull_permissions()))
                } else {
                    text_response(401, r#"{"message":"no access"}"#)
                }
            }
            "/api/v1/user" => json_response(json!({"login": "alice"})),
            "/api/v1/repos/owner/name/issues" => {
                if authorized {
                    json_response(json!([]))
                } else {
                    text_response(401, r#"{"message":"no access"}"#)
                }
            }
            _ => text_response(500, "unexpected"),
        }
    })
    .await;
    let transport = default_transport(5_000);
    let mut resolve = ResolveOptions::new(
        Forge::Gitea,
        "localhost",
        "owner/name",
        temp_dir("private-read"),
    );
    resolve.env = environment(&[("GITEA_TOKEN", "secret")]);
    resolve.base_url = Some(server.base.clone());
    resolve.gitea_transport = Some(transport.clone());
    let auth = resolve_forge_auth(&default_exec(), &resolve)
        .await
        .into_result()
        .expect("a private read resolves the token");
    assert_eq!(auth.login, "alice");
    assert_eq!(auth.token.as_deref(), Some("secret"));
    assert_eq!(auth.source, "GITEA_TOKEN");

    let target = GiteaTarget {
        base_url: server.base.clone(),
        project: "owner/name".to_string(),
        token: auth.token.clone(),
    };
    gitea_list_issues(
        &target,
        IssueQueryState::Open,
        &transport,
        &GiteaCallOptions::default(),
    )
    .await
    .expect("the private read answers");

    let requests = server.requests();
    let repository_probes: Vec<&RecordedRequest> = requests
        .iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name")
        .collect();
    assert_eq!(repository_probes.len(), 2, "one anonymous, one credential");
    assert!(!repository_probes[0].headers.contains_key("authorization"));
    assert_eq!(
        repository_probes[1]
            .headers
            .get("authorization")
            .map(String::as_str),
        Some("token secret")
    );
    let reads: Vec<&RecordedRequest> = requests
        .iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name/issues")
        .collect();
    assert_eq!(reads.len(), 1, "no anonymous retry loop");
    assert_eq!(
        reads[0].headers.get("authorization").map(String::as_str),
        Some("token secret")
    );
}

#[test]
fn auth_environment_pins_the_selected_identity() {
    let base = environment(&[
        ("GH_TOKEN", "ambient"),
        ("GITHUB_TOKEN", "ambient"),
        ("NO_COLOR", ""),
    ]);
    let github = ResolvedAuth {
        forge: Forge::GitHub,
        host: "github.com".to_string(),
        project: "owner/name".to_string(),
        login: "alice".to_string(),
        token: Some("selected".to_string()),
        source: "gh account".to_string(),
        base_url: None,
        active: true,
        permission: Permission::Push,
        can_write: true,
    };
    let environment = auth_environment(&github, &base).expect("github env");
    assert_eq!(
        environment.get("GH_TOKEN").map(String::as_str),
        Some("selected")
    );
    assert_eq!(environment.get("GITHUB_TOKEN"), None);
    assert_eq!(
        environment.get("GH_HOST").map(String::as_str),
        Some("github.com")
    );
    assert_eq!(
        environment.get("GH_PROMPT_DISABLED").map(String::as_str),
        Some("1")
    );

    let gitlab = ResolvedAuth {
        forge: Forge::GitLab,
        host: "gitlab.test".to_string(),
        token: Some("gl".to_string()),
        ..github.clone()
    };
    let environment = auth_environment(&gitlab, &base).expect("gitlab env");
    assert_eq!(
        environment.get("GITLAB_TOKEN").map(String::as_str),
        Some("gl")
    );
    assert_eq!(
        environment.get("GITLAB_HOST").map(String::as_str),
        Some("gitlab.test")
    );

    let gitea = ResolvedAuth {
        forge: Forge::Gitea,
        host: "localhost".to_string(),
        token: Some("g".to_string()),
        base_url: Some("https://gitea.test".to_string()),
        ..github.clone()
    };
    let environment = auth_environment(&gitea, &base).expect("gitea env");
    assert_eq!(
        environment.get("GITEA_TOKEN").map(String::as_str),
        Some("g")
    );
    assert_eq!(
        environment.get("DEVBOARD_GITEA_URL").map(String::as_str),
        Some("https://gitea.test")
    );

    let tokenless = ResolvedAuth {
        forge: Forge::GitHub,
        token: None,
        ..github
    };
    assert!(auth_environment(&tokenless, &base).is_err());
}

#[test]
fn a_gitea_identity_strips_every_other_forges_token() {
    let base = environment(&[
        ("GH_TOKEN", "ambient-gh"),
        ("GITHUB_TOKEN", "ambient-github"),
        ("GITLAB_TOKEN", "ambient-gitlab"),
        ("GITEA_TOKEN", "ambient-gitea"),
    ]);
    let gitea = ResolvedAuth {
        forge: Forge::Gitea,
        host: "localhost".to_string(),
        project: "owner/name".to_string(),
        login: "alice".to_string(),
        token: Some("selected".to_string()),
        source: "gitea account".to_string(),
        base_url: Some("https://gitea.test".to_string()),
        active: true,
        permission: Permission::Push,
        can_write: true,
    };
    let environment = auth_environment(&gitea, &base).expect("gitea env");
    assert_eq!(
        environment.get("GITEA_TOKEN").map(String::as_str),
        Some("selected")
    );
    for key in ["GH_TOKEN", "GITHUB_TOKEN", "GITLAB_TOKEN"] {
        assert_eq!(
            environment.get(key),
            None,
            "a Gitea child must not carry {key}"
        );
    }
}

/// Writes to `github.com` present the account that can write, not `gh`'s
/// active one: an active read-only or triage session must never decide the
/// release's identity, and a triage account cannot push a ref.
#[tokio::test]
async fn github_write_token_selects_the_account_that_can_write() {
    let exec: Exec = Arc::new(
        |_command: String, argv: Vec<String>, options: ExecOptions| {
            let program = argv.first().map(String::as_str).unwrap_or("");
            let stdout =
                if program == "auth" && argv.iter().any(|value| value == "status") {
                    json!({
                        "hosts": {
                            "github.com": [
                                {"login": "work", "active": true, "state": "success"},
                                {"login": "owner", "active": false, "state": "success"},
                            ],
                        },
                    })
                    .to_string()
                } else if program == "auth" {
                    if argv.iter().any(|value| value == "owner") {
                        "owner-token\n".to_string()
                    } else {
                        "work-token\n".to_string()
                    }
                } else {
                    // The permission read presents the candidate's own token.
                    match options.env.get("GH_TOKEN").map(String::as_str) {
                Some("owner-token") => {
                    r#"{"admin":false,"maintain":false,"push":true,"triage":false,"pull":true}"#
                        .to_string()
                }
                _ => r#"{"admin":false,"maintain":false,"push":false,"triage":true,"pull":true}"#
                    .to_string(),
            }
                };
            Box::pin(async move {
                ExecResult {
                    stdout,
                    stderr: String::new(),
                    code: 0,
                    killed: false,
                }
            }) as ExecFuture
        },
    );

    let token = github_write_token(&exec, &environment(&[]), Path::new("/repo"), "owner/name")
        .await
        .expect("the account with write access");
    assert_eq!(token, "owner-token");
}

/// An explicit environment token is the operator's identity: it wins without
/// a probe, so a host whose `gh` has no account still publishes with it.
#[tokio::test]
async fn github_write_token_presents_the_environment_token_without_a_probe() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let exec: Exec = Arc::new(move |_command: String, _argv: Vec<String>, _options| {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            ExecResult {
                stdout: String::new(),
                stderr: "unexpected probe".to_string(),
                code: 1,
                killed: false,
            }
        }) as ExecFuture
    });
    let token = github_write_token(
        &exec,
        &environment(&[("GH_TOKEN", "  operator-token  ")]),
        Path::new("/repo"),
        "owner/name",
    )
    .await
    .expect("the environment token");
    assert_eq!(token, "operator-token");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no probe decides it");
}

/// A failure names every account and the access each one had, so an operator
/// reads which session to replace instead of git's own permission line.
#[tokio::test]
async fn github_write_token_reports_every_account_it_rejected() {
    let exec: Exec = Arc::new(|_command: String, argv: Vec<String>, _options| {
        let stdout = if argv.first().map(String::as_str) == Some("auth")
            && argv.iter().any(|value| value == "status")
        {
            json!({
                "hosts": {
                    "github.com": [
                        {"login": "work", "active": true, "state": "success"},
                    ],
                },
            })
            .to_string()
        } else if argv.first().map(String::as_str) == Some("auth") {
            "work-token\n".to_string()
        } else {
            r#"{"admin":false,"maintain":false,"push":false,"triage":true,"pull":true}"#.to_string()
        };
        Box::pin(async move {
            ExecResult {
                stdout,
                stderr: String::new(),
                code: 0,
                killed: false,
            }
        }) as ExecFuture
    });

    let detail = github_write_token(&exec, &environment(&[]), Path::new("/repo"), "owner/name")
        .await
        .expect_err("a triage account cannot write");
    assert!(
        detail.contains("no authenticated GitHub account has write access to owner/name"),
        "{detail}"
    );
    assert!(
        detail.contains("work (gh account): triage access only"),
        "{detail}"
    );
    assert!(
        detail.contains("gh auth login --hostname github.com"),
        "{detail}"
    );
}

// ---------------------------------------------------------------------------
// Retry schedule

fn recording_sleep() -> (Sleep, Arc<Mutex<Vec<u64>>>) {
    let delays: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = delays.clone();
    let sleep: Sleep = Arc::new(move |millis| {
        seen.lock().expect("delays").push(millis);
        Box::pin(async {})
    });
    (sleep, delays)
}

#[tokio::test]
async fn read_retry_uses_the_documented_delays_and_stops_on_permanent_failures() {
    assert_eq!(FORGE_READ_RETRY_DELAYS_MS, [1_000, 2_000, 4_000, 8_000]);
    assert_eq!(FORGE_READ_MAX_ATTEMPTS, 5);
    assert_eq!(
        classify_forge_read_failure("HTTP 429 Too Many Requests"),
        ForgeReadFailureKind::RateLimit
    );
    assert_eq!(
        classify_forge_read_failure("bad credentials"),
        ForgeReadFailureKind::Permanent
    );
    assert_eq!(
        classify_forge_read_failure("connection refused"),
        ForgeReadFailureKind::Transient
    );
    assert_eq!(
        classify_forge_read_failure("something else"),
        ForgeReadFailureKind::Transient
    );

    let mut retry = ForgeReadRetry::new();
    assert_eq!(retry.record(ForgeReadFailureKind::Transient), Some(1_000));
    assert_eq!(retry.record(ForgeReadFailureKind::Transient), Some(2_000));
    assert_eq!(retry.record(ForgeReadFailureKind::Transient), Some(4_000));
    assert_eq!(retry.record(ForgeReadFailureKind::Transient), Some(8_000));
    assert_eq!(retry.record(ForgeReadFailureKind::Transient), None);
    assert_eq!(retry.failures(), 5);
    assert!(retry.exhausted());
    assert_eq!(retry.record(ForgeReadFailureKind::Transient), None);
    retry.succeed();
    assert!(!retry.exhausted());
    assert_eq!(retry.failures(), 0);

    let (sleep, delays) = recording_sleep();
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut retry = ForgeReadRetry::new();
    let counter = attempts.clone();
    let result = read_with_retry(&mut retry, &sleep, move || {
        let counter = counter.clone();
        async move {
            let attempt = counter.fetch_add(1, Ordering::SeqCst) + 1;
            if attempt < 3 {
                Err("connection reset".to_string())
            } else {
                Ok(attempt)
            }
        }
    })
    .await;
    assert_eq!(result, Ok(3));
    assert_eq!(*delays.lock().expect("delays"), vec![1_000, 2_000]);

    let (sleep, delays) = recording_sleep();
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut retry = ForgeReadRetry::new();
    let counter = attempts.clone();
    let result: Result<(), String> = read_with_retry(&mut retry, &sleep, move || {
        let counter = counter.clone();
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Err("the operation timed out".to_string())
        }
    })
    .await;
    assert!(result.is_err());
    assert_eq!(attempts.load(Ordering::SeqCst), 5);
    assert_eq!(
        *delays.lock().expect("delays"),
        vec![1_000, 2_000, 4_000, 8_000]
    );

    let (sleep, delays) = recording_sleep();
    let mut retry = ForgeReadRetry::new();
    let result: Result<(), String> = read_with_retry(&mut retry, &sleep, || async {
        Err("HTTP 401 unauthorized".to_string())
    })
    .await;
    assert_eq!(result, Err("HTTP 401 unauthorized".to_string()));
    assert!(delays.lock().expect("delays").is_empty());
}

/// Gitea answers this body when its authentication middleware could not read
/// the token, so one refusal is a forge fault rather than a verdict on the
/// credential and the read spends the shared retry schedule first.
#[tokio::test]
async fn a_gitea_refusal_is_retried_before_a_credential_failure_is_reported() {
    let refused = "GET /repos/owner/name/issues?state=all&type=issues&limit=50&page=1 failed \
                   (HTTP 401): invalid username, password or token";
    assert_eq!(
        classify_forge_read_failure(refused),
        ForgeReadFailureKind::Transient
    );
    // Every other forge keeps its 401 a credential verdict on the first try.
    assert_eq!(
        classify_forge_read_failure(
            "GET /repos/owner/name/issues failed (HTTP 401): Bad credentials"
        ),
        ForgeReadFailureKind::Permanent
    );
    assert_eq!(
        classify_forge_read_failure(
            "GET /api/v4/projects/1/issues failed (HTTP 401): Unauthorized"
        ),
        ForgeReadFailureKind::Permanent
    );

    let (sleep, delays) = recording_sleep();
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut retry = ForgeReadRetry::new();
    let counter = attempts.clone();
    let result = read_with_retry(&mut retry, &sleep, move || {
        let counter = counter.clone();
        async move {
            let attempt = counter.fetch_add(1, Ordering::SeqCst) + 1;
            if attempt == 1 {
                Err(refused.to_string())
            } else {
                Ok(attempt)
            }
        }
    })
    .await;
    assert_eq!(result, Ok(2));
    assert_eq!(*delays.lock().expect("delays"), vec![1_000]);

    // A refusal that never clears is still reported, with its own detail, once
    // the five attempts are spent.
    let (sleep, delays) = recording_sleep();
    let mut retry = ForgeReadRetry::new();
    let result: Result<(), String> =
        read_with_retry(&mut retry, &sleep, || async { Err(refused.to_string()) }).await;
    assert_eq!(result, Err(refused.to_string()));
    assert_eq!(
        *delays.lock().expect("delays"),
        vec![1_000, 2_000, 4_000, 8_000]
    );
}

// ---------------------------------------------------------------------------
// GitHub release reads and version resolution

fn gh_runner(
    requests: RecordedCommands,
    answer: impl Fn(&[String]) -> GitHubCommandOutcome + Send + Sync + 'static,
) -> GitHubCommandRunner {
    Arc::new(move |argv, environment| {
        requests
            .lock()
            .expect("requests")
            .push((argv.clone(), environment));
        let outcome = answer(&argv);
        Box::pin(async move { outcome })
    })
}

#[tokio::test]
async fn github_release_reads_use_the_exact_gh_commands() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let run = gh_runner(requests.clone(), |argv| {
        let endpoint = argv.get(1).map(String::as_str).unwrap_or("");
        if endpoint == "repos/owner/name/releases" {
            GitHubCommandOutcome {
                code: 0,
                stdout: concat!(
                    "{\"tag\":\"v1.2.0\",\"publishedAt\":\"2024-01-02T00:00:00Z\",\"draft\":false}\n",
                    "{\"tag\":\"v1.3.0\",\"publishedAt\":\"2024-02-02T00:00:00Z\",\"draft\":true}\n",
                    "{\"tag\":\"\",\"publishedAt\":\"2024-02-02T00:00:00Z\",\"draft\":false}\n"
                )
                .to_string(),
                stderr: String::new(),
            }
        } else if endpoint == "repos/owner/name/issues/5" {
            GitHubCommandOutcome {
                code: 0,
                stdout: "closed\t2024-01-01T00:00:00Z\t2024-01-03T00:00:00Z\n".to_string(),
                stderr: String::new(),
            }
        } else if endpoint == "repos/owner/name/issues/6" {
            GitHubCommandOutcome {
                code: 0,
                stdout: "pending\tnull\tnull\n".to_string(),
                stderr: String::new(),
            }
        } else if endpoint == "repos/owner/name/issues/7/timeline" {
            GitHubCommandOutcome {
                code: 0,
                stdout: "1111111111111111111111111111111111111111\n".to_string(),
                stderr: String::new(),
            }
        } else if endpoint == "repos/owner/name/commits/abcdef1" {
            GitHubCommandOutcome {
                code: 1,
                stdout: String::new(),
                stderr: "gh: Not Found (HTTP 404)\n".to_string(),
            }
        } else if endpoint == "repos/owner/name/commits/abc1234" {
            GitHubCommandOutcome {
                code: 1,
                stdout: String::new(),
                stderr: "gh: rate limit exceeded (HTTP 403)\n".to_string(),
            }
        } else {
            GitHubCommandOutcome {
                code: 1,
                stdout: String::new(),
                stderr: format!("unexpected {argv:?}"),
            }
        }
    });
    let repo = temp_dir("release-read");
    let reader = RepositoryGitHub::new(RepositoryGitHubOptions {
        repository: "owner/name".to_string(),
        repo_dir: repo,
        run,
        environment: environment(&[("GH_TOKEN", "token")]),
    });

    let releases = reader.list_releases().await.expect("releases");
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].tag, "v1.2.0");
    {
        let recorded = requests.lock().expect("requests");
        assert_eq!(
            recorded[0].0,
            vec![
                "api",
                "repos/owner/name/releases",
                "--paginate",
                "--jq",
                ".[] | {tag: .tag_name, publishedAt: .published_at, draft: .draft}",
            ]
        );
        assert_eq!(
            recorded[0].1.get("GH_TOKEN").map(String::as_str),
            Some("token")
        );
    }

    let times = reader.issue_times(5).await.expect("issue times");
    assert_eq!(times.state, IssueState::Closed);
    assert_eq!(times.created_at.as_deref(), Some("2024-01-01T00:00:00Z"));
    assert_eq!(times.closed_at.as_deref(), Some("2024-01-03T00:00:00Z"));
    let error = reader.issue_times(6).await.expect_err("unknown state");
    assert_eq!(error, "gh reported an unknown issue state for owner/name#6");

    let closing = reader.closing_commits(7).await.expect("closing commits");
    assert_eq!(
        closing,
        vec!["1111111111111111111111111111111111111111".to_string()]
    );

    assert_eq!(
        reader.resolve_commit("abcdef1").await.expect("missing"),
        None
    );
    let error = reader
        .resolve_commit("abc1234")
        .await
        .expect_err("rate limit");
    assert_eq!(error, "gh: rate limit exceeded (HTTP 403)");
    assert_eq!(
        reader.resolve_commit("not-a-sha").await.expect("invalid"),
        None
    );
}

struct FakeClient {
    closing: Vec<String>,
    landed: Vec<String>,
    resolved: HashMap<String, String>,
    tags: HashMap<String, Vec<String>>,
}

impl ClosingCommitClient for FakeClient {
    fn closing_commit(&self, _issue_number: i64) -> ClientFuture<'_, Option<String>> {
        let value = self.closing.first().cloned();
        Box::pin(async move { Ok(value) })
    }

    fn closing_commits(&self, _issue_number: i64) -> ClientFuture<'_, Vec<String>> {
        let value = self.closing.clone();
        Box::pin(async move { Ok(value) })
    }

    fn landed_commits(&self, _issue_number: i64) -> Vec<String> {
        self.landed.clone()
    }

    fn resolve_commit(&self, short: String) -> ClientFuture<'_, Option<String>> {
        let value = self.resolved.get(&short).cloned();
        Box::pin(async move { Ok(value) })
    }

    fn containing_release_tags(
        &self,
        commit: String,
        _releases: Vec<GitHubRelease>,
    ) -> ClientFuture<'_, Vec<String>> {
        let value = self.tags.get(&commit).cloned().unwrap_or_default();
        Box::pin(async move { Ok(value) })
    }
}

fn release(tag: &str, published_at: &str) -> GitHubRelease {
    GitHubRelease {
        tag: tag.to_string(),
        published_at: published_at.to_string(),
    }
}

#[tokio::test]
async fn release_resolution_reports_the_exact_shipped_version() {
    let releases = vec![
        release("v1.0.0", "2024-01-01T00:00:00Z"),
        release("v1.1.0", "2024-01-10T00:00:00Z"),
        release("v1.2.0", "2024-01-10T00:00:00Z"),
    ];
    assert_eq!(
        earliest_release(&releases, &["v1.2.0".to_string(), "v1.1.0".to_string()]),
        Some("v1.1.0".to_string())
    );
    assert_eq!(
        release_at_close(
            &releases,
            Some("2023-12-01T00:00:00Z"),
            Some("2024-01-11T00:00:00Z")
        ),
        Some("v1.2.0".to_string())
    );
    assert_eq!(release_at_close(&releases, None, None), None);

    let full = "2222222222222222222222222222222222222222".to_string();
    let client = FakeClient {
        closing: vec![full.clone()],
        landed: Vec::new(),
        resolved: HashMap::from([(full.clone(), full.clone())]),
        tags: HashMap::from([(full.clone(), vec!["v1.1.0".to_string()])]),
    };
    let resolution = resolve_shipped_version(
        &ClosingCommitIssue {
            number: 5,
            state: IssueState::Closed,
            created_at: Some("2024-01-01T00:00:00Z".to_string()),
            closed_at: Some("2024-01-11T00:00:00Z".to_string()),
        },
        &client,
        &releases,
    )
    .await;
    assert_eq!(
        resolution,
        VersionResolution {
            version: Some("v1.1.0".to_string()),
            error: None,
            inferred: false,
        }
    );

    let unresolved = FakeClient {
        closing: Vec::new(),
        landed: Vec::new(),
        resolved: HashMap::new(),
        tags: HashMap::new(),
    };
    let resolution = resolve_shipped_version(
        &ClosingCommitIssue {
            number: 6,
            state: IssueState::Closed,
            created_at: Some("2024-01-01T00:00:00Z".to_string()),
            closed_at: Some("2024-01-11T00:00:00Z".to_string()),
        },
        &unresolved,
        &releases,
    )
    .await;
    assert_eq!(
        resolution,
        VersionResolution {
            version: Some("v1.2.0".to_string()),
            error: None,
            inferred: true,
        }
    );

    let open = resolve_shipped_version(
        &ClosingCommitIssue {
            number: 7,
            state: IssueState::Open,
            created_at: None,
            closed_at: None,
        },
        &unresolved,
        &releases,
    )
    .await;
    assert_eq!(
        open,
        VersionResolution {
            version: None,
            error: None,
            inferred: false,
        }
    );

    let landed_client = FakeClient {
        closing: Vec::new(),
        landed: vec!["3333333333333333333333333333333333333333".to_string()],
        resolved: HashMap::from([(
            "3333333333333333333333333333333333333333".to_string(),
            "3333333333333333333333333333333333333333".to_string(),
        )]),
        tags: HashMap::from([(
            "3333333333333333333333333333333333333333".to_string(),
            vec!["v1.0.0".to_string()],
        )]),
    };
    let resolution = resolve_shipped_version(
        &ClosingCommitIssue {
            number: 8,
            state: IssueState::Closed,
            created_at: Some("2023-01-01T00:00:00Z".to_string()),
            closed_at: Some("2024-01-11T00:00:00Z".to_string()),
        },
        &landed_client,
        &releases,
    )
    .await;
    assert_eq!(resolution.version.as_deref(), Some("v1.0.0"));
    assert!(!resolution.inferred);
}

// ---------------------------------------------------------------------------
// Tracker polling

fn poll_runner(
    stdout: String,
    stderr: String,
    code: i32,
    seen: Arc<Mutex<Vec<Vec<String>>>>,
) -> ForgeRunner {
    Arc::new(move |argv, _stdin, _environment| {
        seen.lock().expect("argv").push(argv);
        let stdout = stdout.clone();
        let stderr = stderr.clone();
        Box::pin(async move {
            Ok(ForgeCommandOutcome {
                code,
                stdout,
                stderr,
            })
        })
    })
}

#[tokio::test]
async fn tracker_poll_handles_conditional_and_rate_limited_answers() {
    let issue_line = json!({
        "number": 4,
        "title": "Four",
        "body": "body",
        "url": "https://github.com/owner/name/issues/4",
        "createdAt": "2024-01-02T00:00:00Z",
        "labels": ["processing"],
    })
    .to_string();
    let stdout =
        format!("HTTP/2.0 200 OK\ncontent-type: application/json\netag: \"abc\"\n\n{issue_line}\n");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut options = TrackerOptions::new(Forge::GitHub, "owner/name");
    options.etag = Some("\"old\"".to_string());
    options.run = Some(poll_runner(stdout, String::new(), 0, seen.clone()));
    match poll_open_issues(&options).await {
        PollResult::Issues { issues, etag } => {
            assert_eq!(etag.as_deref(), Some("\"abc\""));
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0].number, 4);
            assert_eq!(issues[0].labels, vec!["processing".to_string()]);
        }
        other => panic!("expected issues, got {other:?}"),
    }
    let argv = seen.lock().expect("argv")[0].clone();
    assert_eq!(
        argv,
        vec![
            "api",
            "--include",
            "--paginate",
            "-H",
            "If-None-Match: \"old\"",
            "repos/owner/name/issues?state=open&per_page=100",
            "--jq",
            ".[] | select(.pull_request == null) | {number, title, body, url: .html_url, createdAt: .created_at, labels: [.labels[].name]}",
        ]
    );

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut options = TrackerOptions::new(Forge::GitHub, "owner/name");
    options.run = Some(poll_runner(
        "HTTP/2.0 304 Not Modified\netag: \"same\"\n\n".to_string(),
        String::new(),
        0,
        seen,
    ));
    assert_eq!(
        poll_open_issues(&options).await,
        PollResult::NotModified {
            etag: Some("\"same\"".to_string())
        }
    );

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut options = TrackerOptions::new(Forge::GitHub, "owner/name");
    options.run = Some(poll_runner(
        "HTTP/2.0 403 Forbidden\nretry-after: 30\n\n".to_string(),
        "HTTP 403: API rate limit exceeded".to_string(),
        1,
        seen,
    ));
    match poll_open_issues(&options).await {
        PollResult::RateLimited { until, detail } => {
            assert_eq!(detail, "HTTP 403: API rate limit exceeded");
            assert!(until.ends_with('Z'));
        }
        other => panic!("expected rate limit, got {other:?}"),
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut options = TrackerOptions::new(Forge::GitLab, "owner/name");
    options.run = Some(poll_runner(String::new(), String::new(), 0, seen));
    assert_eq!(
        poll_open_issues(&options).await,
        PollResult::Unsupported {
            detail: GITLAB_TRACKER_UNSUPPORTED.to_string()
        }
    );
}

#[tokio::test]
async fn tracker_state_and_processing_writes_use_the_contract_commands() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut options = TrackerOptions::new(Forge::GitHub, "owner/name");
    options.run = Some(poll_runner(
        "open\n".to_string(),
        String::new(),
        0,
        seen.clone(),
    ));
    assert_eq!(
        fetch_issue_state(&options, 9).await,
        IssueStateResult::State(IssueState::Open)
    );
    assert_eq!(
        seen.lock().expect("argv")[0],
        vec!["api", "repos/owner/name/issues/9", "--jq", ".state"]
    );

    let seen = Arc::new(Mutex::new(Vec::new()));
    options.run = Some(poll_runner(String::new(), String::new(), 0, seen.clone()));
    assert_eq!(
        write_issue_processing(&options, 9, true).await,
        ProcessingWriteResult::Ok
    );
    let commands = seen.lock().expect("argv").clone();
    assert_eq!(
        commands[0],
        vec![
            "label",
            "create",
            "processing",
            "--repo",
            "owner/name",
            "--color",
            "FBCA04",
            "--description",
            "A Devboard issues run is processing this issue",
            "--force",
        ]
    );
    assert_eq!(
        commands[1],
        vec![
            "issue",
            "edit",
            "9",
            "--add-label",
            "processing",
            "--repo",
            "owner/name",
        ]
    );

    let seen = Arc::new(Mutex::new(Vec::new()));
    options.run = Some(poll_runner(String::new(), String::new(), 0, seen.clone()));
    assert_eq!(
        write_issue_processing(&options, 9, false).await,
        ProcessingWriteResult::Ok
    );
    assert_eq!(
        seen.lock().expect("argv")[0],
        vec![
            "issue",
            "edit",
            "9",
            "--remove-label",
            "processing",
            "--repo",
            "owner/name",
        ]
    );
}

// ---------------------------------------------------------------------------
// Local Gitea discovery

#[test]
fn listening_ports_and_version_documents_are_read_like_the_platform() {
    let table = "\
  sl  local_address rem_address   st\n\
   0: 0100007F:0BB8 00000000:0000 0A\n\
   1: 00000000:1F90 00000000:0000 0A\n\
   2: 0100007F:0035 00000000:0000 01\n\
   3: 00000000:0016 00000000:0000 0A\n";
    assert_eq!(listening_ports_from(table), vec![22, 3000, 8080]);
    assert!(is_gitea_version_document(&json!({"version": "1.21.0"})));
    assert!(!is_gitea_version_document(&json!({"version": "  "})));
    assert!(!is_gitea_version_document(&json!({})));
}

#[tokio::test]
async fn local_gitea_discovery_picks_the_lowest_answering_port() {
    let gitea = StubServer::start(|request| {
        if request.path == "/api/v1/version" {
            StubResponse {
                status: 200,
                headers: vec![(
                    "content-type".to_string(),
                    "application/json; charset=utf-8".to_string(),
                )],
                body: json!({"version": "1.21.0"}).to_string(),
            }
        } else {
            text_response(404, "no")
        }
    })
    .await;
    let plain = StubServer::start(|_| text_response(200, "<html></html>")).await;
    let mut ports = vec![gitea.port(), plain.port()];
    ports.sort_unstable();
    let found = discover_local_gitea(&LocalGiteaOptions {
        ports: Some(ports),
        timeout_ms: Some(1_000),
        transport: Some(default_transport(1_000)),
    })
    .await;
    assert_eq!(found, Some(format!("http://127.0.0.1:{}", gitea.port())));
}

#[tokio::test]
async fn source_checkout_discovery_obeys_every_guard() {
    let gitea = StubServer::start(|request| {
        if request.path == "/api/v1/version" {
            StubResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "application/json".to_string())],
                body: json!({"version": "1.21.0"}).to_string(),
            }
        } else {
            text_response(404, "no")
        }
    })
    .await;
    let repo = git_repo("source-checkout", "git@localhost:owner/name.git");
    let options = SourceCheckoutGiteaOptions {
        repo_dir: repo.clone(),
        environment: environment(&[]),
        source_checkout: Some(true),
        ports: Some(vec![gitea.port()]),
        timeout_ms: Some(1_000),
        transport: Some(default_transport(1_000)),
    };
    assert_eq!(
        source_checkout_gitea_url(&options).await,
        Some(format!("http://127.0.0.1:{}", gitea.port()))
    );

    let mut configured = options.clone();
    configured.environment = environment(&[("DEVBOARD_GITEA_URL", "https://explicit.test")]);
    assert_eq!(source_checkout_gitea_url(&configured).await, None);

    let mut not_source = options.clone();
    not_source.source_checkout = Some(false);
    assert_eq!(source_checkout_gitea_url(&not_source).await, None);

    let http_repo = git_repo("source-http", "http://localhost:3000/owner/name.git");
    let mut http = options.clone();
    http.repo_dir = http_repo;
    assert_eq!(source_checkout_gitea_url(&http).await, None);

    let github_repo = git_repo("source-github", "git@github.com:owner/name.git");
    let mut github = options.clone();
    github.repo_dir = github_repo;
    assert_eq!(source_checkout_gitea_url(&github).await, None);
}

// ---------------------------------------------------------------------------
// Labels and titles

#[test]
fn processing_labels_and_titles_normalize_for_duplicate_comparison() {
    assert!(has_processing_label(&[
        "bug".to_string(),
        "processing".to_string()
    ]));
    assert!(!has_processing_label(&["bug".to_string()]));
    assert_eq!(normalize_issue_title("  Fix   Parser \n"), "fix parser");
    assert_eq!(PROCESSING_LABEL, "processing");
    assert_eq!(PROCESSING_LABEL_COLOR, "FBCA04");
    assert_eq!(draft_title("Ready"), "WIP: Ready");
    assert_eq!(draft_title("WIP: Ready"), "WIP: Ready");
    assert_eq!(ready_title("WIP: Ready"), "Ready");
    assert_eq!(ready_title("Ready"), "Ready");
}

#[test]
fn goal_mode_owns_its_label_and_the_legacy_epic_markers() {
    assert_eq!(GOAL_MODE_LABEL, "devboard:goal-mode");
    assert!(is_goal_mode_issue(&[GOAL_MODE_LABEL.to_string()], ""));
    assert!(is_goal_mode_issue(&["Epic".to_string()], ""));
    assert!(is_goal_mode_issue(&[], "<!-- devboard-epic -->"));
    // A goal specification is the Issues worker's to implement; it is not a
    // Goal-mode epic even when it also carries the goal label.
    assert!(!is_goal_mode_issue(&["goal".to_string()], "A goal spec"));
    assert!(!is_goal_mode_issue(&[], "An ordinary issue"));
}

#[test]
fn draft_state_follows_every_gitea_wip_prefix_case_insensitively() {
    for title in [
        "WIP: x", "WIP:x", "wip: x", "WiP:x", "[WIP] x", "[wip] x", "[WiP]x",
    ] {
        assert!(is_draft_title(title), "{title} is a draft");
    }
    for title in ["Ready", "wip x", "[wip x", "WIP"] {
        assert!(!is_draft_title(title), "{title} is not a draft");
    }

    assert_eq!(ready_title("[wip] x"), "x");
    assert_eq!(ready_title("[WIP] x"), "x");
    assert_eq!(ready_title("wip: x"), "x");
    assert_eq!(ready_title("WIP:x"), "x");

    assert_eq!(draft_title("[WIP] x"), "[WIP] x");
    assert_eq!(draft_title("wip: x"), "wip: x");
    assert_eq!(draft_title("Ready"), "WIP: Ready");

    // A goal whose own text starts with a marker: it already is a draft, so
    // Devboard adds no second marker, and ready must still clear it.
    let created = draft_title("wip: goal");
    assert_eq!(created, "wip: goal");
    let ready = ready_title(&created);
    assert_eq!(ready, "goal");
    assert!(!is_draft_title(&ready));

    // A title an earlier Devboard prefixed twice must clear both markers.
    assert_eq!(ready_title("WIP: wip: goal"), "goal");
    assert_eq!(ready_title("WIP: [WIP] goal"), "goal");
}

#[test]
fn gitlab_draft_state_follows_every_draft_prefix_case_insensitively() {
    for title in [
        "Draft: x",
        "draft: x",
        "DRAFT:x",
        "[Draft] x",
        "[draft]x",
        "(Draft) x",
    ] {
        assert!(is_gitlab_draft_title(title), "{title} is a draft");
    }
    for title in ["Ready", "Draft x", "Draft", "x Draft: y"] {
        assert!(!is_gitlab_draft_title(title), "{title} is not a draft");
    }

    assert_eq!(gitlab_draft_title("Flow goal"), "Draft: Flow goal");
    assert_eq!(gitlab_draft_title("Draft: Flow goal"), "Draft: Flow goal");
    assert_eq!(gitlab_ready_title("Draft: Flow goal"), "Flow goal");
    assert_eq!(gitlab_ready_title("Flow goal"), "Flow goal");

    // A goal whose own text starts with a marker keeps one, and ready clears
    // every marker an earlier checkpoint or the operator left.
    let created = gitlab_draft_title("Draft: goal");
    assert_eq!(created, "Draft: goal");
    let ready = gitlab_ready_title(&created);
    assert_eq!(ready, "goal");
    assert!(!is_gitlab_draft_title(&ready));
    assert_eq!(gitlab_ready_title("Draft: [Draft] (Draft) goal"), "goal");
}

// ---------------------------------------------------------------------------
// Composite forge issue client

#[tokio::test]
async fn list_labelled_asks_the_gitea_forge_for_the_label() {
    let labelled = |number: i64, labels: Value| {
        json!({
            "number": number,
            "title": format!("Issue {number}"),
            "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
            "created_at": "2024-01-02T03:04:05Z",
            "state": "open",
            "body": format!("body {number}"),
            "labels": labels,
        })
    };
    let server =
        StubServer::start(
            move |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": true, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => {
                    if !request.query.contains("labels=dead-code") {
                        // An unfiltered page means the read walked the whole
                        // history instead of asking the forge for the label.
                        return text_response(500, "unfiltered page");
                    }
                    if request.query.contains("page=1") {
                        // A forge that honours the filter answers with the match
                        // alone, in one page of the whole 1,397-issue history.
                        json_response(json!([labelled(7, json!([{"name": "dead-code"}]))]))
                    } else {
                        json_response(json!([]))
                    }
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("list-labelled", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    let documents = client
        .list_labelled(IssueQueryState::All, "dead-code")
        .await
        .expect("a labelled read");
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].number, 7);
    assert_eq!(documents[0].body, "body 7");
    assert_eq!(documents[0].labels, vec!["dead-code".to_string()]);
    // The label filter runs on the forge and the listed row carries the body, so
    // the read never walks the whole history and never reads an issue back.
    let listed: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name/issues")
        .collect();
    assert_eq!(listed.len(), 1, "one short page ends the labelled walk");
    for request in &listed {
        assert!(request.query.contains("state=all"), "{}", request.query);
        assert!(
            request.query.contains("labels=dead-code"),
            "{}",
            request.query
        );
    }
    for number in [7, 8, 9] {
        assert!(
            server
                .find("GET", &format!("/api/v1/repos/owner/name/issues/{number}"))
                .is_none(),
            "issue {number} is not read back"
        );
    }
}

#[tokio::test]
async fn list_labelled_carries_the_close_time_of_a_closed_row() {
    let server =
        StubServer::start(
            move |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": true, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => json_response(json!([{
                    "number": 7,
                    "title": "Issue 7",
                    "html_url": "https://gitea.test/owner/name/issues/7",
                    "created_at": "2024-01-02T03:04:05Z",
                    "closed_at": "2024-01-04T05:06:07Z",
                    "state": "closed",
                    "body": "body 7",
                    "labels": [{"name": "dead-code"}],
                }])),
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("list-labelled-closed", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    let documents = client
        .list_labelled(IssueQueryState::All, "dead-code")
        .await
        .expect("a labelled read");
    assert_eq!(documents.len(), 1);
    assert_eq!(
        documents[0].closed_at.as_deref(),
        Some("2024-01-04T05:06:07Z"),
        "the close time the release resolution falls back on survives the read"
    );
    assert!(documents[0].state == IssueState::Closed);
}

#[tokio::test]
async fn the_design_forge_asks_the_gitea_forge_for_the_design_label() {
    let labelled = |number: i64| {
        json!({
            "number": number,
            "title": format!("Issue {number}"),
            "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
            "created_at": "2024-01-02T03:04:05Z",
            "state": "open",
            "body": format!("## Category\n\ncolor {number}\n"),
            "labels": [{"name": "design"}],
        })
    };
    let server =
        StubServer::start(
            move |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": true, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => {
                    if !request.query.contains("labels=design") {
                        // An unfiltered page means the periodic read walked the
                        // whole issue history instead of asking for the label.
                        return text_response(500, "unfiltered page");
                    }
                    if request.query.contains("page=1") {
                        json_response(json!([labelled(7)]))
                    } else {
                        json_response(json!([]))
                    }
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("design-labelled", "git@localhost:owner/name.git");
    let environment = environment(&[
        ("DEVBOARD_GITEA_URL", server.base.as_str()),
        ("GITEA_TOKEN", "secret"),
    ]);
    let forge =
        devboard::workers::design::create_design_forge("owner/name", &repo, &environment, 5_000)
            .expect("a design forge");

    let issues = forge.list_issues().await.expect("a labelled read");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 7);
    assert_eq!(issues[0].body, "## Category\n\ncolor 7\n");
    let listed: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name/issues")
        .collect();
    assert_eq!(listed.len(), 1, "one short page ends the labelled walk");
    for request in &listed {
        assert!(request.query.contains("state=all"), "{}", request.query);
        assert!(request.query.contains("labels=design"), "{}", request.query);
    }
}

#[tokio::test]
async fn list_labelled_keeps_only_labelled_rows_when_the_filter_is_ignored() {
    let labelled = |number: i64, labels: Value| {
        json!({
            "number": number,
            "title": format!("Issue {number}"),
            "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
            "created_at": "2024-01-02T03:04:05Z",
            "state": "open",
            "body": format!("body {number}"),
            "labels": labels,
        })
    };
    let server =
        StubServer::start(
            move |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": true, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => {
                    if request.query.contains("page=1") {
                        json_response(json!([
                            labelled(7, json!([{"name": "dead-code"}])),
                            labelled(8, json!([{"name": "scout"}])),
                            labelled(9, json!([])),
                        ]))
                    } else {
                        json_response(json!([]))
                    }
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("list-labelled-unfiltered", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    let documents = client
        .list_labelled(IssueQueryState::All, "dead-code")
        .await
        .expect("a labelled read");
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].number, 7);
    assert_eq!(documents[0].body, "body 7");
    assert!(server
        .find("GET", "/api/v1/repos/owner/name/issues/7")
        .is_none());
    assert!(server
        .find("GET", "/api/v1/repos/owner/name/issues/8")
        .is_none());
}

/// GitHub answers the labelled read with one filtered listing per state, body
/// included. The read that walked the whole issue history and then read every
/// match back cost tens of sequential `gh` processes; on a repository with a
/// long closed history that outlived the periodic read's deadline.
#[tokio::test]
async fn github_labelled_read_asks_the_forge_for_the_label() {
    let requests: RecordedCommands = Arc::new(Mutex::new(Vec::new()));
    let exec: Exec = Arc::new(
        |_command: String, argv: Vec<String>, _options: ExecOptions| {
            let stdout = if argv.first().map(String::as_str) == Some("auth")
                && argv.get(1).map(String::as_str) == Some("status")
            {
                r#"{"hosts":{"github.com":[{"login":"alice","active":true,"state":"success"}]}}"#
                    .to_string()
            } else if argv.first().map(String::as_str) == Some("auth") {
                "secret\n".to_string()
            } else {
                r#"{"pull":true,"push":true}"#.to_string()
            };
            Box::pin(async move {
                ExecResult {
                    stdout,
                    stderr: String::new(),
                    code: 0,
                    killed: false,
                }
            }) as ExecFuture
        },
    );
    let run: ForgeRunner = {
        let requests = Arc::clone(&requests);
        Arc::new(
            move |argv: Vec<String>, _stdin: String, environment: Environment| {
                requests
                    .lock()
                    .expect("requests")
                    .push((argv.clone(), environment.clone()));
                let state = argv
                    .iter()
                    .position(|value| value == "--state")
                    .and_then(|index| argv.get(index + 1))
                    .cloned()
                    .unwrap_or_default();
                let rows = if state == "open" {
                    json!([
                        {
                            "number": 2,
                            "title": "Open labelled",
                            "state": "OPEN",
                            "body": "body 2",
                            "url": "https://github.test/owner/name/issues/2",
                            "createdAt": "2024-01-03T00:00:00Z",
                            "closedAt": null,
                            "labels": [{"name": "dead-code"}],
                        },
                        {
                            "number": 3,
                            "title": "Open unlabelled",
                            "state": "OPEN",
                            "body": "body 3",
                            "url": "https://github.test/owner/name/issues/3",
                            "createdAt": "2024-01-04T00:00:00Z",
                            "closedAt": null,
                            "labels": [{"name": "scout"}],
                        },
                    ])
                } else {
                    json!([{
                        "number": 1,
                        "title": "Closed labelled",
                        "state": "CLOSED",
                        "body": "body 1",
                        "url": "https://github.test/owner/name/issues/1",
                        "createdAt": "2024-01-01T00:00:00Z",
                        "closedAt": "2024-01-02T00:00:00Z",
                        "labels": [{"name": "dead-code"}],
                    }])
                };
                Box::pin(async move {
                    Ok::<_, ForgeTimeoutError>(ForgeCommandOutcome {
                        code: 0,
                        stdout: rows.to_string(),
                        stderr: String::new(),
                    })
                })
            },
        )
    };
    let repo = git_repo("github-labelled", "git@github.com:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[]),
        transport: None,
        exec: Some(exec),
        run: Some(run),
        timeout_ms: Some(5_000),
    })
    .expect("client");

    let documents = client
        .list_labelled(IssueQueryState::All, "dead-code")
        .await
        .expect("a labelled read");
    assert_eq!(
        documents
            .iter()
            .map(|document| document.number)
            .collect::<Vec<_>>(),
        vec![2, 1],
        "only the labelled rows, newest first"
    );
    assert_eq!(documents[0].body, "body 2");
    assert_eq!(documents[1].body, "body 1");
    assert_eq!(
        documents[1].closed_at.as_deref(),
        Some("2024-01-02T00:00:00Z")
    );

    let recorded = requests.lock().expect("requests");
    assert_eq!(recorded.len(), 2, "one filtered listing per state");
    for (argv, _environment) in recorded.iter() {
        assert_eq!(argv[0], "issue");
        assert_eq!(argv[1], "list");
        let label = argv
            .iter()
            .position(|value| value == "--label")
            .expect("--label");
        assert_eq!(argv.get(label + 1).map(String::as_str), Some("dead-code"));
        let fields = argv
            .iter()
            .position(|value| value == "--json")
            .expect("--json");
        let fields = argv.get(fields + 1).expect("fields");
        assert!(fields.contains("body"), "{fields}");
        assert!(!argv.iter().any(|value| value == "view"), "{argv:?}");
    }
}

/// The Auto Scout read asks the forge for its own label, so one periodic sync
/// costs one page of matches instead of one page per page of the whole issue
/// history. Under the dashboard's own load the whole-history walk outlived the
/// read deadline and raised the "forge read did not finish" notification.
#[tokio::test]
async fn auto_scout_reads_only_the_scout_labelled_set() {
    let issue = |number: i64, labels: Value| {
        json!({
            "number": number,
            "title": format!("Issue {number}"),
            "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
            "created_at": "2024-01-02T03:04:05Z",
            "state": "open",
            "body": format!("body {number}"),
            "labels": labels,
        })
    };
    let server =
        StubServer::start(
            move |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name/issues") => {
                    if !request.query.contains("labels=scout") {
                        // Unfiltered means the read walked the whole history.
                        return text_response(500, "unfiltered page");
                    }
                    if request.query.contains("page=1") {
                        json_response(json!([
                            issue(7, json!([{"name": "scout"}])),
                            issue(8, json!([{"name": "dead-code"}])),
                        ]))
                    } else {
                        json_response(json!([]))
                    }
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let forge = GiteaScoutForge::new(
        GiteaTarget {
            base_url: server.base.clone(),
            project: "owner/name".to_string(),
            token: Some("secret".to_string()),
        },
        git_repo("scout-labelled-read", "git@localhost:owner/name.git"),
        5_000,
    );

    let read = forge.list_issues().await.expect("a scout read");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].number, 7);
    let listed: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/v1/repos/owner/name/issues")
        .collect();
    assert_eq!(listed.len(), 1, "one short page ends the labelled walk");
    for request in &listed {
        assert!(request.query.contains("state=all"), "{}", request.query);
        assert!(request.query.contains("labels=scout"), "{}", request.query);
    }
}

#[tokio::test]
async fn forge_issue_client_reads_closes_and_caches_its_credential() {
    let server =
        StubServer::start(
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": true, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => {
                    if request.query.contains("page=1") {
                        json_response(json!([issue_value(7, "Seven", "open")]))
                    } else {
                        json_response(json!([]))
                    }
                }
                ("PATCH", "/api/v1/repos/owner/name/issues/7") => {
                    json_response(issue_value(7, "Seven", "closed"))
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("issues-client", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");
    assert_eq!(client.forge(), Forge::Gitea);
    assert_eq!(client.repository(), "owner/name");

    let open = client
        .list(IssueQueryState::Open, None)
        .await
        .expect("list");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].number, 7);
    let requests = server.requests();
    assert_eq!(requests[0].path, "/api/v1/repos/owner/name");
    assert!(!requests[0].headers.contains_key("authorization"));
    assert_eq!(requests[1].path, "/api/v1/repos/owner/name/issues");
    assert!(
        !requests[1].headers.contains_key("authorization"),
        "a public read presents no credential"
    );

    let closed = client
        .close(7, CloseReason::NotPlanned)
        .await
        .expect("close");
    assert_eq!(closed.number, 7);
    assert_eq!(closed.state, IssueState::Closed);
    // The read resolves from the anonymous repository view; the write resolves
    // the credential once (repository and user) and patches. The PATCH answered
    // with the closed issue, so nothing reads it back: the close costs three
    // forge round trips, and each authenticated one costs hundreds of
    // milliseconds on a loaded tracker.
    assert_eq!(server.count(), 5);
    assert!(
        server
            .find("GET", "/api/v1/repos/owner/name/issues/7")
            .is_none(),
        "the close reads the document its write already answered with"
    );
    let patch = server
        .find("PATCH", "/api/v1/repos/owner/name/issues/7")
        .expect("close request");
    assert_eq!(
        String::from_utf8(patch.body).expect("utf8"),
        r#"{"state":"closed"}"#
    );
}

/// The slow path this pins: the close read the closed issue back after its
/// write, so one operator click spent five forge round trips where three
/// suffice, and every authenticated one of them costs hundreds of milliseconds
/// on the tracker this dashboard talks to.
#[tokio::test]
async fn a_close_spends_one_write_resolution_and_no_follow_up_read() {
    let server =
        StubServer::start(
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": true, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("PATCH", "/api/v1/repos/owner/name/issues/7") => {
                    json_response(issue_value(7, "Seven", "closed"))
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("close-cost", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    client
        .close(7, CloseReason::NotPlanned)
        .await
        .expect("close");

    let requests = server.requests();
    let sequence: Vec<(String, String)> = requests
        .iter()
        .map(|request| (request.method.clone(), request.path.clone()))
        .collect();
    assert_eq!(
        sequence,
        vec![
            ("GET".to_string(), "/api/v1/repos/owner/name".to_string()),
            ("GET".to_string(), "/api/v1/user".to_string()),
            (
                "PATCH".to_string(),
                "/api/v1/repos/owner/name/issues/7".to_string()
            ),
        ],
        "one resolution, the close write, and nothing else"
    );
}

/// The operator close the Issues page sends, against one stub. The page's
/// budget is measured on the `issuesClosed` frame, so the hook is what it pays.
async fn operator_close(
    server: &StubServer,
    label: &str,
    credentials: Vec<(&str, &str)>,
) -> Result<(), String> {
    let repo = git_repo(label, "git@localhost:owner/name.git");
    let state = temp_dir(&format!("{label}-state"));
    let hooks = IssuesOptions::production_hooks(
        &repo,
        &state,
        Arc::new(|| Box::pin(async { Ok::<_, String>(HashMap::new()) })),
    );
    let mut values: Vec<(&str, &str)> = vec![("DEVBOARD_GITEA_URL", server.base.as_str())];
    values.extend(credentials);
    (hooks.close_issue)(CloseIssueRequest {
        repo_dir: repo,
        repository: "owner/name".to_string(),
        number: 7,
        environment: environment(&values),
    })
    .await
}

/// A refused operator close names the forge, the operation, and the cause, and
/// a checkout with no credential is refused before the forge is called at all:
/// the close proves the account with the patch itself, so its refusal has to
/// carry what the removed credential proof used to say.
#[tokio::test]
async fn an_operator_close_names_the_forge_and_the_refused_credential() {
    let server =
        StubServer::start(
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("PATCH", "/api/v1/repos/owner/name/issues/7") => text_response(
                    403,
                    "user does not have permission to write to this repository",
                ),
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let message = operator_close(
        &server,
        "operator-close-refused",
        vec![("GITEA_TOKEN", "secret")],
    )
    .await
    .expect_err("a refusal");
    assert!(
        message.starts_with("Gitea issue close for owner/name failed: "),
        "{message}"
    );
    assert!(message.contains("HTTP 403"), "{message}");
    assert!(
        message.contains("user does not have permission"),
        "{message}"
    );
    assert_eq!(
        server
            .requests()
            .iter()
            .map(|request| request.method.as_str())
            .collect::<Vec<_>>(),
        vec!["PATCH"],
        "the refusal is the close's own answer, with no credential read beside it"
    );

    let unconfigured = StubServer::start(|_request| text_response(500, "unexpected")).await;
    let message = operator_close(&unconfigured, "operator-close-unconfigured", Vec::new())
        .await
        .expect_err("a refusal");
    assert!(
        message.contains("no Gitea credential is configured for owner/name"),
        "{message}"
    );
    assert_eq!(
        unconfigured.count(),
        0,
        "a missing credential is refused before the forge is called"
    );
}

/// How many issues the paging stub below holds.
const PAGING_STUB_ISSUES: i64 = 260;

/// One row of the paging stub: number `number`, created `number` minutes after
/// the epoch, so the newest row is the highest number.
fn paging_stub_issue(number: i64) -> Value {
    json!({
        "number": number,
        "title": format!("Issue {number}"),
        "html_url": format!("https://gitea.test/owner/name/issues/{number}"),
        "created_at": format!("2024-01-01T{:02}:{:02}:00Z", number / 60, number % 60),
        "state": "open",
        "body": format!("body {number}"),
        "labels": [],
    })
}

/// One `/issues` page of the paging stub, honoring `limit`, `page`, and the
/// requested direction, so a newest-first read sees the newest rows first.
fn paging_stub_page(request: &RecordedRequest) -> StubResponse {
    let page: usize = query_value(&request.query, "page").parse().unwrap_or(1);
    let limit: usize = query_value(&request.query, "limit").parse().unwrap_or(50);
    let mut numbers: Vec<i64> = (1..=PAGING_STUB_ISSUES).collect();
    if query_value(&request.query, "direction") == "desc" {
        numbers.reverse();
    }
    let rows: Vec<Value> = numbers
        .into_iter()
        .skip((page - 1) * limit)
        .take(limit)
        .map(paging_stub_issue)
        .collect();
    json_response(Value::Array(rows))
}

fn issue_page_requests(server: &StubServer) -> Vec<RecordedRequest> {
    server
        .requests()
        .into_iter()
        .filter(|request| {
            request.method == "GET" && request.path == "/api/v1/repos/owner/name/issues"
        })
        .collect()
}

/// One `list` read of a large tracker costs one newest-first page, not the
/// whole history: the read asks for one row more than it returns and stops
/// there. `list_all` keeps the unbounded walk the dedup guard needs.
#[tokio::test]
async fn a_bounded_list_reads_only_the_newest_page_of_a_large_tracker() {
    let server =
        StubServer::start(
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": false, "admin": false},
                })),
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => paging_stub_page(request),
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("bounded-list", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");
    let newest = |count: usize| -> Vec<i64> {
        (0..count as i64)
            .map(|offset| PAGING_STUB_ISSUES - offset)
            .collect()
    };

    // `issues_list` asks for `limit + 1` rows so it can report truncation.
    let rows = client
        .list(IssueQueryState::All, Some(101))
        .await
        .expect("a bounded read");
    assert_eq!(
        rows.iter().map(|row| row.number).collect::<Vec<_>>(),
        newest(101)
    );
    let first_read = issue_page_requests(&server);
    assert_eq!(first_read.len(), 1, "the newest page answers the read");
    assert!(
        first_read[0].query.contains("sort=created&direction=desc"),
        "the read asks for the newest rows first: {}",
        first_read[0].query
    );

    let before = issue_page_requests(&server).len();
    let rows = client
        .list(IssueQueryState::All, Some(201))
        .await
        .expect("a bounded read");
    assert_eq!(
        rows.iter().map(|row| row.number).collect::<Vec<_>>(),
        newest(201)
    );
    let second_read = issue_page_requests(&server).len() - before;
    assert!(
        second_read <= 2,
        "the read stops one row past the limit: {second_read} requests"
    );

    let before = issue_page_requests(&server).len();
    let all = client
        .list_all(IssueQueryState::All)
        .await
        .expect("the unbounded walk");
    assert_eq!(all.len(), PAGING_STUB_ISSUES as usize);
    assert_eq!(all[0].number, PAGING_STUB_ISSUES);
    assert_eq!(
        issue_page_requests(&server).len() - before,
        (PAGING_STUB_ISSUES as usize).div_ceil(GITEA_PAGE_SIZE),
        "every page is read, and the short last page ends it"
    );
}

#[tokio::test]
async fn a_refused_credential_never_blocks_a_public_read_and_never_retries_a_write() {
    let server = StubServer::start(|request| {
        if request.path.ends_with("/issues") && request.headers.contains_key("authorization") {
            return text_response(401, r#"{"message":"invalid username, password or token"}"#);
        }
        if request.path.ends_with("/issues/7") && request.method == "PATCH" {
            return text_response(401, r#"{"message":"invalid username, password or token"}"#);
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                "permissions": {"pull": true, "push": true, "admin": false},
            })),
            ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
            ("GET", "/api/v1/repos/owner/name/issues") => {
                if request.query.contains("page=1") {
                    json_response(json!([issue_value(7, "Seven", "open")]))
                } else {
                    json_response(json!([]))
                }
            }
            _ => text_response(500, "unexpected"),
        }
    })
    .await;
    let repo = git_repo("issues-client-refusal", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    // The credential was accepted when this client resolved it, and the forge
    // refuses it for every later read, as a rotated token is refused.
    let open = client
        .list(IssueQueryState::Open, None)
        .await
        .expect("list");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].number, 7);
    let list_requests: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/issues"))
        .filter(|request| request.query.contains("page=1"))
        .collect();
    assert_eq!(
        list_requests.len(),
        1,
        "the public read never presents the refused credential"
    );
    assert!(!list_requests[0].headers.contains_key("authorization"));

    // A write has no anonymous form: the refused credential is reported, and
    // the request is never repeated without it.
    let refused = client
        .close(7, CloseReason::NotPlanned)
        .await
        .expect_err("a refused write");
    assert!(refused
        .message
        .contains("invalid username, password or token"));
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|request| request.method == "PATCH")
            .count(),
        1
    );
}

#[tokio::test]
async fn a_refused_account_probe_never_blocks_a_public_list() {
    let server =
        StubServer::start(
            |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => json_response(json!({
                    "permissions": {"pull": true, "push": false, "admin": false},
                })),
                // The token the repository view accepted is refused when the
                // client asks who it belongs to. The read must still answer, as
                // a Watchdog deduplication turn lists this repository.
                ("GET", "/api/v1/user") => {
                    text_response(401, r#"{"message":"invalid username, password or token"}"#)
                }
                ("GET", "/api/v1/repos/owner/name/issues") => {
                    if request.query.contains("page=1") {
                        json_response(json!([issue_value(7, "Seven", "open")]))
                    } else {
                        json_response(json!([]))
                    }
                }
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo(
        "issues-client-refused-account",
        "git@localhost:owner/name.git",
    );
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    let open = client
        .list(IssueQueryState::Open, None)
        .await
        .expect("the public read answers");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].number, 7);
    let list_requests: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/issues"))
        .filter(|request| request.query.contains("page=1"))
        .collect();
    assert_eq!(
        list_requests.len(),
        1,
        "one anonymous read, no refused retry"
    );
    assert!(!list_requests[0].headers.contains_key("authorization"));
}

#[tokio::test]
async fn a_read_that_needs_the_refused_credential_reports_the_refusal() {
    let server = StubServer::start(|request| {
        if request.path.ends_with("/issues") {
            return text_response(401, r#"{"message":"invalid username, password or token"}"#);
        }
        match (request.method.as_str(), request.path.as_str()) {
            // The repository is private: only the configured token reads it,
            // and that same token is refused for the issue page.
            ("GET", "/api/v1/repos/owner/name") => {
                if request.headers.contains_key("authorization") {
                    json_response(json!({
                        "permissions": {"pull": true, "push": true, "admin": false},
                    }))
                } else {
                    text_response(401, r#"{"message":"no access"}"#)
                }
            }
            ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
            _ => text_response(500, "unexpected"),
        }
    })
    .await;
    let repo = git_repo("issues-client-private", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    let error = client
        .list(IssueQueryState::Open, None)
        .await
        .expect_err("a private repository needs the credential");
    assert!(error.message.contains("HTTP 401"), "{}", error.message);
    assert!(
        error
            .message
            .contains("invalid username, password or token"),
        "{}",
        error.message
    );
    // A private read presents the resolved credential, and the credential's
    // refusal is the caller's error: the read is not retried anonymously.
    let pages: Vec<RecordedRequest> = server
        .requests()
        .into_iter()
        .filter(|request| request.path.ends_with("/issues"))
        .filter(|request| request.query.contains("page=1"))
        .collect();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].headers.get("authorization").map(String::as_str),
        Some("token secret")
    );
}

#[tokio::test]
async fn a_failed_credential_probe_is_not_remembered() {
    let probes = Arc::new(AtomicUsize::new(0));
    let counted = probes.clone();
    let server =
        StubServer::start(
            move |request| match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/api/v1/repos/owner/name") => {
                    if counted.fetch_add(1, Ordering::SeqCst) == 0 {
                        return text_response(500, "the forge is restarting");
                    }
                    json_response(json!({
                        "permissions": {"pull": true, "push": true, "admin": false},
                    }))
                }
                ("GET", "/api/v1/user") => json_response(json!({"login": "alice"})),
                ("GET", "/api/v1/repos/owner/name/issues") => json_response(json!([])),
                _ => text_response(500, "unexpected"),
            },
        )
        .await;
    let repo = git_repo("issues-client-recovery", "git@localhost:owner/name.git");
    let client = ForgeIssuesClient::new(ForgeIssuesOptions {
        repo_dir: repo,
        environment: environment(&[
            ("DEVBOARD_GITEA_URL", server.base.as_str()),
            ("GITEA_TOKEN", "secret"),
        ]),
        transport: Some(default_transport(5_000)),
        exec: None,
        run: None,
        timeout_ms: Some(5_000),
    })
    .expect("client");

    // One forge that cannot answer must not keep the client blind for its
    // lifetime: the failed probe is not remembered, so the next read resolves
    // the credential again and succeeds.
    let error = client
        .list(IssueQueryState::Open, None)
        .await
        .expect_err("a forge that cannot answer");
    assert!(error.message.contains("HTTP 500"), "{}", error.message);
    let open = client
        .list(IssueQueryState::Open, None)
        .await
        .expect("the next read resolves again");
    assert!(open.is_empty());
    assert_eq!(probes.load(Ordering::SeqCst), 2, "two repository probes");
}

// ---------------------------------------------------------------------------
// Shipped resolution against a real checkout

fn git_in(repo: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-c")
        .arg("user.name=Forge Fixture")
        .arg("-c")
        .arg("user.email=fixture@example.test")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn commit_naming(repo: &std::path::Path, message: &str) -> String {
    std::fs::write(repo.join("file.txt"), message.as_bytes()).unwrap();
    git_in(repo, &["add", "file.txt"]);
    git_in(repo, &["commit", "-q", "-m", message]);
    git_in(repo, &["rev-parse", "HEAD"])
}

#[tokio::test]
async fn a_non_release_tag_and_an_unlanded_commit_never_settle_an_issue() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".test-tmp")
        .join(format!("forge-shipped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(&repo).unwrap();
    git_in(&repo, &["init", "-q"]);
    let released = commit_naming(&repo, "feat: first");
    git_in(&repo, &["tag", "v1.0.0"]);
    let candidate = commit_naming(&repo, "feat: candidate");
    git_in(&repo, &["tag", "v1.5.0-rc.1"]);
    // A merge commit keeps the released tag reachable from HEAD.
    git_in(&repo, &["merge", "-q", "--no-ff", "-m", "merge", &released]);
    let landed = commit_naming(&repo, "fix: the issue (#2)");

    let client = RepositoryGitHub::new(RepositoryGitHubOptions {
        repository: "acme/fixture".to_string(),
        repo_dir: repo.clone(),
        run: Arc::new(|_argv, _environment| {
            Box::pin(async { panic!("a local containment read never asks gh") })
        }),
        environment: Environment::new(),
    });
    let releases = vec![GitHubRelease {
        tag: "v1.0.0".to_string(),
        published_at: "2024-01-01T00:00:00Z".to_string(),
    }];
    assert!(
        client.landed_commits(2).contains(&landed),
        "the landed commit is read from HEAD"
    );
    let contained = client
        .containing_release_tags(&landed, &releases)
        .await
        .expect("a local containment read");
    assert!(
        contained.is_empty(),
        "only the published release tag counts, not the rc tag: {contained:?}"
    );
    let unlanded = client
        .containing_release_tags(&candidate, &releases)
        .await
        .expect("a local containment read");
    assert!(
        unlanded.is_empty(),
        "a commit outside every published release never settles: {unlanded:?}"
    );
    let _ = std::fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// The origin as the tracker source

#[test]
fn an_origin_that_names_no_forge_explains_itself() {
    let root = temp_dir("no-origin-checkout");
    let status = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["init", "-q"])
        .status()
        .expect("git init");
    assert!(status.success());
    let env = environment(&[]);

    assert!(origin_forge_with(&root, &env).is_none());
    let problem = origin_problem(&root, &env).expect("a problem");
    assert!(
        problem.contains("has no `origin` remote"),
        "the origin is the reason: {problem}"
    );

    let source = TrackerSource::resolve(&root, &env);
    assert!(source.remote.is_none());
    let operation = source.operation(OPEN_ISSUES_READ);
    assert!(
        operation.contains("the checkout's origin does not name a supported forge"),
        "{operation}"
    );
    assert!(operation.contains("has no `origin` remote"), "{operation}");

    let refused = source.poll_result(
        OPEN_ISSUES_READ,
        PollResult::Error {
            detail: "connection refused".to_string(),
        },
    );
    match refused {
        PollResult::Error { detail } => {
            assert_eq!(
                detail, operation,
                "an unresolved origin names the origin, not a forge read"
            );
        }
        other => panic!("expected an error, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_unparsable_origin_names_the_remote() {
    let repo = git_repo("unparsable-origin", "file:///srv/git/owner/name.git");
    let env = environment(&[]);

    assert!(origin_forge_with(&repo, &env).is_none());
    let problem = origin_problem(&repo, &env).expect("a problem");
    assert!(
        problem.contains("does not name a supported forge repository"),
        "{problem}"
    );
    assert!(
        problem.contains("file:///srv/git/owner/name.git"),
        "{problem}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_directory_below_the_checkout_root_names_the_origin_as_the_reason() {
    let repo = git_repo("below-root", "ssh://git@localhost:2223/owner/name.git");
    let nested = repo.join("nested");
    std::fs::create_dir_all(&nested).expect("a nested directory");
    let env = environment(&[]);

    // Only the repository root names its origin; a directory inside it must
    // not inherit that remote, and the refusal must say the top level is why.
    assert!(origin_forge_with(&nested, &env).is_none());
    let problem = origin_problem(&nested, &env).expect("a problem");
    assert!(
        problem.contains("is not the checkout root"),
        "the top level is the reason: {problem}"
    );

    let source = TrackerSource::resolve(&nested, &env);
    let operation = source.operation(OPEN_ISSUES_READ);
    assert!(
        operation.contains("origin does not name a supported forge"),
        "{operation}"
    );
    assert!(
        operation.contains("is not the checkout root"),
        "{operation}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_tracker_source_names_the_forge_and_operation() {
    let repo = git_repo("gitea-source", "ssh://git@localhost:2223/owner/name.git");
    let env = environment(&[]);
    let source = TrackerSource::resolve(&repo, &env);
    assert_eq!(
        source.operation(OPEN_ISSUES_READ),
        "Gitea open-issue read for owner/name"
    );
    assert_eq!(
        source.failure(OPEN_ISSUES_READ, "the connection was refused"),
        "Gitea open-issue read for owner/name failed: the connection was refused"
    );
    assert_eq!(
        source.deadline(OPEN_ISSUES_READ, 20_000),
        "Gitea open-issue read for owner/name: the tracker did not answer within 20000 ms"
    );

    let named = source.poll_result(
        OPEN_ISSUES_READ,
        PollResult::Error {
            detail: "the connection was refused".to_string(),
        },
    );
    assert_eq!(
        named,
        PollResult::Error {
            detail: "Gitea open-issue read for owner/name failed: the connection was refused"
                .to_string(),
        }
    );
    let unchanged = PollResult::NotModified { etag: None };
    assert_eq!(
        source.poll_result(OPEN_ISSUES_READ, unchanged.clone()),
        unchanged
    );

    let _ = std::fs::remove_dir_all(&repo);
}

#[tokio::test]
async fn a_refused_gitea_connection_names_the_cause() {
    // A bound loopback port that never listens refuses the connection, so the
    // transport's own cause chain decides the sentence and no other test can
    // claim the port while this one runs.
    let refused = ReservedPort::bind();
    let port = refused.port();
    let options = TrackerOptions {
        forge: Forge::Gitea,
        repository: "owner/name".to_string(),
        etag: None,
        run: None,
        environment: environment(&[("GITEA_TOKEN", "secret")]),
        timeout_ms: Some(2_000),
        base_url: Some(format!("http://127.0.0.1:{port}")),
        transport: Some(default_transport(2_000)),
    };

    match poll_open_issues(&options).await {
        PollResult::Error { detail } => {
            assert!(
                detail.contains("/api/v1/repos/owner/name/issues"),
                "the request is named: {detail}"
            );
            assert!(
                detail.to_lowercase().contains("connection refused"),
                "the cause is named: {detail}"
            );
        }
        other => panic!("expected an error, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Short pages and the shared release cache

fn release_row(index: usize) -> Value {
    json!({
        "tag_name": format!("v1.0.{index}"),
        "draft": false,
        "published_at": "2026-01-01T00:00:00Z",
    })
}

#[tokio::test]
async fn a_short_page_ends_every_gitea_walk() {
    let server = StubServer::start(|request| match request.path.as_str() {
        "/api/v1/repos/owner/name/issues" => json_response(json!([
            issue_value(1, "One", "open"),
            issue_value(2, "Two", "open"),
        ])),
        "/api/v1/repos/owner/name/labels" => json_response(json!([{"id": 1, "name": "bug"}])),
        "/api/v1/repos/owner/name/releases" => {
            let page = query_value(request.query.as_str(), "page")
                .parse::<usize>()
                .unwrap_or(1);
            let rows: Vec<Value> = match page {
                1 => (0..50).map(release_row).collect(),
                2 => (50..100).map(release_row).collect(),
                _ => (100..120).map(release_row).collect(),
            };
            json_response(Value::Array(rows))
        }
        "/api/v1/repos/owner/name/issues/1/timeline" => json_response(json!([
            {"id": 1, "body": "unrelated"},
            {"id": 2, "body": "still unrelated"},
        ])),
        "/api/v1/repos/owner/name/issues/1/comments" => json_response(json!([
            {"id": 3, "body": "nothing here"},
            {"id": 4, "body": "nothing there"},
        ])),
        _ => text_response(500, "unexpected"),
    })
    .await;
    let target = GiteaTarget {
        base_url: server.base.clone(),
        project: "owner/name".to_string(),
        token: None,
    };
    let transport = default_transport(5_000);
    let options = GiteaCallOptions::default();

    let issues = gitea_list_issues(&target, IssueQueryState::Open, &transport, &options)
        .await
        .expect("two issues");
    assert_eq!(issues.len(), 2);
    let labels = gitea_labels(&target, &transport, &options)
        .await
        .expect("one label");
    assert_eq!(labels.len(), 1);
    let releases = devboard::release_cache::list_with_ttl(&target, &transport, &options, 60_000)
        .await
        .expect("every release");
    assert_eq!(releases.len(), 120);
    gitea_closing_commits(&target, 1, &transport, &options)
        .await
        .expect("timeline and comments");

    let count = |path: &str| {
        server
            .requests()
            .into_iter()
            .filter(|request| request.path == path)
            .count()
    };
    assert_eq!(
        count("/api/v1/repos/owner/name/issues"),
        1,
        "a short issue page ends the walk"
    );
    assert_eq!(
        count("/api/v1/repos/owner/name/labels"),
        1,
        "a short label page ends the walk"
    );
    assert_eq!(
        count("/api/v1/repos/owner/name/releases"),
        3,
        "120 releases are three pages, and the short third page ends the walk"
    );
    assert_eq!(
        count("/api/v1/repos/owner/name/issues/1/timeline"),
        1,
        "a short timeline page ends the walk"
    );
    assert_eq!(
        count("/api/v1/repos/owner/name/issues/1/comments"),
        1,
        "a short comments page ends the walk"
    );
}

#[tokio::test]
async fn release_reads_share_one_walk_per_ttl_and_a_known_tag_never_walks() {
    let server = StubServer::start(|request| {
        if let Some(tag) = request
            .path
            .strip_prefix("/api/v1/repos/owner/name/releases/tags/")
        {
            return json_response(json!({
                "tag_name": tag,
                "draft": false,
                "published_at": "2026-01-02T00:00:00Z",
            }));
        }
        match request.path.as_str() {
            "/api/v1/repos/owner/name/releases" => {
                let page = query_value(request.query.as_str(), "page")
                    .parse::<usize>()
                    .unwrap_or(1);
                let rows: Vec<Value> = match page {
                    1 => (0..50).map(release_row).collect(),
                    2 => (50..100).map(release_row).collect(),
                    _ => (100..120).map(release_row).collect(),
                };
                json_response(Value::Array(rows))
            }
            _ => text_response(500, "unexpected"),
        }
    })
    .await;
    let target = GiteaTarget {
        base_url: server.base.clone(),
        project: "owner/name".to_string(),
        token: None,
    };
    let transport = default_transport(5_000);
    let options = GiteaCallOptions::default();
    let walks = || {
        server
            .requests()
            .into_iter()
            .filter(|request| request.path == "/api/v1/repos/owner/name/releases")
            .count()
    };

    let first = devboard::release_cache::list_with_ttl(&target, &transport, &options, 60_000)
        .await
        .expect("the first walk");
    assert_eq!(first.len(), 120);
    assert_eq!(walks(), 3);
    let second = devboard::release_cache::list_with_ttl(&target, &transport, &options, 60_000)
        .await
        .expect("the cached answer");
    assert_eq!(second.len(), 120);
    assert_eq!(walks(), 3, "a read inside the TTL issues no request");

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    devboard::release_cache::list_with_ttl(&target, &transport, &options, 1)
        .await
        .expect("the walk after expiry");
    assert_eq!(
        walks(),
        6,
        "the first read after expiry walks exactly three pages again"
    );

    let fresh = StubServer::start(|request| match request.path.as_str() {
        "/api/v1/repos/owner/name/releases/tags/v1.2.3" => json_response(json!({
            "tag_name": "v1.2.3",
            "draft": false,
            "published_at": "2026-01-02T00:00:00Z",
        })),
        _ => text_response(500, "unexpected"),
    })
    .await;
    let tagged = GiteaTarget {
        base_url: fresh.base.clone(),
        project: "owner/name".to_string(),
        token: None,
    };
    let release = devboard::release_cache::release_by_tag(&tagged, "v1.2.3", &transport, &options)
        .await
        .expect("the known tag")
        .expect("a release");
    assert_eq!(release.tag, "v1.2.3");
    let requests = fresh.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        "/api/v1/repos/owner/name/releases/tags/v1.2.3"
    );
    assert!(
        !requests
            .iter()
            .any(|request| request.path == "/api/v1/repos/owner/name/releases"),
        "a known version performs no walk"
    );
}
