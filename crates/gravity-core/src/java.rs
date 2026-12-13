//! Java runtimes, from Mojang's own runtime index (same builds the vanilla launcher uses).

use anyhow::{Result, anyhow};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

use crate::net::{self, Download};
use crate::version_json::JavaVersion;
use crate::{ProgressFn, paths, report};

const ALL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

fn platform() -> &'static str {
    if cfg!(all(windows, target_arch = "x86_64")) {
        "windows-x64"
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        "windows-arm64"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "mac-os-arm64"
        } else {
            "mac-os"
        }
    } else {
        "linux"
    }
}

#[derive(Deserialize)]
struct RuntimeEntry {
    manifest: ManifestRef,
}
#[derive(Deserialize)]
struct ManifestRef {
    url: String,
}
#[derive(Deserialize)]
struct RuntimeManifest {
    files: HashMap<String, RuntimeFile>,
}
#[derive(Deserialize)]
struct RuntimeFile {
    #[serde(rename = "type")]
    kind: String,
    downloads: Option<RuntimeDownloads>,
}
#[derive(Deserialize)]
struct RuntimeDownloads {
    raw: RawDl,
}
#[derive(Deserialize)]
struct RawDl {
    url: String,
    sha1: String,
    size: u64,
}

pub fn java_exe(component: &str) -> PathBuf {
    let dir = paths::runtimes().join(component);
    if cfg!(windows) {
        dir.join("bin").join("javaw.exe")
    } else {
        dir.join("bin").join("java")
    }
}

/// Makes sure the runtime the version asks for is installed and returns its java binary.
pub async fn ensure(java: &JavaVersion, progress: &ProgressFn) -> Result<PathBuf> {
    let exe = java_exe(&java.component);
    let marker = paths::runtimes().join(format!("{}.ok", java.component));
    if exe.exists() && marker.exists() {
        return Ok(exe);
    }
    report(
        progress,
        "java",
        format!("Getting Java {}", java.major_version),
        0,
        1,
    );
    let all: HashMap<String, HashMap<String, Vec<RuntimeEntry>>> = net::get_json(ALL).await?;
    let entry = all
        .get(platform())
        .and_then(|p| p.get(&java.component))
        .and_then(|v| v.first())
        .ok_or_else(|| {
            anyhow!(
                "Mojang has no {} runtime for {}",
                java.component,
                platform()
            )
        })?;
    let manifest: RuntimeManifest = net::get_json(&entry.manifest.url).await?;
    let base = paths::runtimes().join(&java.component);
    let mut downloads = Vec::new();
    for (path, file) in manifest.files {
        let target = base.join(&path);
        match (file.kind.as_str(), file.downloads) {
            ("directory", _) => std::fs::create_dir_all(&target)?,
            ("file", Some(dl)) => downloads.push(Download {
                url: dl.raw.url,
                path: target,
                sha1: Some(dl.raw.sha1),
                size: Some(dl.raw.size),
            }),
            _ => {} // links only exist on mac/linux
        }
    }
    net::download_all("java", downloads, progress).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::write(marker, b"")?;
    Ok(exe)
}
