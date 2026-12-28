//! Cowork: the same message box, for work that takes several steps. Only what is in this file is
//! added when someone chooses it: a folder, the apps in use, how often to ask, ideas for tasks,
//! and a side panel with progress, results and context.
use crate::icons::Icon;
use crate::*;

/// (icon, title, note, message)
const IDEAS: [(&str, &str, &str, &str); 6] = [
    (
        "folder",
        "Tidy a folder",
        "Sort files and name them well",
        "Look at my working folder, suggest a clear structure, and write it down as a plan before you change anything.",
    ),
    (
        "note",
        "Turn notes into a report",
        "From rough text to something to send",
        "Read the notes in my working folder and turn them into a short report with findings, open questions and next steps.",
    ),
    (
        "sparkle",
        "Make sense of numbers",
        "Find what stands out",
        "Read the data file in my working folder. Tell me what stands out and make an interactive chart of it.",
    ),
    (
        "clock",
        "Prepare my day",
        "Calendar and mail in one page",
        "Look at my calendar and unread mail of today and make a one-page brief: what matters, what to prepare, what can wait.",
    ),
    (
        "search",
        "Research a topic",
        "With sources",
        "Research this topic on the web and write a two-page summary with links to the sources: ",
    ),
    ("cards", "Build a small tool", "An app that fits my work", "Build a small app that helps me with this: "),
];

/// Chat or Cowork. This switch is all that the chat itself gets.
#[component]
pub fn Switch() -> impl IntoView {
    let app = expect_context::<App>();
    let set = move |on: bool| {
        if app.cowork.get_untracked() == on {
            return;
        }
        app.cowork.set(on);
        if let Some(id) = app.id() {
            web::with(|s| s.set_cowork(&id, on));
            web::save(0.0);
        }
        if on && !narrow() && app.id().is_some() {
            app.panel.set(Some(Panel::Cowork));
        } else if !on && app.panel.get_untracked() == Some(Panel::Cowork) {
            app.panel.set(None);
        }
    };
    view! {
        <div class="seg way" role="group" aria-label="How to work"><button aria-pressed=move || (!app.cowork.get()).to_string() on:click=move |_| set(false)>"Chat"</button><button aria-pressed=move || app.cowork.get().to_string() on:click=move |_| set(true)>"Cowork"</button></div>
    }
}

/// The line below the message box while Cowork is on.
#[component]
pub fn Setup() -> impl IntoView {
    let app = expect_context::<App>();
    app.connect.load();
    let folder = app.folder;
    folder.set(bridge::folder_name());
    let pick = move |_| {
        if folder.get_untracked().is_some() {
            bridge::folder_drop();
            return folder.set(None);
        }
        if !bridge::folder_can() {
            return app.toast(if bridge::framed() {
                "Open Caius in its own tab to use a folder. Until then, results are kept with the chat."
            } else {
                "This browser cannot open folders. Chrome and Edge on a computer can. Results are kept with the chat, and you can download them."
            });
        }
        spawn_local(async move {
            // Closing the dialog is not an error.
            if bridge::folder_pick().await.is_ok() {
                folder.set(bridge::folder_name());
            }
        });
    };
    let auto = move || app.level.get() != Level::Ask;
    let turn = move |_| {
        let to = if auto() { Level::Ask } else { Level::Auto };
        app.level.set(to);
        if let Some(session) = app.id() {
            app.act(M::SetLevel { session, level: to, confirm: String::new() });
        }
    };
    view! {
        <div class="cow-line">
            <button class="chip-btn" class:on=move || folder.with(Option::is_some) on:click=pick title="The folder Caius works in"><Icon name="folder"/><span class="text">{move || folder.get().unwrap_or_else(|| "Work in a folder".into())}</span>{move || folder.with(Option::is_some).then(|| view! { <Icon name="close"/> })}</button>
            <button class="chip-btn" on:click=move |_| app.go(Page::Plugins) title="Apps Caius can use"><Icon name="plug"/><span class="text">{move || match app.cloud.connected().len() { 0 => "Connect apps".to_string(), 1 => app.connect.name(&app.cloud.connected()[0]), n => format!("{n} apps") }}</span></button>
            <button class="chip-btn" on:click=turn title="How often Caius asks"><Icon name=if app.level.get_untracked() == Level::Ask { "shield" } else { "sparkle" }/><span class="text">{move || if auto() { "Works by itself" } else { "Asks before acting" }}</span></button>
        </div>
    }
}

