//! Artifacts: things worth keeping that a model makes. They arrive inside its answer between two
//! tags, so any model can make them, also one without tools. Here they are cut out of the stream
//! and turned into pages.
use caius_types::ChecklistItem;
use std::collections::HashSet;

/// What the model is told about artifacts.
pub const RULES: &str = r#"# Artifacts
An artifact is something the user will want to keep, open or show to others: a document, a slide deck, a design, a chart, a small app or game, a page, a diagram. Make one when the content stands on its own and is longer than about 15 lines, or when the user asks for one. Do not make one for short answers, single snippets or explanations.
Write it inside your answer like this:
<artifact title="Habit tracker" kind="html">
...the complete content...
</artifact>
Kinds:
- html: an app, design, page, chart or game. One complete file with its CSS and JavaScript inside. No external files, except libraries from https://cdnjs.cloudflare.com. Make it responsive, accessible and carefully designed.
- doc: a document in Markdown.
- slides: one <section> of HTML for each slide, without a surrounding page. Start each with an <h1> or <h2>. Keep few words on a slide.
- svg: one complete <svg>.
- code: a program or data file.
In html artifacts you can keep data between visits: await caius.storage.get(key), .set(key, text), .delete(key), .list(). You can also ask a model: await caius.complete(prompt) returns text. localStorage does not work there.
To change an artifact, write it again completely with the same title. It becomes the next version. Never put the tags in a code block, and say one or two sentences about the artifact outside of it."#;

/// What the model is told while it works as a coworker.
pub const COWORK: &str = r#"# Cowork
You are not only answering, you finish a piece of work for the user, step by step.
1. If something essential is unclear, ask with ask_user before you start. Otherwise begin.
2. Show your plan first, and again each time a step is done, in exactly this form:
<steps>
- [x] A step that is done
- [ ] A step that is still open
</steps>
Use 3 to 7 short steps. The user follows them in a side panel, so do not repeat them in your text.
3. Use the tools to look at files and apps. Never invent what a file or an app contains.
4. Save results as files with write_file or as artifacts. Never change or delete something without a reason the user would agree with.
5. At the end, say in a few sentences what you did, where the results are, and what you were not sure about."#;

#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Text(String),
    /// (title, kind)
    Open(String, String),
    /// The whole artifact: (title, kind, content, whether its end arrived)
    Done(String, String, String, bool),
    Steps(Vec<ChecklistItem>),
}

enum At {
    Text,
    Artifact(String, String, String),
    Steps(String),
}

/// Takes the tags out of text that arrives in pieces.
pub struct Splitter {
    hold: String,
    at: At,
}

const OPEN: &str = "<artifact";
const STEPS: &str = "<steps>";

/// How many bytes at the end of `s` could be the beginning of `tag`.
fn maybe(s: &str, tag: &str) -> usize {
    (1..tag.len()).rev().find(|n| s.ends_with(&tag[..*n])).unwrap_or(0)
}

fn attribute(tag: &str, name: &str) -> String {
    let start = format!("{name}=\"");
    let Some((_, rest)) = tag.split_once(&start) else { return String::new() };
    rest.split('"').next().unwrap_or("").trim().to_string()
}

fn steps(body: &str) -> Vec<ChecklistItem> {
    body.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*', ' ']);
            let (mark, text) = l.strip_prefix('[')?.split_once(']')?;
            Some(ChecklistItem { text: text.trim().into(), done: mark.trim().eq_ignore_ascii_case("x") })
        })
        .filter(|c| !c.text.is_empty())
        .collect()
}

