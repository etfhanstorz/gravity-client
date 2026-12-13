#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(feature = "personal", feature = "public"))]
compile_error!("Build one edition: personal (default) or public (--no-default-features --features public).");
#[cfg(not(any(feature = "personal", feature = "public")))]
compile_error!("Pick an edition: --features personal or --features public.");

#[cfg(feature = "personal")]
#[allow(dead_code)]
mod fingerprint;
#[cfg(feature = "personal")]
mod updater;
#[cfg(feature = "public")]
#[path = "updater_github.rs"]
mod updater;
mod window;

use gravity_core::launch::{QuickPlay, SessionTracker};
use gravity_core::settings::Settings;
#[cfg(feature = "personal")]
use gravity_core::curseforge;
use gravity_core::{
    Progress, ProgressFn, auth, compat, install, launch, lunar, modrinth, mods, profiles, settings,
    versions,
};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

type Res<T> = Result<T, String>;

/// Which build this is: "personal" (every feature, updates from the source
/// folder) or "public" (the GitHub release).
const EDITION: &str = if cfg!(feature = "public") {
    "public"
} else {
    "personal"
};
const PERSONAL: bool = cfg!(feature = "personal");

/// The Azure app (client) ID for Microsoft sign-in. The public build has it
/// built in (GRAVITY_MS_CLIENT_ID when it was built); otherwise it's the one
/// in Settings.
fn ms_client_id(cfg: &Settings) -> String {
    match option_env!("GRAVITY_MS_CLIENT_ID") {
        Some(id) if !PERSONAL && !id.trim().is_empty() => id.trim().to_string(),
        _ => cfg.ms_client_id.clone(),
    }
}

#[derive(Serialize)]
struct AppInfo {
    edition: &'static str,
    version: &'static str,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        edition: EDITION,
        version: env!("CARGO_PKG_VERSION"),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}
fn errx(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Clone)]
struct Running {
    profile_id: String,
    pid: u32,
    launched_mods: Vec<String>,
    restart: bool,
}

#[derive(Default)]
struct AppState {
    running: Arc<Mutex<Option<Running>>>,
    #[cfg(feature = "personal")]
    stream: tokio::sync::Mutex<Option<gravity_stream::StreamHandle>>,
    #[cfg(feature = "personal")]
    stream_url: Mutex<Option<String>>,
    launching: Mutex<bool>,
}

fn progress_fn(app: &AppHandle) -> ProgressFn {
    let app = app.clone();
    Arc::new(move |p: Progress| {
        let _ = app.emit("progress", p);
    })
}

// ---------- settings ----------

#[tauri::command]
fn get_settings() -> Settings {
    let mut s = settings::load();
    // The AI token stays on the Rust side.
    s.ai.has_token = !s.ai.token.trim().is_empty();
    s.ai.token.clear();
    s.has_curseforge_key = !s.curseforge_key.trim().is_empty();
    s.curseforge_key.clear();
    s
}

