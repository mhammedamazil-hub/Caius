//! The + menu: what can go with a message. On a phone it is a sheet pulled up from the bottom
//! edge, on a wider window a menu above the button.
use crate::bridge::ask;
use crate::icons::Icon;
use crate::*;
use caius_types::{Block, attachment};

/// Most data one message may carry. The connection to a phone allows 8 MB.
const MESSAGE_LIMIT: usize = 6 * 1024 * 1024;

/// A file that goes with the next message.
#[derive(Clone, PartialEq)]
pub struct Attached {
    pub name: String,
    /// The text of the file. Empty for a picture.
    pub text: String,
    /// (media type, base64)
    pub picture: Option<(String, String)>,
}

impl Attached {
    pub fn blocks(&self) -> Vec<Block> {
        match &self.picture {
            None => vec![Block::Text { text: attachment(&self.name, &self.text) }],
            Some((media_type, data)) => vec![
                Block::Text { text: attachment(&self.name, "(the picture that follows)") },
                Block::Image { media_type: media_type.clone(), data: data.clone() },
            ],
        }
    }
    fn size(&self) -> usize {
        self.text.len() + self.picture.as_ref().map_or(0, |p| p.1.len())
    }
}

/// What the next message is sent with. It survives visits to other pages, like the draft.
#[derive(Clone, Copy)]
pub struct Compose {
    pub files: RwSignal<Vec<Attached>>,
    /// Project and design system of a chat that has not started. A started chat has its own.
    pub project: RwSignal<Option<String>>,
    pub design: RwSignal<Option<String>>,
    pub folder: RwSignal<String>,
    pub plan: RwSignal<bool>,
}

impl Compose {
    pub fn new(folder: String) -> Compose {
        Compose {
            files: RwSignal::default(),
            project: RwSignal::default(),
            design: RwSignal::default(),
            folder: RwSignal::new(folder),
            plan: RwSignal::new(false),
        }
    }
    /// Start over for a new chat. Files stay, because the draft stays too.
    pub fn reset(&self, folder: String) {
        self.project.set(None);
        self.design.set(None);
        self.folder.set(folder);
        self.plan.set(false);
    }
}

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

/// The entry of `list` with this id.
pub fn by_id<'a>(list: &'a [Value], id: &str) -> Option<&'a Value> {
    list.iter().find(|x| x["id"] == id)
}

impl App {
    pub fn attach(&self, f: Attached) {
        let total: usize = self.compose.files.with_untracked(|v| v.iter().map(Attached::size).sum());
        if total + f.size() > MESSAGE_LIMIT {
            return self.toast(format!("{} does not fit. One message can carry about 6 MB.", f.name));
        }
        self.compose.files.update(|v| v.push(f));
    }

    fn chosen(&self, key: &str, next: RwSignal<Option<String>>) -> Option<String> {
        match self.session.with(|s| s.as_ref().map(|s| s[key].as_str().map(str::to_string))) {
            Some(of_chat) => of_chat,
            None => next.get(),
        }
    }
    /// Note a change of the open chat without loading it again.
    fn mark(&self, key: &str, v: Value) {
        self.session.update(|s| {
            if let Some(s) = s {
                s[key] = v;
            }
        });
    }
    /// The project of the open chat, or of the next one.
    pub fn project(&self) -> Option<String> {
        self.chosen("project_id", self.compose.project)
    }
    pub fn design(&self) -> Option<String> {
        self.chosen("design_id", self.compose.design)
    }
    pub fn project_name(&self, id: &str) -> String {
        self.projects.with(|p| match p {
            Some(Ok(v)) => by_id(v, id).map(|p| text(p, "name")).unwrap_or_default(),
            _ => String::new(),
        })
    }
    pub fn design_name(&self, id: &str) -> String {
        self.designs.with(|v| by_id(v, id).map(|d| text(d, "name")).unwrap_or_default())
    }

    pub fn load_projects(self) {
        spawn_local(async move {
            let r = ask(M::ProjectList).await;
            self.projects.set(Some(r.map(|v| v.as_array().cloned().unwrap_or_default())));
        });
    }
    pub fn load_designs(self) {
        spawn_local(async move {
            if let Ok(v) = ask(M::DesignList).await {
                self.designs.set(v.as_array().cloned().unwrap_or_default());
            }
        });
    }

