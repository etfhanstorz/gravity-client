//! Version lists from Mojang and Fabric.

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

use crate::{is_supported_version, net, paths};

const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const FABRIC_META: &str = "https://meta.fabricmc.net/v2";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: Option<String>,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct Manifest {
    versions: Vec<ManifestEntry>,
}

/// Mojang's version list, cached on disk so the launcher works offline.
pub async fn manifest() -> Result<Vec<ManifestEntry>> {
    let cache = paths::cache().join("version_manifest_v2.json");
    match net::get_json::<Manifest>(MANIFEST).await {
        Ok(m) => {
            let _ = std::fs::create_dir_all(paths::cache());
            let _ = std::fs::write(&cache, serde_json::to_vec(&m)?);
            Ok(m.versions)
        }
        Err(e) => {
            let bytes = std::fs::read(&cache).map_err(|_| e)?;
            Ok(serde_json::from_slice::<Manifest>(&bytes)?.versions)
        }
    }
}

/// Every release, newest first; with `include_snapshots`, also snapshots and
/// the old Alpha and Beta versions.
pub async fn supported(include_snapshots: bool) -> Result<Vec<ManifestEntry>> {
    Ok(manifest()
        .await?
        .into_iter()
        .filter(|v| is_supported_version(&v.id))
        .filter(|v| include_snapshots || v.kind == "release")
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct VanillaVersion {
    pub id: String,
    /// "release", "snapshot", "april_fools", "old_beta" or "old_alpha".
    pub kind: String,
    pub release_time: String,
    /// Kept for older UIs: every version is playable now.
    pub playable: bool,
    pub note: Option<String>,
}

/// April Fools versions are "snapshots" released around April 1 with a joke id
/// (`24w14potato`, `3D Shareware v1.34`). From 26.x, normal snapshots are named
/// `26.2-snapshot-1`, so any `26w14a`-style id then is a joke too.
pub fn is_april_fools(v: &ManifestEntry) -> bool {
    let date = v.release_time.get(5..10).unwrap_or("");
    if v.kind != "snapshot" || !matches!(date, "03-31" | "04-01" | "04-02") {
        return false;
    }
    let id = v.id.to_ascii_lowercase();
    // 2015's "Love and Hugs" update looks like a normal weekly snapshot.
    if id == "15w14a" {
        return true;
    }
    // Pre-releases and release candidates of real versions ("1.RV-Pre1" was a joke).
    let head = id.split('-').next().unwrap_or("");
    if id.contains('-') && head.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return false;
    }
    let b = id.as_bytes();
    let weekly = b.len() == 6
        && b[..2].iter().all(u8::is_ascii_digit)
        && b[2] == b'w'
        && b[3..5].iter().all(u8::is_ascii_digit)
        && b[5].is_ascii_lowercase();
    let year: u32 = v
        .release_time
        .get(..4)
        .and_then(|y| y.parse().ok())
        .unwrap_or(0);
    !weekly || year >= 2026
}

/// Everything the Vanilla page lists: every release, the April Fools versions
/// and the old Alpha and Beta versions (plus snapshots if asked), newest first.
pub async fn vanilla(include_snapshots: bool) -> Result<Vec<VanillaVersion>> {
    let mut out = Vec::new();
    for v in manifest().await? {
        let fools = is_april_fools(&v);
        let old = v.kind == "old_alpha" || v.kind == "old_beta";
        if !fools && !old && !(include_snapshots || v.kind == "release") {
            continue;
        }
        out.push(VanillaVersion {
            kind: if fools {
                "april_fools".into()
            } else {
                v.kind.clone()
            },
            note: None,
            id: v.id,
            release_time: v.release_time,
            playable: true,
        });
    }
    Ok(out)
}

pub async fn find(id: &str) -> Result<ManifestEntry> {
    manifest()
        .await?
        .into_iter()
        .find(|v| v.id == id)
        .ok_or_else(|| anyhow!("Minecraft {id} isn't in Mojang's version list"))
}

#[derive(Debug, Deserialize)]
struct FabricLoaderEntry {
    loader: FabricLoader,
}
#[derive(Debug, Deserialize)]
struct FabricLoader {
    version: String,
    stable: bool,
}

/// Newest stable Fabric loader for a game version (None if Fabric doesn't support it yet).
pub async fn latest_fabric_loader(game: &str) -> Result<Option<String>> {
    let list: Vec<FabricLoaderEntry> =
        net::get_json(&format!("{FABRIC_META}/versions/loader/{game}")).await?;
    Ok(list
        .iter()
        .find(|e| e.loader.stable)
        .or(list.first())
        .map(|e| e.loader.version.clone()))
}

pub async fn fabric_profile(game: &str, loader: &str) -> Result<serde_json::Value> {
    net::get_json(&format!(
        "{FABRIC_META}/versions/loader/{game}/{loader}/profile/json"
    ))
    .await
    .context("fetching Fabric profile")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(id: &str, kind: &str, t: &str) -> ManifestEntry {
        ManifestEntry {
            id: id.into(),
            kind: kind.into(),
            url: String::new(),
            sha1: None,
            release_time: t.into(),
        }
    }
    #[test]
    fn april_fools() {
        for (id, t) in [
            ("26w14a", "2026-04-01T10:00:00+00:00"),
            ("25w14craftmine", "2025-04-01T12:00:00+00:00"),
            ("24w14potato", "2024-04-01T12:00:00+00:00"),
            ("23w13a_or_b", "2023-04-01T12:00:00+00:00"),
            ("3D Shareware v1.34", "2019-04-01T11:00:00+00:00"),
            ("1.RV-Pre1", "2016-03-31T14:00:00+00:00"),
            ("15w14a", "2015-04-01T10:00:00+00:00"),
        ] {
            assert!(is_april_fools(&e(id, "snapshot", t)), "{id}");
        }
        for (id, kind, t) in [
            ("22w13a", "snapshot", "2022-03-31T14:00:00+00:00"),
            ("20w14a", "snapshot", "2020-04-02T14:00:00+00:00"),
            ("26.1.1-rc-1", "snapshot", "2026-03-31T14:00:00+00:00"),
            ("1.21.5", "release", "2025-04-01T12:00:00+00:00"),
        ] {
            assert!(!is_april_fools(&e(id, kind, t)), "{id}");
        }
    }
}
