//! Accounts: Microsoft sign-in (device code). Every launch needs a signed-in
//! Microsoft account that owns Minecraft: Java Edition; there are no offline accounts.
//!
//! Microsoft -> Xbox Live -> XSTS -> Minecraft services. Tokens are kept in
//! `accounts.json` in the Gravity folder, readable only by your Windows user.

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{net, paths, profiles::now};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    /// Minecraft profile UUID (no dashes).
    pub id: String,
    pub name: String,
    /// Always "msa".
    pub kind: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_at: u64,
    #[serde(default)]
    pub xuid: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    active: Option<String>,
    accounts: Vec<Account>,
    /// A Microsoft sign-in Mojang refused because Gravity's Azure app isn't
    /// allowlisted yet. Kept so Gravity can retry quietly until it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Pending>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Pending {
    refresh_token: String,
    /// When Mojang first refused (unix seconds).
    since: u64,
    checked_at: u64,
    /// Filled in once Mojang accepts: the account waits here until you sign in.
    #[serde(default)]
    approved: Option<Account>,
    #[serde(default)]
    error: String,
}

/// Mojang refused the login because the Azure app isn't allowlisted yet.
#[derive(Debug)]
pub struct NotApproved;
impl std::fmt::Display for NotApproved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Mojang hasn't approved Gravity's Azure app yet")
    }
}
impl std::error::Error for NotApproved {}

/// What the banner shows. Never contains tokens.
#[derive(Debug, Clone, Serialize)]
pub struct Allowlist {
    /// "signed_in", "unknown" (nothing to check with), "waiting" or "approved".
    pub state: &'static str,
    pub since: u64,
    pub checked_at: u64,
    /// The Minecraft name, once approved.
    pub name: Option<String>,
    pub error: Option<String>,
}

/// What the UI gets: never the tokens.
#[derive(Debug, Clone, Serialize)]
pub struct AccountInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
}

fn file() -> std::path::PathBuf {
    paths::root().join("accounts.json")
}
fn load() -> Store {
    let mut s: Store = std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    // Only Microsoft accounts are kept (older builds could add offline ones).
    s.accounts.retain(|a| a.kind == "msa");
    if !s
        .active
        .as_ref()
        .is_some_and(|id| s.accounts.iter().any(|a| &a.id == id))
    {
        s.active = s.accounts.first().map(|a| a.id.clone());
    }
    s
}
fn store(s: &Store) -> Result<()> {
    std::fs::create_dir_all(paths::root())?;
    std::fs::write(file(), serde_json::to_vec_pretty(s)?)?;
    Ok(())
}

pub fn list() -> Vec<AccountInfo> {
    let s = load();
    s.accounts
        .iter()
        .map(|a| AccountInfo {
            id: a.id.clone(),
            name: a.name.clone(),
            kind: a.kind.clone(),
            active: s.active.as_deref() == Some(&a.id),
        })
        .collect()
}

pub fn active() -> Option<Account> {
    let s = load();
    let id = s
        .active
        .clone()
        .or_else(|| s.accounts.first().map(|a| a.id.clone()))?;
    s.accounts.into_iter().find(|a| a.id == id)
}

pub fn set_active(id: &str) -> Result<()> {
    let mut s = load();
    if !s.accounts.iter().any(|a| a.id == id) {
        bail!("no such account");
    }
    s.active = Some(id.to_string());
    store(&s)
}

pub fn remove(id: &str) -> Result<()> {
    let mut s = load();
    s.accounts.retain(|a| a.id != id);
    if s.active.as_deref() == Some(id) {
        s.active = s.accounts.first().map(|a| a.id.clone());
    }
    store(&s)
}

