//! Composio REST v3.1: list apps, connect accounts and run their tools with the user's own key.
//! The desktop daemon, the Android app and the browser page all use this code; only the
//! transport differs. Nothing about an app is built in: names, icons, descriptions and tools
//! always come from Composio. Docs: https://docs.composio.dev/reference
#![forbid(unsafe_code)]

pub mod byoa;
#[cfg(feature = "native")]
mod native;
#[cfg(feature = "native")]
pub use native::Native;

use async_trait::async_trait;
use caius_protocol::{AppPermission, ClientMsg};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const BASE: &str = "https://backend.composio.dev";
/// Composio files connections under a user id. The project belongs to one person, so one fixed
/// id lets their computer and phone share connections when both use the same key.
pub const USER: &str = "caius-owner";
/// Most tools loaded for one app.
const MAX_TOOLS: usize = 1000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Add your Composio API key first.")]
    NoKey,
    #[error("Composio did not accept this API key. Copy a project API key from the Composio dashboard and try again.")]
    BadKey,
    #[error("This Composio key may not do that: {0}")]
    Forbidden(String),
    #[error("Composio is receiving too many requests. Wait a moment and try again.")]
    Busy,
    #[error("Composio could not be reached: {0}")]
    Network(String),
    #[error("Composio answered with an error ({0}): {1}")]
    Service(u16, String),
    #[error("Composio sent an answer Caius does not understand: {0}")]
    Unexpected(&'static str),
    #[error("{0}")]
    OwnApp(String),
    #[error("`{0}` is not a valid Composio id")]
    BadId(String),
}
pub type Result<T> = std::result::Result<T, Error>;

pub struct Reply {
    pub status: u16,
    pub body: Value,
}

/// Sends one request. `path` starts with `/` and is relative to `/api/v3.1`.
#[cfg_attr(target_arch = "wasm32", async_trait(?Send))]
#[cfg_attr(not(target_arch = "wasm32"), async_trait)]
pub trait Http: Sync {
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Reply>;
}

/// What a tool does, from the hint Composio puts on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Read,
    Change,
    Delete,
}

