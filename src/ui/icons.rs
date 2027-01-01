//! Pure `egui::Painter` crisp vector icons with rounded geometry and pixel-snapped centers.

use std::f32::consts::{PI, TAU};

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2};

use crate::config::WindowPinMode;

use super::theme::Palette;

fn snap(p: Pos2) -> Pos2 {
    pos2(p.x.round(), p.y.round())
}

/// Luminous Liquid Glass RustGameLauncher circular linkage / pulse emblem with configurable accent.
pub fn steam_pulse_logo_accent(painter: &Painter, rect: Rect, accent: Color32) {
    let r_box = 11_u8;
    painter.rect_filled(
        rect,
        CornerRadius::same(r_box),
        Color32::from_rgba_unmultiplied(28, 38, 56, 210),
    );
    // Subtle top gloss band inside icon tile
    let top_half = Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.center().y));
    painter.rect_filled(
        top_half,
        CornerRadius {
            nw: r_box,
            ne: r_box,
            sw: 0,
            se: 0,
        },
        Color32::from_rgba_unmultiplied(255, 255, 255, 20),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(r_box),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 76)),
        StrokeKind::Inside,
    );

    let c = snap(rect.center());
    let r = (rect.width().min(rect.height()) * 0.31).round();
    painter.circle_stroke(
        c,
        r,
        Stroke::new(1.75, Color32::from_rgba_unmultiplied(255, 255, 255, 240)),
    );

    let hub_top = pos2(c.x + r * 0.34, c.y - r * 0.25);
    let hub_bot = pos2(c.x - r * 0.42, c.y + r * 0.28);
    painter.line_segment([hub_top, hub_bot], Stroke::new(2.1, Palette::TEXT_PRIMARY));
    painter.circle_filled(hub_top, r * 0.30, Palette::TEXT_PRIMARY);
    painter.circle_filled(
        hub_top,
        r * 0.14,
        Color32::from_rgba_unmultiplied(28, 38, 56, 255),
    );
    // Soft luminous glow behind accent pulse hub
    painter.circle_filled(
        hub_bot,
        r * 0.34,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 72),
    );
    painter.circle_filled(hub_bot, r * 0.22, accent);
    painter.circle_filled(hub_bot, r * 0.09, Color32::WHITE);
}

/// Luminous Liquid Glass RustGameLauncher circular linkage / pulse emblem (default Coral/Orange accent).
pub fn steam_pulse_logo(painter: &Painter, rect: Rect) {
    steam_pulse_logo_accent(painter, rect, Palette::ACCENT_ORANGE);
}

/// Achievement trophy cup icon.
pub fn trophy(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let stroke = Stroke::new((w * 0.10).clamp(1.0, 1.4), color);

    let cup = [
        pos2(x0 + w * 0.24, y0 + h * 0.14),
        pos2(x0 + w * 0.76, y0 + h * 0.14),
        pos2(x0 + w * 0.66, y0 + h * 0.54),
        pos2(x0 + w * 0.34, y0 + h * 0.54),
    ];
    painter.add(egui::Shape::convex_polygon(
        cup.to_vec(),
        color,
        Stroke::NONE,
    ));

    painter.line_segment(
        [
            pos2(x0 + w * 0.24, y0 + h * 0.22),
            pos2(x0 + w * 0.12, y0 + h * 0.32),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(x0 + w * 0.12, y0 + h * 0.32),
            pos2(x0 + w * 0.28, y0 + h * 0.44),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(x0 + w * 0.76, y0 + h * 0.22),
            pos2(x0 + w * 0.88, y0 + h * 0.32),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(x0 + w * 0.88, y0 + h * 0.32),
            pos2(x0 + w * 0.72, y0 + h * 0.44),
        ],
        stroke,
    );

    painter.line_segment(
        [
            pos2(x0 + w * 0.50, y0 + h * 0.54),
            pos2(x0 + w * 0.50, y0 + h * 0.78),
        ],
        Stroke::new((w * 0.14).max(1.2), color),
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(x0 + w * 0.26, y0 + h * 0.76),
            pos2(x0 + w * 0.74, y0 + h * 0.90),
        ),
        CornerRadius::same(1),
        color,
    );
}

