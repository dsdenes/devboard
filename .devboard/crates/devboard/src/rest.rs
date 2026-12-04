//! The resource-oriented REST transport.
//!
//! Every action the browser used to send as a socket frame is one operation
//! here: a method, a root path, and the command the dashboard dispatches. A
//! request answers the frames the dispatcher produced, wrapped in one JSON
//! envelope, with ETag validation, gzip negotiation, and Problem JSON on every
//! refusal.

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value};
use url::Url;

use crate::app::App;
use crate::command::{command_from_json, Command};
use crate::http::{accepts_gzip, gzip_bytes, request_refusal, Replies, RequestRefusal};

/// Where one command field travels.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum From {
    Path,
    Query,
    Body,
}

/// The JSON shape one body field must carry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Any JSON value; the dispatcher reads it.
    Any,
    /// A JSON boolean.
    Boolean,
    /// A JSON number: a path segment the dispatcher reads as one.
    Number,
}

/// One field the request carries for an operation.
pub struct Field {
    pub from: From,
    /// The name on the wire: a path segment or a snake_case query parameter.
    pub name: &'static str,
    /// The command field the dispatcher reads.
    pub field: &'static str,
    /// True when a request that omits the field is refused.
    pub required: bool,
    /// The JSON shape the value must carry.
    pub kind: Kind,
}

/// Where a creation's `Location` comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Location {
    /// The operation answers no `Location`: it creates no addressable resource.
    None,
    /// The created run's own path, `/agent-runs/{run_id}`, from the run id the
    /// answer's `agentState` frame for the started agent carries.
    AgentRun,
    /// The created draft's own item path, derived from the request path.
    Draft,
}

/// One REST operation.
pub struct Route {
    /// The retired command this operation replaces.
    pub command: &'static str,
    pub method: Method,
    /// The path template, with `{name}` placeholders for path fields.
    pub path: &'static str,
    pub fields: &'static [Field],
    /// The success status.
    pub status: u16,
    /// True when the operation creates a resource.
    pub creation: bool,
    /// Where the answer's `Location` comes from.
    pub location: Location,
}

const fn field(from: From, name: &'static str, field: &'static str) -> Field {
    Field {
        from,
        name,
        field,
        required: false,
        kind: Kind::Any,
    }
}

/// A body field that must be present and a JSON boolean.
const fn required_boolean(name: &'static str, field: &'static str) -> Field {
    Field {
        from: From::Body,
        name,
        field,
        required: true,
        kind: Kind::Boolean,
    }
}

macro_rules! path_field {
    ($name:literal, $field:literal) => {
        field(From::Path, $name, $field)
    };
}

macro_rules! number_path_field {
    ($name:literal, $field:literal) => {
        Field {
            from: From::Path,
            name: $name,
            field: $field,
            required: false,
            kind: Kind::Number,
        }
    };
}

macro_rules! body_field {
    ($name:literal, $field:literal) => {
        field(From::Body, $name, $field)
    };
}

macro_rules! boolean_field {
    ($name:literal, $field:literal) => {
        required_boolean($name, $field)
    };
}

macro_rules! route {
    ($command:literal, $method:ident, $path:literal, [$($field:expr),* $(,)?], $status:literal, $creation:literal) => {
        route!(
            $command,
            $method,
            $path,
            [$($field),*],
            $status,
            $creation,
            Location::None
        )
    };
    ($command:literal, $method:ident, $path:literal, [$($field:expr),* $(,)?], $status:literal, $creation:literal, $location:expr) => {
        Route {
            command: $command,
            method: Method::$method,
            path: $path,
            fields: &[$($field),*],
            status: $status,
            creation: $creation,
            location: $location,
        }
    };
}

