//! The small HTTP server on the phone itself. It binds to 127.0.0.1 (this device only, never
//! Wi-Fi or mobile data) on a port the system gives it. The page talks to it over loopback and it
//! streams model answers back token by token.
use crate::{Core, cloud};
use futures::StreamExt;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 32 * 1024 * 1024;

pub struct Incoming {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Incoming {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str()).unwrap_or("")
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

async fn read_request(s: &mut TcpStream) -> std::io::Result<Option<Incoming>> {
    let mut buf = vec![0u8; 0];
    let mut head = Vec::with_capacity(4096);
    let mut chunk = [0u8; 8192];
    loop {
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&chunk[..n]);
        if let Some(end) = find_sub(&head, b"\r\n\r\n") {
            buf.extend_from_slice(&head[end + 4..]);
            let raw = String::from_utf8_lossy(&head[..end]).into_owned();
            let mut lines = raw.lines();
            let first = lines.next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("").to_uppercase();
            let target = parts.next().unwrap_or("/").to_string();
            let headers = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                .collect::<Vec<_>>();
            let (path, query) = target.split_once('?').map(|(p, q)| (p.to_string(), q.to_string())).unwrap_or((target, String::new()));
            let len: usize = headers.iter().find(|h| h.0 == "content-length").and_then(|h| h.1.parse().ok()).unwrap_or(0);
            if len > MAX_BODY {
                return Ok(None);
            }
            while buf.len() < len {
                let n = s.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            buf.truncate(len);
            return Ok(Some(Incoming { method, path, query, headers, body: buf }));
        }
        if head.len() > MAX_HEAD {
            return Ok(None);
        }
    }
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

pub struct Reply {
    pub status: u16,
    pub mime: String,
    pub body: Vec<u8>,
    pub extra: Vec<(String, String)>,
}

impl Reply {
    pub fn json(status: u16, v: &Value) -> Reply {
        Reply { status, mime: "application/json; charset=utf-8".into(), body: v.to_string().into_bytes(), extra: vec![] }
    }
    pub fn ok(v: Value) -> Reply {
        Reply::json(200, &v)
    }
    pub fn err(status: u16, msg: impl Into<String>) -> Reply {
        Reply::json(status, &json!({"error": msg.into()}))
    }
    pub fn text(status: u16, body: String) -> Reply {
        Reply { status, mime: "text/plain; charset=utf-8".into(), body: body.into_bytes(), extra: vec![] }
    }
    pub fn html(status: u16, html: String) -> Reply {
        Reply { status, mime: "text/html; charset=utf-8".into(), body: html.into_bytes(), extra: vec![] }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        504 => "Gateway Timeout",
        _ => "Answer",
    }
}

fn head_text(r: &Reply, chunked: bool, cookie: Option<&str>) -> String {
    let mut s = format!("HTTP/1.1 {} {}\r\nConnection: close\r\nCache-Control: no-store\r\n", r.status, reason(r.status));
    if r.status != 204 {
        s.push_str(&format!("Content-Type: {}\r\n", r.mime));
        if chunked {
            s.push_str("Transfer-Encoding: chunked\r\n");
        } else {
            s.push_str(&format!("Content-Length: {}\r\n", r.body.len()));
        }
    }
    if let Some(c) = cookie {
        s.push_str(&format!("Set-Cookie: caius_local={c}; Path=/; HttpOnly; SameSite=Strict\r\n"));
    }
    for (k, v) in &r.extra {
        s.push_str(&format!("{k}: {v}\r\n"));
    }
    s.push_str("\r\n");
    s
}

async fn send_reply(mut s: TcpStream, r: &Reply, cookie: Option<&str>) {
    let _ = s.write_all(head_text(r, false, cookie).as_bytes()).await;
    if r.status != 204 {
        let _ = s.write_all(&r.body).await;
    }
    let _ = s.flush().await;
}

/// Stream a model's event stream out to the page as it arrives. Connection: close marks the end.
async fn stream_up(mut s: TcpStream, r: reqwest::Response, cookie: &str) {
    let h = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store, no-transform\r\nSet-Cookie: caius_local={cookie}; Path=/; HttpOnly; SameSite=Strict\r\n\r\n");
    if s.write_all(h.as_bytes()).await.is_err() {
        return;
    }
    let mut stream = r.bytes_stream();
    while let Some(next) = stream.next().await {
        match next {
            Ok(chunk) if !chunk.is_empty() => {
                if s.write_all(&chunk).await.is_err() {
                    return;
                }
                let _ = s.flush().await;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = s.shutdown().await;
}

pub async fn handle_conn(core: Arc<Core>, mut s: TcpStream) {
    let Some(req) = read_request(&mut s).await.ok().flatten() else {
        let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").await;
        return;
    };
    let wants_cookie = !req.header("cookie").split(';').any(|c| c.trim().starts_with("caius_local="));

    if req.method == "OPTIONS" {
        send_reply(s, &Reply { status: 204, mime: String::new(), body: vec![], extra: vec![("Access-Control-Allow-Headers".into(), "content-type, x-caius".into()), ("Access-Control-Allow-Methods".into(), "GET, POST, PUT, OPTIONS".into())] }, None).await;
        return;
    }

    if req.path.starts_with("/api/") || req.path.starts_with("/android/") {
        let cookie_ok = req.header("cookie").split(';').any(|c| c.trim().strip_prefix("caius_local=") == Some(core.token.as_str()));
        let header_ok = req.header("x-caius") == "1";
        if !cookie_ok && !header_ok {
            send_reply(s, &Reply::err(403, "This request did not come from Caius."), None).await;
            return;
        }
    }

    if req.method == "POST" && req.path == "/api/cloud/ai/run" {
        match cloud::run_stream(&core, &req.json()).await {
            Ok(r) => stream_up(s, r, &core.token).await,
            Err((st, e)) => send_reply(s, &Reply::err(st, e), if wants_cookie { Some(&core.token) } else { None }).await,
        }
        return;
    }

    let reply = route(&core, &req).await;
    send_reply(s, &reply, if wants_cookie { Some(&core.token) } else { None }).await;
}

fn query_param(query: &str, key: &str) -> String {
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else { continue };
        if k == key {
            return decode(v);
        }
    }
    String::new()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(n) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn route(core: &Arc<Core>, r: &Incoming) -> Reply {
    let origin = core.origin();

    // Composio comes back from the browser on this phone. Tokens are exchanged right here in Rust.
    if r.path == "/composio/callback" {
        let code = query_param(&r.query, "code");
        if code.is_empty() {
            let why = query_param(&r.query, "error_description");
            return Reply::html(200, back_page(false, if why.is_empty() { "The sign-in was not completed." } else { &why }));
        }
        return match core.composio_finish(&json!({"code": code, "state": query_param(&r.query, "state")})).await {
            Ok(v) => {
                let email = v["email"].as_str().unwrap_or("");
                Reply::html(200, back_page(true, if email.is_empty() { "Signed in to your Composio account.".into() } else { format!("Signed in as {email}.") }.as_str()))
            }
            Err((_, e)) => Reply::html(200, back_page(false, &e)),
        };
    }

    if r.path == "/api/caius/workspace" && r.method == "GET" {
        return Reply::ok(json!({"id": core.store.workspace()}));
    }

    if let Some(id) = r.path.strip_prefix("/api/caius/state/") {
        return match (r.method.as_str(), core.store.state_get(id)) {
            ("GET", Some(s)) => Reply { status: 200, mime: "application/json".into(), body: s.into_bytes(), extra: vec![] },
            ("GET", None) if valid_path_id(id) => Reply { status: 204, mime: String::new(), body: vec![], extra: vec![] },
            ("GET", None) => Reply::err(400, "bad id"),
            ("PUT", _) => match core.store.state_put(id, &String::from_utf8_lossy(&r.body)) {
                Ok(()) => Reply::ok(json!({"ok": true})),
                Err(e) => Reply::err(400, e),
            },
            _ => Reply::err(404, "not found"),
        };
    }

    if r.path == "/api/caius/publish" {
        let v = r.json();
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        if !valid_path_id(&s("source")) {
            return Reply::err(400, "bad source");
        }
        return match core.store.publish(&s("source"), &s("name"), &s("kind"), &s("body")) {
            Ok(row) => Reply::ok(row),
            Err(e) => Reply::err(413, e),
        };
    }
    if let Some(id) = r.path.strip_prefix("/a/") {
        return match core.store.published(id) {
            Some(row) => {
                let svg = row["kind"] == "svg";
                Reply {
                    status: 200,
                    mime: if svg { "image/svg+xml".into() } else { "text/html; charset=utf-8".into() },
                    body: row["body"].as_str().unwrap_or("").as_bytes().to_vec(),
                    extra: vec![("Content-Security-Policy".into(), "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob: https:".into())],
                }
            }
            None => Reply::text(404, "Not shared.".into()),
        };
    }

    if r.path == "/android/open" {
        let url = r.json()["url"].as_str().unwrap_or("").to_string();
        if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("market://")) {
            return Reply::err(400, "Only web links can be opened.");
        }
        core.open_external(&url);
        return Reply::ok(json!({"ok": true}));
    }

    if r.path == "/android/share" {
        let v = r.json();
        let (title, text) = (v["title"].as_str().unwrap_or("Caius").to_string(), v["text"].as_str().unwrap_or("").to_string());
        core.share_text(&title, &text);
        return Reply::ok(json!({"ok": true}));
    }

    if r.path == "/android/folder" {
        let v = r.json();
        let what = v["what"].as_str().unwrap_or("");
        let path = v["path"].as_str().unwrap_or("");
        let text = v["text"].as_str().unwrap_or("");
        return match what {
            "pick" | "info" => Reply::text(200, "Workspace on this device".into()),
            "list" => match list_cowork(&core.store.root.join("cowork")) {
                Ok(t) => Reply::text(200, t),
                Err(e) => Reply::err(400, e),
            },
            "read" => match core.store.cowork_path(path) {
                Ok(p) => match std::fs::read_to_string(p) {
                    Ok(t) if t.len() <= 512 * 1024 && !t.contains('\0') => Reply::text(200, t),
                    Ok(_) => Reply::err(400, "That file is too large or is not text."),
                    Err(_) => Reply::err(400, format!("There is no file called {path}.")),
                },
                Err(e) => Reply::err(400, e),
            },
            "write" => match core.store.cowork_path(path) {
                Ok(p) => {
                    if text.len() > 1024 * 1024 {
                        return Reply::err(400, "One file can hold 1 MB.");
                    }
                    if let Some(parent) = p.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::write(p, text.as_bytes()) {
                        Ok(()) => Reply::text(200, String::new()),
                        Err(e) => Reply::err(500, e.to_string()),
                    }
                }
                Err(e) => Reply::err(400, e),
            },
            "delete" => match core.store.cowork_path(path) {
                Ok(p) => {
                    let _ = std::fs::remove_file(p);
                    Reply::text(200, String::new())
                }
                Err(e) => Reply::err(400, e),
            },
            _ => Reply::err(400, "Unknown folder action."),
        };
    }

    if let Some(rest) = r.path.strip_prefix("/api/cloud/") {
        let v = r.json();
        let get = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let out = match (r.method.as_str(), rest) {
            ("GET", "me") => Ok(cloud::me(core)),
            ("POST", "ai/add") => match cloud::add_provider(core, &v).await {
                Ok(v) => Ok(v),
                Err((s, e)) => return Reply::err(s, e),
            },
            ("POST", "ai/remove") => {
                core.store.del_secret("ai", &get("id"));
                Ok(json!({}))
            }
            ("POST", "ai/refresh") => match cloud::load_provider(core, &get("id")) {
                Some(mut p) => {
                    let models = if p.local && v["models"].is_array() {
                        serde_json::from_value(v["models"].clone()).unwrap_or_default()
                    } else {
                        match cloud::fetch_models(core, p.format, &p.base, &p.key).await {
                            Ok(m) => m,
                            Err((s, e)) => return Reply::err(s, e),
                        }
                    };
                    let mut fresh = models;
                    for m in &mut fresh {
                        m.on = p.models.iter().any(|o| o.id == m.id && o.on);
                    }
                    p.models.retain(|o| o.on && !fresh.iter().any(|m| m.id == o.id));
                    p.models.extend(fresh);
                    if let Err(e) = cloud::save_provider(core, &p) {
                        return Reply::err(500, e);
                    }
                    Ok(p.view())
                }
                None => Err((404, "This model is no longer connected.".into())),
            },
            ("POST", "ai/switch") => match cloud::load_provider(core, &get("id")) {
                Some(mut p) => {
                    let m = get("model");
                    for model in &mut p.models {
                        if model.id == m {
                            model.on = v["on"] == true;
                        }
                    }
                    if let Err(e) = cloud::save_provider(core, &p) {
                        return Reply::err(500, e);
                    }
                    Ok(p.view())
                }
                None => Err((404, "This model is no longer connected.".into())),
            },
            ("POST", "local/models") => {
                let base = get("base");
                match cloud::fetch_models(core, caius_wire::Format::OpenaiChat, &base, &get("key")).await {
                    Ok(m) => serde_json::to_value(m).map_err(|e| (500, e.to_string())),
                    Err(e) => Err(e),
                }
            }
            ("POST", "local/scan") => Ok(cloud::scan_local(core).await),
            ("POST", "local/omniroute") => Ok(cloud::omniroute_status(core).await),
            ("POST", "web/search") => cloud::web_search(core, &get("query")).await,
            ("POST", p) if p.starts_with("composio/") => match p {
                "composio/login" => core.composio_login(&origin).await,
                p => core.route(p, &v).await,
            },
            _ => Err((404, "Unknown request.".into())),
        };
        return match out {
            Ok(v) => Reply::ok(v),
            Err((s, e)) => Reply::err(s, e),
        };
    }

    static_files(core, &r.path)
}

fn valid_path_id(s: &str) -> bool {
    (s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')) || (s.len() >= 40 && s.len() <= 200 && s.chars().all(|c| c.is_alphanumeric() || ":-".contains(c)))
}

fn list_cowork(dir: &std::path::Path) -> Result<String, String> {
    let mut lines = Vec::new();
    fn walk(base: &std::path::Path, at: &std::path::Path, depth: usize, out: &mut Vec<String>) {
        if depth > 5 || out.len() >= 400 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(at) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            let p = e.path();
            if let Ok(ft) = e.file_type() {
                if ft.is_dir() {
                    walk(base, &p, depth + 1, out);
                } else if let Ok(meta) = e.metadata() {
                    let rel = p.strip_prefix(base).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or(name);
                    out.push(format!("{rel} ({} bytes)", meta.len()));
                }
            }
        }
    }
    walk(dir, dir, 0, &mut lines);
    Ok(if lines.is_empty() { "The working folder is empty.".into() } else { lines.join("\n") })
}

fn static_files(core: &Core, path: &str) -> Reply {
    if path == "/" || path == "/index.html" {
        return Reply::html(200, include_str!("ui_index.html").to_string());
    }
    let rel = path.strip_prefix("/caius/").unwrap_or(path.trim_start_matches('/'));
    if rel.is_empty() || rel.split('/').any(|p| p.is_empty() || p.starts_with('.')) {
        return Reply::err(404, "not found");
    }
    let file = core.ui.join(rel);
    let Ok(data) = std::fs::read(&file) else {
        return Reply::err(404, "not found");
    };
    let mime = match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    };
    Reply { status: 200, mime: mime.into(), body: data, extra: vec![("Cache-Control".into(), "public, max-age=3600".into())] }
}

fn back_page(ok: bool, text: &str) -> String {
    let h = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Caius</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0a0b10;color:#eef1ff;font:16px/1.6 system-ui}}main{{max-width:24em;padding:2em;text-align:center}}a{{display:inline-block;margin-top:18px;padding:12px 22px;border-radius:24px;background:#4d67fb;color:#fff;text-decoration:none;font-weight:600}}</style></head><body><main><h2>{}</h2><p>{}</p><a href=\"caius://local/return\">Back to Caius</a></main><script>if('BroadcastChannel' in window){{const c=new BroadcastChannel('caius-composio');c.postMessage({{ok:{}}});}}</script></body></html>",
        if ok { "Connected" } else { "Not connected yet" },
        h(text),
        ok
    )
}

pub async fn serve(core: Arc<Core>, listener: TcpListener) -> std::io::Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        let c = core.clone();
        tokio::spawn(handle_conn(c, stream));
    }
}