#[tauri::command]
fn save_settings(mut value: Settings) -> Res<()> {
    // The UI never has the token, so keep the saved one.
    let saved = settings::load();
    value.ai.token = saved.ai.token;
    value.curseforge_key = saved.curseforge_key;
    settings::save(&value).map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
fn set_curseforge_key(key: String) -> Res<()> {
    let mut s = settings::load();
    s.curseforge_key = key.trim().to_string();
    settings::save(&s).map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
fn set_ai_token(token: String) -> Res<()> {
    let mut s = settings::load();
    s.ai.token = token.trim().to_string();
    settings::save(&s).map_err(errx)
}

// ---------- AI + news ----------

#[tauri::command]
async fn news_list() -> Res<Vec<gravity_core::news::NewsItem>> {
    gravity_core::news::list().await.map_err(errx)
}

#[tauri::command]
async fn news_notes(id: String) -> Res<String> {
    let items = gravity_core::news::list().await.map_err(errx)?;
    let item = items
        .iter()
        .find(|i| i.id == id)
        .ok_or("That news item is gone")?;
    gravity_core::news::patch_notes_text(item, 200_000)
        .await
        .ok_or_else(|| "Couldn't load the patch notes".into())
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn ai_ask(
    question: String,
    history: Vec<gravity_core::ai::Turn>,
    profile_id: Option<String>,
    with_log: Option<bool>,
) -> Res<gravity_core::ai::Answer> {
    let cfg = settings::load().ai;
    let t0 = std::time::Instant::now();
    eprintln!(
        "[ai] asking {} (model {}, token {})",
        cfg.url,
        cfg.model,
        if cfg.token.trim().is_empty() {
            "missing"
        } else {
            "set"
        }
    );
    let r = gravity_core::ai::ask(
        &cfg,
        &question,
        &history,
        profile_id.as_deref(),
        with_log.unwrap_or(false),
    )
    .await;
    match &r {
        Ok(a) => eprintln!(
            "[ai] answered in {:.1}s ({} chars)",
            t0.elapsed().as_secs_f32(),
            a.text.len()
        ),
        Err(e) => eprintln!(
            "[ai] failed after {:.1}s: {e:#}",
            t0.elapsed().as_secs_f32()
        ),
    }
    r.map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn ai_models() -> Res<Vec<String>> {
    gravity_core::ai::models(&settings::load().ai)
        .await
        .map_err(errx)
}

// ---------- versions & profiles ----------

#[tauri::command]
async fn list_versions(snapshots: bool) -> Res<Vec<versions::ManifestEntry>> {
    versions::supported(snapshots).await.map_err(errx)
}

#[tauri::command]
async fn vanilla_versions(snapshots: Option<bool>) -> Res<Vec<versions::VanillaVersion>> {
    versions::vanilla(snapshots.unwrap_or(false))
        .await
        .map_err(errx)
}

/// Plays plain Minecraft with Gravity's own launcher (never through Lunar), in a
/// "Vanilla <version>" profile with its own worlds. Needs a signed-in account.
#[tauri::command]
async fn vanilla_play(app: AppHandle, version: String) -> Res<String> {
    if auth::active().is_none() {
        return Err(
            "Vanilla needs a Microsoft sign-in, which works once Mojang approves Gravity".into(),
        );
    }
    let list = versions::vanilla(true).await.map_err(errx)?;
    let v = list
        .iter()
        .find(|v| v.id == version)
        .ok_or("That version isn't on the Vanilla list")?;
    if !v.playable {
        return Err(v.note.clone().unwrap_or_default());
    }
    let name = format!("Vanilla {version}");
    let p = match profiles::list()
        .map_err(errx)?
        .into_iter()
        .find(|p| p.name == name && p.loader == install::Loader::Vanilla)
    {
        Some(p) => p,
        None => profiles::create(&name, &version, install::Loader::Vanilla).map_err(errx)?,
    };
    do_launch(app, p.id.clone(), None).await?;
    Ok(p.id)
}

#[tauri::command]
fn list_profiles() -> Res<Vec<profiles::Profile>> {
    profiles::list().map_err(errx)
}

#[tauri::command]
fn create_profile(
    name: String,
    game_version: String,
    loader: install::Loader,
    loader_version: Option<String>,
) -> Res<profiles::Profile> {
    let mut p = profiles::create(&name, &game_version, loader).map_err(errx)?;
    if let Some(v) = loader_version.filter(|v| !v.is_empty()) {
        p.loader_version = Some(v);
        profiles::save(&p).map_err(errx)?;
    }
    Ok(p)
}

/// Builds of a loader for a Minecraft version, newest first, and the default pick.
#[derive(serde::Serialize)]
struct LoaderVersions {
    versions: Vec<String>,
    recommended: Option<String>,
}

#[tauri::command]
async fn loader_versions(game_version: String, loader: install::Loader) -> Res<LoaderVersions> {
    use install::Loader;
    match loader {
        Loader::Forge | Loader::NeoForge => {
            let versions = gravity_core::forge::versions(&game_version, loader)
                .await
                .map_err(errx)?;
            let recommended = gravity_core::forge::latest(&game_version, loader)
                .await
                .ok()
                .flatten();
            Ok(LoaderVersions {
                versions,
                recommended,
            })
        }
        Loader::Fabric => {
            let rec = gravity_core::versions::latest_fabric_loader(&game_version)
                .await
                .map_err(errx)?;
            Ok(LoaderVersions {
                versions: rec.iter().cloned().collect(),
                recommended: rec,
            })
        }
        Loader::Vanilla => Ok(LoaderVersions {
            versions: vec![],
            recommended: None,
        }),
    }
}

#[tauri::command]
fn update_profile(profile: profiles::Profile) -> Res<()> {
    profiles::save(&profile).map_err(errx)
}

#[tauri::command]
fn delete_profile(state: State<'_, AppState>, id: String) -> Res<()> {
    if state
        .running
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|r| r.profile_id == id)
    {
        return Err("Close the game first".into());
    }
    profiles::delete(&id).map_err(errx)
}

// ---------- launching ----------

#[derive(Serialize, Clone)]
struct GameStatus {
    running: bool,
    profile_id: Option<String>,
    /// Mods were switched/added/removed since the game started.
    changes_pending: bool,
    launching: bool,
}

#[tauri::command]
fn game_status(state: State<'_, AppState>) -> GameStatus {
    let r = state.running.lock().unwrap().clone();
    let launching = *state.launching.lock().unwrap();
    match r {
        Some(r) => GameStatus {
            changes_pending: mods::enabled_set(&r.profile_id) != r.launched_mods,
            running: true,
            profile_id: Some(r.profile_id),
            launching,
        },
        None => GameStatus {
            running: false,
            profile_id: None,
            changes_pending: false,
            launching,
        },
    }
}

/// Lunar's launcher profiles, plus which one each Gravity profile plays in.
#[derive(serde::Serialize)]
struct LunarLaunchInfo {
    profiles: Vec<lunar::LaunchProfile>,
    /// Gravity profile id -> Lunar profile id it would launch.
    picks: std::collections::HashMap<String, String>,
}

#[tauri::command]
fn lunar_launch_profiles() -> Res<LunarLaunchInfo> {
    let list = lunar::launch_profiles().map_err(errx)?;
    let picks = profiles::list()
        .map_err(errx)?
        .iter()
        .filter_map(|p| {
            Some((
                p.id.clone(),
                lunar::pick_launch_profile(p, &list)?.id.clone(),
            ))
        })
        .collect();
    Ok(LunarLaunchInfo {
        profiles: list,
        picks,
    })
}

/// Returns the Lunar profile's name when the game was started through Lunar.
#[tauri::command]
async fn launch_game(
    app: AppHandle,
    profile_id: String,
    quick_play: Option<String>,
) -> Res<Option<String>> {
    if app.state::<AppState>().running.lock().unwrap().is_some() {
        return Err("Minecraft is already running".into());
    }
    auto_mods_before_launch(&app, &profile_id).await;
    if PERSONAL && settings::load().play_with_lunar {
        let p = profiles::get(&profile_id).map_err(errx)?;
        let server = quick_play
            .as_deref()
            .and_then(|q| q.strip_prefix("server:"));
        return lunar::play_through_lunar(&p, server)
            .map(Some)
            .map_err(errx);
    }
    let qp = quick_play.and_then(|q| {
        if let Some(w) = q.strip_prefix("world:") {
            Some(QuickPlay::World(w.to_string()))
        } else {
            q.strip_prefix("server:")
                .map(|s| QuickPlay::Server(s.to_string()))
        }
    });
    do_launch(app, profile_id, qp).await.map(|_| None)
}

type BoxFut = std::pin::Pin<Box<dyn std::future::Future<Output = Res<()>> + Send>>;

// Boxed with a named type: launching can re-launch (restart with changes).
fn do_launch(app: AppHandle, profile_id: String, quick_play: Option<QuickPlay>) -> BoxFut {
    Box::pin(async move {
        let state = app.state::<AppState>();
        {
            if state.running.lock().unwrap().is_some() {
                return Err("Minecraft is already running".into());
            }
            let mut l = state.launching.lock().unwrap();
            if *l {
                return Err("Already launching".into());
            }
            *l = true;
        }
        let result = launch_inner(&app, &profile_id, quick_play).await;
        *app.state::<AppState>().launching.lock().unwrap() = false;
        let _ = app.emit("game-changed", ());
        result
    })
}

async fn launch_inner(app: &AppHandle, profile_id: &str, quick_play: Option<QuickPlay>) -> Res<()> {
    let state = app.state::<AppState>();
    let cfg = settings::load();
    let mut profile = profiles::get(profile_id).map_err(errx)?;
    let account = auth::active().ok_or("Sign in with Microsoft first (Accounts page)")?;
    let account = auth::ready(&ms_client_id(&cfg), account)
        .await
        .map_err(errx)?;
    mods::apply_pending(profile_id).map_err(errx)?;

    let progress = progress_fn(app);
    let installed = install::install(
        &profile.game_version,
        profile.loader,
        profile.loader_version.as_deref(),
        &progress,
    )
    .await
    .map_err(errx)?;
    // Pin the loader build on first launch so updates never surprise you.
    if profile.loader_version.is_none() {
        profile.loader_version = installed.loader_version.clone();
    }
    profile.last_played = Some(profiles::now());
    profiles::save(&profile).map_err(errx)?;

    let req = launch::LaunchRequest {
        profile: &profile,
        installed: &installed,
        account: &account,
        memory_mb: profile.memory_mb.unwrap_or(cfg.memory_mb),
        jvm_args: profile.jvm_args.as_deref().unwrap_or(&cfg.jvm_args),
        quick_play,
    };
    let mut child = launch::command(&req)
        .map_err(errx)?
        .spawn()
        .map_err(|e| format!("Couldn't start Java: {e}"))?;
    let pid = child.id().unwrap_or(0);
    let started = profiles::now();
    *state.running.lock().unwrap() = Some(Running {
        profile_id: profile.id.clone(),
        pid,
        launched_mods: mods::enabled_set(&profile.id),
        restart: false,
    });
    let _ = app.emit("game-changed", ());
    if cfg.after_launch == "minimize" {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.minimize();
        }
    }

    // Follow the game's output, then tidy up when it exits.
    let app2 = app.clone();
    let id = profile.id.clone();
    tokio::spawn(async move {
        let tracker = Arc::new(Mutex::new(SessionTracker::default()));
        let mk = |stream: &'static str| {
            let app = app2.clone();
            let tracker = tracker.clone();
            move |line: String| {
                tracker.lock().unwrap().observe(&line);
                let _ = app.emit(
                    "game-log",
                    serde_json::json!({"stream": stream, "line": line}),
                );
            }
        };
        let out = child.stdout.take().unwrap();
        let errs = child.stderr.take().unwrap();
        tokio::join!(
            launch::read_lines(out, mk("out")),
            launch::read_lines(errs, mk("err"))
        );
        let code = child.wait().await.ok().and_then(|s| s.code());

        let state = app2.state::<AppState>();
        let was = state.running.lock().unwrap().take();
        let _ = mods::apply_pending(&id);
        let t = tracker.lock().unwrap().clone();
        if let Ok(mut p) = profiles::get(&id) {
            let game_dir = profiles::game_dir(&id);
            match (&t.server, t.in_world) {
                (Some(s), false) => {
                    p.last_server = Some(s.clone());
                    p.last_world = None;
                }
                (_, true) => {
                    p.last_world = launch::latest_world(&game_dir, started.saturating_sub(5));
                    p.last_server = None;
                }
                _ => {}
            }
            let _ = profiles::save(&p);
        }
        let _ = app2.emit("game-exit", serde_json::json!({"code": code}));
        let _ = app2.emit("game-changed", ());

        if let Some(r) = was.filter(|r| r.restart) {
            let qp = profiles::get(&r.profile_id).ok().and_then(|p| {
                p.last_server
                    .map(QuickPlay::Server)
                    .or(p.last_world.map(QuickPlay::World))
            });
            if let Err(e) = do_launch(app2.clone(), r.profile_id, qp).await {
                let _ = app2.emit("launch-error", e);
            }
        }
    });
    Ok(())
}

fn game_window(state: &AppState) -> Option<isize> {
    let pid = state.running.lock().unwrap().as_ref()?.pid;
    window::find_window_for_pid(pid)
}

/// Saves and closes the game (like clicking X), applies mod changes, reopens
/// it and rejoins the same world or server.
#[tauri::command]
fn restart_with_changes(state: State<'_, AppState>) -> Res<()> {
    let hwnd = game_window(&state).ok_or("Minecraft isn't running")?;
    if let Some(r) = state.running.lock().unwrap().as_mut() {
        r.restart = true;
    }
    window::request_close(hwnd);
    Ok(())
}

#[tauri::command]
fn stop_game(state: State<'_, AppState>, force: bool) -> Res<()> {
    let pid = state
        .running
        .lock()
        .unwrap()
        .as_ref()
        .map(|r| r.pid)
        .ok_or("Minecraft isn't running")?;
    if force {
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .spawn()
            .map_err(err)?;
    } else if let Some(h) = game_window(&state) {
        window::request_close(h);
    }
    Ok(())
}

// ---------- mods ----------

#[tauri::command]
async fn list_mods(profile_id: String) -> Res<Vec<mods::ModInfo>> {
    tokio::task::spawn_blocking(move || mods::list(&profile_id))
        .await
        .map_err(err)?
        .map_err(errx)
}

#[tauri::command]
fn set_mod_enabled(profile_id: String, file: String, enabled: bool) -> Res<mods::Change> {
    mods::set_enabled(&profile_id, &file, enabled).map_err(errx)
}

#[tauri::command]
fn remove_mod(profile_id: String, file: String) -> Res<mods::Change> {
    mods::remove(&profile_id, &file).map_err(errx)
}

#[tauri::command]
async fn modrinth_search(
    profile_id: String,
    query: String,
    offset: u64,
    category: Option<String>,
    sort: Option<String>,
    kind: Option<modrinth::Kind>,
) -> Res<modrinth::SearchResult> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    modrinth::search_kind(
        &query,
        &p,
        offset,
        category.as_deref(),
        sort.as_deref().unwrap_or(""),
        kind.unwrap_or_default(),
    )
    .await
    .map_err(errx)
}

