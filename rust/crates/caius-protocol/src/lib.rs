//! Client <-> daemon messages. One schema for local WebSocket and remote iroh (PRO-01).
#![forbid(unsafe_code)]

use caius_types::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Major protocol version (PRO-02, PRO-05).
pub const VERSION: u16 = 1;
/// Largest single message in bytes (PRO-06).
pub const MAX_MESSAGE: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub v: u16,
    pub id: Id,
    pub body: T,
}

impl<T> Envelope<T> {
    pub fn new(body: T) -> Self {
        Self { v: VERSION, id: new_id(), body }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    AllowOnce,
    AllowSession,
    Reject,
}

/// What Caius may do with one tool of a connected app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppPermission {
    Allow,
    Ask,
    Block,
}

/// Rights a paired device may hold (REM-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    View,
    Chat,
    Approve,
    Run,
    Admin,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Scope> {
        serde_json::from_value(Value::String(s.trim().to_string())).ok()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello {
        client: String,
    },
    CreateSession {
        #[serde(default)]
        project: Option<Id>,
        mode: Mode,
        /// Working folder. Required for code mode.
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        incognito: bool,
    },
    SendMessage {
        session: Id,
        content: Vec<Block>,
        /// Investigate and propose only; no writes.
        #[serde(default)]
        plan_only: bool,
        /// No human is watching: deny instead of asking (CLI-03).
        #[serde(default)]
        non_interactive: bool,
        /// Keep the web tools away from this message.
        #[serde(default)]
        no_web: bool,
    },
    /// Put a chat into a project, or take it out with `None`.
    SetProject {
        session: Id,
        #[serde(default)]
        project: Option<Id>,
    },
    /// Choose the design system a chat follows.
    SetDesign {
        session: Id,
        #[serde(default)]
        design: Option<Id>,
    },
    Interrupt {
        session: Id,
    },
    Approve {
        approval: Id,
        decision: Decision,
        #[serde(default)]
        note: Option<String>,
        /// Must match the hash shown on the card (REM-12).
        args_hash: String,
    },
    ApprovePlan {
        run: Id,
        approve: bool,
        #[serde(default)]
        edits: Option<String>,
    },
    AnswerQuestion {
        question: Id,
        answer: String,
    },
    Fork {
        session: Id,
        at_message: Option<Id>,
        #[serde(default)]
        worktree: bool,
    },
    Checkpoints {
        session: Id,
    },
    Revert {
        checkpoint: Id,
        #[serde(default)]
        paths: Option<Vec<String>>,
        #[serde(default)]
        force: bool,
    },
    Diff {
        session: Id,
    },
    ListSessions {
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
    },
    GetSession {
        session: Id,
    },
    DeleteSession {
        session: Id,
    },
    /// Replays stored events after `since_seq`, then streams live ones (PRO-04).
    Subscribe {
        session: Id,
        #[serde(default)]
        since_seq: i64,
    },
    SetModel {
        session: Id,
        provider: String,
        model: String,
    },
    /// Local clients only. `full` needs `confirm == "I understand"` (POL-02).
    SetLevel {
        session: Id,
        level: Level,
        #[serde(default)]
        confirm: String,
    },
    TrustFolder {
        path: String,
        trusted: bool,
    },
    Compact {
        session: Id,
    },
    Handoff {
        session: Id,
    },

    ProjectCreate {
        name: String,
        #[serde(default)]
        instructions: String,
        #[serde(default)]
        root: Option<String>,
    },
    ProjectList,
    /// One project with its chats and the names of its files.
    ProjectGet {
        project: Id,
    },
    ProjectUpdate {
        project: Id,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        instructions: Option<String>,
    },
    ProjectRemoveFile {
        project: Id,
        name: String,
    },
    ProjectAddFile {
        project: Id,
        name: String,
        text: String,
    },
    /// Without `confirm`, only reports what would be removed (PJ-06).
    ProjectDelete {
        project: Id,
        #[serde(default)]
        confirm: bool,
    },

    /// Rules for how things Caius designs should look, by name.
    DesignList,
    DesignSave {
        #[serde(default)]
        id: Option<Id>,
        name: String,
        rules: String,
    },
    DesignDelete {
        id: Id,
    },

    MemoryList {
        #[serde(default)]
        project: Option<Id>,
        #[serde(default)]
        history: bool,
    },
    MemorySearch {
        query: String,
    },
    MemoryAdd {
        subject: String,
        fact: String,
        #[serde(default)]
        project: Option<Id>,
    },
    MemoryEdit {
        id: Id,
        fact: String,
    },
    MemoryPin {
        id: Id,
        pinned: bool,
    },
    MemoryForget {
        id: Id,
    },
    DecisionAdd {
        #[serde(default)]
        project: Option<Id>,
        topic: String,
        choice: String,
        status: String,
        reason: String,
    },
    DecisionList {
        #[serde(default)]
        project: Option<Id>,
    },

    ProviderList,
    ProviderAdd {
        name: String,
        kind: String,
        base_url: String,
        #[serde(default)]
        key: Option<String>,
        model: String,
    },
    ProviderTest {
        name: String,
        #[serde(default)]
        model: Option<String>,
    },
    ProviderModels {
        name: String,
    },
    McpList,
    McpAdd {
        name: String,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        token: Option<String>,
        #[serde(default)]
        headers: std::collections::BTreeMap<String, String>,
        /// Environment of a local server. Values are kept like header values.
        #[serde(default)]
        env: std::collections::BTreeMap<String, String>,
    },
    /// Enabling approves the exact command and the current tool definitions (MCP-06, MCP-08).
    McpEnable {
        name: String,
        enabled: bool,
    },
    McpTool {
        server: String,
        tool: String,
        enabled: bool,
    },
    McpRestart {
        name: String,
    },
    McpRemove {
        name: String,
    },
    SkillList {
        #[serde(default)]
        cwd: Option<String>,
    },
    SkillAdd {
        source: String,
    },
    SkillEnable {
        name: String,
        enabled: bool,
        #[serde(default)]
        cwd: Option<String>,
    },
    SkillRemove {
        name: String,
    },
    DevicePair {
        scopes: Vec<Scope>,
    },
    DeviceConfirm {
        pairing: Id,
        accept: bool,
    },
    DeviceList,
    DeviceRevoke {
        id: Id,
    },
    RoutineAdd {
        name: String,
        cron: String,
        prompt: String,
        cwd: String,
        #[serde(default)]
        tools: Vec<String>,
        #[serde(default)]
        run_missed: bool,
    },
    RoutineList,
    RoutineEnable {
        id: Id,
        enabled: bool,
    },
    RoutineRun {
        id: Id,
    },
    RoutineHistory {
        id: Id,
    },
    UsageSummary {
        #[serde(default)]
        session: Option<Id>,
    },
    Artifacts {
        session: Id,
    },
    Artifact {
        id: Id,
    },
    /// The newest version of every artifact, from all chats.
    ArtifactList,
    ExportAll {
        dir: String,
    },
    /// Files of the session's folder. Admin-only: never offered to remote devices by default.
    WorkspaceList {
        session: Id,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        query: Option<String>,
    },
    WorkspaceFile {
        session: Id,
        path: String,
    },
    /// Explicit user-authorized edit of an existing text file in a session folder.
    /// The confirmation phrase is checked by the engine; remote clients have Admin scope.
    WorkspaceWrite {
        session: Id,
        path: String,
        text: String,
        #[serde(default)]
        confirm: String,
    },
    /// Installed coding agents and what they report about usage.
    AgentStatus,
    McpTools {
        name: String,
    },
    /// Make this model the default for new sessions.
    ProviderUseModel {
        name: String,
        model: String,
    },
    /// Whether a Composio key is set. The key itself is never returned.
    ComposioStatus,
    /// Check and store the user's own Composio API key, or remove it with `None`.
    ComposioKey {
        #[serde(default)]
        key: Option<String>,
    },
    ComposioApps {
        #[serde(default)]
        search: String,
        #[serde(default)]
        category: String,
        #[serde(default)]
        cursor: String,
    },
    ComposioCategories,
    ComposioApp {
        slug: String,
    },
    ComposioConnections,
    /// Start a sign-in. `callback` is where the browser returns; the daemon fills in its own.
    ComposioConnect {
        slug: String,
        #[serde(default)]
        callback: Option<String>,
    },
    /// The state of one connection, as Composio reports it.
    ComposioAccount {
        id: String,
    },
    ComposioDisconnect {
        id: String,
    },
    /// Choices that differ from the defaults, by tool.
    ComposioPermissions,
    /// `None` goes back to the default.
    ComposioPermission {
        tool: String,
        #[serde(default)]
        permission: Option<AppPermission>,
    },
    Status,
    Shutdown,
}

