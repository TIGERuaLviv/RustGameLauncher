//! Isolated zero-GPU software-2D backend prototype for `egui` / `epaint` (Track B experiment).
//!
//! Renders `steam_pulse::ui::render_root_ui` (with optional 19 HiDPI avatar/cover/banner fixtures,
//! Ukrainian glyphs, transparency, rounded glass cards, rings, and chart) into a 32-bit BGRA
//! framebuffer with zero OpenGL/D3D11/DXGI/Vulkan initialization and zero new crate dependencies.
//!
//! Supports five toggleable rasterizer modes:
//! - `scalar`: exact `f32` reference rasterizer (parity ground truth)
//! - `simd`: fast-path solid triangles, axis-aligned textured quads, incremental edges, SSE2 blend
//! - `simd_dirty`: `simd` + primitive hashing and dirty-rect partial re-rasterization
//! - `simd_static`: `simd` + cached static prefix BGRA layer
//! - `simd_all`: `simd` + dirty rects + static prefix cache
//!
//! On Windows, presents via `CreateDIBSection` + `UpdateLayeredWindow(..., ULW_ALPHA)` with
//! symmetric post-present (`UpdateLayeredWindow` + `GdiFlush` + `DwmFlush`) restore timing.

#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/sw2d.rs"]
mod sw2d;

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::time::Instant;

use egui::{Event, Pos2, Vec2};
use serde::Serialize;

use sw2d::{
    FrameTimings, Mode, RasterStats, SwPainter, TextureMemoryStats, Variant, build_state,
    diff_framebuffers, percentile_p95, render_one_frame, render_one_frame_at, save_bgra_png,
};

struct CountingAlloc;

static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static PEAK_BYTES: AtomicU64 = AtomicU64::new(0);

fn add_live(n: usize) {
    let live = LIVE_BYTES.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
    let mut peak = PEAK_BYTES.load(Ordering::Relaxed);
    while live > peak {
        match PEAK_BYTES.compare_exchange_weak(peak, live, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(cur) => peak = cur,
        }
    }
}

fn sub_live(n: usize) {
    LIVE_BYTES.fetch_sub(n as u64, Ordering::Relaxed);
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

// SAFETY: Delegates directly to `std::alloc::System` while maintaining relaxed byte counters.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            add_live(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        sub_live(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            if new_size >= layout.size() {
                add_live(new_size - layout.size());
            } else {
                sub_live(layout.size() - new_size);
            }
        }
        out
    }
}

