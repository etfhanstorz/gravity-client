//! Remote play over Tailscale.
//!
//! The server only listens on 127.0.0.1. `tailscale serve` publishes it on your
//! tailnet over HTTPS (browsers only decode video with WebCodecs on HTTPS pages),
//! so nothing is reachable from outside your tailnet, and viewers still need the PIN.
//!
//! Wire format (WebSocket `/ws?pin=...`):
//! - server -> browser, binary: `[1][flags][u32 ms][H.264 Annex B]`
//! - server -> browser, text: `{"t":"status","msg":...}`
//! - browser -> server, text: `{"t":"k","code":"KeyW","down":true}`, `{"t":"m","dx":3,"dy":-1}`,
//!   `{"t":"b","b":0,"down":true}`, `{"t":"w","dy":1}`, `{"t":"key"}` (request keyframe)

pub mod capture;
pub mod input;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, oneshot};

pub use capture::EncodeSettings;

const PAGE: &str = include_str!("../../../web/index.html");

#[derive(Debug, Clone)]
pub struct StreamConfig {
    pub local_port: u16,
    pub https_port: u16,
    pub pin: String,
    pub encode: EncodeSettings,
}

/// Returns the game window to stream, if the game is running.
pub type TargetFn = Arc<dyn Fn() -> Option<isize> + Send + Sync>;

struct Session {
    hwnd: isize,
    shared: Arc<capture::Shared>,
}

struct AppState {
    cfg: StreamConfig,
    target: TargetFn,
    tx: broadcast::Sender<Arc<Vec<u8>>>,
    session: Mutex<Option<Session>>,
    viewers: AtomicUsize,
}

pub struct StreamHandle {
    pub local_url: String,
    pub viewers: Arc<dyn Fn() -> usize + Send + Sync>,
    shutdown: Option<oneshot::Sender<()>>,
    state: Arc<AppState>,
}

impl StreamHandle {
    pub fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        stop_capture(&self.state);
    }
}

fn no_window() -> u32 {
    0x0800_0000
}

fn tailscale(args: &[&str]) -> Result<String> {
    let mut cmd = std::process::Command::new("tailscale");
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(no_window());
    }
    let out = cmd
        .output()
        .context("Tailscale isn't installed or isn't on PATH")?;
    if !out.status.success() {
        bail!(
            "tailscale {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// This PC's MagicDNS name, e.g. `my-pc.tailnet.ts.net`.
pub fn tailscale_dns_name() -> Result<String> {
    let json: serde_json::Value = serde_json::from_str(&tailscale(&["status", "--json"])?)?;
    if json["BackendState"].as_str() != Some("Running") {
        bail!("Tailscale isn't connected");
    }
    Ok(json["Self"]["DNSName"]
        .as_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_string())
}

/// Publishes the local server on the tailnet over HTTPS. Returns the URL to open.
pub fn tailscale_publish(cfg: &StreamConfig) -> Result<String> {
    let name = tailscale_dns_name()?;
    let https = format!("--https={}", cfg.https_port);
    let target = format!("http://127.0.0.1:{}", cfg.local_port);
    tailscale(&["serve", "--bg", &https, &target]).map_err(|e| {
        anyhow::anyhow!(
            "{e}\n\nIf this says access denied, run this once in an administrator terminal:\n  tailscale serve --bg {https} {target}"
        )
    })?;
    Ok(format!("https://{name}:{}", cfg.https_port))
}

pub fn tailscale_unpublish(cfg: &StreamConfig) {
    let _ = tailscale(&["serve", &format!("--https={}", cfg.https_port), "off"]);
}

pub async fn start(cfg: StreamConfig, target: TargetFn) -> Result<StreamHandle> {
    let (tx, _) = broadcast::channel(8);
    let state = Arc::new(AppState {
        cfg: cfg.clone(),
        target,
        tx,
        session: Mutex::new(None),
        viewers: AtomicUsize::new(0),
    });
    let app = Router::new()
        .route("/", get(page))
        .route("/ws", get(ws))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", cfg.local_port))
        .await
        .with_context(|| format!("port {} is busy", cfg.local_port))?;
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stop_rx.await;
            })
            .await;
    });
    let s2 = state.clone();
    Ok(StreamHandle {
        local_url: format!("http://127.0.0.1:{}", cfg.local_port),
        viewers: Arc::new(move || s2.viewers.load(Ordering::Relaxed)),
        shutdown: Some(stop_tx),
        state,
    })
}

