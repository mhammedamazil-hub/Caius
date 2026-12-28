//! Caius on the phone itself. Everything here runs locally on the Android device:
//! chats, models, tools, projects, artifacts, local AI and the person's own Composio account.
//! This is not a remote screen for a computer. Nothing pairs with a computer.
pub mod cloud;
pub mod composio;
pub mod http;
pub mod store;
pub mod vault;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

pub struct Core {
    pub store: store::Store,
    pub http: reqwest::Client,
    pub ui: PathBuf,
    pub token: String,
    pub port: AtomicU16,
    pub composio_base: Option<String>,
    pub opened: Mutex<Vec<String>>,
    pub shared_out: Mutex<Vec<(String, String)>>,
}

impl Core {
    pub fn open(data_dir: &Path, ui_dir: &Path, key: &[u8; 32]) -> std::io::Result<Arc<Core>> {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let store = store::Store::open(data_dir.join("caius"), key)?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(std::io::Error::other)?;
        let token = composio::rand_bytes(24).iter().map(|b| format!("{b:02x}")).collect();
        Ok(Arc::new(Core {
            store,
            http: client,
            ui: ui_dir.to_path_buf(),
            token,
            port: AtomicU16::new(0),
            composio_base: None,
            opened: Mutex::new(Vec::new()),
            shared_out: Mutex::new(Vec::new()),
        }))
    }

    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port.load(Ordering::Relaxed))
    }

    pub fn places(&self) -> caius_composio::byoa::Places {
        caius_composio::byoa::Places::new(self.composio_base.as_deref())
    }

    pub fn open_external(&self, url: &str) {
        self.opened.lock().unwrap_or_else(|e| e.into_inner()).push(url.to_string());
        #[cfg(target_os = "android")]
        android_hooks::to_java(true, url, "");
    }

    pub fn share_text(&self, title: &str, text: &str) {
        self.shared_out.lock().unwrap_or_else(|e| e.into_inner()).push((title.to_string(), text.to_string()));
        #[cfg(target_os = "android")]
        android_hooks::to_java(false, title, text);
    }
}

/// On the phone, the Rust server calls into MainActivity's own methods through these JavaVM refs.
#[cfg(target_os = "android")]
mod android_hooks {
    use jni::objects::{JObject, JString};
    use jni::sys::jint;
    use jni::{Env, EnvUnowned, JavaVM};
    use std::sync::OnceLock;

    static VM: OnceLock<JavaVM> = OnceLock::new();
    static ACTIVITY: OnceLock<jni::refs::Global<JObject<'static>>> = OnceLock::new();

    pub fn to_java(one: bool, a: &str, b: &str) {
        let (Some(vm), Some(act)) = (VM.get(), ACTIVITY.get()) else { return };
        let a = a.to_string();
        let b = b.to_string();
        let _ = vm.attach_current_thread(|env: &mut Env| -> jni::errors::Result<()> {
            let s1 = env.new_string(&a)?;
            let s2 = env.new_string(&b)?;
            if one {
                env.call_method(act, jni::jni_str!("openUrl"), jni::jni_sig!((s: java.lang.String) -> void), &[jni::JValue::Object(&s1)])?;
            } else {
                env.call_method(
                    act,
                    jni::jni_str!("shareText"),
                    jni::jni_sig!((a: java.lang.String, b: java.lang.String) -> void),
                    &[jni::JValue::Object(&s1), jni::JValue::Object(&s2)],
                )?;
            }
            Ok(())
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_caius_local_MainActivity_startServer<'a>(
        mut unowned_env: EnvUnowned<'a>,
        thiz: JObject<'a>,
        files_dir: JString<'a>,
        master_key: JString<'a>,
        ui_dir: JString<'a>,
    ) -> jint {
        let outcome = unowned_env.with_env(|env| -> jni::errors::Result<i32> {
            let dir = std::path::PathBuf::from(files_dir.mutf8_chars(env)?.to_str().into_owned());
            let ui = std::path::PathBuf::from(ui_dir.mutf8_chars(env)?.to_str().into_owned());
            let key_text = master_key.mutf8_chars(env)?.to_str().into_owned();
            if let Ok(vm) = env.get_java_vm() {
                let _ = VM.set(vm);
            }
            if let Ok(g) = env.new_global_ref(&thiz) {
                let _ = ACTIVITY.set(g);
            }
            let ctx: JObject = thiz;
            rustls_platform_verifier::android::init_with_env(env, ctx)?;
            Ok(super::boot_server(&dir, &ui, &key_text).unwrap_or(-2) as i32)
        });
        outcome.resolve::<jni::errors::ThrowRuntimeExAndDefault>() as jint
    }
}

#[cfg(target_os = "android")]
fn boot_server(dir: &std::path::Path, ui: &std::path::Path, key_text: &str) -> Result<i32, String> {
    use std::sync::atomic::Ordering;
    use tokio::net::TcpListener;
    let clean: String = key_text.chars().filter(|c| !c.is_whitespace()).collect();
    let norm = clean.replace('+', "-").replace('/', "_");
    let key: [u8; 32] = caius_composio::byoa::unb64url(&norm).and_then(|b| b.try_into().ok()).ok_or("bad key")?;
    let core = Core::open(dir, ui, &key).map_err(|e| e.to_string())?;
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().thread_name("caius-local").build().map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        rt.block_on(async move {
            match TcpListener::bind(("127.0.0.1", 0)).await {
                Ok(listener) => {
                    if let Ok(addr) = listener.local_addr() {
                        core.port.store(addr.port(), Ordering::Relaxed);
                        let _ = tx.send(Ok(addr.port()));
                    }
                    let _ = http::serve(core, listener).await;
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                }
            }
        });
    });
    rx.recv_timeout(std::time::Duration::from_secs(20)).map_err(|_| "server timeout".to_string())?.map(i32::from)
}