#[tauri::command]
async fn modrinth_project(id: String) -> Res<modrinth::Project> {
    modrinth::project(&id).await.map_err(errx)
}

#[tauri::command]
async fn modrinth_installed(
    profile_id: String,
    kind: Option<modrinth::Kind>,
    world: Option<String>,
) -> Res<Vec<String>> {
    modrinth::installed_kind(&profile_id, kind.unwrap_or_default(), world.as_deref())
        .await
        .map_err(errx)
}

#[tauri::command]
async fn modrinth_install_kind(
    profile_id: String,
    project_id: String,
    kind: modrinth::Kind,
    world: Option<String>,
) -> Res<modrinth::Installed> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    modrinth::install_kind(&p, &project_id, kind, world.as_deref())
        .await
        .map_err(errx)
}

#[tauri::command]
fn profile_worlds(profile_id: String) -> Vec<String> {
    modrinth::worlds(&profile_id)
}

#[tauri::command]
async fn modrinth_install(profile_id: String, project_id: String) -> Res<Vec<String>> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    modrinth::install(&p, &project_id).await.map_err(errx)
}

#[tauri::command]
async fn check_updates(profile_id: String) -> Res<Vec<modrinth::Update>> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    modrinth::check_updates(&p).await.map_err(errx)
}

#[tauri::command]
async fn apply_updates(profile_id: String, updates: Vec<modrinth::Update>) -> Res<usize> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    let mut n = 0;
    for u in updates {
        modrinth::apply_update(&p, &u).await.map_err(errx)?;
        n += 1;
    }
    Ok(n)
}

