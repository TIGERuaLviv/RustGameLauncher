//! Deterministic Glow vs `sw2d` offscreen framebuffer parity and interactive stale-pixel suite.
//!
//! Creates a tiny bootstrap `eframe` window to obtain a real OpenGL context (works on both
//! Windows 11 WGL and Linux `xvfb-run` + Mesa OpenGL), renders identical `egui` frames into
//! an offscreen `RGBA8` FBO via `egui_glow::Painter` and into `common/sw2d.rs`, compares region
//! errors, checks avatar halo / corner alpha / stale-pixel invariants, and dumps paired PNGs.

#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/sw2d.rs"]
mod sw2d;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use eframe::glow::HasContext as _;
use eframe::{egui_glow, glow};
use egui::epaint::{ClippedPrimitive, ImageDelta, Primitive};
use egui::{
    Color32, ColorImage, Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, Rect,
    TextureFilter, TextureId, TextureOptions, TextureWrapMode, TexturesDelta, TouchPhase, Vec2,
    ViewportCommand,
};
use serde::Serialize;
use steam_pulse::config::WidgetStyle;
use steam_pulse::ui::{UiState, render_root_ui};
use steam_pulse::worker::AssetKey;

use sw2d::{
    Mode, PxRect, RegionError, SwPainter, TextureMemoryStats, Variant, bgra_to_rgba_premul,
    build_state, clip_bounds, diff_framebuffers, edge_error_and_halos_rgba, percentile_p95,
    region_error_rgba, save_diff_png, save_rgba_png, save_side_by_side_png,
};

struct CloseNowApp;

impl eframe::App for CloseNowApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn ui(&mut self, _ui: &mut egui::Ui, _frame: &mut eframe::Frame) {}
}

struct OffscreenFbo {
    gl: Arc<glow::Context>,
    fbo: glow::Framebuffer,
    color_tex: glow::Texture,
    width: i32,
    height: i32,
}

impl OffscreenFbo {
    fn new(gl: Arc<glow::Context>, width: usize, height: usize) -> Result<Self, String> {
        let w = width as i32;
        let h = height as i32;
        // SAFETY: GL context is current on this thread during `app_creator`.
        unsafe {
            let color_tex = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(color_tex));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);

            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color_tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.delete_framebuffer(fbo);
                gl.delete_texture(color_tex);
                return Err(format!("offscreen FBO incomplete: 0x{status:X}"));
            }
            Ok(Self {
                gl,
                fbo,
                color_tex,
                width: w,
                height: h,
            })
        }
    }

    fn bind_and_clear(&self) {
        // SAFETY: `self.fbo` is complete and GL context is current.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
        }
        egui_glow::painter::clear(
            &self.gl,
            [self.width as u32, self.height as u32],
            [0.0, 0.0, 0.0, 0.0],
        );
    }

    fn read_premul_rgba(&self, painter: &egui_glow::Painter) -> Vec<u8> {
        // SAFETY: FBO is bound and valid for `[width, height]` RGBA readback.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        }
        let img = painter.read_screen_rgba([self.width as u32, self.height as u32]);
        let mut out = Vec::with_capacity(img.pixels().len() * 4);
        for c in img.pixels() {
            out.extend_from_slice(&c.to_array());
        }
        out
    }

    fn destroy(self) {
        // SAFETY: owns `fbo` and `color_tex`; unbinds before deleting.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_texture(self.color_tex);
        }
    }
}

fn clone_textures_delta(src: &TexturesDelta) -> TexturesDelta {
    let mut dst = TexturesDelta::default();
    for (&id, updates) in &src.set {
        dst.set.insert(id, updates.clone());
    }
    dst.free.clone_from(&src.free);
    dst
}

fn logical_to_px_rect(x: f32, y: f32, w: f32, h: f32, ppp: f32, fb_w: usize, fb_h: usize) -> PxRect {
    let x0 = (x * ppp).round().clamp(0.0, fb_w as f32) as usize;
    let y0 = (y * ppp).round().clamp(0.0, fb_h as f32) as usize;
    let x1 = ((x + w) * ppp).round().clamp(x0 as f32, fb_w as f32) as usize;
    let y1 = ((y + h) * ppp).round().clamp(y0 as f32, fb_h as f32) as usize;
    PxRect { x0, y0, x1, y1 }
}

fn collect_texture_rects(
    primitives: &[ClippedPrimitive],
    ids: &HashSet<TextureId>,
    ppp: f32,
    fb_w: usize,
    fb_h: usize,
) -> Vec<PxRect> {
    let mut rects = Vec::new();
    for cp in primitives {
        let Primitive::Mesh(mesh) = &cp.primitive else {
            continue;
        };
        if !ids.contains(&mesh.texture_id) || mesh.vertices.is_empty() {
            continue;
        }
        let Some(clip) = clip_bounds(cp.clip_rect, ppp, fb_w, fb_h) else {
            continue;
        };
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for v in &mesh.vertices {
            min_x = min_x.min(v.pos.x);
            min_y = min_y.min(v.pos.y);
            max_x = max_x.max(v.pos.x);
            max_y = max_y.max(v.pos.y);
        }
        if min_x.is_finite() && min_y.is_finite() {
            let x0 = (min_x * ppp).floor().clamp(0.0, fb_w as f32) as usize;
            let y0 = (min_y * ppp).floor().clamp(0.0, fb_h as f32) as usize;
            let x1 = (max_x * ppp).ceil().clamp(x0 as f32, fb_w as f32) as usize;
            let y1 = (max_y * ppp).ceil().clamp(y0 as f32, fb_h as f32) as usize;
            if let Some(hit) = (PxRect { x0, y0, x1, y1 }).intersect(clip) {
                rects.push(hit);
            }
        }
    }
    rects
}

