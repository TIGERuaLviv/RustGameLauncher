//! Root Apple Liquid Glass Bento UI renderer and headless interaction contract.

pub mod achievements_showcase;
pub mod dock;
pub mod downloads;
pub mod epic;
pub mod footer;
pub mod friends;
pub mod games;
pub mod header;
pub mod icons;
pub mod news;
pub mod now_playing;
pub mod onboarding;
pub mod playtime_chart;
pub mod quick_launch;
pub mod screenshots;
pub mod settings;
pub mod theme;
pub mod widgets;
pub mod wishlist;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use egui::{
    CentralPanel, CornerRadius, Frame, Margin, RichText, Role, ScrollArea, Sense, Stroke,
    StrokeKind, Vec2, WidgetInfo,
};

use crate::config::{AccentTheme, AppConfig, DashboardSection, Language, LayoutMode, WidgetStyle};
use crate::i18n::UiText;
use crate::models::{
    BannerAction, BannerSeverity, ConnectionStatus, DashboardData, MonitorInfo, UiBanner,
};
use crate::steam_links::SteamLink;
use crate::steam_local::LocalSteamState;
use crate::worker::AssetKey;

pub use onboarding::demo_dashboard_data;
pub use settings::{ConnectionTestState, SettingsDraft};
use theme::{Palette, apply_theme, shell_frame};

const BENTO_GUTTER: f32 = 16.0;

/// Intents emitted by [`render_root`] / [`render_root_ui`] to the application controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiIntent {
    OpenSteamLink(SteamLink),
    LaunchEpic(String),
    ConnectEpicFriends,
    OpenExternalUrl(String),
    OpenLocalPath(PathBuf),
    CopyToClipboard(String),
    CopyImageToClipboard(PathBuf),
    ToggleFavoriteFriend(u64),
    RollRandomGame,
    DismissRandomPick,
    TogglePlaytimeView,
    ExitQuickPeek,
    TriggerRefresh,
    CyclePinMode,
    HideToTray,
    OpenSettings { focus_quick_launch: bool },
    CloseSettings,
    SaveSettings(Box<AppConfig>),
    ApplySettings(Box<AppConfig>),
    SetLanguage(Language),
    TestConnection { api_key: String, steam_id64: String },
    EnterDemoMode,
    ExitDemoMode,
    DismissBanner(usize),
    LiveResizeHeight { height: u16, commit: bool },
    LiveResizeDockWidth { width: u16, commit: bool },
    ToggleFitMonitor,
}

/// Complete immediate-mode UI state owned by the main thread.
pub struct UiState {
    pub config: AppConfig,
    pub dashboard: Option<DashboardData>,
    pub local_steam: LocalSteamState,
    pub system_accent_rgb: Option<[u8; 3]>,
    pub available_monitors: Vec<MonitorInfo>,
    pub demo_mode: bool,
    pub is_initial_loading: bool,
    pub is_refreshing: bool,
    pub connection_status: ConnectionStatus,
    pub banners: Vec<UiBanner>,
    pub toast: Option<(String, Instant)>,
    pub textures: HashMap<AssetKey, egui::TextureHandle>,
    pub settings_open: bool,
    pub settings_window_pos: Option<egui::Pos2>,
    pub settings_draft: SettingsDraft,
    pub giveaways: Vec<crate::giveaways::Giveaway>,
    pub epic_presence: crate::epic_presence::Snapshot,
    pub focus_quick_launch: bool,
    pub playtime_heatmap_mode: bool,
    pub random_game_pick: Option<(u32, String)>,
    pub quick_peek_active: bool,
    pub now_utc: i64,
    /// `true` when Windows 11 native Acrylic blur is active.
    pub native_dwm_blur_active: bool,
    pub resize_drag_offset_y: Option<f32>,
    pub dock_resize_drag_offset_x: Option<f32>,
    theme_applied: bool,
    last_applied_accent: Option<(AccentTheme, Option<[u8; 3]>)>,
}

