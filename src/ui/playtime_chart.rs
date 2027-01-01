//! Block D — Playtime • Last 2 Weeks Liquid Glass 14-day gradient bar chart & game legend.

use chrono::Datelike;
use egui::epaint::Vertex;
use egui::{
    Align2, Color32, CornerRadius, FontId, Mesh, Rect, RichText, Role, Sense, Stroke, Vec2,
    WidgetInfo, pos2,
};

use crate::i18n::{
    UiText, format_avg_hours_pill, format_hours_f64_short, format_short_date, format_streak_badge,
    format_total_hours_pill, format_week_delta, weekday_initial,
};
use crate::models::DailyPlaytimePoint;

use super::theme::{
    AccentPalette, BENTO_CARD_RADIUS, Palette, accent_palette, draw_liquid_glass_card,
    draw_liquid_pill, draw_skeleton_rect, lerp_color,
};
use super::{UiIntent, UiState, icons};

const CHART_CARD_HEIGHT: f32 = 166.0;

/// Renders Block D (Playtime • Last 2 Weeks) with optional Streak/Delta badges and 28-day Heatmap toggle.
pub fn render_playtime_section(ui: &mut egui::Ui, state: &UiState, intents: &mut Vec<UiIntent>) {
    let eff_cfg = state.effective_config();
    let text = UiText::for_lang(eff_cfg.language);
    let accent = accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;
    let show_streak_heatmap = eff_cfg.show_streak_and_heatmap;
    let width = ui.available_width();
    let (card_rect, _) =
        ui.allocate_exact_size(Vec2::new(width, CHART_CARD_HEIGHT), Sense::hover());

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

    let inner = card_rect.shrink2(Vec2::new(12.0, 9.0));
    let header_y = inner.top() + 8.5;

    // Header Left: clock icon + title
    let clock_rect = Rect::from_min_size(pos2(inner.left(), header_y - 6.5), Vec2::splat(13.0));
    icons::clock(painter, clock_rect, Palette::TEXT_SECONDARY);
    let title_galley = painter.layout_no_wrap(
        text.playtime_section_title.to_owned(),
        FontId::proportional(9.4),
        Palette::TEXT_SECTION,
    );
    let title_w = title_galley.size().x;
    painter.galley(
        pos2(
            clock_rect.right() + 5.0,
            header_y - title_galley.size().y * 0.5,
        ),
        title_galley,
        Palette::TEXT_SECTION,
    );

    let Some(dashboard) = &state.dashboard else {
        let skel = Rect::from_min_max(
            pos2(inner.left(), inner.top() + 26.0),
            pos2(inner.right(), inner.bottom() - 6.0),
        );
        draw_skeleton_rect(painter, skel, 10, ui.input(|i| i.time));
        return;
    };

    let mut right_edge = inner.right();

    // Optional compact segmented toggle [14d | Map] on far right
    if show_streak_heatmap {
        let map_lbl = text.playtime_mode_map;
        let bar_lbl = text.playtime_mode_14d;
        let mg = ui.painter().layout_no_wrap(
            map_lbl.to_owned(),
            FontId::proportional(8.0),
            Palette::TEXT_PRIMARY,
        );
        let bg = ui.painter().layout_no_wrap(
            bar_lbl.to_owned(),
            FontId::proportional(8.0),
            Palette::TEXT_PRIMARY,
        );
        let mw = mg.size().x + 10.0;
        let bw = bg.size().x + 10.0;
        let toggle_w = bw + mw + 4.0;
        let toggle_rect = Rect::from_min_size(
            pos2(right_edge - toggle_w, header_y - 9.0),
            Vec2::new(toggle_w, 18.0),
        );
        draw_liquid_pill(
            ui.painter(),
            toggle_rect,
            8,
            Palette::SUBTLE_TILE_BG,
            Palette::SUBTLE_TILE_BORDER,
        );

        let bar_rect = Rect::from_min_size(
            pos2(toggle_rect.left() + 2.0, toggle_rect.top() + 2.0),
            Vec2::new(bw, 14.0),
        );
        let map_rect = Rect::from_min_size(
            pos2(bar_rect.right(), toggle_rect.top() + 2.0),
            Vec2::new(mw, 14.0),
        );

        let bar_resp = ui.interact(bar_rect, ui.scope_id().with("pt_mode_14d"), Sense::click());
        bar_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, bar_lbl));
        let map_resp = ui.interact(map_rect, ui.scope_id().with("pt_mode_map"), Sense::click());
        map_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, map_lbl));

        if !state.playtime_heatmap_mode {
            ui.painter()
                .rect_filled(bar_rect, CornerRadius::same(6), accent.pill_bg);
        } else {
            ui.painter()
                .rect_filled(map_rect, CornerRadius::same(6), accent.pill_bg);
        }
        ui.painter().galley(
            pos2(
                bar_rect.center().x - bg.size().x * 0.5,
                bar_rect.center().y - bg.size().y * 0.5,
            ),
            bg,
            if !state.playtime_heatmap_mode {
                accent.pill_text
            } else {
                Palette::TEXT_MUTED
            },
        );
        ui.painter().galley(
            pos2(
                map_rect.center().x - mg.size().x * 0.5,
                map_rect.center().y - mg.size().y * 0.5,
            ),
            mg,
            if state.playtime_heatmap_mode {
                accent.pill_text
            } else {
                Palette::TEXT_MUTED
            },
        );

        if bar_resp.clicked() && state.playtime_heatmap_mode {
            intents.push(UiIntent::TogglePlaytimeView);
        }
        if map_resp.clicked() && !state.playtime_heatmap_mode {
            intents.push(UiIntent::TogglePlaytimeView);
        }
        right_edge = toggle_rect.left() - 6.0;
    }

    // Header Right: Avg pill + Total hrs accent-bordered pill
    let total_hrs = dashboard.total_playtime_2weeks_hours();
    let avg_hrs = dashboard.avg_daily_hours();

    let avg_text = format_avg_hours_pill(text.lang, avg_hrs);
    let avg_galley =
        ui.painter()
            .layout_no_wrap(avg_text, FontId::proportional(8.4), Palette::TEXT_SECONDARY);
    let avg_w = avg_galley.size().x + 10.0;
    let total_text = format_total_hours_pill(text.lang, total_hrs);
    let total_galley =
        ui.painter()
            .layout_no_wrap(total_text, FontId::proportional(8.4), accent.pill_text);
    let total_w = total_galley.size().x + 10.0;

    let min_pills_x = clock_rect.right() + 5.0 + title_w + 6.0;
    let mut left_of_right_pills = right_edge;
    if right_edge - avg_w - 5.0 - total_w >= min_pills_x {
        let avg_rect = Rect::from_min_size(
            pos2(right_edge - avg_w, header_y - 9.0),
            Vec2::new(avg_w, 18.0),
        );
        draw_liquid_pill(
            ui.painter(),
            avg_rect,
            9,
            Palette::SUBTLE_TILE_BG,
            Palette::SUBTLE_TILE_BORDER,
        );
        ui.painter().galley(
            pos2(
                avg_rect.left() + 5.0,
                avg_rect.center().y - avg_galley.size().y * 0.5,
            ),
            avg_galley,
            Palette::TEXT_SECONDARY,
        );
        left_of_right_pills = avg_rect.left() - 5.0;
    }

    if left_of_right_pills - total_w >= min_pills_x {
        let total_rect = Rect::from_min_size(
            pos2(left_of_right_pills - total_w, header_y - 9.0),
            Vec2::new(total_w, 18.0),
        );
        draw_liquid_pill(
            ui.painter(),
            total_rect,
            9,
            accent.pill_bg,
            accent.pill_border,
        );
        ui.painter().galley(
            pos2(
                total_rect.left() + 5.0,
                total_rect.center().y - total_galley.size().y * 0.5,
            ),
            total_galley,
            accent.pill_text,
        );
        left_of_right_pills = total_rect.left() - 5.0;
    }

    // Honest accumulating history chip OR Streak + Week-over-Week delta pill in sub-row
    let tracked = dashboard.daily_history.tracked_days_count;
    let painter = ui.painter();
    if tracked < 14 {
        let chip_text = format!("{} {tracked}/14", text.day_chip_prefix);
        let chip_galley =
            painter.layout_no_wrap(chip_text, FontId::proportional(7.8), Palette::WARN_TEXT);
        let chip_w = chip_galley.size().x + 8.0;
        let chip_x = clock_rect.right() + 5.0 + title_w + 6.0;
        if chip_x + chip_w <= left_of_right_pills {
            let chip_rect =
                Rect::from_min_size(pos2(chip_x, header_y - 7.0), Vec2::new(chip_w, 14.0));
            draw_liquid_pill(
                painter,
                chip_rect,
                7,
                Palette::WARN_BG,
                Palette::WARN_BORDER,
            );
            painter.galley(
                pos2(
                    chip_rect.left() + 4.0,
                    chip_rect.center().y - chip_galley.size().y * 0.5,
                ),
                chip_galley,
                Palette::WARN_TEXT,
            );
        }
    }

    let mut sub_row_offset = 0.0;
    if show_streak_heatmap
        && (dashboard.analytics.current_streak_days > 0
            || dashboard.analytics.this_week_mins > 0
            || dashboard.analytics.prev_week_mins > 0)
    {
        let mut sx = inner.left();
        let sy = inner.top() + 24.5;
        if dashboard.analytics.current_streak_days > 0 {
            let st_txt = format_streak_badge(text.lang, dashboard.analytics.current_streak_days);
            let sg = painter.layout_no_wrap(st_txt, FontId::proportional(7.8), accent.pill_text);
            let sw = sg.size().x + 20.0;
            let sr = Rect::from_min_size(pos2(sx, sy - 6.5), Vec2::new(sw, 13.5));
            draw_liquid_pill(painter, sr, 6, accent.pill_bg, accent.pill_border);
            icons::flame(
                painter,
                Rect::from_min_size(pos2(sr.left() + 4.0, sr.center().y - 4.5), Vec2::splat(9.0)),
                accent.primary,
            );
            painter.galley(
                pos2(sr.left() + 15.0, sr.center().y - sg.size().y * 0.5),
                sg,
                accent.pill_text,
            );
            sx = sr.right() + 5.0;
        }
        if let Some(delta) = format_week_delta(
            text.lang,
            dashboard.analytics.this_week_mins,
            dashboard.analytics.prev_week_mins,
        ) {
            let is_up = delta.starts_with('+');
            let fg = if is_up {
                Palette::STATUS_ONLINE_TEXT
            } else {
                Palette::TEXT_SECONDARY
            };
            let bg = if is_up {
                Palette::STATUS_ONLINE_BG
            } else {
                Palette::SUBTLE_TILE_BG
            };
            let border = if is_up {
                Palette::STATUS_ONLINE_BORDER
            } else {
                Palette::SUBTLE_TILE_BORDER
            };
            let dg = painter.layout_no_wrap(delta, FontId::proportional(7.8), fg);
            let dw = dg.size().x + 10.0;
            let dr = Rect::from_min_size(pos2(sx, sy - 6.5), Vec2::new(dw, 13.5));
            draw_liquid_pill(painter, dr, 6, bg, border);
            painter.galley(
                pos2(dr.left() + 5.0, dr.center().y - dg.size().y * 0.5),
                dg,
                fg,
            );
        }
        sub_row_offset = 10.0;
    }

    if state.playtime_heatmap_mode {
        render_heatmap_28d(ui, inner, sub_row_offset, dashboard, accent, text);
        return;
    }

    // Chart geometry
    let plot_left = inner.left() + 26.0;
    let plot_right = inner.right() - 4.0;
    let plot_top = inner.top() + 31.0 + sub_row_offset;
    let plot_bottom = inner.bottom() - 44.0;
    let plot_h = (plot_bottom - plot_top).max(34.0);
    let plot_w = (plot_right - plot_left).max(140.0);

    let days = &dashboard.daily_history.days;
    let max_bar_hours = days
        .iter()
        .map(DailyPlaytimePoint::hours)
        .fold(0.0_f64, f64::max);
    let (y_max, y_step) = compute_y_axis_scale(max_bar_hours);

    // Y-axis ticks & subtle horizontal gridlines
    let mut tick = 0.0_f64;
    while tick <= y_max + 0.001 {
        let ratio = (tick / y_max) as f32;
        let y = (plot_bottom - ratio * plot_h).round() + 0.5;
        let label = if tick == 0.0 {
            "0".to_owned()
        } else {
            format!("{}{}", tick.round() as u32, text.hour_unit_short)
        };
        painter.text(
            pos2(plot_left - 6.0, y),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(8.8),
            Palette::TEXT_MUTED,
        );

        let line_color = if tick == 0.0 {
            Color32::from_rgba_unmultiplied(255, 255, 255, 34)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        };
        painter.line_segment(
            [pos2(plot_left, y), pos2(plot_right, y)],
            Stroke::new(1.0, line_color),
        );
        tick += y_step;
    }

    // 14 bars divided into Week 1 (0..7) and Week 2 (7..14) with extra center gap
    let center_gap = 12.0_f32;
    let week_w = (plot_w - center_gap) * 0.5;
    let slot_w = week_w / 7.0;
    let bar_w = (slot_w * 0.62).clamp(10.0, 20.0);

    for (idx, point) in days.iter().take(14).enumerate() {
        let week_idx = idx / 7;
        let day_idx = idx % 7;
        let week_start_x = plot_left + week_idx as f32 * (week_w + center_gap);
        let center_x = (week_start_x + (day_idx as f32 + 0.5) * slot_w).round();

        let hours = point.hours();
        let bar_h = if hours > 0.0 {
            ((hours / y_max) as f32 * plot_h).clamp(4.0, plot_h)
        } else {
            2.0
        };
        let bar_rect = Rect::from_min_max(
            pos2(center_x - bar_w * 0.5, plot_bottom - bar_h),
            pos2(center_x + bar_w * 0.5, plot_bottom),
        );
        let hit_rect = Rect::from_min_max(
            pos2(center_x - slot_w * 0.48, plot_top - 10.0),
            pos2(center_x + slot_w * 0.48, plot_bottom + 14.0),
        );

        let resp = ui.interact(
            hit_rect,
            ui.scope_id()
                .with(("playtime_day_bar", idx, point.date.to_string())),
            Sense::hover(),
        );
        let accessible = format!(
            "{} {}",
            text.playtime_day_a11y_prefix,
            point.date.format("%Y-%m-%d")
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, accessible.clone()));

        let hovered = resp.hovered();
        let hover_t = ui.ctx().animate_bool_with_time(
            ui.scope_id().with(("playtime_bar_anim", idx)),
            hovered,
            0.12,
        );
        if hours > 0.0 {
            draw_gradient_bar(ui.painter(), bar_rect, hover_t, point.is_estimated, accent);
            if hours > 0.05 {
                ui.painter().text(
                    pos2(center_x, bar_rect.top() - 3.0),
                    Align2::CENTER_BOTTOM,
                    format_hours_f64_short(text.lang, hours),
                    FontId::proportional(8.4),
                    if hover_t > 0.4 {
                        Color32::WHITE
                    } else if point.is_estimated {
                        Palette::TEXT_SECONDARY
                    } else {
                        Palette::TEXT_PRIMARY
                    },
                );
            }
        } else {
            ui.painter().rect_filled(
                bar_rect,
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    (30.0 + 42.0 * hover_t).round() as u8,
                ),
            );
        }

        // Weekday initial
        ui.painter().text(
            pos2(center_x, plot_bottom + 8.0),
            Align2::CENTER_CENTER,
            weekday_initial(text.lang, point.date.weekday()),
            FontId::proportional(8.8),
            if idx == 13 {
                Palette::TOTAL_PILL_TEXT
            } else {
                Palette::TEXT_SECONDARY
            },
        );

        resp.on_hover_ui(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(format_short_date(text.lang, point.date))
                        .size(11.0)
                        .strong()
                        .color(Palette::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(format!(
                        "{hours:.1} {} ({} {})",
                        text.hours_unit_long, point.minutes, text.min_unit
                    ))
                    .size(10.0)
                    .color(Palette::TOTAL_PILL_TEXT),
                );
                if hours > 0.0 {
                    let note = if point.is_estimated {
                        text.playtime_estimated_note
                    } else {
                        text.playtime_exact_note
                    };
                    ui.label(RichText::new(note).size(8.6).color(Palette::TEXT_MUTED));
                }
                if !point.top_games.is_empty() {
                    ui.add_space(2.0);
                    for (name, mins) in point.top_games.iter().take(3) {
                        ui.label(
                            RichText::new(format!(
                                "• {name}: {}",
                                format_hours_f64_short(text.lang, f64::from(*mins) / 60.0)
                            ))
                            .size(9.5)
                            .color(Palette::TEXT_SECONDARY),
                        );
                    }
                }
            });
        });
    }

    // Week 1 / Week 2 captions
    let w1_cx = plot_left + week_w * 0.5;
    let w2_cx = plot_left + week_w + center_gap + week_w * 0.5;
    ui.painter().text(
        pos2(w1_cx, plot_bottom + 19.5),
        Align2::CENTER_CENTER,
        text.week_1,
        FontId::proportional(8.8),
        Palette::TEXT_MUTED,
    );
    ui.painter().text(
        pos2(w2_cx, plot_bottom + 19.5),
        Align2::CENTER_CENTER,
        text.week_2,
        FontId::proportional(8.8),
        Palette::TEXT_MUTED,
    );

    // Show empty-state pill ONLY when there is genuinely zero 2-week playtime and zero bar data
    if dashboard.total_playtime_2weeks_mins == 0 && max_bar_hours == 0.0 {
        let pg = ui.painter().layout_no_wrap(
            text.playtime_empty_pill.to_owned(),
            FontId::proportional(9.2),
            Palette::TEXT_SECONDARY,
        );
        let pw = pg.size().x + 16.0;
        let pr = Rect::from_center_size(
            pos2(
                (plot_left + plot_right) * 0.5,
                (plot_top + plot_bottom) * 0.5,
            ),
            Vec2::new(pw, 21.0),
        );
        draw_liquid_pill(
            ui.painter(),
            pr,
            10,
            Palette::TOOLTIP_BG,
            Palette::TOOLTIP_BORDER,
        );
        ui.painter().galley(
            pos2(pr.left() + 8.0, pr.center().y - pg.size().y * 0.5),
            pg,
            Palette::TEXT_SECONDARY,
        );
    }

    render_legend_bar(ui, inner, dashboard.playtime_legend.as_slice(), text);
}

