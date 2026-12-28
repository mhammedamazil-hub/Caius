//! End-to-end tests of the Rust backend that runs inside the Android app, on Linux.
//! Uses a stand-in on 127.0.0.1 for Composio (OAuth with PKCE, Connect Links, MCP) and for a model.
use caius_android::http;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};


async fn body_text(s: &mut TcpStream) -> (String, String, Vec<u8>) {
    let mut head = Vec::new();
    let mut b = [0u8; 2048];
    loop {
        let n = s.read(&mut b).await.unwrap();
        assert!(n > 0);
        head.extend_from_slice(&b[..n]);
        if let Some(p) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            let raw = String::from_utf8_lossy(&head[..p]).into_owned();
            let mut l = raw.split_whitespace();
            let method = format!("{} {}", l.next().unwrap_or(""), l.next().unwrap_or(""));
            let rest = head[p + 4..].to_vec();
            let len: usize = raw.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|x| x.1.trim().parse().ok()).unwrap_or(0);
            let mut full = rest;
            while full.len() < len {
                let n = s.read(&mut b).await.unwrap();
                if n == 0 { break; }
                full.extend_from_slice(&b[..n]);
            }
            return (method, raw, full);
        }
        assert!(head.len() < 65536);
    }
}

async fn answer(s: &mut TcpStream, status: u16, mime: &str, body: &[u8]) {
    let h = format!("HTTP/1.1 {status} Test\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = s.write_all(h.as_bytes()).await;
    let _ = s.write_all(body).await;
    let _ = s.shutdown().await;
}

/// A model server on loopback: serves models and streams OpenAI-shaped answers.
async fn mock_model() -> u16 {
    let l = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { break };
            tokio::spawn(async move {
                let (what, head, b) = body_text(&mut s).await;
                if head.to_lowercase().contains("bad-key") {
                    return answer(&mut s, 401, "application/json", br#"{"error":{"message":"Wrong key"}}"#).await;
                }
                if what.starts_with("GET /v1/models") {
                    return answer(&mut s, 200, "application/json", br#"{"data":[{"id":"phone-model-pro","created":2,"context_length":64000},{"id":"phone-model-lite","created":1},{"id":"whisper-1"}]}"#).await;
                }
                if what.starts_with("POST /v1/chat/completions") {
                    let v: Value = serde_json::from_slice(&b).unwrap();
                    assert_eq!(v["model"], "phone-model-pro");
                    assert_eq!(v["stream"], true);
                    // Prove the request came from the backend with the provider's key, not from WebView.
                    assert!(head.to_lowercase().contains("authorization: bearer "), "{head}");
                    let say = "Phone model answering live.";
                    let mut out = String::new();
                    for w in say.split_inclusive(' ') {
                        out.push_str(&format!("data: {}\n\n", json!({"choices":[{"delta":{"content":w}}]})));
                    }
                    out.push_str("data: [DONE]\n\n");
                    let h = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:X}\r\n{}\r\n0\r\n\r\n", out.len(), out);
                    s.write_all(h.as_bytes()).await.unwrap();
                    s.flush().await.unwrap();
                    s.shutdown().await.unwrap();
                }
            });
        }
    });
    port
}

#[derive(Default)]
struct MockState {
    accounts: HashMap<String, HashMap<String, String>>,
}

