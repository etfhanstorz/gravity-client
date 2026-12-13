//! Installs one of each content type into a throwaway profile.
use gravity_core::{
    install::Loader,
    modrinth::{self, Kind},
    profiles,
};
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let p = profiles::create("content-test", "1.21.1", Loader::Fabric)?;
    let world = profiles::game_dir(&p.id).join("saves").join("Test World");
    std::fs::create_dir_all(&world)?;
    std::fs::write(world.join("level.dat"), b"x")?;
    println!("worlds: {:?}", modrinth::worlds(&p.id));
    for (kind, q) in [
        (Kind::Shader, "complementary"),
        (Kind::Resourcepack, "fresh animations"),
        (Kind::Datapack, "dungeons and taverns"),
    ] {
        let r = modrinth::search_kind(q, &p, 0, None, "relevance", kind).await?;
        let h = &r.hits[0];
        let w = (kind == Kind::Datapack).then_some("Test World");
        let res = modrinth::install_kind(&p, &h.project_id, kind, w).await?;
        let inst = modrinth::installed_kind(&p.id, kind, w).await?;
        println!(
            "{kind:?}: {} ({} hits) -> {:?} added {:?} note {:?} | detected installed: {}",
            h.title,
            r.total_hits,
            res.files,
            res.added,
            res.note,
            inst.contains(&h.project_id)
        );
    }
    let r = gravity_core::modpacks::search("fabulously optimized", 0, None, "relevance").await?;
    let h = &r.hits[0];
    let t0 = std::time::Instant::now();
    let prog: gravity_core::ProgressFn = std::sync::Arc::new(|_| {});
    let pack = gravity_core::modpacks::install(&h.project_id, &h.title, &prog).await?;
    let mods = std::fs::read_dir(profiles::mods_dir(&pack.id))?.count();
    let cfg = profiles::game_dir(&pack.id).join("config").is_dir();
    println!(
        "modpack {} -> profile '{}' {} {:?} {:?}, {mods} mods, config folder: {cfg}, {:.0}s",
        h.title,
        pack.name,
        pack.game_version,
        pack.loader,
        pack.loader_version,
        t0.elapsed().as_secs_f32()
    );
    for f in std::fs::read_dir(profiles::game_dir(&pack.id))? {
        print!("{} ", f?.file_name().to_string_lossy());
    }
    println!();
    Ok(())
}
