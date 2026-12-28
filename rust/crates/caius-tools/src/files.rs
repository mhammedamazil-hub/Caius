use crate::*;
use caius_policy::read_risk;
use std::io::Write as _;

pub struct ReadFile;
pub struct WriteFile;
pub struct EditFile;

const DEFAULT_LINES: usize = 400;

fn read_bytes(p: &Path) -> Result<Vec<u8>, ToolError> {
    let m = std::fs::metadata(p).map_err(|e| ToolError::Io(p.display().to_string(), e))?;
    if m.is_dir() {
        return msg(format!("{} is a folder; use list_dir", p.display()));
    }
    if !m.is_file() || m.len() > 50 * 1024 * 1024 {
        return msg(format!("{} is not a regular file under 50 MB", p.display()));
    }
    std::fs::read(p).map_err(|e| ToolError::Io(p.display().to_string(), e))
}

#[async_trait]
impl Tool for ReadFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "read_file",
            "Read a text file with line numbers. Returns up to 400 lines unless a range is given.",
            json!({"path":{"type":"string"},"start_line":{"type":"integer","minimum":1},"end_line":{"type":"integer","minimum":1}}),
            &["path"],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        let path = arg(a, "path")?;
        let (real, inside) = resolve(ctx, path)?;
        // Judge both names: a harmless-looking link may point at a secret.
        let risk = read_risk(path).max(read_risk(&real.to_string_lossy()));
        Ok(Assessment {
            in_project: inside,
            detail: real.display().to_string(),
            ..Assessment::new(risk, rel(ctx, &real), format!("Read {path}"))
        })
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        let (p, _) = resolve(ctx, arg(a, "path")?)?;
        let bytes = read_bytes(&p)?;
        let hash = blake3::hash(&bytes);
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return Ok(ToolResult::ok(format!("{} is a binary file ({} bytes).", rel(ctx, &p), bytes.len())));
        }
        let ranged = a.get("start_line").is_some() || a.get("end_line").is_some();
        let before = ctx.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(p.clone(), hash);
        if ctx.unchanged_notes && !ranged && before == Some(hash) {
            return Ok(ToolResult::ok(format!(
                "{} is unchanged since you last read or wrote it in this session. Pass start_line to read it again.",
                rel(ctx, &p)
            )));
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let start = a["start_line"].as_u64().unwrap_or(1).max(1) as usize;
        let end = a["end_line"].as_u64().map_or(start + DEFAULT_LINES - 1, |e| e as usize).min(lines.len());
        if lines.is_empty() {
            return Ok(ToolResult::ok("(empty file)"));
        }
        if start > lines.len() {
            return msg(format!("the file has only {} lines", lines.len()));
        }
        let mut s = String::new();
        for (i, l) in lines.iter().enumerate().take(end).skip(start - 1) {
            s.push_str(&format!("{:>5}  {}\n", i + 1, caius_types::clip(l, 2000)));
        }
        if end < lines.len() || start > 1 {
            s.push_str(&format!("[lines {start}-{end} of {}; use start_line and end_line to read more]", lines.len()));
        }
        Ok(ToolResult::ok(s))
    }
}

/// Resolve a write target and refuse the places a write must never go.
fn target(ctx: &Ctx, path: &str) -> Result<PathBuf, ToolError> {
    let (p, inside) = resolve(ctx, path)?;
    if !inside {
        return msg(format!("{path} is outside the project folder; Caius only writes inside {}", ctx.root.display()));
    }
    let r = p.strip_prefix(&ctx.root).unwrap_or(&p);
    if r.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")) {
        return msg("writing inside .git is not allowed (hooks and config there can run code)");
    }
    Ok(p)
}

fn write_assessment(ctx: &Ctx, path: &str, p: PathBuf, old: &str, new: &str) -> Assessment {
    let r = rel(ctx, &p);
    let mut a = Assessment::new(Risk::Write, r.clone(), format!("Write {path}"));
    if read_risk(&r) == Risk::Secret {
        a.risk = Risk::Secret;
    } else if r.starts_with(".caius/") || r.starts_with(".github/") {
        // These files steer Caius itself or CI, so they are never auto-approved.
        a.opaque = true;
    }
    a.detail = diff(old, new);
    a.writes = vec![p];
    a
}

