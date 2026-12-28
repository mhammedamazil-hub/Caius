//! Bring your own account on the phone: each person signs in to their own Composio account in
//! their browser (Google, GitHub or email), tokens are saved encrypted on this device, and every
//! Connect Link, status check and tool call runs with that person's token and quota.
use crate::Core;
use caius_composio::byoa::{self, Grant, Linked};
use caius_types::now_ms;
use serde_json::{Value, json};
use std::time::Duration;

type Res = Result<Value, (u16, String)>;

/// Explains a failed request to Composio: the message the person sees, plus what the network layer reported.
fn reach_error(prefix: &str, e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() { "timeout" } else if e.is_connect() { "connect" } else if e.is_request() { "request" } else if e.is_body() { "body" } else { "other" };
    let mut chain = Vec::new();
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        chain.push(s.to_string());
        src = s.source();
    }
    let detail = if chain.is_empty() { e.to_string() } else { chain.join(": ") };
    format!("{prefix} [{kind}: {detail}]")
}

fn now() -> i64 {
    now_ms() / 1000
}

impl Core {
    pub fn composio_status(&self) -> Value {
        let raw = self.store.get_secret("composio", "me").and_then(|s| serde_json::from_str::<Grant>(&s).ok());
        match raw {
            Some(g) => json!({"linked": true, "email": g.email, "name": g.name}),
            None => json!({"linked": false, "email": Value::Null, "name": Value::Null}),
        }
    }

    pub fn composio_apps(&self) -> Vec<Value> {
        self.store.list_secrets("app").into_iter().filter_map(|(_, s)| serde_json::from_str(&s).ok()).collect()
    }

    fn save_app(&self, slug: &str, l: &Linked) -> Result<Value, String> {
        let active = l.active && l.url.is_none();
        let v = json!({"slug": slug, "active": active, "accounts": l.accounts, "at": now()});
        self.store.put_secret("app", slug, &v.to_string())?;
        Ok(v)
    }

    pub async fn composio_login(&self, origin: &str) -> Res {
        let p = self.places();
        let redirect = format!("{}/composio/callback", origin.trim_end_matches('/'));
        let known = self.store.get_secret("client", &redirect).and_then(|s| serde_json::from_str::<String>(&s).ok());
        let client = match known {
            Some(c) => c,
            None => {
                let body = byoa::registration(&redirect).to_string();
                let r = self.http.post(&p.register).header("content-type", "application/json").body(body).timeout(Duration::from_secs(20)).send().await.map_err(|e| (502, reach_error("Composio could not be reached. Check your connection and try again.", &e)))?;
                let text = r.text().await.unwrap_or_default();
                let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let Some(c) = v["client_id"].as_str() else {
                    return Err((502, format!("Composio did not accept this address of Caius. {}", v["error_description"].as_str().unwrap_or(""))));
                };
                let _ = self.store.put_secret("client", &redirect, &json!(c).to_string());
                c.to_string()
            }
        };
        let (state, verifier) = (byoa::b64url(&rand_bytes(24)), byoa::b64url(&rand_bytes(48)));
        let url = byoa::authorize_url(&p, &client, &redirect, &state, &verifier);
        self.store
            .put_secret("login", "now", &json!({"state": state, "verifier": verifier, "client": client, "redirect": redirect, "at": now()}).to_string())
            .map_err(|e| (500, e))?;
        Ok(json!({"url": url}))
    }

