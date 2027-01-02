//! `eframe::App` shell wiring UI intents, background worker events, tray actions, and platform effects.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use egui::{ColorImage, TextureOptions, Vec2, ViewportCommand};
use raw_window_handle::HasWindowHandle;
use tracing::{info, warn};

use crate::api::{SteamApi, SteamApiError};
use crate::config::{
    AppConfig, Language, LayoutMode, MAX_DOCK_WIDTH, MAX_WINDOW_HEIGHT, MIN_DOCK_WIDTH,
    MIN_WINDOW_HEIGHT, MonitorAnchor, QuickPeekHotkey, WidgetHeightMode, WidgetStyle,
    WindowPinMode, compute_window_size_for_monitor, load_config, resolve_target_monitor,
    save_config_atomic, validate_steam_id64,
};
use crate::db::PulseDb;
use crate::i18n::UiText;
use crate::models::{BannerAction, ConnectionStatus, UiBanner};
use crate::platform::{
    AutostartManager, WindowPlatform, compute_anchored_position, copy_image_to_clipboard,
};
use crate::steam_links::LinkOpener;
use crate::steam_local::pick_random_installed_game;
use crate::tray::{TrayAction, TrayController};
use crate::ui::settings::{settings_viewport_id, settings_window_title};
use crate::ui::{
    ConnectionTestState, UiIntent, UiState, compute_settings_window_pos, render_root_ui,
};
use crate::worker::{AssetKey, UiToWorkerCmd, WorkerHandle, WorkerToUiEvent};

/// Runtime dependencies injected into [`SteamPulseApp`].
pub struct AppDependencies {
    pub config_path: PathBuf,
    pub db_path: PathBuf,
    pub api: Arc<dyn SteamApi>,
    pub link_opener: Arc<dyn LinkOpener>,
    pub autostart: Box<dyn AutostartManager>,
    pub platform: Box<dyn WindowPlatform>,
    pub tray: Box<dyn TrayController>,
    pub start_in_demo: bool,
    pub start_minimized: bool,
    pub no_tray: bool,
}

/// Top-level `eframe` application owning UI state, background worker, tray, and platform hooks.
pub struct SteamPulseApp {
    config_path: PathBuf,
    link_opener: Arc<dyn LinkOpener>,
    autostart: Box<dyn AutostartManager>,
    platform: Box<dyn WindowPlatform>,
    tray: Box<dyn TrayController>,
    cache_bytes: u64,
    worker: Option<WorkerHandle>,
    api: Arc<dyn SteamApi>,
    db_path: PathBuf,
    presence: Option<crate::models::FriendsListState>,
    giveaways: crate::giveaways::Feed,
    epic_monitor: crate::epic_presence::Monitor,
    pending_assets: std::collections::HashMap<AssetKey, (usize, usize, Vec<u8>)>,
    ui_state: UiState,
    window_visible: bool,
    quick_peek_was_hidden: bool,
    no_tray: bool,
    really_quit: bool,
    renderer_arg: Option<String>,
    updates: Option<std::sync::mpsc::Receiver<(PathBuf, std::fs::File)>>,
    initial_platform_applied: bool,
    pending_window_pos: Option<([i32; 2], Instant)>,
    last_viewport_size: (u16, u32, u32),
    settings_window_styled: bool,
    last_settings_title: String,
    last_applied_dwm_blur: Option<bool>,
    last_applied_hotkey: Option<QuickPeekHotkey>,
    last_applied_anchor: Option<(Option<usize>, MonitorAnchor, u16, LayoutMode, u32, u32)>,
    last_diagnostics_refresh: Option<(Instant, Language, u64)>,
    lucky_roll_counter: u64,
}

const MAX_PENDING_ASSETS: usize = 32;

impl SteamPulseApp {
    pub fn with_updates(mut self, rx: std::sync::mpsc::Receiver<(PathBuf, std::fs::File)>) -> Self {
        self.updates = Some(rx);
        self
    }

    /// Preserves an explicit `--renderer <name>` CLI override across automatic update restarts.
    #[must_use]
    pub fn with_renderer_arg(mut self, arg: Option<String>) -> Self {
        self.renderer_arg = arg;
        self
    }

    /// Returns `true` after the user triggers an explicit quit.
    #[must_use]
    pub fn wants_quit(&self) -> bool {
        self.really_quit
    }

    /// Returns a handle to the background worker's shared Tokio runtime, if running.
    #[must_use]
    pub fn worker_runtime_handle(&self) -> Option<tokio::runtime::Handle> {
        self.worker.as_ref().and_then(WorkerHandle::runtime_handle)
    }