/// Crisp gamepad controller silhouette for friend in-game pills.
pub fn gamepad(painter: &Painter, rect: Rect, color: Color32) {
    let body = Rect::from_center_size(
        snap(rect.center()),
        Vec2::new(rect.width() * 0.92, rect.height() * 0.58),
    );
    painter.rect_filled(body, CornerRadius::same(3), color);

    let cut = Color32::from_rgba_unmultiplied(18, 22, 32, 225);
    let dpad_c = pos2(body.left() + body.width() * 0.28, body.center().y);
    let d = (body.height() * 0.24).max(1.1);
    painter.line_segment(
        [pos2(dpad_c.x - d, dpad_c.y), pos2(dpad_c.x + d, dpad_c.y)],
        Stroke::new(1.05, cut),
    );
    painter.line_segment(
        [pos2(dpad_c.x, dpad_c.y - d), pos2(dpad_c.x, dpad_c.y + d)],
        Stroke::new(1.05, cut),
    );

    let r1 = pos2(
        body.right() - body.width() * 0.24,
        body.center().y - body.height() * 0.16,
    );
    let r2 = pos2(
        body.right() - body.width() * 0.34,
        body.center().y + body.height() * 0.16,
    );
    let br = (body.height() * 0.12).max(0.8);
    painter.circle_filled(r1, br, cut);
    painter.circle_filled(r2, br, cut);
}

/// Twin user silhouette icon for the Friends Online card header.
pub fn friends_group(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    painter.circle_filled(pos2(x0 + w * 0.36, y0 + h * 0.32), w * 0.16, color);
    painter.rect_filled(
        Rect::from_min_max(
            pos2(x0 + w * 0.12, y0 + h * 0.56),
            pos2(x0 + w * 0.60, y0 + h * 0.86),
        ),
        CornerRadius {
            nw: 4,
            ne: 4,
            sw: 1,
            se: 1,
        },
        color,
    );
    let muted = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 165);
    painter.circle_filled(pos2(x0 + w * 0.70, y0 + h * 0.38), w * 0.13, muted);
    painter.rect_filled(
        Rect::from_min_max(
            pos2(x0 + w * 0.56, y0 + h * 0.58),
            pos2(x0 + w * 0.88, y0 + h * 0.84),
        ),
        CornerRadius {
            nw: 3,
            ne: 3,
            sw: 1,
            se: 1,
        },
        muted,
    );
}

/// 3x3 rounded-dot grid icon for Quick Launch header.
pub fn grid_3x3(painter: &Painter, rect: Rect, color: Color32) {
    let c0 = snap(rect.center());
    let cell = (rect.width().min(rect.height()) / 3.0).max(3.5);
    let dot_size = (cell * 0.62).max(2.0);
    let start_x = c0.x - cell * 1.5;
    let start_y = c0.y - cell * 1.5;

    for row in 0..3 {
        for col in 0..3 {
            let c = pos2(
                start_x + (col as f32 + 0.5) * cell,
                start_y + (row as f32 + 0.5) * cell,
            );
            painter.rect_filled(
                Rect::from_center_size(c, Vec2::splat(dot_size)),
                CornerRadius::same(1),
                color,
            );
        }
    }
}

/// Minimal circular clock face for Playtime header.
pub fn clock(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let r = rect.width().min(rect.height()) * 0.44;
    let stroke = Stroke::new(1.25, color);
    painter.circle_stroke(c, r, stroke);
    painter.line_segment([c, pos2(c.x, c.y - r * 0.58)], stroke);
    painter.line_segment([c, pos2(c.x + r * 0.44, c.y + r * 0.16)], stroke);
}