impl Splitter {
    pub fn new() -> Splitter {
        Splitter { hold: String::new(), at: At::Text }
    }
    pub fn push(&mut self, piece: &str) -> Vec<Out> {
        self.hold.push_str(piece);
        let mut out = vec![];
        loop {
            match &mut self.at {
                At::Text => {
                    let next = [OPEN, STEPS].iter().filter_map(|t| self.hold.find(t).map(|i| (i, *t))).min();
                    let Some((i, tag)) = next else {
                        let keep = maybe(&self.hold, OPEN).max(maybe(&self.hold, STEPS));
                        let text: String = self.hold.drain(..self.hold.len() - keep).collect();
                        if !text.is_empty() {
                            out.push(Out::Text(text));
                        }
                        return out;
                    };
                    if i > 0 {
                        out.push(Out::Text(self.hold.drain(..i).collect()));
                    }
                    if tag == STEPS {
                        self.hold.drain(..STEPS.len());
                        self.at = At::Steps(String::new());
                        continue;
                    }
                    let Some(end) = self.hold.find('>') else { return out };
                    let head: String = self.hold.drain(..=end).collect();
                    let title =
                        Some(attribute(&head, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| "Untitled".into());
                    let kind = match attribute(&head, "kind").to_lowercase().as_str() {
                        k @ ("doc" | "slides" | "svg" | "code") => k.to_string(),
                        "markdown" | "md" | "document" => "doc".into(),
                        _ => "html".into(),
                    };
                    out.push(Out::Open(title.clone(), kind.clone()));
                    self.at = At::Artifact(title, kind, String::new());
                }
                At::Artifact(title, kind, body) => {
                    let end = "</artifact>";
                    if let Some(i) = self.hold.find(end) {
                        body.push_str(&self.hold[..i]);
                        self.hold.drain(..i + end.len());
                        out.push(Out::Done(std::mem::take(title), std::mem::take(kind), clean(body), true));
                        self.at = At::Text;
                        continue;
                    }
                    let keep = maybe(&self.hold, end);
                    body.extend(self.hold.drain(..self.hold.len() - keep));
                    return out;
                }
                At::Steps(body) => {
                    let end = "</steps>";
                    if let Some(i) = self.hold.find(end) {
                        body.push_str(&self.hold[..i]);
                        self.hold.drain(..i + end.len());
                        out.push(Out::Steps(steps(body)));
                        self.at = At::Text;
                        continue;
                    }
                    let keep = maybe(&self.hold, end);
                    body.extend(self.hold.drain(..self.hold.len() - keep));
                    return out;
                }
            }
        }
    }
    pub fn finish(self) -> Vec<Out> {
        match self.at {
            At::Text if self.hold.is_empty() => vec![],
            At::Text => vec![Out::Text(self.hold)],
            At::Artifact(t, k, b) => vec![Out::Done(t, k, clean(&(b + &self.hold)), false)],
            At::Steps(b) => vec![Out::Steps(steps(&b))],
        }
    }
}

/// Models sometimes wrap the content in a code block anyway.
fn clean(body: &str) -> String {
    let b = body.trim();
    match b.strip_prefix("```").and_then(|b| b.strip_suffix("```")).and_then(|b| b.split_once('\n')) {
        Some((first, rest)) if !first.contains(' ') => rest.trim_end().to_string(),
        _ => b.to_string(),
    }
}

/// Leave out the content of versions that a later one replaced. `seen` holds the titles of later ones.
pub fn thin(text: &str, seen: &mut HashSet<String>) -> String {
    let mut parts: Vec<String> = vec![];
    let mut rest = text;
    while let Some(i) = rest.rfind(OPEN) {
        let (before, tag) = rest.split_at(i);
        let title = attribute(tag.split('>').next().unwrap_or(""), "title");
        let end = tag.find("</artifact>").map_or(tag.len(), |e| e + "</artifact>".len());
        parts.push(if seen.insert(title.clone()) {
            tag.to_string()
        } else {
            format!("[An earlier version of \u{201c}{title}\u{201d}]{}", &tag[end..])
        });
        rest = before;
    }
    parts.push(rest.to_string());
    parts.reverse();
    parts.concat()
}

fn escape(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// **bold**, *italic*, `code` and [links](https://...). `t` is escaped already.
fn inline(t: &str) -> String {
    let mut out = String::new();
    for (i, part) in t.split('`').enumerate() {
        if i % 2 == 1 {
            out += &format!("<code>{part}</code>");
            continue;
        }
        let mut p = part.to_string();
        for (mark, tag) in [("**", "strong"), ("*", "em")] {
            let bits: Vec<&str> = p.split(mark).collect();
            if bits.len() % 2 == 1 {
                p = bits
                    .iter()
                    .enumerate()
                    .map(|(i, b)| if i % 2 == 1 { format!("<{tag}>{b}</{tag}>") } else { b.to_string() })
                    .collect();
            }
        }
        while let Some((a, rest)) = p.split_once('[') {
            let Some((word, more)) = rest.split_once("](") else { break };
            let Some((url, after)) = more.split_once(')') else { break };
            let link = if url.starts_with("https://") || url.starts_with("http://") {
                format!("<a href=\"{url}\" target=\"_blank\" rel=\"noopener\">{word}</a>")
            } else {
                word.to_string()
            };
            out += &format!("{a}{link}");
            p = after.to_string();
        }
        out += &p;
    }
    out
}

/// A useful part of Markdown as HTML. Everything the text contains is escaped first.
pub fn markdown(text: &str) -> String {
    let mut out = String::new();
    let mut list = "";
    let mut para: Vec<String> = vec![];
    let mut lines = text.lines().peekable();
    fn flush(out: &mut String, para: &mut Vec<String>) {
        if !para.is_empty() {
            *out += &format!("<p>{}</p>", inline(&para.join(" ")));
            para.clear();
        }
    }
    while let Some(raw) = lines.next() {
        let l = raw.trim();
        let item = [("- ", "ul"), ("* ", "ul"), ("+ ", "ul")]
            .iter()
            .find_map(|(m, k)| l.strip_prefix(m).map(|t| (t, *k)))
            .or_else(|| {
                l.split_once(". ")
                    .filter(|(n, _)| !n.is_empty() && n.len() < 4 && n.bytes().all(|b| b.is_ascii_digit()))
                    .map(|x| (x.1, "ol"))
            });
        if item.map(|i| i.1) != Some(list)
            && !list.is_empty()
            && !(l.is_empty() && lines.peek().is_some_and(|n| n.trim_start().starts_with(['-', '*'])))
        {
            out += &format!("</{list}>");
            list = "";
        }
        if let Some(code) = l.strip_prefix("```") {
            flush(&mut out, &mut para);
            let body: Vec<&str> = lines.by_ref().take_while(|l| !l.trim_start().starts_with("```")).collect();
            out += &format!("<pre data-lang=\"{}\"><code>{}</code></pre>", escape(code), escape(&body.join("\n")));
        } else if let Some((t, kind)) = item {
            flush(&mut out, &mut para);
            if list.is_empty() {
                out += &format!("<{kind}>");
                list = kind;
            }
            let t = escape(t);
            let t = match (t.strip_prefix("[ ] "), t.strip_prefix("[x] ").or(t.strip_prefix("[X] "))) {
                (Some(t), _) => format!("<label class=\"todo\"><input type=\"checkbox\">{}</label>", inline(t)),
                (_, Some(t)) => format!("<label class=\"todo\"><input type=\"checkbox\" checked>{}</label>", inline(t)),
                _ => inline(&t),
            };
            out += &format!("<li>{t}</li>");
        } else if l.starts_with('#') {
            flush(&mut out, &mut para);
            let n = l.bytes().take_while(|b| *b == b'#').count().min(4);
            out += &format!("<h{n}>{}</h{n}>", inline(&escape(l.trim_start_matches('#').trim())));
        } else if l.len() >= 3 && l.bytes().all(|b| b == b'-' || b == b'*' || b == b'_') {
            flush(&mut out, &mut para);
            out += "<hr>";
        } else if let Some(q) = l.strip_prefix('>') {
            flush(&mut out, &mut para);
            out += &format!("<blockquote>{}</blockquote>", inline(&escape(q.trim())));
        } else if l.starts_with('|') && l.ends_with('|') && l.len() > 1 {
            flush(&mut out, &mut para);
            let cells = |l: &str| -> Vec<String> {
                l.trim().trim_matches('|').split('|').map(|c| inline(&escape(c.trim()))).collect()
            };
            let head = cells(l);
            let ruled = lines.peek().is_some_and(|n| n.contains("---"));
            out += "<div class=\"wide\"><table>";
            if ruled {
                lines.next();
            }
            let tag = if ruled { "th" } else { "td" };
            out += &format!("<tr>{}</tr>", head.iter().map(|c| format!("<{tag}>{c}</{tag}>")).collect::<String>());
            while let Some(n) = lines.next_if(|n| n.trim().starts_with('|')) {
                out += &format!("<tr>{}</tr>", cells(n).iter().map(|c| format!("<td>{c}</td>")).collect::<String>());
            }
            out += "</table></div>";
        } else if l.is_empty() {
            flush(&mut out, &mut para);
        } else {
            para.push(escape(l));
        }
    }
    flush(&mut out, &mut para);
    if !list.is_empty() {
        out += &format!("</{list}>");
    }
    out
}

/// Gives an artifact its memory and its model. Requests go to the page around it, which decides.
const BRIDGE: &str = r#"<script>(()=>{let n=0;const open=new Map(),own=new Map();const alone=window.parent===window;
addEventListener("message",e=>{const m=e.data;if(!m||m.caius!=="answer")return;const f=open.get(m.id);if(!f)return;open.delete(m.id);m.error?f[1](new Error(m.error)):f[0](m.value??null)});
const ask=(what,data)=>new Promise((ok,no)=>{if(alone){if(what==="complete")return no(new Error("This works only inside Caius."));const k=data.key;if(what==="get")return ok(own.get(k)??null);if(what==="set"){own.set(k,data.value);return ok(null)}if(what==="delete"){own.delete(k);return ok(null)}return ok([...own.keys()])}
open.set(++n,[ok,no]);parent.postMessage({caius:"ask",id:n,what,...data},"*")});
window.caius={storage:{get:key=>ask("get",{key:String(key)}),set:(key,value)=>ask("set",{key:String(key),value:typeof value==="string"?value:JSON.stringify(value)}),delete:key=>ask("delete",{key:String(key)}),list:()=>ask("list",{})},complete:prompt=>ask("complete",{prompt:String(prompt)})}})()</script>"#;