    fn restart_if_ready(&mut self, ctx: &egui::Context) {
        if self.really_quit
            || self.ui_state.settings_open
            || (self.window_visible && self.pending_window_pos.is_some())
        {
            return;
        }
        let Some(rx) = &self.updates else { return };
        let (exe, _guard) = match rx.try_recv() {
            Ok(update) => update,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {
                self.updates = None;
                return;
            }
        };
        self.updates = None;
        let mut child = std::process::Command::new(exe);
        child.env("STEAM_PULSE_RESTART_PARENT", std::process::id().to_string());
        if let Some(dir) = self.config_path.parent() {
            child.arg("--config-dir").arg(dir);
        }
        if let Some(renderer) = &self.renderer_arg {
            child.arg("--renderer").arg(renderer);
        }
        if self.no_tray {
            child.arg("--no-tray");
        } else if !self.window_visible {
            child.arg("--minimized");
        }
        match child.spawn() {
            Ok(_) => self.quit(ctx),
            Err(err) => warn!("Automatic restart failed, keeping current session: {err}"),
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.really_quit = true;
        self.ui_state.settings_open = false;
        if let Some(worker) = &mut self.worker {
            worker.shutdown();
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Initializes app state, loads config and cached SQLite dashboard, and spawns the background worker.
    pub fn new(ctx: &egui::Context, deps: AppDependencies) -> Self {
        crate::ui::theme::apply_theme(ctx);

        let cfg = load_config(&deps.config_path)
            .unwrap_or_else(|err| {
                warn!("Failed to load config at {:?}: {err}", deps.config_path);
                AppConfig::default()
            })
            .normalized();

        let scale = f32::from(cfg.widget_scale_percent) / 100.0;
        if (scale - 1.0).abs() > 0.001 {
            ctx.set_zoom_factor(scale);
        }

        let mut ui_state = UiState::new(cfg.clone());
        ui_state.mark_theme_applied();
        ui_state.system_accent_rgb = deps.platform.read_system_accent_color();
        ui_state.available_monitors = deps.platform.list_monitors();

        let worker = if deps.start_in_demo {
            ui_state.enter_demo_mode();
            None
        } else {
            if cfg.is_configured()
                && let Ok(sid) = cfg.parsed_steam_id64()
                && let Ok(db) = PulseDb::open(&deps.db_path)
            {
                if let Ok(Some(mut cached)) = db.get_cached_dashboard(sid) {
                    cached.is_cached_stale = true;
                    ui_state.dashboard = Some(cached);
                    ui_state.connection_status = ConnectionStatus::Connecting;
                } else {
                    ui_state.is_initial_loading = true;
                    ui_state.connection_status = ConnectionStatus::Connecting;
                }
                let _ = db.shrink_memory();
            } else if cfg.is_configured() {
                ui_state.is_initial_loading = true;
                ui_state.connection_status = ConnectionStatus::Connecting;
            }

            let repaint_ctx = ctx.clone();
            let repaint_cb = Arc::new(move || repaint_ctx.request_repaint());
            match WorkerHandle::spawn(cfg, deps.db_path.clone(), deps.api.clone(), repaint_cb) {
                Ok(handle) => Some(handle),
                Err(err) => {
                    warn!("Failed to start background worker: {err}");
                    ui_state.connection_status = ConnectionStatus::Error(err.to_string());
                    ui_state.banners.push(UiBanner::error(
                        "Background worker failed to start",
                        Some(err.to_string()),
                        None,
                    ));
                    None
                }
            }
        };

        if deps.start_minimized
            && let Some(w) = &worker
        {
            w.set_visible(false);
        }

        ui_state
            .settings_draft
            .epic
            .set_runtime_handle(worker.as_ref().and_then(WorkerHandle::runtime_handle));

        let initial_ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
        let initial_mon = resolve_target_monitor(&ui_state.config, &ui_state.available_monitors);
        let (initial_w, initial_h) =
            compute_window_size_for_monitor(&ui_state.config, initial_mon, initial_ppp);
        let initial_scale = ui_state.config.widget_scale_percent;

        Self {
            config_path: deps.config_path,
            link_opener: deps.link_opener,
            autostart: deps.autostart,
            platform: deps.platform,
            tray: deps.tray,
            worker,
            cache_bytes: 0,
            api: deps.api,
            db_path: deps.db_path,
            presence: None,
            giveaways: Default::default(),
            epic_monitor: Default::default(),
            pending_assets: std::collections::HashMap::new(),
            ui_state,
            window_visible: !deps.start_minimized,
            quick_peek_was_hidden: false,
            no_tray: deps.no_tray,
            really_quit: false,
            renderer_arg: None,
            updates: None,
            initial_platform_applied: false,
            pending_window_pos: None,
            last_viewport_size: (
                initial_scale,
                initial_w.round() as u32,
                initial_h.round() as u32,
            ),
            settings_window_styled: false,
            last_settings_title: String::new(),
            last_applied_dwm_blur: None,
            last_applied_hotkey: None,
            last_applied_anchor: None,
            last_diagnostics_refresh: None,
            lucky_roll_counter: 1,
        }
    }

    fn toggle_quick_peek(&mut self, ctx: &egui::Context, window: &dyn HasWindowHandle) {
        if self.ui_state.quick_peek_active {
            self.exit_quick_peek(ctx, window);
        } else {
            self.quick_peek_was_hidden = !self.window_visible;
            self.window_visible = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            self.platform.set_quick_peek_active(
                window,
                ctx,
                true,
                self.ui_state.config.window_pin_mode,
            );
            self.ui_state.quick_peek_active = true;
            ctx.request_repaint();
        }
    }

    fn exit_quick_peek(&mut self, ctx: &egui::Context, window: &dyn HasWindowHandle) {
        if !self.ui_state.quick_peek_active {
            return;
        }
        self.platform.set_quick_peek_active(
            window,
            ctx,
            false,
            self.ui_state.config.window_pin_mode,
        );
        self.ui_state.quick_peek_active = false;
        if self.quick_peek_was_hidden && !self.no_tray {
            self.window_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.quick_peek_was_hidden = false;
        self.sync_tray_state();
        ctx.request_repaint();
    }

    fn sync_tray_state(&mut self) {
        if let Some(worker) = &self.worker {
            worker.set_visible(self.window_visible);
        }
        if !self.window_visible {
            self.epic_monitor.stop();
            self.ui_state.epic_presence = crate::epic_presence::Snapshot::Looking;
        }
        self.tray.sync_state(
            self.window_visible,
            self.ui_state.config.window_pin_mode,
            self.ui_state.config.layout_mode,
            self.ui_state.config.language,
        );
    }

    fn apply_monitor_anchor(&mut self, ctx: &egui::Context, force: bool) {
        let cfg = &self.ui_state.config;
        let raw_ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
        let ppp = if raw_ppp.is_finite() && raw_ppp > 0.25 {
            raw_ppp
        } else {
            1.0
        };
        let target_mon = resolve_target_monitor(cfg, &self.ui_state.available_monitors);
        let (w, h) = compute_window_size_for_monitor(cfg, target_mon, ppp);
        let key = (
            cfg.monitor_index,
            cfg.monitor_anchor,
            cfg.anchor_margin_px,
            cfg.layout_mode,
            w.round() as u32,
            h.round() as u32,
        );
        if !force && self.last_applied_anchor == Some(key) {
            return;
        }
        self.last_applied_anchor = Some(key);
        if cfg.monitor_anchor == MonitorAnchor::Free {
            return;
        }
        let Some(mon) = target_mon else {
            return;
        };
        let scale = f32::from(cfg.widget_scale_percent) / 100.0;
        let margin_phys = (f32::from(cfg.anchor_margin_px) * ppp).round() as i32;
        let win_w_phys = (w * scale * ppp).round() as i32;
        let win_h_phys = (h * scale * ppp).round() as i32;
        if let Some([x, y]) =
            compute_anchored_position(mon, cfg.monitor_anchor, margin_phys, win_w_phys, win_h_phys)
        {
            let pos_dip = egui::pos2(x as f32 / ppp, y as f32 / ppp);
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos_dip));
            self.ui_state.config.window_pos =
                Some([pos_dip.x.round() as i32, pos_dip.y.round() as i32]);
            self.pending_window_pos = None;
        }
    }

    fn handle_tray_actions(&mut self, ctx: &egui::Context, window: &dyn HasWindowHandle) {
        for action in self.tray.poll_actions() {
            match action {
                TrayAction::ToggleVisible => {
                    self.window_visible = !self.window_visible;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(self.window_visible));
                    if self.window_visible {
                        let _ = self
                            .platform
                            .apply_taskbar_visibility(window, self.ui_state.config.show_in_taskbar);
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    self.sync_tray_state();
                }
                TrayAction::ToggleQuickPeek => {
                    self.toggle_quick_peek(ctx, window);
                }
                TrayAction::ToggleLayoutMode => {
                    self.ui_state.config.layout_mode = match self.ui_state.config.layout_mode {
                        LayoutMode::VerticalBento => LayoutMode::HorizontalDock,
                        LayoutMode::HorizontalDock => LayoutMode::VerticalBento,
                    };
                    self.ui_state.settings_draft.config.layout_mode =
                        self.ui_state.config.layout_mode;
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                    self.sync_viewport_size(ctx);
                    self.apply_monitor_anchor(ctx, false);
                    self.sync_tray_state();
                    ctx.request_repaint();
                }
                TrayAction::ShowAndOpenSettings => {
                    self.window_visible = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    let _ = self
                        .platform
                        .apply_taskbar_visibility(window, self.ui_state.config.show_in_taskbar);
                    if self.ui_state.config.window_pin_mode == WindowPinMode::PinToDesktop
                        && !self.ui_state.quick_peek_active
                    {
                        self.platform.maintain_desktop_pin(window);
                    } else {
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    if !self.ui_state.settings_open {
                        self.ui_state.settings_window_pos = compute_settings_window_pos(ctx);
                        self.ui_state.open_settings(false);
                        self.settings_window_styled = false;
                    }
                    ctx.send_viewport_cmd_to(settings_viewport_id(), ViewportCommand::Focus);
                    ctx.request_repaint();
                    self.sync_tray_state();
                }
                TrayAction::RefreshNow => {
                    if let Some(worker) = &self.worker {
                        worker.send(UiToWorkerCmd::RefreshNow);
                    }
                }
                TrayAction::SetPinMode(mode) => {
                    let entered_pin_desktop = mode == WindowPinMode::PinToDesktop
                        && self.ui_state.config.window_pin_mode != mode;
                    self.ui_state.config.window_pin_mode = mode;
                    let _ = self.platform.apply_pin_mode(window, ctx, mode);
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                    self.sync_tray_state();
                    if entered_pin_desktop {
                        let msg =
                            UiText::for_lang(self.ui_state.config.language).pinned_locked_toast;
                        self.ui_state.show_toast(msg);
                    }
                }
                TrayAction::Quit => self.quit(ctx),
            }
        }
    }

    fn refresh_diagnostics(&mut self) {
        let lang = self.ui_state.effective_config().language;
        let cache_bytes = self.cache_bytes;
        let should_refresh = self.ui_state.settings_draft.diagnostics.is_empty()
            || !matches!(
                self.last_diagnostics_refresh,
                Some((ts, prev_lang, prev_cache))
                    if prev_lang == lang
                        && prev_cache == cache_bytes
                        && ts.elapsed() < Duration::from_secs(1)
            );
        if !should_refresh {
            return;
        }
        let last = self
            .ui_state
            .dashboard
            .as_ref()
            .and_then(|d| chrono::DateTime::from_timestamp(d.fetched_at_utc, 0))
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%H:%M:%S")
                    .to_string()
            })
            .unwrap_or_else(|| "—".into());
        let ram = process_ram();
        self.ui_state.settings_draft.diagnostics = format_diagnostics(lang, &ram, cache_bytes, &last);
        self.last_diagnostics_refresh = Some((Instant::now(), lang, cache_bytes));
    }

    fn handle_worker_events(&mut self, ctx: &egui::Context, window: &dyn HasWindowHandle) {
        let Some(worker) = &self.worker else {
            return;
        };
        worker.set_visible(self.window_visible);
        let lang = self.ui_state.config.language;
        for evt in worker.drain_events() {
            match evt {
                WorkerToUiEvent::SyncStarted { silent } => {
                    if !silent {
                        self.ui_state.is_refreshing = true;
                        self.ui_state.connection_status = ConnectionStatus::Refreshing;
                    }
                    if self.ui_state.dashboard.is_none() {
                        self.ui_state.is_initial_loading = true;
                    }
                }
                WorkerToUiEvent::CacheBytes(bytes) => self.cache_bytes = bytes,
                WorkerToUiEvent::KeepArtwork(keys) => {
                    let retain_fn = |k: &AssetKey| {
                        matches!(k, AssetKey::Avatar(_) | AssetKey::Screenshot(_))
                            || keys.contains(k)
                    };
                    self.ui_state.textures.retain(|k, _| retain_fn(k));
                    self.pending_assets.retain(|k, _| retain_fn(k));
                }
                WorkerToUiEvent::FriendsUpdated(friends) => {
                    let keep_avatar = |k: &AssetKey| {
                        !matches!(k, AssetKey::Avatar(id) if !matches!(&friends, crate::models::FriendsListState::Loaded { top_friends, .. } if top_friends.iter().any(|f| f.steam_id64 == *id)))
                    };
                    self.ui_state.textures.retain(|k, _| keep_avatar(k));
                    self.pending_assets.retain(|k, _| keep_avatar(k));
                    if let Some(data) = self.ui_state.dashboard.as_mut()
                        && !self.ui_state.demo_mode
                    {
                        data.friends.clone_from(&friends);
                    }
                    self.presence = Some(friends);
                }
                WorkerToUiEvent::DashboardUpdated(mut data) => {
                    if let Some(friends) = &self.presence {
                        data.friends.clone_from(friends);
                    }
                    self.ui_state.is_refreshing = false;
                    self.ui_state.is_initial_loading = false;
                    self.ui_state.demo_mode = false;
                    self.ui_state.connection_status = ConnectionStatus::Connected;
                    self.ui_state.dashboard = Some(*data);
                    self.ui_state.banners.retain(|b| {
                        !b.title.contains("Unable to reach Steam")
                            && !b.title.contains("Invalid Steam Web API")
                            && !b.title.contains("Не вдалося підключитися до Steam")
                            && !b.title.contains("Невірний ключ Steam Web API")
                    });
                }
                WorkerToUiEvent::LocalSteamUpdated(local) => {
                    let keep_shot = |k: &AssetKey| {
                        !matches!(k, AssetKey::Screenshot(path) if !local.recent_screenshots.iter().take(4).any(|shot| &shot.path == path))
                    };
                    self.ui_state.textures.retain(|k, _| keep_shot(k));
                    self.pending_assets.retain(|k, _| keep_shot(k));
                    self.ui_state.local_steam = *local;
                }
                WorkerToUiEvent::Notification(notif) => {
                    if let Err(err) =
                        self.platform
                            .send_desktop_notification(window, &notif.title, &notif.body)
                    {
                        warn!("Desktop notification failed: {err}");
                    }
                }
                WorkerToUiEvent::PartialWarning(banner) => {
                    if !self
                        .ui_state
                        .banners
                        .iter()
                        .any(|b| b.title == banner.title)
                    {
                        self.ui_state.banners.push(banner);
                    }
                }
                WorkerToUiEvent::SyncFailed(err) => {
                    self.ui_state.is_refreshing = false;
                    self.ui_state.is_initial_loading = false;
                    let banner =
                        banner_for_api_error(&err, self.ui_state.dashboard.is_some(), lang);
                    self.ui_state.connection_status = match err {
                        SteamApiError::RateLimited { retry_after_secs } => {
                            ConnectionStatus::RateLimited { retry_after_secs }
                        }
                        SteamApiError::Network(_) => ConnectionStatus::Offline,
                        other => ConnectionStatus::Error(other.to_string()),
                    };
                    self.ui_state.banners.retain(|b| b.title != banner.title);
                    self.ui_state.banners.insert(0, banner);
                }
                WorkerToUiEvent::ConnectionTested(res) => {
                    match res {
                        Ok(profile) => {
                            self.ui_state.settings_draft.test_state =
                                ConnectionTestState::Success(profile);
                        }
                        Err(err) => {
                            self.ui_state.settings_draft.test_state =
                                ConnectionTestState::Failed(err.to_string());
                        }
                    }
                    ctx.request_repaint_of(settings_viewport_id());
                }
                WorkerToUiEvent::AssetLoaded {
                    key,
                    width,
                    height,
                    rgba,
                } => {
                    if !self.window_visible {
                        if !self.pending_assets.contains_key(&key)
                            && self.pending_assets.len() >= MAX_PENDING_ASSETS
                            && let Some(evict) = self.pending_assets.keys().next().cloned()
                        {
                            self.pending_assets.remove(&evict);
                        }
                        self.pending_assets.insert(key, (width, height, rgba));
                    } else {
                        upload_asset_texture(ctx, &mut self.ui_state.textures, key, width, height, rgba);
                    }
                }
            }
        }
    }

    fn flush_pending_assets(&mut self, ctx: &egui::Context) {
        if self.pending_assets.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_assets);
        for (key, (width, height, rgba)) in pending {
            upload_asset_texture(ctx, &mut self.ui_state.textures, key, width, height, rgba);
        }
        self.pending_assets.shrink_to_fit();
    }