fn check_fresh(ctx: &Ctx, p: &Path, path: &str) -> Result<Vec<u8>, ToolError> {
    let now = read_bytes(p)?;
    match ctx.seen.lock().unwrap_or_else(|e| e.into_inner()).get(p) {
        None => msg(format!("{path} exists but was not read in this session. Read it first.")),
        Some(h) if *h != blake3::hash(&now) => {
            msg(format!("{path} changed on disk since it was read. Read it again before writing."))
        }
        Some(_) => Ok(now),
    }
}

/// Temporary file in the same folder, then rename (TL-07). Keeps the file mode.
fn write_atomic(ctx: &Ctx, p: &Path, data: &[u8]) -> Result<(), ToolError> {
    let io = |e| ToolError::Io(p.display().to_string(), e);
    let dir = p.parent().unwrap_or(&ctx.root);
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut t = tempfile::Builder::new().prefix(".caius-tmp").tempfile_in(dir).map_err(io)?;
    t.write_all(data).map_err(io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(p).map(|m| m.permissions().mode()).unwrap_or(0o644);
        t.as_file().set_permissions(std::fs::Permissions::from_mode(mode)).map_err(io)?;
    }
    t.persist(p).map_err(|e| io(e.error))?;
    ctx.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(p.into(), blake3::hash(data));
    Ok(())
}

#[async_trait]
impl Tool for WriteFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "write_file",
            "Create a file, or replace one you have read in this session. Prefer edit_file for changes.",
            json!({"path":{"type":"string"},"content":{"type":"string"}}),
            &["path", "content"],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        let path = arg(a, "path")?;
        let p = target(ctx, path)?;
        let old =
            if p.exists() { String::from_utf8_lossy(&check_fresh(ctx, &p, path)?).into_owned() } else { String::new() };
        Ok(write_assessment(ctx, path, p, &old, arg(a, "content")?))
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        let (path, content) = (arg(a, "path")?, arg(a, "content")?);
        let p = target(ctx, path)?;
        let existed = p.exists();
        if existed {
            check_fresh(ctx, &p, path)?;
        }
        write_atomic(ctx, &p, content.as_bytes())?;
        Ok(ToolResult::ok(format!(
            "{} {} ({} lines)",
            if existed { "Replaced" } else { "Created" },
            rel(ctx, &p),
            content.lines().count()
        )))
    }
}

/// Apply an exact replacement, adapting line endings (TL-08, TL-09).
pub(crate) fn apply_edit(text: &str, old: &str, new: &str, all: bool) -> Result<String, String> {
    if old.is_empty() {
        return Err("`old` is empty; use write_file to create a file".into());
    }
    let crlf = text.contains("\r\n") && !old.contains("\r\n");
    let fix = |s: &str| if crlf { s.replace("\r\n", "\n").replace('\n', "\r\n") } else { s.to_string() };
    let (old, new) = (fix(old), fix(new));
    // Count overlapping matches too: `aa` in `aaa` is ambiguous.
    let n = (0..text.len()).filter(|i| text.is_char_boundary(*i) && text[*i..].starts_with(&old)).count();
    match n {
        0 => Err("`old` was not found. It must match the file exactly, including spaces.".into()),
        1 => Ok(text.replacen(&old, &new, 1)),
        _ if all => Ok(text.replace(&old, &new)),
        n => Err(format!("`old` matches {n} places. Add surrounding lines to make it unique, or set replace_all.")),
    }
}

fn edited(a: &Value, ctx: &Ctx) -> Result<(PathBuf, String, String), ToolError> {
    let path = arg(a, "path")?;
    let p = target(ctx, path)?;
    if !p.exists() {
        return msg(format!("{path} does not exist; use write_file to create it"));
    }
    let bytes = check_fresh(ctx, &p, path)?;
    let Ok(text) = String::from_utf8(bytes) else {
        return msg(format!("{path} is not UTF-8 text; editing it could damage it"));
    };
    let new = apply_edit(&text, arg(a, "old")?, arg(a, "new")?, a["replace_all"] == true).map_err(ToolError::Msg)?;
    Ok((p, text, new))
}

