//! Workspace browser, downloads, and the files a session has changed.
use crate::bridge::ask;
use crate::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Save through a temporary data link, which works in the desktop web view and in browsers.
pub fn save(name: &str, href: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(el) = doc.create_element("a") else { return };
    let a: web_sys::HtmlAnchorElement = el.unchecked_into();
    a.set_href(href);
    a.set_download(name);
    if let Some(body) = doc.body() {
        let _ = body.append_child(&a);
        a.click();
        let _ = body.remove_child(&a);
    }
}

/// Download one file of the session's folder. Secrets are masked in text files.
pub fn download(app: App, session: String, path: String) {
    spawn_local(async move {
        match ask(M::WorkspaceFile { session, path: path.clone() }).await {
            Ok(v) => {
                if v["hidden"] == true {
                    app.bad(format!("{path} is a credential file, so it is not downloaded."));
                    return;
                }
                if v["too_big"] == true {
                    app.bad(format!("{path} is larger than 2 MB, so it cannot be downloaded here."));
                    return;
                }
                let name = path.rsplit('/').next().unwrap_or("file").to_string();
                let href = match v["base64"].as_str() {
                    Some(b) => format!("data:application/octet-stream;base64,{b}"),
                    None => format!(
                        "data:text/plain;charset=utf-8,{}",
                        String::from(js_sys::encode_uri_component(v["text"].as_str().unwrap_or("")))
                    ),
                };
                save(&name, &href);
                if v["redacted"].as_array().is_some_and(|a| !a.is_empty()) {
                    app.note(format!("Saved {name} with secrets masked."));
                }
            }
            Err(e) => app.bad(e),
        }
    });
}

/// Largest text file that can be read. All of it goes into the message.
const TEXT_LIMIT: f64 = 512.0 * 1024.0;

/// The files chosen in a file field. The field is emptied, so the same file can be chosen again.
pub fn chosen(field: NodeRef<leptos::html::Input>) -> Vec<web_sys::File> {
    let Some(input) = field.get_untracked() else { return vec![] };
    let list = input.files().map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect()).unwrap_or_default();
    input.set_value("");
    list
}

/// (name, text) of a file, or why it cannot be used.
pub async fn read_text(f: web_sys::File) -> Result<(String, String), String> {
    let name = f.name();
    if f.size() > TEXT_LIMIT {
        return Err(format!("{name} is larger than 512 KB. Use a smaller part of it."));
    }
    match JsFuture::from(f.text()).await.ok().and_then(|t| t.as_string()) {
        Some(t) if !t.contains(['\0', '\u{fffd}']) => Ok((name, t)),
        _ => Err(format!("{name} is not a text file. Copy the text out of it, or send a picture of the page.")),
    }
}

/// A chosen file, ready to go with a message. Pictures are made small enough for a model.
pub async fn read_upload(f: web_sys::File) -> Result<add::Attached, String> {
    let kind = f.type_();
    if !kind.starts_with("image/") || kind.contains("svg") {
        return read_text(f).await.map(|(name, text)| add::Attached { name, text, picture: None });
    }
    let name = f.name();
    let picture =
        bridge::picture(&f).await.ok_or_else(|| format!("{name} cannot be read as a picture. Try JPEG or PNG."))?;
    Ok(add::Attached { name, text: String::new(), picture: Some(picture) })
}

/// Save the open chat, or every recent chat when none is open, as one Markdown file.
pub fn save_chats(app: App) {
    save_some(app, app.id());
}

pub fn save_all(app: App) {
    save_some(app, None);
}

fn save_some(app: App, one: Option<String>) {
    let ids: Vec<String> = match &one {
        Some(id) => vec![id.clone()],
        None => {
            app.sessions.with_untracked(|v| v.iter().filter_map(|s| s["id"].as_str().map(str::to_string)).collect())
        }
    };
    if ids.is_empty() {
        app.toast("There are no chats to download yet.");
        return;
    }
    spawn_local(async move {
        let mut out = String::new();
        for id in ids {
            match ask(M::GetSession { session: id }).await {
                Ok(v) => out += &transcript(&v),
                Err(e) => return app.bad(e),
            }
        }
        let href = format!("data:text/markdown;charset=utf-8,{}", String::from(js_sys::encode_uri_component(&out)));
        save(if one.is_some() { "caius-chat.md" } else { "caius-chats.md" }, &href);
    });
}

