//! Android JNI bridge for the Caius remote client.
//!
//! The Kotlin application owns the device key in Android Keystore and passes
//! its 32-byte value here only while initializing the bridge. Pairing codes,
//! computer addresses, protocol messages and events stay inside this process;
//! no provider or MCP credentials are handled by the Android application.
#![deny(unsafe_code)]

use anyhow::{anyhow, bail, Context, Result};
use caius_client::Client;
use caius_protocol::ClientMsg;
use caius_remote::{Invite, RemoteAddr, RemoteEndpoint};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::jboolean;
use jni::{JNIEnv, JavaVM};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

mod local;

const KEY_LEN: usize = 32;
static STATE: OnceLock<Arc<NativeState>> = OnceLock::new();

/// Calls back into the Kotlin listener on an attached JNI thread.
struct Callback {
    vm: JavaVM,
    listener: GlobalRef,
}

impl Callback {
    fn emit(&self, raw: String) {
        let Ok(mut env) = self.vm.attach_current_thread() else { return };
        let result = (|| -> jni::errors::Result<()> {
            let text = env.new_string(raw)?;
            let object = JObject::from(text);
            let _ =
                env.call_method(self.listener.as_obj(), "emit", "(Ljava/lang/String;)V", &[JValue::Object(&object)])?;
            Ok(())
        })();
        // A dead activity must not leave a pending JNI exception on a reused
        // native thread. The next event will simply be dropped with the UI.
        if result.is_err() || env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }
}

struct Active {
    client: Client,
    computer: String,
}

struct Inner {
    files_dir: PathBuf,
    relay: String,
    key: [u8; KEY_LEN],
    endpoint: Option<RemoteEndpoint>,
    active: Option<Active>,
    generation: u64,
    pair_cancel: Option<CancellationToken>,
}

struct NativeState {
    runtime: Runtime,
    inner: tokio::sync::Mutex<Inner>,
    events: mpsc::Sender<String>,
    callback: Arc<Callback>,
    /// In-process daemon used by the standalone Android UI. The remote client
    /// above remains a separate connection and keeps its existing scope checks.
    local: tokio::sync::Mutex<Option<Arc<caiusd::Daemon>>>,
    /// Decrypted Keystore values live only for this process. Config stores refs.
    local_keys: Arc<std::sync::Mutex<HashMap<String, String>>>,
}

impl NativeState {
    fn emit(&self, value: Value) {
        let raw = serde_json::to_string(&value)
            .unwrap_or_else(|_| json!({"kind":"error","error":"could not encode event"}).to_string());
        let _ = self.events.send(raw);
    }

    fn spawn<F, Fut>(self: &Arc<Self>, make: F)
    where
        F: FnOnce(Arc<NativeState>) -> Fut,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let state = self.clone();
        self.runtime.spawn(make(state));
    }
}

fn state() -> Result<&'static Arc<NativeState>> {
    STATE.get().context("the Android remote bridge is not initialized")
}

fn string_arg(env: &mut JNIEnv, value: &JString) -> Result<String> {
    Ok(env.get_string(value)?.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
fn install_android_context(env: &mut JNIEnv, vm: &JavaVM, application: &JObject) -> Result<()> {
    // iroh's default Android DNS resolver reads LinkProperties through
    // ndk_context. The application global reference must outlive the process.
    let application = env.new_global_ref(application)?;
    unsafe {
        iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), application.as_obj().as_raw().cast());
    }
    std::mem::forget(application);
    Ok(())
}

fn computer_file(inner: &Inner) -> PathBuf {
    inner.files_dir.join("computers.json")
}

fn read_computers(path: &Path) -> Result<HashMap<String, RemoteAddr>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(e).context("cannot read the paired computer list"),
    };
    serde_json::from_slice(&bytes).context("the paired computer list is damaged")
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).context("cannot write the paired computer list")?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

async fn endpoint(state: &Arc<NativeState>) -> Result<RemoteEndpoint> {
    let mut inner = state.inner.lock().await;
    if let Some(ep) = &inner.endpoint {
        return Ok(ep.clone());
    }
    let key = inner.key;
    let relay = inner.relay.clone();
    let ep = caius_remote::bind(&key, &relay).await.context("cannot open the encrypted remote endpoint")?;
    inner.endpoint = Some(ep.clone());
    Ok(ep)
}

async fn active_client(state: &Arc<NativeState>) -> Result<Client> {
    state.inner.lock().await.active.as_ref().map(|a| a.client.clone()).context("connect to a paired computer first")
}

async fn is_current(state: &Arc<NativeState>, generation: u64) -> bool {
    state.inner.lock().await.generation == generation
}

