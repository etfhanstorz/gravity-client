//! Modrinth: search, install with dependencies, find updates.

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::install::Loader;
use crate::net::{self, Download};
use crate::profiles::{self, Profile};

pub(crate) const API: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    pub downloads: u64,
    #[serde(default)]
    pub follows: u64,
    pub author: String,
    #[serde(default)]
    pub display_categories: Vec<String>,
    #[serde(default)]
    pub date_modified: Option<String>,
    /// Banner image: the featured gallery image, or the first one.
    #[serde(default)]
    pub featured_gallery: Option<String>,
    #[serde(default)]
    pub gallery: Vec<String>,
    /// The project's brand color (0xRRGGBB).
    #[serde(default)]
    pub color: Option<u32>,
    /// Loaders and categories together (as Modrinth's search returns them).
    #[serde(default)]
    pub categories: Vec<String>,
    /// Minecraft versions it has builds for.
    #[serde(default)]
    pub versions: Vec<String>,
    /// required, optional or unsupported.
    #[serde(default)]
    pub client_side: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<Hit>,
    pub total_hits: u64,
    pub offset: u64,
}

pub(crate) fn loader_name(l: Loader) -> &'static str {
    match l {
        Loader::Fabric => "fabric",
        Loader::Forge => "forge",
        Loader::NeoForge => "neoforge",
        Loader::Vanilla => "minecraft",
    }
}

/// What kind of Modrinth project, and where it goes in the game folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Mod,
    Shader,
    Resourcepack,
    Datapack,
}

impl Kind {
    fn project_type(self) -> &'static str {
        match self {
            Kind::Mod => "mod",
            Kind::Shader => "shader",
            Kind::Resourcepack => "resourcepack",
            Kind::Datapack => "datapack",
        }
    }
    /// Folder inside the game folder (data packs: inside a world).
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Mod => "mods",
            Kind::Shader => "shaderpacks",
            Kind::Resourcepack => "resourcepacks",
            Kind::Datapack => "datapacks",
        }
    }
}

/// `sort`: relevance, downloads, follows, newest or updated.
/// `category`: a Modrinth category such as "optimization" (None = all).
pub async fn search(
    query: &str,
    profile: &Profile,
    offset: u64,
    category: Option<&str>,
    sort: &str,
) -> Result<SearchResult> {
    search_kind(query, profile, offset, category, sort, Kind::Mod).await
}

/// Search any kind of project that works with the profile's Minecraft version
/// (mods also by its loader).
pub async fn search_kind(
    query: &str,
    profile: &Profile,
    offset: u64,
    category: Option<&str>,
    sort: &str,
    kind: Kind,
) -> Result<SearchResult> {
    let mut facets = vec![
        json!([format!("versions:{}", profile.game_version)]),
        json!([format!("project_type:{}", kind.project_type())]),
    ];
    if kind == Kind::Mod {
        facets.push(json!([format!(
            "categories:{}",
            loader_name(profile.loader)
        )]));
    }
    if let Some(c) = category.filter(|c| !c.is_empty()) {
        facets.push(json!([format!("categories:{c}")]));
    }
    let index = match sort {
        "downloads" | "follows" | "newest" | "updated" | "relevance" => sort,
        _ if query.is_empty() => "downloads",
        _ => "relevance",
    };
    let resp = net::client()
        .get(format!("{API}/search"))
        .query(&[
            ("query", query),
            ("facets", &serde_json::Value::Array(facets).to_string()),
            ("limit", "24"),
            ("offset", &offset.to_string()),
            ("index", index),
        ])
        .send()
        .await?;
    Ok(resp.error_for_status()?.json().await?)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GalleryImage {
    pub url: String,
    #[serde(default)]
    pub raw_url: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub featured: bool,
}

/// Everything the detail panel shows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub icon_url: Option<String>,
    pub downloads: u64,
    #[serde(default)]
    pub followers: u64,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub updated: Option<String>,
    #[serde(default)]
    pub gallery: Vec<GalleryImage>,
    #[serde(default)]
    pub color: Option<u32>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub issues_url: Option<String>,
    #[serde(default)]
    pub wiki_url: Option<String>,
    #[serde(default)]
    pub discord_url: Option<String>,
    #[serde(default)]
    pub client_side: Option<String>,
    #[serde(default)]
    pub server_side: Option<String>,
    #[serde(default)]
    pub license: Option<serde_json::Value>,
    /// The project's page on its site (CurseForge; the UI builds Modrinth's).
    #[serde(default)]
    pub page_url: Option<String>,
}