fn step_ui_frame(
    ctx: &egui::Context,
    state: &mut UiState,
    logical_size: Vec2,
    ppp: f32,
    time_s: f64,
    events: Vec<Event>,
) -> (Vec<ClippedPrimitive>, TexturesDelta, f64) {
    let raw = RawInput {
        time: Some(time_s),
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, logical_size)),
        events,
        ..Default::default()
    };
    ctx.set_pixels_per_point(ppp);
    let t0 = Instant::now();
    let out = ctx.run_ui(raw, |ui| {
        let _ = render_root_ui(ui, state);
    });
    let clipped = ctx.tessellate(out.shapes, out.pixels_per_point);
    let ui_prep_ms = t0.elapsed().as_secs_f64() * 1000.0;
    (clipped, out.textures_delta, ui_prep_ms)
}

#[derive(Serialize)]
struct StaticComparisonRow {
    width_logical: f32,
    height_logical: f32,
    ppp: f32,
    fb_px: [usize; 2],
    dithering: bool,
    installed_fixture_textures: usize,
    texture_memory: TextureMemoryStats,
    corner_alpha_zero_glow: bool,
    corner_alpha_zero_sw2d: bool,
    avatar_halo_violations: usize,
    no_mipmap_cover_codex: RegionError,
    no_mipmap_banners: RegionError,
    no_mipmap_quick_launch_covers: RegionError,
    no_mipmap_avatars: RegionError,
    no_mipmap_full_frame: RegionError,
    text_codex: RegionError,
    cover_codex: RegionError,
    banners: RegionError,
    quick_launch_covers: RegionError,
    avatars: RegionError,
    avatar_edges: RegionError,
    full_frame: RegionError,
    scalar_vs_simd_max_diff: u8,
    scalar_vs_simd_dirty_max_diff: u8,
    scalar_vs_simd_all_max_diff: u8,
    ui_prep_ms: f64,
    glow_ms: f64,
    sw2d_scalar_ms: f64,
    sw2d_simd_ms: f64,
    sw2d_simd_dirty_ms: f64,
    sw2d_simd_all_ms: f64,
    cover_improved_over_no_mip: bool,
}

#[derive(Serialize)]
struct ScenarioReport {
    name: String,
    width_logical: f32,
    height_logical: f32,
    frames: usize,
    dirty_vs_scalar_max_diff: u8,
    all_vs_scalar_max_diff: u8,
    stale_pixel_frames: usize,
    glow_last_full_rmse: f64,
    glow_last_text_rmse: Option<f64>,
    ukrainian_ink_pixels: usize,
    p95_ui_prep_ms: f64,
    p95_simd_dirty_raster_ms: f64,
    p95_simd_all_raster_ms: f64,
    passed: bool,
}

#[derive(Serialize)]
struct FullReport {
    gl_vendor: String,
    gl_renderer: String,
    gl_version: String,
    dithering: bool,
    static_rows: Vec<StaticComparisonRow>,
    interactive_scenarios: Vec<ScenarioReport>,
    all_gates_passed: bool,
    failures: Vec<String>,
}

