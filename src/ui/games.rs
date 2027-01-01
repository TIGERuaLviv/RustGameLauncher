//! Block B — Customizable 3–8 games cards with HD wide rounded banners, Liquid Glass surfaces,
//! GPU-smooth AA Activity Rings, optional playtime pills, and strict non-overlapping click zones.

use egui::{
    Align2, Color32, CornerRadius, FontId, Image, Rect, RichText, Role, Sense, Stroke, StrokeKind,
    Vec2, WidgetInfo, pos2,
};

use crate::config::{GamesDisplaySource, MAX_GAMES_COUNT, MIN_GAMES_COUNT, WidgetStyle};
use crate::i18n::{UiText, format_concurrent_players, format_recent_games_title};
use crate::models::{AchievementProgress, RecentGame};
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    CARD_RADIUS, Palette, SUB_RADIUS, accent_palette, draw_liquid_glass_card, draw_liquid_pill,
    draw_monogram_tile, draw_shadowed_text, draw_skeleton_rect, show_frosted_tooltip_body,
    singleline_layout_job,
};
use super::widgets::activity_ring::draw_activity_ring;
use super::{UiIntent, UiState, icons};

const CARD_HEIGHT: f32 = 60.0;
const CARD_GAP: f32 = 5.0;
const BANNER_W: f32 = 84.0;
const BANNER_H: f32 = 46.0;
const RING_SIZE: f32 = 46.0;

/// Renders the shared extended right-click context menu for any Steam game card or tile.
pub fn render_extended_game_menu(
    ui: &mut egui::Ui,
    app_id: u32,
    steam_id64: u64,
    install_dir: Option<&std::path::Path>,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    ui.set_min_width(184.0);
    if ui.button(text.menu_launch_game).clicked() {
        intents.push(UiIntent::OpenSteamLink(SteamLink::RunGame(app_id)));
        ui.close();
    }
    if ui.button(text.menu_store_page).clicked() {
        intents.push(UiIntent::OpenSteamLink(SteamLink::StorePage(app_id)));
        ui.close();
    }
    if ui.button(text.menu_achievements).clicked() {
        intents.push(UiIntent::OpenSteamLink(SteamLink::GameAchievements {
            steam_id64,
            app_id,
        }));
        ui.close();
    }
    if ui.button(text.menu_steamdb).clicked() {
        intents.push(UiIntent::OpenExternalUrl(format!(
            "https://steamdb.info/app/{app_id}/"
        )));
        ui.close();
    }
    ui.separator();
    if ui.button(text.menu_verify_files).clicked() {
        intents.push(UiIntent::OpenSteamLink(SteamLink::ValidateGameFiles(
            app_id,
        )));
        ui.close();
    }
    if ui.button(text.menu_game_properties).clicked() {
        intents.push(UiIntent::OpenSteamLink(SteamLink::GameProperties(app_id)));
        ui.close();
    }
    if let Some(dir) = install_dir
        && ui.button(text.menu_open_install_dir).clicked()
    {
        intents.push(UiIntent::OpenLocalPath(dir.to_path_buf()));
        ui.close();
    }
}

