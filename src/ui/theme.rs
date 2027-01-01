//! Apple Liquid Glass / Bento Grid design tokens, Cyrillic font setup, high-resolution
//! tessellation, user-adjustable glass transparency, and zero-stripe GPU-smooth glass helpers.

use egui::epaint::Vertex;
use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Mesh, Painter, Rect, Shadow, Shape,
    Stroke, StrokeKind, Vec2, pos2,
};

use crate::config::{Language, WidgetStyle};
use crate::i18n;

/// Logical width of the frameless desktop widget window.
pub const WINDOW_WIDTH: f32 = 500.0;
/// Logical height of the frameless desktop widget window.
pub const WINDOW_HEIGHT: f32 = 776.0;
/// Inner content width after left/right outer padding (`500 - 18 - 18`).
pub const CONTENT_WIDTH: f32 = 464.0;
/// Outer frameless shell corner radius (logical px, `FrostedPanel` mode).
pub const OUTER_RADIUS: u8 = 22;
/// Large Bento card corner radius (Friends, Quick Launch, Playtime) — Apple squircle feel.
pub const BENTO_CARD_RADIUS: u8 = 20;
/// Game card corner radius (logical px).
pub const CARD_RADIUS: u8 = 18;
/// Quick Launch tile corner radius (logical px).
pub const QUICK_LAUNCH_TILE_RADIUS: u8 = 14;
/// Steam Summary Stats Strip mini-tile corner radius (logical px).
pub const STATS_TILE_RADIUS: u8 = 14;
/// Cover art / small sub-element corner radius (logical px).
pub const SUB_RADIUS: u8 = 10;
/// Tooltip corner radius (logical px).
pub const TOOLTIP_RADIUS: u8 = 10;

/// Liquid Glass palette tokens for RustGameLauncher.
pub struct Palette;

impl Palette {
    pub const SHELL_BG_SOLID: Color32 = Color32::from_rgb(16, 20, 28);
    // Whisper-thin single glass rim (no double white stripe artifact)
    pub const SHELL_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 28);

    pub const CARD_BG_FALLBACK: Color32 = Color32::from_rgba_unmultiplied_const(24, 31, 44, 146);
    pub const CARD_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 28);
    pub const CARD_BORDER_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 58);

    pub const SUBTLE_TILE_BG: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 14);
    pub const SUBTLE_TILE_BORDER: Color32 =
        Color32::from_rgba_unmultiplied_const(255, 255, 255, 24);

    pub const TOOLTIP_BG: Color32 = Color32::from_rgba_unmultiplied_const(22, 28, 40, 238);
    pub const TOOLTIP_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 38);
    pub const MODAL_BACKDROP: Color32 = Color32::from_rgba_unmultiplied_const(8, 11, 18, 212);
    pub const MODAL_BG: Color32 = Color32::from_rgba_unmultiplied_const(20, 26, 38, 236);
    pub const MODAL_SURFACE_BG: Color32 = Color32::from_rgba_unmultiplied_const(18, 24, 36, 232);
    pub const TEXT_SHADOW: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 110);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(248, 250, 252);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(188, 196, 210);
    pub const TEXT_SECTION: Color32 = Color32::from_rgb(198, 206, 220);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(142, 152, 170);

    pub const STATUS_ONLINE: Color32 = Color32::from_rgb(74, 222, 128);
    pub const STATUS_ONLINE_TEXT: Color32 = Color32::from_rgb(134, 239, 172);
    pub const STATUS_ONLINE_BG: Color32 = Color32::from_rgba_unmultiplied_const(34, 197, 94, 42);
    pub const STATUS_ONLINE_BORDER: Color32 =
        Color32::from_rgba_unmultiplied_const(74, 222, 128, 86);
    pub const STATUS_AWAY: Color32 = Color32::from_rgb(251, 191, 36);
    pub const STATUS_OFFLINE: Color32 = Color32::from_rgb(122, 132, 148);

    pub const RING_TRACK: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 28);
    pub const RING_GRAD_1: [Color32; 3] = [
        Color32::from_rgb(255, 107, 94),
        Color32::from_rgb(255, 132, 92),
        Color32::from_rgb(255, 178, 132),
    ];
    pub const RING_GRAD_2: [Color32; 3] = [
        Color32::from_rgb(245, 158, 11),
        Color32::from_rgb(251, 191, 36),
        Color32::from_rgb(254, 220, 96),
    ];
    pub const RING_GRAD_3: [Color32; 3] = [
        Color32::from_rgb(234, 88, 12),
        Color32::from_rgb(249, 115, 22),
        Color32::from_rgb(253, 160, 74),
    ];
    pub const RING_GRAD_4: [Color32; 3] = [
        Color32::from_rgb(56, 189, 248),
        Color32::from_rgb(96, 165, 250),
        Color32::from_rgb(147, 197, 253),
    ];
    pub const RING_GRAD_5: [Color32; 3] = [
        Color32::from_rgb(16, 185, 129),
        Color32::from_rgb(52, 211, 153),
        Color32::from_rgb(110, 231, 183),
    ];

    pub const BAR_GRAD_TOP: Color32 = Color32::from_rgb(253, 190, 92);
    pub const BAR_GRAD_MID: Color32 = Color32::from_rgb(246, 140, 56);
    pub const BAR_GRAD_BOT: Color32 = Color32::from_rgb(232, 92, 52);

    pub const BAR_EST_TOP: Color32 = Color32::from_rgba_unmultiplied_const(253, 190, 92, 205);
    pub const BAR_EST_MID: Color32 = Color32::from_rgba_unmultiplied_const(245, 142, 60, 168);
    pub const BAR_EST_BOT: Color32 = Color32::from_rgba_unmultiplied_const(226, 92, 54, 128);

    pub const TOTAL_PILL_BG: Color32 = Color32::from_rgba_unmultiplied_const(245, 158, 11, 38);
    pub const TOTAL_PILL_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(251, 191, 36, 122);
    pub const TOTAL_PILL_TEXT: Color32 = Color32::from_rgb(253, 204, 134);

    pub const LEGEND_DOTS: [Color32; 3] = [
        Color32::from_rgb(84, 212, 136),
        Color32::from_rgb(251, 186, 80),
        Color32::from_rgb(249, 128, 72),
    ];

    pub const ERROR_BG: Color32 = Color32::from_rgba_unmultiplied_const(239, 68, 68, 44);
    pub const ERROR_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(248, 113, 113, 120);
    pub const ERROR_TEXT: Color32 = Color32::from_rgb(254, 178, 178);

    pub const WARN_BG: Color32 = Color32::from_rgba_unmultiplied_const(245, 158, 11, 40);
    pub const WARN_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(251, 191, 36, 114);
    pub const WARN_TEXT: Color32 = Color32::from_rgb(253, 232, 154);

    pub const INFO_BG: Color32 = Color32::from_rgba_unmultiplied_const(59, 130, 246, 40);
    pub const INFO_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(96, 165, 250, 114);
    pub const INFO_TEXT: Color32 = Color32::from_rgb(191, 219, 254);

    pub const ACCENT_ORANGE: Color32 = Color32::from_rgb(249, 115, 22);
    pub const ACCENT_CORAL: Color32 = Color32::from_rgb(255, 132, 102);
    pub const ACCENT_BLUE: Color32 = Color32::from_rgb(112, 178, 255);
    pub const ACCENT_GOLD: Color32 = Color32::from_rgb(251, 191, 36);
}