fn render_legend_bar(
    ui: &mut egui::Ui,
    inner: Rect,
    legend: &[crate::models::PlaytimeLegendEntry],
    text: &'static UiText,
) {
    if legend.is_empty() {
        return;
    }

    let y = inner.bottom() - 10.5;
    let painter = ui.painter();

    let mut entries = Vec::with_capacity(legend.len().min(3));
    let mut total_w = 12.0_f32;
    for (idx, item) in legend.iter().take(3).enumerate() {
        let label = format!(
            "{}: {}",
            truncate_chars(&item.name, 16),
            format_hours_f64_short(text.lang, item.hours_2weeks())
        );
        let galley =
            painter.layout_no_wrap(label, FontId::proportional(9.2), Palette::TEXT_PRIMARY);
        total_w += 10.0 + galley.size().x;
        if idx > 0 {
            total_w += 12.0;
        }
        entries.push((
            Palette::LEGEND_DOTS[idx % Palette::LEGEND_DOTS.len()],
            galley,
        ));
    }

    let pill_w = total_w.min(inner.width());
    let pill_rect = Rect::from_center_size(pos2(inner.center().x, y), Vec2::new(pill_w, 20.0));
    draw_liquid_pill(
        painter,
        pill_rect,
        10,
        Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        Color32::from_rgba_unmultiplied(255, 255, 255, 32),
    );

    let clipped = painter.with_clip_rect(pill_rect.shrink2(Vec2::new(4.0, 0.0)));
    let mut x = pill_rect.left() + 8.0;
    for (idx, (dot_color, galley)) in entries.into_iter().enumerate() {
        if idx > 0 {
            x += 12.0;
        }
        clipped.circle_filled(pos2(x + 3.0, y), 3.0, dot_color);
        x += 10.0;
        let gw = galley.size().x;
        let gh = galley.size().y;
        clipped.galley(pos2(x, y - gh * 0.5), galley, Palette::TEXT_PRIMARY);
        x += gw;
    }
}

