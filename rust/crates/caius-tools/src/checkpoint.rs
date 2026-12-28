//! Undo. In a git repository the whole work tree is snapshotted under
//! `refs/caius/checkpoints/<id>` using a private index, so the user's branch, index and stash
//! are never touched (UND-02). Elsewhere, files are copied before they change (UND-03).

use crate::git::{git, git_ok};
use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// `added`, `modified` or `deleted` since the checkpoint.
    pub kind: String,
}

/// Before-images for a non-git folder: path -> blob hash, or `None` if the file did not exist.
type Manifest = HashMap<PathBuf, Option<String>>;

pub async fn in_git(root: &Path) -> bool {
    matches!(git(root, &["rev-parse", "--is-inside-work-tree"], &[]).await, Ok(o) if o.status.success())
}

/// Snapshot the work tree below `root` and return a tree id.
async fn snapshot(root: &Path) -> Result<String, ToolError> {
    let dir = tempfile::tempdir().map_err(|e| ToolError::Io("temp folder".into(), e))?;
    let idx = dir.path().join("index");
    let env = [("GIT_INDEX_FILE", idx.as_path())];
    // Copying the real index lets git skip unchanged files. Failing that, start from HEAD or empty.
    let real = git_ok(root, &["rev-parse", "--git-path", "index"], &[]).await?;
    if std::fs::copy(root.join(real.trim()), &idx).is_err() {
        let _ = git(root, &["read-tree", "HEAD"], &env).await?;
    }
    git_ok(
        root,
        &[
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.safecrlf=false",
            "-c",
            "advice.addEmbeddedRepo=false",
            "add",
            "-A",
            "--",
            ".",
        ],
        &env,
    )
    .await?;
    Ok(git_ok(root, &["write-tree"], &env).await?.trim().to_string())
}

/// Create a checkpoint. Returns (kind, reference).
pub async fn create(root: &Path, data: &Path, id: &str) -> Result<(String, String), ToolError> {
    if in_git(root).await {
        let tree = snapshot(root).await?;
        let who = ["-c", "user.name=Caius", "-c", "user.email=caius@localhost", "-c", "commit.gpgsign=false"];
        let mut args = who.to_vec();
        args.extend(["commit-tree", &tree, "-m", "caius checkpoint"]);
        let commit = git_ok(root, &args, &[]).await?;
        let r = format!("refs/caius/checkpoints/{id}");
        git_ok(root, &["update-ref", &r, commit.trim()], &[]).await?;
        return Ok(("git".into(), r));
    }
    let d = data.join("checkpoints").join(id);
    std::fs::create_dir_all(&d).map_err(|e| ToolError::Io(d.display().to_string(), e))?;
    save(&d, &Manifest::new())?;
    Ok(("copy".into(), d.display().to_string()))
}

fn load(d: &Path) -> Result<Manifest, ToolError> {
    let s = std::fs::read(d.join("manifest.json")).map_err(|e| ToolError::Io("checkpoint".into(), e))?;
    serde_json::from_slice(&s).map_err(|e| ToolError::Msg(e.to_string()))
}
fn save(d: &Path, m: &Manifest) -> Result<(), ToolError> {
    let s = serde_json::to_vec(m).map_err(|e| ToolError::Msg(e.to_string()))?;
    std::fs::write(d.join("manifest.json"), s).map_err(|e| ToolError::Io("checkpoint".into(), e))
}

