//! Tests Lunar mod sync on a fake Lunar profile (never a real one).
//! GRAVITY_HOME=... cargo run -p gravity-core --example lunar_sync_check -- <folder with Fabric jars>
use gravity_core::{install::Loader, lunar_sync as ls, mods, profiles};
use std::path::PathBuf;

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

fn main() -> anyhow::Result<()> {
    let src = PathBuf::from(std::env::args().nth(1).expect("jar folder"));
    let jar = |n: &str| src.join(n);
    let fake = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/test-lunar/profiles/fake-homestead"));
    let _ = std::fs::remove_dir_all(&fake);
    let lunar_mods = fake.join("mods");
    std::fs::create_dir_all(&lunar_mods)?;
    for n in [
        "Chunky-1.3.146.jar",
        "Clumps-fabric-1.20.1-12.0.0.4.jar",
        "modmenu-7.2.2.jar",
    ] {
        std::fs::copy(jar(n), lunar_mods.join(n))?;
    }

    let mut p = profiles::create("sync-test (Lunar)", "1.20.1", Loader::Fabric)?;
    p.imported_from = Some(fake.display().to_string());
    profiles::save(&p)?;
    let gm = profiles::mods_dir(&p.id);
    std::fs::copy(jar("Chunky-1.3.146.jar"), gm.join("Chunky-1.3.146.jar"))?; // same file
    std::fs::copy(jar("modmenu-7.2.2.jar"), gm.join("modmenu-OLD.jar"))?; // same mod id, other name
    std::fs::copy(
        jar("AmbientSounds_FABRIC_v6.3.11_mc1.20.1.jar"),
        gm.join("AmbientSounds_FABRIC_v6.3.11_mc1.20.1.jar"),
    )?; // new
    std::fs::copy(
        jar("fabric-api-0.92.12+1.20.1.jar"),
        gm.join("fabric-api-0.92.12+1.20.1.jar"),
    )?;

    println!("1 status before: {:?}", ls::status(&p));
    let added = ls::link(&mut p)?;
    println!("2 added to Lunar: {added:?}");
    println!("  lunar now: {:?}", names(&lunar_mods));
    println!("  gravity-mods: {:?}", names(&ls::extra_mods_dir(&p.id)));
    println!(
        "  is link: {}, status: {:?}",
        ls::is_link(&gm),
        ls::status(&p)
    );
    println!("  add_mods_arg: {:?}", ls::add_mods_arg(&p));

    std::fs::copy(
        jar("BHMenu-Fabric-1.20.1-2.4.2.jar"),
        gm.join("BHMenu-Fabric-1.20.1-2.4.2.jar"),
    )?;
    mods::set_enabled(&p.id, "Chunky-1.3.146.jar", false)?;
    println!(
        "3 after add+disable in Gravity, Lunar has: {:?}",
        names(&lunar_mods)
    );
    println!(
        "  Mods page sees: {:?}",
        mods::list(&p.id)?
            .iter()
            .map(|m| format!("{}{}", m.name, if m.enabled { "" } else { " (off)" }))
            .collect::<Vec<_>>()
    );

    let again = ls::link(&mut p)?;
    println!("4 link again (no-op): {again:?}");

    ls::unlink(&mut p)?;
    println!(
        "5 unlinked: is link {}, gravity mods {:?}",
        ls::is_link(&gm),
        names(&gm)
    );
    println!("  lunar untouched: {:?}", names(&lunar_mods));

    ls::link(&mut p)?;
    profiles::delete(&p.id)?;
    println!(
        "6 after deleting the profile, Lunar has: {:?}",
        names(&lunar_mods)
    );
    Ok(())
}