const DOC: &str = r#"<style>:root{color-scheme:light}body{margin:0;background:#f4f3f0;color:#23221f;font:17px/1.65 ui-serif,Georgia,"Source Serif 4",serif}main{max-width:44rem;margin:28px auto;background:#fff;padding:56px clamp(20px,7vw,72px) 72px;border-radius:6px;box-shadow:0 1px 3px #0002,0 12px 40px #0000000f;outline:0}h1{font-size:2.1em;line-height:1.15;margin:0 0 .6em;letter-spacing:-.02em;text-wrap:balance}h2{font-size:1.35em;margin:1.7em 0 .4em}h3{font-size:1.1em;margin:1.4em 0 .3em}a{color:#2b5fd9}li{margin:.25em 0}.todo{display:flex;gap:.6em;align-items:baseline}ul:has(.todo){list-style:none;padding-left:0}code{font:.86em ui-monospace,monospace;background:#f1efeb;border-radius:4px;padding:.1em .35em}pre{background:#f7f6f3;border:1px solid #e6e3dc;border-radius:8px;padding:14px;overflow:auto}pre code{background:none;padding:0}blockquote{margin:1em 0;padding-left:1em;border-left:3px solid #d8d3c8;color:#5b574e}hr{border:0;border-top:1px solid #e2ded5;margin:2em 0}.wide{overflow-x:auto}table{border-collapse:collapse;width:100%;font-size:.93em}th,td{border-bottom:1px solid #e6e3dc;padding:.5em .6em;text-align:left;vertical-align:top}@media(max-width:640px){main{margin:0;border-radius:0;padding:28px 20px 60px;box-shadow:none}body{background:#fff}}@media print{body{background:#fff}main{box-shadow:none;margin:0;padding:0}}</style>"#;