/// Pin state icon reflecting `Normal`, `AlwaysOnTop`, and `PinToDesktop`.
pub fn pin(painter: &Painter, rect: Rect, mode: WindowPinMode) {
    let (color, filled, downward) = match mode {
        WindowPinMode::Normal => (Palette::TEXT_SECONDARY, false, false),
        WindowPinMode::AlwaysOnTop => (Palette::ACCENT_ORANGE, true, false),
        WindowPinMode::PinToDesktop => (Palette::ACCENT_BLUE, true, true),
    };
    let c = snap(rect.center());
    let r = rect.width().min(rect.height()) * 0.34;
    let stroke = Stroke::new(1.25, color);

    let head = if downward {
        pos2(c.x, c.y + r * 0.25)
    } else {
        pos2(c.x, c.y - r * 0.35)
    };
    let tip = if downward {
        pos2(c.x, c.y - r * 0.95)
    } else {
        pos2(c.x, c.y + r * 0.95)
    };
    let bar_y = if downward {
        c.y - r * 0.15
    } else {
        c.y + r * 0.15
    };

    if filled {
        painter.circle_filled(head, r * 0.42, color);
    } else {
        painter.circle_stroke(head, r * 0.42, stroke);
    }
    painter.line_segment(
        [pos2(c.x - r * 0.68, bar_y), pos2(c.x + r * 0.68, bar_y)],
        stroke,
    );
    painter.line_segment([pos2(c.x, bar_y), tip], stroke);
}

/// Minimal horizontal bar icon for Minimize to Tray.
pub fn minimize_tray(painter: &Painter, rect: Rect, color: Color32) {
    let y = (rect.center().y + rect.height() * 0.18).round() + 0.5;
    painter.line_segment(
        [
            pos2((rect.left() + rect.width() * 0.22).round(), y),
            pos2((rect.right() - rect.width() * 0.22).round(), y),
        ],
        Stroke::new(1.5, color),
    );
}

/// Crisp gear icon for Settings.
pub fn gear(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let outer = rect.width().min(rect.height()) * 0.43;
    let inner = outer * 0.64;
    let stroke = Stroke::new(1.3, color);

    for i in 0..8 {
        let angle = (i as f32) * (TAU / 8.0);
        let p0 = pos2(
            c.x + angle.cos() * (outer * 0.60),
            c.y + angle.sin() * (outer * 0.60),
        );
        let p1 = pos2(c.x + angle.cos() * outer, c.y + angle.sin() * outer);
        painter.line_segment([p0, p1], Stroke::new(1.85, color));
    }
    painter.circle_stroke(c, inner, stroke);
    painter.circle_stroke(c, inner * 0.42, Stroke::new(1.15, color));
}

/// Smooth 64-segment circular refresh arrow icon (supports continuous spin angle).
pub fn refresh(painter: &Painter, rect: Rect, angle_rad: f32, color: Color32) {
    let c = snap(rect.center());
    let r = rect.width().min(rect.height()) * 0.36;
    let stroke = Stroke::new(1.35, color);
    let segments = 64;
    let start = angle_rad + 0.35;
    let span = TAU * 0.78;
    let pts: Vec<Pos2> = (0..=segments)
        .map(|i| {
            let a = start + (i as f32 / segments as f32) * span;
            pos2(c.x + a.cos() * r, c.y + a.sin() * r)
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));

    let end_a = start + span;
    let tip = pos2(c.x + end_a.cos() * r, c.y + end_a.sin() * r);
    let tangent = Vec2::new(-end_a.sin(), end_a.cos());
    let normal = Vec2::new(end_a.cos(), end_a.sin());
    let wing = r * 0.40;
    painter.line_segment([tip, tip - tangent * wing + normal * (wing * 0.68)], stroke);
    painter.line_segment([tip, tip - tangent * wing - normal * (wing * 0.68)], stroke);
}

/// Checkmark icon for Steam Deep Links pill.
pub fn check(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let stroke = Stroke::new(1.45, color);
    painter.add(egui::Shape::line(
        vec![
            pos2(x0 + w * 0.16, y0 + h * 0.54),
            pos2(x0 + w * 0.42, y0 + h * 0.78),
            pos2(x0 + w * 0.86, y0 + h * 0.24),
        ],
        stroke,
    ));
}

/// Plus icon for empty Quick Launch slots.
pub fn plus(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let half = (rect.width().min(rect.height()) * 0.26).round();
    let stroke = Stroke::new(1.5, color);
    painter.line_segment([pos2(c.x - half, c.y), pos2(c.x + half, c.y)], stroke);
    painter.line_segment([pos2(c.x, c.y - half), pos2(c.x, c.y + half)], stroke);
}

