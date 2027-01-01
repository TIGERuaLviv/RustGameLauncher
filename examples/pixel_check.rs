use steam_pulse::worker::*;
fn main() {
    let db = rusqlite::Connection::open_with_flags(
        steam_pulse::config::default_data_dir().join("steam_pulse.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut q = db
        .prepare("SELECT key,bytes FROM image_cache ORDER BY key")
        .unwrap();
    let mut rows = q.query([]).unwrap();
    let mut h = ring::digest::Context::new(&ring::digest::SHA256);
    let mut count = 0;
    while let Some(row) = rows.next().unwrap() {
        let k: String = row.get(0).unwrap();
        let bytes: Vec<u8> = row.get(1).unwrap();
        let out = if k.starts_with("avatar") {
            decode_circular_avatar(&bytes, 128)
        } else if k.starts_with("banner") {
            decode_rounded_banner(&bytes, 336, 192, 36.)
        } else if k.starts_with("ach") {
            decode_rounded_square_cover(&bytes, 64, 14.)
        } else {
            decode_rounded_square_cover(&bytes, 256, 54.)
        };
        if let Some((_, _, rgba)) = out {
            h.update(&rgba);
            count += 1;
        }
    }
    println!("Images {} {:?}", count, h.finish());
}
