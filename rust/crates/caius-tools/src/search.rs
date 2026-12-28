use crate::*;
use caius_types::secret::is_secret_path;
use grep_regex::RegexMatcherBuilder;
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkMatch};

pub struct ListDir;
pub struct Glob;
pub struct Search;

const MAX_LIST: usize = 300;
const MAX_FILE_HITS: usize = 20;
const MAX_HITS: usize = 200;

fn walk(p: &Path) -> ignore::WalkBuilder {
    let mut w = ignore::WalkBuilder::new(p);
    w.hidden(false).require_git(false).filter_entry(|e| e.file_name() != ".git");
    w
}

fn assess_path(a: &Value, ctx: &Ctx, what: &str) -> Result<Assessment, ToolError> {
    let path = a["path"].as_str().unwrap_or(".");
    let (real, inside) = resolve(ctx, path)?;
    Ok(Assessment {
        in_project: inside,
        detail: real.display().to_string(),
        ..Assessment::new(caius_policy::read_risk(&real.to_string_lossy()), rel(ctx, &real), format!("{what} {path}"))
    })
}

fn listing(mut items: Vec<String>) -> ToolResult {
    items.sort();
    let extra = items.len().saturating_sub(MAX_LIST);
    items.truncate(MAX_LIST);
    if items.is_empty() {
        return ToolResult::ok("(nothing found; ignored files are not shown)");
    }
    let mut s = items.join("\n");
    if extra > 0 {
        s.push_str(&format!("\n[{extra} more omitted; narrow the path or pattern]"));
    }
    ToolResult::ok(s)
}