pub async fn project(id: &str) -> Result<Project> {
    net::get_json(&format!("{API}/project/{id}")).await
}

#[derive(Debug, Clone, Deserialize)]
struct Version {
    id: String,
    project_id: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    files: Vec<VFile>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}
#[derive(Debug, Clone, Deserialize)]
struct VFile {
    url: String,
    filename: String,
    primary: bool,
    hashes: HashMap<String, String>,
    size: u64,
}
#[derive(Debug, Clone, Deserialize)]
struct Dependency {
    project_id: Option<String>,
    version_id: Option<String>,
    dependency_type: String,
}

async fn best_version(project: &str, profile: &Profile) -> Result<Version> {
    let loaders = json!([loader_name(profile.loader)]).to_string();
    let games = json!([profile.game_version]).to_string();
    let list: Vec<Version> = net::client()
        .get(format!("{API}/project/{project}/version"))
        .query(&[
            ("loaders", loaders.as_str()),
            ("game_versions", games.as_str()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    list.into_iter().next().ok_or_else(|| {
        anyhow!(
            "no {} build for Minecraft {}",
            loader_name(profile.loader),
            profile.game_version
        )
    })
}

/// Mod files already in the profile, by Modrinth project id.
pub async fn installed_projects(profile: &str) -> Result<HashMap<String, String>> {
    Ok(installed_versions(profile)
        .await?
        .into_iter()
        .map(|(pid, (file, _))| (pid, file))
        .collect())
}

/// Mod files in the profile with the Modrinth version each one is.
async fn installed_versions(profile: &str) -> Result<HashMap<String, (String, Version)>> {
    let dir = profiles::mods_dir(profile);
    let mut by_hash = HashMap::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".jar") || name.ends_with(".jar.disabled") {
            if let Ok(h) = net::sha1_file(&e.path()) {
                by_hash.insert(h, name);
            }
        }
    }
    if by_hash.is_empty() {
        return Ok(HashMap::new());
    }
    let hashes: Vec<&String> = by_hash.keys().collect();
    let found: HashMap<String, Version> = net::client()
        .post(format!("{API}/version_files"))
        .json(&json!({"hashes": hashes, "algorithm": "sha1"}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut out: HashMap<String, (String, Version)> = HashMap::new();
    for (hash, v) in found {
        if let Some(f) = by_hash.get(&hash) {
            // With several copies of one project, remember an enabled one.
            let keep = out
                .get(&v.project_id)
                .is_none_or(|(old, _)| old.ends_with(".disabled"));
            if keep {
                out.insert(v.project_id.clone(), (f.clone(), v));
            }
        }
    }
    Ok(out)
}

/// Installs a project plus its required dependencies. Returns the new file names.
pub async fn install(profile: &Profile, project: &str) -> Result<Vec<String>> {
    // A dependency only counts as already there if it's switched on and built
    // for this profile's loader: a leftover NeoForge copy of a library doesn't
    // help a Fabric game (JEI and mezz_config, Dec 2026).
    let loader = loader_name(profile.loader);
    let mut have: HashMap<String, String> = installed_versions(&profile.id)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, (file, v))| {
            !file.ends_with(".disabled")
                && (v.loaders.is_empty() || v.loaders.iter().any(|l| l == loader))
        })
        .map(|(pid, (file, _))| (pid, file))
        .collect();
    let mut queue = vec![(project.to_string(), None::<String>)];
    let mut seen = HashSet::new();
    let mut added = Vec::new();
    while let Some((pid, vid)) = queue.pop() {
        if !seen.insert(pid.clone()) || (pid != project && have.contains_key(&pid)) {
            continue;
        }
        let version: Version = match vid {
            Some(v) => net::get_json(&format!("{API}/version/{v}")).await?,
            None => best_version(&pid, profile).await?,
        };
        let file = version
            .files
            .iter()
            .find(|f| f.primary)
            .or(version.files.first())
            .ok_or_else(|| anyhow!("version {} has no files", version.id))?;
        // A profile sharing Lunar's mods keeps Fabric API to itself (Lunar
        // ships its own; two copies would clash).
        let shared = crate::lunar_sync::is_link(&profiles::mods_dir(&profile.id));
        let dir = if shared && pid == crate::lunar::FABRIC_API {
            let extra = crate::lunar_sync::extra_mods_dir(&profile.id);
            let has = std::fs::read_dir(&extra)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_lowercase()
                        .starts_with("fabric-api-")
                });
            if has && pid != project {
                continue;
            }
            extra
        } else {
            profiles::mods_dir(&profile.id)
        };
        let path = dir.join(&file.filename);
        net::download(&Download {
            url: file.url.clone(),
            path,
            sha1: file.hashes.get("sha1").cloned(),
            size: Some(file.size),
        })
        .await?;
        have.insert(pid.clone(), file.filename.clone());
        added.push(file.filename.clone());
        for d in &version.dependencies {
            if d.dependency_type != "required" {
                continue;
            }
            let dep_pid = match (&d.project_id, &d.version_id) {
                (Some(p), _) => p.clone(),
                (None, Some(v)) => {
                    net::get_json::<Version>(&format!("{API}/version/{v}"))
                        .await?
                        .project_id
                }
                _ => continue,
            };
            queue.push((dep_pid, None));
        }
    }
    Ok(added)
}

