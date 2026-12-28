//! Stand-in for the daemon when the interface runs in a plain browser.
//! It speaks the same protocol, so every view works, but it has no model: replies are
//! scripted and say so. Nothing here does I/O; `web.rs` feeds it and plays its events.
use crate::artifact;
use crate::samples;
use caius_protocol::{ClientMsg as M, Decision, ServerEvent as E, ToolStatus};
use caius_types::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;

const NO_MODEL: &str = "Sample reply: no model is connected yet. Add one under Account.";
const NO_COMPUTER: &str = "A web page cannot do this on your computer. Use the Caius desktop app for it.";

/// One session with everything needed to rebuild its view.
#[derive(Clone, Serialize, Deserialize)]
pub struct Chat {
    pub id: Id,
    pub title: String,
    pub model: Option<String>,
    pub updated_at: i64,
    pub level: Level,
    pub seq: i64,
    pub events: Vec<(i64, E)>,
    /// Events still to be played, so a reload continues where it stopped.
    pub queue: VecDeque<E>,
    #[serde(default)]
    pub project_id: Option<Id>,
    #[serde(default)]
    pub design_id: Option<Id>,
    /// A card waits for the user.
    pub waiting: bool,
    pub running: bool,
    /// The provider of a real model. Without one, replies are scripted.
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub cowork: bool,
    /// Whether the web may be searched.
    #[serde(default)]
    pub web: bool,
    /// What a real model has read and written.
    #[serde(default, serialize_with = "without_pictures")]
    pub history: Vec<(Role, Vec<Block>)>,
    /// Messages written while a run is going on.
    #[serde(default)]
    pub inbox: Vec<Vec<Block>>,
    /// Files made in this chat: (path, text).
    #[serde(default)]
    pub files: Vec<(String, String)>,
    /// A real run is going on. It ends when the page closes.
    #[serde(default)]
    pub live: bool,
}

/// Pictures are too large to keep, so later visits only know that there was one.
fn without_pictures<S: serde::Serializer>(h: &[(Role, Vec<Block>)], s: S) -> Result<S::Ok, S::Error> {
    let gone = |b: &Block| match b {
        Block::Image { .. } => Block::Text { text: "(a picture that is no longer available)".into() },
        b => b.clone(),
    };
    s.collect_seq(h.iter().map(|(r, b)| (r, b.iter().map(gone).collect::<Vec<_>>())))
}

/// Everything a request to a model is made of.
pub struct Brief {
    pub provider: String,
    pub model: String,
    pub cowork: bool,
    pub web: bool,
    pub system: String,
    pub turns: Vec<(Role, Vec<Block>)>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub id: Id,
    pub session: Id,
    pub name: String,
    pub body: String,
    #[serde(default = "html")]
    pub kind: String,
    /// Bodies of earlier versions, oldest first.
    #[serde(default)]
    pub older: Vec<String>,
    #[serde(default)]
    pub updated_at: i64,
    /// The id of its public link.
    #[serde(default)]
    pub shared: Option<String>,
    /// What the artifact itself has saved.
    #[serde(default)]
    pub store: std::collections::BTreeMap<String, String>,
}

fn html() -> String {
    "html".into()
}

impl Artifact {
    pub fn new(session: &str, name: &str, kind: &str, body: String) -> Artifact {
        Artifact {
            id: new_id(),
            session: session.into(),
            name: name.into(),
            body,
            kind: kind.into(),
            older: vec![],
            updated_at: now_ms(),
            shared: None,
            store: Default::default(),
        }
    }
}

/// Most characters one artifact may save, and most earlier versions kept.
const STORE_LIMIT: usize = 200_000;
const VERSIONS: usize = 8;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Project {
    id: Id,
    name: String,
    instructions: String,
    created_at: i64,
    updated_at: i64,
    /// (name, text)
    files: Vec<(String, String)>,
    /// What the project is meant to achieve.
    about: String,
    pinned: bool,
    /// What Caius learned in its chats.
    memory: String,
}

/// All project files together. The server that keeps this state accepts 4 MB.
const FILES_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct State {
    pub chats: Vec<Chat>,
    pub artifacts: Vec<Artifact>,
    projects: Vec<Project>,
    #[serde(default)]
    designs: Vec<Value>,
    /// Raised when saved states need a change. See `upgrade`.
    #[serde(default)]
    version: u32,
    memories: Vec<Value>,
    providers: Vec<Value>,
    default: (String, String),
    /// (provider, model) of a connected model, for new chats.
    #[serde(default)]
    live: Option<(String, String)>,
    servers: Vec<Value>,
    skills: Vec<Value>,
    routines: Vec<Value>,
    /// Choices per tool of a connected app.
    #[serde(default)]
    pub permissions: std::collections::BTreeMap<String, caius_protocol::AppPermission>,
}

fn text_of(blocks: &[Block]) -> String {
    let parts: Vec<&str> =
        blocks.iter().filter_map(|b| if let Block::Text { text } = b { Some(text.as_str()) } else { None }).collect();
    parts.join("\n\n")
}

/// Split text into pieces that look like streamed tokens. Joined again they equal the input.
fn stream(run: &str, text: &str) -> Vec<E> {
    let mut out = vec![];
    let mut piece = String::new();
    for w in text.split_inclusive([' ', '\n']) {
        piece.push_str(w);
        if piece.len() >= 14 {
            out.push(E::TextDelta { run: run.into(), text: std::mem::take(&mut piece) });
        }
    }
    if !piece.is_empty() {
        out.push(E::TextDelta { run: run.into(), text: piece });
    }
    out
}

fn has(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    words.iter().any(|w| t.contains(w))
}

fn find<'a>(list: &'a mut [Value], key: &str, want: &str) -> Result<&'a mut Value, String> {
    list.iter_mut().find(|x| x[key] == want).ok_or_else(|| format!("nothing called `{want}`"))
}

fn need(value: &str, what: &str) -> Result<(), String> {
    if value.trim().is_empty() { Err(format!("Enter a {what}.")) } else { Ok(()) }
}

impl Chat {
    fn new(title: String) -> Chat {
        Chat {
            id: new_id(),
            title,
            model: None,
            updated_at: now_ms(),
            level: Level::Ask,
            seq: 0,
            events: vec![],
            queue: VecDeque::new(),
            project_id: None,
            design_id: None,
            waiting: false,
            running: false,
            provider: None,
            cowork: false,
            web: true,
            history: vec![],
            inbox: vec![],
            files: vec![],
            live: false,
        }
    }

