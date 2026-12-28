//! Real runs in the browser: the model answers, uses tools, and works until it is done.
//! Every request goes to a provider or an account of the person at this page. Composio tools run
//! with that person's own sign-in, which only the server can read.
use crate::artifact::{Out, Splitter};
use crate::cloud::{self, Cloud, Stream};
use crate::*;
use caius_composio::Effect as Does;
use caius_composio::byoa;
use caius_protocol::{AppPermission as Perm, Decision};
use caius_types::{Block, Risk, Role, StopReason, ToolSpec, clip, new_id, now_ms};
use caius_wire::{self as wire, Ask, Piece, Reader};
use futures::channel::oneshot;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// Rounds of tools in one run. A model that has not finished by then is going in circles.
const ROUNDS: usize = 40;
/// Most of a tool's answer that goes to the model.
const RESULT: usize = 24 * 1024;

pub enum Answer {
    Decided(Decision, Option<String>),
    Said(String),
}

thread_local! {
    /// Cards that wait for the user, by id.
    static WAITING: RefCell<HashMap<String, oneshot::Sender<Answer>>> = RefCell::default();
    static STOPS: RefCell<HashMap<String, web_sys::AbortController>> = RefCell::default();
    /// What the user allowed for the rest of a chat: (chat, what).
    static ALLOWED: RefCell<HashSet<(String, String)>> = RefCell::default();
}

/// Hand an answer to the run that waits for it. False if none does.
pub fn answer(id: &str, a: Answer) -> bool {
    WAITING.with_borrow_mut(|w| w.remove(id)).is_some_and(|s| s.send(a).is_ok())
}

pub fn stop(session: &str) -> bool {
    let s = STOPS.with_borrow_mut(|s| s.remove(session));
    // Cards of this run lose their sender, which ends the wait.
    if let Some(s) = &s {
        s.abort();
        WAITING.with_borrow_mut(HashMap::clear);
    }
    s.is_some()
}

fn tell(session: &str, e: E) {
    if let Some(e) = web::with(|s| s.push(session, e)).flatten() {
        web::emit(session, e);
    }
    web::save(900.0);
}

/// Why a run ended early.
enum End {
    Stopped,
    Failed(String),
}

impl From<String> for End {
    fn from(e: String) -> End {
        End::Failed(e)
    }
}

/// Start working on what the user just wrote.
pub fn start(session: String) {
    let Ok(stop) = web_sys::AbortController::new() else { return };
    STOPS.with_borrow_mut(|s| s.insert(session.clone(), stop.clone()));
    spawn_local(async move {
        let run = new_id();
        tell(&session, E::RunStarted { run: run.clone() });
        let end = work(&session, &run, &stop.signal()).await;
        STOPS.with_borrow_mut(|s| s.remove(&session));
        let (reason, detail) = match end {
            Ok(()) => (StopReason::Done, String::new()),
            Err(_) if stop.signal().aborted() => {
                (StopReason::Interrupted, "Stopped. Nothing after this point was run.".into())
            }
            Err(End::Stopped) => (StopReason::Interrupted, "Stopped.".into()),
            Err(End::Failed(e)) => {
                tell(&session, E::Error { code: "model".into(), message: e.clone(), retryable: true });
                (StopReason::Failed, e)
            }
        };
        tell(&session, E::RunFinished { run, reason, detail });
        web::save(0.0);
        if reason == StopReason::Done {
            remember(&session).await;
        }
    });
}

fn spec(name: &str, description: &str, schema: Value) -> ToolSpec {
    ToolSpec { name: name.into(), description: description.into(), schema }
}

