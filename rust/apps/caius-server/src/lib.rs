//! The server half of the web version. Next.js hands every request under `/api/cloud` to
//! `handle`; sign-ins, secrets, model requests and Composio are all decided here. The host only
//! stores sealed rows and looks up host names.
mod guard;
mod script;
mod vault;

use caius_composio::byoa::{self, Grant, Linked, Places};
use caius_wire::{self as wire, Format, Model};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vault::Vault;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, Request, RequestInit, Response, ResponseInit};

#[wasm_bindgen]
extern "C" {
    /// What Next.js provides (src/lib/host.ts).
    pub type Host;
    #[wasm_bindgen(method, catch)]
    async fn get(this: &Host, owner: &str, kind: &str, id: &str) -> Result<JsValue, JsValue>;
    /// JSON: [[id, sealed], ...]
    #[wasm_bindgen(method, catch)]
    async fn list(this: &Host, owner: &str, kind: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn put(this: &Host, owner: &str, kind: &str, id: &str, sealed: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn del(this: &Host, owner: &str, kind: &str, id: &str) -> Result<JsValue, JsValue>;
    /// JSON: ["1.2.3.4", ...]
    #[wasm_bindgen(method, catch)]
    async fn lookup(this: &Host, name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, getter)]
    fn pepper(this: &Host) -> String;
    /// Set only by the tests: where the mock of Composio listens.
    #[wasm_bindgen(method, getter)]
    fn composio(this: &Host) -> Option<String>;
    /// Set only by the tests: providers may be on this computer.
    #[wasm_bindgen(method, getter)]
    fn testing(this: &Host) -> bool;

    #[wasm_bindgen(js_name = fetch, catch)]
    async fn fetch(url: &str, init: &RequestInit) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = crypto, js_name = getRandomValues)]
    fn random(into: &js_sys::Uint8Array) -> js_sys::Uint8Array;
}

/// An answer that ends the request early.
struct Fail(u16, String);
type Res<T> = Result<T, Fail>;

impl From<JsValue> for Fail {
    fn from(e: JsValue) -> Fail {
        web_log(&e);
        Fail(500, "The server could not do this. Try again.".into())
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn web_log(e: &JsValue);
}

fn fail<T>(status: u16, why: impl Into<String>) -> Res<T> {
    Err(Fail(status, why.into()))
}

fn bytes<const N: usize>() -> [u8; N] {
    let a = js_sys::Uint8Array::new_with_length(N as u32);
    random(&a);
    let mut out = [0; N];
    a.copy_to(&mut out);
    out
}

fn now() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

struct Call<'a> {
    host: &'a Host,
    vault: Vault,
    /// `https://caius.example`, as the visitor sees this server.
    origin: String,
}

/// A provider as it is stored, sealed.
#[derive(Clone, Serialize, Deserialize)]
struct Provider {
    id: String,
    name: String,
    format: Format,
    base: String,
    #[serde(default)]
    key: String,
    /// Reached by the browser itself, because it runs on the visitor's computer.
    #[serde(default)]
    local: bool,
    models: Vec<Model>,
    #[serde(default)]
    made: i64,
}

impl Provider {
    /// What the page may see. A key goes back only to where the browser needs it: local servers.
    fn view(&self) -> Value {
        let tail: String = self.key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        json!({
            "id": self.id, "name": self.name, "format": self.format, "base": self.base, "local": self.local,
            "tail": if self.key.len() >= 12 { tail } else { String::new() }, "has_key": !self.key.is_empty(),
            "key": if self.local { self.key.as_str() } else { "" }, "models": self.models, "made": self.made,
        })
    }
}

fn headers_of(list: &[(&str, String)]) -> Result<Headers, JsValue> {
    let h = Headers::new()?;
    for (k, v) in list {
        h.set(k, v)?;
    }
    Ok(h)
}

