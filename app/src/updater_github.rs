//! The public edition's updater: new versions come from GitHub Releases.
//! Each release carries latest.json (version, notes and the installer's
//! signature). Tauri's updater checks the signature against the public key in
//! tauri.conf.json before it installs anything, so only installers signed with
//! Gravity's release key are accepted.

use gravity_core::ProgressFn;
use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

/// A test build (scripts/release.ps1 -Test) installs next to your own Gravity
/// as "Gravity Client Test". It never updates: a release would install over
/// the real "Gravity Client".
const TEST: bool = option_env!("GRAVITY_TEST").is_some();

/// Same shape as the personal updater's status, so the UI handles both.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub version: &'static str,
    /// When this build was made (unix seconds).
    pub built: u64,
    pub source: String,
    /// "current", "ready" (a newer release is out), "offline" (couldn't
    /// reach GitHub) or "test" (a test build, which doesn't update).
    pub state: &'static str,
    pub changed: Vec<String>,
    pub changed_count: usize,
    pub last_change: Option<u64>,
    /// The newer release's version and notes, when state is "ready".
    pub new_version: Option<String>,
    pub notes: Option<String>,
    pub error: Option<String>,
}

fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    let mut b = app.updater_builder();
    // For testing against a local latest.json.
    if let Ok(url) = std::env::var("GRAVITY_UPDATE_URL") {
        let url = url.parse().map_err(|e| format!("GRAVITY_UPDATE_URL: {e}"))?;
        b = b.endpoints(vec![url]).map_err(|e| e.to_string())?;
    }
    b.build().map_err(|e| e.to_string())
}

/// A build run from cargo's target folder isn't installed, so it can't be
/// replaced: it only downloads and checks the update.
fn is_dev() -> bool {
    std::env::current_exe()
        .unwrap_or_default()
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("target"))
}

pub async fn status(app: &AppHandle) -> Status {
    let mut s = Status {
        version: env!("CARGO_PKG_VERSION"),
        built: env!("GRAVITY_BUILT").parse().unwrap_or(0),
        source: "GitHub".into(),
        state: "current",
        changed: Vec::new(),
        changed_count: 0,
        last_change: None,
        new_version: None,
        notes: None,
        error: None,
    };
    if TEST {
        s.state = "test";
        return s;
    }
    let check = match updater(app) {
        Ok(u) => u.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    match check {
        Ok(Some(up)) => {
            s.state = "ready";
            s.new_version = Some(up.version.clone());
            s.notes = up.body.clone().filter(|b| !b.trim().is_empty());
        }
        Ok(None) => {}
        Err(e) => {
            s.state = "offline";
            s.error = Some(e);
        }
    }
    s
}

/// Downloads the new release, checks its signature, installs it and opens
/// Gravity again.
pub async fn start(app: AppHandle, progress: ProgressFn) -> Result<(), String> {
    if TEST {
        return Err("This is a test build: it doesn't update".into());
    }
    let up = updater(&app)?
        .check()
        .await
        .map_err(|e| format!("Couldn't reach GitHub: {e}"))?
        .ok_or("Gravity is already up to date")?;
    let task = "app-update";
    let label = format!("Downloading Gravity {}", up.version);
    gravity_core::report(&progress, task, label.as_str(), 0, 1);
    let mut got = 0u64;
    let bytes = up
        .download(
            |chunk, total| {
                got += chunk as u64;
                gravity_core::report(&progress, task, label.as_str(), got, total.unwrap_or(0));
            },
            || {},
        )
        .await
        .map_err(|e| format!("The update didn't download or its signature didn't check out: {e}"))?;
    if is_dev() {
        gravity_core::report(&progress, task, "Downloaded and checked (dev build: not installing)", 1, 1);
        return Ok(());
    }
    gravity_core::report(&progress, task, "Installing", 1, 1);
    up.install(bytes).map_err(|e| format!("Couldn't install the update: {e}"))?;
    app.restart();
}
