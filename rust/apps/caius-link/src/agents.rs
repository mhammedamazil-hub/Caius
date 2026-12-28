//! Your own Claude, ChatGPT and Google plans, through the makers' official programs.
//! You sign in inside those programs, on the makers' own pages. The sign-in stays with them:
//! this helper asks only whether you are signed in, and passes your messages to the program.
use crate::sys;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    bin: &'static str,
    unix: &'static str,
    windows: &'static str,
    login: &'static [&'static str],
    logout: &'static [&'static str],
    models: &'static [&'static str],
}

pub const ALL: [Agent; 3] = [
    Agent {
        id: "codex",
        name: "Codex",
        bin: "codex",
        unix: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        windows: "irm https://chatgpt.com/codex/install.ps1 | iex",
        login: &["login"],
        logout: &["logout"],
        models: &["default"],
    },
    Agent {
        id: "claude",
        name: "Claude Code",
        bin: "claude",
        unix: "curl -fsSL https://claude.ai/install.sh | bash",
        windows: "irm https://claude.ai/install.ps1 | iex",
        login: &["auth", "login"],
        logout: &["auth", "logout"],
        models: &["sonnet", "opus", "haiku"],
    },
    Agent {
        id: "antigravity",
        name: "Antigravity",
        bin: "agy",
        unix: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        windows: "irm https://antigravity.google/cli/install.ps1 | iex",
        login: &["login"],
        logout: &["logout"],
        models: &["default"],
    },
];

#[derive(Default, Clone)]
pub struct Job {
    /// "install" or "login" while one runs.
    pub doing: &'static str,
    pub url: String,
    pub error: String,
}

type Seen = (Instant, Value);

#[derive(Default)]
pub struct Agents {
    jobs: Mutex<[Job; 3]>,
    seen: Mutex<[Option<Seen>; 3]>,
}

/// The first e-mail address in a text.
fn email(t: &str) -> String {
    t.split(|c: char| c.is_whitespace() || "()<>\"',".contains(c))
        .find(|w| w.contains('@') && w.contains('.'))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .unwrap_or_default()
}

/// Ask the program whether someone is signed in: (yes, account, plan).
fn status(a: &Agent, bin: &Path) -> (bool, String, String) {
    match a.id {
        "claude" => {
            let t = sys::run(Command::new(bin).args(["auth", "status"]), 15).map(|r| r.1).unwrap_or_default();
            let v: Value = t.find('{').and_then(|i| serde_json::from_str(t[i..].trim()).ok()).unwrap_or_default();
            let word = |k: &str| v[k].as_str().unwrap_or("").to_string();
            (v["loggedIn"] == true, word("email"), word("subscriptionType"))
        }
        "codex" => match sys::run(Command::new(bin).args(["login", "status"]), 15) {
            Some((true, _)) => {
                let (who, plan) = codex_account(bin).unwrap_or_default();
                (true, who, plan)
            }
            _ => (false, String::new(), String::new()),
        },
        _ => match sys::run(Command::new(bin).args(["login", "--status"]), 15) {
            Some((true, t)) => (true, email(&t), String::new()),
            _ => (false, String::new(), String::new()),
        },
    }
}

/// Codex tells account and plan over its own small protocol.
fn codex_account(bin: &Path) -> Option<(String, String)> {
    let mut c = Command::new(bin);
    c.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = sys::hidden(&mut c).spawn().ok()?;
    let mut to = child.stdin.take()?;
    let from = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(from).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&l)
                && v["id"] == 2
            {
                let _ = tx.send(v["result"]["account"].clone());
                return;
            }
        }
    });
    for m in [
        json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "caius-link", "title": "Caius", "version": env!("CARGO_PKG_VERSION")}}}),
        json!({"method": "initialized"}),
        json!({"id": 2, "method": "account/read", "params": {"refreshToken": false}}),
    ] {
        writeln!(to, "{m}").ok()?;
    }
    let v = rx.recv_timeout(Duration::from_secs(8)).ok();
    let _ = child.kill();
    let _ = child.wait();
    let v = v?;
    let word = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Some((word("email"), word("planType")))
}

impl Agents {
    pub fn view(&self) -> Value {
        let list = ALL.iter().enumerate().map(|(i, a)| {
            let job = sys::lock(&self.jobs)[i].clone();
            let known = sys::lock(&self.seen)[i].clone().filter(|s| s.0.elapsed() < Duration::from_secs(if job.doing.is_empty() { 20 } else { 2 }));
            let v = known.map(|k| k.1).unwrap_or_else(|| {
                let bin = sys::which(a.bin);
                let (on, account, plan) = bin.as_deref().map(|b| status(a, b)).unwrap_or_default();
                let v = json!({"installed": bin.is_some(), "signed_in": on, "account": account, "plan": plan});
                sys::lock(&self.seen)[i] = Some((Instant::now(), v.clone()));
                v
            });
            json!({
                "id": a.id, "name": a.name, "installed": v["installed"], "signed_in": v["signed_in"], "account": v["account"], "plan": v["plan"],
                "doing": job.doing, "url": job.url, "error": job.error,
                "models": a.models.iter().map(|m| format!("{}/{m}", a.id)).collect::<Vec<_>>(),
            })
        });
        list.collect()
    }

