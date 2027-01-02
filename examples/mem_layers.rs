//! Isolated layered Glow memory benchmark harness (Track B experiment).
//!
//! Compares rendering/UI layers at identical pixel dimensions, transparency, and DPI
//! without modifying production code, without forced working-set trimming, and with sanitized
//! JSON output containing `PROCESS_MEMORY_COUNTERS_EX2`, Rust allocator counters, measured
//! steady frame cadence, post-`swap_buffers` restore timings, and optional retention cooldown.

#[path = "common/fixtures.rs"]
mod fixtures;

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Vec2, ViewportCommand, pos2};
use serde::Serialize;
use steam_pulse::config::{
    AppConfig, Language, WidgetHeightMode, WidgetStyle, WindowPinMode,
};
use steam_pulse::platform::{WindowPlatform, default_window_platform};
use steam_pulse::ui::playtime_chart::render_playtime_section;
use steam_pulse::ui::theme::{
    BENTO_CARD_RADIUS, Palette, apply_theme, draw_liquid_glass_card, draw_liquid_glass_shell,
};
use steam_pulse::ui::widgets::activity_ring::draw_activity_ring;
use steam_pulse::ui::{UiState, icons, render_root_ui};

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

struct LocalMaxAtlasPlugin;

impl egui::Plugin for LocalMaxAtlasPlugin {
    fn debug_name(&self) -> &'static str {
        "mem_layers_max_texture_side_2k"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let capped = input.max_texture_side.map_or(2048, |s| s.min(2048));
        input.max_texture_side = Some(capped);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    MinimalGlow16k,
    MinimalGlow2k,
    ThemeFonts,
    PlatformVibrancy,
    UiCardsOnly,
    UiCardsChart,
    UiCardsChartShapes,
    CompactDemo,
    FullDemo,
    FullDemoTextures,
}

impl Variant {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "minimal_glow" | "minimal_glow_16k" => Ok(Self::MinimalGlow16k),
            "minimal_glow_2k" => Ok(Self::MinimalGlow2k),
            "theme_fonts" => Ok(Self::ThemeFonts),
            "platform_vibrancy" => Ok(Self::PlatformVibrancy),
            "ui_cards_only" => Ok(Self::UiCardsOnly),
            "ui_cards_chart" => Ok(Self::UiCardsChart),
            "ui_cards_chart_shapes" => Ok(Self::UiCardsChartShapes),
            "compact_demo" => Ok(Self::CompactDemo),
            "full_demo" => Ok(Self::FullDemo),
            "full_demo_textures" => Ok(Self::FullDemoTextures),
            other => Err(format!(
                "unknown --variant '{other}' (expected minimal_glow_16k|minimal_glow_2k|theme_fonts|platform_vibrancy|ui_cards_only|ui_cards_chart|ui_cards_chart_shapes|compact_demo|full_demo|full_demo_textures)"
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::MinimalGlow16k => "minimal_glow_16k",
            Self::MinimalGlow2k => "minimal_glow_2k",
            Self::ThemeFonts => "theme_fonts",
            Self::PlatformVibrancy => "platform_vibrancy",
            Self::UiCardsOnly => "ui_cards_only",
            Self::UiCardsChart => "ui_cards_chart",
            Self::UiCardsChartShapes => "ui_cards_chart_shapes",
            Self::CompactDemo => "compact_demo",
            Self::FullDemo => "full_demo",
            Self::FullDemoTextures => "full_demo_textures",
        }
    }
}