/// Record files about to change. Needed only for `copy` checkpoints.
pub fn before_write(kind: &str, reference: &str, files: &[PathBuf]) -> Result<(), ToolError> {
    if kind != "copy" {
        return Ok(());
    }
    let d = Path::new(reference);
    let mut m = load(d)?;
    for f in files {
        if m.contains_key(f) {
            continue;
        }
        let h = match std::fs::read(f) {
            Ok(b) => {
                let h = blake3::hash(&b).to_hex().to_string();
                std::fs::write(d.join(&h), b).map_err(|e| ToolError::Io("checkpoint".into(), e))?;
                Some(h)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(ToolError::Io(f.display().to_string(), e)),
        };
        m.insert(f.clone(), h);
    }
    save(d, &m)
}

pub async fn changes(root: &Path, kind: &str, reference: &str) -> Result<Vec<Change>, ToolError> {
    let mut out = vec![];
    if kind == "git" {
        let now = snapshot(root).await?;
        let t = git_ok(
            root,
            &["diff-tree", "-r", "-z", "--no-renames", "--name-status", "--relative", reference, &now],
            &[],
        )
        .await?;
        let mut it = t.split('\0').filter(|s| !s.is_empty());
        while let (Some(s), Some(p)) = (it.next(), it.next()) {
            out.push(Change {
                path: p.into(),
                kind: if s == "A" {
                    "added"
                } else if s == "D" {
                    "deleted"
                } else {
                    "modified"
                }
                .into(),
            });
        }
    } else {
        for (p, h) in load(Path::new(reference))? {
            let now = std::fs::read(&p).ok().map(|b| blake3::hash(&b).to_hex().to_string());
            let kind = match (&h, &now) {
                (a, b) if a == b => continue,
                (None, _) => "added",
                (_, None) => "deleted",
                _ => "modified",
            };
            out.push(Change {
                path: p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned(),
                kind: kind.into(),
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Unified diff from the checkpoint to the current files.
pub async fn full_diff(root: &Path, kind: &str, reference: &str) -> Result<String, ToolError> {
    if kind == "git" {
        let now = snapshot(root).await?;
        return git_ok(
            root,
            &["diff-tree", "-r", "-p", "--no-ext-diff", "--no-textconv", "--relative", reference, &now],
            &[],
        )
        .await;
    }
    let d = Path::new(reference);
    let mut out = String::new();
    let m = load(d)?;
    for c in changes(root, kind, reference).await? {
        let p = root.join(&c.path);
        let old = m.get(&p).cloned().flatten().and_then(|h| std::fs::read(d.join(h)).ok()).unwrap_or_default();
        let new = std::fs::read(&p).unwrap_or_default();
        out.push_str(&format!(
            "--- a/{0}\n+++ b/{0}\n{1}\n",
            c.path,
            diff(&String::from_utf8_lossy(&old), &String::from_utf8_lossy(&new))
        ));
    }
    Ok(out)
}

/// Restore files. `only` limits it to some paths (UND-04). Returns what was restored.
pub async fn revert(
    root: &Path,
    kind: &str,
    reference: &str,
    only: Option<&[String]>,
) -> Result<Vec<String>, ToolError> {
    let todo: Vec<Change> = changes(root, kind, reference)
        .await?
        .into_iter()
        .filter(|c| only.is_none_or(|o| o.contains(&c.path)))
        .collect();
    let io = |p: &Path| {
        let p = p.display().to_string();
        move |e| ToolError::Io(p, e)
    };
    let dir = tempfile::tempdir().map_err(|e| ToolError::Io("temp folder".into(), e))?;
    let idx = dir.path().join("index");
    let env = [("GIT_INDEX_FILE", idx.as_path())];
    if kind == "git" {
        git_ok(root, &["read-tree", reference], &env).await?;
    }
    for c in &todo {
        let p = root.join(&c.path);
        if c.kind == "added" {
            std::fs::remove_file(&p).map_err(io(&p))?;
        } else if kind == "git" {
            git_ok(root, &["-c", "core.autocrlf=false", "checkout-index", "-f", "--", &c.path], &env).await?;
        } else if let Some(Some(h)) = load(Path::new(reference))?.get(&p) {
            std::fs::copy(Path::new(reference).join(h), &p).map_err(io(&p))?;
        }
    }
    Ok(todo.into_iter().map(|c| c.path).collect())
}

/// Signs that tests were weakened in a diff (VER-04).
pub fn weakened_tests(diff: &str) -> Vec<String> {
    let (mut out, mut file) = (vec![], String::new());
    let (mut removed, mut added) = (0i32, 0i32);
    let is_test = |f: &str| f.contains("test") || f.contains("spec");
    let mut close = |file: &str, removed: &mut i32, added: &mut i32| {
        if *removed > *added {
            out.push(format!("{file}: {} fewer test cases or assertions", *removed - *added));
        }
        (*removed, *added) = (0, 0);
    };
    let mut skips = vec![];
    for l in diff.lines() {
        if let Some(f) = l.strip_prefix("--- ") {
            close(&file, &mut removed, &mut added);
            file = f.trim_start_matches("a/").to_string();
            continue;
        }
        if let Some(f) = l.strip_prefix("+++ ") {
            if f != "/dev/null" {
                file = f.trim_start_matches("b/").to_string();
            } else if is_test(&file) {
                skips.push(format!("{file}: test file deleted"));
            }
            continue;
        }
        let checks = |s: &str| {
            ["#[test]", "#[tokio::test]", "assert", "expect(", "def test_", "it(", "test(", "func Test"]
                .iter()
                .filter(|k| s.contains(*k))
                .count()
                .min(1) as i32
        };
        if let Some(s) = l.strip_prefix('-') {
            removed += checks(s);
        } else if let Some(s) = l.strip_prefix('+') {
            added += checks(s);
            if ["#[ignore", ".skip(", "@pytest.mark.skip", "@unittest.skip", "xit(", "t.Skip(", "it.only("]
                .iter()
                .any(|k| s.contains(k))
            {
                skips.push(format!("{file}: a test is now skipped"));
            }
        }
    }
    close(&file, &mut removed, &mut added);
    out.extend(skips);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn sh(d: &Path, c: &str) -> String {
        let o = tokio::process::Command::new("sh").arg("-c").arg(c).current_dir(d).output().await.unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[tokio::test]
    async fn git_checkpoint_restores_everything_and_leaves_user_state_alone() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        sh(p, "git init -q . && git config user.email a@b && git config user.name n && mkdir sub && echo one > a.txt && echo keep > sub/b.txt && printf 'x\\r\\n' > crlf.txt && git add . && git commit -qm c && echo staged > s.txt && git add s.txt && echo dirty >> a.txt").await;
        let before = sh(p, "git status --porcelain; git rev-parse HEAD; git stash list").await;
        let (k, r) = create(p, p, "id1").await.unwrap();
        assert_eq!(k, "git");
        assert_eq!(sh(p, "git status --porcelain; git rev-parse HEAD; git stash list").await, before);
        sh(p, "echo new > 'n é.txt'; rm sub/b.txt; echo changed > a.txt; echo y > crlf.txt").await;
        let ch = changes(p, &k, &r).await.unwrap();
        assert_eq!(
            ch.iter().map(|c| (c.path.as_str(), c.kind.as_str())).collect::<Vec<_>>(),
            [("a.txt", "modified"), ("crlf.txt", "modified"), ("n é.txt", "added"), ("sub/b.txt", "deleted")]
        );
        revert(p, &k, &r, Some(&["sub/b.txt".into()])).await.unwrap();
        assert!(p.join("sub/b.txt").exists() && p.join("n é.txt").exists());
        revert(p, &k, &r, None).await.unwrap();
        assert_eq!(std::fs::read_to_string(p.join("a.txt")).unwrap(), "one\ndirty\n");
        assert_eq!(std::fs::read(p.join("crlf.txt")).unwrap(), b"x\r\n");
        assert_eq!(sh(p, "git status --porcelain; git rev-parse HEAD; git stash list").await, before);
    }

    #[tokio::test]
    async fn plain_folder_checkpoint() {
        let (d, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::write(&a, "1").unwrap();
        let (k, r) = create(d.path(), data.path(), "x").await.unwrap();
        assert_eq!(k, "copy");
        before_write(&k, &r, &[a.clone(), b.clone()]).unwrap();
        std::fs::write(&a, "2").unwrap();
        std::fs::write(&b, "3").unwrap();
        assert!(full_diff(d.path(), &k, &r).await.unwrap().contains("-1"));
        assert_eq!(revert(d.path(), &k, &r, None).await.unwrap().len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "1");
        assert!(!b.exists());
    }

    #[test]
    fn detects_weakened_tests() {
        assert_eq!(
            weakened_tests("--- a/tests/x.rs\n+++ b/tests/x.rs\n-    assert_eq!(a, 1);\n+    let _ = a;\n").len(),
            1
        );
        assert_eq!(weakened_tests("--- a/src/x.rs\n+++ b/src/x.rs\n+#[ignore]\n").len(), 1);
        assert_eq!(weakened_tests("--- a/tests/x.rs\n+++ /dev/null\n").len(), 1);
        assert!(
            weakened_tests(
                "--- a/tests/x.rs\n+++ b/tests/x.rs\n-assert_eq!(a, 1);\n+assert_eq!(a, 2);\n+assert!(b);\n"
            )
            .is_empty()
        );
    }
}
