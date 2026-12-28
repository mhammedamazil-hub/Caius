//! What differs between systems: finding programs, starting them quietly, and the device's specs.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct Specs {
    pub os: &'static str,
    pub arch: &'static str,
    pub cores: usize,
    /// 0 when unknown
    pub ram_mb: u64,
    pub disk_mb: u64,
    pub termux: bool,
}

pub fn specs(dir: &Path) -> Specs {
    let num = |s: Option<String>| s.and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    let ram_mb = if cfg!(target_os = "macos") {
        num(output(Command::new("sysctl").args(["-n", "hw.memsize"]), 5)) >> 20
    } else if cfg!(windows) {
        num(powershell("(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory")) >> 20
    } else {
        let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        num(info.lines().find_map(|l| l.strip_prefix("MemTotal:")).map(str::to_string)) >> 10
    };
    let disk_mb = if cfg!(windows) {
        num(powershell("(Get-PSDrive ($env:LOCALAPPDATA.Substring(0,1))).Free")) >> 20
    } else {
        let t = output(Command::new("df").arg("-Pk").arg(dir), 5).unwrap_or_default();
        num(t.lines().nth(1).and_then(|l| l.split_whitespace().nth(3)).map(str::to_string)) >> 10
    };
    let termux = std::env::var("PREFIX").is_ok_and(|p| p.contains("com.termux"));
    Specs {
        os: match std::env::consts::OS {
            "macos" => "macOS",
            "windows" => "Windows",
            _ if termux => "Android",
            _ => "Linux",
        },
        arch: std::env::consts::ARCH,
        cores: std::thread::available_parallelism().map_or(1, usize::from),
        ram_mb,
        disk_mb,
        termux,
    }
}

pub fn powershell(script: &str) -> Option<String> {
    output(Command::new("powershell").args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script]), 20)
}

/// Keep a console window from appearing on Windows.
pub fn hidden(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

pub fn quiet(c: &mut Command) -> &mut Command {
    hidden(c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

/// Start a program that outlives the window this one was started from.
pub fn apart(c: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    hidden(c)
}

/// End a program started with `apart`, together with what it started.
pub fn end(pid: u32) {
    let _ = if cfg!(windows) {
        quiet(Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()])).status()
    } else {
        quiet(Command::new("kill").args(["-TERM", "--", &format!("-{pid}")])).status()
    };
}

/// What a short command prints, if it succeeds in time.
pub fn output(c: &mut Command, seconds: u64) -> Option<String> {
    let (ok, text) = run(c, seconds)?;
    ok.then_some(text)
}

/// (succeeded, everything printed)
pub fn run(c: &mut Command, seconds: u64) -> Option<(bool, String)> {
    let mut child = hidden(c).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let (mut out, mut err) = (child.stdout.take()?, child.stderr.take()?);
    let a = std::thread::spawn(move || {
        let mut t = vec![];
        let _ = out.read_to_end(&mut t);
        t
    });
    let b = std::thread::spawn(move || {
        let mut t = vec![];
        let _ = err.read_to_end(&mut t);
        t
    });
    let until = Instant::now() + Duration::from_secs(seconds);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut t = a.join().unwrap_or_default();
    t.extend(b.join().unwrap_or_default());
    Some((ok, String::from_utf8_lossy(&t).into_owned()))
}

pub fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map_or_else(std::env::temp_dir, PathBuf::from)
}

/// Folders where installers put programs without telling the PATH of a running program.
fn usual() -> Vec<PathBuf> {
    let h = home();
    let mut v = vec![h.join(".local/bin"), h.join(".claude/local"), h.join(".npm-global/bin")];
    if cfg!(windows) {
        let at = |k: &str, p: &str| std::env::var_os(k).map(|d| PathBuf::from(d).join(p));
        v.extend(
            [at("LOCALAPPDATA", "Programs/OpenAI/Codex/bin"), at("LOCALAPPDATA", "agy/bin"), at("APPDATA", "npm")]
                .into_iter()
                .flatten(),
        );
    } else {
        v.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    v
}

pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let ends: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    std::env::split_paths(&path)
        .chain(usual())
        .flat_map(|d| ends.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

pub fn path_with(first: &Path) -> std::ffi::OsString {
    let old = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(first.to_path_buf()).chain(std::env::split_paths(&old))).unwrap_or(old)
}

/// A file only this user can read.
pub fn write_private(path: &Path, text: &str) {
    let _ = std::fs::write(path, text);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
}

/// Random letters and digits. The standard library seeds each hasher from the system's randomness.
pub fn secret(len: usize) -> String {
    use std::hash::{BuildHasher, RandomState};
    const SET: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789";
    #[cfg(unix)]
    let more = {
        let mut b = [0u8; 64];
        let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
        b
    };
    #[cfg(not(unix))]
    let more = [0u8; 64];
    (0..len)
        .map(|i| {
            SET[((RandomState::new().hash_one(i)
                ^ u64::from(more[i % 64]).rotate_left(17)
                ^ u64::from(more[(i + 32) % 64]))
                % SET.len() as u64) as usize] as char
        })
        .collect()
}
