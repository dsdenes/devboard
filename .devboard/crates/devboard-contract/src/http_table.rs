//! The HTTP table: one row per path, method, and status family the contract
//! names, plus one row for every served REST operation. The table runs against
//! the Rust dashboard, so it proves the transport before anything relies on it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT_ENCODING, HOST, ORIGIN, UPGRADE};
use reqwest::{Method, StatusCode};
use serde_json::Value;

/// The state one row's fixture must hold before its dashboard starts.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Seed {
    /// A stored Flow session and the restore hold, so a read answers while the
    /// restore is still running.
    pub flow_restore: bool,
    /// One recorded complexity day with one measured file, so the frame a
    /// non-empty history answers is recorded instead of the empty one.
    pub complexity_history: bool,
}

/// One row of the table.
pub struct Case {
    pub name: &'static str,
    pub method: Method,
    /// The route template the corpus names; it keeps its `{field}` placeholders.
    pub path: &'static str,
    /// The concrete path the corpus sends, with every placeholder resolved to
    /// the fixture identity that names no real resource.
    pub request_path: String,
    pub headers: HeaderSpec,
    pub expect_status: u16,
    pub expect_allow: Option<&'static str>,
    pub expect_gzip: bool,
    /// How the row's answer is compared with its recording.
    pub answer: Answer,
    /// What a live dashboard over a served checkout answers for the row.
    pub live: Live,
    /// What the row's fixture holds before its dashboard starts, so the
    /// answer a read gives against that state is recorded and replayed.
    pub seed: Seed,
}

/// What a live dashboard over a served checkout answers for one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Live {
    /// The recorded answer names nothing of the installation, so a dashboard
    /// over any checkout answers it exactly as the recording does.
    Recorded,
    /// The answer carries the served checkout's goal document. A live
    /// comparison reads that document instead of the fixture recording.
    GoalDocument,
    /// The answer lists the served checkout's decision records. A live
    /// comparison reads that directory instead of the fixture recording.
    RecordsDocument,
    /// The recorded answer names fixture installation state — a copied
    /// repository, an empty state directory, the fixture static root, or the
    /// fixture's own configuration. Only the fixture replay can compare it.
    Fixture,
}

/// How one row's answer is compared with its recording.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The whole body, field by field, apart from the allowlist.
    Exact,
    /// The frames envelope only, for a row whose frames the request cannot
    /// pin: a spawned handler answers after the request may already have
    /// returned, and a measurement frame names a live host fact. The
    /// recording still names the envelope the server answered.
    Envelope,
}

