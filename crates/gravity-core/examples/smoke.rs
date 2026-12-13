//! cargo run -p gravity-core --example smoke -- 26.4
use gravity_core::*;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = std::env::args().nth(1).unwrap_or("26.4".into());
    let progress: ProgressFn =
        Arc::new(|p: Progress| eprintln!("[{}] {} ({}/{})", p.task, p.message, p.done, p.total));
    let profile = profiles::list()?
        .into_iter()
        .find(|p| p.name == "smoke")
        .map(Ok)
        .unwrap_or_else(|| profiles::create("smoke", &game, install::Loader::Fabric))?;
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
    let out = child.stdout.take().unwrap();
    let reader = launch::read_lines(out, |l| println!("{l}"));
    tokio::select! {
        _ = reader => {}
        _ = tokio::time::sleep(std::time::Duration::from_secs(90)) => { println!("--- 90s up, stopping"); child.kill().await?; }
    }
    Ok(())
}