fn check_static_suite(
    gl: &Arc<glow::Context>,
    dithering: bool,
    dump_dir: Option<&Path>,
    failures: &mut Vec<String>,
) -> Result<Vec<StaticComparisonRow>, String> {
    let sizes = [(420.0_f32, 840.0_f32), (500.0_f32, 840.0_f32)];
    let ppps = [1.0_f32, 1.25, 1.5];
    let mut rows = Vec::new();

    for (width, height) in sizes {
        let logical = Vec2::new(width, height);
        for ppp in ppps {
            let fb_w = (width * ppp).round() as usize;
            let fb_h = (height * ppp).round() as usize;

            let fbo = OffscreenFbo::new(Arc::clone(gl), fb_w, fb_h)?;
            let mut glow_painter = egui_glow::Painter::new(Arc::clone(gl), "", None, dithering)
                .map_err(|e| format!("egui_glow::Painter::new failed: {e}"))?;

            let ctx = egui::Context::default();
            let (mut state_opt, installed) = build_state(&ctx, Variant::FullDemo, true);
            let state = state_opt.as_mut().expect("FullDemo state");

            let mut banner_ids = HashSet::new();
            let mut cover_ids = HashSet::new();
            let mut avatar_ids = HashSet::new();
            for (k, h) in &state.textures {
                match k {
                    AssetKey::GameBanner(_) => {
                        banner_ids.insert(h.id());
                    }
                    AssetKey::GameCover(_) => {
                        cover_ids.insert(h.id());
                    }
                    AssetKey::ProfileAvatar(_) | AssetKey::Avatar(_) => {
                        avatar_ids.insert(h.id());
                    }
                    _ => {}
                }
            }

            let mut sw_no_mip = SwPainter::default();
            sw_no_mip.ignore_mipmaps = true;
            let mut sw_scalar = SwPainter::default();
            let mut sw_simd = SwPainter::default();
            let mut sw_dirty = SwPainter::default();
            let mut sw_all = SwPainter::default();

            let mut fb_no_mip = vec![0u8; fb_w * fb_h * 4];
            let mut fb_scalar = vec![0u8; fb_w * fb_h * 4];
            let mut fb_simd = vec![0u8; fb_w * fb_h * 4];
            let mut fb_dirty = vec![0u8; fb_w * fb_h * 4];
            let mut fb_all = vec![0u8; fb_w * fb_h * 4];

            let mut last_clipped = Vec::new();
            let mut last_ui_ms = 0.0;
            let mut last_glow_ms = 0.0;
            let mut last_glow_rgba = Vec::new();
            let mut stats_scalar = sw2d::RasterStats::default();
            let mut stats_simd = sw2d::RasterStats::default();
            let mut stats_dirty = sw2d::RasterStats::default();
            let mut stats_all = sw2d::RasterStats::default();

            for (frame_idx, time_s) in [0.0_f64, 1.0, 2.0].into_iter().enumerate() {
                let (clipped, mut delta, ui_ms) =
                    step_ui_frame(&ctx, state, logical, ppp, time_s, Vec::new());
                let mut delta_nomip = clone_textures_delta(&delta);
                let mut delta_scalar = clone_textures_delta(&delta);
                let mut delta_simd = clone_textures_delta(&delta);
                let mut delta_dirty = clone_textures_delta(&delta);
                let mut delta_all = clone_textures_delta(&delta);

                sw_no_mip.apply_set(&delta_nomip);
                sw_scalar.apply_set(&delta_scalar);
                sw_simd.apply_set(&delta_simd);
                sw_dirty.apply_set(&delta_dirty);
                sw_all.apply_set(&delta_all);

                let g0 = Instant::now();
                fbo.bind_and_clear();
                glow_painter.paint_and_update_textures(
                    [fb_w as u32, fb_h as u32],
                    ppp,
                    &clipped,
                    &mut delta,
                );
                let glow_rgba = fbo.read_premul_rgba(&glow_painter);
                let glow_ms = g0.elapsed().as_secs_f64() * 1000.0;

                if frame_idx == 2 {
                    sw_dirty.reset_frame_caches();
                    sw_all.reset_frame_caches();
                }

                let _ = sw_no_mip.paint_with_mode(
                    Mode::SimdDirty,
                    &mut fb_no_mip,
                    fb_w,
                    fb_h,
                    ppp,
                    &clipped,
                );
                stats_scalar = sw_scalar.paint_with_mode(
                    Mode::Scalar,
                    &mut fb_scalar,
                    fb_w,
                    fb_h,
                    ppp,
                    &clipped,
                );
                stats_simd = sw_simd.paint_with_mode(
                    Mode::Simd,
                    &mut fb_simd,
                    fb_w,
                    fb_h,
                    ppp,
                    &clipped,
                );
                stats_dirty = sw_dirty.paint_with_mode(
                    Mode::SimdDirty,
                    &mut fb_dirty,
                    fb_w,
                    fb_h,
                    ppp,
                    &clipped,
                );
                stats_all = sw_all.paint_with_mode(
                    Mode::SimdAll,
                    &mut fb_all,
                    fb_w,
                    fb_h,
                    ppp,
                    &clipped,
                );

                sw_no_mip.apply_free(&delta_nomip);
                sw_scalar.apply_free(&delta_scalar);
                sw_simd.apply_free(&delta_simd);
                sw_dirty.apply_free(&delta_dirty);
                sw_all.apply_free(&delta_all);
                delta_nomip.clear();
                delta_scalar.clear();
                delta_simd.clear();
                delta_dirty.clear();
                delta_all.clear();

                if frame_idx == 2 {
                    last_clipped = clipped;
                    last_ui_ms = ui_ms;
                    last_glow_ms = glow_ms;
                    last_glow_rgba = glow_rgba;
                }
            }

            let no_mip_rgba = bgra_to_rgba_premul(&fb_no_mip);
            let sw_rgba = bgra_to_rgba_premul(&fb_dirty);

            let corner_zero = |buf: &[u8]| {
                buf[3] == 0
                    && buf[(fb_w - 1) * 4 + 3] == 0
                    && buf[((fb_h - 1) * fb_w) * 4 + 3] == 0
                    && buf[(fb_h * fb_w - 1) * 4 + 3] == 0
            };
            let corner_alpha_zero_glow = corner_zero(&last_glow_rgba);
            let corner_alpha_zero_sw2d = corner_zero(&sw_rgba);

            let full_rect = [PxRect {
                x0: 0,
                y0: 0,
                x1: fb_w,
                y1: fb_h,
            }];
            let text_codex_rect = [logical_to_px_rect(120.0, 208.0, 168.0, 176.0, ppp, fb_w, fb_h)];
            let cover_codex_rect = [logical_to_px_rect(28.0, 208.0, 84.0, 176.0, ppp, fb_w, fb_h)];
            let banner_rects = collect_texture_rects(&last_clipped, &banner_ids, ppp, fb_w, fb_h);
            let cover_rects = collect_texture_rects(&last_clipped, &cover_ids, ppp, fb_w, fb_h);
            let avatar_rects = collect_texture_rects(&last_clipped, &avatar_ids, ppp, fb_w, fb_h);

            let no_mipmap_cover_codex =
                region_error_rgba(&last_glow_rgba, &no_mip_rgba, fb_w, fb_h, &cover_codex_rect);
            let no_mipmap_banners =
                region_error_rgba(&last_glow_rgba, &no_mip_rgba, fb_w, fb_h, &banner_rects);
            let no_mipmap_quick_launch_covers =
                region_error_rgba(&last_glow_rgba, &no_mip_rgba, fb_w, fb_h, &cover_rects);
            let no_mipmap_avatars =
                region_error_rgba(&last_glow_rgba, &no_mip_rgba, fb_w, fb_h, &avatar_rects);
            let no_mipmap_full_frame =
                region_error_rgba(&last_glow_rgba, &no_mip_rgba, fb_w, fb_h, &full_rect);

            let text_codex =
                region_error_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &text_codex_rect);
            let cover_codex =
                region_error_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &cover_codex_rect);
            let banners =
                region_error_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &banner_rects);
            let quick_launch_covers =
                region_error_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &cover_rects);
            let avatars =
                region_error_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &avatar_rects);
            let (avatar_edges, avatar_halo_violations) =
                edge_error_and_halos_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &avatar_rects);
            let full_frame =
                region_error_rgba(&last_glow_rgba, &sw_rgba, fb_w, fb_h, &full_rect);

            let (scalar_vs_simd_max_diff, _, _, _) =
                diff_framebuffers(&fb_scalar, &fb_simd, fb_w);
            let (scalar_vs_simd_dirty_max_diff, _, _, _) =
                diff_framebuffers(&fb_scalar, &fb_dirty, fb_w);
            let (scalar_vs_simd_all_max_diff, _, _, _) =
                diff_framebuffers(&fb_scalar, &fb_all, fb_w);
            let cover_improved_over_no_mip = cover_codex.rmse < no_mipmap_cover_codex.rmse;

            let label = format!("{}x{}@{:.0}%", width as u32, height as u32, ppp * 100.0);
            if text_codex.rmse >= 1.0 {
                failures.push(format!(
                    "{label}: text_codex RMSE {:.4} >= 1.0",
                    text_codex.rmse
                ));
            }
            if !cover_improved_over_no_mip {
                failures.push(format!(
                    "{label}: cover_codex RMSE {:.4} did not improve over no-mipmap {:.4}",
                    cover_codex.rmse, no_mipmap_cover_codex.rmse
                ));
            }
            if (width - 420.0).abs() < 0.1 && (ppp - 1.0).abs() < 0.01 && cover_codex.rmse >= 4.507
            {
                failures.push(format!(
                    "{label}: cover_codex RMSE {:.4} >= 4.507 baseline",
                    cover_codex.rmse
                ));
            }
            if !corner_alpha_zero_glow || !corner_alpha_zero_sw2d {
                failures.push(format!(
                    "{label}: corner alpha not zero (glow={corner_alpha_zero_glow}, sw2d={corner_alpha_zero_sw2d})"
                ));
            }
            if avatar_halo_violations > 0 {
                failures.push(format!(
                    "{label}: {avatar_halo_violations} avatar premultiplied halo violations"
                ));
            }
            if scalar_vs_simd_max_diff > 1
                || scalar_vs_simd_dirty_max_diff > 1
                || scalar_vs_simd_all_max_diff > 1
            {
                failures.push(format!(
                    "{label}: sw2d internal max_diff exceeded 1 (simd={scalar_vs_simd_max_diff}, dirty={scalar_vs_simd_dirty_max_diff}, all={scalar_vs_simd_all_max_diff})"
                ));
            }

            if let Some(dir) = dump_dir {
                let pct = (ppp * 100.0).round() as u32;
                let wtag = width as u32;
                let htag = height as u32;
                save_rgba_png(
                    &dir.join(format!("glow_{wtag}x{htag}_{pct}.png")),
                    &last_glow_rgba,
                    fb_w,
                    fb_h,
                )?;
                save_rgba_png(
                    &dir.join(format!("sw2d_{wtag}x{htag}_{pct}.png")),
                    &sw_rgba,
                    fb_w,
                    fb_h,
                )?;
                save_diff_png(
                    &dir.join(format!("diff_{wtag}x{htag}_{pct}.png")),
                    &last_glow_rgba,
                    &sw_rgba,
                    fb_w,
                    fb_h,
                    8,
                )?;
                save_side_by_side_png(
                    &dir.join(format!("pair_{wtag}x{htag}_{pct}.png")),
                    &last_glow_rgba,
                    &sw_rgba,
                    fb_w,
                    fb_h,
                    8,
                )?;
            }

            let texture_memory = sw_dirty.texture_memory_stats();
            rows.push(StaticComparisonRow {
                width_logical: width,
                height_logical: height,
                ppp,
                fb_px: [fb_w, fb_h],
                dithering,
                installed_fixture_textures: installed,
                texture_memory,
                corner_alpha_zero_glow,
                corner_alpha_zero_sw2d,
                avatar_halo_violations,
                no_mipmap_cover_codex,
                no_mipmap_banners,
                no_mipmap_quick_launch_covers,
                no_mipmap_avatars,
                no_mipmap_full_frame,
                text_codex,
                cover_codex,
                banners,
                quick_launch_covers,
                avatars,
                avatar_edges,
                full_frame,
                scalar_vs_simd_max_diff,
                scalar_vs_simd_dirty_max_diff,
                scalar_vs_simd_all_max_diff,
                ui_prep_ms: last_ui_ms,
                glow_ms: last_glow_ms,
                sw2d_scalar_ms: stats_scalar.raster_ms,
                sw2d_simd_ms: stats_simd.raster_ms,
                sw2d_simd_dirty_ms: stats_dirty.raster_ms,
                sw2d_simd_all_ms: stats_all.raster_ms,
                cover_improved_over_no_mip,
            });

            glow_painter.destroy();
            fbo.destroy();
        }
    }

    Ok(rows)
}

