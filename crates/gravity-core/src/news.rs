//! Minecraft: Java Edition news and patch notes, from the feeds Mojang's own
//! launcher reads. Cached for 30 minutes (and used offline).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{net, paths};

const BASE: &str = "https://launchercontent.mojang.com/v2";
const FRESH_SECS: u64 = 30 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewsItem {
    pub id: String,
    /// "news", "release" or "snapshot"
    pub kind: String,
    pub title: String,
    /// YYYY-MM-DD
    pub date: String,
    pub text: String,
    pub image: Option<String>,
    pub link: Option<String>,
    /// Game version, for patch notes.
    pub version: Option<String>,
    /// Patch notes document (BASE/<path>), fetched on demand.
    #[serde(default)]
    pub content_path: Option<String>,
}

#[derive(Deserialize)]
struct Feed<T> {
    entries: Vec<T>,
}
#[derive(Deserialize)]
struct Img {
    url: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNews {
    id: String,
    title: String,
    date: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    news_page_image: Option<Img>,
    #[serde(default)]
    play_page_image: Option<Img>,
    #[serde(default)]
    read_more_link: Option<String>,
    #[serde(default)]
    news_type: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNotes {
    id: String,
    title: String,
    version: String,
    #[serde(rename = "type")]
    kind: String,
    date: String,
    #[serde(default)]
    short_text: String,
    #[serde(default)]
    image: Option<Img>,
    #[serde(default)]
    content_path: Option<String>,
}

fn img(i: Option<Img>) -> Option<String> {
    i.map(|i| format!("{}{}", BASE.trim_end_matches("/v2"), i.url))
}

async fn fetch_fresh() -> Result<Vec<NewsItem>> {
    let (news_url, notes_url) = (
        format!("{BASE}/news.json"),
        format!("{BASE}/javaPatchNotes.json"),
    );
    let (news, notes) = tokio::join!(
        net::get_json::<Feed<RawNews>>(&news_url),
        net::get_json::<Feed<RawNotes>>(&notes_url),
    );
    let mut out = Vec::new();
    for n in news?.entries {
        if !n.news_type.iter().any(|t| t == "Java") {
            continue;
        }
        out.push(NewsItem {
            id: n.id,
            kind: "news".into(),
            title: n.title,
            date: n.date,
            text: n.text,
            image: img(n.news_page_image.or(n.play_page_image)),
            link: n.read_more_link,
            version: None,
            content_path: None,
        });
    }
    let mut notes = notes?.entries;
    notes.sort_by(|a, b| b.date.cmp(&a.date));
    // The 25 newest, plus every older full release (for 1.20.x/1.21.x
    // patch notes and pictures); old snapshots are skipped.
    for (i, n) in notes.into_iter().enumerate() {
        if i >= 25 && n.kind != "release" {
            continue;
        }
        out.push(NewsItem {
            // Read in Gravity (patch_notes_text); no reliable web link.
            link: None,
            id: n.id,
            kind: if n.kind == "release" {
                "release"
            } else {
                "snapshot"
            }
            .into(),
            title: n.title,
            date: n.date.chars().take(10).collect(),
            text: n.short_text,
            image: img(n.image),
            version: Some(n.version),
            content_path: n.content_path,
        });
    }
    out.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(out)
}

/// Newest first. Uses the cache when it is fresh, or when offline.
pub async fn list() -> Result<Vec<NewsItem>> {
    let cache = paths::cache().join("news.json");
    let age = cache
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs());
    let cached =
        || -> Option<Vec<NewsItem>> { serde_json::from_slice(&std::fs::read(&cache).ok()?).ok() };
    if age.is_some_and(|a| a < FRESH_SECS) {
        if let Some(c) = cached() {
            return Ok(c);
        }
    }
    match fetch_fresh().await {
        Ok(items) => {
            let _ = std::fs::create_dir_all(paths::cache());
            let _ = std::fs::write(&cache, serde_json::to_vec(&items)?);
            Ok(items)
        }
        Err(e) => cached().ok_or(e),
    }
}

/// Full patch notes as plain text (HTML stripped), cut to `max` characters.
pub async fn patch_notes_text(item: &NewsItem, max: usize) -> Option<String> {
    #[derive(Deserialize)]
    struct Doc {
        body: String,
    }
    let path = item.content_path.as_ref()?;
    let doc: Doc = net::get_json(&format!("{BASE}/{path}")).await.ok()?;
    let text = strip_html(&doc.body);
    Some(if text.chars().count() > max {
        text.chars().take(max).collect::<String>() + " …"
    } else {
        text
    })
}

/// Rough HTML to text: list items become "- ", block ends become new lines.
pub fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag
                    .trim_start_matches('/')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_lowercase();
                // Mojang leaves <li> and <p> unclosed, so break before blocks too.
                let block = matches!(
                    t.as_str(),
                    "p" | "li" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" | "div" | "br"
                );
                if block {
                    out.push('\n');
                }
                if t == "li" && !tag.starts_with('/') {
                    out.push_str("- ");
                } else if matches!(t.as_str(), "h1" | "h2" | "h3" | "h4") && !tag.starts_with('/') {
                    out.push_str("### ");
                }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    let out = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "###" && *l != "-")
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn html() {
        assert_eq!(
            super::strip_html(
                "<p>Hi<h1>New</h1><ul><li>Ice &amp; snow<li>Frostbites</ul><p>Bye</p>"
            ),
            "Hi\n### New\n- Ice & snow\n- Frostbites\nBye"
        );
    }
}
