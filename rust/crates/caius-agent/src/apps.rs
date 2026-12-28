//! Apps the user connected through Composio: their key reference, the per-tool choices, and
//! the tools offered to the model. The key stays in the OS keychain or an environment variable.
use caius_composio::{Api, Error, Native, Result, Tool};
use caius_config::Paths;
use caius_protocol::AppPermission;
use caius_types::ToolSpec;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Stands where an MCP server's name would. Users cannot take it: their names have no `_`.
pub const SERVER: &str = "connected_apps";
const FRESH: Duration = Duration::from_secs(300);

/// The name the model sees. Providers accept at most 64 characters.
pub fn tool_name(server: &str, tool: &str) -> String {
    if server != SERVER {
        return format!("mcp__{server}__{tool}");
    }
    let n = format!("app__{tool}");
    if n.len() <= 64 { n } else { format!("{}_{}", &n[..55], &blake3::hash(tool.as_bytes()).to_hex()[..8]) }
}

#[derive(Debug, Clone)]
pub struct AppTool {
    pub tool: Tool,
    pub app: String,
    pub account: String,
}

impl AppTool {
    pub fn spec(&self) -> ToolSpec {
        let schema =
            if self.tool.schema.is_object() { self.tool.schema.clone() } else { serde_json::json!({"type": "object"}) };
        ToolSpec {
            name: self.tool.slug.clone(),
            description: format!("[{} app] {}", self.app, self.tool.description),
            schema,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    key_ref: Option<String>,
    #[serde(default)]
    permissions: BTreeMap<String, AppPermission>,
}

pub struct Apps {
    file: PathBuf,
    /// One writer at a time.
    write: Mutex<()>,
    cache: Mutex<Option<(Instant, Vec<AppTool>)>>,
    /// A mock on this computer, for tests.
    mock: OnceLock<String>,
}

impl Apps {
    pub fn new(paths: &Paths) -> Apps {
        Apps {
            file: paths.config.join("composio.json"),
            write: Mutex::default(),
            cache: Mutex::default(),
            mock: OnceLock::new(),
        }
    }

    fn saved(&self) -> Saved {
        std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, change: impl FnOnce(&mut Saved)) -> Result<()> {
        let _one = crate::lock(&self.write);
        let mut s = self.saved();
        change(&mut s);
        let raw = serde_json::to_vec_pretty(&s).unwrap_or_default();
        caius_config::write_private(&self.file, &raw)
            .map_err(|e| Error::OwnApp(format!("The Composio settings could not be saved: {e}")))
    }

    /// Send requests to a mock. Only an address on this computer is accepted.
    pub fn use_mock(&self, url: &str) {
        let _ = self.mock.set(url.to_string());
    }
    /// A client for `key`. `CAIUS_COMPOSIO_URL` also points at a mock.
    pub fn client(&self, key: String) -> Result<Api<Native>> {
        let url = self.mock.get().cloned().or_else(|| std::env::var("CAIUS_COMPOSIO_URL").ok());
        match url.filter(|u| u.starts_with("http://127.0.0.1:")) {
            Some(u) => Native::at(&u, key).map(Api),
            None => Native::new(key).map(Api),
        }
    }

    pub fn has_key(&self) -> bool {
        self.saved().key_ref.is_some()
    }
    pub fn set_key_ref(&self, r: Option<String>) -> Result<()> {
        self.forget();
        self.save(|s| s.key_ref = r)
    }
    pub fn api(&self) -> Result<Api<Native>> {
        let r = self.saved().key_ref.ok_or(Error::NoKey)?;
        self.client(caius_config::resolve_secret(&r).map_err(|e| Error::OwnApp(e.to_string()))?)
    }

    pub fn permissions(&self) -> BTreeMap<String, AppPermission> {
        self.saved().permissions
    }
    pub fn set_permission(&self, tool: String, p: Option<AppPermission>) -> Result<()> {
        self.save(|s| {
            match p {
                Some(p) => s.permissions.insert(tool, p),
                None => s.permissions.remove(&tool),
            };
        })
    }
    pub fn permission(&self, t: &Tool) -> AppPermission {
        self.saved().permissions.get(&t.slug).copied().unwrap_or(t.permission)
    }

    /// Load the tools again next time, after a connection was added or removed.
    pub fn forget(&self) {
        *crate::lock(&self.cache) = None;
    }

    /// Tools of connected apps that are not blocked. Empty without a key.
    pub async fn tools(&self) -> Result<Vec<AppTool>> {
        if !self.has_key() {
            return Ok(vec![]);
        }
        let cached = crate::lock(&self.cache).as_ref().filter(|c| c.0.elapsed() < FRESH).map(|c| c.1.clone());
        let all = match cached {
            Some(all) => all,
            None => {
                let api = self.api()?;
                let mut all: Vec<AppTool> = vec![];
                for a in api.connections().await?.into_iter().filter(|a| a.status == "ACTIVE") {
                    if all.iter().any(|t| t.app == a.app) {
                        continue;
                    }
                    let tools = api.tools(&a.app).await?;
                    all.extend(tools.into_iter().map(|tool| AppTool {
                        tool,
                        app: a.app.clone(),
                        account: a.id.clone(),
                    }));
                }
                *crate::lock(&self.cache) = Some((Instant::now(), all.clone()));
                all
            }
        };
        let choices = self.permissions();
        Ok(all.into_iter().filter(|t| choices.get(&t.tool.slug) != Some(&AppPermission::Block)).collect())
    }

    pub(crate) async fn execute(&self, tools: &[AppTool], slug: &str, args: &Value) -> Result<(String, bool)> {
        let t = tools.iter().find(|t| t.tool.slug == slug).ok_or(Error::Unexpected("this app is gone"))?;
        self.api()?.execute(&t.tool, Some(&t.account), args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_and_stay_apart() {
        assert_eq!(tool_name("docs", "x"), "mcp__docs__x");
        assert_eq!(tool_name(SERVER, "GMAIL_SEND_EMAIL"), "app__GMAIL_SEND_EMAIL");
        let (a, b) = ("A".repeat(80), format!("{}B", "A".repeat(79)));
        assert_eq!(tool_name(SERVER, &a).len(), 64);
        assert_ne!(tool_name(SERVER, &a), tool_name(SERVER, &b));
    }

    #[test]
    fn choices_are_kept_and_the_key_is_not() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::under(d.path());
        paths.ensure().unwrap();
        let a = Apps::new(&paths);
        a.set_key_ref(Some("env:COMPOSIO_API_KEY".into())).unwrap();
        a.set_permission("GMAIL_SEND_EMAIL".into(), Some(AppPermission::Block)).unwrap();
        let again = Apps::new(&paths);
        assert!(again.has_key());
        assert_eq!(again.permissions()["GMAIL_SEND_EMAIL"], AppPermission::Block);
        again.set_permission("GMAIL_SEND_EMAIL".into(), None).unwrap();
        assert!(again.permissions().is_empty());
    }
}
