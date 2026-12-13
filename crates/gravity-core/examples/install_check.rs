//! Installs a version with Fabric (no launch, no account) and checks its Java runs.
//! cargo run -p gravity-core --example install_check -- 1.20.1 neoforge:1.21.1 forge:1.20.1
use gravity_core::*;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let progress: ProgressFn = Arc::new(|p: Progress| {
        if p.done == p.total || p.message.contains(':') {
            eprintln!("[{}] {}", p.task, p.message)
        }
    });
    for arg in std::env::args().skip(1) {
        let (loader, v) = match arg.split_once(':') {
            Some(("forge", v)) => (install::Loader::Forge, v.to_string()),
            Some(("neoforge", v)) => (install::Loader::NeoForge, v.to_string()),
            Some(("vanilla", v)) => (install::Loader::Vanilla, v.to_string()),
            _ => (
                install::Loader::Fabric,
                arg.trim_start_matches("fabric:").to_string(),
            ),
        };
        anyhow::ensure!(is_supported_version(&v), "{v} isn't supported");
        let t = std::time::Instant::now();
        let i = install::install(&v, loader, None, &progress).await?;
        println!(
            "{arg}: loader {:?}, {:.0}s",
            i.loader_version,
            t.elapsed().as_secs_f32()
        );
        let missing = i.classpath.iter().filter(|p| !p.exists()).count();
        let out = std::process::Command::new(i.java.with_file_name("java.exe"))
            .arg("-version")
            .output()?;
        let java = String::from_utf8_lossy(&out.stderr)
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        println!(
            "{v}: {} ({}), classpath missing {missing}, java: {java}",
            i.version.id, i.version.main_class
        );
    }
    Ok(())
}