/// Where a shader, resource pack or data pack goes for this profile.
pub(crate) fn content_dir(profile: &Profile, kind: Kind, world: Option<&str>) -> Result<PathBuf> {
    let game = profiles::game_dir(&profile.id);
    match kind {
        Kind::Mod => Ok(profiles::mods_dir(&profile.id)),
        Kind::Datapack => {
            let w = world.filter(|w| !w.is_empty()).ok_or_else(|| {
                anyhow!("Data packs go into a world: pick one (make a world in the game first)")
            })?;
            if w.contains(['/', '\\', ':']) || w == ".." || w == "." {
                return Err(anyhow!("That isn't a world name"));
            }
            let dir = game.join("saves").join(w);
            if !dir.is_dir() {
                return Err(anyhow!("There's no world called \"{w}\" in this profile"));
            }
            Ok(dir.join("datapacks"))
        }
        _ => Ok(game.join(kind.folder())),
    }
}

/// Worlds in the profile's saves folder, newest first (for data packs).
pub fn worlds(profile: &str) -> Vec<String> {
    let mut v: Vec<(std::time::SystemTime, String)> =
        std::fs::read_dir(profiles::game_dir(profile).join("saves"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("level.dat").is_file())
            .map(|e| {
                let t = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (t, e.file_name().to_string_lossy().to_string())
            })
            .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|x| x.1).collect()
}

