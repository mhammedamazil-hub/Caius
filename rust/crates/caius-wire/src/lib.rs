//! How to speak to each kind of model API: addresses, headers, request bodies and streamed
//! answers. Pure functions, so the web server, the page and the tests share them.
#![forbid(unsafe_code)]

use caius_types::{Block, Role, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    OpenaiChat,
    OpenaiResponses,
    Anthropic,
    AzureChat,
    AzureResponses,
    Gemini,
}

impl Format {
    pub const ALL: [Format; 6] = [
        Format::OpenaiChat,
        Format::OpenaiResponses,
        Format::Anthropic,
        Format::AzureChat,
        Format::AzureResponses,
        Format::Gemini,
    ];
    /// (maker, API)
    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Format::OpenaiChat => ("OpenAI", "Chat Completions"),
            Format::OpenaiResponses => ("OpenAI", "Responses"),
            Format::Anthropic => ("Anthropic", "Messages"),
            Format::AzureChat => ("Azure OpenAI", "Chat Completions"),
            Format::AzureResponses => ("Azure OpenAI", "Responses"),
            Format::Gemini => ("Google", "Gemini Native"),
        }
    }
    /// An address to show as an example.
    pub fn example(self) -> &'static str {
        match self {
            Format::OpenaiChat | Format::OpenaiResponses => "https://api.example.com/v1",
            Format::Anthropic => "https://api.anthropic.com/v1",
            Format::AzureChat | Format::AzureResponses => "https://NAME.openai.azure.com/openai/v1",
            Format::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        }
    }
}

/// The provider a key belongs to: (name, format, address). `None` when the key does not say, so
/// that a key is never tried at a company it was not made for.
pub fn detect(key: &str) -> Option<(&'static str, Format, &'static str)> {
    use Format::*;
    let k = key.trim();
    let known: [(&str, &str, Format, &str); 13] = [
        ("sk-ant-", "Anthropic", Anthropic, "https://api.anthropic.com/v1"),
        ("sk-or-", "OpenRouter", OpenaiChat, "https://openrouter.ai/api/v1"),
        ("sk-proj-", "OpenAI", OpenaiResponses, "https://api.openai.com/v1"),
        ("sk-svcacct-", "OpenAI", OpenaiResponses, "https://api.openai.com/v1"),
        ("AIza", "Google Gemini", Gemini, "https://generativelanguage.googleapis.com/v1beta"),
        ("gsk_", "Groq", OpenaiChat, "https://api.groq.com/openai/v1"),
        ("xai-", "xAI", OpenaiChat, "https://api.x.ai/v1"),
        ("pplx-", "Perplexity", OpenaiChat, "https://api.perplexity.ai"),
        ("nvapi-", "NVIDIA", OpenaiChat, "https://integrate.api.nvidia.com/v1"),
        ("hf_", "Hugging Face", OpenaiChat, "https://router.huggingface.co/v1"),
        ("csk-", "Cerebras", OpenaiChat, "https://api.cerebras.ai/v1"),
        ("fw_", "Fireworks", OpenaiChat, "https://api.fireworks.ai/inference/v1"),
        ("tgp_v1_", "Together", OpenaiChat, "https://api.together.xyz/v1"),
    ];
    if let Some((_, name, f, url)) = known.iter().find(|x| k.starts_with(x.0)) {
        return Some((name, *f, url));
    }
    // Older OpenAI keys carry this mark in the middle.
    k.contains("T3BlbkFJ").then_some(("OpenAI", OpenaiResponses, "https://api.openai.com/v1"))
}

/// The address without a trailing slash, completed where people usually shorten it.
pub fn tidy(f: Format, base: &str) -> String {
    let b = base.trim().trim_end_matches('/');
    let b = ["/chat/completions", "/responses", "/messages"].iter().find_map(|s| b.strip_suffix(s)).unwrap_or(b);
    let path = b.split_once("://").map_or("", |x| x.1).split_once('/').map_or("", |x| x.1);
    match f {
        Format::Anthropic if path.is_empty() => format!("{b}/v1"),
        Format::AzureChat | Format::AzureResponses if path.is_empty() => format!("{b}/openai/v1"),
        Format::Gemini if path.is_empty() => format!("{b}/v1beta"),
        _ => b.to_string(),
    }
}

