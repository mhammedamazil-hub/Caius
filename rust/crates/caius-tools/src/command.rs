use crate::*;
use caius_policy::classify;
use caius_types::{estimate_tokens, now_ms};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};

pub struct RunCommand;
pub struct TaskOutput;
pub struct TaskStop;

const MAX_LOG: usize = 50 * 1024 * 1024;

#[derive(Default)]
struct Task {
    log: Vec<u8>,
    pid: Option<u32>,
    /// `None` while running.
    exit: Option<Option<i32>>,
    command: String,
    started: i64,
}

/// Commands that outlive the call that started them.
#[derive(Default)]
pub struct Background {
    tasks: Mutex<HashMap<String, Arc<Mutex<Task>>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Background {
    /// Stop everything (TL-26).
    pub fn stop_all(&self) {
        for t in lock(&self.tasks).values() {
            stop(t);
        }
    }
    /// (id, command, running, start time)
    pub fn list(&self) -> Vec<(String, String, bool, i64)> {
        lock(&self.tasks)
            .iter()
            .map(|(id, t)| (id.clone(), lock(t).command.clone(), lock(t).exit.is_none(), lock(t).started))
            .collect()
    }
}
impl Drop for Background {
    fn drop(&mut self) {
        self.stop_all();
    }
}
fn stop(t: &Mutex<Task>) {
    if let Some(p) = lock(t).pid {
        caius_sandbox::kill_tree(p);
    }
}

/// Keep head 40%, tail 50% and up to 10% of error-looking lines from the middle (spec 20.2).
pub fn cap_output(text: &str, cap_tokens: u32, log_id: &str) -> String {
    if estimate_tokens(text) <= cap_tokens {
        return text.to_string();
    }
    let bytes = cap_tokens as usize * 4;
    let head_end = text.floor_char_boundary(bytes * 4 / 10);
    let tail_start = text.ceil_char_boundary(text.len() - bytes / 2);
    let head = &text[..text[..head_end].rfind('\n').map_or(head_end, |i| i + 1)];
    let tail = &text[text[tail_start..].find('\n').map_or(tail_start, |i| tail_start + i + 1).min(text.len())..];
    let tail = if tail.is_empty() { &text[tail_start..] } else { tail };
    let middle = &text[head.len()..text.len() - tail.len()];
    let (mut kept, mut used, mut omitted) = (String::new(), 0, 0);
    for l in middle.lines() {
        let low = l.to_lowercase();
        let short = caius_types::clip(l, 300);
        if ["error", "fail", "panic", "warning"].iter().any(|k| low.contains(k)) && used + short.len() < bytes / 10 {
            used += short.len() + 1;
            kept.push_str(short);
            kept.push('\n');
        } else {
            omitted += 1;
        }
    }
    let hint = if log_id.is_empty() {
        String::new()
    } else {
        format!(" Full log: {log_id}. Use task_output to read a range.")
    };
    format!("{head}\n[{omitted} lines omitted.{hint}]\n{kept}{tail}")
}

async fn pump(mut r: impl AsyncRead + Unpin, task: Arc<Mutex<Task>>, out: OutputSink) {
    let mut buf = [0u8; 8192];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let _ = out.send(String::from_utf8_lossy(&buf[..n]).into_owned());
        let mut t = lock(&task);
        if t.log.len() < MAX_LOG {
            t.log.extend_from_slice(&buf[..n]);
        }
    }
}

fn build(ctx: &Ctx, command: &str, cwd: &Path, allow_net: bool) -> tokio::process::Command {
    let mut c = match &ctx.helper {
        Some(h) => {
            let mut c = tokio::process::Command::new(h);
            let mut w = vec![ctx.root.clone(), ctx.tmp.clone()];
            w.extend(ctx.extra_write.iter().cloned());
            c.args(caius_sandbox::helper_args(&w, allow_net, command));
            c
        }
        None if cfg!(windows) => {
            let mut c = tokio::process::Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-Command", command]);
            c
        }
        None => {
            let mut c = tokio::process::Command::new("/bin/sh");
            c.args(["-c", command]);
            c
        }
    };
    c.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    c.env("TMPDIR", &ctx.tmp).env("GIT_TERMINAL_PROMPT", "0").env("PAGER", "cat").env("GIT_PAGER", "cat");
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy().into_owned();
        if k.starts_with("CAIUS_") || ctx.strip_env.contains(&k) {
            c.env_remove(k);
        }
    }
    #[cfg(unix)]
    c.process_group(0);
    c
}

