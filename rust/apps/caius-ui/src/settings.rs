//! The settings list and the pages behind it.
use crate::bridge::ask;
use crate::icons::Icon;
use crate::prefs::{self, Choice, Switch};
use crate::shell::ThemePick;
use crate::*;

/// The title of a page, and the page behind it.
pub fn place(page: Page) -> (&'static str, Option<Page>) {
    let of_settings = |title| (title, Some(Page::Settings));
    match page {
        Page::Settings => ("Settings", None),
        Page::Account => of_settings("Account"),
        Page::Appearance => of_settings("Appearance"),
        Page::Memory => of_settings("Your Caius"),
        Page::Capabilities => of_settings("Capabilities"),
        Page::Notifications => of_settings("Notifications"),
        Page::Privacy => of_settings("Privacy"),
        Page::Wellbeing => of_settings("Wellbeing"),
        Page::Code => of_settings("Code"),
        Page::Plugins => of_settings("Plugins"),
        Page::Providers => ("Models", Some(Page::Capabilities)),
        Page::Routines => ("Routines", Some(Page::Capabilities)),
        Page::Devices => ("Remote control", Some(Page::Capabilities)),
        Page::Projects | Page::Chat => ("Projects", None),
        Page::Library => ("Your library", None),
    }
}

/// Title bar shared by every settings page: back, title, close.
#[component]
pub fn Top(page: Page) -> impl IntoView {
    let app = expect_context::<App>();
    let (title, up) = place(page);
    view! {
        <header class="top">
            {match up {
                Some(p) => view! { <button class="ib" aria-label="Back" on:click=move |_| app.go(p)><Icon name="left"/></button> }.into_any(),
                None => view! { <span></span> }.into_any(),
            }}
            <h1>{title}</h1>
            <button class="ib" aria-label="Close" on:click=move |_| app.go(Page::Chat)><Icon name="close"/></button>
        </header>
    }
}