    /// Record an event. Pieces of one reply are stored together to keep the state small.
    fn record(&mut self, e: E) -> (i64, E) {
        self.seq += 1;
        match &e {
            E::RunStarted { .. } => self.running = true,
            E::RunFinished { .. } => self.running = !self.queue.is_empty(),
            E::QuestionAsked { .. } => self.waiting = true,
            E::ApprovalResolved { .. } | E::PlanResolved { .. } | E::QuestionAnswered { .. } => self.waiting = false,
            E::ApprovalNeeded { .. } | E::PlanProposed { .. } => {
                // A plan-only run ends after its plan and waits for nothing.
                let end = self.queue.iter().find_map(|e| match e {
                    E::RunFinished { reason, .. } => Some(*reason),
                    _ => None,
                });
                self.waiting = end != Some(StopReason::PlanOnly);
            }
            _ => {}
        }
        if let (E::TextDelta { text, .. }, Some((seq, E::TextDelta { text: whole, .. }))) = (&e, self.events.last_mut())
        {
            whole.push_str(text);
            *seq = self.seq;
        } else {
            self.events.push((self.seq, e.clone()));
        }
        (self.seq, e)
    }

    /// Drop the rest of the current run, up to its end.
    fn skip_run(&mut self) {
        while self.queue.front().is_some_and(|e| !matches!(e, E::RunFinished { .. })) {
            self.queue.pop_front();
        }
    }

    /// The first message names a chat.
    fn name_after(&mut self, text: &str) {
        if self.title.is_empty() {
            let (files, said) = split_attachments(text);
            let name = said.lines().next().filter(|l| !l.is_empty()).map_or_else(|| files.join(", "), str::to_string);
            self.title = clip(&name, 80).to_string();
        }
    }

    fn view(&self) -> Value {
        json!({
            "id": self.id, "title": self.title, "mode": "chat", "cwd": null, "model": self.model,
            "project_id": self.project_id, "design_id": self.design_id, "provider": self.provider, "cowork": self.cowork,
            "status": if self.running { "running" } else { "idle" }, "updated_at": self.updated_at,
        })
    }

    fn messages(&self) -> Vec<Value> {
        self.events
            .iter()
            .filter_map(|(seq, e)| {
                let (role, text) = match e {
                    E::UserMessage { text } => (Role::User, text),
                    E::TextDelta { text, .. } => (Role::Assistant, text),
                    _ => return None,
                };
                Some(json!({"seq": seq, "role": role, "blocks": [{"kind": "text", "text": text}]}))
            })
            .collect()
    }

    fn size(&self) -> (u32, u32) {
        self.events.iter().fold((0, 0), |(i, o), (_, e)| match e {
            E::UserMessage { text } => (i + estimate_tokens(text), o),
            E::TextDelta { text, .. } => (i, o + estimate_tokens(text)),
            _ => (i, o),
        })
    }
}

impl State {
    /// The content a new visitor sees.
    pub fn sample() -> State {
        let mut s = State {
            chats: vec![],
            artifacts: vec![],
            projects: vec![],
            designs: vec![],
            version: 1,
            memories: vec![
                json!({"id": new_id(), "subject": "answer style", "fact": "prefers short answers with an example", "scope": "global", "origin": "user_stated", "use_count": 6, "pinned": true}),
                json!({"id": new_id(), "subject": "scripts", "fact": "uses Python 3.12", "scope": "global", "origin": "user_stated", "use_count": 2, "pinned": false}),
            ],
            providers: vec![
                json!({"name": "claude", "kind": "anthropic", "base_url": "https://api.anthropic.com", "cost": "paid", "models": ["claude-sonnet-5-6"]}),
                json!({"name": "local", "kind": "ollama", "base_url": "http://127.0.0.1:11434", "cost": "free", "models": []}),
            ],
            default: ("claude".into(), "claude-sonnet-5-6".into()),
            live: None,
            servers: vec![
                json!({"server": {"name": "team-docs", "command": "team-docs-mcp", "args": ["--read-only"], "url": "", "headers": {}, "enabled": false}, "running": false}),
            ],
            skills: samples::SKILLS
                .iter()
                .map(|(n, d)| json!({"skill": {"name": n, "description": d, "path": "bundled", "origin": "bundled", "files": ["SKILL.md"]}, "enabled": true}))
                .collect(),
            routines: vec![
                json!({"id": new_id(), "name": "Weekly summary", "cron": "0 9 * * 1", "prompt": "Summarise what changed this week", "cwd": "~/projects", "enabled": false}),
            ],
            permissions: Default::default(),
        };
        // Oldest first, so the list shows them in the opposite order.
        for (i, prompt) in samples::RECENT.iter().enumerate() {
            let mut c = Chat::new(prompt.to_string());
            c.updated_at -= (samples::RECENT.len() - i) as i64 * 3_600_000;
            let id = c.id.clone();
            s.chats.push(c);
            s.start(&id, prompt.to_string(), false);
            while s.next(&id).is_some() {}
            let plan = s.replay(&id, 0).into_iter().find_map(|(_, e)| match e {
                E::PlanProposed { run, .. } => Some(run),
                _ => None,
            });
            if let Some(run) = plan {
                let _ = s.handle(M::ApprovePlan { run, approve: true, edits: None });
                while s.next(&id).is_some() {}
            }
        }
        s
    }

    /// Bring a state that an earlier version saved up to date.
    pub fn upgrade(&mut self) {
        if self.version == 0 {
            // It came with two made-up projects. An empty page is the better start.
            let made_up = [("Studio website", "Keep copy short."), ("Physics notes", "Explain with everyday")];
            self.projects.retain(|p| !made_up.iter().any(|(n, i)| p.name == *n && p.instructions.starts_with(i)));
        }
        self.version = 1;
        // A real run cannot go on after the page was closed.
        for c in self.chats.iter_mut().filter(|c| c.live) {
            (c.live, c.waiting) = (false, false);
            let run = String::new();
            let detail = "This answer ended when the page was closed. Write \u{201c}continue\u{201d} to go on.".into();
            c.record(E::RunFinished { run, reason: StopReason::Interrupted, detail });
        }
    }

    // ---- real models

    /// The model for new chats, if one is connected.
    pub fn chosen(&self) -> Option<(String, String)> {
        self.live.clone()
    }
    /// Choose for one chat, or for all new ones.
    pub fn choose(&mut self, session: Option<&str>, to: Option<(String, String)>) {
        if let Some(c) = session.and_then(|id| self.chat(id).ok()) {
            c.provider = to.as_ref().map(|t| t.0.clone());
            c.model = to.as_ref().map(|t| t.1.clone());
        }
        self.live = to;
    }
    pub fn set_cowork(&mut self, id: &str, on: bool) {
        if let Ok(c) = self.chat(id) {
            c.cowork = on;
        }
    }
    pub fn level(&self, id: &str) -> Level {
        self.chats.iter().find(|c| c.id == id).map(|c| c.level).unwrap_or_default()
    }

