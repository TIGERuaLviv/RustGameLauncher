//! Apple Watch-inspired Activity Ring rendered with ultra-high-resolution 192-segment
//! 4-ring GPU-feathered anti-aliased `egui::Mesh`, smooth hover animation, and soft glow halo.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::epaint::Vertex;
use egui::{Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Stroke, pos2};

use crate::ui::theme::{Palette, lerp_color};

const RING_SEGMENTS: usize = 192;
const AA_FEATHER_PX: f32 = 1.0;

/// Draws an ultra-smooth 192-segment anti-aliased Activity Ring inside `rect`.
pub fn draw_activity_ring(
    painter: &Painter,
    rect: Rect,
    ratio: Option<f32>,
    percentage: Option<u8>,
    gradient: [Color32; 3],
    hover_t: f32,
) {
    let ht = hover_t.clamp(0.0, 1.0);
    let center = pos2(rect.center().x.round(), rect.center().y.round());
    let outer_radius = rect.width().min(rect.height()) * 0.5 - 1.0;
    let stroke_width = (outer_radius * 0.23).clamp(4.8, 7.0);
    let inner_radius = (outer_radius - stroke_width).max(2.5);
    let mid_radius = (outer_radius + inner_radius) * 0.5;
    let cap_radius = stroke_width * 0.5;

    // 1. Subtle recessed glass track with feathered AA edges
    let track_alpha = (28.0 + ht * 22.0).round() as u8;
    let track_color = Color32::from_rgba_unmultiplied(255, 255, 255, track_alpha);
    draw_aa_annulus_mesh(
        painter,
        center,
        inner_radius,
        outer_radius,
        0.0,
        TAU,
        RING_SEGMENTS,
        AA_FEATHER_PX,
        |_| track_color,
    );
    painter.circle_stroke(
        center,
        outer_radius,
        Stroke::new(0.75, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
    );

    // 2. Active gradient sweep clockwise from 12 o'clock (-PI/2)
    if let Some(r) = ratio
        && r > 0.0
    {
        let clamped = r.clamp(0.0, 1.0);
        let is_complete = clamped >= 0.999;
        let start_angle = -FRAC_PI_2;
        let sweep = clamped * TAU;
        let active_segs = ((RING_SEGMENTS as f32) * clamped).ceil().max(16.0) as usize;

        let bright = ht * 0.20;
        let color_at = |t: f32| -> Color32 {
            let base = if is_complete {
                // Smooth symmetric sweep so 12 o'clock closes seamlessly without a color step.
                if t < 0.5 {
                    lerp_color(gradient[0], gradient[2], t * 2.0)
                } else {
                    lerp_color(gradient[2], gradient[0], (t - 0.5) * 2.0)
                }
            } else if t < 0.5 {
                lerp_color(gradient[0], gradient[1], t * 2.0)
            } else {
                lerp_color(gradient[1], gradient[2], (t - 0.5) * 2.0)
            };
            if bright > 0.001 {
                lerp_color(base, Color32::WHITE, bright)
            } else {
                base
            }
        };

        // Soft warm outer glow halo (heavily feathered)
        let glow_alpha = (24.0 + ht * 28.0).round() as u8;
        let glow_color = Color32::from_rgba_unmultiplied(
            gradient[1].r(),
            gradient[1].g(),
            gradient[1].b(),
            glow_alpha,
        );
        draw_aa_annulus_mesh(
            painter,
            center,
            (inner_radius - 2.2).max(1.0),
            outer_radius + 2.8,
            start_angle,
            sweep,
            active_segs,
            2.4,
            |_| glow_color,
        );

        // Main smooth AA multi-stop gradient sweep
        draw_aa_annulus_mesh(
            painter,
            center,
            inner_radius,
            outer_radius,
            start_angle,
            sweep,
            active_segs,
            AA_FEATHER_PX,
            color_at,
        );

        // Ultra-smooth feathered round caps (skipped at 100% to avoid 12 o'clock overlap seam)
        if !is_complete {
            let start_pos = pos2(
                center.x + start_angle.cos() * mid_radius,
                center.y + start_angle.sin() * mid_radius,
            );
            let end_angle = start_angle + sweep;
            let end_pos = pos2(
                center.x + end_angle.cos() * mid_radius,
                center.y + end_angle.sin() * mid_radius,
            );
            draw_aa_cap(painter, start_pos, cap_radius, color_at(0.0));
            draw_aa_cap(painter, end_pos, cap_radius, color_at(1.0));
        }
    }

    // 3. Centered percentage label
    let (label, label_color) = match percentage {
        Some(pct) => (
            format!("{pct}%"),
            lerp_color(Palette::TEXT_PRIMARY, Color32::WHITE, ht),
        ),
        None => ("—".to_owned(), Palette::TEXT_MUTED),
    };
    let base_font = (outer_radius * 0.48).clamp(11.0, 14.0);
    let font_size = if percentage == Some(100) {
        base_font * 0.84
    } else {
        base_font
    };
    painter.text(
        center,
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(font_size),
        label_color,
    );
}

fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// High-resolution 32-segment feathered AA circle cap.
fn draw_aa_cap(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    const SEGMENTS: usize = 32;
    let r_in = (radius - 0.5).max(0.5);
    let r_out = radius + 0.7;
    let clear = with_alpha(color, 0);

    let mut mesh = Mesh::default();
    mesh.vertices.reserve(1 + (SEGMENTS + 1) * 2);
    mesh.indices.reserve(SEGMENTS * 9);
    mesh.vertices.push(Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color,
    });
    for i in 0..=SEGMENTS {
        let a = (i as f32 / SEGMENTS as f32) * TAU;
        let (sa, ca) = a.sin_cos();
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + ca * r_in, center.y + sa * r_in),
            uv: egui::epaint::WHITE_UV,
            color,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + ca * r_out, center.y + sa * r_out),
            uv: egui::epaint::WHITE_UV,
            color: clear,
        });
    }
    for i in 0..SEGMENTS {
        let b = (1 + i * 2) as u32;
        let n = (1 + (i + 1) * 2) as u32;
        mesh.indices.extend_from_slice(&[0, b, n]);
        mesh.indices
            .extend_from_slice(&[b, b + 1, n, n, b + 1, n + 1]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

#[expect(clippy::too_many_arguments)]
fn draw_aa_annulus_mesh(
    painter: &Painter,
    center: Pos2,
    inner_radius: f32,
    outer_radius: f32,
    start_angle: f32,
    sweep: f32,
    segments: usize,
    aa: f32,
    color_fn: impl Fn(f32) -> Color32,
) {
    let r0 = (inner_radius - aa).max(0.2);
    let r1 = (inner_radius + aa * 0.35).min(outer_radius);
    let r2 = (outer_radius - aa * 0.35).max(r1);
    let r3 = outer_radius + aa;

    let mut mesh = Mesh::default();
    mesh.vertices.reserve((segments + 1) * 4);
    mesh.indices.reserve(segments * 18);

    for i in 0..=segments {
        let t = i as f32 / segments as f32;
        let angle = start_angle + t * sweep;
        let (sin_a, cos_a) = angle.sin_cos();
        let solid = color_fn(t);
        let clear = with_alpha(solid, 0);

        mesh.vertices.push(Vertex {
            pos: pos2(center.x + cos_a * r0, center.y + sin_a * r0),
            uv: egui::epaint::WHITE_UV,
            color: clear,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + cos_a * r1, center.y + sin_a * r1),
            uv: egui::epaint::WHITE_UV,
            color: solid,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + cos_a * r2, center.y + sin_a * r2),
            uv: egui::epaint::WHITE_UV,
            color: solid,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + cos_a * r3, center.y + sin_a * r3),
            uv: egui::epaint::WHITE_UV,
            color: clear,
        });
    }

    for i in 0..segments {
        let b = (i * 4) as u32;
        let n = ((i + 1) * 4) as u32;
        mesh.indices
            .extend_from_slice(&[b, b + 1, n, n, b + 1, n + 1]);
        mesh.indices
            .extend_from_slice(&[b + 1, b + 2, n + 1, n + 1, b + 2, n + 2]);
        mesh.indices
            .extend_from_slice(&[b + 2, b + 3, n + 2, n + 2, b + 3, n + 3]);
    }

    painter.add(egui::Shape::mesh(mesh));
}
