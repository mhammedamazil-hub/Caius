//! Caius Link: a small helper on your own computer. The web version of Caius uses it to set up
//! OmniRoute, to reach local AI servers, and to use your Claude, ChatGPT or Google plan through
//! the makers' official programs. It listens on this device only, answers only the web address
//! it was set up for, and needs the pairing code of your browser.
#![forbid(unsafe_code)]

mod agents;
mod http;
mod omni;
mod sys;

use http::{Request, begin, find, pour};
use serde_json::{Value, json};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

const PORT: u16 = 20129;
/// Shows OmniRoute's pages inside Caius.
const VIEW: u16 = 20130;
/// Servers a page may reach through this helper: (port, name).
const LOCAL: [(u16, &str); 5] =
    [(11434, "Ollama"), (1234, "LM Studio"), (8080, "llama.cpp"), (1337, "Jan"), (omni::PORT, "OmniRoute")];

struct Link {
    origin: String,
    code: String,
    dir: PathBuf,
    specs: sys::Specs,
    omni: omni::Omni,
    agents: agents::Agents,
}

/// Compare without telling by the time it takes how much was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && !a.is_empty() && a.bytes().zip(b.bytes()).fold(0, |n, (x, y)| n | (x ^ y)) == 0
}

/// Only names of this computer. Another name would mean that a website points at us.
fn at_home(r: &Request, port: u16) -> bool {
    [format!("127.0.0.1:{port}"), format!("localhost:{port}")].iter().any(|h| r.header("host").eq_ignore_ascii_case(h))
}

impl Link {
    fn cors(&self) -> Vec<(&'static str, String)> {
        vec![
            ("Access-Control-Allow-Origin", self.origin.clone()),
            ("Access-Control-Allow-Headers", "authorization, content-type, x-local-key".into()),
            ("Access-Control-Allow-Methods", "GET, POST, OPTIONS".into()),
            ("Access-Control-Allow-Private-Network", "true".into()),
            ("Access-Control-Max-Age", "600".into()),
            ("Vary", "Origin".into()),
        ]
    }
    fn json(&self, s: &mut TcpStream, status: u16, v: &Value) -> std::io::Result<()> {
        let mut h = self.cors();
        h.push(("Content-Type", "application/json".into()));
        begin(s, status, &h)?;
        s.write_all(v.to_string().as_bytes())
    }

    fn status(&self) -> Value {
        // Asked at the same time, because a missing server takes a moment to be missed.
        let local: Vec<Value> = std::thread::scope(|sc| {
            let all: Vec<_> = LOCAL
                .iter()
                .filter(|l| l.0 != omni::PORT)
                .map(|(port, name)| {
                    sc.spawn(move || {
                        let (_, _, t) =
                            http::quick(*port, "GET", "/v1/models", &[], b"").ok().filter(|r| r.0 == 200)?;
                        let v: Value = serde_json::from_str(&t).ok()?;
                        let models: Vec<&str> = v["data"].as_array()?.iter().filter_map(|m| m["id"].as_str()).collect();
                        Some(json!({"name": name, "port": port, "models": models}))
                    })
                })
                .collect();
            all.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
        });
        json!({
            "version": env!("CARGO_PKG_VERSION"), "os": self.specs.os, "arch": self.specs.arch, "cores": self.specs.cores,
            "ram_mb": self.specs.ram_mb, "disk_mb": self.specs.disk_mb, "omniroute": self.omni.view(), "agents": self.agents.view(), "local": local,
        })
    }