fn animation_events(step: usize, width: f32, height: f32) -> Vec<Event> {
    let phase = step % 40;
    if phase < 12 {
        // Sweep pointer over game cards and achievements rings.
        let t = phase as f32 / 11.0;
        let x = 70.0 + t * (width - 140.0).max(1.0);
        let y = 232.0 + (phase % 3) as f32 * 56.0;
        vec![Event::PointerMoved(Pos2::new(x, y))]
    } else if phase < 28 {
        // Sweep pointer across playtime chart bars near the bottom.
        let t = (phase - 12) as f32 / 15.0;
        let x = 44.0 + t * (width - 88.0).max(1.0);
        let y = (height - 150.0).max(320.0);
        vec![Event::PointerMoved(Pos2::new(x, y))]
    } else if phase < 34 {
        // Scroll down then back up.
        let delta_y = if phase < 31 { -96.0 } else { 96.0 };
        vec![
            Event::PointerMoved(Pos2::new(width * 0.5, height * 0.5)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, delta_y),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    } else {
        vec![Event::PointerMoved(Pos2::new(10.0, 10.0))]
    }
}

#[derive(Serialize)]
struct ParityRow {
    width_logical: f32,
    height_logical: f32,
    ppp: f32,
    mode: String,
    fb_px: [usize; 2],
    textures_count: usize,
    texture_memory: TextureMemoryStats,
    cold_ui_prep_ms: f64,
    cold_raster_ms: f64,
    cold_total_ms: f64,
    static_ui_prep_ms: f64,
    static_raster_ms: f64,
    static_total_ms: f64,
    dynamic_1hz_ui_prep_ms: f64,
    dynamic_1hz_raster_ms: f64,
    dynamic_1hz_total_ms: f64,
    anim_frames: usize,
    anim_p95_ui_prep_ms: f64,
    anim_p95_raster_ms: f64,
    anim_p95_total_ms: f64,
    dynamic_dirty_rects: usize,
    dynamic_dirty_pct: f64,
    static_cache_hit_on_dyn: bool,
    cold_max_diff: u8,
    cold_rmse: f64,
    static_max_diff: u8,
    dynamic_max_diff: u8,
    dynamic_rmse: f64,
    nonzero_pixels: usize,
    corner_alpha_zero: bool,
    font_atlas_px: Option<[usize; 2]>,
    rust_live_bytes: u64,
    rust_peak_bytes: u64,
}

fn run_parity_check(
    anim_frames: usize,
    dump_png: Option<&PathBuf>,
    json_out: Option<&PathBuf>,
) -> Result<(), String> {
    if let Some(dir) = dump_png {
        fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    }

    let modes = [
        Mode::Scalar,
        Mode::Simd,
        Mode::SimdDirty,
        Mode::SimdStatic,
        Mode::SimdAll,
    ];
    let sizes = [(420.0_f32, 840.0_f32), (500.0_f32, 840.0_f32)];
    let mut rows = Vec::new();

    for (width, height) in sizes {
        let logical = Vec2::new(width, height);
        for ppp in [1.0_f32, 1.25, 1.5] {
            let fb_w = (width * ppp).round() as usize;
            let fb_h = (height * ppp).round() as usize;

            let (ref_cold, ref_static, ref_dyn, ref_tex_count, ref_atlas, ref_tex_mem) = {
                let ctx = egui::Context::default();
                let (mut state, installed) = build_state(&ctx, Variant::FullDemo, true);
                assert_eq!(installed, 19, "expected exact 19 demo texture fixtures");
                let mut painter = SwPainter::default();
                let mut fb = vec![0u8; fb_w * fb_h * 4];
                let _ = render_one_frame_at(
                    Mode::Scalar,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(0.0),
                    Vec::new(),
                );
                let _ = render_one_frame_at(
                    Mode::Scalar,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(1.0),
                    Vec::new(),
                );
                let _ = render_one_frame_at(
                    Mode::Scalar,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(2.0),
                    Vec::new(),
                );
                let cold = fb.clone();
                let _ = render_one_frame_at(
                    Mode::Scalar,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(2.0),
                    Vec::new(),
                );
                let static_fb = fb.clone();
                if let Some(s) = &mut state {
                    s.now_utc = s.now_utc.saturating_add(1);
                }
                let _ = render_one_frame_at(
                    Mode::Scalar,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(3.0),
                    Vec::new(),
                );
                let dyn_fb = fb;
                let (atlas, _) = painter.font_atlas_info();
                let tex_mem = painter.texture_memory_stats();
                (
                    cold,
                    static_fb,
                    dyn_fb,
                    painter.textures.len(),
                    atlas,
                    tex_mem,
                )
            };

            let corners_zero = ref_cold[3] == 0
                && ref_cold[(fb_w - 1) * 4 + 3] == 0
                && ref_cold[((fb_h - 1) * fb_w) * 4 + 3] == 0
                && ref_cold[(fb_h * fb_w - 1) * 4 + 3] == 0;
            if !corners_zero {
                return Err(format!(
                    "outer corner not transparent at {width}x{height} ppp={ppp}"
                ));
            }
            if let Some(dir) = dump_png {
                let tag = (ppp * 100.0).round() as u32;
                save_bgra_png(
                    &dir.join(format!("scalar_{}x{}_{tag}.png", width as u32, height as u32)),
                    &ref_cold,
                    fb_w,
                    fb_h,
                )?;
            }

            for mode in modes {
                let ctx = egui::Context::default();
                let (mut state, _) = build_state(&ctx, Variant::FullDemo, true);
                let mut painter = SwPainter::default();
                let mut fb = vec![0u8; fb_w * fb_h * 4];
                let _ = render_one_frame_at(
                    mode,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(0.0),
                    Vec::new(),
                );
                let _ = render_one_frame_at(
                    mode,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(1.0),
                    Vec::new(),
                );
                painter.reset_frame_caches();
                let (cold_stats, cold_t) = render_one_frame_at(
                    mode,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(2.0),
                    Vec::new(),
                );
                let (cold_max_diff, cold_rmse, _, cold_worst) =
                    diff_framebuffers(&ref_cold, &fb, fb_w);

                let (_, static_t) = render_one_frame_at(
                    mode,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(2.0),
                    Vec::new(),
                );
                let (static_max_diff, _, _, static_worst) =
                    diff_framebuffers(&ref_static, &fb, fb_w);

                if let Some(s) = &mut state {
                    s.now_utc = s.now_utc.saturating_add(1);
                }
                let (dyn_stats, dyn_t) = render_one_frame_at(
                    mode,
                    &ctx,
                    &mut painter,
                    &mut state,
                    &mut fb,
                    logical,
                    ppp,
                    Some(3.0),
                    Vec::new(),
                );
                let (dyn_max_diff, dyn_rmse, _, dyn_worst) =
                    diff_framebuffers(&ref_dyn, &fb, fb_w);

                // Dedicated animation phase timing (hover sweeps + scrolling) without inflating scalar cost on 150%.
                let mut anim_ui = Vec::with_capacity(anim_frames);
                let mut anim_raster = Vec::with_capacity(anim_frames);
                let mut anim_total = Vec::with_capacity(anim_frames);
                let anim_count = if mode == Mode::Scalar {
                    anim_frames.min(6)
                } else {
                    anim_frames
                };
                for step in 0..anim_count {
                    let ev = animation_events(step, width, height);
                    let t_s = 3.0 + (step + 1) as f64 * (1.0 / 60.0);
                    let (_, t) = render_one_frame_at(
                        mode,
                        &ctx,
                        &mut painter,
                        &mut state,
                        &mut fb,
                        logical,
                        ppp,
                        Some(t_s),
                        ev,
                    );
                    anim_ui.push(t.ui_prep_ms);
                    anim_raster.push(t.raster_ms);
                    anim_total.push(t.total_ms);
                }

                if mode == Mode::SimdAll
                    && let Some(dir) = dump_png
                {
                    let tag = (ppp * 100.0).round() as u32;
                    save_bgra_png(
                        &dir.join(format!("simd_all_{}x{}_{tag}.png", width as u32, height as u32)),
                        &fb,
                        fb_w,
                        fb_h,
                    )?;
                }

                if cold_max_diff > 1 || static_max_diff > 1 || dyn_max_diff > 1 {
                    return Err(format!(
                        "PARITY FAIL {width}x{height} mode={} ppp={ppp}: max_diff cold={cold_max_diff} (worst={cold_worst:?}) static={static_max_diff} (worst={static_worst:?}) dyn={dyn_max_diff} (worst={dyn_worst:?})",
                        mode.as_str()
                    ));
                }
                if cold_rmse > 0.25 || dyn_rmse > 0.25 {
                    return Err(format!(
                        "RMSE FAIL {width}x{height} mode={} ppp={ppp}: cold_rmse={cold_rmse:.4} dyn_rmse={dyn_rmse:.4}",
                        mode.as_str()
                    ));
                }
                if cold_stats.nonzero_pixels == 0 {
                    return Err(format!("zero pixels rendered for {}", mode.as_str()));
                }

                rows.push(ParityRow {
                    width_logical: width,
                    height_logical: height,
                    ppp,
                    mode: mode.as_str().to_owned(),
                    fb_px: [fb_w, fb_h],
                    textures_count: ref_tex_count,
                    texture_memory: ref_tex_mem,
                    cold_ui_prep_ms: cold_t.ui_prep_ms,
                    cold_raster_ms: cold_t.raster_ms,
                    cold_total_ms: cold_t.total_ms,
                    static_ui_prep_ms: static_t.ui_prep_ms,
                    static_raster_ms: static_t.raster_ms,
                    static_total_ms: static_t.total_ms,
                    dynamic_1hz_ui_prep_ms: dyn_t.ui_prep_ms,
                    dynamic_1hz_raster_ms: dyn_t.raster_ms,
                    dynamic_1hz_total_ms: dyn_t.total_ms,
                    anim_frames: anim_count,
                    anim_p95_ui_prep_ms: percentile_p95(&mut anim_ui),
                    anim_p95_raster_ms: percentile_p95(&mut anim_raster),
                    anim_p95_total_ms: percentile_p95(&mut anim_total),
                    dynamic_dirty_rects: dyn_stats.dirty_rects,
                    dynamic_dirty_pct: dyn_stats.dirty_area_pct,
                    static_cache_hit_on_dyn: dyn_stats.static_cache_hit,
                    cold_max_diff,
                    cold_rmse,
                    static_max_diff,
                    dynamic_max_diff: dyn_max_diff,
                    dynamic_rmse: dyn_rmse,
                    nonzero_pixels: cold_stats.nonzero_pixels,
                    corner_alpha_zero: corners_zero,
                    font_atlas_px: ref_atlas,
                    rust_live_bytes: LIVE_BYTES.load(Ordering::Relaxed),
                    rust_peak_bytes: PEAK_BYTES.load(Ordering::Relaxed),
                });
            }
        }
    }

    let json = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
    if let Some(path) = json_out {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, &json);
    }
    println!("{json}");
    Ok(())
}

