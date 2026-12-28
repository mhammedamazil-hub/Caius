//! In-process Caius engine for the standalone Android application.
//!
//! This module deliberately does not start a socket or a daemon process. The
//! existing remote client in `lib.rs` is untouched; these commands are only
//! used by the local chat activity.
use anyhow::{bail, Context, Result};
use caius_config::{ProviderCfg, ProviderKind};
use caius_protocol::ClientMsg;
use caius_provider::ModelProvider;
use serde_json::{json, Value};
use std::sync::Arc;

use super::NativeState;

async fn daemon(state: &Arc<NativeState>) -> Result<Arc<caiusd::Daemon>> {
    let mut slot = state.local.lock().await;
    if let Some(existing) = slot.as_ref() {
        return Ok(existing.clone());
    }
    let files_dir = state.inner.lock().await.files_dir.clone();
    let paths = caius_config::Paths::under(&files_dir.join("local"));
    let keys = state.local_keys.clone();
    let factory = caiusd::provider_factory_with_keys(
        paths.clone(),
        Some(Arc::new(move |reference: &str| keys.lock().unwrap_or_else(|e| e.into_inner()).get(reference).cloned())),
    );
    let daemon = caiusd::Daemon::new(paths, Some(factory), None)?;
    let mut events = daemon.engine.subscribe();
    *slot = Some(daemon.clone());
    drop(slot);

    // Replay is available through `history`; this receiver forwards new events
    // to the activity without requiring a localhost server on the tablet.
    state.spawn(move |state| async move {
        loop {
            match events.recv().await {
                Ok(event) => state.emit(json!({
                    "kind": "local_event",
                    "message": {
                        "session": event.session,
                        "seq": event.seq,
                        "event": event.event,
                    }
                })),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(daemon)
}

async fn configure(state: &Arc<NativeState>, value: &Value) -> Result<Value> {
    let name = value.get("name").and_then(Value::as_str).context("provider name is required")?;
    if name.is_empty() || name.contains('/') {
        bail!("use a non-empty provider name without '/'");
    }
    let kind: ProviderKind = serde_json::from_value(value.get("kind").cloned().unwrap_or(Value::Null))
        .context("kind must be openai_compatible, anthropic, ollama or omniroute")?;
    let base_url = value.get("base_url").and_then(Value::as_str).context("API base URL is required")?;
    let key = value.get("key").and_then(Value::as_str).filter(|k| !k.is_empty()).map(str::to_string);
    let model = value.get("model").and_then(Value::as_str).context("model is required")?;
    if model.is_empty() {
        bail!("model is required");
    }
    let daemon = daemon(state).await?;
    let paths = daemon.engine.paths.clone();
    let reference = format!("android:{name}");
    let cfg = ProviderCfg {
        kind,
        base_url: base_url.trim_end_matches('/').to_string(),
        api_key_ref: key.as_ref().map(|_| reference.clone()),
        context_window: None,
        max_output: None,
    };
    // Build once before saving so a malformed URL is rejected without leaving
    // a broken provider behind. The key is passed only to this in-memory value.
    caius_provider::build(name, &cfg, key.clone())?;
    caius_config::save_provider(&paths, name, &cfg, model)?;
    {
        let mut keys = state.local_keys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = key {
            keys.insert(reference.clone(), key);
        } else {
            keys.remove(&reference);
        }
    }
    caius_config::set_default_model(&paths, name, model)?;
    Ok(json!({"saved": name, "model": model, "keystore_reference": reference}))
}

async fn models(state: &Arc<NativeState>, value: &Value) -> Result<Value> {
    let name = value.get("name").and_then(Value::as_str).context("provider name is required")?;
    let daemon = daemon(state).await?;
    let config = daemon.engine.config(None)?.config;
    let provider = config.providers.get(name).context("provider is not configured")?;
    let key = provider
        .api_key_ref
        .as_deref()
        .and_then(|reference| state.local_keys.lock().unwrap_or_else(|e| e.into_inner()).get(reference).cloned());
    let provider = caius_provider::build(name, provider, key)?;
    let models = provider.list_models().await?;
    Ok(json!({"models": models}))
}

async fn select_model(state: &Arc<NativeState>, value: &Value) -> Result<Value> {
    let name = value.get("name").and_then(Value::as_str).context("provider name is required")?;
    let model = value.get("model").and_then(Value::as_str).context("model is required")?;
    let daemon = daemon(state).await?;
    let message: ClientMsg = serde_json::from_value(json!({
        "type": "provider_use_model", "name": name, "model": model,
    }))?;
    daemon.handle_local(message).await?;
    if let Some(session) = value.get("session").and_then(Value::as_str) {
        let message: ClientMsg = serde_json::from_value(json!({
            "type": "set_model", "session": session, "provider": name, "model": model,
        }))?;
        daemon.handle_local(message).await?;
    }
    Ok(json!({"provider": name, "model": model}))
}

async fn create_session(state: &Arc<NativeState>, value: &Value) -> Result<Value> {
    let daemon = daemon(state).await?;
    let mode = value.get("mode").and_then(Value::as_str).unwrap_or("chat");
    let cwd = value.get("cwd").and_then(Value::as_str);
    let message: ClientMsg = serde_json::from_value(json!({
        "type": "create_session", "project": Value::Null, "mode": mode,
        "cwd": cwd, "incognito": false,
    }))?;
    let created = daemon.handle_local(message).await?;
    let session = created.get("id").and_then(Value::as_str).context("Caius did not return a session id")?;
    if let (Some(provider), Some(model)) =
        (value.get("provider").and_then(Value::as_str), value.get("model").and_then(Value::as_str))
    {
        let message: ClientMsg = serde_json::from_value(json!({
            "type": "set_model", "session": session, "provider": provider, "model": model,
        }))?;
        daemon.handle_local(message).await?;
    }
    Ok(created)
}

async fn history(state: &Arc<NativeState>, value: &Value) -> Result<Value> {
    let session = value.get("session").and_then(Value::as_str).context("session is required")?;
    let since = value.get("since").and_then(Value::as_i64).unwrap_or(0);
    let daemon = daemon(state).await?;
    let events = daemon
        .engine
        .subscribe_from(session, since)?
        .into_iter()
        .map(|event| json!({"session": event.session, "seq": event.seq, "event": event.event}))
        .collect::<Vec<_>>();
    Ok(json!({"events": events}))
}

/// The app keeps the key in Android Keystore and hands it over in memory after each start.
const COMPOSIO: &str = "android:composio";

fn keys(state: &NativeState) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, String>> {
    state.local_keys.lock().unwrap_or_else(|e| e.into_inner())
}

/// Composio requests go from the phone straight to Composio, with the phone's own key.
/// `None`: the message is about something else.
async fn composio(state: &Arc<NativeState>, message: &ClientMsg) -> Option<Result<Value>> {
    match message {
        ClientMsg::ComposioStatus => Some(Ok(json!({"has_key": keys(state).contains_key(COMPOSIO)}))),
        ClientMsg::ComposioKey { key: None } => {
            keys(state).remove(COMPOSIO);
            Some(Ok(json!({"has_key": false})))
        }
        ClientMsg::ComposioKey { key: Some(key) } => Some(
            async {
                caius_composio::Api(caius_composio::Native::new(key.clone())?).check().await?;
                keys(state).insert(COMPOSIO.into(), key.trim().to_string());
                Ok(json!({"has_key": true}))
            }
            .await,
        ),
        _ => {
            let key = keys(state).get(COMPOSIO).cloned().unwrap_or_default();
            match caius_composio::Native::new(key) {
                Ok(http) => caius_composio::Api(http).dispatch(message).await.map(|r| r.map_err(Into::into)),
                Err(e) => Some(Err(e.into())),
            }
        }
    }
}

async fn command(state: &Arc<NativeState>, raw: &str) -> Result<Value> {
    let value: Value = serde_json::from_str(raw).context("invalid local Caius command")?;
    let action = value.get("action").and_then(Value::as_str);
    let Some(action) = action else {
        let message: ClientMsg = serde_json::from_value(value).context("invalid Caius protocol message")?;
        let app = raw.contains("\"composio_");
        if let Some(r) = if app { composio(state, &message).await } else { None } {
            return r;
        }
        return daemon(state).await?.handle_local(message).await;
    };
    match action {
        // A key that was checked when it was entered. Being offline now must not lose it.
        "composio_restore" => {
            let key = value.get("key").and_then(Value::as_str).context("the key is missing")?;
            keys(state).insert(COMPOSIO.into(), key.to_string());
            Ok(json!({}))
        }
        "configure" => configure(state, &value).await,
        "models" => models(state, &value).await,
        "select_model" => select_model(state, &value).await,
        "create_session" => create_session(state, &value).await,
        "history" => history(state, &value).await,
        _ => bail!("unknown local Caius action: {action}"),
    }
}

pub(super) async fn local_ask(state: Arc<NativeState>, request: String, raw: String) {
    let result = command(&state, &raw).await;
    match result {
        Ok(data) => state.emit(json!({"kind": "reply", "request": request, "ok": true, "data": data})),
        Err(error) => state.emit(json!({
            "kind": "reply",
            "request": request,
            "ok": false,
            "error": format!("{error:#}"),
        })),
    }
}
