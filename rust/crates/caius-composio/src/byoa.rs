//! Bring your own account. Each person signs in to their own Composio account (OAuth 2.1 with a
//! client that registers itself, RFC 7591), and every request runs there, on their quota.
//! No key of the developer exists and none is ever pasted. Pure functions only.
//! Docs: https://docs.composio.dev/docs/composio-connect
use crate::Effect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Where Composio's sign-in and its MCP server live. Tests point this at a mock.
#[derive(Debug, Clone)]
pub struct Places {
    pub authorize: String,
    pub token: String,
    pub register: String,
    pub mcp: String,
}

impl Places {
    pub fn new(test_base: Option<&str>) -> Places {
        match test_base.map(|b| b.trim_end_matches('/')).filter(|b| !b.is_empty()) {
            Some(b) => Places {
                authorize: format!("{b}/oauth/authorize"),
                token: format!("{b}/oauth2/token"),
                register: format!("{b}/oauth2/register"),
                mcp: format!("{b}/mcp"),
            },
            None => Places {
                authorize: "https://connect.composio.dev/oauth/authorize".into(),
                token: "https://login.composio.dev/oauth2/token".into(),
                register: "https://login.composio.dev/oauth2/register".into(),
                mcp: "https://connect.composio.dev/mcp".into(),
            },
        }
    }
}

/// The MCP version the requests are written for.
pub const MCP_VERSION: &str = "2025-06-18";
pub const MANAGE: &str = "COMPOSIO_MANAGE_CONNECTIONS";
pub const EXECUTE: &str = "COMPOSIO_MULTI_EXECUTE_TOOL";

pub fn encode(s: &str) -> String {
    super::encode(s)
}

/// `application/x-www-form-urlencoded`
pub fn form(args: &[(&str, &str)]) -> String {
    args.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&")
}

pub fn registration(redirect: &str) -> Value {
    json!({
        "client_name": "Caius", "redirect_uris": [redirect], "response_types": ["code"],
        "grant_types": ["authorization_code", "refresh_token"], "token_endpoint_auth_method": "none",
    })
}

