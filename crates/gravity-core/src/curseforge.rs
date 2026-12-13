//! CurseForge: search and install mods, shaders, resource packs, data packs and
//! modpacks, next to Modrinth.
//!
//! Needs your own CurseForge API key (Settings → CurseForge; get one at
//! console.curseforge.com). Some authors turn off downloads outside CurseForge's
//! own app and site: those files have no download link, and Gravity says so and
//! links to the page instead of fetching them some other way.

use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;

use crate::install::Loader;
use crate::modrinth::{self, GalleryImage, Hit, Installed, Kind, Project, SearchResult};
use crate::net::{self, Download};
use crate::profiles::{self, Profile};
use crate::{ProgressFn, is_supported_version, paths, report, settings};

const API: &str = "https://api.curseforge.com/v1";
const MINECRAFT: u32 = 432;
const CLASS_MODPACK: u32 = 4471;
/// Fabric API on CurseForge: installed from Modrinth instead, which knows how to
/// share it with Lunar (and avoids two copies).
const CF_FABRIC_API: u64 = 306612;

fn class_id(kind: Kind) -> u32 {
    match kind {
        Kind::Mod => 6,
        Kind::Resourcepack => 12,
        Kind::Shader => 6552,
        Kind::Datapack => 6945,
    }
}

fn kind_of_class(class: Option<u32>) -> Kind {
    match class {
        Some(12) => Kind::Resourcepack,
        Some(6552) => Kind::Shader,
        Some(6945) => Kind::Datapack,
        _ => Kind::Mod,
    }
}

fn loader_type(l: Loader) -> Option<u32> {
    match l {
        Loader::Forge => Some(1),
        Loader::Fabric => Some(4),
        Loader::NeoForge => Some(6),
        Loader::Vanilla => None,
    }
}

fn loader_label(l: Loader) -> Option<&'static str> {
    match l {
        Loader::Forge => Some("Forge"),
        Loader::Fabric => Some("Fabric"),
        Loader::NeoForge => Some("NeoForge"),
        Loader::Vanilla => None,
    }
}

fn loader_slug(t: u32) -> Option<&'static str> {
    match t {
        1 => Some("forge"),
        4 => Some("fabric"),
        5 => Some("quilt"),
        6 => Some("neoforge"),
        _ => None,
    }
}

/// Shown when the key works but CurseForge won't let it search.
pub const SEARCH_BLOCKED: &str = "Your API key works, but CurseForge hasn't opened search to it (new keys often can't search). Paste a project's ID instead: it's under About Project on the project's CurseForge page. Installs and updates work as normal.";

/// "238222", or a link with "/projects/238222" in it.
fn project_id_in(query: &str) -> Option<u64> {
    let q = query.trim().trim_end_matches('/');
    if !q.is_empty() && q.len() <= 12 && q.bytes().all(|b| b.is_ascii_digit()) {
        return q.parse().ok();
    }
    let rest = q.split("/projects/").nth(1)?;
    let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    id.parse().ok()
}

fn key() -> Result<String> {
    let k = settings::load().curseforge_key.trim().to_string();
    if k.is_empty() {
        bail!("Add your CurseForge API key first: Settings → CurseForge");
    }
    Ok(k)
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
    #[serde(default)]
    pagination: Option<Pagination>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    #[serde(default)]
    index: u64,
    #[serde(default)]
    total_count: u64,
}

async fn read<T: DeserializeOwned>(resp: reqwest::Response) -> Result<Data<T>> {
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        bail!("CurseForge didn't accept your API key (Settings → CurseForge)");
    }
    if !status.is_success() {
        bail!("CurseForge answered HTTP {status}");
    }
    resp.json().await.context("reading CurseForge's answer")
}

async fn get<T: DeserializeOwned>(path: &str, query: &[(&str, String)]) -> Result<Data<T>> {
    let resp = net::client()
        .get(format!("{API}{path}"))
        .header("x-api-key", key()?)
        .header("Accept", "application/json")
        .query(query)
        .send()
        .await?;
    read(resp).await
}

