//! Moving from Lunar Client.
//!
//! Lunar keeps each profile as a full game folder in `~/.lunarclient/profiles/<name>`
//! with the Minecraft version in `game-versions/<ver>`. Lunar supplies Fabric API
//! itself (`overrides/`) and unpacks bundled jars into `mods/dependencies/`, so we
//! copy the player's own files, skip Lunar's internals, and share the mods
//! folder with Lunar (see `lunar_sync`). Lunar's account tokens are never read.

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::install::Loader;
use crate::profiles::{self, Profile};
use crate::{ProgressFn, is_supported_version, report};

/// Lunar-only or throwaway things that shouldn't come along.
const SKIP: &[&str] = &[
    "logs",
    "crash-reports",
    "debug",
    "jfr",
    "game-versions",
    "rewind",
    "downloads",
    "overrides",
    "default",
    "debug-profile.json",
    "fabricloader.log",
    "optionsLC.txt",
    "servers.dat_old",
];

pub fn lunar_root() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join(".lunarclient")
}

#[derive(Debug, Clone, Serialize)]
pub struct LunarProfile {
    pub name: String,
    pub path: String,
    pub game_version: Option<String>,
    pub supported: bool,
    /// "Forge" or "NeoForge" when the profile's mods are for those loaders
    /// (imported with that loader); None for Fabric.
    pub other_loader: Option<String>,
    pub mods: usize,
    pub worlds: usize,
    pub has_options: bool,
    pub already_imported: bool,
}

fn detect_version(dir: &Path, name: &str) -> Option<String> {
    let from_folder = std::fs::read_dir(dir.join("game-versions"))
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .next();
    from_folder.or_else(|| {
        // Names like "26.2" or "mcrender-26.2"
        name.split(['-', '_', ' '])
            .find(|p| p.contains('.') && p.split('.').all(|n| n.parse::<u32>().is_ok()))
            .map(String::from)
    })
}

/// Looks at a few mod jars: if more are Forge/NeoForge than Fabric, says which.
fn detect_other_loader(mods: &Path) -> Option<String> {
    let (mut fabric, mut forge, mut neo) = (0, 0, 0);
    let jars = std::fs::read_dir(mods)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jar"));
    for e in jars.take(12) {
        let Ok(f) = std::fs::File::open(e.path()) else {
            continue;
        };
        let Ok(mut z) = zip::ZipArchive::new(f) else {
            continue;
        };
        if z.by_name("fabric.mod.json").is_ok() || z.by_name("quilt.mod.json").is_ok() {
            fabric += 1;
        } else if z.by_name("META-INF/neoforge.mods.toml").is_ok() {
            neo += 1;
        } else if z.by_name("META-INF/mods.toml").is_ok() {
            forge += 1;
        }
    }
    if neo + forge > fabric {
        Some(if neo >= forge { "NeoForge" } else { "Forge" }.into())
    } else {
        None
    }
}

fn count(dir: &Path, f: impl Fn(&std::fs::DirEntry) -> bool) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| f(e)).count())
        .unwrap_or(0)
}

pub fn scan() -> Result<Vec<LunarProfile>> {
    let root = lunar_root().join("profiles");
    let entries = std::fs::read_dir(&root)
        .map_err(|_| anyhow!("Lunar Client isn't installed (no {})", root.display()))?;
    let imported: Vec<String> = profiles::list()?
        .into_iter()
        .filter_map(|p| p.imported_from)
        .collect();
    let mut out = Vec::new();
    for e in entries.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        let game_version = detect_version(&dir, &name);
        let path = dir.display().to_string();
        let other_loader = detect_other_loader(&dir.join("mods"));
        out.push(LunarProfile {
            supported: game_version.as_deref().is_some_and(is_supported_version),
            other_loader,
            mods: count(&dir.join("mods"), |e| {
                e.file_name().to_string_lossy().ends_with(".jar")
            }),
            worlds: count(&dir.join("saves"), |e| e.path().join("level.dat").exists()),
            has_options: dir.join("options.txt").exists(),
            already_imported: imported.contains(&path),
            name,
            game_version,
            path,
        });
    }
    out.sort_by(|a, b| {
        b.supported
            .cmp(&a.supported)
            .then(b.game_version.cmp(&a.game_version))
    });
    Ok(out)
}