#[async_trait]
impl Tool for EditFile {
    fn spec(&self) -> ToolSpec {
        spec(
            "edit_file",
            "Replace exact text in a file you have read. `old` must match exactly once unless replace_all is true.",
            json!({"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"},"replace_all":{"type":"boolean"}}),
            &["path", "old", "new"],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        let (p, old, new) = edited(a, ctx)?;
        Ok(write_assessment(ctx, arg(a, "path")?, p, &old, &new))
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        let (p, old, new) = edited(a, ctx)?;
        write_atomic(ctx, &p, new.as_bytes())?;
        Ok(ToolResult::ok(format!("Edited {}\n{}", rel(ctx, &p), caius_types::clip(&diff(&old, &new), 4000))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    async fn go(t: &dyn Tool, ctx: &Ctx, a: Value) -> Result<String, String> {
        t.assess(&a, ctx).map_err(|e| e.to_string())?;
        t.run(&a, ctx, test_call()).await.map(|r| r.text).map_err(|e| e.to_string())
    }

    #[tokio::test]
    async fn read_write_edit_guards() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        std::fs::write(d.path().join("a.txt"), "one\r\ntwo\r\n").unwrap();
        assert!(go(&WriteFile, &c, json!({"path":"a.txt","content":"x"})).await.unwrap_err().contains("not read"));
        assert!(go(&ReadFile, &c, json!({"path":"a.txt"})).await.unwrap().contains("    1  one"));
        assert!(go(&ReadFile, &c, json!({"path":"a.txt"})).await.unwrap().contains("unchanged"));
        go(&EditFile, &c, json!({"path":"a.txt","old":"one\ntwo","new":"one\n2"})).await.unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("a.txt")).unwrap(), "one\r\n2\r\n");
        std::fs::write(d.path().join("a.txt"), "user edit").unwrap();
        assert!(
            go(&EditFile, &c, json!({"path":"a.txt","old":"user","new":"x"}))
                .await
                .unwrap_err()
                .contains("changed on disk")
        );
        go(&WriteFile, &c, json!({"path":"sub/new.txt","content":"hi"})).await.unwrap();
        for bad in ["../x", "/etc/passwd", ".git/hooks/pre-commit", "sub/../../x"] {
            assert!(go(&WriteFile, &c, json!({"path":bad,"content":"x"})).await.is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlinks_cannot_escape_or_hide_secrets() {
        let (d, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let c = test_ctx(d.path());
        std::fs::write(out.path().join(".env"), "K=1").unwrap();
        std::os::unix::fs::symlink(out.path(), d.path().join("link")).unwrap();
        std::os::unix::fs::symlink(out.path().join(".env"), d.path().join("notes.txt")).unwrap();
        std::os::unix::fs::symlink(out.path().join("ghost"), d.path().join("dangling")).unwrap();
        assert!(go(&WriteFile, &c, json!({"path":"link/x","content":"x"})).await.unwrap_err().contains("outside"));
        assert!(go(&WriteFile, &c, json!({"path":"dangling","content":"x"})).await.is_err());
        let a = ReadFile.assess(&json!({"path":"notes.txt"}), &c).unwrap();
        assert_eq!((a.risk, a.in_project), (Risk::Secret, false));
    }

    proptest! {
        #[test]
        fn edit_needs_one_match(pre in "[a-c\n]{0,12}", old in "[a-c]{1,3}", post in "[a-c\n]{0,12}", new in "[x-z]{0,4}") {
            let text = format!("{pre}{old}{post}");
            let n = (0..text.len()).filter(|i| text[*i..].starts_with(&old)).count();
            let r = apply_edit(&text, &old, &new, false);
            prop_assert_eq!(r.is_ok(), n == 1);
            if let Ok(r) = r { prop_assert_eq!(r, format!("{pre}{new}{post}")); }
        }

        #[test]
        fn writes_never_land_outside(path in "([a-z.]{1,4}/|\\.\\./|/){0,5}[a-z.]{1,5}") {
            let d = tempfile::tempdir().unwrap();
            let c = test_ctx(d.path());
            if let Ok(p) = target(&c, &path) { prop_assert!(p.starts_with(&c.root)); }
        }
    }
}