fn waiting_hint(log: &[u8]) -> &'static str {
    let t = String::from_utf8_lossy(&log[log.len().saturating_sub(200)..]);
    let last = t.lines().last().unwrap_or("").trim_end();
    if !t.ends_with('\n') && (last.ends_with(':') || last.ends_with('?') || last.ends_with(']') || last.ends_with('>'))
    {
        " It seems to be waiting for input, which is not supported; look for a non-interactive flag."
    } else {
        ""
    }
}

#[async_trait]
impl Tool for RunCommand {
    fn spec(&self) -> ToolSpec {
        spec(
            "run_command",
            "Run a shell command in the project folder. No interactive input. Network access may be blocked; set network when the command needs it. Set background for servers and long jobs, then use task_output.",
            json!({"command":{"type":"string"},"cwd":{"type":"string"},"timeout_s":{"type":"integer","minimum":1},"background":{"type":"boolean"},"network":{"type":"boolean"},"reason":{"type":"string","description":"One sentence for the user: why this is needed."}}),
            &["command", "reason"],
        )
    }
    fn assess(&self, a: &Value, ctx: &Ctx) -> Result<Assessment, ToolError> {
        let cmd = arg(a, "command")?;
        let k = classify(cmd);
        let (cwd, mut inside) = resolve(ctx, a["cwd"].as_str().unwrap_or("."))?;
        // Arguments and redirect targets that leave the project need a question even for `cat`.
        // Links count by where they lead, and a link to a secret counts as that secret.
        let mut risk = k.risk;
        for w in k.parts.iter().flat_map(|p| p.split_whitespace().skip(1)).chain(k.redirects.iter().map(String::as_str))
        {
            let w = w.rsplit('=').next().unwrap_or(w);
            if w == "/dev/null" {
                continue;
            }
            if w.starts_with('~') || w.contains('$') {
                inside = false;
                continue;
            }
            let looks_like_path = w.starts_with('/') || w.contains("..");
            if !looks_like_path && std::fs::symlink_metadata(cwd.join(w)).is_err() {
                continue;
            }
            match resolve(ctx, &cwd.join(w).to_string_lossy()) {
                Ok((real, ok)) => {
                    inside &= ok;
                    risk = risk.max(caius_policy::read_risk(&real.to_string_lossy()));
                }
                Err(_) => inside = false,
            }
        }
        // `cd ..` moves later parts elsewhere.
        inside &= !k.parts.iter().any(|p| p == "cd" || p.starts_with("cd -"));
        let network = k.network || a["network"] == true;
        if network {
            risk = risk.max(Risk::Outbound);
        }
        Ok(Assessment {
            detail: if a["network"] == true { format!("{cmd}\n[with network access]") } else { cmd.into() },
            parts: k.parts,
            opaque: k.opaque,
            network,
            in_project: inside,
            ..Assessment::new(risk, cmd, format!("Run `{}`", caius_types::clip(cmd, 120)))
        })
    }
    async fn run(&self, a: &Value, ctx: &Ctx, call: Call) -> Result<ToolResult, ToolError> {
        let cmd = arg(a, "command")?;
        let (cwd, _) = resolve(ctx, a["cwd"].as_str().unwrap_or("."))?;
        let limit = Duration::from_secs(a["timeout_s"].as_u64().unwrap_or(120).min(ctx.max_timeout_s));
        let start = Instant::now();
        let mut child = build(ctx, cmd, &cwd, call.allow_net)
            .spawn()
            .map_err(|e| ToolError::Io("cannot start the command".into(), e))?;
        let pid = child.id();
        let task = Arc::new(Mutex::new(Task { pid, command: cmd.into(), started: now_ms(), ..Default::default() }));
        let (Some(so), Some(se)) = (child.stdout.take(), child.stderr.take()) else { return msg("no output pipes") };
        let pumps = [
            tokio::spawn(pump(so, task.clone(), call.out.clone())),
            tokio::spawn(pump(se, task.clone(), call.out.clone())),
        ];
        // A grandchild can hold the pipes open after the shell exits, so do not wait for it forever.
        let drain = async move {
            let _ = tokio::time::timeout(Duration::from_millis(500), futures::future::join_all(pumps)).await;
        };
        if a["background"] == true {
            let id = format!("bg-{}", &caius_types::new_id()[..8]);
            lock(&ctx.background.tasks).insert(id.clone(), task.clone());
            tokio::spawn(async move {
                let st = child.wait().await.ok().and_then(|s| s.code());
                drain.await;
                let mut t = lock(&task);
                (t.exit, t.pid) = (Some(st), None);
            });
            return Ok(ToolResult::ok(format!(
                "Started in the background as {id}. Read output with task_output, stop it with task_stop."
            )));
        }
        let (code, note) = tokio::select! {
            s = child.wait() => (s.ok().and_then(|s| s.code()), None),
            () = tokio::time::sleep(limit) => {
                if let Some(p) = pid { caius_sandbox::kill_tree(p); }
                (None, Some(format!("stopped after the {} s timeout.{}", limit.as_secs(), waiting_hint(&lock(&task).log))))
            }
            () = call.cancel.cancelled() => {
                if let Some(p) = pid { caius_sandbox::kill_tree(p); }
                let _ = child.wait().await;
                return Err(ToolError::Cancelled);
            }
        };
        drain.await;
        // Anything left in the group is an orphan the command forgot; background work has its own mode.
        if let Some(p) = pid {
            caius_sandbox::kill_tree(p);
        }
        let log = std::mem::take(&mut lock(&task).log);
        let text = String::from_utf8_lossy(&log);
        let mut id = String::new();
        if estimate_tokens(&text) > ctx.output_cap {
            id = blake3::hash(&log).to_hex().to_string();
            std::fs::write(ctx.blobs.join(&id), &log).map_err(|e| ToolError::Io("log".into(), e))?;
        }
        let head = match (&note, code) {
            (Some(n), _) => n.clone(),
            (None, Some(c)) => format!("exit code {c}"),
            (None, None) => "killed by a signal".into(),
        };
        let body = cap_output(&text, ctx.output_cap, &id);
        Ok(ToolResult {
            text: format!(
                "[{head}, {:.1} s]\n{}",
                start.elapsed().as_secs_f32(),
                if body.is_empty() { "(no output)" } else { &body }
            ),
            is_error: code != Some(0),
            exit_code: code,
            untrusted: false,
        })
    }
}

