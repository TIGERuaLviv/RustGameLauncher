//! Shared zero-GPU software-2D rasterizer for `egui` / `epaint` benchmarks and parity tests.
//!
//! Deliberately avoids importing `eframe`, `glow`, or `egui_glow` so `mem_proto_sw2d` stays
//! completely free of GPU/driver initialization.

#![allow(dead_code)]

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::Instant;

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, Vertex};
use egui::{
    Color32, Pos2, RawInput, Rect, TextureFilter, TextureId, TextureOptions, TextureWrapMode,
    TexturesDelta, Vec2,
};
use serde::Serialize;

use crate::fixtures;
use steam_pulse::config::{AppConfig, Language, WidgetHeightMode, WindowPinMode};
use steam_pulse::ui::theme::apply_theme;
use steam_pulse::ui::{UiState, render_root_ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Scalar,
    Simd,
    SimdDirty,
    SimdStatic,
    SimdAll,
}

impl Mode {
    pub fn parse(s: &str) -> Result<Self, String> {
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Simd => "simd",
            Self::SimdDirty => "simd_dirty",
            Self::SimdStatic => "simd_static",
            Self::SimdAll => "simd_all",
        }
    }

    pub fn use_dirty(self) -> bool {
        matches!(self, Self::SimdDirty | Self::SimdAll)
    }

    pub fn use_static(self) -> bool {
        matches!(self, Self::SimdStatic | Self::SimdAll)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Minimal,
    CompactDemo,
    FullDemo,
}

impl Variant {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "minimal" => Ok(Self::Minimal),
            "compact_demo" => Ok(Self::CompactDemo),
            "full_demo" => Ok(Self::FullDemo),
            other => Err(format!(
                "unknown --variant '{other}' (expected minimal|compact_demo|full_demo)"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "sw2d_minimal",
            Self::CompactDemo => "sw2d_compact_demo",
            Self::FullDemo => "sw2d_full_demo",
        }
    }
}

#[derive(Clone, Debug)]
pub struct MipLevel {
    pub width: usize,
    pub height: usize,
    /// Premultiplied sRGBA texels matching `egui::ColorImage`.
    pub pixels: Vec<Color32>,
}

#[derive(Clone, Debug)]
pub struct SwTexture {
    pub options: TextureOptions,
    pub generation: u64,
    pub levels: Vec<MipLevel>,
}