#[tauri::command]
async fn mod_issues(profile_id: String) -> Res<Vec<compat::Issue>> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    tokio::task::spawn_blocking(move || compat::check(&p))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn fix_mods(profile_id: String, fixes: Vec<compat::Fix>) -> Res<compat::FixReport> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    Ok(compat::fix(&p, &fixes).await)
}

#[tauri::command]
async fn auto_update_mods(profile_id: String, force: Option<bool>) -> Res<compat::AutoReport> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    Ok(compat::auto(&p, force.unwrap_or(false)).await)
}

/// Before Play: update mods and fix what can be fixed, if that's switched on.
/// Never holds the launch up for long, and never stops it.
async fn auto_mods_before_launch(app: &AppHandle, profile_id: &str) {
    if !settings::load().auto_update_mods {
        return;
    }
    let Ok(p) = profiles::get(profile_id) else {
        return;
    };
    if p.loader == install::Loader::Vanilla {
        return;
    }
    let _ = app.emit(
        "progress",
        Progress {
            task: "mods".into(),
            message: "Checking mods for updates".into(),
            done: 0,
            total: 0,
        },
    );
    let report =
        tokio::time::timeout(std::time::Duration::from_secs(45), compat::auto(&p, false)).await;
    if let Ok(r) = report {
        let _ = app.emit("mods-auto", &r);
    }
    let _ = app.emit("game-changed", ());
}