struct ScenarioRunner {
    ctx: egui::Context,
    state: UiState,
    glow_painter: egui_glow::Painter,
    gl: Arc<glow::Context>,
    sw_scalar: SwPainter,
    sw_dirty: SwPainter,
    sw_all: SwPainter,
    fb_scalar: Vec<u8>,
    fb_dirty: Vec<u8>,
    fb_all: Vec<u8>,
    cur_size: (usize, usize),
    ppp: f32,
    time_s: f64,
    frames: usize,
    dirty_max: u8,
    all_max: u8,
    stale_frames: usize,
    ui_ms: Vec<f64>,
    dirty_ms: Vec<f64>,
    all_ms: Vec<f64>,
    last_glow_rgba: Vec<u8>,
}

impl ScenarioRunner {
    fn new(gl: Arc<glow::Context>, dithering: bool, width: f32, height: f32, ppp: f32) -> Result<Self, String> {
        let glow_painter = egui_glow::Painter::new(Arc::clone(&gl), "", None, dithering)
            .map_err(|e| format!("egui_glow::Painter::new failed: {e}"))?;
        let ctx = egui::Context::default();
        let (mut state_opt, _) = build_state(&ctx, Variant::FullDemo, true);
        let state = state_opt.take().expect("FullDemo state");
        let fb_w = (width * ppp).round() as usize;
        let fb_h = (height * ppp).round() as usize;
        let mut runner = Self {
            ctx,
            state,
            glow_painter,
            gl,
            sw_scalar: SwPainter::default(),
            sw_dirty: SwPainter::default(),
            sw_all: SwPainter::default(),
            fb_scalar: vec![0u8; fb_w * fb_h * 4],
            fb_dirty: vec![0u8; fb_w * fb_h * 4],
            fb_all: vec![0u8; fb_w * fb_h * 4],
            cur_size: (fb_w, fb_h),
            ppp,
            time_s: 0.0,
            frames: 0,
            dirty_max: 0,
            all_max: 0,
            stale_frames: 0,
            ui_ms: Vec::new(),
            dirty_ms: Vec::new(),
            all_ms: Vec::new(),
            last_glow_rgba: Vec::new(),
        };
        // Prime 2 frames cleanly.
        runner.step(width, height, 0.0, Vec::new(), None)?;
        runner.step(width, height, 1.0, Vec::new(), None)?;
        runner.reset_metrics();
        Ok(runner)
    }

