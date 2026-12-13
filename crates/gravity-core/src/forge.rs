//! Forge and NeoForge: which builds exist, and running their installers the way
//! the official launcher does (libraries, then the installer's "processors",
//! which remap and patch the Minecraft jar).

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::install::Loader;
use crate::net::{self, Download};
use crate::version_json::VersionJson;
use crate::{ProgressFn, paths, report};

const FORGE_MAVEN: &str = "https://maven.minecraftforge.net";
const NEO_MAVEN: &str = "https://maven.neoforged.net/releases";

fn metadata_url(loader: Loader) -> &'static str {
    match loader {
        Loader::NeoForge => {
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml"
        }
        _ => "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml",
    }
}

/// Fetches a text file, falling back to the last copy in the cache when offline.
async fn cached_text(url: &str, name: &str) -> Result<String> {
    let cache = paths::cache().join(name);
    let fresh = async {
        let r = net::client().get(url).send().await?.error_for_status()?;
        anyhow::Ok(r.text().await?)
    };
    match fresh.await {
        Ok(t) => {
            let _ = std::fs::create_dir_all(paths::cache());
            let _ = std::fs::write(&cache, &t);
            Ok(t)
        }
        Err(e) => std::fs::read_to_string(&cache).map_err(|_| e),
    }
}

fn maven_versions(xml: &str) -> Vec<String> {
    xml.split("<version>")
        .skip(1)
        .filter_map(|s| s.split("</version>").next())
        .map(|s| s.trim().to_string())
        .collect()
}

/// Numeric sort key: "21.1.268" > "21.1.77", and "-beta" sorts below the release.
fn version_key(v: &str) -> (Vec<u64>, bool) {
    let (nums, pre) = match v.split_once('-') {
        Some((n, _)) => (n, true),
        None => (v, false),
    };
    (
        nums.split('.').map(|p| p.parse().unwrap_or(0)).collect(),
        !pre,
    )
}

/// NeoForge numbers builds after the game: 1.21.1 -> 21.1.x, 1.21 -> 21.0.x,
/// 26.1 -> 26.1.0.x, 26.1.2 -> 26.1.2.x. (1.20.1 is Forge-only.)
fn neo_prefix(game: &str) -> Option<String> {
    let parts: Vec<&str> = game.split('.').collect();
    if parts.iter().any(|p| p.parse::<u32>().is_err()) {
        return None;
    }
    if parts[0] == "1" {
        let minor = parts.get(1)?;
        let patch = parts.get(2).copied().unwrap_or("0");
        if *minor == "20" && patch == "1" {
            return None;
        }
        Some(format!("{minor}.{patch}."))
    } else {
        let minor = parts.get(1).copied().unwrap_or("0");
        let patch = parts.get(2).copied().unwrap_or("0");
        Some(format!("{}.{minor}.{patch}.", parts[0]))
    }
}

/// Builds of `loader` for Minecraft `game`, newest first. For Forge these are
/// the Forge part only ("47.4.28"), for NeoForge the whole version ("21.1.268").
pub async fn versions(game: &str, loader: Loader) -> Result<Vec<String>> {
    let name = match loader {
        Loader::NeoForge => "neoforge-maven-metadata.xml",
        Loader::Forge => "forge-maven-metadata.xml",
        _ => bail!("not a Forge-type loader"),
    };
    let xml = cached_text(metadata_url(loader), name).await?;
    let mut list: Vec<String> = match loader {
        Loader::NeoForge => match neo_prefix(game) {
            Some(prefix) => maven_versions(&xml)
                .into_iter()
                .filter(|v| v.starts_with(&prefix))
                .collect(),
            None => Vec::new(),
        },
        _ => {
            let prefix = format!("{game}-");
            maven_versions(&xml)
                .into_iter()
                .filter_map(|v| v.strip_prefix(&prefix).map(String::from))
                // "1.20.1-47.4.28" but not "1.20.1-pre1-..." style oddities
                .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
                .collect()
        }
    };
    list.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    list.dedup();
    Ok(list)
}

