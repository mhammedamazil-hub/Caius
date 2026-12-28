use crate::*;

/// Read-only git queries, so no shell approval is needed (TL-27).
pub struct Git(pub &'static str);

/// Run git without pagers, external diff programs or prompts.
pub(crate) async fn git(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> Result<std::process::Output, ToolError> {
    let mut c = tokio::process::Command::new("git");
    c.args(["--no-pager", "-c", "core.fsmonitor=false", "-c", "core.quotepath=false"]).args(args);
    c.current_dir(root).stdin(std::process::Stdio::null()).kill_on_drop(true);
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().await.map_err(|e| ToolError::Io("git".into(), e))
}

pub(crate) async fn git_ok(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> Result<String, ToolError> {
    let o = git(root, args, env).await?;
    if !o.status.success() {
        return msg(format!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

#[async_trait]
impl Tool for Git {
    fn spec(&self) -> ToolSpec {
        match self.0 {
            "git_status" => spec(self.0, "Show the branch and changed files.", json!({}), &[]),
            "git_diff" => spec(
                self.0,
                "Show uncommitted changes.",
                json!({"path":{"type":"string"},"staged":{"type":"boolean"}}),
                &[],
            ),
            _ => spec(
                self.0,
                "Show recent commits.",
                json!({"count":{"type":"integer","minimum":1,"maximum":100},"path":{"type":"string"}}),
                &[],
            ),
        }
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        let mut s = Assessment::new(Risk::Read, self.0, self.0.replace('_', " "));
        if let Some(p) = a["path"].as_str() {
            s.in_project = resolve(ctx, p)?.1;
            s.risk = caius_policy::read_risk(p);
        }
        Ok(s)
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        let n = format!("-{}", a["count"].as_u64().unwrap_or(15));
        let mut args: Vec<&str> = match self.0 {
            "git_status" => vec!["status", "--short", "--branch"],
            "git_diff" => vec!["diff", "--no-ext-diff", "--no-textconv"],
            _ => vec!["log", "--oneline", "--no-show-signature", &n],
        };
        if a["staged"] == true {
            args.push("--staged");
        }
        // Keep credentials out of diffs even when they are tracked.
        args.extend(["--", a["path"].as_str().unwrap_or(".")]);
        if self.0 == "git_diff" {
            args.extend([":(exclude,glob)**/.env*", ":(exclude,glob)**/*.pem", ":(exclude,glob)**/*.key"]);
        }
        let t = git_ok(&ctx.root, &args, &[]).await?;
        Ok(ToolResult::ok(if t.trim().is_empty() {
            "(nothing to show)".into()
        } else {
            cap_output(&t, ctx.output_cap, "")
        }))
    }
}
