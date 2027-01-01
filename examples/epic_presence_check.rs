use steam_pulse::epic_presence::{Snapshot, read};
fn main() {
    for _ in 0..3 {
        let start = std::time::Instant::now();
        match read() {
            Snapshot::Visible { online, offline } => println!(
                "visible online {} offline {} time {:?}",
                online.len(),
                offline,
                start.elapsed()
            ),
            _ => println!("no active list"),
        }
    }
}
