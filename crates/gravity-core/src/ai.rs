//! The built-in assistant. It talks to your own AI server (settings.ai):
//! `POST <url>` with the question as plain text and `Authorization: Bearer`,
//! optional `X-Model`. Each question carries the latest Minecraft news, your
//! profile and the conversation so far, since the server keeps no history.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::news::{self, NewsItem};
use crate::settings::AiSettings;
use crate::{mods, net, profiles};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    /// "user" or "assistant"
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Answer {
    pub text: String,
    pub model: String,
    /// News items the question was answered with (titles), for the UI.
    pub sources: Vec<String>,
}

fn today() -> String {
    // Days since 1970 -> civil date (Howard Hinnant's algorithm).
    let days = (profiles::now() / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn profile_context(profile_id: Option<&str>, with_mods: bool) -> Option<String> {
    let p = profiles::get(profile_id?).ok()?;
    let mut s = format!(
        "Profile \"{}\": Minecraft {}, {}{}.",
        p.name,
        p.game_version,
        crate::forge::loader_label(p.loader),
        p.loader_version
            .as_deref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default()
    );
    if !with_mods {
        return Some(s);
    }
    if let Ok(list) = mods::list(&p.id) {
        let on: Vec<String> = list
            .iter()
            .filter(|m| m.enabled)
            .take(80)
            .map(|m| match &m.version {
                Some(v) => format!("{} {v}", m.name),
                None => m.name.clone(),
            })
            .collect();
        let off = list.iter().filter(|m| !m.enabled).count();
        if on.is_empty() {
            s.push_str(" No mods on.");
        } else {
            s.push_str(&format!(" Mods on ({}): {}.", on.len(), on.join(", ")));
        }
        if off > 0 {
            s.push_str(&format!(" {off} more installed but switched off."));
        }
    }
    Some(s)
}

/// Patch notes worth including in full: a version the question names, else the
/// newest release.
/// "26.4.1-RC-1" / "release candidate 1" -> "26.4.1 rc 1"-style words.
fn norm(s: &str) -> String {
    let s = s
        .to_lowercase()
        .replace("release candidate", "rc")
        .replace("pre-release", "pre")
        .replace("prerelease", "pre");
    let s: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '.' {
                c
            } else {
                ' '
            }
        })
        .collect();
    format!(" {} ", s.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn notes_for<'a>(question: &str, items: &'a [NewsItem]) -> Option<&'a NewsItem> {
    let q = norm(question);
    let notes = items.iter().filter(|i| i.version.is_some());
    notes
        .clone()
        .filter(|i| q.contains(&norm(i.version.as_deref().unwrap_or("-"))))
        .max_by_key(|i| i.version.as_ref().map(|v| v.len()))
        .or_else(|| notes.clone().find(|i| i.kind == "release"))
}

