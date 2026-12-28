//! Models and local AI on this device. Provider keys are sealed in the local vault and only
//! leave the phone for the address of the provider they belong to. Model requests stream from
//! the phone's own Rust server straight to the page.
use crate::Core;
use caius_types::now_ms;
use caius_wire::{self as wire, Format, Model};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub format: Format,
    pub base: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub models: Vec<Model>,
    #[serde(default)]
    pub made: i64,
}

impl Provider {
    pub fn view(&self) -> Value {
        let tail: String = self.key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        json!({
            "id": self.id, "name": self.name, "format": self.format, "base": self.base, "local": self.local,
            "tail": if self.key.len() >= 12 { tail } else { String::new() }, "has_key": !self.key.is_empty(),
            "key": if self.local { self.key.as_str() } else { "" }, "models": self.models, "made": self.made,
        })
    }
}

fn str_of(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").trim().to_string()
}

/// Whether this address points to a local model: on this phone, on the emulator's host, or on
/// another device in the same home network. Local models are the one case allowed over plain HTTP.
pub fn is_local_host(url: &str) -> bool {
    let Some(rest) = url.split_once("://").map(|x| x.1) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.strip_prefix('[').map_or_else(|| authority.split(':').next().unwrap_or(""), |h| h.split(']').next().unwrap_or(""));
    if matches!(host, "localhost" | "127.0.0.1" | "::1") || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(std::net::IpAddr::V4(ip)) = host.parse::<std::net::IpAddr>() {
        let o = ip.octets();
        return o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168);
    }
    false
}

pub fn check_base(local: bool, base: &str) -> Result<String, String> {
    let tidy = wire::tidy(Format::OpenaiChat, base);
    let b = tidy.trim_end_matches('/').to_string();
    if local || is_local_host(&b) {
        if !(b.starts_with("http://") || b.starts_with("https://")) {
            return Err("Local AI uses http://127.0.0.1:PORT/v1 or a local http(s) address.".into());
        }
        return Ok(b);
    }
    if !b.starts_with("https://") {
        return Err("Online models need an https:// address. Only local AI can use http://.".into());
    }
    if !b.contains('.') && !b.contains('[') {
        return Err("Enter a complete address, like https://api.example.com/v1.".into());
    }
    Ok(b)
}

pub fn save_provider(core: &Core, p: &Provider) -> Result<(), String> {
    let raw = serde_json::to_string(p).map_err(|e| e.to_string())?;
    core.store.put_secret("ai", &p.id, &raw)
}

pub fn load_provider(core: &Core, id: &str) -> Option<Provider> {
    core.store.get_secret("ai", id).and_then(|s| serde_json::from_str(&s).ok())
}

pub fn all_providers(core: &Core) -> Vec<Provider> {
    let mut all: Vec<Provider> = core
        .store
        .list_secrets("ai")
        .into_iter()
        .filter_map(|(_, s)| serde_json::from_str(&s).ok())
        .collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.made));
    all
}

/// Ask a model server for its models, directly from the phone. This also checks the key.
pub async fn fetch_models(core: &Core, format: Format, base: &str, key: &str) -> Result<Vec<Model>, (u16, String)> {
    let url = wire::models_url(format, base);
    let hdrs: Vec<(reqwest::header::HeaderName, reqwest::header::HeaderValue)> = wire::headers(format, key)
        .into_iter()
        .filter_map(|(k, v)| Some((k.parse().ok()?, v.parse().ok()?)))
        .collect();
    let fut = core.http.get(&url).headers(hdrs.into_iter().collect()).timeout(Duration::from_secs(25)).send();
    let r = match fut.await {
        Ok(r) => r,
        Err(_) => return Err((502, format!("No model server answered at {base}. Is it running on this device?"))),
    };
    let status = r.status().as_u16();
    let raw = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    match status {
        200..=299 => {
            if let Some(proof) = wire::proof_url(base) {
                let ok = core.http.get(proof).headers(wire::headers(format, key).into_iter().collect::<Vec<_>>().into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.parse().ok()?))).collect::<reqwest::header::HeaderMap>()).timeout(Duration::from_secs(15)).send().await.ok();
                if ok.is_some_and(|r| matches!(r.status().as_u16(), 401 | 403)) {
                    return Err((401, "The provider did not accept this API key.".into()));
                }
            }
            Ok(wire::models(format, &v))
        }
        401 | 403 => Err((401, wire::trouble(&v).map(|m| format!("{} did not accept this key. {m}", short_company(base))).unwrap_or_else(|| "The provider did not accept this API key.".into()))),
        404 | 405 => Ok(vec![]),
        400 if raw.contains("API key not valid") => Err((401, "Google did not accept this API key.".into())),
        s => Err((502, wire::trouble(&v).unwrap_or_else(|| format!("The model server answered with an error ({s}).")))),
    }
}

