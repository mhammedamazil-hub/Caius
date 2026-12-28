//! Model picker, model listing for providers, and MCP server setup.
use crate::bridge::ask;
use crate::icons::Icon;
use crate::shell::Pop;
use crate::*;
use std::collections::BTreeMap;

/// `claude-sonnet-5-6` reads as "Sonnet 5.6". Other names are shown as they are.
pub fn pretty(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else { return model.to_string() };
    let (nums, words): (Vec<&str>, Vec<&str>) =
        rest.split('-').partition(|p| p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()));
    // Dated or unusual names lose information when shortened.
    if words.len() != 1 || nums.is_empty() || words[0].is_empty() {
        return model.to_string();
    }
    format!("{}{} {}", words[0][..1].to_uppercase(), &words[0][1..], nums.join("."))
}

fn names(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

/// The current model, with a list to switch to. Typing a name always works.
#[component]
pub fn ModelPick() -> impl IntoView {
    if bridge::web() { view! { <account::Pick/> }.into_any() } else { view! { <DesktopPick/> }.into_any() }
}

#[component]
fn DesktopPick() -> impl IntoView {
    let app = expect_context::<App>();
    let list = RwSignal::new(None::<Result<Vec<String>, String>>);
    let manual = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    // Reload the list whenever the default provider is known or changes.
    Effect::new(move |_| {
        let (p, _) = app.default_model.get();
        if p.is_empty() {
            return;
        }
        spawn_local(async move {
            list.set(Some(ask(M::ProviderModels { name: p }).await.map(|v| names(&v))));
        });
    });
    let current = move || {
        app.session
            .with(|s| s.as_ref().and_then(|s| s["model"].as_str().map(str::to_string)).filter(|m| !m.is_empty()))
            .unwrap_or_else(|| app.default_model.get().1)
    };
    let choose = move |m: String| {
        app.menu.set(Menu::None);
        let provider = app
            .session
            .with_untracked(|s| s.as_ref().and_then(|s| s["provider"].as_str().map(str::to_string)))
            .unwrap_or_else(|| app.default_model.get_untracked().0);
        let msg = match app.id() {
            Some(session) => M::SetModel { session, provider, model: m.clone() },
            None => M::ProviderUseModel { name: provider, model: m.clone() },
        };
        spawn_local(async move {
            match ask(msg).await {
                Ok(_) => {
                    let m2 = m.clone();
                    app.session.update(|s| {
                        if let Some(s) = s.as_mut() {
                            s["model"] = Value::String(m2.clone());
                        }
                    });
                    app.default_model.update(|d| d.1 = m.clone());
                    status.set(String::new());
                }
                Err(e) => {
                    status.set(e);
                    app.menu.set(Menu::Model);
                }
            }
        });
    };
    view! {
        <div class="host">
            <button class="model" aria-haspopup="dialog" aria-expanded=move || (app.menu.get() == Menu::Model).to_string() on:click=move |_| app.toggle(Menu::Model)>
                <span class="text">{move || Some(pretty(&current())).filter(|m| !m.is_empty()).unwrap_or_else(|| "Choose a model".into())}</span><Icon name="down"/>
            </button>
            <Pop kind=Menu::Model label="Choose a model">
                {move || match list.get() {
                    _ if app.default_model.with(|d| d.0.is_empty()) => view! {
                        <p class="soft">"No model is set up yet."</p>
                        <button class="item" on:click=move |_| app.go(Page::Providers)><Icon name="gear"/><span class="text">"Set up a model"</span></button>
                    }.into_any(),
                    None => view! { <p class="soft">"Listing models..."</p> }.into_any(),
                    Some(Err(e)) => view! { <p class="soft">{format!("Could not list models: {e}. Type the name below.")}</p> }.into_any(),
                    Some(Ok(ms)) if ms.is_empty() => view! { <p class="soft">"The provider listed no models. Type the name below."</p> }.into_any(),
                    Some(Ok(ms)) => ms.into_iter().map(|m| {
                        let on = m == current();
                        let m2 = m.clone();
                        view! { <button class="item" aria-pressed=on.to_string() title=m.clone() on:click=move |_| choose(m2.clone())><span class="text">{pretty(&m)}</span>{on.then(|| view! { <Icon name="check"/> })}</button> }
                    }).collect_view().into_any(),
                }}
                <form on:submit=move |e| { e.prevent_default(); let t = manual.get_untracked().trim().to_string(); if !t.is_empty() { manual.set(String::new()); choose(t) } }>
                    <input aria-label="Model name" placeholder="Other model name" prop:value=manual on:input=move |e| manual.set(event_target_value(&e))/>
                </form>
                <Show when=move || !status.get().is_empty()><p class="bad" role="alert">{move || status.get()}</p></Show>
            </Pop>
        </div>
    }
}

/// Models a provider lists, with manual entry when listing fails.
#[component]
pub fn ModelsOf(name: String) -> impl IntoView {
    let app = expect_context::<App>();
    let state = RwSignal::new(None::<Result<Vec<String>, String>>);
    let manual = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    let n = name.clone();
    spawn_local(async move {
        state.set(Some(ask(M::ProviderModels { name: n }).await.map(|v| names(&v))));
    });
    let n2 = name.clone();
    let use_model = Callback::new(move |m: String| {
        let n = n2.clone();
        spawn_local(async move {
            match ask(M::ProviderUseModel { name: n, model: m.clone() }).await {
                Ok(_) => {
                    app.default_model.update(|d| *d = (d.0.clone(), m.clone()));
                    status.set(format!("Default model is now {m}."));
                }
                Err(e) => status.set(e),
            }
        });
    });
    view! {
        <div class="soft" style="margin-top:.5rem">
            {move || match state.get() {
                None => view! { <span>"Listing models..."</span> }.into_any(),
                Some(Err(e)) => view! { <span>{format!("Could not list models: {e}. Type the name below.")}</span> }.into_any(),
                Some(Ok(ms)) if ms.is_empty() => view! { <span>"No models listed. Type the name below."</span> }.into_any(),
                Some(Ok(ms)) => view! {
                    <div class="row">{ms.into_iter().map(|m| { let m2 = m.clone(); view! {
                        <button class="btn" on:click=move |_| use_model.run(m2.clone())>{format!("Use {m}")}</button>
                    } }).collect_view()}</div>
                }.into_any(),
            }}
            <form style="margin-top:.5rem;grid-template-columns:1fr auto" on:submit=move |e| { e.prevent_default(); let t = manual.get_untracked().trim().to_string(); if !t.is_empty() { use_model.run(t) } }>
                <input aria-label="Model name for this provider" placeholder="Model name" prop:value=manual on:input=move |e| manual.set(event_target_value(&e))/>
                <button class="btn" type="submit">"Use this model"</button>
            </form>
            <Show when=move || !status.get().is_empty()><p role="status">{move || status.get()}</p></Show>
        </div>
    }
}

/// Guided setup for the built-in OmniRoute provider preset.
#[component]
pub fn OmniRouteExtra(on_saved: Callback<()>) -> impl IntoView {
    let app = expect_context::<App>();
    let url = RwSignal::new("http://127.0.0.1:20128/v1".to_string());
    let model = RwSignal::new("auto".to_string());
    let key = RwSignal::new(String::new());
    let msg = RwSignal::new(
        "For a local gateway, start OmniRoute and create an API key in its dashboard. This card configures Caius only; it does not install or start the gateway or connect upstream providers."
            .to_string(),
    );
    let save = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let base_url = url.get_untracked().trim().to_string();
        let model = model.get_untracked().trim().to_string();
        let secret = key.get_untracked().trim().to_string();
        if base_url.is_empty() || model.is_empty() {
            msg.set("Enter the gateway base URL and a model name.".into());
            return;
        }
        if secret.is_empty() {
            msg.set("Enter the OmniRoute API key, or a reference such as env:OMNIROUTE_API_KEY.".into());
            return;
        }
        msg.set("Saving OmniRoute…".into());
        spawn_local(async move {
            let added = ask(M::ProviderAdd {
                name: "omniroute".into(),
                kind: "omniroute".into(),
                base_url,
                key: Some(secret),
                model: model.clone(),
            })
            .await;
            if let Err(e) = added {
                msg.set(e);
                return;
            }
            key.set(String::new());
            on_saved.run(());
            match ask(M::ProviderUseModel { name: "omniroute".into(), model: model.clone() }).await {
                Ok(_) => {
                    app.default_model.set(("omniroute".into(), model.clone()));
                    msg.set(format!("OmniRoute is saved and uses model {model}. Test it before starting a chat."));
                }
                Err(e) => msg.set(format!("OmniRoute was saved, but the default model could not be changed: {e}")),
            }
        });
    };
    view! {
        <section class="card" aria-label="OmniRoute setup">
            <h2>"OmniRoute"</h2>
            <p>"Use the local OpenAI-compatible endpoint and model auto, or enter another gateway URL and model. A remote gateway must use HTTPS."</p>
            <p class="soft">"A local URL refers to the computer running Caius, not the Android phone. A typed key is kept in the OS keychain; env:NAME stores only a reference. Provider keys and chats may still go to the upstream providers selected by OmniRoute."</p>
            <form style="grid-template-columns:1fr" on:submit=save>
                <label>"Gateway base URL"
                    <input aria-label="OmniRoute gateway base URL" prop:value=url on:input=move |e| url.set(event_target_value(&e))/>
                </label>
                <label>"Model"
                    <input aria-label="OmniRoute model" prop:value=model on:input=move |e| model.set(event_target_value(&e))/>
                </label>
                <label>"OmniRoute API key or environment reference"
                    <input type="password" aria-label="OmniRoute API key or reference" placeholder="env:OMNIROUTE_API_KEY" autocomplete="off" prop:value=key on:input=move |e| key.set(event_target_value(&e))/>
                </label>
                <div><button class="btn go" type="submit">"Save & use OmniRoute"</button></div>
            </form>
            <div role="status" class="soft">{move || msg.get()}</div>
        </section>
    }
}

