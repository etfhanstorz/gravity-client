//! Profiles (instances): each has its own game folder, mods and settings.

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::install::Loader;
use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub game_version: String,
    #[serde(default)]
    pub loader: Loader,
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub last_played: Option<u64>,
    #[serde(default)]
    pub memory_mb: Option<u32>,
    #[serde(default)]
    pub jvm_args: Option<String>,
    #[serde(default)]
    pub imported_from: Option<String>,
    /// Where the player was when the game last closed, for "restart with changes".
    #[serde(default)]
    pub last_world: Option<String>,
    #[serde(default)]
    pub last_server: Option<String>,
    /// Lunar Client profile id Play uses when "Play opens Lunar Client" is on.
    /// None = pick one automatically (see `lunar::pick_launch_profile`).
    #[serde(default)]
    pub lunar_profile: Option<String>,
    /// Share the Lunar profile's mods folder (see `lunar_sync`). None = on for
    /// Lunar imports.
    #[serde(default)]
    pub lunar_sync: Option<bool>,
    /// Set when the profile was installed from a Modrinth modpack.
    #[serde(default)]
    pub modpack: Option<ModpackInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModpackInfo {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub title: String,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn dir(id: &str) -> PathBuf {
    paths::instances().join(id)
}

pub fn game_dir(id: &str) -> PathBuf {
    dir(id).join(".minecraft")
}

pub fn mods_dir(id: &str) -> PathBuf {
    game_dir(id).join("mods")
}

fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "profile".into() } else { s }
}

pub fn list() -> Result<Vec<Profile>> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(paths::instances()) else {
        return Ok(out);
    };
    for e in entries.flatten() {
        let file = e.path().join("instance.json");
        if let Ok(bytes) = std::fs::read(&file) {
            if let Ok(p) = serde_json::from_slice::<Profile>(&bytes) {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| {
        b.last_played
            .unwrap_or(b.created)
            .cmp(&a.last_played.unwrap_or(a.created))
    });
    Ok(out)
}

pub fn get(id: &str) -> Result<Profile> {
    let bytes =
        std::fs::read(dir(id).join("instance.json")).map_err(|_| anyhow!("no profile {id}"))?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn save(p: &Profile) -> Result<()> {
    std::fs::create_dir_all(game_dir(&p.id).join("mods"))?;
    std::fs::write(
        dir(&p.id).join("instance.json"),
        serde_json::to_vec_pretty(p)?,
    )?;
    Ok(())
}

pub fn create(name: &str, game_version: &str, loader: Loader) -> Result<Profile> {
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while dir(&id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    let p = Profile {
        id,
        name: name.to_string(),
        game_version: game_version.to_string(),
        loader,
        loader_version: None,
        created: now(),
        last_played: None,
        memory_mb: None,
        jvm_args: None,
        imported_from: None,
        last_world: None,
        last_server: None,
        lunar_profile: None,
        lunar_sync: None,
        modpack: None,
    };
    save(&p)?;
    Ok(p)
}

/// Moves the profile to `instances/.trash` instead of deleting it outright.
pub fn delete(id: &str) -> Result<()> {
    let trash = paths::instances().join(".trash");
    std::fs::create_dir_all(&trash)?;
    // A synced profile's mods folder is a link to Lunar's: drop the link
    // first so nothing that later empties the trash can reach Lunar's mods.
    let mods = mods_dir(id);
    if crate::lunar_sync::is_link(&mods) {
        std::fs::remove_dir(&mods).or_else(|_| std::fs::remove_file(&mods))?;
    }
    std::fs::rename(dir(id), trash.join(format!("{id}-{}", now())))?;
    Ok(())
}