    fn serve(self: &Arc<Link>, mut s: TcpStream) -> std::io::Result<()> {
        let r = Request::read(&s)?;
        let page = r.header("origin");
        if !at_home(&r, PORT) || (!page.is_empty() && page != self.origin) {
            return begin(&mut s, 403, &[]);
        }
        if r.method == "OPTIONS" {
            return begin(&mut s, 204, &self.cors());
        }
        let code = r.header("authorization").strip_prefix("Bearer ").unwrap_or("");
        if !same(code, &self.code) {
            return self.json(
                &mut s,
                401,
                &json!({"error": "This browser is not paired with Caius Link. Run the setup again."}),
            );
        }
        let path = r.target.split('?').next().unwrap_or("/").to_string();
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let me = self.clone();
        match (r.method.as_str(), &parts[..]) {
            ("GET", ["status"]) => self.json(&mut s, 200, &self.status()),
            ("POST", ["omniroute", "setup"]) => {
                if !self.omni.busy() {
                    std::thread::spawn(move || me.omni.setup(&me.specs));
                }
                self.json(&mut s, 200, &json!({}))
            }
            ("POST", ["omniroute", "stop"]) => {
                self.omni.stop();
                self.json(&mut s, 200, &json!({}))
            }
            ("POST", ["agents", id, what @ ("connect" | "disconnect")]) => {
                let Some(i) = agents::ALL.iter().position(|a| a.id == *id) else {
                    return self.json(&mut s, 404, &json!({"error": "Unknown program."}));
                };
                if *what == "connect" {
                    std::thread::spawn(move || me.agents.connect(i));
                } else {
                    self.agents.disconnect(i);
                }
                self.json(&mut s, 200, &json!({}))
            }
            ("POST", ["quit"]) => {
                self.json(&mut s, 200, &json!({}))?;
                s.shutdown(std::net::Shutdown::Write)?;
                std::process::exit(0);
            }
            ("POST", ["v1", "chat", "completions"]) => {
                let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
                let mut h = self.cors();
                h.push(("Content-Type", "text/event-stream; charset=utf-8".into()));
                begin(&mut s, 200, &h)?;
                agents::chat(&v, &self.dir, &mut s)
            }
            (_, ["local", port, rest @ ..]) => {
                let Some(port) = port.parse::<u16>().ok().filter(|p| LOCAL.iter().any(|l| l.0 == *p)) else {
                    return self.json(&mut s, 404, &json!({"error": "Unknown local server."}));
                };
                let mut h = vec![
                    ("Host".to_string(), format!("127.0.0.1:{port}")),
                    ("Connection".into(), "close".into()),
                    ("Content-Type".into(), "application/json".into()),
                ];
                if !r.header("x-local-key").is_empty() {
                    h.push(("Authorization".into(), format!("Bearer {}", r.header("x-local-key"))));
                }
                let mut a = match http::send(port, "1.0", &r.method, &format!("/{}", rest.join("/")), &h, &r.body) {
                    Ok(a) => a,
                    Err(_) => return self.json(&mut s, 502, &json!({"error": "This server is not running."})),
                };
                let mut h = self.cors();
                h.push(("Content-Type", find(&a.headers, "content-type").unwrap_or("application/json").into()));
                begin(&mut s, a.status, &h)?;
                pour(&mut a.body, &mut s)
            }
            _ => self.json(&mut s, 404, &json!({"error": "Unknown request."})),
        }
    }

    /// Pass OmniRoute's pages on so that Caius, and only Caius, can show them in a frame.
    fn view(&self, mut s: TcpStream) -> std::io::Result<()> {
        let r = Request::read(&s)?;
        if !at_home(&r, VIEW) {
            return begin(&mut s, 403, &[]);
        }
        let (here, there) = (format!("127.0.0.1:{VIEW}"), format!("127.0.0.1:{}", omni::PORT));
        // The first visit signs in with the password this helper made.
        if let Some(code) = r.target.strip_prefix("/caius-open?code=") {
            let mut h = vec![("Location", "/dashboard".to_string())];
            if same(code, &self.code) {
                h.extend(self.omni.sign_in().into_iter().flatten().map(|c| ("Set-Cookie", framed(&c))));
            }
            return begin(&mut s, 302, &h);
        }
        let home = |v: &str| v.replace(&here, &there).replace(&format!("localhost:{VIEW}"), &there);
        let mut h: Vec<(String, String)> = r
            .headers
            .iter()
            .filter(|h| !["connection", "content-length", "host"].iter().any(|k| h.0.eq_ignore_ascii_case(k)))
            .map(|(k, v)| {
                (
                    k.clone(),
                    if k.eq_ignore_ascii_case("origin") || k.eq_ignore_ascii_case("referer") {
                        home(v)
                    } else {
                        v.clone()
                    },
                )
            })
            .collect();
        h.push(("Host".into(), there.clone()));
        let up = r.header("upgrade").eq_ignore_ascii_case("websocket");
        h.push(("Connection".into(), if up { "Upgrade" } else { "close" }.into()));
        let mut a = http::send(omni::PORT, "1.1", &r.method, &r.target, &h, &r.body)?;
        let mut out = format!("HTTP/1.1 {} OK\r\n", a.status);
        for (k, v) in &a.headers {
            let line = match k.to_ascii_lowercase().as_str() {
                "x-frame-options" | "strict-transport-security" => continue,
                "content-security-policy" => {
                    v.replace("frame-ancestors 'none'", &format!("frame-ancestors {}", self.origin))
                }
                "location" => v.replace(&there, &here).replace(&format!("localhost:{}", omni::PORT), &here),
                "set-cookie" => framed(v),
                _ => v.clone(),
            };
            out.push_str(&format!("{k}: {line}\r\n"));
        }
        s.write_all(format!("{out}\r\n").as_bytes())?;
        if up {
            let mut back = a.body.get_ref().try_clone()?;
            let mut from = s.try_clone()?;
            from.set_read_timeout(None)?;
            std::thread::spawn(move || pour(&mut from, &mut back));
        }
        pour(&mut a.body, &mut s)
    }
}