impl UiState {
    /// Creates a new [`UiState`] initialized from `config`.
    #[must_use]
    pub fn new(config: AppConfig) -> Self {
        let draft = SettingsDraft::from_config(&config);
        Self {
            config,
            dashboard: None,
            local_steam: LocalSteamState::default(),
            system_accent_rgb: None,
            available_monitors: vec![MonitorInfo {
                index: 0,
                name: "Primary".to_owned(),
                is_primary: true,
                work_left: 0,
                work_top: 0,
                work_right: 1920,
                work_bottom: 1040,
            }],
            demo_mode: false,
            is_initial_loading: false,
            is_refreshing: false,
            connection_status: ConnectionStatus::Unconfigured,
            banners: Vec::new(),
            toast: None,
            textures: HashMap::new(),
            settings_open: false,
            settings_window_pos: None,
            settings_draft: draft,
            giveaways: Vec::new(),
            epic_presence: Default::default(),
            focus_quick_launch: false,
            playtime_heatmap_mode: false,
            random_game_pick: None,
            quick_peek_active: false,
            now_utc: chrono::Utc::now().timestamp(),
            native_dwm_blur_active: false,
            resize_drag_offset_y: None,
            dock_resize_drag_offset_x: None,
            theme_applied: false,
            last_applied_accent: None,
        }
    }

    /// Marks the global theme/fonts as already installed (e.g. from `SteamPulseApp::new`).
    pub fn mark_theme_applied(&mut self) {
        self.theme_applied = true;
    }

    /// Looks up a game name directly from the loaded dashboard without duplicating the library map.
    #[must_use]
    pub fn game_name(&self, app_id: u32) -> Option<&str> {
        let dash = self.dashboard.as_ref()?;
        dash.last_3_games
            .iter()
            .find(|g| g.app_id == app_id)
            .map(|g| g.name.as_str())
            .or_else(|| {
                dash.quick_launch
                    .iter()
                    .flatten()
                    .find(|item| item.app_id == app_id)
                    .map(|item| item.name.as_str())
            })
            .or_else(|| {
                dash.owned_games
                    .iter()
                    .find(|g| g.app_id == app_id)
                    .map(|g| g.name.as_str())
            })
    }

    /// Shows a transient non-blocking toast message inside the widget bottom area.
    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    /// Opens the separate Settings window with a fresh draft copied from current config.
    pub fn open_settings(&mut self, focus_quick_launch: bool) {
        let epic = self.settings_draft.epic.clone();
        self.settings_draft = SettingsDraft::from_config(&self.config);
        self.settings_draft.epic = epic;
        self.focus_quick_launch = focus_quick_launch;
        self.settings_open = true;
    }

    /// Returns the active [`AppConfig`] (live-previewed from `settings_draft` while Settings is open).
    #[must_use]
    pub fn effective_config(&self) -> &AppConfig {
        if self.settings_open {
            &self.settings_draft.config
        } else {
            &self.config
        }
    }

    /// Returns the active Liquid Glass transparency (live-previewed from `settings_draft` while Settings is open).
    #[must_use]
    pub fn effective_glass_transparency(&self) -> u8 {
        self.effective_config().glass_transparency_percent
    }

    /// Returns the active widget style (live-previewed from `settings_draft` while Settings is open).
    #[must_use]
    pub fn effective_widget_style(&self) -> WidgetStyle {
        self.effective_config().widget_style
    }

    /// Enters offline Demo Mode populated with [`demo_dashboard_data`].
    pub fn enter_demo_mode(&mut self) {
        let demo = demo_dashboard_data();
        self.now_utc = demo.fetched_at_utc + 60;
        self.dashboard = Some(demo);
        self.demo_mode = true;
        self.is_initial_loading = false;
        self.is_refreshing = false;
        self.connection_status = ConnectionStatus::DemoMode;
        self.banners.clear();
    }
}

/// Renders the entire RustGameLauncher UI inside an `&egui::Context` (convenience wrapper for tests).
pub fn render_root(ctx: &egui::Context, state: &mut UiState) -> Vec<UiIntent> {
    let mut intents = Vec::new();
    let monitor =
        crate::config::resolve_target_monitor(state.effective_config(), &state.available_monitors);
    let ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
    let (target_w, mut target_h) =
        crate::config::compute_window_size_for_monitor(state.effective_config(), monitor, ppp);
    if state.settings_open {
        target_h = target_h.max(680.0);
    }
    let _ = egui::Area::new(egui::Id::unique("steam_pulse_root_area"))
        .fixed_pos(egui::pos2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_min_size(Vec2::new(target_w, target_h));
            ui.set_max_size(Vec2::new(target_w, target_h));
            intents = render_root_ui(ui, state);
        });
    intents
}

