//! Prints the summary of the newest game log the AI would get.
fn main() {
    match gravity_core::game_log::latest(None) {
        Some(l) => println!(
            "{} | {:?} | {} min ago | {} problems\n{}",
            l.source, l.path, l.minutes_ago, l.problems, l.text
        ),
        None => println!("no log found"),
    }
}
