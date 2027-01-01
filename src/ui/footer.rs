//! Block E — Footer status bar with version, live API health dot, relative update time,
//! deep-link active badge, manual Refresh button, and Settings gear button.

use egui::{Color32, CornerRadius, FontId, Rect, Role, Sense, Vec2, WidgetInfo, pos2};

use crate::APP_VERSION;
use crate::config::WidgetStyle;
use crate::i18n::{UiText, connection_status_label};
use crate::models::ConnectionStatus;

use super::theme::{
    Palette, draw_floating_pill, draw_liquid_pill, draw_shadowed_galley, format_relative_updated,
    show_frosted_tooltip_body, singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

const FOOTER_HEIGHT: f32 = 28.0;

/// Renders Block E (footer status line, deep-link pill, Refresh & Settings buttons).
pub fn render_footer(ui: &mut egui::Ui, state: &UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let widget_style = eff_cfg.widget_style;
    let is_floating = widget_style == WidgetStyle::AppleFloating;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FOOTER_HEIGHT), Sense::hover());

    let center_y = rect.center().y;
    let locked_desktop = state.config.window_pin_mode == crate::config::WindowPinMode::PinToDesktop;

    let badge_right_anchor = if locked_desktop {
        rect.right()
    } else {
        let settings_rect = Rect::from_min_size(
            pos2(rect.right() - 22.0, center_y - 11.0),
            Vec2::splat(22.0),
        );
        let refresh_rect = Rect::from_min_size(
            pos2(settings_rect.left() - 26.0, center_y - 11.0),
            Vec2::splat(22.0),
        );

        let settings_resp = ui.interact(
            settings_rect,
            ui.scope_id().with("footer_settings"),
            Sense::click(),
        );
        settings_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.open_settings));
        if is_floating {
            let fill = if settings_resp.hovered() {
                Color32::from_rgba_unmultiplied(36, 46, 64, 176)
            } else {
                Color32::from_rgba_unmultiplied(18, 24, 36, 120)
            };
            let border = if settings_resp.hovered() {
                Palette::CARD_BORDER_HOVER
            } else {
                Palette::CARD_BORDER
            };
            draw_floating_pill(ui.painter(), settings_rect, 7, fill, border, false);
        } else if settings_resp.hovered() {
            ui.painter().rect_filled(
                settings_rect,
                CornerRadius::same(7),
                Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            );
        }
        icons::gear(
            ui.painter(),
            settings_rect.shrink(3.5),
            if settings_resp.hovered() {
                Palette::TEXT_PRIMARY
            } else {
                Palette::TEXT_SECONDARY
            },
        );
        let settings_resp =
            settings_resp.on_hover_ui(|ui| show_frosted_tooltip_body(ui, text.open_settings, None));
        if settings_resp.clicked() {
            intents.push(UiIntent::OpenSettings {
                focus_quick_launch: false,
            });
        }

        let refresh_enabled =
            !state.is_refreshing && state.config.is_configured() && !state.demo_mode;
        let refresh_resp = ui.interact(
            refresh_rect,
            ui.scope_id().with("footer_refresh"),
            if refresh_enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        refresh_resp
            .widget_info(|| WidgetInfo::labeled(Role::Button, refresh_enabled, text.refresh_a11y));
        if is_floating {
            let fill = if refresh_resp.hovered() && refresh_enabled {
                Color32::from_rgba_unmultiplied(36, 46, 64, 176)
            } else {
                Color32::from_rgba_unmultiplied(18, 24, 36, 110)
            };
            let border = if refresh_resp.hovered() && refresh_enabled {
                Palette::CARD_BORDER_HOVER
            } else {
                Palette::CARD_BORDER
            };
            draw_floating_pill(ui.painter(), refresh_rect, 7, fill, border, false);
        } else if refresh_resp.hovered() && refresh_enabled {
            ui.painter().rect_filled(
                refresh_rect,
                CornerRadius::same(7),
                Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            );
        }
        let spin_angle = if state.is_refreshing {
            ui.ctx().request_repaint();
            (ui.input(|i| i.time) * 5.0) as f32
        } else {
            0.0
        };
        icons::refresh(
            ui.painter(),
            refresh_rect.shrink(3.5),
            spin_angle,
            if refresh_enabled {
                if refresh_resp.hovered() {
                    Palette::TEXT_PRIMARY
                } else {
                    Palette::TEXT_SECONDARY
                }
            } else {
                Palette::TEXT_MUTED
            },
        );
        let refresh_resp = refresh_resp.on_hover_ui(|ui| {
            let label = if state.is_refreshing {
                text.refresh_syncing
            } else if state.demo_mode {
                text.refresh_demo_hint
            } else {
                text.refresh_now
            };
            show_frosted_tooltip_body(ui, label, None);
        });
        if refresh_resp.clicked() && refresh_enabled {
            intents.push(UiIntent::TriggerRefresh);
        }

        refresh_rect.left() - 8.0
    };

    let painter = ui.painter();

    // Right status pill: in locked PinToDesktop mode show the tray hint pill; otherwise deep-links badge.
    let (badge_text, badge_fg, badge_bg, badge_border, show_check) = if locked_desktop {
        (
            text.pinned_tray_badge,
            Palette::TEXT_SECONDARY,
            Palette::SUBTLE_TILE_BG,
            Palette::SUBTLE_TILE_BORDER,
            false,
        )
    } else {
        (
            text.deep_links_badge,
            Palette::STATUS_ONLINE_TEXT,
            Palette::STATUS_ONLINE_BG,
            Palette::STATUS_ONLINE_BORDER,
            true,
        )
    };
    let badge_galley =
        painter.layout_no_wrap(badge_text.to_owned(), FontId::proportional(8.8), badge_fg);
    let badge_w = badge_galley.size().x + if show_check { 22.0 } else { 14.0 };
    let badge_rect = Rect::from_min_size(
        pos2(badge_right_anchor - badge_w, center_y - 9.5),
        Vec2::new(badge_w, 19.0),
    );
    if is_floating {
        draw_floating_pill(painter, badge_rect, 9, badge_bg, badge_border, true);
    } else {
        draw_liquid_pill(painter, badge_rect, 9, badge_bg, badge_border);
    }
    if show_check {
        let chk_rect = Rect::from_min_size(
            pos2(badge_rect.left() + 5.0, center_y - 5.0),
            Vec2::splat(10.0),
        );
        icons::check(painter, chk_rect, badge_fg);
        painter.galley(
            pos2(
                chk_rect.right() + 3.0,
                center_y - badge_galley.size().y * 0.5,
            ),
            badge_galley,
            badge_fg,
        );
    } else {
        painter.galley(
            pos2(
                badge_rect.left() + 7.0,
                center_y - badge_galley.size().y * 0.5,
            ),
            badge_galley,
            badge_fg,
        );
    }

    // Left cluster: live dot + version + status + live relative timestamp
    let dot_color = match &state.connection_status {
        ConnectionStatus::Connected => Palette::STATUS_ONLINE,
        ConnectionStatus::Refreshing
        | ConnectionStatus::Connecting
        | ConnectionStatus::RateLimited { .. } => Palette::STATUS_AWAY,
        ConnectionStatus::Offline | ConnectionStatus::Error(_) => Palette::ERROR_TEXT,
        ConnectionStatus::DemoMode => Palette::ACCENT_BLUE,
        ConnectionStatus::Unconfigured => Palette::STATUS_OFFLINE,
    };
    let dot_center = pos2(rect.left() + 4.0, center_y);
    painter.circle_filled(
        dot_center,
        5.0,
        Color32::from_rgba_unmultiplied(dot_color.r(), dot_color.g(), dot_color.b(), 44),
    );
    painter.circle_filled(dot_center, 3.0, dot_color);

    let time_part = if state.demo_mode {
        text.demo_mode_badge.to_owned()
    } else if let Some(dash) = &state.dashboard {
        format_relative_updated(text.lang, state.now_utc, dash.fetched_at_utc)
    } else {
        connection_status_label(text.lang, &state.connection_status).to_owned()
    };

    let meta_text = format!("v{APP_VERSION} • {time_part}");
    let max_meta_w = (badge_rect.left() - 8.0 - (dot_center.x + 9.0)).max(60.0);
    let meta_color = if is_floating {
        Palette::TEXT_PRIMARY
    } else {
        Palette::TEXT_SECONDARY
    };
    let meta_job =
        singleline_layout_job(meta_text, FontId::proportional(9.2), meta_color, max_meta_w);
    let meta_galley = painter.layout_job(meta_job);
    draw_shadowed_galley(
        painter,
        pos2(dot_center.x + 9.0, center_y - meta_galley.size().y * 0.5),
        meta_galley,
        meta_color,
    );
}