/// Close `X` icon for modal / banner dismiss buttons.
pub fn close_x(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let half = (rect.width().min(rect.height()) * 0.28).round();
    let stroke = Stroke::new(1.45, color);
    painter.line_segment(
        [pos2(c.x - half, c.y - half), pos2(c.x + half, c.y + half)],
        stroke,
    );
    painter.line_segment(
        [pos2(c.x + half, c.y - half), pos2(c.x - half, c.y + half)],
        stroke,
    );
}

/// Eye show/hide icon for API key field toggle.
pub fn eye(painter: &Painter, rect: Rect, visible: bool, color: Color32) {
    let c = snap(rect.center());
    let rx = rect.width() * 0.42;
    let ry = rect.height() * 0.26;
    let stroke = Stroke::new(1.25, color);
    let mut top = Vec::with_capacity(33);
    let mut bot = Vec::with_capacity(33);
    for i in 0..=32 {
        let t = i as f32 / 32.0;
        let x = c.x - rx + t * rx * 2.0;
        let arc = (t * PI).sin() * ry;
        top.push(pos2(x, c.y - arc));
        bot.push(pos2(x, c.y + arc));
    }
    painter.add(egui::Shape::line(top, stroke));
    painter.add(egui::Shape::line(bot, stroke));
    painter.circle_filled(c, ry * 0.55, color);
    if !visible {
        painter.line_segment(
            [
                pos2(c.x - rx * 0.85, c.y + ry * 1.15),
                pos2(c.x + rx * 0.85, c.y - ry * 1.15),
            ],
            Stroke::new(1.35, color),
        );
    }
}

/// Warning triangle icon for error/privacy banners.
pub fn alert(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let pts = vec![
        pos2(x0 + w * 0.50, y0 + h * 0.14),
        pos2(x0 + w * 0.90, y0 + h * 0.86),
        pos2(x0 + w * 0.10, y0 + h * 0.86),
    ];
    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.35, color)));
    painter.line_segment(
        [
            pos2(x0 + w * 0.50, y0 + h * 0.36),
            pos2(x0 + w * 0.50, y0 + h * 0.62),
        ],
        Stroke::new(1.4, color),
    );
    painter.circle_filled(
        pos2(x0 + w * 0.50, y0 + h * 0.74),
        (w * 0.06).max(0.9),
        color,
    );
}