    /// Take a message for a real model. `None`: this chat has no real model. `Some(false)`: a run
    /// is going on and will read it.
    pub fn accept(&mut self, id: &str, content: &[Block], web: bool) -> Option<bool> {
        let live = self.live.clone();
        let c = self.chat(id).ok()?;
        if c.provider.is_none() {
            let (p, m) = live?;
            (c.provider, c.model) = (Some(p), Some(m));
        }
        if c.history.is_empty() {
            // A chat that began with scripted replies goes on with what was said.
            c.history = c
                .events
                .iter()
                .filter_map(|(_, e)| match e {
                    E::UserMessage { text } => Some((Role::User, vec![Block::Text { text: text.clone() }])),
                    E::TextDelta { text, .. } => Some((Role::Assistant, vec![Block::Text { text: text.clone() }])),
                    _ => None,
                })
                .collect();
        }
        c.name_after(&text_of(content));
        (c.updated_at, c.web) = (now_ms(), web);
        if c.live {
            c.inbox.push(content.to_vec());
            return Some(false);
        }
        c.live = true;
        c.history.push((Role::User, content.to_vec()));
        Some(true)
    }
    pub fn push(&mut self, id: &str, e: E) -> Option<(i64, E)> {
        let c = self.chat(id).ok()?;
        if matches!(e, E::RunFinished { .. }) {
            c.live = false;
        }
        Some(c.record(e))
    }
    /// Add what was said, and keep the whole within what can be stored.
    pub fn say(&mut self, id: &str, role: Role, blocks: Vec<Block>) {
        let Ok(c) = self.chat(id) else { return };
        c.history.push((role, blocks));
        let size = |t: &(Role, Vec<Block>)| t.1.iter().map(|b| b.token_estimate() as usize * 4).sum::<usize>();
        while c.history.iter().map(size).sum::<usize>() > 420_000 && c.history.len() > 2 {
            c.history.remove(0);
            // A result without its call would be refused, so start again at something the user said.
            while c.history.len() > 1
                && !(c.history[0].0 == Role::User && c.history[0].1.iter().any(|b| matches!(b, Block::Text { .. })))
            {
                c.history.remove(0);
            }
        }
    }
    /// Move messages that came during a run into the conversation. Says whether there were any.
    pub fn read_inbox(&mut self, id: &str) -> bool {
        let Ok(c) = self.chat(id) else { return false };
        let new: Vec<Vec<Block>> = std::mem::take(&mut c.inbox);
        let any = !new.is_empty();
        c.history.extend(new.into_iter().map(|b| (Role::User, b)));
        any
    }

    pub fn brief(&self, id: &str) -> Option<Brief> {
        let c = self.chats.iter().find(|c| c.id == id)?;
        let mut system = String::from(
            "You are Caius, a capable, warm and direct assistant. Answer in the language of the user. Be accurate, say when you are not sure, and never claim to have done something you did not do. Use Markdown sparingly.\n\n",
        );
        system += artifact::RULES;
        if c.cowork {
            system += &format!("\n\n{}", artifact::COWORK);
        }
        if let Some(p) = self.projects.iter().find(|p| Some(&p.id) == c.project_id.as_ref()) {
            system += &format!("\n\n# Project: {}\nEverything in this part comes from the user's project.", p.name);
            for (title, text) in
                [("Goal", &p.about), ("Instructions", &p.instructions), ("Memory of earlier chats", &p.memory)]
            {
                if !text.trim().is_empty() {
                    system += &format!("\n\n## {title}\n{text}");
                }
            }
            let mut room = 160_000usize;
            for (name, text) in &p.files {
                let part = clip(text, room);
                room -= part.len();
                system += &format!("\n\n<project_file name=\"{name}\">\n{part}\n</project_file>");
                if room == 0 {
                    break;
                }
            }
        }
        if let Some(d) = c.design_id.as_ref().and_then(|d| self.designs.iter().find(|x| x["id"] == d.as_str())) {
            system += &format!(
                "\n\n# Design system\nFollow these rules in everything you design:\n{}",
                d["rules"].as_str().unwrap_or("")
            );
        }
        let facts: Vec<String> = self
            .memories
            .iter()
            .take(40)
            .map(|m| format!("- {}: {}", m["subject"].as_str().unwrap_or(""), m["fact"].as_str().unwrap_or("")))
            .collect();
        if !facts.is_empty() {
            system +=
                &format!("\n\n# What you remember about the user\nUse it only where it fits.\n{}", facts.join("\n"));
        }
        let mut seen = std::collections::HashSet::new();
        let mut turns = c.history.clone();
        for (role, blocks) in turns.iter_mut().rev() {
            for b in blocks.iter_mut().rev() {
                if let (Role::Assistant, Block::Text { text }) = (*role, b) {
                    *text = artifact::thin(text, &mut seen);
                }
            }
        }
        Some(Brief {
            provider: c.provider.clone()?,
            model: c.model.clone()?,
            cowork: c.cowork,
            web: c.web,
            system,
            turns,
        })
    }

    /// Keep an artifact. One with the title of an earlier one becomes its next version.
    pub fn make(&mut self, session: &str, name: &str, kind: &str, body: String) -> (Id, i64) {
        if let Some(a) = self.artifacts.iter_mut().find(|a| a.session == session && a.name == name) {
            a.older.push(std::mem::replace(&mut a.body, body));
            let extra = a.older.len().saturating_sub(VERSIONS);
            a.older.drain(..extra);
            (a.kind, a.updated_at) = (kind.into(), now_ms());
            return (a.id.clone(), a.older.len() as i64 + 1);
        }
        let a = Artifact::new(session, name, kind, body);
        let id = a.id.clone();
        self.artifacts.push(a);
        (id, 1)
    }
    pub fn artifact(&mut self, id: &str) -> Option<&mut Artifact> {
        self.artifacts.iter_mut().find(|a| a.id == id)
    }
    pub fn drop_artifact(&mut self, id: &str) {
        self.artifacts.retain(|a| a.id != id);
    }
    /// Begin a chat with an example, as if a model had just made it.
    pub fn adopted(&mut self, session: &str, name: &str, kind: &str, body: &str) {
        if let Ok(c) = self.chat(session) {
            c.title = name.into();
            c.history = vec![
                (Role::User, vec![Block::Text { text: format!("Use the example \u{201c}{name}\u{201d}.") }]),
                (
                    Role::Assistant,
                    vec![Block::Text {
                        text: format!("<artifact title=\"{name}\" kind=\"{kind}\">\n{body}\n</artifact>"),
                    }],
                ),
            ];
        }
    }
    /// Requests an artifact makes to its own storage.
    pub fn store(&mut self, id: &str, what: &str, key: &str, value: &str) -> Result<Value, String> {
        let a = self.artifact(id).ok_or("This artifact no longer exists.")?;
        Ok(match what {
            "get" => a.store.get(key).map_or(Value::Null, |v| v.as_str().into()),
            "list" => a.store.keys().cloned().collect(),
            "delete" => {
                a.store.remove(key);
                Value::Null
            }
            "set" => {
                let size: usize = a.store.iter().filter(|e| e.0 != key).map(|(k, v)| k.len() + v.len()).sum();
                if size + key.len() + value.len() > STORE_LIMIT {
                    return Err("This artifact has no room left to save more.".into());
                }
                a.store.insert(key.into(), value.into());
                Value::Null
            }
            _ => return Err("Unknown request.".into()),
        })
    }