pub fn run_url(f: Format, base: &str, model: &str) -> String {
    let b = tidy(f, base);
    let old_azure = if b.contains("/openai/deployments/") { "?api-version=2024-10-21" } else { "" };
    match f {
        Format::OpenaiChat => format!("{b}/chat/completions"),
        Format::OpenaiResponses => format!("{b}/responses"),
        Format::Anthropic => format!("{b}/messages"),
        Format::AzureChat => format!("{b}/chat/completions{old_azure}"),
        Format::AzureResponses => format!("{b}/responses"),
        Format::Gemini => format!("{b}/models/{}:streamGenerateContent?alt=sse", model.trim_start_matches("models/")),
    }
}

pub fn models_url(f: Format, base: &str) -> String {
    let b = tidy(f, base);
    match f {
        Format::Anthropic => format!("{b}/models?limit=100"),
        Format::Gemini => format!("{b}/models?pageSize=200"),
        _ => format!("{b}/models"),
    }
}

/// Where to test a key at providers that show their models to everybody.
pub fn proof_url(base: &str) -> Option<&'static str> {
    let host = base.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
    match host {
        "openrouter.ai" => Some("https://openrouter.ai/api/v1/key"),
        "router.huggingface.co" => Some("https://huggingface.co/api/whoami-v2"),
        _ => None,
    }
}

pub fn headers(f: Format, key: &str) -> Vec<(&'static str, String)> {
    let mut h = vec![("content-type", "application/json".to_string())];
    if f == Format::Anthropic {
        h.push(("anthropic-version", "2023-06-01".into()));
    }
    if !key.is_empty() {
        h.push(match f {
            Format::OpenaiChat | Format::OpenaiResponses => ("authorization", format!("Bearer {key}")),
            Format::Anthropic => ("x-api-key", key.into()),
            Format::AzureChat | Format::AzureResponses => ("api-key", key.into()),
            Format::Gemini => ("x-goog-api-key", key.into()),
        });
    }
    h
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    /// Tokens the model can read, when the provider says so.
    #[serde(default)]
    pub context: u32,
    #[serde(default)]
    pub thinks: bool,
    #[serde(default)]
    pub on: bool,
}

/// Names that belong to other jobs than writing text.
fn talks(id: &str) -> bool {
    let id = id.to_lowercase();
    ![
        "embed",
        "whisper",
        "tts",
        "dall-e",
        "moderation",
        "image",
        "imagen",
        "veo",
        "transcribe",
        "realtime",
        "audio",
        "rerank",
        "guard",
        "sora",
        "babbage",
        "davinci",
        "clip",
        "aqa",
        "lyria",
        "speech",
        "ocr",
    ]
    .iter()
    .any(|w| id.contains(w))
}

/// Read a provider's list, newest first where it tells dates.
pub fn models(f: Format, v: &Value) -> Vec<Model> {
    let list = [&v["data"], &v["models"], v].into_iter().find_map(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<(i64, Model)> = vec![];
    for m in list {
        let id = m["id"].as_str().or(m["name"].as_str()).or(m["model"].as_str()).unwrap_or("");
        let id = id.trim_start_matches("models/");
        let writes = m["supportedGenerationMethods"]
            .as_array()
            .is_none_or(|a| f != Format::Gemini || a.iter().any(|x| x == "generateContent"));
        if id.is_empty() || !writes || !talks(id) {
            continue;
        }
        let context = ["context_length", "context_window", "max_input_tokens", "inputTokenLimit", "max_context_length"]
            .iter()
            .find_map(|k| m[k].as_u64())
            .unwrap_or(0) as u32;
        let params = |w: &str| m["supported_parameters"].as_array().is_some_and(|a| a.iter().any(|x| x == w));
        let thinks = m["thinking"] == true
            || params("reasoning")
            || m["capabilities"]["thinking"]["supported"] == true
            || m["capabilities"]["effort"]["supported"] == true;
        let age = m["created"].as_i64().unwrap_or_else(|| {
            // "2026-05-01T..." sorts as a number once its marks are gone.
            let d: String =
                m["created_at"].as_str().unwrap_or("").chars().filter(char::is_ascii_digit).take(8).collect();
            d.parse().unwrap_or(0)
        });
        if !out.iter().any(|x| x.1.id == id) {
            out.push((age, Model { id: id.into(), context, thinks, on: false }));
        }
    }
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    out.into_iter().map(|x| x.1).collect()
}

/// Everything one request needs.
pub struct Ask<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub turns: &'a [(Role, Vec<Block>)],
    pub tools: &'a [ToolSpec],
    pub max_tokens: u32,
}