// ---------- Gravity's own updates ----------

#[cfg(feature = "personal")]
#[tauri::command]
async fn app_update_status() -> Res<updater::Status> {
    tokio::task::spawn_blocking(updater::status)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(feature = "personal")]
#[tauri::command]
fn app_update_start(state: State<'_, AppState>) -> Res<()> {
    if state.running.lock().unwrap().is_some() {
        return Err("Minecraft is running: update Gravity after you close it".into());
    }
    updater::start()
}

#[cfg(feature = "public")]
#[tauri::command]
async fn app_update_status(app: AppHandle) -> Res<updater::Status> {
    Ok(updater::status(&app).await)
}

#[cfg(feature = "public")]
#[tauri::command]
async fn app_update_start(app: AppHandle) -> Res<()> {
    if app.state::<AppState>().running.lock().unwrap().is_some() {
        return Err("Minecraft is running: update Gravity after you close it".into());
    }
    updater::start(app.clone(), progress_fn(&app)).await
}

// ---------- accounts ----------

#[tauri::command]
fn list_accounts() -> Vec<auth::AccountInfo> {
    auth::list()
}

#[tauri::command]
fn set_active_account(id: String) -> Res<()> {
    auth::set_active(&id).map_err(errx)
}

#[tauri::command]
fn remove_account(id: String) -> Res<()> {
    auth::remove(&id).map_err(errx)
}

