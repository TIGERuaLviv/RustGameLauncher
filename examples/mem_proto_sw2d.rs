//! Isolated zero-GPU software-2D backend prototype for `egui` / `epaint` (Track B experiment).
//!
//! Renders the exact same `steam_pulse::ui::render_root_ui` widgets (Ukrainian glyphs,
//! transparency, rounded glass cards, activity rings, playtime chart) into a 32-bit BGRA
//! framebuffer with zero OpenGL/D3D11/DXGI/Vulkan initialization and zero new crate dependencies.
//! On Windows, presents via `CreateDIBSection` + `UpdateLayeredWindow(..., ULW_ALPHA)`.
//! Cross-platform `--headless-check` measures CPU rasterization and allocator footprint.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, Vertex};
use egui::{Color32, Pos2, RawInput, Rect, TextureId, TexturesDelta, Vec2};
use serde::Serialize;
use steam_pulse::config::{AppConfig, Language, WidgetHeightMode, WindowPinMode};
use steam_pulse::ui::theme::apply_theme;
use steam_pulse::ui::{UiState, render_root_ui};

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

#[derive(Default)]
struct SwTexture {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
}

impl SwTexture {
    fn sample_bilinear(&self, uv: Pos2) -> [f32; 4] {
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let max_x = (self.width - 1) as f32;
        let max_y = (self.height - 1) as f32;
        let fx = (uv.x.clamp(0.0, 1.0) * max_x).clamp(0.0, max_x);
        let fy = (uv.y.clamp(0.0, 1.0) * max_y).clamp(0.0, max_y);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let p = |x: usize, y: usize| -> [f32; 4] {
            let c = self.pixels[y * self.width + x];
            [
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
                c.a() as f32 / 255.0,
            ]
        };
        let p00 = p(x0, y0);
        let p10 = p(x1, y0);
        let p01 = p(x0, y1);
        let p11 = p(x1, y1);
        let mut out = [0.0_f32; 4];
        for i in 0..4 {
            let top = p00[i] + (p10[i] - p00[i]) * tx;
            let bot = p01[i] + (p11[i] - p01[i]) * tx;
            out[i] = top + (bot - top) * ty;
        }
        out
    }
}

#[derive(Default)]
struct SwPainter {
    textures: HashMap<TextureId, SwTexture>,
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
struct RasterStats {
    primitives: usize,
    triangles: usize,
    vertices: usize,
    nonzero_pixels: usize,
    raster_ms: f64,
}

impl SwPainter {
    fn apply_set(&mut self, delta: &TexturesDelta) {
        for (&id, updates) in &delta.set {
            for image_delta in updates {
                self.apply_image_delta(id, image_delta);
            }
        }
    }

    fn apply_free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    fn apply_image_delta(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(img) = &delta.image;
        let [iw, ih] = img.resolution();
        let src_pixels = img.pixels();
        if let Some([px, py]) = delta.pos {
            let tex = self.textures.entry(id).or_default();
            if tex.width == 0 || tex.height == 0 {
                tex.width = px + iw;
                tex.height = py + ih;
                tex.pixels
                    .resize(tex.width * tex.height, Color32::TRANSPARENT);
            }
            for y in 0..ih {
                let dst_y = py + y;
                if dst_y >= tex.height {
                    break;
                }
                for x in 0..iw {
                    let dst_x = px + x;
                    if dst_x >= tex.width {
                        break;
                    }
                    tex.pixels[dst_y * tex.width + dst_x] = src_pixels[y * iw + x];
                }
            }
        } else {
            self.textures.insert(
                id,
                SwTexture {
                    width: iw,
                    height: ih,
                    pixels: src_pixels.to_vec(),
                },
            );
        }
    }

    fn font_atlas_info(&self) -> (Option<[usize; 2]>, usize) {
        self.textures
            .get(&TextureId::default())
            .map_or((None, 0), |t| (Some([t.width, t.height]), t.pixels.len() * 4))
    }

