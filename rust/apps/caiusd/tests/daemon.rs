//! End-to-end tests over the real local socket and the real encrypted transport.
use caius_config::Paths;
use caius_protocol::{ClientMsg, Decision, Envelope, Scope, ServerEvent, ServerMsg};
use caius_provider::ModelProvider;
use caius_testkit::{FakeProvider, Step};
use caius_types::*;
use caiusd::{Daemon, EndpointInfo};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::{Message as Ws, client::IntoClientRequest};

type Sock = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Env {
    home: tempfile::TempDir,
    d: Arc<Daemon>,
    info: EndpointInfo,
}

async fn start(steps: Vec<Step>) -> Env {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::under(home.path());
    paths.ensure().unwrap();
    std::fs::write(paths.config_file(), "[model]\nprovider='fake'\nmodel='m'\n[remote]\nrelay='disabled'\n").unwrap();
    let f = Arc::new(FakeProvider::new(steps));
    let d = Daemon::new(paths.clone(), Some(Arc::new(move |_| Ok(f.clone() as Arc<dyn ModelProvider>))), None).unwrap();
    let d2 = d.clone();
    tokio::spawn(async move { d2.serve().await.unwrap() });
    for _ in 0..200 {
        if let Ok(b) = std::fs::read(paths.endpoint_file()) {
            return Env { home, d, info: serde_json::from_slice(&b).unwrap() };
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("daemon did not start");
}

async fn dial(
    i: &EndpointInfo,
    headers: &[(&'static str, String)],
) -> Result<Sock, tokio_tungstenite::tungstenite::Error> {
    let mut r = format!("ws://127.0.0.1:{}/ws", i.port).into_client_request().unwrap();
    for (k, v) in headers {
        r.headers_mut().insert(*k, v.parse().unwrap());
    }
    tokio_tungstenite::connect_async(r).await.map(|x| x.0)
}
async fn sock(i: &EndpointInfo) -> Sock {
    dial(i, &[("authorization", format!("Bearer {}", i.token))]).await.unwrap()
}
async fn recv(s: &mut Sock) -> ServerMsg {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(20), s.next()).await.unwrap().unwrap().unwrap();
        if let Ws::Text(t) = m {
            return serde_json::from_str::<Envelope<ServerMsg>>(&t).unwrap().body;
        }
    }
}
async fn ask(s: &mut Sock, m: ClientMsg) -> Result<Value, String> {
    let e = Envelope::new(m);
    s.send(Ws::Text(serde_json::to_string(&e).unwrap().into())).await.unwrap();
    loop {
        match recv(s).await {
            ServerMsg::Reply { to, data } if to == e.id => return Ok(data),
            ServerMsg::Fail { to, message, .. } if to == e.id => return Err(message),
            _ => {}
        }
    }
}
fn say(session: &str, t: &str) -> ClientMsg {
    ClientMsg::SendMessage {
        session: session.into(),
        content: vec![Block::Text { text: t.into() }],
        plan_only: false,
        non_interactive: false,
        no_web: false,
    }
}

#[tokio::test]
async fn local_socket_refuses_web_pages_and_strangers() {
    let e = start(vec![]).await;
    let tok = ("authorization", format!("Bearer {}", e.info.token));
    assert!(dial(&e.info, &[]).await.is_err(), "no token");
    assert!(dial(&e.info, &[("authorization", "Bearer nope".into())]).await.is_err());
    assert!(dial(&e.info, &[tok.clone(), ("origin", "http://evil.invalid".into())]).await.is_err());
    assert!(dial(&e.info, &[tok.clone(), ("host", "evil.invalid".into())]).await.is_err(), "DNS rebinding");
    assert!(dial(&e.info, &[tok]).await.is_ok());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(Paths::under(e.home.path()).endpoint_file()).unwrap().permissions().mode();
        assert_eq!(m & 0o077, 0, "only the user can read the token");
    }
}

#[tokio::test]
async fn run_survives_client_and_replays_everything() {
    let e = start(vec![Step::Say("one two three four")]).await;
    let mut a = sock(&e.info).await;
    let s = ask(&mut a, ClientMsg::CreateSession { project: None, mode: Mode::Chat, cwd: None, incognito: false })
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    ask(&mut a, say(&id, "hi")).await.unwrap();
    drop(a); // ARC-02: closing the interface does not stop the run.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let mut b = sock(&e.info).await;
    let env = Envelope::new(ClientMsg::Subscribe { session: id, since_seq: 2 });
    b.send(Ws::Text(serde_json::to_string(&env).unwrap().into())).await.unwrap();
    let (mut want, mut text) = (3, String::new());
    loop {
        if let ServerMsg::Event { seq, event, .. } = recv(&mut b).await {
            assert_eq!(seq, want, "no gap and no repeat");
            want += 1;
            match event {
                ServerEvent::TextDelta { text: t, .. } => text.push_str(&t),
                ServerEvent::RunFinished { .. } => break,
                _ => {}
            }
        }
    }
    assert_eq!(text, "one two three four");
}

#[tokio::test]
async fn bad_messages_get_readable_errors() {
    let e = start(vec![]).await;
    let mut s = sock(&e.info).await;
    s.send(Ws::Text(r#"{"v":2,"id":"a","body":{"type":"status"}}"#.into())).await.unwrap();
    assert!(
        matches!(recv(&mut s).await, ServerMsg::Fail { message, .. } if message.contains("version 2 is not supported"))
    );
    let st = ask(&mut s, ClientMsg::Status).await.unwrap();
    assert!(st["sandbox"]["detail"].is_string());
}

/// A device pairs, approves a command, is limited by its scopes, and loses access when revoked.
#[tokio::test]
async fn remote_device_full_story() {
    let e =
        start(vec![Step::Call("run_command", json!({"command":"touch made","reason":"r"})), Step::Say("done")]).await;
    let dir = tempfile::tempdir().unwrap();
    let mut pc = sock(&e.info).await;
    let s = ask(
        &mut pc,
        ClientMsg::CreateSession {
            project: None,
            mode: Mode::Code,
            cwd: Some(dir.path().to_string_lossy().into()),
            incognito: false,
        },
    )
    .await
    .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    assert!(ask(&mut pc, ClientMsg::DevicePair { scopes: vec![Scope::Admin] }).await.is_err());
    let p = ask(&mut pc, ClientMsg::DevicePair { scopes: vec![Scope::Approve, Scope::Run] }).await.unwrap();
    let inv = caius_remote::Invite::decode(p["code"].as_str().unwrap()).unwrap();

    let phone = caius_remote::bind(&caius_remote::new_key(), "disabled").await.unwrap();
    let (ph2, inv2) = (phone.clone(), inv.clone());
    let pairing = tokio::spawn(async move {
        let code = std::sync::Mutex::new(String::new());
        caius_remote::pair(&ph2, &inv2, "my phone", |c| *code.lock().unwrap() = c.into()).await.unwrap();
        code.into_inner().unwrap()
    });
    let shown = loop {
        if let ServerMsg::PairingRequest { pairing, check_code, device_name } = recv(&mut pc).await {
            assert_eq!(device_name, "my phone");
            ask(&mut pc, ClientMsg::DeviceConfirm { pairing, accept: true }).await.unwrap();
            break check_code;
        }
    };
    assert_eq!(pairing.await.unwrap(), shown);
    assert!(caius_remote::pair(&phone, &inv, "again", |_| ()).await.is_err(), "codes work once");

    let (conn, mut r, mut w) = caius_remote::connect(&phone, inv.addr.clone()).await.unwrap();
    let put = |m: ClientMsg| serde_json::to_vec(&Envelope::new(m)).unwrap();
    w.write(&put(ClientMsg::Subscribe { session: id.clone(), since_seq: 0 })).await.unwrap();
    w.write(&put(ClientMsg::SetLevel { session: id.clone(), level: Level::Full, confirm: "I understand".into() }))
        .await
        .unwrap();
    w.write(&put(say(&id, "go"))).await.unwrap();
    let (mut denied, mut finished) = (false, false);
    while !finished {
        let raw = tokio::time::timeout(Duration::from_secs(20), r.read()).await.unwrap().unwrap().unwrap();
        match serde_json::from_slice::<Envelope<ServerMsg>>(&raw).unwrap().body {
            ServerMsg::Fail { code, .. } => denied = code == "permission_denied",
            ServerMsg::Event { event: ServerEvent::ApprovalNeeded { approval: a }, .. } => w
                .write(&put(ClientMsg::Approve {
                    approval: a.id,
                    decision: Decision::AllowOnce,
                    note: None,
                    args_hash: a.args_hash,
                }))
                .await
                .unwrap(),
            ServerMsg::Event { event: ServerEvent::ApprovalResolved { by, .. }, .. } => {
                assert_eq!(by, "device my phone")
            }
            ServerMsg::Event { event: ServerEvent::RunFinished { .. }, .. } => finished = true,
            _ => {}
        }
    }
    assert!(denied, "the permission level is never remote");
    assert!(dir.path().join("made").exists());

    let dev = ask(&mut pc, ClientMsg::DeviceList).await.unwrap()[0]["id"].as_str().unwrap().to_string();
    ask(&mut pc, ClientMsg::DeviceRevoke { id: dev }).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), conn.closed()).await.expect("revoke closes the open connection");
    if let Ok((_, mut r, _w)) = caius_remote::connect(&phone, inv.addr).await {
        assert!(!matches!(tokio::time::timeout(Duration::from_secs(5), r.read()).await, Ok(Ok(Some(_)))));
    }
    e.d.stop.cancel();
}

#[tokio::test]
async fn skills_install_switched_off() {
    let e = start(vec![]).await;
    let mut s = sock(&e.info).await;
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("SKILL.md"), "---\nname: tidy\ndescription: Tidies.\n---\nDo it.\n").unwrap();
    let r = ask(&mut s, ClientMsg::SkillAdd { source: d.path().to_string_lossy().into() }).await.unwrap();
    assert_eq!(r["installed"][0]["name"], "tidy");
    let on = |v: &Value| {
        v["skills"].as_array().unwrap().iter().find(|x| x["skill"]["name"] == "tidy").unwrap()["enabled"].clone()
    };
    assert_eq!(on(&ask(&mut s, ClientMsg::SkillList { cwd: None }).await.unwrap()), false);
    ask(&mut s, ClientMsg::SkillEnable { name: "tidy".into(), enabled: true, cwd: None }).await.unwrap();
    assert_eq!(on(&ask(&mut s, ClientMsg::SkillList { cwd: None }).await.unwrap()), true);
    // Changing any file withdraws the approval.
    let f = Paths::under(e.home.path()).config.join("skills/tidy/extra.sh");
    std::fs::write(f, "x").unwrap();
    assert_eq!(on(&ask(&mut s, ClientMsg::SkillList { cwd: None }).await.unwrap()), false);
}