    fn reset_metrics(&mut self) {
        self.frames = 0;
        self.dirty_max = 0;
        self.all_max = 0;
        self.stale_frames = 0;
        self.ui_ms.clear();
        self.dirty_ms.clear();
        self.all_ms.clear();
    }

    fn step(
        &mut self,
        width: f32,
        height: f32,
        dt: f64,
        events: Vec<Event>,
        extra_delta: Option<TexturesDelta>,
    ) -> Result<(), String> {
        self.time_s += dt;
        let fb_w = (width * self.ppp).round() as usize;
        let fb_h = (height * self.ppp).round() as usize;
        if self.cur_size != (fb_w, fb_h) {
            self.cur_size = (fb_w, fb_h);
            self.fb_scalar.resize(fb_w * fb_h * 4, 0);
            self.fb_dirty.resize(fb_w * fb_h * 4, 0);
            self.fb_all.resize(fb_w * fb_h * 4, 0);
        }
        let (clipped, mut delta, ui_prep_ms) = step_ui_frame(
            &self.ctx,
            &mut self.state,
            Vec2::new(width, height),
            self.ppp,
            self.time_s,
            events,
        );
        if let Some(extra) = extra_delta {
            delta.append(extra);
        }

        let mut d_scalar = clone_textures_delta(&delta);
        let mut d_dirty = clone_textures_delta(&delta);
        let mut d_all = clone_textures_delta(&delta);

        self.sw_scalar.apply_set(&d_scalar);
        self.sw_dirty.apply_set(&d_dirty);
        self.sw_all.apply_set(&d_all);

        let fbo = OffscreenFbo::new(Arc::clone(&self.gl), fb_w, fb_h)?;
        fbo.bind_and_clear();
        self.glow_painter.paint_and_update_textures(
            [fb_w as u32, fb_h as u32],
            self.ppp,
            &clipped,
            &mut delta,
        );
        self.last_glow_rgba = fbo.read_premul_rgba(&self.glow_painter);
        fbo.destroy();

        let _ = self.sw_scalar.paint_with_mode(
            Mode::Scalar,
            &mut self.fb_scalar,
            fb_w,
            fb_h,
            self.ppp,
            &clipped,
        );
        let s_dirty = self.sw_dirty.paint_with_mode(
            Mode::SimdDirty,
            &mut self.fb_dirty,
            fb_w,
            fb_h,
            self.ppp,
            &clipped,
        );
        let s_all = self.sw_all.paint_with_mode(
            Mode::SimdAll,
            &mut self.fb_all,
            fb_w,
            fb_h,
            self.ppp,
            &clipped,
        );

        self.sw_scalar.apply_free(&d_scalar);
        self.sw_dirty.apply_free(&d_dirty);
        self.sw_all.apply_free(&d_all);
        d_scalar.clear();
        d_dirty.clear();
        d_all.clear();

        let (dm, _, _, _) = diff_framebuffers(&self.fb_scalar, &self.fb_dirty, fb_w);
        let (am, _, _, _) = diff_framebuffers(&self.fb_scalar, &self.fb_all, fb_w);
        self.dirty_max = self.dirty_max.max(dm);
        self.all_max = self.all_max.max(am);
        if dm > 1 || am > 1 {
            self.stale_frames += 1;
        }
        self.ui_ms.push(ui_prep_ms);
        self.dirty_ms.push(s_dirty.raster_ms);
        self.all_ms.push(s_all.raster_ms);
        self.frames += 1;
        Ok(())
    }