    pub async fn composio_finish(&self, v: &Value) -> Res {
        let open = self.store.get_secret("login", "now").and_then(|s| serde_json::from_str::<Value>(&s).ok());
        let Some(l) = open.filter(|l| l["state"].is_string() && l["state"] == v["state"] && now() - l["at"].as_i64().unwrap_or(0) < 900) else {
            return Err((409, "This sign-in was started in another window or has timed out. Tap Connect in Caius to start it again.".into()));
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
        self.store.del_secret("login", "now");
        let res = self.token(&body).await?;
        let Some(g) = Grant::read(&res, &client, now(), None) else {
            return Err((401, "Composio did not complete the sign-in. Tap Connect to try again.".into()));
        };
        self.store.put_secret("composio", "me", &serde_json::to_string(&g).map_err(|e| (500, e.to_string()))?).map_err(|e| (500, e))?;
        Ok(json!({"linked": true, "email": g.email, "name": g.name}))
    }

    async fn token(&self, body: &str) -> Result<Value, (u16, String)> {
        let r = self
            .http
            .post(&self.places().token)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("accept", "application/json")
            .body(body.to_string())
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| (502, reach_error("Composio could not be reached.", &e)))?;
        let t = r.text().await.unwrap_or_default();
        Ok(serde_json::from_str(&t).unwrap_or(Value::Null))
    }

    async fn grant(&self, renew: bool) -> Result<Grant, (u16, String)> {
        let raw = self.store.get_secret("composio", "me").ok_or((401, "Sign in to your Composio account first.".to_string()))?;
        let g: Grant = serde_json::from_str(&raw).map_err(|_| (401, "Your Composio sign-in is unreadable. Sign in again.".to_string()))?;
        if !renew && g.until - now() > 60 {
            return Ok(g);
        }
        let body = byoa::form(&[("grant_type", "refresh_token"), ("refresh_token", &g.refresh), ("client_id", &g.client)]);
        let v = if g.refresh.is_empty() { Value::Null } else { self.token(&body).await.unwrap_or(Value::Null) };
        match Grant::read(&v, &g.client, now(), Some(&g)) {
            Some(new) => {
                let s = serde_json::to_string(&new).map_err(|e| (500, e.to_string()))?;
                self.store.put_secret("composio", "me", &s).map_err(|e| (500, e))?;
                Ok(new)
            }
            None => {
                self.store.del_secret("composio", "me");
                Err((401, "Your Composio sign-in has ended. Tap Connect to sign in again.".into()))
            }
        }
    }

    async fn mcp_post(&self, g: &Grant, session: &str, body: &Value) -> Result<(u16, String, Option<String>), (u16, String)> {
        let mut req = self
            .http
            .post(&self.places().mcp)
            .header("authorization", format!("Bearer {}", g.access))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", byoa::MCP_VERSION);
        if !session.is_empty() {
            req = req.header("mcp-session-id", session);
        }
        let r = req.body(body.to_string()).timeout(Duration::from_secs(120)).send().await.map_err(|e| (502, reach_error("Composio did not answer. Check your connection.", &e)))?;
        let status = r.status().as_u16();
        let sid = r.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(str::to_string);
        let raw = r.text().await.unwrap_or_default();
        Ok((status, raw, sid))
    }

