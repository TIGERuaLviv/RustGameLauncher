//! Dynamic «Now Playing» Live Activity capsule with ticking session duration,
//! pulsing live dot, concurrent players pill, and quick Steam action buttons.

use egui::{
    Color32, CornerRadius, FontId, Image, Rect, RichText, Role, Sense, Stroke, StrokeKind, Vec2,
    WidgetInfo, pos2,
};

use crate::i18n::{UiText, format_concurrent_players, format_duration_compact};
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    Palette, accent_palette, draw_liquid_glass_card, draw_liquid_pill, draw_monogram_tile,
    lerp_color, show_frosted_tooltip_body, singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Logical height of the Live Activity capsule.
pub const NOW_PLAYING_HEIGHT: f32 = 44.0;

/// Renders the «Now Playing» Live Activity banner if an active gaming session is detected.
/// Returns `true` when rendered so the parent layout knows whether to add section spacing.
pub fn render_now_playing_banner(
    ui: &mut egui::Ui,
    state: &UiState,
    intents: &mut Vec<UiIntent>,
) -> bool {
    let Some(dashboard) = &state.dashboard else {
        return false;
    };
    let Some(session) = &dashboard.now_playing else {
        return false;
    };

    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let width = ui.available_width();
    let (card_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, NOW_PLAYING_HEIGHT), Sense::hover());

    let hover_any = ui.rect_contains_pointer(card_rect);
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(ui.scope_id().with("now_playing_hover"), hover_any, 0.14);

    draw_liquid_glass_card(
        ui.painter(),
        card_rect,
        15,
        hover_t * 0.6,
        widget_style,
        native_blur,
        transparency,
    );
    // Subtle accent luminous rim for Live Activity presence
    ui.painter().rect_stroke(
        card_rect,
        CornerRadius::same(15),
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(
                accent.primary.r(),
                accent.primary.g(),
                accent.primary.b(),
                (70.0 + hover_t * 50.0).round() as u8,
            ),
        ),
        StrokeKind::Inside,
    );

    // Cover thumbnail (left)
    let thumb_rect = Rect::from_min_size(
        pos2(card_rect.left() + 8.0, card_rect.center().y - 14.0),
        Vec2::new(36.0, 28.0),
    );
    if let Some(tex) = state
        .textures
        .get(&AssetKey::GameBanner(session.app_id))
        .or_else(|| state.textures.get(&AssetKey::GameCover(session.app_id)))
    {
        Image::new(tex)
            .corner_radius(CornerRadius::same(6))
            .fit_to_exact_size(thumb_rect.size())
            .paint_at(ui, thumb_rect);
    } else {
        draw_monogram_tile(
            ui.painter(),
            thumb_rect,
            6,
            &session.game_name,
            session.app_id,
        );
    }

    // Quick action buttons on the right
    let mut right_edge = card_rect.right() - 8.0;
    let btn_size = 24.0;
    let has_shots = state.local_steam.screenshots_dir.is_some();

    if has_shots && let Some(shots_dir) = &state.local_steam.screenshots_dir {
        let shots_rect = Rect::from_min_size(
            pos2(right_edge - btn_size, card_rect.center().y - btn_size * 0.5),
            Vec2::splat(btn_size),
        );
        let resp = ui.interact(
            shots_rect,
            ui.scope_id().with("np_shots_btn"),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.now_playing_shots_btn));
        draw_icon_action_btn(ui.painter(), shots_rect, resp.hovered(), accent.primary);
        icons::camera(
            ui.painter(),
            shots_rect.shrink(5.5),
            if resp.hovered() {
                Color32::WHITE
            } else {
                Palette::TEXT_SECONDARY
            },
        );
        let resp = resp.on_hover_ui(|ui| {
            show_frosted_tooltip_body(ui, text.now_playing_shots_btn, Some(text.menu_open_folder));
        });
        if resp.clicked() {
            intents.push(UiIntent::OpenLocalPath(shots_dir.clone()));
        }
        right_edge = shots_rect.left() - 5.0;
    }

    // Store button
    let store_rect = Rect::from_min_size(
        pos2(right_edge - btn_size, card_rect.center().y - btn_size * 0.5),
        Vec2::splat(btn_size),
    );
    let store_resp = ui.interact(
        store_rect,
        ui.scope_id().with("np_store_btn"),
        Sense::click(),
    );
    store_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.now_playing_store_btn));
    draw_icon_action_btn(
        ui.painter(),
        store_rect,
        store_resp.hovered(),
        accent.primary,
    );
    icons::store_bag(
        ui.painter(),
        store_rect.shrink(5.5),
        if store_resp.hovered() {
            Color32::WHITE
        } else {
            Palette::TEXT_SECONDARY
        },
    );
    let store_link = SteamLink::StorePage(session.app_id);
    let store_resp = store_resp.on_hover_ui(|ui| {
        show_frosted_tooltip_body(
            ui,
            text.menu_store_page,
            store_link.to_url().ok().as_deref(),
        );
    });
    if store_resp.clicked() {
        intents.push(UiIntent::OpenSteamLink(store_link));
    }
    right_edge = store_rect.left() - 5.0;

    // Achievements button
    let ach_rect = Rect::from_min_size(
        pos2(right_edge - btn_size, card_rect.center().y - btn_size * 0.5),
        Vec2::splat(btn_size),
    );
    let ach_resp = ui.interact(ach_rect, ui.scope_id().with("np_ach_btn"), Sense::click());
    ach_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.achievements_label));
    draw_icon_action_btn(ui.painter(), ach_rect, ach_resp.hovered(), accent.primary);
    icons::trophy(
        ui.painter(),
        ach_rect.shrink(5.5),
        if ach_resp.hovered() {
            Palette::ACCENT_GOLD
        } else {
            lerp_color(Palette::ACCENT_GOLD, Palette::TEXT_SECONDARY, 0.35)
        },
    );
    let ach_link = SteamLink::GameAchievements {
        steam_id64: dashboard.profile.steam_id64,
        app_id: session.app_id,
    };
    let ach_resp = ach_resp.on_hover_ui(|ui| {
        show_frosted_tooltip_body(
            ui,
            text.achievements_label,
            ach_link.to_url().ok().as_deref(),
        );
    });
    if ach_resp.clicked() {
        intents.push(UiIntent::OpenSteamLink(ach_link));
    }
    right_edge = ach_rect.left() - 8.0;

    // Clickable main info region (launches/focuses game in Steam)
    let info_rect = Rect::from_min_max(card_rect.left_top(), pos2(right_edge, card_rect.bottom()));
    let info_resp = ui.interact(
        info_rect,
        ui.scope_id().with(("now_playing_main", session.app_id)),
        Sense::click(),
    );
    let a11y_label = format!("{} {}", text.playing_now_prefix, session.game_name);
    info_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, a11y_label.clone()));

    let text_left = thumb_rect.right() + 9.0;
    let max_text_w = (right_edge - text_left).max(40.0);

    // Top line: pulsing live green dot + game name
    let pulse = ((ui.input(|i| i.time) * 3.2).sin() * 0.5 + 0.5) as f32;
    let dot_c = pos2(text_left + 4.0, card_rect.top() + 14.0);
    let painter = ui.painter();
    painter.circle_filled(
        dot_c,
        3.2 + pulse * 2.4,
        Color32::from_rgba_unmultiplied(74, 222, 128, (35.0 + pulse * 45.0).round() as u8),
    );
    painter.circle_filled(dot_c, 3.0, Palette::STATUS_ONLINE);

    let name_x = dot_c.x + 8.0;
    let name_job = singleline_layout_job(
        &session.game_name,
        FontId::proportional(11.8),
        Palette::TEXT_PRIMARY,
        (right_edge - name_x).max(28.0),
    );
    let name_galley = painter.layout_job(name_job);
    painter.galley(
        pos2(name_x, dot_c.y - name_galley.size().y * 0.5),
        name_galley,
        Palette::TEXT_PRIMARY,
    );

    // Bottom line: PLAYING badge • ticking session duration • optional concurrent players
    let elapsed_secs = state.now_utc.saturating_sub(session.started_at_utc).max(0);
    let dur_str = format_duration_compact(text.lang, elapsed_secs);

    let sub_y = card_rect.bottom() - 13.0;
    let badge_galley = painter.layout_no_wrap(
        text.now_playing_badge.to_owned(),
        FontId::proportional(7.6),
        Palette::STATUS_ONLINE_TEXT,
    );
    let badge_w = badge_galley.size().x + 8.0;
    let badge_rect = Rect::from_min_size(pos2(text_left, sub_y - 6.5), Vec2::new(badge_w, 13.0));
    draw_liquid_pill(
        painter,
        badge_rect,
        6,
        Palette::STATUS_ONLINE_BG,
        Palette::STATUS_ONLINE_BORDER,
    );
    painter.galley(
        pos2(
            badge_rect.left() + 4.0,
            badge_rect.center().y - badge_galley.size().y * 0.5,
        ),
        badge_galley,
        Palette::STATUS_ONLINE_TEXT,
    );

    let mut meta_text = dur_str;
    if eff_cfg.show_concurrent_players
        && let Some(cnt) = session.concurrent_players
    {
        meta_text.push_str(" • ");
        meta_text.push_str(&format_concurrent_players(text.lang, cnt));
    }
    let meta_x = badge_rect.right() + 6.0;
    let meta_w = (max_text_w - badge_w - 6.0).max(20.0);
    let meta_job = singleline_layout_job(
        meta_text,
        FontId::proportional(8.8),
        Palette::TEXT_SECONDARY,
        meta_w,
    );
    let meta_galley = painter.layout_job(meta_job);
    painter.galley(
        pos2(meta_x, sub_y - meta_galley.size().y * 0.5),
        meta_galley,
        Palette::TEXT_SECONDARY,
    );

    let run_link = SteamLink::RunGame(session.app_id);
    let info_resp = info_resp.on_hover_ui(|ui| {
        ui.label(
            RichText::new(format!("{} {}", text.playing_now_prefix, session.game_name))
                .size(11.0)
                .strong()
                .color(Palette::TEXT_PRIMARY),
        );
        ui.label(
            RichText::new(text.launch_tooltip_title)
                .size(9.2)
                .color(Palette::TEXT_SECONDARY),
        );
    });
    if info_resp.clicked() {
        intents.push(UiIntent::OpenSteamLink(run_link));
    }

    true
}

fn draw_icon_action_btn(painter: &egui::Painter, rect: Rect, hovered: bool, accent: Color32) {
    let fill = if hovered {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 44)
    } else {
        Palette::SUBTLE_TILE_BG
    };
    let border = if hovered {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140)
    } else {
        Palette::SUBTLE_TILE_BORDER
    };
    draw_liquid_pill(painter, rect, 7, fill, border);
}