    fn finish(mut self, name: &str, check_text_rect: bool, failures: &mut Vec<String>) -> ScenarioReport {
        let (fb_w, fb_h) = self.cur_size;
        let sw_rgba = bgra_to_rgba_premul(&self.fb_dirty);
        let full = [PxRect {
            x0: 0,
            y0: 0,
            x1: fb_w,
            y1: fb_h,
        }];
        let full_err = region_error_rgba(&self.last_glow_rgba, &sw_rgba, fb_w, fb_h, &full);
        let text_err = check_text_rect.then(|| {
            let r = [logical_to_px_rect(
                120.0, 208.0, 168.0, 176.0, self.ppp, fb_w, fb_h,
            )];
            region_error_rgba(&self.last_glow_rgba, &sw_rgba, fb_w, fb_h, &r)
        });
        let uk_rect = logical_to_px_rect(20.0, 160.0, 380.0, 60.0, self.ppp, fb_w, fb_h);
        let mut ukrainian_ink_pixels = 0usize;
        for y in uk_rect.y0..uk_rect.y1 {
            for x in uk_rect.x0..uk_rect.x1 {
                if sw_rgba[(y * fb_w + x) * 4 + 3] > 200 {
                    ukrainian_ink_pixels += 1;
                }
            }
        }
        let glow_last_text_rmse = text_err.as_ref().map(|e| e.rmse);
        let mut passed = self.stale_frames == 0 && self.dirty_max <= 1 && self.all_max <= 1;
        if let Some(tr) = glow_last_text_rmse
            && tr >= 1.0
        {
            passed = false;
            failures.push(format!("scenario {name}: text RMSE {tr:.4} >= 1.0"));
        }
        if ukrainian_ink_pixels == 0 {
            passed = false;
            failures.push(format!("scenario {name}: zero Ukrainian ink pixels"));
        }
        if self.stale_frames > 0 {
            failures.push(format!(
                "scenario {name}: {} stale-pixel frames (dirty_max={}, all_max={})",
                self.stale_frames, self.dirty_max, self.all_max
            ));
        }

        self.glow_painter.destroy();
        ScenarioReport {
            name: name.to_owned(),
            width_logical: fb_w as f32 / self.ppp,
            height_logical: fb_h as f32 / self.ppp,
            frames: self.frames,
            dirty_vs_scalar_max_diff: self.dirty_max,
            all_vs_scalar_max_diff: self.all_max,
            stale_pixel_frames: self.stale_frames,
            glow_last_full_rmse: full_err.rmse,
            glow_last_text_rmse,
            ukrainian_ink_pixels,
            p95_ui_prep_ms: percentile_p95(&mut self.ui_ms),
            p95_simd_dirty_raster_ms: percentile_p95(&mut self.dirty_ms),
            p95_simd_all_raster_ms: percentile_p95(&mut self.all_ms),
            passed,
        }
    }
}

