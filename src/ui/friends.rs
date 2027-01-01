//! Block C Left — Friends Online Liquid Glass Bento card with dynamic active badge,
//! strictly single-line clipped game pills, configurable left-click action, and context menu.

use egui::{
    Align2, Color32, CornerRadius, FontId, Image, Rect, RichText, Role, Sense, Vec2, WidgetInfo,
    pos2,
};

use crate::config::FriendClickAction;
use crate::i18n::{UiText, format_active_friends_badge, friend_playing_label, persona_state_label};
use crate::models::{FriendSummary, FriendsListState};
use crate::steam_links::SteamLink;
use crate::worker::AssetKey;

use super::theme::{
    BENTO_CARD_RADIUS, Palette, draw_circular_avatar_placeholder, draw_liquid_glass_card,
    draw_liquid_pill, draw_skeleton_rect, friend_pill_colors, show_frosted_tooltip_body,
    singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Default minimum height of Block C Bento cards (Friends Online & Quick Launch).
pub const BENTO_ROW_HEIGHT: f32 = 196.0;

/// Computes the target Friends card height for `max_visible` rows (`3..=12`).
#[must_use]
pub fn compute_friends_card_height(max_visible: u8) -> f32 {
    46.0 + f32::from(max_visible.clamp(
        crate::config::MIN_FRIENDS_VISIBLE,
        crate::config::MAX_FRIENDS_VISIBLE,
    )) * 26.5
}

/// Renders the Friends Online Bento card inside an exact `(width, card_height)` rect.
pub fn render_friends_card(
    ui: &mut egui::Ui,
    width: f32,
    card_height: f32,
    state: &UiState,
    intents: &mut Vec<UiIntent>,
) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;
    let max_visible = eff_cfg.friends_max_visible.clamp(
        crate::config::MIN_FRIENDS_VISIBLE,
        crate::config::MAX_FRIENDS_VISIBLE,
    ) as usize;

    let click_action = eff_cfg.friend_click_action;
    let favorite_ids = &eff_cfg.favorite_friend_ids;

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

    let painter = ui.painter();
    let inner = card_rect.shrink2(Vec2::new(12.0, 9.5));
    let header_y = inner.top() + 7.5;

    let title_galley = painter.layout_no_wrap(
        text.friends_section_title.to_owned(),
        FontId::proportional(10.0),
        Palette::TEXT_SECTION,
    );
    let title_w = title_galley.size().x;
    painter.galley(
        pos2(inner.left(), header_y - title_galley.size().y * 0.5),
        title_galley,
        Palette::TEXT_SECTION,
    );

    let icon_rect = Rect::from_min_size(
        pos2(inner.right() - 16.0, header_y - 7.5),
        Vec2::splat(15.0),
    );
    icons::friends_group(painter, icon_rect, Palette::TEXT_SECONDARY);

    let badge_x = inner.left() + title_w + 8.0;
    let max_badge_w = (icon_rect.left() - 6.0 - badge_x).max(40.0);

    epic_connect_button(ui, state, icon_rect, intents);
    let (total_online, visible_friends) = roster(state);
    let steam = state
        .dashboard
        .as_ref()
        .filter(|_| eff_cfg.show_friends_block && visible_friends.is_empty())
        .map(|d| &d.friends);
    match steam {
        None | Some(FriendsListState::Loaded { .. }) => {
            draw_active_badge(
                painter,
                pos2(badge_x, header_y),
                max_badge_w,
                total_online,
                text,
            );
            if visible_friends.is_empty() && state.dashboard.is_none() && eff_cfg.show_friends_block
            {
                draw_skeleton_rect(
                    painter,
                    Rect::from_min_size(
                        inner.min + Vec2::new(0., 24.),
                        Vec2::new(inner.width(), 20.),
                    ),
                    7,
                    ui.input(|i| i.time),
                );
                return;
            }
            if visible_friends.is_empty() {
                let msg_rect = Rect::from_center_size(
                    pos2(inner.center().x, inner.center().y + 10.0),
                    Vec2::new(inner.width(), 22.0),
                );
                let msg_resp = ui.interact(
                    msg_rect,
                    ui.scope_id().with("friends_empty_lbl"),
                    Sense::hover(),
                );
                msg_resp
                    .widget_info(|| WidgetInfo::labeled(Role::Label, true, text.no_friends_online));
                ui.painter().text(
                    msg_rect.center(),
                    Align2::CENTER_CENTER,
                    text.no_friends_online,
                    FontId::proportional(11.0),
                    Palette::TEXT_MUTED,
                );
                return;
            }

            let row_start_y = inner.top() + 21.0;
            let row_h = 24.0;
            let row_gap = 2.5;
            let wide_layout = width > 340.0;

            let area = Rect::from_min_size(
                pos2(inner.left() - 4., row_start_y),
                Vec2::new(inner.width() + 8., max_visible as f32 * (row_h + row_gap)),
            );
            let mut pane = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            pane.set_clip_rect(area.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt("friends_roster")
                .auto_shrink([false, true])
                .show(&mut pane, |ui| {
                    ui.spacing_mut().item_spacing.y = row_gap;
                    for (idx, entry) in visible_friends.into_iter().enumerate() {
                        let (row_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), row_h),
                            Sense::hover(),
                        );
                        if !ui.is_rect_visible(row_rect) {
                            continue;
                        }
                        let friend = match entry {
                            Person::Steam(f) => f,
                            Person::Epic(f) => {
                                epic_row(ui, row_rect, f, text, idx);
                                continue;
                            }
                        };
                        let avatar_tex = state.textures.get(&AssetKey::Avatar(friend.steam_id64));
                        let is_favorite = favorite_ids.contains(&friend.steam_id64);
                        render_friend_row(
                            ui,
                            row_rect,
                            friend,
                            avatar_tex,
                            click_action,
                            wide_layout,
                            is_favorite,
                            text,
                            intents,
                        );
                    }
                });
        }
        Some(FriendsListState::Private) => {
            draw_active_badge(painter, pos2(badge_x, header_y), max_badge_w, 0, text);
            let msg_rect = Rect::from_center_size(
                pos2(inner.center().x, inner.center().y + 2.0),
                Vec2::new(inner.width(), 20.0),
            );
            let msg_resp = ui.interact(
                msg_rect,
                ui.scope_id().with("friends_private_lbl"),
                Sense::hover(),
            );
            msg_resp
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, text.friends_private_title));
            let painter = ui.painter();
            painter.text(
                msg_rect.center(),
                Align2::CENTER_CENTER,
                text.friends_private_title,
                FontId::proportional(11.5),
                Palette::WARN_TEXT,
            );
            painter.text(
                pos2(inner.center().x, inner.center().y + 20.0),
                Align2::CENTER_CENTER,
                text.friends_private_hint,
                FontId::proportional(9.5),
                Palette::TEXT_SECONDARY,
            );
        }
        Some(FriendsListState::Unavailable(reason)) => {
            let msg_rect = Rect::from_center_size(
                pos2(inner.center().x, inner.center().y + 2.0),
                Vec2::new(inner.width(), 20.0),
            );
            let msg_resp = ui.interact(
                msg_rect,
                ui.scope_id().with("friends_unavail_lbl"),
                Sense::hover(),
            );
            msg_resp
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, text.friends_unavailable));
            let painter = ui.painter();
            painter.text(
                msg_rect.center(),
                Align2::CENTER_CENTER,
                text.friends_unavailable,
                FontId::proportional(11.5),
                Palette::TEXT_SECONDARY,
            );
            let job = singleline_layout_job(
                reason,
                FontId::proportional(9.2),
                Palette::TEXT_MUTED,
                inner.width() - 12.0,
            );
            let galley = painter.layout_job(job);
            painter.galley(
                pos2(
                    inner.center().x - galley.size().x * 0.5,
                    inner.center().y + 14.0,
                ),
                galley,
                Palette::TEXT_MUTED,
            );
        }
    }
}