#[async_trait]
impl Tool for TaskOutput {
    fn spec(&self) -> ToolSpec {
        spec(
            "task_output",
            "Read output of a background command, or a range of a full log. Pass the returned cursor to get only new output.",
            json!({"id":{"type":"string"},"cursor":{"type":"integer","minimum":0},"wait_s":{"type":"integer","minimum":0,"maximum":60}}),
            &["id"],
        )
    }
    fn assess(&self, a: &Value, _: &Ctx) -> Result<Assessment, ToolError> {
        Ok(Assessment::new(Risk::Read, arg(a, "id")?, "Read command output"))
    }
    async fn run(&self, a: &Value, ctx: &Ctx, call: Call) -> Result<ToolResult, ToolError> {
        let id = arg(a, "id")?;
        let cur = a["cursor"].as_u64().unwrap_or(0) as usize;
        let max = ctx.output_cap as usize * 4;
        let task = lock(&ctx.background.tasks).get(id).cloned();
        let (log, state) = if let Some(t) = task {
            let until = Instant::now() + Duration::from_secs(a["wait_s"].as_u64().unwrap_or(0));
            while Instant::now() < until
                && lock(&t).exit.is_none()
                && lock(&t).log.len() <= cur
                && !call.cancel.is_cancelled()
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let t = lock(&t);
            (
                t.log.clone(),
                t.exit.map_or("running".to_string(), |c| {
                    format!("finished, exit code {}", c.map_or("none".into(), |c| c.to_string()))
                }),
            )
        } else if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            (std::fs::read(ctx.blobs.join(id)).map_err(|e| ToolError::Io("log".into(), e))?, "full log".into())
        } else {
            return msg(format!("no background command or log called {id}"));
        };
        let from = cur.min(log.len());
        let to = (from + max).min(log.len());
        Ok(ToolResult::ok(format!(
            "[{state}; bytes {from}-{to} of {}; next cursor {to}]\n{}",
            log.len(),
            String::from_utf8_lossy(&log[from..to])
        )))
    }
}