/// Every operation the interface invokes. The order is the retired command
/// list; the tests compare the table with `contract/command-map.json`.
pub static ROUTES: &[Route] = &[
    route!("listRecords", GET, "/records", [], 200, false),
    route!("getGoal", GET, "/goal", [], 200, false),
    route!("getProject", GET, "/project", [], 200, false),
    route!("getVersion", GET, "/version", [], 200, false),
    route!("getMcpTools", GET, "/mcp-tools", [], 200, false),
    route!("getOmpCommands", GET, "/omp-commands", [], 200, false),
    route!(
        "getInstalledSkills",
        GET,
        "/installed-skills",
        [],
        200,
        false
    ),
    route!("getComplexity", GET, "/complexity", [], 200, false),
    route!("getResources", GET, "/resources", [], 200, false),
    route!(
        "setResources",
        PUT,
        "/resources",
        [
            body_field!("max_agent_peers", "maxAgentPeers"),
            body_field!("memory_high_mb", "memoryHighMb"),
            body_field!("memory_max_mb", "memoryMaxMb"),
            body_field!("memory_reserve_mb", "memoryReserveMb"),
            body_field!("build_dir", "buildDir"),
        ],
        200,
        false
    ),
    route!(
        "setInstalledSkillEnabled",
        PATCH,
        "/installed-skills/{name}",
        [
            path_field!("name", "name"),
            body_field!("enabled", "enabled"),
        ],
        200,
        false
    ),
    route!(
        "setDeliveryMode",
        PUT,
        "/delivery-mode",
        [
            body_field!("request_id", "requestId"),
            body_field!("mode", "mode")
        ],
        200,
        false
    ),
    route!("getIssues", GET, "/issues", [], 200, false),
    route!(
        "getIssuesRun",
        GET,
        "/issues/runs/{run_id}",
        [path_field!("run_id", "runId")],
        200,
        false
    ),
    route!("startIssues", POST, "/issues/workers", [], 201, true),
    route!("pauseIssues", PATCH, "/issues/workers", [], 200, false),
    route!("resumeIssues", PUT, "/issues/workers", [], 200, false),
    route!("stopIssues", DELETE, "/issues/workers", [], 200, false),
    route!("checkIssues", POST, "/issues/checks", [], 202, true),
    route!(
        "answerIssues",
        POST,
        "/issues/runs/{run_id}/answers",
        [
            path_field!("run_id", "runId"),
            body_field!("id", "id"),
            body_field!("value", "value"),
        ],
        202,
        true
    ),
    route!(
        "closeIssue",
        DELETE,
        "/issues/{number}",
        [number_path_field!("number", "number")],
        200,
        false
    ),
    route!("getGoalDrafts", GET, "/goal-drafts", [], 200, false),
    route!(
        "getGoalDraft",
        GET,
        "/goal-drafts/{path}",
        [path_field!("path", "path")],
        200,
        false
    ),
    route!(
        "startGoalDraft",
        POST,
        "/goal-drafts/{path}/runs",
        [path_field!("path", "path")],
        201,
        true,
        Location::Draft
    ),
    route!(
        "stopGoalDraft",
        DELETE,
        "/goal-drafts/{path}/runs",
        [path_field!("path", "path")],
        200,
        false
    ),
    route!(
        "deleteGoalDraft",
        DELETE,
        "/goal-drafts/{path}",
        [path_field!("path", "path")],
        200,
        false
    ),
    route!(
        "answerGoalDraft",
        POST,
        "/goal-drafts/{path}/answers",
        [
            path_field!("path", "path"),
            body_field!("id", "id"),
            body_field!("value", "value"),
        ],
        202,
        true
    ),
    route!("getAgents", GET, "/agents", [], 200, false),
    route!(
        "getAgent",
        GET,
        "/agents/{id}",
        [path_field!("id", "id")],
        200,
        false
    ),
    route!(
        "refreshAgent",
        POST,
        "/agents/{id}/refreshes",
        [path_field!("id", "id")],
        202,
        true
    ),
    route!(
        "startAgent",
        POST,
        "/agents/{id}/runs",
        [path_field!("id", "id")],
        201,
        true,
        Location::AgentRun
    ),
    route!(
        "stopAgent",
        DELETE,
        "/agents/{id}/runs",
        [path_field!("id", "id")],
        200,
        false
    ),
    route!(
        "setAgentSettings",
        PUT,
        "/agents/{id}/settings",
        [
            path_field!("id", "id"),
            body_field!("minutes", "minutes"),
            body_field!("max_per_hour", "maxPerHour"),
            body_field!("max_pending", "maxPending"),
        ],
        200,
        false
    ),
    route!(
        "disableAgentTimer",
        DELETE,
        "/agents/{id}/timer",
        [path_field!("id", "id")],
        200,
        false
    ),
    route!(
        "getAgentPrompt",
        GET,
        "/agents/{id}/prompt",
        [path_field!("id", "id")],
        200,
        false
    ),
    route!("restartServer", POST, "/server-restarts", [], 202, true),
    route!(
        "startRun",
        POST,
        "/runs",
        [body_field!("file", "file")],
        201,
        true
    ),
    route!("startLifecycle", POST, "/lifecycles", [], 201, true),
    route!("stopLifecycle", DELETE, "/lifecycles", [], 200, false),
    route!("pauseLifecycle", POST, "/lifecycle-pauses", [], 202, true),
    route!(
        "resumeLifecycle",
        DELETE,
        "/lifecycle-pauses",
        [],
        200,
        false
    ),
    route!(
        "setGoalMaxLanes",
        PUT,
        "/goal-lane-limit",
        [body_field!("max_lanes", "maxLanes")],
        200,
        false
    ),
    route!(
        "reviseGoal",
        POST,
        "/goal-revisions",
        [body_field!("request", "request")],
        201,
        true
    ),
    route!("createGoal", POST, "/goal-creations", [], 201, true),
    route!("prepareSkills", POST, "/skill-preparations", [], 201, true),
    route!("getSkills", GET, "/skills", [], 200, false),
    route!(
        "deleteSkill",
        DELETE,
        "/skills/{name}",
        [path_field!("name", "name")],
        200,
        false
    ),
    route!(
        "resetImplementation",
        POST,
        "/implementation-resets",
        [],
        201,
        true
    ),
    route!(
        "createFlowGoal",
        POST,
        "/flows/goals",
        [body_field!("text", "text")],
        201,
        true
    ),
    route!("cancelFlowGoal", DELETE, "/flows/goals", [], 200, false),
    route!("retryFlowGoal", POST, "/flows/goal-resumes", [], 201, false),
    route!(
        "startFlowImplementation",
        POST,
        "/flows/implementations",
        [],
        201,
        true
    ),
    route!(
        "stopFlowImplementation",
        DELETE,
        "/flows/implementations",
        [],
        200,
        false
    ),
    route!(
        "setFlowSurgicalChange",
        PUT,
        "/flows/surgical-change",
        [body_field!("enabled", "enabled")],
        200,
        false
    ),
    route!(
        "retryFlowPr",
        POST,
        "/flows/pull-request-retries",
        [body_field!("number", "number")],
        202,
        true
    ),
    route!(
        "markFlowPrReady",
        PATCH,
        "/flows/pull-requests",
        [body_field!("number", "number")],
        200,
        false
    ),
    route!(
        "mergeFlowPr",
        POST,
        "/flows/pull-request-merges",
        [body_field!("number", "number")],
        202,
        true
    ),
    route!(
        "sendFlowSteering",
        POST,
        "/flows/steering",
        [body_field!("text", "text")],
        202,
        true
    ),
    route!(
        "acceptFlowDecision",
        PATCH,
        "/flows/decisions/{id}",
        [
            path_field!("id", "id"),
            boolean_field!("accepted", "accepted")
        ],
        200,
        false
    ),
    route!(
        "refuseFlowDecision",
        POST,
        "/flows/decision-refusals",
        [body_field!("id", "id"), body_field!("reason", "reason"),],
        202,
        true
    ),
    route!(
        "openFlowDecision",
        POST,
        "/flows/decision-opens",
        [body_field!("id", "id")],
        202,
        true
    ),
    route!(
        "closeFlowDecision",
        DELETE,
        "/flows/decision-opens",
        [],
        200,
        false
    ),
    route!(
        "sendFlowConversation",
        POST,
        "/flows/conversations/messages",
        [body_field!("text", "text")],
        202,
        true
    ),
    route!(
        "sendFlowConclusion",
        POST,
        "/flows/conclusions",
        [body_field!("text", "text")],
        202,
        true
    ),
    route!(
        "dismissFlowBlocker",
        DELETE,
        "/flows/blockers/{id}",
        [path_field!("id", "id")],
        200,
        false
    ),
    route!(
        "flowAnswer",
        POST,
        "/flows/answers",
        [
            body_field!("id", "id"),
            body_field!("value", "value"),
            body_field!("target", "target"),
        ],
        202,
        true
    ),
    route!(
        "answer",
        POST,
        "/answers",
        [
            body_field!("id", "id"),
            body_field!("value", "value"),
            body_field!("lane", "lane"),
        ],
        202,
        true
    ),
    route!("codebaseProject", POST, "/codebases/scans", [], 201, true),
    route!(
        "codebaseAgent",
        POST,
        "/codebases/agent-scans",
        [body_field!("agent", "agent"), body_field!("count", "count")],
        201,
        true
    ),
    route!(
        "saveCodebaseRemote",
        POST,
        "/codebases/remotes",
        [body_field!("url", "url")],
        201,
        true
    ),
    route!(
        "switchCodebaseRemote",
        PATCH,
        "/codebases/remotes",
        [body_field!("url", "url")],
        200,
        false
    ),
    route!(
        "removeCodebaseRemote",
        DELETE,
        "/codebases/remotes/{url}",
        [path_field!("url", "url")],
        200,
        false
    ),
    route!(
        "clearCodebaseRemote",
        DELETE,
        "/codebases/remote-selections",
        [],
        200,
        false
    ),
    route!("stopCodebase", DELETE, "/codebases/scans", [], 200, false),
    route!(
        "answerCodebase",
        POST,
        "/codebases/answers",
        [body_field!("id", "id"), body_field!("value", "value"),],
        202,
        true
    ),
    route!(
        "startCodebaseSetup",
        POST,
        "/codebases/setup-scans",
        [body_field!("step", "step")],
        201,
        true
    ),
    route!(
        "stopCodebaseSetup",
        DELETE,
        "/codebases/setup-scans",
        [],
        200,
        false
    ),
    route!("getCodebase", GET, "/codebases/workspace", [], 200, false),
    route!(
        "confirmGlossaryTerm",
        PUT,
        "/codebases/glossary-terms/{id}",
        [path_field!("id", "id"), body_field!("context", "context"),],
        200,
        false
    ),
    route!(
        "rejectGlossaryTerm",
        DELETE,
        "/codebases/glossary-terms/{id}",
        [
            path_field!("id", "id"),
            body_field!("context", "context"),
            body_field!("reason", "reason"),
        ],
        200,
        false
    ),
    route!(
        "ask",
        POST,
        "/inquiries/conversations",
        [
            body_field!("conversation_id", "conversationId"),
            body_field!("question", "question"),
            body_field!("context", "context"),
        ],
        201,
        true
    ),
    route!(
        "getInquiry",
        GET,
        "/inquiries/conversations/{conversation_id}",
        [path_field!("conversation_id", "conversationId")],
        200,
        false
    ),
    route!(
        "closeAsk",
        DELETE,
        "/inquiries/conversations/{conversation_id}",
        [path_field!("conversation_id", "conversationId")],
        200,
        false
    ),
    route!("getProviders", GET, "/providers", [], 200, false),
    route!(
        "createProvider",
        POST,
        "/providers",
        [
            body_field!("request_id", "requestId"),
            body_field!("provider", "provider"),
            body_field!("label", "label"),
            body_field!("key", "key"),
        ],
        201,
        true
    ),
    route!(
        "saveProvider",
        PUT,
        "/providers/{id}",
        [
            path_field!("id", "id"),
            body_field!("request_id", "requestId"),
            body_field!("provider", "provider"),
            body_field!("label", "label"),
            body_field!("key", "key"),
        ],
        200,
        false
    ),
    route!(
        "deleteProvider",
        DELETE,
        "/providers/{id}",
        [
            path_field!("id", "id"),
            body_field!("request_id", "requestId"),
        ],
        200,
        false
    ),
    route!(
        "setProviderEnabled",
        PATCH,
        "/providers/{id}",
        [
            path_field!("id", "id"),
            body_field!("request_id", "requestId"),
            body_field!("enabled", "enabled"),
        ],
        200,
        false
    ),
    route!(
        "refreshProviders",
        POST,
        "/provider-refreshes",
        [],
        202,
        true
    ),
];