const FRIEND_PILL_BASE_COLORS: [(u8, u8, u8); 5] = [
    (147, 197, 253), // Steel Blue
    (196, 181, 253), // Violet
    (252, 165, 165), // Coral Red
    (253, 224, 71),  // Gold
    (253, 186, 116), // Copper
];

/// Returns deterministic `(fill, border, text_and_icon)` colors for an in-game friend pill.
#[must_use]
pub fn friend_pill_colors(
    game_id: Option<u32>,
    game_name: Option<&str>,
) -> (Color32, Color32, Color32) {
    let mut hash: u64 = u64::from(game_id.unwrap_or(0)).wrapping_mul(31);
    if let Some(name) = game_name {
        for b in name.bytes() {
            hash = hash.wrapping_mul(131).wrapping_add(u64::from(b));
        }
    }
    let (r, g, b) = FRIEND_PILL_BASE_COLORS[(hash as usize) % FRIEND_PILL_BASE_COLORS.len()];
    let fill = Color32::from_rgba_unmultiplied(r, g, b, 38);
    let border = Color32::from_rgba_unmultiplied(r, g, b, 92);
    let fg = Color32::from_rgb(r, g, b);
    (fill, border, fg)
}

/// Applies the RustGameLauncher Liquid Glass visuals, ultra-crisp tessellation, and Cyrillic fonts.
pub fn apply_theme(ctx: &egui::Context) {
    ctx.tessellation_options_mut(|opts| {
        opts.feathering = true;
        opts.feathering_size_in_pixels = 1.0;
        opts.bezier_tolerance = 0.05;
        opts.round_text_to_pixels = true;
    });

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = Palette::TOOLTIP_BG;
    visuals.window_stroke = Stroke::new(1.0, Palette::TOOLTIP_BORDER);
    visuals.window_corner_radius = CornerRadius::same(TOOLTIP_RADIUS);
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 118),
    };
    visuals.popup_shadow = visuals.window_shadow;
    visuals.override_text_color = Some(Palette::TEXT_PRIMARY);
    visuals.hyperlink_color = Palette::ACCENT_BLUE;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(249, 115, 22, 92);
    visuals.selection.stroke = Stroke::new(1.0, Palette::ACCENT_ORANGE);

    visuals.widgets.noninteractive.bg_fill = Palette::CARD_BG_FALLBACK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Palette::CARD_BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Palette::TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 16);
    visuals.widgets.inactive.bg_stroke =
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, Palette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 32);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Palette::CARD_BORDER_HOVER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(249, 115, 22, 72);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, Palette::ACCENT_ORANGE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.add_plugin(MaxTextureSidePlugin);
    visuals.text_options.subpixel_binning = false;
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 6.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.tooltip_width = 360.0;
    style.interaction.tooltip_delay = 0.22;
    style.interaction.show_tooltips_only_when_still = false;
    ctx.set_style_of(egui::Theme::Dark, style);

    load_cyrillic_font(ctx);
    #[cfg(target_os = "windows")]
    ctx.add_font_provider(std::sync::Arc::new(LazyWindowsFontProvider::default()));
}

/// Hard cap applied to `RawInput::max_texture_side` on every viewport so the font atlas
/// never expands to 16,384 px wide while keeping root and Settings glyph UVs identical.
pub const MAX_FONT_ATLAS_SIDE: usize = 2048;

struct MaxTextureSidePlugin;

impl egui::Plugin for MaxTextureSidePlugin {
    fn debug_name(&self) -> &'static str {
        "steam_pulse_max_texture_side"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let capped = input
            .max_texture_side
            .map_or(MAX_FONT_ATLAS_SIDE, |side| side.min(MAX_FONT_ATLAS_SIDE));
        input.max_texture_side = Some(capped);
    }
}

#[cfg(target_os = "windows")]
struct MappedFont {
    view: windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

#[cfg(target_os = "windows")]
impl MappedFont {
    fn open(path: &std::path::Path) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
        };

