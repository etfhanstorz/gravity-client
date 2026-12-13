//! Builds the java command line and starts the game.

use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;

use crate::auth::Account;
use crate::install::Installed;
use crate::paths;
use crate::profiles::{self, Profile};
use crate::version_json::{Features, flatten_args};

#[derive(Debug, Clone)]
pub enum QuickPlay {
    World(String),
    Server(String),
}

pub struct LaunchRequest<'a> {
    pub profile: &'a Profile,
    pub installed: &'a Installed,
    pub account: &'a Account,
    pub memory_mb: u32,
    pub jvm_args: &'a str,
    pub quick_play: Option<QuickPlay>,
}

pub fn command(req: &LaunchRequest) -> Result<tokio::process::Command> {
    let game_dir = profiles::game_dir(&req.profile.id);
    std::fs::create_dir_all(game_dir.join("mods"))?;
    let natives = paths::natives(&req.installed.version.id);
    std::fs::create_dir_all(&natives)?;

    let mut features = Features::new();
    let mut vars: HashMap<&str, String> = HashMap::new();
    match &req.quick_play {
        Some(QuickPlay::World(w)) => {
            features.insert("is_quick_play_singleplayer".into());
            vars.insert("quickPlaySingleplayer", w.clone());
        }
        Some(QuickPlay::Server(s)) => {
            features.insert("is_quick_play_multiplayer".into());
            vars.insert("quickPlayMultiplayer", s.clone());
        }
        None => {}
    }

    let sep = if cfg!(windows) { ";" } else { ":" };
    let classpath = req
        .installed
        .classpath
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(sep);
    let v = &req.installed.version;
    let assets_dir = req
        .installed
        .virtual_assets
        .clone()
        .unwrap_or_else(paths::assets);
    // Before 1.6 the game reads its sounds and textures from <game dir>/resources.
    if req.installed.map_to_resources {
        copy_missing(&assets_dir, &game_dir.join("resources"))?;
    }
    vars.extend([
        ("auth_player_name", req.account.name.clone()),
        ("version_name", v.id.clone()),
        ("game_directory", game_dir.display().to_string()),
        ("assets_root", paths::assets().display().to_string()),
        ("assets_index_name", req.installed.asset_index.clone()),
        ("auth_uuid", req.account.id.clone()),
        ("auth_access_token", req.account.access_token.clone()),
        ("clientid", String::new()),
        ("auth_xuid", req.account.xuid.clone()),
        // Old versions (before 1.7.x) take the session as one value.
        (
            "auth_session",
            format!("token:{}:{}", req.account.access_token, req.account.id),
        ),
        ("user_properties", "{}".into()),
        ("game_assets", assets_dir.display().to_string()),
        (
            "user_type",
            if req.account.kind == "msa" {
                "msa".into()
            } else {
                "legacy".into()
            },
        ),
        ("version_type", "Gravity".into()),
        ("natives_directory", natives.display().to_string()),
        ("launcher_name", "GravityClient".into()),
        ("launcher_version", env!("CARGO_PKG_VERSION").into()),
        ("classpath", classpath),
        ("classpath_separator", sep.into()),
        (
            "library_directory",
            paths::libraries().display().to_string(),
        ),
    ]);
    let subst = |s: &str| -> String {
        let mut out = s.to_string();
        for (k, val) in &vars {
            out = out.replace(&format!("${{{k}}}"), val);
        }
        out
    };

    let mut cmd = tokio::process::Command::new(&req.installed.java);
    cmd.current_dir(&game_dir);
    cmd.arg(format!("-Xmx{}M", req.memory_mb));
    cmd.arg(format!("-Xms{}M", (req.memory_mb / 2).max(512)));
    cmd.arg("-Dstdout.encoding=UTF-8")
        .arg("-Dstderr.encoding=UTF-8");
    // Fabric API for profiles that share Lunar's mods folder.
    if let Some(a) = crate::lunar_sync::add_mods_arg(req.profile) {
        cmd.arg(a);
    }
    let java_major = req.installed.java_major;
    for a in jvm_flags(req.jvm_args, java_major) {
        cmd.arg(a);
    }
    if v.arguments.jvm.is_empty() {
        // Versions before 1.13 leave these to the launcher.
        for a in [
            "-Djava.library.path=${natives_directory}",
            "-Dminecraft.launcher.brand=${launcher_name}",
            "-Dminecraft.launcher.version=${launcher_version}",
            "-cp",
            "${classpath}",
        ] {
            cmd.arg(subst(a));
        }
    } else {
        for a in flatten_args(&v.arguments.jvm, &features) {
            cmd.arg(subst(&a));
        }
    }
    if let Some(a) = &req.installed.log_arg {
        cmd.arg(a);
    }
    cmd.arg(&v.main_class);
    // Game args: values that came from an unset variable (e.g. quickPlayPath) are skipped.
    let game_args = if v.arguments.game.is_empty() {
        v.minecraft_arguments
            .as_deref()
            .unwrap_or("")
            .split_whitespace()
            .map(String::from)
            .collect()
    } else {
        flatten_args(&v.arguments.game, &features)
    };
    for a in game_args {
        let s = subst(&a);
        if s.contains("${") {
            continue;
        }
        cmd.arg(s);
    }
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    Ok(cmd)
}