/// Whether one first path segment belongs to the REST surface.
///
/// A path under such a root is an operation request, never a file: the static
/// surface must not answer one as a missing document.
pub fn serves_root(segment: &str) -> bool {
    ROUTES.iter().any(|route| {
        route
            .path
            .trim_start_matches('/')
            .split('/')
            .next()
            .is_some_and(|root| root == segment)
    })
}

/// The methods one path serves, in the order the table lists them.
pub fn methods_for_path(path: &str) -> Vec<&'static str> {
    let mut methods = Vec::new();
    for route in ROUTES {
        if match_template(route.path, path).is_some() {
            let method = route.method.as_str();
            if !methods.contains(&method) {
                methods.push(method);
            }
            if route.method == Method::GET && !methods.contains(&"HEAD") {
                methods.push("HEAD");
            }
        }
    }
    methods
}

/// Splits a path into percent-decoded segments.
fn path_segments(path: &str) -> Option<Vec<String>> {
    if path == "/" || path.is_empty() {
        return None;
    }
    if path.ends_with('/') {
        return None;
    }
    let raw = path.strip_prefix('/').unwrap_or(path);
    let mut segments = Vec::new();
    for segment in raw.split('/') {
        if segment.is_empty() {
            return None;
        }
        segments.push(percent_decode(segment)?);
    }
    Some(segments)
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let hex = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex(*bytes.get(index + 1)?)?;
            let low = hex(*bytes.get(index + 2)?)?;
            out.push(high * 16 + low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Matches one template against decoded path segments, returning the fields.
fn match_template<'a>(template: &'a str, path: &str) -> Option<Vec<(&'a str, String)>> {
    let template_segments: Vec<&str> = template
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let path_segments = path_segments(path)?;
    if template_segments.len() != path_segments.len() {
        return None;
    }
    let mut captures = Vec::new();
    for (template_segment, actual) in template_segments.iter().zip(path_segments.iter()) {
        if let Some(name) = template_segment
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        {
            if actual.is_empty() {
                return None;
            }
            captures.push((name, actual.clone()));
        } else if template_segment != actual {
            return None;
        }
    }
    Some(captures)
}

/// One matched route with its path parameters.
struct Matched<'a> {
    route: &'a Route,
    captures: Vec<(&'static str, String)>,
}

fn match_route(method: &Method, path: &str) -> Option<Matched<'static>> {
    let wanted = if *method == Method::HEAD {
        Method::GET
    } else {
        method.clone()
    };
    for route in ROUTES {
        if route.method != wanted {
            continue;
        }
        if let Some(captures) = match_template(route.path, path) {
            return Some(Matched { route, captures });
        }
    }
    None
}

