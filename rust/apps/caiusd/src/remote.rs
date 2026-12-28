//! Accepts paired devices and handles pairing.
use crate::client::{Peer, serve_client};
use crate::{Daemon, lock};
use anyhow::{Context, Result, bail};
use caius_protocol::{Scope, ServerMsg};
use caius_remote::{INVITE_TTL, Incoming, Invite, accept, bind, check_code, new_key, open, same_secret};
use caius_types::{Id, new_id};
use futures::StreamExt;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::oneshot;

pub(crate) struct Pending {
    secret: Option<String>,
    scopes: Vec<Scope>,
    until: Instant,
    confirm: Option<oneshot::Sender<bool>>,
}

impl Daemon {
    pub(crate) async fn start_remote(self: &Arc<Self>, relay: &str) -> Result<()> {
        let f = self.engine.paths.data.join("node.key");
        let key: [u8; 32] = match std::fs::read(&f) {
            Ok(b) => b.try_into().ok().context("node.key is damaged; delete it and pair devices again")?,
            Err(_) => {
                let k = new_key();
                caius_config::write_private(&f, &k)?;
                k
            }
        };
        let ep = bind(&key, relay).await?;
        if relay != "disabled" {
            // Give relay discovery a moment, so invites work from outside the local network.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), ep.online()).await;
        }
        tracing::info!("remote access is on as {}", ep.id());
        *lock(&self.remote) = Some(ep.clone());
        let me = self.clone();
        tokio::spawn(async move {
            while let Ok(inc) = accept(&ep).await {
                let (me, host) = (me.clone(), ep.id().to_string());
                tokio::spawn(async move {
                    if let Err(e) = me.incoming(inc, &host).await {
                        tracing::warn!("remote connection ended: {e:#}");
                    }
                });
            }
        });
        Ok(())
    }

    async fn incoming(self: Arc<Self>, inc: caius_remote::RemoteIncoming, host: &str) -> Result<()> {
        let store = &self.engine.store;
        match open(inc, |k| matches!(store.active_device(k), Ok(Some(_)))).await? {
            None => Ok(()),
            Some(Incoming::Pair { secret, name, key, reply }) => {
                let found = {
                    let mut m = lock(&self.invites);
                    m.retain(|_, p| p.until > Instant::now());
                    // Taking the secret makes it single use, even if the user then says no (REM-01).
                    m.iter_mut().find(|(_, p)| p.secret.as_ref().is_some_and(|s| same_secret(s, &secret))).map(
                        |(id, p)| {
                            let (tx, rx) = oneshot::channel();
                            p.secret = None;
                            p.confirm = Some(tx);
                            (id.clone(), p.scopes.clone(), rx)
                        },
                    )
                };
                let Some((id, scopes, rx)) = found else {
                    reply.send(false, "the code is wrong, used or expired").await;
                    return Ok(());
                };
                let _ = self.notify.send(ServerMsg::PairingRequest {
                    pairing: id.clone(),
                    device_name: name.clone(),
                    check_code: check_code(host, &key, &secret),
                });
                let yes = matches!(tokio::time::timeout(INVITE_TTL, rx).await, Ok(Ok(true)));
                lock(&self.invites).remove(&id);
                if yes {
                    let s: Vec<String> = scopes
                        .iter()
                        .filter_map(|s| serde_json::to_value(s).ok()?.as_str().map(str::to_string))
                        .collect();
                    store.add_device(&name, &key, &s)?;
                }
                reply.send(yes, if yes { "" } else { "it was not confirmed on the computer" }).await;
                Ok(())
            }
            Some(Incoming::Session { key, conn, reader, mut writer }) => {
                let dev = store.active_device(&key)?.context("device was just revoked")?;
                lock(&self.conns).entry(key.clone()).or_default().push(conn.clone());
                // A revoke between the check and the line above must still win.
                if store.active_device(&key)?.is_none() {
                    conn.close(1u32.into(), b"revoked");
                }
                let (out, mut rx) = tokio::sync::mpsc::channel::<String>(256);
                let w = tokio::spawn(async move {
                    while let Some(m) = rx.recv().await {
                        if writer.write(m.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                });
                let input =
                    futures::stream::unfold(
                        reader,
                        |mut r| async move { r.read().await.ok().flatten().map(|m| (m, r)) },
                    );
                serve_client(self.clone(), input.boxed(), out, Peer::Remote(Arc::new(dev))).await;
                w.abort();
                if let Some(v) = lock(&self.conns).get_mut(&key) {
                    v.retain(|c| c.stable_id() != conn.stable_id());
                }
                Ok(())
            }
        }
    }

    pub(crate) async fn pair_start(self: &Arc<Self>, scopes: Vec<Scope>) -> Result<Value> {
        if scopes.contains(&Scope::Admin) {
            bail!("the `admin` right is never given to remote devices");
        }
        let have = lock(&self.remote).clone();
        let ep = match have {
            Some(e) => e,
            None => {
                let relay = self.engine.config(None)?.config.remote.relay;
                self.start_remote(&relay).await?;
                lock(&self.remote).clone().context("remote access did not start")?
            }
        };
        let inv = Invite::new(&ep);
        let id: Id = new_id();
        lock(&self.invites).insert(
            id.clone(),
            Pending { secret: Some(inv.secret.clone()), scopes, until: Instant::now() + INVITE_TTL, confirm: None },
        );
        Ok(json!({"pairing": id, "code": inv.encode()?, "qr": inv.qr()?, "expires_s": INVITE_TTL.as_secs()}))
    }

    pub(crate) fn pair_confirm(&self, id: &str, yes: bool) -> Result<Value> {
        let tx = lock(&self.invites)
            .get_mut(id)
            .and_then(|p| p.confirm.take())
            .context("no device is waiting for this pairing")?;
        let _ = tx.send(yes);
        Ok(json!({"paired": yes}))
    }

    pub(crate) fn revoke(&self, id: &str) -> Result<Value> {
        let d = self
            .engine
            .store
            .devices()?
            .into_iter()
            .find(|d| d.id == id || d.id.starts_with(id) && id.len() >= 6)
            .context("no such device")?;
        self.engine.store.revoke_device(&d.id)?;
        for c in lock(&self.conns).remove(&d.public_key).unwrap_or_default() {
            c.close(1u32.into(), b"revoked");
        }
        Ok(json!({"revoked": d.name}))
    }
}
