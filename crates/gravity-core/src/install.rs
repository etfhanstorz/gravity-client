//! Downloads a version (vanilla, Fabric, Forge or NeoForge) and everything it needs to run.

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::net::{self, Download};
use crate::version_json::{Features, VersionJson, merge, rules_allow};
use crate::{ProgressFn, forge, java, paths, report, versions};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Vanilla,
    #[default]
    Fabric,
    Forge,
    NeoForge,
}

impl Loader {
    /// Forge and NeoForge install the same way (installer + processors).
    pub fn is_forge_like(self) -> bool {
        matches!(self, Loader::Forge | Loader::NeoForge)
    }
}

/// Everything launch needs, after install.
#[derive(Debug, Clone)]
pub struct Installed {
    pub version: VersionJson,
    pub classpath: Vec<PathBuf>,
    pub java: PathBuf,
    /// Java's major version (8, 17, 21, 25...).
    pub java_major: u32,
    pub asset_index: String,
    /// The loader build used (Fabric loader, Forge or NeoForge version).
    pub loader_version: Option<String>,
    /// Assets as plain files (`${game_assets}`): 1.7.2 and older read them
    /// this way instead of by hash.
    pub virtual_assets: Option<PathBuf>,
    /// Before 1.6 the game reads them from `<game dir>/resources`.
    pub map_to_resources: bool,
    /// `-Dlog4j.configurationFile=...` for 1.7 to 1.18 (Mojang's config, which
    /// also blocks Log4Shell).
    pub log_arg: Option<String>,
}

async fn vanilla_json(id: &str) -> Result<VersionJson> {
    let path = paths::versions().join(id).join(format!("{id}.json"));
    if !path.exists() {
        let entry = versions::find(id).await?;
        net::download(&Download {
            url: entry.url,
            path: path.clone(),
            sha1: entry.sha1,
            size: None,
        })
        .await?;
    }
    let bytes = std::fs::read(&path)?;
    serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display()))
}

async fn fabric_json(game: &str, loader: &str) -> Result<VersionJson> {
    let id = format!("fabric-loader-{loader}-{game}");
    let path = paths::versions().join(&id).join(format!("{id}.json"));
    if !path.exists() {
        let profile = versions::fabric_profile(game, loader).await?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, serde_json::to_vec_pretty(&profile)?)?;
    }
    Ok(serde_json::from_slice(&std::fs::read(&path)?)?)
}

/// Which loader build to use: the pinned one, else the newest stable one.
pub async fn pick_loader_version(
    game: &str,
    loader: Loader,
    loader_version: Option<&str>,
) -> Result<Option<String>> {
    if let Some(v) = loader_version {
        return Ok(Some(v.to_string()));
    }
    Ok(match loader {
        Loader::Vanilla => None,
        Loader::Fabric => Some(
            versions::latest_fabric_loader(game)
                .await?
                .ok_or_else(|| anyhow!("Fabric doesn't support {game} yet"))?,
        ),
        Loader::Forge | Loader::NeoForge => {
            Some(forge::latest(game, loader).await?.ok_or_else(|| {
                anyhow!(
                    "{} doesn't support Minecraft {game}",
                    forge::loader_label(loader)
                )
            })?)
        }
    })
}

/// Resolved version JSON for a game version + loader (build already picked).
pub async fn resolve(
    game: &str,
    loader: Loader,
    loader_version: Option<&str>,
) -> Result<VersionJson> {
    let vanilla = vanilla_json(game).await?;
    let lv = pick_loader_version(game, loader, loader_version).await?;
    match (loader, lv) {
        (Loader::Vanilla, _) | (_, None) => Ok(vanilla),
        (Loader::Fabric, Some(lv)) => Ok(merge(fabric_json(game, &lv).await?, vanilla)),
        (_, Some(lv)) => Ok(merge(
            forge::version_json(loader, game, &lv).await?,
            vanilla,
        )),
    }
}