fn short_company(base: &str) -> String {
    base.split("://").nth(1).unwrap_or(base).split('.').take(1).next().unwrap_or(base).to_string()
}

pub async fn add_provider(core: &Core, v: &Value) -> Result<Value, (u16, String)> {
    let key = str_of(v, "key");
    if key.len() > 4096 || key.chars().any(char::is_control) {
        return Err((400, "This does not look like a key.".into()));
    }
    let local = v["local"] == true;
    let (name, format, base) = if v["auto"] == true {
        let Some((n, f, b)) = wire::detect(&key) else {
            return Err((422, "This key does not say which company made it. Choose the provider yourself.".into()));
        };
        (n.to_string(), f, b.to_string())
    } else {
        let f: Format = if v["format"].is_string() {
            serde_json::from_value(v["format"].clone()).map_err(|_| (400, "Choose an API format.".into()))?
        } else {
            Format::OpenaiChat
        };
        let base = check_base(local, &str_of(v, "base")).map_err(|e| (400, e))?;
        let host = base.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("").to_string();
        let n = str_of(v, "name");
        (if n.is_empty() { host } else { n }, f, base)
    };
    if name.chars().count() > 60 {
        return Err((400, "Give this provider a shorter name.".into()));
    }
    let id = match str_of(v, "id") {
        s if s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') => s,
        _ => caius_composio::byoa::b64url(caius_types::new_id().as_bytes()).chars().take(16).collect(),
    };
    let models_from_page: Vec<Model> = serde_json::from_value(v["models"].clone()).unwrap_or_default();
    let mut models = if local && !models_from_page.is_empty() { models_from_page } else { fetch_models(core, format, &base, &key).await.map_err(|(s, e)| (s, e))? };
    let model = str_of(v, "model");
    if !model.is_empty() && !models.iter().any(|m| m.id == model) {
        models.insert(0, Model { id: model, context: v["context"].as_u64().unwrap_or(0) as u32, thinks: false, on: true });
    }
    if models.is_empty() {
        return Err((422, "This provider lists no models. Tap \u{201c}Model and context\u{201d} and type a model name.".into()));
    }
    if !models.iter().any(|m| m.on) {
        models.iter_mut().take(3).for_each(|m| m.on = true);
    }
    models.truncate(400);
    let local = local || is_local_host(&base);
    let p = Provider { id, name, format, base, key, local, models, made: now_ms() };
    save_provider(core, &p).map_err(|e| (500, e))?;
    Ok(p.view())
}

pub fn me(core: &Core) -> Value {
    let comp = core.composio_status();
    let prov: Vec<Value> = all_providers(core).iter().map(Provider::view).collect();
    json!({ "composio": comp, "providers": prov, "apps": core.composio_apps() })
}

