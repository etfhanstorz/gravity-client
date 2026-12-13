use anyhow::{Context, Result, bail};
use futures::{StreamExt, stream};
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{ProgressFn, report};

pub fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("GravityClient/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()
            .expect("http client")
    })
}

pub async fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    let resp = client()
        .get(url)
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    if !resp.status().is_success() {
        bail!("GET {url}: HTTP {}", resp.status());
    }
    Ok(resp
        .json()
        .await
        .with_context(|| format!("parsing {url}"))?)
}

pub fn sha1_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(hex::encode(Sha1::digest(&bytes)))
}

#[derive(Debug, Clone)]
pub struct Download {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

impl Download {
    /// Already on disk with the right size (hash is checked only on download,
    /// re-hashing thousands of assets every launch is too slow).
    fn is_present(&self) -> bool {
        match std::fs::metadata(&self.path) {
            Ok(m) => self.size.map_or(m.len() > 0, |s| s == m.len()),
            Err(_) => false,
        }
    }
}

pub async fn download(d: &Download) -> Result<()> {
    if d.is_present() {
        return Ok(());
    }
    let mut last_err = None;
    for attempt in 0..3 {
        match download_once(d).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                tokio::time::sleep(std::time::Duration::from_millis(400 * (attempt + 1))).await;
            }
        }
    }
    Err(last_err.unwrap())
}

async fn download_once(d: &Download) -> Result<()> {
    let resp = client()
        .get(&d.url)
        .send()
        .await
        .with_context(|| format!("GET {}", d.url))?;
    if !resp.status().is_success() {
        bail!("GET {}: HTTP {}", d.url, resp.status());
    }
    let bytes = resp.bytes().await?;
    if let Some(expected) = &d.sha1 {
        let got = hex::encode(Sha1::digest(&bytes));
        if !got.eq_ignore_ascii_case(expected) {
            bail!(
                "checksum mismatch for {} (expected {expected}, got {got})",
                d.url
            );
        }
    }
    if let Some(parent) = d.path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let tmp = d.path.with_extension("part");
    tokio::fs::write(&tmp, &bytes).await?;
    tokio::fs::rename(&tmp, &d.path).await?;
    Ok(())
}

/// Downloads everything in parallel, reporting progress as `task`.
pub async fn download_all(task: &str, items: Vec<Download>, progress: &ProgressFn) -> Result<()> {
    let todo: Vec<Download> = items.into_iter().filter(|d| !d.is_present()).collect();
    let total = todo.len() as u64;
    if total == 0 {
        return Ok(());
    }
    let done = AtomicU64::new(0);
    report(
        progress,
        task,
        format!("Downloading {total} files"),
        0,
        total,
    );
    let results: Vec<Result<()>> = stream::iter(todo)
        .map(|d| {
            let done = &done;
            async move {
                let r = download(&d).await;
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 25 == 0 || n == total {
                    report(progress, task, format!("{n}/{total} files"), n, total);
                }
                r
            }
        })
        .buffer_unordered(48)
        .collect()
        .await;
    let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
    if let Some(first) = errors.first() {
        bail!("{} download(s) failed, first: {first:#}", errors.len());
    }
    Ok(())
}
