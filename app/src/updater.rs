//! Gravity's own updater. Gravity is built from its source folder by
//! scripts/install.ps1, so an update is that folder having changed since this
//! build: the build records a fingerprint of every source file (build.rs), and
//! this compares it with the folder now. Updating runs the install script in
//! its own window: it builds, closes Gravity, swaps the app and opens it again.

use serde::Serialize;
use std::path::PathBuf;

use crate::fingerprint;

const BUILT_MANIFEST: &str = include_str!(concat!(env!("OUT_DIR"), "/source-manifest.txt"));

pub fn source_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default()
}

fn script() -> PathBuf {
    source_root().join("scripts").join("install.ps1")
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub version: &'static str,
    /// When this build was made (unix seconds).
    pub built: u64,
    pub source: String,
    /// "current", "ready" (an update is waiting), "no_source" (the source
    /// folder or install script isn't there) or "dev" (running from cargo).
    pub state: &'static str,
    /// Changed, new and removed files, at most 40.
    pub changed: Vec<String>,
    pub changed_count: usize,
    /// When the newest change was saved (unix seconds), so the UI can wait
    /// until edits settle before offering the update.
    pub last_change: Option<u64>,
}

pub fn status() -> Status {
    let root = source_root();
    let mut s = Status {
        version: env!("CARGO_PKG_VERSION"),
        built: env!("GRAVITY_BUILT").parse().unwrap_or(0),
        source: root.display().to_string(),
        state: "current",
        changed: Vec::new(),
        changed_count: 0,
        last_change: None,
    };
    if !script().is_file() || !root.join("Cargo.toml").is_file() {
        s.state = "no_source";
        return s;
    }
    let built: std::collections::HashMap<String, u64> =
        fingerprint::from_text(BUILT_MANIFEST).into_iter().collect();
    let now = fingerprint::manifest(&root);
    let mut changed = Vec::new();
    for (path, h) in &now {
        match built.get(path) {
            Some(b) if b == h => {}
            Some(_) => changed.push(path.clone()),
            None => changed.push(format!("{path} (new)")),
        }
        if built.get(path) != Some(h) {
            let t = std::fs::metadata(root.join(path))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            s.last_change = s.last_change.max(t);
        }
    }
    let have: std::collections::HashSet<&String> = now.iter().map(|(p, _)| p).collect();
    for p in built.keys().filter(|p| !have.contains(p)) {
        changed.push(format!("{p} (removed)"));
    }
    changed.sort();
    s.changed_count = changed.len();
    changed.truncate(40);
    s.changed = changed;
    let exe = std::env::current_exe().unwrap_or_default();
    let dev = exe
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("target"));
    s.state = if dev {
        "dev"
    } else if s.changed_count > 0 {
        "ready"
    } else {
        "current"
    };
    s
}

/// Opens a window that runs the install script. If the build fails, the window
/// stays open with the error and Gravity keeps running.
pub fn start() -> Result<(), String> {
    let script = script();
    if !script.is_file() {
        return Err(format!(
            "Gravity's source folder isn't at {} any more",
            source_root().display()
        ));
    }
    let path = script.display().to_string().replace('\'', "''");
    let cmd = format!(
        "$host.UI.RawUI.WindowTitle = 'Updating Gravity'; \
         try {{ & '{path}' -FromGravity }} \
         catch {{ Write-Host $_ -ForegroundColor Red; Read-Host 'The update stopped and Gravity was left as it was. Press Enter to close' }}"
    );
    let spawn = |shell: &str| {
        let mut c = std::process::Command::new(shell);
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &cmd])
            .current_dir(source_root());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Its own console window, which outlives Gravity closing.
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            c.creation_flags(CREATE_NEW_CONSOLE);
        }
        c.spawn()
    };
    spawn("pwsh")
        .or_else(|_| spawn("powershell"))
        .map(|_| ())
        .map_err(|e| format!("Couldn't start PowerShell: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_changes() {
        let m = fingerprint::manifest(&source_root());
        assert!(m.iter().any(|(p, _)| p == "ui/app.js"));
        assert!(
            m.iter()
                .any(|(p, _)| p == "crates/gravity-core/src/compat.rs")
        );
        assert!(
            !m.iter()
                .any(|(p, _)| p.contains("examples") || p.starts_with("target"))
        );
        assert_eq!(fingerprint::from_text(&fingerprint::to_text(&m)), m);

        // Right after a build, nothing has changed.
        let s = status();
        assert_eq!(s.changed_count, 0, "{:?}", s.changed);
        assert_eq!(s.state, "dev");

        // A new source file shows up as an update.
        let tmp = source_root().join("ui").join("zz-updater-test.tmp");
        std::fs::write(&tmp, "x").unwrap();
        let s = status();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(s.changed, vec!["ui/zz-updater-test.tmp (new)".to_string()]);
        assert!(s.last_change.is_some());
    }
}
