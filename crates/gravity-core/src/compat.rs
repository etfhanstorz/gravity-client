//! Mod compatibility: reads what each mod says it needs (fabric.mod.json,
//! META-INF/(neoforge.)mods.toml, and the jars bundled inside it) and checks
//! that against the profile and the other mods. Problems come with a fix where
//! Gravity can make one: get a newer build of the mod or of the mod it needs,
//! add a missing mod, turn off a second copy, or use the newest loader.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use crate::install::Loader;
use crate::profiles::{self, Profile};
use crate::{lunar_sync, modrinth, mods};

// ---------- reading mods ----------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Syntax {
    /// Fabric: ">=1.2 <2", "^1.2", "1.21.x", "*"; a list means any of them.
    Fabric,
    /// Forge / NeoForge (Maven): "[1.2,2.0)", "[1.21.1]", "1.0" (any).
    Maven,
}

#[derive(Debug, Clone)]
struct Req {
    id: String,
    /// Any one of these has to match.
    ranges: Vec<String>,
    syntax: Syntax,
}

impl Req {
    fn matches(&self, version: &str) -> Option<bool> {
        let mut unsure = false;
        for r in &self.ranges {
            let m = match self.syntax {
                Syntax::Fabric => fabric_match(r, version),
                Syntax::Maven => maven_match(r, version),
            };
            match m {
                Some(true) => return Some(true),
                None => unsure = true,
                Some(false) => {}
            }
        }
        if unsure || self.ranges.is_empty() {
            None
        } else {
            Some(false)
        }
    }
    /// True when `version` is past every range's upper end (but not below its
    /// lower end): the mod wants an older one.
    fn too_new(&self, version: &str) -> bool {
        let Some(v) = parse_ver(version) else {
            return false;
        };
        let lower = |r: &str| -> Option<Ver> {
            match self.syntax {
                Syntax::Fabric => r.split_whitespace().find_map(|c| {
                    let c = c
                        .trim_start_matches(">=")
                        .trim_start_matches(['>', '^', '~', '=']);
                    (!c.starts_with('<')).then(|| parse_ver(&c.replace(".x", "")))?
                }),
                Syntax::Maven => {
                    let lo = r
                        .trim_start_matches(['[', '('])
                        .split([',', ']', ')'])
                        .next()?;
                    parse_ver(lo)
                }
            }
        };
        !self.ranges.is_empty()
            && self
                .ranges
                .iter()
                .all(|r| lower(r).is_some_and(|lo| cmp_ver(&v, &lo).is_gt()))
    }
    /// "0.7.0 or newer", or the range as the mod wrote it.
    fn pretty(&self) -> String {
        let r = self.ranges.join(" or ");
        let t = r.trim();
        if let Some(v) = t.strip_prefix(">=") {
            let v = v
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('-');
            return format!("{v} or newer");
        }
        if let Some(v) = t.strip_prefix('[') {
            if let Some((lo, rest)) = v.split_once(',') {
                if rest.trim() == ")" || rest.trim().starts_with(')') || rest.contains(')') {
                    if !lo.is_empty() {
                        return format!("{lo} or newer");
                    }
                }
            }
        }
        t.to_string()
    }
}

#[derive(Debug, Clone, Default)]
struct Meta {
    file: String,
    id: Option<String>,
    name: String,
    version: Option<String>,
    loaders: Vec<&'static str>,
    /// Mod ids this jar makes available: its own, "provides", and jars inside it.
    provides: Vec<(String, Option<String>)>,
    depends: Vec<Req>,
    breaks: Vec<Req>,
}

fn read_bytes<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let mut e = zip.by_name(name.trim_start_matches('/')).ok()?;
    if e.size() > 64 * 1024 * 1024 {
        return None;
    }
    let mut buf = Vec::new();
    e.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn read_text<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<String> {
    read_bytes(zip, name).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Fabric's "depends" values: a string or a list of strings.
fn ranges_of(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => vec!["*".into()],
    }
}

