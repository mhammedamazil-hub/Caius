//! Calls into the Tauri shell, or into the preview engine when the page runs in a browser.
//! JSON travels to the shell as text, so large numbers survive.
use crate::web;
use caius_protocol::{ClientMsg, ServerMsg};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = convertFileSrc)]
    fn convert(path: &str, protocol: &str) -> String;
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], catch)]
    async fn listen(event: &str, f: &Closure<dyn FnMut(JsValue)>) -> Result<JsValue, JsValue>;
}

// Defined in host.js.
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = phone)]
    fn is_phone() -> bool;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = ask, catch)]
    async fn phone_ask(raw: &str, local: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = listen)]
    fn host_listen(f: &Closure<dyn FnMut(String)>);
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = ready)]
    fn host_ready();
    /// Open the tab of a sign-in during the click, before its address is known.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = prepare)]
    pub fn prepare_page();
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = abandon)]
    pub fn abandon_page();
    /// Open an address in the user's browser.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = open)]
    pub fn open_page(url: &str);
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"])]
    pub fn focus();
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"])]
    pub fn unpair();
    /// Name of the computer this phone controls.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"])]
    pub fn computer() -> String;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = allowNotices)]
    async fn ask_notices() -> JsValue;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"])]
    pub fn notify(title: &str, body: &str);
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = onBack)]
    fn host_back(f: &Closure<dyn FnMut() -> bool>);
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = picture, catch)]
    async fn shrink(file: &web_sys::File) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = voiceStart, catch)]
    async fn record() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = voiceStop, catch)]
    async fn transcribe(size: &str, progress: &Closure<dyn FnMut(String)>) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = voiceCancel, catch)]
    async fn discard() -> Result<JsValue, JsValue>;
    /// Close the window of a sign-in.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = closePage)]
    pub fn close_page();
    /// Whether the window of a sign-in is still open.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = pageOpen)]
    pub fn page_open() -> bool;
    /// Whether this page is shown inside another website.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"])]
    pub fn framed() -> bool;
    /// Open an address in the window of a sign-in, which may answer this page.
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = signIn)]
    pub fn sign_in(url: &str);
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = onArtifact)]
    fn host_artifact(f: &Closure<dyn FnMut(String) -> js_sys::Promise>);
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = folderCan)]
    pub fn folder_can() -> bool;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = folderName)]
    fn host_folder_name() -> String;
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = folderDrop)]
    pub fn folder_drop();
    #[wasm_bindgen(js_namespace = ["window", "caiusHost"], js_name = folder, catch)]
    async fn host_folder(what: &str, path: &str, text: &str) -> Result<JsValue, JsValue>;
}

/// Answer the requests of artifacts: `f` gets JSON and gives JSON.
pub fn on_artifact<F: Future<Output = String> + 'static>(mut f: impl FnMut(String) -> F + 'static) {
    let c = Closure::<dyn FnMut(String) -> js_sys::Promise>::new(move |raw: String| {
        let answer = f(raw);
        wasm_bindgen_futures::future_to_promise(async move { Ok(answer.await.into()) })
    });
    host_artifact(&c);
    c.forget();
}

/// The folder of this computer that the user has opened to Caius.
pub fn folder_name() -> Option<String> {
    Some(host_folder_name()).filter(|n| !n.is_empty())
}
async fn folder(what: &str, path: &str, text: &str) -> Result<String, String> {
    host_folder(what, path, text).await.map(|t| t.as_string().unwrap_or_default()).map_err(why)
}
pub async fn folder_pick() -> Result<String, String> {
    folder("pick", "", "").await
}
pub async fn folder_list() -> Result<String, String> {
    folder("list", "", "").await
}
pub async fn folder_read(path: &str) -> Result<String, String> {
    folder("read", path, "").await
}
pub async fn folder_write(path: &str, text: &str) -> Result<String, String> {
    folder("write", path, text).await
}
pub async fn folder_delete(path: &str) -> Result<String, String> {
    folder("delete", path, "").await
}

/// Whether Caius runs inside its standalone Android app, where everything runs on the phone itself.
pub fn android() -> bool {
    web_sys::window().and_then(|w| w.navigator().user_agent().ok()).is_some_and(|u| u.contains("CaiusAndroid"))
}

/// Whether this is a browser interface (web page or the Android app) rather than the desktop window.
pub fn web() -> bool {
    !desktop() && !phone()
}

/// The words of a JavaScript error.
fn why(e: JsValue) -> String {
    let m = js_sys::Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string());
    m.or_else(|| e.as_string()).unwrap_or_else(|| "Something went wrong.".into())
}

pub fn phone() -> bool {
    is_phone()
}

pub async fn allow_notices() -> String {
    ask_notices().await.as_string().unwrap_or_default()
}

/// Run `f` when Android's Back is pressed. It says whether there was something to go back from.
pub fn on_back(f: impl FnMut() -> bool + 'static) {
    let c = Closure::<dyn FnMut() -> bool>::new(f);
    host_back(&c);
    c.forget();
}

/// (media type, base64) of a picture, at most 1568 pixels a side.
pub async fn picture(file: &web_sys::File) -> Option<(String, String)> {
    let v = shrink(file).await.ok()?.as_string()?;
    let (kind, data) = v.strip_prefix("data:")?.split_once(";base64,")?;
    Some((kind.into(), data.into()))
}

