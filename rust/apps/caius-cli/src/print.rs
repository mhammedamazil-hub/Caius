//! Plain output: lists, usage and `-p` mode.
use anyhow::{Result, bail};
use caius_client::{Client, Events};
use caius_protocol::{ClientMsg as M, ServerEvent as E, ServerMsg, ToolStatus};
use caius_types::{Block, StopReason, Usage};
use serde_json::{Value, json};
use std::io::Write;

/// Remove terminal control codes, so model or tool output cannot take over the terminal.
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(clean(s)),
        Value::Array(a) if a.iter().all(|x| !x.is_object()) => {
            (!a.is_empty()).then(|| a.iter().filter_map(scalar).collect::<Vec<_>>().join(", "))
        }
        Value::Object(_) | Value::Array(_) => None,
        v => Some(v.to_string()),
    }
}

fn walk(v: &Value, pad: usize, out: &mut String) {
    let p = " ".repeat(pad);
    match v {
        Value::Array(a) if a.iter().any(Value::is_object) => {
            for x in a {
                walk(x, pad, out);
                out.push('\n');
            }
        }
        Value::Array(a) => a.iter().filter_map(scalar).for_each(|s| out.push_str(&format!("{p}{s}\n"))),
        Value::Object(m) => {
            for (k, x) in m {
                let time = k.ends_with("_at") && x.as_i64().is_some_and(|n| n > 0);
                if time {
                    let days = (caius_types::now_ms() - x.as_i64().unwrap_or(0)) as f64 / 86_400_000.0;
                    out.push_str(&format!("{p}{k}: {days:.1} days ago\n"));
                } else if let Some(s) = scalar(x) {
                    out.push_str(&format!("{p}{k}: {s}\n"));
                } else if x.is_object() || x.as_array().is_some_and(|a| !a.is_empty()) {
                    out.push_str(&format!("{p}{k}:\n"));
                    walk(x, pad + 2, out);
                }
            }
        }
        v => out.push_str(&format!("{p}{}\n", scalar(v).unwrap_or_default())),
    }
}

pub fn value(v: &Value) {
    let mut s = String::new();
    walk(v, 0, &mut s);
    let s = s.trim_end();
    println!(
        "{}",
        if !s.is_empty() {
            s
        } else if v.as_array().is_some() {
            "(nothing yet)"
        } else {
            "ok"
        }
    );
}