/// A cookie that also works while its page is shown inside another one.
fn framed(cookie: &str) -> String {
    let keep: Vec<&str> = cookie
        .split(';')
        .map(str::trim)
        .filter(|p| {
            !p.to_ascii_lowercase().starts_with("samesite")
                && !p.eq_ignore_ascii_case("secure")
                && !p.eq_ignore_ascii_case("partitioned")
        })
        .collect();
    format!("{}; SameSite=None; Secure; Partitioned", keep.join("; "))
}

fn listen(port: u16, f: impl Fn(TcpStream) + Send + Sync + 'static) -> std::io::Result<()> {
    let l = TcpListener::bind(("127.0.0.1", port))?;
    let f = Arc::new(f);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let f = f.clone();
            std::thread::spawn(move || f(s));
        }
    });
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let dir = match std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        Some(d) => PathBuf::from(d).join("Caius").join("link"),
        None => sys::home().join(".caius/link"),
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("{} cannot be made: {e}", dir.display());
        std::process::exit(1);
    }
    // Started without words, it goes on as it was set up.
    let saved: Value = std::fs::read_to_string(dir.join("link.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let pick = |k: &str| arg(&format!("--{k}")).or(saved[k].as_str().map(str::to_string)).unwrap_or_default();
    let (origin, code) = (pick("origin").trim_end_matches('/').to_string(), pick("code"));
    if origin.is_empty() || code.len() < 8 {
        eprintln!("Start the setup from the Caius page in your browser. It gives you the line to run.");
        std::process::exit(2);
    }
    // An older one makes room for the new one.
    if let Some(old) = saved["code"].as_str() {
        let h = [("Authorization".to_string(), format!("Bearer {old}"))];
        if http::quick(PORT, "POST", "/quit", &h, b"").is_ok() {
            std::thread::sleep(Duration::from_millis(400));
        }
    }
    sys::write_private(&dir.join("link.json"), &json!({"origin": origin, "code": code}).to_string());
    if args.iter().any(|a| a == "--background") {
        let log = std::fs::File::create(dir.join("link.log")).ok();
        let mut c = Command::new(std::env::current_exe().unwrap_or_default());
        c.stdin(Stdio::null())
            .stdout(log.as_ref().and_then(|l| l.try_clone().ok()).map_or_else(Stdio::null, Stdio::from))
            .stderr(log.map_or_else(Stdio::null, Stdio::from));
        if let Err(e) = sys::apart(&mut c).spawn() {
            eprintln!("Caius Link did not start: {e}");
            std::process::exit(1);
        }
        return;
    }
    let link = Arc::new(Link {
        specs: sys::specs(&dir),
        omni: omni::Omni::new(dir.clone()),
        agents: agents::Agents::default(),
        origin,
        code,
        dir,
    });
    let (a, b) = (link.clone(), link.clone());
    let ok = listen(PORT, move |s| drop(a.serve(s))).and_then(|()| listen(VIEW, move |s| drop(b.view(s))));
    if let Err(e) = ok {
        eprintln!("Port {PORT} or {VIEW} is in use by another program: {e}");
        std::process::exit(1);
    }
    println!("Caius Link is running for {}. It listens on this device only.", link.origin);
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_must_match_whole() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd") && !same("abc", "ab") && !same("", ""));
    }
    #[test]
    fn cookies_work_inside_a_frame() {
        assert_eq!(
            framed("a=1; Path=/; HttpOnly; SameSite=Lax"),
            "a=1; Path=/; HttpOnly; SameSite=None; Secure; Partitioned"
        );
    }
}