#[tauri::command]
async fn ms_login_start() -> Res<auth::DeviceCode> {
    let cfg = settings::load();
    let code = auth::start_device_code(&ms_client_id(&cfg))
        .await
        .map_err(errx)?;
    open_target(&code.verification_uri);
    Ok(code)
}

#[tauri::command]
async fn ms_login_finish(code: auth::DeviceCode) -> Res<auth::AccountInfo> {
    let cfg = settings::load();
    auth::finish_device_code(&ms_client_id(&cfg), &code)
        .await
        .map_err(errx)
}

#[tauri::command]
fn allowlist_status() -> auth::Allowlist {
    auth::allowlist_status()
}

#[tauri::command]
async fn allowlist_check(force: Option<bool>) -> Res<auth::Allowlist> {
    let cfg = settings::load();
    auth::check_allowlist(&ms_client_id(&cfg), force.unwrap_or(false))
        .await
        .map_err(errx)
}

#[tauri::command]
fn allowlist_finish() -> Res<auth::AccountInfo> {
    auth::finish_approved().map_err(errx)
}

// ---------- Lunar ----------

#[tauri::command]
async fn lunar_scan() -> Res<Vec<lunar::LunarProfile>> {
    tokio::task::spawn_blocking(lunar::scan)
        .await
        .map_err(err)?
        .map_err(errx)
}

#[tauri::command]
async fn lunar_import(
    app: AppHandle,
    path: String,
    game_version: String,
) -> Res<profiles::Profile> {
    let progress = progress_fn(&app);
    let p2 = progress.clone();
    let profile = tokio::task::spawn_blocking(move || lunar::import(&path, &game_version, PERSONAL, &p2))
        .await
        .map_err(err)?
        .map_err(errx)?;
    if profile.loader == install::Loader::Fabric && lunar::needs_fabric_api(&profile.id) {
        gravity_core::report(
            &progress,
            "lunar",
            "Adding Fabric API (Lunar ships its own)",
            0,
            1,
        );
        if let Err(e) = modrinth::install(&profile, lunar::FABRIC_API).await {
            let _ = app.emit(
                "launch-error",
                format!("Imported, but couldn't add Fabric API: {e:#}"),
            );
        }
    }
    gravity_core::report(&progress, "lunar", "Imported", 1, 1);
    Ok(profile)
}

// ---------- modpacks ----------

#[tauri::command]
async fn modpack_picks(fresh: bool) -> Res<gravity_core::modpacks::Recommendations> {
    gravity_core::modpacks::recommend(fresh).await.map_err(errx)
}

#[tauri::command]
async fn modpack_search(
    query: String,
    offset: u64,
    category: Option<String>,
    sort: String,
) -> Res<modrinth::SearchResult> {
    gravity_core::modpacks::search(&query, offset, category.as_deref(), &sort)
        .await
        .map_err(errx)
}

#[tauri::command]
async fn modpack_install(
    app: AppHandle,
    project_id: String,
    title: String,
) -> Res<profiles::Profile> {
    let progress = progress_fn(&app);
    gravity_core::modpacks::install(&project_id, &title, &progress)
        .await
        .map_err(errx)
}

// ---------- CurseForge ----------