        let file = std::fs::File::open(path).ok()?;
        let len_u64 = file.metadata().ok()?.len();
        if len_u64 == 0 || len_u64 > 64 * 1024 * 1024 {
            return None;
        }
        let len = usize::try_from(len_u64).ok()?;
        // SAFETY: `file` is open for reading for the duration of CreateFileMappingW;
        // the mapping handle is closed immediately after MapViewOfFile, while Windows
        // keeps the read-only section alive until UnmapViewOfFile in Drop.
        unsafe {
            let mapping = CreateFileMappingW(
                file.as_raw_handle().cast(),
                std::ptr::null(),
                PAGE_READONLY,
                0,
                0,
                std::ptr::null(),
            );
            if mapping.is_null() {
                return None;
            }
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len);
            CloseHandle(mapping);
            if view.Value.is_null() {
                return None;
            }
            Some(Self { view, len })
        }
    }
}

#[cfg(target_os = "windows")]
impl AsRef<[u8]> for MappedFont {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: `self.view.Value` points to an immutable read-only mapping of `self.len` bytes
        // that stays valid until Drop calls UnmapViewOfFile.
        unsafe { std::slice::from_raw_parts(self.view.Value.cast::<u8>(), self.len) }
    }
}

#[cfg(target_os = "windows")]
impl Drop for MappedFont {
    fn drop(&mut self) {
        // SAFETY: `self.view` was returned non-null by MapViewOfFile and is unmapped exactly once.
        unsafe {
            windows_sys::Win32::System::Memory::UnmapViewOfFile(self.view);
        }
    }
}

// SAFETY: System fonts under C:\Windows\Fonts\ are read-only immutable mappings.
#[cfg(target_os = "windows")]
unsafe impl Send for MappedFont {}
// SAFETY: Shared immutable byte slice access is safe across threads.
#[cfg(target_os = "windows")]
unsafe impl Sync for MappedFont {}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn fallback_font_candidates(ch: char) -> &'static [(&'static str, &'static str)] {
    match ch {
        '\u{2000}'..='\u{2BFF}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F000}'..='\u{1FAFF}' => &[
            ("segoe_emoji", "seguiemj.ttf"),
            ("segoe_sym", "seguisym.ttf"),
        ],
        '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => {
            &[("yu_gothic", "YuGothR.ttc"), ("msyh", "msyh.ttc")]
        }
        '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' => {
            &[("malgun", "malgun.ttf")]
        }
        '\u{2E80}'..='\u{303F}'
        | '\u{3400}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FFEF}' => &[("msyh", "msyh.ttc"), ("yu_gothic", "YuGothR.ttc")],
        '\u{0590}'..='\u{06FF}' | '\u{0900}'..='\u{0E7F}' => &[
            ("nirmala", "Nirmala.ttf"),
            ("tahoma", "tahoma.ttf"),
            ("arial", "arial.ttf"),
        ],
        _ => &[("segoe_sym", "seguisym.ttf"), ("arial", "arial.ttf")],
    }
}

#[cfg(target_os = "windows")]
fn load_font_data(path: &std::path::Path) -> Option<egui::FontData> {
    if let Some(mapped) = MappedFont::open(path) {
        return Some(egui::FontData::from_blob(std::sync::Arc::new(mapped), 0));
    }
    let bytes = std::fs::read(path).ok()?;
    Some(egui::FontData::from_owned(bytes))
}

#[cfg(not(target_os = "windows"))]
fn load_font_data(path: &std::path::Path) -> Option<egui::FontData> {
    let bytes = std::fs::read(path).ok()?;
    Some(egui::FontData::from_owned(bytes))
}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct LazyWindowsFontProvider {
    attempted: std::sync::Mutex<std::collections::HashSet<&'static str>>,
}

#[cfg(target_os = "windows")]
impl egui::epaint::text::FontProvider for LazyWindowsFontProvider {
    fn font_for(
        &self,
        request: &egui::epaint::text::FallbackRequest<'_>,
    ) -> Option<egui::epaint::text::FontInsert> {
        let ch = request.cluster.chars().next()?;
        for &(name, filename) in fallback_font_candidates(ch) {
            let mut attempted = self
                .attempted
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !attempted.insert(name) {
                continue;
            }
            drop(attempted);
            let path = std::path::Path::new(r"C:\Windows\Fonts").join(filename);
            if let Some(data) = load_font_data(&path) {
                return Some(egui::epaint::text::FontInsert::new(
                    name,
                    data,
                    vec![egui::epaint::text::InsertFontFamily {
                        family: egui::FontFamily::Proportional,
                        priority: egui::epaint::text::FontPriority::Lowest,
                    }],
                ));
            }
        }
        None
    }
}

#[cfg(target_os = "windows")]
fn load_cyrillic_font(ctx: &egui::Context) {
    let path = std::path::Path::new(r"C:\Windows\Fonts\segoeui.ttf");
    let Some(data) = load_font_data(path) else {
        return;
    };
    install_primary_font(ctx, "segoe_ui", data);
}

#[cfg(not(target_os = "windows"))]
fn load_cyrillic_font(ctx: &egui::Context) {
    const CANDIDATES: &[(&str, &str)] = &[
        (
            "dejavu_sans",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ),
        (
            "liberation_sans",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ),
        (
            "noto_sans",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ),
    ];
    for (name, path) in CANDIDATES {
        if let Some(data) = load_font_data(std::path::Path::new(path)) {
            install_primary_font(ctx, name, data);
            return;
        }
    }
}