pub fn usage(v: &Value) -> String {
    let mut s = format!(
        "{:<28} {:>6} {:>10} {:>10} {:>10} {:>10}  cost\n",
        "model", "calls", "input", "cache w", "cache r", "output"
    );
    for r in v.as_array().into_iter().flatten() {
        let n = |k: &str| r[k].as_i64().unwrap_or(0);
        // Unknown prices are never shown as zero (TOK-17).
        let cost = match (r["cost_micros"].as_i64(), n("unpriced")) {
            (Some(c), 0) => format!("{:.4}", c as f64 / 1e6),
            (Some(c), u) => format!("{:.4} + {u} calls of unknown cost", c as f64 / 1e6),
            (None, _) => "unknown".into(),
        };
        s.push_str(&format!(
            "{:<28} {:>6} {:>10} {:>10} {:>10} {:>10}  {cost}{}\n",
            clean(r["model"].as_str().unwrap_or("")),
            n("calls"),
            n("input"),
            n("cache_write"),
            n("cache_read"),
            n("output"),
            if n("estimated") == 1 { " (partly estimated tokens)" } else { "" }
        ));
    }
    s
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A page that shows an artifact inside a sandboxed frame. The outer policy is inherited by the
/// frame and blocks every network request (ART-02, ART-03).
pub fn preview(name: &str, kind: &str, body: &str) -> String {
    let inner = match kind {
        "html" | "svg" => body.to_string(),
        _ => format!("<pre style=\"white-space:pre-wrap;font:14px/1.5 ui-monospace,monospace\">{}</pre>", escape(body)),
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'\"><title>{0}</title><style>html,body{{margin:0;height:100%}}iframe{{border:0;width:100%;height:100%}}</style></head><body><iframe title=\"{0}\" sandbox=\"allow-scripts\" srcdoc=\"{1}\"></iframe></body></html>",
        escape(name),
        escape(&inner)
    )
}

/// `-p`: stream the answer to stdout and everything else to stderr.
pub async fn run(c: &Client, mut ev: Events, id: &str, prompt: String, as_json: bool) -> Result<i32> {
    let since = c.ask(M::GetSession { session: id.into() }).await?["seq"].as_i64().unwrap_or(0);
    c.ask(M::Subscribe { session: id.into(), since_seq: since }).await?;
    c.ask(M::SendMessage {
        session: id.into(),
        content: vec![Block::Text { text: prompt }],
        plan_only: false,
        non_interactive: true,
        no_web: false,
    })
    .await?;
    let (mut text, mut denied, mut total, mut tools) = (String::new(), vec![], Usage::default(), vec![]);
    let (reason, detail) = loop {
        let m = tokio::select! {
            m = ev.recv() => m,
            _ = tokio::signal::ctrl_c() => {
                c.ask(M::Interrupt { session: id.into() }).await?;
                continue;
            }
        };
        let Some(m) = m else { bail!("the connection to Caius was lost; the task may still be running") };
        let ServerMsg::Event { event, .. } = m else { continue };
        match event {
            E::TextDelta { text: t, .. } => {
                if !as_json {
                    print!("{}", clean(&t));
                    std::io::stdout().flush()?;
                }
                text.push_str(&t);
            }
            E::ToolStarted { summary, .. } => {
                if !as_json {
                    if !text.is_empty() && !text.ends_with('\n') {
                        println!();
                        text.push('\n');
                    }
                    eprintln!("* {}", clean(&summary));
                }
                tools.push(summary);
            }
            E::ToolFinished { status: ToolStatus::Denied, preview, .. } => {
                if !as_json {
                    eprintln!("  refused: {}", clean(&preview));
                }
                denied.push(preview);
            }
            E::Notice { text } | E::Error { message: text, .. } if !as_json => eprintln!("! {}", clean(&text)),
            E::UsageUpdated { usage: u, .. } => {
                total.input_tokens += u.input_tokens;
                total.output_tokens += u.output_tokens;
                total.cache_read += u.cache_read;
                total.cache_write += u.cache_write;
                total.estimated |= u.estimated;
            }
            E::RunFinished { reason, detail, .. } => break (reason, detail),
            _ => {}
        }
    };
    if as_json {
        println!(
            "{}",
            json!({"session": id, "result": text, "reason": reason, "report": detail, "tools": tools, "denied": denied, "usage": total})
        );
    } else {
        if !text.ends_with('\n') {
            println!();
        }
        if !detail.is_empty() && reason != StopReason::Failed {
            eprintln!("\n{}", clean(&detail));
        }
    }
    Ok(match reason {
        StopReason::Done | StopReason::PlanOnly if denied.is_empty() => 0,
        StopReason::Done | StopReason::PlanOnly => 3,
        StopReason::LimitReached => 4,
        StopReason::Interrupted => 5,
        StopReason::Failed => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_codes_are_removed() {
        assert_eq!(clean("a\x1b[2Jb\u{202e}c\nd"), "a[2Jbc\nd");
    }

    #[test]
    fn preview_cannot_break_out_of_its_frame() {
        let p = preview("x\"><script>1</script>", "html", "\"></iframe><script>steal()</script>");
        assert_eq!(p.matches("<script").count(), 0);
        assert_eq!(p.matches("</iframe>").count(), 1);
        assert!(p.contains("default-src 'none'") && !p.contains("allow-same-origin"));
    }

    #[test]
    fn unknown_cost_is_not_zero() {
        let t = usage(&json!([{"model":"m","calls":1,"cost_micros":null,"unpriced":1}]));
        assert!(t.contains("unknown") && !t.contains("0.0000"));
    }
}