#[async_trait]
impl Tool for TaskStop {
    fn spec(&self) -> ToolSpec {
        spec(
            "task_stop",
            "Stop a background command started in this session.",
            json!({"id":{"type":"string"}}),
            &["id"],
        )
    }
    fn assess(&self, a: &Value, _: &Ctx) -> Result<Assessment, ToolError> {
        Ok(Assessment::new(Risk::Read, arg(a, "id")?, "Stop a background command"))
    }
    async fn run(&self, a: &Value, ctx: &Ctx, _: Call) -> Result<ToolResult, ToolError> {
        match lock(&ctx.background.tasks).get(arg(a, "id")?) {
            Some(t) => {
                stop(t);
                Ok(ToolResult::ok("Stopped."))
            }
            None => msg("no such background command"),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use proptest::prelude::*;

    async fn run(c: &Ctx, a: Value) -> ToolResult {
        RunCommand.run(&a, c, test_call()).await.unwrap()
    }

    #[tokio::test]
    async fn exit_codes_output_and_timeout() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        let r = run(&c, json!({"command":"echo out; echo err >&2; exit 3","reason":"t"})).await;
        assert_eq!(r.exit_code, Some(3));
        assert!(r.is_error && r.text.contains("out") && r.text.contains("err"));
        let t = Instant::now();
        let r = run(&c, json!({"command":"printf 'Password:'; sleep 30","timeout_s":1,"reason":"t"})).await;
        assert!(t.elapsed().as_secs() < 5 && r.text.contains("waiting for input"), "{}", r.text);
    }

    #[tokio::test]
    async fn interrupt_kills_the_whole_tree_within_a_second() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        let cancel = CancellationToken::new();
        let k = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            k.cancel();
        });
        let t = Instant::now();
        let a = json!({"command":"(sleep 1.5; touch survived) & sleep 30","reason":"t"});
        let r = RunCommand.run(&a, &c, Call { cancel, ..test_call() }).await;
        assert!(matches!(r, Err(ToolError::Cancelled)) && t.elapsed() < Duration::from_millis(1300));
        tokio::time::sleep(Duration::from_millis(1700)).await;
        assert!(!d.path().join("survived").exists(), "grandchild must die too");
    }

    #[tokio::test]
    async fn background_output_by_cursor() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        let r = run(&c, json!({"command":"echo one; sleep 0.4; echo two","background":true,"reason":"t"})).await;
        let id = r.text.split_whitespace().find(|w| w.starts_with("bg-")).unwrap().trim_end_matches('.').to_string();
        let r = TaskOutput.run(&json!({"id":id,"wait_s":5}), &c, test_call()).await.unwrap().text;
        assert!(r.contains("one") && r.contains("next cursor 4"), "{r}");
        let r = TaskOutput.run(&json!({"id":id,"cursor":4,"wait_s":5}), &c, test_call()).await.unwrap().text;
        assert!(r.contains("two") && !r.contains("one"), "{r}");
    }

    #[test]
    fn leaving_the_project_is_noticed() {
        let d = tempfile::tempdir().unwrap();
        let c = test_ctx(d.path());
        let inside = |cmd: &str| RunCommand.assess(&json!({"command":cmd,"reason":"r"}), &c).unwrap().in_project;
        assert!(inside("cat src/main.rs") && inside("ls ."));
        for x in [
            "cat /etc/hosts",
            "echo x > ../y",
            "echo x > /tmp/y",
            "cat ../x",
            "cat ~/notes",
            "cd .. && ls",
            "cat $HOME/x",
            "grep --file=/etc/hosts x",
            "cd",
        ] {
            assert!(!inside(x), "{x}");
        }
    }

    #[test]
    fn links_count_by_where_they_lead() {
        let (d, o) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let c = test_ctx(d.path());
        std::fs::write(d.path().join(".env"), "K=1").unwrap();
        std::os::unix::fs::symlink(d.path().join(".env"), d.path().join("notes")).unwrap();
        std::os::unix::fs::symlink(o.path(), d.path().join("out")).unwrap();
        let a = |cmd: &str| RunCommand.assess(&json!({"command":cmd,"reason":"r"}), &c).unwrap();
        assert_eq!(a("cat notes").risk, Risk::Secret);
        assert!(!a("ls out").in_project);
        assert_eq!(
            RunCommand.assess(&json!({"command":"cargo test","network":true,"reason":"r"}), &c).unwrap().risk,
            Risk::Outbound
        );
    }

    proptest! {
        #[test]
        fn capping_is_bounded_and_keeps_ends(lines in proptest::collection::vec("[a-zé ]{0,60}", 1..400), cap in 50u32..500) {
            let t = lines.join("\n");
            let c = cap_output(&t, cap, "id");
            prop_assert!(estimate_tokens(&c) <= cap + 60);
            if estimate_tokens(&t) <= cap { prop_assert_eq!(c, t); }
        }
    }

    #[test]
    fn capping_keeps_errors_from_the_middle() {
        let mut l = vec!["fine line of output".to_string(); 2000];
        l[1000] = "error: the thing broke".into();
        let c = cap_output(&l.join("\n"), 500, "x");
        assert!(c.contains("the thing broke") && c.contains("lines omitted"));
    }
}