/// The settings' JVM flags, minus what this Java can't take: generational ZGC
/// needs Java 21, and ZGC itself Java 15 (old versions run on Java 8, where
/// G1 is the good choice).
fn jvm_flags(flags: &str, java_major: u32) -> Vec<String> {
    let mut out = Vec::new();
    for a in flags.split_whitespace() {
        if java_major < 21 && a.contains("ZGenerational") {
            continue;
        }
        if java_major < 15 && a.contains("UseZGC") {
            out.push("-XX:+UseG1GC".to_string());
            continue;
        }
        out.push(a.to_string());
    }
    out
}

/// Copies files from `from` into `to` that aren't there yet.
fn copy_missing(from: &Path, to: &Path) -> Result<()> {
    for e in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            copy_missing(&e.path(), &dest)?;
        } else if !dest.exists() {
            std::fs::create_dir_all(to)?;
            std::fs::copy(e.path(), &dest)?;
        }
    }
    Ok(())
}

/// Reads lines from the game's output even if they aren't valid UTF-8.
/// Versions 1.7 to 1.18 print log events as XML (Mojang's log config): those
/// are turned back into normal "[thread/LEVEL]: message" lines.
pub async fn read_lines<R: tokio::io::AsyncRead + Unpin>(r: R, mut f: impl FnMut(String)) {
    use tokio::io::AsyncBufReadExt;
    let mut reader = tokio::io::BufReader::new(r);
    let mut buf = Vec::new();
    let mut xml = XmlLog::default();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                for l in xml.feed(line) {
                    f(l);
                }
            }
        }
    }
}

/// Collects one `<log4j:Event>` at a time and gives back its message lines.
#[derive(Default)]
struct XmlLog {
    event: Option<String>,
}

