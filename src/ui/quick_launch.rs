//! Block C Right — Adaptive Quick Launch Liquid Glass Bento card with HD rounded tiles.

use egui::{
    Color32, CornerRadius, FontId, Image, Rect, RichText, Role, Sense, Stroke, StrokeKind, Vec2,
    WidgetInfo, pos2,
};

use crate::config::WindowPinMode;
use crate::i18n::{UiText, format_bytes_gb};
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    BENTO_CARD_RADIUS, Palette, QUICK_LAUNCH_TILE_RADIUS, accent_palette, draw_liquid_glass_card,
    draw_liquid_pill, draw_monogram_tile, draw_skeleton_rect, show_frosted_tooltip_body,
    singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

const TILE_SIZE: f32 = 40.0;
const TILE_GAP: f32 = 6.5;

/// Renders the adaptive Quick Launch Bento card inside an exact `(width, card_height)` rect.
pub fn render_quick_launch_card(
    ui: &mut egui::Ui,
    width: f32,
    card_height: f32,
    state: &UiState,
    intents: &mut Vec<UiIntent>,
) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;
    let locked_desktop = state.config.window_pin_mode == WindowPinMode::PinToDesktop;

    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(width, card_height), Sense::hover());
    draw_liquid_glass_card(
        ui.painter(),
        card_rect,
        BENTO_CARD_RADIUS,
        0.0,
        widget_style,
        native_blur,
        transparency,
    );

    let inner = card_rect.shrink2(Vec2::new(11.0, 9.5));
    let header_y = inner.top() + 7.5;

    let icon_rect = Rect::from_min_size(
        pos2(inner.right() - 13.0, header_y - 6.5),
        Vec2::splat(13.0),
    );
    icons::grid_3x3(ui.painter(), icon_rect, Palette::TEXT_SECONDARY);

    // Feeling Lucky Dice button (just left of the 3x3 grid icon)
    let dice_rect = Rect::from_min_size(
        pos2(icon_rect.left() - 21.0, header_y - 8.0),
        Vec2::splat(16.0),
    );
    let dice_resp = ui.interact(
        dice_rect,
        ui.scope_id().with("ql_lucky_dice"),
        Sense::click(),
    );
    dice_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.lucky_btn_a11y));
    if dice_resp.hovered() {
        ui.painter().rect_filled(
            dice_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(
                accent.primary.r(),
                accent.primary.g(),
                accent.primary.b(),
                44,
            ),
        );
    }
    icons::dice(
        ui.painter(),
        dice_rect.shrink(1.5),
        if dice_resp.hovered() {
            Color32::WHITE
        } else {
            accent.primary
        },
    );
    if dice_resp
        .on_hover_ui(|ui| {
            show_frosted_tooltip_body(ui, text.lucky_tooltip_title, Some(text.lucky_tooltip_hint));
        })
        .clicked()
    {
        intents.push(UiIntent::RollRandomGame);
    }

    // Optional primary library disk free-space pill when space permits
    let mut title_right = dice_rect.left() - 4.0;
    if let Some(disk) = state.local_steam.disks.first()
        && width >= 220.0
    {
        let free_txt = format_bytes_gb(text.lang, disk.free_bytes);
        let fg =
            ui.painter()
                .layout_no_wrap(free_txt, FontId::proportional(7.8), Palette::TEXT_MUTED);
        let pw = fg.size().x + 8.0;
        if title_right - pw > inner.left() + 86.0 {
            let pr =
                Rect::from_min_size(pos2(title_right - pw, header_y - 6.5), Vec2::new(pw, 13.0));
            draw_liquid_pill(
                ui.painter(),
                pr,
                6,
                Palette::SUBTLE_TILE_BG,
                Palette::SUBTLE_TILE_BORDER,
            );
            ui.painter().galley(
                pos2(pr.left() + 4.0, pr.center().y - fg.size().y * 0.5),
                fg,
                Palette::TEXT_MUTED,
            );
            title_right = pr.left() - 4.0;
        }
    }

    let title_job = singleline_layout_job(
        text.quick_launch_title,
        FontId::proportional(9.8),
        Palette::TEXT_SECTION,
        (title_right - inner.left()).max(40.0),
    );
    let title_galley = ui.painter().layout_job(title_job);
    ui.painter().galley(
        pos2(inner.left(), header_y - title_galley.size().y * 0.5),
        title_galley,
        Palette::TEXT_SECTION,
    );

    let has_pick_chip = state.random_game_pick.is_some();
    let bottom_reserve = if has_pick_chip { 24.0 } else { 0.0 };
    let body_top = inner.top() + 20.0;
    let body_h = (inner.bottom() - bottom_reserve - body_top).max(80.);
    let count = eff_cfg
        .quick_launch_count
        .clamp(3, crate::config::QUICK_LAUNCH_SLOT_COUNT);
    let cols: usize = if width > 340. {
        count.min(6)
    } else if count > 9 {
        4
    } else {
        3
    };
    let rows = count.div_ceil(cols);
    let tile_gap = if width > 340. { 10. } else { TILE_GAP };
    let tile_size = ((inner.width() + tile_gap) / cols as f32 - tile_gap)
        .min((body_h + tile_gap) / rows as f32 - tile_gap)
        .min(if width > 340. || rows < 3 {
            52.
        } else {
            TILE_SIZE
        });
    let grid_h = (tile_size + tile_gap) * rows as f32 - tile_gap;
    let start_y = body_top + (body_h - grid_h) * 0.5;

    for idx in 0..count {
        let row = (idx / cols) as f32;
        let col = (idx % cols) as f32;
        let n = cols.min(count - idx / cols * cols);
        let start_x = card_rect.center().x - ((tile_size + tile_gap) * n as f32 - tile_gap) * 0.5;
        let base_rect = Rect::from_min_size(
            pos2(
                start_x + col * (tile_size + tile_gap),
                start_y + row * (tile_size + tile_gap),
            ),
            Vec2::splat(tile_size),
        );

        if super::epic::tile(ui, state, idx, base_rect, intents) {
            continue;
        }
        let Some(dashboard) = &state.dashboard else {
            draw_skeleton_rect(
                ui.painter(),
                base_rect,
                QUICK_LAUNCH_TILE_RADIUS,
                ui.input(|i| i.time),
            );
            continue;
        };

        let steam_id64 = dashboard.profile.steam_id64;
        let slot_item = dashboard.quick_launch.get(idx).and_then(Option::as_ref);
        if let Some(item) = slot_item {
            let resp = ui.interact(
                base_rect,
                ui.scope_id().with(("ql_slot", idx, item.app_id)),
                Sense::click(),
            );
            let label = format!("{} {}", text.ql_a11y_prefix, item.name);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label.clone()));

            let hover_t = ui.ctx().animate_bool_with_time(
                ui.scope_id().with(("ql_hover_anim", idx, item.app_id)),
                resp.hovered(),
                0.13,
            );
            let draw_rect = base_rect.translate(Vec2::new(0.0, -2.0 * hover_t));

            // Subtle drop shadow beneath tile
            ui.painter().rect_filled(
                draw_rect.translate(Vec2::new(0.0, 1.5)),
                CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS),
                Color32::from_rgba_unmultiplied(0, 0, 0, (28.0 + hover_t * 24.0).round() as u8),
            );

            if let Some(tex) = state.textures.get(&AssetKey::GameCover(item.app_id)) {
                Image::new(tex)
                    .corner_radius(CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS))
                    .fit_to_exact_size(draw_rect.size())
                    .paint_at(ui, draw_rect);
            } else {
                draw_monogram_tile(
                    ui.painter(),
                    draw_rect,
                    QUICK_LAUNCH_TILE_RADIUS,
                    &item.name,
                    item.app_id,
                );
            }

            // Whisper-thin rim that brightens smoothly on hover
            ui.painter().rect_stroke(
                draw_rect,
                CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS),
                Stroke::new(
                    1.0 + hover_t * 0.4,
                    Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        (26.0 + hover_t * 84.0).round() as u8,
                    ),
                ),
                StrokeKind::Inside,
            );

            let installed_dir = state
                .local_steam
                .installed_games
                .get(&item.app_id)
                .map(|g| g.install_dir.clone());
            if installed_dir.is_some() {
                let dot_c = pos2(draw_rect.right() - 6.0, draw_rect.bottom() - 6.0);
                ui.painter().circle_filled(
                    dot_c,
                    4.0,
                    Color32::from_rgba_unmultiplied(12, 16, 24, 220),
                );
                ui.painter()
                    .circle_filled(dot_c, 2.8, Palette::STATUS_ONLINE);
            }

            let link = SteamLink::RunGame(item.app_id);
            let url = link.to_url().unwrap_or_default();
            let is_installed = installed_dir.is_some();
            let resp = resp.on_hover_ui(|ui| {
                ui.horizontal(|ui| {
                    let (t_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    icons::play_triangle(ui.painter(), t_rect, accent.primary);
                    ui.label(
                        RichText::new(format!("{} {}", text.ql_launch_tooltip_prefix, item.name))
                            .size(11.0)
                            .strong()
                            .color(Palette::TEXT_PRIMARY),
                    );
                });
                let sub = if is_installed {
                    format!("{} • ({url})", text.installed_badge)
                } else {
                    format!("({url})")
                };
                ui.label(RichText::new(sub).size(9.0).color(Palette::TEXT_MUTED));
            });

            if resp.clicked() {
                intents.push(UiIntent::OpenSteamLink(link));
            }
            let app_id = item.app_id;
            resp.context_menu(|ui| {
                super::games::render_extended_game_menu(
                    ui,
                    app_id,
                    steam_id64,
                    installed_dir.as_deref(),
                    text,
                    intents,
                );
            });
        } else if locked_desktop {
            ui.painter().rect_filled(
                base_rect,
                CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS),
                Palette::SUBTLE_TILE_BG,
            );
            ui.painter().rect_stroke(
                base_rect,
                CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS),
                Stroke::new(1.0, Palette::SUBTLE_TILE_BORDER),
                StrokeKind::Inside,
            );
        } else {
            let resp = ui.interact(
                base_rect,
                ui.scope_id().with(("ql_empty", idx)),
                Sense::click(),
            );
            let label = format!("{} {}", text.ql_empty_a11y_prefix, idx + 1);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label.clone()));

            let hovered = resp.hovered();
            ui.painter().rect_filled(
                base_rect,
                CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS),
                if hovered {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 26)
                } else {
                    Palette::SUBTLE_TILE_BG
                },
            );
            ui.painter().rect_stroke(
                base_rect,
                CornerRadius::same(QUICK_LAUNCH_TILE_RADIUS),
                Stroke::new(
                    1.0,
                    if hovered {
                        Palette::CARD_BORDER_HOVER
                    } else {
                        Palette::SUBTLE_TILE_BORDER
                    },
                ),
                StrokeKind::Inside,
            );
            icons::plus(
                ui.painter(),
                base_rect.shrink(12.0),
                if hovered {
                    Palette::TEXT_PRIMARY
                } else {
                    Palette::TEXT_MUTED
                },
            );
            let resp = resp.on_hover_ui(|ui| {
                show_frosted_tooltip_body(ui, text.ql_empty_title, Some(text.ql_empty_hint));
            });
            if resp.clicked() {
                intents.push(UiIntent::OpenSettings {
                    focus_quick_launch: true,
                });
            }
        }
    }

    // 1-click Feeling Lucky picked game chip at bottom of card
    if let Some((pick_id, pick_name)) = &state.random_game_pick {
        let chip_rect = Rect::from_min_max(
            pos2(inner.left(), inner.bottom() - 20.0),
            pos2(inner.right(), inner.bottom()),
        );
        draw_liquid_pill(
            ui.painter(),
            chip_rect,
            9,
            accent.pill_bg,
            accent.pill_border,
        );
        let x_rect = Rect::from_min_size(
            pos2(chip_rect.right() - 18.0, chip_rect.top() + 1.0),
            Vec2::splat(18.0),
        );
        let launch_rect = Rect::from_min_max(
            chip_rect.left_top(),
            pos2(x_rect.left(), chip_rect.bottom()),
        );
        let l_resp = ui.interact(
            launch_rect,
            ui.scope_id().with("ql_lucky_pick_launch"),
            Sense::click(),
        );
        let launch_label = format!("{} {pick_name}", text.launch_a11y_prefix);
        l_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, launch_label.clone()));

        let x_resp = ui.interact(
            x_rect,
            ui.scope_id().with("ql_lucky_pick_dismiss"),
            Sense::click(),
        );
        x_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.dismiss_banner));

        let play_r = Rect::from_min_size(
            pos2(launch_rect.left() + 6.0, launch_rect.center().y - 4.5),
            Vec2::splat(9.0),
        );
        icons::play_triangle(ui.painter(), play_r, accent.primary);
        let name_job = singleline_layout_job(
            pick_name,
            FontId::proportional(9.0),
            Palette::TEXT_PRIMARY,
            (launch_rect.right() - play_r.right() - 6.0).max(20.0),
        );
        let g = ui.painter().layout_job(name_job);
        ui.painter().galley(
            pos2(
                play_r.right() + 4.0,
                launch_rect.center().y - g.size().y * 0.5,
            ),
            g,
            Palette::TEXT_PRIMARY,
        );
        icons::close_x(ui.painter(), x_rect.shrink(4.5), Palette::TEXT_SECONDARY);

        if l_resp.clicked() {
            intents.push(UiIntent::OpenSteamLink(SteamLink::RunGame(*pick_id)));
        }
        if x_resp.clicked() {
            intents.push(UiIntent::DismissRandomPick);
        }
    }
}