impl ClientMsg {
    /// Scope a remote device needs. Anything not listed is `Admin` (REM-05), so new
    /// messages are closed to remote devices until someone decides otherwise.
    pub fn scope(&self) -> Scope {
        use ClientMsg::*;
        match self {
            Hello { .. }
            | ListSessions { .. }
            | GetSession { .. }
            | Subscribe { .. }
            | Diff { .. }
            | Checkpoints { .. }
            | AgentStatus
            | ProjectList
            | ProjectGet { .. }
            | DesignList
            | ArtifactList
            | UsageSummary { .. }
            | Artifacts { .. }
            | Artifact { .. }
            | ProviderList
            | ProviderModels { .. }
            | ComposioStatus
            | ComposioPermissions
            | Status => Scope::View,
            CreateSession { mode: Mode::Chat, .. } | Interrupt { .. } | AnswerQuestion { .. } => Scope::Chat,
            // A device that may approve each use of a tool may also answer once for all of them.
            Approve { .. } | ApprovePlan { .. } | ComposioPermission { .. } => Scope::Approve,
            // Only among models the computer already has.
            SetModel { .. } | ProviderUseModel { .. } => Scope::Run,
            // Notes for the model, like a message. A new folder still needs the computer, and so
            // does deleting a project, which takes its chats along.
            ProjectCreate { root: None, .. }
            | ProjectUpdate { .. }
            | ProjectAddFile { .. }
            | ProjectRemoveFile { .. }
            | SetProject { .. }
            | SetDesign { .. }
            | DesignSave { .. }
            | DesignDelete { .. } => Scope::Run,
            CreateSession { .. } | SendMessage { .. } | Fork { .. } | Compact { .. } | Handoff { .. } => Scope::Run,
            _ => Scope::Admin,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Ok,
    Error,
    Denied,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    UserMessage {
        text: String,
    },
    RunStarted {
        run: Id,
    },
    StateChanged {
        run: Id,
        state: RunState,
    },
    TextDelta {
        run: Id,
        text: String,
    },
    ThinkingDelta {
        run: Id,
        text: String,
    },
    PlanProposed {
        run: Id,
        plan: Plan,
    },
    PlanResolved {
        run: Id,
        approved: bool,
    },
    Checklist {
        run: Id,
        items: Vec<ChecklistItem>,
    },
    ToolStarted {
        run: Id,
        call: String,
        name: String,
        summary: String,
    },
    ToolOutput {
        run: Id,
        call: String,
        chunk: String,
    },
    ToolFinished {
        run: Id,
        call: String,
        status: ToolStatus,
        preview: String,
    },
    ApprovalNeeded {
        approval: ApprovalView,
    },
    ApprovalResolved {
        approval: Id,
        decision: Decision,
        by: String,
    },
    QuestionAsked {
        question: Id,
        text: String,
        options: Vec<String>,
    },
    QuestionAnswered {
        question: Id,
        answer: String,
    },
    Evidence {
        run: Id,
        items: Vec<EvidenceItem>,
        warnings: Vec<String>,
    },
    MemorySaved {
        id: Id,
        subject: String,
        fact: String,
    },
    MemoryUsed {
        ids: Vec<Id>,
        facts: Vec<String>,
    },
    ContextMeter {
        used: u32,
        available: u32,
        estimated: bool,
    },
    ArtifactCreated {
        id: Id,
        name: String,
        version: i64,
    },
    Checkpoint {
        id: Id,
        kind: String,
    },
    UsageUpdated {
        run: Id,
        usage: Usage,
        cost_micros: Option<i64>,
    },
    /// Retries, fallbacks, compaction: anything the user should see but that is not an error.
    Notice {
        text: String,
    },
    RunFinished {
        run: Id,
        reason: StopReason,
        detail: String,
    },
    Error {
        code: String,
        message: String,
        retryable: bool,
    },
}

/// How local clients find the daemon. Stored in a file only the current user can read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointInfo {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub version: String,
}

// Messages are encoded right after they are built, so boxing the large variant gains nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Reply {
        to: Id,
        data: Value,
    },
    Fail {
        to: Id,
        code: String,
        message: String,
    },
    Event {
        session: Id,
        seq: i64,
        event: ServerEvent,
    },
    /// A device finished the pairing handshake and waits for confirmation on the computer.
    PairingRequest {
        pairing: Id,
        device_name: String,
        check_code: String,
    },
}

