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
//! Cross-platform `--parity-check` verifies pixel parity against `scalar` at 100/125/150% DPI.

#[path = "common/fixtures.rs"]
mod fixtures;

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Scalar,
    Simd,
    SimdDirty,
    SimdStatic,
    SimdAll,
}

impl Mode {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "scalar" => Ok(Self::Scalar),
            "simd" => Ok(Self::Simd),
            "simd_dirty" => Ok(Self::SimdDirty),
            "simd_static" => Ok(Self::SimdStatic),
            "simd_all" => Ok(Self::SimdAll),
            other => Err(format!(
                "unknown --mode '{other}' (expected scalar|simd|simd_dirty|simd_static|simd_all)"
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Simd => "simd",
            Self::SimdDirty => "simd_dirty",
            Self::SimdStatic => "simd_static",
            Self::SimdAll => "simd_all",
        }
    }

    fn use_dirty(self) -> bool {
        matches!(self, Self::SimdDirty | Self::SimdAll)
    }

    fn use_static(self) -> bool {
        matches!(self, Self::SimdStatic | Self::SimdAll)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Default)]
struct SwTexture {
    width: usize,
    height: usize,
    generation: u64,
    pixels: Vec<Color32>,
}

impl SwTexture {
    #[inline]
    fn sample_bilinear_f32(&self, uv: Pos2) -> [f32; 4] {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PxRect {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl PxRect {
    fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let r = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (!r.is_empty()).then_some(r)
    }

    fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    fn area(self) -> usize {
        self.x1.saturating_sub(self.x0) * self.y1.saturating_sub(self.y0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PrimSig {
    hash: u64,
    bounds: Option<PxRect>,
}

/// Fast deterministic FNV-1a hasher for primitive change detection.
struct FnvHasher(u64);

impl Default for FnvHasher {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn hash_primitive(
    clipped: &ClippedPrimitive,
    textures: &HashMap<TextureId, SwTexture>,
    ppp: f32,
    width: usize,
    height: usize,
) -> PrimSig {
    let mut h = FnvHasher::default();
    clipped.clip_rect.min.x.to_bits().hash(&mut h);
    clipped.clip_rect.min.y.to_bits().hash(&mut h);
    clipped.clip_rect.max.x.to_bits().hash(&mut h);
    clipped.clip_rect.max.y.to_bits().hash(&mut h);
    let clip = clip_bounds(clipped.clip_rect, ppp, width, height);

    let bounds = match &clipped.primitive {
        Primitive::Mesh(mesh) => {
            0u8.hash(&mut h);
            match mesh.texture_id {
                TextureId::Managed(id) => (0u8, id).hash(&mut h),
                TextureId::User(id) => (1u8, id).hash(&mut h),
            }
            let tex_gen = textures.get(&mesh.texture_id).map_or(0, |t| t.generation);
            tex_gen.hash(&mut h);
            mesh.vertices.len().hash(&mut h);
            mesh.indices.len().hash(&mut h);
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for v in &mesh.vertices {
                v.pos.x.to_bits().hash(&mut h);
                v.pos.y.to_bits().hash(&mut h);
                v.uv.x.to_bits().hash(&mut h);
                v.uv.y.to_bits().hash(&mut h);
                v.color.to_array().hash(&mut h);
                min_x = min_x.min(v.pos.x);
                min_y = min_y.min(v.pos.y);
                max_x = max_x.max(v.pos.x);
                max_y = max_y.max(v.pos.y);
            }
            for &idx in &mesh.indices {
                idx.hash(&mut h);
            }
            if let Some(c) = clip
                && min_x.is_finite()
                && min_y.is_finite()
            {
                let x0 = (min_x * ppp).floor().max(0.0) as usize;
                let y0 = (min_y * ppp).floor().max(0.0) as usize;
                let x1 = ((max_x * ppp).ceil().max(0.0) as usize)
                    .saturating_add(1)
                    .min(width);
                let y1 = ((max_y * ppp).ceil().max(0.0) as usize)
                    .saturating_add(1)
                    .min(height);
                PxRect { x0, y0, x1, y1 }.intersect(c)
            } else {
                None
            }
        }
        Primitive::Clear(rect) => {
            1u8.hash(&mut h);
            rect.min.x.to_bits().hash(&mut h);
            rect.min.y.to_bits().hash(&mut h);
            rect.max.x.to_bits().hash(&mut h);
            rect.max.y.to_bits().hash(&mut h);
            clip.and_then(|c| clip_bounds(*rect, ppp, width, height).and_then(|r| r.intersect(c)))
        }
        Primitive::Callback(_) => {
            2u8.hash(&mut h);
            None
        }
    };

    PrimSig {
        hash: h.finish(),
        bounds,
    }
}

fn coalesce_dirty_rects(mut rects: Vec<PxRect>, fb_area: usize) -> Vec<PxRect> {
    if rects.is_empty() {
        return rects;
    }
    let mut merged: Vec<PxRect> = Vec::new();
    for r in rects.drain(..) {
        if r.is_empty() {
            continue;
        }
        let mut cur = r;
        let mut i = 0;
        while i < merged.len() {
            let overlaps = cur.x0 <= merged[i].x1
                && cur.x1 >= merged[i].x0
                && cur.y0 <= merged[i].y1
                && cur.y1 >= merged[i].y0;
            if overlaps {
                cur = cur.union(merged.swap_remove(i));
                i = 0;
            } else {
                i += 1;
            }
        }
        merged.push(cur);
    }
    let total_area: usize = merged.iter().map(|r| r.area()).sum();
    if merged.len() > 8 || (fb_area > 0 && total_area * 10 > fb_area * 6) {
        let mut all = merged[0];
        for &r in &merged[1..] {
            all = all.union(r);
        }
        return vec![all];
    }
    merged
}

#[derive(Default)]
struct SwPainter {
    textures: HashMap<TextureId, SwTexture>,
    prev_sigs: Vec<PrimSig>,
    prev_dims: (usize, usize, u32),
    static_layer: Vec<u8>,
    cached_prefix_len: usize,
    cached_prefix_sigs: Vec<PrimSig>,
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
struct RasterStats {
    primitives: usize,
    dirty_rects: usize,
    dirty_area_pct: f64,
    static_prefix_len: usize,
    static_cache_hit: bool,
    triangles: usize,
    vertices: usize,
    nonzero_pixels: usize,
    raster_ms: f64,
}

impl SwPainter {
    fn reset_frame_caches(&mut self) {
        self.prev_sigs.clear();
        self.prev_dims = (0, 0, 0);
        self.static_layer.clear();
        self.cached_prefix_len = 0;
        self.cached_prefix_sigs.clear();
    }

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
            tex.generation = tex.generation.wrapping_add(1);
        } else {
            let next_gen = self
                .textures
                .get(&id)
                .map_or(1, |t| t.generation.wrapping_add(1));
            self.textures.insert(
                id,
                SwTexture {
                    width: iw,
                    height: ih,
                    generation: next_gen,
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

    fn paint_with_mode(
        &mut self,
        mode: Mode,
        fb: &mut [u8],
        width: usize,
        height: usize,
        ppp: f32,
        primitives: &[ClippedPrimitive],
    ) -> RasterStats {
        let started = Instant::now();
        let mut stats = RasterStats {
            primitives: primitives.len(),
            ..Default::default()
        };

        if mode == Mode::Scalar || mode == Mode::Simd {
            fb.fill(0);
            let full = PxRect {
                x0: 0,
                y0: 0,
                x1: width,
                y1: height,
            };
            self.raster_range(
                mode == Mode::Simd,
                fb,
                width,
                height,
                ppp,
                full,
                primitives,
                &mut stats,
            );
            stats.dirty_rects = 1;
            stats.dirty_area_pct = 100.0;
            stats.nonzero_pixels = fb.as_chunks::<4>().0.iter().filter(|px| px[3] != 0).count();
            stats.raster_ms = started.elapsed().as_secs_f64() * 1000.0;
            return stats;
        }

        let dims = (width, height, ppp.to_bits());
        let same_dims = self.prev_dims == dims && !self.prev_sigs.is_empty();
        let curr_sigs: Vec<PrimSig> = primitives
            .iter()
            .map(|p| hash_primitive(p, &self.textures, ppp, width, height))
            .collect();

        let prefix_len = if same_dims {
            self.prev_sigs
                .iter()
                .zip(curr_sigs.iter())
                .take_while(|(a, b)| a == b)
                .count()
        } else {
            0
        };
        stats.static_prefix_len = prefix_len;

        let fb_area = width * height;
        let full = PxRect {
            x0: 0,
            y0: 0,
            x1: width,
            y1: height,
        };

        // Compute dirty rects relative to previous frame when dirty-rect mode is active.
        let dirty_rects = if mode.use_dirty() {
            if !same_dims {
                vec![full]
            } else {
                let mut raw = Vec::new();
                let common = self.prev_sigs.len().min(curr_sigs.len());
                for i in 0..common {
                    if self.prev_sigs[i] != curr_sigs[i] {
                        if let Some(b) = self.prev_sigs[i].bounds {
                            raw.push(b);
                        }
                        if let Some(b) = curr_sigs[i].bounds {
                            raw.push(b);
                        }
                    }
                }
                for sig in &self.prev_sigs[common..] {
                    if let Some(b) = sig.bounds {
                        raw.push(b);
                    }
                }
                for sig in &curr_sigs[common..] {
                    if let Some(b) = sig.bounds {
                        raw.push(b);
                    }
                }
                coalesce_dirty_rects(raw, fb_area)
            }
        } else {
            vec![full]
        };

        if mode.use_dirty() && dirty_rects.is_empty() {
            stats.dirty_rects = 0;
            stats.dirty_area_pct = 0.0;
            stats.static_cache_hit = mode.use_static() && self.cached_prefix_len > 0;
            stats.nonzero_pixels = fb.as_chunks::<4>().0.iter().filter(|px| px[3] != 0).count();
            stats.raster_ms = started.elapsed().as_secs_f64() * 1000.0;
            self.prev_sigs = curr_sigs;
            self.prev_dims = dims;
            return stats;
        }

        let static_hit = mode.use_static()
            && same_dims
            && self.cached_prefix_len > 0
            && self.cached_prefix_len <= prefix_len
            && self.static_layer.len() == fb.len()
            && self.cached_prefix_sigs == curr_sigs[..self.cached_prefix_len];
        stats.static_cache_hit = static_hit;

        if mode.use_static() && !mode.use_dirty() {
            // `simd_static`: copy cached static prefix layer, then render only suffix.
            if static_hit {
                fb.copy_from_slice(&self.static_layer);
                self.raster_range(
                    true,
                    fb,
                    width,
                    height,
                    ppp,
                    full,
                    &primitives[self.cached_prefix_len..],
                    &mut stats,
                );
            } else {
                fb.fill(0);
                if prefix_len > 0 {
                    self.raster_range(
                        true,
                        fb,
                        width,
                        height,
                        ppp,
                        full,
                        &primitives[..prefix_len],
                        &mut stats,
                    );
                    if self.static_layer.len() != fb.len() {
                        self.static_layer.resize(fb.len(), 0);
                    }
                    self.static_layer.copy_from_slice(fb);
                    self.cached_prefix_len = prefix_len;
                    self.cached_prefix_sigs = curr_sigs[..prefix_len].to_vec();
                    self.raster_range(
                        true,
                        fb,
                        width,
                        height,
                        ppp,
                        full,
                        &primitives[prefix_len..],
                        &mut stats,
                    );
                } else {
                    self.raster_range(true, fb, width, height, ppp, full, primitives, &mut stats);
                }
            }
            stats.dirty_rects = 1;
            stats.dirty_area_pct = 100.0;
        } else {
            // `simd_dirty` or `simd_all`.
            let total_dirty: usize = dirty_rects.iter().map(|r| r.area()).sum();
            stats.dirty_rects = dirty_rects.len();
            stats.dirty_area_pct = if fb_area > 0 {
                (total_dirty as f64 / fb_area as f64) * 100.0
            } else {
                0.0
            };

            if mode.use_static() && static_hit {
                let start_idx = self.cached_prefix_len;
                for &dr in &dirty_rects {
                    copy_rect_region(&self.static_layer, fb, width, dr);
                    let mut suffix_prims = Vec::new();
                    for (i, p) in primitives[start_idx..].iter().enumerate() {
                        if curr_sigs[start_idx + i]
                            .bounds
                            .is_some_and(|b| b.intersect(dr).is_some())
                        {
                            suffix_prims.push(p);
                        }
                    }
                    self.raster_refs(true, fb, width, height, ppp, dr, &suffix_prims, &mut stats);
                }
            } else {
                for &dr in &dirty_rects {
                    clear_rect_region(fb, width, dr);
                    let mut hit_prims = Vec::new();
                    for (i, p) in primitives.iter().enumerate() {
                        if curr_sigs[i]
                            .bounds
                            .is_some_and(|b| b.intersect(dr).is_some())
                        {
                            hit_prims.push(p);
                        }
                    }
                    self.raster_refs(true, fb, width, height, ppp, dr, &hit_prims, &mut stats);
                }
                if mode.use_static() && prefix_len > 0 && dirty_rects == [full] {
                    // Populate static prefix cache on full-frame render when a stable prefix exists.
                    let mut tmp_stats = RasterStats::default();
                    let mut layer = std::mem::take(&mut self.static_layer);
                    if layer.len() != fb.len() {
                        layer.resize(fb.len(), 0);
                    }
                    layer.fill(0);
                    self.raster_range(
                        true,
                        &mut layer,
                        width,
                        height,
                        ppp,
                        full,
                        &primitives[..prefix_len],
                        &mut tmp_stats,
                    );
                    self.static_layer = layer;
                    self.cached_prefix_len = prefix_len;
                    self.cached_prefix_sigs = curr_sigs[..prefix_len].to_vec();
                }
            }
        }

        // For `simd_static` / `simd_all` cold frames, if there was no previous frame yet, cache
        // on the next frame when `prefix_len > 0` matches stably.
        self.prev_sigs = curr_sigs;
        self.prev_dims = dims;
        stats.nonzero_pixels = fb.as_chunks::<4>().0.iter().filter(|px| px[3] != 0).count();
        stats.raster_ms = started.elapsed().as_secs_f64() * 1000.0;
        stats
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_range(
        &self,
        fast: bool,
        fb: &mut [u8],
        width: usize,
        height: usize,
        ppp: f32,
        region: PxRect,
        primitives: &[ClippedPrimitive],
        stats: &mut RasterStats,
    ) {
        for clipped in primitives {
            self.raster_one(fast, fb, width, height, ppp, region, clipped, stats);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_refs(
        &self,
        fast: bool,
        fb: &mut [u8],
        width: usize,
        height: usize,
        ppp: f32,
        region: PxRect,
        primitives: &[&ClippedPrimitive],
        stats: &mut RasterStats,
    ) {
        for clipped in primitives {
            self.raster_one(fast, fb, width, height, ppp, region, clipped, stats);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_one(
        &self,
        fast: bool,
        fb: &mut [u8],
        width: usize,
        height: usize,
        ppp: f32,
        region: PxRect,
        clipped: &ClippedPrimitive,
        stats: &mut RasterStats,
    ) {
        let Some(clip) = clip_bounds(clipped.clip_rect, ppp, width, height)
            .and_then(|c| c.intersect(region))
        else {
            return;
        };
        match &clipped.primitive {
            Primitive::Mesh(mesh) => {
                stats.vertices += mesh.vertices.len();
                stats.triangles += mesh.indices.len() / 3;
                let tex = self.textures.get(&mesh.texture_id);
                if fast {
                    raster_mesh_fast(fb, width, ppp, clip, mesh, tex);
                } else {
                    for tri in mesh.indices.as_chunks::<3>().0 {
                        raster_triangle_scalar(
                            fb,
                            width,
                            ppp,
                            clip,
                            mesh.vertices[tri[0] as usize],
                            mesh.vertices[tri[1] as usize],
                            mesh.vertices[tri[2] as usize],
                            tex,
                        );
                    }
                }
            }
            Primitive::Clear(rect) => {
                if let Some(target) =
                    clip_bounds(*rect, ppp, width, height).and_then(|r| r.intersect(clip))
                {
                    clear_rect_region(fb, width, target);
                }
            }
            Primitive::Callback(_) => {}
        }
    }
}

fn clear_rect_region(fb: &mut [u8], fb_width: usize, rect: PxRect) {
    let row_bytes = rect.x1.saturating_sub(rect.x0) * 4;
    if row_bytes == 0 {
        return;
    }
    for y in rect.y0..rect.y1 {
        let off = (y * fb_width + rect.x0) * 4;
        fb[off..off + row_bytes].fill(0);
    }
}

fn copy_rect_region(src: &[u8], dst: &mut [u8], fb_width: usize, rect: PxRect) {
    let row_bytes = rect.x1.saturating_sub(rect.x0) * 4;
    if row_bytes == 0 {
        return;
    }
    for y in rect.y0..rect.y1 {
        let off = (y * fb_width + rect.x0) * 4;
        dst[off..off + row_bytes].copy_from_slice(&src[off..off + row_bytes]);
    }
}

fn clip_bounds(rect: Rect, ppp: f32, width: usize, height: usize) -> Option<PxRect> {
    let x0 = (rect.min.x * ppp).floor().max(0.0) as usize;
    let y0 = (rect.min.y * ppp).floor().max(0.0) as usize;
    let x1 = (rect.max.x * ppp).ceil().max(0.0).min(width as f32) as usize;
    let y1 = (rect.max.y * ppp).ceil().max(0.0).min(height as f32) as usize;
    (x0 < x1 && y0 < y1).then_some(PxRect { x0, y0, x1, y1 })
}

#[inline]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

const SUBPX_SCALE: f32 = 16.0;
const SUBPX_STEP: i64 = 16;
const SUBPX_HALF: i64 = 8;

#[inline]
fn snap_subpx(v: f32) -> i64 {
    (v * SUBPX_SCALE).round() as i64
}

#[inline]
fn edge_i64(ax: i64, ay: i64, bx: i64, by: i64, px: i64, py: i64) -> i64 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[inline]
fn is_top_left_i64(ax: i64, ay: i64, bx: i64, by: i64) -> bool {
    by > ay || (by == ay && bx < ax)
}

/// First integer pixel `x` whose center `x * 16 + 8` satisfies `>= subpx` (and also the
/// exclusive upper bound where `x * 16 + 8 < subpx` for all smaller `x`).
#[inline]
fn subpx_to_pixel_bound(subpx: i64) -> i64 {
    (subpx - SUBPX_HALF + (SUBPX_STEP - 1)).div_euclid(SUBPX_STEP)
}

#[allow(clippy::too_many_arguments)]
fn raster_triangle_scalar(
    fb: &mut [u8],
    fb_width: usize,
    ppp: f32,
    clip: PxRect,
    v0: Vertex,
    mut v1: Vertex,
    mut v2: Vertex,
    tex: Option<&SwTexture>,
) {
    let (ix0, iy0) = (snap_subpx(v0.pos.x * ppp), snap_subpx(v0.pos.y * ppp));
    let (mut ix1, mut iy1) = (snap_subpx(v1.pos.x * ppp), snap_subpx(v1.pos.y * ppp));
    let (mut ix2, mut iy2) = (snap_subpx(v2.pos.x * ppp), snap_subpx(v2.pos.y * ppp));
    let mut area = edge_i64(ix0, iy0, ix1, iy1, ix2, iy2);
    if area == 0 {
        return;
    }
    if area < 0 {
        std::mem::swap(&mut v1, &mut v2);
        std::mem::swap(&mut ix1, &mut ix2);
        std::mem::swap(&mut iy1, &mut iy2);
        area = -area;
    }
    let inv_area = 1.0 / (area as f32);

    let bias0: i64 = if is_top_left_i64(ix1, iy1, ix2, iy2) { 0 } else { -1 };
    let bias1: i64 = if is_top_left_i64(ix2, iy2, ix0, iy0) { 0 } else { -1 };
    let bias2: i64 = if is_top_left_i64(ix0, iy0, ix1, iy1) { 0 } else { -1 };

    let min_x = subpx_to_pixel_bound(ix0.min(ix1).min(ix2))
        .max(clip.x0 as i64) as usize;
    let min_y = subpx_to_pixel_bound(iy0.min(iy1).min(iy2))
        .max(clip.y0 as i64) as usize;
    let max_x = subpx_to_pixel_bound(ix0.max(ix1).max(ix2))
        .max(0)
        .min(clip.x1 as i64) as usize;
    let max_y = subpx_to_pixel_bound(iy0.max(iy1).max(iy2))
        .max(0)
        .min(clip.y1 as i64) as usize;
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

    for y in min_y..max_y {
        let py = y as i64 * SUBPX_STEP + SUBPX_HALF;
        for x in min_x..max_x {
            let px = x as i64 * SUBPX_STEP + SUBPX_HALF;
            let e0 = edge_i64(ix1, iy1, ix2, iy2, px, py);
            let e1 = edge_i64(ix2, iy2, ix0, iy0, px, py);
            let e2 = edge_i64(ix0, iy0, ix1, iy1, px, py);
            if ((e0 + bias0) | (e1 + bias1) | (e2 + bias2)) < 0 {
                continue;
            }
            let w0 = e0 as f32 * inv_area;
            let w1 = e1 as f32 * inv_area;
            let w2 = e2 as f32 * inv_area;
            let u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
            let v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
            let t = tex.map_or([1.0, 1.0, 1.0, 1.0], |tx| {
                tx.sample_bilinear_f32(Pos2::new(u, v))
            });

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

#[inline]
fn div255_u32(v: u32) -> u8 {
    (((v + 128) + ((v + 128) >> 8)) >> 8) as u8
}

#[inline]
fn blend_pixel_u8(dst: &mut [u8], sb: u8, sg: u8, sr: u8, sa: u8) {
    if sa == 0 {
        return;
    }
    if sa == 255 {
        dst[0] = sb;
        dst[1] = sg;
        dst[2] = sr;
        dst[3] = 255;
        return;
    }
    let inv = 255 - u32::from(sa);
    dst[0] = (u32::from(sb) + u32::from(div255_u32(u32::from(dst[0]) * inv))).min(255) as u8;
    dst[1] = (u32::from(sg) + u32::from(div255_u32(u32::from(dst[1]) * inv))).min(255) as u8;
    dst[2] = (u32::from(sr) + u32::from(div255_u32(u32::from(dst[2]) * inv))).min(255) as u8;
    dst[3] = (u32::from(sa) + u32::from(div255_u32(u32::from(dst[3]) * inv))).min(255) as u8;
}

/// Blends a solid premultiplied BGRA color onto a contiguous slice of BGRA pixels.
#[inline]
fn blend_solid_span(dst: &mut [u8], sb: u8, sg: u8, sr: u8, sa: u8) {
    if sa == 0 || dst.is_empty() {
        return;
    }
    if sa == 255 {
        let px = [sb, sg, sr, 255];
        for chunk in dst.as_chunks_mut::<4>().0 {
            *chunk = px;
        }
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of the baseline x86_64 ABI.
        unsafe {
            blend_solid_span_sse2(dst, sb, sg, sr, sa);
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        for chunk in dst.as_chunks_mut::<4>().0 {
            blend_pixel_u8(chunk, sb, sg, sr, sa);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn blend_solid_span_sse2(dst: &mut [u8], sb: u8, sg: u8, sr: u8, sa: u8) {
    use std::arch::x86_64::*;
    let zero = _mm_setzero_si128();
    let inv = _mm_set1_epi16((255 - u32::from(sa)) as i16);
    let bias = _mm_set1_epi16(128);
    let src_px = i32::from_le_bytes([sb, sg, sr, sa]);
    let src_packed = _mm_set1_epi32(src_px);
    let src_lo = _mm_unpacklo_epi8(src_packed, zero);

    let mut offset = 0usize;
    let len = dst.len();
    while offset + 16 <= len {
        // SAFETY: loop guard guarantees 16 valid bytes inside `dst`.
        let ptr = unsafe { dst.as_mut_ptr().add(offset).cast::<__m128i>() };
        let d = unsafe { _mm_loadu_si128(ptr) };

        let d_lo = _mm_unpacklo_epi8(d, zero);
        let t_lo = _mm_add_epi16(_mm_mullo_epi16(d_lo, inv), bias);
        let mul_lo = _mm_srli_epi16(_mm_add_epi16(t_lo, _mm_srli_epi16(t_lo, 8)), 8);
        let out_lo = _mm_add_epi16(src_lo, mul_lo);

        let d_hi = _mm_unpackhi_epi8(d, zero);
        let t_hi = _mm_add_epi16(_mm_mullo_epi16(d_hi, inv), bias);
        let mul_hi = _mm_srli_epi16(_mm_add_epi16(t_hi, _mm_srli_epi16(t_hi, 8)), 8);
        let out_hi = _mm_add_epi16(src_lo, mul_hi);

        let packed = _mm_packus_epi16(out_lo, out_hi);
        unsafe { _mm_storeu_si128(ptr, packed) };
        offset += 16;
    }
    for chunk in dst[offset..].as_chunks_mut::<4>().0 {
        blend_pixel_u8(chunk, sb, sg, sr, sa);
    }
}

/// Checks whether a pair of triangles forms an axis-aligned rectangle with axis-aligned UVs.
fn detect_axis_aligned_quad(
    v0: Vertex,
    v1: Vertex,
    v2: Vertex,
    v3: Vertex,
    v4: Vertex,
    v5: Vertex,
) -> Option<(Rect, Rect, Color32, bool)> {
    // Only accelerate uniform-color quads (matches all egui text glyphs, solid rects, and avatars).
    let color = v0.color;
    for v in [v1, v2, v3, v4, v5] {
        if v.color != color {
            return None;
        }
    }
    let pts = [v0, v1, v2, v3, v4, v5];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_u = f32::INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for p in pts {
        min_x = min_x.min(p.pos.x);
        min_y = min_y.min(p.pos.y);
        max_x = max_x.max(p.pos.x);
        max_y = max_y.max(p.pos.y);
        min_u = min_u.min(p.uv.x);
        min_v = min_v.min(p.uv.y);
        max_u = max_u.max(p.uv.x);
        max_v = max_v.max(p.uv.y);
    }
    let dx = max_x - min_x;
    let dy = max_y - min_y;
    if dx <= 1e-4 || dy <= 1e-4 {
        return None;
    }
    // Verify every vertex sits on a corner with monotonically matching (u, v) (no rotation/flip).
    let eps = 1e-4;
    let du = max_u - min_u;
    let dv = max_v - min_v;
    for p in pts {
        let on_x = (p.pos.x - min_x).abs() <= eps || (p.pos.x - max_x).abs() <= eps;
        let on_y = (p.pos.y - min_y).abs() <= eps || (p.pos.y - max_y).abs() <= eps;
        if !(on_x && on_y) {
            return None;
        }
        let exp_u = if (p.pos.x - min_x).abs() <= eps {
            min_u
        } else {
            max_u
        };
        let exp_v = if (p.pos.y - min_y).abs() <= eps {
            min_v
        } else {
            max_v
        };
        if (p.uv.x - exp_u).abs() > eps || (p.uv.y - exp_v).abs() > eps {
            return None;
        }
    }
    // Ensure both triangles actually cover opposite halves of the rectangle (not duplicate halves).
    let expected_area = dx * dy;
    let a0 = edge(
        v0.pos.x, v0.pos.y, v1.pos.x, v1.pos.y, v2.pos.x, v2.pos.y,
    )
    .abs();
    let a1 = edge(
        v3.pos.x, v3.pos.y, v4.pos.x, v4.pos.y, v5.pos.x, v5.pos.y,
    )
    .abs();
    let area_tol = 1e-3 * expected_area.max(1.0);
    if (a0 - expected_area).abs() > area_tol || (a1 - expected_area).abs() > area_tol {
        return None;
    }
    let c0x = v0.pos.x + v1.pos.x + v2.pos.x;
    let c0y = v0.pos.y + v1.pos.y + v2.pos.y;
    let c1x = v3.pos.x + v4.pos.x + v5.pos.x;
    let c1y = v3.pos.y + v4.pos.y + v5.pos.y;
    if (c0x - c1x).abs() <= 1e-3 && (c0y - c1y).abs() <= 1e-3 {
        return None;
    }
    let pos_rect = Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y));
    let uv_rect = Rect::from_min_max(Pos2::new(min_u, min_v), Pos2::new(max_u, max_v));
    let is_solid_uv = du <= 1e-6 && dv <= 1e-6;
    Some((pos_rect, uv_rect, color, is_solid_uv))
}

fn is_solid_white_uv(uv: Pos2, tex: Option<&SwTexture>) -> bool {
    let Some(t) = tex else {
        return true;
    };
    uv.x == 0.0 && uv.y == 0.0 && t.pixels.first() == Some(&Color32::WHITE)
}

fn raster_mesh_fast(
    fb: &mut [u8],
    fb_width: usize,
    ppp: f32,
    clip: PxRect,
    mesh: &Mesh,
    tex: Option<&SwTexture>,
) {
    let tris = mesh.indices.as_chunks::<3>().0;
    let mut i = 0;
    while i < tris.len() {
        if i + 1 < tris.len() {
            let t0 = tris[i];
            let t1 = tris[i + 1];
            let v0 = mesh.vertices[t0[0] as usize];
            let v1 = mesh.vertices[t0[1] as usize];
            let v2 = mesh.vertices[t0[2] as usize];
            let v3 = mesh.vertices[t1[0] as usize];
            let v4 = mesh.vertices[t1[1] as usize];
            let v5 = mesh.vertices[t1[2] as usize];
            if let Some((pos_rect, uv_rect, color, is_solid_uv)) =
                detect_axis_aligned_quad(v0, v1, v2, v3, v4, v5)
            {
                let ix_min = snap_subpx(pos_rect.min.x * ppp);
                let iy_min = snap_subpx(pos_rect.min.y * ppp);
                let ix_max = snap_subpx(pos_rect.max.x * ppp);
                let iy_max = snap_subpx(pos_rect.max.y * ppp);
                if ix_max > ix_min && iy_max > iy_min {
                    let aligned_x0 = subpx_to_pixel_bound(ix_min).max(clip.x0 as i64) as usize;
                    let aligned_y0 = subpx_to_pixel_bound(iy_min).max(clip.y0 as i64) as usize;
                    let aligned_x1 = subpx_to_pixel_bound(ix_max)
                        .max(0)
                        .min(clip.x1 as i64) as usize;
                    let aligned_y1 = subpx_to_pixel_bound(iy_max)
                        .max(0)
                        .min(clip.y1 as i64) as usize;
                    let px_min_x = ix_min as f32 / SUBPX_SCALE;
                    let px_min_y = iy_min as f32 / SUBPX_SCALE;
                    let px_max_x = ix_max as f32 / SUBPX_SCALE;
                    let px_max_y = iy_max as f32 / SUBPX_SCALE;
                    if aligned_x0 < aligned_x1 && aligned_y0 < aligned_y1 {
                    if is_solid_uv {
                        let (sr, sg, sb, sa) = if is_solid_white_uv(uv_rect.min, tex) {
                            (color.r(), color.g(), color.b(), color.a())
                        } else {
                            let t = tex.map_or([1.0, 1.0, 1.0, 1.0], |tx| {
                                tx.sample_bilinear_f32(uv_rect.min)
                            });
                            (
                                ((t[0] * color.r() as f32).clamp(0.0, 255.0) + 0.5) as u8,
                                ((t[1] * color.g() as f32).clamp(0.0, 255.0) + 0.5) as u8,
                                ((t[2] * color.b() as f32).clamp(0.0, 255.0) + 0.5) as u8,
                                ((t[3] * color.a() as f32).clamp(0.0, 255.0) + 0.5) as u8,
                            )
                        };
                        for y in aligned_y0..aligned_y1 {
                            let start = (y * fb_width + aligned_x0) * 4;
                            let end = (y * fb_width + aligned_x1) * 4;
                            blend_solid_span(&mut fb[start..end], sb, sg, sr, sa);
                        }
                    } else {
                        let inv_w = 1.0 / (px_max_x - px_min_x);
                        let inv_h = 1.0 / (px_max_y - px_min_y);
                        let du_dx = uv_rect.width() * inv_w;
                        let dv_dy = uv_rect.height() * inv_h;
                        let cr_f = color.r() as f32 / 255.0;
                        let cg_f = color.g() as f32 / 255.0;
                        let cb_f = color.b() as f32 / 255.0;
                        let ca_f = color.a() as f32 / 255.0;
                        for y in aligned_y0..aligned_y1 {
                            let v = uv_rect.min.y + ((y as f32 + 0.5) - px_min_y) * dv_dy;
                            let mut off = (y * fb_width + aligned_x0) * 4;
                            for x in aligned_x0..aligned_x1 {
                                let u = uv_rect.min.x + ((x as f32 + 0.5) - px_min_x) * du_dx;
                                let t = tex.map_or([1.0, 1.0, 1.0, 1.0], |tx| {
                                    tx.sample_bilinear_f32(Pos2::new(u, v))
                                });
                                let sa = t[3] * ca_f;
                                if sa > 0.0 {
                                    let sr = t[0] * cr_f;
                                    let sg = t[1] * cg_f;
                                    let sb = t[2] * cb_f;
                                    let inv_a = 1.0 - sa;
                                    let db = fb[off] as f32 / 255.0;
                                    let dg = fb[off + 1] as f32 / 255.0;
                                    let dr = fb[off + 2] as f32 / 255.0;
                                    let da = fb[off + 3] as f32 / 255.0;
                                    fb[off] = ((sb + db * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                    fb[off + 1] = ((sg + dg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                    fb[off + 2] = ((sr + dr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                    fb[off + 3] = ((sa + da * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                }
                                off += 4;
                            }
                        }
                    }
                    i += 2;
                    continue;
                    }
                }
            }
        }
        let t = tris[i];
        raster_triangle_fast(
            fb,
            fb_width,
            ppp,
            clip,
            mesh.vertices[t[0] as usize],
            mesh.vertices[t[1] as usize],
            mesh.vertices[t[2] as usize],
            tex,
        );
        i += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_triangle_fast(
    fb: &mut [u8],
    fb_width: usize,
    ppp: f32,
    clip: PxRect,
    v0: Vertex,
    mut v1: Vertex,
    mut v2: Vertex,
    tex: Option<&SwTexture>,
) {
    let (ix0, iy0) = (snap_subpx(v0.pos.x * ppp), snap_subpx(v0.pos.y * ppp));
    let (mut ix1, mut iy1) = (snap_subpx(v1.pos.x * ppp), snap_subpx(v1.pos.y * ppp));
    let (mut ix2, mut iy2) = (snap_subpx(v2.pos.x * ppp), snap_subpx(v2.pos.y * ppp));
    let mut area = edge_i64(ix0, iy0, ix1, iy1, ix2, iy2);
    if area == 0 {
        return;
    }
    if area < 0 {
        std::mem::swap(&mut v1, &mut v2);
        std::mem::swap(&mut ix1, &mut ix2);
        std::mem::swap(&mut iy1, &mut iy2);
        area = -area;
    }
    let inv_area = 1.0 / (area as f32);

    let bias0: i64 = if is_top_left_i64(ix1, iy1, ix2, iy2) { 0 } else { -1 };
    let bias1: i64 = if is_top_left_i64(ix2, iy2, ix0, iy0) { 0 } else { -1 };
    let bias2: i64 = if is_top_left_i64(ix0, iy0, ix1, iy1) { 0 } else { -1 };

    let min_x = subpx_to_pixel_bound(ix0.min(ix1).min(ix2))
        .max(clip.x0 as i64) as usize;
    let min_y = subpx_to_pixel_bound(iy0.min(iy1).min(iy2))
        .max(clip.y0 as i64) as usize;
    let max_x = subpx_to_pixel_bound(ix0.max(ix1).max(ix2))
        .max(0)
        .min(clip.x1 as i64) as usize;
    let max_y = subpx_to_pixel_bound(iy0.max(iy1).max(iy2))
        .max(0)
        .min(clip.y1 as i64) as usize;
    if min_x >= max_x || min_y >= max_y {
        return;
    }

    let de0_dx = (iy2 - iy1) * SUBPX_STEP;
    let de0_dy = -(ix2 - ix1) * SUBPX_STEP;
    let de1_dx = (iy0 - iy2) * SUBPX_STEP;
    let de1_dy = -(ix0 - ix2) * SUBPX_STEP;
    let de2_dx = (iy1 - iy0) * SUBPX_STEP;
    let de2_dy = -(ix1 - ix0) * SUBPX_STEP;

    let start_px = min_x as i64 * SUBPX_STEP + SUBPX_HALF;
    let start_py = min_y as i64 * SUBPX_STEP + SUBPX_HALF;
    let mut row_e0 = edge_i64(ix1, iy1, ix2, iy2, start_px, start_py) + bias0;
    let mut row_e1 = edge_i64(ix2, iy2, ix0, iy0, start_px, start_py) + bias1;
    let mut row_e2 = edge_i64(ix0, iy0, ix1, iy1, start_px, start_py) + bias2;

    let uniform_color = v0.color == v1.color && v0.color == v2.color;
    let solid_tex = is_solid_white_uv(v0.uv, tex)
        && is_solid_white_uv(v1.uv, tex)
        && is_solid_white_uv(v2.uv, tex);

    if uniform_color && solid_tex {
        let sb = v0.color.b();
        let sg = v0.color.g();
        let sr = v0.color.r();
        let sa = v0.color.a();
        if sa == 0 {
            return;
        }
        for y in min_y..max_y {
            let mut e0 = row_e0;
            let mut e1 = row_e1;
            let mut e2 = row_e2;
            let mut span_start: Option<usize> = None;
            for x in min_x..max_x {
                let inside = (e0 | e1 | e2) >= 0;
                match (span_start, inside) {
                    (None, true) => span_start = Some(x),
                    (Some(s), false) => {
                        let off0 = (y * fb_width + s) * 4;
                        let off1 = (y * fb_width + x) * 4;
                        blend_solid_span(&mut fb[off0..off1], sb, sg, sr, sa);
                        span_start = None;
                    }
                    _ => {}
                }
                e0 += de0_dx;
                e1 += de1_dx;
                e2 += de2_dx;
            }
            if let Some(s) = span_start {
                let off0 = (y * fb_width + s) * 4;
                let off1 = (y * fb_width + max_x) * 4;
                blend_solid_span(&mut fb[off0..off1], sb, sg, sr, sa);
            }
            row_e0 += de0_dy;
            row_e1 += de1_dy;
            row_e2 += de2_dy;
        }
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

    for y in min_y..max_y {
        let mut e0 = row_e0;
        let mut e1 = row_e1;
        let mut e2 = row_e2;
        let mut off = (y * fb_width + min_x) * 4;
        for _ in min_x..max_x {
            if (e0 | e1 | e2) >= 0 {
                let w0 = (e0 - bias0) as f32 * inv_area;
                let w1 = (e1 - bias1) as f32 * inv_area;
                let w2 = (e2 - bias2) as f32 * inv_area;
                let t = if solid_tex {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    let u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
                    let v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
                    tex.map_or([1.0, 1.0, 1.0, 1.0], |tx| {
                        tx.sample_bilinear_f32(Pos2::new(u, v))
                    })
                };
                let (sr, sg, sb, sa) = if uniform_color {
                    (t[0] * c0[0], t[1] * c0[1], t[2] * c0[2], t[3] * c0[3])
                } else {
                    (
                        t[0] * (c0[0] * w0 + c1[0] * w1 + c2[0] * w2),
                        t[1] * (c0[1] * w0 + c1[1] * w1 + c2[1] * w2),
                        t[2] * (c0[2] * w0 + c1[2] * w1 + c2[2] * w2),
                        t[3] * (c0[3] * w0 + c1[3] * w1 + c2[3] * w2),
                    )
                };
                if sa > 0.0 {
                    let inv_a = 1.0 - sa;
                    let db = fb[off] as f32 / 255.0;
                    let dg = fb[off + 1] as f32 / 255.0;
                    let dr = fb[off + 2] as f32 / 255.0;
                    let da = fb[off + 3] as f32 / 255.0;
                    fb[off] = ((sb + db * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    fb[off + 1] = ((sg + dg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    fb[off + 2] = ((sr + dr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    fb[off + 3] = ((sa + da * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
            e0 += de0_dx;
            e1 += de1_dx;
            e2 += de2_dx;
            off += 4;
        }
        row_e0 += de0_dy;
        row_e1 += de1_dy;
        row_e2 += de2_dy;
    }
}

fn build_state(ctx: &egui::Context, variant: Variant, with_textures: bool) -> (Option<UiState>, usize) {
    apply_theme(ctx);
    let mut installed = 0;
    let state = match variant {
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
            if with_textures {
                installed = fixtures::install_demo_textures(ctx, &mut s);
            }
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
            if with_textures {
                installed = fixtures::install_demo_textures(ctx, &mut s);
            }
            Some(s)
        }
    };
    (state, installed)
}

fn render_one_frame(
    mode: Mode,
    ctx: &egui::Context,
    painter: &mut SwPainter,
    state: &mut Option<UiState>,
    fb: &mut [u8],
    logical_size: Vec2,
    ppp: f32,
) -> (RasterStats, f64) {
    render_one_frame_at(mode, ctx, painter, state, fb, logical_size, ppp, None)
}

#[allow(clippy::too_many_arguments)]
fn render_one_frame_at(
    mode: Mode,
    ctx: &egui::Context,
    painter: &mut SwPainter,
    state: &mut Option<UiState>,
    fb: &mut [u8],
    logical_size: Vec2,
    ppp: f32,
    time_s: Option<f64>,
) -> (RasterStats, f64) {
    let raw = RawInput {
        time: time_s,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, logical_size)),
        ..Default::default()
    };
    ctx.set_pixels_per_point(ppp);
    let ui_t0 = Instant::now();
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
    let ui_ms = ui_t0.elapsed().as_secs_f64() * 1000.0;
    painter.apply_set(&out.textures_delta);
    let clipped = ctx.tessellate(out.shapes, out.pixels_per_point);
    let fb_w = (logical_size.x * ppp).round() as usize;
    let fb_h = (logical_size.y * ppp).round() as usize;
    let stats = painter.paint_with_mode(mode, fb, fb_w, fb_h, ppp, &clipped);
    painter.apply_free(&out.textures_delta);
    (stats, ui_ms)
}

type DiffResult = (u8, f64, usize, (usize, usize, [u8; 4], [u8; 4]));

fn diff_framebuffers(reference: &[u8], candidate: &[u8], fb_w: usize) -> DiffResult {
    assert_eq!(reference.len(), candidate.len());
    let mut max_diff = 0u8;
    let mut sq_sum = 0.0_f64;
    let mut diff_px = 0usize;
    let mut worst = (0usize, 0usize, [0u8; 4], [0u8; 4]);
    for (idx, (a, b)) in reference
        .as_chunks::<4>()
        .0
        .iter()
        .zip(candidate.as_chunks::<4>().0.iter())
        .enumerate()
    {
        let mut px_diff = false;
        for c in 0..4 {
            let d = a[c].abs_diff(b[c]);
            if d > max_diff {
                max_diff = d;
                worst = (idx % fb_w, idx / fb_w, *a, *b);
            }
            if d > 0 {
                px_diff = true;
            }
            sq_sum += f64::from(d) * f64::from(d);
        }
        if px_diff {
            diff_px += 1;
        }
    }
    let rmse = (sq_sum / (reference.len() as f64)).sqrt();
    (max_diff, rmse, diff_px, worst)
}

fn save_bgra_png(path: &std::path::Path, bgra: &[u8], w: usize, h: usize) -> Result<(), String> {
    let mut rgba = vec![0u8; bgra.len()];
    for (src, dst) in bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = src[3];
        if a == 0 {
            *dst = [0, 0, 0, 0];
        } else {
            let af = a as f32 / 255.0;
            dst[0] = ((src[2] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            dst[1] = ((src[1] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            dst[2] = ((src[0] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            dst[3] = a;
        }
    }
    image::save_buffer(
        path,
        &rgba,
        w as u32,
        h as u32,
        image::ColorType::Rgba8,
    )
    .map_err(|e| format!("failed to write PNG {}: {e}", path.display()))
}

#[derive(Serialize)]
struct ParityRow {
    ppp: f32,
    mode: String,
    fb_px: [usize; 2],
    textures_count: usize,
    cold_ms: f64,
    static_ms: f64,
    dynamic_1hz_ms: f64,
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
    width: f32,
    height: f32,
    dump_png: Option<&PathBuf>,
    json_out: Option<&PathBuf>,
) -> Result<(), String> {
    if let Some(dir) = dump_png {
        fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    }

    let logical = Vec2::new(width, height);
    let modes = [
        Mode::Scalar,
        Mode::Simd,
        Mode::SimdDirty,
        Mode::SimdStatic,
        Mode::SimdAll,
    ];
    let mut rows = Vec::new();

    for ppp in [1.0_f32, 1.25, 1.5] {
        let fb_w = (width * ppp).round() as usize;
        let fb_h = (height * ppp).round() as usize;

        // Capture ground-truth scalar frames (cold/settled, static, and 1 Hz dynamic update)
        // using identical deterministic timestamps across reference and every candidate mode.
        let (ref_cold, ref_static, ref_dyn, ref_tex_count, ref_atlas) = {
            let ctx = egui::Context::default();
            let (mut state, installed) = build_state(&ctx, Variant::FullDemo, true);
            assert_eq!(installed, 19, "expected exact 19 demo texture fixtures");
            let mut painter = SwPainter::default();
            let mut fb = vec![0u8; fb_w * fb_h * 4];
            // Warm up 2 frames so egui layout & font atlas settle identically across modes.
            let _ = render_one_frame_at(Mode::Scalar, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(0.0));
            let _ = render_one_frame_at(Mode::Scalar, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(1.0));
            let _ = render_one_frame_at(Mode::Scalar, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(2.0));
            let cold = fb.clone();
            let _ = render_one_frame_at(Mode::Scalar, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(2.0));
            let static_fb = fb.clone();
            if let Some(s) = &mut state {
                s.now_utc = s.now_utc.saturating_add(1);
            }
            let _ = render_one_frame_at(Mode::Scalar, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(3.0));
            let dyn_fb = fb;
            let (atlas, _) = painter.font_atlas_info();
            (cold, static_fb, dyn_fb, painter.textures.len(), atlas)
        };

        // Check transparent corners and non-zero ink on reference.
        let corners_zero = ref_cold[3] == 0
            && ref_cold[(fb_w - 1) * 4 + 3] == 0
            && ref_cold[((fb_h - 1) * fb_w) * 4 + 3] == 0
            && ref_cold[(fb_h * fb_w - 1) * 4 + 3] == 0;
        if !corners_zero {
            return Err(format!("outer corner not transparent at ppp={ppp}"));
        }
        if let Some(dir) = dump_png {
            let tag = (ppp * 100.0).round() as u32;
            save_bgra_png(&dir.join(format!("scalar_{tag}.png")), &ref_cold, fb_w, fb_h)?;
        }

        for mode in modes {
            let ctx = egui::Context::default();
            let (mut state, _) = build_state(&ctx, Variant::FullDemo, true);
            let mut painter = SwPainter::default();
            let mut fb = vec![0u8; fb_w * fb_h * 4];
            // Warm up 2 frames so layout & font atlas match reference.
            let _ = render_one_frame_at(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(0.0));
            let _ = render_one_frame_at(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(1.0));
            // Force a fresh cold raster on the benchmarked frame (no prior cache shortcut).
            painter.reset_frame_caches();
            let (cold_stats, _) =
                render_one_frame_at(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(2.0));
            let (cold_max_diff, cold_rmse, _, cold_worst) = diff_framebuffers(&ref_cold, &fb, fb_w);

            // Second identical frame measures static-cache / dirty-rect steady cost (and primes prefix cache).
            let (static_stats, _) =
                render_one_frame_at(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(2.0));
            let (static_max_diff, _, _, static_worst) = diff_framebuffers(&ref_static, &fb, fb_w);

            // Third frame simulates a 1 Hz timestamp update (`now_utc += 1`).
            if let Some(s) = &mut state {
                s.now_utc = s.now_utc.saturating_add(1);
            }
            let (dyn_stats, _) =
                render_one_frame_at(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp, Some(3.0));
            let (dyn_max_diff, dyn_rmse, _, dyn_worst) = diff_framebuffers(&ref_dyn, &fb, fb_w);

            if mode == Mode::SimdAll
                && let Some(dir) = dump_png
            {
                let tag = (ppp * 100.0).round() as u32;
                save_bgra_png(&dir.join(format!("simd_all_{tag}.png")), &fb, fb_w, fb_h)?;
            }

            if cold_max_diff > 1 || static_max_diff > 1 || dyn_max_diff > 1 {
                return Err(format!(
                    "PARITY FAIL mode={} ppp={ppp}: max_diff cold={cold_max_diff} (worst={cold_worst:?}) static={static_max_diff} (worst={static_worst:?}) dyn={dyn_max_diff} (worst={dyn_worst:?})",
                    mode.as_str()
                ));
            }
            if cold_rmse > 0.25 || dyn_rmse > 0.25 {
                return Err(format!(
                    "RMSE FAIL mode={} ppp={ppp}: cold_rmse={cold_rmse:.4} dyn_rmse={dyn_rmse:.4}",
                    mode.as_str()
                ));
            }
            if cold_stats.nonzero_pixels == 0 {
                return Err(format!("zero pixels rendered for {}", mode.as_str()));
            }

            rows.push(ParityRow {
                ppp,
                mode: mode.as_str().to_owned(),
                fb_px: [fb_w, fb_h],
                textures_count: ref_tex_count,
                cold_ms: cold_stats.raster_ms,
                static_ms: static_stats.raster_ms,
                dynamic_1hz_ms: dyn_stats.raster_ms,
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

    let json = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
    if let Some(path) = json_out {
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
    font_atlas_px: Option<[usize; 2]>,
    font_atlas_bytes: usize,
    textures_count: usize,
    stats: RasterStats,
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
            for _ in 0..3 {
                let (s, _) =
                    render_one_frame(mode, &ctx, &mut painter, &mut state, &mut fb, logical, ppp);
                stats = s;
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
                mode: mode.as_str().to_owned(),
                with_textures,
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
        raster_ms: f64,
        dirty_rects: usize,
    }

    #[derive(Serialize)]
    struct RestoreEvent {
        cycle: u32,
        visible_confirmed: bool,
        restore_ui_ms: f64,
        restore_post_ulw_ms: f64,
        restore_post_present_ms: f64,
    }

    #[derive(Serialize)]
    struct Report {
        variant: String,
        mode: String,
        with_textures: bool,
        installed_fixture_textures: usize,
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
                       state: &mut Option<UiState>|
         -> (RasterStats, f64) {
            // SAFETY: `fb_ptr` points to a live `fb_w * fb_h * 4` byte DIB section.
            let fb = unsafe { std::slice::from_raw_parts_mut(fb_ptr, fb_w * fb_h * 4) };
            let (stats, ui_ms) = render_one_frame(mode, ctx, painter, state, fb, logical, ppp);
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
            (stats, ui_ms)
        };

        let frame_interval = Duration::from_secs_f64(1.0 / target_hz);
        let started = Instant::now();
        let mut next_frame = started + frame_interval;
        let mut last_sample = started - Duration::from_secs(10);
        let mut samples = Vec::new();
        let (mut last_stats, _) = present(&ctx, &mut painter, &mut state);
        let mut total_frames = 1u64;
        let mut steady_frames = 0u64;
        let mut steady_first_frame_ms = None;
        let mut steady_last_frame_ms = None;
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
                let (s, _) = present(&ctx, &mut painter, &mut state);
                last_stats = s;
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
                    dirty_rects: last_stats.dirty_rects,
                });
                last_sample = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(25));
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
            let (_, ui_ms) = present(&ctx, &mut painter, &mut state);
            let post_ulw_ms = t0.elapsed().as_secs_f64() * 1000.0;
            unsafe {
                let _ = DwmFlush();
            }
            let post_present_ms = t0.elapsed().as_secs_f64() * 1000.0;
            tray_restore_ui_latencies_ms.push(ui_ms);
            tray_restore_post_present_ms.push(post_present_ms);
            tray_restore_events.push(RestoreEvent {
                cycle: cycle + 1,
                visible_confirmed,
                restore_ui_ms: ui_ms,
                restore_post_ulw_ms: post_ulw_ms,
                restore_post_present_ms: post_present_ms,
            });
        }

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
            "--dump-png" => dump_png = Some(PathBuf::from(next()?)),
            "--json-out" => json_out = Some(PathBuf::from(next()?)),
            other => return Err(format!("unknown flag: {other}").into()),
        }
    }

    if !(target_hz.is_finite() && target_hz > 0.0) {
        return Err("--target-hz must be finite and > 0".into());
    }

    if parity_check {
        run_parity_check(width, height, dump_png.as_ref(), json_out.as_ref())?;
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
        );
        Err("Live layered window mode requires Windows; pass --headless-check or --parity-check on Linux.".into())
    }
}
