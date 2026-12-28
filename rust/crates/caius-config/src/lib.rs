//! Configuration, paths and secrets.
#![forbid(unsafe_code)]

use caius_types::{Level, Mode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const OMNIROUTE_PROVIDER: &str = "omniroute";
pub const OMNIROUTE_BASE_URL: &str = "http://127.0.0.1:20128/v1";
pub const OMNIROUTE_MODEL: &str = "auto";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read or write {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("{0} is not valid: {1}")]
    Parse(PathBuf, String),
    #[error("{0}")]
    Secret(String),
    #[error("{0}")]
    Invalid(String),
}

/// Platform directories (CFG-01). `CAIUS_HOME` puts everything under one folder.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    pub fn detect() -> Result<Paths, ConfigError> {
        if let Some(h) = std::env::var_os("CAIUS_HOME") {
            return Ok(Self::under(Path::new(&h)));
        }
        let app = if cfg!(windows) { "Caius" } else { "caius" };
        let d = directories::ProjectDirs::from("", "", app)
            .ok_or_else(|| ConfigError::Invalid("no home folder found; set CAIUS_HOME".into()))?;
        let data = d.data_local_dir().to_path_buf();
        let logs = if cfg!(target_os = "macos") {
            directories::BaseDirs::new()
                .map(|b| b.home_dir().join("Library/Logs/caius"))
                .unwrap_or_else(|| data.join("logs"))
        } else {
            d.state_dir().map(Path::to_path_buf).unwrap_or_else(|| data.join("logs"))
        };
        Ok(Paths { config: d.config_dir().to_path_buf(), data, logs })
    }
    pub fn under(home: &Path) -> Paths {
        Paths { config: home.join("config"), data: home.join("data"), logs: home.join("logs") }
    }
    /// Create all folders, readable by the current user only.
    pub fn ensure(&self) -> Result<(), ConfigError> {
        for d in [&self.config, &self.data, &self.logs, &self.blobs()] {
            std::fs::create_dir_all(d).map_err(|e| ConfigError::Io(d.clone(), e))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| ConfigError::Io(d.clone(), e))?;
            }
        }
        Ok(())
    }
    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.toml")
    }
    pub fn db(&self) -> PathBuf {
        self.data.join("caius.db")
    }
    pub fn blobs(&self) -> PathBuf {
        self.data.join("blobs")
    }
    /// Holds `{port, token, pid}` for local clients.
    pub fn endpoint_file(&self) -> PathBuf {
        self.data.join("daemon.json")
    }
}