type Entry = (Page, &'static str, &'static str, &'static str);
/// (page, icon, name, more words that find it)
const GROUPS: [&[Entry]; 3] = [
    &[(
        Page::Account,
        "person",
        "Account",
        "name profile phone computer download chats models api key provider subscription claude chatgpt codex ollama local omniroute",
    )],
    &[
        (
            Page::Appearance,
            "palette",
            "Appearance",
            "theme dark light font motion contrast popups shortcuts scroll accessibility",
        ),
        (Page::Memory, "bell-desk", "Your Caius", "memory facts remember personal"),
        (
            Page::Capabilities,
            "case",
            "Capabilities",
            "models voice microphone routines schedule remote control phone qr",
        ),
        (Page::Notifications, "bell", "Notifications", "alert finished approval"),
        (Page::Privacy, "shield", "Privacy", "data delete download keys"),
        (Page::Wellbeing, "heart", "Wellbeing", "break reminder rest"),
    ],
    &[
        (Page::Plugins, "plug", "Plugins", "apps connect composio mcp servers gmail tools"),
        (Page::Code, "code", "Code", "folder claude codex agents skills npx"),
    ],
];

#[component]
pub fn Home() -> impl IntoView {
    let app = expect_context::<App>();
    let q = RwSignal::new(String::new());
    let shown = move || -> Vec<Vec<Entry>> {
        let q = q.get().trim().to_lowercase();
        let hit = |e: &&Entry| q.is_empty() || e.2.to_lowercase().contains(&q) || e.3.contains(&q);
        GROUPS.iter().map(|g| g.iter().filter(hit).copied().collect::<Vec<_>>()).filter(|g| !g.is_empty()).collect()
    };
    view! {
        <main class="page sheet-page">
            <Top page=Page::Settings/>
            <label class="find"><Icon name="search"/><input data-search placeholder="Search" aria-label="Search settings" autocomplete="off" on:input=move |e| q.set(event_target_value(&e))/></label>
            <nav class="menu" aria-label="Settings">
                {move || {
                    let groups = shown();
                    if groups.is_empty() { return view! { <p class="soft none">"No setting matches."</p> }.into_any() }
                    groups.into_iter().map(|g| view! {
                        <div class="group">{g.into_iter().map(|(p, icon, name, _)| view! {
                            <button on:click=move |_| app.go(p)><Icon name=icon/>{name}</button>
                        }).collect_view()}</div>
                    }).collect_view().into_any()
                }}
            </nav>
        </main>
    }
}

#[component]
pub fn Appearance() -> impl IntoView {
    let p = expect_context::<App>().prefs;
    view! {
        <main class="page sheet-page">
            <Top page=Page::Appearance/>
            <h2>"General"</h2>
            <div class="line"><span class="what">"Theme"</span><ThemePick words=false/></div>
            <Choice label="Interface font" pref=p.font of=prefs::FONTS/>
            <Choice label="Response font" pref=p.reply of=prefs::REPLY_FONTS/>
            <h2>"Accessibility"</h2>
            <Choice label="Motion" pref=p.motion of=prefs::MOTION/>
            <Choice label="Contrast" pref=p.contrast of=prefs::CONTRAST/>
            <Choice label="Popups" pref=p.popups of=prefs::POPUPS/>
            <Switch label="Dynamic conversations (virtualization)" note="Screen readers can\u{2019}t reach unloaded messages." pref=p.dynamic/>
            <Switch label="Scroll to the bottom on send" note="Turn this off to stay where you are reading." pref=p.jump/>
            <Switch label="Single-key shortcuts" note="Start typing anywhere to write a message, and press / to search a list. Turn this off if dictation or stray keys move you away from what you\u{2019}re doing." pref=p.keys/>
        </main>
    }
}

#[component]
pub fn Account() -> impl IntoView {
    let app = expect_context::<App>();
    let computer = bridge::computer();
    view! {
        <main class="page sheet-page">
            <Top page=Page::Account/>
            <label class="line"><span class="what">"Your name"<small>"Shown at the bottom of the sidebar. Caius has no online account."</small></span>
                <input class="short" maxlength="40" prop:value=app.name on:input=move |e| { let n = event_target_value(&e); bridge::remember("name", &n); app.name.set(n) }/>
            </label>
            {bridge::phone().then(|| view! {
                <div class="line"><span class="what">{format!("Controls {computer}")}<small>"Caius works on that computer. This phone shows it and sends your answers."</small></span>
                    <button class="btn" on:click=move |_| bridge::unpair()>"Use another computer"</button></div>
            })}
            {(!bridge::phone()).then(|| view! {
                <div class="line"><span class="what">"Remote control"<small>"Use Caius on this computer from your phone."</small></span>
                    <button class="btn" on:click=move |_| app.go(Page::Devices)>"Connect a phone"</button></div>
            })}
            <div class="line"><span class="what">"Your chats"<small>"Save them as one Markdown file."</small></span>
                <button class="btn" on:click=move |_| files::save_all(app)>"Download"</button></div>
        </main>
    }
}

#[component]
pub fn Capabilities() -> impl IntoView {
    let app = expect_context::<App>();
    let link = move |p: Page, name: &'static str, note: &'static str| {
        view! {
            <button class="line" on:click=move |_| app.go(p)><span class="what">{name}<small>{note}</small></span><Icon name="right"/></button>
        }
    };
    view! {
        <main class="page sheet-page">
            <Top page=Page::Capabilities/>
            {link(if bridge::web() { Page::Account } else { Page::Providers }, "Models", "Add a model and choose the one that answers.")}
            {link(Page::Plugins, "Plugins", "Connected apps and MCP servers.")}
            {link(Page::Routines, "Routines", "Tasks on a schedule.")}
            {(!bridge::phone() && !bridge::android()).then(|| link(Page::Devices, "Remote control", "Scan a QR code to use Caius from your phone."))}
            <h2>"Voice"</h2>
            <Choice label="Speech model" note="Runs on this device. It is downloaded the first time you use the microphone." pref=app.prefs.voice of=prefs::VOICES/>
        </main>
    }
}

#[component]
pub fn Notifications() -> impl IntoView {
    let app = expect_context::<App>();
    let told = RwSignal::new("");
    let allow = Callback::new(move |on: bool| {
        if on {
            spawn_local(async move {
                told.set(match bridge::allow_notices().await.as_str() {
                    "granted" => "",
                    "unsupported" => "This window cannot show system notifications, so nothing will appear outside it.",
                    _ => "Notifications are not allowed yet. Allow them in your browser or system settings.",
                });
            });
        }
    });
    view! {
        <main class="page sheet-page">
            <Top page=Page::Notifications/>
            <Switch label="A task is finished" note="Only while Caius is in the background." pref=app.prefs.notify_done then=allow/>
            <Switch label="Caius needs your answer" note="For approvals, plans and questions." pref=app.prefs.notify_ask then=allow/>
            <p class="soft" role="status">{told}</p>
        </main>
    }
}

#[component]
pub fn Privacy() -> impl IntoView {
    let app = expect_context::<App>();
    let armed = RwSignal::new(false);
    let told = RwSignal::new(None::<String>);
    let wipe = move |_| {
        if !armed.get_untracked() {
            return armed.set(true);
        }
        armed.set(false);
        spawn_local(async move {
            let mut gone = 0;
            loop {
                let Ok(v) = ask(M::ListSessions { query: None, limit: Some(200) }).await else { break };
                let ids: Vec<String> =
                    v.as_array().into_iter().flatten().filter_map(|s| s["id"].as_str().map(str::to_string)).collect();
                if ids.is_empty() {
                    break;
                }
                for session in ids {
                    if let Err(e) = ask(M::DeleteSession { session }).await {
                        app.refresh();
                        return told.set(Some(format!("Stopped after {gone} chats: {e}")));
                    }
                    gone += 1;
                }
            }
            app.empty_chat();
            app.refresh();
            told.set(Some(format!("Deleted {gone} chats.")));
        });
    };
    let line = |a: &'static str, b: &'static str| view! { <div class="line"><span class="what">{a}<small>{b}</small></span></div> };
    view! {
        <main class="page sheet-page">
            <Top page=Page::Privacy/>
            {line("Chats and memory", "Stored on the computer that runs Caius. There is no account and no telemetry.")}
            {line("Models", "What you write goes to the model provider you chose. A local model keeps it on your computer.")}
            {line("Web search", "Searches go to Exa, a search service, or to your own SearXNG server. Each one asks you first unless full access is on.")}
            {line("Connected apps", "Requests to apps, and the data in them, pass through Composio.")}
            {line("Voice", "Speech becomes text on this device. The recording is never sent or saved.")}
            {line("Keys", if bridge::phone() { "Encrypted with Android Keystore on this phone." } else if bridge::desktop() { "Kept in your system\u{2019}s keychain." } else { "Provider keys and your Composio sign-in are stored encrypted. The key that opens them is made from a cookie only this browser has." })}
            {(!bridge::phone()).then(|| view! {
                <div class="line"><span class="what">"Delete all chats"<small>"This cannot be undone."</small></span>
                    <button class="btn" class:danger=armed on:blur=move |_| armed.set(false) on:click=wipe>{move || if armed.get() { "Click again to delete" } else { "Delete all" }}</button></div>
            })}
            {(!bridge::desktop() && !bridge::phone()).then(|| view! {
                <div class="line"><span class="what">"Browser preview"<small>"Without a connected model, replies are samples. Resetting brings the sample chats back."</small></span>
                    <button class="btn" on:click=move |_| { crate::web::reset(); app.load_default(); app.refresh(); app.new_chat() }>"Reset preview"</button></div>
            })}
            <p class="soft" role="status">{told}</p>
        </main>
    }
}

#[component]
pub fn Wellbeing() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <main class="page sheet-page">
            <Top page=Page::Wellbeing/>
            <Choice label="Break reminder" note="A short note after this much time with Caius in front of you." pref=app.prefs.breaks of=prefs::BREAKS/>
        </main>
    }
}

