//! Sets up OmniRoute for this computer: a fitting Node.js, the package, a password, a start that
//! only this device can reach, and an API key for Caius.
use crate::http;
use crate::sys::{self, Specs};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const PORT: u16 = 20128;
/// The version this helper was tested with.
const VERSION: &str = "3.8.56";
/// Room the package and Node.js need, in MB.
const ROOM: u64 = 3600;

#[derive(Clone, Default)]
pub struct State {
    pub stage: &'static str,
    pub percent: u32,
    pub note: String,
    pub error: Option<String>,
}

pub struct Omni {
    dir: PathBuf,
    state: Mutex<State>,
    pid: Mutex<Option<u32>>,
}

fn version_fits(v: &str) -> bool {
    let n: Vec<u32> = v.trim().trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect();
    match n[..] {
        [22, b, c] => (b, c) >= (22, 2),
        [a, ..] => (24..27).contains(&a),
        [] => false,
    }
}

fn node_fits(node: &Path) -> bool {
    sys::output(Command::new(node).arg("-v"), 10).is_some_and(|v| version_fits(&v))
}

impl Omni {
    pub fn new(dir: PathBuf) -> Omni {
        Omni { dir, state: Mutex::new(State { stage: "idle", ..State::default() }), pid: Mutex::new(None) }
    }
    fn say(&self, stage: &'static str, percent: u32, note: impl Into<String>) {
        let note = note.into();
        println!("[{percent:>3}%] {note}");
        *sys::lock(&self.state) = State { stage, percent, note, error: None };
    }
    pub fn busy(&self) -> bool {
        !matches!(sys::lock(&self.state).stage, "idle" | "ready" | "failed")
    }
    pub fn up() -> bool {
        http::quick(PORT, "GET", "/login", &[], b"").is_ok_and(|r| r.0 < 500)
    }
    fn saved(&self) -> Value {
        std::fs::read_to_string(self.dir.join("omniroute.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(json!({}))
    }
    fn save(&self, v: &Value) {
        sys::write_private(&self.dir.join("omniroute.json"), &v.to_string());
    }
    fn package(&self) -> PathBuf {
        self.dir.join("omniroute/node_modules/omniroute/bin/omniroute.mjs")
    }
    pub fn view(&self) -> Value {
        let s = sys::lock(&self.state).clone();
        let (saved, up) = (self.saved(), Omni::up());
        json!({
            "stage": if up && !self.busy() { "ready" } else { s.stage }, "percent": s.percent, "note": s.note, "error": s.error,
            "running": up, "installed": self.package().exists(), "password": saved["password"], "key": saved["key"], "port": PORT,
        })
    }

    pub fn setup(&self, specs: &Specs) {
        if let Err(e) = self.steps(specs) {
            println!("Stopped: {e}");
            let mut s = sys::lock(&self.state);
            (s.stage, s.error) = ("failed", Some(e));
        }
    }

    fn steps(&self, specs: &Specs) -> Result<(), String> {
        self.say(
            "check",
            2,
            format!(
                "Looking at this device: {} on {}, {} processor cores, {} GB of memory.",
                specs.os,
                specs.arch,
                specs.cores,
                specs.ram_mb.div_ceil(1024)
            ),
        );
        if Omni::up() {
            self.say("ready", 100, "OmniRoute was already running here.");
            return Ok(());
        }
        if !self.package().exists() && specs.disk_mb > 0 && specs.disk_mb < ROOM {
            return Err(format!(
                "OmniRoute needs about 3.5 GB of free space. This device has {:.1} GB left.",
                specs.disk_mb as f64 / 1024.0
            ));
        }
        if specs.ram_mb > 0 && specs.ram_mb < 1500 {
            return Err("OmniRoute needs a device with at least 2 GB of memory.".into());
        }
        let node = self.node(specs)?;
        if !self.package().exists() {
            self.install(&node)?;
        }
        self.start(&node, specs)
    }

    /// A Node.js that OmniRoute accepts: the one of this computer, or an own copy in our folder.
    fn node(&self, specs: &Specs) -> Result<PathBuf, String> {
        self.say("node", 6, "Looking for Node.js, which OmniRoute runs on.");
        let own = self.dir.join(if cfg!(windows) { "node/node.exe" } else { "node/bin/node" });
        if let Some(n) = [Some(own.clone()), sys::which("node")].into_iter().flatten().find(|n| node_fits(n)) {
            return Ok(n);
        }
        if specs.termux {
            self.say("node", 8, "Installing Node.js with Termux.");
            let ok = Command::new("pkg")
                .args(["install", "-y", "nodejs", "python", "build-essential"])
                .stdin(Stdio::null())
                .status();
            return match (ok.is_ok_and(|s| s.success()), sys::which("node")) {
                (true, Some(n)) if node_fits(&n) => Ok(n),
                _ => Err("Termux could not install Node.js. Run \u{201c}pkg upgrade\u{201d}, then try again.".into()),
            };
        }
        let (os, end) = match specs.os {
            "Windows" => ("win", "zip"),
            "macOS" => ("darwin", "tar.gz"),
            _ => ("linux", "tar.gz"),
        };
        let arch = if specs.arch == "aarch64" { "arm64" } else { "x64" };
        let base = "https://nodejs.org/dist/latest-v24.x";
        let sums = sys::output(
            Command::new("curl").args(["-fsSL", "--proto", "=https", &format!("{base}/SHASUMS256.txt")]),
            60,
        )
        .ok_or("nodejs.org could not be reached. Check the internet connection.")?;
        let tail = format!("-{os}-{arch}.{end}");
        let (sum, file) = sums
            .lines()
            .filter_map(|l| l.split_once("  "))
            .find(|(_, f)| f.starts_with("node-v") && f.ends_with(&tail))
            .ok_or("There is no Node.js for this kind of computer.")?;
        let pack = self.dir.join(file);
        self.say("node", 9, format!("Downloading Node.js ({}).", file.split('-').nth(1).unwrap_or("")));
        let mut c = Command::new("curl");
        c.args(["-fsSL", "--proto", "=https", "-o"]).arg(&pack).arg(format!("{base}/{file}"));
        let mut child = sys::quiet(&mut c).spawn().map_err(|e| format!("curl did not start: {e}"))?;
        let done = loop {
            if let Ok(Some(s)) = child.try_wait() {
                break s.success();
            }
            let got = std::fs::metadata(&pack).map_or(0, |m| m.len());
            sys::lock(&self.state).percent = 9 + (got * 16 / 55_000_000).min(16) as u32;
            sleep(Duration::from_millis(300));
        };
        let bytes = std::fs::read(&pack).unwrap_or_default();
        let real: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if !done || real != sum {
            let _ = std::fs::remove_file(&pack);
            return Err("The download of Node.js was incomplete or changed on its way. Try again.".into());
        }
        self.say("node", 26, "Unpacking Node.js.");
        let to = self.dir.join("node.new");
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        let ok =
            sys::quiet(Command::new("tar").arg("-xf").arg(&pack).arg("-C").arg(&to).args(["--strip-components", "1"]))
                .status();
        let _ = std::fs::remove_file(&pack);
        if !ok.is_ok_and(|s| s.success()) {
            return Err("Node.js could not be unpacked.".into());
        }
        let _ = std::fs::remove_dir_all(self.dir.join("node"));
        std::fs::rename(&to, self.dir.join("node")).map_err(|e| e.to_string())?;
        if node_fits(&own) { Ok(own) } else { Err("The new Node.js does not run on this computer.".into()) }
    }

    fn install(&self, node: &Path) -> Result<(), String> {
        self.say("install", 30, format!("Downloading OmniRoute {VERSION}. This is the long part: a few minutes."));
        let to = self.dir.join("omniroute");
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        let _ = std::fs::write(to.join("package.json"), "{\"private\":true}");
        let home = node.parent().unwrap_or(Path::new("."));
        // npm belongs to its Node.js. Our own copy brings one along.
        let cli = ["../lib/node_modules/npm/bin/npm-cli.js", "node_modules/npm/bin/npm-cli.js"]
            .iter()
            .map(|p| home.join(p))
            .find(|p| p.exists());
        let mut c = match cli {
            Some(p) => {
                let mut c = Command::new(node);
                c.arg(p);
                c
            }
            None => Command::new(sys::which("npm").ok_or("npm is missing next to Node.js.")?),
        };
        let log = std::fs::File::create(self.dir.join("install.log")).map_err(|e| e.to_string())?;
        c.args(["install", &format!("omniroute@{VERSION}"), "--no-audit", "--no-fund", "--loglevel", "error"])
            .current_dir(&to)
            .env("PATH", sys::path_with(home))
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log);
        let mut child = sys::hidden(&mut c).spawn().map_err(|e| format!("npm did not start: {e}"))?;
        let began = Instant::now();
        let ok = loop {
            if let Ok(Some(s)) = child.try_wait() {
                break s.success();
            }
            // npm tells no progress, so the folders it has made so far stand in for it.
            let made = std::fs::read_dir(to.join("node_modules")).map_or(0, |d| d.count()) as u64;
            let by_time = began.elapsed().as_secs().min(300) / 5;
            sys::lock(&self.state).percent = 30 + ((made * 30 / 900).min(30) + (by_time / 3).min(20)) as u32;
            sleep(Duration::from_millis(700));
        };
        if ok && self.package().exists() {
            return Ok(());
        }
        let log = std::fs::read_to_string(self.dir.join("install.log")).unwrap_or_default();
        let last: Vec<&str> = log.lines().filter(|l| l.contains("rror")).take(2).collect();
        Err(format!("OmniRoute could not be installed. {}", last.join(" ").chars().take(300).collect::<String>()))
    }

    fn start(&self, node: &Path, specs: &Specs) -> Result<(), String> {
        self.say("start", 84, "Starting OmniRoute with settings that fit this device.");
        let mut saved = self.saved();
        let fresh = saved["password"].as_str().is_none();
        if fresh {
            saved["password"] = sys::secret(14).into();
            self.save(&saved);
        }
        // A quarter of the memory, within what OmniRoute can use.
        let heap = (specs.ram_mb / 4).clamp(512, 2048);
        let home = node.parent().unwrap_or(Path::new("."));
        let log = std::fs::File::create(self.dir.join("omniroute.log")).map_err(|e| e.to_string())?;
        let mut c = Command::new(node);
        c.arg(self.package())
            .arg("--no-open")
            .current_dir(&self.dir)
            .env("PATH", sys::path_with(home))
            .env("PORT", PORT.to_string())
            // Without this it would answer every device in the network.
            .env("OMNIROUTE_SERVER_HOST", "127.0.0.1")
            .env("HOSTNAME", "127.0.0.1")
            .env("DATA_DIR", self.dir.join("omniroute-data"))
            .env("INITIAL_PASSWORD", saved["password"].as_str().unwrap_or(""))
            .env("NODE_OPTIONS", format!("--max-old-space-size={heap}"))
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log);
        let mut child = sys::apart(&mut c).spawn().map_err(|e| format!("OmniRoute did not start: {e}"))?;
        *sys::lock(&self.pid) = Some(child.id());
        for n in 0..240 {
            if Omni::up() {
                break;
            }
            if n == 239 || matches!(child.try_wait(), Ok(Some(_))) {
                let log = std::fs::read_to_string(self.dir.join("omniroute.log")).unwrap_or_default();
                let tail: Vec<&str> = log.lines().rev().take(3).collect();
                return Err(format!(
                    "OmniRoute stopped while starting. {}",
                    tail.into_iter().rev().collect::<Vec<_>>().join(" ")
                ));
            }
            sys::lock(&self.state).percent = 84 + (n / 12).min(10);
            sleep(Duration::from_millis(500));
        }
        // Collect the process when it ends, so no zombie stays behind.
        std::thread::spawn(move || child.wait());
        self.say("start", 96, "Making a key so that Caius may use OmniRoute.");
        if self.saved()["key"].as_str().is_none()
            && let Some(k) = self.make_key()
        {
            let mut s = self.saved();
            s["key"] = k.into();
            self.save(&s);
        }
        self.say("ready", 100, "OmniRoute is ready.");
        Ok(())
    }