fn render_heatmap_28d(
    ui: &mut egui::Ui,
    inner: Rect,
    sub_row_offset: f32,
    dashboard: &crate::models::DashboardData,
    accent: AccentPalette,
    text: &'static UiText,
) {
    let owned_fallback;
    let points: &[DailyPlaytimePoint] = if dashboard.analytics.heatmap_28_days.len() >= 28 {
        &dashboard.analytics.heatmap_28_days[..28]
    } else {
        let end_date = dashboard
            .daily_history
            .days
            .last()
            .map(|d| d.date)
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        owned_fallback = (0..28)
            .rev()
            .map(|off| {
                let date = end_date - chrono::Duration::days(off);
                dashboard
                    .daily_history
                    .days
                    .iter()
                    .find(|d| d.date == date)
                    .cloned()
                    .unwrap_or(DailyPlaytimePoint {
                        date,
                        minutes: 0,
                        top_games: Vec::new(),
                        is_estimated: false,
                    })
            })
            .collect::<Vec<_>>();
        &owned_fallback
    };

    let max_mins = points.iter().map(|p| p.minutes).max().unwrap_or(0).max(60);
    let grid_top = inner.top() + 26.0 + sub_row_offset;
    let grid_bottom = inner.bottom() - 22.0;
    let grid_h = (grid_bottom - grid_top).max(48.0);
    let gap = 5.0;
    let rows = 4usize;
    let cols = 7usize;
    let cell_w = ((inner.width() - gap * (cols - 1) as f32) / cols as f32).max(16.0);
    let cell_h = ((grid_h - gap * (rows - 1) as f32) / rows as f32).clamp(11.0, 22.0);
    let total_grid_h = cell_h * rows as f32 + gap * (rows - 1) as f32;
    let start_y = grid_top + ((grid_h - total_grid_h) * 0.5).max(0.0);

    for (idx, pt) in points.iter().enumerate().take(28) {
        let r = idx / cols;
        let c = idx % cols;
        let rect = Rect::from_min_size(
            pos2(
                inner.left() + c as f32 * (cell_w + gap),
                start_y + r as f32 * (cell_h + gap),
            ),
            Vec2::new(cell_w, cell_h),
        );
        let resp = ui.interact(
            rect,
            ui.scope_id()
                .with(("heatmap_cell", idx, pt.date.to_string())),
            Sense::hover(),
        );
        let a11y_label = format!("Heatmap {}", pt.date.format("%Y-%m-%d"));
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, a11y_label.clone()));

        let fill = if pt.minutes == 0 {
            Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        } else {
            let ratio = (f32::from(pt.minutes as u16)
                / f32::from(max_mins.min(u16::MAX as u32) as u16))
            .clamp(0.0, 1.0);
            let alpha = (68.0 + ratio * 176.0).round().clamp(68.0, 244.0) as u8;
            Color32::from_rgba_unmultiplied(
                accent.primary.r(),
                accent.primary.g(),
                accent.primary.b(),
                alpha,
            )
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        if resp.hovered() {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.2, Color32::WHITE),
                egui::StrokeKind::Inside,
            );
        }
        let hrs = pt.hours();
        resp.on_hover_ui(|ui| {
            ui.label(
                RichText::new(format_short_date(text.lang, pt.date))
                    .size(10.5)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
            );
            ui.label(
                RichText::new(format!(
                    "{hrs:.1} {} ({} {})",
                    text.hours_unit_long, pt.minutes, text.min_unit
                ))
                .size(9.5)
                .color(accent.pill_text),
            );
        });
    }

    // Compact Less [][][][][] More legend
    let ly = inner.bottom() - 9.0;
    let painter = ui.painter();
    let more_g = painter.layout_no_wrap(
        text.heatmap_more.to_owned(),
        FontId::proportional(8.0),
        Palette::TEXT_MUTED,
    );
    let mut lx = inner.right() - more_g.size().x;
    painter.galley(
        pos2(lx, ly - more_g.size().y * 0.5),
        more_g,
        Palette::TEXT_MUTED,
    );
    lx -= 5.0;
    for level in (0..5).rev() {
        let cell = Rect::from_min_size(pos2(lx - 9.0, ly - 4.5), Vec2::splat(9.0));
        let col = if level == 0 {
            Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        } else {
            let alpha = 52 + level * 46;
            Color32::from_rgba_unmultiplied(
                accent.primary.r(),
                accent.primary.g(),
                accent.primary.b(),
                alpha,
            )
        };
        painter.rect_filled(cell, CornerRadius::same(2), col);
        lx -= 12.0;
    }
    let less_g = painter.layout_no_wrap(
        text.heatmap_less.to_owned(),
        FontId::proportional(8.0),
        Palette::TEXT_MUTED,
    );
    painter.galley(
        pos2(lx - less_g.size().x - 2.0, ly - less_g.size().y * 0.5),
        less_g,
        Palette::TEXT_MUTED,
    );
}

