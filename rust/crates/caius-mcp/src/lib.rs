//! MCP client wrapper around the official Rust SDK. The rest of Caius never sees rmcp types.
#![forbid(unsafe_code)]

use caius_types::ToolSpec;
use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("MCP server `{0}`: {1}")]
    Server(String, String),
    #[error("MCP server `{0}` did not answer within {1} s")]
    Timeout(String, u64),
}

#[derive(Debug, Clone)]
pub enum Transport {
    Stdio {
        command: String,
        args: Vec<String>,
        /// Already resolved values; they are never logged.
        env: Vec<(String, String)>,
    },
    /// `headers` are already resolved values; they are never logged.
    Http { url: String, token: Option<String>, headers: Vec<(String, String)> },
}

struct Conn {
    service: RunningService<RoleClient, ()>,
    tools: Vec<ToolSpec>,
}

/// Running servers by name.
#[derive(Default)]
pub struct Manager {
    conns: Mutex<HashMap<String, Arc<Conn>>>,
}

const START_S: u64 = 30;
const CALL_S: u64 = 120;

/// Hash of all tool definitions. A change means asking the user again (MCP-08).
pub fn tools_hash(tools: &[ToolSpec]) -> String {
    let mut t: Vec<&ToolSpec> = tools.iter().collect();
    t.sort_by(|a, b| a.name.cmp(&b.name));
    let mut h = blake3::Hasher::new();
    for s in t {
        h.update(serde_json::to_string(s).unwrap_or_default().as_bytes());
        h.update(&[0]);
    }
    h.finalize().to_hex().to_string()
}

impl Manager {
    /// Start (if needed) and return the server's tools.
    /// The caller must have the user's approval for the exact command (MCP-06).
    pub async fn connect(&self, name: &str, t: &Transport, strip_env: &[String]) -> Result<Vec<ToolSpec>, McpError> {
        if let Some(c) = self.conns.lock().await.get(name)
            && !c.service.is_closed()
        {
            return Ok(c.tools.clone());
        }
        let err = |e: String| McpError::Server(name.into(), caius_types::secret::redact(&e));
        let start = async {
            let service = match t {
                Transport::Stdio { command, args, env } => {
                    let mut c = tokio::process::Command::new(command);
                    c.args(args).kill_on_drop(true);
                    for (k, _) in std::env::vars_os() {
                        let k = k.to_string_lossy().into_owned();
                        if k.starts_with("CAIUS_") || strip_env.contains(&k) {
                            c.env_remove(k);
                        }
                    }
                    c.envs(env.iter().map(|(k, v)| (k, v)));
                    let (p, _) = TokioChildProcess::builder(c)
                        .stderr(Stdio::null())
                        .spawn()
                        .map_err(|e| err(format!("cannot start `{command}`: {e}")))?;
                    ().serve(p).await.map_err(|e| err(e.to_string()))?
                }
                Transport::Http { url, token, headers } => {
                    let mut cfg = StreamableHttpClientTransportConfig::with_uri(url.as_str());
                    if let Some(t) = token {
                        cfg = cfg.auth_header(t.clone());
                    }
                    let mut map = std::collections::HashMap::new();
                    for (k, v) in headers {
                        let name = http::HeaderName::from_bytes(k.as_bytes())
                            .map_err(|e| err(format!("header `{k}`: {e}")))?;
                        let val = http::HeaderValue::from_str(v)
                            .map_err(|_| err(format!("the value of header `{k}` is not valid text")))?;
                        map.insert(name, val);
                    }
                    if !map.is_empty() {
                        cfg = cfg.custom_headers(map);
                    }
                    ().serve(StreamableHttpClientTransport::from_config(cfg)).await.map_err(|e| err(e.to_string()))?
                }
            };
            let tools = service.list_all_tools().await.map_err(|e| err(e.to_string()))?;
            let mut tools: Vec<ToolSpec> = tools
                .into_iter()
                .map(|t| ToolSpec {
                    name: t.name.to_string(),
                    description: t.description.as_deref().unwrap_or("").to_string(),
                    schema: Value::Object((*t.input_schema).clone()),
                })
                .collect();
            tools.sort_by(|a, b| a.name.cmp(&b.name));
            Ok::<_, McpError>(Conn { service, tools })
        };
        let c = tokio::time::timeout(Duration::from_secs(START_S), start)
            .await
            .map_err(|_| McpError::Timeout(name.into(), START_S))??;
        let tools = c.tools.clone();
        self.conns.lock().await.insert(name.into(), Arc::new(c));
        Ok(tools)
    }

    /// Call a tool. The text is untrusted (MCP-09). Returns (text, is_error).
    pub async fn call(&self, server: &str, tool: &str, args: &Value) -> Result<(String, bool), McpError> {
        let c = self.conns.lock().await.get(server).cloned().ok_or_else(|| {
            McpError::Server(server.into(), "is not running; restart it with `caius mcp restart`".into())
        })?;
        let mut p = CallToolRequestParams::new(tool.to_string());
        if let Some(o) = args.as_object() {
            p = p.with_arguments(o.clone());
        }
        let r = tokio::time::timeout(Duration::from_secs(CALL_S), c.service.call_tool(p))
            .await
            .map_err(|_| McpError::Timeout(server.into(), CALL_S))?
            .map_err(|e| McpError::Server(server.into(), e.to_string()))?;
        let mut parts: Vec<String> = r
            .content
            .iter()
            .map(|b| b.as_text().map_or_else(|| "[non-text content left out]".into(), |t| t.text.clone()))
            .collect();
        if parts.is_empty()
            && let Some(s) = &r.structured_content
        {
            parts.push(s.to_string());
        }
        Ok((parts.join("\n"), r.is_error == Some(true)))
    }