#[derive(Debug)]
struct Args {
    variant: Variant,
    width: f32,
    height: f32,
    transparent: bool,
    target_hz: f64,
    warmup_secs: u64,
    duration_secs: u64,
    sample_ms: u64,
    tray_cycles: u32,
    settings_cycles: u32,
    cooldown_secs: u64,
    bezier_tolerance: Option<f32>,
    json_out: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut variant = Variant::FullDemo;
    let mut width = 420.0_f32;
    let mut height = 840.0_f32;
    let mut transparent = true;
    let mut target_hz = 1.0_f64;
    let mut warmup_secs = 10_u64;
    let mut duration_secs = 25_u64;
    let mut sample_ms = 1000_u64;
    let mut tray_cycles = 0_u32;
    let mut settings_cycles = 0_u32;
    let mut cooldown_secs = 0_u64;
    let mut bezier_tolerance = None;
    let mut json_out = None;

    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut next = || {
            it.next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--variant" => variant = Variant::parse(&next()?)?,
            "--width" => width = next()?.parse().map_err(|e| format!("bad --width: {e}"))?,
            "--height" => height = next()?.parse().map_err(|e| format!("bad --height: {e}"))?,
            "--transparent" => {
                transparent = next()?
                    .parse()
                    .map_err(|e| format!("bad --transparent: {e}"))?
            }
            "--target-hz" => {
                target_hz = next()?
                    .parse()
                    .map_err(|e| format!("bad --target-hz: {e}"))?
            }
            "--warmup-secs" => {
                warmup_secs = next()?
                    .parse()
                    .map_err(|e| format!("bad --warmup-secs: {e}"))?
            }
            "--duration-secs" => {
                duration_secs = next()?
                    .parse()
                    .map_err(|e| format!("bad --duration-secs: {e}"))?
            }
            "--sample-ms" => {
                sample_ms = next()?
                    .parse()
                    .map_err(|e| format!("bad --sample-ms: {e}"))?
            }
            "--tray-cycles" => {
                tray_cycles = next()?
                    .parse()
                    .map_err(|e| format!("bad --tray-cycles: {e}"))?
            }
            "--settings-cycles" => {
                settings_cycles = next()?
                    .parse()
                    .map_err(|e| format!("bad --settings-cycles: {e}"))?
            }
            "--cooldown-secs" => {
                cooldown_secs = next()?
                    .parse()
                    .map_err(|e| format!("bad --cooldown-secs: {e}"))?
            }
            "--bezier-tolerance" => {
                bezier_tolerance = Some(
                    next()?
                        .parse()
                        .map_err(|e| format!("bad --bezier-tolerance: {e}"))?,
                )
            }
            "--json-out" => json_out = Some(PathBuf::from(next()?)),
            other => return Err(format!("unknown flag: {other}")),
        }
    }

    if !(target_hz.is_finite() && target_hz > 0.0) {
        return Err("--target-hz must be finite and > 0".to_owned());
    }

    Ok(Args {
        variant,
        width,
        height,
        transparent,
        target_hz,
        warmup_secs,
        duration_secs,
        sample_ms: sample_ms.max(100),
        tray_cycles,
        settings_cycles,
        cooldown_secs,
        bezier_tolerance,
        json_out,
    })
}

#[derive(Clone, Debug, Default, Serialize)]
struct Sample {
    elapsed_ms: u64,
    phase: String,
    private_ws_bytes: Option<usize>,
    total_ws_bytes: Option<usize>,
    commit_bytes: Option<usize>,
    rust_live_bytes: u64,
    rust_peak_bytes: u64,
    font_atlas_px: Option<[usize; 2]>,
    allocated_textures: usize,
    pixels_per_point: f32,
}

#[derive(Debug, Default, Serialize)]
struct RestoreEvent {
    cycle: u32,
    visible_confirmed: bool,
    restore_ui_ms: f64,
    restore_post_present_ms: f64,
}

#[derive(Debug, Default, Serialize)]
struct CycleReport {
    pre_cycles_sample: Option<Sample>,
    post_cycles_sample: Option<Sample>,
    tray_restore_events: Vec<RestoreEvent>,
    tray_restore_ui_latencies_ms: Vec<f64>,
    tray_restore_post_present_ms: Vec<f64>,
    tray_after_samples: Vec<Sample>,
    settings_before: Option<Sample>,
    settings_after: Option<Sample>,
    cooldown_samples: Vec<Sample>,
}

#[derive(Debug, Serialize)]
struct Report {
    variant: String,
    width_logical: f32,
    height_logical: f32,
    transparent: bool,
    target_hz: f64,
    bezier_tolerance: Option<f32>,
    installed_fixture_textures: usize,
    warmup_secs: u64,
    duration_secs: u64,
    cooldown_secs: u64,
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
    cycles: CycleReport,
    samples: Vec<Sample>,
}

#[cfg(windows)]
fn query_os_memory() -> (Option<usize>, Option<usize>, Option<usize>) {
    use windows_sys::Win32::System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
        },
        Threading::GetCurrentProcess,
    };
    let ex2_size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: ex2_size,
        ..Default::default()
    };
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle and `ex2.cb == ex2_size`.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex2).cast(), ex2_size) } != 0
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
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle and `ex.cb == ex_size`.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex).cast(), ex_size) } != 0 {
        return (None, Some(ex.WorkingSetSize), Some(ex.PrivateUsage));
    }
    (None, None, None)
}