fn draw_active_badge(
    painter: &egui::Painter,
    left_center: egui::Pos2,
    max_w: f32,
    count: usize,
    text: &'static UiText,
) {
    let badge_str = format_active_friends_badge(text.lang, count);
    let active = count > 0;
    let fg = if active {
        Palette::STATUS_ONLINE_TEXT
    } else {
        Palette::TEXT_MUTED
    };
    let bg = if active {
        Palette::STATUS_ONLINE_BG
    } else {
        Palette::SUBTLE_TILE_BG
    };
    let border = if active {
        Palette::STATUS_ONLINE_BORDER
    } else {
        Palette::SUBTLE_TILE_BORDER
    };
    let job = singleline_layout_job(
        badge_str,
        FontId::proportional(9.0),
        fg,
        (max_w - 12.0).max(20.0),
    );
    let galley = painter.layout_job(job);
    let w = (galley.size().x + 12.0).min(max_w);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - 8.5), Vec2::new(w, 17.0));
    draw_liquid_pill(painter, rect, 9, bg, border);
    painter
        .with_clip_rect(rect.shrink2(Vec2::new(3.0, 0.0)))
        .galley(
            pos2(rect.left() + 6.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
}

#[expect(clippy::too_many_arguments)]
fn render_friend_row(
    ui: &mut egui::Ui,
    rect: Rect,
    friend: &FriendSummary,
    avatar_tex: Option<&egui::TextureHandle>,
    default_action: FriendClickAction,
    wide_layout: bool,
    is_favorite: bool,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    let resp = ui.interact(
        rect,
        ui.scope_id().with(("friend_row", friend.steam_id64)),
        Sense::click(),
    );
    let accessible = format!("{} {}", text.friend_a11y_prefix, friend.persona_name);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, accessible.clone()));

    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(
            rect,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
        );
    }

    // Crisp 22x22 circular avatar backed by 56x56 HiDPI texture
    let avatar_rect = Rect::from_min_size(
        pos2(rect.left() + 4.0, rect.center().y - 11.0),
        Vec2::splat(22.0),
    );
    if let Some(tex) = avatar_tex {
        Image::new(tex)
            .fit_to_exact_size(avatar_rect.size())
            .paint_at(ui, avatar_rect);
    } else {
        draw_circular_avatar_placeholder(
            painter,
            avatar_rect,
            &friend.persona_name,
            friend.steam_id64,
        );
    }

    let playing = friend_playing_label(
        text.lang,
        friend.current_game_name.as_deref(),
        friend.current_game_id,
    );
    let (pill_text, is_game) = match playing.clone() {
        Some(lbl) => (lbl, true),
        None => (
            persona_state_label(text.lang, friend.persona_state).to_owned(),
            false,
        ),
    };
    let (pill_bg, pill_border, pill_fg) = if is_game {
        friend_pill_colors(friend.current_game_id, friend.current_game_name.as_deref())
    } else {
        (
            Palette::STATUS_ONLINE_BG,
            Palette::STATUS_ONLINE_BORDER,
            Palette::STATUS_ONLINE_TEXT,
        )
    };

    let max_pill_w = if wide_layout { 208.0_f32 } else { 144.0_f32 };
    let icon_space = if is_game { 15.0 } else { 0.0 };
    let pill_job = singleline_layout_job(
        pill_text,
        FontId::proportional(8.8),
        pill_fg,
        max_pill_w - 14.0 - icon_space,
    );
    let pill_galley = painter.layout_job(pill_job);
    let pill_w = (pill_galley.size().x + 14.0 + icon_space).min(max_pill_w);
    let pill_rect = Rect::from_min_size(
        pos2(rect.right() - 4.0 - pill_w, rect.center().y - 9.0),
        Vec2::new(pill_w, 18.0),
    );

    let mut name_left = avatar_rect.right() + 7.0;
    if is_favorite {
        let star_rect =
            Rect::from_min_size(pos2(name_left, rect.center().y - 5.0), Vec2::splat(10.0));
        icons::star(painter, star_rect, true, Palette::ACCENT_GOLD);
        name_left = star_rect.right() + 4.0;
    }
    let name_max_w = (pill_rect.left() - 6.0 - name_left).max(24.0);
    let name_job = singleline_layout_job(
        &friend.persona_name,
        FontId::proportional(11.2),
        Palette::TEXT_PRIMARY,
        name_max_w,
    );
    let name_galley = painter.layout_job(name_job);
    painter.galley(
        pos2(name_left, rect.center().y - name_galley.size().y * 0.5),
        name_galley,
        Palette::TEXT_PRIMARY,
    );

    // Liquid Glass status pill strictly clipped to prevent any overflow
    draw_liquid_pill(painter, pill_rect, 9, pill_bg, pill_border);
    let pill_clip = painter.with_clip_rect(pill_rect.shrink2(Vec2::new(4.0, 1.0)));
    let mut text_x = pill_rect.left() + 7.0;
    if is_game {
        let gp_rect =
            Rect::from_min_size(pos2(text_x, pill_rect.center().y - 5.0), Vec2::splat(10.0));
        icons::gamepad(&pill_clip, gp_rect, pill_fg);
        text_x = gp_rect.right() + 4.0;
    }
    pill_clip.galley(
        pos2(text_x, pill_rect.center().y - pill_galley.size().y * 0.5),
        pill_galley,
        pill_fg,
    );

    let action_hint = match default_action {
        FriendClickAction::Chat => text.friend_hint_chat,
        FriendClickAction::Profile => text.friend_hint_profile,
    };
    let resp = resp.on_hover_ui(|ui| {
        show_frosted_tooltip_body(ui, text.friend_tooltip_title, Some(action_hint));
        if let Some(lbl) = playing.as_deref() {
            ui.label(RichText::new(lbl).size(9.5).color(pill_fg));
        }
    });

    if resp.clicked() {
        let link = match default_action {
            FriendClickAction::Chat => SteamLink::FriendChat(friend.steam_id64),
            FriendClickAction::Profile => SteamLink::UserProfile(friend.steam_id64),
        };
        intents.push(UiIntent::OpenSteamLink(link));
    }

    resp.context_menu(|ui| {
        ui.set_min_width(176.0);
        if ui.button(text.menu_open_chat).clicked() {
            intents.push(UiIntent::OpenSteamLink(SteamLink::FriendChat(
                friend.steam_id64,
            )));
            ui.close();
        }
        if ui.button(text.menu_view_profile).clicked() {
            intents.push(UiIntent::OpenSteamLink(SteamLink::UserProfile(
                friend.steam_id64,
            )));
            ui.close();
        }
        let fav_lbl = if is_favorite {
            text.menu_fav_remove
        } else {
            text.menu_fav_add
        };
        if ui.button(fav_lbl).clicked() {
            intents.push(UiIntent::ToggleFavoriteFriend(friend.steam_id64));
            ui.close();
        }
        ui.separator();
        if ui.button(text.menu_copy_steamid).clicked() {
            intents.push(UiIntent::CopyToClipboard(friend.steam_id64.to_string()));
            ui.close();
        }
    });
}

