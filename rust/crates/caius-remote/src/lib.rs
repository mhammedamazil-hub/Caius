//! Device pairing and the encrypted iroh transport. No TCP port is ever opened (ARC-05).
#![forbid(unsafe_code)]

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::endpoint::{Connection, RecvStream, RelayMode, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, SecretKey};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const PAIR: &[u8] = b"caius/pair/1";
const SESSION: &[u8] = b"caius/session/1";
/// A pairing secret lives this long (REM-01).
pub const INVITE_TTL: Duration = Duration::from_secs(300);
const PREFIX: &str = "caius-pair:";

/// What the QR code holds: how to reach the computer, and a one-time secret.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invite {
    pub addr: EndpointAddr,
    pub secret: String,
}

impl Invite {
    pub fn new(ep: &Endpoint) -> Invite {
        let b: [u8; 32] = rand::random();
        Invite { addr: ep.addr(), secret: URL_SAFE_NO_PAD.encode(b) }
    }
    pub fn encode(&self) -> Result<String> {
        Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(self)?)))
    }
    pub fn decode(s: &str) -> Result<Invite> {
        let b = s.trim().strip_prefix(PREFIX).context("this is not a Caius pairing code")?;
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(b)?).context("the pairing code is damaged")
    }
    /// QR code made of Unicode blocks for a terminal.
    pub fn qr(&self) -> Result<String> {
        let c = qrcode::QrCode::with_error_correction_level(self.encode()?, qrcode::EcLevel::L)
            .map_err(|e| anyhow::anyhow!("QR code: {e}"))?;
        Ok(c.render::<qrcode::render::unicode::Dense1x2>().build())
    }
}

/// Six digits both sides show. They match only if both see the same keys and secret.
pub fn check_code(host: &str, device: &str, secret: &str) -> String {
    let h = blake3::derive_key("caius pairing check code v1", format!("{host}\0{device}\0{secret}").as_bytes());
    let n = u64::from_le_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]]) % 1_000_000;
    format!("{n:06}")
}

/// Compare secrets without leaking how much matched.
pub fn same_secret(a: &str, b: &str) -> bool {
    blake3::hash(a.as_bytes()) == blake3::hash(b.as_bytes())
}

/// `relay`: `default` uses the public relays, `disabled` allows direct paths only, otherwise a relay URL.
pub async fn bind(key: &[u8; 32], relay: &str) -> Result<Endpoint> {
    let b = match relay {
        "default" => Endpoint::builder(presets::N0),
        "disabled" => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled),
        url => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::custom([url.parse().context("the relay setting is not a valid URL")?])),
    };
    b.secret_key(SecretKey::from_bytes(key))
        .alpns(vec![PAIR.to_vec(), SESSION.to_vec()])
        .bind()
        .await
        .context("cannot open the remote endpoint")
}

pub fn new_key() -> [u8; 32] {
    rand::random()
}

/// Length-prefixed messages.
pub struct Reader(RecvStream);
pub struct Writer(SendStream);

impl Reader {
    /// `None` when the other side closed the stream.
    pub async fn read(&mut self) -> Result<Option<Vec<u8>>> {
        let mut len = [0u8; 4];
        if self.0.read_exact(&mut len).await.is_err() {
            return Ok(None);
        }
        let n = u32::from_be_bytes(len) as usize;
        if n > caius_protocol::MAX_MESSAGE {
            bail!("message of {n} bytes is over the limit");
        }
        let mut b = vec![0; n];
        self.0.read_exact(&mut b).await?;
        Ok(Some(b))
    }
}
impl Writer {
    pub async fn write(&mut self, b: &[u8]) -> Result<()> {
        self.0.write_all(&u32::try_from(b.len())?.to_be_bytes()).await?;
        self.0.write_all(b).await?;
        Ok(())
    }
    /// Finish and wait until the other side has everything.
    pub async fn finish(mut self) {
        let _ = self.0.finish();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.0.stopped()).await;
    }
}

#[derive(Serialize, Deserialize)]
struct PairHello {
    secret: String,
    name: String,
}
#[derive(Serialize, Deserialize)]
struct PairReply {
    ok: bool,
    message: String,
}

pub enum Incoming {
    Pair { secret: String, name: String, key: String, reply: PairAnswer },
    Session { key: String, conn: Connection, reader: Reader, writer: Writer },
}

pub struct PairAnswer {
    w: Writer,
}
impl PairAnswer {
    pub async fn send(mut self, ok: bool, message: &str) {
        if let Ok(b) = serde_json::to_vec(&PairReply { ok, message: message.into() }) {
            let _ = self.w.write(&b).await;
            self.w.finish().await;
        }
    }
}

/// Wait for the next connection attempt. `allowed` is asked before any session data is read (REM-03).
/// `Ok(None)` means one attempt was refused or failed; `Err` means the endpoint is closed.
pub async fn accept(ep: &Endpoint) -> Result<iroh::endpoint::Incoming> {
    ep.accept().await.context("remote endpoint closed")
}

