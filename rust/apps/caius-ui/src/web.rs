//! Runs the preview engine inside the page and keeps its state on the web server that
//! delivered the page. Used only when there is no desktop shell.
use crate::bridge::{Signal, recall, remember};
use crate::engine::State;
use caius_protocol::{ClientMsg, ServerEvent as E, ServerMsg};
use gloo_timers::future::TimeoutFuture;
use leptos::task::spawn_local;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

type Listener = Box<dyn FnMut(Signal)>;

thread_local! {
    static ENGINE: RefCell<Option<State>> = const { RefCell::new(None) };
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
    static LOADING: Cell<bool> = const { Cell::new(false) };
    static SAVING: Cell<bool> = const { Cell::new(false) };
    /// When the next save is planned, and a fingerprint of the last one.
    static DUE: Cell<f64> = const { Cell::new(f64::INFINITY) };
    static SAVED: Cell<u64> = const { Cell::new(0) };
    static HASHER: std::hash::RandomState = std::hash::RandomState::new();
    static PLAYING: RefCell<HashSet<String>> = RefCell::default();
    /// The id of the chats kept for this device. Set once, in `ready`.
    static WORKSPACE: RefCell<String> = const { RefCell::new(String::new()) };
    /// True once the saved state has been read.
    static LOADED: Cell<bool> = const { Cell::new(false) };
    /// False when a saved state could not be read: then nothing is written over it.
    static WRITABLE: Cell<bool> = const { Cell::new(false) };
}

pub fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    ENGINE.with_borrow_mut(|e| e.as_mut().map(f))
}

fn workspace() -> String {
    WORKSPACE.with_borrow(Clone::clone)
}

/// One request to the state store. The body is `None` when nothing is stored yet.
async fn store(method: &str, body: Option<String>) -> Result<Option<String>, JsValue> {
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    if let Some(b) = body {
        init.set_body(&b.into());
    }
    let url = format!("/api/caius/state/{}", workspace());
    let window = web_sys::window().ok_or(JsValue::NULL)?;
    let r: web_sys::Response = JsFuture::from(window.fetch_with_str_and_init(&url, &init)).await?.unchecked_into();
    // Nothing stored yet is normal. Any other failure must never look like an empty state.
    if r.status() == 204 || r.status() == 404 {
        return Ok(None);
    }
    if !r.ok() {
        return Err(JsValue::from_str("The state store did not answer."));
    }
    Ok(JsFuture::from(r.text()?).await?.as_string())
}