/// Base64 for addresses, without padding.
pub fn b64url(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..=c.len() {
            out.push(SET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

pub fn unb64url(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut n, mut bits) = (vec![], 0u32, 0);
    for b in s.trim_end_matches('=').bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        n = n << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The page where a person signs in to Composio.
pub fn authorize_url(p: &Places, client: &str, redirect: &str, state: &str, verifier: &str) -> String {
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    let q = form(&[
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", redirect),
        ("scope", "openid profile email offline_access"),
        ("state", state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("resource", &p.mcp),
    ]);
    format!("{}?{q}", p.authorize)
}

/// What a finished sign-in leaves behind. It is stored encrypted and never sent to the page.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Grant {
    pub access: String,
    #[serde(default)]
    pub refresh: String,
    /// Unix seconds
    pub until: i64,
    pub client: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub name: String,
}

impl Grant {
    /// Read a token answer. Parts it leaves out stay as they were.
    pub fn read(v: &Value, client: &str, now: i64, old: Option<&Grant>) -> Option<Grant> {
        let access = v["access_token"].as_str().filter(|t| !t.is_empty())?;
        let old = old.cloned().unwrap_or_default();
        // The id token came straight from Composio over TLS, so it is only read here.
        let who: Value = v["id_token"]
            .as_str()
            .and_then(|t| unb64url(t.split('.').nth(1)?))
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let word = |v: &Value, k: &str, old: String| v[k].as_str().map_or(old, str::to_string);
        Some(Grant {
            access: access.into(),
            refresh: word(v, "refresh_token", old.refresh),
            until: now + v["expires_in"].as_i64().unwrap_or(3600),
            client: client.into(),
            email: word(&who, "email", old.email),
            name: word(&who, "name", old.name),
        })
    }
}

/// Read the answer to a JSON-RPC request. The server answers with JSON or with an event stream
/// that may start with comments.
pub fn answer(body: &str) -> Result<Value, String> {
    let from = |v: Value| match v["error"].as_object() {
        Some(e) => Err(e.get("message").and_then(Value::as_str).unwrap_or("Composio reported an error.").to_string()),
        None => Ok(v["result"].clone()),
    };
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        return from(v);
    }
    let mut data = String::new();
    for line in body.lines().chain([""]) {
        if let Some(d) = line.strip_prefix("data:") {
            data.push_str(d.strip_prefix(' ').unwrap_or(d));
            data.push('\n');
        } else if line.is_empty() && !data.is_empty() {
            let v: Value = serde_json::from_str(&data).unwrap_or_default();
            data.clear();
            // Notes about progress have no result.
            if v.get("result").is_some() || v.get("error").is_some() {
                return from(v);
            }
        }
    }
    Err("Composio sent an answer without a result.".into())
}

/// The data inside the result of a tool: Composio puts JSON into a text block.
pub fn payload(result: &Value) -> Value {
    if result["structuredContent"].is_object() {
        return result["structuredContent"].clone();
    }
    let text: Vec<&str> =
        result["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
    let text = text.join("\n");
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

/// Arguments that ask for one change to one app's connection. `old` is the shape Composio used
/// before: a list of names, which connects what is missing.
pub fn manage(slugs: &[String], action: &str, account: Option<&str>, old: bool) -> Value {
    if old {
        return json!({"toolkits": slugs});
    }
    let list: Vec<Value> = slugs
        .iter()
        .map(|s| {
            let mut t = json!({"name": s, "action": action});
            if let Some(a) = account {
                t["account_id"] = a.into();
            }
            t
        })
        .collect();
    json!({"toolkits": list})
}

/// One connected account of an app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mine {
    pub id: String,
    pub label: String,
    pub on: bool,
}

/// What Composio says about one app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Linked {
    /// The Connect Link to open, if a sign-in is needed.
    pub url: Option<String>,
    pub active: bool,
    pub failed: bool,
    pub accounts: Vec<Mine>,
}

fn live(status: &str) -> bool {
    matches!(status.to_ascii_lowercase().as_str(), "active" | "connected" | "enabled")
}

/// A sign-in page: https, or this computer in tests.
fn page(v: &Value) -> Option<&str> {
    v.as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://127.0.0.1:"))
}

/// Composio does not promise the shape of this answer, so it is searched, not assumed.
pub fn linked(v: &Value, slug: &str) -> Linked {
    fn own<'a>(v: &'a Value, slug: &str) -> Option<&'a Value> {
        match v {
            Value::Object(o) => {
                if let Some(x) = o.get(slug).filter(|x| x.is_object() || x.is_array()) {
                    return Some(x);
                }
                if ["toolkit", "name", "slug", "toolkit_slug"].iter().any(|k| v[*k] == slug) {
                    return Some(v);
                }
                o.values().find_map(|x| own(x, slug))
            }
            Value::Array(a) => a.iter().find_map(|x| own(x, slug)),
            _ => None,
        }
    }
    fn walk(v: &Value, out: &mut Linked) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    let k = k.to_ascii_lowercase();
                    if (k.contains("redirect") || k.contains("link") || k == "url" || k == "auth_url")
                        && page(x).is_some()
                    {
                        out.url = page(x).map(str::to_string);
                    }
                }
                let status = v["status"].as_str().unwrap_or("");
                out.active |= live(status) || v["has_active_connection"] == true;
                out.failed |= matches!(status.to_ascii_lowercase().as_str(), "failed" | "error");
                let id = ["connected_account_id", "account_id", "id"].iter().find_map(|k| v[*k].as_str());
                if let Some(id) = id {
                    let who = &v["current_user_info"];
                    let label =
                        [&v["alias"], &v["email"], &who["email"], &who["emailAddress"], &who["name"], &v["label"]]
                            .into_iter()
                            .find_map(|x| x.as_str().filter(|s| !s.is_empty()))
                            .unwrap_or("");
                    if !out.accounts.iter().any(|a| a.id == id) {
                        let on = status.is_empty() || live(status);
                        out.accounts.push(Mine { id: id.into(), label: label.into(), on });
                    }
                }
                o.values().for_each(|x| walk(x, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Linked::default();
    if let Some(x) = own(v, slug) {
        walk(x, &mut out);
    }
    out.active |= out.accounts.iter().any(|a| a.on) && out.url.is_none();
    out
}

/// What a tool does, judged by the words of its name. Unknown words count as changing something.
pub fn effect(tool: &str) -> Effect {
    let words: Vec<&str> = tool.split('_').collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if has(&["DELETE", "REMOVE", "TRASH", "PURGE", "DESTROY", "ERASE", "REVOKE", "CANCEL", "WIPE", "DROP"]) {
        Effect::Delete
    } else if has(&[
        "SEND", "CREATE", "UPDATE", "ADD", "POST", "PATCH", "PUT", "INSERT", "REPLY", "FORWARD", "MOVE", "COPY", "SET",
        "WRITE", "UPLOAD", "MERGE", "INVITE", "MODIFY", "EDIT", "SHARE", "ARCHIVE", "PUBLISH", "EXECUTE", "RUN",
        "BATCH", "DRAFT", "SCHEDULE", "START", "STOP", "ENABLE", "DISABLE", "APPEND", "CLEAR", "IMPORT",
    ]) {
        Effect::Change
    } else if has(&[
        "GET", "LIST", "FETCH", "SEARCH", "FIND", "READ", "QUERY", "RETRIEVE", "LOOKUP", "COUNT", "CHECK", "VIEW",
        "DESCRIBE",
    ]) {
        Effect::Read
    } else {
        Effect::Change
    }
}

/// The most serious effect of a call to one of Composio's tools, and the app tools inside it.
pub fn weigh(tool: &str, input: &Value) -> (Effect, Vec<String>) {
    match tool {
        "COMPOSIO_SEARCH_TOOLS"
        | "COMPOSIO_GET_TOOL_SCHEMAS"
        | "COMPOSIO_WAIT_FOR_CONNECTIONS"
        | "COMPOSIO_SEARCH_SKILLS" => (Effect::Read, vec![]),
        EXECUTE => {
            let inner: Vec<String> = input["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t["tool_slug"].as_str().or(t["slug"].as_str()).map(str::to_string))
                .collect();
            let worst = |e: Effect| inner.iter().any(|t| effect(t) == e);
            let e = if inner.is_empty() || worst(Effect::Change) { Effect::Change } else { Effect::Read };
            (if worst(Effect::Delete) { Effect::Delete } else { e }, inner)
        }
        _ => (Effect::Change, vec![]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_the_challenge_follow_the_standard() {
        for t in ["", "a", "ab", "abc", "\u{ff}\u{fe}x"] {
            assert_eq!(unb64url(&b64url(t.as_bytes())).unwrap(), t.as_bytes());
        }
        // The example of RFC 7636, appendix B.
        let u =
            authorize_url(&Places::new(None), "c", "https://a.b/x", "s", "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert!(u.contains("code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&"), "{u}");
        assert!(u.contains("redirect_uri=https%3A%2F%2Fa.b%2Fx&"));
    }

    #[test]
    fn answers_are_read_from_json_and_from_streams_with_comments() {
        let r = r#"{"jsonrpc":"2.0","id":1,"result":{"x":1}}"#;
        let stream = format!(
            ": connected\n\nevent: message\ndata: {{\"method\":\"notifications/progress\"}}\n\nevent: message\ndata: {r}\n\n"
        );
        for body in [r, &stream] {
            assert_eq!(answer(body).unwrap(), json!({"x": 1}));
        }
        assert_eq!(answer(r#"{"error":{"message":"no"}}"#).unwrap_err(), "no");
        assert!(answer(": connected\n\n").is_err());
    }

    #[test]
    fn links_and_accounts_are_found_in_both_shapes() {
        let new = json!({"data": {"results": {"gmail": {"toolkit": "gmail", "status": "initiated", "redirect_url": "https://connect.composio.dev/link/lk_1"}}}});
        let l = linked(&new, "gmail");
        assert_eq!((l.url.as_deref(), l.active), (Some("https://connect.composio.dev/link/lk_1"), false));
        let on = json!({"data": {"results": [{"name": "gmail", "accounts": [{"id": "ca_1", "status": "ACTIVE", "alias": "work"}]}, {"name": "slack", "accounts": []}]}});
        let l = linked(&on, "gmail");
        assert!(l.active && l.accounts == [Mine { id: "ca_1".into(), label: "work".into(), on: true }]);
        assert!(!linked(&on, "slack").active && !linked(&on, "notion").active);
        let old = json!({"data": {"results": {"slack": {"status": "active", "has_active_connection": true, "connected_account_id": "ca_2", "current_user_info": {"email": "a@b.c"}}}}});
        assert_eq!(linked(&old, "slack").accounts[0].label, "a@b.c");
        assert_eq!(linked(&json!({"gmail": {"redirect_url": "javascript:alert(1)"}}), "gmail").url, None);
    }

    #[test]
    fn a_call_is_as_serious_as_its_worst_part() {
        let run = |t: &[&str]| {
            let tools: Vec<Value> = t.iter().map(|t| json!({"tool_slug": t, "arguments": {}})).collect();
            weigh(EXECUTE, &json!({"tools": tools})).0
        };
        assert_eq!(run(&["GMAIL_FETCH_EMAILS", "GOOGLECALENDAR_FIND_EVENT"]), Effect::Read);
        assert_eq!(run(&["GMAIL_FETCH_EMAILS", "GMAIL_SEND_EMAIL"]), Effect::Change);
        assert_eq!(run(&["GMAIL_SEND_EMAIL", "GMAIL_BATCH_DELETE_MESSAGES"]), Effect::Delete);
        assert_eq!(run(&[]), Effect::Change, "nothing known is not harmless");
        assert_eq!(weigh("COMPOSIO_REMOTE_BASH_TOOL", &json!({})).0, Effect::Change);
        assert_eq!(effect("NOTION_FROBNICATE"), Effect::Change);
    }

    #[test]
    fn a_grant_keeps_what_a_refresh_leaves_out() {
        let id = format!("x.{}.y", b64url(br#"{"email":"me@x.y"}"#));
        let g = Grant::read(
            &json!({"access_token": "a", "refresh_token": "r", "expires_in": 60, "id_token": id}),
            "c",
            100,
            None,
        )
        .unwrap();
        assert_eq!((g.email.as_str(), g.until), ("me@x.y", 160));
        let g2 = Grant::read(&json!({"access_token": "b"}), "c", 200, Some(&g)).unwrap();
        assert_eq!((g2.access.as_str(), g2.refresh.as_str(), g2.email.as_str()), ("b", "r", "me@x.y"));
        assert!(Grant::read(&json!({"error": "invalid_grant"}), "c", 0, None).is_none());
    }
}
