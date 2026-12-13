//! Modpacks: recommendations, browsing and installing Modrinth packs (.mrpack).
//!
//! Recommendations come from what you already play: the modpacks you installed
//! in Lunar (Lunar records the Modrinth project of each), the mods Lunar
//! downloaded from Modrinth, and your Gravity profiles' mods. Their Modrinth
//! categories (adventure, magic, technology, quests...) make a taste profile;
//! Modrinth's modpacks are scored against it, packs you already have are left
//! out, and each pick says why it was chosen.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::install::Loader;
use crate::modrinth::{API, Hit, SearchResult};
use crate::net::{self, Download};
use crate::profiles::{self, Profile};
use crate::{ProgressFn, is_supported_version, lunar, paths, report};

/// Categories that say little about what a pack plays like.
const BORING: &[&str] = &[
    "library",
    "utility",
    "fabric",
    "forge",
    "neoforge",
    "quilt",
    "minecraft",
    "datapack",
    "management",
    "lightweight",
];

fn nice(cat: &str) -> String {
    match cat {
        "kitchen-sink" => "big all-in-one packs".into(),
        "worldgen" => "new worlds".into(),
        "game-mechanics" => "new mechanics".into(),
        "technology" => "tech".into(),
        "quests" => "quests".into(),
        "challenging" => "a challenge".into(),
        "multiplayer" => "multiplayer".into(),
        "optimization" => "performance".into(),
        "decoration" => "building and decoration".into(),
        "mobs" => "new mobs".into(),
        "food" => "farming and food".into(),
        "equipment" => "gear".into(),
        "transportation" => "transport".into(),
        "storage" => "storage".into(),
        other => other.replace('-', " "),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendation {
    pub hit: Hit,
    /// 0-100, how well it matches.
    pub score: u32,
    /// "Adventure and quests, like Homestead and Aged".
    pub reason: String,
    /// Newest Minecraft version it supports that Gravity can run.
    pub game_version: Option<String>,
    pub loaders: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Taste {
    /// Category -> weight.
    pub categories: HashMap<String, f64>,
    pub loaders: HashMap<String, f64>,
    /// Packs you have, by Modrinth id -> name.
    pub owned: HashMap<String, String>,
    /// Names of all your modpack profiles (lowercase), to skip look-alikes.
    pub owned_names: Vec<String>,
    /// Owned pack name -> its categories, for "like X" reasons.
    pub owned_categories: Vec<(String, Vec<String>)>,
    pub packs_seen: usize,
    pub mods_seen: usize,
}

#[derive(Deserialize)]
struct ProjectLite {
    id: String,
    title: String,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    additional_categories: Vec<String>,
    #[serde(default)]
    project_type: String,
}

async fn projects(ids: &[String]) -> Vec<ProjectLite> {
    let mut out = Vec::new();
    for chunk in ids.chunks(100) {
        let q = serde_json::to_string(chunk).unwrap_or_default();
        let r: Result<Vec<ProjectLite>> = async {
            Ok(net::client()
                .get(format!("{API}/projects"))
                .query(&[("ids", q.as_str())])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?)
        }
        .await;
        out.extend(r.unwrap_or_default());
    }
    out
}

/// Modrinth project ids for mod files, by SHA-1.
async fn projects_for_hashes(hashes: &[String]) -> Vec<String> {
    #[derive(Deserialize)]
    struct V {
        project_id: String,
    }
    let mut ids = HashSet::new();
    for chunk in hashes.chunks(500) {
        let r: Result<HashMap<String, V>> = async {
            Ok(net::client()
                .post(format!("{API}/version_files"))
                .json(&json!({"hashes": chunk, "algorithm": "sha1"}))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?)
        }
        .await;
        ids.extend(r.unwrap_or_default().into_values().map(|v| v.project_id));
    }
    ids.into_iter().collect()
}

/// Builds the taste profile from Lunar and Gravity.
pub async fn taste() -> Taste {
    let mut t = Taste::default();
    let packs = lunar::owned_packs().unwrap_or_default();
    let now = crate::profiles::now() as i64;
    for p in &packs {
        t.owned_names.push(p.name.to_lowercase());
        for l in &p.loaders {
            *t.loaders.entry(l.clone()).or_default() += 1.0;
        }
    }
    // Packs installed from Modrinth: their categories count most, newer ones more.
    let ids: Vec<String> = packs.iter().filter_map(|p| p.modrinth_id.clone()).collect();
    let when: HashMap<String, i64> = packs
        .iter()
        .filter_map(|p| p.modrinth_id.clone().map(|id| (id, p.created_at)))
        .collect();
    for pr in projects(&ids).await {
        let age_days = ((now - when.get(&pr.id).copied().unwrap_or(0)) / 86_400).max(0) as f64;
        let w = 3.0 * (0.5 + 0.5 * (-age_days / 120.0).exp());
        let cats: Vec<String> = pr
            .categories
            .iter()
            .chain(&pr.additional_categories)
            .cloned()
            .collect();
        for c in &cats {
            *t.categories.entry(c.clone()).or_default() += w;
        }
        t.owned.insert(pr.id.clone(), pr.title.clone());
        t.owned_names.push(pr.title.to_lowercase());
        t.owned_categories.push((short_name(&pr.title), cats));
        t.packs_seen += 1;
    }
    // Mods Lunar got from Modrinth, plus Gravity's own profiles' mods.
    let mut hashes = lunar::modrinth_mod_hashes().unwrap_or_default();
    for p in profiles::list().unwrap_or_default() {
        for e in std::fs::read_dir(profiles::mods_dir(&p.id))
            .into_iter()
            .flatten()
            .flatten()
        {
            if e.file_name().to_string_lossy().ends_with(".jar") {
                if let Ok(h) = net::sha1_file(&e.path()) {
                    hashes.push(h);
                }
            }
        }
    }
    hashes.sort();
    hashes.dedup();
    let mod_ids = projects_for_hashes(&hashes).await;
    let mods = projects(&mod_ids).await;
    let n = mods
        .iter()
        .filter(|m| m.project_type == "mod")
        .count()
        .max(1) as f64;
    for m in mods.iter().filter(|m| m.project_type == "mod") {
        for c in m.categories.iter().chain(&m.additional_categories) {
            // All your mods together weigh about as much as a few packs.
            *t.categories.entry(c.clone()).or_default() += 12.0 / n;
        }
    }
    t.mods_seen = mods.len();
    for b in BORING {
        t.categories.remove(*b);
    }
    t
}

fn supported_versions(h: &Hit) -> Vec<String> {
    let mut v: Vec<String> = h
        .versions
        .iter()
        .filter(|v| is_supported_version(v))
        .cloned()
        .collect();
    v.sort_by(|a, b| version_key(b).cmp(&version_key(a)));
    v
}

/// "1.21.11" -> [1, 21, 11]; "26.4" -> [26, 4]. Old-style 1.x sorts below 26.x.
fn version_key(v: &str) -> Vec<u32> {
    v.split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect()
}

fn pack_loaders(h: &Hit) -> Vec<String> {
    h.categories
        .iter()
        .filter(|c| matches!(c.as_str(), "fabric" | "forge" | "neoforge"))
        .cloned()
        .collect()
}

async fn search_packs_raw(
    query: &str,
    category: Option<&str>,
    index: &str,
    offset: u64,
    limit: u32,
) -> Result<SearchResult> {
    let mut facets = vec![
        json!(["project_type:modpack"]),
        json!([
            "categories:fabric",
            "categories:forge",
            "categories:neoforge"
        ]),
    ];
    if let Some(c) = category.filter(|c| !c.is_empty()) {
        facets.push(json!([format!("categories:{c}")]));
    }
    Ok(net::client()
        .get(format!("{API}/search"))
        .query(&[
            ("query", query),
            ("facets", &serde_json::Value::Array(facets).to_string()),
            ("limit", &limit.to_string()),
            ("offset", &offset.to_string()),
            ("index", index),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Browse Modrinth modpacks Gravity can run (Fabric, Forge or NeoForge).
pub async fn search(
    query: &str,
    offset: u64,
    category: Option<&str>,
    sort: &str,
) -> Result<SearchResult> {
    let index = match sort {
        "downloads" | "follows" | "newest" | "updated" | "relevance" => sort,
        _ if query.is_empty() => "follows",
        _ => "relevance",
    };
    let mut r = search_packs_raw(query, category, index, offset, 24).await?;
    r.hits.retain(|h| !supported_versions(h).is_empty());
    Ok(r)
}

/// Tags almost every pack has count for less.
fn tag_weight(c: &str) -> f64 {
    match c {
        "multiplayer" | "optimization" => 0.3,
        "adventure" => 0.7,
        _ => 1.0,
    }
}

/// Packs only meant for servers, or that don't run on the client.
fn server_only(h: &Hit) -> bool {
    let t = h.title.to_lowercase();
    h.client_side.as_deref() == Some("unsupported")
        || [
            "server side",
            "server-side",
            "serverside",
            "server pack",
            "server modpack",
            "server only",
        ]
        .iter()
        .any(|w| t.contains(w))
}

fn pack_cats(h: &Hit) -> Vec<String> {
    let set: HashSet<&String> = h
        .categories
        .iter()
        .chain(&h.display_categories)
        .filter(|c| !BORING.contains(&c.as_str()))
        .collect();
    set.into_iter().cloned().collect()
}

/// Rarer categories say more about a pack: inverse document frequency over
/// the candidates.
fn idf(cands: &[Hit]) -> HashMap<String, f64> {
    let mut df: HashMap<String, f64> = HashMap::new();
    for h in cands {
        for c in pack_cats(h) {
            *df.entry(c).or_default() += 1.0;
        }
    }
    let n = cands.len().max(1) as f64;
    df.into_iter()
        .map(|(c, d)| (c, (n / (1.0 + d)).ln().max(0.0) + 0.3))
        .collect()
}

fn score(h: &Hit, t: &Taste, idf: &HashMap<String, f64>) -> (f64, Vec<String>) {
    let cats = pack_cats(h);
    let total: f64 = t.categories.values().sum::<f64>().max(1.0);
    let mut matched: Vec<(String, f64)> = cats
        .iter()
        .filter_map(|c| {
            let w =
                t.categories.get(c)? / total * tag_weight(c) * idf.get(c).copied().unwrap_or(1.0);
            Some((c.clone(), w))
        })
        .collect();
    matched.sort_by(|a, b| b.1.total_cmp(&a.1));
    let overlap: f64 = matched.iter().map(|m| m.1).sum::<f64>() / (cats.len().max(1) as f64).sqrt();
    let loader_total: f64 = t.loaders.values().sum::<f64>().max(1.0);
    let loader = pack_loaders(h)
        .iter()
        .filter_map(|l| t.loaders.get(l))
        .fold(0.0f64, |a, w| a.max(*w / loader_total));
    let popularity = ((h.follows as f64 + 10.0).ln() / 12.0).min(1.0);
    let fresh = h
        .date_modified
        .as_deref()
        .and_then(|d| d.get(..4)?.parse::<i32>().ok())
        .map_or(0.0, |y| {
            if y >= 2026 {
                1.0
            } else if y == 2025 {
                0.6
            } else {
                0.2
            }
        });
    let s = overlap * 4.0 + loader * 0.3 + popularity * 0.45 + fresh * 0.2;
    (s, matched.into_iter().take(3).map(|m| m.0).collect())
}

fn reason(matched: &[String], t: &Taste, idf: &HashMap<String, f64>) -> String {
    let words: Vec<String> = matched.iter().take(2).map(|c| nice(c)).collect();
    let what = match words.as_slice() {
        [] => "Popular right now".to_string(),
        [a] => capital(a),
        [a, b, ..] => format!("{} and {b}", capital(a)),
    };
    // Your packs that share the most telling of these categories.
    let mut like: Vec<(f64, &String)> = t
        .owned_categories
        .iter()
        .map(|(name, cats)| {
            let shared: f64 = matched
                .iter()
                .filter(|m| cats.contains(m))
                .map(|m| idf.get(m).copied().unwrap_or(1.0) * tag_weight(m))
                .sum();
            // Prefer packs made of the same things, not just big ones.
            (shared / (cats.len().max(1) as f64).sqrt(), name)
        })
        .filter(|(w, _)| *w > 0.0)
        .collect();
    like.sort_by(|a, b| b.0.total_cmp(&a.0));
    let names: Vec<&str> = like.iter().take(2).map(|(_, n)| n.as_str()).collect();
    match names.as_slice() {
        [] => what,
        [a] => format!("{what}, like {a}"),
        [a, b, ..] => format!("{what}, like {a} and {b}"),
    }
}

/// "Medieval MC [NEOFORGE] MMC5" -> "Medieval MC".
fn short_name(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in title.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    // Drop a trailing version code like "MMC5" or "v2".
    let keep = match words.last() {
        Some(w) if words.len() > 1 && w.chars().any(|c| c.is_ascii_digit()) && w.len() <= 6 => {
            words.len() - 1
        }
        _ => words.len(),
    };
    words[..keep].join(" ")
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn looks_owned(h: &Hit, t: &Taste) -> bool {
    if t.owned.contains_key(&h.project_id) {
        return true;
    }
    let title = h.title.to_lowercase();
    let core: String = title.chars().filter(|c| c.is_alphanumeric()).collect();
    t.owned_names.iter().any(|n| {
        let n2: String = n.chars().filter(|c| c.is_alphanumeric()).collect();
        n2.len() >= 5 && (core.starts_with(&n2) || n2.starts_with(&core))
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendations {
    pub picks: Vec<Recommendation>,
    /// "Based on 9 packs and 1,240 mods you play".
    pub based_on: String,
    pub made_at: u64,
}

fn cache_file() -> PathBuf {
    paths::cache().join("modpack-picks.json")
}

/// Packs you might like, best first. Cached for six hours unless `fresh`.
pub async fn recommend(fresh: bool) -> Result<Recommendations> {
    if !fresh {
        if let Some(c) = std::fs::read(cache_file())
            .ok()
            .and_then(|b| serde_json::from_slice::<Recommendations>(&b).ok())
        {
            if profiles::now().saturating_sub(c.made_at) < 6 * 3600 {
                return Ok(c);
            }
        }
    }
    let t = taste().await;
    // Candidates: the most-followed packs overall and in your top categories.
    let mut top: Vec<(&String, &f64)> = t.categories.iter().collect();
    top.sort_by(|a, b| b.1.total_cmp(a.1));
    let mut searches: Vec<(Option<String>, &'static str)> =
        vec![(None, "follows"), (None, "updated")];
    for (c, _) in top.iter().take(5) {
        searches.push((Some((*c).clone()), "follows"));
    }
    let results = futures_join(
        searches
            .into_iter()
            .map(|(c, i)| async move { search_packs_raw("", c.as_deref(), i, 0, 60).await }),
    )
    .await;
    let mut seen = HashSet::new();
    let mut cands: Vec<Hit> = Vec::new();
    for r in results.into_iter().flatten() {
        for h in r.hits {
            if seen.insert(h.project_id.clone())
                && !looks_owned(&h, &t)
                && !server_only(&h)
                && !supported_versions(&h).is_empty()
            {
                cands.push(h);
            }
        }
    }
    let idf = idf(&cands);
    let mut picks: Vec<(f64, Recommendation)> = cands
        .into_iter()
        .map(|h| {
            let (s, matched) = score(&h, &t, &idf);
            (
                s,
                Recommendation {
                    reason: reason(&matched, &t, &idf),
                    game_version: supported_versions(&h).first().cloned(),
                    loaders: pack_loaders(&h),
                    score: 0,
                    hit: h,
                },
            )
        })
        .collect();
    picks.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Variety: at most two picks per theme word (e.g. "cobblemon").
    let mut themes: HashMap<String, u32> = HashMap::new();
    picks.retain(|(_, r)| {
        let words: Vec<String> = r
            .hit
            .title
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 5)
            .map(str::to_string)
            .collect();
        if words
            .iter()
            .any(|w| themes.get(w).copied().unwrap_or(0) >= 2)
        {
            return false;
        }
        for w in words {
            *themes.entry(w).or_default() += 1;
        }
        true
    });
    let best = picks.first().map_or(1.0, |p| p.0).max(0.01);
    let picks: Vec<Recommendation> = picks
        .into_iter()
        .take(30)
        .map(|(s, mut r)| {
            r.score = ((s / best) * 100.0).round().clamp(1.0, 100.0) as u32;
            r
        })
        .collect();
    let based_on = match (t.packs_seen, t.mods_seen) {
        (0, 0) => "Popular modpacks (play a few packs or add mods and picks get personal)".into(),
        (p, m) => format!(
            "Based on {p} modpack{} and {m} mod{} you play",
            if p == 1 { "" } else { "s" },
            if m == 1 { "" } else { "s" }
        ),
    };
    let rec = Recommendations {
        picks,
        based_on,
        made_at: profiles::now(),
    };
    if let Ok(b) = serde_json::to_vec(&rec) {
        let _ = std::fs::create_dir_all(paths::cache());
        let _ = std::fs::write(cache_file(), b);
    }
    Ok(rec)
}

async fn futures_join<F, T>(futs: impl Iterator<Item = F>) -> Vec<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let handles: Vec<_> = futs.map(tokio::spawn).collect();
    let mut out = Vec::new();
    for h in handles {
        if let Ok(v) = h.await {
            out.push(v);
        }
    }
    out
}

// ---------- installing (.mrpack) ----------

#[derive(Debug, Clone, Deserialize)]
struct PackVersion {
    id: String,
    version_number: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    version_type: String,
    files: Vec<PackFile>,
}
#[derive(Debug, Clone, Deserialize)]
struct PackFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    hashes: HashMap<String, String>,
    size: u64,
}

#[derive(Deserialize)]
struct Index {
    name: String,
    files: Vec<IndexFile>,
    dependencies: HashMap<String, String>,
}
#[derive(Deserialize)]
struct IndexFile {
    path: String,
    hashes: HashMap<String, String>,
    #[serde(default)]
    env: Option<HashMap<String, String>>,
    downloads: Vec<String>,
    #[serde(rename = "fileSize", default)]
    file_size: Option<u64>,
}

/// A relative path inside the pack that stays inside the game folder.
pub(crate) fn safe_rel(p: &str) -> Option<PathBuf> {
    let path = Path::new(p);
    if path.is_absolute() || p.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Picks the version to install: newest release Gravity can run.
async fn pick_version(project: &str) -> Result<PackVersion> {
    let list: Vec<PackVersion> = net::get_json(&format!("{API}/project/{project}/version")).await?;
    let ok = |v: &&PackVersion| {
        v.game_versions.iter().any(|g| is_supported_version(g))
            && v.loaders
                .iter()
                .any(|l| matches!(l.as_str(), "fabric" | "forge" | "neoforge"))
    };
    list.iter()
        .filter(ok)
        .find(|v| v.version_type == "release")
        .or_else(|| list.iter().find(ok))
        .cloned()
        .ok_or_else(|| anyhow!("This modpack has no version with Fabric, Forge or NeoForge"))
}

/// Downloads a Modrinth modpack and makes a Gravity profile from it.
pub async fn install(project: &str, title: &str, progress: &ProgressFn) -> Result<Profile> {
    report(
        progress,
        "modpack",
        format!("Finding the right version of {title}"),
        0,
        1,
    );
    let version = pick_version(project).await?;
    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or(version.files.first())
        .ok_or_else(|| anyhow!("This version has no file"))?;
    let mrpack = paths::cache().join("modpacks").join(&file.filename);
    report(
        progress,
        "modpack",
        format!("Downloading {}", file.filename),
        0,
        1,
    );
    net::download(&Download {
        url: file.url.clone(),
        path: mrpack.clone(),
        sha1: file.hashes.get("sha1").cloned(),
        size: Some(file.size),
    })
    .await?;

    let mut zip =
        zip::ZipArchive::new(std::fs::File::open(&mrpack)?).context("opening the modpack")?;
    let index: Index = {
        let mut s = String::new();
        zip.by_name("modrinth.index.json")
            .context("not a Modrinth modpack (no modrinth.index.json)")?
            .read_to_string(&mut s)?;
        serde_json::from_str(&s)?
    };
    let game = index
        .dependencies
        .get("minecraft")
        .cloned()
        .ok_or_else(|| anyhow!("The modpack doesn't say its Minecraft version"))?;
    let (loader, loader_version) = if let Some(v) = index.dependencies.get("neoforge") {
        (Loader::NeoForge, Some(v.clone()))
    } else if let Some(v) = index.dependencies.get("forge") {
        (Loader::Forge, Some(v.clone()))
    } else if let Some(v) = index.dependencies.get("fabric-loader") {
        (Loader::Fabric, Some(v.clone()))
    } else if index.dependencies.contains_key("quilt-loader") {
        bail!("This modpack needs Quilt, which Gravity doesn't run");
    } else {
        (Loader::Vanilla, None)
    };
    if !is_supported_version(&game) {
        bail!("This modpack names \"{game}\", which isn't a Minecraft version Gravity knows");
    }

    let mut profile = profiles::create(&index.name, &game, loader)?;
    profile.loader_version = loader_version;
    profile.modpack = Some(crate::profiles::ModpackInfo {
        project_id: project.to_string(),
        version_id: version.id.clone(),
        version_number: version.version_number.clone(),
        title: title.to_string(),
    });
    profiles::save(&profile)?;
    let game_dir = profiles::game_dir(&profile.id);

    // Files the pack downloads (mods, shaders, resource packs).
    let mut items = Vec::new();
    for f in &index.files {
        if f.env
            .as_ref()
            .and_then(|e| e.get("client"))
            .is_some_and(|c| c == "unsupported")
        {
            continue;
        }
        let Some(rel) = safe_rel(&f.path) else {
            continue;
        };
        let Some(url) = f.downloads.first() else {
            continue;
        };
        items.push(Download {
            url: url.clone(),
            path: game_dir.join(rel),
            sha1: f.hashes.get("sha1").cloned(),
            size: f.file_size,
        });
    }
    let n = items.len();
    net::download_all("modpack", items, progress)
        .await
        .with_context(|| format!("downloading the pack's {n} files"))?;

    // Config and other files that come inside the pack.
    let total = zip.len() as u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let rel = name
            .strip_prefix("overrides/")
            .or_else(|| name.strip_prefix("client-overrides/"));
        let Some(rel) = rel.and_then(safe_rel) else {
            continue;
        };
        let dest = game_dir.join(rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut out = std::fs::File::create(&dest)?;
        std::io::copy(&mut entry, &mut out)?;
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
    report(
        progress,
        "modpack",
        format!("{} is ready", index.name),
        1,
        1,
    );
    Ok(profile)
}