    /// Sign in to the dashboard with the password this helper made. Returns its cookies.
    pub fn sign_in(&self) -> Option<Vec<String>> {
        let body = json!({"password": self.saved()["password"].as_str()?}).to_string();
        let h = [
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Origin".into(), format!("http://127.0.0.1:{PORT}")),
        ];
        let (status, headers, _) = http::quick(PORT, "POST", "/api/auth/login", &h, body.as_bytes()).ok()?;
        let c: Vec<String> =
            headers.into_iter().filter(|h| h.0.eq_ignore_ascii_case("set-cookie")).map(|h| h.1).collect();
        (status == 200 && !c.is_empty()).then_some(c)
    }

    fn make_key(&self) -> Option<String> {
        let cookies: Vec<String> =
            self.sign_in()?.iter().filter_map(|c| c.split(';').next().map(str::to_string)).collect();
        let h = [
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Origin".into(), format!("http://127.0.0.1:{PORT}")),
            ("Cookie".into(), cookies.join("; ")),
        ];
        let (_, _, text) = http::quick(PORT, "POST", "/api/keys", &h, br#"{"name":"Caius"}"#).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        [&v["key"], &v["apiKey"], &v["data"]["key"], &v["key"]["key"]]
            .iter()
            .find_map(|k| k.as_str().map(str::to_string))
    }

    pub fn stop(&self) {
        if let Some(pid) = sys::lock(&self.pid).take() {
            sys::end(pid);
        }
        let mut s = sys::lock(&self.state);
        *s = State { stage: "idle", ..State::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::version_fits;

    #[test]
    fn only_versions_omniroute_supports_are_used() {
        for good in ["v22.22.2", "v22.30.0", "v24.0.0", "v26.9.1"] {
            assert!(version_fits(good), "{good}");
        }
        for bad in ["v20.19.0", "v22.22.1", "v22.5.0", "v23.4.0", "v27.0.0", "", "x"] {
            assert!(!version_fits(bad), "{bad}");
        }
    }
}
