//! Mods in a profile: list, switch on/off, remove.
//!
//! A disabled mod is `name.jar.disabled` (same convention Lunar, Prism and
//! Modrinth use, so imported profiles keep their state). The game reads its mod
//! list once at startup, so changes made while it runs are picked up by
//! "Restart with changes", which saves, closes and reopens the game where you were.
//! If Windows has a file locked, the change is queued and applied when the game exits.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::profiles;

#[derive(Debug, Clone, Serialize)]
pub struct ModInfo {
    pub file: String,
    pub enabled: bool,
    pub id: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub size: u64,
    /// data: URL of the mod's icon, if it has a small one.
    pub icon: Option<String>,
    pub pending: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum PendingOp {
    Enable { file: String },
    Disable { file: String },
    Remove { file: String },
}

fn pending_file(profile: &str) -> PathBuf {
    profiles::dir(profile).join("pending-mods.json")
}

pub fn pending(profile: &str) -> Vec<PendingOp> {
    std::fs::read(pending_file(profile))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_pending(profile: &str, ops: &[PendingOp]) -> Result<()> {
    if ops.is_empty() {
        let _ = std::fs::remove_file(pending_file(profile));
        return Ok(());
    }
    std::fs::write(pending_file(profile), serde_json::to_vec_pretty(ops)?)?;
    Ok(())
}

fn base_name(file: &str) -> &str {
    file.strip_suffix(".disabled").unwrap_or(file)
}

fn icon_data_url(zip: &mut zip::ZipArchive<std::fs::File>, path: &str) -> Option<String> {
    let mut f = zip.by_name(path.trim_start_matches('/')).ok()?;
    if f.size() > 256 * 1024 {
        return None;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(format!("data:image/png;base64,{}", b64(&buf)))
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = match chunk.len() {
            3 => (chunk[0] as u32) << 16 | (chunk[1] as u32) << 8 | chunk[2] as u32,
            2 => (chunk[0] as u32) << 16 | (chunk[1] as u32) << 8,
            _ => (chunk[0] as u32) << 16,
        };
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn read_mod(path: &Path) -> ModInfo {
    let file = path.file_name().unwrap().to_string_lossy().to_string();
    let enabled = !file.ends_with(".disabled");
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
    let mut info = ModInfo {
        name: base_name(&file).trim_end_matches(".jar").to_string(),
        file,
        enabled,
        id: None,
        version: None,
        description: None,
        authors: Vec::new(),
        size,
        icon: None,
        pending: None,
    };
    let Ok(f) = std::fs::File::open(path) else {
        return info;
    };
    let Ok(mut zip) = zip::ZipArchive::new(f) else {
        return info;
    };
    let meta: Option<serde_json::Value> = zip.by_name("fabric.mod.json").ok().and_then(|mut e| {
        let mut s = String::new();
        e.read_to_string(&mut s).ok()?;
        // Some mods put raw newlines inside strings; strip control chars before parsing.
        let cleaned: String = s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        serde_json::from_str(&cleaned).ok()
    });
    if let Some(m) = meta {
        info.id = m["id"].as_str().map(String::from);
        if let Some(n) = m["name"].as_str() {
            info.name = n.to_string();
        }
        info.version = m["version"].as_str().map(String::from);
        info.description = m["description"].as_str().map(String::from);
        if let Some(a) = m["authors"].as_array() {
            info.authors = a
                .iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(String::from)
                        .or_else(|| x["name"].as_str().map(String::from))
                })
                .collect();
        }
        let icon = match &m["icon"] {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(o) => {
                o.values().last().and_then(|v| v.as_str()).map(String::from)
            }
            _ => None,
        };
        if let Some(icon) = icon {
            info.icon = icon_data_url(&mut zip, &icon);
        }
    } else {
        read_forge_toml(&mut zip, &mut info);
    }
    info
}

/// Forge / NeoForge mods: META-INF/(neoforge.)mods.toml.
fn read_forge_toml(zip: &mut zip::ZipArchive<std::fs::File>, info: &mut ModInfo) {
    let text = ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"]
        .iter()
        .find_map(|n| {
            let mut e = zip.by_name(n).ok()?;
            let mut s = String::new();
            e.read_to_string(&mut s).ok()?;
            Some(s)
        });
    let Some(t) = text.and_then(|t| t.parse::<toml::Table>().ok()) else {
        return;
    };
    let Some(m) = t
        .get("mods")
        .and_then(|m| m.as_array())
        .and_then(|a| a.first())
        .and_then(|m| m.as_table())
    else {
        return;
    };
    let s = |k: &str| {
        m.get(k)
            .and_then(|v| v.as_str())
            .map(|v| v.trim().to_string())
    };
    info.id = s("modId");
    if let Some(n) = s("displayName") {
        info.name = n;
    }
    info.description = s("description").map(|d| d.split_whitespace().collect::<Vec<_>>().join(" "));
    info.version = s("version").and_then(|v| {
        if v.contains("${file.jarVersion}") {
            manifest_version(zip)
        } else {
            Some(v)
        }
    });
    if let Some(a) =
        s("authors").or_else(|| t.get("authors").and_then(|v| v.as_str()).map(String::from))
    {
        info.authors = a
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect();
    }
    let logo =
        s("logoFile").or_else(|| t.get("logoFile").and_then(|v| v.as_str()).map(String::from));
    if let Some(logo) = logo {
        info.icon = icon_data_url(zip, &logo);
    }
}

fn manifest_version(zip: &mut zip::ZipArchive<std::fs::File>) -> Option<String> {
    let mut e = zip.by_name("META-INF/MANIFEST.MF").ok()?;
    let mut s = String::new();
    e.read_to_string(&mut s).ok()?;
    s.lines()
        .find_map(|l| l.strip_prefix("Implementation-Version:"))
        .map(|v| v.trim().to_string())
}

pub fn list(profile: &str) -> Result<Vec<ModInfo>> {
    let dir = profiles::mods_dir(profile);
    std::fs::create_dir_all(&dir)?;
    let pend = pending(profile);
    let mut out: Vec<ModInfo> = std::fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            p.is_file() && (n.ends_with(".jar") || n.ends_with(".jar.disabled"))
        })
        .map(|p| read_mod(&p))
        .collect();
    for m in &mut out {
        m.pending = pend.iter().find_map(|op| match op {
            PendingOp::Enable { file } if file == &m.file => Some("enable".into()),
            PendingOp::Disable { file } if file == &m.file => Some("disable".into()),
            PendingOp::Remove { file } if file == &m.file => Some("remove".into()),
            _ => None,
        });
    }
    out.sort_by_key(|m| m.name.to_lowercase());
    Ok(out)
}