/// How a row's request carries its headers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HeaderSpec {
    None,
    Host(&'static str),
    Origin(&'static str),
    FlowId(&'static str),
    Gzip,
    EmptyHost,
    Upgrade,
}

/// One row's observed answer.
#[derive(Debug, Clone)]
pub struct Observed {
    pub name: &'static str,
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

impl Observed {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

fn row(
    name: &'static str,
    method: Method,
    path: &'static str,
    headers: HeaderSpec,
    expect_status: u16,
    expect_allow: Option<&'static str>,
    expect_gzip: bool,
) -> Case {
    Case {
        name,
        method,
        path,
        request_path: request_path(path),
        headers,
        expect_status,
        expect_allow,
        expect_gzip,
        answer: Answer::Exact,
        live: Live::Recorded,
        seed: Seed::default(),
    }
}

/// The fixture identity a route placeholder resolves to. Every one names no
/// real resource, so a replayed request reaches the handler's own refusal or
/// empty state instead of starting work against a named run or draft.
fn request_path(template: &str) -> String {
    let mut path = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        path.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            path.push_str(&rest[open..]);
            return path;
        };
        let name = &rest[open + 1..open + close];
        path.push_str(match name {
            "url" => "https%3A%2F%2Fexample.test%2Frepo.git",
            "path" => "missing.md",
            _ => "missing",
        });
        rest = &rest[open + close + 1..];
    }
    path.push_str(rest);
    path
}

/// The hand-written surface rows.
pub fn cases() -> Vec<Case> {
    let mut rows = vec![
        row(
            "ready-get",
            Method::GET,
            "/ready",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "ready-head",
            Method::HEAD,
            "/ready",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "ready-post",
            Method::POST,
            "/ready",
            HeaderSpec::None,
            405,
            Some("GET, HEAD"),
            false,
        ),
        row(
            "missing-host",
            Method::GET,
            "/ready",
            HeaderSpec::EmptyHost,
            400,
            None,
            false,
        ),
        row(
            "ws-get-refused",
            Method::GET,
            "/ws",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "ws-upgrade-refused",
            Method::GET,
            "/ws",
            HeaderSpec::Upgrade,
            404,
            None,
            false,
        ),
        row(
            "ws-post-refused",
            Method::POST,
            "/ws",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "ws-refused-host",
            Method::GET,
            "/ws",
            HeaderSpec::Host("evil.test"),
            421,
            None,
            false,
        ),
        row(
            "reports-disabled",
            Method::POST,
            "/reports",
            HeaderSpec::None,
            503,
            None,
            false,
        ),
        row(
            "reports-method",
            Method::GET,
            "/reports",
            HeaderSpec::None,
            405,
            Some("POST"),
            false,
        ),
        row(
            "reports-refused-host",
            Method::POST,
            "/reports",
            HeaderSpec::Host("evil.test"),
            421,
            None,
            false,
        ),
        row(
            "reports-refused-origin",
            Method::POST,
            "/reports",
            HeaderSpec::Origin("http://evil.test"),
            403,
            None,
            false,
        ),
        row(
            "report-record-get",
            Method::GET,
            "/reports/1",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "report-record-method",
            Method::POST,
            "/reports/1",
            HeaderSpec::None,
            405,
            Some("GET"),
            false,
        ),
        row(
            "feedback-gone",
            Method::GET,
            "/feedback",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "goal-proposals-method",
            Method::GET,
            "/goal-proposals",
            HeaderSpec::None,
            405,
            Some("POST"),
            false,
        ),
        row(
            "goal-proposals-refused-host",
            Method::POST,
            "/goal-proposals",
            HeaderSpec::Host("evil.test"),
            421,
            None,
            false,
        ),
        row(
            "goal-proposals-empty",
            Method::POST,
            "/goal-proposals",
            HeaderSpec::None,
            400,
            None,
            false,
        ),
        row(
            "flow-id-malformed",
            Method::GET,
            "/ready",
            HeaderSpec::FlowId("bad id"),
            400,
            None,
            false,
        ),
        row(
            "ready-gzip",
            Method::GET,
            "/ready",
            HeaderSpec::Gzip,
            200,
            None,
            true,
        ),
        row(
            "records-get",
            Method::GET,
            "/records",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "records-method",
            Method::POST,
            "/records",
            HeaderSpec::None,
            405,
            Some("GET, HEAD"),
            false,
        ),
        row(
            "records-refused-host",
            Method::GET,
            "/records",
            HeaderSpec::Host("evil.test"),
            421,
            None,
            false,
        ),
        row(
            "records-refused-origin",
            Method::GET,
            "/records",
            HeaderSpec::Origin("http://evil.test"),
            403,
            None,
            false,
        ),
        row(
            "static-control-character",
            Method::GET,
            "/%00index.html",
            HeaderSpec::None,
            400,
            None,
            false,
        ),
        row(
            "static-document",
            Method::GET,
            "/",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "static-unknown",
            Method::GET,
            "/missing.txt",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "flows-get",
            Method::GET,
            "/flows",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "flows-get-restoring",
            Method::GET,
            "/flows",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "flows-head",
            Method::HEAD,
            "/flows",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "agent-run-get",
            Method::GET,
            "/agent-runs/missing",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "agent-run-output-get",
            Method::GET,
            "/agent-runs/missing/output",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "goal-proposal-get",
            Method::GET,
            "/goal-proposals/missing.md",
            HeaderSpec::None,
            404,
            None,
            false,
        ),
        row(
            "agent-runs-get",
            Method::GET,
            "/agent-runs",
            HeaderSpec::None,
            200,
            None,
            false,
        ),
        row(
            "agent-runs-method",
            Method::POST,
            "/agent-runs",
            HeaderSpec::None,
            405,
            Some("GET, HEAD"),
            false,
        ),
    ];
    // The hand-written rows whose answer is the served checkout's own
    // document, and those whose answer names the fixture installation: the
    // records the served dashboard lists, the goal it serves, the static
    // bundle it was built with, the flow and agent-run state it holds, the
    // report records it holds, and whether it configured harness reporting.
    for case in &mut rows {
        case.live = match case.name {
            "records-get" => Live::RecordsDocument,
            "reports-disabled"
            | "report-record-get"
            | "report-record-method"
            | "static-document"
            | "flows-get"
            | "flows-get-restoring"
            | "agent-runs-get" => Live::Fixture,
            _ => Live::Recorded,
        };
        case.seed.flow_restore = case.name == "flows-get-restoring";
    }
    rows
}

/// One row for every served REST operation. A parameterized path keeps its
/// template in the row and carries the fixture identity its replay sends;
/// `--compare-http` skips those rows because a live dashboard names no such
/// resource, and the fixture replay sends them.
///
/// A route row defaults to `Live::Fixture`: its answer is the served
/// installation's, and only the fixture replay knows the installation the
/// recording describes. The rows a checkout answers independent of its
/// installation are named here.
pub fn route_cases() -> Vec<Case> {
    devboard::rest::ROUTES
        .iter()
        .map(|route| {
            let mut case = row(
                route.command,
                route.method.clone(),
                route.path,
                HeaderSpec::None,
                route.status,
                None,
                false,
            );
            if matches!(
                route.command,
                "codebaseAgent" | "codebaseProject" | "startRun"
            ) {
                case.answer = Answer::Envelope;
            }
            // The complexity row is answered straight from the fixture's seeded
            // history: no spawned handler and no live host fact is in it, so
            // the whole frame — summary keys and file-row keys — is compared.
            if route.command == "getComplexity" {
                case.seed.complexity_history = true;
            }
            case.live = match route.command {
                "getGoal" => Live::GoalDocument,
                "listRecords" => Live::RecordsDocument,
                "getProject" => Live::Recorded,
                _ => Live::Fixture,
            };
            case
        })
        .collect()
}

/// Every recorded row: the hand-written surface and the served operations.
pub fn all_cases() -> Vec<Case> {
    let mut rows = cases();
    rows.extend(route_cases());
    rows
}

/// The rows `--compare-http` sends against a live dashboard: every row a
/// served checkout answers the way its recording records it, plus the two rows
/// the comparison reads from the checkout's own documents — its goal document
/// and its decision records. A row `Live::Fixture` names installation state,
/// and a parameterized row carries the corpus's fixture identity, so neither is
/// sent; `cargo test -p devboard-contract` replays both against the fixture.
pub fn live_cases() -> Vec<Case> {
    let mut rows = all_cases();
    rows.retain(|case| case.live != Live::Fixture && !case.path.contains('{'));
    rows
}

/// The served checkout's own documents a live comparison reads instead of a
/// recording: the goal document the dashboard serves and the directory of
/// decision records it lists.
pub struct Installation {
    pub goal_file: PathBuf,
    pub adrs_dir: PathBuf,
}

/// One recorded answer: what the fixture dashboard answered for one row.
#[derive(Debug, Clone)]
pub struct Recording {
    pub name: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    /// The answer's body: a JSON document when the answer was JSON, the text
    /// itself otherwise.
    pub body: Value,
}

impl Recording {
    fn from_json(value: &Value, source: &Path) -> Result<Self, String> {
        let text = |field: &str| {
            value
                .get(field)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("{}: no {field}", source.display()))
        };
        let status = value
            .get("status")
            .and_then(Value::as_u64)
            .and_then(|status| u16::try_from(status).ok())
            .ok_or_else(|| format!("{}: no status", source.display()))?;
        let body = value
            .get("body")
            .cloned()
            .ok_or_else(|| format!("{}: no body", source.display()))?;
        Ok(Self {
            name: text("name")?,
            method: text("method")?,
            path: text("path")?,
            status,
            body,
        })
    }

    fn to_json(&self) -> Value {
        let mut object = serde_json::Map::new();
        object.insert("name".to_string(), Value::String(self.name.clone()));
        object.insert("method".to_string(), Value::String(self.method.clone()));
        object.insert("path".to_string(), Value::String(self.path.clone()));
        object.insert("status".to_string(), Value::from(self.status));
        object.insert("body".to_string(), self.body.clone());
        Value::Object(object)
    }
}

/// The recorded corpus, one entry per table row.
#[derive(Default)]
pub struct Corpus {
    recordings: BTreeMap<String, Recording>,
}

impl Corpus {
    /// Reads every recording under one directory.
    pub fn load(directory: &Path) -> Result<Self, String> {
        let mut recordings = BTreeMap::new();
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        for entry in entries {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let recording = Recording::from_json(&value, &path)?;
            if path.file_stem().and_then(|value| value.to_str()) != Some(recording.name.as_str()) {
                return Err(format!(
                    "{}: the file name does not name {}",
                    path.display(),
                    recording.name
                ));
            }
            if recordings
                .insert(recording.name.clone(), recording)
                .is_some()
            {
                return Err(format!(
                    "{}: a second recording for one row",
                    path.display()
                ));
            }
        }
        Ok(Self { recordings })
    }

    /// Writes every recording, one file per row, and removes every other
    /// recording the directory holds: after this call the directory names
    /// exactly the rows this corpus carries, so a renamed or removed row
    /// leaves no stale file behind for a later load to read back.
    pub fn write(&self, directory: &Path) -> Result<(), String> {
        std::fs::create_dir_all(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        for recording in self.recordings.values() {
            let path = directory.join(format!("{}.json", recording.name));
            let mut text = serde_json::to_string_pretty(&recording.to_json())
                .map_err(|error| format!("{}: {error}", path.display()))?;
            text.push('\n');
            std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        self.remove_unheld(directory)
    }

    /// Removes every `*.json` file in `directory` whose file stem names no
    /// recording. Another file the directory holds is left alone: the corpus
    /// owns the recordings, not the directory's whole contents.
    fn remove_unheld(&self, directory: &Path) -> Result<(), String> {
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        for entry in entries {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let stem = path.file_stem().and_then(|value| value.to_str());
            if stem.is_some_and(|stem| self.recordings.contains_key(stem)) {
                continue;
            }
            std::fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Ok(())
    }

    /// Adds one recording, replacing the row of the same name.
    pub fn insert(&mut self, recording: Recording) {
        self.recordings.insert(recording.name.clone(), recording);
    }

    pub fn get(&self, name: &str) -> Option<&Recording> {
        self.recordings.get(name)
    }

    pub fn len(&self) -> usize {
        self.recordings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.recordings.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.recordings.keys().map(String::as_str)
    }
}

/// One allowlist entry: the field every comparison ignores, the key of the
/// object that holds it when the entry is not installation-wide, and the
/// reason it cannot be equal across two runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedField {
    pub name: String,
    /// The key of the object holding the field, or `None` for an entry that
    /// applies at every depth.
    pub at: Option<String>,
}

/// Every field a comparison ignores: its name, the parent key it is limited
/// to, and its reason. An empty allowlist ignores nothing.
#[derive(Default)]
pub struct Allowlist {
    fields: Vec<AllowedField>,
}

impl Allowlist {
    /// Reads the allowlist a comparison applies.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let entries = value
            .get("fields")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{}: no fields", path.display()))?;
        let mut fields = Vec::new();
        for entry in entries {
            if let Some(unknown) = entry.as_object().and_then(|object| {
                object
                    .keys()
                    .find(|key| !matches!(key.as_str(), "name" | "reason" | "at"))
            }) {
                return Err(format!(
                    "{}: an entry carries {unknown}, which is not name, reason, or at",
                    path.display()
                ));
            }
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{}: a field with no name", path.display()))?;
            let reason = entry
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if reason.trim().is_empty() {
                return Err(format!("{}: {name} has no reason", path.display()));
            }
            let at = match entry.get("at") {
                None => None,
                Some(Value::String(at)) if !at.trim().is_empty() => Some(at.to_string()),
                Some(_) => {
                    return Err(format!(
                        "{}: {name} has an at that is not a parent key",
                        path.display()
                    ));
                }
            };
            let field = AllowedField {
                name: name.to_string(),
                at,
            };
            if fields.contains(&field) {
                return Err(format!("{}: {name} is listed twice", path.display()));
            }
            fields.push(field);
        }
        Ok(Self { fields })
    }

    /// True when a comparison ignores this field's value. `parent` is the key
    /// of the object that holds the field, with an array transparent, or
    /// `None` at the body's top level.
    pub fn contains(&self, name: &str, parent: Option<&str>) -> bool {
        self.fields.iter().any(|field| {
            field.name == name && field.at.as_deref().is_none_or(|at| Some(at) == parent)
        })
    }

    /// Every entry, as its field name and the parent key it is limited to.
    pub fn entries(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.fields
            .iter()
            .map(|field| (field.name.as_str(), field.at.as_deref()))
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

/// One HTTP client for the replay.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_gzip()
        .build()
        .expect("an HTTP client")
}

/// Runs the live table against one dashboard base URL: every row the served
/// checkout answers the way its recording records it, and the goal and records
/// rows against the documents the checkout itself names.
pub async fn run(
    base: &str,
    corpus: &Corpus,
    allowlist: &Allowlist,
    installation: &Installation,
) -> Vec<Result<Observed, String>> {
    let client = client();
    let mut results = Vec::new();
    for case in live_cases() {
        results.push(run_live(&client, base, corpus, allowlist, installation, &case).await);
    }
    results
}

/// Sends one live row and compares its answer: with its recording for a row
/// that names nothing of the installation, and with the checkout's own
/// document for the goal and records rows.
async fn run_live(
    client: &reqwest::Client,
    base: &str,
    corpus: &Corpus,
    allowlist: &Allowlist,
    installation: &Installation,
    case: &Case,
) -> Result<Observed, String> {
    let recording = corpus
        .get(case.name)
        .ok_or_else(|| format!("{}: no recording", case.name))?;
    let observed = send(client, base, case).await?;
    match case.live {
        Live::Recorded => check(case, recording, allowlist, &observed)?,
        Live::GoalDocument => {
            let goal = match devboard::goal::read_goal(&installation.goal_file).await {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                // The document exists, so an unreadable one is this row's
                // failure and never an empty document to compare with.
                Err(error) => {
                    return Err(format!(
                        "{}: {}: {error}",
                        case.name,
                        installation.goal_file.display()
                    ))
                }
            };
            compare_goal(
                case,
                recording.status,
                &goal,
                &installation.goal_file,
                &observed,
            )?;
        }
        Live::RecordsDocument => {
            let (records, next) = devboard::records::read_records(&installation.adrs_dir)
                .map_err(|error| format!("{}: {error}", installation.adrs_dir.display()))?;
            compare_records(case, recording.status, &records, &next, &observed)?;
        }
        Live::Fixture => {
            return Err(format!(
                "{}: a fixture-only row reached the live table",
                case.name
            ))
        }
    }
    Ok(observed)
}

/// Compares the goal frame a live dashboard serves with the checkout's goal
/// document. A dashboard may send goal-authoring and goal-run frames beside it,
/// and those name installation state, so only the goal frame is compared.
fn compare_goal(
    case: &Case,
    status: u16,
    goal: &str,
    document: &Path,
    observed: &Observed,
) -> Result<(), String> {
    check_status(case, status, observed)?;
    let parsed: Value = serde_json::from_str(&observed.body)
        .map_err(|error| format!("{}: the body is not JSON: {error}", case.name))?;
    let frames = parsed
        .get("frames")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            format!(
                "{}: the body is not the frames envelope: {}",
                case.name, observed.body
            )
        })?;
    let mut goals = frames
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("goal"));
    let frame = goals
        .next()
        .ok_or_else(|| format!("{}: the answer carries no goal frame", case.name))?;
    if goals.next().is_some() {
        return Err(format!("{}: the answer carries two goal frames", case.name));
    }
    let served = frame
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{}: the goal frame carries no text", case.name))?;
    if served != goal {
        let at = served
            .bytes()
            .zip(goal.bytes())
            .position(|(left, right)| left != right)
            .unwrap_or_else(|| served.len().min(goal.len()));
        return Err(format!(
            "{}: the served goal text differs from {} at byte {at} \
             ({} served, {} derived bytes)",
            case.name,
            document.display(),
            served.len(),
            goal.len()
        ));
    }
    check_vary(case, observed)
}

