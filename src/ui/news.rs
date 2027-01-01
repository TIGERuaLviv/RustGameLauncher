//! Game News & Patches Bento card displaying official announcements for recent/Quick Launch games.

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Role, Sense, Vec2, WidgetInfo, pos2};

use crate::i18n::{UiText, format_relative_updated};

use super::theme::{
    BENTO_CARD_RADIUS, Palette, accent_palette, draw_liquid_glass_card, draw_liquid_pill,
    draw_skeleton_rect, show_frosted_tooltip_body, singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Fixed logical height of the Game News & Patches card.
pub const NEWS_CARD_HEIGHT: f32 = 120.0;

/// Renders up to 3 official Steam news / patch note rows.
pub fn render_news_card(ui: &mut egui::Ui, state: &UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let width = ui.available_width();
    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(width, NEWS_CARD_HEIGHT), Sense::hover());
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
    icons::newspaper(ui.painter(), ico_rect, accent.primary);
    ui.painter().text(
        pos2(ico_rect.right() + 6.0, header_y),
        Align2::LEFT_CENTER,
        text.news_title,
        FontId::proportional(9.8),
        Palette::TEXT_SECTION,
    );

    let Some(dashboard) = &state.dashboard else {
        for idx in 0..3 {
            let row = Rect::from_min_size(
                pos2(inner.left(), inner.top() + 24.0 + idx as f32 * 25.0),
                Vec2::new(inner.width(), 20.0),
            );
            draw_skeleton_rect(ui.painter(), row, 6, ui.input(|i| i.time));
        }
        return;
    };

    if dashboard.game_news.is_empty() {
        ui.painter().text(
            pos2(inner.center().x, inner.center().y + 10.0),
            Align2::CENTER_CENTER,
            text.news_empty,
            FontId::proportional(10.2),
            Palette::TEXT_MUTED,
        );
        return;
    }

    let row_h = 24.0;
    let row_gap = 3.0;
    let start_y = inner.top() + 22.0;

    for (idx, item) in dashboard.game_news.iter().take(3).enumerate() {
        let row_rect = Rect::from_min_size(
            pos2(inner.left() - 4.0, start_y + idx as f32 * (row_h + row_gap)),
            Vec2::new(inner.width() + 8.0, row_h),
        );
        let resp = ui.interact(
            row_rect,
            ui.scope_id().with(("game_news_row", idx, item.app_id)),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, item.title.clone()));

        if resp.hovered() {
            ui.painter().rect_filled(
                row_rect,
                CornerRadius::same(7),
                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
            );
        }

        let painter = ui.painter();
        let tag_job = singleline_layout_job(
            &item.game_name,
            FontId::proportional(8.0),
            accent.pill_text,
            92.0,
        );
        let tag_galley = painter.layout_job(tag_job);
        let tag_w = (tag_galley.size().x + 10.0).min(102.0);
        let tag_rect = Rect::from_min_size(
            pos2(row_rect.left() + 5.0, row_rect.center().y - 7.5),
            Vec2::new(tag_w, 15.0),
        );
        draw_liquid_pill(painter, tag_rect, 6, accent.pill_bg, accent.pill_border);
        painter
            .with_clip_rect(tag_rect.shrink2(Vec2::new(3.0, 0.0)))
            .galley(
                pos2(
                    tag_rect.left() + 5.0,
                    tag_rect.center().y - tag_galley.size().y * 0.5,
                ),
                tag_galley,
                accent.pill_text,
            );

        let age_str = format_relative_updated(text.lang, state.now_utc, item.published_at_utc)
            .replace("Оновлено ", "")
            .replace("Updated ", "")
            .replace("Live • ", "");
        let age_galley =
            painter.layout_no_wrap(age_str, FontId::proportional(8.2), Palette::TEXT_MUTED);
        let age_x = row_rect.right() - 5.0 - age_galley.size().x;
        painter.galley(
            pos2(age_x, row_rect.center().y - age_galley.size().y * 0.5),
            age_galley,
            Palette::TEXT_MUTED,
        );

        let title_x = tag_rect.right() + 7.0;
        let title_max_w = (age_x - 8.0 - title_x).max(40.0);
        let title_job = singleline_layout_job(
            &item.title,
            FontId::proportional(10.0),
            if resp.hovered() {
                Color32::WHITE
            } else {
                Palette::TEXT_PRIMARY
            },
            title_max_w,
        );
        let title_galley = painter.layout_job(title_job);
        painter.galley(
            pos2(title_x, row_rect.center().y - title_galley.size().y * 0.5),
            title_galley,
            Palette::TEXT_PRIMARY,
        );

        let resp = resp.on_hover_ui(|ui| {
            show_frosted_tooltip_body(ui, &item.title, Some(&item.url));
        });
        if resp.clicked() {
            intents.push(UiIntent::OpenExternalUrl(item.url.clone()));
        }
    }
}
