//! Handles every request except `subscribe`.
use crate::client::Peer;
use crate::{Daemon, routines};
use anyhow::{Context, Result, bail};
use caius_agent::RunOptions;
use caius_config::{ProviderCfg, ProviderKind};
use caius_memory::{NewFact, Origin};
use caius_protocol::ClientMsg;
use caius_provider::{ModelEvent, ModelProvider, ModelRequest, Turn};
use caius_store::{McpServer, Routine};
use caius_types::{Block, Role, new_id};
use futures::StreamExt;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn canon(p: &str) -> Result<String> {
    Ok(std::fs::canonicalize(p).with_context(|| format!("cannot open {p}"))?.to_string_lossy().into_owned())
}

/// A name the user can recognise something by.
fn named(name: &str) -> Result<&str> {
    match name.trim() {
        "" => bail!("enter a name"),
        n if n.chars().count() > 120 => bail!("the name is longer than 120 characters"),
        n => Ok(n),
    }
}

/// Accept a full id or an unambiguous prefix of at least 6 characters.
fn full_id(want: &str, all: impl Iterator<Item = String>) -> Result<String> {
    let hits: Vec<String> = all.filter(|i| i == want || want.len() >= 6 && i.starts_with(want)).collect();
    match &hits[..] {
        [one] => Ok(one.clone()),
        [] => bail!("nothing has the id `{want}`"),
        _ => bail!("the id `{want}` is ambiguous; use more characters"),
    }
}

impl Daemon {
    /// In-process entry point for the Android on-device engine. Remote peers
    /// continue through `handle`, so their scope checks are unchanged.
    pub async fn handle_local(self: &Arc<Self>, m: ClientMsg) -> Result<Value> {
        self.handle(m, &Peer::Local).await
    }

    fn mem_id(&self, id: &str) -> Result<String> {
        full_id(id, self.engine.store.memories(None, true)?.into_iter().map(|m| m.id))
    }
    fn routine(&self, id: &str) -> Result<Routine> {
        let all = self.engine.store.routines()?;
        all.iter()
            .find(|r| r.id == id || r.name == id || id.len() >= 6 && r.id.starts_with(id))
            .cloned()
            .with_context(|| format!("no routine `{id}`"))
    }

