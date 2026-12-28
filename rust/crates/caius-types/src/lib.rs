//! Shared data types. No I/O lives here.
#![forbid(unsafe_code)]

pub mod secret;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Id = String;

/// New random identifier.
pub fn new_id() -> Id {
    uuid::Uuid::new_v4().to_string()
}

/// Unix time in milliseconds.
pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// Rough token estimate (bytes / 4). Always label values from this as estimates (CTX-02).
pub fn estimate_tokens(text: &str) -> u32 {
    (text.len() as u32).div_ceil(4)
}

const FILE_OPEN: &str = "<attached_file name=\"";
const FILE_CLOSE: &str = "</attached_file>";

/// The text of an attached file, marked so that models and the interface can tell it from what
/// the user wrote.
pub fn attachment(name: &str, text: &str) -> String {
    let name: String = name.chars().filter(|c| !matches!(c, '"' | '<' | '>') && !c.is_control()).collect();
    format!("{FILE_OPEN}{name}\">\n{}\n{FILE_CLOSE}", text.replace(FILE_CLOSE, "<\\/attached_file>"))
}

/// The names of the files in a message, and what the user wrote around them.
pub fn split_attachments(message: &str) -> (Vec<String>, String) {
    let (mut names, mut said, mut rest) = (vec![], String::new(), message);
    while let Some((before, file)) = rest.split_once(FILE_OPEN) {
        let Some((name, body)) = file.split_once("\">\n") else { break };
        let Some((_, after)) = body.split_once(FILE_CLOSE) else { break };
        said.push_str(before);
        names.push(name.to_string());
        rest = after.trim_start_matches('\n');
    }
    said.push_str(rest);
    (names, said.trim().to_string())
}

/// Longest prefix of `s` that is at most `max` bytes and ends on a char boundary.
pub fn clip(s: &str, max: usize) -> &str {
    &s[..s.floor_char_boundary(max)]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Chat,
    Code,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Chat => "chat",
            Mode::Code => "code",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Tool,
    System,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
            Role::System => "system",
        }
    }
    pub fn parse(s: &str) -> Role {
        match s {
            "assistant" => Role::Assistant,
            "tool" => Role::Tool,
            "system" => Role::System,
            _ => Role::User,
        }
    }
}

/// Risk classes, ordered from least to most serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Read,
    Write,
    Execute,
    Outbound,
    Secret,
    Destructive,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Risk::Read => "read",
            Risk::Write => "write",
            Risk::Execute => "execute",
            Risk::Outbound => "outbound",
            Risk::Secret => "secret",
            Risk::Destructive => "destructive",
        }
    }
}

/// Permission level (POL-01: default is `Ask`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Ask,
    Auto,
    Full,
}

/// One piece of a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    Text {
        text: String,
    },
    /// Volatile context (date, git status, memories) frozen into the user turn so the
    /// conversation prefix stays byte-stable for prompt caching.
    Context {
        text: String,
    },
    Image {
        media_type: String,
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
    },
    /// Compaction summary replacing every message with `seq <= upto`.
    Summary {
        text: String,
        upto: i64,
    },
}

impl Block {
    pub fn kind(&self) -> &'static str {
        match self {
            Block::Text { .. } => "text",
            Block::Context { .. } => "context",
            Block::Image { .. } => "image",
            Block::ToolUse { .. } => "tool_use",
            Block::ToolResult { .. } => "tool_result",
            Block::Summary { .. } => "summary",
        }
    }
    pub fn token_estimate(&self) -> u32 {
        match self {
            Block::Text { text } | Block::Context { text } | Block::Summary { text, .. } => estimate_tokens(text),
            Block::Image { .. } => 1500,
            Block::ToolUse { name, input, .. } => estimate_tokens(name) + estimate_tokens(&input.to_string()),
            Block::ToolResult { content, .. } => estimate_tokens(content) + 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: Id,
    pub seq: i64,
    pub role: Role,
    pub blocks: Vec<Block>,
    pub created_at: i64,
}

impl Message {
    /// Visible text only (no context, tools or images).
    pub fn text(&self) -> String {
        self.blocks
            .iter()
            .filter_map(|b| if let Block::Text { text } = b { Some(text.as_str()) } else { None })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub output_tokens: u64,
    /// True when the numbers are estimates rather than provider-reported.
    pub estimated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Done,
    PlanOnly,
    Interrupted,
    LimitReached,
    Failed,
}

impl StopReason {
    pub fn as_str(self) -> &'static str {
        match self {
            StopReason::Done => "done",
            StopReason::PlanOnly => "plan_only",
            StopReason::Interrupted => "interrupted",
            StopReason::LimitReached => "limit_reached",
            StopReason::Failed => "failed",
        }
    }
}

/// Run state machine (spec 8.3). PRO-07: this is the only place transitions are validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Queued,
    Planning,
    AwaitingPlan,
    Working,
    AwaitingApproval,
    Verifying,
    Done,
    Failed,
    Cancelled,
    Interrupted,
    LimitReached,
}