/// The page `/records` serves when the request names no limit: the dashboard's
/// largest page.
const RECORD_PAGE: usize = 200;

/// Compares the records frame a live dashboard serves with the checkout's
/// records, and the pagination wrapper around it. The wrapper's page links name
/// the listener the request reached, so their values are not compared — only
/// their presence and type.
fn compare_records(
    case: &Case,
    status: u16,
    records: &[Value],
    next: &Value,
    observed: &Observed,
) -> Result<(), String> {
    check_status(case, status, observed)?;
    let parsed: Value = serde_json::from_str(&observed.body)
        .map_err(|error| format!("{}: the body is not JSON: {error}", case.name))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{}: the body is not the frames envelope", case.name))?;
    let frames = object
        .get("frames")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{}: the body is not the frames envelope", case.name))?;
    let mut answers = frames
        .iter()
        .filter(|frame| frame.get("type").and_then(Value::as_str) == Some("records"));
    let frame = answers
        .next()
        .ok_or_else(|| format!("{}: the answer carries no records frame", case.name))?;
    if answers.next().is_some() {
        return Err(format!(
            "{}: the answer carries two records frames",
            case.name
        ));
    }
    let page: Vec<Value> = records.iter().take(RECORD_PAGE).cloned().collect();
    let recorded = serde_json::json!({
        "type": "records",
        "records": page,
        "next": next,
    });
    compare_value(
        case.name,
        "frames.0.",
        Some("frames"),
        &recorded,
        frame,
        &Allowlist::default(),
    )?;
    for link in ["self", "next", "prev"] {
        let Some(value) = object.get(link) else {
            return Err(format!("{}: the answer carries no {link}", case.name));
        };
        let typed = if link == "self" {
            value.is_string()
        } else {
            value.is_null() || value.is_string()
        };
        if !typed {
            return Err(format!(
                "{}: the answer carries {link} as {}",
                case.name,
                json_type(value)
            ));
        }
    }
    if let Some(extra) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "frames" | "self" | "next" | "prev"))
    {
        return Err(format!(
            "{}: the answer carries {extra}, which the wrapper does not name",
            case.name
        ));
    }
    check_vary(case, observed)
}