    fn job(&self, i: usize, f: impl FnOnce(&mut Job)) {
        f(&mut sys::lock(&self.jobs)[i]);
        sys::lock(&self.seen)[i] = None;
    }

    /// Install the official program if it is missing, then open its own sign-in.
    pub fn connect(&self, i: usize) {
        let a = &ALL[i];
        if !sys::lock(&self.jobs)[i].doing.is_empty() {
            return;
        }
        if sys::which(a.bin).is_none() {
            self.job(i, |j| *j = Job { doing: "install", ..Job::default() });
            let done = if cfg!(windows) {
                sys::run(
                    Command::new("powershell").args([
                        "-NoProfile",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-Command",
                        a.windows,
                    ]),
                    900,
                )
            } else {
                sys::run(Command::new("sh").args(["-c", a.unix]), 900)
            };
            if sys::which(a.bin).is_none() {
                let why = done.map(|d| d.1).unwrap_or_default();
                let last = why
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .chars()
                    .take(200)
                    .collect::<String>();
                return self.job(i, |j| {
                    *j = Job { error: format!("{} could not be installed. {last}", a.name), ..Job::default() }
                });
            }
        }
        let Some(bin) = sys::which(a.bin) else { return };
        self.job(i, |j| *j = Job { doing: "login", ..Job::default() });
        let mut c = Command::new(&bin);
        c.args(a.login).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let Ok(mut child) = sys::hidden(&mut c).spawn() else {
            return self.job(i, |j| *j = Job { error: format!("{} did not start.", a.name), ..Job::default() });
        };
        // The program opens the browser itself. Its address is kept in case that did not work.
        let mut parts: Vec<Box<dyn Read + Send>> = vec![];
        parts.extend(child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>));
        parts.extend(child.stderr.take().map(|o| Box::new(o) as Box<dyn Read + Send>));
        std::thread::scope(|s| {
            for p in parts {
                s.spawn(move || {
                    for l in BufReader::new(p).lines().map_while(Result::ok) {
                        if let Some(u) = l.split_whitespace().find(|w| w.starts_with("https://")) {
                            self.job(i, |j| j.url = u.to_string());
                        }
                    }
                });
            }
            let until = Instant::now() + Duration::from_secs(600);
            while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(500));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        let on = status(a, &bin).0;
        self.job(i, |j| {
            *j = Job {
                error: if on { String::new() } else { "The sign-in was not completed.".into() },
                ..Job::default()
            }
        });
    }

    pub fn disconnect(&self, i: usize) {
        if let Some(b) = sys::which(ALL[i].bin) {
            let _ = sys::run(Command::new(b).args(ALL[i].logout), 30);
        }
        self.job(i, |j| *j = Job::default());
    }
}

/// A chat as one prompt: (rules, conversation).
fn prompt(v: &Value) -> (String, String) {
    let text = |c: &Value| match c {
        Value::String(s) => s.clone(),
        c => c.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
    };
    let (mut rules, mut talk) = (vec![], vec![]);
    for m in v["messages"].as_array().into_iter().flatten() {
        match m["role"].as_str().unwrap_or("") {
            "system" | "developer" => rules.push(text(&m["content"])),
            "assistant" => talk.push(("Assistant", text(&m["content"]))),
            _ => talk.push(("User", text(&m["content"]))),
        }
    }
    let said = match &talk[..] {
        [(_, only)] => only.clone(),
        all => {
            let lines: Vec<String> = all.iter().map(|(who, t)| format!("{who}: {t}")).collect();
            format!(
                "This is the conversation so far.\n\n{}\n\nWrite the assistant's next message only, without a name in front.",
                lines.join("\n\n")
            )
        }
    };
    (rules.join("\n\n"), said)
}

/// The words in one line of a program's output.
fn piece(id: &str, line: &str) -> Result<String, String> {
    if id == "antigravity" {
        return Ok(format!("{line}\n"));
    }
    let v: Value = serde_json::from_str(line).unwrap_or_default();
    if id == "claude" {
        let d = &v["event"]["delta"];
        if v["type"] == "result" && v["is_error"] == true {
            return Err(v["result"].as_str().unwrap_or("Claude Code reported an error.").into());
        }
        return Ok(if v["type"] == "stream_event" && d["type"] == "text_delta" {
            d["text"].as_str().unwrap_or("").into()
        } else {
            String::new()
        });
    }
    match v["type"].as_str().unwrap_or("") {
        "item.completed" if v["item"]["type"] == "agent_message" => Ok(v["item"]["text"].as_str().unwrap_or("").into()),
        "turn.failed" | "error" => {
            Err(v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("Codex reported an error.").into())
        }
        _ => Ok(String::new()),
    }
}