async fn page() -> Html<&'static str> {
    Html(PAGE)
}

async fn ws(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    State(st): State<Arc<AppState>>,
) -> Response {
    let pin_ok = q.get("pin").is_some_and(|p| {
        let a = p.as_bytes();
        let b = st.cfg.pin.as_bytes();
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    });
    if !pin_ok {
        // Slow down guessing.
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        return (axum::http::StatusCode::UNAUTHORIZED, "wrong PIN").into_response();
    }
    ws.on_upgrade(move |socket| viewer(socket, st))
}

fn stop_capture(st: &AppState) {
    if let Some(s) = st.session.lock().unwrap().take() {
        s.shared.stop.store(true, Ordering::Relaxed);
        s.shared.wanted.store(false, Ordering::Relaxed);
    }
}

/// Makes sure we're capturing the current game window. Returns its handle.
fn ensure_capture(st: &AppState) -> Option<isize> {
    let hwnd = (st.target)()?;
    let mut guard = st.session.lock().unwrap();
    let alive = guard.as_ref().is_some_and(|s| {
        s.hwnd == hwnd
            && !s.shared.stop.load(Ordering::Relaxed)
            && !s.shared.closed.load(Ordering::Relaxed)
    });
    if !alive {
        if let Some(old) = guard.take() {
            old.shared.stop.store(true, Ordering::Relaxed);
        }
        match capture::start(hwnd, st.cfg.encode, st.tx.clone()) {
            Ok(shared) => *guard = Some(Session { hwnd, shared }),
            Err(e) => {
                eprintln!("{e:#}");
                return None;
            }
        }
    }
    let s = guard.as_ref()?;
    s.shared.wanted.store(true, Ordering::Relaxed);
    s.shared.force_key.store(true, Ordering::Relaxed);
    Some(hwnd)
}

#[derive(Deserialize)]
struct InputMsg {
    t: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    down: bool,
    #[serde(default)]
    dx: i32,
    #[serde(default)]
    dy: i32,
    #[serde(default)]
    b: u8,
}

fn status(msg: &str) -> Message {
    Message::Text(
        serde_json::json!({"t": "status", "msg": msg})
            .to_string()
            .into(),
    )
}

async fn viewer(mut socket: WebSocket, st: Arc<AppState>) {
    st.viewers.fetch_add(1, Ordering::Relaxed);
    let mut injector: Option<input::Injector> = None;
    let mut rx = st.tx.subscribe();
    let mut check = tokio::time::interval(std::time::Duration::from_secs(2));
    'outer: loop {
        tokio::select! {
            _ = check.tick() => {
                let current = injector.as_ref().map(|i| i.hwnd);
                match ensure_capture(&st) {
                    Some(h) if Some(h) != current => {
                        injector = Some(input::Injector::new(h));
                        if socket.send(status("live")).await.is_err() { break 'outer; }
                    }
                    Some(_) => {}
                    None => {
                        injector = None;
                        if socket.send(status("Waiting for Minecraft to start...")).await.is_err() { break 'outer; }
                    }
                }
            }
            pkt = rx.recv() => match pkt {
                Ok(p) => {
                    if socket.send(Message::Binary(p.as_slice().to_vec().into())).await.is_err() { break 'outer; }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Dropped frames: the next frame must be a keyframe to recover.
                    if let Some(s) = st.session.lock().unwrap().as_ref() { s.shared.force_key.store(true, Ordering::Relaxed); }
                }
                Err(_) => break 'outer,
            },
            msg = socket.recv() => {
                let Some(Ok(msg)) = msg else { break 'outer };
                let Message::Text(text) = msg else { continue };
                let Ok(m) = serde_json::from_str::<InputMsg>(&text) else { continue };
                if m.t == "key" {
                    if let Some(s) = st.session.lock().unwrap().as_ref() { s.shared.force_key.store(true, Ordering::Relaxed); }
                    continue;
                }
                let Some(inj) = injector.as_mut() else { continue };
                match m.t.as_str() {
                    "k" => inj.key(&m.code, m.down),
                    "m" => inj.move_by(m.dx, m.dy),
                    "b" => inj.button(m.b, m.down),
                    "w" => inj.wheel(m.dy),
                    "focus" => input::focus(inj.hwnd),
                    "release" => inj.release_all(),
                    _ => {}
                }
            }
        }
    }
    drop(injector);
    if st.viewers.fetch_sub(1, Ordering::Relaxed) == 1 {
        stop_capture(&st);
    }
}
