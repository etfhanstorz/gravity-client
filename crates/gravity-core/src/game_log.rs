//! Reads the newest Minecraft log (Gravity's own profiles, the Lunar profiles
//! they came from, and Lunar's other profiles) and boils it down to what went
//! wrong, so the AI can explain a crash. Read-only; names and long secrets are
//! hidden before anything leaves this module.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::profiles;

#[derive(Debug, Clone)]
pub struct LogSummary {
    /// Where it came from, for people ("Lunar profile 26.4a").
    pub source: String,
    /// The Gravity profile the log belongs to, if it is one of them.
    pub profile_id: Option<String>,
    pub path: PathBuf,
    pub minutes_ago: u64,
    /// The problems, newest last, ready for the prompt.
    pub text: String,
    pub problems: usize,
}

/// Every game folder Gravity knows about: (label, folder, Gravity profile id).
fn game_dirs(prefer: Option<&str>) -> Vec<(String, PathBuf, Option<String>)> {
    let mut out = Vec::new();
    for p in profiles::list().unwrap_or_default() {
        if let Some(lunar) = p
            .imported_from
            .as_deref()
            .and_then(crate::lunar::game_dir_of)
        {
            out.push((
                format!("profile {}, played in Lunar", p.name),
                lunar,
                Some(p.id.clone()),
            ));
        }
        out.push((
            format!("profile {}", p.name),
            profiles::game_dir(&p.id),
            Some(p.id.clone()),
        ));
    }
    let lunar_profiles = crate::lunar::lunar_root().join("profiles");
    for e in std::fs::read_dir(lunar_profiles)
        .into_iter()
        .flatten()
        .flatten()
    {
        if out.iter().any(|(_, d, _)| d == &e.path()) {
            continue;
        }
        let label = format!("Lunar profile {}", e.file_name().to_string_lossy());
        out.push((label, e.path(), None));
    }
    // The selected profile's folders first, so they win a tie.
    if let Some(id) = prefer {
        out.sort_by_key(|(_, _, pid)| pid.as_deref() != Some(id));
    }
    out
}

fn modified(p: &Path) -> Option<SystemTime> {
    p.metadata().ok()?.modified().ok()
}

/// (label, Gravity profile id, log, modified, crash report)
type Found = (String, Option<String>, PathBuf, SystemTime, Option<PathBuf>);

/// The newest `logs/latest.log`, and a crash report written around the same
/// time, if there is one.
fn newest(prefer: Option<&str>) -> Option<Found> {
    let mut best: Option<(String, Option<String>, PathBuf, SystemTime, PathBuf)> = None;
    for (label, dir, id) in game_dirs(prefer) {
        let log = dir.join("logs").join("latest.log");
        let Some(t) = modified(&log) else { continue };
        if best.as_ref().is_none_or(|b| t > b.3) {
            best = Some((label, id, log, t, dir));
        }
    }
    let (label, id, log, t, dir) = best?;
    let crash = std::fs::read_dir(dir.join("crash-reports"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((modified(&e.path())?, e.path())))
        .filter(|(ct, _)| {
            // Written within 2 minutes of the log's last line.
            let gap = t.duration_since(*ct).or_else(|_| ct.duration_since(t));
            gap.map(|g| g.as_secs() < 120).unwrap_or(false)
        })
        .max_by_key(|(ct, _)| *ct)
        .map(|(_, p)| p);
    Some((label, id, log, t, crash))
}

/// Log lines that show up in nearly every game and mean nothing.
const NOISE: &[&str] = &[
    "loader_get_json",
    "PerfOS",
    "Couldn't acquire next surface",
    "Missing sound for event",
    "Unable to parse the following",
    "Received passengers for unknown entity",
    "Ignoring unknown attribute",
    "Unknown custom packet identifier",
    "Shader ",
    "OpenAL",
    "Narrator",
    "Realms",
    "Failed to fetch user properties",
    "Telemetry",
    "Reported exception thrown",
    "Couldn't look up profile properties",
];

/// Strips "[08:05:29] [Render thread/WARN]: " and returns (level, message).
fn split_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let (_, rest) = rest.split_once("] [")?;
    let (thread_level, msg) = rest.split_once("]: ")?;
    let level = thread_level.rsplit('/').next()?;
    Some((level, msg))
}

