//! Installs versions from every era (no account, nothing is started) and checks
//! what launching needs: classpath files, the main class, natives, old-style
//! assets, the log config, and the launch command Gravity would run.
//! `GRAVITY_HOME=... cargo run -p gravity-core --example old_versions -- 1.12.2 forge:1.7.10 b1.7.3`
use gravity_core::*;
use std::io::Read;
use std::sync::Arc;

fn has_class(jars: &[std::path::PathBuf], class: &str) -> bool {
    let entry = format!("{}.class", class.replace('.', "/"));
    jars.iter().any(|j| {
        std::fs::File::open(j)
            .ok()
            .and_then(|f| zip::ZipArchive::new(f).ok())
            .is_some_and(|mut z| z.by_name(&entry).is_ok())
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let progress: ProgressFn = Arc::new(|p: Progress| {
        if p.task == "install" && p.done == p.total {
            eprintln!("  [{}] {}", p.task, p.message)
        }
    });
    let mut failed = 0;
    for arg in std::env::args().skip(1) {
        let (loader, v) = match arg.split_once(':') {
            Some(("forge", v)) => (install::Loader::Forge, v.to_string()),
            Some(("neoforge", v)) => (install::Loader::NeoForge, v.to_string()),
            Some(("fabric", v)) => (install::Loader::Fabric, v.to_string()),
            _ => (install::Loader::Vanilla, arg.clone()),
        };
        println!("== {arg}");
        let t = std::time::Instant::now();
        let i = match install::install(&v, loader, None, &progress).await {
            Ok(i) => i,
            Err(e) => {
                println!("  INSTALL FAILED: {e:#}");
                failed += 1;
                continue;
            }
        };
        let missing: Vec<_> = i.classpath.iter().filter(|p| !p.exists()).collect();
        let main_ok = has_class(&i.classpath, &i.version.main_class);
        let natives = paths::natives(&i.version.id);
        let dlls = std::fs::read_dir(&natives)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".dll"))
            .count();
        let tweak = i
            .version
            .minecraft_arguments
            .as_deref()
            .and_then(|a| a.split("--tweakClass ").nth(1))
            .and_then(|r| r.split_whitespace().next())
            .map(String::from);
        let tweak_ok = tweak.as_deref().is_none_or(|c| has_class(&i.classpath, c));
        println!(
            "  {} ({:.0}s): loader {:?}, main {} [{}], classpath {} jars ({} missing), natives {dlls} dll, java {}",
            i.version.id,
            t.elapsed().as_secs_f32(),
            i.loader_version,
            i.version.main_class,
            if main_ok { "found" } else { "NOT FOUND" },
            i.classpath.len(),
            missing.len(),
            i.java.display()
        );
        if let Some(c) = &tweak {
            println!(
                "  tweak class {c} [{}]",
                if tweak_ok { "found" } else { "NOT FOUND" }
            );
        }
        println!(
            "  assets: index {}, virtual {:?}, to resources {}, log {:?}",
            i.asset_index,
            i.virtual_assets.as_ref().map(|d| d.display().to_string()),
            i.map_to_resources,
            i.log_arg.is_some()
        );
        if let Some(d) = &i.virtual_assets {
            let n = walk(d);
            println!("  virtual asset files: {n}");
        }

        // The command Gravity would run, with a stand-in account (never started).
        let p = profiles::create(&format!("Old {arg}"), &v, loader)?;
        let account = auth::Account {
            id: "00000000000000000000000000000000".into(),
            name: "Tester".into(),
            kind: "msa".into(),
            access_token: "TOKEN".into(),
            refresh_token: String::new(),
            expires_at: 0,
            xuid: String::new(),
        };
        let req = launch::LaunchRequest {
            profile: &p,
            installed: &i,
            account: &account,
            memory_mb: 2048,
            jvm_args: "-XX:+UseZGC -XX:+ZGenerational",
            quick_play: None,
        };
        let cmd = launch::command(&req)?;
        let args: Vec<String> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let shown: Vec<String> = args
            .iter()
            .map(|a| {
                if a.len() > 90 {
                    format!("{}…", &a[..60])
                } else {
                    a.clone()
                }
            })
            .collect();
        println!("  args: {}", shown.join(" "));
        let unresolved: Vec<&String> = args.iter().filter(|a| a.contains("${")).collect();
        if !missing.is_empty() || !main_ok || !tweak_ok || !unresolved.is_empty() {
            println!("  PROBLEM: missing {missing:?} unresolved {unresolved:?}");
            failed += 1;
        }
        if i.map_to_resources {
            let r = profiles::game_dir(&p.id).join("resources");
            println!("  resources copied to game folder: {}", walk(&r));
        }
        let _ = std::fs::File::open(&i.java).map(|mut f| {
            let mut b = [0u8; 2];
            f.read(&mut b)
        });
        let out = std::process::Command::new(i.java.with_file_name("java.exe"))
            .arg("-version")
            .output()?;
        println!(
            "  {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .next()
                .unwrap_or("")
        );
    }
    anyhow::ensure!(failed == 0, "{failed} version(s) had problems");
    println!("all ok");
    Ok(())
}

fn walk(d: &std::path::Path) -> usize {
    std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            if e.path().is_dir() {
                walk(&e.path())
            } else {
                1
            }
        })
        .sum()
}