/// Start the microphone.
pub async fn listen_start() -> Result<(), String> {
    record().await.map(|_| ()).map_err(why)
}
/// Stop it and turn the recording into text on this device.
pub async fn listen_stop(size: &str, progress: impl FnMut(String) + 'static) -> Result<String, String> {
    let f = Closure::<dyn FnMut(String)>::new(progress);
    transcribe(size, &f).await.map(|t| t.as_string().unwrap_or_default()).map_err(why)
}
pub async fn listen_cancel() {
    let _ = discard().await;
}

/// Where the browser returns after a sign-in. The daemon fills in its own address.
pub fn callback() -> Option<String> {
    if phone() {
        return Some("caius://composio/callback".into());
    }
    if desktop() {
        return None;
    }
    Some(format!("{}/composio/callback", web_sys::window()?.location().origin().ok()?))
}

async fn from_phone(m: &ClientMsg, local: bool) -> Result<Value, String> {
    let raw = serde_json::to_string(m).map_err(|e| e.to_string())?;
    let v = phone_ask(&raw, local).await.map_err(why)?;
    serde_json::from_str(&v.as_string().unwrap_or_default()).map_err(|e| e.to_string())
}

/// Ask the paired computer even if the phone could answer itself.
pub async fn ask_computer(m: ClientMsg) -> Result<Value, String> {
    from_phone(&m, false).await
}

/// Whether the desktop shell, and so the real daemon, is behind this page.
pub fn desktop() -> bool {
    js_sys::Reflect::has(&js_sys::global(), &"__TAURI__".into()).unwrap_or(false)
}

pub async fn ask(m: ClientMsg) -> Result<Value, String> {
    if phone() {
        // The phone talks to Composio with its own key. What tools may do is decided on the
        // computer, because that is where they run.
        use ClientMsg::*;
        let local = matches!(
            m,
            ComposioStatus
                | ComposioKey { .. }
                | ComposioApps { .. }
                | ComposioCategories
                | ComposioApp { .. }
                | ComposioConnections
                | ComposioConnect { .. }
                | ComposioAccount { .. }
                | ComposioDisconnect { .. }
        );
        return from_phone(&m, local).await;
    }
    if !desktop() {
        return web::ask(m).await;
    }
    let args = js_sys::Object::new();
    let raw = serde_json::to_string(&m).map_err(|e| e.to_string())?;
    let _ = js_sys::Reflect::set(&args, &"msg".into(), &raw.into());
    match invoke("ask", args.into()).await {
        Ok(v) => serde_json::from_str(&v.as_string().unwrap_or_default()).map_err(|e| e.to_string()),
        Err(e) => Err(e.as_string().unwrap_or_else(|| "The app could not reach Caius.".into())),
    }
}

pub enum Signal {
    Online(bool),
    Msg(Box<ServerMsg>),
    /// The browser came back from a sign-in: (account, whether the app said yes).
    Returned(String, bool),
    /// A finished sign-in to Composio that this window has to complete: (code, state).
    Code(String, String),
}

/// Subscribe to messages for the life of the window.
pub async fn on_message(mut f: impl FnMut(Signal) + 'static) {
    if !desktop() {
        let f = Rc::new(RefCell::new(f));
        let g = f.clone();
        let c = Closure::<dyn FnMut(String)>::new(move |raw: String| {
            let v: Value = serde_json::from_str(&raw).unwrap_or_default();
            let s = match v["kind"].as_str().unwrap_or("") {
                "server" => match serde_json::from_value(v["message"].clone()) {
                    Ok(m) => Signal::Msg(Box::new(m)),
                    Err(_) => return,
                },
                "connect_result" => Signal::Online(v["ok"] == true),
                "disconnected" => Signal::Online(false),
                "composio_return" => Signal::Returned(v["account"].as_str().unwrap_or("").into(), v["ok"] == true),
                "composio_code" => {
                    Signal::Code(v["code"].as_str().unwrap_or("").into(), v["state"].as_str().unwrap_or("").into())
                }
                _ => return,
            };
            g.borrow_mut()(s);
        });
        host_listen(&c);
        c.forget();
        if phone() {
            host_ready();
        } else {
            web::listen(Box::new(move |s| f.borrow_mut()(s)));
        }
        return;
    }
    let c = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
        let Some(p) = js_sys::Reflect::get(&e, &"payload".into()).ok().and_then(|p| p.as_string()) else { return };
        match p.as_str() {
            "online" => f(Signal::Online(true)),
            "offline" => f(Signal::Online(false)),
            raw => {
                if let Ok(m) = serde_json::from_str(raw) {
                    f(Signal::Msg(Box::new(m)));
                }
            }
        }
    });
    let _ = listen("caius", &c).await;
    c.forget();
}

/// Address of a sandboxed artifact preview.
pub async fn artifact_url(id: &str) -> String {
    if phone() {
        // A data address has no origin, so the frame shares nothing with this page.
        let v = ask(ClientMsg::Artifact { id: id.into() }).await.unwrap_or_default();
        let kind = if v["kind"] == "svg" { "image/svg+xml" } else { "text/html" };
        let body = String::from(js_sys::encode_uri_component(v["body"].as_str().unwrap_or("")));
        return format!("data:{kind};charset=utf-8,{body}");
    }
    if desktop() { convert(id, "artifact") } else { web::artifact_url(id, None) }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Small view preferences kept on this device: theme, name, sidebar.
pub fn recall(key: &str) -> Option<String> {
    storage()?.get_item(&format!("caius-{key}")).ok().flatten()
}

pub fn remember(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(&format!("caius-{key}"), value);
    }
}