/// Package prefixes that belong to the game, Java or the loaders; a frame
/// outside them is probably the mod at fault.
const OURS: &[&str] = &[
    "java.",
    "javax.",
    "jdk.",
    "sun.",
    "net.minecraft.",
    "com.mojang.",
    "com.moonsworth.",
    "net.fabricmc.",
    "org.spongepowered.",
    "net.neoforged.",
    "net.minecraftforge.",
    "cpw.mods.",
    "org.lwjgl.",
    "io.netty.",
    "com.google.",
    "it.unimi.",
    "org.apache.",
    "com.llamalad7.",
    "org.slf4j.",
];

fn clean_frame(f: &str) -> String {
    let f = f.trim().trim_start_matches("at ").trim();
    // "Genesis//net.minecraft..." / "knot//..." / "java.base/..."
    let f = match f.find("//") {
        Some(i) => &f[i + 2..],
        None => f,
    };
    // Keep the method, drop "(File.java:12)".
    f.split('(').next().unwrap_or(f).to_string()
}

fn is_ours(frame: &str) -> bool {
    OURS.iter().any(|p| frame.starts_with(p)) || frame.starts_with("java.base/")
}

/// Hides the player's name, the Windows user name and anything that looks
/// like a token.
fn scrub(s: &str, player: Option<&str>, user: Option<&str>) -> String {
    let mut s = s.to_string();
    if let Some(p) = player.filter(|p| p.len() > 2) {
        s = s.replace(p, "[player]");
    }
    if let Some(u) = user.filter(|u| u.len() > 1) {
        for sep in ["\\", "/"] {
            s = s.replace(&format!("Users{sep}{u}"), &format!("Users{sep}[you]"));
        }
    }
    // Runs of 40+ token characters (no dots, so class names survive).
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.len() >= 40 {
            out.push_str("[hidden]");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '+' || c == '=' {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

struct Problem {
    text: String,
    count: usize,
    order: usize,
    weight: u8,
}

/// Turns a log into a short list of problems: errors and warnings, each with
/// its exception, the root cause and the first frames outside Minecraft.
pub fn summarize(log: &str) -> (Vec<String>, Option<String>) {
    let player = log.lines().find_map(|l| {
        l.split_once("Setting user: ")
            .map(|x| x.1.trim().to_string())
    });
    let user = std::env::var("USERNAME").ok();
    let lines: Vec<&str> = log.lines().collect();
    let mut found: HashMap<String, Problem> = HashMap::new();
    let mut order = 0;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        let Some((level, msg)) = split_line(line) else {
            continue;
        };
        let weight = match level {
            "FATAL" => 3,
            "ERROR" => 2,
            "WARN" => 1,
            _ => 0,
        };
        let crash_line =
            msg.contains("Exception") || msg.contains("crash") || msg.contains("Crash");
        if weight == 0 && !crash_line {
            continue;
        }
        if NOISE.iter().any(|n| msg.contains(n)) {
            continue;
        }
        // Gather the stack trace that follows, if any.
        let mut first_exc: Option<String> = None;
        let mut causes: Vec<String> = Vec::new();
        let mut suspects: Vec<String> = Vec::new();
        let mut first_frames: Vec<String> = Vec::new();
        while i < lines.len() && split_line(lines[i]).is_none() {
            let t = lines[i].trim();
            i += 1;
            if t.is_empty() {
                continue;
            }
            if let Some(c) = t.strip_prefix("Caused by: ") {
                causes.push(c.to_string());
                first_frames.clear();
            } else if t.starts_with("at ") {
                let f = clean_frame(t);
                if first_frames.len() < 2 {
                    first_frames.push(f.clone());
                }
                if !is_ours(&f) && suspects.len() < 3 && !suspects.contains(&f) {
                    suspects.push(f);
                }
            } else if first_exc.is_none() && !t.starts_with("...") {
                first_exc = Some(t.to_string());
            }
        }
        if weight < 2 && first_exc.is_none() && causes.is_empty() {
            // A plain warning: only worth it if it sounds like trouble.
            let lower = msg.to_lowercase();
            if ![
                "fail",
                "error",
                "invalid",
                "missing",
                "corrupt",
                "can't",
                "cannot",
                "incompatible",
                "requires",
            ]
            .iter()
            .any(|w| lower.contains(w))
            {
                continue;
            }
        }
        let mut text = format!("{level}: {}", msg.trim());
        if let Some(e) = &first_exc {
            text.push_str(&format!("\n  {e}"));
        }
        if let Some(root) = causes.last() {
            if Some(root) != first_exc.as_ref() {
                text.push_str(&format!("\n  Root cause: {root}"));
            }
        }
        if !first_frames.is_empty() && (first_exc.is_some() || !causes.is_empty()) {
            text.push_str(&format!("\n  Thrown at: {}", first_frames[0]));
        }
        if !suspects.is_empty() {
            text.push_str(&format!(
                "\n  Mod code in the trace: {}",
                suspects.join(", ")
            ));
        }
        let text = scrub(&text, player.as_deref(), user.as_deref());
        order += 1;
        found
            .entry(text.clone())
            .and_modify(|p| {
                p.count += 1;
                p.order = order;
            })
            .or_insert(Problem {
                text,
                count: 1,
                order,
                weight,
            });
    }
    let mut list: Vec<Problem> = found.into_values().collect();
    // The worst and the most recent matter most.
    list.sort_by(|a, b| b.weight.cmp(&a.weight).then(b.order.cmp(&a.order)));
    list.truncate(8);
    list.sort_by_key(|p| p.order);
    let out = list
        .into_iter()
        .map(|p| {
            if p.count > 1 {
                format!("{} (happened {}x)", p.text, p.count)
            } else {
                p.text
            }
        })
        .collect();
    let mods = log
        .lines()
        .filter(|l| l.contains("Loading ") && l.contains(" mods"))
        .last()
        .map(|l| l.split("Loading ").last().unwrap_or("").trim().to_string());
    (out, mods)
}

/// Pulls the description and the top of the exception out of a crash report.
fn crash_report(text: &str) -> Option<String> {
    let desc = text
        .lines()
        .find_map(|l| l.strip_prefix("Description: "))
        .unwrap_or("")
        .to_string();
    let mut lines = text
        .lines()
        .skip_while(|l| !l.starts_with("Description: "))
        .skip(1);
    let mut exc = Vec::new();
    for l in lines.by_ref() {
        let t = l.trim();
        if t.is_empty() && exc.is_empty() {
            continue;
        }
        if t.is_empty() || t.starts_with("A detailed walkthrough") {
            break;
        }
        if t.starts_with("at ") {
            let f = clean_frame(t);
            if exc.len() < 6 && (!is_ours(&f) || exc.len() < 3) {
                exc.push(format!("  at {f}"));
            }
        } else if exc.len() < 6 {
            exc.push(t.to_string());
        }
    }
    let suspected = text
        .lines()
        .skip_while(|l| !l.contains("Suspected Mod"))
        .take(4)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if desc.is_empty() && exc.is_empty() {
        return None;
    }
    let mut s = format!("Crash report: {desc}\n{}", exc.join("\n"));
    if !suspected.is_empty() {
        s.push_str(&format!("\n{suspected}"));
    }
    Some(s)
}

/// The log Minecraft saved when it last started again (`logs/<date>-N.log.gz`).
fn previous(latest: &Path) -> Option<(PathBuf, SystemTime, String)> {
    use std::io::Read;
    let (t, path) = std::fs::read_dir(latest.parent()?)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".log.gz"))
        .filter_map(|e| Some((modified(&e.path())?, e.path())))
        .max_by_key(|(t, _)| *t)?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&path).ok()?)
        .take(64 << 20)
        .read_to_string(&mut text)
        .ok()?;
    Some((path, t, text))
}