/// Reads one JSON object from the request body.
async fn read_object(body: Body) -> Result<Map<String, Value>, String> {
    let bytes = axum::body::to_bytes(body, 1024 * 1024)
        .await
        .map_err(|_| "The request body could not be read.".to_string())?;
    if bytes.is_empty() {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| "The request body is not valid JSON.".to_string())?;
    match value {
        Value::Object(object) => Ok(object),
        _ => Err("The request body must be a JSON object.".to_string()),
    }
}

/// Parses a query or path value into the JSON shape the dispatcher reads.
fn scalar(text: &str) -> Value {
    if text == "null" {
        return Value::Null;
    }
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if value.is_boolean() || value.is_number() {
            return value;
        }
    }
    Value::String(text.to_string())
}

/// Reads one path field from the matched captures as the kind it declares.
///
/// A path segment is text on the wire, so only a field that declares
/// `Kind::Number` is parsed into a JSON number; every other path field arrives
/// as the string the URL carried.
fn path_value(matched: &Matched<'static>, field: &Field) -> Result<Value, String> {
    let text = matched
        .captures
        .iter()
        .find(|(name, _)| *name == field.name)
        .map(|(_, value)| value.as_str())
        .ok_or_else(|| format!("The request path has no {}.", field.name))?;
    if field.kind != Kind::Number {
        return Ok(Value::String(text.to_string()));
    }
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_number)
        .ok_or_else(|| format!("The request path {} must be a number.", field.name))
}

/// Builds one command object from the request pieces.
fn build_command(
    matched: &Matched<'static>,
    query: &[(String, String)],
    body: &Map<String, Value>,
) -> Result<Command, String> {
    let mut object = Map::new();
    object.insert(
        "type".to_string(),
        Value::String(matched.route.command.to_string()),
    );
    for field in matched.route.fields {
        let value = match field.from {
            From::Path => path_value(matched, field)?,
            From::Query => match query
                .iter()
                .find(|(name, _)| name == field.name)
                .map(|(_, value)| value)
            {
                Some(value) => scalar(value),
                None => return Err(format!("The query parameter {} is required.", field.name)),
            },
            From::Body => {
                let value = body.get(field.name).or_else(|| body.get(field.field));
                let value = match value {
                    Some(value) => value,
                    None if field.required => {
                        return Err(format!("The request body has no {}.", field.name))
                    }
                    None => continue,
                };
                if field.kind == Kind::Boolean && !value.is_boolean() {
                    return Err(format!(
                        "The request body {} must be a boolean.",
                        field.name
                    ));
                }
                value.clone()
            }
        };
        object.insert(field.field.to_string(), value);
    }
    let text = serde_json::to_string(&Value::Object(object))
        .map_err(|_| "The command could not be encoded.".to_string())?;
    command_from_json(&text).ok_or_else(|| "The request names an unknown operation.".to_string())
}

/// The HTTP request one command object becomes. The MCP server and the
/// benchmark use this so no consumer rebuilds the retired frame protocol.
pub fn request_for_command(command: &Value) -> Result<(Method, String, Value), String> {
    let object = command
        .as_object()
        .ok_or_else(|| "The command must be a JSON object.".to_string())?;
    let name = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "The command has no type.".to_string())?;
    let route = ROUTES
        .iter()
        .find(|route| route.command == name)
        .ok_or_else(|| format!("{name} has no HTTP operation."))?;
    let mut path = route.path.to_string();
    let mut body = Map::new();
    let path_fields: Vec<&str> = route
        .fields
        .iter()
        .filter(|field| field.from == From::Path)
        .map(|field| field.field)
        .collect();
    for field in route.fields {
        match field.from {
            From::Path => {
                let value = object
                    .get(field.field)
                    .ok_or_else(|| format!("The command has no {}.", field.field))?;
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => crate::jsjson::stringify(other),
                };
                path = path.replace(&format!("{{{}}}", field.name), &percent_encode(&text));
            }
            From::Query => {
                if let Some(value) = object.get(field.field) {
                    let text = match value {
                        Value::String(text) => text.clone(),
                        other => crate::jsjson::stringify(other),
                    };
                    let separator = if path.contains('?') { '&' } else { '?' };
                    path.push(separator);
                    path.push_str(&format!("{}={}", field.name, percent_encode(&text)));
                }
            }
            From::Body => {
                if let Some(value) = object.get(field.field) {
                    body.insert(field.field.to_string(), value.clone());
                }
            }
        }
    }
    for (key, value) in object {
        if key == "type" || path_fields.contains(&key.as_str()) {
            continue;
        }
        if !body.contains_key(key) {
            body.insert(key.clone(), value.clone());
        }
    }
    Ok((route.method.clone(), path, Value::Object(body)))
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// The one JSON envelope every operation answers.
pub fn envelope(frames: Vec<Value>) -> Value {
    let mut object = Map::new();
    object.insert("frames".to_string(), Value::Array(frames));
    Value::Object(object)
}

fn etag_for(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    format!("\"{}\"", &hex::encode(digest)[..32])
}

fn header_matches(header: Option<&str>, etag: &str) -> bool {
    let Some(header) = header else {
        return false;
    };
    header.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == "*" || candidate == etag || candidate == format!("W/{etag}")
    })
}

/// One representation answer: ETag, conditional GET, gzip, and HEAD.
pub fn representation(
    method: &Method,
    headers: &HeaderMap,
    status: u16,
    body: Value,
    extra: &[(&str, String)],
) -> Response {
    let document = crate::jsjson::stringify(&body);
    let etag = etag_for(document.as_bytes());
    let mut extras: Vec<(&str, String)> = vec![
        ("ETag", etag.clone()),
        ("Cache-Control", "no-cache".to_string()),
        ("Vary", "Accept-Encoding".to_string()),
    ];
    extras.extend(extra.iter().cloned());
    let not_modified = *method == Method::GET
        && header_matches(
            headers
                .get(header::IF_NONE_MATCH)
                .and_then(|value| value.to_str().ok()),
            &etag,
        );
    if not_modified {
        let mut builder = Response::builder().status(StatusCode::NOT_MODIFIED);
        for (name, value) in extras {
            builder = builder.header(name, value);
        }
        return builder.body(Body::empty()).unwrap_or_else(|_| {
            Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(Body::empty())
                .expect("a fixed empty answer builds")
        });
    }
    let gzip = accepts_gzip(
        headers
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok()),
    );
    let mut builder = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header(header::CONTENT_TYPE, "application/json;charset=utf-8");
    let payload = if gzip {
        builder = builder.header(header::CONTENT_ENCODING, "gzip");
        gzip_bytes(document.as_bytes())
    } else {
        document.into_bytes()
    };
    for (name, value) in extras {
        builder = builder.header(name, value);
    }
    let payload = if *method == Method::HEAD {
        Vec::new()
    } else {
        payload
    };
    builder
        .body(Body::from(payload))
        .unwrap_or_else(|_| Replies::problem(headers, 500, "An internal error occurred.", &[]))
}

