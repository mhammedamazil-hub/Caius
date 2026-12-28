//! OS-level confinement and process-tree control.
//!
//! Instead of an unsafe `pre_exec` hook, commands start through a helper process
//! (`caius __sandbox ...`) that confines itself with Landlock and then execs the shell.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Protection {
    pub filesystem: bool,
    pub tcp_blocking: bool,
    pub detail: String,
}

/// What is really active on this machine (SBX-03, SBX-04).
pub fn protection() -> Protection {
    #[cfg(target_os = "linux")]
    {
        let abi = linux::abi_level();
        Protection {
            filesystem: abi >= 1,
            tcp_blocking: abi >= 4,
            detail: match abi {
                0 => "Landlock is not available. Commands run with your full user rights; only approvals protect you."
                    .into(),
                1..4 => format!(
                    "Landlock ABI {abi}: command writes are limited to the project and a temp folder. Network access is NOT blocked (needs Linux 6.7+)."
                ),
                _ => format!(
                    "Landlock ABI {abi}: command writes are limited to the project and a temp folder; TCP is blocked unless approved. UDP, including DNS, is not blocked."
                ),
            },
        }
    }
    #[cfg(not(target_os = "linux"))]
    Protection {
        filesystem: false,
        tcp_blocking: false,
        detail: "No OS sandbox is implemented for this platform yet. Commands run with your full user rights; only approvals protect you.".into(),
    }
}

/// Arguments for the helper process.
pub fn helper_args(write: &[PathBuf], allow_net: bool, shell_command: &str) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["__sandbox".into()];
    if allow_net {
        a.push("--net".into());
    }
    for w in write {
        a.push("--write".into());
        a.push(w.into());
    }
    a.push("--".into());
    a.push(shell_command.into());
    a
}

/// Entry point of the helper. Returns only on failure, with an exit code.
pub fn helper_main(args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let (mut write, mut net, mut cmd) = (vec![], false, None);
    let mut it = args;
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--net") => net = true,
            Some("--write") => write.extend(it.next().map(PathBuf::from)),
            Some("--") => {
                cmd = it.next();
                break;
            }
            _ => break,
        }
    }
    let Some(cmd) = cmd else {
        eprintln!("caius sandbox: bad arguments");
        return 126;
    };
    if let Err(e) = confine(&write, net) {
        // Fail closed: never run unconfined when confinement was requested.
        eprintln!("caius sandbox: {e}");
        return 126;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let e = std::process::Command::new("/bin/sh").arg("-c").arg(cmd).exec();
        eprintln!("caius sandbox: cannot start /bin/sh: {e}");
    }
    #[cfg(not(unix))]
    let _ = cmd;
    126
}

#[cfg(target_os = "linux")]
fn confine(write: &[PathBuf], net: bool) -> Result<(), String> {
    linux::confine(write, net)
}
#[cfg(not(target_os = "linux"))]
fn confine(_: &[PathBuf], _: bool) -> Result<(), String> {
    Err("not supported on this platform".into())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use landlock::*;

    pub fn abi_level() -> i32 {
        // Creating a ruleset with hard requirements fails when the kernel lacks that ABI.
        let fs = |abi| {
            Ruleset::default()
                .set_compatibility(CompatLevel::HardRequirement)
                .handle_access(AccessFs::from_all(abi))
                .and_then(|r| r.create())
                .is_ok()
        };
        let net = Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessNet::ConnectTcp)
            .and_then(|r| r.create())
            .is_ok();
        if net {
            4
        } else if fs(ABI::V3) {
            3
        } else if fs(ABI::V2) {
            2
        } else if fs(ABI::V1) {
            1
        } else {
            0
        }
    }

    pub fn confine(write: &[PathBuf], net: bool) -> Result<(), String> {
        let abi = ABI::V4;
        let e = |e: &dyn std::fmt::Display| e.to_string();
        let mut r = Ruleset::default().handle_access(AccessFs::from_write(abi)).map_err(|x| e(&x))?;
        if !net {
            r = r.handle_access(AccessNet::ConnectTcp | AccessNet::BindTcp).map_err(|x| e(&x))?;
        }
        let mut rs = r.create().map_err(|x| e(&x))?;
        for w in write {
            if let Ok(fd) = PathFd::new(w) {
                rs = rs.add_rule(PathBeneath::new(fd, AccessFs::from_write(abi))).map_err(|x| e(&x))?;
            }
        }
        let dev = AccessFs::from_write(abi) & AccessFs::from_file(abi);
        for d in ["/dev/null", "/dev/zero", "/dev/full", "/dev/tty", "/dev/random", "/dev/urandom"] {
            if let Ok(fd) = PathFd::new(d) {
                rs = rs.add_rule(PathBeneath::new(fd, dev)).map_err(|x| e(&x))?;
            }
        }
        let st = rs.restrict_self().map_err(|x| e(&x))?;
        if st.ruleset == RulesetStatus::NotEnforced {
            return Err("Landlock is not enforced by this kernel".into());
        }
        Ok(())
    }
}

/// Kill a whole process group (TL-20, AG-07). `pid` must be a group leader.
pub fn kill_tree(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        if let Ok(p) = i32::try_from(pid)
            && p > 1
        {
            let _ = killpg(nix::unistd::Pid::from_raw(p), Signal::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).output();
    }
}

/// Resolve symlinks for a path that may not exist yet (SBX-05).
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let mut missing = vec![];
    let mut cur = path.to_path_buf();
    loop {
        match std::fs::canonicalize(&cur) {
            Ok(mut base) => {
                for m in missing.iter().rev() {
                    base.push(m);
                }
                return Ok(base);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A dangling symlink exists as a link but not as a target: refuse it.
                if std::fs::symlink_metadata(&cur).is_ok() {
                    return Err(std::io::Error::new(e.kind(), "path goes through a broken symbolic link"));
                }
                let name = cur.file_name().map(|n| n.to_os_string()).ok_or(e)?;
                missing.push(name);
                if !cur.pop() {
                    return Err(std::io::ErrorKind::NotFound.into());
                }
            }
            Err(e) => return Err(e),
        }
    }
}