fn forward_events(state: Arc<NativeState>, generation: u64, computer: String, mut events: caius_client::Events) {
    state.spawn(|state| async move {
        while let Some(message) = events.recv().await {
            if !is_current(&state, generation).await {
                return;
            }
            state.emit(json!({"kind":"server", "message":message}));
        }
        let current = {
            let mut inner = state.inner.lock().await;
            if inner.generation == generation {
                inner.active = None;
                inner.generation += 1;
                true
            } else {
                false
            }
        };
        if current {
            state.emit(json!({"kind":"disconnected", "computer":computer}));
        }
    });
}

async fn connect(state: Arc<NativeState>, computer: String) -> Result<()> {
    if computer.trim().is_empty() {
        bail!("enter a computer name");
    }
    let ep = endpoint(&state).await?;
    let addr = {
        let inner = state.inner.lock().await;
        let all = read_computers(&computer_file(&inner))?;
        all.get(&computer)
            .cloned()
            .with_context(|| format!("no paired computer called `{computer}`; scan or paste a pairing code first"))?
    };
    let (client, events, route) = Client::remote_with_endpoint(ep, addr).await?;
    tokio::time::timeout(Duration::from_secs(20), client.ask(ClientMsg::Hello { client: "android".into() }))
        .await
        .context("the computer did not answer the connection handshake")??;
    let generation = {
        let mut inner = state.inner.lock().await;
        inner.generation += 1;
        inner.active = Some(Active { client, computer: computer.clone() });
        inner.generation
    };
    forward_events(state.clone(), generation, computer.clone(), events);
    state.emit(json!({"kind":"connect_result", "ok":true, "computer":computer, "route":route}));
    Ok(())
}

async fn pair(state: Arc<NativeState>, code: String, computer: String, device: String) -> Result<()> {
    let invite = Invite::decode(&code)?;
    if computer.trim().is_empty() || device.trim().is_empty() {
        bail!("enter both a computer name and a phone name");
    }
    let ep = endpoint(&state).await?;
    let cancel = CancellationToken::new();
    state.inner.lock().await.pair_cancel = Some(cancel.clone());
    let callback_state = state.clone();
    let pair_result = tokio::select! {
        result = caius_remote::pair(&ep, &invite, &device, move |check| {
            callback_state.emit(json!({"kind":"pairing_check", "code":check}));
        }) => result,
        () = cancel.cancelled() => Err(anyhow!("pairing cancelled")),
    };
    state.inner.lock().await.pair_cancel = None;
    pair_result?;
    {
        let inner = state.inner.lock().await;
        let path = computer_file(&inner);
        let mut all = read_computers(&path)?;
        all.insert(computer.clone(), invite.addr);
        write_private(&path, &serde_json::to_vec_pretty(&all)?)?;
    }
    state.emit(json!({"kind":"pair_result", "ok":true, "computer":computer}));
    Ok(())
}

async fn ask(state: Arc<NativeState>, request: String, message: ClientMsg) {
    let result = match active_client(&state).await {
        Err(e) => Err(e),
        Ok(client) => match tokio::time::timeout(Duration::from_secs(60), client.ask(message)).await {
            Ok(Ok(data)) => Ok(data),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(anyhow!("the request timed out; if it was a message, check the session before retrying")),
        },
    };
    match result {
        Ok(data) => state.emit(json!({"kind":"reply", "request":request, "ok":true, "data":data})),
        Err(e) => state.emit(json!({"kind":"reply", "request":request, "ok":false, "error":format!("{e:#}")} )),
    }
}