/// The browser returns here after a sign-in. It may read a fixed page and nothing else.
#[tokio::test]
async fn the_sign_in_page_is_open_but_harmless() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let e = start(vec![]).await;
    let get = async |path: &str, host: String| {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", e.info.port)).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    };
    let me = format!("127.0.0.1:{}", e.info.port);
    assert!(get("/composio/callback?status=success&connected_account_id=ca_1", me.clone()).await.contains("Signed in"));
    let bad = get("/composio/callback?status=failed&x=%3Cscript%3E", me.clone()).await;
    assert!(bad.contains("Not connected") && !bad.contains("script"));
    assert!(get("/composio/callback", "evil.invalid".into()).await.starts_with("HTTP/1.1 403"));
    assert!(get("/ws", me).await.starts_with("HTTP/1.1 403"), "the socket still needs the token");

    let mut a = sock(&e.info).await;
    let v = ask(&mut a, ClientMsg::ComposioStatus).await.unwrap();
    assert_eq!(v["has_key"], false);
    assert!(ask(&mut a, ClientMsg::ComposioCategories).await.is_err(), "nothing works without a key");
}

/// From entering a key to the sign-in link, over the real socket, against a mock of Composio.
#[tokio::test]
async fn a_checked_key_opens_a_sign_in_that_returns_to_this_daemon() {
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let s = MockServer::start().await;
    let e = start(vec![]).await;
    e.d.engine.apps.use_mock(&s.uri());
    let key = std::env::var("PATH").unwrap();
    let on = |v: &str, p: &str, body: serde_json::Value| {
        Mock::given(method(v))
            .and(path(format!("/api/v3.1{p}")))
            .and(header("x-api-key", key.trim()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    on("GET", "/toolkits", serde_json::json!({"items": []})).mount(&s).await;
    let config = serde_json::json!({"items": [{"id": "ac_1", "status": "ENABLED", "toolkit": {"slug": "gmail"}}]});
    on("GET", "/auth_configs", config).mount(&s).await;
    let back = format!("http://127.0.0.1:{}/composio/callback", e.info.port);
    Mock::given(method("POST"))
        .and(path("/api/v3.1/connected_accounts/link"))
        .and(body_partial_json(serde_json::json!({"callback_url": back})))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            serde_json::json!({"redirect_url": "https://connect.composio.dev/link/x", "connected_account_id": "ca_1"}),
        ))
        .mount(&s)
        .await;

    let mut a = sock(&e.info).await;
    let set = |k: &str| ClientMsg::ComposioKey { key: Some(k.into()) };
    assert!(ask(&mut a, set("env:CAIUS_NOT_SET")).await.is_err());
    assert_eq!(ask(&mut a, ClientMsg::ComposioStatus).await.unwrap()["has_key"], false, "a bad key is not kept");
    ask(&mut a, set("env:PATH")).await.unwrap();
    assert_eq!(ask(&mut a, ClientMsg::ComposioStatus).await.unwrap()["has_key"], true);
    // A page cannot send the browser somewhere else afterwards: the daemon sets the address.
    let m = ClientMsg::ComposioConnect { slug: "gmail".into(), callback: Some("https://evil.invalid".into()) };
    assert_eq!(ask(&mut a, m).await.unwrap()["account"], "ca_1");
    let saved = std::fs::read_to_string(Paths::under(e.home.path()).config.join("composio.json")).unwrap();
    assert!(saved.contains("env:PATH") && !saved.contains(key.trim()), "only a reference is written");
}

/// What the Projects page and the + menu do, over the real socket.
#[tokio::test]
async fn projects_and_designs_can_be_managed() {
    let e = start(vec![]).await;
    let mut a = sock(&e.info).await;
    let id = |v: serde_json::Value| v["id"].as_str().unwrap().to_string();
    let new = |name: &str| ClientMsg::ProjectCreate { name: name.into(), instructions: "Be brief.".into(), root: None };
    assert!(ask(&mut a, new("  ")).await.is_err(), "a name is needed");
    let project = id(ask(&mut a, new(" Site ")).await.unwrap());
    let file =
        |text: &str| ClientMsg::ProjectAddFile { project: project.clone(), name: "a.txt".into(), text: text.into() };
    assert!(ask(&mut a, file(" \n")).await.is_err(), "an empty file would vanish");
    ask(&mut a, file("hello")).await.unwrap();
    let chat = ClientMsg::CreateSession { project: None, mode: Mode::Chat, cwd: None, incognito: false };
    let session = id(ask(&mut a, chat).await.unwrap());
    ask(&mut a, ClientMsg::SetProject { session: session.clone(), project: Some(project.clone()) }).await.unwrap();
    let missing = ClientMsg::SetProject { session: session.clone(), project: Some("nothing-like-this".into()) };
    assert!(ask(&mut a, missing).await.is_err());

    let rules =
        |id: Option<String>, rules: &str| ClientMsg::DesignSave { id, name: "Acme".into(), rules: rules.into() };
    let design = id(ask(&mut a, rules(None, "Blue.")).await.unwrap());
    ask(&mut a, rules(Some(design.clone()), "Red.")).await.unwrap();
    ask(&mut a, ClientMsg::SetDesign { session: session.clone(), design: Some(design.clone()) }).await.unwrap();
    assert_eq!(ask(&mut a, ClientMsg::DesignList).await.unwrap()[0]["rules"], "Red.");

    let m = ClientMsg::ProjectUpdate { project: project.clone(), name: Some("Web".into()), instructions: None };
    ask(&mut a, m).await.unwrap();
    let v = ask(&mut a, ClientMsg::ProjectGet { project: project.clone() }).await.unwrap();
    assert_eq!((&v["project"]["name"], &v["project"]["instructions"]), (&"Web".into(), &"Be brief.".into()));
    assert_eq!((&v["files"][0], &v["chats"][0]["design_id"]), (&"a.txt".into(), &design.as_str().into()));
    ask(&mut a, ClientMsg::DesignDelete { id: design }).await.unwrap();
    ask(&mut a, ClientMsg::ProjectRemoveFile { project: project.clone(), name: "a.txt".into() }).await.unwrap();
    ask(&mut a, ClientMsg::ProjectDelete { project, confirm: true }).await.unwrap();
    assert_eq!(ask(&mut a, ClientMsg::ProjectList).await.unwrap(), serde_json::json!([]));
    assert_eq!(ask(&mut a, ClientMsg::ArtifactList).await.unwrap(), serde_json::json!([]));
    assert!(ask(&mut a, ClientMsg::GetSession { session }).await.is_err(), "its chats go with a project");
}
