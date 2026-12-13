#[path = "src/fingerprint.rs"]
#[allow(dead_code)]
mod fingerprint;

fn main() {
    // Record what this build is made from, for Gravity's updater.
    let app = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = app.parent().unwrap().to_path_buf();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // The public edition updates from GitHub: it records nothing about the
    // folder it was built in.
    let public = std::env::var_os("CARGO_FEATURE_PUBLIC").is_some();
    let manifest = if public {
        String::new()
    } else {
        fingerprint::to_text(&fingerprint::manifest(&root))
    };
    std::fs::write(out.join("source-manifest.txt"), manifest).unwrap();
    let built = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=GRAVITY_BUILT={built}");
    for rel in fingerprint::inputs(&root).into_iter().filter(|_| !public) {
        let p = root.join(&rel);
        if p.exists() {
            println!("cargo:rerun-if-changed={}", p.display());
        }
    }
    tauri_build::build()
}