pub async fn open(inc: iroh::endpoint::Incoming, allowed: impl Fn(&str) -> bool) -> Result<Option<Incoming>> {
    let conn = inc.await?;
    let key = conn.remote_id().to_string();
    let pairing = conn.alpn() == PAIR;
    if !pairing && !allowed(&key) {
        conn.close(1u32.into(), b"this device is not paired");
        return Ok(None);
    }
    let (s, r) = tokio::time::timeout(Duration::from_secs(15), conn.accept_bi()).await??;
    let (writer, mut reader) = (Writer(s), Reader(r));
    if !pairing {
        return Ok(Some(Incoming::Session { key, conn, reader, writer }));
    }
    let raw = tokio::time::timeout(Duration::from_secs(15), reader.read()).await??.context("empty pairing request")?;
    let h: PairHello = serde_json::from_slice(&raw)?;
    let name: String = h.name.chars().filter(|c| !c.is_control()).take(60).collect();
    Ok(Some(Incoming::Pair { secret: h.secret, name, key, reply: PairAnswer { w: writer } }))
}

/// Device side of pairing. `show` receives the check code while the computer waits for a yes.
pub async fn pair(ep: &Endpoint, invite: &Invite, name: &str, show: impl Fn(&str)) -> Result<()> {
    let conn = ep.connect(invite.addr.clone(), PAIR).await.context("cannot reach the computer")?;
    let (s, r) = conn.open_bi().await?;
    let (mut w, mut r) = (Writer(s), Reader(r));
    w.write(&serde_json::to_vec(&PairHello { secret: invite.secret.clone(), name: name.into() })?).await?;
    show(&check_code(&invite.addr.id.to_string(), &ep.id().to_string(), &invite.secret));
    let raw = tokio::time::timeout(INVITE_TTL, r.read())
        .await
        .context("nobody confirmed on the computer")??
        .context("the computer closed the connection")?;
    let rep: PairReply = serde_json::from_slice(&raw)?;
    if !rep.ok {
        bail!("pairing failed: {}", rep.message);
    }
    Ok(())
}

/// Device side: open a session with a paired computer.
pub async fn connect(ep: &Endpoint, addr: EndpointAddr) -> Result<(Connection, Reader, Writer)> {
    let conn = ep.connect(addr, SESSION).await.context("cannot reach the computer")?;
    let (s, r) = conn.open_bi().await?;
    Ok((conn, Reader(r), Writer(s)))
}

/// `direct` or `relayed` (REM-10).
pub fn path_kind(conn: &Connection) -> &'static str {
    if conn.paths().iter().any(|p| p.is_selected() && !p.is_relay()) { "direct" } else { "relayed" }
}

pub use iroh::endpoint::{Connection as RemoteConnection, Incoming as RemoteIncoming};
pub use iroh::{Endpoint as RemoteEndpoint, EndpointAddr as RemoteAddr};

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pair_and_talk_without_relays() {
        let host = bind(&new_key(), "disabled").await.unwrap();
        let phone = bind(&new_key(), "disabled").await.unwrap();
        let inv = Invite::decode(&Invite::new(&host).encode().unwrap()).unwrap();
        assert!(inv.qr().unwrap().lines().count() > 10);
        let (secret, host_id) = (inv.secret.clone(), host.id().to_string());
        let h2 = host.clone();
        let phone_id = phone.id().to_string();
        let server = tokio::spawn(async move {
            // A session before pairing is refused.
            assert!(open(accept(&h2).await.unwrap(), |_| false).await.unwrap().is_none());
            let Some(Incoming::Pair { secret: s, key, reply, name }) =
                open(accept(&h2).await.unwrap(), |_| false).await.unwrap()
            else {
                panic!()
            };
            assert!(same_secret(&s, &secret) && name == "phone");
            let code = check_code(&host_id, &key, &s);
            reply.send(true, "").await;
            let Some(Incoming::Session { mut reader, mut writer, .. }) =
                open(accept(&h2).await.unwrap(), |k| k == phone_id).await.unwrap()
            else {
                panic!()
            };
            let m = reader.read().await.unwrap().unwrap();
            writer.write(&m).await.unwrap();
            writer.finish().await;
            code
        });
        let early = connect(&phone, host.addr()).await;
        if let Ok((_, mut r, mut w)) = early {
            let _ = w.write(b"x").await;
            assert!(r.read().await.unwrap().is_none(), "unpaired device gets nothing");
        }
        let shown = std::sync::Mutex::new(String::new());
        pair(&phone, &inv, "phone", |c| *shown.lock().unwrap() = c.into()).await.unwrap();
        let (_c, mut r, mut w) = connect(&phone, host.addr()).await.unwrap();
        w.write(b"hello").await.unwrap();
        assert_eq!(r.read().await.unwrap().unwrap(), b"hello");
        assert_eq!(server.await.unwrap(), *shown.lock().unwrap());
    }
}