/// Parse and version-check one incoming message.
pub fn decode_client(raw: &[u8]) -> Result<Envelope<ClientMsg>, String> {
    if raw.len() > MAX_MESSAGE {
        return Err(format!("message is {} bytes; the limit is {MAX_MESSAGE}", raw.len()));
    }
    let v: Value = serde_json::from_slice(raw).map_err(|e| format!("not valid JSON: {e}"))?;
    match v.get("v").and_then(Value::as_u64) {
        Some(n) if n == u64::from(VERSION) => {}
        Some(n) => {
            return Err(format!(
                "protocol version {n} is not supported; this daemon speaks version {VERSION}. Update the older side."
            ));
        }
        None => return Err("missing protocol version field `v`".into()),
    }
    serde_json::from_value(v).map_err(|e| format!("unknown or malformed message: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rejects_other_versions_readably() {
        let e = decode_client(br#"{"v":9,"id":"x","body":{"type":"status"}}"#).unwrap_err();
        assert!(e.contains("version 9") && e.contains("version 1"), "{e}");
    }

    #[test]
    fn admin_is_the_default_scope() {
        assert_eq!(ClientMsg::Shutdown.scope(), Scope::Admin);
        assert_eq!(
            ClientMsg::SetLevel { session: "s".into(), level: Level::Full, confirm: String::new() }.scope(),
            Scope::Admin
        );
        assert_eq!(ClientMsg::TrustFolder { path: "/".into(), trusted: true }.scope(), Scope::Admin);
        // A phone may choose among the models that exist, but not add one or see a key.
        assert_eq!(ClientMsg::ProviderList.scope(), Scope::View);
        let new = |root: Option<&str>| ClientMsg::ProjectCreate {
            name: "a".into(),
            instructions: String::new(),
            root: root.map(str::to_string),
        };
        assert_eq!((new(None).scope(), new(Some("/")).scope()), (Scope::Run, Scope::Admin));
        assert_eq!(ClientMsg::ProjectDelete { project: "a".into(), confirm: true }.scope(), Scope::Admin);
        assert_eq!(ClientMsg::ProviderTest { name: "a".into(), model: None }.scope(), Scope::Admin);
        assert_eq!(ClientMsg::ComposioKey { key: None }.scope(), Scope::Admin);
        assert_eq!(ClientMsg::ComposioConnections.scope(), Scope::Admin);
        assert_eq!(ClientMsg::ComposioPermission { tool: "a".into(), permission: None }.scope(), Scope::Approve);
        assert_eq!(ClientMsg::WorkspaceFile { session: "s".into(), path: "a".into() }.scope(), Scope::Admin);
        assert_eq!(ClientMsg::AgentStatus.scope(), Scope::View);
    }

    proptest! {
        #[test]
        fn round_trip(session in ".*", text in ".*", plan_only: bool) {
            let m = Envelope::new(ClientMsg::SendMessage { session, content: vec![Block::Text { text }], plan_only, non_interactive: false, no_web: plan_only });
            let raw = serde_json::to_vec(&m).unwrap();
            let back = decode_client(&raw).unwrap();
            prop_assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&m).unwrap());
        }

        #[test]
        fn decode_never_panics(raw in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = decode_client(&raw);
        }
    }
}
