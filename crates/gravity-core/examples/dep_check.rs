//! A leftover wrong-loader copy of a dependency mustn't stop Gravity installing
//! the right one. `GRAVITY_HOME=... cargo run -p gravity-core --example dep_check -- <neoforge mezz_config jar>`
use gravity_core::{install::Loader, modrinth, profiles};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let jar = std::env::args()
        .nth(1)
        .expect("path to the NeoForge mezz_config jar");
    let name = format!("Dep check {}", profiles::now());
    let p = profiles::create(&name, "26.4", Loader::Fabric)?;
    let mods = profiles::mods_dir(&p.id);
    std::fs::create_dir_all(&mods)?;
    std::fs::copy(
        &jar,
        mods.join(std::path::Path::new(&jar).file_name().unwrap()),
    )?;
    let added = modrinth::install(&p, "jei").await?;
    println!("added: {added:?}");
    anyhow::ensure!(
        added
            .iter()
            .any(|f| f.contains("mezz_config") && f.contains("fabric")),
        "Fabric mezz_config wasn't added"
    );
    println!("ok");
    Ok(())
}