fn fabric_reqs(v: &serde_json::Value) -> Vec<Req> {
    v.as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| Req {
                    id: k.clone(),
                    ranges: ranges_of(v),
                    syntax: Syntax::Fabric,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_zip<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, depth: u32, m: &mut Meta) {
    let mut nested: Vec<String> = Vec::new();

    if let Some(text) = read_text(zip, "fabric.mod.json") {
        // Some mods put raw newlines inside strings.
        let cleaned: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if let Ok(v) =
            serde_json::from_str::<serde_json::Value>(cleaned.trim_start_matches('\u{feff}'))
        {
            m.loaders.push("fabric");
            let id = v["id"].as_str().map(String::from);
            let ver = v["version"].as_str().map(String::from);
            if let Some(id) = &id {
                m.provides.push((id.clone(), ver.clone()));
            }
            for p in v["provides"].as_array().into_iter().flatten() {
                if let Some(p) = p.as_str() {
                    m.provides.push((p.to_string(), ver.clone()));
                }
            }
            if depth == 0 {
                m.id = id;
                m.version = ver;
                if let Some(n) = v["name"].as_str() {
                    m.name = n.to_string();
                }
                m.depends = fabric_reqs(&v["depends"]);
                m.breaks = fabric_reqs(&v["breaks"]);
            }
            for j in v["jars"].as_array().into_iter().flatten() {
                if let Some(f) = j["file"].as_str() {
                    nested.push(f.to_string());
                }
            }
        }
    } else if let Some(text) = read_text(zip, "quilt.mod.json") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            m.loaders.push("quilt");
            let q = &v["quilt_loader"];
            let id = q["id"].as_str().map(String::from);
            let ver = q["version"].as_str().map(String::from);
            if let Some(id) = &id {
                m.provides.push((id.clone(), ver.clone()));
            }
            if depth == 0 {
                m.id = id;
                m.version = ver;
                if let Some(n) = q["metadata"]["name"].as_str() {
                    m.name = n.to_string();
                }
            }
        }
    }

    for (path, neo) in [
        ("META-INF/neoforge.mods.toml", true),
        ("META-INF/mods.toml", false),
    ] {
        let Some(text) = read_text(zip, path) else {
            continue;
        };
        let Ok(t) = text.parse::<toml::Table>() else {
            continue;
        };
        let mut jar_version = || {
            read_text(zip, "META-INF/MANIFEST.MF").and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("Implementation-Version:"))
                    .map(|v| v.trim().to_string())
            })
        };
        let mut neo = neo;
        let mut depends = Vec::new();
        let mut breaks = Vec::new();
        if let Some(deps) = t.get("dependencies").and_then(|d| d.as_table()) {
            for list in deps.values().filter_map(|l| l.as_array()) {
                for d in list.iter().filter_map(|d| d.as_table()) {
                    let Some(id) = d.get("modId").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if id == "neoforge" {
                        neo = true;
                    }
                    let kind = d.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    let mandatory = d
                        .get("mandatory")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let range = d
                        .get("versionRange")
                        .and_then(|v| v.as_str())
                        .unwrap_or("*")
                        .to_string();
                    let side = d.get("side").and_then(|v| v.as_str()).unwrap_or("BOTH");
                    if side.eq_ignore_ascii_case("SERVER") {
                        continue;
                    }
                    let req = Req {
                        id: id.to_string(),
                        ranges: vec![range],
                        syntax: Syntax::Maven,
                    };
                    if kind.eq_ignore_ascii_case("required") || (kind.is_empty() && mandatory) {
                        depends.push(req);
                    } else if kind.eq_ignore_ascii_case("incompatible") {
                        breaks.push(req);
                    }
                }
            }
        }
        let loader = if neo { "neoforge" } else { "forge" };
        if !m.loaders.contains(&loader) {
            m.loaders.push(loader);
        }
        let mod_tables: Vec<&toml::Table> = t
            .get("mods")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_table())
            .collect();
        for (i, mt) in mod_tables.iter().enumerate() {
            let s = |k: &str| {
                mt.get(k)
                    .and_then(|v| v.as_str())
                    .map(|v| v.trim().to_string())
            };
            let Some(id) = s("modId") else { continue };
            let ver = s("version").and_then(|v| {
                if v.contains("${") {
                    jar_version()
                } else {
                    Some(v)
                }
            });
            m.provides.push((id.clone(), ver.clone()));
            if depth == 0 && i == 0 && m.id.is_none() {
                m.id = Some(id);
                m.version = ver;
                if let Some(n) = s("displayName") {
                    m.name = n;
                }
            }
        }
        if depth == 0 && m.depends.is_empty() {
            m.depends = depends;
            m.breaks = breaks;
        }
        if let Some(j) = read_text(zip, "META-INF/jarjar/metadata.json")
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            for e in j["jars"].as_array().into_iter().flatten() {
                if let Some(p) = e["path"].as_str() {
                    nested.push(p.to_string());
                }
            }
        }
        break;
    }

    if depth < 2 {
        for n in nested {
            let Some(bytes) = read_bytes(zip, &n) else {
                continue;
            };
            let Ok(mut inner) = zip::ZipArchive::new(Cursor::new(bytes)) else {
                continue;
            };
            let mut sub = Meta::default();
            parse_zip(&mut inner, depth + 1, &mut sub);
            m.provides.extend(sub.provides);
        }
    }
}