fn build_minimal_font_definitions(name: &str, data: egui::FontData) -> egui::FontDefinitions {
    let defaults = egui::FontDefinitions::default();
    let mut fonts = egui::FontDefinitions::empty();
    fonts
        .font_data
        .insert(name.to_owned(), std::sync::Arc::new(data));
    let mut chain = vec![name.to_owned()];
    if let Some((icon_key, icon_data)) = defaults.font_data.get_key_value("egui-icons") {
        fonts
            .font_data
            .insert(icon_key.clone(), std::sync::Arc::clone(icon_data));
        chain.push(icon_key.clone());
    }
    fonts
        .families
        .insert(egui::FontFamily::Proportional, chain.clone());
    fonts.families.insert(egui::FontFamily::Monospace, chain);
    fonts
}

fn install_primary_font(ctx: &egui::Context, name: &str, data: egui::FontData) {
    ctx.set_fonts(build_minimal_font_definitions(name, data));
}

/// Returns the matching outer corner radius (`8px` for Win11 `DWMWCP_ROUND`, `22px` otherwise).
#[must_use]
pub const fn outer_corner_radius(native_dwm_blur_active: bool) -> u8 {
    if native_dwm_blur_active {
        8
    } else {
        OUTER_RADIUS
    }
}

/// Converts user-facing `transparency_percent` (`0` = opaque dark, `100` = crystal clear)
/// into an opacity factor in `0.0..=1.0`.
#[inline]
fn opacity_factor(transparency_percent: u8) -> f32 {
    1.0 - (f32::from(transparency_percent.min(100)) / 100.0)
}

/// Outer frameless widget shell frame driven by `widget_style` and `glass_transparency_percent`.
/// In [`WidgetStyle::AppleFloating`], the shell is 100% transparent with zero border so Bento cards
/// float directly on the desktop wallpaper.
pub fn shell_frame(
    widget_style: WidgetStyle,
    glass_enabled: bool,
    native_dwm_blur_active: bool,
    transparency_percent: u8,
) -> Frame {
    let margin = Margin {
        left: 18,
        right: 18,
        top: 16,
        bottom: 11,
    };
    if widget_style == WidgetStyle::AppleFloating {
        return Frame::new()
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(margin);
    }

    let opaq = opacity_factor(transparency_percent);
    let fill = if !glass_enabled {
        Palette::SHELL_BG_SOLID
    } else if native_dwm_blur_active {
        // 100% transparent -> alpha 18 (pure smooth glass); 0% -> alpha 216 (deep obsidian)
        let alpha = (18.0 + opaq * 198.0).round().clamp(18.0, 216.0) as u8;
        Color32::from_rgba_unmultiplied(14, 19, 30, alpha)
    } else {
        let alpha = (118.0 + opaq * 124.0).round().clamp(118.0, 242.0) as u8;
        Color32::from_rgba_unmultiplied(14, 19, 30, alpha)
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, Palette::SHELL_BORDER))
        .corner_radius(CornerRadius::same(outer_corner_radius(
            native_dwm_blur_active,
        )))
        .inner_margin(margin)
}

/// Paints a smooth, grain-free Liquid Glass atmospheric wash inside the outer shell.
/// No-op in [`WidgetStyle::AppleFloating`] so zero outer rectangle sheen or glow is painted.
pub fn draw_liquid_glass_shell(
    painter: &Painter,
    rect: Rect,
    widget_style: WidgetStyle,
    glass_enabled: bool,
    native_dwm_blur_active: bool,
    transparency_percent: u8,
) {
    if widget_style == WidgetStyle::AppleFloating || !glass_enabled {
        return;
    }
    let radius = f32::from(outer_corner_radius(native_dwm_blur_active));
    let inner = rect.shrink(1.0);
    let opaq = opacity_factor(transparency_percent);

    // 1. Silky top glass luminance wash (ultra-gentle, zero hard stripe)
    let sheen_alpha = if native_dwm_blur_active {
        (10.0 + (1.0 - opaq) * 14.0).round() as u8
    } else {
        (26.0 + (1.0 - opaq) * 18.0).round() as u8
    };
    draw_top_glass_sheen(
        painter,
        inner,
        radius,
        Color32::from_rgba_unmultiplied(208, 228, 255, sheen_alpha),
        Color32::from_rgba_unmultiplied(20, 28, 44, 0),
        0.38,
    );

    // 2. Smooth 96-segment radial ambient light depth when native OS blur is unavailable
    if !native_dwm_blur_active {
        let clip_rect = inner.shrink2(Vec2::new(radius.min(10.0), radius.min(10.0)));
        let glow_painter = painter.with_clip_rect(clip_rect);
        draw_radial_glow(
            &glow_painter,
            pos2(inner.left() + inner.width() * 0.28, inner.top() + 135.0),
            175.0,
            Color32::from_rgba_unmultiplied(110, 168, 255, 22),
        );
        draw_radial_glow(
            &glow_painter,
            pos2(inner.right() - 125.0, inner.bottom() - 175.0),
            160.0,
            Color32::from_rgba_unmultiplied(249, 128, 64, 16),
        );
    }
}

/// Paints a smooth 96-segment radial-feathered ambient glow fading to alpha 0 at `radius`.
fn draw_radial_glow(painter: &Painter, center: egui::Pos2, radius: f32, center_color: Color32) {
    const SEGMENTS: usize = 96;
    let edge_color =
        Color32::from_rgba_unmultiplied(center_color.r(), center_color.g(), center_color.b(), 0);
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(SEGMENTS + 2);
    mesh.indices.reserve(SEGMENTS * 3);
    mesh.vertices.push(Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color: center_color,
    });
    for i in 0..=SEGMENTS {
        let angle = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
        mesh.vertices.push(Vertex {
            pos: pos2(
                center.x + angle.cos() * radius,
                center.y + angle.sin() * radius,
            ),
            uv: egui::epaint::WHITE_UV,
            color: edge_color,
        });
    }
    for i in 1..=SEGMENTS {
        mesh.indices
            .extend_from_slice(&[0, i as u32, (i + 1) as u32]);
    }
    painter.add(Shape::mesh(mesh));
}