/// Downloads client jar, libraries, assets and Java. Safe to call every launch:
/// files already present are skipped.
pub async fn install(
    game: &str,
    loader: Loader,
    loader_version: Option<&str>,
    progress: &ProgressFn,
) -> Result<Installed> {
    report(
        progress,
        "install",
        format!("Preparing Minecraft {game}"),
        0,
        1,
    );
    let loader_version = pick_loader_version(game, loader, loader_version).await?;
    let version = resolve(game, loader, loader_version.as_deref()).await?;
    let features = Features::new();

    // Client jar lives with the vanilla version.
    let client_jar = paths::versions().join(game).join(format!("{game}.jar"));
    let mut downloads = Vec::new();
    if let Some(client) = version.downloads.as_ref().and_then(|d| d.client.clone()) {
        downloads.push(Download {
            url: client.url,
            path: client_jar.clone(),
            sha1: client.sha1,
            size: client.size,
        });
    }

    // Libraries (and, before 1.19, the jars their native libraries come in).
    let mut classpath = Vec::new();
    let mut native_jars: Vec<(PathBuf, Vec<String>)> = Vec::new();
    for lib in &version.libraries {
        if !rules_allow(lib.rules.as_deref(), &features) {
            continue;
        }
        if let Some(cls) = lib.native_classifier() {
            let a = lib
                .downloads
                .as_ref()
                .and_then(|d| d.classifiers.as_ref())
                .and_then(|c| c.get(&cls))
                .cloned();
            let (rel, url, sha1, size) = match a {
                Some(a) => (
                    a.path
                        .clone()
                        .or_else(|| paths::maven_path(&format!("{}:{cls}", lib.name))),
                    a.url,
                    a.sha1,
                    a.size,
                ),
                None => {
                    let rel = paths::maven_path(&format!("{}:{cls}", lib.name));
                    let base = lib
                        .url
                        .clone()
                        .unwrap_or_else(|| "https://libraries.minecraft.net/".into());
                    let url = rel
                        .as_ref()
                        .map(|r| format!("{}/{r}", base.trim_end_matches('/')))
                        .unwrap_or_default();
                    (rel, url, None, None)
                }
            };
            if let Some(rel) = rel {
                let path = paths::libraries().join(rel);
                downloads.push(Download {
                    url,
                    path: path.clone(),
                    sha1,
                    size,
                });
                let exclude = lib.extract.clone().unwrap_or_default().exclude;
                native_jars.push((path, exclude));
            }
        }
        // Natives-only entries (lwjgl-platform, jinput-platform) have no jar of
        // their own: in old files that's natives with no download list.
        if lib.natives.is_some() && lib.downloads.as_ref().is_none_or(|d| d.artifact.is_none()) {
            continue;
        }
        let (rel, url, sha1, size) = match lib.downloads.as_ref().map(|d| d.artifact.clone()) {
            Some(Some(a)) => {
                let rel = a.path.clone().or_else(|| paths::maven_path(&lib.name));
                (rel, a.url, a.sha1, a.size)
            }
            // Listed with downloads but no main jar: nothing to put on the classpath.
            Some(None) => continue,
            None => {
                let Some(rel) = paths::maven_path(&lib.name) else {
                    continue;
                };
                let base = lib
                    .url
                    .clone()
                    .unwrap_or_else(|| "https://libraries.minecraft.net/".into());
                let url = format!("{}/{}", base.trim_end_matches('/'), rel);
                (Some(rel), url, lib.sha1.clone(), lib.size)
            }
        };
        let Some(rel) = rel else { continue };
        let path = paths::libraries().join(&rel);
        if !url.is_empty() {
            downloads.push(Download {
                url,
                path: path.clone(),
                sha1,
                size,
            });
        }
        classpath.push(path);
    }
    net::download_all("libraries", downloads, progress).await?;
    extract_natives(&native_jars, &paths::natives(&version.id))?;
    // Forge/NeoForge expect the game jar under their own version id
    // (their -DignoreList names "${version_name}.jar"), like the official launcher.
    let game_jar = if loader.is_forge_like() {
        let own = paths::versions()
            .join(&version.id)
            .join(format!("{}.jar", version.id));
        if !own.exists() {
            std::fs::create_dir_all(own.parent().unwrap())?;
            std::fs::copy(&client_jar, &own).context("copying the Minecraft jar")?;
        }
        own
    } else {
        client_jar.clone()
    };
    classpath.push(game_jar);

    // Assets.
    let index = version
        .asset_index
        .clone()
        .ok_or_else(|| anyhow!("version has no asset index"))?;
    let index_path = paths::assets()
        .join("indexes")
        .join(format!("{}.json", index.id));
    net::download(&Download {
        url: index.url.clone(),
        path: index_path.clone(),
        sha1: index.sha1.clone(),
        size: index.size,
    })
    .await?;
    #[derive(Deserialize)]
    struct AssetIndex {
        objects: HashMap<String, AssetObject>,
        /// 1.6 to 1.7.2: the game wants plain files, not hashes.
        #[serde(default, rename = "virtual")]
        is_virtual: bool,
        /// Before 1.6: plain files in the game folder's `resources`.
        #[serde(default)]
        map_to_resources: bool,
    }
    #[derive(Deserialize)]
    struct AssetObject {
        hash: String,
        size: u64,
    }
    let idx: AssetIndex = serde_json::from_slice(&std::fs::read(&index_path)?)?;
    let legacy = idx.is_virtual || idx.map_to_resources;
    let names: Vec<(String, String)> = if legacy {
        idx.objects
            .iter()
            .map(|(n, o)| (n.clone(), o.hash.clone()))
            .collect()
    } else {
        Vec::new()
    };
    let assets: Vec<Download> = idx
        .objects
        .into_values()
        .map(|o| {
            let prefix = &o.hash[..2];
            Download {
                url: format!(
                    "https://resources.download.minecraft.net/{prefix}/{}",
                    o.hash
                ),
                path: paths::assets().join("objects").join(prefix).join(&o.hash),
                sha1: Some(o.hash.clone()),
                size: Some(o.size),
            }
        })
        .collect();
    net::download_all("assets", assets, progress).await?;
    let virtual_assets = if legacy {
        let dir = paths::assets().join("virtual").join(&index.id);
        for (name, hash) in &names {
            let to = dir.join(name);
            if !to.exists() {
                std::fs::create_dir_all(to.parent().unwrap())?;
                std::fs::copy(
                    paths::assets().join("objects").join(&hash[..2]).join(hash),
                    &to,
                )
                .with_context(|| format!("copying asset {name}"))?;
            }
        }
        Some(dir)
    } else {
        None
    };

    // Mojang's log config, for games whose log4j has the Log4Shell hole (1.7
    // to 1.18.0 ship log4j older than 2.17). Newer ones keep their own output.
    let mut log_arg = None;
    let old_log4j = classpath.iter().any(|p| {
        let n = p
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        n.strip_prefix("log4j-core-")
            .and_then(|v| v.strip_suffix(".jar"))
            .is_some_and(|v| log4j_vulnerable(v))
    });
    if let Some(c) = version
        .logging
        .as_ref()
        .and_then(|l| l.client.clone())
        .filter(|_| old_log4j)
    {
        let path = paths::assets().join("log_configs").join(&c.file.id);
        net::download(&Download {
            url: c.file.url.clone(),
            path: path.clone(),
            sha1: c.file.sha1.clone(),
            size: c.file.size,
        })
        .await?;
        log_arg = Some(c.argument.replace("${path}", &path.display().to_string()));
    }

    // Java.
    // Every Mojang version names its Java now; very old custom ones may not.
    let java_version = version
        .java_version
        .clone()
        .unwrap_or(crate::version_json::JavaVersion {
            component: "jre-legacy".into(),
            major_version: 8,
        });
    let java = java::ensure(&java_version, progress).await?;
    let java_major = java_version.major_version;

    if loader.is_forge_like() {
        if let Some(lv) = &loader_version {
            forge::run_installer(loader, game, lv, &client_jar, &java, progress).await?;
        }
    }

    report(progress, "install", "Ready", 1, 1);
    Ok(Installed {
        version,
        classpath,
        java,
        java_major,
        asset_index: index.id,
        loader_version,
        virtual_assets,
        map_to_resources: idx.map_to_resources,
        log_arg,
    })
}