/// The build Gravity picks by default: Forge's "recommended" (else latest),
/// NeoForge's newest non-beta (else newest beta).
pub async fn latest(game: &str, loader: Loader) -> Result<Option<String>> {
    if loader == Loader::Forge {
        #[derive(Deserialize)]
        struct Promos {
            promos: HashMap<String, String>,
        }
        let url = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
        if let Ok(text) = cached_text(url, "forge-promotions.json").await {
            if let Ok(p) = serde_json::from_str::<Promos>(&text) {
                for k in [format!("{game}-recommended"), format!("{game}-latest")] {
                    if let Some(v) = p.promos.get(&k) {
                        // Old builds are filed as "10.13.4.1614-1.7.10".
                        let list = versions(game, loader).await.unwrap_or_default();
                        let full = list
                            .iter()
                            .find(|x| *x == v || x.starts_with(&format!("{v}-")))
                            .cloned();
                        return Ok(Some(full.unwrap_or_else(|| v.clone())));
                    }
                }
            }
        }
    }
    let list = versions(game, loader).await?;
    Ok(list
        .iter()
        .find(|v| !v.contains('-'))
        .or(list.first())
        .cloned())
}

/// Version id the installer's version.json uses.
pub fn version_id(loader: Loader, game: &str, v: &str) -> String {
    match loader {
        Loader::NeoForge => format!("neoforge-{v}"),
        _ => format!("{game}-forge-{v}"),
    }
}

fn installer_url(loader: Loader, game: &str, v: &str) -> String {
    match loader {
        Loader::NeoForge => {
            format!("{NEO_MAVEN}/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar")
        }
        _ => format!(
            "{FORGE_MAVEN}/net/minecraftforge/forge/{game}-{v}/forge-{game}-{v}-installer.jar"
        ),
    }
}

async fn installer(loader: Loader, game: &str, v: &str) -> Result<PathBuf> {
    let url = installer_url(loader, game, v);
    let file = url.rsplit('/').next().unwrap().to_string();
    let path = paths::cache().join("installers").join(file);
    if !path.exists() {
        net::download(&Download {
            url,
            path: path.clone(),
            sha1: None,
            size: None,
        })
        .await
        .with_context(|| format!("downloading the {} {v} installer", loader_label(loader)))?;
    }
    Ok(path)
}

pub fn loader_label(l: Loader) -> &'static str {
    match l {
        Loader::NeoForge => "NeoForge",
        Loader::Forge => "Forge",
        Loader::Fabric => "Fabric",
        Loader::Vanilla => "Vanilla",
    }
}

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<Vec<u8>> {
    let mut e = zip
        .by_name(name)
        .with_context(|| format!("installer has no {name}"))?;
    let mut buf = Vec::new();
    e.read_to_end(&mut buf)?;
    Ok(buf)
}

/// The loader's version.json (it `inheritsFrom` the vanilla version).
pub async fn version_json(loader: Loader, game: &str, v: &str) -> Result<VersionJson> {
    let id = version_id(loader, game, v);
    let path = paths::versions().join(&id).join(format!("{id}.json"));
    if !path.exists() {
        let inst = installer(loader, game, v).await?;
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&inst)?)?;
        let bytes = match read_entry(&mut zip, "version.json") {
            Ok(b) => b,
            Err(_) => legacy_install(&mut zip)?,
        };
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, bytes)?;
    }
    serde_json::from_slice(&std::fs::read(&path)?)
        .with_context(|| format!("reading {}", path.display()))
}