/// Tasks to start from, in place of the starters of a chat.
#[component]
pub fn Ideas() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <div class="cow-ideas">{IDEAS.into_iter().map(|(icon, title, note, text)| view! {
            <button on:click=move |_| { app.draft.set(text.into()); chat::focus_box() }><Icon name=icon/><span class="acc-text"><strong>{title}</strong><small>{note}</small></span></button>
        }).collect_view()}</div>
    }
}

/// Progress, results and context of the task.
#[component]
pub fn Side() -> impl IntoView {
    let app = expect_context::<App>();
    // Results change whenever something arrives in the conversation.
    let made = Memo::new(move |_| {
        app.items.with(|v| {
            v.iter()
                .rev()
                .filter_map(|i| {
                    if let Kind::Artifact(id, name, v) = &i.kind { Some((id.clone(), name.clone(), *v)) } else { None }
                })
                .fold(Vec::<(String, String, i64)>::new(), |mut all, a| {
                    if !all.iter().any(|x| x.0 == a.0) {
                        all.push(a)
                    }
                    all
                })
        })
    });
    let written = Memo::new(move |_| {
        app.items.with(|v| v.iter().for_each(|i| i.status.track()));
        app.session
            .with(|s| s.as_ref().and_then(|s| s["id"].as_str()).and_then(|id| web::with(|w| w.files(id))))
            .unwrap_or_default()
            .into_iter()
            .map(|f| (f.0, f.1.len()))
            .collect::<Vec<_>>()
    });
    let sent = Memo::new(move |_| {
        app.items.with(|v| {
            v.iter()
                .filter(|i| i.kind == Kind::You)
                .flat_map(|i| i.text.with(|t| caius_types::split_attachments(t).0))
                .collect::<Vec<_>>()
        })
    });
    view! {
        <aside class="panel cow-side">
            <div class="bar"><h1>"Cowork"</h1><button class="ib" aria-label="Close the panel" on:click=move |_| app.panel.set(None)><Icon name="close"/></button></div>
            <div class="body">
                <section><h2>"Progress"</h2>
                    {move || { let c = app.steps.get(); if c.is_empty() { view! { <div class="cow-empty"><span></span><span></span><span></span></div><p class="soft">"The steps of longer tasks appear here."</p> }.into_any() } else {
                        let at = c.iter().position(|x| !x.done);
                        view! { <ol class="cow-steps">{c.into_iter().enumerate().map(|(i, x)| view! { <li class:done=x.done class:now={at == Some(i) && app.running.get()}><span class="tick">{if x.done { view! { <Icon name="check"/> }.into_any() } else { (i + 1).to_string().into_any() }}</span>{x.text}</li> }).collect_view()}</ol> }.into_any()
                    } }}
                </section>
                <section><h2>"Results"</h2>
                    {move || (made.with(Vec::is_empty) && written.with(Vec::is_empty)).then(|| view! { <p class="soft">"Files and artifacts Caius makes appear here."</p> })}
                    {move || made.get().into_iter().map(|(id, name, v)| view! { <button class="lib-row" on:click=move |_| app.look.set(Some(library::Look::Own(id.clone())))><Icon name="cards"/><span class="text">{name}</span><span class="value">{(v > 1).then(|| format!("v{v}"))}</span></button> }).collect_view()}
                    {move || written.get().into_iter().map(|(path, size)| { let p = path.clone(); view! { <button class="lib-row" title="Download" on:click=move |_| files::download(app, app.id().unwrap_or_default(), p.clone())><Icon name="file"/><span class="text">{path}</span><span class="value">{format!("{} KB", size.div_ceil(1024))}</span><Icon name="download"/></button> } }).collect_view()}
                </section>
                <section><h2>"Context"</h2>
                    <div class="lib-row"><Icon name="folder"/><span class="text">{move || app.folder.get().unwrap_or_else(|| "No folder. Results stay with this chat.".into())}</span></div>
                    {move || app.project().map(|p| view! { <div class="lib-row"><Icon name="box"/><span class="text">{app.project_name(&p)}</span><span class="value">"Project"</span></div> })}
                    {move || sent.get().into_iter().map(|n| view! { <div class="lib-row"><Icon name="clip"/><span class="text">{n}</span><span class="value">"Upload"</span></div> }).collect_view()}
                    {move || app.cloud.connected().into_iter().map(|a| view! { <div class="lib-row"><Icon name="plug"/><span class="text">{app.connect.name(&a)}</span><span class="value">"App"</span></div> }).collect_view()}
                </section>
            </div>
        </aside>
    }
}