/// Sends one row's request and returns the answer, without comparing it.
pub async fn send(client: &reqwest::Client, base: &str, case: &Case) -> Result<Observed, String> {
    let mut headers = HeaderMap::new();
    match case.headers {
        HeaderSpec::None => {}
        HeaderSpec::Host(host) => {
            headers.insert(HOST, HeaderValue::from_static(host));
        }
        HeaderSpec::Origin(origin) => {
            headers.insert(ORIGIN, HeaderValue::from_static(origin));
        }
        HeaderSpec::FlowId(flow_id) => {
            headers.insert(
                "x-flow-id",
                HeaderValue::from_str(flow_id).map_err(|error| error.to_string())?,
            );
        }
        HeaderSpec::Gzip => {
            headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
        }
        HeaderSpec::EmptyHost => {
            headers.insert(HOST, HeaderValue::from_static(""));
        }
        HeaderSpec::Upgrade => {
            headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
            headers.insert("connection", HeaderValue::from_static("Upgrade"));
            headers.insert(
                "sec-websocket-key",
                HeaderValue::from_static("dGhlIHNhbXBsZSBub25jZQ=="),
            );
            headers.insert("sec-websocket-version", HeaderValue::from_static("13"));
        }
    }
    let request = client
        .request(case.method.clone(), format!("{base}{}", case.request_path))
        .headers(headers);
    let response = request.send().await.map_err(|error| format!("{error}"))?;
    let status = response.status().as_u16();
    let mut observed = BTreeMap::new();
    for (name, value) in response.headers() {
        observed.insert(name.to_string(), value.to_str().unwrap_or("").to_string());
    }
    let mut body = response
        .bytes()
        .await
        .map_err(|error| error.to_string())?
        .to_vec();
    let mut decoded = None;
    if observed.get("content-encoding").map(String::as_str) == Some("gzip") {
        use std::io::Read as _;
        let mut decoder = flate2::read::GzDecoder::new(body.as_slice());
        let mut text = Vec::new();
        decoder
            .read_to_end(&mut text)
            .map_err(|error| error.to_string())?;
        decoded = Some(String::from_utf8_lossy(&text).into_owned());
        body = text;
    }
    let text = decoded.unwrap_or_else(|| String::from_utf8_lossy(&body).into_owned());
    let observed = Observed {
        name: case.name,
        status,
        headers: observed,
        body: text,
    };
    Ok(observed)
}