    fn handle_intents(
        &mut self,
        ctx: &egui::Context,
        window: &dyn HasWindowHandle,
        intents: Vec<UiIntent>,
    ) {
        let text = UiText::for_lang(self.ui_state.config.language);
        for intent in intents {
            let keep_open = matches!(intent, UiIntent::ApplySettings(_));
            match intent {
                UiIntent::ConnectEpicFriends => {
                    if !self.ui_state.demo_mode && self.ui_state.effective_config().epic_friends {
                        self.epic_monitor.reconnect();
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                }
                UiIntent::LaunchEpic(id) => {
                    let started = self.ui_state.effective_config().epic_enabled
                        && !self.ui_state.demo_mode
                        && self
                            .ui_state
                            .settings_draft
                            .epic
                            .games()
                            .iter()
                            .any(|g| g.id == id && g.launch());
                    if !started {
                        self.ui_state.show_toast(
                            if self.ui_state.config.language == Language::Ukrainian {
                                "Перевір встановлення гри й Epic Games Launcher"
                            } else {
                                "Check that the game and Epic Games Launcher are installed"
                            },
                        );
                    }
                }
                UiIntent::OpenSteamLink(link) => match self.link_opener.open_steam_link(&link) {
                    Ok(url) => info!("Opened Steam deep link: {url}"),
                    Err(err) => {
                        warn!("Failed to open Steam deep link: {err}");
                        self.ui_state.show_toast(err.to_string());
                    }
                },
                UiIntent::OpenExternalUrl(url) => match self.link_opener.open_https_url(&url) {
                    Ok(opened) => info!("Opened external URL: {opened}"),
                    Err(err) => {
                        warn!("Failed to open external URL: {err}");
                        self.ui_state.show_toast(err.to_string());
                    }
                },
                UiIntent::OpenLocalPath(path) => match self.link_opener.open_local_path(&path) {
                    Ok(()) => info!("Opened local path: {}", path.display()),
                    Err(err) => {
                        warn!("Failed to open local path: {err}");
                        self.ui_state.show_toast(err.to_string());
                    }
                },
                UiIntent::CopyToClipboard(val) => {
                    ctx.copy_text(val.clone());
                    self.ui_state
                        .show_toast(format!("{} {val}", text.copied_prefix));
                }
                UiIntent::CopyImageToClipboard(path) => match copy_image_to_clipboard(&path) {
                    Ok(()) => {
                        self.ui_state.show_toast(text.screenshot_copied);
                    }
                    Err(err) => {
                        warn!("Native clipboard image copy unavailable ({err}); copying path");
                        ctx.copy_text(path.display().to_string());
                        self.ui_state.show_toast(format!(
                            "{} {}",
                            text.copied_prefix,
                            path.display()
                        ));
                    }
                },
                UiIntent::ToggleFavoriteFriend(sid) => {
                    if let Some(pos) = self
                        .ui_state
                        .config
                        .favorite_friend_ids
                        .iter()
                        .position(|&x| x == sid)
                    {
                        self.ui_state.config.favorite_friend_ids.remove(pos);
                    } else {
                        self.ui_state.config.favorite_friend_ids.push(sid);
                    }
                    self.ui_state
                        .settings_draft
                        .config
                        .favorite_friend_ids
                        .clone_from(&self.ui_state.config.favorite_friend_ids);
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                    if self.ui_state.config.is_configured()
                        && let Some(worker) = &self.worker
                    {
                        worker.send(UiToWorkerCmd::Configure(Box::new(
                            self.ui_state.config.clone(),
                        )));
                    }
                }
                UiIntent::RollRandomGame => {
                    let seed = (Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64)
                        .wrapping_add(self.lucky_roll_counter.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                    self.lucky_roll_counter = self.lucky_roll_counter.wrapping_add(1);
                    let exclude = self.ui_state.random_game_pick.as_ref().map(|(id, _)| *id);
                    let owned = self
                        .ui_state
                        .dashboard
                        .as_ref()
                        .map(|d| d.owned_games.as_slice())
                        .unwrap_or(&[]);
                    if let Some(pick) = pick_random_installed_game(
                        &self.ui_state.local_steam.installed_games,
                        owned,
                        exclude,
                        seed,
                    ) {
                        self.ui_state.random_game_pick = Some(pick);
                    } else {
                        self.ui_state.show_toast(text.lucky_no_games);
                    }
                }
                UiIntent::DismissRandomPick => {
                    self.ui_state.random_game_pick = None;
                }
                UiIntent::TogglePlaytimeView => {
                    self.ui_state.playtime_heatmap_mode = !self.ui_state.playtime_heatmap_mode;
                }
                UiIntent::ExitQuickPeek => {
                    self.exit_quick_peek(ctx, window);
                }
                UiIntent::TriggerRefresh => {
                    if self.ui_state.config.epic_enabled {
                        self.ui_state.settings_draft.epic = Default::default();
                    }
                    if let Some(worker) = &self.worker {
                        worker.send(UiToWorkerCmd::RefreshNow);
                    }
                }
                UiIntent::CyclePinMode => {
                    let next = self.ui_state.config.window_pin_mode.cycle();
                    self.ui_state.config.window_pin_mode = next;
                    let _ = self.platform.apply_pin_mode(window, ctx, next);
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                    self.sync_tray_state();
                    if next == crate::config::WindowPinMode::PinToDesktop {
                        self.ui_state.show_toast(text.pinned_locked_toast);
                    }
                }
                UiIntent::HideToTray => {
                    if self.no_tray {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    } else {
                        self.window_visible = false;
                        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        self.sync_tray_state();
                    }
                }
                UiIntent::SetLanguage(lang) => {
                    self.ui_state.config.language = lang;
                    self.ui_state.settings_draft.config.language = lang;
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                    self.sync_tray_state();
                }
                UiIntent::OpenSettings { focus_quick_launch } => {
                    self.ui_state.available_monitors = self.platform.list_monitors();
                    self.ui_state.system_accent_rgb = self.platform.read_system_accent_color();
                    if !self.ui_state.settings_open {
                        self.ui_state.settings_window_pos = compute_settings_window_pos(ctx);
                        self.settings_window_styled = false;
                    }
                    self.ui_state.open_settings(focus_quick_launch);
                    ctx.send_viewport_cmd_to(settings_viewport_id(), ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                UiIntent::CloseSettings => {
                    self.ui_state.settings_open = false;
                    self.ui_state.settings_window_pos = None;
                    self.settings_window_styled = false;
                    self.ui_state.settings_draft.clear_transient_state();
                    self.sync_live_preview_vibrancy(window);
                    self.sync_viewport_size(ctx);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
                UiIntent::SaveSettings(new_cfg) | UiIntent::ApplySettings(new_cfg) => {
                    let mut normalized = new_cfg.normalized();
                    let old_scale = self.ui_state.config.widget_scale_percent;
                    let entered_pin_desktop = normalized.window_pin_mode
                        == WindowPinMode::PinToDesktop
                        && self.ui_state.config.window_pin_mode != WindowPinMode::PinToDesktop;
                    normalized.window_pos = self.ui_state.config.window_pos;
                    if let Err(err) = save_config_atomic(&self.config_path, &normalized) {
                        let msg = UiText::for_lang(normalized.language).save_config_failed;
                        self.ui_state.show_toast(format!("{msg}: {err}"));
                        continue;
                    }
                    if let Err(err) = self.autostart.set_enabled(normalized.start_with_windows) {
                        let msg = UiText::for_lang(normalized.language).autostart_failed;
                        self.ui_state.show_toast(format!("{msg}: {err}"));
                    }
                    if let Err(err) = self
                        .platform
                        .apply_taskbar_visibility(window, normalized.show_in_taskbar)
                    {
                        warn!("Platform taskbar visibility update failed: {err}");
                    }
                    let use_dwm_panel_blur = normalized.enable_vibrancy
                        && normalized.widget_style == WidgetStyle::FrostedPanel;
                    match self.platform.apply_vibrancy(window, use_dwm_panel_blur) {
                        Ok(active) => self.ui_state.native_dwm_blur_active = active,
                        Err(err) => {
                            warn!("Platform vibrancy update failed: {err}");
                            self.ui_state.native_dwm_blur_active = false;
                        }
                    }
                    self.last_applied_dwm_blur = Some(use_dwm_panel_blur);
                    let _ = self
                        .platform
                        .apply_pin_mode(window, ctx, normalized.window_pin_mode);
                    if self.last_applied_hotkey != Some(normalized.quick_peek_hotkey) {
                        if let Err(err) = self
                            .platform
                            .configure_quick_peek_hotkey(window, normalized.quick_peek_hotkey)
                        {
                            warn!("Failed to register Quick Peek hotkey: {err}");
                        }
                        self.last_applied_hotkey = Some(normalized.quick_peek_hotkey);
                    }
                    self.ui_state.system_accent_rgb = self.platform.read_system_accent_color();
                    self.ui_state.available_monitors = self.platform.list_monitors();

                    if normalized.widget_scale_percent != old_scale {
                        let scale = f32::from(normalized.widget_scale_percent) / 100.0;
                        ctx.set_zoom_factor(scale);
                    }

                    let saved_ui_text = UiText::for_lang(normalized.language);
                    let saved_msg = if entered_pin_desktop {
                        saved_ui_text.pinned_locked_toast
                    } else {
                        saved_ui_text.settings_saved
                    };
                    let configured = normalized.is_configured();
                    let changed = normalized.steam_id64 != self.ui_state.config.steam_id64
                        || normalized.steam_api_key != self.ui_state.config.steam_api_key;
                    if changed {
                        self.presence = None;
                        self.ui_state.dashboard = None;
                        self.ui_state.local_steam = Default::default();
                        self.ui_state.textures.clear();
                        self.pending_assets.clear();
                        self.pending_assets.shrink_to_fit();
                        self.ui_state.banners.clear();
                        self.ui_state.random_game_pick = None;
                        self.ui_state.demo_mode = false;
                        self.ui_state.is_initial_loading = configured;
                        self.ui_state.is_refreshing = false;
                        self.ui_state.connection_status = if configured {
                            ConnectionStatus::Connecting
                        } else {
                            ConnectionStatus::Unconfigured
                        };
                    }
                    self.ui_state.config = normalized.clone();
                    if keep_open {
                        self.ui_state.settings_draft.config = normalized.clone();
                    } else {
                        self.ui_state.settings_open = false;
                        self.ui_state.settings_window_pos = None;
                        self.settings_window_styled = false;
                        self.ui_state.settings_draft.clear_transient_state();
                    }
                    self.sync_tray_state();
                    self.last_applied_anchor = None;
                    self.sync_viewport_size(ctx);
                    self.apply_monitor_anchor(ctx, false);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);

                    if configured {
                        self.ui_state.demo_mode = false;
                    }
                    if changed || (configured && self.worker.is_none()) {
                        // Replace both channels so pending events from another account cannot reach this UI.
                        if let Some(worker) = self.worker.take() {
                            worker.cancel();
                        }
                        let repaint = ctx.clone();
                        match WorkerHandle::spawn(
                            normalized,
                            self.db_path.clone(),
                            self.api.clone(),
                            Arc::new(move || repaint.request_repaint()),
                        ) {
                            Ok(w) => {
                                self.ui_state
                                    .settings_draft
                                    .epic
                                    .set_runtime_handle(w.runtime_handle());
                                self.worker = Some(w);
                            }
                            Err(e) => {
                                self.ui_state.settings_draft.epic.set_runtime_handle(None);
                                self.ui_state.is_initial_loading = false;
                                self.ui_state.connection_status =
                                    ConnectionStatus::Error(e.to_string());
                            }
                        }
                    } else if let Some(worker) = &self.worker {
                        worker.send(UiToWorkerCmd::Configure(Box::new(normalized)));
                    }
                    self.ui_state.show_toast(saved_msg);
                }
                UiIntent::TestConnection {
                    api_key,
                    steam_id64,
                } => match validate_steam_id64(&steam_id64) {
                    Ok(sid) => {
                        if let Some(worker) = &self.worker {
                            worker.send(UiToWorkerCmd::TestConnection {
                                api_key,
                                steam_id64: sid,
                            });
                        } else {
                            self.ui_state.settings_draft.test_state =
                                ConnectionTestState::Failed(text.demo_test_unavailable.to_owned());
                        }
                    }
                    Err(err) => {
                        self.ui_state.settings_draft.test_state =
                            ConnectionTestState::Failed(err.to_string());
                    }
                },
                UiIntent::EnterDemoMode => {
                    self.ui_state.enter_demo_mode();
                }
                UiIntent::ExitDemoMode => {
                    self.ui_state.demo_mode = false;
                    self.ui_state.dashboard = None;
                    self.ui_state.connection_status = if self.ui_state.config.is_configured() {
                        ConnectionStatus::Connecting
                    } else {
                        ConnectionStatus::Unconfigured
                    };
                }
                UiIntent::DismissBanner(idx) => {
                    if idx < self.ui_state.banners.len() {
                        self.ui_state.banners.remove(idx);
                    }
                }
                UiIntent::LiveResizeHeight { height, commit } => {
                    let clamped = height.clamp(MIN_WINDOW_HEIGHT as u16, MAX_WINDOW_HEIGHT as u16);
                    self.ui_state.config.widget_height_mode = WidgetHeightMode::Custom;
                    self.ui_state.config.custom_window_height = Some(clamped);
                    if self.ui_state.settings_open {
                        self.ui_state.settings_draft.config.widget_height_mode =
                            WidgetHeightMode::Custom;
                        self.ui_state.settings_draft.config.custom_window_height = Some(clamped);
                    }
                    self.sync_viewport_size(ctx);
                    if commit {
                        let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                        self.apply_monitor_anchor(ctx, false);
                    }
                }
                UiIntent::LiveResizeDockWidth { width, commit } => {
                    let clamped = width.clamp(MIN_DOCK_WIDTH as u16, MAX_DOCK_WIDTH as u16);
                    self.ui_state.config.widget_height_mode = WidgetHeightMode::Custom;
                    self.ui_state.config.custom_dock_width = Some(clamped);
                    if self.ui_state.settings_open {
                        self.ui_state.settings_draft.config.widget_height_mode =
                            WidgetHeightMode::Custom;
                        self.ui_state.settings_draft.config.custom_dock_width = Some(clamped);
                    }
                    self.sync_viewport_size(ctx);
                    if commit {
                        let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                        self.apply_monitor_anchor(ctx, false);
                    }
                }
                UiIntent::ToggleFitMonitor => {
                    let next_mode = if self.ui_state.config.widget_height_mode
                        == WidgetHeightMode::FitMonitor
                    {
                        WidgetHeightMode::Standard
                    } else {
                        WidgetHeightMode::FitMonitor
                    };
                    self.ui_state.config.widget_height_mode = next_mode;
                    self.ui_state.settings_draft.config.widget_height_mode = next_mode;
                    if next_mode == WidgetHeightMode::FitMonitor {
                        self.ui_state.available_monitors = self.platform.list_monitors();
                    }
                    self.last_applied_anchor = None;
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                    self.sync_viewport_size(ctx);
                    self.apply_monitor_anchor(ctx, false);
                    let t = UiText::for_lang(self.ui_state.config.language);
                    self.ui_state
                        .show_toast(if next_mode == WidgetHeightMode::FitMonitor {
                            t.toast_fit_monitor
                        } else {
                            t.toast_auto_height
                        });
                    ctx.request_repaint_of(settings_viewport_id());
                }
            }
        }
    }

    fn track_window_position(&mut self, ctx: &egui::Context) {
        if !self.window_visible {
            return;
        }
        let (outer_rect, primary_down) =
            ctx.input(|i| (i.viewport().outer_rect, i.pointer.primary_down()));
        let Some(rect) = outer_rect else {
            return;
        };
        let pos = [rect.min.x.round() as i32, rect.min.y.round() as i32];
        if self.ui_state.config.window_pos == Some(pos) {
            self.pending_window_pos = None;
            return;
        }
        match self.pending_window_pos {
            Some((pending, since)) if pending == pos => {
                if !primary_down && since.elapsed() >= Duration::from_secs(1) {
                    self.ui_state.config.window_pos = Some(pos);
                    self.pending_window_pos = None;
                    let _ = save_config_atomic(&self.config_path, &self.ui_state.config);
                } else {
                    ctx.request_repaint_after(Duration::from_millis(400));
                }
            }
            _ => {
                self.pending_window_pos = Some((pos, Instant::now()));
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    fn sync_viewport_size(&mut self, ctx: &egui::Context) {
        let eff_cfg = self.ui_state.effective_config();
        let ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
        let mon = resolve_target_monitor(eff_cfg, &self.ui_state.available_monitors);
        let (target_w, target_h) = compute_window_size_for_monitor(eff_cfg, mon, ppp);
        let scale_percent = self.ui_state.config.widget_scale_percent;
        let key = (
            scale_percent,
            target_w.round() as u32,
            target_h.round() as u32,
        );
        if self.last_viewport_size != key {
            let scale = f32::from(scale_percent) / 100.0;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
                target_w * scale,
                target_h * scale,
            )));
            self.last_viewport_size = key;
        }
    }

    fn sync_live_preview_vibrancy(&mut self, window: &dyn HasWindowHandle) {
        let eff_cfg = self.ui_state.effective_config();
        let want_blur =
            eff_cfg.enable_vibrancy && eff_cfg.widget_style == WidgetStyle::FrostedPanel;
        if self.last_applied_dwm_blur != Some(want_blur) {
            match self.platform.apply_vibrancy(window, want_blur) {
                Ok(active) => self.ui_state.native_dwm_blur_active = active,
                Err(err) => {
                    warn!("Platform live-preview vibrancy update failed: {err}");
                    self.ui_state.native_dwm_blur_active = false;
                }
            }
            self.last_applied_dwm_blur = Some(want_blur);
        }
    }

    /// Renderer-agnostic per-frame logic step shared by Glow (`eframe`) and opt-in `sw2d`.
    pub fn step_logic(&mut self, ctx: &egui::Context, window: &dyn HasWindowHandle) {
        if !self.initial_platform_applied {
            // Strip ghost caption chrome and taskbar icon immediately on first frame.
            if let Err(err) = self
                .platform
                .apply_taskbar_visibility(window, self.ui_state.config.show_in_taskbar)
            {
                warn!("Platform taskbar visibility skipped: {err}");
            }
            let use_dwm_panel_blur = self.ui_state.config.enable_vibrancy
                && self.ui_state.config.widget_style == WidgetStyle::FrostedPanel;
            match self.platform.apply_vibrancy(window, use_dwm_panel_blur) {
                Ok(active) => self.ui_state.native_dwm_blur_active = active,
                Err(err) => {
                    warn!("Platform vibrancy skipped: {err}");
                    self.ui_state.native_dwm_blur_active = false;
                }
            }
            self.last_applied_dwm_blur = Some(use_dwm_panel_blur);
            let _ = self
                .platform
                .apply_pin_mode(window, ctx, self.ui_state.config.window_pin_mode);
            if let Err(err) = self
                .platform
                .configure_quick_peek_hotkey(window, self.ui_state.config.quick_peek_hotkey)
            {
                warn!("Initial Quick Peek hotkey registration failed: {err}");
            }
            self.last_applied_hotkey = Some(self.ui_state.config.quick_peek_hotkey);
            self.sync_viewport_size(ctx);
            if self.ui_state.config.monitor_anchor != MonitorAnchor::Free {
                self.apply_monitor_anchor(ctx, true);
            }
            self.initial_platform_applied = true;
        } else {
            self.sync_live_preview_vibrancy(window);
        }

        if self.platform.poll_quick_peek_triggered() {
            self.toggle_quick_peek(ctx, window);
        }

        if self.ui_state.config.window_pin_mode == WindowPinMode::PinToDesktop
            && !self.ui_state.quick_peek_active
        {
            self.platform.maintain_desktop_pin(window);
        }

        if self.ui_state.settings_open {
            self.refresh_diagnostics();
            let title = settings_window_title(self.ui_state.settings_draft.config.language);
            if (!self.settings_window_styled || self.last_settings_title != title)
                && self.platform.style_secondary_window(&title)
            {
                self.settings_window_styled = true;
                self.last_settings_title = title;
            }
        }

        self.handle_tray_actions(ctx, window);
        if self.window_visible {
            self.flush_pending_assets(ctx);
            let cfg = &self.ui_state.config;
            let region = (cfg.show_wishlist_deals && !self.ui_state.demo_mode)
                .then(|| cfg.store_region.cc());
            self.giveaways.update_on(
                self.worker
                    .as_ref()
                    .and_then(WorkerHandle::runtime_handle)
                    .as_ref(),
                self.api.http_client(),
                ctx,
                region,
                &mut self.ui_state.giveaways,
            );
        }
        self.ui_state.epic_presence = self.epic_monitor.update(
            ctx,
            self.window_visible
                && self.ui_state.effective_config().epic_friends
                && !self.ui_state.demo_mode,
            self.ui_state.config.epic_auto_connect
                && self.ui_state.config.epic_friends
                && !self.ui_state.demo_mode,
        );
        self.handle_worker_events(ctx, window);
        self.track_window_position(ctx);
        self.restart_if_ready(ctx);

        if ctx.input(|i| i.viewport().close_requested())
            && !self.really_quit
            && self.ui_state.config.minimize_to_tray_on_close
            && !self.no_tray
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.window_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.sync_tray_state();
        }

        // Tick 1s for Now Playing timer and 5s otherwise while visible; sleep when hidden in tray.
        let has_np = self
            .ui_state
            .dashboard
            .as_ref()
            .and_then(|d| d.now_playing.as_ref())
            .is_some();
        ctx.request_repaint_after(if !self.window_visible {
            Duration::from_secs(60)
        } else if has_np {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(5)
        });
    }

    /// Renderer-agnostic per-frame UI step shared by Glow (`eframe`) and opt-in `sw2d`.
    pub fn step_ui(&mut self, ui: &mut egui::Ui, window: &dyn HasWindowHandle) {
        self.ui_state.now_utc = Utc::now().timestamp();
        let intents = render_root_ui(ui, &mut self.ui_state);
        let ctx = ui.ctx().clone();
        if !intents.is_empty() {
            self.handle_intents(&ctx, window, intents);
        }
        self.sync_live_preview_vibrancy(window);
        self.sync_viewport_size(&ctx);
    }
}

impl eframe::App for SteamPulseApp {
    // MaxTextureSidePlugin caps `max_texture_side` to 2048 px across both root and settings
    // viewports so shared glyph UVs remain valid without a 16,384 px font atlas.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.step_logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.step_ui(ui, frame);
    }
}

fn banner_for_api_error(err: &SteamApiError, has_cached_data: bool, lang: Language) -> UiBanner {
    match lang {
        Language::Ukrainian => match err {
            SteamApiError::InvalidApiKey => UiBanner::error(
                "Невірний ключ Steam Web API",
                Some("Перевірте ключ у Налаштуваннях (steamcommunity.com/dev/apikey).".to_owned()),
                Some(BannerAction::OpenSettings),
            ),
            SteamApiError::PrivateProfile => UiBanner::warning(
                "Профіль Steam прихований",
                Some("Встановіть «Мій профіль: Публічно» у приватності Steam.".to_owned()),
                None,
            ),
            SteamApiError::PrivateGameDetails => UiBanner::warning(
                "Деталі ігор приховані",
                Some("Встановіть «Деталі ігор: Публічно» у приватності Steam.".to_owned()),
                None,
            ),
            SteamApiError::PrivateFriendsList => UiBanner::warning(
                "Список друзів прихований",
                Some("Встановіть «Список друзів: Публічно» у приватності Steam.".to_owned()),
                None,
            ),
            SteamApiError::RateLimited { retry_after_secs } => UiBanner::warning(
                "Досягнуто ліміт запитів Steam API",
                Some(match retry_after_secs {
                    Some(s) => format!("Автоматичний повтор через {s}с."),
                    None => "Автоматичний повтор на наступному інтервалі.".to_owned(),
                }),
                None,
            ),
            SteamApiError::Network(_) => UiBanner::error(
                "Не вдалося підключитися до Steam (Офлайн)",
                Some(if has_cached_data {
                    "Показано останні збережені дані з SQLite.".to_owned()
                } else {
                    "Перевірте інтернет-з'єднання та повторіть.".to_owned()
                }),
                Some(BannerAction::RetrySync),
            ),
            SteamApiError::InvalidResponse(detail) => UiBanner::error(
                "Неочікувана відповідь Steam API",
                Some(detail.clone()),
                Some(BannerAction::RetrySync),
            ),
        },
        Language::English => match err {
            SteamApiError::InvalidApiKey => UiBanner::error(
                "Invalid Steam Web API Key",
                Some("Check your key in Settings (steamcommunity.com/dev/apikey).".to_owned()),
                Some(BannerAction::OpenSettings),
            ),
            SteamApiError::PrivateProfile => UiBanner::warning(
                "Steam profile is private",
                Some("Set \"My profile\" to Public in Steam Privacy Settings.".to_owned()),
                None,
            ),
            SteamApiError::PrivateGameDetails => UiBanner::warning(
                "Steam Game Details are private",
                Some("Set \"Game details\" to Public in Steam Privacy Settings.".to_owned()),
                None,
            ),
            SteamApiError::PrivateFriendsList => UiBanner::warning(
                "Steam Friends List is private",
                Some("Set \"Friends list\" to Public in Steam Privacy Settings.".to_owned()),
                None,
            ),
            SteamApiError::RateLimited { retry_after_secs } => UiBanner::warning(
                "Steam API rate limit reached",
                Some(match retry_after_secs {
                    Some(s) => format!("Retrying automatically after {s}s."),
                    None => "Retrying automatically on next interval.".to_owned(),
                }),
                None,
            ),
            SteamApiError::Network(_) => UiBanner::error(
                "Unable to reach Steam Web API (Offline)",
                Some(if has_cached_data {
                    "Showing last cached data from SQLite.".to_owned()
                } else {
                    "Check your internet connection and retry.".to_owned()
                }),
                Some(BannerAction::RetrySync),
            ),
            SteamApiError::InvalidResponse(detail) => UiBanner::error(
                "Unexpected Steam API response",
                Some(detail.clone()),
                Some(BannerAction::RetrySync),
            ),
        },
    }
}

fn upload_asset_texture(
    ctx: &egui::Context,
    textures: &mut std::collections::HashMap<AssetKey, egui::TextureHandle>,
    key: AssetKey,
    width: usize,
    height: usize,
    rgba: Vec<u8>,
) {
    let image = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
    drop(rgba);
    let tex_name = match &key {
        AssetKey::ProfileAvatar(sid) => format!("profile_avatar_{sid}"),
        AssetKey::Avatar(sid) => format!("avatar_{sid}"),
        AssetKey::GameBanner(aid) => format!("banner_{aid}"),
        AssetKey::GameCover(aid) => format!("cover_{aid}"),
        AssetKey::AchievementIcon(aid, api_name) => format!("ach_icon_{aid}_{api_name}"),
        AssetKey::Screenshot(path) => format!("shot_{}", path.display()),
    };
    let tex_opts = TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    };
    let handle = ctx.load_texture(tex_name, image, tex_opts);
    textures.insert(key, handle);
}

/// Snapshot of Windows process memory counters reported in Diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessRamCounters {
    /// Private working set from `PROCESS_MEMORY_COUNTERS_EX2`, when available and non-zero.
    pub private_ws_bytes: Option<usize>,
    /// Total working set (`WorkingSetSize`).
    pub total_ws_bytes: usize,
    /// Private commit (`PrivateUsage`).
    pub commit_bytes: usize,
}