/// Computes an initial side-by-side position for the separate Settings OS window
/// directly beside the main widget (preferring right side, falling back to left).
#[must_use]
pub fn compute_settings_window_pos(ctx: &egui::Context) -> Option<egui::Pos2> {
    let (outer_rect, monitor_size) =
        ctx.input(|i| (i.viewport().outer_rect, i.viewport().monitor_size));
    let rect = outer_rect?;
    let gap = 16.0_f32;
    let win_w = settings::SETTINGS_WINDOW_WIDTH;
    let win_h = settings::SETTINGS_WINDOW_HEIGHT;

    let x = if let Some(mon) = monitor_size {
        if rect.max.x + gap + win_w <= mon.x - 12.0 {
            rect.max.x + gap
        } else if rect.min.x - gap - win_w >= 12.0 {
            rect.min.x - gap - win_w
        } else {
            (mon.x - win_w - 24.0).max(12.0)
        }
    } else {
        rect.max.x + gap
    };
    let y = if let Some(mon) = monitor_size {
        rect.min.y.clamp(24.0, (mon.y - win_h - 48.0).max(24.0))
    } else {
        rect.min.y.max(24.0)
    };
    Some(egui::pos2(x.round(), y.round()))
}

/// Core immediate-mode renderer called from `eframe::App::ui` and headless `egui_kittest`.
pub fn render_root_ui(ui: &mut egui::Ui, state: &mut UiState) -> Vec<UiIntent> {
    if !state.theme_applied {
        apply_theme(ui.ctx());
        state.theme_applied = true;
    }

    let mut intents = Vec::new();
    let eff_cfg = state.effective_config().clone();
    if eff_cfg.epic_enabled && !state.demo_mode {
        state.settings_draft.epic.scan(ui.ctx());
    } else if !state.settings_open && state.settings_draft.epic.ready.is_some() {
        state.settings_draft.epic = Default::default();
    }
    let accent_key = (eff_cfg.accent_theme, state.system_accent_rgb);
    if state.last_applied_accent != Some(accent_key) {
        let palette = theme::accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
        theme::apply_accent_visuals(ui.ctx(), palette);
        state.last_applied_accent = Some(accent_key);
    }

    if state.quick_peek_active && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        intents.push(UiIntent::ExitQuickPeek);
    }

    let text = UiText::for_lang(eff_cfg.language);
    let accent = theme::accent_palette(eff_cfg.accent_theme, state.system_accent_rgb);
    let widget_style = eff_cfg.widget_style;
    let transparency = eff_cfg.glass_transparency_percent;
    let locked_desktop = state.config.window_pin_mode == crate::config::WindowPinMode::PinToDesktop;
    let monitor = crate::config::resolve_target_monitor(&eff_cfg, &state.available_monitors);
    let native_ppp = ui.ctx().native_pixels_per_point().unwrap_or(1.0);
    let (_, target_h) =
        crate::config::compute_window_size_for_monitor(&eff_cfg, monitor, native_ppp);

    let show_onboarding = !state.demo_mode
        && !state.config.is_configured()
        && state.dashboard.is_none()
        && !state.is_initial_loading;

    if eff_cfg.layout_mode == LayoutMode::HorizontalDock && !show_onboarding {
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            let mut dock_offset = state.dock_resize_drag_offset_x;
            dock::render_horizontal_dock(ui, state, &eff_cfg, &mut dock_offset, &mut intents);
            state.dock_resize_drag_offset_x = dock_offset;
            render_toast(ui, state);
        });
    } else {
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            let shell_rect = ui.max_rect();
            let show_resize_grip = !locked_desktop && !show_onboarding;
            if !locked_desktop {
                let drag_bottom = if show_resize_grip {
                    (shell_rect.bottom() - 10.0).max(shell_rect.top() + 20.0)
                } else {
                    shell_rect.bottom()
                };
                let drag_rect = egui::Rect::from_min_max(
                    shell_rect.left_top(),
                    egui::pos2(shell_rect.right(), drag_bottom),
                );
                let bg_drag = ui.interact(
                    drag_rect,
                    ui.scope_id().with("shell_drag_bg"),
                    Sense::drag(),
                );
                if bg_drag.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }

            let frame_resp = shell_frame(
                widget_style,
                eff_cfg.enable_vibrancy,
                state.native_dwm_blur_active,
                transparency,
            )
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(
                    theme::CONTENT_WIDTH,
                    (target_h - 27.0).max(320.0),
                ));
                ui.spacing_mut().item_spacing.y = 0.0;

                theme::draw_liquid_glass_shell(
                    ui.painter(),
                    shell_rect,
                    widget_style,
                    eff_cfg.enable_vibrancy,
                    state.native_dwm_blur_active,
                    transparency,
                );

                // Block A: Header (always visible, stays live and unobstructed beside Settings)
                header::render_header(ui, state, &mut intents);
                ui.add_space(8.0);

                // Granular inline error/warning banners (dismissible)
                render_banners(ui, &state.banners, text, &mut intents);

                if show_onboarding {
                    let preview_area_top = ui.cursor().top();
                    let preview_rect = egui::Rect::from_min_max(
                        egui::pos2(ui.max_rect().left(), preview_area_top),
                        egui::pos2(ui.max_rect().right(), ui.max_rect().bottom() - 32.0),
                    );

                    let mut preview_state = UiState::new(eff_cfg.clone());
                    preview_state.enter_demo_mode();
                    let mut dummy_intents = Vec::new();
                    ui.scope_builder(egui::UiBuilder::new().max_rect(preview_rect), |ui| {
                        ui.add_enabled_ui(false, |ui| {
                            ui.push_id("onboard_preview", |ui| {
                                render_dashboard_blocks(
                                    ui,
                                    &preview_state,
                                    &eff_cfg,
                                    &mut dummy_intents,
                                );
                            });
                        });
                    });

                    if widget_style == WidgetStyle::FrostedPanel {
                        ui.painter().rect_filled(
                            preview_rect.expand(4.0),
                            CornerRadius::same(16),
                            egui::Color32::from_rgba_unmultiplied(10, 14, 24, 152),
                        );
                    }

                    ui.scope_builder(egui::UiBuilder::new().max_rect(preview_rect), |ui| {
                        onboarding::render_onboarding(ui, eff_cfg.language, &mut intents);
                    });

                    let remaining = (ui.max_rect().bottom() - 32.0 - ui.cursor().top()).max(0.0);
                    ui.add_space(remaining);
                } else {
                    let has_np = state
                        .dashboard
                        .as_ref()
                        .and_then(|d| d.now_playing.as_ref())
                        .is_some();
                    let has_dl = !state.local_steam.active_downloads.is_empty();
                    let est_body_h = estimate_rendered_body_height(&eff_cfg, has_np, has_dl);
                    let body_avail_h = (ui.available_height() - 30.0).max(160.0);

                    if est_body_h > body_avail_h + 2.0 {
                        ScrollArea::vertical()
                            .id_salt("dashboard_body_scroll")
                            .max_height(body_avail_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                render_dashboard_blocks(ui, state, &eff_cfg, &mut intents);
                            });
                    } else {
                        render_dashboard_blocks(ui, state, &eff_cfg, &mut intents);
                    }

                    let remaining = (ui.available_height() - 30.0).max(6.0);
                    ui.add_space(remaining);
                }

                footer::render_footer(ui, state, &mut intents);
                render_toast(ui, state);
            });
            let _ = frame_resp;

            if show_resize_grip {
                render_bottom_resize_grip(
                    ui,
                    shell_rect,
                    target_h,
                    accent.primary,
                    text,
                    &mut state.resize_drag_offset_y,
                    &mut intents,
                );
            }
        });
    }

    if state.settings_open {
        if state.settings_window_pos.is_none() {
            state.settings_window_pos = compute_settings_window_pos(ui.ctx());
        }
        let mut focus_ql = state.focus_quick_launch;
        let owned_games = state
            .dashboard
            .as_ref()
            .map(|d| d.owned_games.as_slice())
            .unwrap_or(&[]);
        let analytics = state.dashboard.as_ref().map(|d| &d.analytics);
        settings::render_settings_viewport(
            ui.ctx(),
            &mut state.settings_draft,
            owned_games,
            analytics,
            &state.available_monitors,
            state.system_accent_rgb,
            native_ppp,
            &mut focus_ql,
            state.settings_window_pos,
            &mut intents,
        );
        state.focus_quick_launch = focus_ql;
    }

    intents
}