const DECK: &str = r#"<style>:root{color-scheme:dark}*{box-sizing:border-box}body{margin:0;height:100vh;overflow:hidden;background:#0d1016;color:#f3f4f8;font:clamp(16px,2.5vw,30px)/1.45 system-ui,sans-serif}section{position:absolute;inset:0;display:flex;flex-direction:column;justify-content:center;gap:.5em;padding:7vh 9vw 11vh;opacity:0;visibility:hidden;transition:opacity .35s,visibility .35s;background:radial-gradient(120% 90% at 85% 10%,#1d2b55 0,#0d1016 62%)}section.on{opacity:1;visibility:visible}h1{font-size:2.3em;line-height:1.08;letter-spacing:-.03em;margin:0;text-wrap:balance}h2{font-size:1.65em;line-height:1.12;letter-spacing:-.02em;margin:0;text-wrap:balance}p,ul,ol{margin:.35em 0 0;color:#c9cede;max-width:34em}li{margin:.35em 0}strong{color:#fff}table{border-collapse:collapse}td,th{padding:.3em .8em .3em 0;border-bottom:1px solid #ffffff22;text-align:left}nav{position:fixed;inset:auto 0 0;display:flex;align-items:center;gap:12px;padding:10px 16px;font-size:14px;color:#9aa3ba;z-index:2}nav i{flex:1;height:3px;border-radius:3px;background:#ffffff1f;overflow:hidden}nav b{display:block;height:100%;background:#7b8fff;transition:width .3s}button{min-width:44px;height:36px;border:1px solid #ffffff2a;border-radius:9px;background:#ffffff0d;color:inherit;font-size:17px;cursor:pointer}@media print{body{overflow:visible;height:auto}section{position:relative;height:100vh;opacity:1;visibility:visible;break-after:page}nav{display:none}}</style>"#;
const DECK_END: &str = r#"<nav><button aria-label="Previous slide">‹</button><button aria-label="Next slide">›</button><i><b></b></i><span></span></nav><script>(()=>{const s=[...document.querySelectorAll("section")],[a,b]=document.querySelectorAll("nav button");let n=0;const go=i=>{n=Math.max(0,Math.min(s.length-1,i));s.forEach((x,k)=>x.classList.toggle("on",k===n));document.querySelector("nav b").style.width=(n+1)*100/s.length+"%";document.querySelector("nav span").textContent=n+1+" / "+s.length};a.onclick=()=>go(n-1);b.onclick=()=>go(n+1);addEventListener("keydown",e=>{if(["ArrowRight","PageDown"," "].includes(e.key))go(n+1);if(["ArrowLeft","PageUp"].includes(e.key))go(n-1)});let x;addEventListener("pointerdown",e=>x=e.clientX);addEventListener("pointerup",e=>{if(Math.abs(e.clientX-x)>50)go(n+(e.clientX<x?1:-1))});go(0)})()</script>"#;