/// Gemini wants the signature of a call back with it. It travels behind this mark in the id.
const SIGN: &str = "#sig:";

fn say(b: &Block) -> Option<&str> {
    match b {
        Block::Text { text } | Block::Context { text } | Block::Summary { text, .. } => {
            Some(text.as_str()).filter(|t| !t.trim().is_empty())
        }
        _ => None,
    }
}

fn joined(blocks: &[Block]) -> String {
    blocks.iter().filter_map(say).collect::<Vec<_>>().join("\n\n")
}

pub fn body(f: Format, a: &Ask) -> Value {
    match f {
        Format::OpenaiChat | Format::AzureChat => chat(a),
        Format::OpenaiResponses | Format::AzureResponses => responses(a),
        Format::Anthropic => anthropic(a),
        Format::Gemini => gemini(a),
    }
}

fn chat(a: &Ask) -> Value {
    let mut msgs = vec![json!({"role": "system", "content": a.system})];
    for (role, blocks) in a.turns {
        for b in blocks {
            if let Block::ToolResult { id, content, .. } = b {
                msgs.push(json!({"role": "tool", "tool_call_id": id, "content": content}));
            }
        }
        let text = joined(blocks);
        if *role == Role::Assistant {
            let calls: Vec<Value> = blocks
                .iter()
                .filter_map(|b| match b {
                    Block::ToolUse { id, name, input } => Some(
                        json!({"id": id, "type": "function", "function": {"name": name, "arguments": input.to_string()}}),
                    ),
                    _ => None,
                })
                .collect();
            if text.is_empty() && calls.is_empty() {
                continue;
            }
            let mut m = json!({"role": "assistant", "content": text});
            if !calls.is_empty() {
                m["tool_calls"] = calls.into();
            }
            msgs.push(m);
            continue;
        }
        let mut parts: Vec<Value> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Image { media_type, data } => {
                    Some(json!({"type": "image_url", "image_url": {"url": format!("data:{media_type};base64,{data}")}}))
                }
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            if !text.is_empty() {
                msgs.push(json!({"role": "user", "content": text}));
            }
        } else {
            parts.insert(0, json!({"type": "text", "text": text}));
            msgs.push(json!({"role": "user", "content": parts}));
        }
    }
    let mut out =
        json!({"model": a.model, "messages": msgs, "stream": true, "stream_options": {"include_usage": true}});
    if !a.tools.is_empty() {
        out["tools"] = a
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
            .collect();
    }
    out
}

fn responses(a: &Ask) -> Value {
    let mut input = vec![];
    for (role, blocks) in a.turns {
        let mine = *role == Role::Assistant;
        let kind = if mine { "output_text" } else { "input_text" };
        let mut parts = vec![];
        for b in blocks {
            match b {
                Block::Image { media_type, data } => {
                    parts.push(json!({"type": "input_image", "image_url": format!("data:{media_type};base64,{data}")}))
                }
                Block::ToolResult { id, content, .. } => {
                    input.push(json!({"type": "function_call_output", "call_id": id, "output": content}))
                }
                b => parts.extend(say(b).map(|t| json!({"type": kind, "text": t}))),
            }
        }
        if !parts.is_empty() {
            input.push(json!({"role": if mine { "assistant" } else { "user" }, "content": parts}));
        }
        for b in blocks {
            if let Block::ToolUse { id, name, input: args } = b {
                input
                    .push(json!({"type": "function_call", "call_id": id, "name": name, "arguments": args.to_string()}));
            }
        }
    }
    let mut out = json!({"model": a.model, "instructions": a.system, "input": input, "stream": true, "store": false});
    if !a.tools.is_empty() {
        out["tools"] = a
            .tools
            .iter()
            .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.schema, "strict": false}))
            .collect();
    }
    out
}

