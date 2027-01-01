use steam_pulse::epic;
fn main() {
    let games = epic::installed();
    println!("Epic games found: {}", games.len());
    for g in games.iter().take(3) {
        let icon = epic::icon(&g.executable);
        println!(
            "Valid protocol {} - icon {:?}",
            g.launch_uri().is_some(),
            icon.map(|i| i.resolution())
        );
    }
}