/// Answer a chat request in OpenAI's form by running the official program.
pub fn chat(v: &Value, dir: &Path, s: &mut TcpStream) -> std::io::Result<()> {
    let model = v["model"].as_str().unwrap_or("");
    let (id, model) = model.split_once('/').unwrap_or((model, "default"));
    let mut tell = |v: Value| s.write_all(format!("data: {v}\n\n").as_bytes()).and_then(|()| s.flush());
    let mut bad = |t: String| tell(json!({"error": {"message": t}}));
    let safe = model.len() < 80
        && model.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        && !model.starts_with('-');
    let Some(a) = ALL.iter().find(|a| a.id == id && safe) else { return bad("Unknown model.".into()) };
    let Some(bin) = sys::which(a.bin) else { return bad(format!("{} is not installed on this computer.", a.name)) };
    let (rules, said) = prompt(v);
    // An empty folder, so the program finds nothing of yours to read.
    let empty: PathBuf = dir.join("empty");
    let _ = std::fs::create_dir_all(&empty);
    let mut c = Command::new(bin);
    c.current_dir(&empty).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // With a key in the environment the program would use that instead of your plan.
    for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "CODEX_API_KEY", "GEMINI_API_KEY"] {
        c.env_remove(k);
    }
    let input = match a.id {
        "claude" => {
            c.args([
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--no-session-persistence",
                "--tools",
                "",
                "--model",
                model,
            ]);
            c.args(["--system-prompt", &rules]);
            said
        }
        "codex" => {
            c.args(["exec", "--json", "--ephemeral", "--skip-git-repo-check", "--sandbox", "read-only"]);
            if model != "default" {
                c.args(["--model", model]);
            }
            c.arg("-");
            format!("{rules}\n\n---\n\n{said}")
        }
        _ => {
            c.args(["-p", &format!("{rules}\n\n---\n\n{said}")]);
            String::new()
        }
    };
    let mut child = match sys::hidden(&mut c).spawn() {
        Ok(c) => c,
        Err(e) => return bad(format!("{} did not start: {e}", a.name)),
    };
    if let Some(mut i) = child.stdin.take() {
        std::thread::spawn(move || i.write_all(input.as_bytes()));
    }
    let err = child.stderr.take().map(|e| {
        std::thread::spawn(move || {
            let mut t = String::new();
            let _ = e.take(64 * 1024).read_to_string(&mut t);
            t
        })
    });
    let mut said_any = false;
    if let Some(o) = child.stdout.take() {
        for l in BufReader::new(o).lines().map_while(Result::ok) {
            let sent = match piece(a.id, &l) {
                Ok(t) if t.is_empty() => continue,
                Ok(t) => {
                    said_any = true;
                    tell(json!({"choices": [{"index": 0, "delta": {"content": t}}]}))
                }
                Err(e) => {
                    said_any = true;
                    tell(json!({"error": {"message": e}}))
                }
            };
            if sent.is_err() {
                // The page has stopped listening, so the program can stop too.
                let _ = child.kill();
                break;
            }
        }
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    if !ok && !said_any {
        let t = err.and_then(|e| e.join().ok()).unwrap_or_default();
        let last = t.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("It gave no reason.");
        tell(
            json!({"error": {"message": format!("{} could not answer. {}", a.name, last.chars().take(300).collect::<String>())}}),
        )?;
    }
    s.write_all(b"data: [DONE]\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chats_become_prompts_and_lines_become_words() {
        let one = json!({"messages": [{"role": "system", "content": "Be kind"}, {"role": "user", "content": [{"type": "text", "text": "Hi"}]}]});
        assert_eq!(prompt(&one), ("Be kind".into(), "Hi".into()));
        let two = json!({"messages": [{"role": "user", "content": "A"}, {"role": "assistant", "content": "B"}, {"role": "user", "content": "C"}]});
        assert!(prompt(&two).1.contains("User: A\n\nAssistant: B\n\nUser: C"));
        let l = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hey"}}}"#;
        assert_eq!(piece("claude", l).unwrap(), "Hey");
        assert_eq!(
            piece("codex", r#"{"type":"item.completed","item":{"type":"agent_message","text":"Yo"}}"#).unwrap(),
            "Yo"
        );
        assert_eq!(piece("codex", r#"{"type":"turn.failed","error":{"message":"limit"}}"#).unwrap_err(), "limit");
        assert_eq!(piece("claude", "not json").unwrap(), "");
    }

    #[test]
    fn an_account_is_found_in_plain_text() {
        assert_eq!(email("Signed in as me@x.org (Google)"), "me@x.org");
        assert_eq!(email("Signed in"), "");
    }
}