fn upsert(acc: Account) -> Result<()> {
    let mut s = load();
    s.accounts.retain(|a| a.id != acc.id);
    s.active = Some(acc.id.clone());
    s.accounts.push(acc);
    s.pending = None;
    store(&s)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCode {
    pub user_code: String,
    pub device_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: String,
}

const MS_BASE: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
const SCOPE: &str = "XboxLive.signin offline_access";

pub async fn start_device_code(client_id: &str) -> Result<DeviceCode> {
    if client_id.trim().is_empty() {
        bail!("Set your Azure client ID in Settings first (see README: Microsoft sign-in)");
    }
    let resp = net::client()
        .post(format!("{MS_BASE}/devicecode"))
        .form(&[("client_id", client_id), ("scope", SCOPE)])
        .send()
        .await?;
    let status = resp.status();
    let body: serde_json::Value = resp.json().await?;
    if !status.is_success() {
        bail!(
            "Microsoft refused the sign-in: {}",
            body["error_description"].as_str().unwrap_or("unknown")
        );
    }
    Ok(serde_json::from_value(body)?)
}

/// Polls until the user finishes signing in, then logs into Minecraft.
pub async fn finish_device_code(client_id: &str, code: &DeviceCode) -> Result<AccountInfo> {
    let deadline = now() + code.expires_in;
    let mut interval = code.interval.max(1);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
        if now() > deadline {
            bail!("The sign-in code expired, try again");
        }
        let body: serde_json::Value = net::client()
            .post(format!("{MS_BASE}/token"))
            .form(&[
                ("client_id", client_id),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", code.device_code.as_str()),
            ])
            .send()
            .await?
            .json()
            .await?;
        match body["error"].as_str() {
            None => {
                let ms_access = body["access_token"]
                    .as_str()
                    .ok_or_else(|| anyhow!("no access token"))?;
                let refresh = body["refresh_token"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let acc = match minecraft_login(ms_access, refresh.clone()).await {
                    Ok(acc) => acc,
                    Err(e) if e.downcast_ref::<NotApproved>().is_some() && !refresh.is_empty() => {
                        let mut s = load();
                        let since = s.pending.as_ref().map_or(now(), |p| p.since);
                        s.pending = Some(Pending {
                            refresh_token: refresh,
                            since,
                            checked_at: now(),
                            ..Default::default()
                        });
                        store(&s)?;
                        bail!(
                            "Mojang hasn't approved Gravity yet. Your Microsoft sign-in is saved: Gravity checks every hour and shows a banner when you're allowlisted."
                        );
                    }
                    Err(e) => return Err(e),
                };
                upsert(acc.clone())?;
                return Ok(AccountInfo {
                    id: acc.id,
                    name: acc.name,
                    kind: acc.kind,
                    active: true,
                });
            }
            Some("authorization_pending") => continue,
            Some("slow_down") => interval += 5,
            Some(other) => bail!("Sign-in failed: {other}"),
        }
    }
}

async fn post_json(url: &str, body: serde_json::Value) -> Result<serde_json::Value> {
    let resp = net::client()
        .post(url)
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        bail!("{url}: HTTP {status} {text}");
    }
    Ok(serde_json::from_str(&text)?)
}

async fn minecraft_login(ms_access: &str, refresh_token: String) -> Result<Account> {
    let xbl = post_json(
        "https://user.auth.xboxlive.com/user/authenticate",
        json!({
            "Properties": {"AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={ms_access}")},
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }),
    )
    .await?;
    let xbl_token = xbl["Token"]
        .as_str()
        .ok_or_else(|| anyhow!("no Xbox token"))?;
    let resp = net::client()
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&json!({
            "Properties": {"SandboxId": "RETAIL", "UserTokens": [xbl_token]},
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await?;
    if resp.status().as_u16() == 401 {
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        let why = match body["XErr"].as_u64() {
            Some(2148916233) => "This Microsoft account has no Xbox profile yet",
            Some(2148916238) => "This is a child account; add it to a Microsoft family first",
            _ => "Xbox Live refused the sign-in",
        };
        bail!("{why}");
    }
    let xsts: serde_json::Value = resp.json().await?;
    let xsts_token = xsts["Token"]
        .as_str()
        .ok_or_else(|| anyhow!("no XSTS token"))?;
    let uhs = xsts["DisplayClaims"]["xui"][0]["uhs"]
        .as_str()
        .unwrap_or_default();
    let xuid = xsts["DisplayClaims"]["xui"][0]["xid"]
        .as_str()
        .unwrap_or("0")
        .to_string();

    let resp = net::client()
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .header("Accept", "application/json")
        .json(&json!({"identityToken": format!("XBL3.0 x={uhs};{xsts_token}")}))
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if status.as_u16() == 403 || text.contains("app registration") {
        return Err(NotApproved.into());
    }
    if !status.is_success() {
        bail!("Minecraft services refused the login (HTTP {status}): {text}");
    }
    let mc: serde_json::Value = serde_json::from_str(&text)?;
    let access = mc["access_token"]
        .as_str()
        .ok_or_else(|| anyhow!("no Minecraft token"))?
        .to_string();
    let expires_in = mc["expires_in"].as_u64().unwrap_or(86_400);

    let profile: serde_json::Value = net::client()
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&access)
        .send()
        .await?
        .json()
        .await?;
    let id = profile["id"]
        .as_str()
        .ok_or_else(|| anyhow!("This account doesn't own Minecraft Java"))?;
    Ok(Account {
        id: id.to_string(),
        name: profile["name"].as_str().unwrap_or("Player").to_string(),
        kind: "msa".into(),
        access_token: access,
        refresh_token,
        expires_at: now() + expires_in.saturating_sub(300),
        xuid,
    })
}

/// Returns a usable account, refreshing the Minecraft token if it expired.
pub async fn ready(client_id: &str, acc: Account) -> Result<Account> {
    if acc.kind != "msa" {
        bail!("Sign in with Microsoft to play");
    }
    if now() < acc.expires_at {
        return Ok(acc);
    }
    let body: serde_json::Value = net::client()
        .post(format!("{MS_BASE}/token"))
        .form(&[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", acc.refresh_token.as_str()),
            ("scope", SCOPE),
        ])
        .send()
        .await?
        .json()
        .await?;
    let ms_access = body["access_token"]
        .as_str()
        .ok_or_else(|| anyhow!("Your Microsoft sign-in expired, sign in again"))?;
    let refresh = body["refresh_token"]
        .as_str()
        .unwrap_or(&acc.refresh_token)
        .to_string();
    let fresh = minecraft_login(ms_access, refresh).await?;
    upsert(fresh.clone())?;
    Ok(fresh)
}