async fn post<T: DeserializeOwned>(path: &str, body: serde_json::Value) -> Result<Data<T>> {
    let resp = net::client()
        .post(format!("{API}{path}"))
        .header("x-api-key", key()?)
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .await?;
    read(resp).await
}

#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct Asset {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize, Clone)]
struct Named {
    name: String,
    #[serde(default)]
    slug: Option<String>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FileIndex {
    game_version: String,
    #[serde(default)]
    mod_loader: Option<u32>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct Links {
    #[serde(default)]
    website_url: Option<String>,
    #[serde(default)]
    wiki_url: Option<String>,
    #[serde(default)]
    issues_url: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CfMod {
    id: u64,
    name: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    download_count: f64,
    #[serde(default)]
    thumbs_up_count: u64,
    #[serde(default)]
    logo: Option<Asset>,
    #[serde(default)]
    screenshots: Vec<Asset>,
    #[serde(default)]
    authors: Vec<Named>,
    #[serde(default)]
    categories: Vec<Named>,
    #[serde(default)]
    date_modified: Option<String>,
    #[serde(default)]
    latest_files_indexes: Vec<FileIndex>,
    #[serde(default)]
    class_id: Option<u32>,
    #[serde(default)]
    links: Option<Links>,
}

impl CfMod {
    fn icon(&self) -> Option<String> {
        self.logo
            .as_ref()
            .and_then(|l| l.thumbnail_url.clone().or(l.url.clone()))
    }
    fn category_slugs(&self) -> Vec<String> {
        self.categories
            .iter()
            .map(|c| c.slug.clone().unwrap_or_else(|| c.name.to_lowercase()))
            .collect()
    }
    fn hit(&self) -> Hit {
        let mut versions: Vec<String> = Vec::new();
        let mut loaders: Vec<String> = Vec::new();
        for f in &self.latest_files_indexes {
            if !versions.contains(&f.game_version) {
                versions.push(f.game_version.clone());
            }
            if let Some(l) = f.mod_loader.and_then(loader_slug) {
                if !loaders.iter().any(|x| x == l) {
                    loaders.push(l.to_string());
                }
            }
        }
        let cats = self.category_slugs();
        let shots: Vec<String> = self
            .screenshots
            .iter()
            .filter_map(|s| s.url.clone())
            .collect();
        Hit {
            project_id: self.id.to_string(),
            slug: self.slug.clone(),
            title: self.name.clone(),
            description: self.summary.clone(),
            icon_url: self.icon(),
            downloads: self.download_count as u64,
            follows: self.thumbs_up_count,
            author: self
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default(),
            display_categories: cats.clone(),
            date_modified: self.date_modified.clone(),
            featured_gallery: shots.first().cloned(),
            gallery: shots,
            color: None,
            categories: loaders.into_iter().chain(cats).collect(),
            versions,
            client_side: None,
        }
    }
}

/// `kind`: mod, shader, resourcepack, datapack or modpack. `sort` takes the same
/// words as Modrinth's (relevance, downloads, follows, newest, updated).
pub async fn search(
    query: &str,
    profile: Option<&Profile>,
    offset: u64,
    sort: &str,
    kind: &str,
) -> Result<SearchResult> {
    let pack_kind = match kind {
        "modpack" => None,
        k => Some(
            serde_json::from_value::<Kind>(json!(k)).map_err(|_| anyhow!("unknown kind {k}"))?,
        ),
    };
    // A project ID (or an old /projects/<id> link) works without search.
    if let Some(id) = project_id_in(query) {
        let m: CfMod = get(&format!("/mods/{id}"), &[]).await?.data;
        let want = pack_kind.map_or(CLASS_MODPACK, class_id);
        if m.class_id.is_some_and(|c| c != want) {
            bail!(
                "Project {id} ({}) is a different kind of project: switch the type above to find it",
                m.name
            );
        }
        return Ok(SearchResult {
            hits: vec![m.hit()],
            total_hits: 1,
            offset: 0,
        });
    }
    let sort_field = match sort {
        "downloads" => 6,
        "follows" => 12,
        "newest" => 11,
        "updated" => 3,
        _ => 2,
    };
    let mut q: Vec<(&str, String)> = vec![
        ("gameId", MINECRAFT.to_string()),
        (
            "classId",
            pack_kind.map_or(CLASS_MODPACK, class_id).to_string(),
        ),
        // CurseForge stops at 10,000 results.
        ("index", offset.min(9_980).to_string()),
        ("pageSize", "20".into()),
        ("sortField", sort_field.to_string()),
        ("sortOrder", "desc".into()),
    ];
    if !query.trim().is_empty() {
        q.push(("searchFilter", query.trim().to_string()));
    }
    if let (Some(k), Some(p)) = (pack_kind, profile) {
        q.push(("gameVersion", p.game_version.clone()));
        if k == Kind::Mod {
            if let Some(t) = loader_type(p.loader) {
                q.push(("modLoaderType", t.to_string()));
            }
        }
    }
    let res: Data<Vec<CfMod>> = match get("/mods/search", &q).await {
        Err(e) if e.to_string().contains("didn't accept your API key") => {
            // CurseForge gives some keys everything but search. Tell those
            // apart from a key that doesn't work at all.
            if get::<serde_json::Value>(&format!("/games/{MINECRAFT}"), &[])
                .await
                .is_ok()
            {
                bail!("{SEARCH_BLOCKED}");
            }
            return Err(e);
        }
        r => r?,
    };
    let page = res.pagination.unwrap_or_default();
    Ok(SearchResult {
        hits: res.data.iter().map(CfMod::hit).collect(),
        total_hits: page.total_count.min(10_000),
        offset: page.index,
    })
}

/// Everything the detail panel shows, shaped like a Modrinth project.
pub async fn project(id: u64) -> Result<Project> {
    let m: CfMod = get(&format!("/mods/{id}"), &[]).await?.data;
    let links = m.links.clone().unwrap_or_default();
    Ok(Project {
        id: m.id.to_string(),
        slug: m.slug.clone(),
        title: m.name.clone(),
        description: m.summary.clone(),
        icon_url: m.icon(),
        downloads: m.download_count as u64,
        followers: m.thumbs_up_count,
        categories: m.category_slugs(),
        updated: m.date_modified.clone(),
        gallery: m
            .screenshots
            .iter()
            .filter_map(|s| {
                Some(GalleryImage {
                    url: s.thumbnail_url.clone().or(s.url.clone())?,
                    raw_url: s.url.clone(),
                    title: s.title.clone(),
                    description: s.description.clone(),
                    featured: false,
                })
            })
            .collect(),
        color: None,
        source_url: links.source_url,
        issues_url: links.issues_url,
        wiki_url: links.wiki_url,
        discord_url: None,
        client_side: None,
        server_side: None,
        license: None,
        page_url: links.website_url,
    })
}

#[derive(Deserialize, Clone)]
struct Hash {
    value: String,
    algo: u32,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Dep {
    mod_id: u64,
    relation_type: u32,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CfFile {
    id: u64,
    mod_id: u64,
    #[serde(default)]
    display_name: String,
    file_name: String,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default)]
    hashes: Vec<Hash>,
    #[serde(default)]
    file_length: u64,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    dependencies: Vec<Dep>,
    /// 1 release, 2 beta, 3 alpha.
    #[serde(default)]
    release_type: u32,
    #[serde(default)]
    file_date: String,
}

impl CfFile {
    fn sha1(&self) -> Option<String> {
        self.hashes
            .iter()
            .find(|h| h.algo == 1)
            .map(|h| h.value.clone())
    }
    fn has_loader(&self, label: &str) -> bool {
        self.game_versions
            .iter()
            .any(|g| g.eq_ignore_ascii_case(label))
    }
    /// Where and how to download it; an error when the author allows downloads
    /// only from CurseForge itself (no download link).
    fn download(&self, dir: &std::path::Path, title: &str) -> Result<Download> {
        let url = self.download_url.clone().ok_or_else(|| {
            anyhow!(
                "{title}'s author only allows downloads from CurseForge itself, so Gravity can't fetch it. Get it on its CurseForge page and put it in the profile's folder."
            )
        })?;
        Ok(Download {
            url,
            path: dir.join(&self.file_name),
            sha1: self.sha1(),
            size: Some(self.file_length).filter(|s| *s > 0),
        })
    }
}

/// Newest first, releases before betas and alphas.
fn sort_files(files: &mut [CfFile]) {
    files.sort_by(|a, b| {
        (a.release_type != 1)
            .cmp(&(b.release_type != 1))
            .then(b.file_date.cmp(&a.file_date))
    });
}

/// "26.4" -> "26", "1.21.1" -> "1.21": the line a pack made for another patch
/// version of the same game usually still works on.
fn major_line(v: &str) -> String {
    let parts: Vec<&str> = v.split(['.', '-']).collect();
    if parts.first() == Some(&"1") {
        parts.iter().take(2).copied().collect::<Vec<_>>().join(".")
    } else {
        parts.first().copied().unwrap_or("").to_string()
    }
}

/// Newest file of a project for this profile.
async fn best_file(mod_id: u64, profile: &Profile, kind: Kind) -> Result<CfFile> {
    let label = if kind == Kind::Mod {
        loader_label(profile.loader)
    } else {
        None
    };
    let mut q: Vec<(&str, String)> = vec![
        ("pageSize", "50".into()),
        ("gameVersion", profile.game_version.clone()),
    ];
    if let (Kind::Mod, Some(t)) = (kind, loader_type(profile.loader)) {
        q.push(("modLoaderType", t.to_string()));
    }
    let mut files: Vec<CfFile> = get(&format!("/mods/{mod_id}/files"), &q).await?.data;
    if files.is_empty() && kind != Kind::Mod {
        // Packs often still work on the next patch version.
        let line = major_line(&profile.game_version);
        files = get::<Vec<CfFile>>(
            &format!("/mods/{mod_id}/files"),
            &[("pageSize", "50".into())],
        )
        .await?
        .data
        .into_iter()
        .filter(|f| f.game_versions.iter().any(|g| major_line(g) == line))
        .collect();
    }
    files.retain(|f| label.is_none_or(|l| f.has_loader(l)));
    sort_files(&mut files);
    files.into_iter().next().ok_or_else(|| {
        anyhow!(
            "No {}file for Minecraft {} on CurseForge",
            label.map(|l| format!("{l} ")).unwrap_or_default(),
            profile.game_version
        )
    })
}

/// What Gravity installed from CurseForge, per profile. (CurseForge's own file
/// lookup needs its fingerprint hash, so Gravity just remembers what it added.)
#[derive(Serialize, Deserialize, Default)]
struct Record {
    #[serde(default)]
    files: HashMap<String, RecordEntry>,
}

#[derive(Serialize, Deserialize, Clone)]
struct RecordEntry {
    file_id: u64,
    file: String,
    kind: Kind,
    #[serde(default)]
    world: Option<String>,
}

fn record_path(profile: &str) -> PathBuf {
    profiles::dir(profile).join("curseforge.json")
}

fn load_record(profile: &str) -> Record {
    std::fs::read(record_path(profile))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_record(profile: &str, r: &Record) -> Result<()> {
    std::fs::write(record_path(profile), serde_json::to_vec_pretty(r)?)?;
    Ok(())
}

/// CurseForge project ids installed in the profile whose files are still there.
pub fn installed(profile: &str, kind: Kind, world: Option<&str>) -> Result<Vec<String>> {
    let p = profiles::get(profile)?;
    let Ok(dir) = modrinth::content_dir(&p, kind, world) else {
        return Ok(Vec::new());
    };
    Ok(load_record(profile)
        .files
        .into_iter()
        .filter(|(_, e)| e.kind == kind && (kind != Kind::Datapack || e.world.as_deref() == world))
        .filter(|(_, e)| {
            dir.join(&e.file).exists() || dir.join(format!("{}.disabled", e.file)).exists()
        })
        .map(|(id, _)| id)
        .collect())
}

/// Newer files for the mods Gravity installed from CurseForge. Empty without a key.
pub async fn check_updates(profile: &Profile) -> Result<Vec<modrinth::Update>> {
    if settings::load().curseforge_key.trim().is_empty() {
        return Ok(Vec::new());
    }
    let dir = profiles::mods_dir(&profile.id);
    let entries: Vec<(u64, RecordEntry)> = load_record(&profile.id)
        .files
        .into_iter()
        .filter(|(_, e)| e.kind == Kind::Mod && dir.join(&e.file).is_file())
        .filter_map(|(id, e)| id.parse().ok().map(|id| (id, e)))
        .collect();
    let found = futures::future::join_all(
        entries
            .iter()
            .map(|(id, _)| best_file(*id, profile, Kind::Mod)),
    )
    .await;
    let mut out = Vec::new();
    for ((mod_id, entry), file) in entries.into_iter().zip(found) {
        // File ids only go up, so a bigger id is a newer upload. Files whose
        // author blocks other apps (no download link) are left alone.
        let Ok(file) = file else { continue };
        let (Some(url), true) = (file.download_url.clone(), file.id > entry.file_id) else {
            continue;
        };
        out.push(modrinth::Update {
            file: entry.file,
            new_file: file.file_name.clone(),
            url,
            sha1: file.sha1().unwrap_or_default(),
            size: file.file_length,
            curseforge: Some((mod_id, file.id)),
        });
    }
    Ok(out)
}

/// Remembers the new file after an update.
pub(crate) fn record_update(profile: &str, mod_id: u64, file_id: u64, file: &str) -> Result<()> {
    let mut r = load_record(profile);
    if let Some(e) = r.files.get_mut(&mod_id.to_string()) {
        e.file_id = file_id;
        e.file = file.to_string();
        save_record(profile, &r)?;
    }
    Ok(())
}

/// Mod ids (from fabric.mod.json / mods.toml) of the enabled jars, except `skip`.
fn enabled_mod_ids(dir: &std::path::Path, skip: &str) -> HashSet<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.ends_with(".jar") && n != skip
        })
        .filter_map(|e| crate::mods::read_mod(&e.path()).id)
        .collect()
}

/// Installs a project (mods: with their required dependencies). Data packs need `world`.
pub async fn install(
    profile: &Profile,
    mod_id: u64,
    kind: Kind,
    world: Option<&str>,
) -> Result<Installed> {
    let dir = modrinth::content_dir(profile, kind, world)?;
    std::fs::create_dir_all(&dir)?;
    let mut record = load_record(&profile.id);

    if kind != Kind::Mod {
        let file = best_file(mod_id, profile, kind).await?;
        let d = file.download(&dir, &file.display_name)?;
        net::download(&d).await?;
        record.files.insert(
            mod_id.to_string(),
            RecordEntry {
                file_id: file.id,
                file: file.file_name.clone(),
                kind,
                world: world.map(String::from),
            },
        );
        save_record(&profile.id, &record)?;
        return modrinth::finish_pack(profile, kind, &d.path, &file.file_name).await;
    }

    let mut out = Installed {
        files: Vec::new(),
        added: Vec::new(),
        note: None,
    };
    let mut queue = vec![mod_id];
    let mut seen = HashSet::new();
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        let is_dep = id != mod_id;
        if is_dep {
            let have = record
                .files
                .get(&id.to_string())
                .is_some_and(|e| dir.join(&e.file).exists());
            if have {
                continue;
            }
            if id == CF_FABRIC_API && profile.loader == Loader::Fabric {
                let have_api = modrinth::installed_projects(&profile.id)
                    .await
                    .unwrap_or_default()
                    .contains_key(crate::lunar::FABRIC_API);
                if !have_api {
                    out.added
                        .extend(modrinth::install(profile, crate::lunar::FABRIC_API).await?);
                }
                continue;
            }
        }
        let file = match best_file(id, profile, kind).await {
            Ok(f) => f,
            Err(e) if is_dep => {
                out.note = Some(format!("A mod it needs couldn't be added: {e:#}"));
                continue;
            }
            Err(e) => return Err(e),
        };
        let d = match file.download(&dir, &file.display_name) {
            Ok(d) => d,
            Err(e) if is_dep => {
                out.note = Some(format!("{e:#}"));
                continue;
            }
            Err(e) => return Err(e),
        };
        net::download(&d).await?;
        // A dependency that's already there under another file name (say, from
        // Modrinth) would load twice and stop the game: keep the one you had.
        if is_dep {
            let new_id = crate::mods::read_mod(&d.path).id;
            if new_id.is_some_and(|m| enabled_mod_ids(&dir, &file.file_name).contains(&m)) {
                let _ = std::fs::remove_file(&d.path);
                continue;
            }
        }
        record.files.insert(
            id.to_string(),
            RecordEntry {
                file_id: file.id,
                file: file.file_name.clone(),
                kind,
                world: None,
            },
        );
        if is_dep {
            out.added.push(file.file_name.clone());
        } else {
            out.files.push(file.file_name.clone());
        }
        queue.extend(
            file.dependencies
                .iter()
                .filter(|d| d.relation_type == 3)
                .map(|d| d.mod_id),
        );
    }
    save_record(&profile.id, &record)?;
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    minecraft: ManifestGame,
    #[serde(default)]
    name: String,
    #[serde(default)]
    files: Vec<ManifestFile>,
    #[serde(default)]
    overrides: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestGame {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<ManifestLoader>,
}

#[derive(Deserialize)]
struct ManifestLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Deserialize)]
struct ManifestFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "yes")]
    required: bool,
}

