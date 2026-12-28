//! Desktop shell. It passes messages between the interface and the daemon and holds no state,
//! so closing the window never stops a task (ARC-02).
#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use caius_client::{Client, Events};
use caius_config::Paths;
use caius_protocol::ClientMsg;
use std::time::Duration;
use tauri::http::{Response, header};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::watch;

/// The current connection, or `None` while reconnecting.
struct Link(watch::Receiver<Option<Client>>);

async fn client(app: &AppHandle) -> Result<Client, String> {
    let mut rx = app.state::<Link>().0.clone();
    let c = tokio::time::timeout(Duration::from_secs(12), rx.wait_for(Option::is_some))
        .await
        .map_err(|_| "Caius is not running and could not be started. Run `caius doctor` in a terminal to see why.")?;
    c.map_err(|e| e.to_string())?.clone().ok_or_else(|| "not connected".into())
}

/// The only command that reaches the daemon. Messages are typed, so nothing but the Caius protocol gets through.
#[tauri::command]
async fn ask(app: AppHandle, msg: String) -> Result<String, String> {
    let m: ClientMsg = serde_json::from_str(&msg).map_err(|e| e.to_string())?;
    let v = client(&app).await?.ask(m).await.map_err(|e| format!("{e:#}"))?;
    Ok(v.to_string())
}

/// Open a page in the user's browser. Only https, so nothing local can be started this way.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("only https pages can be opened".into());
    }
    open::that_detached(url).map_err(|e| format!("no browser could be opened: {e}"))
}

/// Come back to the front after a sign-in in the browser.
#[tauri::command]
fn focus(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Keep a connection open and forward every message to the interface.
async fn link(app: AppHandle, tx: watch::Sender<Option<Client>>) {
    loop {
        let r: anyhow::Result<(Client, Events)> = match Paths::detect() {
            Ok(p) => Client::local(&p, true).await,
            Err(e) => Err(e.into()),
        };
        if let Ok((c, mut ev)) = r {
            tx.send_replace(Some(c));
            let _ = app.emit("caius", "online");
            while let Some(m) = ev.recv().await {
                if let Ok(s) = serde_json::to_string(&m) {
                    let _ = app.emit("caius", s);
                }
            }
            tx.send_replace(None);
        }
        let _ = app.emit("caius", "offline");
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Serve one artifact with a policy that blocks all network access and isolates its scripts.
async fn artifact(app: AppHandle, id: String) -> Response<Vec<u8>> {
    let r = match client(&app).await {
        Ok(c) => c.ask(ClientMsg::Artifact { id }).await.map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    let (kind, body) = match &r {
        Ok(v) => (v["kind"].as_str().unwrap_or(""), v["body"].as_str().unwrap_or("").to_string()),
        Err(e) => ("error", e.clone()),
    };
    let mime = match kind {
        "html" => "text/html; charset=utf-8",
        "svg" => "image/svg+xml",
        _ => "text/plain; charset=utf-8",
    };
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; sandbox allow-scripts")
        .body(body.into_bytes())
        .unwrap_or_default()
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    match args.next().and_then(|a| a.into_string().ok()).as_deref() {
        Some("__sandbox") => std::process::exit(caius_sandbox::helper_main(args)),
        // The app starts its own daemon when none is running (ARC-07).
        Some("serve") => {
            if let Err(e) = caiusd::run() {
                eprintln!("caius: {e:#}");
                std::process::exit(1);
            }
            return;
        }
        _ => {}
    }
    let r = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ask, open_url, focus])
        .register_asynchronous_uri_scheme_protocol("artifact", |ctx, req, out| {
            let app = ctx.app_handle().clone();
            let id = req.uri().path().trim_start_matches('/').to_string();
            tauri::async_runtime::spawn(async move { out.respond(artifact(app, id).await) });
        })
        .setup(|app| {
            let (tx, rx) = watch::channel(None);
            app.manage(Link(rx));
            tauri::async_runtime::spawn(link(app.handle().clone(), tx));
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(e) = r {
        eprintln!("caius: the window could not open: {e}");
        std::process::exit(1);
    }
}