fn read_tail(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    // The end matters most; huge logs get trimmed to their last 4 MB.
    let start = bytes.len().saturating_sub(4 << 20);
    Some(String::from_utf8_lossy(&bytes[start..]).into_owned())
}

/// The newest game log, summarized. `prefer` is the selected profile. When
/// the newest log is clean (the game was started again since), the one
/// before it is used if that one had problems.
pub fn latest(prefer: Option<&str>) -> Option<LogSummary> {
    let (mut source, profile_id, mut path, mut t, crash) = newest(prefer)?;
    let log = read_tail(&path)?;
    let (mut problems, mut mods) = summarize(&log);
    if problems.is_empty() {
        if let Some((p, pt, text)) = previous(&path) {
            let (pp, pm) = summarize(&text);
            if !pp.is_empty() {
                source = format!("{source}, the session before the latest one");
                path = p;
                t = pt;
                problems = pp;
                mods = pm;
            }
        }
    }
    let user = std::env::var("USERNAME").ok();
    let mut text = String::new();
    if let Some(c) = crash
        .and_then(|c| std::fs::read_to_string(c).ok())
        .and_then(|c| crash_report(&c))
    {
        text.push_str(&scrub(&c, None, user.as_deref()));
        text.push('\n');
    }
    if let Some(m) = mods {
        text.push_str(&format!("Loader: loading {}\n", m.trim_end_matches(':')));
    }
    if problems.is_empty() {
        text.push_str("No errors or warnings worth mentioning.\n");
    }
    for p in &problems {
        text.push_str(&format!("- {p}\n"));
    }
    let minutes_ago = SystemTime::now()
        .duration_since(t)
        .map(|d| d.as_secs() / 60)
        .unwrap_or(0);
    Some(LogSummary {
        source,
        profile_id,
        path,
        minutes_ago,
        problems: problems.len(),
        text,
    })
}