async fn mock_composio() -> u16 {
    let state = Arc::new(Mutex::new(MockState::default()));
        let links = Arc::new(Mutex::new(HashMap::<String, (String, String)>::new()));
    let l = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { break };
            let (st, links) = (state.clone(), links.clone());
            tokio::spawn(async move {
                let (what, head, b) = body_text(&mut s).await;
                let path = what.split(' ').nth(1).unwrap_or("").to_string();
                let base = format!("http://127.0.0.1:{port}");

                if path == "/oauth2/register" {
                    answer(&mut s, 201, "application/json", br#"{"client_id":"client_phone_test"}"#).await;
                    return;
                }
                if path == "/oauth2/token" {
                    if String::from_utf8_lossy(&b).contains("refresh_token") {
                        answer(&mut s, 200, "application/json", br#"{"access_token":"at_refreshed","refresh_token":"rt_next","expires_in":3600}"#).await;
                        return;
                    }
                    answer(&mut s, 200, "application/json", br#"{"access_token":"at_phone_owner","refresh_token":"rt_1","expires_in":3600}"#).await;
                    return;
                }
                if path == "/mcp" {
                    let auth = head.lines().find_map(|l| l.strip_prefix("authorization: ")).unwrap_or("").trim().to_string();
                    if auth != "Bearer at_phone_owner" && auth != "Bearer at_refreshed" {
                        answer(&mut s, 401, "application/json", br#"{"error":"no token"}"#).await;
                        return;
                    }
                    let req: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
                    let method = req["method"].as_str().unwrap_or("");
                    let tool = req["params"]["name"].as_str().unwrap_or("");
                    let result: Value = if method == "tools/list" {
                        json!({"tools": [{"name": "COMPOSIO_MULTI_EXECUTE_TOOL", "description": "Run tools", "inputSchema": {"type": "object"}}]})
                    } else if tool == "COMPOSIO_MANAGE_CONNECTIONS" {
                        let list = req["params"]["arguments"]["toolkits"].as_array().cloned().unwrap_or_default();
                        if !list.iter().all(|t| t["name"].as_str().is_some()) {
                            answer(&mut s, 200, "text/event-stream", b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"isError\":true,\"content\":[{\"type\":\"text\",\"text\":\"Invalid input: expected object, received string (invalid_type)\"}]}}\n\n").await;
                            return;
                        }
                        let mut results = json!({});
                        {
                            let mut guard = st.lock().unwrap();
                            let mine = guard.accounts.entry("owner".into()).or_default();
                            for t in &list {
                                let name = t["name"].as_str().unwrap_or("");
                                match t["action"].as_str().unwrap_or("list") {
                                    "add" => {
                                        links.lock().unwrap().insert(name.to_string(), (name.to_string(), name.to_string()));
                                        results[name] = json!({"toolkit": name, "status": "initiated", "redirect_url": format!("{base}/app-auth/{name}")});
                                    }
                                    "remove" => {
                                        mine.remove(name);
                                        results[name] = json!({"toolkit": name, "status": "removed"});
                                    }
                                    _ if mine.contains_key(name) => {
                                        results[name] = json!({"toolkit": name, "status": "active", "accounts": [{"id": &mine[name], "status": "ACTIVE", "alias": "owner@phone.test"}]});
                                    }
                                    _ => {
                                        results[name] = json!({"toolkit": name, "status": "not_connected"});
                                    }
                                }
                            }
                        }
                        json!({"content": [{"type": "text", "text": json!({"data": {"results": results}}).to_string()}]})
                    } else if tool == "COMPOSIO_MULTI_EXECUTE_TOOL" {
                        json!({"content": [{"type": "text", "text": "Inbox: 1 message from Ada"}]})
                    } else {
                        json!({"content": [{"type": "text", "text": "ok"}]})
                    };
                    let payload = json!({"jsonrpc": "2.0", "id": req["id"], "result": result}).to_string();
                    let body = format!(": connected\n\nevent: message\ndata: {payload}\n\n");
                    answer(&mut s, 200, "text/event-stream", body.as_bytes()).await;
                    return;
                }
                if let Some(slug) = path.strip_prefix("/app-auth/") {
                    st.lock().unwrap().accounts.entry("owner".into()).or_default().insert(slug.to_string(), format!("ca_{slug}"));
                    answer(&mut s, 200, "text/html", b"<h1>Allowed</h1>").await;
                    return;
                }
                answer(&mut s, 404, "application/json", b"{}").await;
            });
        }
    });
    port
}

async fn call(port: u16, method: &str, path: &str, token: &str, body: Option<Value>) -> (u16, String) {
    let b = body.map(|v| v.to_string()).unwrap_or_default();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nx-caius: 1\r\nCookie: caius_local={token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let (h, b) = out.split_once("\r\n\r\n").unwrap_or(("", ""));
    let status = h.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse().ok()).unwrap_or(0);
    (status, b.to_string())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_runs_models_tools_and_composio_by_itself() {
    let mp = mock_model().await;
    let cp = mock_composio().await;
    let dir = std::env::temp_dir().join(format!("caius-android-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    std::fs::write(dir.join("ui/caius-ui_bg.wasm"), b"\0asm").unwrap();

    let mut core = caius_android::Core::open(&dir, &dir.join("ui"), &[77u8; 32]).unwrap();
    Arc::get_mut(&mut core).unwrap().composio_base = Some(format!("http://127.0.0.1:{cp}"));
    let core = core;
    let token = core.token.clone();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    core.port.store(port, std::sync::atomic::Ordering::Relaxed);
    tokio::spawn(http::serve(core.clone(), listener));

    // Without the session cookie, nobody on the phone can touch its API.
    let raw = tokio::spawn(async move {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("GET /api/cloud/me HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes()).await.unwrap();
        let mut o = String::new();
        s.read_to_string(&mut o).await.unwrap();
        o
    }).await.unwrap();
    assert!(raw.starts_with("HTTP/1.1 403"));

    // Keys that do not belong to an online maker need a local address.
    let (s, _) = call(port, "POST", "/api/cloud/ai/add", &token, Some(json!({"auto": true, "key": "sk-something-opaque"}))).await;
    assert_eq!(s, 422);
    let (_, v) = call(port, "POST", "/api/cloud/ai/add", &token, Some(json!({"format": "openai_chat", "name": "Phone AI", "base": format!("http://127.0.0.1:{mp}/v1"), "key": "ok-key-for-phone"}))).await;
    let pv: Value = serde_json::from_str(&v).unwrap();
    let pid = pv["id"].as_str().unwrap().to_string();
    assert_eq!(pv["models"].as_array().unwrap().len(), 2, "embedding/whisper models filtered out");
    assert_eq!(pv["tail"], "hone");

    // Saved on disk sealed, never in plain text on disk.
    let files: Vec<String> = std::fs::read_dir(dir.join("caius/vault")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.to_string_lossy().contains("__")).map(|p| std::fs::read_to_string(p).unwrap()).collect();
    assert!(files.iter().all(|f| f.starts_with("v1.") && !f.contains("ok-key-for-phone")));

    let (s, body) = call(port, "POST", "/api/cloud/ai/run", &token, Some(json!({"provider": pid, "model": "phone-model-pro", "body": {"messages": [{"role": "user", "content": "hi"}], "stream": true}}))).await;
    assert_eq!(s, 200);
        assert_eq!(body.matches("choices").count(), 4, "{body}");
    assert!(body.contains("[DONE]"), "{body}");

    // Bad keys fail cleanly.
    let (_, bad) = call(port, "POST", "/api/cloud/ai/add", &token, Some(json!({"format": "openai_chat", "name": "Bad", "base": format!("http://127.0.0.1:{mp}/v1"), "key": "bad-key"}))).await;
    assert!(bad.contains("did not accept this key") || bad.contains("Wrong key"), "{bad}");

    // BYOA Composio: first app needs sign-in to Composio; then the app itself.
    let (s, login) = call(port, "POST", "/api/cloud/composio/login", &token, Some(json!({}))).await;
    assert_eq!(s, 200, "{login}");
    let url = serde_json::from_str::<Value>(&login).unwrap()["url"].as_str().unwrap().to_string();
    assert!(url.contains("code_challenge=") && url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A"), "{url}");
    let state = query(&url, "state");
    let raw_cb = tokio::spawn({
        let token = token.clone();
        let state = state.clone();
        async move {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(format!("GET /composio/callback?code=test-code&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: caius_local={token}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut o = String::new();
            s.read_to_string(&mut o).await.unwrap();
            o
        }
    }).await.unwrap();
    assert!(raw_cb.contains("Connected"), "{raw_cb}");
    let (_, me) = call(port, "GET", "/api/cloud/me", &token, None).await;
    assert!(me.contains("\"linked\":true"), "{me}");

    let (_, conn) = call(port, "POST", "/api/cloud/composio/connect", &token, Some(json!({"slug": "gmail"}))).await;
    let conn: Value = serde_json::from_str(&conn).unwrap();
    assert_eq!(conn["active"], false);
    let link = conn["url"].as_str().unwrap().to_string();
    // Simulate the user allowing Gmail at that Connect Link (direct fetch over http here).
    let client = caius_android::Core::open(&dir.join("other"), &dir.join("ui"), &[88u8; 32]).unwrap();
    client.http.get(&link).send().await.unwrap();

    let (_, checked) = call(port, "POST", "/api/cloud/composio/check", &token, Some(json!({"slugs": ["gmail"]}))).await;
    assert!(checked.contains("\"active\":true"), "{checked}");

    let (_, tools) = call(port, "POST", "/api/cloud/composio/tools", &token, Some(json!({}))).await;
    assert!(tools.contains("COMPOSIO_MULTI_EXECUTE_TOOL"), "{tools}");
    let (_, res) = call(port, "POST", "/api/cloud/composio/call", &token, Some(json!({"name": "COMPOSIO_MULTI_EXECUTE_TOOL", "input": {"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": {}}]}}))).await;
    assert!(res.contains("Inbox: 1 message from Ada"), "{res}");

    let (_, _) = call(port, "POST", "/api/cloud/composio/disconnect", &token, Some(json!({"slug": "gmail"}))).await;
    let (_, me) = call(port, "GET", "/api/cloud/me", &token, None).await;
    assert!(!me.contains("\"active\":true"), "{me}");

    // Projects/Cowork folder on the phone.
    let (_, _) = call(port, "POST", "/android/folder", &token, Some(json!({"what": "write", "path": "plan.md", "text": "Hello phone"}))).await;
    let (_, list) = call(port, "POST", "/android/folder", &token, Some(json!({"what": "list"}))).await;
    assert!(list.contains("plan.md"), "{list}");
    assert_eq!(call(port, "POST", "/android/folder", &token, Some(json!({"what": "read", "path": "../vault"}))).await.0, 400);

    let _ = std::fs::remove_dir_all(&dir);
}

fn query(url: &str, key: &str) -> String {
    let q = url.split('?').nth(1).unwrap_or("");
    for p in q.split('&') {
        if let Some((k, v)) = p.split_once('=') {
            if k == key { return v.replace("%2F", "/").replace("%3A", ":").replace("%3F", "?").replace("%3D", "=").replace("%26", "&"); }
        }
    }
    String::new()
}