fn anthropic(a: &Ask) -> Value {
    let mut msgs: Vec<(&str, Vec<Value>)> = vec![];
    for (role, blocks) in a.turns {
        let role = if *role == Role::Assistant { "assistant" } else { "user" };
        let content: Vec<Value> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Image { media_type, data } => {
                    Some(json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}}))
                }
                Block::ToolUse { id, name, input } => {
                    Some(json!({"type": "tool_use", "id": id, "name": name, "input": input}))
                }
                Block::ToolResult { id, content, is_error } => {
                    Some(json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error}))
                }
                b => say(b).map(|t| json!({"type": "text", "text": t})),
            })
            .collect();
        if content.is_empty() {
            continue;
        }
        match msgs.last_mut() {
            Some((r, c)) if *r == role => c.extend(content),
            _ => msgs.push((role, content)),
        }
    }
    let mut out = json!({
        "model": a.model, "max_tokens": a.max_tokens, "stream": true,
        "system": [{"type": "text", "text": a.system, "cache_control": {"type": "ephemeral"}}],
        "messages": msgs.into_iter().map(|(r, c)| json!({"role": r, "content": c})).collect::<Vec<_>>(),
    });
    if !a.tools.is_empty() {
        out["tools"] = a
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
            .collect();
    }
    out
}

fn gemini(a: &Ask) -> Value {
    let names: HashMap<&str, &str> = a
        .turns
        .iter()
        .flat_map(|t| &t.1)
        .filter_map(|b| if let Block::ToolUse { id, name, .. } = b { Some((id.as_str(), name.as_str())) } else { None })
        .collect();
    let mut contents: Vec<(&str, Vec<Value>)> = vec![];
    for (role, blocks) in a.turns {
        let role = if *role == Role::Assistant { "model" } else { "user" };
        let parts: Vec<Value> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Image { media_type, data } => {
                    Some(json!({"inlineData": {"mimeType": media_type, "data": data}}))
                }
                Block::ToolUse { id, name, input } => {
                    let mut p = json!({"functionCall": {"name": name, "args": input}});
                    if let Some((_, s)) = id.split_once(SIGN) {
                        p["thoughtSignature"] = s.into();
                    }
                    Some(p)
                }
                Block::ToolResult { id, content, .. } => Some(json!({"functionResponse": {
                    "name": names.get(id.as_str()).unwrap_or(&"tool"), "response": {"result": content}
                }})),
                b => say(b).map(|t| json!({"text": t})),
            })
            .collect();
        if parts.is_empty() {
            continue;
        }
        match contents.last_mut() {
            Some((r, c)) if *r == role => c.extend(parts),
            _ => contents.push((role, parts)),
        }
    }
    let mut out = json!({
        "systemInstruction": {"parts": [{"text": a.system}]},
        "contents": contents.into_iter().map(|(r, p)| json!({"role": r, "parts": p})).collect::<Vec<_>>(),
    });
    if !a.tools.is_empty() {
        let f: Vec<Value> = a
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parametersJsonSchema": t.schema}))
            .collect();
        out["tools"] = json!([{"functionDeclarations": f}]);
    }
    out
}

/// A piece of a streamed answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Thinking(String),
    Call {
        id: String,
        name: String,
        input: Value,
    },
    /// (read, written) tokens
    Usage(u64, u64),
    Failed(String),
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