fn render_bottom_resize_grip(
    ui: &mut egui::Ui,
    shell_rect: egui::Rect,
    fallback_h: f32,
    accent: egui::Color32,
    text: &'static UiText,
    drag_offset_y: &mut Option<f32>,
    intents: &mut Vec<UiIntent>,
) {
    let grip_rect = egui::Rect::from_min_max(
        egui::pos2(shell_rect.left() + 36.0, shell_rect.bottom() - 10.0),
        egui::pos2(shell_rect.right() - 36.0, shell_rect.bottom()),
    );
    let grip_resp = ui.interact(
        grip_rect,
        ui.scope_id().with("bottom_resize_grip"),
        Sense::click_and_drag(),
    );
    grip_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.resize_grip_a11y));

    let active = grip_resp.hovered() || grip_resp.dragged();
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }

    let pill_rect = egui::Rect::from_center_size(
        egui::pos2(shell_rect.center().x, shell_rect.bottom() - 4.5),
        Vec2::new(38.0, 3.0),
    );
    let pill_col = if active {
        accent
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 48)
    };
    ui.painter()
        .rect_filled(pill_rect, CornerRadius::same(2), pill_col);

    let actual_h = shell_rect
        .height()
        .max(fallback_h)
        .max(crate::config::MIN_WINDOW_HEIGHT);
    if grip_resp.drag_started()
        && let Some(pos) = ui.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
    {
        *drag_offset_y = Some(actual_h - pos.y);
    }
    if grip_resp.dragged() {
        let new_h = if let (Some(offset), Some(pos)) = (
            *drag_offset_y,
            ui.input(|i| i.pointer.latest_pos().or(i.pointer.interact_pos())),
        ) {
            pos.y + offset
        } else {
            actual_h + grip_resp.drag_delta().y
        };
        let clamped = new_h
            .clamp(
                crate::config::MIN_WINDOW_HEIGHT,
                crate::config::MAX_WINDOW_HEIGHT,
            )
            .round() as u16;
        if (f32::from(clamped) - actual_h).abs() >= 1.0 {
            intents.push(UiIntent::LiveResizeHeight {
                height: clamped,
                commit: false,
            });
        }
    }
    if grip_resp.drag_stopped() {
        let new_h = if let (Some(offset), Some(pos)) = (
            drag_offset_y.take(),
            ui.input(|i| i.pointer.latest_pos().or(i.pointer.interact_pos())),
        ) {
            pos.y + offset
        } else {
            actual_h + grip_resp.drag_delta().y
        };
        let clamped = new_h
            .clamp(
                crate::config::MIN_WINDOW_HEIGHT,
                crate::config::MAX_WINDOW_HEIGHT,
            )
            .round() as u16;
        intents.push(UiIntent::LiveResizeHeight {
            height: clamped,
            commit: true,
        });
    }
    let grip_resp = grip_resp.on_hover_ui(|ui| {
        theme::show_frosted_tooltip_body(ui, text.resize_grip_tooltip, None);
    });
    if grip_resp.double_clicked() {
        intents.push(UiIntent::ToggleFitMonitor);
    }
}

