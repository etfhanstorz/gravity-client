//! Keeps a Lunar-imported profile's mods in step with Lunar.
//!
//! The profile's `mods` folder becomes a directory junction to the Lunar
//! profile's `mods` folder, so adding, removing, updating or switching off a
//! mod in Gravity is the same change in Lunar (and the other way round). There
//! is one copy of every jar, so the two can't drift apart.
//!
//! Fabric API stays out of Lunar's folder: Lunar ships its own, and a second
//! copy would clash. Gravity keeps it in `gravity-mods/` next to the game
//! folder's `mods` and hands it to Fabric with `-Dfabric.addMods` when Gravity
//! itself starts the game (see `launch`).

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::install::Loader;
use crate::profiles::{self, Profile};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Status {
    /// Not a Lunar import.
    NotLunar,
    /// Imported from Lunar, but using its own copy of the mods.
    Off { lunar: String },
    /// Sharing Lunar's mods folder.
    On { lunar: String },
    /// Sync is on but the Lunar profile folder no longer exists.
    Missing { lunar: String },
}

/// The Lunar profile's mods folder, for a profile imported from Lunar.
pub fn lunar_mods(p: &Profile) -> Option<PathBuf> {
    p.imported_from
        .as_ref()
        .map(|f| PathBuf::from(f).join("mods"))
}

/// Gravity-only mods for a synced profile (Fabric API).
pub fn extra_mods_dir(id: &str) -> PathBuf {
    profiles::game_dir(id).join("gravity-mods")
}

/// True for symlinks and junctions (std reports both as symlinks on Windows).
pub fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Whether sync should be on: imported profiles sync unless switched off.
pub fn wanted(p: &Profile) -> bool {
    p.imported_from.is_some() && p.lunar_sync != Some(false)
}

pub fn status(p: &Profile) -> Status {
    let Some(lunar) = lunar_mods(p) else {
        return Status::NotLunar;
    };
    let shown = lunar.display().to_string();
    let mods = profiles::mods_dir(&p.id);
    if is_link(&mods) {
        if lunar.parent().is_some_and(|d| d.is_dir()) {
            Status::On { lunar: shown }
        } else {
            Status::Missing { lunar: shown }
        }
    } else if wanted(p) && !lunar.parent().is_some_and(|d| d.is_dir()) {
        Status::Missing { lunar: shown }
    } else {
        Status::Off { lunar: shown }
    }
}

fn is_fabric_api(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("fabric-api-") && (n.ends_with(".jar") || n.ends_with(".jar.disabled"))
}

fn base(name: &str) -> &str {
    name.strip_suffix(".disabled").unwrap_or(name)
}

/// Top-level mod files in a folder.
fn mod_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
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
        .collect()
}