/// Newest version of a shader, resource pack or data pack for the profile's
/// Minecraft version (falling back to the same major line, e.g. 1.21.x).
async fn best_pack_version(project: &str, profile: &Profile, kind: Kind) -> Result<Version> {
    let all: Vec<Version> = net::get_json(&format!("{API}/project/{project}/version")).await?;
    let loader_ok = |v: &Version| match kind {
        Kind::Datapack => v.loaders.iter().any(|l| l == "datapack"),
        Kind::Resourcepack => v.loaders.is_empty() || v.loaders.iter().any(|l| l == "minecraft"),
        // Gravity's shaders run through Iris.
        Kind::Shader => {
            v.loaders.is_empty() || v.loaders.iter().any(|l| l == "iris" || l == "optifine")
        }
        Kind::Mod => true,
    };
    let gv = &profile.game_version;
    let line = |v: &str| {
        v.split('.')
            .take(if v.starts_with("1.") { 2 } else { 1 })
            .collect::<Vec<_>>()
            .join(".")
    };
    all.iter()
        .filter(|v| loader_ok(v))
        .find(|v| v.game_versions.iter().any(|g| g == gv))
        .or_else(|| {
            all.iter()
                .filter(|v| loader_ok(v))
                .find(|v| v.game_versions.iter().any(|g| line(g) == line(gv)))
        })
        .cloned()
        .ok_or_else(|| anyhow!("No version of this for Minecraft {gv}"))
}

/// Iris, the shader loader Gravity uses (Modrinth id).
pub const IRIS: &str = "YL57xq9U";

#[derive(Debug, Clone, Serialize)]
pub struct Installed {
    pub files: Vec<String>,
    /// Extra things Gravity added so it works (e.g. Iris for shaders).
    pub added: Vec<String>,
    /// Something the player should know.
    pub note: Option<String>,
}

/// Installs any kind of project. Data packs need `world`.
pub async fn install_kind(
    profile: &Profile,
    project: &str,
    kind: Kind,
    world: Option<&str>,
) -> Result<Installed> {
    if kind == Kind::Mod {
        let files = install(profile, project).await?;
        return Ok(Installed {
            files,
            added: Vec::new(),
            note: None,
        });
    }
    let dir = content_dir(profile, kind, world)?;
    let version = best_pack_version(project, profile, kind).await?;
    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or(version.files.first())
        .ok_or_else(|| anyhow!("version {} has no files", version.id))?;
    let path = dir.join(&file.filename);
    net::download(&Download {
        url: file.url.clone(),
        path: path.clone(),
        sha1: file.hashes.get("sha1").cloned(),
        size: Some(file.size),
    })
    .await?;
    finish_pack(profile, kind, &path, &file.filename).await
}

/// After a shader, resource pack or data pack lands: copy it for Lunar, add Iris
/// for shaders, and say what to do next. Shared with CurseForge installs.
pub(crate) async fn finish_pack(
    profile: &Profile,
    kind: Kind,
    path: &std::path::Path,
    filename: &str,
) -> Result<Installed> {
    let mut out = Installed {
        files: vec![filename.to_string()],
        added: Vec::new(),
        note: None,
    };

    // Lunar-synced profiles: also put it where Lunar's game looks.
    if kind != Kind::Datapack {
        if let Some(lunar_dir) = crate::lunar_sync::lunar_game_dir(profile) {
            let dest = lunar_dir.join(kind.folder());
            if std::fs::create_dir_all(&dest).is_ok() {
                let _ = std::fs::copy(path, dest.join(filename));
            }
        }
    }

    match kind {
        Kind::Shader => {
            let have = installed_projects(&profile.id).await.unwrap_or_default();
            if profile.loader == Loader::Vanilla {
                out.note = Some(
                    "Shaders need Iris, which needs Fabric or NeoForge: use a Fabric profile"
                        .into(),
                );
            } else if profile.loader == Loader::Forge {
                out.note = Some(
                    "Shaders need a shader mod; Iris doesn't run on Forge (try Oculus)".into(),
                );
            } else if !have.contains_key(IRIS) {
                match install(profile, IRIS).await {
                    Ok(f) => out.added = f,
                    Err(e) => {
                        out.note = Some(format!(
                            "Shaders need Iris, and it couldn't be added: {e:#}"
                        ))
                    }
                }
            }
        }
        Kind::Resourcepack => {
            out.note = Some("Turn it on in the game: Options > Resource Packs".into());
        }
        Kind::Datapack => {
            out.note = Some("It loads the next time you open that world (or run /reload)".into());
        }
        Kind::Mod => {}
    }
    Ok(out)
}

