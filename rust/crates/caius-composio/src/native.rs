//! Requests straight to Composio, for the desktop daemon and the Android app.
use crate::{BASE, Error, Http, Reply, Result};
use async_trait::async_trait;
use serde_json::Value;
use std::time::Duration;

pub struct Native {
    client: reqwest::Client,
    base: String,
    key: String,
}

impl Native {
    pub fn new(key: String) -> Result<Native> {
        Native::at(BASE, key)
    }

    /// Another address, for a mock. The key is sent only over https or to this computer.
    pub fn at(base: &str, key: String) -> Result<Native> {
        let base = base.trim_end_matches('/').to_string();
        if !base.starts_with("https://") && !base.starts_with("http://127.0.0.1:") {
            return Err(Error::Network("refusing to send the key over plain http".into()));
        }
        if key.trim().is_empty() {
            return Err(Error::NoKey);
        }
        // A redirect could carry the key to another host.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| Error::Network(e.to_string()))?;
        Ok(Native { client, base, key: key.trim().to_string() })
    }
}

#[async_trait]
impl Http for Native {
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Reply> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| Error::Network(e.to_string()))?;
        let mut r = self.client.request(method, format!("{}/api/v3.1{path}", self.base)).header("x-api-key", &self.key);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let net = |e: reqwest::Error| Error::Network(e.without_url().to_string());
        let r = r.send().await.map_err(net)?;
        let status = r.status().as_u16();
        let raw = r.bytes().await.map_err(net)?;
        Ok(Reply { status, body: serde_json::from_slice(&raw).unwrap_or(Value::Null) })
    }
}
