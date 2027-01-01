//! Wishlist Deals Bento card showing top discounted games from the user's Steam Wishlist.

use egui::{Align2, Color32, FontId, Rect, Role, Sense, Vec2, WidgetInfo, pos2};

use crate::i18n::UiText;
use crate::steam_links::SteamLink;

use super::theme::{
    BENTO_CARD_RADIUS, Palette, accent_palette, draw_liquid_glass_card, draw_liquid_pill,
    draw_skeleton_rect, show_frosted_tooltip_body, singleline_layout_job,
};
use super::{UiIntent, UiState, icons};

/// Fixed logical height of the Wishlist Deals Bento card.
pub const WISHLIST_CARD_HEIGHT: f32 = 120.0;

/// Scroll Steam discounts and temporary Epic giveaways in a three-row card.
pub fn render_wishlist_card(ui: &mut egui::Ui, state: &UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let width = ui.available_width();
    let (card_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, WISHLIST_CARD_HEIGHT), Sense::hover());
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
    icons::tag_percent(ui.painter(), ico_rect, accent.primary);
    ui.painter().text(
        pos2(ico_rect.right() + 6.0, header_y),
        Align2::LEFT_CENTER,
        text.wishlist_title,
        FontId::proportional(9.8),
        Palette::TEXT_SECTION,
    );

    let uk = text.lang == crate::config::Language::Ukrainian;
    let all = Rect::from_center_size(pos2(inner.right() - 17., header_y), Vec2::new(36., 18.));
    let link = ui.interact(all, ui.scope_id().with("epic_all"), Sense::click());
    ui.painter().text(
        all.center(),
        Align2::CENTER_CENTER,
        "EPIC ↗",
        FontId::proportional(10.),
        Palette::INFO_TEXT,
    );
    if link
        .on_hover_text(if uk {
            "Усі роздачі Epic"
        } else {
            "Epic free games"
        })
        .clicked()
    {
        intents.push(UiIntent::OpenExternalUrl(
            crate::giveaways::FREE_GAMES.into(),
        ));
    }
    if state.dashboard.is_none() && state.giveaways.is_empty() {
        for idx in 0..3 {
            let row = Rect::from_min_size(
                pos2(inner.left(), inner.top() + 24.0 + idx as f32 * 23.0),
                Vec2::new(inner.width(), 19.0),
            );
            draw_skeleton_rect(ui.painter(), row, 6, ui.input(|i| i.time));
        }
        return;
    };

    let steam = state
        .dashboard
        .as_ref()
        .map_or(&[][..], |d| d.wishlist_deals.as_slice());
    if steam.is_empty() && state.giveaways.is_empty() {
        ui.painter().text(
            pos2(inner.center().x, inner.center().y + 10.0),
            Align2::CENTER_CENTER,
            text.wishlist_empty,
            FontId::proportional(10.2),
            Palette::TEXT_MUTED,
        );
        return;
    }

    let area = Rect::from_min_size(
        pos2(inner.left() - 4., inner.top() + 22.),
        Vec2::new(inner.width() + 8., 79.),
    );
    let mut pane = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    pane.set_clip_rect(area.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt("offers")
        .auto_shrink([false, true])
        .show(&mut pane, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for game in &state.giveaways {
                let (rect, r) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.), Sense::click());
                let tag = if uk { "Забрати" } else { "Claim" };
                let label = format!("Epic · {} · {tag}", game.title);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                let p = ui.painter();
                let y = rect.center().y;
                let pill = Rect::from_center_size(pos2(rect.right() - 32., y), Vec2::new(56., 18.));
                draw_liquid_pill(
                    p,
                    pill,
                    8,
                    Palette::STATUS_ONLINE_BG,
                    Palette::STATUS_ONLINE_BORDER,
                );
                p.text(
                    pill.center(),
                    Align2::CENTER_CENTER,
                    tag,
                    FontId::proportional(10.),
                    Palette::STATUS_ONLINE_TEXT,
                );
                p.text(
                    pos2(rect.left() + 5., y),
                    Align2::LEFT_CENTER,
                    "EPIC",
                    FontId::proportional(9.5),
                    Palette::INFO_TEXT,
                );
                let g = p.layout_job(singleline_layout_job(
                    &game.title,
                    FontId::proportional(11.),
                    Palette::TEXT_PRIMARY,
                    rect.width() - 104.,
                ));
                p.galley(
                    pos2(rect.left() + 35., y - g.size().y * 0.5),
                    g,
                    Palette::TEXT_PRIMARY,
                );
                let end = chrono::DateTime::from_timestamp(game.end, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%d.%m %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                let until = if uk {
                    "Безкоштовно до"
                } else {
                    "Free until"
                };
                if r.on_hover_text(format!("{} · {until} {end}", game.title))
                    .clicked()
                {
                    intents.push(UiIntent::OpenExternalUrl(game.url.clone()));
                }
            }
            for deal in steam {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.), Sense::hover());
                let resp = ui.interact(
                    row_rect,
                    ui.scope_id().with(("wishlist_deal", deal.app_id)),
                    Sense::click(),
                );
                let a11y_label = format!("{}: {}", text.wishlist_title, deal.name);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, a11y_label.clone()));

                if resp.hovered() {
                    ui.painter().rect_filled(
                        row_rect,
                        egui::CornerRadius::same(7),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                    );
                }

                let painter = ui.painter();
                // Right side: discount badge + final price + initial price
                let final_galley = painter.layout_no_wrap(
                    deal.final_formatted.clone(),
                    FontId::proportional(10.2),
                    Palette::TEXT_PRIMARY,
                );
                let final_x = row_rect.right() - 6.0 - final_galley.size().x;
                painter.galley(
                    pos2(final_x, row_rect.center().y - final_galley.size().y * 0.5),
                    final_galley,
                    Palette::TEXT_PRIMARY,
                );

                let mut left_of_price = final_x - 6.0;
                if width > 300. && !deal.initial_formatted.is_empty() {
                    let init_galley = painter.layout_no_wrap(
                        deal.initial_formatted.clone(),
                        FontId::proportional(8.8),
                        Palette::TEXT_MUTED,
                    );
                    let init_x = left_of_price - init_galley.size().x;
                    let init_y = row_rect.center().y;
                    let init_w = init_galley.size().x;
                    painter.galley(
                        pos2(init_x, init_y - init_galley.size().y * 0.5),
                        init_galley,
                        Palette::TEXT_MUTED,
                    );
                    painter.line_segment(
                        [
                            pos2(init_x, init_y + 0.5),
                            pos2(init_x + init_w, init_y + 0.5),
                        ],
                        egui::Stroke::new(1.0, Palette::TEXT_MUTED),
                    );
                    left_of_price = init_x - 6.0;
                }

                let disc_txt = format!("-{}%", deal.discount_percent);
                let disc_galley = painter.layout_no_wrap(
                    disc_txt,
                    FontId::proportional(8.6),
                    Palette::STATUS_ONLINE_TEXT,
                );
                let disc_w = disc_galley.size().x + 10.0;
                let disc_rect = Rect::from_min_size(
                    pos2(left_of_price - disc_w, row_rect.center().y - 7.5),
                    Vec2::new(disc_w, 15.0),
                );
                draw_liquid_pill(
                    painter,
                    disc_rect,
                    6,
                    Palette::STATUS_ONLINE_BG,
                    Palette::STATUS_ONLINE_BORDER,
                );
                painter.galley(
                    pos2(
                        disc_rect.left() + 5.0,
                        disc_rect.center().y - disc_galley.size().y * 0.5,
                    ),
                    disc_galley,
                    Palette::STATUS_ONLINE_TEXT,
                );

                let name_x = row_rect.left() + 6.0;
                let name_max_w = (disc_rect.left() - 8.0 - name_x).max(40.0);
                let name_job = singleline_layout_job(
                    &deal.name,
                    FontId::proportional(10.8),
                    if resp.hovered() {
                        Color32::WHITE
                    } else {
                        Palette::TEXT_PRIMARY
                    },
                    name_max_w,
                );
                let name_galley = painter.layout_job(name_job);
                painter.galley(
                    pos2(name_x, row_rect.center().y - name_galley.size().y * 0.5),
                    name_galley,
                    Palette::TEXT_PRIMARY,
                );

                let link = SteamLink::StorePage(deal.app_id);
                let resp = resp.on_hover_ui(|ui| {
                    show_frosted_tooltip_body(
                        ui,
                        text.menu_store_page,
                        link.to_url().ok().as_deref(),
                    );
                });
                if resp.clicked() {
                    intents.push(UiIntent::OpenSteamLink(link));
                }
            }
        });
}