/// Forge for 1.12.2 and older: install_profile.json holds the version file
/// ("versionInfo") and says which jar inside the installer is Forge itself.
/// There are no install steps: the jar just goes into the libraries folder.
fn legacy_install(zip: &mut zip::ZipArchive<std::fs::File>) -> Result<Vec<u8>> {
    let profile: serde_json::Value =
        serde_json::from_slice(&read_entry(zip, "install_profile.json")?)
            .context("reading install_profile.json")?;
    let info = profile
        .get("versionInfo")
        .ok_or_else(|| anyhow!("This Forge installer has no version info"))?;
    let install = &profile["install"];
    if let (Some(coord), Some(file)) = (install["path"].as_str(), install["filePath"].as_str()) {
        let out = lib_path(coord)?;
        if !out.exists() {
            let bytes = read_entry(zip, file)?;
            std::fs::create_dir_all(out.parent().unwrap())?;
            std::fs::write(&out, bytes)?;
        }
    }
    Ok(serde_json::to_vec_pretty(info)?)
}

#[derive(Deserialize)]
struct InstallProfile {
    #[serde(default)]
    data: HashMap<String, SidedData>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<crate::version_json::Library>,
}
#[derive(Deserialize)]
struct SidedData {
    client: String,
}
#[derive(Deserialize)]
struct Processor {
    #[serde(default)]
    sides: Option<Vec<String>>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
}

fn lib_path(coord: &str) -> Result<PathBuf> {
    Ok(paths::libraries()
        .join(paths::maven_path(coord).ok_or_else(|| anyhow!("bad library name {coord}"))?))
}

fn main_class(jar: &Path) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(jar)?)?;
    let manifest =
        String::from_utf8_lossy(&read_entry(&mut zip, "META-INF/MANIFEST.MF")?).to_string();
    manifest
        .lines()
        .find_map(|l| l.strip_prefix("Main-Class:"))
        .map(|s| s.trim().to_string())
        .ok_or_else(|| anyhow!("{} has no Main-Class", jar.display()))
}