impl XmlLog {
    fn feed(&mut self, line: String) -> Vec<String> {
        let start = line.trim_start().starts_with("<log4j:Event");
        if self.event.is_none() && !start {
            return vec![line];
        }
        let ev = self.event.get_or_insert_with(String::new);
        ev.push_str(&line);
        ev.push('\n');
        if !line.contains("</log4j:Event>") {
            return Vec::new();
        }
        let ev = self.event.take().unwrap_or_default();
        let attr = |name: &str| {
            ev.split(&format!("{name}=\""))
                .nth(1)
                .and_then(|r| r.split('"').next())
                .unwrap_or("")
                .to_string()
        };
        let section = |tag: &str| {
            ev.split(&format!("<log4j:{tag}>"))
                .nth(1)
                .and_then(|r| r.split(&format!("</log4j:{tag}>")).next())
                .map(|t| {
                    let t = t.trim();
                    let t = t.strip_prefix("<![CDATA[").unwrap_or(t);
                    t.strip_suffix("]]>").unwrap_or(t).to_string()
                })
        };
        let head = format!("[{}/{}]: ", unescape(&attr("thread")), attr("level"));
        let mut out = Vec::new();
        for (i, l) in section("Message").unwrap_or_default().lines().enumerate() {
            out.push(if i == 0 {
                format!("{head}{l}")
            } else {
                l.to_string()
            });
        }
        if out.is_empty() {
            out.push(head.trim_end().to_string());
        }
        if let Some(t) = section("Throwable") {
            out.extend(t.lines().map(String::from));
        }
        out
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Follows the game log to remember where the player is, so "restart with
/// changes" can drop them back into the same world or server.
#[derive(Debug, Default, Clone)]
pub struct SessionTracker {
    pub server: Option<String>,
    pub in_world: bool,
}

impl SessionTracker {
    pub fn observe(&mut self, line: &str) {
        if let Some(rest) = line.split("Connecting to ").nth(1) {
            // "Connecting to mc.example.net, 25565"
            let mut it = rest.trim().splitn(2, ", ");
            if let (Some(host), Some(port)) = (it.next(), it.next()) {
                let port = port.trim();
                self.server = Some(if port == "25565" {
                    host.into()
                } else {
                    format!("{host}:{port}")
                });
                self.in_world = false;
            }
        } else if line.contains("Starting integrated minecraft server") {
            self.in_world = true;
            self.server = None;
        }
    }
}

/// World folder modified most recently after `since` (unix seconds).
pub fn latest_world(game_dir: &Path, since: u64) -> Option<String> {
    let saves = std::fs::read_dir(game_dir.join("saves")).ok()?;
    saves
        .flatten()
        .filter_map(|e| {
            let m = e
                .path()
                .join("level.dat")
                .metadata()
                .ok()?
                .modified()
                .ok()?;
            let secs = m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            (secs >= since).then(|| (secs, e.file_name().to_string_lossy().to_string()))
        })
        .max()
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_log() {
        let mut x = XmlLog::default();
        assert_eq!(x.feed("plain line".into()), vec!["plain line"]);
        let lines = [
            r#"<log4j:Event logger="bib" timestamp="1700000000000" level="INFO" thread="Client thread">"#,
            "  <log4j:Message><![CDATA[Connecting to mc.example.net, 25565]]></log4j:Message>",
            "</log4j:Event>",
        ];
        assert!(x.feed(lines[0].into()).is_empty());
        assert!(x.feed(lines[1].into()).is_empty());
        assert_eq!(
            x.feed(lines[2].into()),
            vec!["[Client thread/INFO]: Connecting to mc.example.net, 25565"]
        );
        let one = r#"<log4j:Event logger="a" level="ERROR" thread="Render &amp; co"><log4j:Message><![CDATA[Boom]]></log4j:Message><log4j:Throwable><![CDATA[java.lang.Error: x
	at a.b(c)]]></log4j:Throwable></log4j:Event>"#;
        let mut out = Vec::new();
        for l in one.lines() {
            out.extend(x.feed(l.into()));
        }
        assert_eq!(
            out,
            vec![
                "[Render & co/ERROR]: Boom",
                "java.lang.Error: x",
                "\tat a.b(c)"
            ]
        );
    }

    #[test]
    fn gc_flags() {
        let f = "-XX:+UseZGC -XX:+ZGenerational -Xss2M";
        assert_eq!(
            jvm_flags(f, 25),
            vec!["-XX:+UseZGC", "-XX:+ZGenerational", "-Xss2M"]
        );
        assert_eq!(jvm_flags(f, 17), vec!["-XX:+UseZGC", "-Xss2M"]);
        assert_eq!(jvm_flags(f, 8), vec!["-XX:+UseG1GC", "-Xss2M"]);
    }
}
