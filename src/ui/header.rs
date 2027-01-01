//! Block A — Header with Liquid Glass RustGameLauncher logo, drag handle, window controls,
//! and interactive Profile Capsule.

use egui::{
    CornerRadius, Image, PointerButton, Rect, RichText, Role, Sense, Stroke, Vec2, ViewportCommand,
    WidgetInfo, pos2,
};

use crate::config::{WidgetStyle, WindowPinMode};
use crate::i18n::{UiText, pin_mode_tooltip, profile_status_label};
use crate::models::PlayerProfile;
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    Palette, accent_palette, draw_circular_avatar_placeholder, draw_floating_pill,
    draw_liquid_glass_card, draw_liquid_pill, draw_shadowed_text, show_frosted_tooltip_body,
    singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Height of the top header bar (logical px).
pub const HEADER_HEIGHT: f32 = 54.0;
const PROFILE_CAPSULE_RADIUS: u8 = 16;

/// Draws a smooth circular XP progress ring around an avatar.
pub fn draw_xp_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    ratio: f32,
    accent: egui::Color32,
) {
    let clamped = ratio.clamp(0.0, 1.0);
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(
            2.0,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 34),
        ),
    );
    if clamped <= 0.005 {
        return;
    }
    let steps = 48usize;
    let start = -std::f32::consts::FRAC_PI_2;
    let span = std::f32::consts::TAU * clamped;
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = start + (i as f32 / steps as f32) * span;
            pos2(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.2, accent)));
}

/// Renders Block A (logo, draggable header strip when unlocked, window controls, and profile capsule).
pub fn render_header(ui: &mut egui::Ui, state: &mut UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;
    let show_steam_level = eff_cfg.show_steam_level;
    let show_xp_ring = eff_cfg.show_xp_ring;
    let locked_desktop = state.config.window_pin_mode == WindowPinMode::PinToDesktop;

    let available_w = ui.available_width();
    let (header_rect, drag_resp) = ui.allocate_exact_size(
        Vec2::new(available_w, HEADER_HEIGHT),
        if locked_desktop {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        },
    );

    // Drag-to-move frameless window only when NOT locked on desktop.
    if !locked_desktop && drag_resp.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }

    // Left: Logo + Title floating cleanly over the wallpaper
    let logo_rect = Rect::from_min_size(
        pos2(header_rect.left(), header_rect.center().y - 19.0),
        Vec2::splat(38.0),
    );
    if widget_style == WidgetStyle::AppleFloating {
        ui.painter().circle_filled(
            logo_rect.center() + Vec2::new(0.0, 2.0),
            20.0,
            egui::Color32::from_rgba_unmultiplied(0, 0, 0, 26),
        );
    }
    icons::steam_pulse_logo_accent(ui.painter(), logo_rect, accent.primary);

    draw_shadowed_text(
        ui.painter(),
        pos2(logo_rect.right() + 11.0, header_rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::APP_NAME,
        egui::FontId::proportional(15.0),
        Palette::TEXT_PRIMARY,
    );

    // Right: Profile Capsule (or compact placeholder when unconfigured)
    let profile_width = 172.0_f32;
    let profile_rect = Rect::from_min_size(
        pos2(
            header_rect.right() - profile_width,
            header_rect.center().y - 26.0,
        ),
        Vec2::new(profile_width, 52.0),
    );

    // Quick Peek exit pill (clickable or press Esc)
    if state.quick_peek_active {
        let g = ui.painter().layout_no_wrap(
            text.quick_peek_esc_pill.to_owned(),
            egui::FontId::proportional(8.2),
            accent.pill_text,
        );
        let pw = (g.size().x + 12.0).min(126.0);
        let pr = Rect::from_min_size(
            pos2(logo_rect.right() + 11.0, header_rect.bottom() - 15.0),
            Vec2::new(pw, 15.0),
        );
        let resp = ui.interact(
            pr,
            ui.scope_id().with("quick_peek_exit_pill"),
            Sense::click(),
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.quick_peek_esc_pill));
        draw_liquid_pill(ui.painter(), pr, 7, accent.pill_bg, accent.pill_border);
        ui.painter()
            .with_clip_rect(pr.shrink2(Vec2::new(3.0, 0.0)))
            .galley(
                pos2(pr.left() + 6.0, pr.center().y - g.size().y * 0.5),
                g,
                accent.pill_text,
            );
        if resp.clicked() {
            intents.push(UiIntent::ExitQuickPeek);
        }
    }

    // Hide Pin & Minimize buttons when locked on desktop (manage exclusively via System Tray).
    if !locked_desktop {
        let btn_size = Vec2::splat(25.0);
        let min_rect = Rect::from_min_size(
            pos2(profile_rect.left() - 32.0, header_rect.center().y - 12.5),
            btn_size,
        );
        let pin_rect = Rect::from_min_size(
            pos2(min_rect.left() - 29.0, header_rect.center().y - 12.5),
            btn_size,
        );

        render_pin_button(
            ui,
            pin_rect,
            state.config.window_pin_mode,
            widget_style,
            text,
            intents,
        );
        render_minimize_button(ui, min_rect, widget_style, text, intents);
    }

    if let Some(dashboard) = &state.dashboard {
        let avatar_tex = state
            .textures
            .get(&AssetKey::ProfileAvatar(dashboard.profile.steam_id64))
            .or_else(|| {
                state
                    .textures
                    .get(&AssetKey::Avatar(dashboard.profile.steam_id64))
            });
        render_profile_capsule(
            ui,
            profile_rect,
            &dashboard.profile,
            avatar_tex,
            state.demo_mode,
            show_steam_level,
            show_xp_ring,
            accent.primary,
            widget_style,
            native_blur,
            transparency,
            text,
            intents,
        );
    } else {
        let painter = ui.painter();
        draw_liquid_glass_card(
            painter,
            profile_rect,
            PROFILE_CAPSULE_RADIUS,
            0.0,
            widget_style,
            native_blur,
            transparency,
        );
        painter.text(
            profile_rect.center(),
            egui::Align2::CENTER_CENTER,
            text.not_connected,
            egui::FontId::proportional(11.0),
            Palette::TEXT_MUTED,
        );
    }
}