fn transcript(v: &Value) -> String {
    let title = v["session"]["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Untitled");
    let mut out = format!("# {title}\n\n");
    for m in v["messages"].as_array().into_iter().flatten() {
        let who = match m["role"].as_str() {
            Some("user") => "You",
            Some("assistant") => "Caius",
            _ => continue,
        };
        let text: Vec<&str> = m["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["kind"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect();
        if !text.is_empty() {
            out += &format!("**{who}**\n\n{}\n\n", text.join("\n\n"));
        }
    }
    out
}

/// Files the session has changed, shown at the end of a reply with Download buttons.
pub fn push_changed(app: App) {
    let Some(session) = app.id() else { return };
    spawn_local(async move {
        let Ok(v) = ask(M::Diff { session: session.clone() }).await else { return };
        // The reader may have opened another chat in the meantime.
        if app.id().as_ref() != Some(&session) {
            return;
        }
        let list: Vec<(String, String)> = v["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| Some((f["path"].as_str()?.to_string(), f["kind"].as_str()?.to_string())))
            .collect();
        if !list.is_empty() {
            app.push(Kind::Files(list), String::new());
        }
    });
}

/// Browse the folder, search by name, and open files (masked).
#[component]
pub fn FilesPanel() -> impl IntoView {
    let app = expect_context::<App>();
    let listing = RwSignal::new(None::<Result<(String, Vec<Value>), String>>);
    let query = RwSignal::new(String::new());
    let opened = RwSignal::new(None::<(String, Value)>);
    let go = move |path: String, q: String| {
        let Some(session) = app.id() else { return };
        spawn_local(async move {
            let msg = M::WorkspaceList {
                session,
                path: (!path.is_empty()).then(|| path.clone()),
                query: (!q.trim().is_empty()).then_some(q),
            };
            let r = ask(msg).await.map(|v| {
                (v["path"].as_str().unwrap_or("").to_string(), v["entries"].as_array().cloned().unwrap_or_default())
            });
            listing.set(Some(r));
        });
    };
    go(String::new(), String::new());
    let here = move || listing.get().and_then(Result::ok).map(|(p, _)| p).unwrap_or_default();
    let open_file = move |path: String| {
        let Some(session) = app.id() else { return };
        spawn_local(async move {
            match ask(M::WorkspaceFile { session, path: path.clone() }).await {
                Ok(v) => opened.set(Some((path, v))),
                Err(e) => app.bad(e),
            }
        });
    };
    view! {
        <div class="row" style="margin-bottom:.75rem">
            <button class="btn" disabled=move || here().is_empty() on:click=move |_| {
                let p = here();
                let parent = p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
                opened.set(None);
                go(parent, String::new());
            }>"Up"</button>
            <span class="mono soft" style="flex:1;overflow-wrap:anywhere">{move || { let h = here(); if h.is_empty() { "/".to_string() } else { format!("/{h}") } }}</span>
        </div>
        <form style="margin:0 0 .75rem;grid-template-columns:1fr" on:submit=move |e| { e.prevent_default(); go(here(), query.get_untracked()); }>
            <input aria-label="Search files by name" placeholder="Search by name, then Enter" prop:value=query on:input=move |e| query.set(event_target_value(&e))/>
        </form>
        {move || match listing.get() {
            None => view! { <div aria-label="Loading"><div class="skel"></div><div class="skel"></div></div> }.into_any(),
            Some(Err(e)) => view! { <p class="bad">{e}</p> }.into_any(),
            Some(Ok((_, entries))) if entries.is_empty() => view! { <p class="soft">"Nothing here."</p> }.into_any(),
            Some(Ok((_, entries))) => view! {
                <div>{entries.into_iter().map(|x| {
                    let path = x["path"].as_str().unwrap_or("").to_string();
                    let name = path.rsplit('/').next().unwrap_or("").to_string();
                    let (dir, hidden, size) = (x["dir"] == true, x["hidden"] == true, x["size"].as_u64().unwrap_or(0));
                    let session = app.id().unwrap_or_default();
                    if dir {
                        let p = path.clone();
                        view! { <div class="entry"><button class="item" on:click=move |_| { opened.set(None); go(p.clone(), String::new()) }>{format!("{name}/")}</button></div> }.into_any()
                    } else if hidden {
                        view! { <div class="entry"><div class="soft">{format!("{name}  (credential file: contents are never shown)")}</div></div> }.into_any()
                    } else {
                        let (p, p2) = (path.clone(), path.clone());
                        view! { <div class="entry">
                            <button class="item" on:click=move |_| open_file(p.clone())>{format!("{name}  ({} KB)", size / 1024)}</button>
                            <button class="btn" on:click=move |_| download(app, session.clone(), p2.clone())>"Download"</button>
                        </div> }.into_any()
                    }
                }).collect_view()}</div>
            }.into_any(),
        }}
        {move || opened.get().map(|(path, v)| {
            let note = if v["hidden"] == true {
                "This is a credential file. Its contents are never shown.".to_string()
            } else if v["too_big"] == true {
                "This file is larger than 2 MB. Open it in an editor.".to_string()
            } else if v["binary"] == true {
                format!("Binary file, {} bytes. Download it to open it.", v["size"])
            } else {
                let kinds: Vec<&str> = v["redacted"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                if kinds.is_empty() { String::new() } else { format!("Masked: {}", kinds.join(", ")) }
            };
            let text = v["text"].as_str().unwrap_or("").to_string();
            view! {
                <section style="margin-top:1rem">
                    <h2 class="mono">{path}</h2>
                    <p class="soft">{note}</p>
                    <pre>{text}</pre>
                </section>
            }
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcripts_keep_only_what_was_said() {
        let v = json!({"session": {"title": "Trip"}, "messages": [
            {"role": "user", "blocks": [{"kind": "text", "text": "hi"}]},
            {"role": "tool", "blocks": [{"kind": "text", "text": "log"}]},
            {"role": "assistant", "blocks": [{"kind": "tool_use", "name": "x"}, {"kind": "text", "text": "hello"}]},
        ]});
        assert_eq!(transcript(&v), "# Trip\n\n**You**\n\nhi\n\n**Caius**\n\nhello\n\n");
    }
}