#[cfg(not(windows))]
fn query_os_memory() -> (Option<usize>, Option<usize>, Option<usize>) {
    (None, None, None)
}

#[cfg(windows)]
fn is_window_visible(frame: &eframe::Frame) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    let Ok(handle) = frame.window_handle() else {
        return true;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return true;
    };
    let hwnd = win32.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    // SAFETY: live window handle owned by this eframe frame.
    unsafe { IsWindowVisible(hwnd) != 0 }
}

#[cfg(not(windows))]
fn is_window_visible(_frame: &eframe::Frame) -> bool {
    true
}

fn capture_sample(ctx: &egui::Context, started: Instant, phase: &str) -> Sample {
    let (private_ws_bytes, total_ws_bytes, commit_bytes) = query_os_memory();
    let tex_mgr = ctx.tex_manager();
    let guard = tex_mgr.read();
    let font_atlas_px = guard.meta(egui::TextureId::default()).map(|m| m.resolution);
    let allocated_textures = guard.num_allocated();
    drop(guard);
    Sample {
        elapsed_ms: started.elapsed().as_millis() as u64,
        phase: phase.to_owned(),
        private_ws_bytes,
        total_ws_bytes,
        commit_bytes,
        rust_live_bytes: LIVE_BYTES.load(Ordering::Relaxed),
        rust_peak_bytes: PEAK_BYTES.load(Ordering::Relaxed),
        font_atlas_px,
        allocated_textures,
        pixels_per_point: ctx.pixels_per_point(),
    }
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

enum CycleStage {
    Steady,
    SettingsOpen { cycle: u32, frames: u32 },
    TrayHide { cycle: u32, since: Instant },
    TrayAwaitUi {
        cycle: u32,
        issued_at: Instant,
        visible_confirmed: bool,
    },
    TrayAwaitPostPresent {
        cycle: u32,
        issued_at: Instant,
        ui_ms: f64,
        visible_confirmed: bool,
    },
    Cooldown {
        started: Instant,
        last_sample: Instant,
    },
    Done,
}

struct HarnessApp {
    args: Args,
    frame_interval: Duration,
    next_frame_at: Instant,
    started: Instant,
    last_sample: Instant,
    platform: Option<Box<dyn WindowPlatform>>,
    platform_applied: bool,
    native_blur_active: bool,
    ui_state: Option<UiState>,
    installed_fixture_textures: usize,
    total_frames: u64,
    steady_frames: u64,
    steady_first_frame_ms: Option<u64>,
    steady_last_frame_ms: Option<u64>,
    samples: Vec<Sample>,
    cycles: CycleReport,
    stage: CycleStage,
    tray_done: u32,
    settings_done: u32,
    report_written: bool,
    exit_error: bool,
}

impl HarnessApp {
    fn new(ctx: &egui::Context, args: Args) -> Self {
        let mut platform = None;
        let mut ui_state = None;
        let mut installed_fixture_textures = 0;

        match args.variant {
            Variant::MinimalGlow16k => {}
            Variant::MinimalGlow2k => {
                ctx.add_plugin(LocalMaxAtlasPlugin);
            }
            Variant::ThemeFonts => {
                apply_theme(ctx);
            }
            Variant::PlatformVibrancy => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
            }
            Variant::UiCardsOnly | Variant::UiCardsChart | Variant::UiCardsChartShapes => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
                let mut state = UiState::new(AppConfig {
                    language: Language::Ukrainian,
                    widget_height_mode: WidgetHeightMode::Standard,
                    window_pin_mode: WindowPinMode::Normal,
                    ..Default::default()
                });
                state.mark_theme_applied();
                state.enter_demo_mode();
                ui_state = Some(state);
            }
            Variant::CompactDemo => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
                let mut state = UiState::new(AppConfig {
                    language: Language::Ukrainian,
                    widget_height_mode: WidgetHeightMode::Compact,
                    window_pin_mode: WindowPinMode::Normal,
                    ..Default::default()
                });
                state.mark_theme_applied();
                state.enter_demo_mode();
                ui_state = Some(state);
            }
            Variant::FullDemo => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
                let mut state = UiState::new(AppConfig {
                    language: Language::Ukrainian,
                    widget_height_mode: WidgetHeightMode::Standard,
                    window_pin_mode: WindowPinMode::Normal,
                    ..Default::default()
                });
                state.mark_theme_applied();
                state.enter_demo_mode();
                ui_state = Some(state);
            }
            Variant::FullDemoTextures => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
                let mut state = UiState::new(AppConfig {
                    language: Language::Ukrainian,
                    widget_height_mode: WidgetHeightMode::Standard,
                    window_pin_mode: WindowPinMode::Normal,
                    ..Default::default()
                });
                state.mark_theme_applied();
                state.enter_demo_mode();
                installed_fixture_textures = fixtures::install_demo_textures(ctx, &mut state);
                ui_state = Some(state);
            }
        }

        if let Some(tol) = args.bezier_tolerance {
            ctx.tessellation_options_mut(|opts| {
                opts.bezier_tolerance = tol;
            });
        }

        let frame_interval = Duration::from_secs_f64(1.0 / args.target_hz);
        let now = Instant::now();
        Self {
            args,
            frame_interval,
            next_frame_at: now + frame_interval,
            started: now,
            last_sample: now - Duration::from_secs(10),
            platform,
            platform_applied: false,
            native_blur_active: false,
            ui_state,
            installed_fixture_textures,
            total_frames: 0,
            steady_frames: 0,
            steady_first_frame_ms: None,
            steady_last_frame_ms: None,
            samples: Vec::new(),
            cycles: CycleReport::default(),
            stage: CycleStage::Steady,
            tray_done: 0,
            settings_done: 0,
            report_written: false,
            exit_error: false,
        }
    }

    fn measured_steady_hz(&self) -> Option<f64> {
        let first = self.steady_first_frame_ms?;
        let last = self.steady_last_frame_ms?;
        if self.steady_frames < 2 || last <= first {
            return None;
        }
        Some((self.steady_frames - 1) as f64 / ((last - first) as f64 / 1000.0))
    }

    fn write_report(&mut self, ctx: &egui::Context) {
        if self.report_written {
            return;
        }
        self.report_written = true;
        let steady: Vec<&Sample> = self
            .samples
            .iter()
            .filter(|s| s.phase == "steady")
            .collect();
        if self.steady_frames == 0 || steady.is_empty() {
            eprintln!("error: mem_layers recorded zero steady frames or samples");
            self.exit_error = true;
        }
        let report = Report {
            variant: self.args.variant.as_str().to_owned(),
            width_logical: self.args.width,
            height_logical: self.args.height,
            transparent: self.args.transparent,
            target_hz: self.args.target_hz,
            bezier_tolerance: self.args.bezier_tolerance,
            installed_fixture_textures: self.installed_fixture_textures,
            warmup_secs: self.args.warmup_secs,
            duration_secs: self.args.duration_secs,
            cooldown_secs: self.args.cooldown_secs,
            total_frames: self.total_frames,
            steady_frames: self.steady_frames,
            steady_first_frame_ms: self.steady_first_frame_ms,
            steady_last_frame_ms: self.steady_last_frame_ms,
            measured_steady_hz: self.measured_steady_hz(),
            median_private_ws_mib: median_mib(steady.iter().filter_map(|s| s.private_ws_bytes)),
            median_total_ws_mib: median_mib(steady.iter().filter_map(|s| s.total_ws_bytes)),
            median_commit_mib: median_mib(steady.iter().filter_map(|s| s.commit_bytes)),
            peak_rust_alloc_mib: PEAK_BYTES.load(Ordering::Relaxed) as f64 / 1_048_576.0,
            final_rust_live_mib: LIVE_BYTES.load(Ordering::Relaxed) as f64 / 1_048_576.0,
            cycles: std::mem::take(&mut self.cycles),
            samples: std::mem::take(&mut self.samples),
        };
        if let Ok(json) = serde_json::to_string_pretty(&report) {
            if let Some(path) = &self.args.json_out {
                let _ = fs::write(path, &json);
            }
            println!("{json}");
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn begin_next_phase_or_cooldown(&mut self, ctx: &egui::Context) {
        self.cycles.post_cycles_sample =
            Some(capture_sample(ctx, self.started, "post_cycles"));
        if self.args.cooldown_secs > 0 {
            let now = Instant::now();
            self.stage = CycleStage::Cooldown {
                started: now,
                last_sample: now - Duration::from_secs(20),
            };
        } else {
            self.stage = CycleStage::Done;
        }
    }

    fn advance_cycles(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let elapsed = self.started.elapsed();
        let sample_every = Duration::from_millis(self.args.sample_ms);
        let now = Instant::now();

        match self.stage {
            CycleStage::Steady => {
                if self.last_sample.elapsed() >= sample_every {
                    let phase = if elapsed < Duration::from_secs(self.args.warmup_secs) {
                        "warmup"
                    } else {
                        "steady"
                    };
                    self.samples
                        .push(capture_sample(ctx, self.started, phase));
                    self.last_sample = now;
                }
                if elapsed >= Duration::from_secs(self.args.duration_secs) {
                    if self.args.settings_cycles > 0 || self.args.tray_cycles > 0 {
                        self.cycles.pre_cycles_sample =
                            Some(capture_sample(ctx, self.started, "pre_cycles"));
                    }
                    if self.args.settings_cycles > 0 && self.ui_state.is_some() {
                        self.cycles.settings_before =
                            Some(capture_sample(ctx, self.started, "settings_before"));
                        if let Some(state) = &mut self.ui_state {
                            state.open_settings(false);
                        }
                        self.stage = CycleStage::SettingsOpen {
                            cycle: 0,
                            frames: 0,
                        };
                        ctx.request_repaint();
                        return;
                    } else if self.args.tray_cycles > 0 {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        self.stage = CycleStage::TrayHide {
                            cycle: 0,
                            since: now,
                        };
                        ctx.request_repaint_after(Duration::from_millis(400));
                        return;
                    } else {
                        self.begin_next_phase_or_cooldown(ctx);
                        ctx.request_repaint();
                        return;
                    }
                }
                if now >= self.next_frame_at {
                    while self.next_frame_at <= now {
                        self.next_frame_at += self.frame_interval;
                    }
                }
                ctx.request_repaint_after(
                    self.next_frame_at
                        .saturating_duration_since(now)
                        .min(sample_every),
                );
            }
            CycleStage::SettingsOpen { cycle, frames } => {
                if frames >= 3 {
                    if let Some(state) = &mut self.ui_state {
                        let next_style = if state.settings_draft.config.widget_style
                            == WidgetStyle::FrostedPanel
                        {
                            WidgetStyle::AppleFloating
                        } else {
                            WidgetStyle::FrostedPanel
                        };
                        state.settings_draft.config.widget_style = next_style;
                        state.settings_open = false;
                        state.settings_draft.clear_transient_state();
                    }
                    self.settings_done = cycle + 1;
                    if self.settings_done < self.args.settings_cycles {
                        if let Some(state) = &mut self.ui_state {
                            state.open_settings(false);
                        }
                        self.stage = CycleStage::SettingsOpen {
                            cycle: self.settings_done,
                            frames: 0,
                        };
                    } else {
                        self.cycles.settings_after =
                            Some(capture_sample(ctx, self.started, "settings_after"));
                        if self.args.tray_cycles > 0 {
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                            self.stage = CycleStage::TrayHide {
                                cycle: 0,
                                since: now,
                            };
                            ctx.request_repaint_after(Duration::from_millis(400));
                            return;
                        } else {
                            self.begin_next_phase_or_cooldown(ctx);
                        }
                    }
                } else {
                    self.stage = CycleStage::SettingsOpen {
                        cycle,
                        frames: frames + 1,
                    };
                }
                ctx.request_repaint_after(Duration::from_millis(120));
            }
            CycleStage::TrayHide { cycle, since } => {
                if since.elapsed() >= Duration::from_millis(400) {
                    let issued_at = Instant::now();
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    let visible_confirmed = is_window_visible(frame);
                    self.stage = CycleStage::TrayAwaitUi {
                        cycle,
                        issued_at,
                        visible_confirmed,
                    };
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
            CycleStage::TrayAwaitUi {
                cycle,
                issued_at,
                visible_confirmed,
            } => {
                // Re-check visibility if the window manager processed Visible(true) asynchronously.
                let confirmed = visible_confirmed || is_window_visible(frame);
                self.stage = CycleStage::TrayAwaitUi {
                    cycle,
                    issued_at,
                    visible_confirmed: confirmed,
                };
                ctx.request_repaint();
            }
            CycleStage::TrayAwaitPostPresent {
                cycle,
                issued_at,
                ui_ms,
                visible_confirmed,
            } => {
                // Entered immediately after swap_buffers of the restored frame completed.
                let post_present_ms = issued_at.elapsed().as_secs_f64() * 1000.0;
                let confirmed = visible_confirmed || is_window_visible(frame);
                self.cycles.tray_restore_ui_latencies_ms.push(ui_ms);
                self.cycles
                    .tray_restore_post_present_ms
                    .push(post_present_ms);
                self.cycles.tray_restore_events.push(RestoreEvent {
                    cycle: cycle + 1,
                    visible_confirmed: confirmed,
                    restore_ui_ms: ui_ms,
                    restore_post_present_ms: post_present_ms,
                });
                self.cycles.tray_after_samples.push(capture_sample(
                    ctx,
                    self.started,
                    &format!("tray_after_{}", cycle + 1),
                ));
                self.tray_done = cycle + 1;
                if self.tray_done < self.args.tray_cycles {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                    self.stage = CycleStage::TrayHide {
                        cycle: self.tray_done,
                        since: now,
                    };
                    ctx.request_repaint_after(Duration::from_millis(400));
                } else {
                    self.begin_next_phase_or_cooldown(ctx);
                    ctx.request_repaint();
                }
            }
            CycleStage::Cooldown {
                started,
                last_sample,
            } => {
                if last_sample.elapsed() >= Duration::from_secs(15) {
                    self.cycles
                        .cooldown_samples
                        .push(capture_sample(ctx, self.started, "cooldown"));
                    self.stage = CycleStage::Cooldown {
                        started,
                        last_sample: now,
                    };
                }
                if started.elapsed() >= Duration::from_secs(self.args.cooldown_secs) {
                    self.stage = CycleStage::Done;
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(self.frame_interval);
                }
            }
            CycleStage::Done => {
                self.write_report(ctx);
            }
        }
    }
}

impl eframe::App for HarnessApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.args.transparent {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [0.08, 0.09, 0.11, 1.0]
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.platform_applied
            && let Some(platform) = &mut self.platform
        {
            let _ = platform.apply_taskbar_visibility(frame, false);
            if let Ok(active) = platform.apply_vibrancy(frame, true) {
                self.native_blur_active = active;
            }
            let _ = platform.apply_pin_mode(frame, ctx, WindowPinMode::Normal);
            self.platform_applied = true;
        }
        if let Some(state) = &mut self.ui_state {
            state.native_dwm_blur_active = self.native_blur_active;
        }
        self.advance_cycles(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.total_frames += 1;
        let elapsed = self.started.elapsed();
        let in_steady = matches!(self.stage, CycleStage::Steady)
            && elapsed >= Duration::from_secs(self.args.warmup_secs)
            && elapsed <= Duration::from_secs(self.args.duration_secs);
        if in_steady {
            let ms = elapsed.as_millis() as u64;
            self.steady_frames += 1;
            if self.steady_first_frame_ms.is_none() {
                self.steady_first_frame_ms = Some(ms);
            }
            self.steady_last_frame_ms = Some(ms);
            if let Some(state) = &mut self.ui_state {
                state.now_utc = state.now_utc.saturating_add(1);
            }
        }

        match self.args.variant {
            Variant::MinimalGlow16k | Variant::MinimalGlow2k => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ui.label("Steam Pulse");
                    });
            }
            Variant::ThemeFonts | Variant::PlatformVibrancy => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ui.label("Останні ігри · Друзі онлайн");
                    });
            }
            Variant::UiCardsOnly | Variant::UiCardsChart | Variant::UiCardsChartShapes => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let shell = ui.max_rect();
                        draw_liquid_glass_shell(
                            ui.painter(),
                            shell,
                            WidgetStyle::FrostedPanel,
                            true,
                            self.native_blur_active,
                            65,
                        );
                        let inner = shell.shrink(14.0);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                            let w = ui.available_width();
                            for h in [52.0_f32, 180.0, 180.0] {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
                                draw_liquid_glass_card(
                                    ui.painter(),
                                    r,
                                    BENTO_CARD_RADIUS,
                                    0.0,
                                    WidgetStyle::FrostedPanel,
                                    self.native_blur_active,
                                    65,
                                );
                                if matches!(self.args.variant, Variant::UiCardsChartShapes)
                                    && h > 100.0
                                {
                                    for i in 0..3 {
                                        let cx = r.left() + 56.0 + i as f32 * 92.0;
                                        let ring_rect = Rect::from_center_size(
                                            pos2(cx, r.center().y),
                                            Vec2::splat(48.0),
                                        );
                                        draw_activity_ring(
                                            ui.painter(),
                                            ring_rect,
                                            Some(0.35 + i as f32 * 0.25),
                                            Some(35 + i * 25),
                                            [
                                                Color32::from_rgb(249, 115, 22),
                                                Color32::from_rgb(251, 146, 60),
                                                Color32::from_rgb(245, 158, 11),
                                            ],
                                            0.0,
                                        );
                                    }
                                    icons::trophy(
                                        ui.painter(),
                                        Rect::from_min_size(
                                            pos2(r.left() + 12.0, r.top() + 12.0),
                                            Vec2::splat(16.0),
                                        ),
                                        Palette::ACCENT_ORANGE,
                                    );
                                    icons::friends_group(
                                        ui.painter(),
                                        Rect::from_min_size(
                                            pos2(r.left() + 34.0, r.top() + 12.0),
                                            Vec2::splat(16.0),
                                        ),
                                        Palette::TEXT_SECONDARY,
                                    );
                                    icons::grid_3x3(
                                        ui.painter(),
                                        Rect::from_min_size(
                                            pos2(r.left() + 56.0, r.top() + 12.0),
                                            Vec2::splat(16.0),
                                        ),
                                        Palette::TEXT_SECONDARY,
                                    );
                                    icons::gear(
                                        ui.painter(),
                                        Rect::from_min_size(
                                            pos2(r.left() + 78.0, r.top() + 12.0),
                                            Vec2::splat(16.0),
                                        ),
                                        Palette::TEXT_SECONDARY,
                                    );
                                }
                                ui.add_space(10.0);
                            }
                            if matches!(
                                self.args.variant,
                                Variant::UiCardsChart | Variant::UiCardsChartShapes
                            ) && let Some(state) = &self.ui_state
                            {
                                let mut intents = Vec::new();
                                render_playtime_section(ui, state, &mut intents);
                            } else {
                                let (r, _) = ui.allocate_exact_size(
                                    Vec2::new(w, 210.0),
                                    egui::Sense::hover(),
                                );
                                draw_liquid_glass_card(
                                    ui.painter(),
                                    r,
                                    BENTO_CARD_RADIUS,
                                    0.0,
                                    WidgetStyle::FrostedPanel,
                                    self.native_blur_active,
                                    65,
                                );
                            }
                            let _ = Pos2::ZERO;
                        });
                    });
            }
            Variant::CompactDemo | Variant::FullDemo | Variant::FullDemoTextures => {
                if let Some(state) = &mut self.ui_state {
                    let _ = render_root_ui(ui, state);
                }
            }
        }

        if let CycleStage::TrayAwaitUi {
            cycle,
            issued_at,
            visible_confirmed,
        } = self.stage
        {
            let ui_ms = issued_at.elapsed().as_secs_f64() * 1000.0;
            self.stage = CycleStage::TrayAwaitPostPresent {
                cycle,
                issued_at,
                ui_ms,
                visible_confirmed,
            };
            // Request an immediate follow-up repaint so logic() executes right after swap_buffers.
            ui.ctx().request_repaint();
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args()?;
    let viewport = egui::ViewportBuilder::default()
        .with_title("Steam Pulse Mem Layers")
        .with_inner_size([args.width, args.height])
        .with_decorations(false)
        .with_transparent(args.transparent)
        .with_resizable(false)
        .with_taskbar(false);

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        system_font_fallback: false,
        ..Default::default()
    };

    let exit_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let exit_flag_app = exit_flag.clone();
    eframe::run_native(
        "Steam Pulse Mem Layers",
        native_options,
        Box::new(move |cc| {
            let app = HarnessApp::new(&cc.egui_ctx, args);
            Ok(Box::new(ExitWrapper {
                inner: app,
                exit_flag: exit_flag_app,
            }))
        }),
    )?;
    if exit_flag.load(Ordering::Relaxed) {
        std::process::exit(2);
    }
    Ok(())
}

struct ExitWrapper {
    inner: HarnessApp,
    exit_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for ExitWrapper {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.inner.clear_color(visuals)
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.inner.logic(ctx, frame);
        if self.inner.exit_error {
            self.exit_flag.store(true, Ordering::Relaxed);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.inner.ui(ui, frame);
    }
}