/// The complete page of an artifact.
pub fn page(kind: &str, name: &str, body: &str) -> String {
    let head = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title>",
        escape(name)
    );
    match kind {
        "svg" => body.to_string(),
        "doc" => format!("{head}{DOC}<main>{}</main></html>", markdown(body)),
        "slides" => format!(
            "{head}{DECK}{}{DECK_END}</html>",
            if body.contains("<section") { body.to_string() } else { format!("<section>{body}</section>") }
        ),
        "code" => format!(
            "{head}<style>body{{margin:0;background:#15161a;color:#e6e8ef;font:14px/1.6 ui-monospace,monospace}}pre{{margin:0;padding:22px;white-space:pre-wrap;overflow-wrap:anywhere}}</style><pre>{}</pre></html>",
            escape(body)
        ),
        _ => {
            let lower = body.to_lowercase();
            // The bridge comes first, so the page's own scripts find it.
            match lower.find("<head>") {
                Some(i) => format!("{}{BRIDGE}{}", &body[..i + 6], &body[i + 6..]),
                None if lower.trim_start().starts_with("<!doctype") => {
                    match lower.find("<html").and_then(|i| lower[i..].find('>').map(|e| i + e + 1)) {
                        Some(i) => format!("{}{BRIDGE}{}", &body[..i], &body[i..]),
                        None => format!("{body}{BRIDGE}"),
                    }
                }
                None => format!("{head}{BRIDGE}{body}</html>"),
            }
        }
    }
}