fn own_tools(cowork: bool, web: bool) -> Vec<ToolSpec> {
    let path = json!({"type": "object", "properties": {"path": {"type": "string", "description": "Path inside the working folder"}}, "required": ["path"]});
    let mut t = vec![];
    if web {
        t.push(spec(
            "web_search",
            "Search the web. Returns titles, addresses and text of the best pages.",
            json!({"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}),
        ));
    }
    if cowork {
        t.push(spec(
            "ask_user",
            "Ask the user one question and wait for the answer. Offer 2 to 4 short options if you can.",
            json!({"type": "object", "properties": {"question": {"type": "string"}, "options": {"type": "array", "items": {"type": "string"}}}, "required": ["question"]}),
        ));
        t.push(spec(
            "list_files",
            "List all files of the working folder with their sizes.",
            json!({"type": "object", "properties": {}}),
        ));
        t.push(spec("read_file", "Read a text file of the working folder.", path.clone()));
        t.push(spec(
            "write_file",
            "Create a text file in the working folder, or replace one completely.",
            json!({"type": "object", "properties": {"path": {"type": "string"}, "text": {"type": "string"}}, "required": ["path", "text"]}),
        ));
        t.push(spec("delete_file", "Delete a file of the working folder. The user is always asked.", path));
    }
    t
}

async fn work(session: &str, run: &str, stop: &web_sys::AbortSignal) -> Result<(), End> {
    let cloud = cloud::here().ok_or_else(|| "Caius is still starting.".to_string())?;
    let mut art = 0;
    for _ in 0..ROUNDS {
        let b = web::with(|s| s.brief(session)).flatten().ok_or(End::Stopped)?;
        let p = cloud.provider(&b.provider).ok_or_else(|| {
            "The chosen model is not connected any more. Choose another one below the message box.".to_string()
        })?;
        // The makers' own programs bring their own tools, which stay switched off.
        let plain = p.id.starts_with("link-");
        let mut tools = if plain { vec![] } else { own_tools(b.cowork, b.web) };
        let mut system = b.system.clone();
        let linked = cloud.composio.with_untracked(|c| c.linked);
        if linked && !plain {
            match cloud.tools().await {
                Ok(t) => {
                    tools.extend(t.into_iter().filter(|t| b.cowork || !t.name.contains("REMOTE")));
                    let apps: Vec<String> = cloud.apps.with_untracked(|a| {
                        a.iter()
                            .filter(|a| a["active"] == true)
                            .filter_map(|a| a["slug"].as_str().map(str::to_string))
                            .collect()
                    });
                    let apps = if apps.is_empty() { "none yet".into() } else { apps.join(", ") };
                    system.push_str(&format!("\n\n# Connected apps\nThe user's own Composio account is linked. Connected apps: {apps}. Find the right tool with COMPOSIO_SEARCH_TOOLS, then run it with COMPOSIO_MULTI_EXECUTE_TOOL. If an app is not connected, tell the user to connect it on the Plugins page."));
                }
                Err(e) => {
                    tell(session, E::Notice { text: format!("Connected apps are not available for this answer: {e}") })
                }
            }
        }
        let model = p.models.iter().find(|m| m.id == b.model);
        let ask = Ask { model: &b.model, system: &system, turns: &b.turns, tools: &tools, max_tokens: 16_000 };
        let r = cloud.ask(&p, &b.model, wire::body(p.format, &ask), stop).await?;
        let stream = Stream::of(&r).ok_or_else(|| "The model sent no answer.".to_string())?;
        let (mut reader, mut split) = (Reader::new(p.format), Splitter::new());
        let (mut said, mut calls, mut used) = (String::new(), vec![], (0u64, 0u64));
        let mut writing = String::new();
        let mut show = |o: Vec<Out>| {
            for o in o {
                match o {
                    Out::Text(text) => tell(session, E::TextDelta { run: run.into(), text }),
                    Out::Steps(items) => tell(session, E::Checklist { run: run.into(), items }),
                    Out::Open(title, _) => {
                        art += 1;
                        writing = format!("artifact-{run}-{art}");
                        tell(
                            session,
                            E::ToolStarted {
                                run: run.into(),
                                call: writing.clone(),
                                name: "artifact".into(),
                                summary: format!("Making \u{201c}{title}\u{201d}"),
                            },
                        );
                    }
                    Out::Done(title, kind, body, whole) => {
                        let preview = if whole {
                            format!("{} characters", body.len())
                        } else {
                            "The answer ended before this was complete.".to_string()
                        };
                        let status = if whole { ToolStatus::Ok } else { ToolStatus::Error };
                        tell(session, E::ToolFinished { run: run.into(), call: writing.clone(), status, preview });
                        if let Some((id, version)) = web::with(|s| s.make(session, &title, &kind, body)) {
                            tell(session, E::ArtifactCreated { id, name: title, version });
                        }
                    }
                }
            }
        };
        let mut failed = None;
        let mut take = |pieces: Vec<Piece>, said: &mut String| {
            for piece in pieces {
                match piece {
                    Piece::Text(t) => {
                        said.push_str(&t);
                        show(split.push(&t));
                    }
                    Piece::Call { id, name, input } => calls.push((id, name, input)),
                    Piece::Usage(i, o) => used = (used.0.max(i), used.1.max(o)),
                    Piece::Failed(e) => failed = Some(e),
                    Piece::Thinking(_) => {}
                }
            }
        };
        while let Some(bytes) = stream.next().await? {
            take(reader.push(&bytes), &mut said);
        }
        take(reader.finish(), &mut said);
        show(split.finish());
        let mut blocks = vec![];
        if !said.trim().is_empty() {
            blocks.push(Block::Text { text: said.clone() });
        }
        blocks.extend(calls.iter().map(|(id, name, input)| Block::ToolUse {
            id: id.clone(),
            name: name.clone(),
            input: input.clone(),
        }));
        if blocks.is_empty() {
            return Err(failed
                .unwrap_or_else(|| "The model sent an empty answer. Try again, or choose another model.".into())
                .into());
        }
        web::with(|s| s.say(session, Role::Assistant, blocks));
        let available = model.map_or(0, |m| m.context).max(8192).max(if model.is_some_and(|m| m.context == 0) {
            128_000
        } else {
            0
        });
        let sum = if used.0 > 0 {
            (used.0 + used.1) as u32
        } else {
            b.turns.iter().flat_map(|t| &t.1).map(Block::token_estimate).sum()
        };
        tell(session, E::ContextMeter { used: sum, available, estimated: used.0 == 0 });
        if let Some(e) = failed {
            // Calls of a broken answer never run, but the model must see that.
            let none = calls
                .iter()
                .map(|c| Block::ToolResult {
                    id: c.0.clone(),
                    content: "Not run: the answer was interrupted.".into(),
                    is_error: true,
                })
                .collect::<Vec<_>>();
            if !none.is_empty() {
                web::with(|s| s.say(session, Role::User, none));
            }
            return Err(e.into());
        }
        if calls.is_empty() {
            // Something the user wrote in the meantime is read now.
            if web::with(|s| s.read_inbox(session)) == Some(true) {
                continue;
            }
            return Ok(());
        }
        let mut results = vec![];
        for (id, name, input) in calls {
            let (content, is_error) = if stop.aborted() {
                ("Not run: the user stopped.".to_string(), true)
            } else {
                match act(session, run, &id, &name, &input, cloud).await {
                    Ok(t) => (t, false),
                    Err(e) => (e, true),
                }
            };
            results.push(Block::ToolResult { id, content: clip(&content, RESULT).to_string(), is_error });
        }
        web::with(|s| s.say(session, Role::User, results));
        web::with(|s| s.read_inbox(session));
        if stop.aborted() {
            return Err(End::Stopped);
        }
    }
    Err(format!("Caius stopped after {ROUNDS} rounds of tools. Write \u{201c}continue\u{201d} to go on.").into())
}

/// What one use of a tool means for the user.
struct Use {
    summary: String,
    does: Does,
    /// What \u{201c}Allow for this session\u{201d} covers.
    what: String,
    place: String,
    /// A choice made on the Plugins page.
    chosen: Option<Perm>,
}

fn short(v: &Value, k: &str) -> String {
    clip(v[k].as_str().unwrap_or(""), 120).to_string()
}

fn weigh(name: &str, input: &Value, cloud: Cloud) -> Use {
    let own = |summary: String, does: Does, what: &str, place: String| Use {
        summary,
        does,
        what: what.into(),
        place,
        chosen: None,
    };
    let folder = || bridge::folder_name().unwrap_or_else(|| "Files of this chat".into());
    match name {
        "web_search" => own(
            format!("Search the web for \u{201c}{}\u{201d}", short(input, "query")),
            Does::Change,
            "web",
            "Exa, a search service".into(),
        ),
        "list_files" => own("Look at the files".into(), Does::Read, "read", folder()),
        "read_file" => own(format!("Read {}", short(input, "path")), Does::Read, "read", folder()),
        "write_file" => own(format!("Write {}", short(input, "path")), Does::Change, "write", folder()),
        "delete_file" => own(format!("Delete {}", short(input, "path")), Does::Delete, "delete", folder()),
        _ => {
            let (does, inner) = byoa::weigh(name, input);
            let apps = cloud.apps.with_untracked(|a| {
                a.iter().filter_map(|a| a["slug"].as_str().map(str::to_string)).collect::<Vec<_>>()
            });
            let choices = web::with(|s| s.permissions.clone()).unwrap_or_default();
            // The strictest choice among the parts of a call counts for all of it.
            let chosen = inner
                .iter()
                .filter_map(|t| {
                    let app =
                        apps.iter().filter(|a| t.to_lowercase().starts_with(a.as_str())).max_by_key(|a| a.len())?;
                    choices.get(&format!("{app}:{}", word(byoa::effect(t)))).copied()
                })
                .max_by_key(|p| [Perm::Allow, Perm::Ask, Perm::Block].iter().position(|x| x == p));
            let plain = |t: &str| t.to_lowercase().replace('_', " ");
            let summary = match name {
                "COMPOSIO_SEARCH_TOOLS" => "Look for a fitting tool in your apps".into(),
                "COMPOSIO_GET_TOOL_SCHEMAS" => "Read how a tool is used".into(),
                byoa::MANAGE => "Check a connection".into(),
                _ if inner.is_empty() => plain(name.trim_start_matches("COMPOSIO_")),
                _ => inner.iter().map(|t| plain(t)).collect::<Vec<_>>().join(", "),
            };
            let what = if inner.is_empty() { name.to_string() } else { inner.join(",") };
            let does = if name == byoa::MANAGE && !input.to_string().contains("remove") { Does::Read } else { does };
            Use { summary, does, what, place: "Your own Composio account".into(), chosen }
        }
    }
}

/// The name of an effect in saved choices.
pub fn word(does: Does) -> &'static str {
    match does {
        Does::Read => "read",
        Does::Change => "change",
        Does::Delete => "delete",
    }
}

/// Put a card in front of the user and wait.
async fn wait(session: &str, id: &str, e: E) -> Option<Answer> {
    let (tx, rx) = oneshot::channel();
    WAITING.with_borrow_mut(|w| w.insert(id.into(), tx));
    tell(session, e);
    web::save(0.0);
    rx.await.ok()
}

async fn act(session: &str, run: &str, call: &str, name: &str, input: &Value, cloud: Cloud) -> Result<String, String> {
    if name == "ask_user" {
        let id = new_id();
        let options = input["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o.as_str().map(str::to_string))
            .take(6)
            .collect();
        let e =
            E::QuestionAsked { question: id.clone(), text: input["question"].as_str().unwrap_or("").into(), options };
        return match wait(session, &id, e).await {
            Some(Answer::Said(answer)) => {
                tell(session, E::QuestionAnswered { question: id, answer: answer.clone() });
                Ok(answer)
            }
            _ => Err("The user did not answer.".into()),
        };
    }
    let u = weigh(name, input, cloud);
    let level = web::with(|s| s.level(session)).unwrap_or_default();
    let free = ALLOWED.with_borrow(|a| a.contains(&(session.to_string(), u.what.clone())));
    let ask = match (u.chosen, u.does, level) {
        (Some(Perm::Block), ..) => {
            return Err("The user has blocked this on the Plugins page. Do not try it another way.".into());
        }
        (_, _, Level::Full) | (Some(Perm::Allow), ..) => false,
        (Some(Perm::Ask), ..) => !free,
        (None, Does::Read, _) => false,
        (None, Does::Change, Level::Auto) => false,
        (None, Does::Delete, _) => true,
        (None, Does::Change, _) => !free,
    };
    if ask {
        let id = new_id();
        let detail = serde_json::to_string_pretty(input).unwrap_or_default();
        let risk = match u.does {
            Does::Delete => Risk::Destructive,
            _ if name == "write_file" => Risk::Write,
            _ => Risk::Outbound,
        };
        let approval = caius_types::ApprovalView {
            id: id.clone(),
            session: session.into(),
            run: run.into(),
            tool: name.into(),
            summary: format!("{}?", u.summary),
            args_hash: format!("{:x}", detail.len()),
            detail: clip(&detail, 6000).to_string(),
            cwd: u.place.clone(),
            model_reason: String::new(),
            risk,
            why: if u.does == Does::Delete { "it deletes something" } else { "it changes something or sends data out" }
                .into(),
            expires_at: now_ms() + 3_600_000,
        };
        let decision = match wait(session, &id, E::ApprovalNeeded { approval }).await {
            Some(Answer::Decided(d, note)) => {
                tell(session, E::ApprovalResolved { approval: id, decision: d, by: "you".into() });
                if d == Decision::Reject {
                    return Err(format!("The user refused this. {}", note.unwrap_or_default()));
                }
                d
            }
            _ => return Err("The user stopped before answering.".into()),
        };
        if decision == Decision::AllowSession {
            ALLOWED.with_borrow_mut(|a| a.insert((session.into(), u.what.clone())));
        }
    }
    tell(session, E::ToolStarted { run: run.into(), call: call.into(), name: name.into(), summary: u.summary });
    let r = perform(session, name, input).await;
    let (status, preview) = match &r {
        Ok(t) => (ToolStatus::Ok, t),
        Err(e) => (ToolStatus::Error, e),
    };
    tell(
        session,
        E::ToolFinished { run: run.into(), call: call.into(), status, preview: clip(preview, 3000).to_string() },
    );
    r
}

async fn perform(session: &str, name: &str, input: &Value) -> Result<String, String> {
    let path = input["path"].as_str().unwrap_or("").trim_start_matches("./").trim_start_matches('/').to_string();
    if path.split('/').any(|p| p == "..") {
        return Err("Only files inside the working folder can be used.".into());
    }
    let real = bridge::folder_name().is_some();
    let missing = || format!("There is no file called {path}.");
    match name {
        "web_search" => Ok(cloud::call("web/search", Some(json!({"query": input["query"]}))).await?["text"]
            .as_str()
            .unwrap_or("Nothing was found.")
            .into()),
        "list_files" if real => bridge::folder_list().await,
        "list_files" => {
            let l: Vec<String> = web::with(|s| s.files(session))
                .unwrap_or_default()
                .iter()
                .map(|f| format!("{} ({} bytes)", f.0, f.1.len()))
                .collect();
            Ok(if l.is_empty() { "The working folder is empty.".into() } else { l.join("\n") })
        }
        "read_file" if real => bridge::folder_read(&path).await,
        "read_file" => web::with(|s| s.files(session))
            .unwrap_or_default()
            .into_iter()
            .find(|f| f.0 == path)
            .map(|f| f.1)
            .ok_or_else(missing),
        "write_file" => {
            let text = input["text"].as_str().ok_or("The text is missing.")?.to_string();
            if path.is_empty() {
                return Err("The path is missing.".into());
            }
            let n = text.len();
            if real {
                bridge::folder_write(&path, &text).await?;
            }
            // Also kept with the chat, so it can be opened and downloaded there.
            web::with(|s| s.put_file(session, &path, text)).ok_or("This chat is gone.")??;
            Ok(format!("Wrote {path} ({n} bytes)."))
        }
        "delete_file" => {
            if real {
                bridge::folder_delete(&path).await?;
            }
            let had = web::with(|s| s.drop_file(session, &path)).unwrap_or(false);
            if real || had { Ok(format!("Deleted {path}.")) } else { Err(missing()) }
        }
        _ => {
            let v = cloud::call("composio/call", Some(json!({"name": name, "input": input}))).await?;
            let text: Vec<&str> =
                v["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
            let text = if text.is_empty() { v["structuredContent"].to_string() } else { text.join("\n") };
            if v["isError"] == true { Err(text) } else { Ok(text) }
        }
    }
}

/// Ask a model for one short text, without a chat.
pub async fn complete(system: &str, prompt: &str) -> Result<String, String> {
    let cloud = cloud::here().ok_or("Caius is still starting.")?;
    let (provider, model) = web::with(|s| s.chosen()).flatten().ok_or("Connect a model first.")?;
    let p = cloud.provider(&provider).ok_or("Connect a model first.")?;
    let turns = [(Role::User, vec![Block::Text { text: prompt.into() }])];
    let ask = Ask { model: &model, system, turns: &turns, tools: &[], max_tokens: 4000 };
    let stop = web_sys::AbortController::new().map_err(|_| "This browser is too old.")?;
    let r = cloud.ask(&p, &model, wire::body(p.format, &ask), &stop.signal()).await?;
    let stream = Stream::of(&r).ok_or("The model sent no answer.")?;
    let (mut reader, mut out) = (Reader::new(p.format), String::new());
    let mut take = |v: Vec<Piece>| {
        for x in v {
            match x {
                Piece::Text(t) => out.push_str(&t),
                Piece::Failed(e) => return Err(e),
                _ => {}
            }
        }
        Ok(())
    };
    while let Some(b) = stream.next().await? {
        take(reader.push(&b))?;
    }
    take(reader.finish())?;
    Ok(out.trim().to_string())
}

/// Keep what matters from the chats of a project. Runs after every third answer.
async fn remember(session: &str) {
    let Some((project, old, talk)) = web::with(|s| s.to_remember(session)).flatten() else { return };
    let system = "You keep the memory of a project. Write what future chats in it should know: goals, decisions, names, preferences, open points. At most 12 short lines, each starting with \"- \". No greeting, no secrets, no passwords. Merge with the old memory and drop what is outdated.";
    if let Ok(text) = complete(system, &format!("Old memory:\n{old}\n\nLatest chat:\n{talk}")).await
        && !text.is_empty()
    {
        web::with(|s| s.set_memory(&project, clip(&text, 4000).to_string()));
        web::save(0.0);
    }
}