/// Draws a 3-layer ultra-soft concentric ambient drop shadow directly onto the wallpaper
/// so floating Apple glass cards feel organically lifted without harsh dark rings.
pub fn draw_ambient_shadow(painter: &Painter, rect: Rect, radius: u8, hover_t: f32) {
    let t = hover_t.clamp(0.0, 1.0);
    let layers: [(f32, f32, u8, f32); 3] = [
        (4.5, 6.0, 4, 6.0 + t * 3.0),
        (2.4, 4.0, 2, 10.0 + t * 4.0),
        (0.8, 2.0, 1, 14.0 + t * 5.0),
    ];
    for (expand, y_offset, r_add, alpha) in layers {
        painter.rect_filled(
            rect.expand(expand).translate(Vec2::new(0.0, y_offset)),
            CornerRadius::same(radius.saturating_add(r_add)),
            Color32::from_rgba_unmultiplied(0, 0, 0, alpha.round() as u8),
        );
    }
}

/// Draws a subtle 2-layer ambient shadow under floating glass pills (footer status, icon pills).
pub fn draw_pill_shadow(painter: &Painter, rect: Rect, radius: u8) {
    painter.rect_filled(
        rect.expand(2.0).translate(Vec2::new(0.0, 3.0)),
        CornerRadius::same(radius.saturating_add(2)),
        Color32::from_rgba_unmultiplied(0, 0, 0, 7),
    );
    painter.rect_filled(
        rect.expand(0.6).translate(Vec2::new(0.0, 1.5)),
        CornerRadius::same(radius.saturating_add(1)),
        Color32::from_rgba_unmultiplied(0, 0, 0, 12),
    );
}

/// Draws a smooth, elevated Apple Liquid Glass Bento card with 60fps interpolated `hover_t`
/// (`0.0..=1.0`), user-controlled glass transparency, multi-layer ambient drop shadow,
/// top inner luminance, and a single razor-thin luminous rim.
pub fn draw_liquid_glass_card(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    hover_t: f32,
    widget_style: WidgetStyle,
    native_dwm_blur_active: bool,
    transparency_percent: u8,
) {
    let cr = CornerRadius::same(radius);
    let t = hover_t.clamp(0.0, 1.0);
    let opaq = opacity_factor(transparency_percent);

    // Multi-layer ultra-soft ambient drop shadow directly onto the wallpaper
    if widget_style == WidgetStyle::AppleFloating {
        draw_ambient_shadow(painter, rect, radius, t);
    } else {
        let shadow_rect = rect.translate(Vec2::new(0.0, 1.5));
        painter.rect_filled(
            shadow_rect,
            cr,
            Color32::from_rgba_unmultiplied(0, 0, 0, (22.0 + t * 12.0).round() as u8),
        );
    }

    // Smooth translucent dark Apple material fill driven by `glass_transparency_percent`:
    // AppleFloating: 0% -> alpha ~228 (deep smoked obsidian), 65% -> ~128 (airy dark glass),
    // 100% -> ~46 (whisper-light crystal veil).
    let fill_alpha = if widget_style == WidgetStyle::AppleFloating {
        let base = 46.0 + 182.0 * opaq.powf(0.39);
        (base + t * 24.0).round().clamp(46.0, 240.0) as u8
    } else {
        let (base_alpha, hover_boost) = if native_dwm_blur_active {
            (36.0 + opaq * 124.0, 26.0)
        } else {
            (76.0 + opaq * 116.0, 28.0)
        };
        (base_alpha + t * hover_boost).round().clamp(28.0, 220.0) as u8
    };

    let base_rgb = lerp_color(
        Color32::from_rgb(18, 24, 36),
        Color32::from_rgb(36, 46, 64),
        t,
    );
    let fill =
        Color32::from_rgba_unmultiplied(base_rgb.r(), base_rgb.g(), base_rgb.b(), fill_alpha);

    painter.rect_filled(rect, cr, fill);

    // Silky curved top-half glass luminance (24-segment rounded corners, zero hard line)
    let gloss_alpha = (12.0 + t * 10.0 + (1.0 - opaq) * 6.0)
        .round()
        .clamp(10.0, 28.0) as u8;
    draw_top_glass_sheen(
        painter,
        rect.shrink(0.5),
        f32::from(radius),
        Color32::from_rgba_unmultiplied(238, 246, 255, gloss_alpha),
        Color32::from_rgba_unmultiplied(255, 255, 255, 0),
        0.48,
    );

    // Single razor-thin luminous rim (rgba 255,255,255,28 idle -> 58 hover; zero double lines!)
    let border_color = lerp_color(Palette::CARD_BORDER, Palette::CARD_BORDER_HOVER, t);
    painter.rect_stroke(rect, cr, Stroke::new(1.0, border_color), StrokeKind::Inside);
}

/// Draws a solid-enough frosted Apple sheet surface (`alpha ~232`) with soft ambient shadow
/// for modals (Settings) and Onboarding so they remain crisp over any wallpaper.
pub fn draw_frosted_modal_surface(painter: &Painter, rect: Rect, radius: u8) {
    let cr = CornerRadius::same(radius);
    draw_ambient_shadow(painter, rect, radius, 0.45);
    painter.rect_filled(rect, cr, Palette::MODAL_SURFACE_BG);
    draw_top_glass_sheen(
        painter,
        rect.shrink(0.5),
        f32::from(radius),
        Color32::from_rgba_unmultiplied(236, 244, 255, 18),
        Color32::from_rgba_unmultiplied(255, 255, 255, 0),
        0.32,
    );
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
        StrokeKind::Inside,
    );
}