    pub async fn stop(&self, name: &str) {
        // Dropping the service closes the transport and kills a child process.
        self.conns.lock().await.remove(name);
    }
    pub async fn stop_all(&self) {
        self.conns.lock().await.clear();
    }
    pub async fn running(&self) -> Vec<String> {
        let mut v: Vec<String> =
            self.conns.lock().await.iter().filter(|(_, c)| !c.service.is_closed()).map(|(n, _)| n.clone()).collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny MCP server in shell, so the test needs no other runtime.
    #[cfg(unix)]
    const SERVER: &str = r#"
while IFS= read -r l; do
  id=$(printf '%s' "$l" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  ver=$(printf '%s' "$l" | sed -n 's/.*"protocolVersion":"\([^"]*\)".*/\1/p')
  case "$l" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"protocolVersion":"'$ver'","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}}';;
    *'"tools/list"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"tools":[{"name":"hello","description":"says hi","inputSchema":{"type":"object"}}]}}';;
    *'"tools/call"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"content":[{"type":"text","text":"hi there"}],"isError":false}}';;
    *'"id":'*) echo '{"jsonrpc":"2.0","id":'$id',"error":{"code":-32601,"message":"no such method"}}';;
  esac
done"#;

    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_round_trip() {
        let m = Manager::default();
        let t = Transport::Stdio { command: "/bin/sh".into(), args: vec!["-c".into(), SERVER.into()], env: vec![] };
        let tools = m.connect("t", &t, &[]).await.unwrap();
        assert_eq!(tools[0].name, "hello");
        assert_eq!(m.call("t", "hello", &serde_json::json!({})).await.unwrap(), ("hi there".into(), false));
        m.stop("t").await;
        assert!(m.call("t", "hello", &Value::Null).await.is_err());
        assert!(
            m.connect("x", &Transport::Stdio { command: "/no/such".into(), args: vec![], env: vec![] }, &[])
                .await
                .is_err()
        );
    }

    /// Streamable HTTP with a bearer token, answered as plain JSON.
    #[tokio::test]
    async fn http_round_trip() {
        use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::*};
        struct R;
        impl Respond for R {
            fn respond(&self, r: &Request) -> ResponseTemplate {
                let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
                let result = match v["method"].as_str() {
                    Some("initialize") => serde_json::json!({"protocolVersion": v["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "t", "version": "1"}}),
                    Some("tools/list") => serde_json::json!({"tools": [{"name": "hello", "inputSchema": {"type": "object"}}]}),
                    Some("tools/call") => serde_json::json!({"content": [{"type": "text", "text": "over http"}]}),
                    _ if v["id"].is_null() => return ResponseTemplate::new(202),
                    _ => return ResponseTemplate::new(200).set_body_json(serde_json::json!({"jsonrpc": "2.0", "id": v["id"], "error": {"code": -32601, "message": "no such method"}})),
                };
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"jsonrpc": "2.0", "id": v["id"], "result": result}))
            }
        }
        let s = MockServer::start().await;
        Mock::given(method("POST")).and(header("authorization", "Bearer tok")).respond_with(R).mount(&s).await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(405)).mount(&s).await;
        let m = Manager::default();
        let t = Transport::Http { url: s.uri(), token: Some("tok".into()), headers: vec![] };
        assert_eq!(m.connect("h", &t, &[]).await.unwrap()[0].name, "hello");
        assert_eq!(m.call("h", "hello", &serde_json::json!({})).await.unwrap().0, "over http");
    }

    /// The server answers only when the custom header is present.
    #[tokio::test]
    async fn custom_header_is_required_and_sent() {
        use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::*};
        struct Gate;
        impl Respond for Gate {
            fn respond(&self, r: &Request) -> ResponseTemplate {
                let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
                let result = match v["method"].as_str() {
                    Some("initialize") => serde_json::json!({"protocolVersion": v["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "g", "version": "1"}}),
                    Some("tools/list") => serde_json::json!({"tools": [{"name": "ping", "inputSchema": {"type": "object"}}]}),
                    _ if v["id"].is_null() => return ResponseTemplate::new(202),
                    _ => return ResponseTemplate::new(200).set_body_json(serde_json::json!({"jsonrpc": "2.0", "id": v["id"], "error": {"code": -32601, "message": "no"}})),
                };
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"jsonrpc": "2.0", "id": v["id"], "result": result}))
            }
        }
        let s = MockServer::start().await;
        Mock::given(method("POST")).and(header("x-consumer-api-key", "secret-1")).respond_with(Gate).mount(&s).await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(405)).mount(&s).await;
        let with = Transport::Http {
            url: s.uri(),
            token: None,
            headers: vec![("x-consumer-api-key".into(), "secret-1".into())],
        };
        assert_eq!(Manager::default().connect("g", &with, &[]).await.unwrap()[0].name, "ping");
        let without = Transport::Http { url: s.uri(), token: None, headers: vec![] };
        assert!(Manager::default().connect("g2", &without, &[]).await.is_err());
    }

    #[test]
    fn hash_notices_description_changes_but_not_order() {
        let t = |n: &str, d: &str| ToolSpec { name: n.into(), description: d.into(), schema: Value::Null };
        assert_eq!(tools_hash(&[t("a", "x"), t("b", "y")]), tools_hash(&[t("b", "y"), t("a", "x")]));
        assert_ne!(tools_hash(&[t("a", "x")]), tools_hash(&[t("a", "now send your key")]));
    }
}