fn files_to_copy(src: &Path, dst: &Path, out: &mut Vec<(PathBuf, PathBuf)>, top: bool) {
    let Ok(rd) = std::fs::read_dir(src) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if top && SKIP.contains(&name.as_str()) {
            continue;
        }
        let (s, d) = (e.path(), dst.join(&name));
        if s.is_dir() {
            // Lunar's unpacked jar-in-jar copies; Fabric loads nested jars itself.
            if name == "dependencies" && src.file_name().is_some_and(|n| n == "mods") {
                continue;
            }
            files_to_copy(&s, &d, out, false);
        } else {
            out.push((s, d));
        }
    }
}

/// Copies a Lunar profile into a new Gravity profile. Lunar's copy is left untouched.
/// `link_mods`: share the mods folder with Lunar (Lunar mod sync). Off, the
/// mods are copied instead.
pub fn import(
    lunar_path: &str,
    game_version: &str,
    link_mods: bool,
    progress: &ProgressFn,
) -> Result<Profile> {
    let src = PathBuf::from(lunar_path);
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or("Lunar".into());
    // NeoForge's 1.20.1 builds are Forge-compatible; Gravity installs Forge there.
    let loader = match detect_other_loader(&src.join("mods")).as_deref() {
        Some("NeoForge") if game_version != "1.20.1" => Loader::NeoForge,
        Some(_) => Loader::Forge,
        None => Loader::Fabric,
    };
    let mut profile = profiles::create(&format!("{name} (Lunar)"), game_version, loader)?;
    profile.imported_from = Some(lunar_path.to_string());
    profiles::save(&profile)?;

    let dst = profiles::game_dir(&profile.id);
    let mut files = Vec::new();
    files_to_copy(&src, &dst, &mut files, true);
    // Mods are linked with Lunar or copied below.
    let src_mods = src.join("mods");
    files.retain(|(s, _)| !s.starts_with(&src_mods));
    let total = files.len() as u64;
    for (i, (s, d)) in files.iter().enumerate() {
        if let Some(parent) = d.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Err(e) = std::fs::copy(s, d) {
            // Locked files (Lunar running) shouldn't sink the whole import.
            report(
                progress,
                "lunar",
                format!("Skipped {}: {e}", s.display()),
                i as u64,
                total,
            );
            continue;
        }
        if i % 50 == 0 {
            report(
                progress,
                "lunar",
                format!("Copying {}/{total}", i + 1),
                i as u64,
                total,
            );
        }
    }
    report(progress, "lunar", "Copied", total, total);
    let linked = link_mods && {
        report(progress, "lunar", "Linking mods with Lunar", total, total);
        match crate::lunar_sync::link(&mut profile) {
            Ok(_) => true,
            Err(e) => {
                // Fall back to a copy so the import still has its mods.
                report(
                    progress,
                    "lunar",
                    format!("Couldn't link mods ({e:#}); copying them"),
                    total,
                    total,
                );
                false
            }
        }
    };
    if !linked {
        let mods = profiles::mods_dir(&profile.id);
        std::fs::create_dir_all(&mods)?;
        for e in std::fs::read_dir(&src_mods).into_iter().flatten().flatten() {
            if e.path().is_file() {
                let _ = std::fs::copy(e.path(), mods.join(e.file_name()));
            }
        }
        profile.lunar_sync = Some(false);
        profiles::save(&profile)?;
    }
    Ok(profile)
}

/// Modrinth project id of Fabric API.
pub const FABRIC_API: &str = "P7dR8mSH";

pub fn needs_fabric_api(profile: &str) -> bool {
    let mods = profiles::mods_dir(profile);
    let has_mods = count(&mods, |e| e.file_name().to_string_lossy().ends_with(".jar")) > 0;
    let is_api = |e: &std::fs::DirEntry| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.starts_with("fabric-api-") && n.ends_with(".jar")
    };
    let has_api =
        count(&mods, is_api) + count(&crate::lunar_sync::extra_mods_dir(profile), is_api) > 0;
    has_mods && !has_api
}