/// Asserts one answer against its recording and the row's contract headers.
pub fn check(
    case: &Case,
    recording: &Recording,
    allowlist: &Allowlist,
    observed: &Observed,
) -> Result<(), String> {
    check_status(case, recording.status, observed)?;
    match case.answer {
        Answer::Exact => compare_body(case, &recording.body, &observed.body, allowlist)?,
        Answer::Envelope => assert_envelope(case, &observed.body)?,
    }
    check_vary(case, observed)
}

/// Asserts the answer's status and the row's contract headers.
fn check_status(case: &Case, status: u16, observed: &Observed) -> Result<(), String> {
    if observed.status != status {
        return Err(format!(
            "{}: recorded status {}, got {}",
            case.name, status, observed.status
        ));
    }
    if let Some(allow) = case.expect_allow {
        if observed.header("allow") != Some(allow) {
            return Err(format!(
                "{}: expected Allow {allow}, got {:?}",
                case.name,
                observed.header("allow")
            ));
        }
    }
    if case.expect_gzip && observed.header("content-encoding") != Some("gzip") {
        return Err(format!(
            "{}: expected gzip, got {:?}",
            case.name,
            observed.header("content-encoding")
        ));
    }
    Ok(())
}

/// Asserts a served body carries the `Vary` header its representation needs.
fn check_vary(case: &Case, observed: &Observed) -> Result<(), String> {
    if observed.status == StatusCode::OK.as_u16()
        && observed.body != "[]"
        && observed.header("vary") != Some("Accept-Encoding")
    {
        return Err(format!("{}: expected Vary: Accept-Encoding", case.name));
    }
    Ok(())
}