fn read_meta(path: &Path) -> Meta {
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut m = Meta {
        name: file
            .trim_end_matches(".disabled")
            .trim_end_matches(".jar")
            .to_string(),
        file,
        ..Default::default()
    };
    if let Ok(f) = std::fs::File::open(path) {
        if let Ok(mut zip) = zip::ZipArchive::new(f) {
            parse_zip(&mut zip, 0, &mut m);
        }
    }
    m
}

/// Enabled jars the game loads: the mods folder, plus Gravity's own extra
/// folder for profiles that share Lunar's mods.
fn scan(profile: &Profile) -> Vec<Meta> {
    let mut dirs = vec![profiles::mods_dir(&profile.id)];
    let extra = lunar_sync::extra_mods_dir(&profile.id);
    if extra.is_dir() {
        dirs.push(extra);
    }
    let mut out = Vec::new();
    for d in dirs {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.ends_with(".jar") && e.path().is_file() {
                out.push(read_meta(&e.path()));
            }
        }
    }
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

// ---------- versions ----------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    N(u64),
    S(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Ver {
    main: Vec<Part>,
    /// None: a release. Some(empty): "lowest pre-release" (Fabric's "1.21-").
    pre: Option<Vec<Part>>,
}

fn parts(s: &str) -> Vec<Part> {
    s.split(['.', '-'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.parse()
                .map(Part::N)
                .unwrap_or_else(|_| Part::S(p.to_lowercase()))
        })
        .collect()
}

fn parse_ver(v: &str) -> Option<Ver> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split('+').next().unwrap_or("");
    let (main, pre) = match v.split_once('-') {
        Some((m, p)) => (m, Some(parts(p))),
        None => (v, None),
    };
    if !main.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let main: Vec<Part> = main
        .split('.')
        .map(|p| {
            p.parse()
                .map(Part::N)
                .unwrap_or_else(|_| Part::S(p.to_lowercase()))
        })
        .collect();
    Some(Ver { main, pre })
}

fn cmp_ver(a: &Ver, b: &Ver) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let n = a.main.len().max(b.main.len());
    for i in 0..n {
        let x = a.main.get(i).cloned().unwrap_or(Part::N(0));
        let y = b.main.get(i).cloned().unwrap_or(Part::N(0));
        match x.cmp(&y) {
            Equal => {}
            o => return o,
        }
    }
    match (&a.pre, &b.pre) {
        (None, None) => Equal,
        (None, Some(_)) => Greater,
        (Some(_), None) => Less,
        (Some(x), Some(y)) => x.cmp(y),
    }
}

/// Is `v` newer than `w`? (Unreadable versions count as not newer.)
fn newer(v: &str, w: &str) -> bool {
    match (parse_ver(v), parse_ver(w)) {
        (Some(a), Some(b)) => cmp_ver(&a, &b) == std::cmp::Ordering::Greater,
        _ => false,
    }
}

fn fabric_match(range: &str, version: &str) -> Option<bool> {
    let range = range.trim();
    if range.is_empty() || range == "*" {
        return Some(true);
    }
    let v = parse_ver(version)?;
    for c in range.split_whitespace() {
        let (op, rest) = ["<=", ">=", "<", ">", "=", "^", "~"]
            .iter()
            .find_map(|op| c.strip_prefix(op).map(|r| (*op, r)))
            .unwrap_or(("", c));
        let rest = rest.trim();
        if rest == "*" || rest.is_empty() {
            continue;
        }
        let wild = rest
            .split('.')
            .position(|p| p == "x" || p == "X" || p == "*");
        if let Some(i) = wild {
            // "1.21.x": the parts before the x have to match.
            let fixed: Vec<&str> = rest.split('.').take(i).collect();
            let want = parse_ver(&fixed.join("."))?;
            let ok = want
                .main
                .iter()
                .enumerate()
                .all(|(j, p)| v.main.get(j).cloned().unwrap_or(Part::N(0)) == *p);
            let ok = match op {
                "" | "=" | "^" | "~" => ok,
                ">=" => ok || cmp_ver(&v, &want).is_gt(),
                _ => return None,
            };
            if !ok {
                return Some(false);
            }
            continue;
        }
        let b = parse_ver(rest)?;
        use std::cmp::Ordering::*;
        let o = cmp_ver(&v, &b);
        let ok = match op {
            ">=" => o != Less,
            "<=" => o != Greater,
            ">" => o == Greater,
            "<" => o == Less,
            "" | "=" => o == Equal,
            "^" | "~" => {
                // ^1.2.3: same first number. ~1.2.3: same first two numbers.
                let keep = if op == "^" {
                    1
                } else {
                    2.min(b.main.len()).max(1)
                };
                o != Less
                    && (0..keep).all(|i| {
                        v.main.get(i).cloned().unwrap_or(Part::N(0))
                            == b.main.get(i).cloned().unwrap_or(Part::N(0))
                    })
            }
            _ => return None,
        };
        if !ok {
            return Some(false);
        }
    }
    Some(true)
}