/// MCP server switches and per-tool controls.
#[component]
pub fn McpExtra(refresh: RwSignal<u64>) -> impl IntoView {
    let servers = RwSignal::new(None::<Result<Vec<Value>, String>>);
    let tools = RwSignal::new(BTreeMap::<String, Value>::new());
    let msg = RwSignal::new(String::new());
    let reload = move || {
        spawn_local(async move {
            servers.set(Some(ask(M::McpList).await.map(|v| v.as_array().cloned().unwrap_or_default())));
        });
    };
    Effect::new(move |_| {
        refresh.get();
        reload();
    });
    let act = move |m: M| {
        spawn_local(async move {
            match ask(m).await {
                Ok(_) => reload(),
                Err(e) => msg.set(e),
            }
        });
    };
    let load_tools = move |name: String| {
        spawn_local(async move {
            let v = match ask(M::McpTools { name: name.clone() }).await {
                Ok(v) => v,
                Err(e) => json!({"error": e}),
            };
            tools.update(|t| {
                t.insert(name, v);
            });
        });
    };
    let set_tool = move |server: String, tool: String, enabled: bool| {
        spawn_local(async move {
            match ask(M::McpTool { server: server.clone(), tool, enabled }).await {
                Ok(_) => load_tools(server),
                Err(e) => msg.set(e),
            }
        });
    };
    view! {
        <div role="status" class="soft">{move || msg.get()}</div>
        {move || match servers.get() {
            None => view! { <p class="soft">"Loading servers..."</p> }.into_any(),
            Some(Err(e)) => view! { <p class="bad">{e}</p> }.into_any(),
            Some(Ok(list)) if list.is_empty() => view! { <p class="soft">"No MCP servers yet."</p> }.into_any(),
            Some(Ok(list)) => view! {
                <div>{list.into_iter().map(|x| {
                    let name = x["server"]["name"].as_str().unwrap_or("").to_string();
                    let on = x["server"]["enabled"] == true;
                    let running = x["running"] == true;
                    let headers: Vec<String> = x["server"]["headers"].as_object().into_iter().flatten().map(|(k, v)| format!("{k} = {}", v.as_str().unwrap_or(""))).collect();
                    let (n1, n2, n3) = (name.clone(), name.clone(), name.clone());
                    let shown = tools.get().get(&name).cloned();
                    view! {
                        <div class="entry" style="flex-direction:column;align-items:stretch">
                            <div class="row">
                                <div style="flex:1"><strong>{name.clone()}</strong>" "<span class="soft">{format!("({}, {})", if on { "on" } else { "off" }, if running { "running" } else { "not running" })}</span>
                                    {(!headers.is_empty()).then(|| view! { <div class="soft mono">{headers.join(", ")}</div> })}
                                </div>
                                <button class="btn" on:click=move |_| act(M::McpEnable { name: n1.clone(), enabled: !on })>{if on { "Turn off" } else { "Turn on" }}</button>
                                <button class="btn" on:click=move |_| load_tools(n2.clone())>"Tools"</button>
                                <button class="btn danger" on:click=move |_| act(M::McpRemove { name: n3.clone() })>"Remove"</button>
                            </div>
                            {shown.map(|t| {
                                if let Some(err) = t["error"].as_str() {
                                    return view! { <p class="bad">{err.to_string()}</p> }.into_any();
                                }
                                let server = name.clone();
                                view! {
                                    <div style="margin-top:.5rem">{t.as_array().into_iter().flatten().map(|tool| {
                                        let tn = tool["name"].as_str().unwrap_or("").to_string();
                                        let on_tool = tool["enabled"] == true;
                                        let (s2, t2) = (server.clone(), tn.clone());
                                        view! { <label style="grid-template-columns:auto 1fr;align-items:start">
                                            <input type="checkbox" style="min-height:0;width:auto" prop:checked=on_tool on:change=move |e| set_tool(s2.clone(), t2.clone(), event_target_checked(&e))/>
                                            <span><span class="mono">{tn.clone()}</span>" "<span class="soft">{tool["description"].as_str().unwrap_or("").to_string()}</span></span>
                                        </label> }
                                    }).collect_view()}</div>
                                }.into_any()
                            })}
                        </div>
                    }
                }).collect_view()}</div>
            }.into_any(),
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::pretty;

    #[test]
    fn model_names_are_short_but_never_misleading() {
        assert_eq!(pretty("claude-sonnet-5-6"), "Sonnet 5.6");
        assert_eq!(pretty("claude-opus-5"), "Opus 5");
        for same in ["claude-sonnet-5-20260101", "claude-", "auto", "qwen3:8b", ""] {
            assert_eq!(pretty(same), same);
        }
    }
}