/// Renders a high-resolution seamless curved-top gradient bar using a single GPU triangle fan/strip
/// with 24-segment rounded top corners and continuous vertical color interpolation.
fn draw_gradient_bar(
    painter: &egui::Painter,
    rect: Rect,
    hover_t: f32,
    estimated: bool,
    accent: AccentPalette,
) {
    let brighten = 0.20 * hover_t.clamp(0.0, 1.0);
    let (base_top, base_mid, base_bot) = if estimated {
        (
            Color32::from_rgba_unmultiplied(
                accent.bar_top.r(),
                accent.bar_top.g(),
                accent.bar_top.b(),
                205,
            ),
            Color32::from_rgba_unmultiplied(
                accent.bar_mid.r(),
                accent.bar_mid.g(),
                accent.bar_mid.b(),
                168,
            ),
            Color32::from_rgba_unmultiplied(
                accent.bar_bot.r(),
                accent.bar_bot.g(),
                accent.bar_bot.b(),
                128,
            ),
        )
    } else {
        (accent.bar_top, accent.bar_mid, accent.bar_bot)
    };
    let top_col = lerp_color(base_top, Color32::WHITE, brighten);
    let mid_col = lerp_color(base_mid, Color32::WHITE, brighten);
    let bot_col = lerp_color(base_bot, Color32::WHITE, brighten);

    let h = rect.height().max(1.0);
    let sample_color = |y: f32| -> Color32 {
        let t = ((y - rect.top()) / h).clamp(0.0, 1.0);
        if t < 0.45 {
            lerp_color(top_col, mid_col, t / 0.45)
        } else {
            lerp_color(mid_col, bot_col, (t - 0.45) / 0.55)
        }
    };

    let cap_r = (rect.width() * 0.34)
        .min(rect.height() * 0.48)
        .clamp(0.0, 5.5);
    let mut perimeter: Vec<egui::Pos2> = Vec::with_capacity(32);

    if cap_r >= 1.0 {
        let arc_steps: usize = 12; // 12 segments per rounded top corner = 24 curved segments
        let left_cx = rect.left() + cap_r;
        let right_cx = rect.right() - cap_r;
        let cy = rect.top() + cap_r;

        // Top-left arc: π (left) -> 3π/2 (top)
        for i in 0..=arc_steps {
            let angle =
                std::f32::consts::PI + (i as f32 / arc_steps as f32) * std::f32::consts::FRAC_PI_2;
            perimeter.push(pos2(
                left_cx + cap_r * angle.cos(),
                cy + cap_r * angle.sin(),
            ));
        }
        // Top-right arc: 3π/2 (top) -> 2π (right)
        for i in 0..=arc_steps {
            let angle = 1.5 * std::f32::consts::PI
                + (i as f32 / arc_steps as f32) * std::f32::consts::FRAC_PI_2;
            perimeter.push(pos2(
                right_cx + cap_r * angle.cos(),
                cy + cap_r * angle.sin(),
            ));
        }
    } else {
        perimeter.push(rect.left_top());
        perimeter.push(rect.right_top());
    }
    perimeter.push(rect.right_bottom());
    perimeter.push(rect.left_bottom());

    let center = rect.center();
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color: sample_color(center.y),
    });
    for &pt in &perimeter {
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: egui::epaint::WHITE_UV,
            color: sample_color(pt.y),
        });
    }
    let count = perimeter.len() as u32;
    for i in 0..count {
        let next = if i + 1 == count { 1 } else { i + 2 };
        mesh.indices.extend_from_slice(&[0, i + 1, next]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn compute_y_axis_scale(max_hours: f64) -> (f64, f64) {
    if max_hours <= 4.0 {
        (4.0, 1.0)
    } else if max_hours <= 5.0 {
        (5.0, 1.0)
    } else if max_hours <= 6.0 {
        (6.0, 2.0)
    } else if max_hours <= 8.0 {
        (8.0, 2.0)
    } else if max_hours <= 12.0 {
        (12.0, 3.0)
    } else {
        let rounded = (max_hours / 4.0).ceil() * 4.0;
        (rounded, rounded / 4.0)
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