fn maven_match(spec: &str, version: &str) -> Option<bool> {
    let spec = spec.trim();
    if spec.is_empty() || spec == "*" || !spec.starts_with(['[', '(']) {
        // A bare version is only a recommendation in Maven ranges.
        return Some(true);
    }
    let v = parse_ver(version)?;
    let mut rest = spec;
    let mut any = false;
    while let Some(start) = rest.find(['[', '(']) {
        let end = rest[start..].find([']', ')'])? + start;
        let open = &rest[start..=start];
        let close = &rest[end..=end];
        let inner = &rest[start + 1..end];
        let ok = match inner.split_once(',') {
            None => cmp_ver(&v, &parse_ver(inner)?).is_eq(),
            Some((lo, hi)) => {
                let lo_ok = if lo.trim().is_empty() {
                    true
                } else {
                    let o = cmp_ver(&v, &parse_ver(lo)?);
                    if open == "[" { o.is_ge() } else { o.is_gt() }
                };
                let hi_ok = if hi.trim().is_empty() {
                    true
                } else {
                    let o = cmp_ver(&v, &parse_ver(hi)?);
                    if close == "]" { o.is_le() } else { o.is_lt() }
                };
                lo_ok && hi_ok
            }
        };
        any |= ok;
        rest = &rest[end + 1..];
    }
    Some(any)
}

// ---------- checking ----------

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Fix {
    /// Get a newer build of this file (also swaps a wrong-loader or
    /// wrong-version build for the right one).
    Update { file: String },
    /// Add the mod with this id; `by` is the file that needs it.
    Add { id: String, by: String },
    /// Turn this file off.
    Disable { file: String },
    /// Use the newest loader build at the next launch.
    Loader,
}

#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    /// "error": the game won't start or the mod won't load. "warn": worth fixing.
    pub severity: &'static str,
    /// wrong_loader, wrong_game, missing, outdated_dep, conflict, duplicate, loader.
    pub kind: &'static str,
    pub file: String,
    pub name: String,
    pub message: String,
    pub fix: Option<Fix>,
    pub fix_label: Option<String>,
}

fn loader_id(l: Loader) -> &'static str {
    match l {
        Loader::Fabric => "fabric",
        Loader::Forge => "forge",
        Loader::NeoForge => "neoforge",
        Loader::Vanilla => "minecraft",
    }
}

fn loader_title(l: &str) -> &'static str {
    match l {
        "fabric" => "Fabric",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        "quilt" => "Quilt",
        _ => "other",
    }
}

/// Everything wrong with the profile's mods, worst first.
pub fn check(profile: &Profile) -> Vec<Issue> {
    if profile.loader == Loader::Vanilla {
        return Vec::new();
    }
    issues_for(profile, &scan(profile))
}