/// Turns the bytes of a streamed answer into pieces, whatever way they are cut.
pub struct Reader {
    format: Format,
    rest: Vec<u8>,
    calls: Vec<Call>,
    made: usize,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// The words of an error answer, wherever a provider puts them.
pub fn trouble(v: &Value) -> Option<String> {
    let v = v.as_array().and_then(|a| a.first()).unwrap_or(v);
    let e = &v["error"];
    [&e["message"], e, &v["message"], &v["detail"], &v["detail"]["message"], &e["metadata"]["raw"]]
        .into_iter()
        .find_map(|x| x.as_str().filter(|s| !s.is_empty()))
        .map(|s| s.chars().take(400).collect())
}

impl Reader {
    pub fn new(format: Format) -> Reader {
        Reader { format, rest: vec![], calls: vec![], made: 0 }
    }
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Piece> {
        self.rest.extend_from_slice(bytes);
        let mut out = vec![];
        // Only whole lines are read, so a character cut in half waits for its other part.
        while let Some(end) = self.rest.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.rest.drain(..=end).collect();
            self.line(&String::from_utf8_lossy(&line), &mut out);
        }
        out
    }
    pub fn finish(mut self) -> Vec<Piece> {
        let mut out = vec![];
        let last = std::mem::take(&mut self.rest);
        self.line(&String::from_utf8_lossy(&last), &mut out);
        self.flush(&mut out);
        out
    }
    fn flush(&mut self, out: &mut Vec<Piece>) {
        for c in std::mem::take(&mut self.calls) {
            if c.name.is_empty() {
                continue;
            }
            self.made += 1;
            let id = if c.id.is_empty() { format!("call_{}", self.made) } else { c.id };
            let input = if c.args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&c.args).unwrap_or_else(|_| json!({"_invalid_json": c.args}))
            };
            out.push(Piece::Call { id, name: c.name, input });
        }
    }
    fn slot(&mut self, i: usize) -> &mut Call {
        while self.calls.len() <= i.min(63) {
            self.calls.push(Call::default());
        }
        &mut self.calls[i.min(63)]
    }
    fn line(&mut self, line: &str, out: &mut Vec<Piece>) {
        let line = line.trim();
        let data = line.strip_prefix("data:").map(str::trim).unwrap_or(if line.starts_with('{') { line } else { "" });
        if data.is_empty() || data == "[DONE]" {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { return };
        if !v["error"].is_null() || v["type"] == "error" {
            return out.push(Piece::Failed(trouble(&v).unwrap_or_else(|| "The provider reported an error.".into())));
        }
        match self.format {
            Format::OpenaiChat | Format::AzureChat => self.chat(&v, out),
            Format::OpenaiResponses | Format::AzureResponses => self.responses(&v, out),
            Format::Anthropic => self.anthropic(&v, out),
            Format::Gemini => self.gemini(&v, out),
        }
    }
    fn chat(&mut self, v: &Value, out: &mut Vec<Piece>) {
        let c = &v["choices"][0];
        let d = if c["delta"].is_object() { &c["delta"] } else { &c["message"] };
        for k in ["reasoning_content", "reasoning"] {
            if let Some(t) = d[k].as_str().filter(|t| !t.is_empty()) {
                out.push(Piece::Thinking(t.into()));
                break;
            }
        }
        if let Some(t) = d["content"].as_str().filter(|t| !t.is_empty()) {
            out.push(Piece::Text(t.into()));
        }
        for (n, t) in d["tool_calls"].as_array().into_iter().flatten().enumerate() {
            let s = self.slot(t["index"].as_u64().map_or(n, |i| i as usize));
            if let Some(i) = t["id"].as_str().filter(|i| !i.is_empty()) {
                s.id = i.into();
            }
            s.name.push_str(t["function"]["name"].as_str().unwrap_or(""));
            match &t["function"]["arguments"] {
                Value::String(a) => s.args.push_str(a),
                a if a.is_object() => s.args = a.to_string(),
                _ => {}
            }
        }
        if v["usage"].is_object() {
            let n = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
            out.push(Piece::Usage(n("prompt_tokens"), n("completion_tokens")));
        }
    }
    fn responses(&mut self, v: &Value, out: &mut Vec<Piece>) {
        match v["type"].as_str().unwrap_or("") {
            "response.output_text.delta" => out.push(Piece::Text(text(&v["delta"]))),
            "response.reasoning_summary_text.delta" => out.push(Piece::Thinking(text(&v["delta"]))),
            "response.output_item.done" if v["item"]["type"] == "function_call" => {
                let i = &v["item"];
                self.calls.push(Call { id: text(&i["call_id"]), name: text(&i["name"]), args: text(&i["arguments"]) });
            }
            "response.completed" | "response.incomplete" => {
                let u = &v["response"]["usage"];
                out.push(Piece::Usage(
                    u["input_tokens"].as_u64().unwrap_or(0),
                    u["output_tokens"].as_u64().unwrap_or(0),
                ));
            }
            "response.failed" => out.push(Piece::Failed(
                trouble(&v["response"]).unwrap_or_else(|| "The provider could not finish the answer.".into()),
            )),
            _ => {}
        }
    }
    fn anthropic(&mut self, v: &Value, out: &mut Vec<Piece>) {
        let i = v["index"].as_u64().unwrap_or(0) as usize;
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                let u = &v["message"]["usage"];
                let n = |k: &str| u[k].as_u64().unwrap_or(0);
                out.push(Piece::Usage(
                    n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"),
                    0,
                ));
            }
            "content_block_start" if v["content_block"]["type"] == "tool_use" => {
                let (id, name) = (text(&v["content_block"]["id"]), text(&v["content_block"]["name"]));
                *self.slot(i) = Call { id, name, args: String::new() };
            }
            "content_block_delta" => match v["delta"]["type"].as_str().unwrap_or("") {
                "text_delta" => out.push(Piece::Text(text(&v["delta"]["text"]))),
                "thinking_delta" => out.push(Piece::Thinking(text(&v["delta"]["thinking"]))),
                "input_json_delta" => self.slot(i).args.push_str(v["delta"]["partial_json"].as_str().unwrap_or("")),
                _ => {}
            },
            "message_delta" => out.push(Piece::Usage(0, v["usage"]["output_tokens"].as_u64().unwrap_or(0))),
            _ => {}
        }
    }
    fn gemini(&mut self, v: &Value, out: &mut Vec<Piece>) {
        for p in v["candidates"][0]["content"]["parts"].as_array().into_iter().flatten() {
            if let Some(t) = p["text"].as_str().filter(|t| !t.is_empty()) {
                out.push(if p["thought"] == true { Piece::Thinking(t.into()) } else { Piece::Text(t.into()) });
            }
            if p["functionCall"].is_object() {
                self.made += 1;
                let sign = p["thoughtSignature"].as_str().map(|s| format!("{SIGN}{s}")).unwrap_or_default();
                out.push(Piece::Call {
                    id: format!("call_{}{sign}", self.made),
                    name: text(&p["functionCall"]["name"]),
                    input: Some(p["functionCall"]["args"].clone())
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({})),
                });
            }
        }
        if v["usageMetadata"].is_object() {
            let n = |k: &str| v["usageMetadata"][k].as_u64().unwrap_or(0);
            out.push(Piece::Usage(n("promptTokenCount"), n("candidatesTokenCount") + n("thoughtsTokenCount")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed a stream in pieces of `n` bytes.
    fn read(f: Format, raw: &str, n: usize) -> Vec<Piece> {
        let mut r = Reader::new(f);
        let mut out: Vec<Piece> = raw.as_bytes().chunks(n).flat_map(|c| r.push(c)).collect();
        out.extend(r.finish());
        out
    }
    fn said(p: &[Piece]) -> String {
        p.iter().filter_map(|p| if let Piece::Text(t) = p { Some(t.as_str()) } else { None }).collect()
    }
    fn call(p: &[Piece]) -> (String, String, Value) {
        p.iter()
            .find_map(|p| {
                if let Piece::Call { id, name, input } = p {
                    Some((id.clone(), name.clone(), input.clone()))
                } else {
                    None
                }
            })
            .expect("a call")
    }

    #[test]
    fn every_format_streams_text_and_calls_however_it_is_cut() {
        let all = [
            (
                Format::OpenaiChat,
                "data: {\"choices\":[{\"delta\":{\"content\":\"Hé\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"llo\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"go\",\"arguments\":\"{\\\"a\\\"\"}}]}}]}\n\ndata: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\":1}\"}}]}}]}\n\ndata: [DONE]\n\n",
            ),
            (
                Format::OpenaiResponses,
                "event: x\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Hé\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"llo\"}\n\ndata: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"c1\",\"name\":\"go\",\"arguments\":\"{\\\"a\\\":1}\"}}\n\n",
            ),
            (
                Format::Anthropic,
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Héllo\"}}\n\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"c1\",\"name\":\"go\",\"input\":{}}}\n\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"a\\\":1}\"}}\n\n",
            ),
        ];
        for (f, raw) in all {
            for n in [1, 7, 4096] {
                let p = read(f, raw, n);
                assert_eq!(said(&p), "Héllo", "{f:?} {n}");
                assert_eq!(call(&p), ("c1".into(), "go".into(), json!({"a": 1})), "{f:?} {n}");
            }
        }
    }

    #[test]
    fn gemini_gets_its_signature_back() {
        let raw = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hi\"},{\"functionCall\":{\"name\":\"go\",\"args\":{\"a\":1}},\"thoughtSignature\":\"S1\"}]}}]}\n\n";
        let (id, name, input) = call(&read(Format::Gemini, raw, 9));
        let turns = [
            (Role::Assistant, vec![Block::ToolUse { id: id.clone(), name, input }]),
            (Role::User, vec![Block::ToolResult { id, content: "ok".into(), is_error: false }]),
        ];
        let b = body(Format::Gemini, &Ask { model: "g", system: "s", turns: &turns, tools: &[], max_tokens: 1 });
        assert_eq!(b["contents"][0]["parts"][0]["thoughtSignature"], "S1");
        assert_eq!(b["contents"][1]["parts"][0]["functionResponse"]["name"], "go");
    }

    #[test]
    fn errors_inside_a_stream_are_reported() {
        for raw in [
            "data: {\"error\":{\"message\":\"no credit\"}}\n",
            "data: {\"type\":\"error\",\"error\":{\"message\":\"no credit\"}}\n",
        ] {
            assert_eq!(read(Format::Anthropic, raw, 5), [Piece::Failed("no credit".into())]);
        }
    }

    #[test]
    fn keys_name_their_maker_or_nobody() {
        assert_eq!(detect("sk-ant-api03-x").unwrap().0, "Anthropic");
        assert_eq!(detect(" AIzaSyX ").unwrap().1, Format::Gemini);
        assert_eq!(detect("sk-abcT3BlbkFJdef").unwrap().0, "OpenAI");
        assert!(detect("sk-0123456789abcdef").is_none(), "several companies use this form");
    }

    #[test]
    fn open_model_lists_prove_no_key() {
        assert!(proof_url("https://openrouter.ai/api/v1").is_some());
        assert!(proof_url("https://openrouter.ai.evil.example/v1").is_none(), "a key goes only to its maker");
    }

    #[test]
    fn short_addresses_are_completed() {
        assert_eq!(
            run_url(Format::Anthropic, "https://api.anthropic.com/", "m"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            run_url(Format::OpenaiChat, "https://a.b/v1/chat/completions", "m"),
            "https://a.b/v1/chat/completions"
        );
        assert_eq!(
            run_url(Format::AzureResponses, "https://n.openai.azure.com", "m"),
            "https://n.openai.azure.com/openai/v1/responses"
        );
        assert_eq!(models_url(Format::Gemini, "https://g.com"), "https://g.com/v1beta/models?pageSize=200");
    }

    #[test]
    fn model_lists_drop_what_does_not_write() {
        let v = json!({"data": [{"id": "old", "created": 1}, {"id": "text-embedding-3", "created": 5}, {"id": "new", "created": 9, "context_length": 128000}]});
        let m = models(Format::OpenaiChat, &v);
        assert_eq!(m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["new", "old"]);
        assert_eq!(m[0].context, 128_000);
    }
}
