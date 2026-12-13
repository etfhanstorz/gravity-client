//! Lists a profile's mods as the Mods page sees them.
//! cargo run -p gravity-core --example mods_list -- <profile name> [jar folder to copy a few from]
fn main() -> anyhow::Result<()> {
    let mut a = std::env::args().skip(1);
    let name = a.next().unwrap_or("smoke".into());
    let p = match gravity_core::profiles::list()?
        .into_iter()
        .find(|p| p.name == name)
    {
        Some(p) => p,
        None => gravity_core::profiles::create(
            &name,
            "1.21.1",
            gravity_core::install::Loader::NeoForge,
        )?,
    };
    if let Some(src) = a.next() {
        let dst = gravity_core::profiles::game_dir(&p.id).join("mods");
        std::fs::create_dir_all(&dst)?;
        for e in std::fs::read_dir(src)?
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".jar"))
            .take(5)
        {
            std::fs::copy(e.path(), dst.join(e.file_name()))?;
        }
    }
    for m in gravity_core::mods::list(&p.id)? {
        println!(
            "{:<28} {:<16} id={:<20} icon={} by {:?} | {}",
            m.name,
            m.version.unwrap_or_default(),
            m.id.unwrap_or_default(),
            m.icon.is_some(),
            m.authors,
            m.description
                .unwrap_or_default()
                .chars()
                .take(50)
                .collect::<String>()
        );
    }
    Ok(())
}
