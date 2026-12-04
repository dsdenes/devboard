//! The dashboard command set the REST layer dispatches.
//!
//! Every operation the interface invokes is one variant. A field the client
//! may omit stays an optional JSON value so a handler can refuse it with the
//! message the REST layer reports; the parser itself only rejects an unknown
//! command name.

use serde_json::Value;

/// One dashboard operation.
#[derive(Debug, Clone)]
pub enum Command {
    ListRecords,
    GetGoal,
    GetFlow,
    GetProject,
    GetVersion,
    GetMcpTools,
    GetOmpCommands,
    GetInstalledSkills,
    GetComplexity,
    GetResources,
    SetResources {
        max_agent_peers: Option<Value>,
        memory_high_mb: Option<Value>,
        memory_max_mb: Option<Value>,
        memory_reserve_mb: Option<Value>,
        build_dir: Option<Value>,
    },
    SetInstalledSkillEnabled {
        name: Option<Value>,
        enabled: Option<Value>,
    },
    SetDeliveryMode {
        mode: Option<Value>,
        request_id: Option<Value>,
    },
    GetIssues,
    GetIssuesRun {
        run_id: Option<Value>,
    },
    StartIssues,
    PauseIssues,
    ResumeIssues,
    StopIssues,
    CheckIssues,
    AnswerIssues {
        id: Option<Value>,
        value: Option<Value>,
        run_id: Option<Value>,
    },
    CloseIssue {
        number: Option<Value>,
    },
    GetGoalDrafts,
    GetGoalDraft {
        path: Option<Value>,
    },
    StartGoalDraft {
        path: Option<Value>,
    },
    StopGoalDraft {
        path: Option<Value>,
    },
    DeleteGoalDraft {
        path: Option<Value>,
    },
    AnswerGoalDraft {
        path: Option<Value>,
        id: Option<Value>,
        value: Option<Value>,
    },
    GetAgents,
    GetAgent {
        id: Option<Value>,
    },
    RefreshAgent {
        id: Option<Value>,
    },
    StartAgent {
        id: Option<Value>,
    },
    StopAgent {
        id: Option<Value>,
    },
    SetAgentSettings {
        id: Option<Value>,
        minutes: Option<Value>,
        max_per_hour: Option<Value>,
        max_pending: Option<Value>,
    },
    DisableAgentTimer {
        id: Option<Value>,
    },
    GetAgentPrompt {
        id: Option<Value>,
    },
    RestartServer {
        when_idle: Option<Value>,
    },
    StartRun {
        file: Option<Value>,
    },
    StartLifecycle,
    StopLifecycle,
    PauseLifecycle,
    ResumeLifecycle,
    SetGoalMaxLanes {
        max_lanes: Option<Value>,
    },
    ReviseGoal {
        request: Option<Value>,
    },
    CreateGoal,
    PrepareSkills,
    GetSkills,
    DeleteSkill {
        name: Option<Value>,
    },
    ResetImplementation,
    CreateFlowGoal {
        text: Option<Value>,
    },
    CancelFlowGoal,
    RetryFlowGoal,
    StartFlowImplementation,
    StopFlowImplementation,
    SetFlowSurgicalChange {
        enabled: Option<Value>,
    },
    RetryFlowPr {
        number: Option<Value>,
    },
    MarkFlowPrReady {
        number: Option<Value>,
    },
    MergeFlowPr {
        number: Option<Value>,
    },
    SendFlowSteering {
        text: Option<Value>,
    },
    AcceptFlowDecision {
        id: Option<Value>,
        accepted: Option<Value>,
    },
    RefuseFlowDecision {
        id: Option<Value>,
        reason: Option<Value>,
    },
    OpenFlowDecision {
        id: Option<Value>,
    },
    CloseFlowDecision,
    SendFlowConversation {
        text: Option<Value>,
    },
    SendFlowConclusion {
        text: Option<Value>,
    },
    DismissFlowBlocker {
        id: Option<Value>,
    },
    FlowAnswer {
        id: Option<Value>,
        value: Option<Value>,
        target: Option<Value>,
    },
    Answer {
        id: Option<Value>,
        value: Option<Value>,
        lane: Option<Value>,
    },
    CodebaseProject,
    CodebaseAgent {
        agent: Option<Value>,
        count: Option<Value>,
    },
    SaveCodebaseRemote {
        url: String,
    },
    SwitchCodebaseRemote {
        url: String,
    },
    RemoveCodebaseRemote {
        url: String,
    },
    ClearCodebaseRemote,
    StopCodebase,
    AnswerCodebase {
        id: Option<Value>,
        value: Option<Value>,
    },
    GetCodebase,
    StartCodebaseSetup {
        step: Option<Value>,
    },
    StopCodebaseSetup,
    ConfirmGlossaryTerm {
        context: Option<Value>,
        id: Option<Value>,
    },
    RejectGlossaryTerm {
        context: Option<Value>,
        id: Option<Value>,
        reason: Option<Value>,
    },
    Ask {
        conversation_id: Option<Value>,
        question: Option<Value>,
        context: Option<Value>,
    },
    GetInquiry {
        conversation_id: Option<Value>,
    },
    CloseAsk {
        conversation_id: Option<Value>,
    },
    GetProviders,
    CreateProvider {
        request_id: Option<Value>,
        provider: Option<Value>,
        label: Option<Value>,
        key: Option<Value>,
    },
    SaveProvider {
        request_id: Option<Value>,
        id: Option<Value>,
        provider: Option<Value>,
        label: Option<Value>,
        key: Option<Value>,
    },
    DeleteProvider {
        request_id: Option<Value>,
        id: Option<Value>,
    },
    SetProviderEnabled {
        request_id: Option<Value>,
        id: Option<Value>,
        enabled: Option<Value>,
    },
    RefreshProviders,
}