/// Formats process memory counters separately as private WS, total WS, and commit.
///
/// Falls back to total WS and commit only when `private_ws_bytes` is `None` or zero.
#[must_use]
pub fn format_process_ram(counters: Option<ProcessRamCounters>) -> String {
    let Some(c) = counters else {
        return "—".into();
    };
    const MIB: f64 = 1_048_576.0;
    let total_ws = c.total_ws_bytes as f64 / MIB;
    let commit = c.commit_bytes as f64 / MIB;
    match c.private_ws_bytes {
        Some(pws) if pws > 0 => format!(
            "private WS {:.1} · total WS {total_ws:.1} · commit {commit:.1} MiB",
            pws as f64 / MIB,
        ),
        _ => format!("total WS {total_ws:.1} · commit {commit:.1} MiB"),
    }
}

/// Formats the two-line Settings Diagnostics string so counters fit cleanly at 100–150% scaling.
#[must_use]
pub fn format_diagnostics(lang: Language, ram: &str, cache_bytes: u64, last_sync: &str) -> String {
    let (cache, sync) = if lang == Language::Ukrainian {
        ("Кеш", "Синхронізація")
    } else {
        ("Cache", "Sync")
    };
    format!(
        "RAM: {ram}\n{cache} {:.1} MiB · {sync} {last_sync}",
        cache_bytes as f64 / 1_048_576.0
    )
}

