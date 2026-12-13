//! Lists Lunar's launcher profiles and which one each Gravity profile plays in.
//! cargo run -p gravity-core --example lunar_profiles
use gravity_core::{lunar, profiles};

fn main() -> anyhow::Result<()> {
    let list = lunar::launch_profiles()?;
    println!("{} Lunar profiles", list.len());
    for l in list.iter().filter(|l| l.kind == "lunar").take(8) {
        println!(
            "  {:<40} {:<10} {}",
            l.name,
            l.game_version.as_deref().unwrap_or("?"),
            l.id
        );
    }
    for p in profiles::list()? {
        let pick = lunar::pick_launch_profile(&p, &list);
        let url = lunar::launch_url(pick.map(|l| l.id.as_str()), p.last_server.as_deref());
        println!(
            "Gravity {:<24} {:<8} -> {:?}  {url}",
            p.name,
            p.game_version,
            pick.map(|l| &l.name)
        );
    }
    Ok(())
}