fn render_pin_button(
    ui: &mut egui::Ui,
    rect: Rect,
    mode: WindowPinMode,
    widget_style: WidgetStyle,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    let resp = ui.interact(rect, ui.scope_id().with("header_pin_btn"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.pin_btn_a11y));

    if widget_style == WidgetStyle::AppleFloating {
        let fill = if resp.hovered() {
            egui::Color32::from_rgba_unmultiplied(36, 46, 64, 176)
        } else {
            egui::Color32::from_rgba_unmultiplied(18, 24, 36, 120)
        };
        let border = if resp.hovered() {
            Palette::CARD_BORDER_HOVER
        } else {
            Palette::CARD_BORDER
        };
        draw_floating_pill(ui.painter(), rect, 8, fill, border, false);
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28),
        );
    }
    icons::pin(ui.painter(), rect.shrink(4.0), mode);

    let (title, detail) = pin_mode_tooltip(text.lang, mode);
    let resp = resp.on_hover_ui(|ui| show_frosted_tooltip_body(ui, title, Some(detail)));

    if resp.clicked() {
        intents.push(UiIntent::CyclePinMode);
    }
}

fn render_minimize_button(
    ui: &mut egui::Ui,
    rect: Rect,
    widget_style: WidgetStyle,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    let resp = ui.interact(rect, ui.scope_id().with("header_min_btn"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.minimize_btn_a11y));

    if widget_style == WidgetStyle::AppleFloating {
        let fill = if resp.hovered() {
            egui::Color32::from_rgba_unmultiplied(36, 46, 64, 176)
        } else {
            egui::Color32::from_rgba_unmultiplied(18, 24, 36, 120)
        };
        let border = if resp.hovered() {
            Palette::CARD_BORDER_HOVER
        } else {
            Palette::CARD_BORDER
        };
        draw_floating_pill(ui.painter(), rect, 8, fill, border, false);
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28),
        );
    }
    icons::minimize_tray(
        ui.painter(),
        rect.shrink(4.5),
        if resp.hovered() {
            Palette::TEXT_PRIMARY
        } else {
            Palette::TEXT_SECONDARY
        },
    );

    let resp = resp.on_hover_ui(|ui| show_frosted_tooltip_body(ui, text.minimize_tooltip, None));

    if resp.clicked() {
        intents.push(UiIntent::HideToTray);
    }
}