/// log4j before 2.17 ("2.0-beta9", "2.8.1", "2.14.1") can be attacked through
/// chat messages; Mojang's log config shuts that off.
fn log4j_vulnerable(v: &str) -> bool {
    let mut it = v.split(['.', '-']).map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    major < 2 || (major == 2 && minor < 17)
}

/// Unpacks native libraries (.dll) from their jars into the version's natives
/// folder, skipping what the version excludes (META-INF/).
fn extract_natives(jars: &[(PathBuf, Vec<String>)], dir: &std::path::Path) -> Result<()> {
    if jars.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    for (jar, exclude) in jars {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(jar)?)
            .with_context(|| format!("opening {}", jar.display()))?;
        for i in 0..zip.len() {
            let mut e = zip.by_index(i)?;
            let name = e.name().to_string();
            if e.is_dir()
                || name.starts_with("META-INF/")
                || exclude.iter().any(|x| name.starts_with(x.as_str()))
            {
                continue;
            }
            let Some(rel) = e.enclosed_name() else {
                continue;
            };
            let out = dir.join(rel);
            if out.metadata().is_ok_and(|m| m.len() == e.size()) {
                continue;
            }
            std::fs::create_dir_all(out.parent().unwrap())?;
            let mut f = std::fs::File::create(&out)?;
            std::io::copy(&mut e, &mut f)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn log4j() {
        for v in ["2.0-beta9", "2.8.1", "2.14.1", "2.16.0"] {
            assert!(super::log4j_vulnerable(v), "{v}");
        }
        for v in ["2.17.0", "2.19.0", "2.24.1", "3.0.0"] {
            assert!(!super::log4j_vulnerable(v), "{v}");
        }
    }
}