    pub(crate) async fn handle(self: &Arc<Self>, m: ClientMsg, peer: &Peer) -> Result<Value> {
        let e = &self.engine;
        let st = &e.store;
        use ClientMsg as C;
        Ok(match m {
            C::Hello { client } => {
                tracing::info!("client connected: {client} from {}", peer.name());
                json!({"version": env!("CARGO_PKG_VERSION"), "protocol": caius_protocol::VERSION})
            }
            C::CreateSession { project, mode, cwd, incognito } => {
                // A phone may only open folders this computer already works in.
                if let (Peer::Remote(_), Some(c)) = (peer, &cwd) {
                    let c = canon(c)?;
                    if st.project_for_root(&c)?.is_none() {
                        bail!("open this folder once on the computer before using it from another device");
                    }
                }
                let project = project.map(|p| self.project(&p)).transpose()?;
                serde_json::to_value(e.create_session(project.as_deref(), mode, cwd.as_deref(), incognito)?)?
            }
            C::SendMessage { session, content, plan_only, non_interactive, no_web } => {
                json!({"started": e.send(&session, content, RunOptions { plan_only, non_interactive, no_web, only_tools: None })?})
            }
            C::Interrupt { session } => json!({"stopped": e.interrupt(&session)}),
            C::Approve { approval, decision, note, args_hash } => {
                e.approve(&approval, decision, note, &args_hash, &peer.name())?;
                json!({})
            }
            C::ApprovePlan { run, approve, edits } => {
                e.approve_plan(&run, approve, edits)?;
                json!({})
            }
            C::AnswerQuestion { question, answer } => {
                e.answer(&question, answer)?;
                json!({})
            }
            C::Fork { session, at_message, worktree } => {
                serde_json::to_value(e.fork(&session, at_message.as_deref(), worktree).await?)?
            }
            C::Checkpoints { session } => st.checkpoints(&session)?.into(),
            C::Revert { checkpoint, paths, force } => e.revert(&checkpoint, paths.as_deref(), force).await?,
            C::Diff { session } => e.diff(&session).await?,
            C::ListSessions { query, limit } => {
                serde_json::to_value(st.list_sessions(query.as_deref(), limit.unwrap_or(50))?)?
            }
            C::GetSession { session } => {
                let id = match st.session(&session) {
                    Ok(s) => s.id,
                    Err(_) => full_id(&session, st.list_sessions(None, 5000)?.into_iter().map(|s| s.id))?,
                };
                json!({"session": st.session(&id)?, "messages": st.messages(&id)?, "level": e.level(&id).ok(), "seq": st.last_event_seq(&id)?})
            }
            C::DeleteSession { session } => {
                e.delete_session(&session)?;
                json!({})
            }
            C::Subscribe { .. } => bail!("handled elsewhere"),
            C::SetModel { session, provider, model } => {
                if !e.config(None)?.config.providers.contains_key(&provider) {
                    bail!("no provider called `{provider}`");
                }
                st.set_model(&session, &provider, &model)?;
                json!({})
            }
            C::SetLevel { session, level, confirm } => {
                e.set_level(&session, level, &confirm)?;
                json!({"level": level})
            }
            C::TrustFolder { path, trusted } => {
                let p = canon(&path)?;
                st.set_trusted(&p, trusted)?;
                json!({"path": p, "trusted": trusted})
            }
            C::Compact { session } => {
                e.compact(&session).await?;
                json!({})
            }
            C::Handoff { session } => {
                let (s, f) = e.handoff(&session).await?;
                json!({"session": s, "file": f})
            }
            C::SetProject { session, project } => {
                let p = project.map(|p| self.project(&p)).transpose()?;
                e.set_project(&session, p.as_deref())?;
                json!({})
            }
            C::SetDesign { session, design } => {
                e.set_design(&session, design.as_deref())?;
                json!({})
            }
            C::DesignList => st.designs()?.into(),
            C::DesignSave { id, name, rules } => {
                let id = st.save_design(id.as_deref(), named(&name)?, rules.trim())?;
                e.renew_prompts(|s| s.design_id.as_deref() == Some(&id));
                json!({"id": id})
            }
            C::DesignDelete { id } => {
                let used: Vec<String> = st
                    .list_sessions(None, 5000)?
                    .into_iter()
                    .filter(|s| s.design_id.as_deref() == Some(&id))
                    .map(|s| s.id)
                    .collect();
                st.delete_design(&id)?;
                e.renew_prompts(|s| used.contains(&s.id));
                json!({})
            }
            C::ProjectGet { project } => {
                let p = self.project(&project)?;
                let info = st.projects()?.into_iter().find(|x| x["id"] == p.as_str()).context("no such project")?;
                json!({"project": info, "files": st.project_file_names(&p)?, "chats": st.project_sessions(&p)?})
            }
            C::ProjectUpdate { project, name, instructions } => {
                let p = self.project(&project)?;
                st.update_project(&p, name.as_deref().map(named).transpose()?, instructions.as_deref())?;
                e.renew_prompts(|s| s.project_id.as_deref() == Some(&p));
                json!({})
            }
            C::ProjectRemoveFile { project, name } => {
                st.remove_project_file(&self.project(&project)?, &name)?;
                json!({})
            }
            C::ProjectCreate { name, instructions, root } => {
                let name = named(&name)?.to_string();
                json!({"id": st.create_project(&name, &instructions, root.as_deref().map(canon).transpose()?.as_deref())?})
            }
            C::ProjectList => st.projects()?.into(),
            C::ProjectAddFile { project, name, text } => {
                if text.trim().is_empty() {
                    bail!("{name} is empty");
                }
                json!({"chunks": st.add_project_file(&self.project(&project)?, &name, &text)?})
            }
            C::ProjectDelete { project, confirm } => {
                let p = self.project(&project)?;
                let c = st.project_contents(&p)?;
                if confirm {
                    st.delete_project(&p)?;
                }
                json!({"deleted": confirm, "contents": c})
            }
            C::MemoryList { project, history } => serde_json::to_value(st.memories(project.as_deref(), history)?)?,
            C::MemorySearch { query } => {
                let hits: Vec<_> = st.memories(None, false)?;
                let ids: Vec<String> =
                    caius_memory::retrieve(st, &query, None, None, 4000)?.into_iter().map(|m| m.id).collect();
                let low = query.to_lowercase();
                serde_json::to_value(
                    hits.into_iter()
                        .filter(|m| {
                            ids.contains(&m.id)
                                || m.fact.to_lowercase().contains(&low)
                                || m.subject.to_lowercase().contains(&low)
                        })
                        .collect::<Vec<_>>(),
                )?
            }
            C::MemoryAdd { subject, fact, project } => serde_json::to_value(caius_memory::save(
                st,
                &NewFact {
                    subject: &subject,
                    fact: &fact,
                    origin: Origin::UserSaid,
                    project: project.as_deref(),
                    session: None,
                    source_msg: None,
                },
            )?)?,
            C::MemoryEdit { id, fact } => {
                caius_memory::edit(st, &self.mem_id(&id)?, &fact)?;
                json!({})
            }
            C::MemoryPin { id, pinned } => {
                st.pin_memory(&self.mem_id(&id)?, pinned)?;
                json!({})
            }
            C::MemoryForget { id } => {
                st.forget_memory(&self.mem_id(&id)?)?;
                json!({})
            }
            C::DecisionAdd { project, topic, choice, status, reason } => {
                json!({"id": st.add_decision(project.as_deref(), &topic, &choice, &status, &reason)?})
            }
            C::DecisionList { project } => st.decisions(project.as_deref())?.into(),
            C::ProviderList => {
                let c = e.config(None)?.config;
                json!({"default": {"provider": c.model.provider, "model": c.model.model}, "providers": c.providers.iter().map(|(n, p)| json!({
                    "name": n, "kind": p.kind,
                    // Addresses of the home network are nobody else's business.
                    "base_url": if matches!(peer, Peer::Remote(_)) { "" } else { p.base_url.as_str() }, "has_key": p.api_key_ref.is_some(),
                    "cost": if p.kind == ProviderKind::OmniRoute {
                        "set by OmniRoute's connected providers"
                    } else if p.is_loopback() {
                        "free: runs on this computer"
                    } else {
                        "set by the provider"
                    },
                })).collect::<Vec<_>>()})
            }
            C::ProviderAdd { name, kind, base_url, key, model } => {
                self.provider_add(&name, &kind, &base_url, key, &model)?
            }
            C::ProviderTest { name, model } => self.provider_test(&name, model).await?,
            C::ProviderModels { name } => self.provider(&name)?.list_models().await?.into(),
            C::McpList => {
                let on = e.mcp.running().await;
                st.mcp_servers()?
                    .into_iter()
                    .map(|s| json!({"running": on.contains(&s.name), "server": s}))
                    .collect::<Vec<_>>()
                    .into()
            }
            C::McpAdd { name, command, args, url, token, headers, env } => {
                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    bail!("server names use letters, digits and `-`");
                }
                if !headers.is_empty() && url.is_none() {
                    bail!("HTTP headers require a server URL");
                }
                if !env.is_empty() && command.is_none() {
                    bail!("environment variables require a command");
                }
                if let Some(k) = env.keys().find(|k| {
                    k.is_empty()
                        || k.starts_with("LD_")
                        || k.starts_with("DYLD_")
                        || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                }) {
                    bail!("the environment variable `{k}` is not accepted");
                }
                if st.mcp_server(&name).is_ok() {
                    bail!("a server called `{name}` already exists; remove it first");
                }
                let transport = match (&command, &url) {
                    (Some(_), None) => "stdio",
                    (None, Some(u)) => {
                        let u = url::Url::parse(u)?;
                        let local = matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
                        if token.is_some() && u.scheme() != "https" && !local {
                            bail!("refusing to send a token over plain http to {}", u.host_str().unwrap_or(""));
                        }
                        "http"
                    }
                    _ => bail!("give either a command or a URL"),
                };
                let secret_ref = token.map(|t| self.keep_secret(&format!("mcp-{name}"), t)).transpose()?;
                // Header values go to the keychain unless they are already references (env:/keychain:).
                let mut refs = std::collections::BTreeMap::new();
                for (k, v) in headers {
                    if k.is_empty() || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                        bail!("header names use letters, digits and `-`");
                    }
                    let reference = v.starts_with("env:") || v.starts_with("keychain:");
                    if !reference && url.as_deref().is_some_and(|u| u.starts_with("http://")) {
                        bail!("refusing to send header `{k}` over plain http; use an https address");
                    }
                    let r = if reference { v } else { self.keep_secret(&format!("mcp-{name}-{k}"), v)? };
                    refs.insert(k, r);
                }
                // A server has either headers or an environment, so both share one column.
                for (k, v) in env {
                    let reference = v.starts_with("env:") || v.starts_with("keychain:");
                    refs.insert(
                        k.clone(),
                        if reference { v } else { self.keep_secret(&format!("mcp-{name}-{k}"), v)? },
                    );
                }
                st.upsert_mcp(&McpServer {
                    name,
                    transport: transport.into(),
                    command,
                    args,
                    url,
                    secret_ref,
                    enabled: false,
                    tools_hash: None,
                    disabled_tools: vec![],
                    headers: refs,
                })?;
                json!({"note": "Added, but switched off. Enabling it runs the command shown and accepts its tools."})
            }
            C::McpEnable { name, enabled: true } => json!({"tools": e.mcp_enable(&name).await?}),
            C::McpEnable { name, enabled: false } => {
                let mut s = st.mcp_server(&name)?;
                s.enabled = false;
                st.upsert_mcp(&s)?;
                e.mcp.stop(&name).await;
                json!({})
            }
            C::McpTool { server, tool, enabled } => {
                let mut s = st.mcp_server(&server)?;
                s.disabled_tools.retain(|t| *t != tool);
                if !enabled {
                    s.disabled_tools.push(tool);
                }
                st.upsert_mcp(&s)?;
                json!({"disabled": s.disabled_tools})
            }
            C::McpRestart { name } => {
                e.mcp.stop(&name).await;
                json!({"note": "Stopped. It starts again with the next message."})
            }
            C::McpRemove { name } => {
                e.mcp.stop(&name).await;
                st.remove_mcp(&name)?;
                json!({})
            }
            C::SkillList { cwd } => {
                let (s, errors) = e.skills(cwd.as_deref().map(Path::new))?;
                json!({"skills": s.into_iter().map(|(s, on)| json!({"enabled": on, "skill": s})).collect::<Vec<_>>(), "errors": errors})
            }
            C::SkillAdd { source } => self.skill_add(&source).await?,
            C::SkillEnable { name, enabled, cwd } => {
                let (s, _) = e.skills(cwd.as_deref().map(Path::new))?;
                let (s, _) =
                    s.into_iter().find(|(s, _)| s.name == name).with_context(|| format!("no skill `{name}`"))?;
                st.set_skill(&s.name, &s.path.to_string_lossy(), &s.hash, enabled, None, None)?;
                json!({"files": s.files, "enabled": enabled})
            }
            C::SkillRemove { name } => {
                let dir = e.paths.config.join("skills");
                let (s, _) = e.skills(None)?;
                let (s, _) = s
                    .into_iter()
                    .find(|(s, _)| s.name == name && s.origin == caius_skills::Origin::User)
                    .with_context(|| format!("`{name}` is not an installed user skill"))?;
                if s.path.parent() != Some(&dir) {
                    bail!("unexpected skill location");
                }
                std::fs::remove_dir_all(&s.path)?;
                st.remove_skill(&s.path.to_string_lossy())?;
                json!({})
            }
            C::DevicePair { scopes } => self.pair_start(scopes).await?,
            C::DeviceConfirm { pairing, accept } => self.pair_confirm(&pairing, accept)?,
            C::DeviceList => serde_json::to_value(st.devices()?)?,
            C::DeviceRevoke { id } => self.revoke(&id)?,
            C::RoutineAdd { name, cron, prompt, cwd, tools, run_missed } => {
                caius_scheduler::check(&cron)?;
                let tools =
                    if tools.is_empty() { routines::READ_ONLY.iter().map(|s| s.to_string()).collect() } else { tools };
                let r = Routine {
                    id: new_id(),
                    name,
                    cron,
                    prompt,
                    tools,
                    cwd: canon(&cwd)?,
                    enabled: false,
                    run_missed,
                    last_run_at: None,
                };
                st.add_routine(&r)?;
                json!({"id": r.id, "tools": r.tools, "note": "Added, but switched off. Enable it to start the schedule."})
            }
            C::RoutineList => serde_json::to_value(st.routines()?)?,
            C::RoutineEnable { id, enabled } => {
                st.enable_routine(&self.routine(&id)?.id, enabled)?;
                json!({})
            }
            C::RoutineRun { id } => json!({"session": routines::start(self.clone(), self.routine(&id)?)?}),
            C::RoutineHistory { id } => st.routine_history(&self.routine(&id)?.id)?.into(),
            C::UsageSummary { session } => st.usage_summary(session.as_deref())?.into(),
            C::Artifacts { session } => st.artifacts(&session)?.into(),
            C::Artifact { id } => st.artifact(&id)?,
            C::ArtifactList => st.all_artifacts()?.into(),
            C::ExportAll { dir } => {
                let p = PathBuf::from(&dir);
                if p.exists() && std::fs::read_dir(&p)?.next().is_some() {
                    bail!("{dir} is not empty");
                }
                json!({"sessions": st.export_all(&p)?, "dir": dir})
            }
            C::Status => {
                let remote = crate::lock(&self.remote).as_ref().map(|r| r.id().to_string());
                json!({"version": env!("CARGO_PKG_VERSION"), "running": e.running(), "sandbox": caius_sandbox::protection(), "remote": remote, "mcp": e.mcp.running().await})
            }
            C::WorkspaceList { session, path, query } => {
                e.workspace_list(&session, path.as_deref(), query.as_deref())?
            }
            C::WorkspaceFile { session, path } => e.workspace_file(&session, &path)?,
            C::WorkspaceWrite { session, path, text, confirm } => {
                e.workspace_write(&session, &path, &text, &confirm)?
            }
            C::AgentStatus => agent_status(),
            C::McpTools { name } => e.mcp_tools_of(&name).await?,
            C::ProviderUseModel { name, model } => {
                if !e.config(None)?.config.providers.contains_key(&name) {
                    bail!("no provider called `{name}`");
                }
                caius_config::set_default_model(&e.paths, &name, &model)?;
                json!({"default": {"provider": name, "model": model}})
            }
            C::ComposioStatus => json!({"has_key": e.apps.has_key()}),
            C::ComposioKey { key: Some(k) } => {
                let k = k.trim().to_string();
                // Try the key before it replaces one that works.
                let value = if k.starts_with("env:") { caius_config::resolve_secret(&k)? } else { k.clone() };
                e.apps.client(value)?.check().await?;
                e.apps.set_key_ref(Some(self.keep_secret("composio", k)?))?;
                json!({"has_key": true})
            }
            C::ComposioKey { key: None } => {
                e.apps.set_key_ref(None)?;
                // The reference is gone already, so a keychain that refuses is only worth a log line.
                if let Err(x) = caius_config::forget_secret("keychain:caius/composio") {
                    tracing::warn!("the old Composio key was not deleted: {x}");
                }
                json!({"has_key": false})
            }
            C::ComposioPermissions => serde_json::to_value(e.apps.permissions())?,
            C::ComposioPermission { tool, permission } => {
                e.apps.set_permission(tool, permission)?;
                json!({})
            }
            m @ (C::ComposioApps { .. }
            | C::ComposioCategories
            | C::ComposioApp { .. }
            | C::ComposioConnections
            | C::ComposioConnect { .. }
            | C::ComposioAccount { .. }
            | C::ComposioDisconnect { .. }) => {
                let m = match m {
                    C::ComposioConnect { slug, .. } => C::ComposioConnect { slug, callback: self.callback_url() },
                    m => m,
                };
                let r = e.apps.api()?.dispatch(&m).await.context("not an app request")?;
                // Connections change behind our back in the browser, so load the tools again.
                if matches!(m, C::ComposioAccount { .. } | C::ComposioDisconnect { .. }) {
                    e.apps.forget();
                }
                r?
            }
            C::Shutdown => {
                self.stop.cancel();
                json!({})
            }
        })
    }

    fn project(&self, want: &str) -> Result<String> {
        let all = self.engine.store.projects()?;
        let named: Vec<&str> = all.iter().filter(|p| p["name"] == want).filter_map(|p| p["id"].as_str()).collect();
        if let [one] = named[..] {
            return Ok(one.into());
        }
        full_id(want, all.iter().filter_map(|p| p["id"].as_str().map(str::to_string)))
    }

    /// `env:NAME` is kept as a reference; anything else goes to the OS keychain (PRV-04).
    fn keep_secret(&self, name: &str, value: String) -> Result<String> {
        if value.starts_with("env:") {
            return Ok(value);
        }
        let r = format!("keychain:caius/{name}");
        caius_config::store_secret(&r, &value)?;
        Ok(r)
    }

    fn provider(&self, name: &str) -> Result<caius_provider::HttpProvider> {
        let c = self.engine.config(None)?.config;
        let p = c.providers.get(name).with_context(|| format!("no provider called `{name}`"))?;
        Ok(caius_provider::build(name, p, p.api_key_ref.as_deref().map(caius_config::resolve_secret).transpose()?)?)
    }

    fn provider_add(&self, name: &str, kind: &str, base_url: &str, key: Option<String>, model: &str) -> Result<Value> {
        let kind: ProviderKind = serde_json::from_value(json!(kind))
            .ok()
            .context("kind must be anthropic, openai_compatible, ollama or omniroute")?;
        url::Url::parse(base_url).context("the base URL is not valid")?;
        let mut p =
            ProviderCfg { kind, base_url: base_url.into(), api_key_ref: None, context_window: None, max_output: None };
        let mut warnings = vec![];
        if key.is_some() && p.leaks_key() {
            warnings.push("This address uses plain http, so your key and chats can be read by others on the network.");
        }
        p.api_key_ref = key.map(|k| self.keep_secret(name, k)).transpose()?;
        caius_config::save_provider(&self.engine.paths, name, &p, model)?;
        Ok(json!({"saved": name, "warnings": warnings}))
    }

    /// PRV-03: send a tiny request and show what really happened.
    async fn provider_test(&self, name: &str, model: Option<String>) -> Result<Value> {
        let c = self.engine.config(None)?.config;
        let p = self.provider(name)?;
        let model = match model {
            Some(m) => m,
            None if c.model.provider == name => c.model.model,
            None => bail!("name a model to test: caius provider test {name} --model <model>"),
        };
        let caps = p.capabilities(&model).await?;
        let started = std::time::Instant::now();
        let req = ModelRequest {
            model: model.clone(),
            system: "Reply with one word.".into(),
            turns: vec![Turn { role: Role::User, blocks: vec![Block::Text { text: "Say ok.".into() }] }],
            max_tokens: 64,
            ..Default::default()
        };
        let mut s = p.stream(req, self.stop.child_token()).await?;
        let mut text = String::new();
        while let Some(ev) = s.next().await {
            if let ModelEvent::TextDelta(t) = ev? {
                text.push_str(&t);
            }
        }
        Ok(
            json!({"ok": true, "model": model, "reply": text, "ms": started.elapsed().as_millis() as u64, "capabilities": caps}),
        )
    }

    /// Install from a folder or Git URL, switched off until reviewed (SK-07, SK-08, SK-09).
    async fn skill_add(&self, source: &str) -> Result<Value> {
        let tmp = tempfile::tempdir()?;
        let (from, commit) =
            if source.starts_with("https://") || source.starts_with("git@") || source.starts_with("ssh://") {
                let d = tmp.path().join("repo");
                let o = tokio::process::Command::new("git")
                    .args([
                        "-c",
                        "protocol.ext.allow=never",
                        "-c",
                        "protocol.file.allow=never",
                        "-c",
                        "core.symlinks=false",
                        "clone",
                        "--depth",
                        "1",
                        "--",
                        source,
                    ])
                    .arg(&d)
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .output()
                    .await?;
                if !o.status.success() {
                    bail!("git clone failed: {}", String::from_utf8_lossy(&o.stderr).trim());
                }
                let c =
                    tokio::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&d).output().await?;
                (d, Some(String::from_utf8_lossy(&c.stdout).trim().to_string()))
            } else {
                (PathBuf::from(canon(source)?), None)
            };
        let found = skill_dirs(&from, 3);
        if found.is_empty() {
            bail!("no SKILL.md found in {source}");
        }
        let dest = self.engine.paths.config.join("skills");
        std::fs::create_dir_all(&dest)?;
        let mut out = vec![];
        for f in found {
            // The folder must be named after the skill, whatever the repository calls it.
            let text = std::fs::read_to_string(f.join("SKILL.md"))?;
            let name = text
                .lines()
                .find_map(|l| l.strip_prefix("name:"))
                .map(|n| n.trim().trim_matches(['"', '\'']).to_string())
                .context("SKILL.md has no name")?;
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
                bail!("invalid skill name `{name}`");
            }
            let staged = tmp.path().join("stage").join(&name);
            copy_dir(&f, &staged)?;
            caius_skills::load(&staged, caius_skills::Origin::User)?;
            let to = dest.join(&name);
            let replaced = to.exists();
            if replaced {
                std::fs::remove_dir_all(&to)?;
            }
            copy_dir(&staged, &to)?;
            let s = caius_skills::load(&to, caius_skills::Origin::User)?;
            self.engine.store.set_skill(
                &s.name,
                &to.to_string_lossy(),
                &s.hash,
                false,
                Some(source),
                commit.as_deref(),
            )?;
            out.push(json!({"name": s.name, "description": s.description, "files": s.files, "replaced": replaced, "folder": to}));
        }
        Ok(
            json!({"installed": out, "commit": commit, "note": "Switched off until you review the files and enable them."}),
        )
    }
}