fn issues_for(profile: &Profile, metas: &[Meta]) -> Vec<Issue> {
    let want = loader_id(profile.loader);
    let lt = loader_title(want);
    let gv = profile.game_version.as_str();
    let mut out = Vec::new();

    let active: Vec<&Meta> = metas.iter().filter(|m| m.loaders.contains(&want)).collect();
    for m in metas
        .iter()
        .filter(|m| !m.loaders.is_empty() && !m.loaders.contains(&want))
    {
        let other = loader_title(m.loaders[0]);
        out.push(Issue {
            severity: "warn",
            kind: "wrong_loader",
            file: m.file.clone(),
            name: m.name.clone(),
            message: format!("{} is a {other} mod, so this {lt} profile skips it", m.name),
            fix: Some(Fix::Update {
                file: m.file.clone(),
            }),
            fix_label: Some(format!("Get the {lt} build")),
        });
    }

    // Who provides what.
    let mut provides: HashMap<&str, Vec<(&Meta, Option<&str>)>> = HashMap::new();
    for m in &active {
        for (id, v) in &m.provides {
            provides
                .entry(id.as_str())
                .or_default()
                .push((m, v.as_deref()));
        }
    }

    // Two jars of the same mod.
    let mut by_id: HashMap<&str, Vec<&Meta>> = HashMap::new();
    for m in &active {
        if let Some(id) = &m.id {
            by_id.entry(id.as_str()).or_default().push(m);
        }
    }
    let mut ids: Vec<_> = by_id.into_iter().filter(|(_, v)| v.len() > 1).collect();
    ids.sort_by_key(|(id, _)| *id);
    for (_, mut copies) in ids {
        copies.sort_by(|a, b| {
            let (x, y) = (
                a.version.as_deref().unwrap_or(""),
                b.version.as_deref().unwrap_or(""),
            );
            if newer(x, y) {
                std::cmp::Ordering::Less
            } else if newer(y, x) {
                std::cmp::Ordering::Greater
            } else {
                b.file.cmp(&a.file)
            }
        });
        let keep = copies[0];
        for old in &copies[1..] {
            out.push(Issue {
                severity: "error",
                kind: "duplicate",
                file: old.file.clone(),
                name: old.name.clone(),
                message: format!(
                    "{} is in here twice ({} and {}), and the game won't start with two copies",
                    old.name, keep.file, old.file
                ),
                fix: Some(Fix::Disable {
                    file: old.file.clone(),
                }),
                fix_label: Some(format!(
                    "Turn off {}",
                    old.version
                        .as_deref()
                        .map(|v| format!("v{v}"))
                        .unwrap_or_else(|| "the extra one".into())
                )),
            });
        }
    }

    for m in &active {
        for req in &m.depends {
            match req.id.as_str() {
                "java" | "quilt_loader" | "javafml" | "lowcodefml" => {}
                "minecraft" => {
                    if req.matches(gv) == Some(false) {
                        out.push(Issue {
                            severity: "error",
                            kind: "wrong_game",
                            file: m.file.clone(),
                            name: m.name.clone(),
                            message: format!(
                                "{} is made for Minecraft {}, not {gv}",
                                m.name,
                                req.pretty()
                            ),
                            fix: Some(Fix::Update {
                                file: m.file.clone(),
                            }),
                            fix_label: Some(format!("Get the {gv} build")),
                        });
                    }
                }
                "fabricloader" | "fabric-loader" | "forge" | "neoforge" => {
                    let lv = profile
                        .loader_version
                        .as_deref()
                        .map(|v| v.rsplit('-').next().unwrap_or(v));
                    if let Some(lv) = lv {
                        if req.matches(lv) == Some(false) {
                            out.push(Issue {
                                severity: "warn",
                                kind: "loader",
                                file: m.file.clone(),
                                name: m.name.clone(),
                                message: format!(
                                    "{} needs {lt} {}; this profile is set to {lv}",
                                    m.name,
                                    req.pretty()
                                ),
                                fix: Some(Fix::Loader),
                                fix_label: Some(format!("Use the newest {lt}")),
                            });
                        }
                    }
                }
                dep => {
                    if m.provides.iter().any(|(p, _)| p == dep) {
                        continue;
                    }
                    let Some(list) = provides.get(dep) else {
                        out.push(Issue {
                            severity: "error",
                            kind: "missing",
                            file: m.file.clone(),
                            name: m.name.clone(),
                            message: format!("{} needs {dep}, which isn't installed", m.name),
                            fix: Some(Fix::Add {
                                id: dep.to_string(),
                                by: m.file.clone(),
                            }),
                            fix_label: Some(format!("Add {dep}")),
                        });
                        continue;
                    };
                    let ok = list
                        .iter()
                        .any(|(_, v)| v.is_none_or(|v| req.matches(v) != Some(false)));
                    if !ok {
                        let (who, have) = list[0];
                        if have.is_some_and(|h| req.too_new(h)) {
                            // The mod wants an older one: a newer build of the
                            // mod itself is what usually catches up.
                            out.push(Issue {
                                severity: "error",
                                kind: "outdated_dep",
                                file: m.file.clone(),
                                name: m.name.clone(),
                                message: format!(
                                    "{} needs {dep} {}, but you have {}, which is newer",
                                    m.name,
                                    req.ranges.join(" or "),
                                    have.unwrap_or("")
                                ),
                                fix: Some(Fix::Update {
                                    file: m.file.clone(),
                                }),
                                fix_label: Some(format!("Update {}", m.name)),
                            });
                            continue;
                        }
                        out.push(Issue {
                            severity: "error",
                            kind: "outdated_dep",
                            file: m.file.clone(),
                            name: m.name.clone(),
                            message: format!(
                                "{} needs {dep} {}, but you have {}",
                                m.name,
                                req.pretty(),
                                have.unwrap_or("an older one")
                            ),
                            fix: Some(Fix::Update {
                                file: who.file.clone(),
                            }),
                            fix_label: Some(format!("Update {}", who.name)),
                        });
                    }
                }
            }
        }
        for req in &m.breaks {
            if m.provides.iter().any(|(p, _)| *p == req.id) {
                continue;
            }
            for (other, v) in provides.get(req.id.as_str()).into_iter().flatten() {
                if other.file == m.file {
                    continue;
                }
                let hit = match v {
                    Some(v) => req.matches(v) == Some(true),
                    None => req.ranges.iter().all(|r| r.trim() == "*"),
                };
                if hit {
                    out.push(Issue {
                        severity: "error",
                        kind: "conflict",
                        file: m.file.clone(),
                        name: m.name.clone(),
                        message: format!(
                            "{} doesn't work with {}: turn one of them off",
                            m.name, other.name
                        ),
                        fix: None,
                        fix_label: None,
                    });
                }
            }
        }
    }

    // One "add X" per missing mod, even if several mods ask for it.
    let mut seen = HashSet::new();
    out.retain(|i| match &i.fix {
        Some(Fix::Add { id, .. }) if i.kind == "missing" => seen.insert(format!("{id}|{}", i.file)),
        _ => true,
    });
    out.sort_by_key(|i| (i.severity != "error", i.name.to_lowercase()));
    out
}

