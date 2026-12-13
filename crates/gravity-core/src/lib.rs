//! Gravity Client core: everything the launcher does that isn't UI.
//!
//! Layout on disk (under `%APPDATA%\GravityClient`):
//! - `versions/`, `libraries/`, `assets/`, `runtimes/`: shared game files
//! - `instances/<id>/instance.json` + `instances/<id>/.minecraft/`: one per profile
//! - `settings.json`, `accounts.json`

#[cfg(feature = "personal")]
pub mod ai;
pub mod auth;
pub mod compat;
#[cfg(feature = "personal")]
pub mod curseforge;
pub mod forge;
#[cfg(feature = "personal")]
pub mod game_log;
pub mod install;
pub mod java;
pub mod launch;
pub mod lunar;
pub mod lunar_sync;
pub mod modpacks;
pub mod modrinth;
pub mod mods;
pub mod net;
pub mod news;
pub mod paths;
pub mod profiles;
pub mod settings;
pub mod version_json;
pub mod versions;

use serde::Serialize;
use std::sync::Arc;

/// Progress of a long task, forwarded to the UI.
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub task: String,
    pub message: String,
    pub done: u64,
    pub total: u64,
}

pub type ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>;

pub fn report(p: &ProgressFn, task: &str, message: impl Into<String>, done: u64, total: u64) {
    p(Progress {
        task: task.to_string(),
        message: message.into(),
        done,
        total,
    });
}

pub fn no_progress() -> ProgressFn {
    Arc::new(|_| {})
}

/// True for anything that names a Minecraft version Gravity can run, which is
/// all of them: `26.4`, `1.21.5-rc1`, `1.8.9`, `24w14potato`, `b1.7.3`,
/// `rd-132211`... False for words that sit in version lists next to them
/// ("Fabric", "Client", "Java 17").
pub fn is_supported_version(id: &str) -> bool {
    let id = id.trim();
    if id.starts_with(|c: char| c.is_ascii_digit()) {
        return !id.to_ascii_lowercase().starts_with("java");
    }
    ["a1.", "b1.", "c0.", "rd-", "inf-", "in-"]
        .iter()
        .any(|p| id.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_filter() {
        for v in [
            "26.1",
            "26.4.1-rc-1",
            "27.2",
            "1.21.11",
            "1.20.1",
            "1.21.5-rc1",
            "1.19.4",
            "1.8.9",
            "1.7.10",
            "25w14a",
            "24w14potato",
            "3D Shareware v1.34",
            "b1.7.3",
            "a1.2.6",
            "c0.30_01c",
            "rd-132211",
            "inf-20100618",
        ] {
            assert!(is_supported_version(v), "{v}");
        }
        for v in [
            "Fabric", "Forge", "Client", "Server", "Java 17", "NeoForge", "",
        ] {
            assert!(!is_supported_version(v), "{v}");
        }
    }
}