pub(super) enum Person<'a> {
    Steam(&'a FriendSummary),
    Epic(&'a crate::epic_presence::Contact),
}

pub(super) fn roster(state: &UiState) -> (usize, Vec<Person<'_>>) {
    let cfg = state.effective_config();
    let (mut count, steam) = match state.dashboard.as_ref().map(|d| &d.friends) {
        Some(FriendsListState::Loaded {
            total_online,
            top_friends,
        }) if cfg.show_friends_block => (*total_online, top_friends.as_slice()),
        _ => (0, &[][..]),
    };
    let epic = match &state.epic_presence {
        crate::epic_presence::Snapshot::Visible { online, .. } if cfg.epic_friends => {
            online.as_slice()
        }
        _ => &[],
    };
    count += epic.len();
    let mut rows = Vec::new();
    let mut other = epic
        .iter()
        .filter(|f| !cfg.friends_in_game_only || f.playing());
    for f in steam
        .iter()
        .filter(|f| !cfg.friends_in_game_only || f.is_in_game())
    {
        rows.push(Person::Steam(f));
        if let Some(e) = other.next() {
            rows.push(Person::Epic(e));
        }
    }
    rows.extend(other.map(Person::Epic));
    (count, rows)
}

pub(super) fn epic_connect_button(
    ui: &egui::Ui,
    state: &UiState,
    rect: Rect,
    intents: &mut Vec<UiIntent>,
) {
    let Some(msg) = epic_hint(state) else { return };
    let connect = !state.demo_mode
        && matches!(
            state.epic_presence,
            crate::epic_presence::Snapshot::Unavailable
        );
    ui.painter().circle_filled(
        rect.right_top(),
        3.,
        if connect {
            Palette::ACCENT_GOLD
        } else {
            Palette::TEXT_MUTED
        },
    );
    let r = ui.interact(
        rect.expand(3.),
        ui.scope_id().with("epic_hint"),
        if connect {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    r.widget_info(|| {
        WidgetInfo::labeled(if connect { Role::Button } else { Role::Label }, true, msg)
    });
    if r.on_hover_text(msg).clicked() && connect {
        intents.push(UiIntent::ConnectEpicFriends);
    }
}

fn epic_hint(state: &UiState) -> Option<&'static str> {
    if !state.effective_config().epic_friends {
        return None;
    }
    use crate::epic_presence::Snapshot;
    let uk = state.effective_config().language == crate::config::Language::Ukrainian;
    let tr = |a, b| if uk { a } else { b };
    let msg = match &state.epic_presence {
        _ if state.demo_mode => tr("Недоступно в деморежимі", "Unavailable in demo mode"),
        Snapshot::Looking => tr(
            "Шукаю панель друзів Epic…",
            "Looking for the Epic Friends panel…",
        ),
        Snapshot::Unavailable => tr(
            "Підключити друзів Epic. За потреби запуститься лаунчер.",
            "Connect Epic friends. This may start the launcher.",
        ),

        Snapshot::Visible { .. } => return None,
    };
    Some(msg)
}

fn epic_row(
    ui: &mut egui::Ui,
    row: Rect,
    friend: &crate::epic_presence::Contact,
    text: &UiText,
    idx: usize,
) {
    let tr = |a, b| {
        if text.lang == crate::config::Language::Ukrainian {
            a
        } else {
            b
        }
    };
    let status = match friend.status.as_str() {
        "Online" | "Available" => tr("У мережі", "Online"),
        "Away" => tr("Відійшов", "Away"),
        "In Launcher" | "Epic Games Launcher" => tr("У лаунчері", "In launcher"),
        s => s,
    };

    let response = ui.interact(row, ui.scope_id().with(("epic_row", idx)), Sense::hover());
    let label = format!("{} · {status}", friend.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    response.on_hover_text(format!("Epic Games · {label}"));
    let p = ui.painter();
    let y = row.center().y;
    let badge = Rect::from_center_size(pos2(row.left() + 19., y), Vec2::new(34., 17.));
    draw_liquid_pill(p, badge, 6, Palette::INFO_BG, Palette::INFO_BORDER);
    p.text(
        badge.center(),
        Align2::CENTER_CENTER,
        "EPIC",
        FontId::proportional(9.),
        Palette::INFO_TEXT,
    );
    let split = row.left() + 42. + (row.width() - 42.) * 0.43;
    for (value, x, w, color) in [
        (
            friend.name.as_str(),
            row.left() + 42.,
            split - row.left() - 48.,
            Palette::TEXT_PRIMARY,
        ),
        (
            status,
            split,
            row.right() - split - 5.,
            if friend.playing() {
                Palette::ACCENT_GOLD
            } else {
                Palette::STATUS_ONLINE_TEXT
            },
        ),
    ] {
        let g = p.layout_job(singleline_layout_job(
            value,
            FontId::proportional(11.),
            color,
            w.max(10.),
        ));
        p.galley(pos2(x, y - g.size().y * 0.5), g, color);
    }
}