// ---------- fixing ----------

#[derive(Debug, Clone, Serialize, Default)]
pub struct FixReport {
    pub done: Vec<String>,
    pub failed: Vec<String>,
    /// What's still wrong afterwards.
    pub issues: Vec<Issue>,
}

fn find_file(profile: &Profile, file: &str) -> Option<PathBuf> {
    [
        profiles::mods_dir(&profile.id),
        lunar_sync::extra_mods_dir(&profile.id),
    ]
    .into_iter()
    .map(|d| d.join(file))
    .find(|p| p.is_file())
}

pub async fn fix(profile: &Profile, fixes: &[Fix]) -> FixReport {
    let mut r = FixReport::default();
    let mut done_fixes = HashSet::new();
    let mut added_ids: HashSet<String> = HashSet::new();
    let lt = loader_title(loader_id(profile.loader));
    for f in fixes {
        if !done_fixes.insert(f.clone()) {
            continue;
        }
        match f {
            Fix::Update { file } => match modrinth::update_file(profile, file).await {
                Ok(Some(u)) => match modrinth::apply_update(profile, &u).await {
                    Ok(()) => r.done.push(format!("Updated {} to {}", file, u.new_file)),
                    Err(e) => r.failed.push(format!("{file}: {e:#}")),
                },
                Ok(None) => r.failed.push(format!(
                    "There's no other {lt} {} build of {file} on Modrinth",
                    profile.game_version
                )),
                Err(e) => r.failed.push(format!("{file}: {e:#}")),
            },
            Fix::Add { id, by } => {
                if !added_ids.insert(id.clone()) {
                    continue;
                }
                match add_mod(profile, id, by).await {
                    Ok(files) => r.done.push(format!("Added {} ({id})", files.join(", "))),
                    Err(e) => r.failed.push(format!("{e:#}")),
                }
            }
            Fix::Disable { file } => match mods::set_enabled(&profile.id, file, false) {
                Ok(c) if c.applied => r.done.push(format!("Turned off {file}")),
                Ok(_) => r
                    .done
                    .push(format!("{file} turns off when the game closes")),
                Err(e) => r.failed.push(format!("{e:#}")),
            },
            Fix::Loader => {
                let mut p = profiles::get(&profile.id).unwrap_or_else(|_| profile.clone());
                p.loader_version = None;
                match profiles::save(&p) {
                    Ok(()) => r
                        .done
                        .push(format!("Gravity uses the newest {lt} at the next launch")),
                    Err(e) => r.failed.push(format!("{e:#}")),
                }
            }
        }
    }
    r.issues = check(profile);
    r
}

/// Finds the mod with this id on Modrinth, installs it, and checks the jar
/// really is that mod (taking it back out if not).
async fn add_mod(profile: &Profile, id: &str, by: &str) -> Result<Vec<String>> {
    let dependent = find_file(profile, by);
    let candidates = modrinth::candidates_for_mod_id(profile, id, dependent.as_deref()).await;
    for pid in candidates {
        let Ok(files) = modrinth::install(profile, &pid).await else {
            continue;
        };
        let right = files.iter().any(|f| {
            find_file(profile, f)
                .map(|p| read_meta(&p).provides.iter().any(|(p, _)| p == id))
                .unwrap_or(false)
        });
        if right {
            return Ok(files);
        }
        for f in &files {
            let _ = mods::remove(&profile.id, f);
        }
    }
    anyhow::bail!(
        "Couldn't find {id} on Modrinth for {} {}. Look for it on CurseForge or the mod's own page.",
        loader_title(loader_id(profile.loader)),
        profile.game_version
    )
}