impl Command {
    /// The corpus command name this variant carries.
    pub fn name(&self) -> &'static str {
        match self {
            Self::ListRecords => "listRecords",
            Self::GetGoal => "getGoal",
            Self::GetFlow => "getFlow",
            Self::GetProject => "getProject",
            Self::GetVersion => "getVersion",
            Self::GetMcpTools => "getMcpTools",
            Self::GetOmpCommands => "getOmpCommands",
            Self::GetInstalledSkills => "getInstalledSkills",
            Self::GetComplexity => "getComplexity",
            Self::GetResources => "getResources",
            Self::SetResources { .. } => "setResources",
            Self::SetInstalledSkillEnabled { .. } => "setInstalledSkillEnabled",
            Self::SetDeliveryMode { .. } => "setDeliveryMode",
            Self::GetIssues => "getIssues",
            Self::GetIssuesRun { .. } => "getIssuesRun",
            Self::StartIssues => "startIssues",
            Self::PauseIssues => "pauseIssues",
            Self::ResumeIssues => "resumeIssues",
            Self::StopIssues => "stopIssues",
            Self::CheckIssues => "checkIssues",
            Self::AnswerIssues { .. } => "answerIssues",
            Self::CloseIssue { .. } => "closeIssue",
            Self::GetGoalDrafts => "getGoalDrafts",
            Self::GetGoalDraft { .. } => "getGoalDraft",
            Self::StartGoalDraft { .. } => "startGoalDraft",
            Self::StopGoalDraft { .. } => "stopGoalDraft",
            Self::DeleteGoalDraft { .. } => "deleteGoalDraft",
            Self::AnswerGoalDraft { .. } => "answerGoalDraft",
            Self::GetAgents => "getAgents",
            Self::GetAgent { .. } => "getAgent",
            Self::RefreshAgent { .. } => "refreshAgent",
            Self::StartAgent { .. } => "startAgent",
            Self::StopAgent { .. } => "stopAgent",
            Self::SetAgentSettings { .. } => "setAgentSettings",
            Self::DisableAgentTimer { .. } => "disableAgentTimer",
            Self::GetAgentPrompt { .. } => "getAgentPrompt",
            Self::RestartServer { .. } => "restartServer",
            Self::StartRun { .. } => "startRun",
            Self::StartLifecycle => "startLifecycle",
            Self::StopLifecycle => "stopLifecycle",
            Self::PauseLifecycle => "pauseLifecycle",
            Self::ResumeLifecycle => "resumeLifecycle",
            Self::SetGoalMaxLanes { .. } => "setGoalMaxLanes",
            Self::ReviseGoal { .. } => "reviseGoal",
            Self::CreateGoal => "createGoal",
            Self::PrepareSkills => "prepareSkills",
            Self::GetSkills => "getSkills",
            Self::DeleteSkill { .. } => "deleteSkill",
            Self::ResetImplementation => "resetImplementation",
            Self::CreateFlowGoal { .. } => "createFlowGoal",
            Self::CancelFlowGoal => "cancelFlowGoal",
            Self::RetryFlowGoal => "retryFlowGoal",
            Self::StartFlowImplementation => "startFlowImplementation",
            Self::StopFlowImplementation => "stopFlowImplementation",
            Self::SetFlowSurgicalChange { .. } => "setFlowSurgicalChange",
            Self::RetryFlowPr { .. } => "retryFlowPr",
            Self::MarkFlowPrReady { .. } => "markFlowPrReady",
            Self::MergeFlowPr { .. } => "mergeFlowPr",
            Self::SendFlowSteering { .. } => "sendFlowSteering",
            Self::AcceptFlowDecision { .. } => "acceptFlowDecision",
            Self::RefuseFlowDecision { .. } => "refuseFlowDecision",
            Self::OpenFlowDecision { .. } => "openFlowDecision",
            Self::CloseFlowDecision => "closeFlowDecision",
            Self::SendFlowConversation { .. } => "sendFlowConversation",
            Self::SendFlowConclusion { .. } => "sendFlowConclusion",
            Self::DismissFlowBlocker { .. } => "dismissFlowBlocker",
            Self::FlowAnswer { .. } => "flowAnswer",
            Self::Answer { .. } => "answer",
            Self::CodebaseProject => "codebaseProject",
            Self::CodebaseAgent { .. } => "codebaseAgent",
            Self::SaveCodebaseRemote { .. } => "saveCodebaseRemote",
            Self::SwitchCodebaseRemote { .. } => "switchCodebaseRemote",
            Self::RemoveCodebaseRemote { .. } => "removeCodebaseRemote",
            Self::ClearCodebaseRemote => "clearCodebaseRemote",
            Self::StopCodebase => "stopCodebase",
            Self::AnswerCodebase { .. } => "answerCodebase",
            Self::GetCodebase => "getCodebase",
            Self::StartCodebaseSetup { .. } => "startCodebaseSetup",
            Self::StopCodebaseSetup => "stopCodebaseSetup",
            Self::ConfirmGlossaryTerm { .. } => "confirmGlossaryTerm",
            Self::RejectGlossaryTerm { .. } => "rejectGlossaryTerm",
            Self::Ask { .. } => "ask",
            Self::GetInquiry { .. } => "getInquiry",
            Self::CloseAsk { .. } => "closeAsk",
            Self::GetProviders => "getProviders",
            Self::CreateProvider { .. } => "createProvider",
            Self::SaveProvider { .. } => "saveProvider",
            Self::DeleteProvider { .. } => "deleteProvider",
            Self::SetProviderEnabled { .. } => "setProviderEnabled",
            Self::RefreshProviders => "refreshProviders",
        }
    }

    /// Whether a reset in progress lets this command answer.
    ///
    /// Most of these read state. `CloseAsk` also appears here because closing
    /// a conversation is cleanup: it stops that conversation's peer and drops
    /// its transcript, and touches no goal or implementation state, so a reset
    /// that refused it would leave a cancelled ask running for good — the page
    /// drops the conversation id before the request it refused.
    pub fn answers_during_reset(&self) -> bool {
        matches!(
            self,
            Self::ListRecords
                | Self::GetGoal
                | Self::GetFlow
                | Self::GetProject
                | Self::GetVersion
                | Self::GetMcpTools
                | Self::GetInstalledSkills
                | Self::GetComplexity
                | Self::GetResources
                | Self::GetIssues
                | Self::GetIssuesRun { .. }
                | Self::GetGoalDrafts
                | Self::GetGoalDraft { .. }
                | Self::GetAgents
                | Self::GetAgent { .. }
                | Self::RefreshAgent { .. }
                | Self::GetAgentPrompt { .. }
                | Self::GetSkills
                | Self::GetCodebase
                | Self::GetInquiry { .. }
                | Self::CloseAsk { .. }
                | Self::GetProviders
        )
    }

    /// The `requestId` a tracked change carries, so a refusal of that change
    /// answers under the id the page is waiting on.
    pub fn request_id(&self) -> Option<&Value> {
        match self {
            Self::CreateProvider { request_id, .. }
            | Self::SaveProvider { request_id, .. }
            | Self::DeleteProvider { request_id, .. }
            | Self::SetProviderEnabled { request_id, .. }
            | Self::SetDeliveryMode { request_id, .. } => request_id.as_ref(),
            _ => None,
        }
    }
}