#[cfg(windows)]
fn query_process_ram() -> Option<ProcessRamCounters> {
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
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle, `ex2.cb` equals `ex2_size`,
    // and K32GetProcessMemoryInfo accepts PROCESS_MEMORY_COUNTERS_EX2 when `cb` matches its size.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex2).cast(), ex2_size) }
        != 0
        && ex2.PrivateWorkingSetSize > 0
    {
        return Some(ProcessRamCounters {
            private_ws_bytes: Some(ex2.PrivateWorkingSetSize),
            total_ws_bytes: ex2.WorkingSetSize,
            commit_bytes: ex2.PrivateUsage,
        });
    }

    let ex_size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut ex = PROCESS_MEMORY_COUNTERS_EX {
        cb: ex_size,
        ..Default::default()
    };
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle, `ex.cb` equals `ex_size`,
    // and K32GetProcessMemoryInfo accepts PROCESS_MEMORY_COUNTERS_EX when `cb` matches its size.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex).cast(), ex_size) } != 0 {
        return Some(ProcessRamCounters {
            private_ws_bytes: None,
            total_ws_bytes: ex.WorkingSetSize,
            commit_bytes: ex.PrivateUsage,
        });
    }
    None
}

#[cfg(not(windows))]
fn query_process_ram() -> Option<ProcessRamCounters> {
    None
}