/// Small right-pointing play triangle for tooltip hints.
pub fn play_triangle(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let r = rect.width().min(rect.height()) * 0.34;
    let pts = vec![
        pos2(c.x - r * 0.6, c.y - r * 0.85),
        pos2(c.x + r * 0.95, c.y),
        pos2(c.x - r * 0.6, c.y + r * 0.85),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Small angled chain-link icon.
pub fn link(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let r = rect.width().min(rect.height()) * 0.24;
    let stroke = Stroke::new(1.2, color);
    painter.circle_stroke(pos2(c.x - r * 0.6, c.y + r * 0.4), r * 0.7, stroke);
    painter.circle_stroke(pos2(c.x + r * 0.6, c.y - r * 0.4), r * 0.7, stroke);
}

/// Flame silhouette icon for gaming streak badges.
pub fn flame(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let outer = vec![
        pos2(x0 + w * 0.50, y0 + h * 0.10),
        pos2(x0 + w * 0.76, y0 + h * 0.42),
        pos2(x0 + w * 0.80, y0 + h * 0.66),
        pos2(x0 + w * 0.66, y0 + h * 0.88),
        pos2(x0 + w * 0.50, y0 + h * 0.92),
        pos2(x0 + w * 0.34, y0 + h * 0.88),
        pos2(x0 + w * 0.20, y0 + h * 0.66),
        pos2(x0 + w * 0.28, y0 + h * 0.40),
    ];
    painter.add(egui::Shape::convex_polygon(outer, color, Stroke::NONE));
    let inner = vec![
        pos2(x0 + w * 0.50, y0 + h * 0.46),
        pos2(x0 + w * 0.64, y0 + h * 0.68),
        pos2(x0 + w * 0.50, y0 + h * 0.84),
        pos2(x0 + w * 0.36, y0 + h * 0.68),
    ];
    painter.add(egui::Shape::convex_polygon(
        inner,
        Color32::from_rgba_unmultiplied(255, 245, 210, 210),
        Stroke::NONE,
    ));
}

/// Rounded die with 5 pips for Feeling Lucky game picker.
pub fn dice(painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height()) * 0.82;
    let body = Rect::from_center_size(snap(rect.center()), Vec2::splat(side));
    painter.rect_stroke(
        body,
        CornerRadius::same(3),
        Stroke::new((side * 0.11).clamp(1.0, 1.5), color),
        StrokeKind::Inside,
    );
    let pip_r = (side * 0.095).max(0.9);
    let dx = side * 0.24;
    let c = body.center();
    for p in [
        c,
        pos2(c.x - dx, c.y - dx),
        pos2(c.x + dx, c.y - dx),
        pos2(c.x - dx, c.y + dx),
        pos2(c.x + dx, c.y + dx),
    ] {
        painter.circle_filled(p, pip_r, color);
    }
}

/// Downward arrow into tray bar for active downloads card.
pub fn download_arrow(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let cx = x0 + w * 0.5;
    let stroke = Stroke::new((w * 0.12).clamp(1.1, 1.6), color);
    painter.line_segment([pos2(cx, y0 + h * 0.14), pos2(cx, y0 + h * 0.66)], stroke);
    painter.line_segment(
        [pos2(x0 + w * 0.28, y0 + h * 0.44), pos2(cx, y0 + h * 0.68)],
        stroke,
    );
    painter.line_segment(
        [pos2(x0 + w * 0.72, y0 + h * 0.44), pos2(cx, y0 + h * 0.68)],
        stroke,
    );
    painter.line_segment(
        [
            pos2(x0 + w * 0.18, y0 + h * 0.84),
            pos2(x0 + w * 0.82, y0 + h * 0.84),
        ],
        stroke,
    );
}

/// Price tag icon for Wishlist Deals card.
pub fn tag_percent(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let pts = vec![
        pos2(x0 + w * 0.14, y0 + h * 0.16),
        pos2(x0 + w * 0.54, y0 + h * 0.16),
        pos2(x0 + w * 0.88, y0 + h * 0.52),
        pos2(x0 + w * 0.52, y0 + h * 0.88),
        pos2(x0 + w * 0.14, y0 + h * 0.52),
    ];
    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.25, color)));
    painter.circle_filled(
        pos2(x0 + w * 0.34, y0 + h * 0.34),
        (w * 0.08).max(1.0),
        color,
    );
}

/// Minimal newspaper / patch notes card icon.
pub fn newspaper(painter: &Painter, rect: Rect, color: Color32) {
    let body = rect.shrink2(Vec2::new(rect.width() * 0.1, rect.height() * 0.14));
    painter.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(1.2, color),
        StrokeKind::Inside,
    );
    let lx = body.left() + body.width() * 0.18;
    let rx = body.right() - body.width() * 0.18;
    for (frac, stroke_w) in [(0.30, 1.5), (0.54, 1.0), (0.74, 1.0)] {
        let y = body.top() + body.height() * frac;
        painter.line_segment([pos2(lx, y), pos2(rx, y)], Stroke::new(stroke_w, color));
    }
}

/// Camera silhouette icon for Recent Screenshots strip.
pub fn camera(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let body = Rect::from_min_max(
        pos2(x0 + w * 0.10, y0 + h * 0.30),
        pos2(x0 + w * 0.90, y0 + h * 0.84),
    );
    painter.rect_stroke(
        body,
        CornerRadius::same(3),
        Stroke::new(1.2, color),
        StrokeKind::Inside,
    );
    let bump = Rect::from_min_max(
        pos2(x0 + w * 0.34, y0 + h * 0.16),
        pos2(x0 + w * 0.66, y0 + h * 0.30),
    );
    painter.rect_filled(
        bump,
        CornerRadius {
            nw: 2,
            ne: 2,
            sw: 0,
            se: 0,
        },
        color,
    );
    painter.circle_stroke(
        body.center(),
        (body.height() * 0.28).max(1.8),
        Stroke::new(1.15, color),
    );
}