/// One request to another server. Redirects are refused, so a key never follows one.
async fn send(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    ms: u32,
) -> Result<Response, JsValue> {
    let init = RequestInit::new();
    init.set_method(method);
    let h = headers_of(headers)?;
    init.set_headers(&h);
    init.set_redirect(web_sys::RequestRedirect::Error);
    init.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(ms)));
    if let Some(b) = body {
        init.set_body(&b.into());
    }
    Ok(fetch(url, &init).await?.unchecked_into())
}

async fn words(r: &Response) -> String {
    match r.text() {
        Ok(t) => JsFuture::from(t).await.ok().and_then(|t| t.as_string()).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

fn answer(status: u16, body: &Value) -> Result<Response, JsValue> {
    let init = ResponseInit::new();
    init.set_status(status);
    let h = headers_of(&[("content-type", "application/json".into()), ("cache-control", "no-store".into())])?;
    init.set_headers(&h);
    Response::new_with_opt_str_and_init(Some(&body.to_string()), &init)
}

impl Call<'_> {
    async fn load<T: for<'de> Deserialize<'de>>(&self, kind: &str, id: &str) -> Res<Option<T>> {
        let raw = self.host.get(&self.vault.owner, kind, id).await?.as_string();
        Ok(raw.and_then(|s| self.vault.unseal(kind, id, &s)).and_then(|p| serde_json::from_str(&p).ok()))
    }
    async fn save<T: Serialize>(&self, kind: &str, id: &str, v: &T) -> Res<()> {
        let plain = serde_json::to_string(v).map_err(|_| Fail(500, "This could not be saved.".into()))?;
        let Some(s) = self.vault.seal(kind, id, bytes(), &plain) else {
            return fail(500, "This could not be encrypted.");
        };
        self.host.put(&self.vault.owner, kind, id, &s).await?;
        Ok(())
    }
    async fn all<T: for<'de> Deserialize<'de>>(&self, kind: &str) -> Res<Vec<T>> {
        let raw = self.host.list(&self.vault.owner, kind).await?.as_string().unwrap_or_default();
        let rows: Vec<(String, String)> = serde_json::from_str(&raw).unwrap_or_default();
        Ok(rows
            .iter()
            .filter_map(|(id, s)| self.vault.unseal(kind, id, s))
            .filter_map(|p| serde_json::from_str(&p).ok())
            .collect())
    }
    async fn drop(&self, kind: &str, id: &str) -> Res<()> {
        self.host.del(&self.vault.owner, kind, id).await?;
        Ok(())
    }

    // ---- models

    /// Refuse addresses that lead into the server's own network.
    async fn reachable(&self, base: &str) -> Res<()> {
        if self.host.testing() {
            return Ok(());
        }
        let name = guard::host(base).map_err(|e| Fail(400, e))?;
        let ips: Vec<String> = match name.parse::<std::net::IpAddr>() {
            Ok(_) => vec![name],
            Err(_) => serde_json::from_str(&self.host.lookup(&name).await?.as_string().unwrap_or_default())
                .unwrap_or_default(),
        };
        if ips.is_empty() {
            return fail(400, "No server answers at this address. Check the base URL.");
        }
        if ips.iter().any(|i| i.parse().map_or(true, |i| !guard::public(&i))) {
            return fail(400, "This address is not on the public internet. Add it under Local AI instead.");
        }
        Ok(())
    }

    /// Ask a provider for its models. This is also the test of the key.
    async fn models(&self, p: &Provider) -> Res<Vec<Model>> {
        self.reachable(&p.base).await?;
        let r = match send("GET", &wire::models_url(p.format, &p.base), &wire::headers(p.format, &p.key), None, 20_000)
            .await
        {
            Ok(r) => r,
            Err(_) => return fail(502, format!("{} did not answer. Check the base URL.", p.name)),
        };
        let raw = words(&r).await;
        let v: Value = serde_json::from_str(&raw).unwrap_or_default();
        match r.status() {
            200..=299 => {
                if let Some(url) = wire::proof_url(&p.base) {
                    let r = send("GET", url, &wire::headers(p.format, &p.key), None, 20_000).await;
                    if r.is_ok_and(|r| matches!(r.status(), 401 | 403)) {
                        return fail(401, format!("{} did not accept this key.", p.name));
                    }
                }
                Ok(wire::models(p.format, &v))
            }
            // Google says it this way.
            400 if raw.contains("API key not valid") => fail(401, format!("{} did not accept this key.", p.name)),
            401 | 403 => {
                fail(401, format!("{} did not accept this key. {}", p.name, wire::trouble(&v).unwrap_or_default()))
            }
            // Some gateways have no list. A model name then has to be typed.
            404 | 405 => Ok(vec![]),
            s => {
                fail(502, format!("{} answered with an error ({s}). {}", p.name, wire::trouble(&v).unwrap_or_default()))
            }
        }
    }

    async fn provider(&self, id: &str) -> Res<Provider> {
        self.load("ai", id).await?.ok_or(Fail(404, "This provider is no longer connected.".into()))
    }

    async fn add_provider(&self, v: &Value) -> Res<Value> {
        let word = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let (key, model) = (word("key"), word("model"));
        if key.len() > 4096 || key.chars().any(char::is_control) {
            return fail(400, "This does not look like a key.");
        }
        let local = v["local"] == true;
        let (name, format, base) = if v["auto"] == true {
            match wire::detect(&key) {
                Some((n, f, b)) => (n.to_string(), f, b.to_string()),
                None => return fail(422, "This key does not say which company made it. Choose the provider yourself."),
            }
        } else {
            let Ok(f) = serde_json::from_value::<Format>(v["format"].clone()) else {
                return fail(400, "Choose an API format.");
            };
            let b = wire::tidy(f, &word("base"));
            let host = b.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("").to_string();
            (Some(word("name")).filter(|n| !n.is_empty()).unwrap_or(host), f, b)
        };
        if base.is_empty() || name.chars().count() > 60 {
            return fail(400, "Enter a base URL and a short name.");
        }
        let id = Some(word("id")).filter(|i| i.len() == 16).unwrap_or_else(|| byoa::b64url(&bytes::<12>()));
        let mut p = Provider { id, name, format, base, key, local, models: vec![], made: now() };
        p.models = if local {
            serde_json::from_value(v["models"].clone()).unwrap_or_default()
        } else {
            self.models(&p).await?
        };
        if !model.is_empty() {
            p.models.retain(|m| m.id != model);
            let context = v["context"].as_u64().unwrap_or(0) as u32;
            p.models.insert(0, Model { id: model, context, thinks: false, on: true });
        }
        if p.models.is_empty() {
            return fail(
                422,
                "This provider lists no models. Open \u{201c}Model and context\u{201d} and enter a model name.",
            );
        }
        // The newest ones start switched on; the rest wait in the list.
        if !p.models.iter().any(|m| m.on) {
            p.models.iter_mut().take(3).for_each(|m| m.on = true);
        }
        p.models.truncate(400);
        self.save("ai", &p.id, &p).await?;
        Ok(p.view())
    }

    /// Send one request to a model and hand its stream through untouched.
    async fn run(&self, v: &Value) -> Res<Response> {
        let p = self.provider(v["provider"].as_str().unwrap_or("")).await?;
        self.reachable(&p.base).await?;
        let url = wire::run_url(p.format, &p.base, v["model"].as_str().unwrap_or(""));
        let r = match send("POST", &url, &wire::headers(p.format, &p.key), Some(&v["body"].to_string()), 600_000).await
        {
            Ok(r) => r,
            Err(_) => return fail(502, format!("{} did not answer.", p.name)),
        };
        if !r.ok() {
            let e: Value = serde_json::from_str(&words(&r).await).unwrap_or_default();
            let why = wire::trouble(&e).unwrap_or_else(|| "It gave no reason.".into());
            return fail(r.status(), format!("{} answered with an error ({}): {why}", p.name, r.status()));
        }
        let init = ResponseInit::new();
        let h = headers_of(&[
            ("content-type", "text/event-stream; charset=utf-8".into()),
            ("cache-control", "no-store, no-transform".into()),
            ("x-accel-buffering", "no".into()),
        ])?;
        init.set_headers(&h);
        Ok(Response::new_with_opt_readable_stream_and_init(r.body().as_ref(), &init)?)
    }

    // ---- Composio, with the visitor's own account

    fn places(&self) -> Places {
        Places::new(self.host.composio().as_deref())
    }

    /// Start a sign-in at Composio. The client registers itself once for each address of Caius.
    async fn login(&self) -> Res<Value> {
        let (p, redirect) = (self.places(), format!("{}/composio/callback", self.origin));
        let known: Option<String> = self.load("client", &redirect).await?;
        let client = match known {
            Some(c) => c,
            None => {
                let body = byoa::registration(&redirect).to_string();
                let r = send("POST", &p.register, &[("content-type", "application/json".into())], Some(&body), 20_000)
                    .await;
                let Ok(r) = r else { return fail(502, "Composio could not be reached. Try again.") };
                let v: Value = serde_json::from_str(&words(&r).await).unwrap_or_default();
                let Some(c) = v["client_id"].as_str() else {
                    return fail(
                        502,
                        format!(
                            "Composio did not accept this address of Caius. {}",
                            v["error_description"].as_str().unwrap_or("")
                        ),
                    );
                };
                self.save("client", &redirect, &c).await?;
                c.to_string()
            }
        };
        let (state, verifier) = (byoa::b64url(&bytes::<24>()), byoa::b64url(&bytes::<48>()));
        let url = byoa::authorize_url(&p, &client, &redirect, &state, &verifier);
        self.save(
            "login",
            "now",
            &json!({"state": state, "verifier": verifier, "client": client, "redirect": redirect, "at": now()}),
        )
        .await?;
        Ok(json!({"url": url}))
    }

    /// Trade the code of a finished sign-in for tokens. The sign-in must have started in this browser.
    async fn finish(&self, v: &Value) -> Res<Value> {
        let open: Option<Value> = self.load("login", "now").await?;
        let Some(l) = open.filter(|l| {
            l["state"].is_string() && l["state"] == v["state"] && now() - l["at"].as_i64().unwrap_or(0) < 900
        }) else {
            return fail(409, "This sign-in was started in another window.");
        };
        let word = |k: &str| l[k].as_str().unwrap_or("").to_string();
        let client = word("client");
        let body = byoa::form(&[
            ("grant_type", "authorization_code"),
            ("code", v["code"].as_str().unwrap_or("")),
            ("redirect_uri", &word("redirect")),
            ("client_id", &client),
            ("code_verifier", &word("verifier")),
        ]);
        self.drop("login", "now").await?;
        let v = self.token(&body).await?;
        let Some(g) = Grant::read(&v, &client, now(), None) else {
            return fail(401, "Composio did not complete the sign-in. Try again.");
        };
        self.save("composio", "me", &g).await?;
        Ok(json!({"linked": true, "email": g.email, "name": g.name}))
    }

    async fn token(&self, body: &str) -> Res<Value> {
        let kind =
            [("content-type", "application/x-www-form-urlencoded".into()), ("accept", "application/json".into())];
        match send("POST", &self.places().token, &kind, Some(body), 20_000).await {
            Ok(r) => Ok(serde_json::from_str(&words(&r).await).unwrap_or_default()),
            Err(_) => fail(502, "Composio could not be reached. Try again."),
        }
    }

    /// The visitor's grant, renewed when it is about to end.
    async fn grant(&self, renew: bool) -> Res<Grant> {
        let Some(g) = self.load::<Grant>("composio", "me").await? else {
            return fail(401, "Sign in to your Composio account first.");
        };
        if !renew && g.until - now() > 60 {
            return Ok(g);
        }
        let body =
            byoa::form(&[("grant_type", "refresh_token"), ("refresh_token", &g.refresh), ("client_id", &g.client)]);
        let v = if g.refresh.is_empty() { Value::Null } else { self.token(&body).await? };
        match Grant::read(&v, &g.client, now(), Some(&g)) {
            Some(new) => {
                self.save("composio", "me", &new).await?;
                Ok(new)
            }
            None => {
                self.drop("composio", "me").await?;
                fail(401, "Your Composio sign-in has ended. Sign in again.")
            }
        }
    }

    /// One MCP request with the visitor's own token.
    async fn mcp(&self, method: &str, params: &Value) -> Res<Value> {
        let mut g = self.grant(false).await?;
        let url = self.places().mcp;
        let mut session = String::new();
        for round in 0..3 {
            let post = async |session: &str, body: Value| {
                let mut h = vec![
                    ("authorization", format!("Bearer {}", g.access)),
                    ("content-type", "application/json".into()),
                    ("accept", "application/json, text/event-stream".into()),
                    ("mcp-protocol-version", byoa::MCP_VERSION.into()),
                ];
                if !session.is_empty() {
                    h.push(("mcp-session-id", session.into()));
                }
                send("POST", &url, &h, Some(&body.to_string()), 120_000).await
            };
            let Ok(r) = post(&session, json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).await
            else {
                return fail(502, "Composio did not answer. Try again.");
            };
            let raw = words(&r).await;
            match r.status() {
                200..=299 => return byoa::answer(&raw).map_err(|e| Fail(422, e)),
                401 if round == 0 => g = self.grant(true).await?,
                // A server that wants a session first gets one.
                400 | 404 if session.is_empty() && raw.to_lowercase().contains("session") => {
                    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                        "protocolVersion": byoa::MCP_VERSION, "capabilities": {}, "clientInfo": {"name": "Caius", "version": env!("CARGO_PKG_VERSION")}
                    }});
                    if let Ok(r) = post("", hello).await {
                        session = r.headers().get("mcp-session-id")?.unwrap_or_default();
                        let _ = post(&session, json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await;
                    }
                }
                401 | 403 => return fail(401, "Composio did not accept your sign-in. Sign in again."),
                402 => return fail(402, "Your Composio plan has no calls left."),
                429 => return fail(429, "Composio is receiving too many requests from your account. Wait a moment."),
                s => return fail(502, format!("Composio answered with an error ({s}).")),
            }
        }
        fail(502, "Composio did not accept the request.")
    }

    async fn tool(&self, name: &str, args: &Value) -> Res<Value> {
        self.mcp("tools/call", &json!({"name": name, "arguments": args})).await
    }

    /// Ask for a change to connections, in the shape Composio wants today or wanted before.
    async fn manage(&self, slugs: &[String], action: &str, account: Option<&str>) -> Res<Value> {
        let r = self.tool(byoa::MANAGE, &byoa::manage(slugs, action, account, false)).await;
        let wrong = |t: &str| {
            let t = t.to_lowercase();
            t.contains("expected string") || t.contains("invalid_type") || t.contains("validation")
        };
        let old = match &r {
            Ok(v) => v["isError"] == true && wrong(&byoa::payload(v).to_string()),
            Err(Fail(422, e)) => wrong(e),
            Err(_) => false,
        };
        // The old shape cannot remove, and asking for a list with it would start sign-ins.
        let r = if old && action == "add" {
            self.tool(byoa::MANAGE, &byoa::manage(slugs, action, account, true)).await
        } else {
            r
        };
        r.map(|v| byoa::payload(&v))
    }

    async fn note(&self, slug: &str, l: &Linked) -> Res<Value> {
        let v = json!({"slug": slug, "active": l.active, "accounts": l.accounts, "at": now()});
        self.save("app", slug, &v).await?;
        Ok(v)
    }

    async fn connect(&self, slug: &str) -> Res<Value> {
        let v = self.manage(&[slug.to_string()], "add", None).await?;
        let l = byoa::linked(&v, slug);
        if l.url.is_none() && !l.active {
            let why = v["error"]
                .as_str()
                .or(v["data"]["message"].as_str())
                .unwrap_or("Composio sent no sign-in link for this app.");
            return fail(422, why.chars().take(300).collect::<String>());
        }
        // While a link is open the app is not connected yet.
        let state = Linked { active: l.active && l.url.is_none(), ..l.clone() };
        self.note(slug, &state).await?;
        Ok(json!({"url": l.url, "active": state.active}))
    }

    async fn check(&self, slugs: &[String]) -> Res<Value> {
        let v = self.manage(slugs, "list", None).await?;
        let mut out = vec![];
        for s in slugs {
            let l = byoa::linked(&v, s);
            let failed = l.failed;
            let mut n = self.note(s, &l).await?;
            n["failed"] = failed.into();
            out.push(n);
        }
        Ok(out.into())
    }

    async fn disconnect(&self, slug: &str) -> Res<Value> {
        let l = byoa::linked(&self.manage(&[slug.to_string()], "list", None).await?, slug);
        for a in &l.accounts {
            self.manage(&[slug.to_string()], "remove", Some(&a.id)).await?;
        }
        self.drop("app", slug).await?;
        Ok(json!({"removed": l.accounts.len()}))
    }

    async fn route(&self, method: &str, path: &str, v: &Value) -> Res<Value> {
        let word = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let slug = || -> Res<String> {
            let s = word("slug");
            let ok =
                !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
            if ok { Ok(s) } else { fail(400, "Unknown app.") }
        };
        Ok(match (method, path) {
            ("GET", "me") => {
                let g: Option<Grant> = self.load("composio", "me").await?;
                let mut ai: Vec<Provider> = self.all("ai").await?;
                ai.sort_by_key(|p| std::cmp::Reverse(p.made));
                let apps: Vec<Value> = self.all("app").await?;
                json!({
                    "composio": {"linked": g.is_some(), "email": g.as_ref().map(|g| &g.email), "name": g.as_ref().map(|g| &g.name)},
                    "providers": ai.iter().map(Provider::view).collect::<Vec<_>>(), "apps": apps,
                })
            }
            ("POST", "ai/add") => self.add_provider(v).await?,
            ("POST", "ai/remove") => {
                self.drop("ai", &word("id")).await?;
                json!({})
            }
            ("POST", "ai/refresh") => {
                let mut p = self.provider(&word("id")).await?;
                let mut fresh = if p.local {
                    serde_json::from_value(v["models"].clone()).unwrap_or_default()
                } else {
                    self.models(&p).await?
                };
                for m in &mut fresh {
                    m.on = p.models.iter().any(|o| o.id == m.id && o.on);
                }
                // A model that was typed by hand is not in the list.
                p.models.retain(|o| o.on && !fresh.iter().any(|m| m.id == o.id));
                p.models.extend(fresh);
                self.save("ai", &p.id, &p).await?;
                p.view()
            }
            ("POST", "ai/switch") => {
                let mut p = self.provider(&word("id")).await?;
                p.models.iter_mut().filter(|m| m.id == word("model")).for_each(|m| m.on = v["on"] == true);
                self.save("ai", &p.id, &p).await?;
                p.view()
            }
            ("POST", "composio/login") => self.login().await?,
            ("POST", "composio/finish") => self.finish(v).await?,
            ("POST", "composio/logout") => {
                for a in self.all::<Value>("app").await? {
                    self.drop("app", a["slug"].as_str().unwrap_or("")).await?;
                }
                self.drop("composio", "me").await?;
                json!({})
            }
            ("POST", "composio/connect") => self.connect(&slug()?).await?,
            ("POST", "composio/disconnect") => self.disconnect(&slug()?).await?,
            ("POST", "composio/check") => {
                let list: Vec<String> = serde_json::from_value(v["slugs"].clone()).unwrap_or_default();
                if list.is_empty() { json!([]) } else { self.check(&list[..list.len().min(20)]).await? }
            }
            ("POST", "composio/tools") => self.mcp("tools/list", &json!({})).await?["tools"].clone(),
            ("POST", "composio/call") => {
                let name = word("name");
                if !name.starts_with("COMPOSIO_") {
                    return fail(400, "Unknown tool.");
                }
                self.tool(&name, &v["input"]).await?
            }
            ("POST", "web/search") => {
                let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                    "name": "web_search_exa", "arguments": {"query": word("query"), "objective": word("query"), "numResults": 6}
                }});
                let h = [
                    ("content-type", "application/json".into()),
                    ("accept", "application/json, text/event-stream".into()),
                ];
                let Ok(r) = send("POST", "https://mcp.exa.ai/mcp", &h, Some(&ask.to_string()), 30_000).await else {
                    return fail(502, "The search service did not answer.");
                };
                let found = byoa::answer(&words(&r).await).map_err(|e| Fail(502, e))?;
                let text = match byoa::payload(&found) {
                    Value::String(s) => s,
                    v => v.to_string(),
                };
                if text.contains("rate limit") && text.len() < 600 {
                    return fail(429, "The free search service has reached its limit for now. Try again later.");
                }
                json!({"text": text})
            }
            _ => return fail(404, "Unknown request."),
        })
    }
}

