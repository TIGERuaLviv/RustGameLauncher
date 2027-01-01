//! Rare & Latest Achievements Showcase + Perfect Games (100%) Bento card.

use egui::{
    Align2, Color32, CornerRadius, FontId, Image, Rect, Role, Sense, Stroke, StrokeKind, Vec2,
    WidgetInfo, pos2,
};

use crate::i18n::UiText;
use crate::models::AchievementHighlight;
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    BENTO_CARD_RADIUS, Palette, accent_palette, draw_liquid_glass_card, draw_liquid_pill,
    show_frosted_tooltip_body, singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Fixed logical height of the Rare & Latest Achievements Showcase card.
pub const ACH_SHOWCASE_HEIGHT: f32 = 108.0;

/// Renders the Achievements Showcase Bento card (Perfect Games counter + Rarest / Latest tiles).
pub fn render_achievements_showcase_card(
    ui: &mut egui::Ui,
    state: &UiState,
    intents: &mut Vec<UiIntent>,
) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let width = ui.available_width();
    let (card_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, ACH_SHOWCASE_HEIGHT), Sense::hover());
    draw_liquid_glass_card(
        ui.painter(),
        card_rect,
        BENTO_CARD_RADIUS,
        0.0,
        widget_style,
        native_blur,
        transparency,
    );

    let inner = card_rect.shrink2(Vec2::new(12.0, 10.0));
    let header_y = inner.top() + 7.5;
    let ico_rect = Rect::from_min_size(pos2(inner.left(), header_y - 6.5), Vec2::splat(13.0));
    icons::trophy(ui.painter(), ico_rect, Palette::ACCENT_GOLD);
    ui.painter().text(
        pos2(ico_rect.right() + 6.0, header_y),
        Align2::LEFT_CENTER,
        text.rare_ach_title,
        FontId::proportional(9.8),
        Palette::TEXT_SECTION,
    );

    let Some(dashboard) = &state.dashboard else {
        return;
    };
    let showcase = &dashboard.achievement_showcase;
    let steam_id64 = dashboard.profile.steam_id64;

    if showcase.perfect_games_count > 0 {
        let badge_txt = format!(
            "100% • {} {}",
            showcase.perfect_games_count, text.rare_ach_perfect_suffix
        );
        let bg =
            ui.painter()
                .layout_no_wrap(badge_txt, FontId::proportional(8.4), Palette::ACCENT_GOLD);
        let bw = bg.size().x + 12.0;
        let br = Rect::from_min_size(
            pos2(inner.right() - bw, header_y - 8.0),
            Vec2::new(bw, 16.0),
        );
        draw_liquid_pill(
            ui.painter(),
            br,
            8,
            Color32::from_rgba_unmultiplied(251, 191, 36, 36),
            Color32::from_rgba_unmultiplied(251, 191, 36, 118),
        );
        ui.painter().galley(
            pos2(br.left() + 6.0, br.center().y - bg.size().y * 0.5),
            bg,
            Palette::ACCENT_GOLD,
        );
    }

    use crate::config::AchievementMode::*;
    let mode = eff_cfg.achievement_mode;
    let slots = showcase.tiles(mode);
    if slots.iter().all(Option::is_none) {
        ui.painter().text(
            pos2(inner.center().x, inner.center().y + 10.0),
            Align2::CENTER_CENTER,
            if showcase.highlights.is_empty() {
                text.rare_ach_empty
            } else {
                text.ach_no_stats
            },
            FontId::proportional(10.0),
            Palette::TEXT_MUTED,
        );
        return;
    }

    let body_top = inner.top() + 24.0;
    let tile_h = (inner.bottom() - body_top).max(52.0);
    let both = slots.iter().all(Option::is_some);
    let width = if both {
        (inner.width() - 8.0) * 0.5
    } else {
        inner.width()
    };
    for (idx, slot) in slots.into_iter().enumerate() {
        let Some(hl) = slot else { continue };
        let x = if both && idx == 1 {
            inner.right() - width
        } else {
            inner.left()
        };
        let rect = Rect::from_min_size(pos2(x, body_top), Vec2::new(width, tile_h));
        let label = match mode {
            Mixed if idx == 1 => text.rare_ach_latest_lbl,
            Latest => text.rare_ach_latest_lbl,
            Popular => text.ach_popular,
            _ => text.rare_ach_rarest_lbl,
        };
        let (salt, tint, bg, border, fg) = if idx == 0 {
            (
                "ach_first",
                accent.primary,
                accent.pill_bg,
                accent.pill_border,
                accent.pill_text,
            )
        } else {
            (
                "ach_second",
                Palette::ACCENT_BLUE,
                Palette::INFO_BG,
                Palette::INFO_BORDER,
                Palette::INFO_TEXT,
            )
        };
        render_highlight_tile(
            ui, rect, salt, label, hl, steam_id64, state, tint, bg, border, fg, text, intents,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn render_highlight_tile(
    ui: &mut egui::Ui,
    rect: Rect,
    salt: &str,
    tag_label: &str,
    hl: &AchievementHighlight,
    steam_id64: u64,
    state: &UiState,
    icon_tint: Color32,
    pill_bg: Color32,
    pill_border: Color32,
    pill_fg: Color32,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    let resp = ui.interact(rect, ui.scope_id().with((salt, hl.app_id)), Sense::click());
    let a11y_label = format!("{tag_label}: {} ({})", hl.display_name, hl.game_name);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, a11y_label.clone()));

    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(11),
        if resp.hovered() {
            Color32::from_rgba_unmultiplied(255, 255, 255, 24)
        } else {
            Palette::SUBTLE_TILE_BG
        },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(
            1.0,
            if resp.hovered() {
                Palette::CARD_BORDER_HOVER
            } else {
                Palette::SUBTLE_TILE_BORDER
            },
        ),
        StrokeKind::Inside,
    );

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 9.0, rect.center().y - 16.0),
        Vec2::splat(32.0),
    );
    let icon_tex = hl.icon_url.as_ref().and_then(|_| {
        state
            .textures
            .get(&AssetKey::AchievementIcon(hl.app_id, hl.api_name.clone()))
    });
    if let Some(tex) = icon_tex {
        Image::new(tex)
            .corner_radius(CornerRadius::same(7))
            .fit_to_exact_size(icon_rect.size())
            .paint_at(ui, icon_rect);
    } else {
        painter.rect_filled(
            icon_rect,
            CornerRadius::same(7),
            Color32::from_rgba_unmultiplied(icon_tint.r(), icon_tint.g(), icon_tint.b(), 38),
        );
        icons::trophy(painter, icon_rect.shrink(6.5), icon_tint);
    }

    let text_left = icon_rect.right() + 8.0;
    let right_edge = rect.right() - 8.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 3.0),
        pos2(right_edge, rect.bottom() - 3.0),
    );
    let clipped = painter.with_clip_rect(text_clip);

    // Top tiny label + optional rarity percentage pill
    let mut lbl_right = right_edge;
    if let Some(x10) = hl.global_percent_x10 {
        let pct = format!("{:.1}%", f32::from(x10) / 10.0);
        let pg = painter.layout_no_wrap(pct, FontId::proportional(7.8), pill_fg);
        let pw = pg.size().x + 8.0;
        let pr = Rect::from_min_size(pos2(right_edge - pw, rect.top() + 6.5), Vec2::new(pw, 13.0));
        draw_liquid_pill(painter, pr, 5, pill_bg, pill_border);
        clipped.galley(
            pos2(pr.left() + 4.0, pr.center().y - pg.size().y * 0.5),
            pg,
            pill_fg,
        );
        lbl_right = pr.left() - 4.0;
    }
    let tag_job = singleline_layout_job(
        tag_label,
        FontId::proportional(7.8),
        Palette::TEXT_MUTED,
        (lbl_right - text_left).max(20.0),
    );
    let tag_galley = painter.layout_job(tag_job);
    clipped.galley(
        pos2(text_left, rect.top() + 7.5),
        tag_galley,
        Palette::TEXT_MUTED,
    );

    // Achievement title
    let name_job = singleline_layout_job(
        &hl.display_name,
        FontId::proportional(10.6),
        Palette::TEXT_PRIMARY,
        (right_edge - text_left).max(24.0),
    );
    let name_galley = painter.layout_job(name_job);
    clipped.galley(
        pos2(text_left, rect.top() + 24.5),
        name_galley,
        Palette::TEXT_PRIMARY,
    );

    // Game name
    let game_job = singleline_layout_job(
        &hl.game_name,
        FontId::proportional(8.6),
        Palette::TEXT_SECONDARY,
        (right_edge - text_left).max(24.0),
    );
    let game_galley = painter.layout_job(game_job);
    clipped.galley(
        pos2(text_left, rect.bottom() - 16.0),
        game_galley,
        Palette::TEXT_SECONDARY,
    );

    let link = SteamLink::GameAchievements {
        steam_id64,
        app_id: hl.app_id,
    };
    let resp = resp.on_hover_ui(|ui| {
        show_frosted_tooltip_body(ui, &hl.display_name, Some(text.achievements_label));
    });
    if resp.clicked() {
        intents.push(UiIntent::OpenSteamLink(link));
    }
}