/// Crisp 5-point star icon for Favorite Friends.
pub fn star(painter: &Painter, rect: Rect, filled: bool, color: Color32) {
    let c = snap(rect.center());
    let outer = rect.width().min(rect.height()) * 0.46;
    let inner = outer * 0.44;
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * (PI / 5.0);
        let r = if i % 2 == 0 { outer } else { inner };
        pts.push(pos2(c.x + angle.cos() * r, c.y + angle.sin() * r));
    }
    if filled {
        painter.add(egui::Shape::closed_line(
            pts.clone(),
            Stroke::new(1.0, color),
        ));
        // Concave star fill via center triangle fan
        let mut mesh = egui::Mesh::default();
        mesh.vertices.push(egui::epaint::Vertex {
            pos: c,
            uv: egui::epaint::WHITE_UV,
            color,
        });
        for &p in &pts {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: p,
                uv: egui::epaint::WHITE_UV,
                color,
            });
        }
        for i in 0..10u32 {
            let next = if i + 1 == 10 { 1 } else { i + 2 };
            mesh.indices.extend_from_slice(&[0, i + 1, next]);
        }
        painter.add(egui::Shape::mesh(mesh));
    } else {
        painter.add(egui::Shape::closed_line(pts, Stroke::new(1.15, color)));
    }
}

/// Hard drive silhouette icon for disk free space indicator.
pub fn hdd(painter: &Painter, rect: Rect, color: Color32) {
    let body = Rect::from_center_size(
        snap(rect.center()),
        Vec2::new(rect.width() * 0.86, rect.height() * 0.56),
    );
    painter.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(1.15, color),
        StrokeKind::Inside,
    );
    painter.circle_filled(
        pos2(body.right() - body.width() * 0.22, body.center().y),
        (body.height() * 0.16).max(0.9),
        color,
    );
}

/// Shopping bag icon for Store page quick actions.
pub fn store_bag(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let body = Rect::from_min_max(
        pos2(x0 + w * 0.16, y0 + h * 0.34),
        pos2(x0 + w * 0.84, y0 + h * 0.88),
    );
    painter.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(1.2, color),
        StrokeKind::Inside,
    );
    let mut handle = Vec::with_capacity(9);
    for i in 0..=8 {
        let a = PI - (i as f32 / 8.0) * PI;
        handle.push(pos2(
            x0 + w * 0.5 + a.cos() * (w * 0.18),
            y0 + h * 0.34 - a.sin() * (h * 0.20),
        ));
    }
    painter.add(egui::Shape::line(handle, Stroke::new(1.2, color)));
}

/// Folder silhouette icon for opening local directories.
pub fn folder(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let x0 = rect.left();
    let y0 = rect.top();
    let body = Rect::from_min_max(
        pos2(x0 + w * 0.10, y0 + h * 0.28),
        pos2(x0 + w * 0.90, y0 + h * 0.82),
    );
    painter.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(1.2, color),
        StrokeKind::Inside,
    );
    painter.line_segment(
        [
            pos2(x0 + w * 0.12, y0 + h * 0.28),
            pos2(x0 + w * 0.44, y0 + h * 0.28),
        ],
        Stroke::new(1.8, color),
    );
    painter.line_segment(
        [
            pos2(x0 + w * 0.12, y0 + h * 0.20),
            pos2(x0 + w * 0.38, y0 + h * 0.20),
        ],
        Stroke::new(1.2, color),
    );
}

/// Upward chevron icon for reordering dashboard sections.
pub fn arrow_up(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let rx = rect.width() * 0.28;
    let ry = rect.height() * 0.18;
    painter.add(egui::Shape::line(
        vec![
            pos2(c.x - rx, c.y + ry),
            pos2(c.x, c.y - ry),
            pos2(c.x + rx, c.y + ry),
        ],
        Stroke::new(1.35, color),
    ));
}

/// Downward chevron icon for reordering dashboard sections.
pub fn arrow_down(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let rx = rect.width() * 0.28;
    let ry = rect.height() * 0.18;
    painter.add(egui::Shape::line(
        vec![
            pos2(c.x - rx, c.y - ry),
            pos2(c.x, c.y + ry),
            pos2(c.x + rx, c.y - ry),
        ],
        Stroke::new(1.35, color),
    ));
}

/// Small live player count indicator dot + ring.
pub fn people_online(painter: &Painter, rect: Rect, color: Color32) {
    let c = snap(rect.center());
    let r = rect.width().min(rect.height()) * 0.22;
    painter.circle_filled(c, r, color);
    painter.circle_stroke(
        c,
        r * 1.9,
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 105),
        ),
    );
}