// ---------- the automatic updater ----------

#[derive(Debug, Clone, Serialize, Default)]
pub struct AutoReport {
    pub updated: Vec<String>,
    pub fixed: Vec<String>,
    pub failed: Vec<String>,
    pub issues: Vec<Issue>,
    /// True when it only checked (it already went online in the last hour).
    pub skipped: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Stamp {
    checked: u64,
}

fn stamp_path(profile: &str) -> PathBuf {
    profiles::dir(profile).join("mod-check.json")
}

/// Updates every mod, then fixes what the compatibility check can: gets the
/// newer build a mod needs of another mod, adds missing mods, and moves to the
/// newest loader. Goes online at most once an hour unless `force`. Turning
/// off duplicates and swapping a mod for another loader's build stay yours.
pub async fn auto(profile: &Profile, force: bool) -> AutoReport {
    let mut r = AutoReport::default();
    if profile.loader == Loader::Vanilla {
        return r;
    }
    let last: Stamp = std::fs::read(stamp_path(&profile.id))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if !force && profiles::now().saturating_sub(last.checked) < 3600 {
        r.skipped = true;
        r.issues = check(profile);
        return r;
    }

    match modrinth::check_updates(profile).await {
        Ok(ups) => {
            for u in ups {
                match modrinth::apply_update(profile, &u).await {
                    Ok(()) => r.updated.push(format!("{} → {}", u.file, u.new_file)),
                    Err(e) => r.failed.push(format!("{}: {e:#}", u.file)),
                }
            }
        }
        Err(e) => {
            // Offline: just report what's wrong.
            r.failed.push(format!("Couldn't check for updates: {e:#}"));
            r.issues = check(profile);
            return r;
        }
    }

    // A fix can bring in a mod that needs something else, so go round twice.
    let mut tried = HashSet::new();
    for _ in 0..2 {
        let issues = check(profile);
        let fixes: Vec<Fix> = issues
            .iter()
            .filter(|i| i.kind != "wrong_loader")
            .filter_map(|i| i.fix.clone())
            .filter(|f| !matches!(f, Fix::Disable { .. }))
            .filter(|f| tried.insert(f.clone()))
            .collect();
        if fixes.is_empty() {
            break;
        }
        let fr = fix(profile, &fixes).await;
        r.fixed.extend(fr.done);
        r.failed.extend(fr.failed);
    }
    r.issues = check(profile);
    let _ = std::fs::write(
        stamp_path(&profile.id),
        serde_json::to_vec(&Stamp {
            checked: profiles::now(),
        })
        .unwrap_or_default(),
    );
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fab(id: &str, r: &[&str]) -> Req {
        Req {
            id: id.into(),
            ranges: r.iter().map(|s| s.to_string()).collect(),
            syntax: Syntax::Fabric,
        }
    }

    #[test]
    fn versions() {
        assert!(newer("0.169.3+26.4", "0.169.2+26.4"));
        assert!(newer("1.0.0", "1.0.0-beta.2"));
        assert!(newer("1.10", "1.9"));
        assert!(!newer("1.0", "1.0.0"));
        assert!(!newer("${version}", "1.0"));
    }

    #[test]
    fn fabric_ranges() {
        assert_eq!(fabric_match(">=0.7.0 <1.0.0", "0.7.3"), Some(true));
        assert_eq!(fabric_match(">=0.7.0 <1.0.0", "0.6.9"), Some(false));
        assert_eq!(fabric_match(">=0.169.2+26.4", "0.169.3+26.4"), Some(true));
        assert_eq!(fabric_match("1.21.x", "1.21.4"), Some(true));
        assert_eq!(fabric_match("1.21.x", "1.20.6"), Some(false));
        assert_eq!(fabric_match("~1.21", "1.21.1"), Some(true));
        assert_eq!(fabric_match("~1.21.1", "1.22"), Some(false));
        assert_eq!(fabric_match("^1.2.3", "1.9"), Some(true));
        assert_eq!(fabric_match("^1.2.3", "2.0"), Some(false));
        assert_eq!(fabric_match(">=1.21.2-", "1.21.4"), Some(true));
        assert_eq!(fabric_match("26.4", "26.4"), Some(true));
        assert_eq!(fabric_match("26.4", "26.3"), Some(false));
        assert_eq!(fabric_match("*", "anything"), Some(true));
        assert_eq!(fabric_match(">=1.0", "weird"), None);
        assert_eq!(
            fab("x", &["1.20.1", "1.21.x"]).matches("1.21.1"),
            Some(true)
        );
        assert_eq!(fab("x", &["1.20.1", "1.21.x"]).matches("26.4"), Some(false));
    }

    #[test]
    fn maven_ranges() {
        assert_eq!(maven_match("[0.7,1.0)", "0.7.1"), Some(true));
        assert_eq!(maven_match("[0.7,1.0)", "1.0"), Some(false));
        assert_eq!(maven_match("[1.21.1]", "1.21.1"), Some(true));
        assert_eq!(maven_match("[1.21.1]", "1.21"), Some(false));
        assert_eq!(maven_match("[21.1.77,)", "21.1.80"), Some(true));
        assert_eq!(maven_match("(,1.20],[1.21,1.22)", "1.21.4"), Some(true));
        assert_eq!(maven_match("1.0", "0.1"), Some(true));
        let r = Req {
            id: "x".into(),
            ranges: vec!["[0.7,1.0)".into()],
            syntax: Syntax::Maven,
        };
        assert_eq!(r.pretty(), "0.7 or newer");
        assert_eq!(fab("x", &[">=0.7.0 <1.0.0"]).pretty(), "0.7.0 or newer");
    }

    fn meta(file: &str, id: &str, ver: &str, loader: &'static str, deps: Vec<Req>) -> Meta {
        Meta {
            file: file.into(),
            name: id.into(),
            id: Some(id.into()),
            version: Some(ver.into()),
            loaders: vec![loader],
            provides: vec![(id.into(), Some(ver.into()))],
            depends: deps,
            ..Default::default()
        }
    }

    #[test]
    fn finds_problems() {
        let p = Profile {
            id: "t".into(),
            name: "t".into(),
            game_version: "26.4".into(),
            loader: Loader::Fabric,
            loader_version: Some("0.19.0".into()),
            created: 0,
            last_played: None,
            memory_mb: None,
            jvm_args: None,
            imported_from: None,
            last_world: None,
            last_server: None,
            lunar_profile: None,
            lunar_sync: None,
            modpack: None,
        };
        let jei = meta(
            "jei.jar",
            "jei",
            "32.2.0.2",
            "fabric",
            vec![
                fab("minecraft", &["26.4"]),
                fab("fabricloader", &[">=0.20.0"]),
                fab("mezz_config", &[">=0.7.0 <1.0.0"]),
                fab("fabric-api", &[">=0.169.2+26.4"]),
            ],
        );
        let mut api = meta(
            "fabric-api.jar",
            "fabric-api",
            "0.160.0+26.4",
            "fabric",
            vec![],
        );
        api.provides
            .push(("fabric-api-base".into(), Some("1.0.0".into())));
        let neo_cfg = meta(
            "mezz_config-neo.jar",
            "mezz_config",
            "0.7.1",
            "neoforge",
            vec![],
        );
        let old = meta(
            "sodium-old.jar",
            "sodium",
            "0.6.0",
            "fabric",
            vec![fab("minecraft", &["~1.21"]), fab("fabric-api-base", &["*"])],
        );
        let new = meta("sodium-new.jar", "sodium", "0.7.0", "fabric", vec![]);
        let issues = issues_for(&p, &[jei, api, neo_cfg, old, new]);
        let kinds: Vec<(&str, &str)> = issues.iter().map(|i| (i.kind, i.file.as_str())).collect();
        assert!(kinds.contains(&("missing", "jei.jar")), "{kinds:?}");
        assert!(kinds.contains(&("outdated_dep", "jei.jar")), "{kinds:?}");
        assert!(kinds.contains(&("loader", "jei.jar")), "{kinds:?}");
        assert!(
            kinds.contains(&("wrong_loader", "mezz_config-neo.jar")),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&("duplicate", "sodium-old.jar")),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&("wrong_game", "sodium-old.jar")),
            "{kinds:?}"
        );
        // fabric-api-base comes from inside Fabric API, so it isn't missing.
        assert!(!issues.iter().any(|i| i.message.contains("fabric-api-base")));
        assert!(fab("x", &[">=0.7.0 <1.0.0"]).too_new("1.2"));
        assert!(!fab("x", &[">=0.7.0 <1.0.0"]).too_new("0.6"));
        assert!(!fab("x", &[">=0.169.2+26.4"]).too_new("0.160.0"));
        let mr = Req {
            id: "x".into(),
            ranges: vec!["[0.7,1.0)".into()],
            syntax: Syntax::Maven,
        };
        assert!(mr.too_new("1.0.1"));
        let outdated = issues.iter().find(|i| i.kind == "outdated_dep").unwrap();
        assert_eq!(
            outdated.fix,
            Some(Fix::Update {
                file: "fabric-api.jar".into()
            })
        );
        assert_eq!(issues[0].severity, "error");
    }
}
