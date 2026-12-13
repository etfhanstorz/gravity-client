//! What Gravity is built from: every source file that ends up in the app, with
//! a hash of its contents. The build script records this list in the app, and
//! the updater compares it with the source folder to see what changed.
//! Shared by build.rs and main.rs, so it only uses the standard library.

use std::path::Path;

/// FNV-1a: tiny, stable across Rust versions (unlike std's DefaultHasher).
fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Folders and files (relative to the source root) that make up the app.
/// Examples, scripts and build output aren't part of it.
pub fn inputs(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = [
        "Cargo.toml",
        "Cargo.lock",
        "app/Cargo.toml",
        "app/build.rs",
        "app/tauri.conf.json",
        "app/src",
        "app/capabilities",
        "app/icons",
        "ui",
        "web",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut crates: Vec<String> = std::fs::read_dir(root.join("crates"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    crates.sort();
    for c in crates {
        for part in ["Cargo.toml", "build.rs", "src"] {
            v.push(format!("crates/{c}/{part}"));
        }
    }
    v
}

fn walk(root: &Path, rel: &str, out: &mut Vec<(String, u64)>) {
    let path = root.join(rel);
    if path.is_file() {
        if let Ok(bytes) = std::fs::read(&path) {
            // Git may check files out with CRLF or LF: hash them the same.
            let bytes: Vec<u8> = bytes.into_iter().filter(|b| *b != b'\r').collect();
            out.push((rel.to_string(), hash(&bytes)));
        }
    } else if path.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        for n in names {
            walk(root, &format!("{rel}/{n}"), out);
        }
    }
}

/// (path, hash) of every source file, sorted by path.
pub fn manifest(root: &Path) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for rel in inputs(root) {
        walk(root, &rel, &mut out);
    }
    out.sort();
    out
}

pub fn to_text(m: &[(String, u64)]) -> String {
    m.iter().map(|(p, h)| format!("{h:016x} {p}\n")).collect()
}

pub fn from_text(t: &str) -> Vec<(String, u64)> {
    t.lines()
        .filter_map(|l| {
            let (h, p) = l.split_once(' ')?;
            Some((p.to_string(), u64::from_str_radix(h, 16).ok()?))
        })
        .collect()
}