#[cfg(windows)]
fn make_junction(link: &Path, target: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Junctions need no admin rights or Developer Mode, unlike symlinks.
    let out = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("running mklink")?;
    if !out.status.success() {
        bail!(
            "Couldn't link the mods folder to Lunar: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(not(windows))]
fn make_junction(link: &Path, target: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}

/// Removes the link itself, never what it points to.
fn remove_link(path: &Path) -> Result<()> {
    if is_link(path) {
        // On Windows a junction is removed like an (empty) folder; the target
        // is not touched. Elsewhere it's a symlink file.
        std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))?;
    }
    Ok(())
}

/// Turns sync on: mods Gravity has that Lunar doesn't are added to Lunar's
/// folder (matched by mod id, then file name, so an older copy never lands
/// next to Lunar's newer one), then the profile's `mods` becomes a link to it.
/// Nothing already in Lunar's folder is changed or removed. Returns the mods
/// that were added to Lunar.
pub fn link(p: &mut Profile) -> Result<Vec<String>> {
    let Some(lunar) = lunar_mods(p) else {
        bail!("This profile wasn't imported from Lunar");
    };
    if !lunar.parent().is_some_and(|d| d.is_dir()) {
        bail!(
            "The Lunar profile folder is gone: {}",
            lunar.parent().unwrap_or(&lunar).display()
        );
    }
    std::fs::create_dir_all(&lunar)?;
    let mods = profiles::mods_dir(&p.id);
    let mut added = Vec::new();

    if is_link(&mods) {
        let points_at = std::fs::read_link(&mods).ok();
        let same = points_at.is_some_and(|t| same_dir(&t, &lunar));
        if same {
            p.lunar_sync = Some(true);
            profiles::save(p)?;
            return Ok(added);
        }
        remove_link(&mods)?;
    }

    if mods.is_dir() {
        let extra = extra_mods_dir(&p.id);
        let lunar_files = mod_files(&lunar);
        let lunar_names: HashSet<String> = lunar_files
            .iter()
            .map(|f| base(&f.file_name().unwrap().to_string_lossy()).to_lowercase())
            .collect();
        let lunar_ids: HashSet<String> = lunar_files
            .iter()
            .filter_map(|f| crate::mods::read_mod(f).id)
            .collect();
        for f in mod_files(&mods) {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if is_fabric_api(&name) {
                if p.loader == Loader::Fabric {
                    std::fs::create_dir_all(&extra)?;
                    std::fs::copy(&f, extra.join(&name))?;
                }
                continue;
            }
            if lunar_names.contains(&base(&name).to_lowercase()) {
                continue;
            }
            if crate::mods::read_mod(&f)
                .id
                .is_some_and(|id| lunar_ids.contains(&id))
            {
                continue;
            }
            std::fs::copy(&f, lunar.join(&name))
                .with_context(|| format!("copying {name} to Lunar"))?;
            added.push(name);
        }
        // Keep Gravity's old copy aside rather than deleting it.
        let backup = profiles::game_dir(&p.id).join("mods.before-lunar-sync");
        if backup.exists() && !is_link(&backup) {
            std::fs::remove_dir_all(&backup)?;
        }
        std::fs::rename(&mods, &backup).context("moving Gravity's mods folder aside")?;
    }

    std::fs::create_dir_all(profiles::game_dir(&p.id))?;
    make_junction(&mods, &lunar)?;
    p.lunar_sync = Some(true);
    profiles::save(p)?;
    Ok(added)
}

/// Turns sync off: the profile gets its own copy of Lunar's mods (Lunar's
/// folder is left as it is), plus Fabric API back from `gravity-mods`.
#[cfg(feature = "personal")]
pub fn unlink(p: &mut Profile) -> Result<()> {
    let mods = profiles::mods_dir(&p.id);
    if is_link(&mods) {
        let target = std::fs::read_link(&mods).ok();
        remove_link(&mods)?;
        std::fs::create_dir_all(&mods)?;
        if let Some(t) = target {
            for f in mod_files(&t) {
                let _ = std::fs::copy(&f, mods.join(f.file_name().unwrap()));
            }
        }
    }
    let extra = extra_mods_dir(&p.id);
    for f in mod_files(&extra) {
        let _ = std::fs::rename(&f, mods.join(f.file_name().unwrap()));
    }
    p.lunar_sync = Some(false);
    profiles::save(p)?;
    Ok(())
}

/// Links every imported profile that should sync but isn't yet (profiles
/// imported before sync existed). Returns (profile name, mods added to Lunar).
#[cfg(feature = "personal")]
pub fn sync_all() -> Vec<(String, Result<Vec<String>>)> {
    let mut out = Vec::new();
    for mut p in profiles::list().unwrap_or_default() {
        if !wanted(&p) || is_link(&profiles::mods_dir(&p.id)) {
            continue;
        }
        if !lunar_mods(&p)
            .and_then(|m| m.parent().map(Path::is_dir))
            .unwrap_or(false)
        {
            continue; // Lunar profile deleted: leave Gravity's copy alone.
        }
        let r = link(&mut p);
        out.push((p.name.clone(), r));
    }
    out
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
        s.trim_start_matches(r"\\?\")
            .trim_end_matches('\\')
            .to_string()
    };
    norm(a) == norm(b) || matches!((dunce(a), dunce(b)), (Some(x), Some(y)) if x == y)
}

fn dunce(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok()
}

/// `-Dfabric.addMods` for Gravity's own launches of a synced Fabric profile.
pub fn add_mods_arg(p: &Profile) -> Option<String> {
    if p.loader != Loader::Fabric || !is_link(&profiles::mods_dir(&p.id)) {
        return None;
    }
    let extra = extra_mods_dir(&p.id);
    mod_files(&extra)
        .iter()
        .any(|f| !f.to_string_lossy().ends_with(".disabled"))
        .then(|| format!("-Dfabric.addMods={}", extra.display()))
}

/// The Lunar profile's game folder, for a synced profile, so shaders and
/// resource packs installed in Gravity show up when Lunar runs the game.
/// Lunar's own version profiles play from `.minecraft`; modpack profiles from
/// their profile folder (see `lunar::game_dir_of`).
pub fn lunar_game_dir(p: &Profile) -> Option<PathBuf> {
    if !wanted(p) {
        return None;
    }
    let folder = p.imported_from.as_ref()?;
    crate::lunar::game_dir_of(folder).filter(|d| d.is_dir())
}