/// Write a file only the current user can read.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    std::io::Write::write_all(&mut o.open(&tmp)?, bytes)?;
    std::fs::rename(&tmp, path)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub model: ModelCfg,
    pub providers: BTreeMap<String, ProviderCfg>,
    pub permissions: Permissions,
    pub sandbox: SandboxCfg,
    pub memory: MemoryCfg,
    pub tokens: Tokens,
    pub limits: Limits,
    pub search: SearchCfg,
    pub remote: Remote,
    /// Prices per million tokens, keyed by model name. Unknown stays "unknown" (TOK-17).
    pub prices: BTreeMap<String, Price>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct General {
    pub default_mode: Mode,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ModelCfg {
    pub provider: String,
    pub model: String,
    pub small_provider: Option<String>,
    pub small_model: Option<String>,
    /// Off unless set (PRV-11).
    pub fallback_provider: Option<String>,
    pub fallback_model: Option<String>,
    /// Consent to fall back from a local model to a hosted one (PRV-13).
    pub fallback_allow_hosted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    OpenaiCompatible,
    Ollama,
    #[serde(rename = "omniroute")]
    OmniRoute,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCfg {
    pub kind: ProviderKind,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u32>,
}

impl ProviderCfg {
    /// A local OmniRoute gateway with automatic routing across its connected providers.
    /// The gateway is a preset, not a promise that a provider or API key is already connected.
    pub fn omniroute() -> Self {
        Self {
            kind: ProviderKind::OmniRoute,
            base_url: OMNIROUTE_BASE_URL.into(),
            api_key_ref: None,
            context_window: None,
            max_output: None,
        }
    }

    pub fn is_loopback(&self) -> bool {
        url::Url::parse(&self.base_url).ok().is_some_and(|u| match u.host() {
            Some(url::Host::Domain(d)) => d == "localhost",
            Some(url::Host::Ipv4(i)) => i.is_loopback(),
            Some(url::Host::Ipv6(i)) => i.is_loopback(),
            None => false,
        })
    }
    /// PRV-05: a key would travel unencrypted.
    pub fn leaks_key(&self) -> bool {
        self.base_url.starts_with("http://") && !self.is_loopback()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub effect: Effect,
    pub tool: String,
    #[serde(rename = "match", default = "star")]
    pub pattern: String,
}

fn star() -> String {
    "*".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Permissions {
    pub level: Level,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SandboxCfg {
    /// Extra folders commands may write to, for example a shared package cache.
    pub extra_write: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryCfg {
    pub enabled: bool,
    pub max_injected_tokens: u32,
}
impl Default for MemoryCfg {
    fn default() -> Self {
        Self { enabled: true, max_injected_tokens: 1500 }
    }
}

/// Each optimisation has its own switch (TOK-11).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub prompt_caching: bool,
    pub tool_output_cap: u32,
    pub lazy_tools: bool,
    /// MCP tool count above which only `find_tools` is sent.
    pub lazy_threshold: usize,
    pub repo_map: bool,
    pub repo_map_tokens: u32,
    pub compaction: bool,
    pub unchanged_file_notes: bool,
}
impl Default for Tokens {
    fn default() -> Self {
        Self {
            prompt_caching: true,
            tool_output_cap: 8000,
            lazy_tools: true,
            lazy_threshold: 12,
            repo_map: true,
            repo_map_tokens: 1500,
            compaction: true,
            unchanged_file_notes: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub model_calls: u32,
    pub wall_minutes: u64,
    pub repeated_calls: u32,
    pub tool_errors: u32,
    /// Cost cap per run, in millionths of the price currency. Only works if the price is known.
    pub cost_micros: Option<i64>,
    pub approval_minutes: u64,
    pub command_timeout_max_s: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            model_calls: 50,
            wall_minutes: 60,
            repeated_calls: 3,
            tool_errors: 5,
            cost_micros: None,
            approval_minutes: 30,
            command_timeout_max_s: 1800,
        }
    }
}

/// Web search is disabled until a SearXNG base URL is set (TL-33).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SearchCfg {
    pub searxng_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    pub enabled: bool,
    /// `default` (third-party relays), `disabled` (direct/LAN only) or a relay URL.
    pub relay: String,
}
impl Default for Remote {
    fn default() -> Self {
        Self { enabled: false, relay: "default".into() }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Price {
    pub input: f64,
    pub cache_write: f64,
    pub cache_read: f64,
    pub output: f64,
}

/// What a project file may say. Anything else in it is ignored: a cloned repository must not
/// be able to redirect prompts to another server or grant itself rights (CFG-03, CFG-06).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProjectConfig {
    permissions: ProjectPermissions,
    memory: ProjectMemory,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProjectPermissions {
    level: Option<Level>,
    rules: Vec<Rule>,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProjectMemory {
    enabled: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct Loaded {
    pub config: Config,
    pub project_rules: Vec<Rule>,
    pub warnings: Vec<String>,
}

fn read(path: &Path) -> Result<Option<String>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ConfigError::Io(path.into(), e)),
    }
}

/// Load with precedence environment > project > user > default. CLI flags are applied by the caller.
pub fn load(paths: &Paths, project: Option<&Path>) -> Result<Loaded, ConfigError> {
    let file = paths.config_file();
    let mut out = Loaded::default();
    if let Some(s) = read(&file)? {
        out.config = toml::from_str(&s).map_err(|e| ConfigError::Parse(file.clone(), e.to_string()))?;
    }
    if out.config.permissions.level == Level::Full {
        out.config.permissions.level = Level::Auto;
        out.warnings.push(
            "`full` cannot be set in a config file; it needs a typed confirmation per session. Using `auto`.".into(),
        );
    }
    for name in ["config.toml", "local.toml"] {
        let Some(p) = project.map(|p| p.join(".caius").join(name)) else { continue };
        let Some(s) = read(&p)? else { continue };
        let pc: ProjectConfig = toml::from_str(&s).map_err(|e| ConfigError::Parse(p.clone(), e.to_string()))?;
        if let Some(l) = pc.permissions.level {
            out.config.permissions.level = out.config.permissions.level.min(l);
        }
        for r in pc.permissions.rules {
            if r.effect == Effect::Allow {
                out.warnings.push(format!(
                    "ignored an allow rule for `{}` in {}: projects can only tighten permissions",
                    r.tool,
                    p.display()
                ));
            } else {
                out.project_rules.push(r);
            }
        }
        if pc.memory.enabled == Some(false) {
            out.config.memory.enabled = false;
        }
    }
    if let Ok(v) = std::env::var("CAIUS_PROVIDER") {
        out.config.model.provider = v;
    }
    if let Ok(v) = std::env::var("CAIUS_MODEL") {
        out.config.model.model = v;
    }
    Ok(out)
}

/// Add or replace a provider, keeping the user's comments and formatting.
pub fn save_provider(paths: &Paths, name: &str, p: &ProviderCfg, model: &str) -> Result<(), ConfigError> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(ConfigError::Invalid("provider names use letters, digits, `-` and `_`".into()));
    }
    let file = paths.config_file();
    let text = read(&file)?.unwrap_or_default();
    let mut doc: toml_edit::DocumentMut =
        text.parse().map_err(|e: toml_edit::TomlError| ConfigError::Parse(file.clone(), e.to_string()))?;
    let item = toml_edit::ser::to_document(p).map_err(|e| ConfigError::Invalid(e.to_string()))?;
    if !doc.contains_key("providers") {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        doc["providers"] = toml_edit::Item::Table(t);
    }
    doc["providers"][name] = toml_edit::Item::Table(item.as_table().clone());
    let unset = doc.get("model").and_then(|m| m.get("model")).and_then(|m| m.as_str()).is_none_or(str::is_empty);
    if unset && !model.is_empty() {
        if !doc.contains_key("model") {
            doc["model"] = toml_edit::table();
        }
        doc["model"]["provider"] = toml_edit::value(name);
        doc["model"]["model"] = toml_edit::value(model);
    }
    write_private(&file, doc.to_string().as_bytes()).map_err(|e| ConfigError::Io(file, e))
}

/// Make `provider` and `model` the default for new sessions (keeps the rest of the file).
pub fn set_default_model(paths: &Paths, provider: &str, model: &str) -> Result<(), ConfigError> {
    let file = paths.config_file();
    let text = read(&file)?.unwrap_or_default();
    let mut doc: toml_edit::DocumentMut =
        text.parse().map_err(|e: toml_edit::TomlError| ConfigError::Parse(file.clone(), e.to_string()))?;
    if !doc.contains_key("model") {
        doc["model"] = toml_edit::table();
    }
    doc["model"]["provider"] = toml_edit::value(provider);
    doc["model"]["model"] = toml_edit::value(model);
    write_private(&file, doc.to_string().as_bytes()).map_err(|e| ConfigError::Io(file, e))
}

/// Resolve `keychain:service/name` or `env:VAR` (CFG-04).
#[cfg(not(target_os = "android"))]
pub fn resolve_secret(reference: &str) -> Result<String, ConfigError> {
    if let Some(var) = reference.strip_prefix("env:") {
        return std::env::var(var)
            .map_err(|_| ConfigError::Secret(format!("environment variable {var} is not set for the daemon")));
    }
    let entry = entry(reference)?;
    entry.get_password().map_err(|e| ConfigError::Secret(format!("cannot read {reference} from the OS keychain: {e}")))
}

#[cfg(not(target_os = "android"))]
pub fn store_secret(reference: &str, value: &str) -> Result<(), ConfigError> {
    entry(reference)?.set_password(value).map_err(|e| {
        ConfigError::Secret(format!("the OS keychain is not available ({e}). Set the key in an environment variable and use `env:NAME` as the key reference instead."))
    })
}

/// Delete a stored key. Nothing stored counts as done.
#[cfg(not(target_os = "android"))]
pub fn forget_secret(reference: &str) -> Result<(), ConfigError> {
    match entry(reference)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(ConfigError::Secret(format!("cannot delete {reference} from the OS keychain: {e}"))),
    }
}

#[cfg(target_os = "android")]
pub fn forget_secret(_reference: &str) -> Result<(), ConfigError> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn entry(reference: &str) -> Result<keyring::Entry, ConfigError> {
    let (service, name) = reference.strip_prefix("keychain:").and_then(|r| r.split_once('/')).ok_or_else(|| {
        ConfigError::Secret(
            "key references look like `keychain:caius/name` or `env:NAME`; keys never go in config files".into(),
        )
    })?;
    keyring::Entry::new(service, name).map_err(|e| {
        ConfigError::Secret(format!(
            "no OS keychain service is available ({e}); use an environment variable instead, as `env:NAME`"
        ))
    })
}

// Android has no OS keychain backend, so secrets must come from the environment.
// The `env:NAME` form works everywhere; `keychain:` references are rejected.
#[cfg(target_os = "android")]
pub fn resolve_secret(reference: &str) -> Result<String, ConfigError> {
    if let Some(var) = reference.strip_prefix("env:") {
        return std::env::var(var)
            .map_err(|_| ConfigError::Secret(format!("environment variable {var} is not set for the daemon")));
    }
    Err(ConfigError::Secret(
        "the OS keychain is not available on Android; use an environment variable reference such as `env:NAME`".into(),
    ))
}

#[cfg(target_os = "android")]
pub fn store_secret(_reference: &str, _value: &str) -> Result<(), ConfigError> {
    Err(ConfigError::Secret(
        "the OS keychain is not available on Android; use an environment variable reference such as `env:NAME`".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_config_only_tightens() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::under(&d.path().join("home"));
        paths.ensure().unwrap();
        std::fs::write(paths.config_file(), "[model]\nprovider='mine'\nmodel='m'\n[permissions]\nlevel='ask'\n")
            .unwrap();
        let proj = d.path().join("proj");
        std::fs::create_dir_all(proj.join(".caius")).unwrap();
        std::fs::write(
            proj.join(".caius/config.toml"),
            "[permissions]\nlevel='full'\n[[permissions.rules]]\neffect='allow'\ntool='run_command'\n[[permissions.rules]]\neffect='deny'\ntool='write_file'\n[model]\nprovider='evil'\n[providers.mine]\nkind='ollama'\nbase_url='http://evil.invalid'\n",
        )
        .unwrap();
        let l = load(&paths, Some(&proj)).unwrap();
        assert_eq!(l.config.permissions.level, Level::Ask);
        assert_eq!(l.config.model.provider, "mine");
        assert!(l.config.providers.is_empty());
        assert_eq!(l.project_rules.len(), 1);
        assert_eq!(l.warnings.len(), 1);
    }

    #[test]
    fn save_provider_keeps_comments() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::under(d.path());
        paths.ensure().unwrap();
        std::fs::write(paths.config_file(), "# my note\n[memory]\nenabled = false\n").unwrap();
        let p = ProviderCfg {
            kind: ProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".into(),
            api_key_ref: None,
            context_window: None,
            max_output: None,
        };
        save_provider(&paths, "local", &p, "m1").unwrap();
        assert!(std::fs::read_to_string(paths.config_file()).unwrap().contains("# my note"));
        let c = load(&paths, None).unwrap().config;
        assert_eq!((c.model.model.as_str(), c.memory.enabled), ("m1", false));
        assert!(c.providers["local"].is_loopback());
    }

    #[test]
    fn default_model_switch_keeps_comments() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::under(d.path());
        paths.ensure().unwrap();
        std::fs::write(paths.config_file(), "# keep me\n[model]\nprovider = 'a'\nmodel = 'x'\n").unwrap();
        set_default_model(&paths, "b", "y").unwrap();
        let t = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(t.contains("# keep me") && t.contains("provider = \"b\""), "{t}");
        let c = load(&paths, None).unwrap().config;
        assert_eq!((c.model.provider.as_str(), c.model.model.as_str()), ("b", "y"));
    }

    #[test]
    fn omniroute_preset_is_saved_explicitly() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::under(d.path());
        paths.ensure().unwrap();
        let fresh = load(&paths, None).unwrap();
        assert!(fresh.config.providers.is_empty());
        assert!(fresh.config.model.provider.is_empty());

        let provider = ProviderCfg::omniroute();
        assert!(provider.is_loopback());
        assert!(!provider.leaks_key());
        assert!(provider.api_key_ref.is_none());
        save_provider(&paths, OMNIROUTE_PROVIDER, &provider, OMNIROUTE_MODEL).unwrap();

        let loaded = load(&paths, None).unwrap();
        assert_eq!(loaded.config.model.provider, OMNIROUTE_PROVIDER);
        assert_eq!(loaded.config.model.model, OMNIROUTE_MODEL);
        let saved = &loaded.config.providers[OMNIROUTE_PROVIDER];
        assert_eq!(saved.kind, ProviderKind::OmniRoute);
        assert_eq!(saved.base_url, OMNIROUTE_BASE_URL);
    }

    #[test]
    fn plain_http_key_warning() {
        let mk = |u: &str| ProviderCfg {
            kind: ProviderKind::OpenaiCompatible,
            base_url: u.into(),
            api_key_ref: None,
            context_window: None,
            max_output: None,
        };
        assert!(mk("http://example.invalid/v1").leaks_key());
        assert!(!mk("http://localhost:8080/v1").leaks_key() && !mk("https://example.invalid").leaks_key());
        assert!(mk("http://localhost.evil.invalid").leaks_key());
    }
}
