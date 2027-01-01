//! Local Steam Downloads & Updates Monitor card (auto-collapses to 0px when idle).

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Role, Sense, Vec2, WidgetInfo, pos2};

use crate::i18n::{UiText, format_bytes_gb};

use super::theme::{
    BENTO_CARD_RADIUS, Palette, accent_palette, draw_liquid_glass_card, draw_liquid_pill,
    lerp_color, singleline_layout_job,
};
use super::{UiState, icons};

const DOWNLOAD_CARD_HEIGHT: f32 = 58.0;
const DOWNLOAD_GAP: f32 = 6.0;

/// Renders up to 2 active Steam downloads/updates. Returns `true` when at least one card rendered.
pub fn render_downloads_section(ui: &mut egui::Ui, state: &UiState) -> bool {
    let downloads = &state.local_steam.active_downloads;
    if downloads.is_empty() {
        return false;
    }

    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let width = ui.available_width();
    let visible = downloads.iter().take(2).collect::<Vec<_>>();
    for (idx, dl) in visible.iter().enumerate() {
        let (card_rect, resp) =
            ui.allocate_exact_size(Vec2::new(width, DOWNLOAD_CARD_HEIGHT), Sense::hover());
        let label = format!("{} {}", text.downloads_title, dl.name);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, label.clone()));

        draw_liquid_glass_card(
            ui.painter(),
            card_rect,
            BENTO_CARD_RADIUS.saturating_sub(4),
            0.0,
            widget_style,
            native_blur,
            transparency,
        );

        let painter = ui.painter();
        let inner = card_rect.shrink2(Vec2::new(12.0, 8.0));
        let top_y = inner.top() + 8.0;

        let ico_rect = Rect::from_min_size(pos2(inner.left(), top_y - 6.5), Vec2::splat(13.0));
        let ico_col = if dl.paused {
            Palette::STATUS_AWAY
        } else {
            accent.primary
        };
        icons::download_arrow(painter, ico_rect, ico_col);

        let ratio = dl.progress_ratio().clamp(0.0, 1.0);
        let pct_text = format!("{}%", (ratio * 100.0).round() as u32);
        let pct_galley = painter.layout_no_wrap(
            pct_text,
            FontId::proportional(10.5),
            if dl.paused {
                Palette::STATUS_AWAY
            } else {
                accent.pill_text
            },
        );
        let pct_x = inner.right() - pct_galley.size().x;
        painter.galley(
            pos2(pct_x, top_y - pct_galley.size().y * 0.5),
            pct_galley,
            accent.pill_text,
        );

        // Status pill (Paused / Staging)
        let mut name_right = pct_x - 8.0;
        let status_opt = if dl.paused {
            Some((
                text.download_paused,
                Palette::WARN_BG,
                Palette::WARN_BORDER,
                Palette::WARN_TEXT,
            ))
        } else if dl.is_staging() {
            Some((
                text.download_staging,
                Palette::INFO_BG,
                Palette::INFO_BORDER,
                Palette::INFO_TEXT,
            ))
        } else {
            None
        };
        if let Some((status_txt, bg, border, fg)) = status_opt {
            let sg = painter.layout_no_wrap(status_txt.to_owned(), FontId::proportional(8.0), fg);
            let sw = sg.size().x + 10.0;
            let sr = Rect::from_min_size(pos2(name_right - sw, top_y - 7.0), Vec2::new(sw, 14.0));
            draw_liquid_pill(painter, sr, 7, bg, border);
            painter.galley(
                pos2(sr.left() + 5.0, sr.center().y - sg.size().y * 0.5),
                sg,
                fg,
            );
            name_right = sr.left() - 6.0;
        }

        let name_x = ico_rect.right() + 7.0;
        let name_job = singleline_layout_job(
            &dl.name,
            FontId::proportional(11.4),
            Palette::TEXT_PRIMARY,
            (name_right - name_x).max(40.0),
        );
        let name_galley = painter.layout_job(name_job);
        painter.galley(
            pos2(name_x, top_y - name_galley.size().y * 0.5),
            name_galley,
            Palette::TEXT_PRIMARY,
        );

        // Progress bar
        let bar_rect = Rect::from_min_max(
            pos2(inner.left(), top_y + 12.0),
            pos2(inner.right(), top_y + 19.0),
        );
        painter.rect_filled(
            bar_rect,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(255, 255, 255, 22),
        );
        if ratio > 0.005 {
            let fill_w = (bar_rect.width() * ratio).max(6.0);
            let fill_rect =
                Rect::from_min_size(bar_rect.left_top(), Vec2::new(fill_w, bar_rect.height()));
            let c1 = if dl.paused {
                Palette::STATUS_AWAY
            } else {
                accent.deep
            };
            let c2 = if dl.paused {
                lerp_color(Palette::STATUS_AWAY, Color32::WHITE, 0.25)
            } else {
                accent.light
            };
            painter.rect_filled(fill_rect, CornerRadius::same(4), lerp_color(c1, c2, 0.5));
        }

        // Bottom caption: remaining GB
        let rem = dl.remaining_bytes();
        let rem_str = if rem > 0 {
            format!(
                "{} {}",
                format_bytes_gb(text.lang, rem),
                text.download_left_suffix
            )
        } else {
            text.download_staging.to_owned()
        };
        painter.text(
            pos2(inner.left(), inner.bottom()),
            Align2::LEFT_BOTTOM,
            rem_str,
            FontId::proportional(8.8),
            Palette::TEXT_MUTED,
        );

        if idx + 1 < visible.len() {
            ui.add_space(DOWNLOAD_GAP);
        }
    }

    true
}