#[cfg(test)]
mod tests {
    const LOG: &str = "[08:05:13] [Render thread/INFO]: Setting user: Alex_Mc\n\
[08:05:14] [Render thread/ERROR]: loader_get_json: Failed to open JSON file C:\\Steam\\x.json\n\
[08:05:29] [Render thread/WARN]: Failed to load level data or datapacks, can't proceed with server load\n\
java.util.concurrent.ExecutionException: java.lang.UnsupportedOperationException: Invalid argument type: string()\n\
\tat java.base/java.util.concurrent.CompletableFuture.reportGet(Unknown Source)\n\
\tat Genesis//net.minecraft.client.gui.screens.worldselection.WorldOpenFlows.loadWorldDataBlocking(WorldOpenFlows.java:213)\n\
Caused by: java.lang.UnsupportedOperationException: Invalid argument type: string()\n\
\tat Genesis//net.minecraft.commands.arguments.SerializableArgument.castOrThrow(SerializableArgument.java:63)\n\
\tat Genesis//com.bhomes.command.BHomesCommands.register(BHomesCommands.java:42)\n\
[08:05:34] [Render thread/WARN]: Failed to load level data or datapacks, can't proceed with server load\n\
java.util.concurrent.ExecutionException: java.lang.UnsupportedOperationException: Invalid argument type: string()\n\
\tat java.base/java.util.concurrent.CompletableFuture.reportGet(Unknown Source)\n\
Caused by: java.lang.UnsupportedOperationException: Invalid argument type: string()\n\
\tat Genesis//net.minecraft.commands.arguments.SerializableArgument.castOrThrow(SerializableArgument.java:63)\n\
\tat Genesis//com.bhomes.command.BHomesCommands.register(BHomesCommands.java:42)\n\
[08:05:40] [Render thread/INFO]: Stopping! Alex_Mc token eyJhbGciOiJIUzI1NiJ9abcdefghijklmnopqrstuvwxyz0123456789\n";

    #[test]
    fn finds_the_mod() {
        let (p, _) = super::summarize(LOG);
        assert_eq!(p.len(), 1, "{p:#?}");
        assert!(p[0].contains("com.bhomes.command.BHomesCommands.register"));
        assert!(p[0].contains("happened 2x"));
        assert!(!p[0].contains("loader_get_json"));
    }

    #[test]
    fn hides_secrets() {
        let s = super::scrub(
            "Alex_Mc C:\\Users\\bob\\x eyJhbGciOiJIUzI1NiJ9abcdefghijklmnopqrstuvwxyz0123456789 net.minecraft.client.Minecraft",
            Some("Alex_Mc"),
            Some("bob"),
        );
        assert_eq!(
            s,
            "[player] C:\\Users\\[you]\\x [hidden] net.minecraft.client.Minecraft"
        );
    }
}