    /// Put the open chat, or the next one, into a project.
    pub fn choose_project(self, id: Option<String>) {
        let Some(session) = self.id() else {
            // A project that belongs to a folder brings the folder along.
            let folder = self.projects.with_untracked(|p| match (p, &id) {
                (Some(Ok(v)), Some(id)) => by_id(v, id).map(|p| text(p, "root_path")).unwrap_or_default(),
                _ => String::new(),
            });
            let usual = self.prefs.folder.now.get_untracked();
            self.compose.folder.set(if folder.is_empty() { usual } else { folder });
            return self.compose.project.set(id);
        };
        spawn_local(async move {
            if let Err(e) = ask(M::SetProject { session, project: id.clone() }).await {
                return self.toast(e);
            }
            self.mark("project_id", json!(id));
            self.toast(match &id {
                Some(id) => format!("This chat is now in {}.", self.project_name(id)),
                None => "This chat is in no project now.".into(),
            });
            self.load_projects();
        });
    }

    pub fn choose_design(self, id: Option<String>) {
        let Some(session) = self.id() else { return self.compose.design.set(id) };
        spawn_local(async move {
            match ask(M::SetDesign { session, design: id.clone() }).await {
                Ok(_) => self.mark("design_id", json!(id)),
                Err(e) => self.toast(e),
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum At {
    Top,
    Artifacts,
    Projects,
    Designs,
    Plugins,
}

fn tick(on: bool) -> impl IntoView {
    on.then(|| view! { <span class="tick-on"><Icon name="check"/></span> })
}

/// `upload` opens the file picker.
#[component]
pub fn AddMenu(upload: Callback<()>) -> impl IntoView {
    let app = expect_context::<App>();
    let at = RwSignal::new(At::Top);
    let grab = NodeRef::<leptos::html::Div>::new();
    // Where a finger took hold of the sheet, and how far it has pulled it down.
    let from = StoredValue::new(None::<i32>);
    let pulled = RwSignal::new(0);
    let close = move || app.menu.set(Menu::None);
    let open = move |_| {
        at.set(At::Top);
        pulled.set(0);
        app.load_projects();
        app.load_designs();
        app.toggle(Menu::Add);
    };
    let hold = move |e: web_sys::PointerEvent| {
        let on_button = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| t.closest("button").ok().flatten().is_some());
        if on_button || !narrow() {
            return;
        }
        from.set_value(Some(e.client_y()));
        if let Some(g) = grab.get_untracked() {
            let _ = g.set_pointer_capture(e.pointer_id());
        }
    };
    let pull = move |e: web_sys::PointerEvent| {
        if let Some(y) = from.get_value() {
            pulled.set((e.client_y() - y).max(0));
        }
    };
    let let_go = move |_| {
        if from.get_value().is_some() {
            from.set_value(None);
            if pulled.get_untracked() > 70 { close() } else { pulled.set(0) }
        }
    };
    let web = app.prefs.web;
    // A line that opens another level, with the present choice at its end.
    let deeper = move |icon: &'static str, name: &'static str, to: At, value: Memo<String>| {
        view! {
            <button class="item" on:click=move |_| at.set(to)><Icon name=icon/><span class="text">{name}</span><span class="value">{value}</span><Icon name="right"/></button>
        }
    };
    let project = Memo::new(move |_| app.project().map(|p| app.project_name(&p)).unwrap_or_default());
    let design = Memo::new(move |_| app.design().map(|d| app.design_name(&d)).unwrap_or_default());
    view! {
        <button class="ib" aria-label="Add" aria-haspopup="dialog" aria-expanded=move || (app.menu.get() == Menu::Add).to_string() on:click=open><Icon name="plus"/></button>
        {move || (app.menu.get() == Menu::Add).then(|| view! {
            <div class="scrim shade" on:click=move |_| close()></div>
            <section class="pull" class:sub=move || at.get() != At::Top class:held=move || pulled.get() != 0 role="dialog" aria-modal="true" aria-label="Add"
                style:transform=move || match pulled.get() { 0 => "none".to_string(), n => format!("translateY({n}px)") }>
                <div class="grab" node_ref=grab on:pointerdown=hold on:pointermove=pull on:pointerup=let_go on:pointercancel=let_go>
                    <i></i>
                    {move || {
                        let title = match at.get() {
                            At::Top => return view! { <h2>"Add"</h2> }.into_any(),
                            At::Artifacts => "Your artifacts",
                            At::Projects => "Add to project",
                            At::Designs => "Design system",
                            At::Plugins => "Plugins",
                        };
                        view! { <button class="ib" aria-label="Back to Add" on:click=move |_| at.set(At::Top)><Icon name="left"/></button><h2>{title}</h2> }.into_any()
                    }}
                </div>
                <div class="rows">
                    {move || match at.get() {
                        At::Top => view! {
                            <button class="item" on:click=move |_| { close(); upload.run(()) }><Icon name="upload"/><span class="text">"Upload"</span></button>
                            <button class="item" on:click=move |_| at.set(At::Artifacts)><Icon name="at"/><span class="text">"Your artifacts"</span></button>
                            {deeper("box", "Add to project", At::Projects, project)}
                            <hr/>
                            {deeper("palette", "Design system", At::Designs, design)}
                            {deeper("plug", "Plugins", At::Plugins, Memo::new(|_| String::new()))}
                            <hr/>
                            <button class="item" role="switch" aria-checked=move || web.now.get().to_string() on:click=move |_| web.set(!web.now.get_untracked())><Icon name="globe"/><span class="text">"Web search"</span>{move || tick(web.now.get())}</button>
                        }.into_any(),
                        At::Artifacts => view! { <Artifacts/> }.into_any(),
                        At::Projects => view! { <Projects/> }.into_any(),
                        At::Designs => view! { <Designs/> }.into_any(),
                        At::Plugins if bridge::web() => view! { <connect::Quick/> }.into_any(),
                        At::Plugins => view! { <plugins::Quick/> }.into_any(),
                    }}
                </div>
            </section>
        })}
    }
}

/// Things Caius made in any chat. Choosing one sends it along with the message.
#[component]
fn Artifacts() -> impl IntoView {
    let app = expect_context::<App>();
    let list = RwSignal::new(None::<Result<Vec<Value>, String>>);
    spawn_local(async move {
        let r = ask(M::ArtifactList).await.map(|v| v.as_array().cloned().unwrap_or_default());
        let _ = list.try_set(Some(r));
    });
    let pick = move |id: String, name: String| {
        app.menu.set(Menu::None);
        spawn_local(async move {
            match ask(M::Artifact { id }).await {
                Ok(v) => app.attach(Attached { name, text: text(&v, "body"), picture: None }),
                Err(e) => app.toast(e),
            }
            chat::focus_box();
        });
    };
    move || {
        match list.get() {
        None => view! { <div class="skel"></div><div class="skel"></div> }.into_any(),
        Some(Err(e)) => view! { <p class="bad none">{e}</p> }.into_any(),
        Some(Ok(v)) if v.is_empty() => {
            view! { <p class="soft none">"Pages and pictures Caius makes in your chats appear here."</p> }.into_any()
        }
        Some(Ok(v)) => v
            .into_iter()
            .map(|a| {
                let (id, name) = (text(&a, "id"), text(&a, "name"));
                let label = name.clone();
                view! {
                    <button class="item" on:click=move |_| pick(id.clone(), name.clone())><Icon name="file"/><span class="text">{label}</span><span class="value">{text(&a, "chat")}</span></button>
                }
            })
            .collect_view()
            .into_any(),
    }
    }
}

#[component]
fn Projects() -> impl IntoView {
    let app = expect_context::<App>();
    let choose = move |id: Option<String>| {
        app.menu.set(Menu::None);
        if app.project() != id {
            app.choose_project(id);
        }
    };
    view! {
        <button class="item" on:click=move |_| choose(None)><Icon name="close"/><span class="text">"No project"</span>{move || tick(app.project().is_none())}</button>
        {move || match app.projects.get() {
            None => view! { <div class="skel"></div> }.into_any(),
            Some(Err(e)) => view! { <p class="bad none">{e}</p> }.into_any(),
            Some(Ok(v)) => v.into_iter().map(|p| {
                let id = text(&p, "id");
                let on = app.project().as_deref() == Some(&id);
                view! { <button class="item" on:click=move |_| choose(Some(id.clone()))><Icon name="folder"/><span class="text">{text(&p, "name")}</span>{tick(on)}</button> }
            }).collect_view().into_any(),
        }}
        <hr/>
        <button class="item" on:click=move |_| app.menu.set(Menu::NewProject)><Icon name="plus"/><span class="text">"New project"</span></button>
    }
}

#[component]
fn Designs() -> impl IntoView {
    let app = expect_context::<App>();
    let choose = move |id: Option<String>| {
        app.menu.set(Menu::None);
        app.choose_design(id);
    };
    let edit = move |d: Option<Value>| {
        app.editing.set(d);
        app.menu.set(Menu::Design);
    };
    view! {
        <button class="item" on:click=move |_| choose(None)><Icon name="close"/><span class="text">"No design system"</span>{move || tick(app.design().is_none())}</button>
        {move || app.designs.get().into_iter().map(|d| {
            let (id, name) = (text(&d, "id"), text(&d, "name"));
            let on = app.design().as_deref() == Some(&id);
            let label = format!("Edit {name}");
            view! {
                <div class="split"><button class="item" on:click=move |_| choose(Some(id.clone()))><Icon name="palette"/><span class="text">{name}</span>{tick(on)}</button>
                    <button class="ib" aria-label=label on:click=move |_| edit(Some(d.clone()))><Icon name="edit"/></button></div>
            }
        }).collect_view()}
        <hr/>
        <button class="item" on:click=move |_| edit(None)><Icon name="plus"/><span class="text">"New design system"</span></button>
    }
}

/// Write or change a design system. Its rules go to the model with every message of a chat.
#[component]
pub fn DesignForm() -> impl IntoView {
    let app = expect_context::<App>();
    let old = app.editing.get_untracked();
    let id = old.as_ref().map(|d| text(d, "id"));
    let name = RwSignal::new(old.as_ref().map(|d| text(d, "name")).unwrap_or_default());
    let rules = RwSignal::new(old.as_ref().map(|d| text(d, "rules")).unwrap_or_default());
    let told = RwSignal::new(None::<String>);
    let armed = RwSignal::new(false);
    let picker = NodeRef::<leptos::html::Input>::new();
    let close = move || app.menu.set(Menu::None);
    let (id2, fresh) = (id.clone(), id.is_none());
    let save = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let m = M::DesignSave { id: id2.clone(), name: name.get_untracked(), rules: rules.get_untracked() };
        spawn_local(async move {
            match ask(m).await {
                Ok(v) => {
                    app.load_designs();
                    close();
                    if fresh {
                        app.choose_design(Some(text(&v, "id")));
                    }
                }
                Err(e) => told.set(Some(e)),
            }
        });
    };
    let load = move |_| {
        let Some(f) = files::chosen(picker).into_iter().next() else { return };
        spawn_local(async move {
            match files::read_text(f).await {
                Ok((file, t)) => {
                    if name.with_untracked(String::is_empty) {
                        name.set(file.rsplit_once('.').map_or(file.clone(), |x| x.0.to_string()));
                    }
                    rules.set(t);
                }
                Err(e) => told.set(Some(e)),
            }
        });
    };
    let title = if fresh { "New design system" } else { "Edit design system" };
    view! {
        <div class="modal" on:click=move |_| close()>
            <section class="sheet dialog" role="dialog" aria-modal="true" aria-label=title on:click=|e| e.stop_propagation()>
                <header class="top"><span></span><h1>{title}</h1><button class="ib" aria-label="Close" on:click=move |_| close()><Icon name="close"/></button></header>
                <form on:submit=save>
                    <label>"Name"<input required autofocus maxlength="120" prop:value=name on:input=move |e| name.set(event_target_value(&e))/></label>
                    <label>"Colours, fonts and rules"<textarea class="field" rows="8" required placeholder="Colour: #0a2540 for text, #635bff for the one main action\nFont: Inter, 16px\nCorners: 8px\nTone: calm, plain words" prop:value=rules on:input=move |e| rules.set(event_target_value(&e))></textarea></label>
                    <p class="soft fine">"Caius follows these whenever it designs something in a chat that uses them."</p>
                    <input type="file" hidden node_ref=picker accept=".md,.txt,.css,.scss,.json,.html,text/*" on:change=load/>
                    {move || told.get().map(|e| view! { <p class="bad" role="alert">{e}</p> })}
                    <div class="row">
                        <button class="btn" type="button" on:click=move |_| if let Some(p) = picker.get_untracked() { p.click() }>"Load from a file"</button>
                        {id.map(|id| view! { <button class="btn" type="button" class:danger=armed on:blur=move |_| armed.set(false) on:click=move |_| {
                            if !armed.get_untracked() { return armed.set(true) }
                            let id = id.clone();
                            spawn_local(async move {
                                match ask(M::DesignDelete { id: id.clone() }).await {
                                    Ok(_) => {
                                        if app.design().as_deref() == Some(&id) { app.compose.design.set(None); app.mark("design_id", Value::Null) }
                                        app.load_designs();
                                        close();
                                    }
                                    Err(e) => told.set(Some(e)),
                                }
                            });
                        }>{move || if armed.get() { "Click again to delete" } else { "Delete" }}</button> })}
                        <span class="gap"></span>
                        <button class="btn go" type="submit">"Save"</button>
                    </div>
                </form>
            </section>
        </div>
    }
}