#[async_trait]
impl Tool for ListDir {
    fn spec(&self) -> ToolSpec {
        spec(
            "list_dir",
            "List a folder. Files ignored by .gitignore are left out.",
            json!({"path":{"type":"string"},"depth":{"type":"integer","minimum":1,"maximum":6}}),
            &[],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        assess_path(a, ctx, "List")
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        let (p, _) = resolve(ctx, a["path"].as_str().unwrap_or("."))?;
        if !p.is_dir() {
            return msg(format!("{} is not a folder", p.display()));
        }
        let depth = a["depth"].as_u64().unwrap_or(1) as usize;
        let items = walk(&p).max_depth(Some(depth)).build().flatten().filter(|e| e.depth() > 0).map(|e| {
            let r = e.path().strip_prefix(&p).unwrap_or(e.path()).to_string_lossy().replace('\\', "/");
            if e.file_type().is_some_and(|t| t.is_dir()) { format!("{r}/") } else { r }
        });
        Ok(listing(items.collect()))
    }
}

fn globber(pattern: &str) -> Result<globset::GlobMatcher, ToolError> {
    globset::GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map(|g| g.compile_matcher())
        .map_err(|e| ToolError::Msg(format!("bad glob: {e}")))
}

/// A pattern without a slash matches file names at any depth.
fn glob_hit(g: &globset::GlobMatcher, pattern: &str, rel: &Path) -> bool {
    g.is_match(rel) || !pattern.contains('/') && rel.file_name().is_some_and(|n| g.is_match(n))
}

#[async_trait]
impl Tool for Glob {
    fn spec(&self) -> ToolSpec {
        spec(
            "glob",
            "Find files by pattern, for example `**/*.rs`.",
            json!({"pattern":{"type":"string"},"path":{"type":"string"}}),
            &["pattern"],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        assess_path(a, ctx, &format!("Find {} in", arg(a, "pattern")?))
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        let pat = arg(a, "pattern")?;
        let g = globber(pat)?;
        let (p, _) = resolve(ctx, a["path"].as_str().unwrap_or("."))?;
        let items = walk(&p).build().flatten().filter(|e| {
            e.file_type().is_some_and(|t| t.is_file())
                && glob_hit(&g, pat, e.path().strip_prefix(&p).unwrap_or(e.path()))
        });
        Ok(listing(items.map(|e| rel(ctx, e.path())).collect()))
    }
}

#[derive(Default)]
struct Hits {
    lines: Vec<String>,
    matches: usize,
    more: bool,
}

impl Sink for Hits {
    type Error = std::io::Error;
    fn matched(&mut self, _: &Searcher, m: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        if self.matches >= MAX_FILE_HITS {
            self.more = true;
            return Ok(false);
        }
        self.matches += 1;
        let t = String::from_utf8_lossy(m.bytes());
        self.lines.push(format!("  {}: {}", m.line_number().unwrap_or(0), caius_types::clip(t.trim_end(), 300)));
        Ok(true)
    }
    fn context(&mut self, _: &Searcher, c: &SinkContext<'_>) -> Result<bool, Self::Error> {
        let t = String::from_utf8_lossy(c.bytes());
        self.lines.push(format!("  {}- {}", c.line_number().unwrap_or(0), caius_types::clip(t.trim_end(), 300)));
        Ok(true)
    }
}

#[async_trait]
impl Tool for Search {
    fn spec(&self) -> ToolSpec {
        spec(
            "search",
            "Search file contents with a regular expression. Results are grouped by file. Credential files are skipped.",
            json!({"pattern":{"type":"string"},"path":{"type":"string"},"glob":{"type":"string"},"context_lines":{"type":"integer","minimum":0,"maximum":10},"ignore_case":{"type":"boolean"}}),
            &["pattern"],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        assess_path(a, ctx, &format!("Search `{}` in", arg(a, "pattern")?))
    }
    async fn run(&self, a: &Value, ctx: &Ctx, call: Call) -> Result<ToolResult, ToolError> {
        let m = RegexMatcherBuilder::new()
            .case_insensitive(a["ignore_case"] == true)
            .build(arg(a, "pattern")?)
            .map_err(|e| ToolError::Msg(format!("bad pattern: {e}")))?;
        let (root, _) = resolve(ctx, a["path"].as_str().unwrap_or("."))?;
        let glob = a["glob"].as_str().map(|g| globber(g).map(|m| (g, m))).transpose()?;
        let n = a["context_lines"].as_u64().unwrap_or(0) as usize;
        let mut searcher = SearcherBuilder::new()
            .line_number(true)
            .before_context(n)
            .after_context(n)
            .binary_detection(BinaryDetection::quit(0))
            .build();
        let (mut out, mut total, mut files, mut cut) = (String::new(), 0, 0, false);
        for e in walk(&root).sort_by_file_path(|a, b| a.cmp(b)).build().flatten() {
            if call.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let p = e.path();
            // Symlinks are not followed, so results stay inside the approved folder.
            if !e.file_type().is_some_and(|t| t.is_file()) || is_secret_path(&p.to_string_lossy()) {
                continue;
            }
            if glob.as_ref().is_some_and(|(s, g)| !glob_hit(g, s, p.strip_prefix(&root).unwrap_or(p))) {
                continue;
            }
            let mut h = Hits::default();
            if searcher.search_path(&m, p, &mut h).is_err() || h.matches == 0 {
                continue;
            }
            if total >= MAX_HITS {
                cut = true;
                break;
            }
            (total, files) = (total + h.matches, files + 1);
            out.push_str(&format!("{}\n{}\n", rel(ctx, p), h.lines.join("\n")));
            if h.more {
                out.push_str(&format!("  [more than {MAX_FILE_HITS} matches in this file]\n"));
            }
        }
        if total == 0 {
            return Ok(ToolResult::ok("No matches."));
        }
        out.push_str(&format!(
            "[{total} matches in {files} files{}]",
            if cut { "; stopped at the limit, narrow the search" } else { "" }
        ));
        Ok(ToolResult::ok(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn respects_ignore_and_skips_secrets() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        std::fs::write(d.path().join(".gitignore"), "gen/\n.blobs\n").unwrap();
        std::fs::create_dir_all(d.path().join("gen")).unwrap();
        std::fs::create_dir_all(d.path().join("src")).unwrap();
        for f in ["gen/a.rs", "src/b.rs", ".env"] {
            std::fs::write(d.path().join(f), "needle here\nother\n").unwrap();
        }
        let r = Search.run(&json!({"pattern":"needle","context_lines":1}), &c, test_call()).await.unwrap().text;
        assert_eq!(r, "src/b.rs\n  1: needle here\n  2- other\n[1 matches in 1 files]");
        let g = Glob.run(&json!({"pattern":"*.rs"}), &c, test_call()).await.unwrap().text;
        assert_eq!(g, "src/b.rs");
        let l = ListDir.run(&json!({}), &c, test_call()).await.unwrap().text;
        assert!(l.contains("src/") && !l.contains("gen"));
    }
}