    /// Rasterizes `primitives` into a premultiplied 32-bit BGRA framebuffer.
    fn paint(
        &self,
        fb: &mut [u8],
        width: usize,
        height: usize,
        ppp: f32,
        primitives: &[ClippedPrimitive],
    ) -> RasterStats {
        let started = Instant::now();
        fb.fill(0);
        let mut stats = RasterStats::default();

        for clipped in primitives {
            stats.primitives += 1;
            let Some(clip) = clip_bounds(clipped.clip_rect, ppp, width, height) else {
                continue;
            };
            match &clipped.primitive {
                Primitive::Mesh(mesh) => {
                    stats.vertices += mesh.vertices.len();
                    stats.triangles += mesh.indices.len() / 3;
                    self.raster_mesh(fb, width, ppp, clip, mesh);
                }
                Primitive::Clear(rect) => {
                    if let Some((x0, y0, x1, y1)) = clip_bounds(*rect, ppp, width, height) {
                        let cx0 = x0.max(clip.0);
                        let cy0 = y0.max(clip.1);
                        let cx1 = x1.min(clip.2);
                        let cy1 = y1.min(clip.3);
                        for y in cy0..cy1 {
                            let row = (y * width + cx0) * 4;
                            let len = (cx1.saturating_sub(cx0)) * 4;
                            fb[row..row + len].fill(0);
                        }
                    }
                }
                Primitive::Callback(_) => {}
            }
        }

        stats.nonzero_pixels = fb.as_chunks::<4>().0.iter().filter(|px| px[3] != 0).count();
        stats.raster_ms = started.elapsed().as_secs_f64() * 1000.0;
        stats
    }

    fn raster_mesh(
        &self,
        fb: &mut [u8],
        fb_width: usize,
        ppp: f32,
        clip: (usize, usize, usize, usize),
        mesh: &Mesh,
    ) {
        let tex = self.textures.get(&mesh.texture_id);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v0 = mesh.vertices[tri[0] as usize];
            let v1 = mesh.vertices[tri[1] as usize];
            let v2 = mesh.vertices[tri[2] as usize];
            raster_triangle(fb, fb_width, ppp, clip, v0, v1, v2, tex);
        }
    }
}

fn clip_bounds(
    rect: Rect,
    ppp: f32,
    width: usize,
    height: usize,
) -> Option<(usize, usize, usize, usize)> {
    let x0 = (rect.min.x * ppp).floor().max(0.0) as usize;
    let y0 = (rect.min.y * ppp).floor().max(0.0) as usize;
    let x1 = (rect.max.x * ppp).ceil().max(0.0).min(width as f32) as usize;
    let y1 = (rect.max.y * ppp).ceil().max(0.0).min(height as f32) as usize;
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
}