/// The session secret of this browser, or a new one.
fn session(req: &Request) -> (Vec<u8>, bool) {
    let cookies = req.headers().get("cookie").ok().flatten().unwrap_or_default();
    let mine = cookies
        .split(';')
        .filter_map(|c| c.trim().strip_prefix("caius_sid="))
        .find_map(|v| byoa::unb64url(v).filter(|b| b.len() == 32));
    match mine {
        Some(b) => (b, false),
        None => (bytes::<32>().to_vec(), true),
    }
}

/// Answer one request. `path` is what follows `/api/cloud/`.
#[wasm_bindgen]
pub async fn handle(req: Request, path: String, origin: String, host: Host) -> Result<Response, JsValue> {
    // Another site can neither set this header without asking nor read the answer.
    let site = req.headers().get("sec-fetch-site")?;
    if req.headers().get("x-caius")?.is_none() || site.is_some_and(|s| s != "same-origin" && s != "none") {
        return answer(403, &json!({"error": "This request did not come from Caius."}));
    }
    let (secret, fresh) = session(&req);
    let call = Call { host: &host, vault: Vault::open(&secret, &host.pepper()), origin: origin.clone() };
    let raw = if req.method() == "GET" {
        String::new()
    } else {
        JsFuture::from(req.text()?).await?.as_string().unwrap_or_default()
    };
    let v: Value = serde_json::from_str(&raw).unwrap_or_default();
    let out = if path == "ai/run" {
        call.run(&v).await
    } else {
        call.route(&req.method(), &path, &v).await.and_then(|v| Ok(answer(200, &v)?))
    };
    let r = match out {
        Ok(r) => r,
        Err(Fail(status, why)) => answer(status, &json!({"error": why.trim()}))?,
    };
    if fresh {
        // In a frame of another site the cookie needs these three words to work at all.
        let how = if origin.starts_with("https://") { "Secure; SameSite=None; Partitioned" } else { "SameSite=Lax" };
        r.headers().set(
            "set-cookie",
            &format!("caius_sid={}; Path=/; HttpOnly; Max-Age=31536000; {how}", byoa::b64url(&secret)),
        )?;
    }
    Ok(r)
}

/// The setup script for one kind of computer.
#[wasm_bindgen]
pub fn setup(os: &str, origin: &str, code: &str) -> Option<String> {
    script::write(os, origin, code)
}