    pub fn files(&self, id: &str) -> Vec<(String, String)> {
        self.chats.iter().find(|c| c.id == id).map(|c| c.files.clone()).unwrap_or_default()
    }
    pub fn put_file(&mut self, id: &str, path: &str, text: String) -> Result<(), String> {
        let c = self.chat(id)?;
        let size: usize = c.files.iter().filter(|f| f.0 != path).map(|f| f.1.len()).sum();
        if size + text.len() > 1024 * 1024 {
            return Err("The files of one chat can hold 1 MB together.".into());
        }
        c.files.retain(|f| f.0 != path);
        c.files.push((path.into(), text));
        c.files.sort();
        Ok(())
    }
    pub fn drop_file(&mut self, id: &str, path: &str) -> bool {
        let Ok(c) = self.chat(id) else { return false };
        let n = c.files.len();
        c.files.retain(|f| f.0 != path);
        c.files.len() < n
    }

    /// Change what only this version knows about a project.
    pub fn project_extra(&mut self, id: &str, about: Option<String>, pinned: Option<bool>) {
        if let Ok(p) = self.project(id) {
            p.about = about.unwrap_or_else(|| p.about.clone());
            p.pinned = pinned.unwrap_or(p.pinned);
        }
    }
    pub fn set_memory(&mut self, project: &str, text: String) {
        if let Ok(p) = self.project(project) {
            p.memory = text;
        }
    }
    /// (project, its memory, the latest chat) when it is time to update the memory.
    pub fn to_remember(&self, session: &str) -> Option<(Id, String, String)> {
        let c = self.chats.iter().find(|c| c.id == session)?;
        let p = self.projects.iter().find(|p| Some(&p.id) == c.project_id.as_ref())?;
        let asked = c.events.iter().filter(|e| matches!(e.1, E::UserMessage { .. })).count();
        if asked % 3 != 2 {
            return None;
        }
        let said: Vec<String> = c
            .events
            .iter()
            .rev()
            .filter_map(|(_, e)| match e {
                E::UserMessage { text } => Some(format!("User: {}", clip(text, 1500))),
                E::TextDelta { text, .. } => Some(format!("Caius: {}", clip(text, 1500))),
                _ => None,
            })
            .take(8)
            .collect();
        Some((p.id.clone(), p.memory.clone(), said.into_iter().rev().collect::<Vec<_>>().join("\n\n")))
    }

    fn project(&mut self, id: &str) -> Result<&mut Project, String> {
        self.projects.iter_mut().find(|p| p.id == id).ok_or_else(|| "This project no longer exists.".to_string())
    }

    fn project_view(&self, p: &Project) -> Value {
        let chats = self.chats.iter().filter(|c| c.project_id.as_ref() == Some(&p.id));
        let active = chats.clone().map(|c| c.updated_at).chain([p.updated_at]).max();
        json!({
            "id": p.id, "name": p.name, "instructions": p.instructions, "root_path": null, "created_at": p.created_at,
            "chats": chats.count(), "files": p.files.len(), "active_at": active,
            "about": p.about, "pinned": p.pinned, "memory": p.memory,
        })
    }

    fn chat(&mut self, id: &str) -> Result<&mut Chat, String> {
        self.chats.iter_mut().find(|c| c.id == id).ok_or_else(|| "This chat no longer exists.".to_string())
    }

    /// Sessions with something to play.
    pub fn pending(&self) -> Vec<Id> {
        self.chats.iter().filter(|c| !c.queue.is_empty() && !c.waiting).map(|c| c.id.clone()).collect()
    }

    /// The next event of a session, or `None` when it is finished or waits for the user.
    pub fn next(&mut self, id: &str) -> Option<(i64, E)> {
        let c = self.chat(id).ok()?;
        if c.waiting {
            return None;
        }
        let e = c.queue.pop_front()?;
        Some(c.record(e))
    }

    /// Stored events after `since`.
    pub fn replay(&self, id: &str, since: i64) -> Vec<(i64, E)> {
        let Some(c) = self.chats.iter().find(|c| c.id == id) else { return vec![] };
        c.events.iter().filter(|(s, _)| *s > since).cloned().collect()
    }