#[cfg(feature = "personal")]
fn cf_id(id: &str) -> Res<u64> {
    id.trim_start_matches("cf:")
        .parse()
        .map_err(|_| "That isn't a CurseForge project".to_string())
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn curseforge_search(
    profile_id: Option<String>,
    query: String,
    offset: u64,
    sort: Option<String>,
    kind: String,
) -> Res<modrinth::SearchResult> {
    let p = match profile_id {
        Some(id) => Some(profiles::get(&id).map_err(errx)?),
        None => None,
    };
    curseforge::search(
        &query,
        p.as_ref(),
        offset,
        sort.as_deref().unwrap_or(""),
        &kind,
    )
    .await
    .map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn curseforge_project(id: String) -> Res<modrinth::Project> {
    curseforge::project(cf_id(&id)?).await.map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
fn curseforge_installed(
    profile_id: String,
    kind: modrinth::Kind,
    world: Option<String>,
) -> Res<Vec<String>> {
    curseforge::installed(&profile_id, kind, world.as_deref()).map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn curseforge_install(
    profile_id: String,
    project_id: String,
    kind: modrinth::Kind,
    world: Option<String>,
) -> Res<modrinth::Installed> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    curseforge::install(&p, cf_id(&project_id)?, kind, world.as_deref())
        .await
        .map_err(errx)
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn curseforge_modpack_install(
    app: AppHandle,
    project_id: String,
    title: String,
) -> Res<curseforge::ModpackInstalled> {
    let progress = progress_fn(&app);
    curseforge::install_modpack(cf_id(&project_id)?, &title, &progress)
        .await
        .map_err(errx)
}

// ---------- Lunar mod sync ----------

#[cfg(feature = "personal")]
#[derive(Serialize)]
struct SyncResult {
    status: gravity_core::lunar_sync::Status,
    added: Vec<String>,
}

#[cfg(feature = "personal")]
#[tauri::command]
fn lunar_sync_status(profile_id: String) -> Res<gravity_core::lunar_sync::Status> {
    let p = profiles::get(&profile_id).map_err(errx)?;
    Ok(gravity_core::lunar_sync::status(&p))
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn set_lunar_sync(app: AppHandle, profile_id: String, on: bool) -> Res<SyncResult> {
    use gravity_core::lunar_sync;
    let mut p = profiles::get(&profile_id).map_err(errx)?;
    let (p, added) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let added = if on {
            lunar_sync::link(&mut p)?
        } else {
            lunar_sync::unlink(&mut p)?;
            Vec::new()
        };
        Ok((p, added))
    })
    .await
    .map_err(err)?
    .map_err(errx)?;
    // Synced Fabric profiles need Fabric API beside Lunar's folder for
    // Gravity's own launches.
    if on && p.loader == install::Loader::Fabric && lunar::needs_fabric_api(&p.id) {
        if let Err(e) = modrinth::install(&p, lunar::FABRIC_API).await {
            let _ = app.emit(
                "launch-error",
                format!("Synced, but couldn't add Fabric API: {e:#}"),
            );
        }
    }
    Ok(SyncResult {
        status: lunar_sync::status(&p),
        added,
    })
}

#[cfg(feature = "personal")]
/// Links Lunar imports made before sync existed. Returns one line per profile.
#[tauri::command]
async fn lunar_sync_all() -> Res<Vec<String>> {
    let r = tokio::task::spawn_blocking(gravity_core::lunar_sync::sync_all)
        .await
        .map_err(err)?;
    Ok(r.into_iter()
        .map(|(name, res)| match res {
            Ok(a) if a.is_empty() => format!("{name}: mods now synced with Lunar"),
            Ok(a) => format!(
                "{name}: mods now synced with Lunar ({} added to Lunar)",
                a.len()
            ),
            Err(e) => format!("{name}: couldn't sync with Lunar: {e:#}"),
        })
        .collect())
}

// ---------- remote play ----------

#[cfg(feature = "personal")]
#[derive(Serialize)]
struct StreamStatus {
    running: bool,
    url: Option<String>,
    local_url: Option<String>,
    viewers: usize,
    pin: String,
    note: Option<String>,
}

#[cfg(feature = "personal")]
fn stream_config(cfg: &Settings) -> gravity_stream::StreamConfig {
    gravity_stream::StreamConfig {
        local_port: cfg.stream.port,
        https_port: cfg.stream.https_port,
        pin: cfg.stream.pin.clone(),
        encode: gravity_stream::EncodeSettings {
            fps: cfg.stream.fps,
            bitrate_kbps: cfg.stream.bitrate_kbps,
            max_height: cfg.stream.max_height,
        },
    }
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn stream_start(app: AppHandle) -> Res<StreamStatus> {
    let state = app.state::<AppState>();
    let cfg = settings::load();
    let sc = stream_config(&cfg);
    let mut guard = state.stream.lock().await;
    if guard.is_none() {
        let running = state.running.clone();
        let target: gravity_stream::TargetFn = Arc::new(move || {
            let pid = running.lock().unwrap().as_ref()?.pid;
            window::find_window_for_pid(pid)
        });
        *guard = Some(
            gravity_stream::start(sc.clone(), target)
                .await
                .map_err(errx)?,
        );
    }
    let handle = guard.as_ref().unwrap();
    let local = handle.local_url.clone();
    let viewers = (handle.viewers)();
    drop(guard);
    let (url, note) =
        match tokio::task::spawn_blocking(move || gravity_stream::tailscale_publish(&sc))
            .await
            .map_err(err)?
        {
            Ok(u) => (Some(u), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
    *state.stream_url.lock().unwrap() = url.clone();
    Ok(StreamStatus {
        running: true,
        url,
        local_url: Some(local),
        viewers,
        pin: cfg.stream.pin,
        note,
    })
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn stream_stop(app: AppHandle) -> Res<()> {
    let state = app.state::<AppState>();
    let cfg = settings::load();
    if let Some(h) = state.stream.lock().await.take() {
        h.stop();
    }
    *state.stream_url.lock().unwrap() = None;
    let sc = stream_config(&cfg);
    tokio::task::spawn_blocking(move || gravity_stream::tailscale_unpublish(&sc))
        .await
        .map_err(err)?;
    Ok(())
}

#[cfg(feature = "personal")]
#[tauri::command]
async fn stream_status(app: AppHandle) -> Res<StreamStatus> {
    let state = app.state::<AppState>();
    let cfg = settings::load();
    let guard = state.stream.lock().await;
    Ok(StreamStatus {
        running: guard.is_some(),
        url: state.stream_url.lock().unwrap().clone(),
        local_url: guard.as_ref().map(|h| h.local_url.clone()),
        viewers: guard.as_ref().map(|h| (h.viewers)()).unwrap_or(0),
        pin: cfg.stream.pin,
        note: None,
    })
}

// ---------- misc ----------

fn open_target(target: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(target).spawn();
    }
}

#[tauri::command]
fn open_url(url: String) -> Res<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only web links can be opened".into());
    }
    open_target(&url);
    Ok(())
}

#[tauri::command]
fn open_profile_folder(profile_id: String, sub: Option<String>) -> Res<()> {
    let mut dir = profiles::game_dir(&profile_id);
    if let Some(s) = sub.filter(|s| {
        [
            "mods",
            "resourcepacks",
            "shaderpacks",
            "saves",
            "screenshots",
            "config",
        ]
        .contains(&s.as_str())
    }) {
        dir = dir.join(s);
    }
    std::fs::create_dir_all(&dir).map_err(err)?;
    open_target(&dir.display().to_string());
    Ok(())
}

fn main() {
    let builder = tauri::Builder::default();
    #[cfg(feature = "public")]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_settings,
            save_settings,
            #[cfg(feature = "personal")]
            set_ai_token,
            #[cfg(feature = "personal")]
            set_curseforge_key,
            #[cfg(feature = "personal")]
            curseforge_search,
            #[cfg(feature = "personal")]
            curseforge_project,
            #[cfg(feature = "personal")]
            curseforge_installed,
            #[cfg(feature = "personal")]
            curseforge_install,
            #[cfg(feature = "personal")]
            curseforge_modpack_install,
            news_list,
            news_notes,
            #[cfg(feature = "personal")]
            ai_ask,
            #[cfg(feature = "personal")]
            ai_models,
            list_versions,
            list_profiles,
            create_profile,
            #[cfg(feature = "personal")]
            lunar_sync_status,
            modpack_picks,
            modpack_search,
            modpack_install,
            modrinth_install_kind,
            profile_worlds,
            #[cfg(feature = "personal")]
            set_lunar_sync,
            #[cfg(feature = "personal")]
            lunar_sync_all,
            loader_versions,
            update_profile,
            delete_profile,
            game_status,
            launch_game,
            lunar_launch_profiles,
            restart_with_changes,
            stop_game,
            list_mods,
            set_mod_enabled,
            remove_mod,
            modrinth_search,
            modrinth_project,
            modrinth_installed,
            modrinth_install,
            check_updates,
            apply_updates,
            mod_issues,
            app_update_status,
            app_update_start,
            fix_mods,
            auto_update_mods,
            list_accounts,
            set_active_account,
            remove_account,
            ms_login_start,
            ms_login_finish,
            allowlist_status,
            allowlist_check,
            allowlist_finish,
            vanilla_versions,
            vanilla_play,
            lunar_scan,
            lunar_import,
            #[cfg(feature = "personal")]
            stream_start,
            #[cfg(feature = "personal")]
            stream_stop,
            #[cfg(feature = "personal")]
            stream_status,
            open_url,
            open_profile_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Gravity Client");
}