/// Renders Block B (Recent / Most Played / Pinned games — achievements & playtime).
pub fn render_games_section(ui: &mut egui::Ui, state: &UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;
    let games_count = eff_cfg.games_count.clamp(MIN_GAMES_COUNT, MAX_GAMES_COUNT) as usize;
    let show_achievements = eff_cfg.show_achievements;
    let show_playtime = eff_cfg.show_game_playtime;
    let show_concurrent = eff_cfg.show_concurrent_players;

    let section_title = match eff_cfg.games_display_source {
        GamesDisplaySource::Recent => format_recent_games_title(eff_cfg.language, games_count),
        GamesDisplaySource::MostPlayed => text.games_section_most_played.to_owned(),
        GamesDisplaySource::Pinned => text.games_section_pinned.to_owned(),
    };

    let title_color = if widget_style == WidgetStyle::AppleFloating {
        Palette::TEXT_PRIMARY
    } else {
        Palette::TEXT_SECTION
    };
    let (title_rect, title_resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
    title_resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, section_title.clone()));
    draw_shadowed_text(
        ui.painter(),
        pos2(title_rect.left() + 2.0, title_rect.center().y),
        Align2::LEFT_CENTER,
        &section_title,
        FontId::proportional(10.0),
        title_color,
    );
    ui.add_space(4.0);

    let card_width = ui.available_width();
    let Some(dashboard) = &state.dashboard else {
        for idx in 0..games_count {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(card_width, CARD_HEIGHT), Sense::hover());
            draw_skeleton_rect(ui.painter(), rect, CARD_RADIUS, ui.input(|i| i.time));
            if idx + 1 < games_count {
                ui.add_space(CARD_GAP);
            }
        }
        return;
    };

    let mixed = eff_cfg.games_display_source == GamesDisplaySource::Pinned
        && eff_cfg.epic_enabled
        && !state.demo_mode
        && eff_cfg
            .epic_pinned
            .iter()
            .take(games_count)
            .any(|s| !s.is_empty());
    if dashboard.game_details_private && !mixed {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(card_width, CARD_HEIGHT * 1.4), Sense::hover());
        draw_liquid_glass_card(
            ui.painter(),
            rect,
            CARD_RADIUS,
            0.0,
            widget_style,
            native_blur,
            transparency,
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(CARD_RADIUS),
            Stroke::new(1.0, Palette::WARN_BORDER),
            StrokeKind::Inside,
        );
        ui.painter().text(
            pos2(rect.center().x, rect.center().y - 10.0),
            Align2::CENTER_CENTER,
            text.game_details_private_title,
            FontId::proportional(12.5),
            Palette::WARN_TEXT,
        );
        ui.painter().text(
            pos2(rect.center().x, rect.center().y + 12.0),
            Align2::CENTER_CENTER,
            text.game_details_private_hint,
            FontId::proportional(10.0),
            Palette::TEXT_SECONDARY,
        );
        return;
    }

    let steam_id64 = dashboard.profile.steam_id64;
    let ring_gradients = accent.ring_gradients;

    for slot in 0..games_count {
        let ring_gradient = ring_gradients[slot % ring_gradients.len()];
        if super::epic::pinned(ui, state, slot, card_width, CARD_HEIGHT, intents) {
            if slot + 1 < games_count {
                ui.add_space(CARD_GAP);
            }
            continue;
        }
        let game = if mixed {
            eff_cfg
                .pinned_game_app_ids
                .get(slot)
                .copied()
                .flatten()
                .and_then(|id| dashboard.last_3_games.iter().find(|g| g.app_id == id))
        } else {
            dashboard.last_3_games.get(slot)
        };
        if let Some(game) = game {
            let cover_tex = state
                .textures
                .get(&AssetKey::GameBanner(game.app_id))
                .or_else(|| state.textures.get(&AssetKey::GameCover(game.app_id)));
            let installed_dir = state
                .local_steam
                .installed_games
                .get(&game.app_id)
                .map(|g| g.install_dir.as_path());
            render_game_card(
                ui,
                card_width,
                slot,
                steam_id64,
                game,
                cover_tex,
                installed_dir,
                ring_gradient,
                show_achievements,
                show_playtime,
                show_concurrent,
                widget_style,
                native_blur,
                transparency,
                text,
                intents,
            );
        } else {
            render_empty_game_slot(
                ui,
                card_width,
                widget_style,
                native_blur,
                transparency,
                text,
            );
        }
        if slot + 1 < games_count {
            ui.add_space(CARD_GAP);
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn render_game_card(
    ui: &mut egui::Ui,
    width: f32,
    slot: usize,
    steam_id64: u64,
    game: &RecentGame,
    cover_tex: Option<&egui::TextureHandle>,
    installed_dir: Option<&std::path::Path>,
    ring_gradient: [Color32; 3],
    show_achievements: bool,
    show_playtime: bool,
    show_concurrent: bool,
    widget_style: WidgetStyle,
    native_blur: bool,
    transparency: u8,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(width, CARD_HEIGHT), Sense::hover());

    let banner_rect = Rect::from_min_size(
        pos2(
            card_rect.left() + 11.0,
            card_rect.center().y - BANNER_H * 0.5,
        ),
        Vec2::new(BANNER_W, BANNER_H),
    );
    let ring_rect = Rect::from_min_size(
        pos2(
            card_rect.right() - 11.0 - RING_SIZE,
            card_rect.center().y - RING_SIZE * 0.5,
        ),
        Vec2::splat(RING_SIZE),
    );
    let text_left = banner_rect.right() + 11.0;
    let text_right = if show_achievements {
        (ring_rect.left() - 9.0).max(text_left + 80.0)
    } else {
        (card_rect.right() - 14.0).max(text_left + 80.0)
    };

    let can_open_achievements = show_achievements && game.achievements.has_achievements();

    let launch_label = format!("{} {}", text.launch_a11y_prefix, game.name);

    let (launch_resp, launch_bot_resp, ring_resp, ach_text_resp) = if show_achievements {
        // Strict geometric partition so Launch Zone and Achievements Zone NEVER overlap
        let launch_rect = Rect::from_min_max(
            card_rect.left_top(),
            pos2(ring_rect.left() - 4.0, card_rect.top() + CARD_HEIGHT * 0.56),
        );
        let ach_text_rect = Rect::from_min_max(
            pos2(text_left, card_rect.top() + CARD_HEIGHT * 0.56 + 1.0),
            pos2(text_right, card_rect.bottom() - 6.0),
        );
        let launch_cover_bot_rect = Rect::from_min_max(
            pos2(card_rect.left(), card_rect.top() + CARD_HEIGHT * 0.56),
            pos2(text_left, card_rect.bottom()),
        );

        let ring_resp = ui.interact(
            ring_rect,
            ui.scope_id().with(("game_ach_ring", slot, game.app_id)),
            Sense::click(),
        );
        let ach_label = format!("{} {}", text.ach_a11y_prefix, game.name);
        ring_resp.widget_info(|| {
            WidgetInfo::labeled(Role::Button, can_open_achievements, ach_label.clone())
        });

        let ach_text_resp = ui.interact(
            ach_text_rect,
            ui.scope_id().with(("game_ach_text", slot, game.app_id)),
            Sense::click(),
        );
        let ach_text_accessible = format!("{} {}", text.ach_summary_a11y_prefix, game.name);
        ach_text_resp.widget_info(|| {
            WidgetInfo::labeled(
                Role::Button,
                can_open_achievements,
                ach_text_accessible.clone(),
            )
        });

        let launch_resp = ui.interact(
            launch_rect,
            ui.scope_id().with(("game_launch", slot, game.app_id)),
            Sense::click(),
        );
        launch_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, launch_label.clone()));

        let launch_bot_resp = ui.interact(
            launch_cover_bot_rect,
            ui.scope_id().with(("game_launch_bot", slot, game.app_id)),
            Sense::click(),
        );

        (
            launch_resp,
            Some(launch_bot_resp),
            Some(ring_resp),
            Some(ach_text_resp),
        )
    } else {
        // Entire card launches the game when achievements are hidden
        let launch_resp = ui.interact(
            card_rect,
            ui.scope_id().with(("game_launch", slot, game.app_id)),
            Sense::click(),
        );
        launch_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, launch_label.clone()));
        (launch_resp, None, None, None)
    };

    let ach_hovered = ring_resp.as_ref().is_some_and(egui::Response::hovered)
        || ach_text_resp.as_ref().is_some_and(egui::Response::hovered);
    let launch_hovered = launch_resp.hovered()
        || launch_bot_resp
            .as_ref()
            .is_some_and(egui::Response::hovered);
    let launch_hover_t = ui.ctx().animate_bool_with_time(
        ui.scope_id().with(("game_launch_anim", slot, game.app_id)),
        launch_hovered,
        0.14,
    );
    let ach_hover_t = ui.ctx().animate_bool_with_time(
        ui.scope_id().with(("game_ach_anim", slot, game.app_id)),
        ach_hovered && can_open_achievements,
        0.14,
    );

    draw_liquid_glass_card(
        ui.painter(),
        card_rect,
        CARD_RADIUS,
        launch_hover_t,
        widget_style,
        native_blur,
        transparency,
    );

    // Wide HD rounded banner artwork (baked AA rounded corners + whisper-thin rim)
    if let Some(tex) = cover_tex {
        Image::new(tex)
            .fit_to_exact_size(banner_rect.size())
            .paint_at(ui, banner_rect);
    } else {
        draw_monogram_tile(
            ui.painter(),
            banner_rect,
            SUB_RADIUS,
            &game.name,
            game.app_id,
        );
    }
    ui.painter().rect_stroke(
        banner_rect,
        CornerRadius::same(9),
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (26.0 + launch_hover_t * 48.0).round() as u8,
            ),
        ),
        StrokeKind::Inside,
    );
    if installed_dir.is_some() {
        let dot_c = pos2(banner_rect.right() - 6.0, banner_rect.bottom() - 6.0);
        ui.painter()
            .circle_filled(dot_c, 4.2, Color32::from_rgba_unmultiplied(12, 16, 24, 224));
        ui.painter()
            .circle_filled(dot_c, 2.9, Palette::STATUS_ONLINE);
    }

    let playtime_str = if show_playtime {
        format_game_playtime(game, text)
    } else {
        None
    };

    let painter = ui.painter();
    let mut title_right = text_right;

    // Right-aligned playtime pill on the title row
    if show_achievements && let Some(pt) = playtime_str.as_deref() {
        let pt_job = singleline_layout_job(
            pt,
            FontId::proportional(8.4),
            Palette::TEXT_SECONDARY,
            116.0,
        );
        let pt_galley = painter.layout_job(pt_job);
        let pill_w = (pt_galley.size().x + 11.0).min(122.0);
        if text_right - pill_w - 6.0 > text_left + 72.0 {
            let pill_rect = Rect::from_min_size(
                pos2(text_right - pill_w, card_rect.top() + 12.5),
                Vec2::new(pill_w, 16.5),
            );
            draw_liquid_pill(
                painter,
                pill_rect,
                8,
                Palette::SUBTLE_TILE_BG,
                Palette::SUBTLE_TILE_BORDER,
            );
            painter.galley(
                pos2(
                    pill_rect.left() + 5.5,
                    pill_rect.center().y - pt_galley.size().y * 0.5,
                ),
                pt_galley,
                Palette::TEXT_SECONDARY,
            );
            title_right = pill_rect.left() - 7.0;
        }
    }

    let has_second_line = show_achievements || playtime_str.is_some();
    let title_job = singleline_layout_job(
        &game.name,
        FontId::proportional(14.2),
        if launch_hovered {
            Color32::WHITE
        } else {
            Palette::TEXT_PRIMARY
        },
        (title_right - text_left).max(40.0),
    );
    let title_galley = painter.layout_job(title_job);
    let title_y = if has_second_line {
        card_rect.top() + 12.5
    } else {
        card_rect.center().y - title_galley.size().y * 0.5
    };
    let title_clip = Rect::from_min_max(
        pos2(text_left, card_rect.top() + 6.0),
        pos2(title_right, card_rect.bottom() - 6.0),
    );
    painter.with_clip_rect(title_clip).galley(
        pos2(text_left, title_y),
        title_galley,
        Palette::TEXT_PRIMARY,
    );

    if show_achievements {
        let sub_color = if ach_hovered && can_open_achievements {
            Palette::TEXT_PRIMARY
        } else {
            Palette::TEXT_SECONDARY
        };
        let sub_center_y = card_rect.bottom() - 18.0;
        let mut sub_right = text_right;

        // Compact live concurrent players pill on bottom right (when enabled)
        if show_concurrent && let Some(cnt) = game.concurrent_players {
            let cp_txt = format_concurrent_players(text.lang, cnt);
            let cp_g =
                painter.layout_no_wrap(cp_txt, FontId::proportional(7.8), Palette::TEXT_MUTED);
            let cp_w = cp_g.size().x + 14.0;
            if text_right - cp_w > text_left + 132.0 {
                let cp_rect = Rect::from_min_size(
                    pos2(text_right - cp_w, sub_center_y - 7.5),
                    Vec2::new(cp_w, 15.0),
                );
                draw_liquid_pill(
                    painter,
                    cp_rect,
                    7,
                    Palette::SUBTLE_TILE_BG,
                    Palette::SUBTLE_TILE_BORDER,
                );
                icons::people_online(
                    painter,
                    Rect::from_min_size(
                        pos2(cp_rect.left() + 3.5, cp_rect.center().y - 3.5),
                        Vec2::splat(7.0),
                    ),
                    Palette::STATUS_ONLINE,
                );
                painter.galley(
                    pos2(
                        cp_rect.left() + 11.5,
                        cp_rect.center().y - cp_g.size().y * 0.5,
                    ),
                    cp_g,
                    Palette::TEXT_MUTED,
                );
                sub_right = cp_rect.left() - 6.0;
            }
        }

        let ach_clip = Rect::from_min_max(
            pos2(text_left, card_rect.top() + 34.0),
            pos2(sub_right, card_rect.bottom() - 4.0),
        );
        let ach_painter = painter.with_clip_rect(ach_clip);

        match game.achievements {
            AchievementProgress::Available { unlocked, total } if total > 0 => {
                let count_text = format!("{unlocked} / {total}");
                let count_galley =
                    ach_painter.layout_no_wrap(count_text, FontId::proportional(10.6), sub_color);
                let count_w = count_galley.size().x;
                let count_h = count_galley.size().y;
                ach_painter.galley(
                    pos2(text_left, sub_center_y - count_h * 0.5),
                    count_galley,
                    sub_color,
                );

                let trophy_rect = Rect::from_min_size(
                    pos2(text_left + count_w + 5.0, sub_center_y - 6.0),
                    Vec2::splat(12.0),
                );
                icons::trophy(&ach_painter, trophy_rect, Palette::ACCENT_GOLD);

                let lbl_left = trophy_rect.right() + 5.0;
                if sub_right > lbl_left + 12.0 {
                    let lbl_job = singleline_layout_job(
                        text.achievements_label,
                        FontId::proportional(10.6),
                        sub_color,
                        (sub_right - lbl_left).max(12.0),
                    );
                    let lbl_galley = ach_painter.layout_job(lbl_job);
                    let lbl_h = lbl_galley.size().y;
                    ach_painter.galley(
                        pos2(lbl_left, sub_center_y - lbl_h * 0.5),
                        lbl_galley,
                        sub_color,
                    );
                }
            }
            AchievementProgress::Available { .. } | AchievementProgress::NoneForGame => {
                let empty_job = singleline_layout_job(
                    text.no_achievements,
                    FontId::proportional(10.4),
                    Palette::TEXT_MUTED,
                    (sub_right - text_left).max(12.0),
                );
                let empty_galley = ach_painter.layout_job(empty_job);
                ach_painter.galley(
                    pos2(text_left, sub_center_y - empty_galley.size().y * 0.5),
                    empty_galley,
                    Palette::TEXT_MUTED,
                );
            }
            AchievementProgress::UnavailablePrivate => {
                let priv_job = singleline_layout_job(
                    text.achievements_unavailable,
                    FontId::proportional(10.4),
                    Palette::TEXT_MUTED,
                    (sub_right - text_left).max(12.0),
                );
                let priv_galley = ach_painter.layout_job(priv_job);
                ach_painter.galley(
                    pos2(text_left, sub_center_y - priv_galley.size().y * 0.5),
                    priv_galley,
                    Palette::TEXT_MUTED,
                );
            }
        }

        draw_activity_ring(
            painter,
            ring_rect,
            game.achievements.ratio(),
            game.achievements.percentage(),
            ring_gradient,
            if can_open_achievements {
                ach_hover_t
            } else {
                0.0
            },
        );
    } else if let Some(pt) = playtime_str.as_deref() {
        let sub_center_y = card_rect.bottom() - 18.0;
        let clock_rect =
            Rect::from_min_size(pos2(text_left, sub_center_y - 5.75), Vec2::splat(11.5));
        icons::clock(painter, clock_rect, Palette::TEXT_MUTED);
        let pt_job = singleline_layout_job(
            pt,
            FontId::proportional(10.6),
            Palette::TEXT_SECONDARY,
            (text_right - (clock_rect.right() + 5.0)).max(40.0),
        );
        let pt_galley = painter.layout_job(pt_job);
        painter.galley(
            pos2(
                clock_rect.right() + 5.0,
                sub_center_y - pt_galley.size().y * 0.5,
            ),
            pt_galley,
            Palette::TEXT_SECONDARY,
        );
    }

    let run_link = SteamLink::RunGame(game.app_id);
    let run_url = run_link.to_url().unwrap_or_default();
    let is_installed = installed_dir.is_some();
    let launch_tooltip = |ui: &mut egui::Ui| {
        ui.horizontal(|ui| {
            let (tri_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            icons::play_triangle(ui.painter(), tri_rect, ring_gradient[1]);
            ui.label(
                RichText::new(text.launch_tooltip_title)
                    .size(11.0)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
            );
        });
        let sub = if is_installed {
            format!("{} • ({run_url})", text.installed_badge)
        } else {
            format!("({run_url})")
        };
        ui.label(RichText::new(sub).size(9.0).color(Palette::TEXT_MUTED));
    };
    let launch_resp = launch_resp.on_hover_ui(launch_tooltip);
    let launch_bot_resp = launch_bot_resp.map(|r| r.on_hover_ui(launch_tooltip));

    let ach_link = SteamLink::GameAchievements {
        steam_id64,
        app_id: game.app_id,
    };
    let ach_url = ach_link.to_url().unwrap_or_default();
    let ach_tooltip = |ui: &mut egui::Ui| {
        ui.horizontal(|ui| {
            let (t_rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
            icons::trophy(ui.painter(), t_rect, Palette::ACCENT_GOLD);
            ui.label(
                RichText::new(text.achievements_label)
                    .size(11.0)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
            );
        });
        if can_open_achievements {
            ui.label(
                RichText::new(format!("({ach_url})"))
                    .size(8.8)
                    .color(Palette::TEXT_MUTED),
            );
        } else {
            show_frosted_tooltip_body(ui, text.no_achievements, None);
        }
    };
    let ring_resp = ring_resp.map(|r| r.on_hover_ui(ach_tooltip));
    let ach_text_resp = ach_text_resp.map(|r| r.on_hover_ui(ach_tooltip));

    let ach_clicked = ring_resp.as_ref().is_some_and(egui::Response::clicked)
        || ach_text_resp.as_ref().is_some_and(egui::Response::clicked);
    let launch_clicked = launch_resp.clicked()
        || launch_bot_resp
            .as_ref()
            .is_some_and(egui::Response::clicked);

    if ach_clicked {
        if can_open_achievements {
            intents.push(UiIntent::OpenSteamLink(ach_link));
        }
    } else if launch_clicked {
        intents.push(UiIntent::OpenSteamLink(run_link));
    }

    let app_id = game.app_id;
    let dir_owned = installed_dir.map(std::path::Path::to_path_buf);
    launch_resp.context_menu(|ui| {
        render_extended_game_menu(ui, app_id, steam_id64, dir_owned.as_deref(), text, intents);
    });
    if let Some(bot_r) = launch_bot_resp {
        let dir_owned2 = installed_dir.map(std::path::Path::to_path_buf);
        bot_r.context_menu(|ui| {
            render_extended_game_menu(ui, app_id, steam_id64, dir_owned2.as_deref(), text, intents);
        });
    }
}

fn format_game_playtime(game: &RecentGame, text: &'static UiText) -> Option<String> {
    let has_2w = game.playtime_2weeks_mins > 0;
    let has_total = game.playtime_forever_mins > 0;
    let total_hrs = (f64::from(game.playtime_forever_mins) / 60.0).round() as u32;
    let two_w_hrs = f64::from(game.playtime_2weeks_mins) / 60.0;

    match (has_2w, has_total) {
        (true, true) => Some(format!(
            "{two_w_hrs:.1}{} ({}) • {total_hrs}{}",
            text.hour_unit_short, text.playtime_2w_short, text.hour_unit_short
        )),
        (false, true) => Some(format!(
            "{total_hrs}{} {}",
            text.hour_unit_short, text.playtime_total_short
        )),
        (true, false) => Some(format!(
            "{two_w_hrs:.1}{} ({})",
            text.hour_unit_short, text.playtime_2w_short
        )),
        (false, false) => None,
    }
}

fn render_empty_game_slot(
    ui: &mut egui::Ui,
    width: f32,
    widget_style: WidgetStyle,
    native_blur: bool,
    transparency: u8,
    text: &'static UiText,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, CARD_HEIGHT), Sense::hover());
    draw_liquid_glass_card(
        ui.painter(),
        rect,
        CARD_RADIUS,
        0.0,
        widget_style,
        native_blur,
        transparency,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text.empty_game_slot,
        FontId::proportional(11.0),
        Palette::TEXT_MUTED,
    );
}