    /// Queue the scripted answer to one message.
    fn start(&mut self, id: &str, text: String, plan_only: bool) {
        let run = new_id();
        let Some(i) = self.chats.iter().position(|c| c.id == id) else { return };
        let first = self.chats[i].seq == 0 && self.chats[i].queue.is_empty();
        let mut q = vec![E::UserMessage { text: text.clone() }, E::RunStarted { run: run.clone() }];
        if first {
            q.push(E::Notice { text: NO_MODEL.into() });
        }
        // An attached file must not choose the reply.
        let text = split_attachments(&text).1;
        let topic = samples::topic(&text);
        if self.chats[i].cowork && !plan_only {
            let steps = [
                "Understand the task and its files",
                "Collect what is needed",
                "Write a first version",
                "Check it against the task",
                "Save the result",
            ];
            let items = |n: usize| {
                steps
                    .iter()
                    .enumerate()
                    .map(|(i, t)| ChecklistItem { text: t.to_string(), done: i < n })
                    .collect::<Vec<_>>()
            };
            q.extend(stream(&run, samples::COWORK_START));
            q.push(E::Checklist { run: run.clone(), items: items(0) });
            for (n, (what, result)) in samples::COWORK_TOOLS.iter().enumerate() {
                let call = new_id();
                q.push(E::ToolStarted {
                    run: run.clone(),
                    call: call.clone(),
                    name: "demo".into(),
                    summary: format!("{what}  (simulated)"),
                });
                q.push(E::ToolOutput { run: run.clone(), call: call.clone(), chunk: result.to_string() });
                q.push(E::ToolFinished { run: run.clone(), call, status: ToolStatus::Ok, preview: result.to_string() });
                q.push(E::Checklist { run: run.clone(), items: items(n + 1) });
            }
            let title = clip(text.lines().next().unwrap_or("Result"), 48).trim().to_string();
            let art =
                Artifact::new(id, &format!("Report: {title}"), "doc", samples::COWORK_DOC.replace("@TASK@", &title));
            q.push(E::ArtifactCreated { id: art.id.clone(), name: art.name.clone(), version: 1 });
            self.artifacts.push(art);
            q.push(E::Checklist { run: run.clone(), items: items(steps.len()) });
            q.extend(stream(&run, samples::COWORK_DONE));
        } else if plan_only || has(&text, &["plan "]) {
            let goal = text.trim().strip_prefix("Plan ").or(topic.as_deref()).unwrap_or(text.trim());
            let plan = samples::plan(clip(goal, 80));
            let steps = plan.steps.clone();
            q.push(E::PlanProposed { run: run.clone(), plan });
            if !plan_only {
                let items = |n: usize| {
                    steps
                        .iter()
                        .enumerate()
                        .map(|(i, t)| ChecklistItem { text: t.clone(), done: i < n })
                        .collect::<Vec<_>>()
                };
                q.extend((0..=steps.len()).map(|n| E::Checklist { run: run.clone(), items: items(n) }));
                q.extend(stream(&run, samples::PLAN_DONE));
            }
        } else if has(&text, &["python", " script"]) {
            q.extend(stream(&run, samples::SCRIPT));
            q.push(E::ApprovalNeeded {
                approval: ApprovalView {
                    id: new_id(),
                    session: id.into(),
                    run: run.clone(),
                    tool: "run_command".into(),
                    summary: "Run the script in preview mode".into(),
                    detail: "python3 rename_photos.py ./photos".into(),
                    cwd: "~/projects/photos".into(),
                    model_reason: "I want to show you the new names before anything is renamed.".into(),
                    risk: Risk::Execute,
                    why: "commands need your approval at this level".into(),
                    args_hash: "preview".into(),
                    expires_at: now_ms() + 600_000,
                },
            });
            let call = new_id();
            q.push(E::ToolStarted {
                run: run.clone(),
                call: call.clone(),
                name: "run_command".into(),
                summary: "python3 rename_photos.py ./photos  (simulated)".into(),
            });
            q.push(E::ToolOutput { run: run.clone(), call: call.clone(), chunk: samples::SCRIPT_OUTPUT.into() });
            q.push(E::ToolFinished {
                run: run.clone(),
                call,
                status: ToolStatus::Ok,
                preview: samples::SCRIPT_OUTPUT.into(),
            });
            q.extend(stream(&run, samples::SCRIPT_DONE));
        } else if has(&text, &["poster", "hero", "3d", "design"]) {
            let (name, body, said) = samples::page(&text, topic.as_deref());
            let art = Artifact::new(id, &name, "html", body);
            q.extend(stream(&run, said));
            q.push(E::ArtifactCreated { id: art.id.clone(), name: art.name.clone(), version: 1 });
            self.artifacts.push(art);
        } else if has(&text, &["quantum"]) {
            q.extend(stream(&run, samples::QUANTUM));
        } else {
            q.extend(stream(&run, samples::GENERIC));
        }
        let c = &mut self.chats[i];
        let (a, b) = c.size();
        q.push(E::ContextMeter { used: a + b + 1200, available: 200_000, estimated: true });
        let reason = if plan_only { StopReason::PlanOnly } else { StopReason::Done };
        q.push(E::RunFinished { run, reason, detail: String::new() });
        c.queue.extend(q);
        c.running = true;
    }