fn init(
    mut env: JNIEnv,
    files_dir: JString,
    relay: JString,
    key: JByteArray,
    application: JObject,
    listener: JObject,
) -> Result<bool> {
    // Activities share the process-wide bridge. A second activity must not
    // replace the listener or create a second daemon/runtime.
    if STATE.get().is_some() {
        return Ok(true);
    }
    let files_dir = string_arg(&mut env, &files_dir)?;
    let relay = string_arg(&mut env, &relay)?;
    if files_dir.is_empty() {
        bail!("the Android files directory is empty");
    }
    let len = env.get_array_length(&key)?;
    if len as usize != KEY_LEN {
        bail!("the device key must contain exactly 32 bytes");
    }
    let mut key_bytes = vec![0u8; KEY_LEN];
    // The region API uses signed Java bytes. Copy through a signed buffer so
    // arbitrary key bytes are preserved exactly.
    let mut signed = vec![0i8; KEY_LEN];
    env.get_byte_array_region(&key, 0, &mut signed)?;
    for (dst, src) in key_bytes.iter_mut().zip(signed) {
        *dst = src as u8;
    }
    let key: [u8; KEY_LEN] = key_bytes.try_into().map_err(|_| anyhow!("invalid device key"))?;
    let vm = env.get_java_vm()?;
    #[cfg(target_os = "android")]
    install_android_context(&mut env, &vm, &application)?;
    #[cfg(not(target_os = "android"))]
    let _ = application;
    let listener = env.new_global_ref(&listener)?;
    let callback = Arc::new(Callback { vm, listener });
    let (tx, rx) = mpsc::channel::<String>();
    let event_callback = callback.clone();
    std::thread::Builder::new().name("caius-android-events".into()).spawn(move || {
        while let Ok(raw) = rx.recv() {
            event_callback.emit(raw);
        }
    })?;
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let state = Arc::new(NativeState {
        runtime,
        inner: tokio::sync::Mutex::new(Inner {
            files_dir: PathBuf::from(files_dir),
            relay: if relay.is_empty() { "default".into() } else { relay },
            key,
            endpoint: None,
            active: None,
            generation: 0,
            pair_cancel: None,
        }),
        events: tx,
        callback,
        local: tokio::sync::Mutex::new(None),
        local_keys: Arc::new(std::sync::Mutex::new(HashMap::new())),
    });
    // Keep the callback alive for the lifetime of the process. The event thread
    // also owns a clone, so activity teardown does not invalidate JNI calls.
    let _ = &state.callback;
    STATE.set(state).map_err(|_| anyhow!("the Android remote bridge is already initialized"))?;
    Ok(true)
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeInit(
    env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    relay: JString,
    key: JByteArray,
    application: JObject,
    listener: JObject,
) -> jboolean {
    match init(env, files_dir, relay, key, application, listener) {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(_) => 0,
    }
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativePair(
    mut env: JNIEnv,
    _class: JClass,
    code: JString,
    computer: JString,
    device: JString,
) {
    let Ok(state) = state().cloned() else { return };
    let (Ok(code), Ok(computer), Ok(device)) =
        (string_arg(&mut env, &code), string_arg(&mut env, &computer), string_arg(&mut env, &device))
    else {
        return;
    };
    state.spawn(|state| async move {
        if let Err(e) = pair(state.clone(), code, computer.clone(), device).await {
            state.emit(json!({"kind":"pair_result", "ok":false, "computer":computer, "error":format!("{e:#}")}));
        }
    });
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeCancelPair(_env: JNIEnv, _class: JClass) {
    let Ok(state) = state().cloned() else { return };
    state.spawn(|state| async move {
        if let Some(cancel) = state.inner.lock().await.pair_cancel.take() {
            cancel.cancel();
        }
    });
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeConnect(
    mut env: JNIEnv,
    _class: JClass,
    computer: JString,
) {
    let Ok(state) = state().cloned() else { return };
    let Ok(computer) = string_arg(&mut env, &computer) else { return };
    state.spawn(|state| async move {
        if let Err(e) = connect(state.clone(), computer.clone()).await {
            state.emit(json!({"kind":"connect_result", "ok":false, "computer":computer, "error":format!("{e:#}")}));
        }
    });
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeDisconnect(_env: JNIEnv, _class: JClass) {
    let Ok(state) = state().cloned() else { return };
    state.spawn(|state| async move {
        let computer = {
            let mut inner = state.inner.lock().await;
            inner.generation += 1;
            inner.active.take().map(|a| a.computer)
        };
        if let Some(computer) = computer {
            state.emit(json!({"kind":"disconnected", "computer":computer}));
        }
    });
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeListComputers(_env: JNIEnv, _class: JClass) {
    let Ok(state) = state().cloned() else { return };
    state.spawn(|state| async move {
        let result = {
            let inner = state.inner.lock().await;
            read_computers(&computer_file(&inner)).map(|all| all.keys().cloned().collect::<Vec<_>>())
        };
        match result {
            Ok(mut names) => {
                names.sort();
                state.emit(json!({"kind":"computers", "names":names}));
            }
            Err(e) => state.emit(json!({"kind":"computers", "error":format!("{e:#}")} )),
        }
    });
}

#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeAsk(
    mut env: JNIEnv,
    _class: JClass,
    request: JString,
    message: JString,
) {
    let Ok(state) = state().cloned() else { return };
    let (Ok(request), Ok(raw)) = (string_arg(&mut env, &request), string_arg(&mut env, &message)) else { return };
    let message = match serde_json::from_str::<ClientMsg>(&raw) {
        Ok(message) => message,
        Err(e) => {
            state.emit(
                json!({"kind":"reply", "request":request, "ok":false, "error":format!("invalid Caius message: {e}")}),
            );
            return;
        }
    };
    state.spawn(|state| async move { ask(state, request, message).await });
}

/// Execute an in-process local engine command. This is separate from
/// `nativeAsk`, which always uses the paired remote computer.
#[allow(unsafe_code)]
#[no_mangle]
pub extern "system" fn Java_dev_caius_android_RemoteBridge_nativeLocalAsk(
    mut env: JNIEnv,
    _class: JClass,
    request: JString,
    message: JString,
) {
    let Ok(state) = state().cloned() else { return };
    let (Ok(request), Ok(raw)) = (string_arg(&mut env, &request), string_arg(&mut env, &message)) else { return };
    state.spawn(|state| async move { local::local_ask(state, request, raw).await });
}