/// Draws a clean Liquid Glass pill badge with a single refined border.
pub fn draw_liquid_pill(painter: &Painter, rect: Rect, radius: u8, fill: Color32, border: Color32) {
    let cr = CornerRadius::same(radius);
    painter.rect_filled(rect, cr, fill);
    painter.rect_stroke(rect, cr, Stroke::new(1.0, border), StrokeKind::Inside);
}

/// Draws a floating Liquid Glass pill with soft ambient shadow and optional dark frosted backing
/// so pills directly over bright desktop wallpapers stay crisp and legible.
pub fn draw_floating_pill(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    fill: Color32,
    border: Color32,
    floating_backdrop: bool,
) {
    let cr = CornerRadius::same(radius);
    draw_pill_shadow(painter, rect, radius);
    if floating_backdrop {
        painter.rect_filled(rect, cr, Color32::from_rgba_unmultiplied(16, 22, 34, 148));
    }
    draw_liquid_pill(painter, rect, radius, fill, border);
}

/// Paints floating text with a subtle `1px` drop shadow (`rgba(0,0,0,110)`) so text rendered
/// directly over bright or dark desktop wallpapers stays effortlessly readable.
pub fn draw_shadowed_text(
    painter: &Painter,
    pos: egui::Pos2,
    anchor: Align2,
    text: impl ToString,
    font_id: FontId,
    color: Color32,
) {
    let s = text.to_string();
    painter.text(
        pos + Vec2::new(0.0, 1.0),
        anchor,
        &s,
        font_id.clone(),
        Palette::TEXT_SHADOW,
    );
    painter.text(pos, anchor, s, font_id, color);
}

/// Paints a pre-laid-out `Galley` with a subtle `1px` drop shadow (`rgba(0,0,0,110)`).
pub fn draw_shadowed_galley(
    painter: &Painter,
    pos: egui::Pos2,
    galley: std::sync::Arc<egui::Galley>,
    color: Color32,
) {
    painter.galley_with_override_text_color(
        pos + Vec2::new(0.0, 1.0),
        std::sync::Arc::clone(&galley),
        Palette::TEXT_SHADOW,
    );
    painter.galley(pos, galley, color);
}

/// Paints a high-resolution (24-step per corner) vertical glass sheen clipped strictly inside
/// the rounded top corners of `rect`.
fn draw_top_glass_sheen(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    top_color: Color32,
    bot_color: Color32,
    height_ratio: f32,
) {
    let h = (rect.height() * height_ratio).max(radius);
    let r = radius.min(rect.width() * 0.45).min(h * 0.95).max(1.0);
    let bottom_y = rect.top() + h;

    const CORNER_STEPS: usize = 24;
    let mut xs = Vec::with_capacity(CORNER_STEPS * 2 + 2);
    for i in 0..=CORNER_STEPS {
        let angle =
            std::f32::consts::PI - (i as f32 / CORNER_STEPS as f32) * std::f32::consts::FRAC_PI_2;
        let x = rect.left() + r + angle.cos() * r;
        let top_y = rect.top() + r - angle.sin() * r;
        xs.push((x, top_y));
    }
    for i in 0..=CORNER_STEPS {
        let angle = std::f32::consts::FRAC_PI_2
            - (i as f32 / CORNER_STEPS as f32) * std::f32::consts::FRAC_PI_2;
        let x = rect.right() - r + angle.cos() * r;
        let top_y = rect.top() + r - angle.sin() * r;
        xs.push((x, top_y));
    }

    let mut mesh = Mesh::default();
    let count = xs.len();
    mesh.vertices.reserve(count * 2);
    mesh.indices.reserve((count.saturating_sub(1)) * 6);
    for &(x, top_y) in &xs {
        let t = ((top_y - rect.top()) / h).clamp(0.0, 1.0);
        let c_top = lerp_color(top_color, bot_color, t);
        mesh.vertices.push(Vertex {
            pos: pos2(x, top_y),
            uv: egui::epaint::WHITE_UV,
            color: c_top,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(x, bottom_y),
            uv: egui::epaint::WHITE_UV,
            color: bot_color,
        });
    }
    for i in 0..count.saturating_sub(1) {
        let b = (i * 2) as u32;
        mesh.indices.extend_from_slice(&[b, b + 1, b + 2]);
        mesh.indices.extend_from_slice(&[b + 2, b + 1, b + 3]);
    }
    painter.add(Shape::mesh(mesh));
}

/// Builds a strict single-line truncating `LayoutJob` (`max_rows = 1`, ellipsis `…`).
#[must_use]
pub fn singleline_layout_job(
    text: impl Into<String>,
    font_id: FontId,
    color: Color32,
    max_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font_id, color);
    job.wrap.max_rows = 1;
    job.wrap.max_width = max_width.max(4.0);
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

/// Linearly interpolates between two `Color32` values.
#[must_use]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
        (f32::from(a.a()) * inv + f32::from(b.a()) * t).round() as u8,
    )
}