fn absolute(url: &Url, path: &str) -> String {
    format!(
        "{}://{}{}",
        url.scheme(),
        url.host_str()
            .map(|host| match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_string(),
            })
            .unwrap_or_default(),
        path
    )
}

/// The item path a creation's answer names, or `None` when the operation
/// creates nothing addressable and answers no `Location`.
///
/// `target` is the agent the request named, so a creation reads only that
/// agent's answer: another family's `agentState` frame is never this
/// creation's run, and the frame the answer reports is the last one for the
/// agent this request started.
fn created_location(
    route: &Route,
    request_path: &str,
    target: Option<&str>,
    body: &Value,
) -> Option<String> {
    match route.location {
        Location::None => None,
        Location::AgentRun => {
            let frame = body
                .get("frames")
                .and_then(Value::as_array)?
                .iter()
                .rev()
                .find(|frame| {
                    if frame.get("type").and_then(Value::as_str) != Some("agentState") {
                        return false;
                    }
                    let answered = frame
                        .get("agent")
                        .and_then(|agent| agent.get("id"))
                        .and_then(Value::as_str);
                    match target {
                        Some(target) => answered == Some(target),
                        None => true,
                    }
                })?;
            let run_id = frame
                .get("agent")
                .and_then(|agent| agent.get("runId"))
                .and_then(Value::as_str)?;
            Some(format!("/agent-runs/{}", percent_encode(run_id)))
        }
        Location::Draft => request_path.strip_suffix("/runs").map(str::to_string),
    }
}

fn page_links(url: &Url, path: &str, cursor: u64, limit: u64, next: bool, prev: bool) -> Value {
    let link = |cursor: u64| absolute(url, &format!("{path}?cursor={cursor}&limit={limit}"));
    let self_link = absolute(url, &format!("{path}?cursor={cursor}&limit={limit}"));
    json_object(vec![
        ("self", Value::String(self_link)),
        (
            "next",
            if next {
                Value::String(link(cursor + limit))
            } else {
                Value::Null
            },
        ),
        (
            "prev",
            if prev {
                Value::String(link(cursor.saturating_sub(limit)))
            } else {
                Value::Null
            },
        ),
    ])
}

fn json_object(entries: Vec<(&str, Value)>) -> Value {
    let mut object = Map::new();
    for (key, value) in entries {
        object.insert(key.to_string(), value);
    }
    Value::Object(object)
}