#[derive(Serialize)]
struct HeadlessCase {
    variant: String,
    mode: String,
    with_textures: bool,
    pixels_per_point: f32,
    fb_px: [usize; 2],
    fb_bytes: usize,
    texture_memory: TextureMemoryStats,
    stats: RasterStats,
    timings: FrameTimings,
    rust_live_bytes: u64,
    rust_peak_bytes: u64,
}

fn run_headless_check(
    mode: Mode,
    with_textures: bool,
    width: f32,
    height: f32,
    json_out: Option<&PathBuf>,
) -> Result<(), String> {
    let mut cases = Vec::new();
    for variant in [Variant::Minimal, Variant::CompactDemo, Variant::FullDemo] {
        for ppp in [1.0_f32, 1.5] {
            let ctx = egui::Context::default();
            let (mut state, _) = build_state(&ctx, variant, with_textures);
            let mut painter = SwPainter::default();
            let logical = Vec2::new(width, height);
            let fb_w = (width * ppp).round() as usize;
            let fb_h = (height * ppp).round() as usize;
            let mut fb = vec![0u8; fb_w * fb_h * 4];
            let mut stats = RasterStats::default();
            let mut timings = FrameTimings::default();
            for _ in 0..3 {
                let (s, t) =
                    render_one_frame(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp);
                stats = s;
                timings = t;
            }
            if stats.nonzero_pixels == 0 {
                return Err(format!(
                    "headless raster produced zero pixels for {} @ ppp={ppp}",
                    variant.as_str()
                ));
            }
            let texture_memory = painter.texture_memory_stats();
            cases.push(HeadlessCase {
                variant: variant.as_str().to_owned(),
                mode: mode.as_str().to_owned(),
                with_textures,
                pixels_per_point: ppp,
                fb_px: [fb_w, fb_h],
                fb_bytes: fb.len(),
                texture_memory,
                stats,
                timings,
                rust_live_bytes: LIVE_BYTES.load(Ordering::Relaxed),
                rust_peak_bytes: PEAK_BYTES.load(Ordering::Relaxed),
            });
        }
    }
    let json = serde_json::to_string_pretty(&cases).map_err(|e| e.to_string())?;
    if let Some(path) = json_out {
        let _ = fs::write(path, &json);
    }
    println!("{json}");
    Ok(())
}

#[cfg(windows)]
mod win_live {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::time::Duration;
    use steam_pulse::ui::UiState;
    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmFlush;
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush,
        GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleA, GetModuleHandleW, GetProcAddress,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, IDC_ARROW, IsWindowVisible, LoadCursorW,
        MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE,
        SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WM_CLOSE,
        WM_DESTROY, WM_QUIT, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    #[derive(Serialize)]
    struct Sample {
        elapsed_ms: u64,
        phase: String,
        private_ws_bytes: Option<usize>,
        total_ws_bytes: Option<usize>,
        commit_bytes: Option<usize>,
        rust_live_bytes: u64,
        rust_peak_bytes: u64,
        font_atlas_px: Option<[usize; 2]>,
        textures_count: usize,
        mip_extra_bytes: usize,
        ui_prep_ms: f64,
        raster_ms: f64,
        present_ms: f64,
        total_ms: f64,
        dirty_rects: usize,
    }

    #[derive(Serialize)]
    struct RestoreEvent {
        cycle: u32,
        visible_confirmed: bool,
        restore_ui_ms: f64,
        restore_raster_ms: f64,
        restore_post_ulw_ms: f64,
        restore_post_present_ms: f64,
    }

    #[derive(Serialize)]
    struct Report {
        variant: String,
        mode: String,
        with_textures: bool,
        installed_fixture_textures: usize,
        texture_memory: TextureMemoryStats,
        width_logical: f32,
        height_logical: f32,
        pixels_per_point: f32,
        fb_px: [usize; 2],
        target_hz: f64,
        total_frames: u64,
        steady_frames: u64,
        steady_first_frame_ms: Option<u64>,
        steady_last_frame_ms: Option<u64>,
        measured_steady_hz: Option<f64>,
        cold_timings: FrameTimings,
        median_steady_ui_prep_ms: Option<f64>,
        median_steady_raster_ms: Option<f64>,
        median_steady_present_ms: Option<f64>,
        median_steady_total_ms: Option<f64>,
        anim_frames: usize,
        anim_p95_ui_prep_ms: f64,
        anim_p95_raster_ms: f64,
        anim_p95_present_ms: f64,
        anim_p95_total_ms: f64,
        median_private_ws_mib: Option<f64>,
        median_total_ws_mib: Option<f64>,
        median_commit_mib: Option<f64>,
        peak_rust_alloc_mib: f64,
        final_rust_live_mib: f64,
        tray_restore_events: Vec<RestoreEvent>,
        tray_restore_ui_latencies_ms: Vec<f64>,
        tray_restore_post_present_ms: Vec<f64>,
        samples: Vec<Sample>,
    }