impl Effect {
    /// A tool counts as reading only if Composio says so and says nothing else. No hint means it asks.
    pub fn from_tags(tags: &[String]) -> Effect {
        let has = |t: &str| tags.iter().any(|x| x == t);
        if has("destructiveHint") {
            Effect::Delete
        } else if has("readOnlyHint") && !has("createHint") && !has("updateHint") {
            Effect::Read
        } else {
            Effect::Change
        }
    }
    pub fn default_permission(self) -> AppPermission {
        if self == Effect::Read { AppPermission::Allow } else { AppPermission::Ask }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub effect: Effect,
    /// Used until the user chooses something else.
    pub permission: AppPermission,
    pub version: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub schema: Value,
}

/// One connection of the user, without any credential.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub app: String,
    /// `ACTIVE`, `INITIATED`, `FAILED`, `EXPIRED`, ... exactly as Composio reports it.
    pub status: String,
    pub reason: String,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// Ids go into a path, so they may only hold characters that cannot change it.
fn id(s: &str) -> Result<&str> {
    let ok = !s.is_empty() && s.len() <= 200 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok { Ok(s) } else { Err(Error::BadId(s.chars().take(40).collect())) }
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn query(path: &str, args: &[(&str, &str)]) -> String {
    let q: Vec<String> = args.iter().filter(|a| !a.1.is_empty()).map(|(k, v)| format!("{k}={}", encode(v))).collect();
    if q.is_empty() { path.into() } else { format!("{path}?{}", q.join("&")) }
}

fn account(v: &Value) -> Account {
    Account {
        id: text(&v["id"]),
        app: text(&v["toolkit"]["slug"]),
        status: if v["is_disabled"] == true { "INACTIVE".into() } else { text(&v["status"]) },
        reason: text(&v["status_reason"]),
    }
}

/// The fields of an app the interface shows. The icon is used only over https.
fn app(v: &Value) -> Value {
    let logo = v["meta"]["logo"].as_str().filter(|l| l.starts_with("https://")).unwrap_or("");
    let categories: Vec<Value> = v["meta"]["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| json!({"id": c["id"].as_str().or(c["slug"].as_str()).unwrap_or(""), "name": text(&c["name"])}))
        .collect();
    json!({
        "slug": text(&v["slug"]), "name": text(&v["name"]), "description": text(&v["meta"]["description"]),
        "logo": logo, "categories": categories, "tools": v["meta"]["tools_count"], "no_auth": v["no_auth"] == true,
    })
}

fn items(v: &Value) -> Result<&Vec<Value>> {
    v["items"].as_array().ok_or(Error::Unexpected("a list was expected"))
}

pub struct Api<H>(pub H);

impl<H: Http> Api<H> {
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let r = self.0.call(method, path, body).await?;
        if (200..300).contains(&r.status) {
            return Ok(r.body);
        }
        let e = &r.body["error"];
        let msg = e["message"].as_str().or(e.as_str()).or(r.body["message"].as_str()).unwrap_or("no details");
        let msg: String = msg.chars().take(300).collect();
        Err(match r.status {
            401 => Error::BadKey,
            403 => Error::Forbidden(msg),
            429 => Error::Busy,
            s => Error::Service(s, msg),
        })
    }

    /// Ask for one app to learn whether the key works.
    pub async fn check(&self) -> Result<()> {
        items(&self.call("GET", "/toolkits?limit=1", None).await?).map(|_| ())
    }

    pub async fn categories(&self) -> Result<Value> {
        let v = self.call("GET", "/toolkits/categories", None).await?;
        Ok(items(&v)?.iter().map(|c| json!({"id": c["id"], "name": c["name"]})).collect())
    }

    /// One page of apps, the most used first.
    pub async fn apps(&self, search: &str, category: &str, cursor: &str) -> Result<Value> {
        let args =
            [("sort_by", "usage"), ("limit", "40"), ("search", search), ("category", category), ("cursor", cursor)];
        let v = self.call("GET", &query("/toolkits", &args), None).await?;
        let list: Vec<Value> = items(&v)?.iter().map(app).collect();
        Ok(json!({"items": list, "next": v["next_cursor"], "total": v["total_items"]}))
    }

    pub async fn connections(&self) -> Result<Vec<Account>> {
        let (mut out, mut cursor) = (vec![], String::new());
        for _ in 0..20 {
            let args = [("user_ids", USER), ("limit", "100"), ("cursor", cursor.as_str())];
            let v = self.call("GET", &query("/connected_accounts", &args), None).await?;
            out.extend(items(&v)?.iter().map(account));
            match v["next_cursor"].as_str().filter(|c| !c.is_empty()) {
                Some(c) => cursor = c.into(),
                None => break,
            }
        }
        Ok(out)
    }

    pub async fn account(&self, want: &str) -> Result<Account> {
        Ok(account(&self.call("GET", &format!("/connected_accounts/{}", id(want)?), None).await?))
    }

    /// Remove a connection and ask Composio to withdraw its access at the app as well.
    pub async fn disconnect(&self, want: &str) -> Result<()> {
        let path = format!("/connected_accounts/{}?revoke_on_delete=true", id(want)?);
        self.call("DELETE", &path, None).await.map(|_| ())
    }

    pub async fn tools(&self, slug: &str) -> Result<Vec<Tool>> {
        let (mut out, mut cursor) = (vec![], String::new());
        loop {
            let args = [
                ("toolkit_slug", id(slug)?),
                ("toolkit_versions", "latest"),
                ("limit", "200"),
                ("cursor", cursor.as_str()),
            ];
            let v = self.call("GET", &query("/tools", &args), None).await?;
            for t in items(&v)?.iter().filter(|t| t["is_deprecated"] != true) {
                let tags: Vec<String> =
                    t["tags"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
                let effect = Effect::from_tags(&tags);
                let plain = t["human_description"].as_str().filter(|d| !d.is_empty());
                out.push(Tool {
                    slug: text(&t["slug"]),
                    name: text(&t["name"]),
                    description: plain.map_or_else(|| text(&t["description"]), str::to_string),
                    effect,
                    permission: effect.default_permission(),
                    version: text(&t["version"]),
                    schema: t["input_parameters"].clone(),
                });
            }
            match v["next_cursor"].as_str().filter(|c| !c.is_empty()) {
                Some(c) if out.len() < MAX_TOOLS => cursor = c.into(),
                _ => return Ok(out),
            }
        }
    }

    /// Everything the page of one app shows. Related apps share its first category.
    pub async fn app(&self, slug: &str) -> Result<Value> {
        let path = format!("/toolkits/{}", id(slug)?);
        let (v, tools, accounts) =
            futures::try_join!(self.call("GET", &path, None), self.tools(slug), self.connections())?;
        let mut a = app(&v);
        let category = a["categories"][0]["id"].as_str().unwrap_or("").to_string();
        let related: Vec<Value> = if category.is_empty() {
            vec![]
        } else {
            let all = self.apps("", &category, "").await?;
            items(&all)?.iter().filter(|x| x["slug"] != a["slug"] && x["no_auth"] != true).take(6).cloned().collect()
        };
        let modes = v["auth_config_details"].as_array().into_iter().flatten().filter_map(|d| d["mode"].as_str());
        a["no_auth"] = modes.clone().any(|m| m == "NO_AUTH").into();
        a["guide"] = v["auth_guide_url"].clone();
        // Schemas are for the model, not for the page.
        let tools: Vec<Tool> = tools.into_iter().map(|t| Tool { schema: Value::Null, ..t }).collect();
        let mine: Vec<Account> = accounts.into_iter().filter(|x| x.app == slug).collect();
        Ok(json!({"app": a, "tools": tools, "related": related, "accounts": mine}))
    }

    /// The auth config to connect with. An existing one is reused; otherwise Composio's own OAuth
    /// app is used, or a form on Composio's page for apps that take a key.
    async fn auth_config(&self, slug: &str) -> Result<String> {
        let v = self.call("GET", &query("/auth_configs", &[("toolkit_slug", slug), ("limit", "50")]), None).await?;
        let usable = |c: &&Value| c["status"] == "ENABLED" && c["toolkit"]["slug"] == slug;
        let all = items(&v)?;
        // A config the user made (own OAuth app) is a deliberate choice, so it comes first.
        let found = all
            .iter()
            .filter(usable)
            .find(|c| c["is_composio_managed"] == false)
            .or_else(|| all.iter().find(|c| usable(c)));
        if let Some(c) = found.and_then(|c| c["id"].as_str()) {
            return Ok(c.into());
        }
        let t = self.call("GET", &format!("/toolkits/{}", id(slug)?), None).await?;
        let modes: Vec<&str> =
            t["auth_config_details"].as_array().into_iter().flatten().filter_map(|d| d["mode"].as_str()).collect();
        let auth = if t["composio_managed_auth_schemes"].as_array().is_some_and(|a| !a.is_empty()) {
            json!({"type": "use_composio_managed_auth"})
        } else if let Some(m) = modes.iter().find(|m| matches!(**m, "API_KEY" | "BEARER_TOKEN" | "BASIC")) {
            json!({"type": "use_custom_auth", "authScheme": m, "credentials": {}})
        } else {
            let guide = t["auth_guide_url"].as_str().map(|g| format!(" Guide: {g}")).unwrap_or_default();
            return Err(Error::OwnApp(format!(
                "{} needs your own OAuth app. Create an auth config for it in the Composio dashboard, then connect here.{guide}",
                t["name"].as_str().unwrap_or(slug)
            )));
        };
        let made =
            self.call("POST", "/auth_configs", Some(json!({"toolkit": {"slug": slug}, "auth_config": auth}))).await?;
        made["auth_config"]["id"].as_str().map(str::to_string).ok_or(Error::Unexpected("the new auth config has no id"))
    }

    /// Start a sign-in. Returns the page to open in the browser and the account to watch.
    pub async fn connect(&self, slug: &str, callback: &str) -> Result<Value> {
        let config = self.auth_config(id(slug)?).await?;
        let mut body = json!({"auth_config_id": config, "user_id": USER});
        if !callback.is_empty() {
            body["callback_url"] = callback.into();
        }
        let v = self.call("POST", "/connected_accounts/link", Some(body)).await?;
        let url =
            v["redirect_url"].as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://127.0.0.1:"));
        let account = v["connected_account_id"].as_str();
        match (url, account) {
            (Some(u), Some(a)) => Ok(json!({"url": u, "account": a, "expires_at": v["expires_at"]})),
            _ => Err(Error::Unexpected("the sign-in link is missing")),
        }
    }

    /// Run one tool. Returns the result text and whether the app reported an error.
    pub async fn execute(&self, tool: &Tool, account: Option<&str>, args: &Value) -> Result<(String, bool)> {
        let mut body = json!({"user_id": USER, "arguments": args, "version": tool.version});
        if let Some(a) = account {
            body["connected_account_id"] = a.into();
        }
        let v = self.call("POST", &format!("/tools/execute/{}", id(&tool.slug)?), Some(body)).await?;
        if v["successful"] == true {
            Ok((serde_json::to_string_pretty(&v["data"]).unwrap_or_default(), false))
        } else {
            Ok((v["error"].as_str().unwrap_or("the app reported an error without details").to_string(), true))
        }
    }

    /// Answer the requests that are the same on every platform. `None`: not one of them.
    pub async fn dispatch(&self, m: &ClientMsg) -> Option<Result<Value>> {
        let list = |v: Vec<Account>| serde_json::to_value(v).unwrap_or_default();
        Some(match m {
            ClientMsg::ComposioApps { search, category, cursor } => self.apps(search, category, cursor).await,
            ClientMsg::ComposioCategories => self.categories().await,
            ClientMsg::ComposioApp { slug } => self.app(slug).await,
            ClientMsg::ComposioConnections => self.connections().await.map(list),
            ClientMsg::ComposioConnect { slug, callback } => {
                self.connect(slug, callback.as_deref().unwrap_or("")).await
            }
            ClientMsg::ComposioAccount { id } => {
                self.account(id).await.map(|a| serde_json::to_value(a).unwrap_or_default())
            }
            ClientMsg::ComposioDisconnect { id } => self.disconnect(id).await.map(|()| json!({})),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(t: &[&str]) -> Effect {
        Effect::from_tags(&t.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn only_plain_reading_is_allowed_by_default() {
        assert_eq!(tags(&["readOnlyHint", "important"]).default_permission(), AppPermission::Allow);
        for t in [&["createHint"][..], &["updateHint"], &["destructiveHint"], &[], &["readOnlyHint", "updateHint"]] {
            assert_eq!(tags(t).default_permission(), AppPermission::Ask, "{t:?}");
        }
        assert_eq!(tags(&["readOnlyHint", "destructiveHint"]), Effect::Delete);
    }

    #[test]
    fn ids_and_queries_cannot_change_the_path() {
        for bad in ["", "a/b", "../x", "a?b", "a%2f"] {
            assert!(id(bad).is_err(), "{bad}");
        }
        assert_eq!(query("/toolkits", &[("search", "a&b c/é"), ("cursor", "")]), "/toolkits?search=a%26b%20c%2F%C3%A9");
    }
}