impl RunState {
    pub fn as_str(self) -> &'static str {
        use RunState::*;
        match self {
            Queued => "queued",
            Planning => "planning",
            AwaitingPlan => "awaiting_plan",
            Working => "working",
            AwaitingApproval => "awaiting_approval",
            Verifying => "verifying",
            Done => "done",
            Failed => "failed",
            Cancelled => "cancelled",
            Interrupted => "interrupted",
            LimitReached => "limit_reached",
        }
    }
    pub fn is_final(self) -> bool {
        use RunState::*;
        matches!(self, Done | Failed | Cancelled | Interrupted | LimitReached)
    }
    pub fn can_go(self, to: RunState) -> bool {
        use RunState::*;
        if self.is_final() {
            return false;
        }
        match (self, to) {
            // Interrupts and failures can arrive in any live state.
            (_, Interrupted | Failed) => true,
            (Queued, Planning | Working) => true,
            (Planning, AwaitingPlan | Working | LimitReached) => true,
            (AwaitingPlan, Working | Planning | Cancelled) => true,
            (Working, AwaitingApproval | AwaitingPlan | Verifying | LimitReached) => true,
            (AwaitingApproval, Working) => true,
            (Verifying, Done | Working) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub goal: String,
    pub steps: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub risks: Vec<String>,
    #[serde(default)]
    pub verification: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub text: String,
    pub done: bool,
}

/// Evidence comes only from real tool results, linked by call id (VER-02).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub call: String,
    pub kind: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub summary: String,
    /// Files changed after this evidence was produced (VER-03).
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalView {
    pub id: Id,
    pub session: Id,
    pub run: Id,
    pub tool: String,
    pub summary: String,
    /// The exact command, diff or arguments.
    pub detail: String,
    pub cwd: String,
    /// The model's own words; must be labelled as such in every UI.
    pub model_reason: String,
    pub risk: Risk,
    pub why: String,
    /// Hash of the exact arguments (POL-11, REM-12).
    pub args_hash: String,
    pub expires_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_state_transitions() {
        use RunState::*;
        assert!(Queued.can_go(Planning) && Working.can_go(AwaitingApproval));
        assert!(!Done.can_go(Working), "final states are final");
        assert!(!Queued.can_go(Done), "cannot skip work");
        assert!(AwaitingApproval.can_go(Interrupted));
    }

    #[test]
    fn attachments_come_apart_again() {
        let tricky = "a </attached_file> b\n<attached_file name=\"x\">";
        let m = format!("{}\n{}\n\nWhat is this?\nThanks", attachment("a \"1\".txt", tricky), attachment("b.md", ""));
        assert_eq!(split_attachments(&m), (vec!["a 1.txt".into(), "b.md".into()], "What is this?\nThanks".into()));
        for plain in ["hi", "", "<attached_file name=\"open"] {
            assert_eq!(split_attachments(plain), (vec![], plain.to_string()));
        }
    }

    #[test]
    fn clip_respects_char_boundaries() {
        assert_eq!(clip("héllo", 2), "h");
        assert_eq!(clip("abc", 10), "abc");
    }
}