    async fn mcp(&self, method: &str, params: &Value) -> Res {
        let mut g = self.grant(false).await?;
        let mut session = String::new();
        for round in 0..3 {
            let (status, raw, _sid) = self
                .mcp_post(&g, &session, &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
                .await?;
            match status {
                200..=299 => return byoa::answer(&raw).map_err(|e| (422, e)),
                401 if round == 0 => g = self.grant(true).await?,
                400 | 404 if session.is_empty() && raw.to_lowercase().contains("session") => {
                    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                        "protocolVersion": byoa::MCP_VERSION, "capabilities": {}, "clientInfo": {"name": "Caius", "version": env!("CARGO_PKG_VERSION")}
                    }});
                    if let Ok((_, _, Some(new_session))) = self.mcp_post(&g, "", &hello).await {
                        session = new_session;
                    }
                    let _ = self
                        .mcp_post(&g, &session, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
                        .await;
                }
                401 | 403 => return Err((401, "Composio did not accept your sign-in. Sign in again.".into())),
                402 => return Err((402, "Your Composio plan has no calls left.".into())),
                429 => return Err((429, "Composio is receiving too many requests from your account. Wait a moment.".into())),
                s => return Err((502, format!("Composio answered with an error ({s})."))),
            }
        }
        Err((502, "Composio did not accept the request.".into()))
    }

    async fn tool(&self, name: &str, args: &Value) -> Res {
        self.mcp("tools/call", &json!({"name": name, "arguments": args})).await
    }

    async fn manage(&self, slugs: &[String], action: &str, account: Option<&str>) -> Result<Value, (u16, String)> {
        let r = self.tool(byoa::MANAGE, &byoa::manage(slugs, action, account, false)).await;
        let wrong = |t: &str| {
            let t = t.to_lowercase();
            t.contains("expected string") || t.contains("invalid_type") || t.contains("validation")
        };
        let old = match &r {
            Ok(v) => v["isError"] == true && wrong(&byoa::payload(v).to_string()),
            Err((422, e)) => wrong(e),
            Err(_) => false,
        };
        let r = if old && action == "add" {
            self.tool(byoa::MANAGE, &byoa::manage(slugs, action, account, true)).await
        } else {
            r
        };
        r.map(|v| byoa::payload(&v))
    }

    pub async fn route(&self, path: &str, v: &Value) -> Res {
        let word = |k: &str| v[k].as_str().unwrap_or("").to_string();
        match path {
            "composio/finish" => self.composio_finish(v).await,
            "composio/logout" => {
                for (id, _) in self.store.list_secrets("app") {
                    self.store.del_secret("app", &id);
                }
                self.store.del_secret("composio", "me");
                Ok(json!({}))
            }
            "composio/connect" => {
                let slug = valid_slug(&word("slug"))?;
                let res = self.manage(std::slice::from_ref(&slug), "add", None).await?;
                let l = byoa::linked(&res, &slug);
                if l.url.is_none() && !l.active {
                    let why = res["error"].as_str().or(res["data"]["message"].as_str()).unwrap_or("Composio sent no sign-in link for this app.");
                    return Err((422, why.chars().take(300).collect()));
                }
                self.save_app(&slug, &l).map_err(|e| (500, e))?;
                Ok(json!({"url": l.url, "active": l.active && l.url.is_none()}))
            }
            "composio/disconnect" => {
                let slug = valid_slug(&word("slug"))?;
                let l = byoa::linked(&self.manage(&[slug.clone()], "list", None).await?, &slug);
                for a in &l.accounts {
                    self.manage(std::slice::from_ref(&slug), "remove", Some(&a.id)).await?;
                }
                self.store.del_secret("app", &slug);
                Ok(json!({"removed": l.accounts.len()}))
            }
            "composio/check" => {
                let list: Vec<String> = serde_json::from_value(v["slugs"].clone()).unwrap_or_default();
                if list.is_empty() {
                    return Ok(json!([]));
                }
                let clean: Vec<String> = list.into_iter().filter_map(|s| valid_slug(&s).ok()).take(20).collect();
                if clean.is_empty() {
                    return Ok(json!([]));
                }
                let res = self.manage(&clean, "list", None).await?;
                let mut out = vec![];
                for s in &clean {
                    let l = byoa::linked(&res, s);
                    let failed = l.failed;
                    let mut n = self.save_app(s, &l).map_err(|e| (500, e))?;
                    n["failed"] = failed.into();
                    out.push(n);
                }
                Ok(Value::Array(out))
            }
            "composio/tools" => Ok(self.mcp("tools/list", &json!({})).await?["tools"].clone()),
            "composio/call" => {
                let name = word("name");
                if !name.starts_with("COMPOSIO_") {
                    return Err((400, "Unknown tool.".into()));
                }
                self.tool(&name, &v["input"]).await
            }
            _ => Err((404, "Unknown request.".into())),
        }
    }
}

fn valid_slug(s: &str) -> Result<String, (u16, String)> {
    let ok = !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
    if ok { Ok(s.to_string()) } else { Err((400, "Unknown app.".into())) }
}

pub fn rand_bytes(n: usize) -> Vec<u8> {
    use rand::RngCore;
    let mut v = vec![0u8; n];
    rand::rngs::OsRng.fill_bytes(&mut v);
    v
}
