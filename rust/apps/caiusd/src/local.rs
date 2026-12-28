//! Loopback WebSocket for local clients.
use crate::client::{Peer, serve_client};
use crate::{Daemon, EndpointInfo};
use anyhow::Result;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use futures::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio::net::TcpListener;

pub(crate) const CALLBACK: &str = "/composio/callback";

/// The page a browser shows after a sign-in. It needs no token because it reveals and changes
/// nothing: Caius learns the result by asking Composio, never from this address.
async fn signed_in(State(app): State<Arc<App>>, req: Request) -> Response {
    let host = req.headers().get("host").and_then(|h| h.to_str().ok());
    if host != Some(&format!("127.0.0.1:{}", app.info.port)) {
        return (StatusCode::FORBIDDEN, "wrong host").into_response();
    }
    let ok = req.uri().query().is_some_and(|q| q.split('&').any(|p| p == "status=success"));
    let (title, text) = if ok {
        ("Signed in", "Go back to Caius. It is checking the connection with Composio.")
    } else {
        ("Not connected", "The sign-in did not finish. Go back to Caius to see why or to try again.")
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>{title}</title><style>body{{font:16px system-ui;display:grid;place-content:center;height:100vh;margin:0;text-align:center;color-scheme:light dark}}</style><h1>{title}</h1><p>{text}</p><p>You can close this tab.</p>"
    );
    let headers = [
        ("content-type", "text/html; charset=utf-8"),
        ("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'"),
        ("referrer-policy", "no-referrer"),
    ];
    (headers, page).into_response()
}

struct App {
    daemon: Arc<Daemon>,
    info: EndpointInfo,
}

/// Browsers always send `Origin` on WebSockets and cannot set our token header. A wrong `Host`
/// means DNS rebinding. All three are refused before any handler runs (spec 22.1).
fn authorized(h: &HeaderMap, info: &EndpointInfo) -> Result<(), &'static str> {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok());
    if h.contains_key("origin") {
        return Err("web pages may not connect to Caius");
    }
    if get("host") != Some(&format!("127.0.0.1:{}", info.port)) {
        return Err("wrong host");
    }
    match get("authorization").and_then(|a| a.strip_prefix("Bearer ")) {
        Some(t) if caius_remote::same_secret(t, &info.token) => Ok(()),
        _ => Err("missing or wrong token"),
    }
}

async fn guard(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    match authorized(req.headers(), &app.info) {
        Ok(()) => next.run(req).await,
        Err(e) => (StatusCode::FORBIDDEN, e).into_response(),
    }
}

async fn ws(State(app): State<Arc<App>>, up: WebSocketUpgrade) -> Response {
    up.max_message_size(caius_protocol::MAX_MESSAGE).on_upgrade(move |s| handle(app, s))
}

async fn handle(app: Arc<App>, s: WebSocket) {
    let (mut tx, rx) = s.split();
    let (out, mut out_rx) = tokio::sync::mpsc::channel::<String>(256);
    let writer = tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if tx.send(Message::Text(m.into())).await.is_err() {
                break;
            }
        }
    });
    let input = rx.filter_map(|m| async {
        match m {
            Ok(Message::Text(t)) => Some(t.as_bytes().to_vec()),
            Ok(Message::Binary(b)) => Some(b.to_vec()),
            _ => None,
        }
    });
    serve_client(app.daemon.clone(), input.boxed(), out, Peer::Local).await;
    writer.abort();
}

pub(crate) async fn serve(daemon: Arc<Daemon>, l: TcpListener, info: EndpointInfo) -> Result<()> {
    let stop = daemon.stop.clone();
    let app = Arc::new(App { daemon, info });
    let r = axum::Router::new()
        .route("/ws", any(ws))
        .layer(axum::middleware::from_fn_with_state(app.clone(), guard))
        // Added after the guard, so a browser can reach it.
        .route(CALLBACK, axum::routing::get(signed_in))
        .with_state(app);
    let server = axum::serve(l, r);
    // Open sockets do not delay shutdown.
    tokio::select! { r = server.into_future() => r?, () = stop.cancelled() => {} }
    Ok(())
}

use std::future::IntoFuture;
