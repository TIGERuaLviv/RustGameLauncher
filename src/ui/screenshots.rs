//! Recent Steam Screenshots strip with rounded 16:9 thumbnails, 1-click clipboard copy,
//! and right-click open file/folder menu.

use egui::{
    Align2, Color32, CornerRadius, FontId, Image, Rect, Role, Sense, Stroke, StrokeKind, Vec2,
    WidgetInfo, pos2,
};

use crate::i18n::UiText;
use crate::worker::AssetKey;

use super::theme::{
    BENTO_CARD_RADIUS, Palette, accent_palette, draw_liquid_glass_card, draw_monogram_tile,
    show_frosted_tooltip_body,
};
use super::{UiIntent, UiState, icons};

/// Fixed logical height of the Recent Screenshots strip card.
pub const SCREENSHOTS_CARD_HEIGHT: f32 = 104.0;

/// Renders up to 4 recent local Steam screenshot thumbnails.
pub fn render_screenshots_card(ui: &mut egui::Ui, state: &UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let width = ui.available_width();
    let (card_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, SCREENSHOTS_CARD_HEIGHT), Sense::hover());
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
    icons::camera(ui.painter(), ico_rect, accent.primary);
    ui.painter().text(
        pos2(ico_rect.right() + 6.0, header_y),
        Align2::LEFT_CENTER,
        text.screenshots_title,
        FontId::proportional(9.8),
        Palette::TEXT_SECTION,
    );

    if let Some(dir) = &state.local_steam.screenshots_dir {
        let folder_rect = Rect::from_min_size(
            pos2(inner.right() - 18.0, header_y - 9.0),
            Vec2::splat(18.0),
        );
        let f_resp = ui.interact(
            folder_rect,
            ui.scope_id().with("shots_open_dir"),
            Sense::click(),
        );
        f_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.menu_open_folder));
        icons::folder(
            ui.painter(),
            folder_rect.shrink(2.0),
            if f_resp.hovered() {
                Color32::WHITE
            } else {
                Palette::TEXT_SECONDARY
            },
        );
        if f_resp
            .on_hover_ui(|ui| show_frosted_tooltip_body(ui, text.menu_open_folder, None))
            .clicked()
        {
            intents.push(UiIntent::OpenLocalPath(dir.clone()));
        }
    }

    let shots = &state.local_steam.recent_screenshots;
    if shots.is_empty() {
        ui.painter().text(
            pos2(inner.center().x, inner.center().y + 10.0),
            Align2::CENTER_CENTER,
            text.screenshots_empty,
            FontId::proportional(10.0),
            Palette::TEXT_MUTED,
        );
        return;
    }

    let gap = 7.0;
    let thumb_w = ((inner.width() - gap * 3.0) / 4.0).max(64.0);
    let thumb_h = (inner.bottom() - (inner.top() + 23.0)).clamp(44.0, 60.0);
    let start_y = inner.top() + 23.0;

    for (idx, shot) in shots.iter().take(4).enumerate() {
        let rect = Rect::from_min_size(
            pos2(inner.left() + idx as f32 * (thumb_w + gap), start_y),
            Vec2::new(thumb_w, thumb_h),
        );
        let resp = ui.interact(
            rect,
            ui.scope_id().with(("screenshot_thumb", idx, shot.app_id)),
            Sense::click(),
        );
        let game_name = state
            .owned_game_names
            .get(&shot.app_id)
            .cloned()
            .unwrap_or_else(|| format!("App {}", shot.app_id));
        let a11y_label = format!("{} {}", text.screenshots_title, game_name);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, a11y_label.clone()));

        if let Some(tex) = state.textures.get(&AssetKey::Screenshot(shot.path.clone())) {
            Image::new(tex)
                .corner_radius(CornerRadius::same(8))
                .fit_to_exact_size(rect.size())
                .paint_at(ui, rect);
        } else {
            draw_monogram_tile(ui.painter(), rect, 8, &game_name, shot.app_id);
        }
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(
                if resp.hovered() { 1.4 } else { 1.0 },
                if resp.hovered() {
                    accent.primary
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 36)
                },
            ),
            StrokeKind::Inside,
        );

        let resp = resp.on_hover_ui(|ui| {
            show_frosted_tooltip_body(ui, &game_name, Some(text.screenshots_click_hint));
        });
        if resp.clicked() {
            intents.push(UiIntent::CopyImageToClipboard(shot.path.clone()));
        }

        let shot_path = shot.path.clone();
        resp.context_menu(|ui| {
            ui.set_min_width(156.0);
            if ui.button(text.menu_open_file).clicked() {
                intents.push(UiIntent::OpenLocalPath(shot_path.clone()));
                ui.close();
            }
            if let Some(parent) = shot_path.parent()
                && ui.button(text.menu_open_folder).clicked()
            {
                intents.push(UiIntent::OpenLocalPath(parent.to_path_buf()));
                ui.close();
            }
        });
    }
}
