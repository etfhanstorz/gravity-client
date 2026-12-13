//! Prints the Vanilla page's list: `cargo run -p gravity-core --example vanilla_list`
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let list = gravity_core::versions::vanilla(false).await?;
    let fools: Vec<_> = list.iter().filter(|v| v.kind == "april_fools").collect();
    println!("{} versions, {} April Fools:", list.len(), fools.len());
    for v in fools {
        println!(
            "  {} ({}) playable={}",
            v.id,
            &v.release_time[..10],
            v.playable
        );
    }
    Ok(())
}