/// Parses one JSON object carrying a `type` into a command.
///
/// An object that is not JSON, not an object, has no string `type`, or names
/// no command yields `None`; the REST layer answers with a Problem response.
pub fn command_from_json(text: &str) -> Option<Command> {
    let value: Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    let kind = object.get("type")?.as_str()?;
    let field = |name: &str| object.get(name).cloned();
    Some(match kind {
        "listRecords" => Command::ListRecords,
        "getGoal" => Command::GetGoal,
        "getFlow" => Command::GetFlow,
        "getProject" => Command::GetProject,
        "getVersion" => Command::GetVersion,
        "getMcpTools" => Command::GetMcpTools,
        "getOmpCommands" => Command::GetOmpCommands,
        "getInstalledSkills" => Command::GetInstalledSkills,
        "getComplexity" => Command::GetComplexity,
        "getResources" => Command::GetResources,
        "setResources" => Command::SetResources {
            max_agent_peers: field("maxAgentPeers"),
            memory_high_mb: field("memoryHighMb"),
            memory_max_mb: field("memoryMaxMb"),
            memory_reserve_mb: field("memoryReserveMb"),
            build_dir: field("buildDir"),
        },
        "setDeliveryMode" => Command::SetDeliveryMode {
            mode: field("mode"),
            request_id: field("requestId"),
        },
        "setInstalledSkillEnabled" => Command::SetInstalledSkillEnabled {
            name: field("name"),
            enabled: field("enabled"),
        },
        "getIssues" => Command::GetIssues,
        "getIssuesRun" => Command::GetIssuesRun {
            run_id: field("runId"),
        },
        "startIssues" => Command::StartIssues,
        "pauseIssues" => Command::PauseIssues,
        "resumeIssues" => Command::ResumeIssues,
        "stopIssues" => Command::StopIssues,
        "checkIssues" => Command::CheckIssues,
        "answerIssues" => Command::AnswerIssues {
            id: field("id"),
            value: field("value"),
            run_id: field("runId"),
        },
        "closeIssue" => Command::CloseIssue {
            number: field("number"),
        },
        "getGoalDrafts" => Command::GetGoalDrafts,
        "getGoalDraft" => Command::GetGoalDraft {
            path: field("path"),
        },
        "startGoalDraft" => Command::StartGoalDraft {
            path: field("path"),
        },
        "stopGoalDraft" => Command::StopGoalDraft {
            path: field("path"),
        },
        "deleteGoalDraft" => Command::DeleteGoalDraft {
            path: field("path"),
        },
        "answerGoalDraft" => Command::AnswerGoalDraft {
            path: field("path"),
            id: field("id"),
            value: field("value"),
        },
        "getAgents" => Command::GetAgents,
        "getAgent" => Command::GetAgent { id: field("id") },
        "refreshAgent" => Command::RefreshAgent { id: field("id") },
        "startAgent" => Command::StartAgent { id: field("id") },
        "stopAgent" => Command::StopAgent { id: field("id") },
        "setAgentSettings" => Command::SetAgentSettings {
            id: field("id"),
            minutes: field("minutes"),
            max_per_hour: field("maxPerHour"),
            max_pending: field("maxPending"),
        },
        "disableAgentTimer" => Command::DisableAgentTimer { id: field("id") },
        "getAgentPrompt" => Command::GetAgentPrompt { id: field("id") },
        "restartServer" => Command::RestartServer {
            when_idle: field("whenIdle"),
        },
        "startRun" => Command::StartRun {
            file: field("file"),
        },
        "startLifecycle" => Command::StartLifecycle,
        "stopLifecycle" => Command::StopLifecycle,
        "pauseLifecycle" => Command::PauseLifecycle,
        "resumeLifecycle" => Command::ResumeLifecycle,
        "setGoalMaxLanes" => Command::SetGoalMaxLanes {
            max_lanes: field("maxLanes"),
        },
        "reviseGoal" => Command::ReviseGoal {
            request: field("request"),
        },
        "createGoal" => Command::CreateGoal,
        "prepareSkills" => Command::PrepareSkills,
        "getSkills" => Command::GetSkills,
        "deleteSkill" => Command::DeleteSkill {
            name: field("name"),
        },
        "resetImplementation" => Command::ResetImplementation,
        "createFlowGoal" => Command::CreateFlowGoal {
            text: field("text"),
        },
        "cancelFlowGoal" => Command::CancelFlowGoal,
        "retryFlowGoal" => Command::RetryFlowGoal,
        "startFlowImplementation" => Command::StartFlowImplementation,
        "stopFlowImplementation" => Command::StopFlowImplementation,
        "setFlowSurgicalChange" => Command::SetFlowSurgicalChange {
            enabled: field("enabled"),
        },
        "retryFlowPr" => Command::RetryFlowPr {
            number: field("number"),
        },
        "markFlowPrReady" => Command::MarkFlowPrReady {
            number: field("number"),
        },
        "mergeFlowPr" => Command::MergeFlowPr {
            number: field("number"),
        },
        "sendFlowSteering" => Command::SendFlowSteering {
            text: field("text"),
        },
        "acceptFlowDecision" => Command::AcceptFlowDecision {
            id: field("id"),
            accepted: field("accepted"),
        },
        "refuseFlowDecision" => Command::RefuseFlowDecision {
            id: field("id"),
            reason: field("reason"),
        },
        "openFlowDecision" => Command::OpenFlowDecision { id: field("id") },
        "closeFlowDecision" => Command::CloseFlowDecision,
        "sendFlowConversation" => Command::SendFlowConversation {
            text: field("text"),
        },
        "sendFlowConclusion" => Command::SendFlowConclusion {
            text: field("text"),
        },
        "dismissFlowBlocker" => Command::DismissFlowBlocker { id: field("id") },
        "flowAnswer" => Command::FlowAnswer {
            id: field("id"),
            value: field("value"),
            target: field("target"),
        },
        "answer" => Command::Answer {
            id: field("id"),
            value: field("value"),
            lane: field("lane"),
        },
        "codebaseProject" => Command::CodebaseProject,
        "codebaseAgent" => Command::CodebaseAgent {
            agent: field("agent"),
            count: field("count"),
        },
        "saveCodebaseRemote" => Command::SaveCodebaseRemote {
            url: object.get("url")?.as_str()?.to_string(),
        },
        "switchCodebaseRemote" => Command::SwitchCodebaseRemote {
            url: object.get("url")?.as_str()?.to_string(),
        },
        "removeCodebaseRemote" => Command::RemoveCodebaseRemote {
            url: object.get("url")?.as_str()?.to_string(),
        },
        "clearCodebaseRemote" => Command::ClearCodebaseRemote,
        "stopCodebase" => Command::StopCodebase,
        "answerCodebase" => Command::AnswerCodebase {
            id: field("id"),
            value: field("value"),
        },
        "getCodebase" => Command::GetCodebase,
        "startCodebaseSetup" => Command::StartCodebaseSetup {
            step: field("step"),
        },
        "stopCodebaseSetup" => Command::StopCodebaseSetup,
        "confirmGlossaryTerm" => Command::ConfirmGlossaryTerm {
            context: field("context"),
            id: field("id"),
        },
        "rejectGlossaryTerm" => Command::RejectGlossaryTerm {
            context: field("context"),
            id: field("id"),
            reason: field("reason"),
        },
        "ask" => Command::Ask {
            conversation_id: field("conversationId"),
            question: field("question"),
            context: field("context"),
        },
        "getInquiry" => Command::GetInquiry {
            conversation_id: field("conversationId"),
        },
        "closeAsk" => Command::CloseAsk {
            conversation_id: field("conversationId"),
        },
        "getProviders" => Command::GetProviders,
        "createProvider" => Command::CreateProvider {
            request_id: field("requestId"),
            provider: field("provider"),
            label: field("label"),
            key: field("key"),
        },
        "saveProvider" => Command::SaveProvider {
            request_id: field("requestId"),
            id: field("id"),
            provider: field("provider"),
            label: field("label"),
            key: field("key"),
        },
        "deleteProvider" => Command::DeleteProvider {
            request_id: field("requestId"),
            id: field("id"),
        },
        "setProviderEnabled" => Command::SetProviderEnabled {
            request_id: field("requestId"),
            id: field("id"),
            enabled: field("enabled"),
        },
        "refreshProviders" => Command::RefreshProviders,
        _ => return None,
    })
}