#[expect(clippy::too_many_arguments)]
fn render_profile_capsule(
    ui: &mut egui::Ui,
    rect: Rect,
    profile: &PlayerProfile,
    avatar_tex: Option<&egui::TextureHandle>,
    demo_mode: bool,
    show_steam_level: bool,
    show_xp_ring: bool,
    accent: egui::Color32,
    widget_style: WidgetStyle,
    native_blur: bool,
    transparency: u8,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    let resp = ui.interact(
        rect,
        ui.scope_id().with("header_profile_capsule"),
        Sense::click(),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.profile_btn_a11y));

    let hover_t = ui.ctx().animate_bool_with_time(
        ui.scope_id().with("header_profile_hover"),
        resp.hovered(),
        0.14,
    );
    draw_liquid_glass_card(
        ui.painter(),
        rect,
        PROFILE_CAPSULE_RADIUS,
        hover_t,
        widget_style,
        native_blur,
        transparency,
    );

    // Circular avatar (36x36 backed by 80x80 HiDPI texture)
    let avatar_rect = Rect::from_min_size(
        pos2(rect.left() + 8.0, rect.center().y - 18.0),
        Vec2::splat(36.0),
    );
    if let Some(tex) = avatar_tex {
        Image::new(tex)
            .fit_to_exact_size(avatar_rect.size())
            .paint_at(ui, avatar_rect);
        ui.painter().circle_stroke(
            avatar_rect.center(),
            avatar_rect.width() * 0.5,
            Stroke::new(
                1.2,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 68),
            ),
        );
    } else {
        draw_circular_avatar_placeholder(
            ui.painter(),
            avatar_rect,
            &profile.persona_name,
            profile.steam_id64,
        );
    }
    if show_xp_ring && let Some(xp) = &profile.level_xp {
        draw_xp_ring(
            ui.painter(),
            avatar_rect.center(),
            avatar_rect.width() * 0.5 + 2.4,
            xp.progress_ratio(),
            accent,
        );
    }

    // Text stack inside capsule
    let painter = ui.painter();
    let text_left = avatar_rect.right() + 9.0;
    let max_text_w = (rect.right() - 8.0 - text_left).max(40.0);
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 5.0),
        pos2(rect.right() - 6.0, rect.bottom() - 5.0),
    );
    let clipped = painter.with_clip_rect(text_clip);

    let name_y = if show_steam_level {
        rect.top() + 7.5
    } else {
        rect.top() + 12.0
    };
    let name_job = singleline_layout_job(
        &profile.persona_name,
        egui::FontId::proportional(12.2),
        Palette::TEXT_PRIMARY,
        max_text_w,
    );
    let name_galley = clipped.layout_job(name_job);
    clipped.galley(pos2(text_left, name_y), name_galley, Palette::TEXT_PRIMARY);

    if show_steam_level {
        let level_text = match profile.steam_level {
            Some(lvl) => format!("{} {lvl}", text.level_prefix),
            None => text.level_unknown.to_owned(),
        };
        clipped.text(
            pos2(text_left, rect.top() + 23.0),
            egui::Align2::LEFT_TOP,
            level_text,
            egui::FontId::proportional(9.8),
            Palette::TEXT_SECONDARY,
        );
    }

    let dot_color = if profile.is_online() {
        Palette::STATUS_ONLINE
    } else {
        Palette::STATUS_OFFLINE
    };
    let dot_y = if show_steam_level {
        rect.top() + 40.5
    } else {
        rect.top() + 34.5
    };
    let dot_center = pos2(text_left + 3.5, dot_y);
    clipped.circle_filled(dot_center, 3.0, dot_color);
    let status_text = if demo_mode {
        text.demo_online_in_game
    } else {
        profile_status_label(text.lang, profile.persona_state, profile.is_in_game())
    };
    let status_job = singleline_layout_job(
        status_text,
        egui::FontId::proportional(9.2),
        if profile.is_online() {
            Palette::STATUS_ONLINE_TEXT
        } else {
            Palette::TEXT_MUTED
        },
        (rect.right() - 8.0 - (dot_center.x + 7.0)).max(24.0),
    );
    let status_galley = clipped.layout_job(status_job);
    clipped.galley(
        pos2(
            dot_center.x + 7.0,
            dot_center.y - status_galley.size().y * 0.5,
        ),
        status_galley,
        Palette::STATUS_ONLINE_TEXT,
    );

    let link = SteamLink::UserProfile(profile.steam_id64);
    let url_hint = link.to_url().ok();
    let active_game = profile.current_game_name.clone();
    let xp_info = profile.level_xp.clone();
    let resp = resp.on_hover_ui(|ui| {
        ui.horizontal(|ui| {
            let (ico_rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
            icons::link(ui.painter(), ico_rect, Palette::TEXT_SECONDARY);
            ui.label(
                RichText::new(text.view_profile)
                    .size(11.0)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
            );
        });
        if let Some(xp) = &xp_info {
            ui.label(
                RichText::new(format!(
                    "{}: {} XP ({} XP {})",
                    text.xp_progress_prefix,
                    xp.player_xp,
                    xp.xp_needed_to_level_up,
                    text.xp_remaining_suffix
                ))
                .size(9.3)
                .color(accent),
            );
        }
        if let Some(game) = active_game.as_deref()
            && !game.trim().is_empty()
        {
            ui.label(
                RichText::new(format!("{} {}", text.playing_now_prefix, game.trim()))
                    .size(9.5)
                    .color(Palette::STATUS_ONLINE_TEXT),
            );
        }
        if let Some(url) = url_hint.as_deref() {
            ui.label(RichText::new(url).size(8.8).color(Palette::TEXT_MUTED));
        }
    });

    if resp.clicked() {
        intents.push(UiIntent::OpenSteamLink(link));
    }
}