    /// Answer one request the way the daemon would.
    pub fn handle(&mut self, m: M) -> Result<Value, String> {
        let done = Ok(json!({}));
        match m {
            M::Status => Ok(json!({"engine": "browser preview", "running": self.pending().len()})),
            M::CreateSession { cwd: Some(_), .. } => Err(NO_COMPUTER.into()),
            M::CreateSession { project, .. } => {
                if let Some(p) = &project {
                    self.project(p)?;
                }
                let mut c = Chat::new(String::new());
                c.project_id = project;
                let v = c.view();
                self.chats.push(c);
                Ok(v)
            }
            M::SendMessage { session, content, plan_only, .. } => {
                let text = text_of(&content);
                let c = self.chat(&session)?;
                let busy = c.running;
                c.name_after(&text);
                c.updated_at = now_ms();
                self.start(&session, text, plan_only);
                Ok(json!({"started": !busy}))
            }
            M::Interrupt { session } => {
                let c = self.chat(&session)?;
                if !c.running {
                    return done;
                }
                let run = c.events.iter().rev().find_map(|(_, e)| match e {
                    E::RunStarted { run } => Some(run.clone()),
                    _ => None,
                });
                c.waiting = false;
                c.queue = VecDeque::from([E::RunFinished {
                    run: run.unwrap_or_default(),
                    reason: StopReason::Interrupted,
                    detail: "Stopped. Nothing after this point was run.".into(),
                }]);
                done
            }
            M::Approve { approval, decision, note, .. } => {
                let c = self
                    .chats
                    .iter_mut()
                    .find(|c| {
                        c.waiting
                            && c.events
                                .iter()
                                .any(|(_, e)| matches!(e, E::ApprovalNeeded { approval: a } if a.id == approval))
                    })
                    .ok_or("This request was already answered.")?;
                c.waiting = false;
                if decision == Decision::Reject {
                    c.skip_run();
                    let mut say = "I did not run it. The script above is unchanged".to_string();
                    say += &note.map_or(".".to_string(), |n| format!(", and I noted your reason: {n}"));
                    for e in stream("", &say).into_iter().rev() {
                        c.queue.push_front(e);
                    }
                }
                c.queue.push_front(E::ApprovalResolved { approval, decision, by: "you".into() });
                done
            }
            M::ApprovePlan { run, approve, .. } => {
                let c = self
                    .chats
                    .iter_mut()
                    .find(|c| {
                        c.waiting
                            && c.events.iter().any(|(_, e)| matches!(e, E::PlanProposed { run: r, .. } if *r == run))
                    })
                    .ok_or("This plan was already answered.")?;
                c.waiting = false;
                if !approve {
                    c.skip_run();
                    for e in
                        stream("", "Understood. Tell me what to change and I will plan it again.").into_iter().rev()
                    {
                        c.queue.push_front(e);
                    }
                }
                c.queue.push_front(E::PlanResolved { run, approved: approve });
                done
            }
            M::ListSessions { query, limit } => {
                let q = query.unwrap_or_default().trim().to_lowercase();
                let hit = |c: &&Chat| {
                    c.title.to_lowercase().contains(&q)
                        || c.events.iter().any(|(_, e)| match e {
                            E::UserMessage { text } | E::TextDelta { text, .. } => text.to_lowercase().contains(&q),
                            _ => false,
                        })
                };
                let mut v: Vec<&Chat> = self.chats.iter().filter(|c| c.seq > 0 || c.running).filter(hit).collect();
                v.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
                Ok(v.into_iter().take(limit.unwrap_or(60) as usize).map(Chat::view).collect())
            }
            M::GetSession { session } => {
                let c = self.chat(&session)?;
                Ok(json!({"session": c.view(), "level": c.level, "seq": c.seq, "messages": c.messages()}))
            }
            M::DeleteSession { session } => {
                self.chats.retain(|c| c.id != session);
                self.artifacts.retain(|a| a.session != session);
                done
            }
            M::SetModel { session, model, provider } => {
                need(&model, "model name")?;
                let c = self.chat(&session)?;
                c.model = Some(model);
                c.provider = c.provider.as_ref().map(|_| provider);
                done
            }
            M::SetLevel { level: Level::Full, confirm, .. } if confirm != "I understand" => {
                Err("Type exactly: I understand".into())
            }
            M::SetLevel { session, level, .. } => {
                self.chat(&session)?.level = level;
                done
            }
            M::Diff { .. } => Ok(json!({"files": [], "diff": ""})),

            M::ProjectList => Ok(self.projects.iter().map(|p| self.project_view(p)).collect()),
            M::ProjectGet { project } => {
                let p = self.project(&project)?.clone();
                let mut chats: Vec<&Chat> =
                    self.chats.iter().filter(|c| c.project_id.as_ref() == Some(&project)).collect();
                chats.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
                Ok(json!({
                    "project": self.project_view(&p),
                    "files": p.files.iter().map(|f| f.0.clone()).collect::<Vec<_>>(),
                    "chats": chats.into_iter().map(Chat::view).collect::<Vec<_>>(),
                }))
            }
            M::ProjectCreate { root: Some(_), .. } => Err(NO_COMPUTER.into()),
            M::ProjectCreate { name, instructions, .. } => {
                need(&name, "name")?;
                let now = now_ms();
                let p = Project {
                    id: new_id(),
                    name: name.trim().into(),
                    instructions,
                    created_at: now,
                    updated_at: now,
                    ..Project::default()
                };
                let id = p.id.clone();
                self.projects.push(p);
                Ok(json!({"id": id}))
            }
            M::ProjectUpdate { project, name, instructions } => {
                if let Some(n) = &name {
                    need(n, "name")?;
                }
                let p = self.project(&project)?;
                p.updated_at = now_ms();
                p.name = name.map_or_else(|| p.name.clone(), |n| n.trim().to_string());
                p.instructions = instructions.unwrap_or_else(|| p.instructions.clone());
                done
            }
            M::ProjectAddFile { project, name, text } => {
                if text.trim().is_empty() {
                    return Err(format!("{name} is empty."));
                }
                let used: usize = self.projects.iter().flat_map(|p| &p.files).map(|f| f.1.len()).sum();
                if used + text.len() > FILES_LIMIT {
                    return Err(format!(
                        "{name} does not fit. The browser preview keeps at most 2 MB of project files."
                    ));
                }
                let p = self.project(&project)?;
                p.files.retain(|f| f.0 != name);
                p.files.push((name, text));
                p.files.sort();
                p.updated_at = now_ms();
                done
            }
            M::ProjectRemoveFile { project, name } => {
                self.project(&project)?.files.retain(|f| f.0 != name);
                done
            }
            M::ProjectDelete { project, confirm } => {
                if confirm {
                    self.projects.retain(|p| p.id != project);
                    // Its chats go with it, as they do on a computer.
                    let gone: Vec<Id> = self
                        .chats
                        .iter()
                        .filter(|c| c.project_id.as_ref() == Some(&project))
                        .map(|c| c.id.clone())
                        .collect();
                    self.chats.retain(|c| !gone.contains(&c.id));
                    self.artifacts.retain(|a| !gone.contains(&a.session));
                }
                done
            }
            M::SetProject { session, project } => {
                if let Some(p) = &project {
                    self.project(p)?;
                }
                self.chat(&session)?.project_id = project;
                done
            }

            M::DesignList => Ok(self.designs.clone().into()),
            M::DesignSave { id, name, rules } => {
                need(&name, "name")?;
                let id = match id {
                    Some(id) => {
                        let d = find(&mut self.designs, "id", &id)?;
                        (d["name"], d["rules"]) = (name.trim().into(), rules.into());
                        id
                    }
                    None => {
                        let id = new_id();
                        self.designs.push(json!({"id": id, "name": name.trim(), "rules": rules}));
                        id
                    }
                };
                Ok(json!({"id": id}))
            }
            M::DesignDelete { id } => {
                self.designs.retain(|d| d["id"] != id.as_str());
                self.chats.iter_mut().filter(|c| c.design_id.as_ref() == Some(&id)).for_each(|c| c.design_id = None);
                done
            }
            M::SetDesign { session, design } => {
                if let Some(d) = &design {
                    find(&mut self.designs, "id", d)?;
                }
                self.chat(&session)?.design_id = design;
                done
            }

            M::MemoryList { .. } => Ok(self.memories.clone().into()),
            M::MemoryAdd { subject, fact, .. } => {
                need(&subject, "subject")?;
                need(&fact, "fact")?;
                self.memories.push(json!({"id": new_id(), "subject": subject, "fact": fact, "scope": "global", "origin": "user_stated", "use_count": 0, "pinned": false}));
                done
            }
            M::MemoryPin { id, pinned } => {
                find(&mut self.memories, "id", &id)?["pinned"] = pinned.into();
                done
            }
            M::MemoryForget { id } => {
                self.memories.retain(|x| x["id"] != id.as_str());
                done
            }

            M::ProviderList => Ok(json!({
                "providers": self.providers,
                "default": {"provider": self.default.0, "model": self.default.1},
            })),
            M::ProviderAdd { name, kind, base_url, model, .. } => {
                need(&name, "name")?;
                need(&base_url, "base URL")?;
                self.providers.retain(|p| p["name"] != name.as_str());
                let models: Vec<String> = Some(model).filter(|m| !m.is_empty()).into_iter().collect();
                self.providers.push(
                    json!({"name": name, "kind": kind, "base_url": base_url, "cost": "unknown", "models": models}),
                );
                Ok(json!({"note": "Saved in this preview without the key. The preview never calls a model."}))
            }
            M::ProviderModels { name } => Ok(find(&mut self.providers, "name", &name)?["models"].clone()),
            M::ProviderUseModel { name, model } => {
                need(&model, "model name")?;
                find(&mut self.providers, "name", &name)?;
                self.default = (name, model);
                done
            }

            M::McpList => Ok(self.servers.clone().into()),
            M::McpAdd { name, command, args, url, .. } => {
                need(&name, "name")?;
                if command.is_none() && url.is_none() {
                    return Err("Enter a command or a URL.".into());
                }
                self.servers.retain(|x| x["server"]["name"] != name.as_str());
                self.servers.push(json!({"server": {"name": name, "command": command, "args": args, "url": url, "headers": {}, "enabled": false}, "running": false}));
                done
            }
            M::McpRemove { name } => {
                self.servers.retain(|x| x["server"]["name"] != name.as_str());
                done
            }

            M::SkillList { .. } => Ok(json!({"skills": self.skills})),
            M::SkillEnable { name, enabled, .. } => {
                let s = self.skills.iter_mut().find(|x| x["skill"]["name"] == name.as_str());
                s.ok_or("No such skill.")?["enabled"] = enabled.into();
                done
            }

            M::ComposioPermissions => serde_json::to_value(&self.permissions).map_err(|e| e.to_string()),
            M::ComposioPermission { tool, permission } => {
                match permission {
                    Some(p) => self.permissions.insert(tool, p),
                    None => self.permissions.remove(&tool),
                };
                done
            }

            M::RoutineList => Ok(self.routines.clone().into()),
            M::RoutineAdd { name, cron, prompt, cwd, .. } => {
                need(&name, "name")?;
                need(&prompt, "task")?;
                if cron.split_whitespace().count() != 5 {
                    return Err("The schedule needs five fields, such as 0 9 * * 1.".into());
                }
                self.routines.push(
                    json!({"id": new_id(), "name": name, "cron": cron, "prompt": prompt, "cwd": cwd, "enabled": false}),
                );
                done
            }
            M::RoutineEnable { id, enabled } => {
                find(&mut self.routines, "id", &id)?["enabled"] = enabled.into();
                done
            }

            M::DeviceList => Ok(json!([])),
            M::ArtifactList => {
                let title = |id: &str| self.chats.iter().find(|c| c.id == id).map(|c| c.title.clone());
                Ok(self
                    .artifacts
                    .iter()
                    .rev()
                    .map(|a| json!({"id": a.id, "name": a.name, "kind": a.kind, "version": a.older.len() + 1, "chat": title(&a.session), "session": a.session, "updated_at": a.updated_at, "shared": a.shared}))
                    .collect())
            }
            M::Artifact { id } => {
                let a = self.artifacts.iter().find(|a| a.id == id).ok_or("This preview no longer exists.")?;
                Ok(
                    json!({"name": a.name, "kind": a.kind, "body": a.body, "older": a.older.len(), "session": a.session, "shared": a.shared, "updated_at": a.updated_at}),
                )
            }
            M::WorkspaceList { session, query, .. } => {
                let q = query.unwrap_or_default().to_lowercase();
                let mine = self.artifacts.iter().filter(|a| a.session == session && a.name.to_lowercase().contains(&q));
                let mut entries: Vec<Value> =
                    mine.map(|a| json!({"path": a.name, "dir": false, "size": a.body.len()})).collect();
                let files = self.files(&session);
                entries.extend(
                    files
                        .iter()
                        .filter(|f| f.0.to_lowercase().contains(&q))
                        .map(|f| json!({"path": f.0, "dir": false, "size": f.1.len()})),
                );
                Ok(json!({"path": "", "entries": entries}))
            }
            M::WorkspaceFile { session, path } => {
                if let Some(f) = self.files(&session).into_iter().find(|f| f.0 == path) {
                    return Ok(json!({"text": f.1}));
                }
                let a = self.artifacts.iter().find(|a| a.session == session && a.name == path);
                Ok(json!({"text": a.ok_or("No such file.")?.body}))
            }
            _ => Err(NO_COMPUTER.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(s: &mut State, text: &str, plan_only: bool) -> Id {
        let v = s
            .handle(M::CreateSession { project: None, mode: Mode::Chat, cwd: None, incognito: false })
            .expect("a new session");
        let session = v["id"].as_str().expect("an id").to_string();
        s.handle(M::SendMessage {
            session: session.clone(),
            content: vec![Block::Text { text: text.into() }],
            plan_only,
            non_interactive: false,
            no_web: false,
        })
        .expect("sent");
        session
    }
    fn play(s: &mut State, id: &str) -> Vec<E> {
        std::iter::from_fn(|| s.next(id)).map(|x| x.1).collect()
    }

    #[test]
    fn streaming_keeps_every_character() {
        for t in [samples::SCRIPT, samples::QUANTUM, samples::GENERIC, "", "é \n\n x"] {
            let whole: String = stream("r", t)
                .iter()
                .map(|e| if let E::TextDelta { text, .. } = e { text.as_str() } else { "" })
                .collect();
            assert_eq!(whole, t);
        }
    }

    #[test]
    fn samples_fill_the_view_in_the_designed_order() {
        let mut s = State::sample();
        let v = s.handle(M::ListSessions { query: None, limit: Some(60) }).expect("list");
        let titles: Vec<&str> = v.as_array().into_iter().flatten().filter_map(|x| x["title"].as_str()).collect();
        assert_eq!(titles.len(), 4);
        assert!(titles[0].starts_with("Design a modern hero") && titles[3].starts_with("Plan my next project"));
        assert_eq!(s.handle(M::ProviderList).expect("providers")["default"]["model"], "claude-sonnet-5-6");
    }

    #[test]
    fn a_risky_step_waits_for_approval() {
        let mut s = State::sample();
        let id = send(&mut s, "Write a Python script for me", false);
        let first = play(&mut s, &id);
        let Some(E::ApprovalNeeded { approval }) = first.last() else { panic!("no approval card") };
        assert!(s.next(&id).is_none(), "nothing runs before the answer");
        let answer =
            |d| M::Approve { approval: approval.id.clone(), decision: d, note: None, args_hash: "preview".into() };
        let mut refused = s.clone();
        s.handle(answer(Decision::AllowOnce)).expect("answered");
        assert!(play(&mut s, &id).iter().any(|e| matches!(e, E::ToolFinished { .. })));
        assert!(s.handle(answer(Decision::AllowOnce)).is_err(), "one answer only");
        refused.handle(answer(Decision::Reject)).expect("answered");
        let rest = play(&mut refused, &id);
        assert!(!rest.iter().any(|e| matches!(e, E::ToolStarted { .. })), "a refused command never starts");
        assert!(matches!(rest.last(), Some(E::RunFinished { .. })));
    }

    #[test]
    fn plan_only_ends_and_a_plan_waits() {
        let mut s = State::sample();
        let id = send(&mut s, "Tidy my notes", true);
        assert!(matches!(play(&mut s, &id).last(), Some(E::RunFinished { reason: StopReason::PlanOnly, .. })));
        let id = send(&mut s, "Plan my week", false);
        assert!(matches!(play(&mut s, &id).last(), Some(E::PlanProposed { .. })));
    }

    #[test]
    fn stop_ends_the_run_and_state_survives_a_reload() {
        let mut s = State::sample();
        let id = send(&mut s, "hello", false);
        s.next(&id);
        s.next(&id);
        let raw = serde_json::to_string(&s).expect("saved");
        let mut s: State = serde_json::from_str(&raw).expect("loaded");
        assert_eq!(s.pending(), std::slice::from_ref(&id), "the reply continues after a reload");
        s.handle(M::Interrupt { session: id.clone() }).expect("stopped");
        assert_eq!(play(&mut s, &id).len(), 1);
        assert!(s.pending().is_empty());
        let v = s.handle(M::ListSessions { query: None, limit: None }).expect("list");
        assert_eq!(v[0]["status"], "idle");
    }

    #[test]
    fn replay_rebuilds_the_same_reply() {
        let mut s = State::sample();
        let id = send(&mut s, "Explain quantum computing", false);
        play(&mut s, &id);
        let said: Vec<String> = s
            .replay(&id, 0)
            .into_iter()
            .filter_map(|(_, e)| if let E::TextDelta { text, .. } = e { Some(text) } else { None })
            .collect();
        assert_eq!(said, [samples::QUANTUM]);
    }

    #[test]
    fn full_access_needs_the_phrase_and_search_finds_text() {
        let mut s = State::sample();
        let id = send(&mut s, "zebra crossing", false);
        play(&mut s, &id);
        let ask = |c: &str| M::SetLevel { session: id.clone(), level: Level::Full, confirm: c.into() };
        assert!(s.handle(ask("yes")).is_err());
        assert!(s.handle(ask("I understand")).is_ok());
        let v = s.handle(M::ListSessions { query: Some("ZEBRA".into()), limit: None }).expect("search");
        assert_eq!(v.as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn a_project_keeps_its_chats_files_and_instructions() {
        let mut s = State::sample();
        assert_eq!(s.handle(M::ProjectList).unwrap(), json!([]), "a new visitor starts without projects");
        let id = |v: Value| v["id"].as_str().unwrap().to_string();
        let p = id(s.handle(M::ProjectCreate { name: " Site ".into(), instructions: "x".into(), root: None }).unwrap());
        let session = send(&mut s, "hello", false);
        s.handle(M::SetProject { session: session.clone(), project: Some(p.clone()) }).unwrap();
        s.handle(M::ProjectAddFile { project: p.clone(), name: "a.txt".into(), text: "hi".into() }).unwrap();
        let big = "x".repeat(FILES_LIMIT);
        assert!(s.handle(M::ProjectAddFile { project: p.clone(), name: "b.txt".into(), text: big }).is_err());
        let v = s.handle(M::ProjectGet { project: p.clone() }).unwrap();
        assert_eq!(
            (&v["project"]["name"], &v["files"], &v["chats"][0]["id"]),
            (&json!("Site"), &json!(["a.txt"]), &json!(session))
        );
        s.handle(M::ProjectDelete { project: p, confirm: true }).unwrap();
        assert!(s.handle(M::GetSession { session }).is_err());
    }

    #[test]
    fn a_state_from_an_earlier_version_loses_only_the_made_up_projects() {
        let mut v = serde_json::to_value(State::sample()).unwrap();
        v.as_object_mut().unwrap().remove("version");
        v["projects"] = json!([
            {"id": "1", "name": "Studio website", "root_path": "", "instructions": "Keep copy short. Use the brand blue for one action per screen."},
            {"id": "2", "name": "Studio website", "root_path": "", "instructions": "My own words."},
        ]);
        let mut s: State = serde_json::from_value(v).unwrap();
        s.upgrade();
        assert_eq!(s.projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["2"]);
    }

    #[test]
    fn a_real_model_gets_the_whole_conversation_and_new_versions_replace_old_ones() {
        let mut s = State::sample();
        let id = send(&mut s, "Explain quantum computing", false);
        play(&mut s, &id);
        let hi = |t: &str| vec![Block::Text { text: t.into() }];
        assert_eq!(s.accept(&id, &hi("x"), true), None, "no model is connected yet");
        s.choose(Some(&id), Some(("p".into(), "m".into())));
        assert_eq!(s.accept(&id, &hi("And now?"), true), Some(true));
        assert_eq!(s.accept(&id, &hi("Also this"), true), Some(false), "a run is going on");
        let b = s.brief(&id).unwrap();
        assert_eq!((b.provider.as_str(), b.turns.len()), ("p", 3));
        assert!(s.read_inbox(&id) && !s.read_inbox(&id));
        let (a, v) = s.make(&id, "Page", "html", "1".into());
        assert_eq!((s.make(&id, "Page", "html", "2".into()), v), ((a.clone(), 2), 1));
        s.store(&a, "set", "k", "v").unwrap();
        assert_eq!(s.store(&a, "get", "k", "").unwrap(), "v");
        assert!(s.store(&a, "set", "k", &"x".repeat(STORE_LIMIT)).is_err());
        let raw = serde_json::to_string(&s).unwrap();
        let mut s: State = serde_json::from_str(&raw).unwrap();
        s.upgrade();
        assert!(!s.chat(&id).unwrap().running, "a closed page ends its runs");
    }

    #[test]
    fn long_histories_lose_their_beginning_but_no_call_loses_its_answer() {
        let mut s = State::sample();
        let id = send(&mut s, "hello", false);
        s.choose(Some(&id), Some(("p".into(), "m".into())));
        for i in 0..40 {
            s.say(&id, Role::User, vec![Block::Text { text: format!("q{i}") }]);
            s.say(
                &id,
                Role::Assistant,
                vec![Block::ToolUse { id: format!("{i}"), name: "t".into(), input: json!({}) }],
            );
            s.say(
                &id,
                Role::User,
                vec![Block::ToolResult { id: format!("{i}"), content: "x".repeat(24_000), is_error: false }],
            );
        }
        let h = &s.chat(&id).unwrap().history;
        assert!(h.len() < 60 && matches!(&h[0].1[0], Block::Text { .. }) && h[0].0 == Role::User);
    }

    #[test]
    fn an_attached_file_names_no_chat_and_picks_no_reply() {
        let mut s = State::sample();
        let id = send(&mut s, &format!("{}\nShort question", attachment("python.txt", "a python script")), false);
        let v = s.handle(M::GetSession { session: id.clone() }).unwrap();
        assert_eq!(v["session"]["title"], "Short question");
        assert!(!play(&mut s, &id).iter().any(|e| matches!(e, E::ApprovalNeeded { .. })));
    }
}