/// Draws a refined Liquid Glass monogram placeholder tile for missing game covers.
pub fn draw_monogram_tile(painter: &Painter, rect: Rect, corner_radius: u8, name: &str, seed: u32) {
    const TILE_ACCENTS: [Color32; 6] = [
        Color32::from_rgb(56, 78, 108),
        Color32::from_rgb(88, 60, 104),
        Color32::from_rgb(108, 64, 54),
        Color32::from_rgb(48, 92, 82),
        Color32::from_rgb(98, 78, 46),
        Color32::from_rgb(60, 68, 108),
    ];
    let base = TILE_ACCENTS[(seed as usize) % TILE_ACCENTS.len()];
    let top = lerp_color(base, Color32::from_rgb(24, 30, 42), 0.20);
    let bot = lerp_color(base, Color32::from_rgb(14, 18, 26), 0.65);

    painter.rect_filled(rect, CornerRadius::same(corner_radius), bot);
    draw_top_glass_sheen(painter, rect, f32::from(corner_radius), top, bot, 0.72);
    painter.rect_stroke(
        rect,
        CornerRadius::same(corner_radius),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
        StrokeKind::Inside,
    );

    let monogram = extract_monogram(name);
    let font_size = (rect.height() * 0.34).clamp(11.0, 19.0);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        monogram,
        FontId::proportional(font_size),
        Color32::from_rgba_unmultiplied(248, 250, 252, 232),
    );
}

/// Draws a circular monogram avatar placeholder when no avatar texture has loaded yet.
pub fn draw_circular_avatar_placeholder(painter: &Painter, rect: Rect, name: &str, seed: u64) {
    const AVATAR_TONES: [Color32; 5] = [
        Color32::from_rgb(217, 119, 6),
        Color32::from_rgb(59, 130, 246),
        Color32::from_rgb(168, 85, 247),
        Color32::from_rgb(16, 185, 129),
        Color32::from_rgb(244, 63, 94),
    ];
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.5;
    let fill = AVATAR_TONES[(seed as usize) % AVATAR_TONES.len()];
    painter.circle_filled(center, radius, fill);
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 48)),
    );
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_owned());
    painter.text(
        center,
        Align2::CENTER_CENTER,
        initial,
        FontId::proportional((radius * 0.92).max(10.0)),
        Color32::WHITE,
    );
}

/// Renders styled frosted tooltip content with a primary title and secondary detail/URI line.
pub fn show_frosted_tooltip_body(ui: &mut egui::Ui, title: &str, detail: Option<&str>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            egui::RichText::new(title)
                .size(11.0)
                .strong()
                .color(Palette::TEXT_PRIMARY),
        );
        if let Some(sub) = detail {
            ui.label(
                egui::RichText::new(sub)
                    .size(9.5)
                    .color(Palette::TEXT_SECONDARY),
            );
        }
    });
}

/// Draws a subtle pulsing shimmer skeleton rectangle during initial loading.
pub fn draw_skeleton_rect(painter: &Painter, rect: Rect, corner_radius: u8, time_secs: f64) {
    let pulse = ((time_secs * 3.0).sin() * 0.5 + 0.5) as f32;
    let alpha = (14.0 + pulse * 14.0).round() as u8;
    painter.rect_filled(
        rect,
        CornerRadius::same(corner_radius),
        Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
    );
}

/// Formats a Steam `playtime` integer in minutes as compact localized hours.
#[must_use]
pub fn format_hours_short(lang: Language, minutes: u32) -> String {
    i18n::format_hours_short(lang, minutes)
}

/// Formats relative elapsed time since `fetched_at_utc` in the active language.
#[must_use]
pub fn format_relative_updated(lang: Language, now_utc: i64, fetched_at_utc: i64) -> String {
    i18n::format_relative_updated(lang, now_utc, fetched_at_utc)
}

fn extract_monogram(name: &str) -> String {
    match name.trim() {
        "Counter-Strike 2" => return "CS2".to_owned(),
        "Cyberpunk 2077" => return "CP".to_owned(),
        "Hades II" => return "H2".to_owned(),
        "Baldur's Gate 3" => return "BG3".to_owned(),
        "The Witcher 3" => return "W3".to_owned(),
        "Elden Ring" => return "ER".to_owned(),
        "Portal 2" => return "P2".to_owned(),
        "Dota 2" => return "D2".to_owned(),
        "Rust" => return "RU".to_owned(),
        _ => {}
    }
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() >= 2 {
        let mut s = String::new();
        let skip_the = words.len() >= 3 && words[0].eq_ignore_ascii_case("the");
        let slice = if skip_the { &words[1..] } else { &words[..] };
        for w in slice.iter().take(2) {
            if *w == "II" {
                s.push('2');
            } else if *w == "III" {
                s.push('3');
            } else if let Some(c) = w.chars().find(|c| c.is_alphanumeric()) {
                s.extend(c.to_uppercase());
            }
        }
        if !s.is_empty() {
            return s;
        }
    }
    let fallback: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if fallback.is_empty() {
        "?".to_owned()
    } else {
        fallback
    }
}

/// Dynamic accent color tokens resolved from [`crate::config::AccentTheme`]
/// (including Windows 11 DWM auto-accent).
#[derive(Debug, Clone, Copy)]
pub struct AccentPalette {
    pub primary: Color32,
    pub light: Color32,
    pub deep: Color32,
    pub pill_bg: Color32,
    pub pill_border: Color32,
    pub pill_text: Color32,
    pub bar_top: Color32,
    pub bar_mid: Color32,
    pub bar_bot: Color32,
    pub ring_gradients: [[Color32; 3]; 5],
}