/// Runs the installer: libraries it needs, then its client processors.
/// Skipped when an earlier run finished (marker file).
pub async fn run_installer(
    loader: Loader,
    game: &str,
    v: &str,
    vanilla_jar: &Path,
    java: &Path,
    progress: &ProgressFn,
) -> Result<()> {
    let id = version_id(loader, game, v);
    let marker = paths::versions().join(&id).join(".gravity-installed");
    if marker.exists() {
        return Ok(());
    }
    let label = loader_label(loader);
    report(progress, "install", format!("Installing {label} {v}"), 0, 1);
    let inst = installer(loader, game, v).await?;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&inst)?)?;
    if zip.by_name("version.json").is_err() {
        // Old Forge: everything was done when its version file was read.
        legacy_install(&mut zip)?;
        std::fs::create_dir_all(marker.parent().unwrap())?;
        std::fs::write(&marker, b"ok")?;
        return Ok(());
    }
    let profile: InstallProfile =
        serde_json::from_slice(&read_entry(&mut zip, "install_profile.json")?)
            .context("reading install_profile.json")?;

    // Jars shipped inside the installer (maven/...), then the rest from the web.
    let libs = paths::libraries();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let Some(rel) = e.name().strip_prefix("maven/").map(String::from) else {
            continue;
        };
        if e.is_dir() || rel.is_empty() {
            continue;
        }
        let out = libs.join(&rel);
        if !out.exists() {
            std::fs::create_dir_all(out.parent().unwrap())?;
            let mut buf = Vec::new();
            e.read_to_end(&mut buf)?;
            std::fs::write(&out, buf)?;
        }
    }
    let mut downloads = Vec::new();
    for lib in &profile.libraries {
        let Some(a) = lib.downloads.as_ref().and_then(|d| d.artifact.clone()) else {
            continue;
        };
        if a.url.is_empty() {
            continue;
        }
        let rel = a.path.clone().or_else(|| paths::maven_path(&lib.name));
        let Some(rel) = rel else { continue };
        downloads.push(Download {
            url: a.url,
            path: libs.join(rel),
            sha1: a.sha1,
            size: a.size,
        });
    }
    net::download_all("libraries", downloads, progress).await?;

    // Values processors refer to as {KEY}.
    let tmp = paths::cache().join("installer-data").join(&id);
    let mut data: HashMap<String, String> = HashMap::new();
    for (k, d) in &profile.data {
        let v = &d.client;
        let val = if let Some(coord) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            lib_path(coord)?.display().to_string()
        } else if let Some(lit) = v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
            lit.to_string()
        } else if let Some(inner) = v.strip_prefix('/') {
            let out = tmp.join(inner);
            std::fs::create_dir_all(out.parent().unwrap())?;
            std::fs::write(&out, read_entry(&mut zip, inner)?)?;
            out.display().to_string()
        } else {
            v.clone()
        };
        data.insert(k.clone(), val);
    }
    data.insert("SIDE".into(), "client".into());
    data.insert("MINECRAFT_JAR".into(), vanilla_jar.display().to_string());
    data.insert("MINECRAFT_VERSION".into(), game.into());
    data.insert("ROOT".into(), paths::root().display().to_string());
    data.insert("INSTALLER".into(), inst.display().to_string());
    data.insert("LIBRARY_DIR".into(), libs.display().to_string());
    let resolve = |arg: &str| -> Result<String> {
        if let Some(coord) = arg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            return Ok(lib_path(coord)?.display().to_string());
        }
        let mut out = arg.to_string();
        for (k, val) in &data {
            out = out.replace(&format!("{{{k}}}"), val);
        }
        Ok(out)
    };

    // processors need java.exe (javaw has no console output to read)
    let java = {
        let j = java.with_file_name("java.exe");
        if j.exists() { j } else { java.to_path_buf() }
    };
    let todo: Vec<&Processor> = profile
        .processors
        .iter()
        .filter(|p| {
            p.sides
                .as_ref()
                .is_none_or(|s| s.iter().any(|x| x == "client"))
        })
        .collect();
    let sep = if cfg!(windows) { ";" } else { ":" };
    for (n, p) in todo.iter().enumerate() {
        let jar = lib_path(&p.jar)?;
        let main = main_class(&jar)?;
        let mut cp = vec![jar.display().to_string()];
        for c in &p.classpath {
            cp.push(lib_path(c)?.display().to_string());
        }
        let args = p
            .args
            .iter()
            .map(|a| resolve(a))
            .collect::<Result<Vec<_>>>()?;
        let task = args
            .iter()
            .position(|a| a == "--task")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_else(|| p.jar.split(':').nth(1).unwrap_or("step").to_string());
        report(
            progress,
            "install",
            format!(
                "{label}: {} ({}/{})",
                task.to_lowercase().replace('_', " "),
                n + 1,
                todo.len()
            ),
            n as u64,
            todo.len() as u64,
        );
        let mut cmd = tokio::process::Command::new(&java);
        cmd.arg("-cp").arg(cp.join(sep)).arg(&main).args(&args);
        cmd.current_dir(paths::root());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let out = cmd
            .output()
            .await
            .with_context(|| format!("running {}", p.jar))?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr);
            let tail: Vec<&str> = text.lines().rev().take(8).collect();
            bail!(
                "{label} installer step '{task}' failed:\n{}",
                tail.into_iter().rev().collect::<Vec<_>>().join("\n")
            );
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(marker.parent().unwrap())?;
    std::fs::write(&marker, b"ok")?;
    report(progress, "install", format!("{label} installed"), 1, 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neo_prefixes() {
        assert_eq!(neo_prefix("1.21.1").as_deref(), Some("21.1."));
        assert_eq!(neo_prefix("1.21").as_deref(), Some("21.0."));
        assert_eq!(neo_prefix("1.20.4").as_deref(), Some("20.4."));
        assert_eq!(neo_prefix("1.20.1"), None);
        assert_eq!(neo_prefix("26.1").as_deref(), Some("26.1.0."));
        assert_eq!(neo_prefix("26.1.2").as_deref(), Some("26.1.2."));
    }
    #[test]
    fn ordering() {
        assert!(version_key("21.1.268") > version_key("21.1.77"));
        assert!(version_key("26.4.0.16") > version_key("26.4.0.16-beta"));
    }
}
