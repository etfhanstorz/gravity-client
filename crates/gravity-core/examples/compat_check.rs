//! Copies a mods folder into a new test profile and runs the compatibility check
//! (with `fix`, every fix it offers; with `auto`, the automatic updater) on the copy.
//! `GRAVITY_HOME=... cargo run -p gravity-core --example compat_check -- <mods dir> <game version> [fix|auto] [drop=<file>...]`
use gravity_core::{compat, install::Loader, profiles};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let src = std::path::PathBuf::from(&args[0]);
    let gv = args.get(1).cloned().unwrap_or("26.4".into());
    let fix = args.iter().any(|a| a == "fix");
    let auto = args.iter().any(|a| a == "auto");
    let drop: Vec<&str> = args
        .iter()
        .filter_map(|a| a.strip_prefix("drop="))
        .collect();

    let p = profiles::create(&format!("Compat {}", profiles::now()), &gv, Loader::Fabric)?;
    let mods = profiles::mods_dir(&p.id);
    std::fs::create_dir_all(&mods)?;
    for e in std::fs::read_dir(&src)?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if e.path().is_file() && n.contains(".jar") && !drop.contains(&n.as_str()) {
            std::fs::copy(e.path(), mods.join(&n))?;
        }
    }
    println!("profile {}", p.id);
    let t = std::time::Instant::now();
    let issues = compat::check(&p);
    println!("check took {:?}", t.elapsed());
    for i in &issues {
        println!(
            "  [{}] {}: {}  -> {:?}",
            i.severity, i.kind, i.message, i.fix_label
        );
    }
    if fix {
        let fixes: Vec<compat::Fix> = issues.iter().filter_map(|i| i.fix.clone()).collect();
        let r = compat::fix(&p, &fixes).await;
        println!("done: {:#?}\nfailed: {:#?}", r.done, r.failed);
        for i in &r.issues {
            println!("  left [{}] {}: {}", i.severity, i.kind, i.message);
        }
    }
    if auto {
        let t = std::time::Instant::now();
        let r = compat::auto(&p, true).await;
        println!(
            "auto took {:?}\nupdated: {:#?}\nfixed: {:#?}\nfailed: {:#?}",
            t.elapsed(),
            r.updated,
            r.fixed,
            r.failed
        );
        for i in &r.issues {
            println!("  left [{}] {}: {}", i.severity, i.kind, i.message);
        }
        let again = compat::auto(&p, false).await;
        println!("second run within the hour skipped: {}", again.skipped);
    }
    Ok(())
}