fn render_toast(ui: &mut egui::Ui, state: &mut UiState) {
    if let Some((msg, shown_at)) = &state.toast {
        if shown_at.elapsed().as_secs() < 4 {
            let toast_rect = egui::Rect::from_center_size(
                egui::pos2(ui.max_rect().center().x, ui.max_rect().bottom() - 48.0),
                Vec2::new((ui.max_rect().width() - 36.0).min(380.0), 28.0),
            );
            theme::draw_pill_shadow(ui.painter(), toast_rect, 10);
            ui.painter()
                .rect_filled(toast_rect, CornerRadius::same(10), Palette::TOOLTIP_BG);
            ui.painter().rect_stroke(
                toast_rect,
                CornerRadius::same(10),
                Stroke::new(1.0, Palette::TOOLTIP_BORDER),
                StrokeKind::Inside,
            );
            ui.painter().text(
                toast_rect.center(),
                egui::Align2::CENTER_CENTER,
                msg,
                egui::FontId::proportional(10.5),
                Palette::TEXT_PRIMARY,
            );
        } else {
            state.toast = None;
        }
    }
}

fn estimate_rendered_body_height(cfg: &AppConfig, has_np: bool, has_dl: bool) -> f32 {
    let mut h = 0.0_f32;
    for sec in &cfg.section_order {
        match sec {
            DashboardSection::NowPlaying if cfg.show_now_playing_banner && has_np => h += 52.0,
            DashboardSection::StatsStrip if cfg.show_stats_strip => h += 52.0,
            DashboardSection::Downloads if cfg.show_downloads_card && has_dl => h += 66.0,
            DashboardSection::Games if cfg.show_games_block => {
                let n = f32::from(cfg.games_count.clamp(
                    crate::config::MIN_GAMES_COUNT,
                    crate::config::MAX_GAMES_COUNT,
                ));
                h += 18.0 + n * 60.0 + (n - 1.0) * 5.0 + 10.0;
            }
            DashboardSection::FriendsAndQuickLaunch
                if cfg.friends_visible() || cfg.show_quick_launch_block =>
            {
                let fh = friends::compute_friends_card_height(cfg.friends_max_visible);
                let qlh = friends::BENTO_ROW_HEIGHT;
                let row_h = if cfg.friends_visible() && cfg.show_quick_launch_block {
                    fh.max(qlh)
                } else if cfg.friends_visible() {
                    fh
                } else {
                    qlh
                };
                h += row_h + 10.0;
            }
            DashboardSection::Playtime if cfg.show_playtime_chart => h += 174.0,
            DashboardSection::WishlistDeals if cfg.show_wishlist_deals && !cfg.paired_feeds() => {
                h += wishlist::WISHLIST_CARD_HEIGHT + 10.0;
            }
            DashboardSection::GameNews if cfg.show_game_news => {
                h += news::NEWS_CARD_HEIGHT + 10.0;
            }
            DashboardSection::RareAchievements if cfg.show_rare_achievements => {
                h += achievements_showcase::ACH_SHOWCASE_HEIGHT + 10.0;
            }
            DashboardSection::Screenshots if cfg.show_screenshots_strip => {
                h += screenshots::SCREENSHOTS_CARD_HEIGHT + 10.0;
            }
            _ => {}
        }
    }
    h
}

