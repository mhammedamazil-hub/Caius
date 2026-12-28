//! Run the exact Rust server that runs inside the Android app, on this machine. Useful for tests
//! and to try the on-device backend in a browser.
//!   caius-local-server <data_dir> <ui_dir> <port> [mock_composio_base]
use std::sync::Arc;

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = args.get(1).map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("caius-android-test"));
    let ui = args.get(2).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("ui"));
    let port: u16 = args.get(3).and_then(|p| p.parse().ok()).unwrap_or(20141);
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = (i * 37 + 11) as u8;
    }
    let mut core = caius_android::Core::open(&data, &ui, &key).expect("open store");
    if let Some(base) = args.get(4) {
        if let Some(inner) = Arc::get_mut(&mut core) {
            inner.composio_base = Some(base.clone());
        }
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("bind");
    let p = listener.local_addr().unwrap().port();
    core.port.store(p, std::sync::atomic::Ordering::Relaxed);
    eprintln!("Caius (on-device backend) listening on http://127.0.0.1:{p}");
    caius_android::http::serve(core, listener).await.unwrap();
}