impl Default for SwTexture {
    fn default() -> Self {
        Self {
            options: TextureOptions::LINEAR,
            generation: 0,
            levels: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SamplingPlan {
    Single {
        level: usize,
        filter: TextureFilter,
    },
    Trilinear {
        l0: usize,
        l1: usize,
        t: f32,
        filter: TextureFilter,
    },
}

#[inline]
fn mirror_unit(u: f32) -> f32 {
    let t = u.rem_euclid(2.0);
    if t > 1.0 { 2.0 - t } else { t }
}

#[inline]
fn texel_rgba_f32(level: &MipLevel, x: usize, y: usize) -> [f32; 4] {
    let c = level.pixels[y * level.width + x];
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    ]
}

#[inline]
fn linear_indices_1d(u: f32, size: usize, wrap: TextureWrapMode) -> (usize, usize, f32) {
    if size <= 1 {
        return (0, 0, 0.0);
    }
    let max_i = (size - 1) as f32;
    match wrap {
        TextureWrapMode::ClampToEdge => {
            let f = (u * size as f32 - 0.5).clamp(0.0, max_i);
            let i0 = f.floor() as usize;
            let i1 = (i0 + 1).min(size - 1);
            (i0, i1, f - i0 as f32)
        }
        TextureWrapMode::Repeat => {
            let wrapped = u.rem_euclid(1.0);
            let f = wrapped * size as f32 - 0.5;
            let fl = f.floor();
            let i0 = fl as isize;
            let sz = size as isize;
            let x0 = i0.rem_euclid(sz) as usize;
            let x1 = (i0 + 1).rem_euclid(sz) as usize;
            (x0, x1, f - fl)
        }
        TextureWrapMode::MirroredRepeat => {
            let mirrored = mirror_unit(u);
            let f = (mirrored * size as f32 - 0.5).clamp(0.0, max_i);
            let i0 = f.floor() as usize;
            let i1 = (i0 + 1).min(size - 1);
            (i0, i1, f - i0 as f32)
        }
    }
}

#[inline]
fn nearest_index_1d(u: f32, size: usize, wrap: TextureWrapMode) -> usize {
    if size <= 1 {
        return 0;
    }
    let max_i = (size - 1) as f32;
    let mapped = match wrap {
        TextureWrapMode::ClampToEdge => u,
        TextureWrapMode::Repeat => u.rem_euclid(1.0),
        TextureWrapMode::MirroredRepeat => mirror_unit(u),
    };
    (mapped * size as f32).floor().clamp(0.0, max_i) as usize
}

#[inline]
pub fn sample_level_bilinear(level: &MipLevel, uv: Pos2, wrap: TextureWrapMode) -> [f32; 4] {
    if level.width == 0 || level.height == 0 || level.pixels.is_empty() {
        return [1.0, 1.0, 1.0, 1.0];
    }
    let ux = if uv.x.is_finite() { uv.x } else { 0.0 };
    let uy = if uv.y.is_finite() { uv.y } else { 0.0 };
    let (x0, x1, tx, y0, y1, ty) = if wrap == TextureWrapMode::ClampToEdge {
        let max_x = (level.width - 1) as f32;
        let max_y = (level.height - 1) as f32;
        let fx = (ux * level.width as f32 - 0.5).clamp(0.0, max_x);
        let fy = (uy * level.height as f32 - 0.5).clamp(0.0, max_y);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(level.width - 1);
        let y1 = (y0 + 1).min(level.height - 1);
        (x0, x1, fx - x0 as f32, y0, y1, fy - y0 as f32)
    } else {
        let (x0, x1, tx) = linear_indices_1d(ux, level.width, wrap);
        let (y0, y1, ty) = linear_indices_1d(uy, level.height, wrap);
        (x0, x1, tx, y0, y1, ty)
    };
    let p00 = texel_rgba_f32(level, x0, y0);
    let p10 = texel_rgba_f32(level, x1, y0);
    let p01 = texel_rgba_f32(level, x0, y1);
    let p11 = texel_rgba_f32(level, x1, y1);
    let mut out = [0.0_f32; 4];
    for i in 0..4 {
        let top = p00[i] + (p10[i] - p00[i]) * tx;
        let bot = p01[i] + (p11[i] - p01[i]) * tx;
        out[i] = top + (bot - top) * ty;
    }
    out
}

#[inline]
pub fn sample_level_nearest(level: &MipLevel, uv: Pos2, wrap: TextureWrapMode) -> [f32; 4] {
    if level.width == 0 || level.height == 0 || level.pixels.is_empty() {
        return [1.0, 1.0, 1.0, 1.0];
    }
    let ux = if uv.x.is_finite() { uv.x } else { 0.0 };
    let uy = if uv.y.is_finite() { uv.y } else { 0.0 };
    let x = nearest_index_1d(ux, level.width, wrap);
    let y = nearest_index_1d(uy, level.height, wrap);
    texel_rgba_f32(level, x, y)
}

#[inline]
fn sample_level(
    level: &MipLevel,
    uv: Pos2,
    filter: TextureFilter,
    wrap: TextureWrapMode,
) -> [f32; 4] {
    match filter {
        TextureFilter::Linear => sample_level_bilinear(level, uv, wrap),
        TextureFilter::Nearest => sample_level_nearest(level, uv, wrap),
    }
}

/// Downsamples a single premultiplied RGBA mip level using an exact separable
/// area-weighted box filter (matches OpenGL `glGenerateMipmap` on both POT and NPOT sizes).
fn downsample_mip_level(prev: &MipLevel) -> MipLevel {
    let pw = prev.width;
    let ph = prev.height;
    let nw = (pw / 2).max(1);
    let nh = (ph / 2).max(1);

    // Horizontal pass in f32 premultiplied space to avoid double quantization.
    let mut horiz = vec![[0.0_f32; 4]; nw * ph];
    let inv_pw = 1.0 / pw as f32;
    let h_even = pw == nw * 2;
    for y in 0..ph {
        let src_row = y * pw;
        let dst_row = y * nw;
        if pw == 1 {
            let c = prev.pixels[src_row];
            horiz[dst_row] = [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32];
        } else if h_even {
            for x in 0..nw {
                let c0 = prev.pixels[src_row + x * 2];
                let c1 = prev.pixels[src_row + x * 2 + 1];
                horiz[dst_row + x] = [
                    0.5 * (c0.r() as f32 + c1.r() as f32),
                    0.5 * (c0.g() as f32 + c1.g() as f32),
                    0.5 * (c0.b() as f32 + c1.b() as f32),
                    0.5 * (c0.a() as f32 + c1.a() as f32),
                ];
            }
        } else {
            // Exact OpenGL 3-tap polyphase kernel for odd `pw = 2 * nw + 1`.
            for x in 0..nw {
                let w0 = (nw - x) as f32 * inv_pw;
                let w1 = nw as f32 * inv_pw;
                let w2 = (x + 1) as f32 * inv_pw;
                let c0 = prev.pixels[src_row + x * 2];
                let c1 = prev.pixels[src_row + x * 2 + 1];
                let c2 = prev.pixels[src_row + x * 2 + 2];
                horiz[dst_row + x] = [
                    w0 * c0.r() as f32 + w1 * c1.r() as f32 + w2 * c2.r() as f32,
                    w0 * c0.g() as f32 + w1 * c1.g() as f32 + w2 * c2.g() as f32,
                    w0 * c0.b() as f32 + w1 * c1.b() as f32 + w2 * c2.b() as f32,
                    w0 * c0.a() as f32 + w1 * c1.a() as f32 + w2 * c2.a() as f32,
                ];
            }
        }
    }

    // Vertical pass and single rounding into premultiplied `Color32`.
    let mut pixels = Vec::with_capacity(nw * nh);
    let inv_ph = 1.0 / ph as f32;
    let v_even = ph == nh * 2;
    for y in 0..nh {
        if ph == 1 {
            for p in horiz.iter().take(nw) {
                pixels.push(Color32::from_rgba_premultiplied(
                    (p[0] + 0.5).clamp(0.0, 255.0) as u8,
                    (p[1] + 0.5).clamp(0.0, 255.0) as u8,
                    (p[2] + 0.5).clamp(0.0, 255.0) as u8,
                    (p[3] + 0.5).clamp(0.0, 255.0) as u8,
                ));
            }
        } else if v_even {
            let r0 = (y * 2) * nw;
            let r1 = (y * 2 + 1) * nw;
            for x in 0..nw {
                let p0 = horiz[r0 + x];
                let p1 = horiz[r1 + x];
                pixels.push(Color32::from_rgba_premultiplied(
                    (0.5 * (p0[0] + p1[0]) + 0.5).clamp(0.0, 255.0) as u8,
                    (0.5 * (p0[1] + p1[1]) + 0.5).clamp(0.0, 255.0) as u8,
                    (0.5 * (p0[2] + p1[2]) + 0.5).clamp(0.0, 255.0) as u8,
                    (0.5 * (p0[3] + p1[3]) + 0.5).clamp(0.0, 255.0) as u8,
                ));
            }
        } else {
            // Exact OpenGL 3-tap polyphase kernel for odd `ph = 2 * nh + 1`.
            let w0 = (nh - y) as f32 * inv_ph;
            let w1 = nh as f32 * inv_ph;
            let w2 = (y + 1) as f32 * inv_ph;
            let r0 = (y * 2) * nw;
            let r1 = (y * 2 + 1) * nw;
            let r2 = (y * 2 + 2) * nw;
            for x in 0..nw {
                let p0 = horiz[r0 + x];
                let p1 = horiz[r1 + x];
                let p2 = horiz[r2 + x];
                pixels.push(Color32::from_rgba_premultiplied(
                    (w0 * p0[0] + w1 * p1[0] + w2 * p2[0] + 0.5).clamp(0.0, 255.0) as u8,
                    (w0 * p0[1] + w1 * p1[1] + w2 * p2[1] + 0.5).clamp(0.0, 255.0) as u8,
                    (w0 * p0[2] + w1 * p1[2] + w2 * p2[2] + 0.5).clamp(0.0, 255.0) as u8,
                    (w0 * p0[3] + w1 * p1[3] + w2 * p2[3] + 0.5).clamp(0.0, 255.0) as u8,
                ));
            }
        }
    }

    MipLevel {
        width: nw,
        height: nh,
        pixels,
    }
}

/// Builds the mipmap chain from `base`. Keeps only level 0 when `mipmap_mode` is `None`.
pub fn build_mip_levels(base: MipLevel, options: TextureOptions) -> Vec<MipLevel> {
    let mut levels = vec![base];
    if options.mipmap_mode.is_none() {
        return levels;
    }
    loop {
        let last = levels.last().expect("level 0 always present");
        if (last.width <= 1 && last.height <= 1) || last.pixels.is_empty() {
            break;
        }
        let next = downsample_mip_level(last);
        levels.push(next);
    }
    levels
}

impl SwTexture {
    pub fn from_base(
        width: usize,
        height: usize,
        pixels: Vec<Color32>,
        options: TextureOptions,
        generation: u64,
    ) -> Self {
        let base = MipLevel {
            width,
            height,
            pixels,
        };
        let levels = build_mip_levels(base, options);
        Self {
            options,
            generation,
            levels,
        }
    }

    pub fn rebuild_mips(&mut self) {
        if let Some(base) = self.levels.first().cloned() {
            self.levels = build_mip_levels(base, self.options);
        }
    }

    #[inline]
    pub fn base_width(&self) -> usize {
        self.levels.first().map_or(0, |l| l.width)
    }

    #[inline]
    pub fn base_height(&self) -> usize {
        self.levels.first().map_or(0, |l| l.height)
    }

    #[inline]
    pub fn base_bytes(&self) -> usize {
        self.levels.first().map_or(0, |l| l.pixels.len() * 4)
    }

    #[inline]
    pub fn mip_bytes(&self) -> usize {
        self.levels
            .iter()
            .skip(1)
            .map(|l| l.pixels.len() * 4)
            .sum()
    }

    #[inline]
    pub fn sample_bilinear_f32(&self, uv: Pos2) -> [f32; 4] {
        let Some(base) = self.levels.first() else {
            return [1.0, 1.0, 1.0, 1.0];
        };
        sample_level_bilinear(base, uv, self.options.wrap_mode)
    }

    #[inline]
    pub fn resolve_sampling_plan(&self, lod: f32, ignore_mipmaps: bool) -> SamplingPlan {
        if ignore_mipmaps || self.options.mipmap_mode.is_none() || self.levels.len() <= 1 {
            let filter = if lod <= 0.0 {
                self.options.magnification
            } else {
                self.options.minification
            };
            return SamplingPlan::Single { level: 0, filter };
        }
        if lod <= 0.0 {
            return SamplingPlan::Single {
                level: 0,
                filter: self.options.magnification,
            };
        }
        let max_level = self.levels.len() - 1;
        let clamped = lod.clamp(0.0, max_level as f32);
        match self.options.mipmap_mode {
            Some(TextureFilter::Nearest) => SamplingPlan::Single {
                level: (clamped.round() as usize).min(max_level),
                filter: self.options.minification,
            },
            Some(TextureFilter::Linear) => {
                let l0 = clamped.floor() as usize;
                let l1 = (l0 + 1).min(max_level);
                let t = clamped - l0 as f32;
                if l0 == l1 || t <= 1e-6 {
                    SamplingPlan::Single {
                        level: l0,
                        filter: self.options.minification,
                    }
                } else {
                    SamplingPlan::Trilinear {
                        l0,
                        l1,
                        t,
                        filter: self.options.minification,
                    }
                }
            }
            None => SamplingPlan::Single {
                level: 0,
                filter: self.options.minification,
            },
        }
    }

    #[inline]
    pub fn sample_with_plan(&self, uv: Pos2, plan: SamplingPlan) -> [f32; 4] {
        let wrap = self.options.wrap_mode;
        match plan {
            SamplingPlan::Single { level, filter } => {
                let Some(lvl) = self.levels.get(level) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                sample_level(lvl, uv, filter, wrap)
            }
            SamplingPlan::Trilinear { l0, l1, t, filter } => {
                let (Some(a), Some(b)) = (self.levels.get(l0), self.levels.get(l1)) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                let c0 = sample_level(a, uv, filter, wrap);
                let c1 = sample_level(b, uv, filter, wrap);
                [
                    c0[0] + (c1[0] - c0[0]) * t,
                    c0[1] + (c1[1] - c0[1]) * t,
                    c0[2] + (c1[2] - c0[2]) * t,
                    c0[3] + (c1[3] - c0[3]) * t,
                ]
            }
        }
    }

    #[inline]
    pub fn sample_lod(&self, uv: Pos2, lod: f32, ignore_mipmaps: bool) -> [f32; 4] {
        let plan = self.resolve_sampling_plan(lod, ignore_mipmaps);
        self.sample_with_plan(uv, plan)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl PxRect {
    pub fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let r = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (!r.is_empty()).then_some(r)
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn area(self) -> usize {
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

fn filter_code(f: TextureFilter) -> u8 {
    match f {
        TextureFilter::Nearest => 0,
        TextureFilter::Linear => 1,
    }
}

fn wrap_code(w: TextureWrapMode) -> u8 {
    match w {
        TextureWrapMode::ClampToEdge => 0,
        TextureWrapMode::Repeat => 1,
        TextureWrapMode::MirroredRepeat => 2,
    }
}

fn hash_texture_options(opts: TextureOptions, h: &mut FnvHasher) {
    filter_code(opts.magnification).hash(h);
    filter_code(opts.minification).hash(h);
    wrap_code(opts.wrap_mode).hash(h);
    match opts.mipmap_mode {
        None => 0u8.hash(h),
        Some(f) => (1u8, filter_code(f)).hash(h),
    }
}

fn hash_primitive(
    clipped: &ClippedPrimitive,
    textures: &HashMap<TextureId, SwTexture>,
    ignore_mipmaps: bool,
    ppp: f32,
    width: usize,
    height: usize,
) -> PrimSig {
    let mut h = FnvHasher::default();
    ignore_mipmaps.hash(&mut h);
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
            if let Some(t) = textures.get(&mesh.texture_id) {
                t.generation.hash(&mut h);
                hash_texture_options(t.options, &mut h);
            } else {
                0u64.hash(&mut h);
            }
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

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct TextureMemoryStats {
    pub textures_count: usize,
    pub mipmapped_textures_count: usize,
    pub base_texture_bytes: usize,
    pub mip_extra_bytes: usize,
    pub total_texture_bytes: usize,
    pub mip_overhead_pct: f64,
    pub font_atlas_px: Option<[usize; 2]>,
    pub font_atlas_bytes: usize,
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct RasterStats {
    pub primitives: usize,
    pub dirty_rects: usize,
    pub dirty_area_pct: f64,
    pub static_prefix_len: usize,
    pub static_cache_hit: bool,
    pub triangles: usize,
    pub vertices: usize,
    pub nonzero_pixels: usize,
    pub raster_ms: f64,
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct FrameTimings {
    pub ui_prep_ms: f64,
    pub raster_ms: f64,
    pub present_ms: f64,
    pub total_ms: f64,
}

pub struct SwPainter {
    pub textures: HashMap<TextureId, SwTexture>,
    pub ignore_mipmaps: bool,
    next_tex_generation: u64,
    prev_sigs: Vec<PrimSig>,
    prev_dims: (usize, usize, u32),
    static_layer: Vec<u8>,
    cached_prefix_len: usize,
    cached_prefix_sigs: Vec<PrimSig>,
}

impl Default for SwPainter {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            ignore_mipmaps: false,
            next_tex_generation: 1,
            prev_sigs: Vec::new(),
            prev_dims: (0, 0, 0),
            static_layer: Vec::new(),
            cached_prefix_len: 0,
            cached_prefix_sigs: Vec::new(),
        }
    }
}

impl SwPainter {
    fn alloc_generation(&mut self) -> u64 {
        let tex_gen = self.next_tex_generation;
        self.next_tex_generation = self.next_tex_generation.wrapping_add(1).max(1);
        tex_gen
    }

    pub fn reset_frame_caches(&mut self) {
        self.prev_sigs.clear();
        self.prev_dims = (0, 0, 0);
        self.static_layer.clear();
        self.cached_prefix_len = 0;
        self.cached_prefix_sigs.clear();
    }

    pub fn apply_set(&mut self, delta: &TexturesDelta) {
        for (&id, updates) in &delta.set {
            for image_delta in updates {
                self.apply_image_delta(id, image_delta);
            }
        }
    }

    pub fn apply_free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    pub fn apply_image_delta(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(img) = &delta.image;
        let [iw, ih] = img.resolution();
        let src_pixels = img.pixels();
        let next_gen = self.alloc_generation();

        if let Some([px, py]) = delta.pos {
            let tex = self.textures.entry(id).or_default();
            tex.options = delta.options;
            if tex.levels.is_empty() {
                let w = px + iw;
                let h = py + ih;
                tex.levels.push(MipLevel {
                    width: w,
                    height: h,
                    pixels: vec![Color32::TRANSPARENT; w * h],
                });
            }
            let base = &mut tex.levels[0];
            if base.width == 0 || base.height == 0 {
                base.width = px + iw;
                base.height = py + ih;
                base.pixels
                    .resize(base.width * base.height, Color32::TRANSPARENT);
            }
            for y in 0..ih {
                let dst_y = py + y;
                if dst_y >= base.height {
                    break;
                }
                for x in 0..iw {
                    let dst_x = px + x;
                    if dst_x >= base.width {
                        break;
                    }
                    base.pixels[dst_y * base.width + dst_x] = src_pixels[y * iw + x];
                }
            }
            if tex.options.mipmap_mode.is_some() {
                tex.rebuild_mips();
            } else {
                tex.levels.truncate(1);
            }
            tex.generation = next_gen;
        } else {
            let tex = SwTexture::from_base(iw, ih, src_pixels.to_vec(), delta.options, next_gen);
            self.textures.insert(id, tex);
        }
    }

    pub fn font_atlas_info(&self) -> (Option<[usize; 2]>, usize) {
        self.textures.get(&TextureId::default()).map_or((None, 0), |t| {
            t.levels
                .first()
                .map_or((None, 0), |l| (Some([l.width, l.height]), l.pixels.len() * 4))
        })
    }

    pub fn texture_memory_stats(&self) -> TextureMemoryStats {
        let mut base_texture_bytes = 0usize;
        let mut mip_extra_bytes = 0usize;
        let mut mipmapped_textures_count = 0usize;
        for tex in self.textures.values() {
            base_texture_bytes += tex.base_bytes();
            let mip = tex.mip_bytes();
            if mip > 0 {
                mipmapped_textures_count += 1;
                mip_extra_bytes += mip;
            }
        }
        let total_texture_bytes = base_texture_bytes + mip_extra_bytes;
        let mip_overhead_pct = if base_texture_bytes > 0 {
            (mip_extra_bytes as f64 / base_texture_bytes as f64) * 100.0
        } else {
            0.0
        };
        let (font_atlas_px, font_atlas_bytes) = self.font_atlas_info();
        TextureMemoryStats {
            textures_count: self.textures.len(),
            mipmapped_textures_count,
            base_texture_bytes,
            mip_extra_bytes,
            total_texture_bytes,
            mip_overhead_pct,
            font_atlas_px,
            font_atlas_bytes,
        }
    }

    pub fn paint_with_mode(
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
            .map(|p| hash_primitive(p, &self.textures, self.ignore_mipmaps, ppp, width, height))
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
                } else if mode.use_static() && !static_hit {
                    self.cached_prefix_len = 0;
                    self.cached_prefix_sigs.clear();
                }
            }
        }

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
                    raster_mesh_fast(fb, width, ppp, clip, mesh, tex, self.ignore_mipmaps);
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
                            self.ignore_mipmaps,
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

/// Matches `egui_glow::painter::set_clip_rect` scissor rounding.
pub fn clip_bounds(rect: Rect, ppp: f32, width: usize, height: usize) -> Option<PxRect> {
    let x0 = (rect.min.x * ppp).round().clamp(0.0, width as f32) as usize;
    let y0 = (rect.min.y * ppp).round().clamp(0.0, height as f32) as usize;
    let x1 = (rect.max.x * ppp).round().clamp(x0 as f32, width as f32) as usize;
    let y1 = (rect.max.y * ppp).round().clamp(y0 as f32, height as f32) as usize;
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

#[inline]
fn subpx_to_pixel_bound(subpx: i64) -> i64 {
    (subpx - SUBPX_HALF + (SUBPX_STEP - 1)).div_euclid(SUBPX_STEP)
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn compute_triangle_lod(
    tex: &SwTexture,
    v0_uv: Pos2,
    v1_uv: Pos2,
    v2_uv: Pos2,
    de0_dx: i64,
    de0_dy: i64,
    de1_dx: i64,
    de1_dy: i64,
    de2_dx: i64,
    de2_dy: i64,
    inv_area: f32,
) -> f32 {
    let bw = tex.base_width() as f32;
    let bh = tex.base_height() as f32;
    if bw <= 0.0 || bh <= 0.0 {
        return 0.0;
    }
    let dw0_dx = de0_dx as f32 * inv_area;
    let dw1_dx = de1_dx as f32 * inv_area;
    let dw2_dx = de2_dx as f32 * inv_area;
    let dw0_dy = de0_dy as f32 * inv_area;
    let dw1_dy = de1_dy as f32 * inv_area;
    let dw2_dy = de2_dy as f32 * inv_area;

    let du_dx = (v0_uv.x * dw0_dx + v1_uv.x * dw1_dx + v2_uv.x * dw2_dx) * bw;
    let dv_dx = (v0_uv.y * dw0_dx + v1_uv.y * dw1_dx + v2_uv.y * dw2_dx) * bh;
    let du_dy = (v0_uv.x * dw0_dy + v1_uv.x * dw1_dy + v2_uv.x * dw2_dy) * bw;
    let dv_dy = (v0_uv.y * dw0_dy + v1_uv.y * dw1_dy + v2_uv.y * dw2_dy) * bh;

    let rho_x = (du_dx * du_dx + dv_dx * dv_dx).sqrt();
    let rho_y = (du_dy * du_dy + dv_dy * dv_dy).sqrt();
    let rho = rho_x.max(rho_y);
    if rho > 0.0 { rho.log2() } else { 0.0 }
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
    ignore_mipmaps: bool,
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

    let min_x = subpx_to_pixel_bound(ix0.min(ix1).min(ix2)).max(clip.x0 as i64) as usize;
    let min_y = subpx_to_pixel_bound(iy0.min(iy1).min(iy2)).max(clip.y0 as i64) as usize;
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

    let plan = tex.map(|tx| {
        let lod = compute_triangle_lod(
            tx, v0.uv, v1.uv, v2.uv, de0_dx, de0_dy, de1_dx, de1_dy, de2_dx, de2_dy, inv_area,
        );
        tx.resolve_sampling_plan(lod, ignore_mipmaps)
    });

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
            let t = match (tex, plan) {
                (Some(tx), Some(p)) => tx.sample_with_plan(Pos2::new(u, v), p),
                _ => [1.0, 1.0, 1.0, 1.0],
            };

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

fn detect_axis_aligned_quad(
    v0: Vertex,
    v1: Vertex,
    v2: Vertex,
    v3: Vertex,
    v4: Vertex,
    v5: Vertex,
) -> Option<(Rect, Rect, Color32, bool)> {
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
    let expected_area = dx * dy;
    let a0 = edge(v0.pos.x, v0.pos.y, v1.pos.x, v1.pos.y, v2.pos.x, v2.pos.y).abs();
    let a1 = edge(v3.pos.x, v3.pos.y, v4.pos.x, v4.pos.y, v5.pos.x, v5.pos.y).abs();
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
    uv.x == 0.0
        && uv.y == 0.0
        && t.levels.len() == 1
        && t.levels[0].pixels.first() == Some(&Color32::WHITE)
}

#[allow(clippy::too_many_arguments)]
fn raster_mesh_fast(
    fb: &mut [u8],
    fb_width: usize,
    ppp: f32,
    clip: PxRect,
    mesh: &Mesh,
    tex: Option<&SwTexture>,
    ignore_mipmaps: bool,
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
                                    tx.sample_lod(uv_rect.min, 0.0, ignore_mipmaps)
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
                            let plan = tex.map(|tx| {
                                let rho_x = (du_dx * tx.base_width() as f32).abs();
                                let rho_y = (dv_dy * tx.base_height() as f32).abs();
                                let rho = rho_x.max(rho_y);
                                let lod = if rho > 0.0 { rho.log2() } else { 0.0 };
                                tx.resolve_sampling_plan(lod, ignore_mipmaps)
                            });
                            let cr_f = color.r() as f32 / 255.0;
                            let cg_f = color.g() as f32 / 255.0;
                            let cb_f = color.b() as f32 / 255.0;
                            let ca_f = color.a() as f32 / 255.0;
                            for y in aligned_y0..aligned_y1 {
                                let v = uv_rect.min.y + ((y as f32 + 0.5) - px_min_y) * dv_dy;
                                let mut off = (y * fb_width + aligned_x0) * 4;
                                for x in aligned_x0..aligned_x1 {
                                    let u = uv_rect.min.x + ((x as f32 + 0.5) - px_min_x) * du_dx;
                                    let t = match (tex, plan) {
                                        (Some(tx), Some(p)) => {
                                            tx.sample_with_plan(Pos2::new(u, v), p)
                                        }
                                        _ => [1.0, 1.0, 1.0, 1.0],
                                    };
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
                                        fb[off] =
                                            ((sb + db * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                        fb[off + 1] =
                                            ((sg + dg * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                        fb[off + 2] =
                                            ((sr + dr * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                                        fb[off + 3] =
                                            ((sa + da * inv_a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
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
            ignore_mipmaps,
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
    ignore_mipmaps: bool,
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

    let min_x = subpx_to_pixel_bound(ix0.min(ix1).min(ix2)).max(clip.x0 as i64) as usize;
    let min_y = subpx_to_pixel_bound(iy0.min(iy1).min(iy2)).max(clip.y0 as i64) as usize;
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

    let plan = if solid_tex {
        None
    } else {
        tex.map(|tx| {
            let lod = compute_triangle_lod(
                tx, v0.uv, v1.uv, v2.uv, de0_dx, de0_dy, de1_dx, de1_dy, de2_dx, de2_dy, inv_area,
            );
            tx.resolve_sampling_plan(lod, ignore_mipmaps)
        })
    };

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
                    match (tex, plan) {
                        (Some(tx), Some(p)) => tx.sample_with_plan(Pos2::new(u, v), p),
                        _ => [1.0, 1.0, 1.0, 1.0],
                    }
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

pub fn build_state(
    ctx: &egui::Context,
    variant: Variant,
    with_textures: bool,
) -> (Option<UiState>, usize) {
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

pub fn render_one_frame(
    mode: Mode,
    ctx: &egui::Context,
    painter: &mut SwPainter,
    state: &mut Option<UiState>,
    fb: &mut [u8],
    logical_size: Vec2,
    ppp: f32,
) -> (RasterStats, FrameTimings) {
    render_one_frame_at(mode, ctx, painter, state, fb, logical_size, ppp, None, Vec::new())
}

#[allow(clippy::too_many_arguments)]
pub fn render_one_frame_at(
    mode: Mode,
    ctx: &egui::Context,
    painter: &mut SwPainter,
    state: &mut Option<UiState>,
    fb: &mut [u8],
    logical_size: Vec2,
    ppp: f32,
    time_s: Option<f64>,
    events: Vec<egui::Event>,
) -> (RasterStats, FrameTimings) {
    let total_t0 = Instant::now();
    let raw = RawInput {
        time: time_s,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, logical_size)),
        events,
        ..Default::default()
    };
    ctx.set_pixels_per_point(ppp);
    let ui_t0 = Instant::now();
    let mut out = ctx.run_ui(raw, |ui| {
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
    let ui_prep_ms = ui_t0.elapsed().as_secs_f64() * 1000.0;

    let fb_w = (logical_size.x * ppp).round() as usize;
    let fb_h = (logical_size.y * ppp).round() as usize;
    let stats = painter.paint_with_mode(mode, fb, fb_w, fb_h, ppp, &clipped);
    painter.apply_free(&out.textures_delta);
    out.textures_delta.clear();
    let timings = FrameTimings {
        ui_prep_ms,
        raster_ms: stats.raster_ms,
        present_ms: 0.0,
        total_ms: total_t0.elapsed().as_secs_f64() * 1000.0,
    };
    (stats, timings)
}

#[derive(Clone, Debug, Serialize)]
pub struct RegionError {
    pub rmse: f64,
    pub max_diff: u8,
    pub pixels: usize,
    pub worst_px: Option<[usize; 2]>,
}

/// Converts a premultiplied BGRA framebuffer into premultiplied RGBA bytes.
pub fn bgra_to_rgba_premul(bgra: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; bgra.len()];
    for (src, dst) in bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
    {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    rgba
}

pub type DiffResult = (u8, f64, usize, (usize, usize, [u8; 4], [u8; 4]));

pub fn diff_framebuffers(
    reference: &[u8],
    candidate: &[u8],
    fb_w: usize,
) -> DiffResult {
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

/// Computes premultiplied RGBA RMSE & max_diff over the given pixel rects (deduplicated).
pub fn region_error_rgba(
    reference_rgba: &[u8],
    candidate_rgba: &[u8],
    fb_w: usize,
    fb_h: usize,
    rects: &[PxRect],
) -> RegionError {
    if rects.is_empty() || fb_w == 0 || fb_h == 0 {
        return RegionError {
            rmse: 0.0,
            max_diff: 0,
            pixels: 0,
            worst_px: None,
        };
    }
    let mut mask = vec![false; fb_w * fb_h];
    for r in rects {
        let x0 = r.x0.min(fb_w);
        let y0 = r.y0.min(fb_h);
        let x1 = r.x1.min(fb_w);
        let y1 = r.y1.min(fb_h);
        for y in y0..y1 {
            let row = y * fb_w;
            for x in x0..x1 {
                mask[row + x] = true;
            }
        }
    }
    let mut sq_sum = 0.0_f64;
    let mut max_diff = 0u8;
    let mut pixels = 0usize;
    let mut worst_px = None;
    for (idx, &hit) in mask.iter().enumerate() {
        if !hit {
            continue;
        }
        let off = idx * 4;
        pixels += 1;
        for c in 0..4 {
            let d = reference_rgba[off + c].abs_diff(candidate_rgba[off + c]);
            if d > max_diff {
                max_diff = d;
                worst_px = Some([idx % fb_w, idx / fb_w]);
            }
            sq_sum += f64::from(d) * f64::from(d);
        }
    }
    let rmse = if pixels > 0 {
        (sq_sum / (pixels * 4) as f64).sqrt()
    } else {
        0.0
    };
    RegionError {
        rmse,
        max_diff,
        pixels,
        worst_px,
    }
}

/// Computes premultiplied RGBA error restricted to semi-transparent edge pixels in `rects`
/// and counts premultiplied halo violations (`r > a || g > a || b > a`) in `candidate_rgba`.
pub fn edge_error_and_halos_rgba(
    reference_rgba: &[u8],
    candidate_rgba: &[u8],
    fb_w: usize,
    fb_h: usize,
    rects: &[PxRect],
) -> (RegionError, usize) {
    if rects.is_empty() || fb_w == 0 || fb_h == 0 {
        return (
            RegionError {
                rmse: 0.0,
                max_diff: 0,
                pixels: 0,
                worst_px: None,
            },
            0,
        );
    }
    let mut mask = vec![false; fb_w * fb_h];
    for r in rects {
        let x0 = r.x0.min(fb_w);
        let y0 = r.y0.min(fb_h);
        let x1 = r.x1.min(fb_w);
        let y1 = r.y1.min(fb_h);
        for y in y0..y1 {
            let row = y * fb_w;
            for x in x0..x1 {
                mask[row + x] = true;
            }
        }
    }
    let mut sq_sum = 0.0_f64;
    let mut max_diff = 0u8;
    let mut pixels = 0usize;
    let mut worst_px = None;
    let mut halos = 0usize;
    for (idx, &hit) in mask.iter().enumerate() {
        if !hit {
            continue;
        }
        let off = idx * 4;
        let ga = reference_rgba[off + 3];
        let sa = candidate_rgba[off + 3];
        if candidate_rgba[off] > sa
            || candidate_rgba[off + 1] > sa
            || candidate_rgba[off + 2] > sa
        {
            halos += 1;
        }
        if (ga > 0 && ga < 255) || (sa > 0 && sa < 255) {
            pixels += 1;
            for c in 0..4 {
                let d = reference_rgba[off + c].abs_diff(candidate_rgba[off + c]);
                if d > max_diff {
                    max_diff = d;
                    worst_px = Some([idx % fb_w, idx / fb_w]);
                }
                sq_sum += f64::from(d) * f64::from(d);
            }
        }
    }
    let rmse = if pixels > 0 {
        (sq_sum / (pixels * 4) as f64).sqrt()
    } else {
        0.0
    };
    (
        RegionError {
            rmse,
            max_diff,
            pixels,
            worst_px,
        },
        halos,
    )
}

/// Unpremultiplies a premultiplied RGBA buffer into straight RGBA bytes suitable for PNG display.
pub fn unpremultiply_rgba(premul_rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; premul_rgba.len()];
    for (src, dst) in premul_rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = src[3];
        if a == 0 {
            *dst = [0, 0, 0, 0];
        } else {
            let af = a as f32 / 255.0;
            dst[0] = ((src[0] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            dst[1] = ((src[1] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            dst[2] = ((src[2] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            dst[3] = a;
        }
    }
    out
}

pub fn save_bgra_png(path: &Path, bgra: &[u8], w: usize, h: usize) -> Result<(), String> {
    let premul_rgba = bgra_to_rgba_premul(bgra);
    save_rgba_png(path, &premul_rgba, w, h)
}

pub fn save_rgba_png(path: &Path, premul_rgba: &[u8], w: usize, h: usize) -> Result<(), String> {
    let straight = unpremultiply_rgba(premul_rgba);
    image::save_buffer(
        path,
        &straight,
        w as u32,
        h as u32,
        image::ColorType::Rgba8,
    )
    .map_err(|e| format!("failed to write PNG {}: {e}", path.display()))
}

pub fn make_diff_rgba(ref_rgba: &[u8], cand_rgba: &[u8], amp: u32) -> Vec<u8> {
    assert_eq!(ref_rgba.len(), cand_rgba.len());
    let mut out = vec![0u8; ref_rgba.len()];
    for ((a, b), dst) in ref_rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cand_rgba.as_chunks::<4>().0.iter())
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let dr = u32::from(a[0].abs_diff(b[0]));
        let dg = u32::from(a[1].abs_diff(b[1]));
        let db = u32::from(a[2].abs_diff(b[2]));
        let da = u32::from(a[3].abs_diff(b[3]));
        dst[0] = (dr.saturating_mul(amp)).min(255) as u8;
        dst[1] = (dg.saturating_mul(amp)).min(255) as u8;
        dst[2] = (db.saturating_mul(amp)).min(255) as u8;
        // Show alpha differences strongly in magenta-ish / visible opacity.
        dst[0] = ((u32::from(dst[0])) + da.saturating_mul(amp / 2)).min(255) as u8;
        dst[2] = ((u32::from(dst[2])) + da.saturating_mul(amp)).min(255) as u8;
        dst[3] = 255;
    }
    out
}

pub fn save_diff_png(
    path: &Path,
    ref_rgba: &[u8],
    cand_rgba: &[u8],
    w: usize,
    h: usize,
    amp: u32,
) -> Result<(), String> {
    let diff = make_diff_rgba(ref_rgba, cand_rgba, amp);
    image::save_buffer(path, &diff, w as u32, h as u32, image::ColorType::Rgba8)
        .map_err(|e| format!("failed to write diff PNG {}: {e}", path.display()))
}

pub fn save_side_by_side_png(
    path: &Path,
    glow_premul_rgba: &[u8],
    sw2d_premul_rgba: &[u8],
    w: usize,
    h: usize,
    amp: u32,
) -> Result<(), String> {
    let left = unpremultiply_rgba(glow_premul_rgba);
    let mid = unpremultiply_rgba(sw2d_premul_rgba);
    let right = make_diff_rgba(glow_premul_rgba, sw2d_premul_rgba, amp);
    let out_w = w * 3;
    let mut out = vec![0u8; out_w * h * 4];
    for y in 0..h {
        let src_off = y * w * 4;
        let row_bytes = w * 4;
        let dst_off = y * out_w * 4;
        out[dst_off..dst_off + row_bytes].copy_from_slice(&left[src_off..src_off + row_bytes]);
        out[dst_off + row_bytes..dst_off + row_bytes * 2]
            .copy_from_slice(&mid[src_off..src_off + row_bytes]);
        out[dst_off + row_bytes * 2..dst_off + row_bytes * 3]
            .copy_from_slice(&right[src_off..src_off + row_bytes]);
    }
    image::save_buffer(
        path,
        &out,
        out_w as u32,
        h as u32,
        image::ColorType::Rgba8,
    )
    .map_err(|e| format!("failed to write pair PNG {}: {e}", path.display()))
}

pub fn percentile_p95(vals: &mut [f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let idx = ((vals.len() - 1) as f64 * 0.95).ceil() as usize;
    vals[idx.min(vals.len() - 1)]
}