/// Cuts `s` to at most `max` bytes, on a character boundary.
fn fit(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max.saturating_sub(3);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn mentions(text: &str, words: &[&str]) -> bool {
    let t = format!(" {} ", norm(text));
    words.iter().any(|w| t.contains(&format!(" {w}")))
}

/// Does the question (or the one before it) need the news / the mod list?
/// Sending less makes a small local model answer much faster.
fn needs(question: &str, history: &[Turn]) -> (bool, bool) {
    let last_user = history
        .iter()
        .rev()
        .find(|t| t.role == "user")
        .map(|t| t.text.as_str())
        .unwrap_or("");
    let both = format!("{question} {last_user}");
    let news_words = [
        "update",
        "new",
        "news",
        "version",
        "snapshot",
        "release",
        "patch",
        "drop",
        "latest",
        "changed",
        "change",
        "added",
        "add",
        "deep freeze",
        "pre",
        "rc",
        "minecraft live",
        "coming",
        "when",
        "feature",
        "26.",
        "1.2",
        "mob",
        "block",
        "biome",
    ];
    let mod_words = [
        "mod",
        "fabric",
        "forge",
        "neoforge",
        "sodium",
        "iris",
        "shader",
        "crash",
        "compat",
        "work",
        "install",
        "fps",
        "lag",
        "performance",
        "profile",
        "loader",
        "optifine",
        "my ",
    ];
    (mentions(&both, &news_words), mentions(&both, &mod_words))
}

/// Is the player asking about something that went wrong in the game?
fn wants_log(question: &str, history: &[Turn]) -> bool {
    let last_user = history
        .iter()
        .rev()
        .find(|t| t.role == "user")
        .map(|t| t.text.as_str())
        .unwrap_or("");
    // Matched after norm(), which turns "won't" into "won t".
    let words = [
        "crash",
        "error",
        "log",
        "fail",
        "broke",
        "corrupt",
        "won t",
        "wont",
        "doesn t",
        "doesnt",
        "didn t",
        "can t",
        "cant",
        "not load",
        "not working",
        "stuck",
        "freez",
        "froze",
        "black screen",
        "white screen",
        "exception",
        "safe mode",
        "kicked",
        "closed",
        "closes",
        "bug",
        "glitch",
        "wrong",
        "problem",
        "issue",
        "fix",
        "lag",
    ];
    mentions(question, &words) || mentions(last_user, &words)
}

/// Builds the text sent to the server, at most `max_bytes` long (your server
/// takes 4096). Space goes first to the question, then your setup, the recent
/// conversation and news headlines, and whatever is left to patch notes. News
/// and mods only come along when the question is about them.
pub async fn build_prompt(
    question: &str,
    history: &[Turn],
    profile_id: Option<&str>,
    max_bytes: usize,
    think: bool,
    force_log: bool,
) -> (String, Vec<String>) {
    let (want_news, mut want_mods) = needs(question, history);
    let log = if force_log || wants_log(question, history) {
        let id = profile_id.map(str::to_string);
        tokio::task::spawn_blocking(move || crate::game_log::latest(id.as_deref()))
            .await
            .ok()
            .flatten()
            .filter(|l| force_log || l.problems > 0)
    } else {
        None
    };
    if log.is_some() {
        // A crash question: the mod list helps.
        want_mods = true;
    }
    let items = if want_news {
        news::list().await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let header = format!(
        "{}You are the Minecraft assistant in Gravity Client (a Java Edition launcher). Today is {}. \
         Answer briefly and clearly{}. For recent updates use the Mojang news below; say so if it \
         doesn't cover something, and never invent versions, dates or features.{}\n",
        if think { "" } else { "/no_think\n" },
        today(),
        if think {
            ""
        } else {
            ", straight away, without showing your reasoning"
        },
        if log.is_some() {
            " If the player's game log is below, use it to say what went wrong and how to fix it: \
             name the mod at fault when the trace shows one (its package, like com.somemod, is \
             usually the mod's name), and say plainly when the log doesn't show the cause. \
             \"Corrupted world\" screens are often a mod failing, not real damage."
        } else {
            ""
        },
    );
    let q = fit(&one_line(question), 1200);
    let tail = format!("\nQuestion: {q}\n");
    let mut left = max_bytes.saturating_sub(header.len() + tail.len());

    let take = |text: String, cap: usize, left: &mut usize| -> String {
        let t = fit(&text, cap.min(*left));
        *left = left.saturating_sub(t.len());
        t
    };

    // A crash log from another profile: describe that profile instead.
    let setup_id = log
        .as_ref()
        .and_then(|l| l.profile_id.clone())
        .or(profile_id.map(str::to_string));
    let setup = profile_context(setup_id.as_deref(), want_mods)
        .map(|c| take(format!("\nPlayer's setup: {c}\n"), 520, &mut left))
        .unwrap_or_default();

    let mut sources = Vec::new();
    let log_text = log
        .map(|l| {
            sources.push(format!("game log ({}, {})", l.source, ago(l.minutes_ago)));
            take(
                format!(
                    "\nPlayer's latest game log ({}, last written {}):\n{}",
                    l.source,
                    ago(l.minutes_ago),
                    l.text
                ),
                1700,
                &mut left,
            )
        })
        .unwrap_or_default();

    let mut convo = String::new();
    let recent: Vec<&Turn> = history.iter().rev().take(4).collect();
    if !recent.is_empty() {
        let mut lines = String::from("\nEarlier in this chat:\n");
        for t in recent.into_iter().rev() {
            let who = if t.role == "user" { "Player" } else { "You" };
            lines.push_str(&format!("{who}: {}\n", fit(&one_line(&t.text), 260)));
        }
        convo = take(lines, 800, &mut left);
    }

    let mut news_text = String::new();
    if !items.is_empty() {
        let mut lines = String::from("\nLatest Java Edition news (newest first):\n");
        for (n, i) in items.iter().take(10).enumerate() {
            let what = match (&i.kind[..], &i.version) {
                ("news", _) => "news".to_string(),
                (k, Some(v)) => format!("{k} {v}"),
                (k, None) => k.to_string(),
            };
            // A short summary for the first few, titles only after that.
            let summary = if n < 3 {
                format!(": {}", fit(&one_line(&i.text), 140))
            } else {
                String::new()
            };
            lines.push_str(&format!("- {} [{what}] {}{summary}\n", i.date, i.title));
        }
        news_text = take(lines, 1300, &mut left);

        if left > 300 {
            if let Some(n) = notes_for(question, &items) {
                if let Some(text) = news::patch_notes_text(n, 20_000).await {
                    // Patch notes are the slow part: cap them at ~2 KB.
                    let head = format!("\nPatch notes, {} ({}):\n", n.title, n.date);
                    let body = fit(&text, left.saturating_sub(head.len()).min(2000));
                    news_text.push_str(&head);
                    news_text.push_str(&body);
                    news_text.push('\n');
                    sources.push(n.title.clone());
                }
            }
        }
    }
    let prompt = format!("{header}{setup}{log_text}{news_text}{convo}{tail}");
    (fit(&prompt, max_bytes), sources)
}

fn ago(minutes: u64) -> String {
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// Removes <think>...</think> (and <thinking>) blocks some models add.
fn strip_thinking(s: &str) -> String {
    let mut out = s.to_string();
    for (open, close) in [("<think>", "</think>"), ("<thinking>", "</thinking>")] {
        while let Some(a) = out.find(open) {
            match out[a..].find(close) {
                Some(b) => out.replace_range(a..a + b + close.len(), ""),
                // Unclosed: the model was cut off while thinking; drop the rest.
                None => out.truncate(a),
            }
        }
        // A stray closing tag means everything before it was reasoning.
        if let Some(b) = out.find(close) {
            out.replace_range(..b + close.len(), "");
        }
    }
    out.trim().to_string()
}

/// Pulls the answer out of a JSON reply, whatever shape it has; else the text.
fn answer_text(body: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return body.trim().to_string();
    };
    if let Some(s) = v.as_str() {
        return s.trim().to_string();
    }
    let paths: [&[&str]; 8] = [
        &["answer"],
        &["response"],
        &["text"],
        &["content"],
        &["output"],
        &["message", "content"],
        &["choices", "0", "message", "content"],
        &["choices", "0", "text"],
    ];
    for path in paths {
        let mut cur = &v;
        let mut ok = true;
        for k in path {
            cur = match k.parse::<usize>() {
                Ok(i) => &cur[i],
                Err(_) => &cur[*k],
            };
            if cur.is_null() {
                ok = false;
                break;
            }
        }
        if ok {
            if let Some(s) = cur.as_str() {
                return s.trim().to_string();
            }
        }
    }
    body.trim().to_string()
}

pub async fn ask(
    cfg: &AiSettings,
    question: &str,
    history: &[Turn],
    profile_id: Option<&str>,
    force_log: bool,
) -> Result<Answer> {
    if cfg.url.trim().is_empty() {
        bail!("Add your AI server's address in Settings → AI first");
    }
    if cfg.token.trim().is_empty() {
        bail!("Add your AI token in Settings → AI first");
    }
    if question.trim().is_empty() {
        bail!("Ask something first");
    }
    // Your server takes up to 4096 bytes; stay a little under it.
    let max = if cfg.max_bytes == 0 {
        4000
    } else {
        cfg.max_bytes.min(4096)
    };
    let (prompt, sources) =
        build_prompt(question, history, profile_id, max, cfg.think, force_log).await;
    eprintln!("[ai] sending {} bytes", prompt.len());
    let mut req = net::client()
        .post(&cfg.url)
        .bearer_auth(cfg.token.trim())
        .header("Content-Type", "text/plain")
        .timeout(Duration::from_secs(300))
        .body(prompt);
    if !cfg.model.trim().is_empty() {
        req = req.header("X-Model", cfg.model.trim());
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("couldn't reach your AI server at {}", cfg.url))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        bail!("Your AI server didn't accept the token. Check it in Settings → AI.");
    }
    if !status.is_success() {
        bail!(
            "Your AI server answered {status}: {}",
            answer_text(&body).chars().take(300).collect::<String>()
        );
    }
    let text = strip_thinking(&answer_text(&body));
    if text.is_empty() {
        return Err(anyhow!("Your AI server sent an empty answer"));
    }
    Ok(Answer {
        text,
        model: cfg.model.clone(),
        sources,
    })
}

/// Model names from the server's model list (accepts several JSON shapes).
pub async fn models(cfg: &AiSettings) -> Result<Vec<String>> {
    if cfg.models_url.trim().is_empty() {
        bail!("Add your AI server's model list address first");
    }
    if cfg.token.trim().is_empty() {
        bail!("Add your AI token first");
    }
    let resp = net::client()
        .get(&cfg.models_url)
        .bearer_auth(cfg.token.trim())
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .with_context(|| format!("couldn't reach {}", cfg.models_url))?;
    if !resp.status().is_success() {
        bail!("The model list answered {}", resp.status());
    }
    let v: serde_json::Value = resp.json().await?;
    let arr = v
        .as_array()
        .or_else(|| v["data"].as_array())
        .or_else(|| v["models"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<String> = arr
        .iter()
        .filter_map(|m| {
            m.as_str()
                .map(String::from)
                .or_else(|| m["id"].as_str().map(String::from))
                .or_else(|| m["name"].as_str().map(String::from))
                .or_else(|| m["model"].as_str().map(String::from))
        })
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn answers() {
        assert_eq!(super::answer_text("  plain answer "), "plain answer");
        assert_eq!(super::answer_text(r#"{"answer":"hi"}"#), "hi");
        assert_eq!(
            super::answer_text(r#"{"choices":[{"message":{"content":"yo"}}]}"#),
            "yo"
        );
        assert_eq!(super::answer_text(r#""quoted""#), "quoted");
    }
    #[test]
    fn version_match() {
        assert!(super::norm("what changed in 26.4.1 rc 1?").contains(&super::norm("26.4.1-rc-1")));
        assert!(super::norm("26.4.1 release candidate 1").contains(&super::norm("26.4.1-rc-1")));
        assert!(!super::norm("what's in 26.4.1?").contains(&super::norm("26.4")));
        assert!(super::norm("what's in 26.4?").contains(&super::norm("26.4")));
    }
    #[test]
    fn fits() {
        assert_eq!(super::fit("abcdef", 10), "abcdef");
        assert_eq!(super::fit("abcdefghij", 6), "abc...");
        assert!(super::fit("ééééé", 6).len() <= 6);
    }
    #[test]
    fn thinking() {
        assert_eq!(super::strip_thinking("<think>hmm</think>\nHello"), "Hello");
        assert_eq!(super::strip_thinking("plan...</think>Hi"), "Hi");
        assert_eq!(super::strip_thinking("Hi"), "Hi");
    }
    #[test]
    fn relevance() {
        assert_eq!(super::needs("hi", &[]), (false, false));
        assert_eq!(super::needs("what's new in 26.4?", &[]).0, true);
        assert_eq!(super::needs("will my mods work?", &[]).1, true);
        assert!(super::wants_log("why did my game crash", &[]));
        assert!(super::wants_log("my world won't load", &[]));
        assert!(!super::wants_log("give me a build idea", &[]));
    }
    #[test]
    fn date() {
        let d = super::today();
        assert_eq!(d.len(), 10);
        assert!(d.starts_with("20"));
    }
}
