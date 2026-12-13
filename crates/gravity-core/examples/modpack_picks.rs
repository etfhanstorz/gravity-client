//! Prints modpack recommendations: cargo run -p gravity-core --example modpack_picks
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let t0 = std::time::Instant::now();
    let t = gravity_core::modpacks::taste().await;
    let mut top: Vec<_> = t.categories.iter().collect();
    top.sort_by(|a, b| b.1.total_cmp(a.1));
    println!(
        "taste ({:.1}s): packs {} mods {} | {:?}",
        t0.elapsed().as_secs_f32(),
        t.packs_seen,
        t.mods_seen,
        top.iter()
            .take(8)
            .map(|(c, w)| format!("{c}:{w:.1}"))
            .collect::<Vec<_>>()
    );
    println!("loaders {:?}", t.loaders);
    let r = gravity_core::modpacks::recommend(true).await?;
    println!("{} ({:.1}s)", r.based_on, t0.elapsed().as_secs_f32());
    for p in r.picks.iter().take(15) {
        println!(
            "{:>3} {:<38} {:<8} {:?} | {}",
            p.score,
            p.hit.title.chars().take(38).collect::<String>(),
            p.game_version.clone().unwrap_or_default(),
            p.loaders,
            p.reason
        );
    }
    Ok(())
}