/// The words for a kind, as the library shows them.
pub fn label(kind: &str) -> &'static str {
    match kind {
        "doc" => "Doc",
        "slides" => "Slides",
        "svg" => "Picture",
        "code" => "Code",
        _ => "App",
    }
}

/// The end of the file name when an artifact is saved.
pub fn ending(kind: &str) -> &'static str {
    match kind {
        "doc" => "md",
        "svg" => "svg",
        "code" => "txt",
        _ => "html",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str, n: usize) -> Vec<Out> {
        let chars: Vec<char> = text.chars().collect();
        let mut s = Splitter::new();
        let mut out: Vec<Out> = chars.chunks(n).flat_map(|c| s.push(&c.iter().collect::<String>())).collect();
        out.extend(s.finish());
        // Text in pieces reads like text in one.
        out.into_iter().fold(vec![], |mut v, o| {
            match (v.last_mut(), o) {
                (Some(Out::Text(a)), Out::Text(b)) => a.push_str(&b),
                (_, o) => v.push(o),
            }
            v
        })
    }

    #[test]
    fn artifacts_and_steps_leave_the_text_however_it_is_cut() {
        let t = "Here < it is:\n<artifact title=\"A <b\" kind=\"doc\">\n# Hé\n</artifact>\nDone <steps>\n- [x] one\n- [ ] two\n</steps>!";
        for n in [1, 3, 11, 500] {
            let o = all(t, n);
            assert_eq!(o[0], Out::Text("Here < it is:\n".into()), "{n}");
            assert_eq!(o[1], Out::Open("A <b".into(), "doc".into()));
            assert_eq!(o[2], Out::Done("A <b".into(), "doc".into(), "# Hé".into(), true));
            assert_eq!(
                o[4],
                Out::Steps(vec![
                    ChecklistItem { text: "one".into(), done: true },
                    ChecklistItem { text: "two".into(), done: false }
                ])
            );
            assert_eq!(o[5], Out::Text("!".into()));
        }
        assert!(
            matches!(&all("<artifact title=\"x\">abc", 2)[1], Out::Done(_, k, b, false) if k == "html" && b == "abc")
        );
    }

    #[test]
    fn only_the_latest_version_goes_back_to_the_model() {
        let mut seen = HashSet::new();
        let new = "b <artifact title=\"T\" kind=\"doc\">new</artifact> c";
        assert_eq!(thin(new, &mut seen), new);
        assert_eq!(
            thin("a <artifact title=\"T\">old</artifact> z", &mut seen),
            "a [An earlier version of \u{201c}T\u{201d}] z"
        );
    }

    #[test]
    fn documents_cannot_bring_their_own_scripts() {
        let h = markdown(
            "# T <script>\n\n- **a** `x<y`\n- [ ] b\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n[bad](javascript:alert(1)) [ok](https://a.b)",
        );
        assert!(!h.contains("<script") && !h.contains("javascript:"), "{h}");
        assert!(
            h.contains("<h1>T &lt;script&gt;</h1>") && h.contains("<li><strong>a</strong> <code>x&lt;y</code></li>"),
            "{h}"
        );
        assert!(h.contains("<th>A</th>") && h.contains("<td>2</td>") && h.contains("href=\"https://a.b\""), "{h}");
    }

    #[test]
    fn a_page_gets_its_bridge_before_its_own_scripts() {
        for body in [
            "<!doctype html><html><head><script>x()</script></head></html>",
            "<script>x()</script>",
            "<!doctype html><html lang=en><script>x()</script></html>",
        ] {
            let p = page("html", "n", body);
            assert!(p.find("window.caius=").unwrap() < p.find("x()").unwrap(), "{body}");
        }
    }
}
