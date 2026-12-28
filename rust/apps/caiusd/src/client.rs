//! One connected client, local or remote. Both use the same messages (PRO-01).
use crate::Daemon;
use caius_protocol::{ClientMsg, Envelope, Scope, ServerMsg, decode_client};
use caius_store::Device;
use futures::{StreamExt, future::BoxFuture, stream::BoxStream};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::Sender;

#[derive(Clone)]
pub(crate) enum Peer {
    Local,
    Remote(Arc<Device>),
}

impl Peer {
    pub fn may(&self, m: &ClientMsg) -> bool {
        match self {
            Peer::Local => true,
            Peer::Remote(d) => {
                let has = |s: Scope| d.scopes.iter().any(|x| Scope::parse(x) == Some(s));
                match m.scope() {
                    // Any scope implies looking.
                    Scope::View => !d.scopes.is_empty(),
                    s => has(s),
                }
            }
        }
    }
    pub fn name(&self) -> String {
        match self {
            Peer::Local => "this computer".into(),
            Peer::Remote(d) => format!("device {}", d.name),
        }
    }
}

async fn send(out: &Sender<String>, m: ServerMsg) -> bool {
    match serde_json::to_string(&Envelope::new(m)) {
        Ok(s) => out.send(s).await.is_ok(),
        Err(e) => {
            tracing::error!("cannot encode a message: {e}");
            true
        }
    }
}

/// Boxed, because a request can start remote access, which serves clients again.
pub(crate) fn serve_client(
    d: Arc<Daemon>,
    input: BoxStream<'static, Vec<u8>>,
    out: Sender<String>,
    peer: Peer,
) -> BoxFuture<'static, ()> {
    Box::pin(serve(d, input, out, peer))
}

async fn serve(d: Arc<Daemon>, mut input: BoxStream<'static, Vec<u8>>, out: Sender<String>, peer: Peer) {
    let mut events = d.engine.subscribe();
    let mut notes = d.notify.subscribe();
    let mut subs: HashMap<String, i64> = HashMap::new();
    loop {
        tokio::select! {
            () = d.stop.cancelled() => return,
            m = input.next() => {
                let Some(raw) = m else { return };
                let env = match decode_client(&raw) {
                    Ok(e) => e,
                    Err(e) => {
                        if !send(&out, ServerMsg::Fail { to: String::new(), code: "bad_message".into(), message: e }).await { return }
                        continue;
                    }
                };
                let to = env.id;
                if !peer.may(&env.body) {
                    let message = format!("this device lacks the `{}` right", serde_json::to_string(&env.body.scope()).unwrap_or_default().trim_matches('"'));
                    if !send(&out, ServerMsg::Fail { to, code: "permission_denied".into(), message }).await { return }
                    continue;
                }
                if let ClientMsg::Subscribe { session, since_seq } = env.body {
                    // Handled inline: stored events go out before any live event with a higher number.
                    subs.insert(session.clone(), since_seq);
                    if !catch_up(&d, &out, &session, &mut subs).await { return }
                    if !send(&out, ServerMsg::Reply { to, data: serde_json::json!({"seq": subs.get(&session)}) }).await { return }
                    continue;
                }
                let (d, out, peer) = (d.clone(), out.clone(), peer.clone());
                tokio::spawn(async move {
                    let m = match d.handle(env.body, &peer).await {
                        Ok(data) => ServerMsg::Reply { to, data },
                        Err(e) => ServerMsg::Fail { to, code: "failed".into(), message: format!("{e:#}") },
                    };
                    send(&out, m).await;
                });
            }
            e = events.recv() => match e {
                Ok(e) => {
                    if let Some(last) = subs.get_mut(&e.session) && e.seq > *last {
                        *last = e.seq;
                        if !send(&out, ServerMsg::Event { session: e.session, seq: e.seq, event: e.event }).await { return }
                    }
                }
                // This client was too slow for the live channel; the store has everything (PRO-04).
                Err(RecvError::Lagged(_)) => {
                    for s in subs.keys().cloned().collect::<Vec<_>>() {
                        if !catch_up(&d, &out, &s, &mut subs).await { return }
                    }
                }
                Err(RecvError::Closed) => return,
            },
            n = notes.recv() => {
                if let (Ok(n), Peer::Local) = (n, &peer) && !send(&out, n).await { return }
            }
        }
    }
}

async fn catch_up(d: &Daemon, out: &Sender<String>, session: &str, subs: &mut HashMap<String, i64>) -> bool {
    let since = subs.get(session).copied().unwrap_or(0);
    let Ok(ev) = d.engine.subscribe_from(session, since) else { return true };
    for e in ev {
        subs.insert(session.into(), e.seq);
        if !send(out, ServerMsg::Event { session: e.session, seq: e.seq, event: e.event }).await {
            return false;
        }
    }
    true
}