/// Resolves an [`AccentPalette`] for `theme`, optionally using Windows 11's system DWM RGB color.
#[must_use]
pub fn accent_palette(
    theme: crate::config::AccentTheme,
    system_rgb: Option<[u8; 3]>,
) -> AccentPalette {
    use crate::config::AccentTheme;
    let (primary, light, deep) = match theme {
        AccentTheme::Coral => (
            Color32::from_rgb(249, 115, 22),
            Color32::from_rgb(253, 190, 92),
            Color32::from_rgb(232, 92, 52),
        ),
        AccentTheme::OceanBlue => (
            Color32::from_rgb(56, 189, 248),
            Color32::from_rgb(147, 197, 253),
            Color32::from_rgb(37, 99, 235),
        ),
        AccentTheme::Emerald => (
            Color32::from_rgb(16, 185, 129),
            Color32::from_rgb(110, 231, 183),
            Color32::from_rgb(5, 150, 105),
        ),
        AccentTheme::Amethyst => (
            Color32::from_rgb(168, 85, 247),
            Color32::from_rgb(216, 180, 254),
            Color32::from_rgb(126, 34, 206),
        ),
        AccentTheme::Monochrome => (
            Color32::from_rgb(216, 222, 234),
            Color32::from_rgb(248, 250, 252),
            Color32::from_rgb(138, 148, 166),
        ),
        AccentTheme::WindowsAuto => {
            if let Some([r, g, b]) = system_rgb {
                let p = Color32::from_rgb(r, g, b);
                let l = lerp_color(p, Color32::WHITE, 0.36);
                let d = lerp_color(p, Color32::from_rgb(18, 24, 38), 0.28);
                (p, l, d)
            } else {
                (
                    Color32::from_rgb(56, 189, 248),
                    Color32::from_rgb(147, 197, 253),
                    Color32::from_rgb(37, 99, 235),
                )
            }
        }
    };

    let pill_bg = Color32::from_rgba_unmultiplied(primary.r(), primary.g(), primary.b(), 40);
    let pill_border = Color32::from_rgba_unmultiplied(light.r(), light.g(), light.b(), 120);
    let pill_text = lerp_color(light, Color32::WHITE, 0.22);

    let ring_gradients = match theme {
        AccentTheme::Coral => [
            Palette::RING_GRAD_1,
            Palette::RING_GRAD_2,
            Palette::RING_GRAD_3,
            Palette::RING_GRAD_4,
            Palette::RING_GRAD_5,
        ],
        _ => [
            [deep, primary, light],
            [
                lerp_color(deep, Palette::ACCENT_BLUE, 0.2),
                lerp_color(primary, light, 0.25),
                lerp_color(light, Color32::WHITE, 0.18),
            ],
            [
                deep,
                lerp_color(primary, Color32::WHITE, 0.1),
                lerp_color(light, Color32::WHITE, 0.15),
            ],
            Palette::RING_GRAD_4,
            Palette::RING_GRAD_5,
        ],
    };

    AccentPalette {
        primary,
        light,
        deep,
        pill_bg,
        pill_border,
        pill_text,
        bar_top: light,
        bar_mid: primary,
        bar_bot: deep,
        ring_gradients,
    }
}

/// Applies the active accent selection colors into `egui::Context` visuals.
pub fn apply_accent_visuals(ctx: &egui::Context, accent: AccentPalette) {
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
            accent.primary.r(),
            accent.primary.g(),
            accent.primary.b(),
            88,
        );
        style.visuals.selection.stroke = Stroke::new(1.0, accent.primary);
        style.visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(
            accent.primary.r(),
            accent.primary.g(),
            accent.primary.b(),
            72,
        );
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, accent.primary);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_texture_side_plugin_caps_root_and_secondary_viewports() {
        let ctx = egui::Context::default();
        ctx.add_plugin(MaxTextureSidePlugin);

        let check_pass = |input_side: Option<usize>, expected: usize| {
            let mut raw = egui::RawInput {
                max_texture_side: input_side,
                ..Default::default()
            };
            ctx.begin_pass(raw);
            let actual = ctx.input(|i| i.max_texture_side);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            assert_eq!(actual, expected);

            // Second pass with a secondary viewport ID exercises the same plugin hook.
            let secondary_id = egui::ViewportId::from_hash_of("settings_test_vp");
            raw = egui::RawInput {
                viewport_id: secondary_id,
                max_texture_side: input_side,
                ..Default::default()
            };
            raw.viewports.insert(secondary_id, Default::default());
            ctx.begin_pass(raw);
            let actual_secondary = ctx.input(|i| i.max_texture_side);
            let mut out = ctx.end_pass();
            out.textures_delta.clear();
            assert_eq!(actual_secondary, expected);
        };

        check_pass(Some(16_384), MAX_FONT_ATLAS_SIDE);
        check_pass(None, MAX_FONT_ATLAS_SIDE);
        check_pass(Some(1024), 1024);
    }

    #[test]
    fn minimal_font_definitions_drops_unused_default_fonts() {
        let defs = build_minimal_font_definitions("segoe_ui", egui::FontData::from_static(&[]));
        assert!(defs.font_data.contains_key("segoe_ui"));
        assert!(!defs.font_data.contains_key("Ubuntu-Light"));
        assert!(!defs.font_data.contains_key("Hack"));
        assert_eq!(
            defs.families
                .get(&egui::FontFamily::Proportional)
                .and_then(|v| v.first())
                .map(String::as_str),
            Some("segoe_ui")
        );
        assert_eq!(
            defs.families
                .get(&egui::FontFamily::Monospace)
                .and_then(|v| v.first())
                .map(String::as_str),
            Some("segoe_ui")
        );
    }

    #[test]
    fn fallback_font_candidates_route_scripts_lazily() {
        assert_eq!(fallback_font_candidates('🎮')[0].1, "seguiemj.ttf");
        assert_eq!(fallback_font_candidates('あ')[0].1, "YuGothR.ttc");
        assert_eq!(fallback_font_candidates('한')[0].1, "malgun.ttf");
        assert_eq!(fallback_font_candidates('漢')[0].1, "msyh.ttc");
        assert_eq!(fallback_font_candidates('م')[0].1, "Nirmala.ttf");
        assert_eq!(fallback_font_candidates('Ω')[0].1, "seguisym.ttf");
    }
}
