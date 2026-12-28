//! The real sandbox helper, run the way the daemon runs it.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::{Command, Output};

fn confined(root: &Path, cmd: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_caius"))
        .args(caius_sandbox::helper_args(&[root.to_path_buf()], false, cmd))
        .current_dir(root)
        .output()
        .unwrap()
}

#[test]
fn writes_stay_inside_the_project() {
    if !caius_sandbox::protection().filesystem {
        eprintln!("skipped: this kernel has no Landlock");
        return;
    }
    let (root, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let out = other.path().join("x");
    assert!(confined(root.path(), "echo hi > in.txt && cat in.txt > /dev/null").status.success());
    assert!(root.path().join("in.txt").exists());
    // Direct, through a link, and from a grandchild.
    std::os::unix::fs::symlink(other.path(), root.path().join("link")).unwrap();
    for c in [
        format!("echo hi > {}", out.display()),
        "echo hi > link/x".into(),
        format!("sh -c 'sh -c \"touch {}\"'", out.display()),
    ] {
        assert!(!confined(root.path(), &c).status.success(), "{c}");
        assert!(!out.exists(), "{c}");
    }
    std::fs::write(&out, "keep").unwrap();
    confined(root.path(), &format!("rm -f {0}; mv {0} moved; chmod 777 .", out.display()));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "keep");
}

#[test]
fn exit_codes_pass_through() {
    if caius_sandbox::protection().filesystem {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(confined(d.path(), "exit 7").status.code(), Some(7));
    }
}