fn apply(profile: &str, op: &PendingOp) -> std::io::Result<()> {
    let dir = profiles::mods_dir(profile);
    match op {
        PendingOp::Enable { file } => std::fs::rename(dir.join(file), dir.join(base_name(file))),
        PendingOp::Disable { file } => std::fs::rename(
            dir.join(file),
            dir.join(format!("{}.disabled", base_name(file))),
        ),
        PendingOp::Remove { file } => {
            let trash = profiles::dir(profile).join("removed-mods");
            std::fs::create_dir_all(&trash)?;
            std::fs::rename(dir.join(file), trash.join(file))
        }
    }
}

/// Result of a change: applied right away, or queued until the game lets go of the file.
#[derive(Debug, Serialize)]
pub struct Change {
    pub applied: bool,
}

fn change(profile: &str, op: PendingOp) -> Result<Change> {
    let file = match &op {
        PendingOp::Enable { file } | PendingOp::Disable { file } | PendingOp::Remove { file } => {
            file.clone()
        }
    };
    if !profiles::mods_dir(profile).join(&file).exists() {
        bail!("{file} isn't in this profile's mods folder");
    }
    let mut ops = pending(profile);
    ops.retain(|o| !matches!(o, PendingOp::Enable { file: f } | PendingOp::Disable { file: f } | PendingOp::Remove { file: f } if *f == file));
    match apply(profile, &op) {
        Ok(()) => {
            save_pending(profile, &ops)?;
            Ok(Change { applied: true })
        }
        Err(_) => {
            ops.push(op);
            save_pending(profile, &ops)?;
            Ok(Change { applied: false })
        }
    }
}

pub fn set_enabled(profile: &str, file: &str, enabled: bool) -> Result<Change> {
    let is_enabled = !file.ends_with(".disabled");
    if is_enabled == enabled {
        return Ok(Change { applied: true });
    }
    let op = if enabled {
        PendingOp::Enable { file: file.into() }
    } else {
        PendingOp::Disable { file: file.into() }
    };
    change(profile, op)
}

pub fn remove(profile: &str, file: &str) -> Result<Change> {
    change(profile, PendingOp::Remove { file: file.into() })
}

/// Called when the game exits and before launch.
pub fn apply_pending(profile: &str) -> Result<usize> {
    let ops = pending(profile);
    let mut left = Vec::new();
    let mut applied = 0;
    for op in ops {
        match apply(profile, &op) {
            Ok(()) => applied += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => left.push(op),
        }
    }
    save_pending(profile, &left)?;
    Ok(applied)
}

/// Names of enabled mod files, used to tell whether the running game is out of date.
pub fn enabled_set(profile: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(profiles::mods_dir(profile))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.to_lowercase().ends_with(".jar"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64() {
        assert_eq!(super::b64(b"Man"), "TWFu");
        assert_eq!(super::b64(b"Ma"), "TWE=");
        assert_eq!(super::b64(b"M"), "TQ==");
    }
}