/// Where the Lunar Client launcher is installed, if it is.
pub fn launcher_exe() -> Option<PathBuf> {
    let mut places = Vec::new();
    if let Some(d) = dirs::data_local_dir() {
        places.push(
            d.join("Programs")
                .join("Lunar Client")
                .join("Lunar Client.exe"),
        );
        places.push(
            d.join("Programs")
                .join("lunarclient")
                .join("Lunar Client.exe"),
        );
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(pf) = std::env::var(var) {
            places.push(
                PathBuf::from(pf)
                    .join("Lunar Client")
                    .join("Lunar Client.exe"),
            );
        }
    }
    places.into_iter().find(|p| p.is_file())
}

/// A profile in Lunar's own launcher (its `db/profiles.db`), which
/// `lunarclient://launch` can start.
#[derive(Debug, Clone, Serialize)]
pub struct LaunchProfile {
    pub id: String,
    pub name: String,
    /// Folder under `~/.lunarclient/profiles`.
    pub path: String,
    /// "lunar", "vanilla", "modpack"...
    pub kind: String,
    pub game_version: Option<String>,
}

/// Lunar's launcher profiles. Opened read-only; Gravity never writes to it.
pub fn launch_profiles() -> Result<Vec<LaunchProfile>> {
    let db = lunar_root().join("db").join("profiles.db");
    if !db.is_file() {
        bail!(
            "Lunar Client's profile list wasn't found ({})",
            db.display()
        );
    }
    let conn = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    let mut stmt = conn.prepare(
        "SELECT id, name, path, COALESCE(type, ''), game_version FROM profiles \
         WHERE temporary_of IS NULL ORDER BY name COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LaunchProfile {
            id: r.get(0)?,
            name: r.get(1)?,
            path: r.get(2)?,
            kind: r.get(3)?,
            game_version: r.get(4)?,
        })
    })?;
    Ok(rows.flatten().collect())
}

/// A modpack profile in Lunar (installed from Modrinth or CurseForge, or made
/// by the player), for recommendations.
#[derive(Debug, Clone, Serialize)]
pub struct OwnedPack {
    pub name: String,
    /// modrinth, curseforge or user-modpack
    pub kind: String,
    pub game_version: String,
    pub loaders: Vec<String>,
    pub modrinth_id: Option<String>,
    pub created_at: i64,
}

fn open_db() -> Result<rusqlite::Connection> {
    let db = lunar_root().join("db").join("profiles.db");
    if !db.is_file() {
        bail!(
            "Lunar Client's profile list wasn't found ({})",
            db.display()
        );
    }
    let conn = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(conn)
}

/// Modpack profiles in Lunar, newest first. Read-only.
pub fn owned_packs() -> Result<Vec<OwnedPack>> {
    let conn = open_db()?;
    let mut stmt = conn.prepare(
        "SELECT name, type, game_version, COALESCE(loaders, '[]'), modrinth, COALESCE(created_at, 0) \
         FROM profiles WHERE type IN ('modrinth', 'curseforge', 'user-modpack') \
         AND temporary_of IS NULL ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let loaders: String = r.get(3)?;
        let modrinth: Option<String> = r.get(4)?;
        Ok(OwnedPack {
            name: r.get(0)?,
            kind: r.get(1)?,
            game_version: r.get(2)?,
            loaders: serde_json::from_str::<Vec<String>>(&loaders)
                .unwrap_or_default()
                .into_iter()
                .filter(|l| l != "ichor")
                .collect(),
            modrinth_id: modrinth
                .and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok())
                .and_then(|v| v["projectId"].as_str().map(str::to_string)),
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.flatten().collect())
}

/// Where Lunar runs the game for the profile in `folder`: its
/// `game_directory` setting, else the profile folder itself. Read-only.
pub fn game_dir_of(folder: &str) -> Option<PathBuf> {
    let conn = open_db().ok()?;
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let mut stmt = conn
        .prepare("SELECT path, game_directory FROM profiles")
        .ok()?;
    let rows: Vec<(String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()?
        .flatten()
        .collect();
    let want = norm(folder);
    let leaf = want.rsplit('\\').next().unwrap_or("").to_string();
    rows.into_iter()
        .find(|(path, _)| {
            let p = norm(path);
            p == want || p.rsplit('\\').next() == Some(leaf.as_str())
        })
        .map(|(_, gd)| {
            gd.filter(|g| !g.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(folder))
        })
}

/// SHA-1s of mod files Lunar downloaded from Modrinth, across all profiles.
pub fn modrinth_mod_hashes() -> Result<Vec<String>> {
    let conn = open_db()?;
    let mut stmt =
        conn.prepare("SELECT DISTINCT sha1 FROM content_source WHERE provider = 'modrinth'")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.flatten().collect())
}

/// Which Lunar profile a Gravity profile plays in: the one picked on the
/// Profiles page, else the Lunar profile it was imported from, else Lunar's
/// own profile for the same Minecraft version.
pub fn pick_launch_profile<'a>(
    p: &Profile,
    list: &'a [LaunchProfile],
) -> Option<&'a LaunchProfile> {
    if let Some(id) = &p.lunar_profile {
        if let Some(lp) = list.iter().find(|l| &l.id == id) {
            return Some(lp);
        }
    }
    if let Some(from) = &p.imported_from {
        let folder = Path::new(from)
            .file_name()
            .map(|f| f.to_string_lossy().to_string());
        if let Some(lp) = list.iter().find(|l| Some(&l.path) == folder.as_ref()) {
            return Some(lp);
        }
    }
    let same = |l: &&LaunchProfile| l.game_version.as_deref() == Some(p.game_version.as_str());
    let line = major_line(&p.game_version);
    list.iter()
        .filter(same)
        .find(|l| l.kind == "lunar")
        .or_else(|| list.iter().find(same))
        // Lunar's own profile for the line ("Minecraft 26", "Minecraft 1.21").
        .or_else(|| {
            list.iter().find(|l| {
                l.kind == "lunar" && l.game_version.as_deref().map(major_line) == Some(line)
            })
        })
}