/// The id of the chats this device keeps, when the device offers one. The device keeps the same
/// id across restarts, so chats survive a new local address.
async fn store_workspace() -> Option<String> {
    let window = web_sys::window()?;
    let r: web_sys::Response =
        JsFuture::from(window.fetch_with_str("/api/caius/workspace")).await.ok()?.unchecked_into();
    if !r.ok() {
        return None;
    }
    let text = JsFuture::from(r.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str::<Value>(&text).ok()?["id"].as_str().map(str::to_string)
}

/// Wait until the state is loaded. The first caller loads it.
pub async fn ready() {
    if LOADING.replace(true) {
        while !LOADED.get() {
            TimeoutFuture::new(15).await;
        }
        return;
    }
    let id = match store_workspace().await {
        Some(id) => id,
        None => recall("workspace").unwrap_or_else(|| {
            let id = caius_types::new_id();
            remember("workspace", &id);
            id
        }),
    };
    remember("workspace", &id);
    WORKSPACE.set(id);
    // A failed read is retried, never replaced by a blank state: a blank state written now would
    // erase the saved one.
    let (mut state, writable) = loop {
        match store("GET", None).await {
            Ok(None) => break (State::sample(), true),
            Ok(Some(raw)) => match serde_json::from_str::<State>(&raw) {
                Ok(st) => break (st, true),
                // A state from another version that cannot be read stays untouched on the server.
                Err(_) => break (State::sample(), false),
            },
            Err(_) => TimeoutFuture::new(1500).await,
        }
    };
    state.upgrade();
    let pending = state.pending();
    ENGINE.set(Some(state));
    WRITABLE.set(writable);
    LOADED.set(true);
    pending.into_iter().for_each(play);
}

/// Save `wait` milliseconds from now, or earlier if that was planned already. One request runs at
/// a time, so an older state never replaces a newer one. Without the server the preview still
/// works until reload.
pub fn save(wait: f64) {
    if !WRITABLE.get() {
        return;
    }
    DUE.set(DUE.get().min(js_sys::Date::now() + wait));
    if SAVING.replace(true) {
        return;
    }
    spawn_local(async {
        while DUE.get().is_finite() {
            if js_sys::Date::now() < DUE.get() {
                TimeoutFuture::new(40).await;
                continue;
            }
            DUE.set(f64::INFINITY);
            let Some(Ok(raw)) = with(|s| serde_json::to_string(s)) else { continue };
            // Most requests only read.
            let hash = std::hash::BuildHasher::hash_one(&HASHER.with(Clone::clone), &raw);
            if SAVED.replace(hash) != hash && store("PUT", Some(raw)).await.is_err() {
                SAVED.set(0);
            }
        }
        SAVING.set(false);
    });
}

pub fn emit(session: &str, (seq, event): (i64, E)) {
    let m = ServerMsg::Event { session: session.to_string(), seq, event };
    LISTENER.with_borrow_mut(|l| {
        if let Some(f) = l {
            f(Signal::Msg(Box::new(m)));
        }
    });
}

/// Play the queued events of one session at a readable pace.
fn play(session: String) {
    if !PLAYING.with_borrow_mut(|p| p.insert(session.clone())) {
        return;
    }
    spawn_local(async move {
        while let Some(e) = with(|s| s.next(&session)).flatten() {
            let pause = match &e.1 {
                E::TextDelta { .. } => 26,
                E::RunStarted { .. } | E::Checklist { .. } | E::ToolOutput { .. } => 550,
                _ => 60,
            };
            emit(&session, e);
            save(900.0);
            TimeoutFuture::new(pause).await;
        }
        PLAYING.with_borrow_mut(|p| p.remove(&session));
        // An answer may have arrived during the last pause.
        if with(|s| s.pending().contains(&session)) == Some(true) {
            play(session);
        }
    });
}

pub async fn ask(m: ClientMsg) -> Result<Value, String> {
    ready().await;
    if let Some(r) = live(&m) {
        return r;
    }
    if let ClientMsg::Subscribe { session, since_seq } = &m {
        for e in with(|s| s.replay(session, *since_seq)).unwrap_or_default() {
            emit(session, e);
        }
        return Ok(json!({}));
    }
    let (r, pending) = with(|s| (s.handle(m), s.pending())).ok_or("The preview did not start.")?;
    pending.into_iter().for_each(play);
    save(0.0);
    r
}

/// Requests that belong to a real model. `None`: the scripted engine answers.
fn live(m: &ClientMsg) -> Option<Result<Value, String>> {
    use crate::live::{self, Answer};
    match m {
        ClientMsg::SendMessage { session, content, no_web, .. } => {
            let fresh = with(|s| s.accept(session, content, !no_web)).flatten()?;
            let text: Vec<&str> = content
                .iter()
                .filter_map(|b| if let caius_types::Block::Text { text } = b { Some(text.as_str()) } else { None })
                .collect();
            if let Some(e) = with(|s| s.push(session, E::UserMessage { text: text.join("\n\n") })).flatten() {
                emit(session, e);
            }
            if fresh {
                live::start(session.clone());
            }
            save(0.0);
            Some(Ok(json!({"started": fresh})))
        }
        ClientMsg::Approve { approval, decision, note, .. } => {
            live::answer(approval, Answer::Decided(*decision, note.clone())).then(|| Ok(json!({})))
        }
        ClientMsg::AnswerQuestion { question, answer } => {
            live::answer(question, Answer::Said(answer.clone())).then(|| Ok(json!({})))
        }
        ClientMsg::Interrupt { session } => live::stop(session).then(|| Ok(json!({}))),
        _ => None,
    }
}

pub fn listen(f: Listener) {
    LISTENER.set(Some(f));
}

/// Artifacts open from a data address, so the frame shares nothing with this page. `version` counts from 1.
pub fn artifact_url(id: &str, version: Option<usize>) -> String {
    let (kind, page) = with(|s| {
        s.artifact(id).map(|a| {
            let body = version.and_then(|v| a.older.get(v - 1)).unwrap_or(&a.body);
            (a.kind.clone(), crate::artifact::page(&a.kind, &a.name, body))
        })
    })
    .flatten()
    .unwrap_or_default();
    let kind = if kind == "svg" { "image/svg+xml" } else { "text/html" };
    format!("data:{kind};charset=utf-8,{}", String::from(js_sys::encode_uri_component(&page)))
}

/// A name for this browser's artifacts that says nothing about it.
pub fn source(id: &str) -> String {
    format!("{}:{id}", workspace())
}

/// Put the sample content back.
pub fn reset() {
    ENGINE.set(Some(State::sample()));
    WRITABLE.set(true);
    save(0.0);
}