/// Asserts that an answer is the one frames envelope and carries nothing else.
fn assert_envelope(case: &Case, served: &str) -> Result<(), String> {
    let parsed: Value = serde_json::from_str(served)
        .map_err(|error| format!("{}: the body is not JSON: {error}", case.name))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{}: the body is not the frames envelope", case.name))?;
    if object.len() != 1 || !matches!(object.get("frames"), Some(Value::Array(_))) {
        return Err(format!(
            "{}: the body is not the frames envelope: {served}",
            case.name
        ));
    }
    Ok(())
}

/// Compares one answer's body with its recording. A recorded JSON document is
/// compared field by field, apart from the allowlisted fields; a recorded text
/// body is compared as text.
fn compare_body(
    case: &Case,
    recorded: &Value,
    served: &str,
    allowlist: &Allowlist,
) -> Result<(), String> {
    if let Value::String(text) = recorded {
        if served == text {
            return Ok(());
        }
        return Err(format!(
            "{}: recorded body {text:?}, served {served:?}",
            case.name
        ));
    }
    let parsed: Value = serde_json::from_str(served)
        .map_err(|error| format!("{}: the body is not JSON: {error}", case.name))?;
    compare_value(case.name, "", None, recorded, &parsed, allowlist)
}

fn compare_value(
    name: &str,
    at: &str,
    parent: Option<&str>,
    recorded: &Value,
    served: &Value,
    allowlist: &Allowlist,
) -> Result<(), String> {
    match (recorded, served) {
        (Value::Object(recorded), Value::Object(served)) => {
            for (key, value) in recorded {
                let Some(other) = served.get(key) else {
                    return Err(format!("{name}: the answer has no {at}{key}"));
                };
                if allowlist.contains(key, parent) {
                    // A recorded null names no type to compare: the field is
                    // asserted present, and its value is ignored.
                    if !value.is_null() && json_type(value) != json_type(other) {
                        return Err(format!(
                            "{name}: {at}{key} is recorded as {}, served as {}",
                            json_type(value),
                            json_type(other)
                        ));
                    }
                } else {
                    compare_value(
                        name,
                        &format!("{at}{key}."),
                        Some(key),
                        value,
                        other,
                        allowlist,
                    )?;
                }
            }
            if let Some(extra) = served.keys().find(|key| !recorded.contains_key(*key)) {
                return Err(format!(
                    "{name}: the answer carries {at}{extra}, which the recording does not name"
                ));
            }
            Ok(())
        }
        (Value::Array(recorded), Value::Array(served)) => {
            if recorded.len() != served.len() {
                return Err(format!(
                    "{name}: {at} is recorded with {} entries, served with {}",
                    recorded.len(),
                    served.len()
                ));
            }
            for (index, (recorded, served)) in recorded.iter().zip(served).enumerate() {
                compare_value(
                    name,
                    &format!("{at}{index}."),
                    parent,
                    recorded,
                    served,
                    allowlist,
                )?;
            }
            Ok(())
        }
        _ => {
            if recorded == served {
                Ok(())
            } else {
                Err(format!("{name}: {at} recorded {recorded}, served {served}"))
            }
        }
    }
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_served_route_has_a_table_row() {
        let names: std::collections::BTreeSet<&str> =
            all_cases().iter().map(|case| case.name).collect();
        for route in devboard::rest::ROUTES {
            assert!(names.contains(route.command), "{} has a row", route.command);
        }
        assert!(names.contains("ws-get-refused"));
        assert!(names.contains("feedback-gone"));
    }

    fn case(answer: Answer) -> Case {
        let mut case = row(
            "synthetic",
            Method::GET,
            "/synthetic",
            HeaderSpec::None,
            200,
            None,
            false,
        );
        case.answer = answer;
        case
    }

    fn recording(body: Value) -> Recording {
        Recording {
            name: "synthetic".to_string(),
            method: "GET".to_string(),
            path: "/synthetic".to_string(),
            status: 200,
            body,
        }
    }

    #[test]
    fn a_write_removes_a_recording_the_corpus_no_longer_names() {
        let directory = crate::fixture::harness_root()
            .join(".test-tmp")
            .join(format!("corpus-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        std::fs::write(directory.join("old-row.json"), "{}\n").expect("a stale recording");
        std::fs::write(directory.join("notes.txt"), "kept\n").expect("a non-recording file");
        let mut corpus = Corpus::default();
        corpus.insert(recording(serde_json::json!({ "ok": true })));
        corpus.write(&directory).expect("the corpus writes");
        let mut names: Vec<String> = std::fs::read_dir(&directory)
            .expect("the scratch directory")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(names, ["notes.txt", "synthetic.json"]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn observed(body: &str) -> Observed {
        let mut headers = BTreeMap::new();
        headers.insert("vary".to_string(), "Accept-Encoding".to_string());
        Observed {
            name: "synthetic",
            status: 200,
            headers,
            body: body.to_string(),
        }
    }

    fn allowlist(names: &[&str]) -> Allowlist {
        Allowlist {
            fields: names
                .iter()
                .map(|name| AllowedField {
                    name: name.to_string(),
                    at: None,
                })
                .collect(),
        }
    }

    #[test]
    fn the_live_table_skips_every_row_that_names_the_installation() {
        let live: std::collections::BTreeSet<&str> =
            live_cases().iter().map(|case| case.name).collect();
        for answered in [
            "ready-get",
            "records-get",
            "getGoal",
            "getProject",
            "agent-run-get",
        ] {
            assert!(
                live.contains(answered),
                "{answered} is answered as recorded"
            );
        }
        for skipped in [
            "static-document",
            "reports-disabled",
            "flows-get",
            "flows-get-restoring",
            "agent-runs-get",
            "getSkills",
            "getInstalledSkills",
            "getMcpTools",
            "getComplexity",
            "getResources",
            "getIssues",
            "getGoalDrafts",
            "getAgents",
            "getCodebase",
            "getProviders",
            "getVersion",
        ] {
            assert!(
                !live.contains(skipped),
                "{skipped} names the fixture installation"
            );
        }
        assert!(
            live_cases().iter().all(|case| !case.path.contains('{')),
            "a parameterized row keeps its fixture identity"
        );
    }

    #[test]
    fn a_live_goal_frame_must_match_the_goal_document() {
        let case = row(
            "getGoal",
            Method::GET,
            "/goal",
            HeaderSpec::None,
            200,
            None,
            false,
        );
        compare_goal(
            &case,
            200,
            "# Contract goal\n",
            Path::new("GOAL.md"),
            &observed(r##"{"frames":[{"type":"goal","text":"# Contract goal\n"}]}"##),
        )
        .expect("the served text names the document");
        let error = compare_goal(
            &case,
            200,
            "# Contract goal\n",
            Path::new("GOAL.md"),
            &observed(r##"{"frames":[{"type":"goal","text":"# Contract goa1\n"}]}"##),
        )
        .expect_err("a one-byte change diverges");
        assert!(error.contains("getGoal"), "{error}");
        assert!(error.contains("differs from GOAL.md"), "{error}");
        compare_goal(
            &case,
            200,
            "a",
            Path::new("GOAL.md"),
            &observed(r#"{"frames":[{"type":"goal","text":"a"},{"type":"goalDraft","path":"x"}]}"#),
        )
        .expect("a frame beside the goal names installation state");
        let error = compare_goal(
            &case,
            200,
            "a",
            Path::new("GOAL.md"),
            &observed(r#"{"frames":[]}"#),
        )
        .expect_err("a missing goal frame diverges");
        assert!(error.contains("no goal frame"), "{error}");
    }

    #[test]
    fn a_changed_answer_fails_the_comparison() {
        let recorded = recording(serde_json::json!({"frames": [{"type": "goal", "text": "a"}]}));
        let error = check(
            &case(Answer::Exact),
            &recorded,
            &allowlist(&[]),
            &observed(r#"{"frames":[{"type":"goal","text":"b"}]}"#),
        )
        .expect_err("a changed text diverges");
        assert!(error.contains("frames.0.text"), "{error}");
    }

    #[test]
    fn an_allowlisted_field_keeps_its_presence_and_type() {
        let recorded = recording(serde_json::json!({"pid": 0, "live": true}));
        let allowed = allowlist(&["pid", "live"]);
        check(
            &case(Answer::Exact),
            &recorded,
            &allowed,
            &observed(r#"{"pid":123,"live":false}"#),
        )
        .expect("a per-run value is ignored");
        let error = check(
            &case(Answer::Exact),
            &recorded,
            &allowed,
            &observed(r#"{"pid":"123","live":false}"#),
        )
        .expect_err("a changed type diverges");
        assert!(error.contains("pid"), "{error}");
        let error = check(
            &case(Answer::Exact),
            &recorded,
            &allowed,
            &observed(r#"{"live":false}"#),
        )
        .expect_err("a missing field diverges");
        assert!(error.contains("pid"), "{error}");
    }

    #[test]
    fn a_recorded_null_allowlisted_field_keeps_its_presence() {
        let recorded = recording(serde_json::json!({"latest": null}));
        let allowed = allowlist(&["latest"]);
        check(
            &case(Answer::Exact),
            &recorded,
            &allowed,
            &observed(r#"{"latest":"1.2.3"}"#),
        )
        .expect("a null recording names no type");
        check(
            &case(Answer::Exact),
            &recorded,
            &allowed,
            &observed(r#"{}"#),
        )
        .expect_err("a missing field diverges");
    }

    #[test]
    fn a_scoped_allowlist_entry_ignores_only_its_own_location() {
        let scoped = Allowlist {
            fields: vec![AllowedField {
                name: "error".to_string(),
                at: Some("prompt".to_string()),
            }],
        };
        let recorded = recording(serde_json::json!({
            "prompt": {"error": ""},
            "state": {"error": null}
        }));
        check(
            &case(Answer::Exact),
            &recorded,
            &scoped,
            &observed(
                r#"{"prompt":{"error":"ENOENT: no such file: /abs/fixture"},"state":{"error":null}}"#,
            ),
        )
        .expect("the prompt's diagnostic names the fixture installation");
        let error = check(
            &case(Answer::Exact),
            &recorded,
            &scoped,
            &observed(
                r#"{"prompt":{"error":"ENOENT: no such file: /abs/fixture"},"state":{"error":"read_artifacts failed"}}"#,
            ),
        )
        .expect_err("the same field beside prompt is compared");
        assert!(error.contains("state.error"), "{error}");
        let error = check(
            &case(Answer::Exact),
            &recording(serde_json::json!({"error": null})),
            &scoped,
            &observed(r#"{"error":"read_artifacts failed"}"#),
        )
        .expect_err("the entry names no top-level field");
        assert!(error.contains("error"), "{error}");
    }

    #[test]
    fn an_answer_field_the_recording_does_not_name_fails() {
        let recorded = recording(serde_json::json!({"frames": []}));
        let error = check(
            &case(Answer::Exact),
            &recorded,
            &allowlist(&[]),
            &observed(r#"{"frames":[],"extra":1}"#),
        )
        .expect_err("an extra field diverges");
        assert!(error.contains("extra"), "{error}");
    }

    #[test]
    fn an_envelope_row_compares_the_envelope_only() {
        let recorded = recording(serde_json::json!({"frames": []}));
        check(
            &case(Answer::Envelope),
            &recorded,
            &allowlist(&[]),
            &observed(r#"{"frames":[{"type":"codebaseError"}]}"#),
        )
        .expect("the frames of an envelope row are not pinned");
        let error = check(
            &case(Answer::Envelope),
            &recorded,
            &allowlist(&[]),
            &observed(r#"{"status":400,"title":"Bad Request"}"#),
        )
        .expect_err("a non-envelope body diverges");
        assert!(error.contains("frames envelope"), "{error}");
    }
}