fn render_dashboard_blocks(
    ui: &mut egui::Ui,
    state: &UiState,
    eff_cfg: &AppConfig,
    intents: &mut Vec<UiIntent>,
) {
    let mut sections = eff_cfg.section_order.iter();
    let paired = eff_cfg.paired_feeds();
    while let Some(section) = sections.next() {
        if paired
            && matches!(
                section,
                DashboardSection::WishlistDeals | DashboardSection::GameNews
            )
        {
            sections.next();
            let news = usize::from(*section == DashboardSection::WishlistDeals);
            ui.columns(2, |cols| {
                wishlist::render_wishlist_card(&mut cols[1 - news], state, intents);
                news::render_news_card(&mut cols[news], state, intents);
            });
            ui.add_space(8.);
            continue;
        }
        let rendered = match section {
            DashboardSection::NowPlaying if eff_cfg.show_now_playing_banner => {
                now_playing::render_now_playing_banner(ui, state, intents)
            }
            DashboardSection::StatsStrip if eff_cfg.show_stats_strip => {
                render_stats_strip(ui, state, eff_cfg);
                true
            }
            DashboardSection::Downloads if eff_cfg.show_downloads_card => {
                downloads::render_downloads_section(ui, state)
            }
            DashboardSection::Games if eff_cfg.show_games_block => {
                games::render_games_section(ui, state, intents);
                true
            }
            DashboardSection::FriendsAndQuickLaunch
                if eff_cfg.friends_visible() || eff_cfg.show_quick_launch_block =>
            {
                let total_w = ui.available_width();
                let friends_h = friends::compute_friends_card_height(eff_cfg.friends_max_visible);
                let ql_min_h = friends::BENTO_ROW_HEIGHT;
                let row_h = if eff_cfg.friends_visible() && eff_cfg.show_quick_launch_block {
                    friends_h.max(ql_min_h)
                } else if eff_cfg.friends_visible() {
                    friends_h
                } else {
                    ql_min_h
                };

                if eff_cfg.friends_visible() && eff_cfg.show_quick_launch_block {
                    let left_w = ((total_w - BENTO_GUTTER) * 0.594).floor();
                    let right_w = (total_w - BENTO_GUTTER - left_w).max(168.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = BENTO_GUTTER;
                        friends::render_friends_card(ui, left_w, row_h, state, intents);
                        quick_launch::render_quick_launch_card(ui, right_w, row_h, state, intents);
                    });
                } else if eff_cfg.friends_visible() {
                    friends::render_friends_card(ui, total_w, row_h, state, intents);
                } else {
                    quick_launch::render_quick_launch_card(ui, total_w, row_h, state, intents);
                }
                true
            }
            DashboardSection::Playtime if eff_cfg.show_playtime_chart => {
                playtime_chart::render_playtime_section(ui, state, intents);
                true
            }
            DashboardSection::WishlistDeals if eff_cfg.show_wishlist_deals => {
                wishlist::render_wishlist_card(ui, state, intents);
                true
            }
            DashboardSection::GameNews if eff_cfg.show_game_news => {
                news::render_news_card(ui, state, intents);
                true
            }
            DashboardSection::RareAchievements if eff_cfg.show_rare_achievements => {
                achievements_showcase::render_achievements_showcase_card(ui, state, intents);
                true
            }
            DashboardSection::Screenshots if eff_cfg.show_screenshots_strip => {
                screenshots::render_screenshots_card(ui, state, intents);
                true
            }
            _ => false,
        };
        if rendered {
            ui.add_space(8.0);
        }
    }
}

