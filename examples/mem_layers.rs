//! Isolated layered Glow memory benchmark harness (Track B experiment).
//!
//! Runs individual rendering/UI layers at identical pixel dimensions, transparency, and DPI
//! without modifying production code, without forced working-set trimming, and with sanitized
//! JSON output containing `PROCESS_MEMORY_COUNTERS_EX2` and Rust allocator counters.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::ViewportCommand;
use serde::Serialize;
use steam_pulse::config::{AppConfig, Language, WidgetHeightMode, WidgetStyle, WindowPinMode};
use steam_pulse::platform::{WindowPlatform, default_window_platform};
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
enum Variant {
    MinimalGlow,
    ThemeFonts,
    PlatformVibrancy,
    CompactDemo,
    FullDemo,
}

impl Variant {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "minimal_glow" => Ok(Self::MinimalGlow),
            "theme_fonts" => Ok(Self::ThemeFonts),
            "platform_vibrancy" => Ok(Self::PlatformVibrancy),
            "compact_demo" => Ok(Self::CompactDemo),
            "full_demo" => Ok(Self::FullDemo),
            other => Err(format!(
                "unknown --variant '{other}' (expected minimal_glow|theme_fonts|platform_vibrancy|compact_demo|full_demo)"
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::MinimalGlow => "minimal_glow",
            Self::ThemeFonts => "theme_fonts",
            Self::PlatformVibrancy => "platform_vibrancy",
            Self::CompactDemo => "compact_demo",
            Self::FullDemo => "full_demo",
        }
    }
}

#[derive(Debug)]
struct Args {
    variant: Variant,
    width: f32,
    height: f32,
    transparent: bool,
    warmup_secs: u64,
    duration_secs: u64,
    sample_ms: u64,
    tray_cycles: u32,
    settings_cycles: u32,
    json_out: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut variant = Variant::FullDemo;
    let mut width = 420.0_f32;
    let mut height = 840.0_f32;
    let mut transparent = true;
    let mut warmup_secs = 8_u64;
    let mut duration_secs = 20_u64;
    let mut sample_ms = 1000_u64;
    let mut tray_cycles = 0_u32;
    let mut settings_cycles = 0_u32;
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
            "--json-out" => json_out = Some(PathBuf::from(next()?)),
            other => return Err(format!("unknown flag: {other}")),
        }
    }

    Ok(Args {
        variant,
        width,
        height,
        transparent,
        warmup_secs,
        duration_secs,
        sample_ms: sample_ms.max(100),
        tray_cycles,
        settings_cycles,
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
struct CycleReport {
    tray_restore_latencies_ms: Vec<f64>,
    tray_after_samples: Vec<Sample>,
    settings_before: Option<Sample>,
    settings_after: Option<Sample>,
}

#[derive(Debug, Serialize)]
struct Report {
    variant: String,
    width_logical: f32,
    height_logical: f32,
    transparent: bool,
    warmup_secs: u64,
    duration_secs: u64,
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
    TrayHide { cycle: u32, since: Instant },
    TrayAwaitRestore { cycle: u32, issued_at: Instant },
    SettingsOpen { cycle: u32, frames: u32 },
    Done,
}

struct HarnessApp {
    args: Args,
    started: Instant,
    last_sample: Instant,
    platform: Option<Box<dyn WindowPlatform>>,
    platform_applied: bool,
    ui_state: Option<UiState>,
    samples: Vec<Sample>,
    cycles: CycleReport,
    stage: CycleStage,
    tray_done: u32,
    settings_done: u32,
    report_written: bool,
}

impl HarnessApp {
    fn new(ctx: &egui::Context, args: Args) -> Self {
        let mut platform = None;
        let mut ui_state = None;

        match args.variant {
            Variant::MinimalGlow => {}
            Variant::ThemeFonts => {
                apply_theme(ctx);
            }
            Variant::PlatformVibrancy => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
            }
            Variant::CompactDemo => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
                let cfg = AppConfig {
                    language: Language::Ukrainian,
                    widget_height_mode: WidgetHeightMode::Compact,
                    window_pin_mode: WindowPinMode::Normal,
                    ..Default::default()
                };
                let mut state = UiState::new(cfg);
                state.mark_theme_applied();
                state.enter_demo_mode();
                ui_state = Some(state);
            }
            Variant::FullDemo => {
                apply_theme(ctx);
                platform = Some(default_window_platform());
                let cfg = AppConfig {
                    language: Language::Ukrainian,
                    widget_height_mode: WidgetHeightMode::Standard,
                    window_pin_mode: WindowPinMode::Normal,
                    ..Default::default()
                };
                let mut state = UiState::new(cfg);
                state.mark_theme_applied();
                state.enter_demo_mode();
                ui_state = Some(state);
            }
        }

        let now = Instant::now();
        Self {
            args,
            started: now,
            last_sample: now - Duration::from_secs(10),
            platform,
            platform_applied: false,
            ui_state,
            samples: Vec::new(),
            cycles: CycleReport::default(),
            stage: CycleStage::Steady,
            tray_done: 0,
            settings_done: 0,
            report_written: false,
        }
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
        let report = Report {
            variant: self.args.variant.as_str().to_owned(),
            width_logical: self.args.width,
            height_logical: self.args.height,
            transparent: self.args.transparent,
            warmup_secs: self.args.warmup_secs,
            duration_secs: self.args.duration_secs,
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

    fn advance_cycles(&mut self, ctx: &egui::Context) {
        let elapsed = self.started.elapsed();
        let sample_every = Duration::from_millis(self.args.sample_ms);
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
                    self.last_sample = Instant::now();
                }
                if elapsed >= Duration::from_secs(self.args.duration_secs) {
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
                    } else if self.args.tray_cycles > 0 {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        self.stage = CycleStage::TrayHide {
                            cycle: 0,
                            since: Instant::now(),
                        };
                    } else {
                        self.stage = CycleStage::Done;
                    }
                }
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
                                since: Instant::now(),
                            };
                        } else {
                            self.stage = CycleStage::Done;
                        }
                    }
                } else {
                    self.stage = CycleStage::SettingsOpen {
                        cycle,
                        frames: frames + 1,
                    };
                }
            }
            CycleStage::TrayHide { cycle, since } => {
                if since.elapsed() >= Duration::from_millis(400) {
                    let issued_at = Instant::now();
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    self.stage = CycleStage::TrayAwaitRestore { cycle, issued_at };
                }
            }
            CycleStage::TrayAwaitRestore { cycle, issued_at } => {
                let latency_ms = issued_at.elapsed().as_secs_f64() * 1000.0;
                self.cycles.tray_restore_latencies_ms.push(latency_ms);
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
                        since: Instant::now(),
                    };
                } else {
                    self.stage = CycleStage::Done;
                }
            }
            CycleStage::Done => {
                self.write_report(ctx);
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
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
            let _ = platform.apply_vibrancy(frame, true);
            let _ = platform.apply_pin_mode(frame, ctx, WindowPinMode::Normal);
            self.platform_applied = true;
        }
        self.advance_cycles(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        match self.args.variant {
            Variant::MinimalGlow => {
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
            Variant::CompactDemo | Variant::FullDemo => {
                if let Some(state) = &mut self.ui_state {
                    let _ = render_root_ui(ui, state);
                }
            }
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

    eframe::run_native(
        "Steam Pulse Mem Layers",
        native_options,
        Box::new(move |cc| Ok(Box::new(HarnessApp::new(&cc.egui_ctx, args)))),
    )?;
    Ok(())
}
