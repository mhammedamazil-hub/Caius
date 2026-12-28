//! Pages that list what the daemon keeps. Each one shows loading, empty, error and content states.
use crate::bridge::ask;
use crate::extras::{ModelsOf, OmniRouteExtra};
use crate::settings::Top;
use crate::*;
use caius_protocol::Scope;
use std::collections::BTreeMap;

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

fn list_msg(p: Page) -> M {
    match p {
        Page::Providers => M::ProviderList,
        Page::Devices => M::DeviceList,
        Page::Routines => M::RoutineList,
        _ => M::MemoryList { project: None, history: false },
    }
}

/// Fields of the "add" form: (key, label, placeholder).
type Field = (&'static str, &'static str, &'static str);

fn about(p: Page) -> (&'static str, &'static str, &'static [Field]) {
    match p {
        Page::Providers => (
            "Local models are free. Hosted models, including routes through OmniRoute, cost what their upstream provider charges and may receive your chats. Use the OmniRoute card for guided setup, or add another provider below.",
            "No model set up. Caius needs one to answer.",
            &[
                ("name", "Name", "local"),
                ("kind", "Kind: ollama, openai_compatible, anthropic or omniroute", "ollama"),
                ("base_url", "Base URL", "http://127.0.0.1:11434"),
                ("model", "Model (optional: choose one from the list after saving)", ""),
                ("key", "Key (if needed)", "env:NAME, or a key to keep in the keychain"),
            ],
        ),
        Page::Devices => (
            "Use Caius on this computer from your phone. The work happens here; the phone shows it and sends your answers over an encrypted connection.",
            "No devices paired.",
            &[],
        ),
        Page::Routines => (
            "Tasks on a schedule. They can only read, unless you allow more in the terminal with --tools.",
            "No routines yet.",
            &[
                ("name", "Name", "weekly summary"),
                ("cron", "Schedule (cron)", "0 9 * * 1"),
                ("prompt", "Task", "Summarise what changed this week"),
                ("cwd", "Folder", "/path/to/project"),
            ],
        ),
        _ => (
            "Everything Caius remembers. Facts are used only when they fit the request.",
            "Nothing remembered yet.",
            &[("subject", "Subject", "answer style"), ("fact", "Fact", "prefers short answers")],
        ),
    }
}

/// `Name=value` lines to a header map.
pub fn parse_headers(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

fn add_msg(p: Page, get: impl Fn(&str) -> String) -> Option<M> {
    let opt = |k: &str| Some(get(k)).filter(|v| !v.is_empty());
    Some(match p {
        Page::Memory => M::MemoryAdd { subject: get("subject"), fact: get("fact"), project: None },
        Page::Providers => M::ProviderAdd {
            name: get("name"),
            kind: get("kind"),
            base_url: get("base_url"),
            key: opt("key"),
            model: get("model"),
        },
        Page::Routines => M::RoutineAdd {
            name: get("name"),
            cron: get("cron"),
            prompt: get("prompt"),
            cwd: get("cwd"),
            tools: vec![],
            run_missed: false,
        },
        _ => return None,
    })
}

/// (heading, details, actions). An action that removes something asks twice.
type Row = (String, String, Vec<(&'static str, M, bool)>);

fn rows(p: Page, v: &Value) -> Vec<Row> {
    let list = match p {
        Page::Providers => &v["providers"],
        _ => v,
    };
    list.as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let (id, name) = (s(x, "id"), s(x, "name"));
            match p {
                Page::Providers => (
                    name.clone(),
                    format!(
                        "{} at {}. Cost: {}. {}",
                        s(x, "kind"),
                        s(x, "base_url"),
                        s(x, "cost"),
                        if v["default"]["provider"] == name.as_str() {
                            format!("Default, model {}", s(&v["default"], "model"))
                        } else {
                            String::new()
                        }
                    ),
                    vec![("Test", M::ProviderTest { name, model: None }, false)],
                ),
                Page::Devices => {
                    let gone = !x["revoked_at"].is_null();
                    let rights: Vec<&str> =
                        x["scopes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    (
                        name,
                        if gone { "Access removed".into() } else { format!("May: {}", rights.join(", ")) },
                        if gone { vec![] } else { vec![("Remove access", M::DeviceRevoke { id }, true)] },
                    )
                }
                Page::Routines => {
                    let on = x["enabled"] == true;
                    (
                        format!("{name} ({})", if on { "on" } else { "off" }),
                        format!("{} in {}: {}", s(x, "cron"), s(x, "cwd"), s(x, "prompt")),
                        vec![
                            (
                                if on { "Turn off" } else { "Turn on" },
                                M::RoutineEnable { id: id.clone(), enabled: !on },
                                false,
                            ),
                            ("Run now", M::RoutineRun { id }, false),
                        ],
                    )
                }
                _ => {
                    let pinned = x["pinned"] == true;
                    (
                        format!("{}: {}", s(x, "subject"), s(x, "fact")),
                        format!(
                            "{}, {}, used {} times{}",
                            s(x, "scope"),
                            s(x, "origin").replace('_', " "),
                            x["use_count"],
                            if pinned { ", pinned" } else { "" }
                        ),
                        vec![
                            (
                                if pinned { "Unpin" } else { "Pin" },
                                M::MemoryPin { id: id.clone(), pinned: !pinned },
                                false,
                            ),
                            ("Forget", M::MemoryForget { id }, true),
                        ],
                    )
                }
            }
        })
        .collect()
}

#[component]
fn Act(label: &'static str, msg: M, twice: bool, run: Callback<M>) -> impl IntoView {
    let armed = RwSignal::new(false);
    view! {
        <button class="btn" class:danger=armed on:blur=move |_| armed.set(false) on:click=move |_| {
            if twice && !armed.get_untracked() { armed.set(true) } else { armed.set(false); run.run(msg.clone()) }
        }>{move || if armed.get() { "Click again to confirm" } else { label }}</button>
    }
}

/// Dark squares of a code drawn with half blocks, two rows of squares in one line of text.
fn squares(text: &str) -> (usize, Vec<(usize, usize)>) {
    let mut out = vec![];
    let mut width = 0;
    for (y, line) in text.lines().enumerate() {
        for (x, c) in line.chars().enumerate() {
            width = width.max(x + 1);
            if matches!(c, '\u{2580}' | '\u{2588}') {
                out.push((x, y * 2));
            }
            if matches!(c, '\u{2584}' | '\u{2588}') {
                out.push((x, y * 2 + 1));
            }
        }
    }
    (width, out)
}

/// The code as a picture. A camera reads it at any size, which text with gaps does not allow.
#[component]
fn Qr(text: String) -> impl IntoView {
    let (n, dark) = squares(&text);
    let path: String = dark.iter().map(|(x, y)| format!("M{x} {y}h1v1h-1z")).collect();
    view! { <svg class="qr" viewBox=format!("0 0 {n} {n}") role="img" aria-label="Pairing QR code" shape-rendering="crispEdges"><path d=path/></svg> }
}

#[component]
pub fn Data(page: Page) -> impl IntoView {
    let app = expect_context::<App>();
    let data = RwSignal::new(None::<Result<Value, String>>);
    let told = RwSignal::new(None::<Result<String, String>>);
    let form = RwSignal::new(BTreeMap::<&'static str, String>::new());
    let invite = RwSignal::new(None::<Value>);
    let (text, empty, fields) = about(page);
    let load = move || spawn_local(async move { data.set(Some(ask(list_msg(page)).await)) });
    load();
    let run = Callback::new(move |m: M| {
        told.set(Some(Ok("Working...".into())));
        spawn_local(async move {
            told.set(Some(match ask(m).await {
                Ok(v) => {
                    let mut t = vec![];
                    if v["ok"] == true {
                        t.push(format!(
                            "It works: {} answered \u{201c}{}\u{201d} in {} ms.",
                            s(&v, "model"),
                            s(&v, "reply"),
                            v["ms"]
                        ));
                    }
                    t.extend(
                        v["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string),
                    );
                    t.extend(v["note"].as_str().map(str::to_string));
                    Ok(if t.is_empty() { "Done.".into() } else { t.join(" ") })
                }
                Err(e) => Err(e),
            }));
            load();
        });
    });
    let omni_saved = Callback::new(move |_| load());
    view! {
        <main class="page sheet-page">
            <Top page=page/>
            <p class="soft">{text}</p>
            <div aria-live="polite">{move || told.get().map(|r| match r { Ok(t) => view! { <p>{t}</p> }.into_any(), Err(e) => view! { <p class="bad">{e}</p> }.into_any() })}</div>
            {(page == Page::Providers).then(|| view! { <OmniRouteExtra on_saved=omni_saved/> })}
            {move || app.pairing.get().filter(|_| page == Page::Devices).map(|(id, name, code)| {
                let (a, b) = (id.clone(), id);
                let answer = move |pairing: String, accept: bool| { app.pairing.set(None); invite.set(None); run.run(M::DeviceConfirm { pairing, accept }) };
                view! { <section class="card" aria-live="assertive">
                    <h2>{format!("\u{201c}{name}\u{201d} wants to connect")}</h2>
                    <p>"Does the device show this code? "<strong class="num" style="font-size:1.5rem">{code}</strong></p>
                    <div class="row"><button class="btn go" on:click=move |_| answer(a.clone(), true)>"Yes, connect it"</button><button class="btn" on:click=move |_| answer(b.clone(), false)>"No"</button></div>
                </section> }
            })}
            {(page == Page::Devices).then(|| view! {
                <div style="margin-bottom:1.5rem">
                    <button class="btn go" on:click=move |_| spawn_local(async move {
                        match ask(M::DevicePair { scopes: vec![Scope::View, Scope::Chat, Scope::Approve, Scope::Run] }).await { Ok(v) => invite.set(Some(v)), Err(e) => told.set(Some(Err(e))) }
                    })>"Show a QR code"</button>
                    {move || invite.get().map(|v| view! { <div style="margin-top:1rem"><ol><li>"Install Caius on your phone and open it."</li><li>"Scan this code with it."</li><li>"Compare the six digits both screens show, then confirm here."</li></ol><Qr text=s(&v, "qr")/><p class="soft fine">"The code works once and expires in 5 minutes. Another computer can use the text below with caius remote pair."</p><pre style="margin-top:1rem">{s(&v, "code")}</pre></div> })}
                </div>
            })}
            {(!fields.is_empty()).then(|| view! {
                <details><summary class="btn" style="display:inline-flex;align-items:center">"Add"</summary>
                <form on:submit=move |e| { e.prevent_default(); if let Some(m) = add_msg(page, |k| form.with_untracked(|f| f.get(k).cloned().unwrap_or_default().trim().to_string())) { run.run(m) } }>
                    {fields.iter().map(|(k, label, hint)| view! {
                        <label>{*label}<input placeholder=*hint autocomplete="off" type=if matches!(*k, "key" | "token") { "password" } else { "text" } on:input=move |e| form.update(|f| { f.insert(k, event_target_value(&e)); })/></label>
                    }).collect_view()}
                    <div><button class="btn go" type="submit">"Save"</button></div>
                </form></details>
            })}
            {move || match data.get() {
                None => view! { <div aria-label="Loading"><div class="skel"></div><div class="skel"></div><div class="skel"></div></div> }.into_any(),
                Some(Err(e)) => view! { <div><p class="bad">{e}</p><button class="btn" on:click=move |_| load()>"Try again"</button></div> }.into_any(),
                Some(Ok(v)) => {
                    let r = rows(page, &v);
                    if r.is_empty() { return view! { <p class="soft">{empty}</p> }.into_any() }
                    view! { <div>{r.into_iter().map(|(h, d, acts)| {
                        let models = (page == Page::Providers).then(|| view! { <ModelsOf name=h.clone()/> });
                        view! {
                            <div class="entry"><div><strong>{h}</strong><br/><span class="soft">{d}</span>{models}</div>
                            <div class="row">{acts.into_iter().map(|(label, msg, twice)| view! { <Act label=label msg=msg twice=twice run=run/> }).collect_view()}</div></div>
                        }
                    }).collect_view()}</div> }.into_any()
                }
            }}
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::squares;

    #[test]
    fn a_code_drawn_as_text_becomes_squares() {
        assert_eq!(squares("\u{2588}\u{2580}\n \u{2584}"), (2, vec![(0, 0), (0, 1), (1, 0), (1, 3)]));
    }
}