/// Renders the 4-column Apple Bento Steam Summary Strip (`height = 44px`, `gap = 8px`).
fn render_stats_strip(ui: &mut egui::Ui, state: &UiState, eff_cfg: &AppConfig) {
    const STRIP_H: f32 = 44.0;
    const TILE_GAP: f32 = 8.0;

    let text = UiText::for_lang(eff_cfg.language);
    let widget_style = eff_cfg.widget_style;
    let native_blur = state.native_dwm_blur_active;
    let transparency = eff_cfg.glass_transparency_percent;

    let total_w = ui.available_width();
    let tile_w = ((total_w - TILE_GAP * 3.0) / 4.0).floor();
    let last_tile_w = (total_w - TILE_GAP * 3.0 - tile_w * 3.0).max(tile_w);

    let Some(dashboard) = &state.dashboard else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = TILE_GAP;
            for idx in 0..4 {
                let w = if idx == 3 { last_tile_w } else { tile_w };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, STRIP_H), Sense::hover());
                theme::draw_skeleton_rect(
                    ui.painter(),
                    rect,
                    theme::STATS_TILE_RADIUS,
                    ui.input(|i| i.time),
                );
            }
        });
        return;
    };

    let library_val = format_thousands(eff_cfg.language, dashboard.total_owned_games);
    let lifetime_hrs = dashboard.total_lifetime_playtime_mins / 60;
    let lifetime_val = format!(
        "{}{}",
        format_thousands(eff_cfg.language, lifetime_hrs),
        text.hour_unit_short
    );
    let recent_2w_val = crate::i18n::format_hours_f64_short(
        eff_cfg.language,
        dashboard.total_playtime_2weeks_hours(),
    );
    let level_val = match dashboard.profile.steam_level {
        Some(lvl) => match eff_cfg.language {
            Language::Ukrainian => format!("Рів. {lvl}"),
            Language::English => format!("Lv. {lvl}"),
        },
        None => "—".to_owned(),
    };

    let items = [
        (library_val, text.stat_library_games, Palette::TEXT_PRIMARY),
        (lifetime_val, text.stat_total_hours, Palette::ACCENT_BLUE),
        (recent_2w_val, text.stat_recent_2w, Palette::TOTAL_PILL_TEXT),
        (
            level_val,
            text.stat_steam_level,
            Palette::STATUS_ONLINE_TEXT,
        ),
    ];

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = TILE_GAP;
        for (idx, (value, label, value_color)) in items.into_iter().enumerate() {
            let w = if idx == 3 { last_tile_w } else { tile_w };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, STRIP_H), Sense::hover());
            let a11y_label = format!("{label}: {value}");
            resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, a11y_label.clone()));

            let hover_t = ui.ctx().animate_bool_with_time(
                ui.scope_id().with(("stats_strip_tile", idx)),
                resp.hovered(),
                0.14,
            );
            theme::draw_liquid_glass_card(
                ui.painter(),
                rect,
                theme::STATS_TILE_RADIUS,
                hover_t * 0.55,
                widget_style,
                native_blur,
                transparency,
            );

            let inner_w = (rect.width() - 12.0).max(28.0);
            let painter = ui.painter();

            let val_job = theme::singleline_layout_job(
                value,
                egui::FontId::proportional(13.6),
                value_color,
                inner_w,
            );
            let val_galley = painter.layout_job(val_job);
            painter.galley(
                egui::pos2(
                    rect.center().x - val_galley.size().x * 0.5,
                    rect.top() + 8.5,
                ),
                val_galley,
                value_color,
            );

            let lbl_job = theme::singleline_layout_job(
                label.to_uppercase(),
                egui::FontId::proportional(7.8),
                Palette::TEXT_MUTED,
                inner_w,
            );
            let lbl_galley = painter.layout_job(lbl_job);
            painter.galley(
                egui::pos2(
                    rect.center().x - lbl_galley.size().x * 0.5,
                    rect.bottom() - 10.5 - lbl_galley.size().y * 0.5,
                ),
                lbl_galley,
                Palette::TEXT_MUTED,
            );
        }
    });
}

