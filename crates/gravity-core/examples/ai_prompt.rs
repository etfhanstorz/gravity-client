//! Prints the prompt the assistant would send (no request is made).
//! cargo run -p gravity-core --example ai_prompt -- "what's new in 26.4?"
#[tokio::main]
async fn main() {
    let q = std::env::args()
        .nth(1)
        .unwrap_or("What's new in Minecraft?".into());
    let profile = gravity_core::profiles::list()
        .ok()
        .and_then(|l| l.first().map(|p| p.id.clone()));
    let (prompt, sources) = gravity_core::ai::build_prompt(
        &q,
        &[],
        profile.as_deref(),
        4000,
        false,
        std::env::var("FORCE_LOG").is_ok(),
    )
    .await;
    println!(
        "{prompt}\n--- {} chars, patch notes: {sources:?}",
        prompt.len()
    );
}
