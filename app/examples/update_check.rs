//! Checks the public edition's updater against a latest.json, without a window:
//! is the update offered, and does the download's signature check out against
//! the public key in tauri.conf.json?
//!
//!   cargo run -p gravity-client --no-default-features --features public --example update_check -- <latest.json url>
//!
//! Debug builds accept http:// (a local server), release builds only https://.

use tauri_plugin_updater::UpdaterExt;

fn main() {
    let url = std::env::args().nth(1).expect("latest.json url");
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let h = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let code = check(&h, &url).await;
                h.exit(code);
            });
            Ok(())
        })
        .run(ctx)
        .expect("tauri");
}

async fn check(h: &tauri::AppHandle, url: &str) -> i32 {
    let updater = h
        .updater_builder()
        .endpoints(vec![url.parse().expect("url")])
        .and_then(|b| b.build());
    let up = match updater {
        Ok(u) => u.check().await,
        Err(e) => Err(e),
    };
    match up {
        Ok(Some(u)) => {
            println!("offered {} (running {}), notes: {:?}", u.version, u.current_version, u.body);
            match u.download(|_, _| {}, || {}).await {
                Ok(b) => {
                    println!("downloaded {} bytes, signature OK", b.len());
                    0
                }
                Err(e) => {
                    println!("download rejected: {e}");
                    2
                }
            }
        }
        Ok(None) => {
            println!("no update offered");
            3
        }
        Err(e) => {
            println!("check failed: {e}");
            1
        }
    }
}
