//! Built-in tools.
#![forbid(unsafe_code)]

pub mod checkpoint;
mod command;
mod files;
mod git;
mod search;
mod web;
pub mod workspace;

pub use command::{Background, cap_output};
pub use web::{fetch_text, is_public_ip};

use async_trait::async_trait;
use caius_types::{Risk, ToolSpec};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

pub type OutputSink = UnboundedSender<String>;

/// Shared per session.
pub struct Ctx {
    /// Canonical project folder.
    pub root: PathBuf,
    /// Content hash of every file read or written in this session.
    pub seen: Mutex<HashMap<PathBuf, blake3::Hash>>,
    /// `caius` executable used as the sandbox helper. `None` runs unconfined.
    pub helper: Option<PathBuf>,
    pub extra_write: Vec<PathBuf>,
    pub tmp: PathBuf,
    pub output_cap: u32,
    pub max_timeout_s: u64,
    /// Environment variables holding Caius's own keys (TL-23).
    pub strip_env: Vec<String>,
    pub unchanged_notes: bool,
    pub background: Arc<Background>,
    pub blobs: PathBuf,
    pub searxng: Option<String>,
}

/// What the policy engine needs to know about one call.
#[derive(Debug, Clone)]
pub struct Assessment {
    pub risk: Risk,
    pub subject: String,
    pub summary: String,
    /// Exact command or diff shown on the approval card.
    pub detail: String,
    pub parts: Vec<String>,
    pub opaque: bool,
    pub in_project: bool,
    pub network: bool,
    /// Files this call will change.
    pub writes: Vec<PathBuf>,
}

impl Assessment {
    pub fn new(risk: Risk, subject: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            risk,
            subject: subject.into(),
            summary: summary.into(),
            detail: String::new(),
            parts: vec![],
            opaque: false,
            in_project: true,
            network: false,
            writes: vec![],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
    pub exit_code: Option<i32>,
    /// Content came from outside and must be marked as data (AG-13).
    pub untrusted: bool,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("{0}")]
    Msg(String),
    #[error("{0}: {1}")]
    Io(String, std::io::Error),
    #[error("interrupted by the user")]
    Cancelled,
}
pub(crate) fn msg<T>(s: impl Into<String>) -> Result<T, ToolError> {
    Err(ToolError::Msg(s.into()))
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    fn assess(&self, args: &Value, ctx: &Ctx) -> Result<Assessment, ToolError>;
    /// `allow_net` is true when the user approved outbound access for this call.
    async fn run(&self, args: &Value, ctx: &Ctx, call: Call) -> Result<ToolResult, ToolError>;
}

/// Per-call handles.
pub struct Call {
    pub out: OutputSink,
    pub cancel: CancellationToken,
    pub allow_net: bool,
}

/// All built-in tools in a fixed order (AG-12).
pub fn builtin() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(files::ReadFile),
        Arc::new(files::WriteFile),
        Arc::new(files::EditFile),
        Arc::new(search::ListDir),
        Arc::new(search::Glob),
        Arc::new(search::Search),
        Arc::new(command::RunCommand),
        Arc::new(command::TaskOutput),
        Arc::new(command::TaskStop),
        Arc::new(git::Git("git_status")),
        Arc::new(git::Git("git_diff")),
        Arc::new(git::Git("git_log")),
        Arc::new(web::WebFetch),
        Arc::new(web::WebSearch),
    ]
}

pub(crate) fn arg<'a>(a: &'a Value, k: &str) -> Result<&'a str, ToolError> {
    a[k].as_str().ok_or_else(|| ToolError::Msg(format!("missing argument `{k}`")))
}

pub(crate) fn spec(name: &str, description: &str, props: Value, required: &[&str]) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        schema: json!({"type":"object","properties":props,"required":required,"additionalProperties":false}),
    }
}

/// Resolve a path against the project, following symlinks before any check (SBX-05).
/// Returns the real path and whether it is inside the project.
pub fn resolve(ctx: &Ctx, path: &str) -> Result<(PathBuf, bool), ToolError> {
    if path.contains('\0') {
        return msg("path contains a NUL byte");
    }
    let mut full = PathBuf::new();
    // Normalise `..` lexically only after joining; `canonical` then resolves links.
    for c in ctx.root.join(path).components() {
        full.push(c);
    }
    if full.components().any(|c| c == std::path::Component::ParentDir) && !full.exists() {
        return msg(format!("{path} does not exist"));
    }
    let real = caius_sandbox::canonical(&full).map_err(|e| ToolError::Io(path.into(), e))?;
    let inside = real.starts_with(&ctx.root);
    Ok((real, inside))
}

pub fn rel(ctx: &Ctx, p: &Path) -> String {
    p.strip_prefix(&ctx.root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Compact unified diff.
pub fn diff(old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new).unified_diff().context_radius(2).to_string()
}

#[cfg(test)]
pub(crate) fn test_ctx(root: &Path) -> Ctx {
    let root = std::fs::canonicalize(root).unwrap();
    let blobs = root.join(".blobs");
    std::fs::create_dir_all(&blobs).unwrap();
    Ctx {
        seen: Mutex::default(),
        helper: None,
        extra_write: vec![],
        tmp: std::env::temp_dir(),
        output_cap: 8000,
        max_timeout_s: 600,
        strip_env: vec!["MY_KEY".into()],
        unchanged_notes: true,
        background: Arc::default(),
        blobs,
        searxng: None,
        root,
    }
}
#[cfg(test)]
pub(crate) fn test_call() -> Call {
    Call { out: tokio::sync::mpsc::unbounded_channel().0, cancel: CancellationToken::new(), allow_net: false }
}