fn allowlist_of(s: &Store) -> Allowlist {
    let mut a = Allowlist {
        state: "unknown",
        since: 0,
        checked_at: 0,
        name: None,
        error: None,
    };
    if !s.accounts.is_empty() {
        a.state = "signed_in";
    } else if let Some(p) = &s.pending {
        a.since = p.since;
        a.checked_at = p.checked_at;
        a.error = (!p.error.is_empty()).then(|| p.error.clone());
        match &p.approved {
            Some(acc) => {
                a.state = "approved";
                a.name = Some(acc.name.clone());
            }
            None => a.state = "waiting",
        }
    }
    a
}

/// The last known allowlist state, without going online.
pub fn allowlist_status() -> Allowlist {
    allowlist_of(&load())
}

/// Retries the saved sign-in against Minecraft services (at most hourly unless
/// `force`). Once Mojang accepts it, the account waits until you sign in.
pub async fn check_allowlist(client_id: &str, force: bool) -> Result<Allowlist> {
    let mut s = load();
    if !s.accounts.is_empty() && s.pending.take().is_some() {
        store(&s)?;
    }
    let Some(mut p) = s.pending.clone() else {
        return Ok(allowlist_of(&s));
    };
    if p.approved.is_some() || (!force && now().saturating_sub(p.checked_at) < 3600) {
        return Ok(allowlist_of(&s));
    }
    p.checked_at = now();
    p.error.clear();
    let body: serde_json::Value = net::client()
        .post(format!("{MS_BASE}/token"))
        .form(&[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", p.refresh_token.as_str()),
            ("scope", SCOPE),
        ])
        .send()
        .await?
        .json()
        .await?;
    match body["access_token"].as_str() {
        None if body["error"] == "invalid_grant" => {
            // The saved sign-in can't be used any more: forget it.
            s.pending = None;
            store(&s)?;
            let mut a = allowlist_of(&s);
            a.error = Some(
                "Your saved Microsoft sign-in expired. Sign in again so Gravity can keep checking."
                    .into(),
            );
            return Ok(a);
        }
        None => {
            p.error = format!(
                "Couldn't check: {}",
                body["error_description"]
                    .as_str()
                    .unwrap_or("Microsoft didn't answer")
            );
        }
        Some(ms_access) => {
            if let Some(r) = body["refresh_token"].as_str() {
                p.refresh_token = r.to_string();
            }
            match minecraft_login(ms_access, p.refresh_token.clone()).await {
                Ok(acc) => p.approved = Some(acc),
                Err(e) if e.downcast_ref::<NotApproved>().is_some() => {}
                Err(e) => p.error = e.to_string(),
            }
        }
    }
    // Re-read in case you signed in while this was running.
    let mut s = load();
    if s.accounts.is_empty() {
        s.pending = Some(p);
        store(&s)?;
    }
    Ok(allowlist_of(&s))
}

/// Signs in with the account Mojang accepted during a background check.
pub fn finish_approved() -> Result<AccountInfo> {
    let acc = load()
        .pending
        .and_then(|p| p.approved)
        .ok_or_else(|| anyhow!("Nothing to finish: sign in with Microsoft instead"))?;
    upsert(acc.clone())?;
    Ok(AccountInfo {
        id: acc.id,
        name: acc.name,
        kind: acc.kind,
        active: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn acc(name: &str) -> Account {
        Account {
            id: "id".into(),
            name: name.into(),
            kind: "msa".into(),
            access_token: "secret".into(),
            refresh_token: "secret".into(),
            expires_at: 0,
            xuid: String::new(),
        }
    }
    #[test]
    fn allowlist_states() {
        let mut s = Store::default();
        assert_eq!(allowlist_of(&s).state, "unknown");
        s.pending = Some(Pending {
            refresh_token: "r".into(),
            since: 1,
            checked_at: 2,
            ..Default::default()
        });
        assert_eq!(allowlist_of(&s).state, "waiting");
        s.pending.as_mut().unwrap().approved = Some(acc("Steve"));
        let a = allowlist_of(&s);
        assert_eq!((a.state, a.name.as_deref()), ("approved", Some("Steve")));
        // Never leaks tokens to the UI.
        assert!(!serde_json::to_string(&a).unwrap().contains("secret"));
        s.accounts.push(acc("Steve"));
        assert_eq!(allowlist_of(&s).state, "signed_in");
        // Old accounts.json files (no "pending") still load.
        let old: Store = serde_json::from_str(r#"{"active":null,"accounts":[]}"#).unwrap();
        assert!(old.pending.is_none());
    }
}