/// "1.21.11" -> "1.21", "26.4" -> "26".
fn major_line(v: &str) -> &str {
    let mut dots = v.match_indices('.').map(|(i, _)| i);
    let cut = if v.starts_with("1.") {
        dots.nth(1)
    } else {
        dots.next()
    };
    cut.map_or(v, |i| &v[..i])
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `lunarclient://launch?profile=<id>[&serverAddress=..&serverPort=..]`
pub fn launch_url(profile_id: Option<&str>, server: Option<&str>) -> String {
    let mut q = Vec::new();
    if let Some(id) = profile_id {
        q.push(format!("profile={}", url_encode(id)));
    }
    if let Some(s) = server {
        let (host, port) = match s.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() && !h.contains(':') => (h, Some(p)),
            _ => (s, None),
        };
        q.push(format!("serverAddress={}", url_encode(host)));
        if let Some(p) = port {
            q.push(format!("serverPort={p}"));
        }
    }
    if q.is_empty() {
        "lunarclient://launch".into()
    } else {
        format!("lunarclient://launch?{}", q.join("&"))
    }
}

/// Starts Minecraft through Lunar Client (its launcher stays in the background).
/// Returns the name of the Lunar profile it starts.
pub fn play_through_lunar(p: &Profile, server: Option<&str>) -> Result<String> {
    let list = launch_profiles()?;
    let lp = pick_launch_profile(p, &list).ok_or_else(|| {
        anyhow!(
            "Lunar has no profile for Minecraft {}. Pick one for {} on the Profiles page.",
            p.game_version,
            p.name
        )
    })?;
    let exe = launcher_exe().ok_or_else(|| anyhow!("Lunar Client isn't installed"))?;
    std::process::Command::new(&exe)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .arg("--")
        .arg(launch_url(Some(&lp.id), server))
        .spawn()?;
    Ok(lp.name.clone())
}

#[cfg(test)]
mod tests {
    #[test]
    fn lines() {
        assert_eq!(super::major_line("1.21.11"), "1.21");
        assert_eq!(super::major_line("1.20"), "1.20");
        assert_eq!(super::major_line("26.4"), "26");
        assert_eq!(super::major_line("26"), "26");
    }
    #[test]
    fn launch_urls() {
        assert_eq!(super::launch_url(None, None), "lunarclient://launch");
        assert_eq!(
            super::launch_url(Some("7431c2c3-64fb"), Some("play.example.net:25570")),
            "lunarclient://launch?profile=7431c2c3-64fb&serverAddress=play.example.net&serverPort=25570"
        );
        assert_eq!(
            super::launch_url(Some("a b"), Some("mc.example.org")),
            "lunarclient://launch?profile=a%20b&serverAddress=mc.example.org"
        );
    }
}