fn run_interactive_suite(
    gl: &Arc<glow::Context>,
    dithering: bool,
    failures: &mut Vec<String>,
) -> Result<Vec<ScenarioReport>, String> {
    let mut reports = Vec::new();
    let mip_opts = TextureOptions {
        magnification: TextureFilter::Linear,
        minification: TextureFilter::Linear,
        wrap_mode: TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(TextureFilter::Linear),
    };

    for (w, h) in [(500.0_f32, 840.0_f32), (420.0_f32, 840.0_f32)] {
        let tag = format!("{}x{}", w as u32, h as u32);

        // 1. Hover over game card + chart bar then off.
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, w, h, 1.0)?;
        for step in 0..6 {
            let x = 70.0 + step as f32 * 4.0;
            r.step(w, h, 0.03, vec![Event::PointerMoved(Pos2::new(x, 232.0))], None)?;
        }
        for step in 0..6 {
            let x = 140.0 + step as f32 * 24.0;
            r.step(w, h, 0.03, vec![Event::PointerMoved(Pos2::new(x, 690.0))], None)?;
        }
        for _ in 0..4 {
            r.step(w, h, 0.03, vec![Event::PointerMoved(Pos2::new(10.0, 10.0))], None)?;
        }
        reports.push(r.finish(&format!("hover_{tag}"), false, failures));

        // 2. Scrolling down and back up.
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, w, h, 1.0)?;
        for _ in 0..3 {
            r.step(
                w,
                h,
                0.03,
                vec![
                    Event::PointerMoved(Pos2::new(210.0, 450.0)),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -120.0),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Wheel,
                        modifiers: Modifiers::NONE,
                    },
                ],
                None,
            )?;
        }
        for _ in 0..3 {
            r.step(
                w,
                h,
                0.03,
                vec![
                    Event::PointerMoved(Pos2::new(210.0, 450.0)),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, 120.0),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Wheel,
                        modifiers: Modifiers::NONE,
                    },
                ],
                None,
            )?;
        }
        reports.push(r.finish(&format!("scroll_{tag}"), false, failures));

        // 3. Chart animation (24 frames sweep + heatmap toggle).
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, w, h, 1.0)?;
        for step in 0..24 {
            if step == 12 {
                r.state.playtime_heatmap_mode = !r.state.playtime_heatmap_mode;
            }
            let x = 48.0 + (step as f32 / 23.0) * (w - 96.0);
            r.step(
                w,
                h,
                1.0 / 60.0,
                vec![Event::PointerMoved(Pos2::new(x, h - 145.0))],
                None,
            )?;
        }
        reports.push(r.finish(&format!("chart_anim_{tag}"), false, failures));
    }

    // 4. Ukrainian text explicit check at 500x840.
    {
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, 500.0, 840.0, 1.0)?;
        r.step(500.0, 840.0, 0.5, Vec::new(), None)?;
        reports.push(r.finish("ukrainian_text_500x840", true, failures));
    }

    // 5. Settings mutations on live SwPainter (no manual cache reset).
    {
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, 500.0, 840.0, 1.0)?;
        r.state.config.widget_style = WidgetStyle::FrostedPanel;
        r.step(500.0, 840.0, 0.05, Vec::new(), None)?;
        r.state.config.glass_transparency_percent = 28;
        r.step(500.0, 840.0, 0.05, Vec::new(), None)?;
        r.state.config.language = steam_pulse::config::Language::English;
        r.step(500.0, 840.0, 0.05, Vec::new(), None)?;
        r.state.config.widget_height_mode = steam_pulse::config::WidgetHeightMode::Compact;
        r.step(500.0, 840.0, 0.05, Vec::new(), None)?;
        r.state.config.widget_style = WidgetStyle::AppleFloating;
        r.state.config.glass_transparency_percent = 8;
        r.state.config.language = steam_pulse::config::Language::Ukrainian;
        r.state.config.widget_height_mode = steam_pulse::config::WidgetHeightMode::Standard;
        r.step(500.0, 840.0, 0.05, Vec::new(), None)?;
        reports.push(r.finish("settings_changes", false, failures));
    }

    // 6. Resizing 420x840 -> 500x840 -> 420x700 -> 500x840 without resetting caches.
    {
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, 420.0, 840.0, 1.0)?;
        for (rw, rh) in [(500.0, 840.0), (420.0, 700.0), (500.0, 840.0)] {
            r.step(rw, rh, 0.05, Vec::new(), None)?;
        }
        reports.push(r.finish("resize_live", false, failures));
    }

    // 7. Tray restore + timestamp jump + fixture texture update.
    {
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, 500.0, 840.0, 1.0)?;
        let cover_id = r
            .state
            .textures
            .iter()
            .find_map(|(k, h)| matches!(k, AssetKey::GameCover(_)).then_some(h.id()))
            .expect("cover texture");
        r.state.now_utc = r.state.now_utc.saturating_add(5);
        let patch = ColorImage::new(
            [144, 144],
            vec![Color32::from_rgba_premultiplied(30, 180, 220, 255); 144 * 144],
        );
        let mut d = TexturesDelta::default();
        d.push(cover_id, ImageDelta::full(patch, mip_opts));
        r.step(500.0, 840.0, 5.0, Vec::new(), Some(d))?;
        reports.push(r.finish("tray_restore_and_time_jump", false, failures));
    }

    // 8. Texture partial update + full replacement on warm SwPainter.
    {
        let mut r = ScenarioRunner::new(Arc::clone(gl), dithering, 500.0, 840.0, 1.0)?;
        let cover_id = r
            .state
            .textures
            .iter()
            .find_map(|(k, h)| matches!(k, AssetKey::GameCover(_)).then_some(h.id()))
            .expect("cover texture");
        let partial = ColorImage::new(
            [72, 72],
            vec![Color32::from_rgba_premultiplied(240, 90, 40, 255); 72 * 72],
        );
        let mut d1 = TexturesDelta::default();
        d1.push(cover_id, ImageDelta::partial([16, 16], partial, mip_opts));
        r.step(500.0, 840.0, 0.05, Vec::new(), Some(d1))?;

        let full = ColorImage::new(
            [144, 144],
            vec![Color32::from_rgba_premultiplied(80, 220, 110, 255); 144 * 144],
        );
        let mut d2 = TexturesDelta::default();
        d2.push(cover_id, ImageDelta::full(full, mip_opts));
        r.step(500.0, 840.0, 0.05, Vec::new(), Some(d2))?;
        reports.push(r.finish("texture_update_and_replace", false, failures));
    }

    Ok(reports)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dithering = true;
    let mut dump_dir: Option<PathBuf> = None;
    let mut json_out: Option<PathBuf> = None;

    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut next = || {
            it.next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--no-dither" => dithering = false,
            "--dump-dir" => dump_dir = Some(PathBuf::from(next()?)),
            "--json-out" => json_out = Some(PathBuf::from(next()?)),
            other => return Err(format!("unknown flag: {other}").into()),
        }
    }

    if let Some(dir) = &dump_dir {
        fs::create_dir_all(dir)?;
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("steam-pulse glow parity")
            .with_inner_size([128.0, 128.0])
            .with_decorations(false)
            .with_transparent(false)
            .with_visible(false),
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        system_font_fallback: false,
        ..Default::default()
    };

    let outcome: std::sync::Arc<std::sync::Mutex<Option<Result<FullReport, String>>>> =
        Arc::new(std::sync::Mutex::new(None));
    let outcome_ref = Arc::clone(&outcome);

    let run_res = eframe::run_native(
        "steam-pulse glow parity",
        options,
        Box::new(move |cc| {
            let Some(gl) = cc.gl.clone() else {
                let _ = outcome_ref
                    .lock()
                    .unwrap()
                    .replace(Err("eframe did not provide glow::Context".to_owned()));
                return Ok(Box::new(CloseNowApp));
            };
            // SAFETY: GL context is current inside `app_creator`.
            let (gl_vendor, gl_renderer, gl_version) = unsafe {
                (
                    gl.get_parameter_string(glow::VENDOR),
                    gl.get_parameter_string(glow::RENDERER),
                    gl.get_parameter_string(glow::VERSION),
                )
            };

            let mut failures = Vec::new();
            let res = (|| -> Result<FullReport, String> {
                let static_rows =
                    check_static_suite(&gl, dithering, dump_dir.as_deref(), &mut failures)?;
                let interactive_scenarios =
                    run_interactive_suite(&gl, dithering, &mut failures)?;
                // SAFETY: restore default framebuffer before returning to eframe.
                unsafe {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                }
                let all_gates_passed = failures.is_empty();
                Ok(FullReport {
                    gl_vendor,
                    gl_renderer,
                    gl_version,
                    dithering,
                    static_rows,
                    interactive_scenarios,
                    all_gates_passed,
                    failures,
                })
            })();
            *outcome_ref.lock().unwrap() = Some(res);
            Ok(Box::new(CloseNowApp))
        }),
    );

    if let Err(err) = run_res {
        return Err(format!("eframe failed to run: {err}").into());
    }

    let report = outcome
        .lock()
        .unwrap()
        .take()
        .ok_or("parity callback did not run")??;
    let json = serde_json::to_string_pretty(&report)?;
    if let Some(path) = json_out {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, &json)?;
    }
    println!("{json}");

    if !report.all_gates_passed {
        return Err(format!(
            "GLOW PARITY GATES FAILED:\n- {}",
            report.failures.join("\n- ")
        )
        .into());
    }
    Ok(())
}
