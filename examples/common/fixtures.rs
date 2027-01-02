//! Shared deterministic HiDPI texture fixtures for memory and pixel-parity benchmarks.
//!
//! Installs the exact 19 `AssetKey` entries used by the standard demo dashboard
//! (`1 ProfileAvatar + 3 GameBanner + 9 GameCover + 6 Avatar`) at production decode sizes
//! with linear mipmaps and anti-aliased rounded/circular alpha masks.

use egui::{ColorImage, TextureOptions};
use steam_pulse::models::FriendsListState;
use steam_pulse::ui::UiState;
use steam_pulse::worker::AssetKey;

const PROFILE_AVATAR_SIZE: usize = 96;
const FRIEND_AVATAR_SIZE: usize = 64;
const BANNER_WIDTH: usize = 252;
const BANNER_HEIGHT: usize = 144;
const BANNER_RADIUS: f32 = 27.0;
const COVER_SIZE: usize = 144;
const COVER_RADIUS: f32 = 30.0;

fn rounded_alpha(x: usize, y: usize, w: usize, h: usize, radius: f32) -> f32 {
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let hw = w as f32 * 0.5;
    let hh = h as f32 * 0.5;
    let r = radius.min(hw).min(hh);
    let dx = (px - hw).abs() - (hw - r);
    let dy = (py - hh).abs() - (hh - r);
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    let dist = outside + inside - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

fn make_textured_rgba(w: usize, h: usize, radius: f32, seed: u64) -> ColorImage {
    let s0 = (seed & 0xFF) as f32 / 255.0;
    let s1 = ((seed >> 8) & 0xFF) as f32 / 255.0;
    let s2 = ((seed >> 16) & 0xFF) as f32 / 255.0;
    let base_a = [
        40.0 + s0 * 140.0,
        55.0 + s1 * 120.0,
        85.0 + s2 * 135.0,
    ];
    let base_b = [
        215.0 - s1 * 90.0,
        95.0 + s2 * 110.0,
        52.0 + s0 * 140.0,
    ];
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let v = y as f32 / (h.max(1) as f32);
        for x in 0..w {
            let u = x as f32 / (w.max(1) as f32);
            let alpha = rounded_alpha(x, y, w, h, radius);
            if alpha <= 0.0 {
                continue;
            }
            // High-frequency diagonal stripes + soft grid catch bilinear/rounding drift in parity checks.
            let stripe = (((x + y + (seed as usize & 15)) / 10) & 1) as f32 * 0.14;
            let grid = if x % 16 == 0 || y % 16 == 0 { 0.12 } else { 0.0 };
            let mix = (0.5 * u + 0.5 * v).clamp(0.0, 1.0);
            let mut r = base_a[0] + (base_b[0] - base_a[0]) * mix;
            let mut g = base_a[1] + (base_b[1] - base_a[1]) * mix;
            let mut b = base_a[2] + (base_b[2] - base_a[2]) * mix;
            let boost = 1.0 + stripe + grid;
            r = (r * boost).clamp(0.0, 255.0);
            g = (g * boost).clamp(0.0, 255.0);
            b = (b * boost).clamp(0.0, 255.0);
            let idx = (y * w + x) * 4;
            rgba[idx] = r.round() as u8;
            rgba[idx + 1] = g.round() as u8;
            rgba[idx + 2] = b.round() as u8;
            rgba[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }
    ColorImage::from_rgba_unmultiplied([w, h], &rgba)
}

fn texture_options() -> TextureOptions {
    TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    }
}

/// Loads the exact 19 deterministic demo textures (`1 ProfileAvatar + 3 GameBanner + 9 GameCover + 6 Avatar`).
pub fn install_demo_textures(ctx: &egui::Context, state: &mut UiState) -> usize {
    let Some(dash) = state.dashboard.as_ref() else {
        return 0;
    };
    let opts = texture_options();
    let mut keys: Vec<(AssetKey, String, usize, usize, f32, u64)> = Vec::with_capacity(19);

    let pid = dash.profile.steam_id64;
    keys.push((
        AssetKey::ProfileAvatar(pid),
        format!("fixture_profile_{pid}"),
        PROFILE_AVATAR_SIZE,
        PROFILE_AVATAR_SIZE,
        PROFILE_AVATAR_SIZE as f32 * 0.5,
        pid.wrapping_mul(2_654_435_761),
    ));

    for game in dash.last_3_games.iter().take(3) {
        let aid = game.app_id;
        keys.push((
            AssetKey::GameBanner(aid),
            format!("fixture_banner_{aid}"),
            BANNER_WIDTH,
            BANNER_HEIGHT,
            BANNER_RADIUS,
            u64::from(aid).wrapping_mul(0x9E37_79B1),
        ));
    }

    for item in dash.quick_launch.iter().flatten().take(9) {
        let aid = item.app_id;
        keys.push((
            AssetKey::GameCover(aid),
            format!("fixture_cover_{aid}"),
            COVER_SIZE,
            COVER_SIZE,
            COVER_RADIUS,
            u64::from(aid).wrapping_mul(0x85EB_CA77),
        ));
    }

    if let FriendsListState::Loaded { top_friends, .. } = &dash.friends {
        for friend in top_friends.iter().take(6) {
            let sid = friend.steam_id64;
            keys.push((
                AssetKey::Avatar(sid),
                format!("fixture_avatar_{sid}"),
                FRIEND_AVATAR_SIZE,
                FRIEND_AVATAR_SIZE,
                FRIEND_AVATAR_SIZE as f32 * 0.5,
                sid.wrapping_mul(0xC2B2_AE3D),
            ));
        }
    }

    let mut installed = 0;
    for (key, name, w, h, r, seed) in keys {
        let img = make_textured_rgba(w, h, r, seed);
        let handle = ctx.load_texture(name, img, opts);
        state.textures.insert(key, handle);
        installed += 1;
    }
    installed
}