fn process_ram() -> String {
    format_process_ram(query_process_ram())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: usize = 1_048_576;

    #[test]
    fn format_process_ram_distinguishes_ex2_and_ex_fallback() {
        assert_eq!(format_process_ram(None), "—");

        let ex2 = format_process_ram(Some(ProcessRamCounters {
            private_ws_bytes: Some(54 * MIB + 819 * 1024),
            total_ws_bytes: 96 * MIB + 409 * 1024,
            commit_bytes: 98 * MIB + 307 * 1024,
        }));
        assert_eq!(ex2, "private WS 54.8 · total WS 96.4 · commit 98.3 MiB");

        let ex2_zero = format_process_ram(Some(ProcessRamCounters {
            private_ws_bytes: Some(0),
            total_ws_bytes: 96 * MIB + 409 * 1024,
            commit_bytes: 98 * MIB + 307 * 1024,
        }));
        assert_eq!(ex2_zero, "total WS 96.4 · commit 98.3 MiB");
        assert!(!ex2_zero.contains("private WS"));

        let ex = format_process_ram(Some(ProcessRamCounters {
            private_ws_bytes: None,
            total_ws_bytes: 100 * MIB,
            commit_bytes: 112 * MIB + 512 * 1024,
        }));
        assert_eq!(ex, "total WS 100.0 · commit 112.5 MiB");
    }

    #[test]
    fn format_diagnostics_uses_two_lines_for_en_and_uk() {
        let ram = "private WS 54.8 · total WS 96.4 · commit 98.3 MiB";
        let en = format_diagnostics(Language::English, ram, 2 * 1_048_576, "23:45:10");
        assert_eq!(
            en,
            "RAM: private WS 54.8 · total WS 96.4 · commit 98.3 MiB\nCache 2.0 MiB · Sync 23:45:10"
        );
        let uk = format_diagnostics(Language::Ukrainian, ram, 2 * 1_048_576, "23:45:10");
        assert_eq!(
            uk,
            "RAM: private WS 54.8 · total WS 96.4 · commit 98.3 MiB\nКеш 2.0 MiB · Синхронізація 23:45:10"
        );
    }

    #[cfg(windows)]
    #[test]
    fn ex2_struct_layout_extends_ex() {
        use windows_sys::Win32::System::ProcessStatus::{
            PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
        };
        assert!(
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>()
                > std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()
        );
    }
}