fn skill_dirs(d: &Path, depth: u8) -> Vec<PathBuf> {
    if d.join("SKILL.md").is_file() {
        return vec![d.into()];
    }
    if depth == 0 {
        return vec![];
    }
    let Ok(rd) = std::fs::read_dir(d) else { return vec![] };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != ".git")
        .flat_map(|e| skill_dirs(&e.path(), depth - 1))
        .collect();
    v.sort();
    v
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = e.file_type()?;
        if e.file_name() == ".git" {
            continue;
        }
        if t.is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()))?;
        } else if t.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        } else {
            bail!("{} is a link or special file, which skills may not contain", e.path().display());
        }
    }
    Ok(())
}

/// Coding agents found on this computer. Their usage is reported only through an official
/// interface, and none is connected yet, so usage is always "not available" (never estimated).
pub(crate) fn agent_status() -> Value {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = |name: &str| {
        std::env::split_paths(&path).any(|d| {
            let p = d.join(name);
            p.is_file() || ["exe", "cmd"].iter().any(|e| p.with_extension(e).is_file())
        })
    };
    json!(
        ["claude", "codex", "antigravity"]
            .iter()
            .map(|n| json!({
                "name": n,
                "installed": found(n),
                "usage": null,
                "note": "Not available: no official usage interface is connected for this agent yet.",
            }))
            .collect::<Vec<_>>()
    )
}