fn format_thousands(lang: Language, n: u32) -> String {
    let s = n.to_string();
    let sep = match lang {
        Language::Ukrainian => ' ',
        Language::English => ',',
    };
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(b as char);
    }
    out
}

fn render_banners(
    ui: &mut egui::Ui,
    banners: &[UiBanner],
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    for (idx, banner) in banners.iter().take(2).enumerate() {
        let (bg, border, fg) = match banner.severity {
            BannerSeverity::Error => (
                Palette::ERROR_BG,
                Palette::ERROR_BORDER,
                Palette::ERROR_TEXT,
            ),
            BannerSeverity::Warning => (Palette::WARN_BG, Palette::WARN_BORDER, Palette::WARN_TEXT),
            BannerSeverity::Info => (Palette::INFO_BG, Palette::INFO_BORDER, Palette::INFO_TEXT),
        };

        Frame::new()
            .fill(bg)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (ico_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    icons::alert(ui.painter(), ico_rect, fg);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(&banner.title).size(10.8).strong().color(fg));
                        if let Some(detail) = &banner.detail {
                            ui.label(
                                RichText::new(detail)
                                    .size(9.5)
                                    .color(Palette::TEXT_SECONDARY),
                            );
                        }
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if banner.dismissible {
                            let (x_rect, x_resp) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                            x_resp.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, text.dismiss_banner)
                            });
                            icons::close_x(ui.painter(), x_rect.shrink(3.0), fg);
                            if x_resp.clicked() {
                                intents.push(UiIntent::DismissBanner(idx));
                            }
                        }
                        if let Some(action) = banner.action {
                            let label = match action {
                                BannerAction::OpenSettings => text.fix_in_settings,
                                BannerAction::RetrySync => text.retry,
                            };
                            if ui
                                .add(egui::Button::new(RichText::new(label).size(9.5).color(fg)))
                                .clicked()
                            {
                                match action {
                                    BannerAction::OpenSettings => {
                                        intents.push(UiIntent::OpenSettings {
                                            focus_quick_launch: false,
                                        });
                                    }
                                    BannerAction::RetrySync => {
                                        intents.push(UiIntent::TriggerRefresh);
                                    }
                                }
                            }
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }
}
