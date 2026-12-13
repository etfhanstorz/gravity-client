//! Launcher settings, including the theme the UI edits.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Azure app (client) id used for Microsoft sign-in. See README.
    pub ms_client_id: String,
    pub memory_mb: u32,
    pub jvm_args: String,
    pub show_snapshots: bool,
    /// "keep" | "minimize"
    pub after_launch: String,
    /// Play opens the Lunar Client launcher instead of starting Minecraft
    /// from Gravity (for testing until Mojang approves the app ID).
    pub play_with_lunar: bool,
    /// Update mods and fix compatibility problems before each launch.
    pub auto_update_mods: bool,
    /// Free-form theme object owned by the UI (colors, gradients, layout).
    pub theme: serde_json::Value,
    pub saved_themes: Vec<serde_json::Value>,
    pub stream: StreamSettings,
    pub ai: AiSettings,
    /// Your CurseForge API key (console.curseforge.com). Never sent to the UI;
    /// `has_curseforge_key` says whether one is saved.
    pub curseforge_key: String,
    #[serde(skip_deserializing)]
    pub has_curseforge_key: bool,
}

/// Your own AI server for the built-in assistant (see ai.rs).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub url: String,
    pub models_url: String,
    pub model: String,
    /// Largest question to send, in bytes (your server takes up to 4096).
    pub max_bytes: usize,
    /// Let the model reason before answering (slower). Off: Gravity asks it
    /// to answer straight away (`/no_think`) and hides any reasoning text.
    pub think: bool,
    /// Never sent to the UI; `has_token` says whether one is saved.
    pub token: String,
    #[serde(skip_deserializing)]
    pub has_token: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            // Your own server: set in Settings → AI.
            url: String::new(),
            models_url: String::new(),
            model: "gemma4:12b".into(),
            max_bytes: 4000,
            think: false,
            token: String::new(),
            has_token: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamSettings {
    /// Local port the stream server listens on (127.0.0.1 only).
    pub port: u16,
    /// Tailnet HTTPS port `tailscale serve` publishes it on.
    pub https_port: u16,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub max_height: u32,
    /// PIN the web app asks for. Generated on first run.
    pub pin: String,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            port: 7420,
            https_port: 7443,
            fps: 60,
            bitrate_kbps: 10_000,
            max_height: 720,
            pin: String::new(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ms_client_id: String::new(),
            memory_mb: 4096,
            jvm_args: "-XX:+UseZGC -XX:+ZGenerational".into(),
            show_snapshots: false,
            after_launch: "keep".into(),
            play_with_lunar: true,
            auto_update_mods: true,
            theme: serde_json::Value::Null,
            saved_themes: Vec::new(),
            stream: StreamSettings::default(),
            ai: AiSettings::default(),
            curseforge_key: String::new(),
            has_curseforge_key: false,
        }
    }
}

fn file() -> std::path::PathBuf {
    paths::root().join("settings.json")
}

pub fn load() -> Settings {
    let mut s: Settings = std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if s.stream.pin.is_empty() {
        let n = uuid::Uuid::new_v4().as_u128() % 1_000_000;
        s.stream.pin = format!("{n:06}");
        let _ = save(&s);
    }
    s
}

pub fn save(s: &Settings) -> Result<()> {
    std::fs::create_dir_all(paths::root())?;
    std::fs::write(file(), serde_json::to_vec_pretty(s)?)?;
    Ok(())
}