#[inline]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[allow(clippy::too_many_arguments)]
fn raster_triangle(
    fb: &mut [u8],
    fb_width: usize,
    ppp: f32,
    clip: (usize, usize, usize, usize),
    v0: Vertex,
    v1: Vertex,
    v2: Vertex,
    tex: Option<&SwTexture>,
) {
    let (x0, y0) = (v0.pos.x * ppp, v0.pos.y * ppp);
    let (x1, y1) = (v1.pos.x * ppp, v1.pos.y * ppp);
    let (x2, y2) = (v2.pos.x * ppp, v2.pos.y * ppp);
    let area = edge(x0, y0, x1, y1, x2, y2);
    if area.abs() < 1e-5 {
        return;
    }
    let inv_area = 1.0 / area;

    let min_x = x0.min(x1).min(x2).floor().max(clip.0 as f32) as usize;
    let min_y = y0.min(y1).min(y2).floor().max(clip.1 as f32) as usize;
    let max_x = x0.max(x1).max(x2).ceil().min(clip.2 as f32) as usize;
    let max_y = y0.max(y1).max(y2).ceil().min(clip.3 as f32) as usize;
    if min_x >= max_x || min_y >= max_y {
        return;
    }

    let c0 = [
        v0.color.r() as f32 / 255.0,
        v0.color.g() as f32 / 255.0,
        v0.color.b() as f32 / 255.0,
        v0.color.a() as f32 / 255.0,
    ];
    let c1 = [
        v1.color.r() as f32 / 255.0,
        v1.color.g() as f32 / 255.0,
        v1.color.b() as f32 / 255.0,
        v1.color.a() as f32 / 255.0,
    ];
    let c2 = [
        v2.color.r() as f32 / 255.0,
        v2.color.g() as f32 / 255.0,
        v2.color.b() as f32 / 255.0,
        v2.color.a() as f32 / 255.0,
    ];

    let eps = -1e-4;
    for y in min_y..max_y {
        let py = y as f32 + 0.5;
        for x in min_x..max_x {
            let px = x as f32 + 0.5;
            let w0 = edge(x1, y1, x2, y2, px, py) * inv_area;
            let w1 = edge(x2, y2, x0, y0, px, py) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < eps || w1 < eps || w2 < eps {
                continue;
            }
            let u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
            let v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
            let t = tex.map_or([1.0, 1.0, 1.0, 1.0], |tx| tx.sample_bilinear(Pos2::new(u, v)));

            let sr = t[0] * (c0[0] * w0 + c1[0] * w1 + c2[0] * w2);
            let sg = t[1] * (c0[1] * w0 + c1[1] * w1 + c2[1] * w2);
            let sb = t[2] * (c0[2] * w0 + c1[2] * w1 + c2[2] * w2);
            let sa = t[3] * (c0[3] * w0 + c1[3] * w1 + c2[3] * w2);
            if sa <= 0.0 {
                continue;
            }

            let idx = (y * fb_width + x) * 4;
            let inv_a = 1.0 - sa;
            let db = fb[idx] as f32 / 255.0;
            let dg = fb[idx + 1] as f32 / 255.0;
            let dr = fb[idx + 2] as f32 / 255.0;
            let da = fb[idx + 3] as f32 / 255.0;

            fb[idx] = ((sb + db * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            fb[idx + 1] = ((sg + dg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            fb[idx + 2] = ((sr + dr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            fb[idx + 3] = ((sa + da * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Variant {
    Minimal,
    CompactDemo,
    FullDemo,
}

impl Variant {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "minimal" => Ok(Self::Minimal),
            "compact_demo" => Ok(Self::CompactDemo),
            "full_demo" => Ok(Self::FullDemo),
            other => Err(format!(
                "unknown --variant '{other}' (expected minimal|compact_demo|full_demo)"
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "sw2d_minimal",
            Self::CompactDemo => "sw2d_compact_demo",
            Self::FullDemo => "sw2d_full_demo",
        }
    }
}

fn build_state(ctx: &egui::Context, variant: Variant) -> Option<UiState> {
    apply_theme(ctx);
    match variant {
        Variant::Minimal => None,
        Variant::CompactDemo => {
            let mut s = UiState::new(AppConfig {
                language: Language::Ukrainian,
                widget_height_mode: WidgetHeightMode::Compact,
                window_pin_mode: WindowPinMode::Normal,
                ..Default::default()
            });
            s.mark_theme_applied();
            s.enter_demo_mode();
            Some(s)
        }
        Variant::FullDemo => {
            let mut s = UiState::new(AppConfig {
                language: Language::Ukrainian,
                widget_height_mode: WidgetHeightMode::Standard,
                window_pin_mode: WindowPinMode::Normal,
                ..Default::default()
            });
            s.mark_theme_applied();
            s.enter_demo_mode();
            Some(s)
        }
    }
}

fn render_one_frame(
    ctx: &egui::Context,
    painter: &mut SwPainter,
    state: &mut Option<UiState>,
    fb: &mut [u8],
    logical_size: Vec2,
    ppp: f32,
) -> RasterStats {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, logical_size)),
        ..Default::default()
    };
    ctx.set_pixels_per_point(ppp);
    let out = ctx.run_ui(raw, |ui| {
        if let Some(ui_state) = state {
            let _ = render_root_ui(ui, ui_state);
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    ui.label("Steam Pulse · Останні ігри");
                });
        }
    });
    painter.apply_set(&out.textures_delta);
    let clipped = ctx.tessellate(out.shapes, out.pixels_per_point);
    let fb_w = (logical_size.x * ppp).round() as usize;
    let fb_h = (logical_size.y * ppp).round() as usize;
    let stats = painter.paint(fb, fb_w, fb_h, ppp, &clipped);
    painter.apply_free(&out.textures_delta);
    stats
}

#[derive(Serialize)]
struct HeadlessCase {
    variant: String,
    pixels_per_point: f32,
    fb_px: [usize; 2],
    fb_bytes: usize,
    font_atlas_px: Option<[usize; 2]>,
    font_atlas_bytes: usize,
    textures_count: usize,
    stats: RasterStats,
    rust_live_bytes: u64,
    rust_peak_bytes: u64,
}

fn run_headless_check(width: f32, height: f32, json_out: Option<&PathBuf>) -> Result<(), String> {
    let mut cases = Vec::new();
    for variant in [Variant::Minimal, Variant::CompactDemo, Variant::FullDemo] {
        for ppp in [1.0_f32, 1.5] {
            let ctx = egui::Context::default();
            let mut state = build_state(&ctx, variant);
            let mut painter = SwPainter::default();
            let logical = Vec2::new(width, height);
            let fb_w = (width * ppp).round() as usize;
            let fb_h = (height * ppp).round() as usize;
            let mut fb = vec![0u8; fb_w * fb_h * 4];
            let mut stats = RasterStats::default();
            for _ in 0..3 {
                stats = render_one_frame(&ctx, &mut painter, &mut state, &mut fb, logical, ppp);
            }
            if stats.nonzero_pixels == 0 {
                return Err(format!(
                    "headless raster produced zero pixels for {} @ ppp={ppp}",
                    variant.as_str()
                ));
            }
            let (font_atlas_px, font_atlas_bytes) = painter.font_atlas_info();
            cases.push(HeadlessCase {
                variant: variant.as_str().to_owned(),
                pixels_per_point: ppp,
                fb_px: [fb_w, fb_h],
                fb_bytes: fb.len(),
                font_atlas_px,
                font_atlas_bytes,
                textures_count: painter.textures.len(),
                stats,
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
    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
        GetDeviceCaps, LOGPIXELSX, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, IDC_ARROW, LoadCursorW, MSG, PM_REMOVE,
        PeekMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
        TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WM_CLOSE, WM_DESTROY, WM_QUIT,
        WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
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
        raster_ms: f64,
    }

    #[derive(Serialize)]
    struct Report {
        variant: String,
        width_logical: f32,
        height_logical: f32,
        pixels_per_point: f32,
        fb_px: [usize; 2],
        median_private_ws_mib: Option<f64>,
        median_total_ws_mib: Option<f64>,
        median_commit_mib: Option<f64>,
        peak_rust_alloc_mib: f64,
        final_rust_live_mib: f64,
        tray_restore_latencies_ms: Vec<f64>,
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

    fn window_dpi(hwnd: HWND) -> u32 {
        type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
        // SAFETY: user32.dll is loaded in every GUI process; GetDpiForWindow exists on Win10 1607+.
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
        width: f32,
        height: f32,
        warmup_secs: u64,
        duration_secs: u64,
        sample_ms: u64,
        tray_cycles: u32,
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
        let mut state = build_state(&ctx, variant);
        let mut painter = SwPainter::default();
        let logical = Vec2::new(width, height);
        let present = |ctx: &egui::Context,
                       painter: &mut SwPainter,
                       state: &mut Option<UiState>|
         -> RasterStats {
            // SAFETY: `fb_ptr` points to a live `fb_w * fb_h * 4` byte DIB section.
            let fb = unsafe { std::slice::from_raw_parts_mut(fb_ptr, fb_w * fb_h * 4) };
            let stats = render_one_frame(ctx, painter, state, fb, logical, ppp);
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
            }
            stats
        };

        let started = Instant::now();
        let mut last_sample = started - Duration::from_secs(10);
        let mut samples = Vec::new();
        let last_stats = present(&ctx, &mut painter, &mut state);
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
            if last_sample.elapsed() >= Duration::from_millis(sample_ms) {
                let phase = if started.elapsed() < Duration::from_secs(warmup_secs) {
                    "warmup"
                } else {
                    "steady"
                };
                let (private_ws_bytes, total_ws_bytes, commit_bytes) = query_os_memory();
                let (font_atlas_px, _) = painter.font_atlas_info();
                samples.push(Sample {
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase: phase.to_owned(),
                    private_ws_bytes,
                    total_ws_bytes,
                    commit_bytes,
                    rust_live_bytes: LIVE_BYTES.load(Ordering::Relaxed),
                    rust_peak_bytes: PEAK_BYTES.load(Ordering::Relaxed),
                    font_atlas_px,
                    textures_count: painter.textures.len(),
                    raster_ms: last_stats.raster_ms,
                });
                last_sample = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let mut tray_restore_latencies_ms = Vec::new();
        for _ in 0..tray_cycles {
            // SAFETY: `hwnd` is alive on this thread.
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            std::thread::sleep(Duration::from_millis(400));
            let t0 = Instant::now();
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            let _ = present(&ctx, &mut painter, &mut state);
            tray_restore_latencies_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        // SAFETY: Clean up GDI handles owned exclusively by this function.
        unsafe {
            SelectObject(mem_dc, prev_obj);
            DeleteObject(dib);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
        }

        let steady: Vec<&Sample> = samples.iter().filter(|s| s.phase == "steady").collect();
        let report = Report {
            variant: variant.as_str().to_owned(),
            width_logical: width,
            height_logical: height,
            pixels_per_point: ppp,
            fb_px: [fb_w, fb_h],
            median_private_ws_mib: median_mib(steady.iter().filter_map(|s| s.private_ws_bytes)),
            median_total_ws_mib: median_mib(steady.iter().filter_map(|s| s.total_ws_bytes)),
            median_commit_mib: median_mib(steady.iter().filter_map(|s| s.commit_bytes)),
            peak_rust_alloc_mib: PEAK_BYTES.load(Ordering::Relaxed) as f64 / 1_048_576.0,
            final_rust_live_mib: LIVE_BYTES.load(Ordering::Relaxed) as f64 / 1_048_576.0,
            tray_restore_latencies_ms,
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
    let mut variant = Variant::FullDemo;
    let mut width = 420.0_f32;
    let mut height = 840.0_f32;
    let mut warmup_secs = 8_u64;
    let mut duration_secs = 20_u64;
    let mut sample_ms = 1000_u64;
    let mut tray_cycles = 0_u32;
    let mut json_out = None;

    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut next = || {
            it.next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--headless-check" => headless = true,
            "--variant" => variant = Variant::parse(&next()?)?,
            "--width" => width = next()?.parse()?,
            "--height" => height = next()?.parse()?,
            "--warmup-secs" => warmup_secs = next()?.parse()?,
            "--duration-secs" => duration_secs = next()?.parse()?,
            "--sample-ms" => sample_ms = next()?.parse()?,
            "--tray-cycles" => tray_cycles = next()?.parse()?,
            "--json-out" => json_out = Some(PathBuf::from(next()?)),
            other => return Err(format!("unknown flag: {other}").into()),
        }
    }

    if headless {
        run_headless_check(width, height, json_out.as_ref())?;
        return Ok(());
    }

    #[cfg(windows)]
    {
        win_live::run(
            variant,
            width,
            height,
            warmup_secs,
            duration_secs,
            sample_ms.max(100),
            tray_cycles,
            json_out.as_ref(),
        )?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (variant, warmup_secs, duration_secs, sample_ms, tray_cycles);
        Err("Live layered window mode requires Windows; pass --headless-check on Linux.".into())
    }
}