/// Paginates the one large collection: `/records`.
fn paginate_records(url: &Url, query: &[(String, String)], frames: &mut [Value], body: &mut Value) {
    let cursor: u64 = query
        .iter()
        .find(|(name, _)| name == "cursor")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let limit: u64 = query
        .iter()
        .find(|(name, _)| name == "limit")
        .and_then(|(_, value)| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(200)
        .min(200);
    let Some(frame) = frames
        .iter_mut()
        .find(|frame| frame.get("type").and_then(Value::as_str) == Some("records"))
    else {
        return;
    };
    let Some(records) = frame.get("records").and_then(Value::as_array).cloned() else {
        return;
    };
    let total = records.len() as u64;
    let start = cursor.min(total);
    let end = (start + limit).min(total);
    let page: Vec<Value> = records[start as usize..end as usize].to_vec();
    if let Some(object) = frame.as_object_mut() {
        object.insert("records".to_string(), Value::Array(page));
    }
    let links = page_links(url, "/records", cursor, limit, end < total, start > 0);
    if let Some(object) = body.as_object_mut() {
        if let Some(link_object) = links.as_object() {
            for (key, value) in link_object {
                object.insert(key.clone(), value.clone());
            }
        }
    }
}

/// Handles one REST request, or returns `None` when the path is not an API
/// route and the static surface must answer it.
pub async fn handle(app: &App, request: axum::extract::Request) -> Option<Response> {
    let method = request.method().clone();
    let headers = request.headers().clone();
    let uri = request.uri().clone();
    let path = uri.path();
    let query = uri.query().unwrap_or("");
    let parsed_query = Url::parse(&format!(
        "http://placeholder{}{}",
        path,
        if query.is_empty() {
            String::new()
        } else {
            format!("?{query}")
        }
    ))
    .ok()
    .map(|url| {
        url.query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let matched = match_route(&method, path);
    let Some(matched) = matched else {
        if methods_for_path(path).is_empty() {
            return None;
        }
        let allow = methods_for_path(path).join(", ");
        return Some(Replies::problem(
            &headers,
            405,
            "This path does not serve the request method.",
            &[("Allow", allow.as_str())],
        ));
    };
    let idempotency_key = match crate::idempotency::parse_idempotency_key(
        headers
            .get("idempotency-key")
            .and_then(|value| value.to_str().ok()),
    ) {
        Ok(key) => key,
        Err(error) => {
            return Some(Replies::problem(
                &headers,
                error.status,
                &error.message,
                &[],
            ))
        }
    };
    let body = request.into_body();
    let body_object = match read_object(body).await {
        Ok(object) => object,
        Err(detail) => return Some(Replies::problem(&headers, 400, &detail, &[])),
    };
    let command = match build_command(&matched, &parsed_query, &body_object) {
        Ok(command) => command,
        Err(detail) => return Some(Replies::problem(&headers, 400, &detail, &[])),
    };
    let url = Url::parse(&format!(
        "http://{}{}{}",
        headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("127.0.0.1"),
        path,
        if query.is_empty() {
            String::new()
        } else {
            format!("?{query}")
        }
    ))
    .unwrap_or_else(|_| Url::parse("http://127.0.0.1/").expect("a fixed URL"));
    let scope = format!("{} {}", method.as_str(), path);
    let cached = match app
        .idempotency
        .run(&scope, idempotency_key.as_deref(), || async move {
            // A creation that names the resource it created answers the
            // command's own frames, so a frame that arrives after a starved
            // host's first-frame window still names the resource.
            let mut frames = if matched.route.location == Location::AgentRun {
                app.dispatch_captured_answer(command).await
            } else {
                app.dispatch_captured(command).await
            };
            let refused = frames_refuse(&frames);
            if refused {
                // A refusal travels under the route's success status, so the
                // frame itself names the command it refused. The control that
                // dispatched that command reads the name and releases its own
                // latch; no other control settles on this frame.
                name_refusals(&mut frames, matched.route.command);
            }
            let mut response_body = envelope(frames);
            if matched.route.command == "listRecords" {
                let mut records = response_body
                    .get("frames")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                paginate_records(&url, &parsed_query, &mut records, &mut response_body);
                if let Some(object) = response_body.as_object_mut() {
                    object.insert("frames".to_string(), Value::Array(records));
                }
            }
            let mut extra: Vec<(&str, String)> = Vec::new();
            let target = matched
                .captures
                .iter()
                .find(|(name, _)| *name == "id")
                .map(|(_, value)| value.as_str());
            if let Some(item) = created_location(matched.route, path, target, &response_body) {
                extra.push(("Location", absolute(&url, &item)));
            }
            let answer = stored_rest(matched.route.status, &response_body, &extra);
            Ok(if refused {
                crate::idempotency::Answer::Refused(answer)
            } else {
                crate::idempotency::Answer::Settled(answer)
            })
        })
        .await
    {
        Ok(cached) => cached,
        Err(error) => {
            return Some(Replies::problem(
                &headers,
                error.status,
                &error.message,
                &[],
            ))
        }
    };
    let (status, body, extra) = replay_rest(&cached);
    let extra: Vec<(&str, String)> = extra
        .iter()
        .map(|(name, value)| (name.as_str(), value.clone()))
        .collect();
    Some(representation(&method, &headers, status, body, &extra))
}

/// The frame types a mode answers when it refuses the operation a request
/// asked for.
///
/// Every refusal travels under the route's success status, so the store learns
/// it from the frame type, never from the status.
const REFUSAL_FRAMES: &[&str] = &[
    "error",
    "agentPromptError",
    "askError",
    "codebaseError",
    "flowError",
    "issuesDraftError",
    "providerError",
];

/// Whether a frame type is a refusal of the request's operation.
fn refusal_kind(kind: &str) -> bool {
    REFUSAL_FRAMES.contains(&kind)
}

/// Whether the dispatched frames refuse the request's operation.
///
/// A refused answer is the dispatcher's own verdict: the operation changed
/// nothing, so it must not settle the request's `Idempotency-Key`.
fn frames_refuse(frames: &[Value]) -> bool {
    frames.iter().any(|frame| {
        frame
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(refusal_kind)
    })
}

/// Names the refused command in every refusal frame the answer carries.
///
/// The control that dispatched the command reads that name, so it leaves its
/// own latch at once and a refusal of another command never releases it.
/// Accepted frames carry no `command` field, so nothing else names one.
fn name_refusals(frames: &mut [Value], command: &str) {
    for frame in frames.iter_mut() {
        let refuses = frame
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(refusal_kind);
        if !refuses {
            continue;
        }
        if let Some(object) = frame.as_object_mut() {
            object.insert("command".to_string(), Value::String(command.to_string()));
        }
    }
}

/// The answer one keyed request keeps in the idempotency store.
///
/// The status, the body, and the headers a replay must reproduce travel as
/// one JSON value, so the store persists exactly what the first request
/// answered and a restart replays it unchanged.
fn stored_rest(status: u16, body: &Value, extra: &[(&str, String)]) -> Value {
    let headers: Vec<Value> = extra
        .iter()
        .map(|(name, value)| {
            Value::Array(vec![
                Value::String((*name).to_string()),
                Value::String(value.clone()),
            ])
        })
        .collect();
    let mut stored = Map::new();
    stored.insert("status".to_string(), Value::from(status));
    stored.insert("body".to_string(), body.clone());
    stored.insert("headers".to_string(), Value::Array(headers));
    Value::Object(stored)
}

/// The status, body, and extra headers a replay answers.
fn replay_rest(stored: &Value) -> (u16, Value, Vec<(String, String)>) {
    let status = stored
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|status| u16::try_from(status).ok())
        .unwrap_or(500);
    let body = stored.get("body").cloned().unwrap_or(Value::Null);
    let extra = stored
        .get("headers")
        .and_then(Value::as_array)
        .map(|pairs| {
            pairs
                .iter()
                .filter_map(|pair| {
                    let pair = pair.as_array()?;
                    Some((
                        pair.first()?.as_str()?.to_string(),
                        pair.get(1)?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    (status, body, extra)
}

/// The 421 for a host this listener does not serve, or the 403 for a
/// cross-origin request.
pub fn guard_answer(headers: &HeaderMap, refusal: RequestRefusal) -> Response {
    crate::http::refusal_problem(headers, refusal, "Cross-origin requests are refused.")
}

/// Checks a request against the host and origin guards.
pub fn guard(
    headers: &HeaderMap,
    url: &Url,
    allowed: &std::collections::HashSet<String>,
) -> Option<Response> {
    request_refusal(headers, url, allowed).map(|refusal| guard_answer(headers, refusal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_table_lists_every_served_operation_and_no_socket() {
        for route in ROUTES {
            assert!(route.path.starts_with('/'));
            assert!(!route.path.starts_with("/api"));
            assert!(!route.path.ends_with('/'));
            assert!(!route.path.contains("/ws"));
        }
    }

    #[test]
    fn the_table_matches_the_command_map_in_both_directions() {
        let map: Value = serde_json::from_str(include_str!("../../../contract/command-map.json"))
            .expect("the command map is JSON");
        let commands = map["commands"].as_object().expect("a commands object");
        let unmapped: Vec<&str> = ROUTES
            .iter()
            .map(|route| route.command)
            .filter(|command| !commands.contains_key(*command))
            .collect();
        let unserved: Vec<&str> = commands
            .keys()
            .map(String::as_str)
            .filter(|command| !ROUTES.iter().any(|route| route.command == *command))
            .collect();
        assert!(
            unmapped.is_empty() && unserved.is_empty(),
            "unmapped routes {unmapped:?}; unserved map entries {unserved:?}"
        );
        assert_eq!(
            commands.len(),
            ROUTES.len(),
            "one map entry per route and one route per entry"
        );
        for route in ROUTES {
            let entry = &commands[route.command];
            assert_eq!(
                entry["method"],
                route.method.as_str(),
                "{} method",
                route.command
            );
            assert_eq!(entry["path"], route.path, "{} path", route.command);
            assert_eq!(entry["status"], route.status, "{} status", route.command);
            assert_eq!(
                entry["creation"], route.creation,
                "{} creation",
                route.command
            );
        }
    }

    #[test]
    fn only_a_refusal_frame_type_refuses_the_operation() {
        assert!(frames_refuse(&[json!({
            "type": "askError",
            "conversationId": "conversation-1",
            "message": "The agent is still answering the previous question.",
        })]));
        assert!(
            frames_refuse(&[
                json!({"type": "agentState", "agent": {"id": "scout", "runId": null}}),
                json!({"type": "error", "message": "The agent failed to start."}),
            ]),
            "a start that created no run was refused"
        );
        assert!(
            !frames_refuse(&[
                json!({"type": "issuesState", "startError": "An earlier start failed."}),
                json!({"type": "agentState", "agent": {"id": "scout", "runId": "scout--1.2.3"}}),
            ]),
            "an error field in a state frame is not a refusal"
        );
        assert!(!frames_refuse(&[]));
    }

    #[test]
    fn a_refusal_frame_names_the_command_it_refused() {
        let mut frames = vec![
            json!({"type": "runStarted", "file": "a.md", "title": "Adopt the fixture"}),
            json!({"type": "error", "message": "The lifecycle is already resolving that ADR."}),
        ];
        name_refusals(&mut frames, "startRun");
        assert_eq!(frames[1]["command"], "startRun");
        assert_eq!(
            frames[0].get("command"),
            None,
            "an accepted frame names no command"
        );
    }

    #[test]
    fn the_inquiry_read_maps_to_the_conversation_resource() {
        let (method, path, body) = request_for_command(&json!({
            "type": "getInquiry",
            "conversationId": "conversation-1",
        }))
        .expect("an inquiry request");
        assert_eq!(method, Method::GET);
        assert_eq!(path, "/inquiries/conversations/conversation-1");
        assert!(body.as_object().map(|object| object.is_empty()) == Some(true));
    }

    #[test]
    fn only_a_creation_with_an_addressable_answer_names_a_location() {
        for route in ROUTES {
            if !route.creation {
                assert_eq!(
                    route.location,
                    Location::None,
                    "{} creates nothing and answers no Location",
                    route.command
                );
            }
        }
        let source = |command: &str| {
            ROUTES
                .iter()
                .find(|route| route.command == command)
                .unwrap_or_else(|| panic!("{command} is served"))
                .location
        };
        assert_eq!(source("startAgent"), Location::AgentRun);
        assert_eq!(source("startGoalDraft"), Location::Draft);
        assert_eq!(source("startRun"), Location::None);
        assert_eq!(source("createProvider"), Location::None);
        assert_eq!(source("retryFlowPr"), Location::None);
    }

    #[test]
    fn every_creation_either_answers_no_location_or_names_a_served_read() {
        let body = json!({"frames": [
            {"type": "agentState", "agent": {"id": "scout", "runId": "scout--1.2.3"}},
        ]});
        for route in ROUTES.iter().filter(|route| route.creation) {
            match route.location {
                Location::None => assert_eq!(
                    created_location(route, route.path, Some("scout"), &body),
                    None,
                    "{} creates nothing addressable",
                    route.command
                ),
                Location::AgentRun => {
                    let path = created_location(route, route.path, Some("scout"), &body)
                        .expect("a run creation names its run");
                    assert_eq!(path, "/agent-runs/scout--1.2.3");
                }
                Location::Draft => {
                    let path = created_location(
                        route,
                        "/goal-drafts/.devboard%2Fgoal-proposals%2Fa.md/runs",
                        None,
                        &body,
                    )
                    .expect("a draft creation names its draft");
                    assert!(
                        methods_for_path(&path).contains(&"GET"),
                        "{path} is served by a GET"
                    );
                }
            }
        }
    }

    #[test]
    fn a_run_location_names_the_run_the_answer_reports() {
        let route = ROUTES
            .iter()
            .find(|route| route.command == "startAgent")
            .expect("startAgent is served");
        let body = json!({"frames": [
            {"type": "agentState", "agent": {"id": "scout", "runId": null}},
            {"type": "agentState", "agent": {"id": "scout", "runId": "scout--1.2.3"}},
        ]});
        assert_eq!(
            created_location(route, "/agents/scout/runs", Some("scout"), &body).as_deref(),
            Some("/agent-runs/scout--1.2.3")
        );
        let stopped = json!({"frames": [
            {"type": "agentState", "agent": {"id": "scout", "runId": null}},
            {"type": "error", "message": "unknown"},
        ]});
        assert_eq!(
            created_location(route, "/agents/scout/runs", Some("scout"), &stopped),
            None,
            "a start that created no run answers no Location"
        );
    }

    #[test]
    fn a_run_location_never_names_another_agents_run() {
        let route = ROUTES
            .iter()
            .find(|route| route.command == "startAgent")
            .expect("startAgent is served");
        // A polled snapshot of another family can land beside the answer;
        // only the started agent's own frame names this creation's run.
        let foreign_last = json!({"frames": [
            {"type": "agentState", "agent": {"id": "scout", "runId": "scout--1.2.3"}},
            {"type": "agentState", "agent": {"id": "dead-code", "runId": null}},
        ]});
        assert_eq!(
            created_location(
                route,
                "/agents/dead-code/runs",
                Some("dead-code"),
                &foreign_last
            ),
            None,
            "a refusal of the started agent names no run"
        );
        let own_last = json!({"frames": [
            {"type": "agentState", "agent": {"id": "dead-code", "runId": null}},
            {"type": "agentState", "agent": {"id": "scout", "runId": "scout--1.2.3"}},
            {"type": "agentState", "agent": {"id": "dead-code", "runId": "dead-code--1.2.3"}},
        ]});
        assert_eq!(
            created_location(
                route,
                "/agents/dead-code/runs",
                Some("dead-code"),
                &own_last
            )
            .as_deref(),
            Some("/agent-runs/dead-code--1.2.3"),
            "the started agent's own frame names its run"
        );
    }

    #[test]
    fn a_draft_location_names_the_draft_not_the_run_collection() {
        let route = ROUTES
            .iter()
            .find(|route| route.command == "startGoalDraft")
            .expect("startGoalDraft is served");
        assert_eq!(
            created_location(
                route,
                "/goal-drafts/.devboard%2Fgoal-proposals%2Fa.md/runs",
                None,
                &json!({"frames": []}),
            )
            .as_deref(),
            Some("/goal-drafts/.devboard%2Fgoal-proposals%2Fa.md")
        );
    }

    #[test]
    fn ask_maps_to_one_creation_request() {
        let (method, path, body) = request_for_command(&json!({
            "type": "ask",
            "conversationId": "conversation-1",
            "question": "What?",
            "context": {"route": "/issues"},
        }))
        .expect("an ask request");
        assert_eq!(method, Method::POST);
        assert_eq!(path, "/inquiries/conversations");
        assert_eq!(body["conversationId"], "conversation-1");
    }

    #[test]
    fn provider_create_and_update_map_to_the_collection_and_item() {
        let (method, path, body) = request_for_command(&json!({
            "type": "createProvider",
            "requestId": 1,
            "provider": "opencode-go",
            "label": "main",
            "key": "sk-test",
        }))
        .expect("a create request");
        assert_eq!(method, Method::POST);
        assert_eq!(path, "/providers");
        assert_eq!(body["requestId"], 1);
        assert_eq!(body["provider"], "opencode-go");

        let (method, path, _) = request_for_command(&json!({
            "type": "saveProvider",
            "id": "subscription-1",
            "requestId": 2,
            "provider": "opencode-go",
            "label": "main",
        }))
        .expect("an update request");
        assert_eq!(method, Method::PUT);
        assert_eq!(path, "/providers/subscription-1");
    }

    #[test]
    fn a_large_collection_answers_a_page_object() {
        let url = Url::parse("http://127.0.0.1:8080/records?cursor=2&limit=2").expect("a URL");
        let mut frames = vec![json!({
            "type": "records",
            "records": (0..6).map(|index| json!({"file": format!("{index}.md")})).collect::<Vec<_>>(),
        })];
        let mut body = envelope(frames.clone());
        let query = vec![
            ("cursor".to_string(), "2".to_string()),
            ("limit".to_string(), "2".to_string()),
        ];
        paginate_records(&url, &query, &mut frames, &mut body);
        let page = frames[0]["records"].as_array().expect("records");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0]["file"], "2.md");
        assert_eq!(
            body["self"],
            "http://127.0.0.1:8080/records?cursor=2&limit=2"
        );
        assert!(body["next"].is_string());
        assert!(body["prev"].is_string());
    }

    #[test]
    fn a_decision_acceptance_requires_a_boolean_decision() {
        let matched = match_route(&Method::PATCH, "/flows/decisions/decision-1").expect("a route");
        let build = |body: Value| {
            let object = body.as_object().expect("an object").clone();
            build_command(&matched, &[], &object)
        };
        for body in [
            json!({}),
            json!({"accepted": "false"}),
            json!({"accepted": 0}),
            json!({"accepted": null}),
        ] {
            let error = build(body.clone()).expect_err(&format!("{body} is refused"));
            assert!(
                error.contains("accepted"),
                "the refusal names the field: {error}"
            );
        }
        for (body, decision) in [
            (json!({"accepted": true}), true),
            (json!({"accepted": false}), false),
        ] {
            let command = build(body).expect("a boolean decision");
            match command {
                Command::AcceptFlowDecision {
                    id: Some(id),
                    accepted: Some(Value::Bool(accepted)),
                } => {
                    assert_eq!(id, "decision-1");
                    assert_eq!(accepted, decision);
                }
                other => panic!("{other:?} is not a decision acceptance"),
            }
        }
    }

    #[test]
    fn path_templates_match_and_decode() {
        let matched = match_route(&Method::GET, "/issues/runs/abc").expect("a route");
        assert_eq!(matched.route.command, "getIssuesRun");
        assert_eq!(matched.captures[0].1, "abc");
        let matched = match_route(&Method::GET, "/goal-drafts/a%2Fb.md").expect("a route");
        assert_eq!(matched.route.command, "getGoalDraft");
        assert_eq!(matched.captures[0].1, "a/b.md");
    }

    #[test]
    fn a_close_path_segment_arrives_as_its_number() {
        let matched = match_route(&Method::DELETE, "/issues/1730").expect("a close route");
        match build_command(&matched, &[], &Map::new()).expect("a close command") {
            Command::CloseIssue {
                number: Some(number),
            } => assert_eq!(number, json!(1730)),
            other => panic!("{other:?} is not a close"),
        }
    }

    #[test]
    fn a_non_numeric_close_segment_is_refused_by_name() {
        let matched = match_route(&Method::DELETE, "/issues/not-a-number").expect("a close route");
        let error = build_command(&matched, &[], &Map::new()).expect_err("a refusal");
        assert!(
            error.contains("number"),
            "the refusal names the field: {error}"
        );
    }

    /// Every path field arrives as the kind it declares: `closeIssue`'s number
    /// is a JSON number and every other path segment is still a string.
    #[test]
    fn every_path_field_arrives_as_its_declared_kind() {
        let mut numeric = 0;
        for route in ROUTES {
            for field in route.fields.iter().filter(|field| field.from == From::Path) {
                let path = route
                    .path
                    .split('/')
                    .map(|segment| {
                        if segment.starts_with('{') {
                            "7"
                        } else {
                            segment
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("/");
                let matched =
                    match_route(&route.method, &path).expect("the route's own template matches");
                let value = path_value(&matched, field).expect("a path value");
                assert_eq!(
                    value.is_number(),
                    field.kind == Kind::Number,
                    "{} {} arrives as {value}",
                    route.command,
                    field.name
                );
                if field.kind == Kind::Number {
                    numeric += 1;
                }
            }
        }
        assert_eq!(numeric, 1, "one path field carries a number");
    }
}