#[component]
pub fn Code() -> impl IntoView {
    let app = expect_context::<App>();
    let agents = RwSignal::new(None::<Result<Vec<Value>, String>>);
    spawn_local(async move {
        let r = ask(M::AgentStatus).await;
        let _ = agents.try_set(Some(r.map(|v| v.as_array().cloned().unwrap_or_default())));
    });
    view! {
        <main class="page sheet-page">
            <Top page=Page::Code/>
            {(!bridge::android()).then(|| view! { <label class="line"><span class="what">"Default folder"<small>"New chats work in this folder. Leave it empty to start with a plain chat."</small></span>
                <input class="short mono" placeholder="/path/to/project" prop:value=app.prefs.folder.now on:change=move |e| { let f = event_target_value(&e).trim().to_string(); app.compose.folder.set(f.clone()); app.prefs.folder.set(f) }/>
            </label> })}
            <div class="line"><span class="what">"Skills"<small>"Ask Caius to run the install command, for example \u{201c}npx skills add owner/name\u{201d}. Then write / and the name of the skill to use it."</small></span></div>
            <h2>"Coding agents on this computer"</h2>
            {move || match agents.get() {
                None => view! { <div class="skel"></div> }.into_any(),
                Some(Err(e)) => view! { <p class="soft">{e}</p> }.into_any(),
                Some(Ok(v)) => v.into_iter().map(|a| view! {
                    <div class="line"><span class="what">{a["name"].as_str().unwrap_or("").to_string()}</span><span class="soft">{if a["installed"] == true { "Installed" } else { "Not found" }}</span></div>
                }).collect_view().into_any(),
            }}
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_listed_once() {
        let all: Vec<Page> = GROUPS.iter().flat_map(|g| g.iter().map(|e| e.0)).collect();
        for (i, p) in all.iter().enumerate() {
            assert!(!all[..i].contains(p));
        }
        assert_eq!(all.len(), 9);
    }
}
