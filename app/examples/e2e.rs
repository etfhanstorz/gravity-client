//! End-to-end check: Lunar import -> mods -> Modrinth -> launch -> stream.
//! GRAVITY_HOME=... cargo run -p gravity-client --example e2e -- <lunar-profile> <seconds>
use gravity_core::*;
use std::sync::{Arc, Mutex};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let name = std::env::args().nth(1).unwrap_or("lunar-basic".into());
    let secs: u64 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(120);
    let progress: ProgressFn = Arc::new(|p: Progress| {
        if p.done == p.total || p.done == 0 {
            eprintln!("[{}] {}", p.task, p.message)
        }
    });

    let lp = lunar::scan()?
        .into_iter()
        .find(|p| p.name == name)
        .expect("lunar profile");
    println!(
        "LUNAR {} version={:?} mods={} worlds={}",
        lp.name, lp.game_version, lp.mods, lp.worlds
    );
    let profile = lunar::import(&lp.path, lp.game_version.as_deref().unwrap(), true, &progress)?;
    println!(
        "IMPORTED as {} needs_fabric_api={}",
        profile.id,
        lunar::needs_fabric_api(&profile.id)
    );
    if lunar::needs_fabric_api(&profile.id) {
        println!(
            "ADDED {:?}",
            modrinth::install(&profile, lunar::FABRIC_API).await?
        );
    }

    let list = mods::list(&profile.id)?;
    for m in &list {
        println!(
            "MOD {} | {} | {:?} | enabled={} icon={}",
            m.file,
            m.name,
            m.version,
            m.enabled,
            m.icon.is_some()
        );
    }
    let target = list
        .iter()
        .find(|m| m.name.to_lowercase().contains("mod menu"))
        .or(list.first())
        .unwrap()
        .file
        .clone();
    println!(
        "TOGGLE off {:?}",
        mods::set_enabled(&profile.id, &target, false)?
    );
    let off = mods::list(&profile.id)?
        .into_iter()
        .find(|m| m.file.starts_with(target.trim_end_matches(".jar")))
        .unwrap();
    println!("  now {} enabled={}", off.file, off.enabled);
    println!(
        "TOGGLE on {:?}",
        mods::set_enabled(&profile.id, &off.file, true)?
    );

    let res = modrinth::search("zoom", &profile, 0, None, "").await?;
    println!(
        "SEARCH zoom: {} hits, first={:?}",
        res.total_hits,
        res.hits.first().map(|h| &h.title)
    );
    println!(
        "INSTALLED projects: {}",
        modrinth::installed_projects(&profile.id).await?.len()
    );
    println!(
        "UPDATES: {:?}",
        modrinth::check_updates(&profile)
            .await?
            .iter()
            .map(|u| &u.new_file)
            .collect::<Vec<_>>()
    );

    let installed =
        install::install(&profile.game_version, profile.loader, None, &progress).await?;
    // Launches need a real signed-in Microsoft account (sign in once in the app).
    let account =
        auth::active().ok_or_else(|| anyhow::anyhow!("Sign in with Microsoft in Gravity first"))?;
    let account = auth::ready(&settings::load().ms_client_id, account).await?;
    let req = launch::LaunchRequest {
        profile: &profile,
        installed: &installed,
        account: &account,
        memory_mb: 3072,
        jvm_args: "",
        quick_play: None,
    };
    let mut child = launch::command(&req)?.spawn()?;
    let pid = child.id().unwrap();
    let out = child.stdout.take().unwrap();
    tokio::spawn(launch::read_lines(out, |l| {
        if l.contains("ERROR")
            || l.contains("Loading Minecraft")
            || l.contains("Loading ") && l.contains(" mods")
        {
            println!("GAME {l}")
        }
    }));

    let running = Arc::new(Mutex::new(Some(pid)));
    let r2 = running.clone();
    let target: gravity_stream::TargetFn =
        Arc::new(move || gravity_stream::input::find_window_for_pid((*r2.lock().unwrap())?));
    let cfg = gravity_stream::StreamConfig {
        local_port: 7420,
        https_port: 7443,
        pin: "246810".into(),
        encode: gravity_stream::EncodeSettings {
            fps: 60,
            bitrate_kbps: 10_000,
            max_height: 720,
        },
    };
    let handle = gravity_stream::start(cfg, target.clone()).await?;
    println!("STREAM {} pin 246810", handle.local_url);
    for i in 0..secs {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        if i % 10 == 0 {
            println!(
                "T+{i}s window={:?} viewers={}",
                target(),
                (handle.viewers)()
            );
        }
    }
    if let Some(h) = target() {
        println!("CLOSING via WM_CLOSE");
        gravity_stream::input::request_close(h);
    }
    let status = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait()).await;
    println!("EXIT {:?}", status.map(|s| s.map(|s| s.code())));
    handle.stop();
    Ok(())
}