/// Model requests for providers on this device and LAN models too, when the page asks the local
/// server to run them (`local_run` flag on Android), stream from here.
pub async fn run_stream(core: &Core, v: &Value) -> Result<reqwest::Response, (u16, String)> {
    let p = load_provider(core, str_of(v, "provider").as_str()).ok_or((404, "This model is no longer connected.".to_string()))?;
    let model = str_of(v, "model");
    if model.is_empty() {
        return Err((400, "No model name.".into()));
    }
    let url = wire::run_url(p.format, &p.base, &model);
    let mut body = v["body"].clone();
    if !body.is_object() {
        body = json!({});
    }
    body["stream"] = Value::Bool(true);
    body["model"] = json!(model);
    let hdrs: reqwest::header::HeaderMap = wire::headers(p.format, &p.key)
        .into_iter()
        .filter_map(|(k, v)| Some((k.parse().ok()?, v.parse().ok()?)))
        .collect();
    let fut = core.http.post(&url).headers(hdrs).json(&body).send();
    let r = match tokio::time::timeout(Duration::from_secs(90), fut).await {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => return Err((502, format!("{} did not answer. Is the model running?", p.name))),
        Err(_) => return Err((504, format!("{} took too long to start answering.", p.name))),
    };
    if !r.status().is_success() {
        let status = r.status().as_u16();
        let text = r.text().await.unwrap_or_default();
        let e: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let why = wire::trouble(&e).unwrap_or_else(|| text.chars().filter(|c| !c.is_control()).take(200).collect::<String>());
        return Err((if status >= 400 && status < 600 { status } else { 502 }, format!("{} answered with an error ({status}): {why}", p.name)));
    }
    Ok(r)
}

/// Find local model servers running on this phone right now.
pub async fn scan_local(core: &Core) -> Value {
    const CANDIDATES: [(u16, &str); 7] = [
        (11434, "Ollama"), (1234, "LM Studio"), (8080, "llama.cpp"), (1337, "Jan"), (4891, "GPT4All"), (5001, "KoboldCpp"), (20128, "OmniRoute"),
    ];
    let futs = CANDIDATES.into_iter().map(|(port, name)| {
        let core = core;
        async move {
            let base = format!("http://127.0.0.1:{port}/v1");
            match fetch_models(&core, Format::OpenaiChat, &base, "").await {
                Ok(models) => Some((name, port, models.len())),
                Err((s, _)) if s != 502 => Some((name, port, 0)),
                Err(_) => None,
            }
        }
    });
    let servers: Vec<Value> = futures::future::join_all(futs).await.into_iter().flatten().map(|(name, port, n)| json!({"name": name, "port": port, "count": n})).collect();
    json!({"servers": servers})
}

pub async fn omniroute_status(core: &Core) -> Value {
    let base = "http://127.0.0.1:20128";
    let up = core.http.get(format!("{base}/login")).timeout(Duration::from_secs(3)).send().await.map(|r| r.status().as_u16() < 500).unwrap_or(false);
    json!({"running": up, "port": 20128, "base": format!("{base}/v1")})
}

pub async fn web_search(core: &Core, query: &str) -> Result<Value, (u16, String)> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(json!({"text": "Nothing was searched."}));
    }
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "web_search_exa", "arguments": {"query": q, "objective": q, "numResults": 6}}});
    let r = core
        .http
        .post("https://mcp.exa.ai/mcp")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body.to_string())
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|_| (502, "The search service did not answer.".to_string()))?;
    let raw = r.text().await.unwrap_or_default();
    let res = caius_composio::byoa::answer(&raw).map_err(|e| (502, e))?;
    let text = match caius_composio::byoa::payload(&res) {
        Value::String(s) => s,
        v => v.to_string(),
    };
    if text.contains("rate limit") && text.len() < 600 {
        return Err((429, "The free search service has reached its limit for now. Try again later.".into()));
    }
    Ok(json!({"text": text}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_online_addresses_are_kept_apart() {
        for good in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://192.168.1.30:8080/v1", "http://10.0.2.2:11434"] {
            assert!(check_base(true, good).is_ok(), "{good}");
        }
        assert!(check_base(true, "http://8.8.8.8:8080/v1").is_ok(), "loopback rule off for explicitly local");
        assert!(check_base(false, "http://api.openai.com/v1").is_err());
        assert!(check_base(false, "https://api.openai.com/v1").is_ok());
        assert_eq!(check_base(false, "https://api.openai.com/v1/").unwrap(), "https://api.openai.com/v1");
        assert!(is_local_host("http://[::1]:8080/v1") && !is_local_host("https://evil.com/127.0.0.1"));
    }
}
