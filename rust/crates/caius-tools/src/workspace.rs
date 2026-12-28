//! Browsing the project's files for the desktop app. Credential files are listed but never
//! opened, and text is masked before it leaves the daemon.
use crate::*;
use caius_types::secret::{is_secret_path, redact_tokens};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// A credential file: its name is shown, its contents never are.
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Read {
    pub path: String,
    pub size: u64,
    pub hidden: bool,
    pub too_big: bool,
    pub binary: bool,
    /// Text with secrets masked.
    pub text: Option<String>,
    /// Raw bytes of a binary file.
    pub base64: Option<String>,
    /// Kinds of secret that were masked.
    pub redacted: Vec<&'static str>,
}

const LIMIT: usize = 400;
const MAX_READ: u64 = 2 * 1024 * 1024;

/// Direct children of `base`, or with `query`, every match below it.
pub fn list(ctx: &Ctx, base: &Path, query: Option<&str>) -> Result<Vec<Entry>, ToolError> {
    let q = query.map(str::to_lowercase).filter(|q| !q.trim().is_empty());
    let mut w = ignore::WalkBuilder::new(base);
    w.hidden(false)
        .require_git(false)
        .max_depth(Some(if q.is_some() { 12 } else { 1 }))
        .filter_entry(|e| e.file_name() != ".git");
    let mut out = vec![];
    for e in w.build().flatten() {
        if e.depth() == 0 {
            continue;
        }
        let p = e.path();
        if q.as_ref().is_some_and(|q| !p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(q))) {
            continue;
        }
        let dir = e.file_type().is_some_and(|t| t.is_dir());
        let size = e.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(Entry { path: rel(ctx, p), dir, size, hidden: is_secret_path(&p.to_string_lossy()) });
        if out.len() >= LIMIT {
            break;
        }
    }
    out.sort_by(|a, b| (!a.dir, &a.path).cmp(&(!b.dir, &b.path)));
    Ok(out)
}

pub fn read(ctx: &Ctx, path: &str) -> Result<Read, ToolError> {
    let (p, inside) = resolve(ctx, path)?;
    if !inside {
        return msg(format!("{path} is outside the project folder"));
    }
    let name = rel(ctx, &p);
    let meta = std::fs::metadata(&p).map_err(|e| ToolError::Io(name.clone(), e))?;
    let mut r = Read {
        path: name.clone(),
        size: meta.len(),
        hidden: false,
        too_big: false,
        binary: false,
        text: None,
        base64: None,
        redacted: vec![],
    };
    if !meta.is_file() {
        return msg(format!("{name} is not a file"));
    }
    if is_secret_path(&p.to_string_lossy()) {
        r.hidden = true;
        return Ok(r);
    }
    if meta.len() > MAX_READ {
        r.too_big = true;
        return Ok(r);
    }
    let bytes = std::fs::read(&p).map_err(|e| ToolError::Io(name, e))?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        r.binary = true;
        r.base64 = Some(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes));
        return Ok(r);
    }
    let (t, hits) = redact_tokens(&String::from_utf8_lossy(&bytes));
    r.text = Some(t);
    r.redacted = hits;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_reads_and_masks() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        std::fs::create_dir(d.path().join("src")).unwrap();
        std::fs::write(
            d.path().join("src/main.rs"),
            "fn main() {}\nlet t = \"ghp_abcdefghijklmnopqrstuvwxyz123456\";\n",
        )
        .unwrap();
        std::fs::write(d.path().join(".env"), "KEY=1").unwrap();
        std::fs::write(d.path().join("bin.dat"), [0u8, 1, 2]).unwrap();
        let root = c.root.clone();
        let top = list(&c, &root, None).unwrap();
        assert!(top.iter().any(|e| e.path == "src" && e.dir));
        assert!(top.iter().any(|e| e.path == ".env" && e.hidden));
        assert_eq!(list(&c, &root, Some("MAIN")).unwrap().len(), 1);
        let t = read(&c, "src/main.rs").unwrap();
        let text = t.text.unwrap();
        assert!(!text.contains("ghp_abc") && t.redacted.contains(&"GitHub token"));
        let env = read(&c, ".env").unwrap();
        assert!(env.hidden && env.text.is_none());
        assert!(read(&c, "bin.dat").unwrap().base64.is_some());
        assert!(read(&c, "../outside").is_err());
    }
}