/// Modrinth project ids already in the profile, for any kind.
pub async fn installed_kind(profile: &str, kind: Kind, world: Option<&str>) -> Result<Vec<String>> {
    if kind == Kind::Mod {
        return Ok(installed_projects(profile).await?.into_keys().collect());
    }
    let p = profiles::get(profile)?;
    let Ok(dir) = content_dir(&p, kind, world) else {
        return Ok(Vec::new());
    };
    let hashes: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| net::sha1_file(&e.path()).ok())
        .collect();
    if hashes.is_empty() {
        return Ok(Vec::new());
    }
    let found: HashMap<String, Version> = net::client()
        .post(format!("{API}/version_files"))
        .json(&json!({"hashes": hashes, "algorithm": "sha1"}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(found.into_values().map(|v| v.project_id).collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Update {
    pub file: String,
    pub new_file: String,
    pub url: String,
    pub sha1: String,
    pub size: u64,
    /// Set for files Gravity installed from CurseForge: (project id, file id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curseforge: Option<(u64, u64)>,
}

/// Newer builds of the profile's enabled mods (Modrinth, plus CurseForge for
/// files Gravity installed from there when a key is saved).
pub async fn check_updates(profile: &Profile) -> Result<Vec<Update>> {
    #[allow(unused_mut)]
    let mut out = updates_for(profile, None).await?;
    #[cfg(feature = "personal")]
    {
        let have: HashSet<String> = out.iter().map(|u| u.file.clone()).collect();
        if let Ok(cf) = crate::curseforge::check_updates(profile).await {
            out.extend(cf.into_iter().filter(|u| !have.contains(&u.file)));
        }
    }
    Ok(out)
}

/// A newer (or right-loader / right-version) build of one mod file, if there is one.
pub async fn update_file(profile: &Profile, file: &str) -> Result<Option<Update>> {
    let only: HashSet<String> = [file.to_string()].into();
    if let Some(u) = updates_for(profile, Some(&only)).await?.into_iter().next() {
        return Ok(Some(u));
    }
    #[cfg(feature = "personal")]
    {
        return Ok(crate::curseforge::check_updates(profile)
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|u| u.file == file));
    }
    #[cfg(not(feature = "personal"))]
    Ok(None)
}

async fn updates_for(profile: &Profile, only: Option<&HashSet<String>>) -> Result<Vec<Update>> {
    let dir = profiles::mods_dir(&profile.id);
    let mut by_hash = HashMap::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".jar") && only.is_none_or(|o| o.contains(&name)) {
            if let Ok(h) = net::sha1_file(&e.path()) {
                by_hash.insert(h, name);
            }
        }
    }
    if by_hash.is_empty() {
        return Ok(Vec::new());
    }
    let hashes: Vec<&String> = by_hash.keys().collect();
    let latest: HashMap<String, Version> = net::client()
        .post(format!("{API}/version_files/update"))
        .json(&json!({
            "hashes": hashes, "algorithm": "sha1",
            "loaders": [loader_name(profile.loader)], "game_versions": [profile.game_version]
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut out = Vec::new();
    for (hash, v) in latest {
        let Some(file) = v.files.iter().find(|f| f.primary).or(v.files.first()) else {
            continue;
        };
        let new_sha = file.hashes.get("sha1").cloned().unwrap_or_default();
        if new_sha == hash {
            continue;
        }
        if let Some(old) = by_hash.get(&hash) {
            out.push(Update {
                file: old.clone(),
                new_file: file.filename.clone(),
                url: file.url.clone(),
                sha1: new_sha,
                size: file.size,
                curseforge: None,
            });
        }
    }
    out.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(out)
}

/// Downloads the new file, then retires the old one (queued if the game holds it).
pub async fn apply_update(profile: &Profile, u: &Update) -> Result<()> {
    let dir = profiles::mods_dir(&profile.id);
    net::download(&Download {
        url: u.url.clone(),
        path: dir.join(&u.new_file),
        sha1: Some(u.sha1.clone()).filter(|s| !s.is_empty()),
        size: Some(u.size).filter(|s| *s > 0),
    })
    .await?;
    if u.file != u.new_file {
        crate::mods::remove(&profile.id, &u.file)?;
    }
    #[cfg(feature = "personal")]
    if let Some((mod_id, file_id)) = u.curseforge {
        crate::curseforge::record_update(&profile.id, mod_id, file_id, &u.new_file)?;
    }
    Ok(())
}

/// Lowercase letters and digits only, so "mezz_config", "Mezz Config" and
/// "mezz-config" all compare equal.
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Modrinth projects that might be the mod with this id (from fabric.mod.json /
/// mods.toml), best guess first. `dependent` is the jar that asked for it: its
/// own Modrinth listing names its required dependencies, which is the surest hint.
pub(crate) async fn candidates_for_mod_id(
    profile: &Profile,
    mod_id: &str,
    dependent: Option<&std::path::Path>,
) -> Vec<String> {
    let want = norm(mod_id);
    let mut out: Vec<String> = Vec::new();
    let push = |id: String, out: &mut Vec<String>| {
        if !out.contains(&id) {
            out.push(id);
        }
    };
    if profile.loader == Loader::Fabric
        && (mod_id == "fabric-api" || mod_id == "fabric" || mod_id.starts_with("fabric-"))
    {
        push(crate::lunar::FABRIC_API.to_string(), &mut out);
    }
    // 1. What the asking mod lists as required on Modrinth.
    if let Some(path) = dependent {
        if let Ok(hash) = net::sha1_file(path) {
            let v: Result<Version> =
                net::get_json(&format!("{API}/version_file/{hash}?algorithm=sha1")).await;
            if let Ok(v) = v {
                let mut deps = Vec::new();
                for d in v
                    .dependencies
                    .iter()
                    .filter(|d| d.dependency_type == "required")
                {
                    if let Some(p) = &d.project_id {
                        deps.push(p.clone());
                    } else if let Some(vid) = &d.version_id {
                        if let Ok(dv) =
                            net::get_json::<Version>(&format!("{API}/version/{vid}")).await
                        {
                            deps.push(dv.project_id);
                        }
                    }
                }
                if !deps.is_empty() {
                    let projects: Vec<serde_json::Value> = net::get_json(&format!(
                        "{API}/projects?ids={}",
                        serde_json::to_string(&deps).unwrap_or_default()
                    ))
                    .await
                    .unwrap_or_default();
                    for p in &projects {
                        let slug = norm(p["slug"].as_str().unwrap_or(""));
                        let title = norm(p["title"].as_str().unwrap_or(""));
                        if slug == want || title == want {
                            if let Some(id) = p["id"].as_str() {
                                push(id.to_string(), &mut out);
                            }
                        }
                    }
                }
            }
        }
    }
    // 2. A project whose slug is the mod id.
    for slug in [mod_id.to_string(), mod_id.replace('_', "-")] {
        if let Ok(p) = net::get_json::<serde_json::Value>(&format!("{API}/project/{slug}")).await {
            if p["project_type"] == "mod" {
                if let Some(id) = p["id"].as_str() {
                    push(id.to_string(), &mut out);
                }
            }
        }
    }
    // 3. Search, keeping only close name matches.
    if let Ok(r) = search_kind(
        &mod_id.replace(['_', '-'], " "),
        profile,
        0,
        None,
        "relevance",
        Kind::Mod,
    )
    .await
    {
        for h in r.hits.iter().take(10) {
            if norm(&h.slug) == want || norm(&h.title) == want {
                push(h.project_id.clone(), &mut out);
            }
        }
    }
    out
}