fn yes() -> bool {
    true
}

/// "neoforge-21.1.77" -> (NeoForge, "21.1.77").
fn parse_loader(id: &str) -> Result<(Loader, Option<String>)> {
    let (name, ver) = id.split_once('-').unwrap_or((id, ""));
    let ver = (!ver.is_empty()).then(|| ver.to_string());
    Ok(match name.to_ascii_lowercase().as_str() {
        "fabric" => (Loader::Fabric, ver),
        "forge" => (Loader::Forge, ver),
        "neoforge" => (Loader::NeoForge, ver),
        "quilt" => bail!("This modpack needs Quilt, which Gravity doesn't run"),
        other => bail!("This modpack needs {other}, which Gravity doesn't run"),
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct ModpackInstalled {
    pub profile: Profile,
    /// Files the pack lists that Gravity couldn't download.
    pub note: Option<String>,
}

/// Downloads a CurseForge modpack and makes a Gravity profile from it.
pub async fn install_modpack(
    mod_id: u64,
    title: &str,
    progress: &ProgressFn,
) -> Result<ModpackInstalled> {
    report(
        progress,
        "modpack",
        format!("Finding the right version of {title}"),
        0,
        1,
    );
    let mut files: Vec<CfFile> = get(
        &format!("/mods/{mod_id}/files"),
        &[("pageSize", "50".into())],
    )
    .await?
    .data;
    files.retain(|f| {
        f.game_versions.iter().any(|g| is_supported_version(g)) && !f.has_loader("Quilt")
    });
    sort_files(&mut files);
    let file = files
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("This modpack has no version with Fabric, Forge or NeoForge"))?;
    report(
        progress,
        "modpack",
        format!("Downloading {}", file.file_name),
        0,
        1,
    );
    let d = file.download(&paths::cache().join("modpacks"), title)?;
    net::download(&d).await?;

    let mut zip =
        zip::ZipArchive::new(std::fs::File::open(&d.path)?).context("opening the modpack")?;
    let manifest: Manifest = {
        let mut s = String::new();
        zip.by_name("manifest.json")
            .context("not a CurseForge modpack (no manifest.json)")?
            .read_to_string(&mut s)?;
        serde_json::from_str(&s).context("reading the modpack's manifest.json")?
    };
    let game = manifest.minecraft.version.clone();
    if !is_supported_version(&game) {
        bail!("This modpack names \"{game}\", which isn't a Minecraft version Gravity knows");
    }
    let loaders = &manifest.minecraft.mod_loaders;
    let (loader, loader_version) = match loaders.iter().find(|l| l.primary).or(loaders.first()) {
        Some(l) => parse_loader(&l.id)?,
        None => (Loader::Vanilla, None),
    };
    let name = if manifest.name.trim().is_empty() {
        title.to_string()
    } else {
        manifest.name.clone()
    };
    let mut profile = profiles::create(&name, &game, loader)?;
    profile.loader_version = loader_version;
    profile.modpack = Some(crate::profiles::ModpackInfo {
        project_id: format!("cf:{mod_id}"),
        version_id: file.id.to_string(),
        version_number: file.display_name.clone(),
        title: title.to_string(),
    });
    profiles::save(&profile)?;
    let game_dir = profiles::game_dir(&profile.id);

    // The pack lists project + file ids: ask CurseForge for those files, and for
    // their projects (which say whether each is a mod, shader, resource pack...).
    let wanted: Vec<&ManifestFile> = manifest.files.iter().filter(|f| f.required).collect();
    let mut cf_files: Vec<CfFile> = Vec::new();
    let mut projects: HashMap<u64, (Option<u32>, String)> = HashMap::new();
    for chunk in wanted.chunks(500) {
        let ids: Vec<u64> = chunk.iter().map(|f| f.file_id).collect();
        cf_files.extend(
            post::<Vec<CfFile>>("/mods/files", json!({ "fileIds": ids }))
                .await?
                .data,
        );
        let mids: Vec<u64> = chunk.iter().map(|f| f.project_id).collect();
        for m in post::<Vec<CfMod>>("/mods", json!({ "modIds": mids }))
            .await?
            .data
        {
            projects.insert(m.id, (m.class_id, m.name));
        }
    }
    let mut items = Vec::new();
    let mut blocked = Vec::new();
    let mut record = Record::default();
    for f in &cf_files {
        let (class, title) = projects
            .get(&f.mod_id)
            .cloned()
            .unwrap_or((None, f.display_name.clone()));
        let kind = kind_of_class(class);
        // Data packs belong in a world; packs that ship them load them with a mod.
        if kind == Kind::Datapack {
            continue;
        }
        match f.download(&game_dir.join(kind.folder()), &title) {
            Ok(d) => {
                items.push(d);
                record.files.insert(
                    f.mod_id.to_string(),
                    RecordEntry {
                        file_id: f.id,
                        file: f.file_name.clone(),
                        kind,
                        world: None,
                    },
                );
            }
            Err(_) => blocked.push(title),
        }
    }
    let n = items.len();
    net::download_all("modpack", items, progress)
        .await
        .with_context(|| format!("downloading the pack's {n} files"))?;
    save_record(&profile.id, &record)?;

    // Config and other files that come inside the pack.
    let overrides = format!(
        "{}/",
        manifest
            .overrides
            .as_deref()
            .unwrap_or("overrides")
            .trim_matches('/')
    );
    let total = zip.len() as u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry.name().replace('\\', "/");
        let Some(rel) = entry_name
            .strip_prefix(&overrides)
            .and_then(crate::modpacks::safe_rel)
        else {
            continue;
        };
        let dest = game_dir.join(rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::io::copy(&mut entry, &mut std::fs::File::create(&dest)?)?;
        if i % 50 == 0 {
            report(
                progress,
                "modpack",
                "Unpacking the pack's settings",
                i as u64,
                total,
            );
        }
    }
    report(progress, "modpack", format!("{name} is ready"), 1, 1);
    let note = (!blocked.is_empty()).then(|| {
        let list = blocked.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
        let more = blocked.len().saturating_sub(6);
        format!(
            "{} of the pack's files only download from CurseForge itself, so Gravity couldn't get them: {list}{}. Download them on CurseForge and put them in the profile's mods folder.",
            blocked.len(),
            if more > 0 { format!(" and {more} more") } else { String::new() }
        )
    });
    Ok(ModpackInstalled { profile, note })
}

#[cfg(test)]
mod tests {
    #[test]
    fn project_ids() {
        use super::project_id_in as f;
        assert_eq!(f("238222"), Some(238222));
        assert_eq!(f(" 238222 "), Some(238222));
        assert_eq!(
            f("https://www.curseforge.com/projects/238222"),
            Some(238222)
        );
        assert_eq!(f("jei"), None);
        assert_eq!(f("1.21"), None);
        assert_eq!(f(""), None);
    }

    use super::*;

    #[test]
    fn parses_api_shapes() {
        let m: Data<Vec<CfMod>> = serde_json::from_str(r#"{"data":[{"id":238222,"name":"Just Enough Items (JEI)","slug":"jei","summary":"View items","downloadCount":4.1E8,"thumbsUpCount":10,"logo":{"thumbnailUrl":"https://x/t.png","url":"https://x/l.png"},"screenshots":[{"title":"a","url":"https://x/s.png","thumbnailUrl":"https://x/st.png"}],"authors":[{"name":"mezz","id":1}],"categories":[{"name":"API and Library","slug":"library-api"}],"dateModified":"2026-12-01T00:00:00Z","latestFilesIndexes":[{"gameVersion":"26.4","modLoader":4,"fileId":1},{"gameVersion":"26.4","modLoader":6,"fileId":2}],"classId":6,"links":{"websiteUrl":"https://www.curseforge.com/minecraft/mc-mods/jei"}}],"pagination":{"index":0,"pageSize":20,"resultCount":1,"totalCount":1}}"#).unwrap();
        let h = m.data[0].hit();
        assert_eq!(h.project_id, "238222");
        assert_eq!(h.downloads, 410_000_000);
        assert_eq!(h.versions, vec!["26.4"]);
        assert!(
            h.categories.contains(&"fabric".into()) && h.categories.contains(&"neoforge".into())
        );
        assert_eq!(h.featured_gallery.as_deref(), Some("https://x/s.png"));
        assert_eq!(m.pagination.unwrap().total_count, 1);

        let f: CfFile = serde_json::from_str(r#"{"id":7,"modId":238222,"displayName":"jei 32","fileName":"jei-26.4-fabric.jar","downloadUrl":null,"hashes":[{"value":"abc","algo":1},{"value":"m5","algo":2}],"fileLength":10,"gameVersions":["26.4","Fabric","Client"],"dependencies":[{"modId":1,"relationType":3},{"modId":2,"relationType":2}],"releaseType":1,"fileDate":"2026-12-01T00:00:00Z"}"#).unwrap();
        assert_eq!(f.sha1().as_deref(), Some("abc"));
        assert!(f.has_loader("Fabric") && !f.has_loader("NeoForge"));
        let err = f
            .download(std::path::Path::new("x"), "JEI")
            .unwrap_err()
            .to_string();
        assert!(err.contains("only allows downloads from CurseForge"));
    }

    #[test]
    fn modpack_bits() {
        assert_eq!(
            parse_loader("neoforge-21.1.77").unwrap(),
            (Loader::NeoForge, Some("21.1.77".into()))
        );
        assert_eq!(parse_loader("fabric-0.16.10").unwrap().0, Loader::Fabric);
        assert!(parse_loader("quilt-0.20").is_err());
        assert_eq!(major_line("1.21.1"), "1.21");
        assert_eq!(major_line("26.4"), "26");
        let m: Manifest = serde_json::from_str(r#"{"minecraft":{"version":"1.21.1","modLoaders":[{"id":"neoforge-21.1.77","primary":true}]},"name":"Pack","files":[{"projectID":1,"fileID":2,"required":true}],"overrides":"overrides"}"#).unwrap();
        assert_eq!((m.files[0].project_id, m.files[0].file_id), (1, 2));
    }
}