    fn query_os_memory() -> (Option<usize>, Option<usize>, Option<usize>) {
        let ex2_size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: ex2_size,
            ..Default::default()
        };
        // SAFETY: pseudo-handle is valid and `cb == ex2_size`.
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex2).cast(), ex2_size) }
            != 0
            && ex2.PrivateWorkingSetSize > 0
        {
            return (
                Some(ex2.PrivateWorkingSetSize),
                Some(ex2.WorkingSetSize),
                Some(ex2.PrivateUsage),
            );
        }
        let ex_size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let mut ex = PROCESS_MEMORY_COUNTERS_EX {
            cb: ex_size,
            ..Default::default()
        };
        // SAFETY: pseudo-handle is valid and `cb == ex_size`.
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex).cast(), ex_size) }
            != 0
        {
            return (None, Some(ex.WorkingSetSize), Some(ex.PrivateUsage));
        }
        (None, None, None)
    }

    fn median_mib(vals: impl Iterator<Item = usize>) -> Option<f64> {
        let mut v: Vec<usize> = vals.collect();
        if v.is_empty() {
            return None;
        }
        v.sort_unstable();
        let mid = v.len() / 2;
        let bytes = if v.len().is_multiple_of(2) {
            (v[mid - 1] + v[mid]) as f64 / 2.0
        } else {
            v[mid] as f64
        };
        Some(bytes / 1_048_576.0)
    }

    fn median_f64(mut v: Vec<f64>) -> Option<f64> {
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let mid = v.len() / 2;
        if v.len().is_multiple_of(2) {
            Some((v[mid - 1] + v[mid]) * 0.5)
        } else {
            Some(v[mid])
        }
    }

    fn window_dpi(hwnd: HWND) -> u32 {
        type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
        // SAFETY: user32.dll is loaded in every GUI process.
        unsafe {
            let user32 = GetModuleHandleA(c"user32.dll".as_ptr().cast::<u8>());
            if !user32.is_null() {
                let proc = GetProcAddress(user32, c"GetDpiForWindow".as_ptr().cast::<u8>());
                if let Some(f) = proc {
                    let func: GetDpiForWindowFn = std::mem::transmute(f);
                    let dpi = func(hwnd);
                    if dpi > 0 {
                        return dpi;
                    }
                }
            }
            let dc = GetDC(hwnd);
            let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
            ReleaseDC(hwnd, dc);
            if dpi > 0 { dpi as u32 } else { 96 }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLOSE | WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run(
        variant: Variant,
        mode: Mode,
        with_textures: bool,
        width: f32,
        height: f32,
        target_hz: f64,
        warmup_secs: u64,
        duration_secs: u64,
        sample_ms: u64,
        tray_cycles: u32,
        anim_frames: usize,
        json_out: Option<&PathBuf>,
    ) -> Result<(), String> {
        let class_name: Vec<u16> = "SteamPulseSw2dProto\0".encode_utf16().collect();
        let title: Vec<u16> = "Steam Pulse SW2D\0".encode_utf16().collect();
        // SAFETY: Win32 window registration and layered DIB creation strictly within this thread.
        let (hwnd, screen_dc, mem_dc, dib, prev_obj, fb_ptr, fb_w, fb_h, ppp) = unsafe {
            let hinst = GetModuleHandleW(null());
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class_name.as_ptr(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                80,
                80,
                width.round() as i32,
                height.round() as i32,
                null_mut(),
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                return Err("CreateWindowExW failed".to_owned());
            }
            let dpi = window_dpi(hwnd);
            let ppp = dpi as f32 / 96.0;
            let fb_w = (width * ppp).round() as usize;
            let fb_h = (height * ppp).round() as usize;

            let screen_dc = GetDC(null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let mut bits: *mut c_void = null_mut();
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: fb_w as i32,
                    biHeight: -(fb_h as i32), // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dib = CreateDIBSection(mem_dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return Err("CreateDIBSection failed".to_owned());
            }
            let prev_obj = SelectObject(mem_dc, dib);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            (
                hwnd,
                screen_dc,
                mem_dc,
                dib,
                prev_obj,
                bits.cast::<u8>(),
                fb_w,
                fb_h,
                ppp,
            )
        };

        let ctx = egui::Context::default();
        let (mut state, installed_fixture_textures) = build_state(&ctx, variant, with_textures);
        let mut painter = SwPainter::default();
        let logical = Vec2::new(width, height);
        let present = |ctx: &egui::Context,
                       painter: &mut SwPainter,
                       state: &mut Option<UiState>,
                       events: Vec<Event>|
         -> (RasterStats, FrameTimings) {
            // SAFETY: `fb_ptr` points to a live `fb_w * fb_h * 4` byte DIB section.
            let fb = unsafe { std::slice::from_raw_parts_mut(fb_ptr, fb_w * fb_h * 4) };
            let (stats, mut timings) =
                render_one_frame_at(mode, ctx, painter, state, fb, logical, ppp, None, events);
            let pres_t0 = Instant::now();
            let dst = POINT { x: 80, y: 80 };
            let src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: fb_w as i32,
                cy: fb_h as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            // SAFETY: handles are valid and live for the duration of the loop.
            unsafe {
                UpdateLayeredWindow(
                    hwnd,
                    screen_dc,
                    &dst,
                    &size,
                    mem_dc,
                    &src,
                    0 as COLORREF,
                    &blend,
                    ULW_ALPHA,
                );
                let _ = GdiFlush();
            }
            timings.present_ms = pres_t0.elapsed().as_secs_f64() * 1000.0;
            timings.total_ms = timings.ui_prep_ms + timings.raster_ms + timings.present_ms;
            (stats, timings)
        };

        let frame_interval = Duration::from_secs_f64(1.0 / target_hz);
        let started = Instant::now();
        let mut next_frame = started + frame_interval;
        let mut last_sample = started - Duration::from_secs(10);
        let mut samples = Vec::new();
        let (mut last_stats, cold_timings) = present(&ctx, &mut painter, &mut state, Vec::new());
        let mut last_timings = cold_timings;
        let mut total_frames = 1u64;
        let mut steady_frames = 0u64;
        let mut steady_first_frame_ms = None;
        let mut steady_last_frame_ms = None;
        let mut steady_ui_vals = Vec::new();
        let mut steady_raster_vals = Vec::new();
        let mut steady_present_vals = Vec::new();
        let mut steady_total_vals = Vec::new();
        let mut msg = MSG::default();

        while started.elapsed() < Duration::from_secs(duration_secs) {
            // SAFETY: Standard non-blocking Win32 message pump.
            unsafe {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let now = Instant::now();
            if now >= next_frame {
                let elapsed = started.elapsed();
                let in_steady = elapsed >= Duration::from_secs(warmup_secs);
                if in_steady {
                    let ms = elapsed.as_millis() as u64;
                    steady_frames += 1;
                    if steady_first_frame_ms.is_none() {
                        steady_first_frame_ms = Some(ms);
                    }
                    steady_last_frame_ms = Some(ms);
                    if let Some(s) = &mut state {
                        s.now_utc = s.now_utc.saturating_add(1);
                    }
                }
                let (s, t) = present(&ctx, &mut painter, &mut state, Vec::new());
                last_stats = s;
                last_timings = t;
                if in_steady {
                    steady_ui_vals.push(t.ui_prep_ms);
                    steady_raster_vals.push(t.raster_ms);
                    steady_present_vals.push(t.present_ms);
                    steady_total_vals.push(t.total_ms);
                }
                total_frames += 1;
                while next_frame <= now {
                    next_frame += frame_interval;
                }
            }
            if last_sample.elapsed() >= Duration::from_millis(sample_ms) {
                let phase = if started.elapsed() < Duration::from_secs(warmup_secs) {
                    "warmup"
                } else {
                    "steady"
                };
                let (private_ws_bytes, total_ws_bytes, commit_bytes) = query_os_memory();
                let tex_mem = painter.texture_memory_stats();
                samples.push(Sample {
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase: phase.to_owned(),
                    private_ws_bytes,
                    total_ws_bytes,
                    commit_bytes,
                    rust_live_bytes: LIVE_BYTES.load(Ordering::Relaxed),
                    rust_peak_bytes: PEAK_BYTES.load(Ordering::Relaxed),
                    font_atlas_px: tex_mem.font_atlas_px,
                    textures_count: tex_mem.textures_count,
                    mip_extra_bytes: tex_mem.mip_extra_bytes,
                    ui_prep_ms: last_timings.ui_prep_ms,
                    raster_ms: last_timings.raster_ms,
                    present_ms: last_timings.present_ms,
                    total_ms: last_timings.total_ms,
                    dirty_rects: last_stats.dirty_rects,
                });
                last_sample = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        // Dedicated animation phase (after steady CPU/RAM sampling window).
        let mut anim_ui = Vec::with_capacity(anim_frames);
        let mut anim_raster = Vec::with_capacity(anim_frames);
        let mut anim_present = Vec::with_capacity(anim_frames);
        let mut anim_total = Vec::with_capacity(anim_frames);
        for step in 0..anim_frames {
            let ev = animation_events(step, width, height);
            let (_, t) = present(&ctx, &mut painter, &mut state, ev);
            anim_ui.push(t.ui_prep_ms);
            anim_raster.push(t.raster_ms);
            anim_present.push(t.present_ms);
            anim_total.push(t.total_ms);
        }

        let mut tray_restore_events = Vec::new();
        let mut tray_restore_ui_latencies_ms = Vec::new();
        let mut tray_restore_post_present_ms = Vec::new();
        for cycle in 0..tray_cycles {
            // SAFETY: `hwnd` is alive on this thread.
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            std::thread::sleep(Duration::from_millis(400));
            let t0 = Instant::now();
            let visible_confirmed = unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                IsWindowVisible(hwnd) != 0
            };
            let (_, t) = present(&ctx, &mut painter, &mut state, Vec::new());
            let post_ulw_ms = t0.elapsed().as_secs_f64() * 1000.0;
            unsafe {
                let _ = DwmFlush();
            }
            let post_present_ms = t0.elapsed().as_secs_f64() * 1000.0;
            tray_restore_ui_latencies_ms.push(t.ui_prep_ms);
            tray_restore_post_present_ms.push(post_present_ms);
            tray_restore_events.push(RestoreEvent {
                cycle: cycle + 1,
                visible_confirmed,
                restore_ui_ms: t.ui_prep_ms,
                restore_raster_ms: t.raster_ms,
                restore_post_ulw_ms: post_ulw_ms,
                restore_post_present_ms: post_present_ms,
            });
        }

        let texture_memory = painter.texture_memory_stats();

        // SAFETY: Clean up GDI handles owned exclusively by this function.
        unsafe {
            SelectObject(mem_dc, prev_obj);
            DeleteObject(dib);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
        }

        let steady: Vec<&Sample> = samples.iter().filter(|s| s.phase == "steady").collect();
        if steady_frames == 0 || steady.is_empty() {
            return Err("sw2d recorded zero steady frames or samples".to_owned());
        }
        let measured_steady_hz = match (steady_first_frame_ms, steady_last_frame_ms) {
            (Some(a), Some(b)) if steady_frames >= 2 && b > a => {
                Some((steady_frames - 1) as f64 / ((b - a) as f64 / 1000.0))
            }
            _ => None,
        };
        let report = Report {
            variant: variant.as_str().to_owned(),
            mode: mode.as_str().to_owned(),
            with_textures,
            installed_fixture_textures,
            texture_memory,
            width_logical: width,
            height_logical: height,
            pixels_per_point: ppp,
            fb_px: [fb_w, fb_h],
            target_hz,
            total_frames,
            steady_frames,
            steady_first_frame_ms,
            steady_last_frame_ms,
            measured_steady_hz,
            cold_timings,
            median_steady_ui_prep_ms: median_f64(steady_ui_vals),
            median_steady_raster_ms: median_f64(steady_raster_vals),
            median_steady_present_ms: median_f64(steady_present_vals),
            median_steady_total_ms: median_f64(steady_total_vals),
            anim_frames,
            anim_p95_ui_prep_ms: percentile_p95(&mut anim_ui),
            anim_p95_raster_ms: percentile_p95(&mut anim_raster),
            anim_p95_present_ms: percentile_p95(&mut anim_present),
            anim_p95_total_ms: percentile_p95(&mut anim_total),
            median_private_ws_mib: median_mib(steady.iter().filter_map(|s| s.private_ws_bytes)),
            median_total_ws_mib: median_mib(steady.iter().filter_map(|s| s.total_ws_bytes)),
            median_commit_mib: median_mib(steady.iter().filter_map(|s| s.commit_bytes)),
            peak_rust_alloc_mib: PEAK_BYTES.load(Ordering::Relaxed) as f64 / 1_048_576.0,
            final_rust_live_mib: LIVE_BYTES.load(Ordering::Relaxed) as f64 / 1_048_576.0,
            tray_restore_events,
            tray_restore_ui_latencies_ms,
            tray_restore_post_present_ms,
            samples,
        };
        let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        if let Some(path) = json_out {
            let _ = fs::write(path, &json);
        }
        println!("{json}");
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = false;
    let mut parity_check = false;
    let mut with_textures = false;
    let mut mode = Mode::SimdAll;
    let mut variant = Variant::FullDemo;
    let mut width = 420.0_f32;
    let mut height = 840.0_f32;
    let mut target_hz = 1.0_f64;
    let mut warmup_secs = 10_u64;
    let mut duration_secs = 25_u64;
    let mut sample_ms = 1000_u64;
    let mut tray_cycles = 0_u32;
    let mut anim_frames = 40_usize;
    let mut dump_png = None;
    let mut json_out = None;

    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut next = || {
            it.next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--headless-check" => headless = true,
            "--parity-check" => parity_check = true,
            "--with-textures" => with_textures = true,
            "--mode" => mode = Mode::parse(&next()?)?,
            "--variant" => variant = Variant::parse(&next()?)?,
            "--width" => width = next()?.parse()?,
            "--height" => height = next()?.parse()?,
            "--target-hz" => target_hz = next()?.parse()?,
            "--warmup-secs" => warmup_secs = next()?.parse()?,
            "--duration-secs" => duration_secs = next()?.parse()?,
            "--sample-ms" => sample_ms = next()?.parse()?,
            "--tray-cycles" => tray_cycles = next()?.parse()?,
            "--anim-frames" => anim_frames = next()?.parse()?,
            "--dump-png" => dump_png = Some(PathBuf::from(next()?)),
            "--json-out" => json_out = Some(PathBuf::from(next()?)),
            other => return Err(format!("unknown flag: {other}").into()),
        }
    }

    if !(target_hz.is_finite() && target_hz > 0.0) {
        return Err("--target-hz must be finite and > 0".into());
    }

    if parity_check {
        run_parity_check(anim_frames, dump_png.as_ref(), json_out.as_ref())?;
        return Ok(());
    }

    if headless {
        run_headless_check(mode, with_textures, width, height, json_out.as_ref())?;
        return Ok(());
    }

    #[cfg(windows)]
    {
        win_live::run(
            variant,
            mode,
            with_textures,
            width,
            height,
            target_hz,
            warmup_secs,
            duration_secs,
            sample_ms.max(100),
            tray_cycles,
            anim_frames,
            json_out.as_ref(),
        )?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (
            variant,
            target_hz,
            warmup_secs,
            duration_secs,
            sample_ms,
            tray_cycles,
            anim_frames,
        );
        Err("Live layered window mode requires Windows; pass --headless-check or --parity-check on Linux.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::sw2d::*;
    use egui::epaint::{ClippedPrimitive, ImageDelta, Mesh, Primitive};
    use egui::{Color32, ColorImage, Pos2, Rect, TextureFilter, TextureId, TextureOptions, TextureWrapMode, TexturesDelta};

    fn approx_rgba(actual: [f32; 4], expected: [f32; 4], eps: f32) {
        for i in 0..4 {
            assert!(
                (actual[i] - expected[i]).abs() <= eps,
                "channel {i}: actual={actual:?} expected={expected:?} (eps={eps})"
            );
        }
    }

    fn make_2x2_tex(opts: TextureOptions) -> SwTexture {
        let pixels = vec![
            Color32::from_rgba_premultiplied(255, 0, 0, 255),     // (0, 0) red
            Color32::from_rgba_premultiplied(0, 255, 0, 255),     // (1, 0) green
            Color32::from_rgba_premultiplied(0, 0, 255, 255),     // (0, 1) blue
            Color32::from_rgba_premultiplied(255, 255, 255, 255), // (1, 1) white
        ];
        SwTexture::from_base(2, 2, pixels, opts, 1)
    }

    #[test]
    fn sample_bilinear_exact_texel_centers() {
        let w = 4usize;
        let h = 3usize;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                pixels.push(Color32::from_rgba_premultiplied(
                    (x * 70) as u8,
                    (y * 100) as u8,
                    ((x + y) * 35) as u8,
                    255,
                ));
            }
        }
        let tex = SwTexture::from_base(w, h, pixels.clone(), TextureOptions::LINEAR, 1);
        for y in 0..h {
            for x in 0..w {
                let uv = Pos2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                let c = pixels[y * w + x];
                approx_rgba(
                    tex.sample_bilinear_f32(uv),
                    [
                        c.r() as f32 / 255.0,
                        c.g() as f32 / 255.0,
                        c.b() as f32 / 255.0,
                        1.0,
                    ],
                    1e-5,
                );
            }
        }
    }

    #[test]
    fn sample_bilinear_halfway_blends() {
        let tex = make_2x2_tex(TextureOptions::LINEAR);
        // Horizontal 50/50 between (0,0) red and (1,0) green.
        approx_rgba(
            tex.sample_bilinear_f32(Pos2::new(0.5, 0.25)),
            [0.5, 0.5, 0.0, 1.0],
            1e-5,
        );
        // Vertical 50/50 between (0,0) red and (0,1) blue.
        approx_rgba(
            tex.sample_bilinear_f32(Pos2::new(0.25, 0.5)),
            [0.5, 0.0, 0.5, 1.0],
            1e-5,
        );
        // Diagonal 25/25/25/25 center of 2x2.
        approx_rgba(
            tex.sample_bilinear_f32(Pos2::new(0.5, 0.5)),
            [0.5, 0.5, 0.5, 1.0],
            1e-5,
        );
    }

    #[test]
    fn sample_bilinear_edge_clamping() {
        let tex = make_2x2_tex(TextureOptions::LINEAR);
        // Left/top border clamp cleanly to (0, 0) red.
        for u in [-0.5_f32, 0.0, 0.25 / 2.0] {
            approx_rgba(
                tex.sample_bilinear_f32(Pos2::new(u, 0.0)),
                [1.0, 0.0, 0.0, 1.0],
                1e-5,
            );
        }
        // Right/bottom border clamp cleanly to (1, 1) white.
        for u in [(2.0 - 0.25) / 2.0, 1.0, 1.5] {
            approx_rgba(
                tex.sample_bilinear_f32(Pos2::new(u, 1.5)),
                [1.0, 1.0, 1.0, 1.0],
                1e-5,
            );
        }
    }

    #[test]
    fn sample_bilinear_1x1_texture() {
        let tex = SwTexture::from_base(
            1,
            1,
            vec![Color32::from_rgba_premultiplied(40, 120, 200, 220)],
            TextureOptions::LINEAR,
            1,
        );
        let expected = [40.0 / 255.0, 120.0 / 255.0, 200.0 / 255.0, 220.0 / 255.0];
        for uv in [-1.0_f32, 0.0, 0.5, 1.0, 2.0] {
            approx_rgba(tex.sample_bilinear_f32(Pos2::new(uv, uv)), expected, 1e-5);
        }
        assert_eq!(tex.mip_bytes(), 0);
    }

    #[test]
    fn texture_options_nearest_and_wrap_modes() {
        let nearest_opts = TextureOptions {
            magnification: TextureFilter::Nearest,
            minification: TextureFilter::Nearest,
            wrap_mode: TextureWrapMode::ClampToEdge,
            mipmap_mode: None,
        };
        let tex_n = make_2x2_tex(nearest_opts);
        // Right below halfway stays strictly on texel (0,0) red under Nearest.
        approx_rgba(
            tex_n.sample_lod(Pos2::new(0.49, 0.25), 0.0, false),
            [1.0, 0.0, 0.0, 1.0],
            1e-5,
        );
        // Right above halfway jumps strictly to texel (1,0) green under Nearest.
        approx_rgba(
            tex_n.sample_lod(Pos2::new(0.51, 0.25), 0.0, false),
            [0.0, 1.0, 0.0, 1.0],
            1e-5,
        );

        let repeat_opts = TextureOptions {
            magnification: TextureFilter::Linear,
            minification: TextureFilter::Linear,
            wrap_mode: TextureWrapMode::Repeat,
            mipmap_mode: None,
        };
        let tex_r = make_2x2_tex(repeat_opts);
        // At u=0.0 under Repeat on width 2, wraps 50/50 between x=1 (green) and x=0 (red).
        approx_rgba(
            tex_r.sample_lod(Pos2::new(0.0, 0.25), 0.0, false),
            [0.5, 0.5, 0.0, 1.0],
            1e-5,
        );
        approx_rgba(
            tex_r.sample_lod(Pos2::new(1.25, 0.25), 0.0, false),
            [1.0, 0.0, 0.0, 1.0],
            1e-5,
        );

        let mirror_opts = TextureOptions {
            magnification: TextureFilter::Linear,
            minification: TextureFilter::Linear,
            wrap_mode: TextureWrapMode::MirroredRepeat,
            mipmap_mode: None,
        };
        let tex_m = make_2x2_tex(mirror_opts);
        // u=1.25 mirrors to 0.75 -> texel (1,0) green.
        approx_rgba(
            tex_m.sample_lod(Pos2::new(1.25, 0.25), 0.0, false),
            [0.0, 1.0, 0.0, 1.0],
            1e-5,
        );
        // u=1.75 mirrors to 0.25 -> texel (0,0) red.
        approx_rgba(
            tex_m.sample_lod(Pos2::new(1.75, 0.25), 0.0, false),
            [1.0, 0.0, 0.0, 1.0],
            1e-5,
        );
    }

    #[test]
    fn mipmaps_trilinear_and_premultiplied_alpha() {
        let mip_opts = TextureOptions {
            magnification: TextureFilter::Linear,
            minification: TextureFilter::Linear,
            wrap_mode: TextureWrapMode::ClampToEdge,
            mipmap_mode: Some(TextureFilter::Linear),
        };
        // Non-mipmapped keeps zero extra bytes.
        let flat = SwTexture::from_base(
            8,
            8,
            vec![Color32::WHITE; 64],
            TextureOptions::LINEAR,
            1,
        );
        assert_eq!(flat.levels.len(), 1);
        assert_eq!(flat.mip_bytes(), 0);

        // Even 8x8 -> 4x4 -> 2x2 -> 1x1.
        let tex_even = SwTexture::from_base(8, 8, vec![Color32::WHITE; 64], mip_opts, 1);
        let dims_even: Vec<(usize, usize)> =
            tex_even.levels.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(dims_even, vec![(8, 8), (4, 4), (2, 2), (1, 1)]);

        // Odd NPOT 9x7 -> 4x3 -> 2x1 -> 1x1 and 252x144 -> 126x72 -> 63x36 -> 31x18 -> ...
        let tex_odd = SwTexture::from_base(9, 7, vec![Color32::WHITE; 63], mip_opts, 1);
        let dims_odd: Vec<(usize, usize)> =
            tex_odd.levels.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(dims_odd, vec![(9, 7), (4, 3), (2, 1), (1, 1)]);

        let tex_banner = SwTexture::from_base(252, 144, vec![Color32::WHITE; 252 * 144], mip_opts, 1);
        let dims_banner: Vec<(usize, usize)> = tex_banner
            .levels
            .iter()
            .take(4)
            .map(|l| (l.width, l.height))
            .collect();
        assert_eq!(
            dims_banner,
            vec![(252, 144), (126, 72), (63, 36), (31, 18)]
        );

        // Trilinear blend at lod=0.5 and lod=1.5 between distinct levels.
        let mut tri_tex = tex_even;
        for px in &mut tri_tex.levels[0].pixels {
            *px = Color32::from_rgba_premultiplied(200, 0, 0, 200);
        }
        for px in &mut tri_tex.levels[1].pixels {
            *px = Color32::from_rgba_premultiplied(0, 200, 0, 200);
        }
        for px in &mut tri_tex.levels[2].pixels {
            *px = Color32::from_rgba_premultiplied(0, 0, 200, 200);
        }
        approx_rgba(
            tri_tex.sample_lod(Pos2::new(0.5, 0.5), 0.5, false),
            [100.0 / 255.0, 100.0 / 255.0, 0.0, 200.0 / 255.0],
            1e-4,
        );
        approx_rgba(
            tri_tex.sample_lod(Pos2::new(0.5, 0.5), 1.5, false),
            [0.0, 100.0 / 255.0, 100.0 / 255.0, 200.0 / 255.0],
            1e-4,
        );

        // Premultiplied circular mask produces zero halo violations across all mip levels.
        let size = 64usize;
        let mut rgba = vec![0u8; size * size * 4];
        for y in 0..size {
            for x in 0..size {
                let dx = x as f32 + 0.5 - 32.0;
                let dy = y as f32 + 0.5 - 32.0;
                let a = (30.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                let i = (y * size + x) * 4;
                rgba[i] = 240;
                rgba[i + 1] = 180;
                rgba[i + 2] = 90;
                rgba[i + 3] = (a * 255.0).round() as u8;
            }
        }
        let img = ColorImage::from_rgba_unmultiplied([size, size], &rgba);
        let circle = SwTexture::from_base(size, size, img.pixels().to_vec(), mip_opts, 1);
        for (li, lvl) in circle.levels.iter().enumerate() {
            for px in &lvl.pixels {
                assert!(
                    px.r() <= px.a() && px.g() <= px.a() && px.b() <= px.a(),
                    "premul violation at level {li}: {px:?}"
                );
            }
        }

        // High-frequency 1px vertical stripes average smoothly to ~50% under 3x minification.
        let sw = 64usize;
        let mut stripes = Vec::with_capacity(sw * 8);
        for _y in 0..8 {
            for x in 0..sw {
                let v = if x % 2 == 0 { 255 } else { 0 };
                stripes.push(Color32::from_rgba_premultiplied(v, v, v, 255));
            }
        }
        let stripe_tex = SwTexture::from_base(sw, 8, stripes, mip_opts, 1);
        let s_mip = stripe_tex.sample_lod(Pos2::new(0.25, 0.5), 3.0_f32.log2(), false);
        assert!(
            (s_mip[0] - 0.5).abs() < 0.08,
            "expected minified stripes near 0.5 gray, got {s_mip:?}"
        );
    }

    #[test]
    fn texture_update_replacement_and_free_invalidate_caches() {
        let mip_opts = TextureOptions {
            magnification: TextureFilter::Linear,
            minification: TextureFilter::Linear,
            wrap_mode: TextureWrapMode::ClampToEdge,
            mipmap_mode: Some(TextureFilter::Linear),
        };
        let tid = TextureId::Managed(42);
        let mut painter = SwPainter::default();

        let red = ColorImage::new([4, 4], vec![Color32::from_rgba_premultiplied(255, 0, 0, 255); 16]);
        let mut d = TexturesDelta::default();
        d.push(tid, ImageDelta::full(red, mip_opts));
        painter.apply_set(&d);
        let gen1 = painter.textures[&tid].generation;

        let mut mesh = Mesh::with_texture(tid);
        mesh.add_rect_with_uv(
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(4.0, 4.0)),
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let prim = vec![ClippedPrimitive {
            clip_rect: Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(8.0, 8.0)),
            primitive: Primitive::Mesh(mesh),
        }];

        let mut fb_dirty = vec![0u8; 8 * 8 * 4];
        let mut fb_scalar = vec![0u8; 8 * 8 * 4];
        painter.paint_with_mode(Mode::SimdDirty, &mut fb_dirty, 8, 8, 1.0, &prim);
        // Prime static layer too with a second identical frame.
        let mut fb_all = fb_dirty.clone();
        let mut painter_all = SwPainter::default();
        painter_all.apply_set(&d);
        d.clear();
        painter_all.paint_with_mode(Mode::SimdAll, &mut fb_all, 8, 8, 1.0, &prim);
        painter_all.paint_with_mode(Mode::SimdAll, &mut fb_all, 8, 8, 1.0, &prim);

        // Partial update to green.
        let green =
            ColorImage::new([4, 4], vec![Color32::from_rgba_premultiplied(0, 255, 0, 255); 16]);
        let mut d2 = TexturesDelta::default();
        d2.push(tid, ImageDelta::partial([0, 0], green, mip_opts));
        painter.apply_set(&d2);
        painter_all.apply_set(&d2);
        d2.clear();
        let gen2 = painter.textures[&tid].generation;
        assert!(gen2 > gen1, "partial update must advance generation");
        assert_eq!(
            painter.textures[&tid].levels.last().unwrap().pixels[0],
            Color32::from_rgba_premultiplied(0, 255, 0, 255),
            "partial update must rebuild mip levels"
        );
        painter.paint_with_mode(Mode::SimdDirty, &mut fb_dirty, 8, 8, 1.0, &prim);
        painter_all.paint_with_mode(Mode::SimdAll, &mut fb_all, 8, 8, 1.0, &prim);
        painter.paint_with_mode(Mode::Scalar, &mut fb_scalar, 8, 8, 1.0, &prim);
        assert_eq!(fb_dirty, fb_scalar);
        assert_eq!(fb_all, fb_scalar);

        // Free and recreate with blue at same TextureId.
        let mut df = TexturesDelta::default();
        df.free(tid);
        painter.apply_free(&df);
        painter_all.apply_free(&df);
        df.clear();
        painter.paint_with_mode(Mode::SimdDirty, &mut fb_dirty, 8, 8, 1.0, &prim);
        let blue =
            ColorImage::new([4, 4], vec![Color32::from_rgba_premultiplied(0, 0, 255, 255); 16]);
        let mut d3 = TexturesDelta::default();
        d3.push(tid, ImageDelta::full(blue, mip_opts));
        painter.apply_set(&d3);
        painter_all.apply_set(&d3);
        d3.clear();
        let gen3 = painter.textures[&tid].generation;
        assert!(gen3 > gen2, "free+recreate must not reuse older generation");
        painter.paint_with_mode(Mode::SimdDirty, &mut fb_dirty, 8, 8, 1.0, &prim);
        painter_all.paint_with_mode(Mode::SimdAll, &mut fb_all, 8, 8, 1.0, &prim);
        painter.paint_with_mode(Mode::Scalar, &mut fb_scalar, 8, 8, 1.0, &prim);
        assert_eq!(fb_dirty, fb_scalar);
        assert_eq!(fb_all, fb_scalar);
    }
}
