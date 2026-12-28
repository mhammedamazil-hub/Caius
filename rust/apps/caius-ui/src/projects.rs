//! Projects: chats that share instructions and files.
use crate::add::by_id;
use crate::bridge::ask;
use crate::icons::Icon;
use crate::shell::Pop;
use crate::*;

fn t(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

fn count(n: &Value, one: &str) -> String {
    match n.as_i64().unwrap_or(0) {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

/// How long ago something happened. `None` when a date says more.
fn ago(then: i64, now: i64) -> Option<String> {
    let min = (now - then).max(0) / 60_000;
    Some(match min {
        0 => "just now".into(),
        1..60 => format!("{min} min ago"),
        60..1440 => format!("{} h ago", min / 60),
        1440..2880 => "yesterday".into(),
        2880..10_080 => format!("{} days ago", min / 1440),
        _ => return None,
    })
}

pub fn when(v: &Value) -> String {
    let then = v.as_i64().unwrap_or(0);
    ago(then, js_sys::Date::now() as i64).unwrap_or_else(|| {
        let d = js_sys::Date::new(&(then as f64).into());
        String::from(d.to_locale_date_string("default", &wasm_bindgen::JsValue::UNDEFINED))
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Active,
    Name,
    Created,
}

fn arrange(mut v: Vec<Value>, by: Sort, find: &str) -> Vec<Value> {
    let find = find.trim().to_lowercase();
    v.retain(|p| ["name", "instructions"].iter().any(|k| t(p, k).to_lowercase().contains(&find)));
    let newest = |k: &'static str| move |p: &Value| std::cmp::Reverse(p[k].as_i64().unwrap_or(0));
    match by {
        Sort::Active => v.sort_by_key(newest("active_at")),
        Sort::Created => v.sort_by_key(newest("created_at")),
        Sort::Name => v.sort_by_key(|p| t(p, "name").to_lowercase()),
    }
    // Pinned ones come first. The order inside each part stays.
    v.sort_by_key(|p| p["pinned"] != true);
    v
}

/// Four tiles, one of them in hand. The hand is Lucide's "hand-grab" (ISC).
const TILES: &str = r#"<path class="tile" d="M22.300 22.400h16.800v16.700H22.300z"/><path d="M5.200 5.900c11.300-.700 22.600-.600 33.900-.200.400 11.200.400 22.300 0 33.500-11.300.500-22.600.500-33.900 0-.500-11.100-.500-22.200 0-33.300zM22.300 5.500c.300 11.300.300 22.600 0 33.900M4.900 22.500c11.400.300 22.900.300 34.300 0"/><g transform="translate(25 25) scale(1.560)"><path class="skin" d="M2 14a2 2 0 0 1 4-1V9a2 2 0 0 1 4-1 2 2 0 0 1 4 0 2 2 0 0 1 4 1v2a2 2 0 0 1 4 0v3a8 8 0 0 1-8 8h-4a8 8 0 0 1-8-8z"/><path d="M18 11.500V9a2 2 0 0 0-2-2 2 2 0 0 0-2 2v1.400"/><path d="M14 10V8a2 2 0 0 0-2-2 2 2 0 0 0-2 2v2"/><path d="M10 9.900V9a2 2 0 0 0-2-2 2 2 0 0 0-2 2v5"/><path d="M6 14a2 2 0 0 0-2-2 2 2 0 0 0-2 2"/><path d="M18 11a2 2 0 1 1 4 0v3a8 8 0 0 1-8 8h-4a8 8 0 0 1-8-8 2 2 0 1 1 4 0"/></g>"#;

#[component]
pub fn Projects() -> impl IntoView {
    let app = expect_context::<App>();
    app.load_projects();
    move || match app.open_project.get() {
        Some(id) => view! { <One id=id/> }.into_any(),
        None => view! { <All/> }.into_any(),
    }
}

/// The sidebar button above the page. A wide window shows the sidebar itself.
#[component]
pub fn PhoneLine() -> impl IntoView {
    let app = expect_context::<App>();
    view! { <div class="phone-line"><button class="ib" aria-label="Open the menu" on:click=move |_| app.drawer.set(true)><Icon name="panel"/></button></div> }
}

#[component]
fn All() -> impl IntoView {
    let app = expect_context::<App>();
    let finding = RwSignal::new(false);
    let find = RwSignal::new(String::new());
    let by = RwSignal::new(match bridge::recall("projects").as_deref() {
        Some("name") => Sort::Name,
        Some("created") => Sort::Created,
        _ => Sort::Active,
    });
    let field = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(f) = field.get() {
            let _ = f.focus();
        }
    });
    let new = move |_| app.menu.set(Menu::NewProject);
    let orders =
        [(Sort::Active, "active", "Last used"), (Sort::Name, "name", "Name"), (Sort::Created, "created", "Newest")];
    view! {
        <main class="page projects">
            <PhoneLine/>
            <header class="heading">
                <h1>"Projects"</h1>
                <button class="ib" aria-label="Search projects" title="Search" aria-expanded=move || finding.get().to_string() on:click=move |_| { find.set(String::new()); finding.update(|f| *f = !*f) }><Icon name="search"/></button>
                <div class="host pick">
                    <button class="ib" aria-label="Sort projects" title="Sort" aria-haspopup="dialog" on:click=move |_| app.toggle(Menu::Sort)><Icon name="sort"/></button>
                    <Pop kind=Menu::Sort label="Sort by">
                        {orders.into_iter().map(|(to, word, label)| view! {
                            <button class="item" aria-pressed=move || (by.get() == to).to_string() on:click=move |_| { by.set(to); bridge::remember("projects", word); app.menu.set(Menu::None) }><span class="text">{label}</span>{move || (by.get() == to).then(|| view! { <Icon name="check"/> })}</button>
                        }).collect_view()}
                    </Pop>
                </div>
                <button class="btn ink" on:click=new>"New project"</button>
            </header>
            {move || finding.get().then(|| view! {
                <label class="find"><Icon name="search"/><input node_ref=field data-search placeholder="Search projects" aria-label="Search projects" autocomplete="off" on:input=move |e| find.set(event_target_value(&e))/></label>
            })}
            {move || match app.projects.get() {
                None => view! { <div aria-label="Loading"><div class="skel"></div><div class="skel"></div></div> }.into_any(),
                Some(Err(e)) => view! { <div><p class="bad" role="alert">{e}</p><button class="btn" on:click=move |_| app.load_projects()>"Try again"</button></div> }.into_any(),
                Some(Ok(v)) if v.is_empty() => view! {
                    <section class="empty">
                        <svg viewBox="0 0 64 64" aria-hidden="true" inner_html=TILES></svg>
                        <h2>"Looking to start a project?"</h2>
                        <p>"Upload materials, set custom instructions, and organize conversations in one space."</p>
                        <button class="btn tile" on:click=new>"New project"</button>
                    </section>
                }.into_any(),
                Some(Ok(v)) => {
                    // This can run once more in the moment another page takes over.
                    let v = arrange(v, by.try_get().unwrap_or(Sort::Active), &find.try_get().unwrap_or_default());
                    if v.is_empty() { return view! { <p class="soft none">"No project matches. Try another word."</p> }.into_any() }
                    view! { <div class="grid">{v.into_iter().map(|p| {
                        let id = t(&p, "id");
                        let about = [t(&p, "about"), t(&p, "instructions"), t(&p, "root_path")].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
                        view! {
                            <button class="project" on:click=move |_| app.show_project(id.clone())>
                                <strong>{t(&p, "name")}{(p["pinned"] == true).then(|| view! { <Icon name="pin"/> })}</strong><span class="about">{about}</span>
                                <span class="facts">{format!("{} \u{b7} {} \u{b7} {}", count(&p["chats"], "chat"), count(&p["files"], "file"), when(&p["active_at"]))}</span>
                            </button>
                        }
                    }).collect_view()}</div> }.into_any()
                }
            }}
        </main>
    }
}

/// Make a project. From a chat, the chat goes into it; from the Projects page, it opens.
#[component]
pub fn NewProject() -> impl IntoView {
    let app = expect_context::<App>();
    let (name, how, root) = (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()));
    let told = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let close = move || app.menu.set(Menu::None);
    let save = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let folder = root.get_untracked().trim().to_string();
        let about = how.get_untracked().trim().to_string();
        let m = M::ProjectCreate {
            name: name.get_untracked(),
            // The daemon has no field for a goal, so there it becomes the first instruction.
            instructions: if bridge::web() || about.is_empty() { String::new() } else { format!("Goal: {about}") },
            root: Some(folder).filter(|f| !f.is_empty()),
        };
        spawn_local(async move {
            let made = match ask(m).await {
                Ok(v) => t(&v, "id"),
                Err(e) => {
                    busy.set(false);
                    return told.set(Some(e));
                }
            };
            if bridge::web() {
                web::with(|w| w.project_extra(&made, Some(about), None));
                web::save(0.0);
            }
            let list = ask(M::ProjectList).await.map(|v| v.as_array().cloned().unwrap_or_default());
            close();
            if app.page.get_untracked() == Page::Chat {
                app.projects.set(Some(list));
                app.choose_project(Some(made));
            } else {
                // The list on screen goes away first. A new list for it would draw what is no longer there.
                app.show_project(made);
                gloo_timers::future::TimeoutFuture::new(0).await;
                app.projects.set(Some(list));
            }
        });
    };
    view! {
        <div class="modal" on:click=move |_| close()>
            <section class="sheet dialog new-project" role="dialog" aria-modal="true" aria-label="Create a project" on:click=|e| e.stop_propagation()>
                <header><h1>"Create a project"</h1><button class="ib" aria-label="Close" on:click=move |_| close()><Icon name="close"/></button></header>
                <form on:submit=save>
                    <label>"What are you working on?"<input required autofocus maxlength="120" placeholder="Name your project" on:input=move |e| name.set(event_target_value(&e))/></label>
                    <label>"What are you trying to achieve?"<textarea class="field" rows="3" placeholder="Describe your project, goals, subject, etc..." on:input=move |e| how.set(event_target_value(&e))></textarea></label>
                    // Only the computer itself may open a new folder to Caius.
                    {bridge::desktop().then(|| view! { <label>"Folder (optional)"<input class="mono" placeholder="/path/to/project" on:input=move |e| root.set(event_target_value(&e))/></label> })}
                    {move || told.get().map(|e| view! { <p class="bad" role="alert">{e}</p> })}
                    <button class="btn ink" type="submit" disabled=busy>"Create project"</button>
                    <button class="btn tile" type="button" on:click=move |_| close()>"Cancel"</button>
                </form>
            </section>
        </div>
    }
}

#[component]
fn One(id: String) -> impl IntoView {
    let app = expect_context::<App>();
    let id = StoredValue::new(id);
    let data = RwSignal::new(None::<Result<Value, String>>);
    let how = RwSignal::new(String::new());
    let saved = RwSignal::new(String::new());
    let armed = RwSignal::new(false);
    let picker = NodeRef::<leptos::html::Input>::new();
    let load = move || {
        // The page may be left before the first line of the task runs.
        let Some(project) = id.try_get_value() else { return };
        spawn_local(async move {
            let r = ask(M::ProjectGet { project }).await;
            if let Ok(v) = &r {
                // Do not throw away what is being typed.
                if how.try_get_untracked() == saved.try_get_untracked() {
                    let _ = how.try_set(t(&v["project"], "instructions"));
                }
                let _ = saved.try_set(t(&v["project"], "instructions"));
            }
            let _ = data.try_set(Some(r));
        });
    };
    load();
    // Send a change, then show what is stored now.
    let change = move |m: M, done: Option<&'static str>| {
        spawn_local(async move {
            match ask(m).await {
                Ok(_) => drop(done.map(|d| app.toast(d))),
                Err(e) => app.toast(e),
            }
            load();
            app.load_projects();
        });
    };
    let rename = move |name: String| {
        change(M::ProjectUpdate { project: id.get_value(), name: Some(name), instructions: None }, None)
    };
    let keep = move |_| {
        let m = M::ProjectUpdate { project: id.get_value(), name: None, instructions: Some(how.get_untracked()) };
        saved.set(how.get_untracked());
        change(m, Some("Instructions saved."));
    };
    let upload = move |_| {
        let chosen = files::chosen(picker);
        spawn_local(async move {
            for f in chosen {
                let r = match files::read_text(f).await {
                    Ok((name, text)) => ask(M::ProjectAddFile { project: id.get_value(), name, text }).await.map(drop),
                    Err(e) => Err(e),
                };
                if let Err(e) = r {
                    app.toast(e);
                }
            }
            load();
            app.load_projects();
        });
    };
    let start = move |_| {
        app.new_chat();
        app.choose_project(Some(id.get_value()));
    };
    let delete = move |_| {
        if !armed.get_untracked() {
            return armed.set(true);
        }
        spawn_local(async move {
            let gone = id.get_value();
            match ask(M::ProjectDelete { project: gone.clone(), confirm: true }).await {
                Ok(_) => {
                    if app.session.with_untracked(|s| s.as_ref().is_some_and(|s| s["project_id"] == gone.as_str())) {
                        app.empty_chat();
                    }
                    app.open_project.set(None);
                    app.refresh();
                    app.load_projects();
                }
                Err(e) => app.toast(e),
            }
        });
    };
    // These also run in the moment another page takes over, when what they read may be gone.
    let info = move || data.try_get().flatten().and_then(Result::ok);
    let title = move || match (info(), id.try_get_value()) {
        (Some(v), _) => t(&v["project"], "name"),
        (None, Some(id)) => app.projects.with(|p| match p {
            Some(Ok(v)) => by_id(v, &id).map(|p| t(p, "name")).unwrap_or_default(),
            _ => String::new(),
        }),
        _ => String::new(),
    };
    let field = move |k: &'static str| info().map(|v| t(&v["project"], k)).unwrap_or_default();
    let pinned = move || info().is_some_and(|v| v["project"]["pinned"] == true);
    let extra = move |about: Option<String>, pin: Option<bool>| {
        web::with(|w| w.project_extra(&id.get_value(), about, pin));
        web::save(0.0);
        load();
        app.load_projects();
    };
    let (naming, writing, reading) = (RwSignal::new(false), RwSignal::new(false), RwSignal::new(false));
    let add_files = move |_| {
        if let Some(p) = picker.get_untracked() {
            p.click()
        }
    };
    // The message starts a chat of this project.
    let begin = move || {
        let (text, cowork) = (app.draft.get_untracked(), app.cowork.get_untracked());
        if text.trim().is_empty() {
            return;
        }
        app.new_chat();
        app.cowork.set(cowork);
        app.choose_project(Some(id.get_value()));
        app.draft.set(text);
        app.send();
    };
    view! {
        <main class="page projects in-project">
            <nav class="crumbs" aria-label="Where you are"><button class="ib phone" aria-label="Open the menu" on:click=move |_| app.drawer.set(true)><Icon name="panel"/></button><button on:click=move |_| { fire::sweep(); app.open_project.set(None) }>"Projects"</button><span>"/"</span><b>{title}</b></nav>
            <header class="proj-head">
                {move || if naming.get() { view! { <input class="title" autofocus aria-label="Project name" maxlength="120" prop:value=title on:blur=move |_| naming.set(false) on:change=move |e| { rename(event_target_value(&e)); naming.set(false) }
                    on:keydown=move |e| if e.key() == "Enter" { let _ = event_target::<web_sys::HtmlElement>(&e).blur(); }/> }.into_any() } else { view! { <h1>{title}</h1> }.into_any() }}
                {bridge::web().then(|| view! { <button class="ib" class:pinned=pinned aria-pressed=move || pinned().to_string() aria-label=move || if pinned() { "Unpin" } else { "Pin" } on:click=move |_| extra(None, Some(!pinned()))><Icon name="pin"/></button> })}
                <div class="host pick"><button class="ib" aria-label="More" aria-haspopup="dialog" on:click=move |_| app.toggle(Menu::More)><Icon name="dots"/></button>
                    <Pop kind=Menu::More label="Project">
                        <button class="item" on:click=move |_| { app.menu.set(Menu::None); naming.set(true) }><Icon name="edit"/><span class="text">"Rename"</span></button>
                        <button class="item" on:click=start><Icon name="chat"/><span class="text">"New chat"</span></button>
                        {(!bridge::phone()).then(|| view! { <button class="item" class:danger=armed on:click=delete><Icon name="trash"/><span class="text">{move || if armed.get() { "Tap again: its chats go too" } else { "Delete project" }}</span></button> })}
                    </Pop></div>
            </header>
            {move || if bridge::web() { view! { <div class="about-line"><input class="about" aria-label="What this project is for" placeholder="What are you trying to achieve?" maxlength="400" prop:value=move || field("about") on:change=move |e| extra(Some(event_target_value(&e)), None)/></div> }.into_any() } else { ().into_any() }}
            <form class="proj-box" on:submit=move |e| { e.prevent_default(); begin() }>
                <textarea rows="2" aria-label="Message" placeholder="How can I help you today?" prop:value=app.draft on:input=move |e| app.draft.set(event_target_value(&e))
                    on:keydown=move |e| if e.key() == "Enter" && !e.shift_key() && !e.is_composing() { e.prevent_default(); begin() }></textarea>
                <div class="proj-bar"><button class="ib" type="button" aria-label="Add files to the project" on:click=add_files><Icon name="plus"/></button>
                    {bridge::web().then(|| view! { <cowork::Switch/> })}<span class="gap"></span><div class="pick"><extras::ModelPick/></div><chat::VoiceButton/>
                    <button class="send" type="submit" aria-label="Send" disabled=move || app.draft.with(|d| d.trim().is_empty())><Icon name="up"/></button></div>
                <Show when=move || app.cowork.get()><cowork::Setup/></Show>
            </form>
            {move || match data.get() {
                None => view! { <div aria-label="Loading"><div class="skel"></div><div class="skel"></div></div> }.into_any(),
                Some(Err(e)) => view! { <div><p class="bad" role="alert">{e}</p><button class="btn" on:click=move |_| load()>"Try again"</button></div> }.into_any(),
                Some(Ok(v)) => {
                    let chats = v["chats"].as_array().cloned().unwrap_or_default();
                    let names: Vec<String> = v["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect();
                    let (root, memory, rules) = (t(&v["project"], "root_path"), t(&v["project"], "memory"), t(&v["project"], "instructions"));
                    let has_memory = !memory.is_empty();
                    view! {
                        {if chats.is_empty() { view! { <section class="sprout"><svg viewBox="0 0 64 56" aria-hidden="true" inner_html=SPROUT></svg><p>"Your first project. I\u{2019}ll keep what you add here in mind in every chat inside it."</p></section> }.into_any() } else { view! {
                            <section class="proj-chats">{chats.into_iter().map(|c| {
                                let (id, title) = (t(&c, "id"), Some(t(&c, "title")).filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".into()));
                                let icon = if c["cowork"] == true { "route" } else { "chat" };
                                view! { <button class="lib-row" on:click=move |_| spawn_local(app.open(id.clone()))><Icon name=icon/><span class="text">{title}</span><span class="value">{when(&c["updated_at"])}</span></button> }
                            }).collect_view()}</section>
                        }.into_any() }}
                        <div class="proj-card">
                            <section><div class="proj-line"><h2>"Instructions"</h2><button class="ib" aria-label=if rules.is_empty() { "Add instructions" } else { "Change instructions" } aria-expanded=move || writing.get().to_string() on:click=move |_| writing.update(|w| *w = !*w)><Icon name=if rules.is_empty() { "plus" } else { "edit" }/></button></div>
                                {move || if writing.get() { view! { <textarea class="field" rows="6" autofocus aria-label="Instructions" placeholder="How should Caius work in this project?" prop:value=how on:input=move |e| how.set(event_target_value(&e))></textarea><button class="btn ink small" on:click=move |e| { keep(e); writing.set(false) }>"Save"</button> }.into_any() }
                                    else if saved.with(String::is_empty) { view! { <p class="soft">"Add instructions to tailor Caius\u{2019}s responses"</p> }.into_any() } else { view! { <p class="soft clip">{saved}</p> }.into_any() }}
                            </section>
                            {bridge::web().then(|| { let m2 = memory.clone(); view! { <section><div class="proj-line"><h2>"Memory"</h2><span class="only"><Icon name="lock"/>"Only you"</span><button class="btn quiet" disabled=!has_memory on:click=move |_| reading.update(|r| *r = !*r)>{move || if reading.get() { "Hide memory" } else { "View memory" }}</button></div>
                                {move || if reading.get() { let m = m2.clone(); view! { <textarea class="field" rows="8" aria-label="Memory of this project" prop:value=m on:change=move |e| { web::with(|w| w.set_memory(&id.get_value(), event_target_value(&e))); web::save(0.0); load() }></textarea> }.into_any() }
                                    else if has_memory { view! { <p class="soft">"What Caius keeps from the chats in this project. You can change it."</p> }.into_any() } else { view! { <p class="soft">"Project memory will show here after a few chats."</p> }.into_any() }}
                            </section> } })}
                            <section><div class="proj-line"><h2>"Context"</h2><button class="ib" aria-label="Add files" on:click=add_files><Icon name="plus"/></button></div>
                                {if names.is_empty() { view! { <div class="no-files"><svg viewBox="0 0 132 64" aria-hidden="true" inner_html=PAGES></svg><p>"Add documents, notes, or other text to reference in this project."</p><button class="btn tile" on:click=add_files>"Add files"</button></div> }.into_any() } else {
                                    names.into_iter().map(|n| {
                                        let (label, gone) = (format!("Remove {n}"), n.clone());
                                        view! { <div class="split"><span class="item"><Icon name="file"/><span class="text">{n}</span></span><button class="ib" aria-label=label on:click=move |_| change(M::ProjectRemoveFile { project: id.get_value(), name: gone.clone() }, None)><Icon name="close"/></button></div> }
                                    }).collect_view().into_any()
                                }}
                                {(!root.is_empty()).then(|| view! { <p class="mono soft">{root}</p> })}
                            </section>
                        </div>
                    }.into_any()
                }
            }}
            <input type="file" multiple hidden node_ref=picker on:change=upload/>
        </main>
    }
}

/// A seedling, for a project that has just begun.
const SPROUT: &str = r#"<path class="leaf" d="M31 24C21 27 9 23 2 13c9-6 25-4 29 11z"/><path class="leaf" d="M33 22c2-12 14-19 29-18 0 11-13 21-29 18z"/><path d="M32 47c1-10-1-17-1-23M33 22c-1 3-2 5-2 8M10 51c6-6 38-6 44 0-9 3-35 3-44 0z"/>"#;
/// Pages, one of them about to be added.
const PAGES: &str = r#"<rect x="1" y="24" width="38" height="38" rx="6"/><path d="M8 34h9m3 0h10M8 40h22M8 46h16"/><rect x="47" y="24" width="38" height="38" rx="6"/><path d="M54 34h9m3 0h10M54 40h22"/><rect class="ghost" x="93" y="24" width="38" height="38" rx="6"/><g transform="rotate(3 100 26)"><rect class="top" x="77" y="3" width="46" height="46" rx="7"/><path d="M85 13h11m4 0h14M85 20h28M85 27h20"/><rect x="83" y="34" width="13" height="10" rx="3"/><path d="M89.500 37v4M87.500 39h4"/></g>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_like_speech() {
        let m = 60_000;
        let said = [0, 5 * m, 125 * m, 1500 * m, 4 * 1440 * m, 20 * 1440 * m].map(|d| ago(0, d).unwrap_or_default());
        assert_eq!(said, ["just now", "5 min ago", "2 h ago", "yesterday", "4 days ago", ""]);
        assert_eq!(ago(10, 0).unwrap(), "just now", "a clock may be a little off");
    }

    #[test]
    fn projects_are_found_and_sorted() {
        let p =
            |n: &str, i: &str, a: i64, c: i64| json!({"name": n, "instructions": i, "active_at": a, "created_at": c});
        let v = vec![p("beta", "red", 1, 3), p("Alpha", "blue", 2, 1), p("gamma", "blue", 3, 2)];
        let names = |by, find| arrange(v.clone(), by, find).iter().map(|p| t(p, "name")).collect::<Vec<_>>();
        assert_eq!(names(Sort::Active, ""), ["gamma", "Alpha", "beta"]);
        assert_eq!(names(Sort::Name, ""), ["Alpha", "beta", "gamma"]);
        assert_eq!(names(Sort::Created, " BLUE "), ["gamma", "Alpha"]);
    }
}
