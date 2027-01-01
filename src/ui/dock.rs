//! Horizontal Dock / Strip layout mode (`960×112`) combining Profile / Now Playing,
//! horizontal Quick Launch tiles + Feeling Lucky picker, online friends avatar strip,
//! and window/settings controls in a single Apple Liquid Glass bar.

use egui::{
    Color32, CornerRadius, FontId, Image, PointerButton, Rect, RichText, Role, Sense, Stroke,
    StrokeKind, Vec2, ViewportCommand, WidgetInfo, pos2,
};

use super::friends::{self, Person};
use crate::config::{AppConfig, FriendClickAction, MAX_DOCK_WIDTH, MIN_DOCK_WIDTH, WindowPinMode};
use crate::i18n::{UiText, format_duration_compact, friend_playing_label, persona_state_label};
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    Palette, accent_palette, draw_circular_avatar_placeholder, draw_liquid_glass_card,
    draw_liquid_pill, draw_monogram_tile, show_frosted_tooltip_body, singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Renders the full Horizontal Dock bar filling `ui.max_rect()`.
pub fn render_horizontal_dock(
    ui: &mut egui::Ui,
    state: &UiState,
    eff_cfg: &AppConfig,
    dock_resize_offset_x: &mut Option<f32>,
    intents: &mut Vec<UiIntent>,
) {
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;
    let locked_desktop = state.config.window_pin_mode == WindowPinMode::PinToDesktop;

    let bar_rect = ui.available_rect_before_wrap();
    let dock_rect = Rect::from_min_max(bar_rect.left_top(), bar_rect.right_bottom())
        .shrink2(Vec2::new(6.0, 6.0));

    if !locked_desktop {
        let drag_rect = Rect::from_min_max(
            dock_rect.left_top(),
            pos2(
                (dock_rect.right() - 10.0).max(dock_rect.left() + 20.0),
                dock_rect.bottom(),
            ),
        );
        let drag_resp = ui.interact(
            drag_rect,
            ui.scope_id().with("dock_drag_handle"),
            Sense::drag(),
        );
        if drag_resp.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    draw_liquid_glass_card(
        ui.painter(),
        dock_rect,
        24,
        0.0,
        widget_style,
        native_blur,
        transparency,
    );

    let right_pad = if locked_desktop { 14.0 } else { 20.0 };
    let inner = Rect::from_min_max(
        pos2(dock_rect.left() + 14.0, dock_rect.top() + 10.0),
        pos2(dock_rect.right() - right_pad, dock_rect.bottom() - 10.0),
    );
    let cy = inner.center().y;

    // 1. Left: Logo + Profile Avatar (optional XP ring) + compact status / Now Playing
    let logo_rect = Rect::from_min_size(pos2(inner.left(), cy - 16.0), Vec2::splat(32.0));
    icons::steam_pulse_logo_accent(ui.painter(), logo_rect, accent.primary);

    let mut left_x = logo_rect.right() + 10.0;
    if let Some(dashboard) = &state.dashboard {
        let profile = &dashboard.profile;
        let avatar_rect = Rect::from_min_size(pos2(left_x, cy - 18.0), Vec2::splat(36.0));
        let profile_hit =
            Rect::from_min_size(pos2(left_x - 2.0, cy - 22.0), Vec2::new(190.0, 44.0));
        let p_resp = ui.interact(
            profile_hit,
            ui.scope_id().with("dock_profile_btn"),
            Sense::click(),
        );
        p_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.profile_btn_a11y));

        if let Some(tex) = state
            .textures
            .get(&AssetKey::ProfileAvatar(profile.steam_id64))
            .or_else(|| state.textures.get(&AssetKey::Avatar(profile.steam_id64)))
        {
            Image::new(tex)
                .fit_to_exact_size(avatar_rect.size())
                .paint_at(ui, avatar_rect);
        } else {
            draw_circular_avatar_placeholder(
                ui.painter(),
                avatar_rect,
                &profile.persona_name,
                profile.steam_id64,
            );
        }

        if eff_cfg.show_xp_ring
            && let Some(xp) = &profile.level_xp
        {
            super::header::draw_xp_ring(
                ui.painter(),
                avatar_rect.center(),
                avatar_rect.width() * 0.5 + 2.5,
                xp.progress_ratio(),
                accent.primary,
            );
        }

        let txt_x = avatar_rect.right() + 10.0;
        let name_job = singleline_layout_job(
            &profile.persona_name,
            FontId::proportional(12.2),
            Palette::TEXT_PRIMARY,
            132.0,
        );
        let name_galley = ui.painter().layout_job(name_job);
        ui.painter()
            .galley(pos2(txt_x, cy - 15.0), name_galley, Palette::TEXT_PRIMARY);

        let sub_text = if let Some(sess) = &dashboard.now_playing {
            let dur = format_duration_compact(text.lang, state.now_utc - sess.started_at_utc);
            format!("{} • {dur}", sess.game_name)
        } else {
            persona_state_label(text.lang, profile.persona_state).to_owned()
        };
        let sub_col = if dashboard.now_playing.is_some() || profile.is_online() {
            Palette::STATUS_ONLINE_TEXT
        } else {
            Palette::TEXT_MUTED
        };
        let sub_job = singleline_layout_job(sub_text, FontId::proportional(9.2), sub_col, 134.0);
        let sub_galley = ui.painter().layout_job(sub_job);
        ui.painter()
            .galley(pos2(txt_x, cy + 3.0), sub_galley, sub_col);

        if p_resp
            .on_hover_ui(|ui| show_frosted_tooltip_body(ui, text.view_profile, None))
            .clicked()
        {
            intents.push(UiIntent::OpenSteamLink(SteamLink::UserProfile(
                profile.steam_id64,
            )));
        }
        left_x = profile_hit.right() + 12.0;
    }

    // Divider
    ui.painter().line_segment(
        [
            pos2(left_x, inner.top() + 8.0),
            pos2(left_x, inner.bottom() - 8.0),
        ],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
    );
    left_x += 12.0;

    // 2. Right controls (reserved first so center Quick Launch knows exact room)
    let mut right_x = inner.right();
    if !locked_desktop {
        let btn_s = 26.0;
        let gap = 5.0;
        let min_rect =
            Rect::from_min_size(pos2(right_x - btn_s, cy - btn_s * 0.5), Vec2::splat(btn_s));
        let set_rect = Rect::from_min_size(
            pos2(min_rect.left() - gap - btn_s, cy - btn_s * 0.5),
            Vec2::splat(btn_s),
        );
        let ref_rect = Rect::from_min_size(
            pos2(set_rect.left() - gap - btn_s, cy - btn_s * 0.5),
            Vec2::splat(btn_s),
        );
        let pin_rect = Rect::from_min_size(
            pos2(ref_rect.left() - gap - btn_s, cy - btn_s * 0.5),
            Vec2::splat(btn_s),
        );

        // Minimize
        let min_resp = ui.interact(min_rect, ui.scope_id().with("dock_min"), Sense::click());
        min_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.minimize_btn_a11y));
        draw_dock_btn(ui.painter(), min_rect, min_resp.hovered());
        icons::minimize_tray(ui.painter(), min_rect.shrink(5.0), Palette::TEXT_SECONDARY);
        if min_resp.clicked() {
            intents.push(UiIntent::HideToTray);
        }

        // Settings
        let set_resp = ui.interact(
            set_rect,
            ui.scope_id().with("dock_settings"),
            Sense::click(),
        );
        set_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.open_settings));
        draw_dock_btn(ui.painter(), set_rect, set_resp.hovered());
        icons::gear(ui.painter(), set_rect.shrink(5.0), Palette::TEXT_PRIMARY);
        if set_resp.clicked() {
            intents.push(UiIntent::OpenSettings {
                focus_quick_launch: false,
            });
        }

        // Refresh
        let ref_resp = ui.interact(ref_rect, ui.scope_id().with("dock_refresh"), Sense::click());
        ref_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.refresh_a11y));
        draw_dock_btn(ui.painter(), ref_rect, ref_resp.hovered());
        icons::refresh(ui.painter(), ref_rect.shrink(5.0), 0.0, accent.primary);
        if ref_resp.clicked() {
            intents.push(UiIntent::TriggerRefresh);
        }

        // Pin
        let pin_resp = ui.interact(pin_rect, ui.scope_id().with("dock_pin"), Sense::click());
        pin_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.pin_btn_a11y));
        draw_dock_btn(ui.painter(), pin_rect, pin_resp.hovered());
        icons::pin(
            ui.painter(),
            pin_rect.shrink(5.0),
            state.config.window_pin_mode,
        );
        if pin_resp.clicked() {
            intents.push(UiIntent::CyclePinMode);
        }

        right_x = pin_rect.left() - 12.0;
    }

    let slots: Vec<_> = (0..eff_cfg.quick_launch_count)
        .filter(|&i| {
            eff_cfg.show_quick_launch_block
                && ((eff_cfg.epic_enabled
                    && !state.demo_mode
                    && eff_cfg.epic_slots.get(i).is_some_and(|v| !v.is_empty()))
                    || state
                        .dashboard
                        .as_ref()
                        .is_some_and(|d| d.quick_launch.get(i).is_some_and(Option::is_some)))
        })
        .collect();
    if eff_cfg.friends_visible() {
        let (total_online, mut visible_friends) = friends::roster(state);
        let reserve = if eff_cfg.show_quick_launch_block {
            (slots.len() as f32 * 29. + 42.).max(128.)
        } else {
            0.
        };
        let capacity = ((right_x - left_x - reserve - 64.) / 33.) as usize;
        visible_friends.truncate(capacity.min(eff_cfg.friends_max_visible as usize));
        let badge_txt = total_online.to_string();
        let bg = ui.painter().layout_no_wrap(
            badge_txt,
            FontId::proportional(9.2),
            Palette::STATUS_ONLINE_TEXT,
        );
        let bw = (bg.size().x + 12.0).max(24.0);
        let br = Rect::from_min_size(pos2(right_x - bw, cy - 10.0), Vec2::new(bw, 20.0));
        draw_liquid_pill(
            ui.painter(),
            br,
            10,
            Palette::STATUS_ONLINE_BG,
            Palette::STATUS_ONLINE_BORDER,
        );
        ui.painter().galley(
            pos2(
                br.center().x - bg.size().x * 0.5,
                br.center().y - bg.size().y * 0.5,
            ),
            bg,
            Palette::STATUS_ONLINE_TEXT,
        );
        friends::epic_connect_button(ui, state, br, intents);
        right_x = br.left() - 8.0;

        let av_s = 28.0;
        let av_gap = 5.0;
        for (idx, friend) in visible_friends.iter().rev().enumerate() {
            let av_rect =
                Rect::from_min_size(pos2(right_x - av_s, cy - av_s * 0.5), Vec2::splat(av_s));
            let friend = match friend {
                Person::Steam(f) => f,
                Person::Epic(f) => {
                    let label = format!("EPIC · {} · {}", f.name, f.status);
                    let r = ui.interact(
                        av_rect,
                        ui.scope_id().with(("dock_epic", idx)),
                        Sense::hover(),
                    );
                    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
                    r.on_hover_text(label);
                    let p = ui.painter();
                    p.circle_filled(av_rect.center(), 14., Color32::from_rgb(32, 45, 69));
                    p.circle_stroke(
                        av_rect.center(),
                        14.,
                        Stroke::new(
                            1.3,
                            if f.playing() {
                                accent.primary
                            } else {
                                Palette::STATUS_ONLINE
                            },
                        ),
                    );
                    p.text(
                        av_rect.center() - Vec2::new(0., 3.),
                        egui::Align2::CENTER_CENTER,
                        f.name.chars().next().unwrap_or('?'),
                        FontId::proportional(13.),
                        Palette::TEXT_PRIMARY,
                    );
                    p.text(
                        av_rect.center() + Vec2::new(0., 7.),
                        egui::Align2::CENTER_CENTER,
                        "EPIC",
                        FontId::proportional(7.),
                        Palette::INFO_TEXT,
                    );
                    right_x = av_rect.left() - av_gap;
                    continue;
                }
            };
            let resp = ui.interact(
                av_rect,
                ui.scope_id().with(("dock_friend", idx, friend.steam_id64)),
                Sense::click(),
            );
            let label = format!("{} {}", text.friend_a11y_prefix, friend.persona_name);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label.clone()));

            if let Some(tex) = state.textures.get(&AssetKey::Avatar(friend.steam_id64)) {
                Image::new(tex)
                    .fit_to_exact_size(av_rect.size())
                    .paint_at(ui, av_rect);
            } else {
                draw_circular_avatar_placeholder(
                    ui.painter(),
                    av_rect,
                    &friend.persona_name,
                    friend.steam_id64,
                );
            }
            let ring_col = if friend.is_in_game() {
                accent.primary
            } else {
                Palette::STATUS_ONLINE
            };
            ui.painter().circle_stroke(
                av_rect.center(),
                av_s * 0.5,
                Stroke::new(if resp.hovered() { 1.8 } else { 1.2 }, ring_col),
            );

            let playing = friend_playing_label(
                text.lang,
                friend.current_game_name.as_deref(),
                friend.current_game_id,
            );
            let resp = resp.on_hover_ui(|ui| {
                show_frosted_tooltip_body(
                    ui,
                    &friend.persona_name,
                    playing
                        .as_deref()
                        .or(Some(persona_state_label(text.lang, friend.persona_state))),
                );
            });
            if resp.clicked() {
                let link = match eff_cfg.friend_click_action {
                    FriendClickAction::Chat => SteamLink::FriendChat(friend.steam_id64),
                    FriendClickAction::Profile => SteamLink::UserProfile(friend.steam_id64),
                };
                intents.push(UiIntent::OpenSteamLink(link));
            }
            right_x = av_rect.left() - av_gap;
        }
        right_x -= 8.0;
        ui.painter().line_segment(
            [
                pos2(right_x, inner.top() + 8.0),
                pos2(right_x, inner.bottom() - 8.0),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
        );
        right_x -= 10.0;
    }

    let space = (right_x - left_x).max(0.);
    let dice = if eff_cfg.show_quick_launch_block {
        42.
    } else {
        0.
    };
    let count = slots.len() as f32;
    let mut cards = Vec::new();
    if let Some(d) = &state.dashboard {
        use crate::config::DashboardSection::*;
        let hours = |mins| crate::i18n::format_hours_short(text.lang, mins);
        for section in &eff_cfg.section_order {
            match section {
                NowPlaying if eff_cfg.show_now_playing_banner => {
                    if let Some(g) = &d.now_playing {
                        cards.push((text.now_playing_badge, g.game_name.clone()));
                    }
                }
                StatsStrip if eff_cfg.show_stats_strip => cards.push((
                    text.stat_library_games,
                    format!(
                        "{} · {}",
                        d.total_owned_games,
                        hours(d.total_lifetime_playtime_mins)
                    ),
                )),
                Downloads
                    if eff_cfg.show_downloads_card
                        && !state.local_steam.active_downloads.is_empty() =>
                {
                    cards.push((
                        text.downloads_title,
                        state.local_steam.active_downloads.len().to_string(),
                    ))
                }
                Games if eff_cfg.show_games_block => {
                    let epic = if eff_cfg.epic_enabled
                        && eff_cfg.games_display_source == crate::config::GamesDisplaySource::Pinned
                        && !state.demo_mode
                    {
                        eff_cfg.epic_pinned.first().and_then(|id| {
                            state
                                .settings_draft
                                .epic
                                .games()
                                .iter()
                                .find(|g| g.id == *id)
                        })
                    } else {
                        None
                    };
                    if let Some(g) = epic {
                        cards.push((text.tab_games, format!("Epic · {}", g.title)));
                    } else if let Some(g) = d.last_3_games.first() {
                        cards.push((
                            text.tab_games,
                            format!("{} · {}", g.name, hours(g.playtime_forever_mins)),
                        ));
                    }
                }
                Playtime if eff_cfg.show_playtime_chart => {
                    cards.push((text.playtime_mode_14d, hours(d.total_playtime_2weeks_mins)))
                }
                WishlistDeals if eff_cfg.show_wishlist_deals => {
                    if let Some(g) = state.giveaways.first() {
                        cards.push((text.wishlist_title, format!("EPIC · {} · -100%", g.title)));
                    } else if let Some(w) = d.wishlist_deals.first() {
                        cards.push((
                            text.wishlist_title,
                            format!("-{}% · {}", w.discount_percent, w.name),
                        ));
                    }
                }
                GameNews if eff_cfg.show_game_news => {
                    if let Some(n) = d.game_news.first() {
                        cards.push((text.news_title, n.title.clone()));
                    }
                }
                RareAchievements if eff_cfg.show_rare_achievements => {
                    if let Some(a) = d
                        .achievement_showcase
                        .tiles(eff_cfg.achievement_mode)
                        .into_iter()
                        .flatten()
                        .next()
                    {
                        cards.push((text.rare_ach_title, a.display_name.clone()));
                    }
                }
                Screenshots if eff_cfg.show_screenshots_strip => cards.push((
                    text.screenshots_title,
                    state.local_steam.recent_screenshots.len().to_string(),
                )),
                _ => {}
            }
        }
    }
    cards.truncate(((space - dice - count * 48.) / 134.) as usize);
    let card_count = cards.len() as f32;
    let pitch = ((space - dice - card_count * 134.) / count.max(1.)).clamp(
        28.,
        if cards.is_empty() {
            space.max(34.)
        } else {
            86.
        },
    );
    let tile_s = (pitch - 6.).min(58.).min(inner.height().max(28.));
    let tile_gap = pitch - tile_s;
    let mut x = left_x + if count > 0. { tile_gap * 0.5 } else { 0. };
    if let Some(dashboard) = &state.dashboard {
        let steam_id64 = dashboard.profile.steam_id64;
        for idx in slots {
            if x + tile_s > right_x - 42.0 {
                break;
            }
            let base_rect = Rect::from_min_size(pos2(x, cy - tile_s * 0.5), Vec2::splat(tile_s));
            if super::epic::tile(ui, state, idx, base_rect, intents) {
                x += tile_s + tile_gap;
                continue;
            }
            let Some(item) = dashboard.quick_launch.get(idx).and_then(Option::as_ref) else {
                continue;
            };
            let resp = ui.interact(
                base_rect,
                ui.scope_id().with(("dock_ql", idx, item.app_id)),
                Sense::click(),
            );
            let label = format!("{} {}", text.ql_a11y_prefix, item.name);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label.clone()));

            let hover_t = ui.ctx().animate_bool_with_time(
                ui.scope_id().with(("dock_ql_anim", idx, item.app_id)),
                resp.hovered(),
                0.12,
            );
            let draw_rect = base_rect.translate(Vec2::new(0.0, -2.5 * hover_t));
            if let Some(tex) = state.textures.get(&AssetKey::GameCover(item.app_id)) {
                Image::new(tex)
                    .corner_radius(CornerRadius::same(11))
                    .fit_to_exact_size(draw_rect.size())
                    .paint_at(ui, draw_rect);
            } else {
                draw_monogram_tile(ui.painter(), draw_rect, 11, &item.name, item.app_id);
            }
            ui.painter().rect_stroke(
                draw_rect,
                CornerRadius::same(11),
                Stroke::new(
                    1.0 + hover_t * 0.5,
                    if resp.hovered() {
                        accent.primary
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 34)
                    },
                ),
                StrokeKind::Inside,
            );
            if state.local_steam.installed_games.contains_key(&item.app_id) {
                ui.painter().circle_filled(
                    pos2(draw_rect.right() - 6.0, draw_rect.bottom() - 6.0),
                    3.2,
                    Palette::STATUS_ONLINE,
                );
            }

            let resp = resp.on_hover_ui(|ui| {
                ui.label(
                    RichText::new(format!("{} {}", text.ql_launch_tooltip_prefix, item.name))
                        .size(10.5)
                        .strong()
                        .color(Palette::TEXT_PRIMARY),
                );
            });
            if resp.clicked() {
                intents.push(UiIntent::OpenSteamLink(SteamLink::RunGame(item.app_id)));
            }
            let install_dir = state
                .local_steam
                .installed_games
                .get(&item.app_id)
                .map(|g| g.install_dir.clone());
            let app_id = item.app_id;
            resp.context_menu(|ui| {
                super::games::render_extended_game_menu(
                    ui,
                    app_id,
                    steam_id64,
                    install_dir.as_deref(),
                    text,
                    intents,
                );
            });
            x += tile_s + tile_gap;
        }
    }

    if count > 0. {
        x -= tile_gap * 0.5;
    }
    let card_width = (right_x - x - dice) / card_count.max(1.);
    for (idx, (title, value)) in cards.into_iter().enumerate() {
        let rect = Rect::from_center_size(
            pos2(x + dice + card_width * (idx as f32 + 0.5), cy),
            Vec2::new(card_width - 8., inner.height().min(58.)),
        );
        let offer = title == text.wishlist_title;
        let label = format!("{title} · {value}");
        let resp = ui.interact(
            rect,
            ui.scope_id().with(("dock_summary", idx)),
            if offer {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if offer && resp.clicked() {
            if let Some(g) = state.giveaways.first() {
                intents.push(UiIntent::OpenExternalUrl(g.url.clone()));
            } else if let Some(w) = state
                .dashboard
                .as_ref()
                .and_then(|d| d.wishlist_deals.first())
            {
                intents.push(UiIntent::OpenSteamLink(SteamLink::StorePage(w.app_id)));
            }
        }
        resp.widget_info(|| {
            WidgetInfo::labeled(if offer { Role::Button } else { Role::Label }, true, &label)
        });
        resp.on_hover_text(label);
        let p = ui.painter();
        p.rect_filled(rect, 12., Color32::from_black_alpha(66));
        for (line, size, dy, color) in [
            (title, 10., -10., accent.primary),
            (value.as_str(), 13., 9., Palette::TEXT_PRIMARY),
        ] {
            let g = p.layout_job(singleline_layout_job(
                line,
                FontId::proportional(size),
                color,
                rect.width() - 20.,
            ));
            p.galley(
                pos2(rect.left() + 10., cy + dy - g.size().y * 0.5),
                g,
                color,
            );
        }
    }
    // Feeling Lucky Dice button
    if eff_cfg.show_quick_launch_block && x + 36.0 <= right_x {
        let dice_rect = Rect::from_min_size(pos2(x + 2.0, cy - 16.0), Vec2::splat(32.0));
        let d_resp = ui.interact(
            dice_rect,
            ui.scope_id().with("dock_lucky_dice"),
            Sense::click(),
        );
        d_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.lucky_btn_a11y));
        draw_liquid_pill(
            ui.painter(),
            dice_rect,
            10,
            if d_resp.hovered() {
                accent.pill_bg
            } else {
                Palette::SUBTLE_TILE_BG
            },
            if d_resp.hovered() {
                accent.pill_border
            } else {
                Palette::SUBTLE_TILE_BORDER
            },
        );
        icons::dice(
            ui.painter(),
            dice_rect.shrink(6.0),
            if d_resp.hovered() {
                Color32::WHITE
            } else {
                accent.primary
            },
        );
        if d_resp
            .on_hover_ui(|ui| {
                show_frosted_tooltip_body(
                    ui,
                    text.lucky_tooltip_title,
                    Some(text.lucky_tooltip_hint),
                );
            })
            .clicked()
        {
            intents.push(UiIntent::RollRandomGame);
        }
    }

    // Optional picked random game floating chip above/inside right edge of dock center
    if let Some((pick_id, pick_name)) = &state.random_game_pick {
        let chip_w = 148.0_f32.min((right_x - left_x).max(80.0));
        let chip_rect = Rect::from_center_size(
            pos2((left_x + right_x) * 0.5, dock_rect.bottom() - 14.0),
            Vec2::new(chip_w, 22.0),
        );
        draw_liquid_pill(
            ui.painter(),
            chip_rect,
            11,
            Palette::TOOLTIP_BG,
            accent.pill_border,
        );
        let x_rect = Rect::from_min_size(
            pos2(chip_rect.right() - 20.0, chip_rect.top() + 2.0),
            Vec2::splat(18.0),
        );
        let launch_rect = Rect::from_min_max(
            chip_rect.left_top(),
            pos2(x_rect.left(), chip_rect.bottom()),
        );
        let l_resp = ui.interact(
            launch_rect,
            ui.scope_id().with("dock_pick_launch"),
            Sense::click(),
        );
        let launch_label = format!("{} {pick_name}", text.launch_a11y_prefix);
        l_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, launch_label.clone()));
        let x_resp = ui.interact(
            x_rect,
            ui.scope_id().with("dock_pick_dismiss"),
            Sense::click(),
        );
        x_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.dismiss_banner));
        let job = singleline_layout_job(
            pick_name,
            FontId::proportional(9.4),
            Palette::TEXT_PRIMARY,
            launch_rect.width() - 10.0,
        );
        let g = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(
                launch_rect.left() + 8.0,
                launch_rect.center().y - g.size().y * 0.5,
            ),
            g,
            Palette::TEXT_PRIMARY,
        );
        icons::close_x(ui.painter(), x_rect.shrink(4.5), Palette::TEXT_MUTED);
        if l_resp.clicked() {
            intents.push(UiIntent::OpenSteamLink(SteamLink::RunGame(*pick_id)));
        }
        if x_resp.clicked() {
            intents.push(UiIntent::DismissRandomPick);
        }
    }

    // 5. Right-edge live resize grip (hidden when pinned to desktop)
    if !locked_desktop {
        let grip_rect = Rect::from_min_max(
            pos2(dock_rect.right() - 10.0, dock_rect.top() + 14.0),
            pos2(dock_rect.right(), dock_rect.bottom() - 14.0),
        );
        let grip_resp = ui.interact(
            grip_rect,
            ui.scope_id().with("dock_resize_grip"),
            Sense::click_and_drag(),
        );
        grip_resp
            .widget_info(|| WidgetInfo::labeled(Role::Button, true, text.dock_resize_grip_a11y));

        let active = grip_resp.hovered() || grip_resp.dragged();
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let pill_rect = Rect::from_center_size(
            pos2(dock_rect.right() - 5.0, dock_rect.center().y),
            Vec2::new(3.0, 32.0),
        );
        let pill_color = if active {
            accent.primary
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 52)
        };
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(2), pill_color);

        let bar_w = bar_rect.width().max(MIN_DOCK_WIDTH);
        if grip_resp.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
        {
            *dock_resize_offset_x = Some(bar_w - pos.x);
        }
        if grip_resp.dragged() {
            let new_w = if let (Some(offset), Some(pos)) = (
                *dock_resize_offset_x,
                ui.input(|i| i.pointer.latest_pos().or(i.pointer.interact_pos())),
            ) {
                pos.x + offset
            } else {
                bar_w + grip_resp.drag_delta().x
            };
            let clamped = new_w.clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH).round() as u16;
            if (f32::from(clamped) - bar_w).abs() >= 1.0 {
                intents.push(UiIntent::LiveResizeDockWidth {
                    width: clamped,
                    commit: false,
                });
            }
        }
        if grip_resp.drag_stopped() {
            let new_w = if let (Some(offset), Some(pos)) = (
                dock_resize_offset_x.take(),
                ui.input(|i| i.pointer.latest_pos().or(i.pointer.interact_pos())),
            ) {
                pos.x + offset
            } else {
                bar_w + grip_resp.drag_delta().x
            };
            let clamped = new_w.clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH).round() as u16;
            intents.push(UiIntent::LiveResizeDockWidth {
                width: clamped,
                commit: true,
            });
        }
        let grip_resp = grip_resp.on_hover_ui(|ui| {
            show_frosted_tooltip_body(ui, text.dock_resize_grip_tooltip, None);
        });
        if grip_resp.double_clicked() {
            intents.push(UiIntent::ToggleFitMonitor);
        }
    }
}

fn draw_dock_btn(painter: &egui::Painter, rect: Rect, hovered: bool) {
    draw_liquid_pill(
        painter,
        rect,
        8,
        if hovered {
            Color32::from_rgba_unmultiplied(255, 255, 255, 34)
        } else {
            Palette::SUBTLE_TILE_BG
        },
        if hovered {
            Palette::CARD_BORDER_HOVER
        } else {
            Palette::SUBTLE_TILE_BORDER
        },
    );
}
