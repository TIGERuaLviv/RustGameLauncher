//! Non-blocking background Tokio worker for dual-cadence real-time Steam API syncing,
//! SQLite playtime tracking, Day-1 Steam playtime backfill, HD CDN artwork fallback,
//! and off-thread 2x HiDPI image decoding with anti-aliased rounded-corner / circular masks.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, Local, Utc};
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use tokio::sync::{Semaphore, mpsc as tokio_mpsc};
use tracing::{debug, info, warn};

use crate::api::{SteamApi, SteamApiError};
use crate::config::{AppConfig, GamesDisplaySource, QUICK_LAUNCH_SLOT_COUNT, validate_steam_id64};
use crate::db::playtime::MAX_DAILY_MINUTES;
use crate::db::{DEFAULT_IMAGE_CACHE_TTL_SECS, PulseDb};
use crate::i18n::UiText;
use crate::models::{
    AchievementProgress, AchievementShowcase, BannerAction, DailyHistorySummary, DashboardData,
    DesktopNotification, FriendsListState, GameNewsItem, NowPlayingSession, OwnedGame,
    OwnedGameSummary, PlayerProfile, PlaytimeAnalytics, PlaytimeLegendEntry, QuickLaunchItem,
    RecentGame, SnapshotInput, UiBanner, WishlistDeal,
};
use crate::steam_local::{LocalSteamState, detect_running_app_id, scan_with_options};
use tokio::sync::watch;
mod assets;
mod local;
mod presence;
pub use assets::*;
use assets::{collect_asset_requests, fetch_and_decode_assets};

const MAX_LEGEND_ENTRIES: usize = 3;
const MAX_TOP_FRIENDS_DISPLAY: usize = 16;
const MAX_CONCURRENT_ASSETS: usize = 6;
const BANNER_TEXTURE_WIDTH: u32 = 252;
const BANNER_TEXTURE_HEIGHT: u32 = 144;
const BANNER_CORNER_RADIUS_PX: f32 = 27.0;
const COVER_TEXTURE_SIZE: u32 = 144;
const COVER_CORNER_RADIUS_PX: f32 = 30.0;
const PROFILE_AVATAR_TEXTURE_SIZE: u32 = 96;
const FRIEND_AVATAR_TEXTURE_SIZE: u32 = 64;
const ACH_ICON_TEXTURE_SIZE: u32 = 64;
const ACH_ICON_CORNER_RADIUS_PX: f32 = 14.0;
const SCREENSHOT_THUMB_WIDTH: u32 = 224;
const SCREENSHOT_THUMB_HEIGHT: u32 = 126;
const SCREENSHOT_THUMB_RADIUS_PX: f32 = 14.0;
const MAX_LIVE_EXTRA_MINS: u32 = 720;
const WISHLIST_TTL: Duration = Duration::from_secs(30 * 60);
const NEWS_TTL: Duration = Duration::from_secs(30 * 60);
const ACH_SHOWCASE_TTL: Duration = Duration::from_secs(45 * 60);
const MAX_WISHLIST_DEALS: usize = 3;
const MAX_NEWS_ITEMS: usize = 4;

/// Texture cache key shared between worker asset events and the UI texture registry.
#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum AssetKey {
    ProfileAvatar(u64),
    Avatar(u64),
    GameBanner(u32),
    GameCover(u32),
    AchievementIcon(u32, String),
    Screenshot(PathBuf),
}

/// Commands dispatched from the `egui` UI thread to the background worker.
#[derive(Debug)]
pub enum UiToWorkerCmd {
    Configure(Box<AppConfig>),
    RefreshNow,
    TestConnection { api_key: String, steam_id64: u64 },
    Shutdown,
}

/// Events emitted by the background worker back to the `egui` UI thread.
#[derive(Debug)]
pub enum WorkerToUiEvent {
    SyncStarted {
        silent: bool,
    },
    FriendsUpdated(FriendsListState),
    CacheBytes(u64),
    KeepArtwork(HashSet<AssetKey>),
    DashboardUpdated(Box<DashboardData>),
    LocalSteamUpdated(Box<LocalSteamState>),
    Notification(DesktopNotification),
    PartialWarning(UiBanner),
    SyncFailed(SteamApiError),
    ConnectionTested(Result<PlayerProfile, SteamApiError>),
    AssetLoaded {
        key: AssetKey,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
}

/// Callback invoked whenever the worker pushes a [`WorkerToUiEvent`] (e.g., `ctx.request_repaint()`).
pub type RepaintCallback = Arc<dyn Fn() + Send + Sync>;

/// Tracks an in-progress gaming session between Steam API `playtime_forever` flushes.
#[derive(Debug, Clone)]
struct LiveSession {
    app_id: u32,
    game_name: String,
    started_at_utc: i64,
    base_forever_mins: Option<u32>,
}

#[derive(Default)]
struct WorkerSyncState {
    last_dashboard: Option<DashboardData>,
    cached_owned_games: Vec<OwnedGame>,
    cached_achievements: HashMap<u32, AchievementProgress>,
    cached_concurrent_players: HashMap<u32, Option<u32>>,
    counts_updated_at: Option<Instant>,
    cached_wishlist_deals: (Option<Instant>, Vec<WishlistDeal>),
    cached_game_news: (Option<Instant>, Vec<GameNewsItem>),
    cached_achievement_showcase: (Option<Instant>, AchievementShowcase),
    cached_local_steam: LocalSteamState,
    local_changes: local::Changes,
    manifests: crate::steam_local::ManifestCache,
    last_scan: Option<Instant>,
    last_cache_write: Option<Instant>,
    presence: Option<watch::Receiver<Option<FriendsListState>>>,
    last_full_sync: Option<Instant>,
    live_session: Option<LiveSession>,
    loaded_assets: HashMap<AssetKey, String>,
    baseline_notifications_ready: bool,
    notified_deal_app_ids: HashSet<u32>,
}

#[derive(Clone)]
pub(super) struct WorkerSignals {
    visible: Arc<std::sync::atomic::AtomicBool>,
    gaming: Arc<std::sync::atomic::AtomicBool>,
    wake: Arc<tokio::sync::Notify>,
}

/// Owns the dedicated single-thread Tokio runtime and communication channels.
pub struct WorkerHandle {
    config_tx: watch::Sender<AppConfig>,
    pub visible: Arc<std::sync::atomic::AtomicBool>,
    visible_tx: watch::Sender<bool>,
    wake: Arc<tokio::sync::Notify>,
    cmd_tx: tokio_mpsc::UnboundedSender<UiToWorkerCmd>,
    event_rx: mpsc::Receiver<WorkerToUiEvent>,
    runtime_handle: Option<tokio::runtime::Handle>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    worker_thread: Option<std::thread::JoinHandle<()>>,
}

impl WorkerHandle {
    /// Spawns the background single-thread Tokio runtime and dual-cadence live sync loop.
    pub fn spawn(
        initial_config: AppConfig,
        db_path: PathBuf,
        api: Arc<dyn SteamApi>,
        repaint_cb: RepaintCallback,
    ) -> Result<Self, std::io::Error> {
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::channel();
        let (config_tx, config_rx) = watch::channel(initial_config.clone());
        let (friends_tx, friends_rx) = watch::channel(None);
        let (visible_tx, visible_rx) = watch::channel(true);
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<tokio::runtime::Handle, String>>(1);

        let signals = WorkerSignals {
            visible: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            gaming: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            wake: Arc::new(tokio::sync::Notify::new()),
        };
        let visible = Arc::clone(&signals.visible);
        let wake = Arc::clone(&signals.wake);
        let signals_thread = signals.clone();

        let worker_thread = std::thread::Builder::new()
            .name("steam-pulse-worker".to_owned())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    // Bound simultaneous Lanczos scratch buffers and idle blocking stack memory.
                    .max_blocking_threads(2)
                    .thread_keep_alive(Duration::from_secs(5))
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err.to_string()));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(rt.handle().clone()));
                rt.block_on(async move {
                    let presence_task = tokio::spawn(presence::poll(
                        config_rx,
                        friends_tx,
                        api.clone(),
                        signals_thread.clone(),
                        event_tx.clone(),
                        repaint_cb.clone(),
                    ));
                    let mut worker_task = tokio::spawn(run_worker_loop(
                        initial_config,
                        db_path,
                        api,
                        cmd_rx,
                        friends_rx,
                        visible_rx,
                        signals_thread,
                        (event_tx, repaint_cb),
                    ));
                    tokio::select! {
                        _ = &mut worker_task => {}
                        _ = shutdown_rx => {
                            let _ = tokio::time::timeout(Duration::from_secs(2), &mut worker_task).await;
                        }
                    }
                    presence_task.abort();
                });
                rt.shutdown_timeout(Duration::from_millis(500));
            })?;

        let runtime_handle = match ready_rx.recv() {
            Ok(Ok(handle)) => Some(handle),
            Ok(Err(msg)) => return Err(std::io::Error::other(msg)),
            Err(_) => {
                return Err(std::io::Error::other(
                    "worker runtime thread exited during startup",
                ));
            }
        };

        Ok(Self {
            cmd_tx,
            config_tx,
            visible,
            visible_tx,
            wake,
            event_rx,
            runtime_handle,
            shutdown_tx: Some(shutdown_tx),
            worker_thread: Some(worker_thread),
        })
    }

    /// Updates widget visibility and wakes background presence polling and deferred artwork loading.
    pub fn set_visible(&self, visible: bool) {
        let was_visible = self
            .visible
            .swap(visible, std::sync::atomic::Ordering::Relaxed);
        if visible != was_visible {
            self.visible_tx.send_replace(visible);
            if visible {
                self.wake.notify_one();
            }
        }
    }

    /// Returns a handle to the worker's shared Tokio runtime, if still running.
    pub fn runtime_handle(&self) -> Option<tokio::runtime::Handle> {
        self.runtime_handle.clone()
    }

    /// Sends a command to the background worker without blocking the UI thread.
    pub fn send(&self, cmd: UiToWorkerCmd) {
        if let UiToWorkerCmd::Configure(cfg) = &cmd {
            self.config_tx.send_replace((**cfg).clone());
        }
        let _ = self.cmd_tx.send(cmd);
    }

    /// Drains all pending events emitted by the worker since the last frame.
    pub fn drain_events(&self) -> impl Iterator<Item = WorkerToUiEvent> + '_ {
        self.event_rx.try_iter()
    }

    pub fn cancel(mut self) {
        self.runtime_handle = None;
        let _ = self.cmd_tx.send(UiToWorkerCmd::Shutdown);
        drop(self.shutdown_tx.take());
        drop(self.worker_thread.take());
    }

    /// Signals graceful shutdown and gives the runtime a brief window to flush SQLite WAL.
    pub fn shutdown(&mut self) {
        self.runtime_handle = None;
        let _ = self.cmd_tx.send(UiToWorkerCmd::Shutdown);
        drop(self.shutdown_tx.take());
        if let Some(handle) = self.worker_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn emit(tx: &mpsc::Sender<WorkerToUiEvent>, repaint_cb: &RepaintCallback, evt: WorkerToUiEvent) {
    if tx.send(evt).is_ok() {
        repaint_cb();
    }
}

async fn open_shared_db(db_path: PathBuf) -> Option<Arc<Mutex<PulseDb>>> {
    tokio::task::spawn_blocking(move || match PulseDb::open(&db_path) {
        Ok(db) => Some(Arc::new(Mutex::new(db))),
        Err(err) => {
            warn!("Failed to open SQLite database at {:?}: {err}", db_path);
            None
        }
    })
    .await
    .ok()
    .flatten()
}

fn make_live_interval(secs: u32) -> tokio::time::Interval {
    let mut interval = tokio::time::interval(Duration::from_secs(u64::from(secs.max(10))));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    interval
}

fn sync_gaming_flag(signals: &WorkerSignals, sync_state: &WorkerSyncState) {
    let is_gaming = sync_state.cached_local_steam.running_app_id.is_some()
        || sync_state
            .last_dashboard
            .as_ref()
            .and_then(|d| d.profile.current_game_id)
            .is_some();
    let was_gaming = signals
        .gaming
        .swap(is_gaming, std::sync::atomic::Ordering::Relaxed);
    if !is_gaming && was_gaming {
        signals.wake.notify_one();
    }
}

async fn shrink_db_async(db: Option<&Arc<Mutex<PulseDb>>>) {
    let Some(shared_db) = db.cloned() else {
        return;
    };
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(guard) = shared_db.lock() {
            let _ = guard.shrink_memory();
        }
    })
    .await;
}

fn prune_cached_achievements(
    cfg: &AppConfig,
    dashboard: &DashboardData,
    cached: &mut HashMap<u32, AchievementProgress>,
) {
    if cached.len() <= 64 {
        return;
    }
    let mut keep: HashSet<u32> = dashboard.last_3_games.iter().map(|g| g.app_id).collect();
    for item in dashboard.quick_launch.iter().flatten() {
        keep.insert(item.app_id);
    }
    for id in cfg.pinned_game_app_ids.iter().flatten() {
        keep.insert(*id);
    }
    if let Some(active) = dashboard.profile.current_game_id {
        keep.insert(active);
    }
    cached.retain(|id, _| keep.contains(id));
    cached.shrink_to_fit();
}

#[allow(clippy::too_many_arguments)]
async fn run_worker_loop(
    mut cfg: AppConfig,
    db_path: PathBuf,
    api: Arc<dyn SteamApi>,
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<UiToWorkerCmd>,
    friends_rx: watch::Receiver<Option<FriendsListState>>,
    mut visible_rx: watch::Receiver<bool>,
    signals: WorkerSignals,
    events: (mpsc::Sender<WorkerToUiEvent>, RepaintCallback),
) {
    let (event_tx, repaint_cb) = events;
    cfg = cfg.normalized();
    let db = open_shared_db(db_path).await;
    tokio::spawn(assets::avatars(
        friends_rx.clone(),
        visible_rx.clone(),
        api.clone(),
        db.clone(),
        event_tx.clone(),
        repaint_cb.clone(),
    ));
    let mut live_interval = make_live_interval(cfg.live_refresh_secs);
    let mut sync_state = WorkerSyncState {
        presence: Some(friends_rx),
        ..Default::default()
    };
    let mut last_background = None::<Instant>;

    // Skip immediate first tick only if unconfigured; if configured it triggers initial sync right away.
    if !cfg.is_configured() {
        live_interval.tick().await;
    }

    // Perform an immediate local Steam scan so installed badges/downloads/disks appear instantly.
    let visible_now = signals.visible.load(std::sync::atomic::Ordering::Relaxed);
    scan_and_emit_local_steam(
        &cfg,
        &mut sync_state,
        &event_tx,
        &repaint_cb,
        visible_now,
    )
    .await;
    sync_gaming_flag(&signals, &sync_state);

    let mut files = tokio::time::interval(Duration::from_secs(8));
    files.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            changed = visible_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let is_visible = *visible_rx.borrow_and_update();
                if is_visible {
                    // Decode any artwork/screenshots deferred while hidden (mostly SQLite cache hits).
                    if let Some(dashboard) = sync_state.last_dashboard.clone() {
                        let asset_requests = collect_asset_requests(
                            &dashboard,
                            cfg.achievement_mode,
                            &mut sync_state.loaded_assets,
                        );
                        emit(
                            &event_tx,
                            &repaint_cb,
                            WorkerToUiEvent::KeepArtwork(
                                sync_state.loaded_assets.keys().cloned().collect(),
                            ),
                        );
                        if !asset_requests.is_empty() {
                            fetch_and_decode_assets(
                                asset_requests,
                                Arc::clone(&api),
                                db.clone(),
                                event_tx.clone(),
                                Arc::clone(&repaint_cb),
                                &mut sync_state.loaded_assets,
                            )
                            .await;
                        }
                    }
                    if cfg.show_screenshots_strip {
                        decode_missing_screenshots(
                            &sync_state.cached_local_steam,
                            &mut sync_state.loaded_assets,
                            &event_tx,
                            &repaint_cb,
                        )
                        .await;
                    }
                } else {
                    shrink_db_async(db.as_ref()).await;
                }
            }
            _=files.tick()=>{
                let foreground=signals.visible.load(std::sync::atomic::Ordering::Relaxed);
                let local=&mut sync_state.cached_local_steam;
                let interval=if foreground && !local.active_downloads.is_empty(){8}else{300};
                if sync_state.last_scan.is_none_or(|t| t.elapsed()>=Duration::from_secs(interval))
                    || (foreground && sync_state.local_changes.changed()){
                    scan_and_emit_local_steam(&cfg,&mut sync_state,&event_tx,&repaint_cb,foreground).await;
                }else{
                    let running=detect_running_app_id();
                    if local.running_app_id!=running {
                        local.running_app_id=running;
                        emit(&event_tx,&repaint_cb,WorkerToUiEvent::LocalSteamUpdated(Box::new(local.clone())));
                    }
                }
                sync_gaming_flag(&signals, &sync_state);
            }
            _ = live_interval.tick() => {
                let is_visible = signals.visible.load(std::sync::atomic::Ordering::Relaxed);
                let is_gaming = signals.gaming.load(std::sync::atomic::Ordering::Relaxed);
                if is_gaming || !is_visible {
                    let interval=Duration::from_secs(if is_gaming{40}else{120});
                    if last_background.is_some_and(|t| t.elapsed()<interval) {continue;}
                    last_background=Some(Instant::now());
                }
                if !cfg.is_configured() {
                    continue;
                }
                let full_due = sync_state.last_full_sync.is_none_or(|t| {
                    t.elapsed() >= Duration::from_secs(u64::from(cfg.refresh_interval_mins) * 60)
                });
                if full_due {
                    run_full_sync_and_assets(
                        &cfg,
                        &api,
                        db.as_ref(),
                        &mut sync_state,
                        &event_tx,
                        &repaint_cb,
                        false,
                        is_visible,
                    )
                    .await;
                } else {
                    run_live_sync_and_assets(
                        &cfg,
                        &api,
                        db.as_ref(),
                        &mut sync_state,
                        &event_tx,
                        &repaint_cb,
                        is_visible,
                    )
                    .await;
                }
                sync_gaming_flag(&signals, &sync_state);
            }
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    break;
                };
                match cmd {
                    UiToWorkerCmd::Configure(new_cfg) => {
                        let old_key = cfg.steam_api_key.clone();
                        let old_sid = cfg.steam_id64.clone();
                        let old_live_secs = cfg.live_refresh_secs;
                        let old_count=cfg.quick_launch_count;
                        let old_ql = cfg.quick_launch_app_ids.clone();
                        let old_ql_installed = cfg.quick_launch_installed_only;
                        let old_games_source = cfg.games_display_source;
                        let old_games_count = cfg.games_count;
                        let old_pinned = cfg.pinned_game_app_ids.clone();
                        let old_region = cfg.store_region;
                        let old_steam_override = cfg.steam_install_path_override.clone();
                        let old_wishlist = cfg.show_wishlist_deals;
                        let old_news = cfg.show_game_news;
                        let old_rare = cfg.show_rare_achievements;
                        let old_mode=cfg.achievement_mode;
                        let old_shots = cfg.show_screenshots_strip;
                        let old_lang = cfg.language;
                        cfg = new_cfg.normalized();

                        if cfg.live_refresh_secs != old_live_secs {
                            live_interval = make_live_interval(cfg.live_refresh_secs);
                            live_interval.tick().await; // consume immediate tick
                        }

                        let creds_changed =
                            cfg.steam_api_key != old_key || cfg.steam_id64 != old_sid;
                        let ql_changed = old_count!=cfg.quick_launch_count || cfg.quick_launch_app_ids != old_ql
                            || cfg.quick_launch_installed_only != old_ql_installed;
                        let games_selection_changed = cfg.games_display_source != old_games_source
                            || cfg.games_count != old_games_count
                            || cfg.pinned_game_app_ids != old_pinned;
                        let enrichment_changed = cfg.store_region != old_region
                            || (cfg.show_wishlist_deals && !old_wishlist)
                            || (cfg.show_game_news && !old_news)
                            || (cfg.show_rare_achievements && (!old_rare || cfg.achievement_mode!=old_mode))
                            || cfg.language != old_lang;
                        let local_changed = cfg.steam_install_path_override != old_steam_override
                            || cfg.show_screenshots_strip != old_shots
                            || creds_changed;

                        if creds_changed {
                            sync_state = WorkerSyncState {presence:sync_state.presence.take(), ..Default::default()};
                        } else {
                            if ql_changed {
                                sync_state
                                    .loaded_assets
                                    .retain(|k, _| !matches!(k, AssetKey::GameCover(_)));
                            }
                            if games_selection_changed {
                                sync_state
                                    .loaded_assets
                                    .retain(|k, _| !matches!(k, AssetKey::GameBanner(_)));
                                sync_state.cached_achievement_showcase.0 = None;
                            }
                            if cfg.store_region != old_region {
                                sync_state.cached_wishlist_deals.0 = None;
                                sync_state.notified_deal_app_ids.clear();
                            }
                            if cfg.language != old_lang || (cfg.show_rare_achievements && !old_rare) {
                                sync_state.cached_achievement_showcase.0 = None;
                            }
                            if cfg.show_game_news && !old_news {
                                sync_state.cached_game_news.0 = None;
                            }
                        }

                        if local_changed {
                            let is_visible = signals.visible.load(std::sync::atomic::Ordering::Relaxed);
                            scan_and_emit_local_steam(&cfg, &mut sync_state, &event_tx, &repaint_cb, is_visible)
                                .await;
                            sync_gaming_flag(&signals, &sync_state);
                        }

                        if cfg.is_configured()
                            && (creds_changed
                                || ql_changed
                                || games_selection_changed
                                || enrichment_changed)
                        {
                            let is_visible = signals.visible.load(std::sync::atomic::Ordering::Relaxed);
                            run_full_sync_and_assets(
                                &cfg,
                                &api,
                                db.as_ref(),
                                &mut sync_state,
                                &event_tx,
                                &repaint_cb,
                                false,
                                is_visible,
                            )
                            .await;
                            sync_gaming_flag(&signals, &sync_state);
                        } else if creds_changed {
                            sync_gaming_flag(&signals, &sync_state);
                        }
                    }
                    UiToWorkerCmd::RefreshNow => {
                        sync_state.counts_updated_at=None;
                        sync_state.cached_wishlist_deals.0 = None;
                        sync_state.cached_game_news.0 = None;
                        sync_state.cached_achievement_showcase.0 = None;
                        let is_visible = signals.visible.load(std::sync::atomic::Ordering::Relaxed);
                        scan_and_emit_local_steam(&cfg, &mut sync_state, &event_tx, &repaint_cb, is_visible)
                            .await;
                        if cfg.is_configured() {
                            run_full_sync_and_assets(
                                &cfg,
                                &api,
                                db.as_ref(),
                                &mut sync_state,
                                &event_tx,
                                &repaint_cb,
                                false,
                                is_visible,
                            )
                            .await;
                        }
                        sync_gaming_flag(&signals, &sync_state);
                    }
                    UiToWorkerCmd::TestConnection { api_key, steam_id64 } => {
                        let res = api.fetch_profile(api_key.trim(), steam_id64).await;
                        emit(&event_tx, &repaint_cb, WorkerToUiEvent::ConnectionTested(res));
                    }
                    UiToWorkerCmd::Shutdown => {
                        if let Some(shared_db) = &db {
                            let db_clone = Arc::clone(shared_db);
                            let _ = tokio::task::spawn_blocking(move || {
                                if let Ok(guard) = db_clone.lock() {
                                    let _ = guard.checkpoint_wal();
                                }
                            }).await;
                        }
                        break;
                    }
                }
            }
        }
    }
    debug!("RustGameLauncher worker loop exited cleanly");
}

#[allow(clippy::too_many_arguments)]
async fn run_full_sync_and_assets(
    cfg: &AppConfig,
    api: &Arc<dyn SteamApi>,
    db: Option<&Arc<Mutex<PulseDb>>>,
    sync_state: &mut WorkerSyncState,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
    silent: bool,
    visible: bool,
) {
    emit(
        event_tx,
        repaint_cb,
        WorkerToUiEvent::SyncStarted { silent },
    );
    let owned_db = db.cloned();
    match perform_sync_once_internal(
        cfg,
        api.as_ref(),
        owned_db.as_ref(),
        sync_state.presence.as_ref(),
    )
    .await
    {
        Ok((mut dashboard, owned_games, warnings, succeeded_ach_ids)) => {
            for warning in warnings {
                emit(
                    event_tx,
                    repaint_cb,
                    WorkerToUiEvent::PartialWarning(warning),
                );
            }

            sync_state.cached_owned_games = owned_games;
            for g in &mut dashboard.last_3_games {
                if succeeded_ach_ids.contains(&g.app_id) {
                    sync_state
                        .cached_achievements
                        .insert(g.app_id, g.achievements.clone());
                } else if let Some(prev) = sync_state.cached_achievements.get(&g.app_id) {
                    g.achievements = prev.clone();
                }
            }
            prune_cached_achievements(cfg, &dashboard, &mut sync_state.cached_achievements);
            sync_state.last_full_sync = Some(Instant::now());
            if let Some(db) = db.cloned()
                && let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || {
                    db.lock().ok()?.image_cache_total_bytes().ok()
                })
                .await
            {
                emit(event_tx, repaint_cb, WorkerToUiEvent::CacheBytes(bytes));
            }

            // Refresh optional enrichment caches cleanly (non-fatal, TTL-gated).
            refresh_enrichments_if_due(cfg, api.as_ref(), &mut dashboard, sync_state).await;

            // Filter auto-populated Quick Launch slots if user enabled "Installed only".
            if cfg.quick_launch_installed_only
                && !sync_state.cached_local_steam.installed_games.is_empty()
            {
                dashboard.quick_launch = resolve_quick_launch_slots_filtered(
                    cfg,
                    &sync_state.cached_owned_games,
                    &dashboard.last_3_games,
                    Some(&sync_state.cached_local_steam.installed_games),
                );
            }

            // Fallback to local Windows RunningAppID when Steam API reports no active game.
            apply_local_running_fallback(
                &mut dashboard,
                &sync_state.cached_local_steam,
                &sync_state.cached_owned_games,
            );

            update_live_session(
                &mut sync_state.live_session,
                &dashboard,
                &sync_state.cached_owned_games,
            );
            apply_live_session_overlay(&mut dashboard, sync_state.live_session.as_ref());
            sync_now_playing(
                &mut dashboard,
                sync_state.live_session.as_ref(),
                &sync_state.cached_concurrent_players,
            );

            // Emit Windows Toast notifications (strictly after initial baseline sync; NO break reminder).
            emit_desktop_notifications(cfg, &dashboard, sync_state, event_tx, repaint_cb);

            let asset_requests = if visible {
                let reqs = collect_asset_requests(
                    &dashboard,
                    cfg.achievement_mode,
                    &mut sync_state.loaded_assets,
                );
                emit(
                    event_tx,
                    repaint_cb,
                    WorkerToUiEvent::KeepArtwork(
                        sync_state.loaded_assets.keys().cloned().collect(),
                    ),
                );
                reqs
            } else {
                Vec::new()
            };
            sync_state.last_dashboard = Some(dashboard.clone());
            emit(
                event_tx,
                repaint_cb,
                WorkerToUiEvent::DashboardUpdated(Box::new(dashboard)),
            );

            if visible && !asset_requests.is_empty() {
                fetch_and_decode_assets(
                    asset_requests,
                    Arc::clone(api),
                    owned_db,
                    event_tx.clone(),
                    Arc::clone(repaint_cb),
                    &mut sync_state.loaded_assets,
                )
                .await;
            } else {
                shrink_db_async(db).await;
            }
        }
        Err(err) => {
            warn!("Steam sync failed: {err}");
            emit(event_tx, repaint_cb, WorkerToUiEvent::SyncFailed(err));
        }
    }
}

async fn run_live_sync_and_assets(
    cfg: &AppConfig,
    api: &Arc<dyn SteamApi>,
    db: Option<&Arc<Mutex<PulseDb>>>,
    sync_state: &mut WorkerSyncState,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
    visible: bool,
) {
    let api_key = cfg.steam_api_key.trim();
    let Ok(steam_id64) = validate_steam_id64(&cfg.steam_id64) else {
        return;
    };

    emit(
        event_tx,
        repaint_cb,
        WorkerToUiEvent::SyncStarted { silent: true },
    );

    let (profile_res, recent_res) = tokio::join!(
        api.fetch_profile(api_key, steam_id64),
        api.fetch_recent_games(api_key, steam_id64),
    );

    let profile = match profile_res {
        Ok(p) => p,
        Err(err) => {
            debug!("Live tick skipped on profile error: {err}");
            if matches!(err, SteamApiError::InvalidApiKey) {
                emit(event_tx, repaint_cb, WorkerToUiEvent::SyncFailed(err));
            }
            return;
        }
    };

    let friends = presence::latest(sync_state.presence.as_ref().unwrap());
    let mut game_details_private = false;
    let mut recent_games = match recent_res {
        Ok(g) => g,
        Err(SteamApiError::InvalidApiKey) => {
            emit(
                event_tx,
                repaint_cb,
                WorkerToUiEvent::SyncFailed(SteamApiError::InvalidApiKey),
            );
            return;
        }
        Err(SteamApiError::PrivateGameDetails) => {
            game_details_private = true;
            Vec::new()
        }
        Err(err) => {
            debug!("Live tick keeping previous recent games: {err}");
            sync_state
                .last_dashboard
                .as_ref()
                .map_or_else(Vec::new, |d| d.last_3_games.clone())
        }
    };

    // Enrich recent games with cached capsule_filename from owned games.
    fill_capsules(&mut recent_games, &sync_state.cached_owned_games);

    let (total_playtime_2weeks_mins, playtime_legend) =
        compute_2weeks_totals(&recent_games, &sync_state.cached_owned_games);

    let mut last_3_games =
        select_displayed_games(cfg, &recent_games, &sync_state.cached_owned_games);

    // Detect if active game, displayed game list, or any playtime increased.
    let active_game_changed = sync_state
        .last_dashboard
        .as_ref()
        .is_some_and(|prev| prev.profile.current_game_id != profile.current_game_id);

    let displayed_changed = sync_state.last_dashboard.as_ref().is_some_and(|prev| {
        let prev_ids: Vec<u32> = prev.last_3_games.iter().map(|g| g.app_id).collect();
        let next_ids: Vec<u32> = last_3_games.iter().map(|g| g.app_id).collect();
        prev_ids != next_ids
    });

    let playtime_increased = sync_state.last_dashboard.as_ref().is_some_and(|prev| {
        recent_games.iter().any(|g| {
            prev.last_3_games.iter().any(|p| {
                p.app_id == g.app_id
                    && (g.playtime_forever_mins > p.playtime_forever_mins
                        || g.playtime_2weeks_mins > p.playtime_2weeks_mins)
            })
        })
    });

    let missing_ach = last_3_games
        .iter()
        .any(|g| !sync_state.cached_achievements.contains_key(&g.app_id));

    if active_game_changed || displayed_changed || playtime_increased || missing_ach {
        let ach_results =
            fetch_game_achievements(api.as_ref(), api_key, steam_id64, &last_3_games).await;
        for (game, ach_res) in last_3_games.iter_mut().zip(ach_results) {
            match ach_res {
                Ok(progress) => {
                    sync_state
                        .cached_achievements
                        .insert(game.app_id, progress.clone());
                    game.achievements = progress;
                }
                Err(SteamApiError::InvalidApiKey) => {
                    emit(
                        event_tx,
                        repaint_cb,
                        WorkerToUiEvent::SyncFailed(SteamApiError::InvalidApiKey),
                    );
                    return;
                }
                Err(err) => {
                    if let Some(prev) = sync_state.cached_achievements.get(&game.app_id) {
                        game.achievements = prev.clone();
                    }
                    debug!("Live achievement fetch skipped for {}: {err}", game.app_id);
                }
            }
        }
    } else {
        for game in &mut last_3_games {
            if let Some(prev) = sync_state.cached_achievements.get(&game.app_id) {
                game.achievements = prev.clone();
            }
        }
    }

    let now_utc = Utc::now();
    let local_now = Local::now();
    let local_offset_secs = local_now.offset().local_minus_utc();
    let today_local = local_now.date_naive();

    let (mut daily_history, analytics) = if let Some(shared_db) = db {
        let db_clone = Arc::clone(shared_db);
        let should_record = (playtime_increased || active_game_changed)
            && !(game_details_private && recent_games.is_empty());
        let snapshot_inputs: Vec<SnapshotInput> = if should_record {
            recent_games
                .iter()
                .map(|g| SnapshotInput {
                    app_id: g.app_id,
                    name: g.name.clone(),
                    playtime_forever_mins: g.playtime_forever_mins,
                })
                .collect()
        } else {
            Vec::new()
        };
        tokio::task::spawn_blocking(move || {
            let Ok(mut guard) = db_clone.lock() else {
                return (
                    DailyHistorySummary::empty_ending(today_local),
                    PlaytimeAnalytics::default(),
                );
            };
            if should_record
                && let Err(err) = guard.record_playtime_snapshot(
                    steam_id64,
                    now_utc,
                    local_offset_secs,
                    &snapshot_inputs,
                )
            {
                warn!("Failed to record live playtime snapshot: {err}");
            }
            let hist = guard
                .query_last_14_days(steam_id64, today_local)
                .unwrap_or_else(|_| DailyHistorySummary::empty_ending(today_local));
            let an = guard
                .query_playtime_analytics(steam_id64, today_local)
                .unwrap_or_default();
            (hist, an)
        })
        .await
        .unwrap_or_else(|_| {
            (
                DailyHistorySummary::empty_ending(today_local),
                PlaytimeAnalytics::default(),
            )
        })
    } else {
        (
            DailyHistorySummary::empty_ending(today_local),
            PlaytimeAnalytics::default(),
        )
    };

    enrich_daily_history_from_steam(
        &mut daily_history,
        &recent_games,
        &sync_state.cached_owned_games,
        local_offset_secs,
    );

    let quick_launch = resolve_quick_launch_slots_filtered(
        cfg,
        &sync_state.cached_owned_games,
        &last_3_games,
        cfg.quick_launch_installed_only
            .then_some(&sync_state.cached_local_steam.installed_games)
            .filter(|m| !m.is_empty()),
    );
    let (total_owned_games, total_lifetime_playtime_mins, owned_games_summary) =
        if let Some(prev) = &sync_state.last_dashboard {
            (
                prev.total_owned_games,
                prev.total_lifetime_playtime_mins,
                prev.owned_games.clone(),
            )
        } else {
            (0, 0, Default::default())
        };

    // Preserve previously fetched XP so live ticks don't flicker the header ring.
    let mut profile = profile;
    if profile.level_xp.is_none()
        && let Some(prev) = &sync_state.last_dashboard
    {
        profile.level_xp.clone_from(&prev.profile.level_xp);
    }
    for g in &mut last_3_games {
        if g.concurrent_players.is_none()
            && let Some(Some(cnt)) = sync_state.cached_concurrent_players.get(&g.app_id)
        {
            g.concurrent_players = Some(*cnt);
        }
    }

    let mut dashboard = DashboardData {
        profile,
        last_3_games,
        friends,
        quick_launch,
        total_playtime_2weeks_mins,
        playtime_legend,
        daily_history,
        game_details_private,
        fetched_at_utc: now_utc.timestamp(),
        is_cached_stale: false,
        total_owned_games,
        total_lifetime_playtime_mins,
        owned_games: owned_games_summary,
        now_playing: None,
        wishlist_deals: sync_state.cached_wishlist_deals.1.clone(),
        game_news: sync_state.cached_game_news.1.clone(),
        achievement_showcase: sync_state.cached_achievement_showcase.1.clone(),
        analytics,
    };

    apply_local_running_fallback(
        &mut dashboard,
        &sync_state.cached_local_steam,
        &sync_state.cached_owned_games,
    );
    update_live_session(
        &mut sync_state.live_session,
        &dashboard,
        &sync_state.cached_owned_games,
    );
    apply_live_session_overlay(&mut dashboard, sync_state.live_session.as_ref());
    sync_now_playing(
        &mut dashboard,
        sync_state.live_session.as_ref(),
        &sync_state.cached_concurrent_players,
    );

    // Emit Windows Toast notifications (strictly after initial baseline sync; NO break reminder).
    emit_desktop_notifications(cfg, &dashboard, sync_state, event_tx, repaint_cb);

    if let Some(shared_db) = db
        && (active_game_changed
            || playtime_increased
            || sync_state
                .last_cache_write
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(300)))
    {
        sync_state.last_cache_write = Some(Instant::now());
        let db_clone = Arc::clone(shared_db);
        let cached = dashboard.clone();
        let ts = now_utc.timestamp();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut guard) = db_clone.lock() {
                let _ = guard.put_cached_dashboard(steam_id64, &cached, ts);
            }
        })
        .await;
    }

    let asset_requests = if visible {
        let reqs = collect_asset_requests(
            &dashboard,
            cfg.achievement_mode,
            &mut sync_state.loaded_assets,
        );
        emit(
            event_tx,
            repaint_cb,
            WorkerToUiEvent::KeepArtwork(sync_state.loaded_assets.keys().cloned().collect()),
        );
        reqs
    } else {
        Vec::new()
    };
    sync_state.last_dashboard = Some(dashboard.clone());
    emit(
        event_tx,
        repaint_cb,
        WorkerToUiEvent::DashboardUpdated(Box::new(dashboard)),
    );

    if visible && !asset_requests.is_empty() {
        fetch_and_decode_assets(
            asset_requests,
            Arc::clone(api),
            db.cloned(),
            event_tx.clone(),
            Arc::clone(repaint_cb),
            &mut sync_state.loaded_assets,
        )
        .await;
    }
}

/// Runs a single full Steam sync cycle, persisting playtime deltas and dashboard snapshot cache.
/// Reused by both the periodic background worker and the `--sync-once` CLI flag.
pub async fn perform_sync_once(
    cfg: &AppConfig,
    api: &dyn SteamApi,
    db: Option<&Arc<Mutex<PulseDb>>>,
) -> Result<(DashboardData, Vec<UiBanner>), SteamApiError> {
    let (dashboard, _owned, warnings, _succeeded_ach) =
        perform_sync_once_internal(cfg, api, db, None).await?;
    Ok((dashboard, warnings))
}

async fn perform_sync_once_internal(
    cfg: &AppConfig,
    api: &dyn SteamApi,
    db: Option<&Arc<Mutex<PulseDb>>>,
    presence: Option<&watch::Receiver<Option<FriendsListState>>>,
) -> Result<(DashboardData, Vec<OwnedGame>, Vec<UiBanner>, HashSet<u32>), SteamApiError> {
    let api_key = cfg.steam_api_key.trim();
    let steam_id64 = validate_steam_id64(&cfg.steam_id64)
        .map_err(|err| SteamApiError::InvalidResponse(err.to_string()))?;

    let mut warnings = Vec::new();
    let (profile_res, xp_res) = tokio::join!(
        api.fetch_profile(api_key, steam_id64),
        api.fetch_level_xp(api_key, steam_id64),
    );
    let mut profile = profile_res?;
    if let Ok(xp_opt) = xp_res {
        profile.level_xp = xp_opt;
    }

    let (recent_res, owned_res, friends_res) = tokio::join!(
        api.fetch_recent_games(api_key, steam_id64),
        api.fetch_owned_games(api_key, steam_id64),
        async {
            if let Some(rx) = presence {
                Ok(presence::latest(rx))
            } else {
                api.fetch_friends(api_key, steam_id64).await
            }
        },
    );

    let mut game_details_private = false;

    let mut recent_games = match recent_res {
        Ok(games) => games,
        Err(SteamApiError::InvalidApiKey) => return Err(SteamApiError::InvalidApiKey),
        Err(SteamApiError::PrivateGameDetails) => {
            game_details_private = true;
            Vec::new()
        }
        Err(err) => {
            warnings.push(UiBanner::warning(
                "Could not load recent games",
                Some(err.to_string()),
                Some(BannerAction::RetrySync),
            ));
            Vec::new()
        }
    };

    let owned_games = match owned_res {
        Ok(games) => games,
        Err(SteamApiError::InvalidApiKey) => return Err(SteamApiError::InvalidApiKey),
        Err(SteamApiError::PrivateGameDetails) => {
            game_details_private = true;
            Vec::new()
        }
        Err(err) => {
            warnings.push(UiBanner::warning(
                "Could not load Steam library",
                Some(err.to_string()),
                Some(BannerAction::RetrySync),
            ));
            Vec::new()
        }
    };

    if game_details_private {
        warnings.push(UiBanner::warning(
            "Steam Game Details are private",
            Some(
                "Set \"Game details\" to Public in Steam Privacy Settings to view recent games, achievements, and playtime."
                    .to_owned(),
            ),
            None,
        ));
    }

    let friends = normalize_friends_state(match friends_res {
        Ok(state) => state,
        Err(SteamApiError::InvalidApiKey) => return Err(SteamApiError::InvalidApiKey),
        Err(SteamApiError::PrivateFriendsList) => FriendsListState::Private,
        Err(err) => FriendsListState::Unavailable(err.to_string()),
    });

    // Enrich recent games with capsule_filename from owned games when available.
    fill_capsules(&mut recent_games, &owned_games);

    let (total_playtime_2weeks_mins, playtime_legend) =
        compute_2weeks_totals(&recent_games, &owned_games);

    let mut last_3_games = select_displayed_games(cfg, &recent_games, &owned_games);

    // Fetch achievement progress for all displayed games (up to 8) concurrently.
    let mut succeeded_ach_ids = HashSet::new();
    let ach_results = fetch_game_achievements(api, api_key, steam_id64, &last_3_games).await;
    for (game, ach_res) in last_3_games.iter_mut().zip(ach_results) {
        match ach_res {
            Ok(progress) => {
                succeeded_ach_ids.insert(game.app_id);
                game.achievements = progress;
            }
            Err(SteamApiError::InvalidApiKey) => return Err(SteamApiError::InvalidApiKey),
            Err(err) => {
                debug!("Achievement fetch skipped for app {}: {err}", game.app_id);
            }
        }
    }

    let quick_launch = resolve_quick_launch_slots(cfg, &owned_games, &last_3_games);
    let (total_owned_games, total_lifetime_playtime_mins, owned_games_summary) =
        build_owned_game_summaries(&owned_games);
    let now_utc = Utc::now();
    let local_now = Local::now();
    let local_offset_secs = local_now.offset().local_minus_utc();
    let today_local = local_now.date_naive();

    let snapshot_inputs: Vec<SnapshotInput> = if !owned_games.is_empty() {
        owned_games
            .iter()
            .map(|g| SnapshotInput {
                app_id: g.app_id,
                name: g.name.clone(),
                playtime_forever_mins: g.playtime_forever_mins,
            })
            .collect()
    } else {
        recent_games
            .iter()
            .map(|g| SnapshotInput {
                app_id: g.app_id,
                name: g.name.clone(),
                playtime_forever_mins: g.playtime_forever_mins,
            })
            .collect()
    };

    let (mut daily_history, analytics) = if let Some(shared_db) = db {
        let db_clone = Arc::clone(shared_db);
        let inputs = snapshot_inputs;
        let skip_snapshot = game_details_private && inputs.is_empty();
        tokio::task::spawn_blocking(move || {
            let Ok(mut guard) = db_clone.lock() else {
                return (
                    DailyHistorySummary::empty_ending(today_local),
                    PlaytimeAnalytics::default(),
                );
            };
            if !skip_snapshot
                && let Err(err) =
                    guard.record_playtime_snapshot(steam_id64, now_utc, local_offset_secs, &inputs)
            {
                warn!("Failed to record playtime snapshot: {err}");
            }
            let hist = guard
                .query_last_14_days(steam_id64, today_local)
                .unwrap_or_else(|err| {
                    warn!("Failed to query 14-day playtime history: {err}");
                    DailyHistorySummary::empty_ending(today_local)
                });
            let an = guard
                .query_playtime_analytics(steam_id64, today_local)
                .unwrap_or_default();
            (hist, an)
        })
        .await
        .unwrap_or_else(|_| {
            (
                DailyHistorySummary::empty_ending(today_local),
                PlaytimeAnalytics::default(),
            )
        })
    } else {
        (
            DailyHistorySummary::empty_ending(today_local),
            PlaytimeAnalytics::default(),
        )
    };

    // Never persist estimates to SQLite; only backfill in-memory view while local history builds.
    enrich_daily_history_from_steam(
        &mut daily_history,
        &recent_games,
        &owned_games,
        local_offset_secs,
    );

    let dashboard = DashboardData {
        profile,
        last_3_games,
        friends,
        quick_launch,
        total_playtime_2weeks_mins,
        playtime_legend,
        daily_history,
        game_details_private,
        fetched_at_utc: now_utc.timestamp(),
        is_cached_stale: false,
        total_owned_games,
        total_lifetime_playtime_mins,
        owned_games: owned_games_summary.into(),
        now_playing: None,
        wishlist_deals: Vec::new(),
        game_news: Vec::new(),
        achievement_showcase: AchievementShowcase::default(),
        analytics,
    };

    if let Some(shared_db) = db {
        let db_clone = Arc::clone(shared_db);
        let cached = dashboard.clone();
        let ts = now_utc.timestamp();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut guard) = db_clone.lock()
                && let Err(err) = guard.put_cached_dashboard(steam_id64, &cached, ts)
            {
                warn!("Failed to persist dashboard snapshot cache: {err}");
            }
        })
        .await;
    }

    info!(
        "RustGameLauncher sync complete: {} displayed games, {} owned games, {}m 2w playtime",
        dashboard.last_3_games.len(),
        dashboard.total_owned_games,
        dashboard.total_playtime_2weeks_mins
    );

    Ok((dashboard, owned_games, warnings, succeeded_ach_ids))
}

fn normalize_friends_state(mut friends: FriendsListState) -> FriendsListState {
    if let FriendsListState::Loaded { top_friends, .. } = &mut friends {
        top_friends.truncate(MAX_TOP_FRIENDS_DISPLAY);
        top_friends.shrink_to_fit();
    }
    friends
}

fn build_owned_game_summaries(owned_games: &[OwnedGame]) -> (u32, u32, Vec<OwnedGameSummary>) {
    let total_owned_games = owned_games.len() as u32;
    let total_lifetime_playtime_mins = owned_games
        .iter()
        .fold(0u32, |acc, g| acc.saturating_add(g.playtime_forever_mins));

    let mut summaries: Vec<OwnedGameSummary> = owned_games
        .iter()
        .map(|g| OwnedGameSummary {
            app_id: g.app_id,
            name: g.name.clone(),
            playtime_forever_mins: g.playtime_forever_mins,
            playtime_2weeks_mins: g.playtime_2weeks_mins,
        })
        .collect();
    summaries.sort_by(|a, b| {
        b.playtime_forever_mins
            .cmp(&a.playtime_forever_mins)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.app_id.cmp(&b.app_id))
    });

    (total_owned_games, total_lifetime_playtime_mins, summaries)
}

fn owned_game_to_recent(game: &OwnedGame) -> RecentGame {
    RecentGame {
        app_id: game.app_id,
        name: game.name.clone(),
        playtime_2weeks_mins: game.playtime_2weeks_mins,
        playtime_forever_mins: game.playtime_forever_mins,
        icon_hash: game.icon_hash.clone(),
        capsule_filename: game.capsule_filename.clone(),
        achievements: AchievementProgress::NoneForGame,
        concurrent_players: None,
    }
}

fn fill_capsules(recent: &mut [RecentGame], owned: &[OwnedGame]) {
    let mut missing: HashMap<_, _> = recent
        .iter_mut()
        .filter(|game| game.capsule_filename.is_none())
        .map(|game| (game.app_id, game))
        .collect();
    for game in owned {
        if missing.is_empty() {
            break;
        }
        if let Some(item) = missing.remove(&game.app_id) {
            item.capsule_filename.clone_from(&game.capsule_filename);
        }
    }
}

/// Keep only the visible slots, even when a library has thousands of titles.
fn top_owned<'a>(games: impl Iterator<Item = &'a OwnedGame>, limit: usize) -> Vec<&'a OwnedGame> {
    let mut top: Vec<&OwnedGame> = Vec::with_capacity(limit);
    let rank = |g: &OwnedGame| {
        (
            std::cmp::Reverse(g.playtime_forever_mins),
            std::cmp::Reverse(g.rtime_last_played),
            g.app_id,
        )
    };
    for game in games {
        let key = rank(game);
        let pos = top.partition_point(|g| rank(g) <= key);
        if pos < limit {
            if top.len() == limit {
                top.pop();
            }
            top.insert(pos, game);
        }
    }
    top
}

fn select_displayed_games(
    cfg: &AppConfig,
    recent_games: &[RecentGame],
    owned_games: &[OwnedGame],
) -> Vec<RecentGame> {
    let limit = cfg.effective_games_count();
    match cfg.games_display_source {
        GamesDisplaySource::Recent => recent_games.iter().take(limit).cloned().collect(),
        GamesDisplaySource::MostPlayed => top_owned(owned_games.iter(), limit)
            .into_iter()
            .map(|owned| {
                recent_games
                    .iter()
                    .find(|r| r.app_id == owned.app_id)
                    .cloned()
                    .unwrap_or_else(|| owned_game_to_recent(owned))
            })
            .collect(),
        GamesDisplaySource::Pinned => {
            let mut seen = HashSet::new();
            let mut out = Vec::with_capacity(limit);
            for app_id in cfg
                .pinned_game_app_ids
                .iter()
                .flatten()
                .copied()
                .filter(|&id| id > 0)
            {
                if out.len() >= limit {
                    break;
                }
                if !seen.insert(app_id) {
                    continue;
                }
                if let Some(recent) = recent_games.iter().find(|g| g.app_id == app_id) {
                    out.push(recent.clone());
                } else if let Some(owned) = owned_games.iter().find(|g| g.app_id == app_id) {
                    out.push(owned_game_to_recent(owned));
                } else {
                    out.push(RecentGame {
                        app_id,
                        name: format!("App {app_id}"),
                        playtime_2weeks_mins: 0,
                        playtime_forever_mins: 0,
                        icon_hash: String::new(),
                        capsule_filename: None,
                        achievements: AchievementProgress::NoneForGame,
                        concurrent_players: None,
                    });
                }
            }
            out
        }
    }
}

fn compute_2weeks_totals(
    recent_games: &[RecentGame],
    owned_games: &[OwnedGame],
) -> (u32, Vec<PlaytimeLegendEntry>) {
    let mut total_mins: u32 = recent_games
        .iter()
        .fold(0u32, |acc, g| acc.saturating_add(g.playtime_2weeks_mins));

    let mut legend_candidates: Vec<(u32, &str, u32)> = recent_games
        .iter()
        .filter(|g| g.playtime_2weeks_mins > 0)
        .map(|g| (g.app_id, g.name.as_str(), g.playtime_2weeks_mins))
        .collect();

    // Fallback to GetOwnedGames.playtime_2weeks when GetRecentlyPlayedGames is empty/partial.
    if total_mins == 0 && !owned_games.is_empty() {
        total_mins = owned_games
            .iter()
            .fold(0u32, |acc, g| acc.saturating_add(g.playtime_2weeks_mins));
        legend_candidates = owned_games
            .iter()
            .filter(|g| g.playtime_2weeks_mins > 0)
            .map(|g| (g.app_id, g.name.as_str(), g.playtime_2weeks_mins))
            .collect();
    }

    legend_candidates.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let legend = legend_candidates
        .into_iter()
        .take(MAX_LEGEND_ENTRIES)
        .map(|(app_id, name, minutes_2weeks)| PlaytimeLegendEntry {
            app_id,
            name: name.to_owned(),
            minutes_2weeks,
        })
        .collect();

    (total_mins, legend)
}

async fn fetch_game_achievements(
    api: &dyn SteamApi,
    api_key: &str,
    steam_id64: u64,
    games: &[RecentGame],
) -> Vec<Result<AchievementProgress, SteamApiError>> {
    let mut results = Vec::with_capacity(games.len());
    let mut it = games
        .iter()
        .map(|g| api.fetch_achievements(api_key, steam_id64, g.app_id));
    match games.len() {
        0 => {}
        1 => {
            if let Some(f0) = it.next() {
                results.push(f0.await);
            }
        }
        2 => {
            if let (Some(f0), Some(f1)) = (it.next(), it.next()) {
                let (r0, r1) = tokio::join!(f0, f1);
                results.extend([r0, r1]);
            }
        }
        3 => {
            if let (Some(f0), Some(f1), Some(f2)) = (it.next(), it.next(), it.next()) {
                let (r0, r1, r2) = tokio::join!(f0, f1, f2);
                results.extend([r0, r1, r2]);
            }
        }
        4 => {
            if let (Some(f0), Some(f1), Some(f2), Some(f3)) =
                (it.next(), it.next(), it.next(), it.next())
            {
                let (r0, r1, r2, r3) = tokio::join!(f0, f1, f2, f3);
                results.extend([r0, r1, r2, r3]);
            }
        }
        _ => {
            if let (Some(f0), Some(f1), Some(f2), Some(f3), Some(f4)) =
                (it.next(), it.next(), it.next(), it.next(), it.next())
            {
                let (r0, r1, r2, r3, r4) = tokio::join!(f0, f1, f2, f3, f4);
                results.extend([r0, r1, r2, r3, r4]);
            }
            for fut in it {
                results.push(fut.await);
            }
        }
    }
    results
}

fn update_live_session(
    slot: &mut Option<LiveSession>,
    dashboard: &DashboardData,
    owned_games: &[OwnedGame],
) {
    let Some(app_id) = dashboard.profile.current_game_id else {
        *slot = None;
        return;
    };
    let game_name = dashboard
        .profile
        .current_game_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            dashboard
                .last_3_games
                .iter()
                .find(|g| g.app_id == app_id)
                .map(|g| g.name.clone())
        })
        .or_else(|| {
            owned_games
                .iter()
                .find(|g| g.app_id == app_id)
                .map(|g| g.name.clone())
        })
        .unwrap_or_else(|| format!("App {app_id}"));

    if let Some(existing) = slot.as_ref()
        && existing.app_id == app_id
    {
        return;
    }

    let base_forever_mins = dashboard
        .last_3_games
        .iter()
        .find(|g| g.app_id == app_id)
        .map(|g| g.playtime_forever_mins)
        .or_else(|| {
            owned_games
                .iter()
                .find(|g| g.app_id == app_id)
                .map(|g| g.playtime_forever_mins)
        });

    *slot = Some(LiveSession {
        app_id,
        game_name,
        started_at_utc: dashboard.fetched_at_utc,
        base_forever_mins,
    });
}

fn apply_live_session_overlay(dashboard: &mut DashboardData, session: Option<&LiveSession>) {
    let Some(sess) = session else {
        return;
    };
    let elapsed_secs = dashboard.fetched_at_utc.saturating_sub(sess.started_at_utc);
    let elapsed_mins = (elapsed_secs / 60).clamp(0, i64::from(MAX_LIVE_EXTRA_MINS)) as u32;
    if elapsed_mins == 0 {
        return;
    }

    let api_delta = match (
        sess.base_forever_mins,
        dashboard
            .last_3_games
            .iter()
            .find(|g| g.app_id == sess.app_id)
            .map(|g| g.playtime_forever_mins),
    ) {
        (Some(base), Some(cur)) => cur.saturating_sub(base),
        _ => 0,
    };
    let extra = elapsed_mins.saturating_sub(api_delta);
    if extra == 0 {
        return;
    }

    dashboard.total_playtime_2weeks_mins =
        dashboard.total_playtime_2weeks_mins.saturating_add(extra);
    if let Some(today) = dashboard.daily_history.days.last_mut() {
        let cap = MAX_DAILY_MINUTES.saturating_sub(today.minutes);
        let add = extra.min(cap);
        if add > 0 {
            today.minutes = today.minutes.saturating_add(add);
            merge_top_game(&mut today.top_games, &sess.game_name, add);
        }
    }
    if let Some(entry) = dashboard
        .playtime_legend
        .iter_mut()
        .find(|e| e.app_id == sess.app_id)
    {
        entry.minutes_2weeks = entry.minutes_2weeks.saturating_add(extra);
    }
}

/// Fills missing Day 1..13 bars in-memory from Steam's authoritative 2-week playtime totals
/// and `rtime_last_played` timestamps so the Playtime chart is immediately meaningful before
/// 14 days of local SQLite snapshots have accumulated.
/// Never modifies SQLite.
pub fn enrich_daily_history_from_steam(
    history: &mut DailyHistorySummary,
    recent_games: &[RecentGame],
    owned_games: &[OwnedGame],
    local_offset_secs: i32,
) {
    if history.tracked_days_count >= 14 || history.days.len() != 14 {
        return;
    }

    let Some(offset) =
        FixedOffset::east_opt(local_offset_secs).or_else(|| FixedOffset::east_opt(0))
    else {
        return;
    };
    let owned_by_id: HashMap<u32, &OwnedGame> = owned_games.iter().map(|g| (g.app_id, g)).collect();

    let mut local_mins_by_name: HashMap<String, u32> = HashMap::new();
    let mut had_exact = [false; 14];
    for (idx, day) in history.days.iter().enumerate() {
        if day.minutes > 0 && !day.is_estimated {
            had_exact[idx] = true;
            for (name, mins) in &day.top_games {
                *local_mins_by_name.entry(name.to_lowercase()).or_insert(0) += *mins;
            }
        }
    }

    // Collect candidates with positive 2-week playtime.
    let mut candidates: Vec<(u32, String, u32, u64)> = if !recent_games.is_empty() {
        recent_games
            .iter()
            .filter(|g| g.playtime_2weeks_mins > 0)
            .map(|g| {
                let last_played = owned_by_id
                    .get(&g.app_id)
                    .map_or(0, |o| o.rtime_last_played);
                (
                    g.app_id,
                    g.name.clone(),
                    g.playtime_2weeks_mins,
                    last_played,
                )
            })
            .collect()
    } else {
        owned_games
            .iter()
            .filter(|g| g.playtime_2weeks_mins > 0)
            .map(|g| {
                (
                    g.app_id,
                    g.name.clone(),
                    g.playtime_2weeks_mins,
                    g.rtime_last_played,
                )
            })
            .collect()
    };

    if candidates.is_empty() {
        return;
    }

    // Older last-played games first so recent games naturally land closer to today.
    candidates.sort_by(|a, b| {
        a.3.cmp(&b.3)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.cmp(&b.0))
    });

    let start_date = history.days[0].date;
    for (_app_id, name, mins_2w, last_played) in candidates {
        let already_local = local_mins_by_name
            .get(&name.to_lowercase())
            .copied()
            .unwrap_or(0);
        let remaining = mins_2w.saturating_sub(already_local);
        if remaining == 0 {
            continue;
        }

        let anchor_idx = if last_played > 0
            && let Some(dt) = DateTime::from_timestamp(last_played as i64, 0)
        {
            let local_date = dt.with_timezone(&offset).date_naive();
            let diff = local_date.signed_duration_since(start_date).num_days();
            diff.clamp(0, 13) as usize
        } else {
            13
        };

        let span = if remaining <= 180 {
            1_usize
        } else {
            remaining.div_ceil(180).clamp(2, 5) as usize
        };

        // Pick up to `span` day indices anchored on `anchor_idx` (preferring non-exact days).
        let mut chosen = Vec::with_capacity(span);
        for d in (0..=anchor_idx).rev() {
            if !had_exact[d] {
                chosen.push(d);
                if chosen.len() == span {
                    break;
                }
            }
        }
        if chosen.len() < span {
            for (d, exact) in had_exact.iter().enumerate().skip(anchor_idx + 1) {
                if !exact {
                    chosen.push(d);
                    if chosen.len() == span {
                        break;
                    }
                }
            }
        }
        if chosen.is_empty() {
            chosen.push(anchor_idx);
        }

        let count = chosen.len() as u32;
        let base_share = remaining / count;
        let mut rem = remaining % count;

        for idx in chosen {
            let share = base_share + u32::from(rem > 0);
            rem = rem.saturating_sub(1);
            if share == 0 {
                continue;
            }
            let day = &mut history.days[idx];
            let room = MAX_DAILY_MINUTES.saturating_sub(day.minutes);
            let add = share.min(room);
            if add > 0 {
                day.minutes = day.minutes.saturating_add(add);
                merge_top_game(&mut day.top_games, &name, add);
                if !had_exact[idx] {
                    day.is_estimated = true;
                }
            }
        }
    }
}

fn merge_top_game(top_games: &mut Vec<(String, u32)>, name: &str, add_mins: u32) {
    if let Some((_, mins)) = top_games
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        *mins = mins.saturating_add(add_mins);
    } else {
        top_games.push((name.to_owned(), add_mins));
    }
    top_games.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_games.truncate(3);
    top_games.shrink_to_fit();
}

async fn decode_missing_screenshots(
    local: &LocalSteamState,
    loaded_assets: &mut HashMap<AssetKey, String>,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
) {
    let screenshots_to_decode = local.recent_screenshots.iter().take(4).collect::<Vec<_>>();
    loaded_assets.retain(|key, _| {
        !matches!(
            key,
            AssetKey::Screenshot(path)
                if !screenshots_to_decode.iter().any(|shot| &shot.path == path)
        )
    });
    for shot in screenshots_to_decode {
        let key = AssetKey::Screenshot(shot.path.clone());
        let sig = format!("{}:{}", shot.modified_utc, shot.path.display());
        if loaded_assets.get(&key).map(String::as_str) == Some(sig.as_str()) {
            continue;
        }

        let path_clone = shot.path.clone();
        let tx = event_tx.clone();
        let cb = Arc::clone(repaint_cb);

        let Ok(Some((w, h, rgba))) = tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&path_clone).ok()?;
            decode_rounded_banner(
                &bytes,
                SCREENSHOT_THUMB_WIDTH,
                SCREENSHOT_THUMB_HEIGHT,
                SCREENSHOT_THUMB_RADIUS_PX,
            )
        })
        .await
        else {
            continue;
        };
        loaded_assets.insert(key.clone(), sig);
        emit(
            &tx,
            &cb,
            WorkerToUiEvent::AssetLoaded {
                key,
                width: w,
                height: h,
                rgba,
            },
        );
    }
}

async fn scan_and_emit_local_steam(
    cfg: &AppConfig,
    sync_state: &mut WorkerSyncState,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
    visible: bool,
) {
    sync_state.last_scan = Some(Instant::now());
    let shots = cfg.show_screenshots_strip;
    let override_path = cfg.steam_install_path_override.clone();
    let sid = validate_steam_id64(&cfg.steam_id64).ok();
    let mut cache = std::mem::take(&mut sync_state.manifests);
    let Ok((local, cache)) = tokio::task::spawn_blocking(move || {
        (
            scan_with_options(&override_path, sid, shots, &mut cache),
            cache,
        )
    })
    .await
    else {
        return;
    };
    sync_state.manifests = cache;
    sync_state
        .local_changes
        .watch(&local, sid.filter(|_| shots));

    if sync_state.cached_local_steam != local {
        sync_state.cached_local_steam = local.clone();
        emit(
            event_tx,
            repaint_cb,
            WorkerToUiEvent::LocalSteamUpdated(Box::new(local)),
        );
    }

    if !shots {
        sync_state
            .loaded_assets
            .retain(|key, _| !matches!(key, AssetKey::Screenshot(_)));
        return;
    }
    if visible {
        decode_missing_screenshots(
            &sync_state.cached_local_steam,
            &mut sync_state.loaded_assets,
            event_tx,
            repaint_cb,
        )
        .await;
    }
}

async fn refresh_enrichments_if_due(
    cfg: &AppConfig,
    api: &dyn SteamApi,
    dashboard: &mut DashboardData,
    sync_state: &mut WorkerSyncState,
) {
    let api_key = cfg.steam_api_key.trim();
    let Ok(steam_id64) = validate_steam_id64(&cfg.steam_id64) else {
        return;
    };

    // 1. Live global concurrent players for displayed games + active game.
    if cfg.show_concurrent_players {
        let mut target_ids: Vec<u32> = dashboard.last_3_games.iter().map(|g| g.app_id).collect();
        if let Some(active) = dashboard.profile.current_game_id
            && !target_ids.contains(&active)
        {
            target_ids.push(active);
        }
        target_ids.truncate(9);
        // Global player counts are independent of friends' in-game status.
        sync_state
            .cached_concurrent_players
            .retain(|id, _| target_ids.contains(id));
        let due = sync_state
            .counts_updated_at
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(60));
        for app_id in target_ids {
            if (due || !sync_state.cached_concurrent_players.contains_key(&app_id))
                && let Ok(opt) = api.fetch_concurrent_players(app_id).await
            {
                sync_state.cached_concurrent_players.insert(app_id, opt);
            }
        }
        if due {
            sync_state.counts_updated_at = Some(Instant::now());
        }
        for game in &mut dashboard.last_3_games {
            if let Some(Some(cnt)) = sync_state.cached_concurrent_players.get(&game.app_id) {
                game.concurrent_players = Some(*cnt);
            }
        }
    }

    // 2. Wishlist Deals (30-min TTL)
    let want_wishlist = cfg.show_wishlist_deals || (cfg.notify_enabled && cfg.notify_wishlist_sale);
    if want_wishlist {
        let expired = sync_state
            .cached_wishlist_deals
            .0
            .is_none_or(|t| t.elapsed() >= WISHLIST_TTL);
        if expired
            && let Ok(deals) = api
                .fetch_wishlist_deals(steam_id64, cfg.store_region.cc(), MAX_WISHLIST_DEALS)
                .await
        {
            sync_state
                .notified_deal_app_ids
                .retain(|id| deals.iter().any(|d| d.app_id == *id));
            sync_state
                .notified_deal_app_ids
                .shrink_to_fit();
            sync_state.cached_wishlist_deals = (Some(Instant::now()), deals);
        }
    }
    dashboard.wishlist_deals = sync_state.cached_wishlist_deals.1.clone();

    // 3. Game News & Patches (30-min TTL)
    if cfg.show_game_news {
        let expired = sync_state
            .cached_game_news
            .0
            .is_none_or(|t| t.elapsed() >= NEWS_TTL);
        if expired {
            let mut news_targets: Vec<(u32, String)> = dashboard
                .last_3_games
                .iter()
                .take(3)
                .map(|g| (g.app_id, g.name.clone()))
                .collect();
            for item in dashboard.quick_launch.iter().flatten() {
                if news_targets.len() >= 3 {
                    break;
                }
                if !news_targets.iter().any(|(id, _)| *id == item.app_id) {
                    news_targets.push((item.app_id, item.name.clone()));
                }
            }
            let mut combined = Vec::new();
            for (app_id, name) in news_targets {
                if let Ok(items) = api.fetch_game_news(app_id, &name, 2).await {
                    combined.extend(items);
                }
            }
            combined.sort_by_key(|a| std::cmp::Reverse(a.published_at_utc));
            combined.truncate(MAX_NEWS_ITEMS);
            sync_state.cached_game_news = (Some(Instant::now()), combined);
        }
    }
    dashboard.game_news = sync_state.cached_game_news.1.clone();

    // 4. Rare & Latest Achievements Showcase + Perfect Games counter (45-min TTL)
    if cfg.show_rare_achievements {
        let expired = sync_state
            .cached_achievement_showcase
            .0
            .is_none_or(|t| t.elapsed() >= ACH_SHOWCASE_TTL);
        if expired {
            let mut showcase = AchievementShowcase::default();
            for game in &mut dashboard.last_3_games {
                if let Ok((progress, picks)) = api
                    .fetch_achievement_picks(
                        api_key,
                        steam_id64,
                        game.app_id,
                        &game.name,
                        cfg.language,
                    )
                    .await
                {
                    if matches!(progress, AchievementProgress::Available { .. }) {
                        sync_state
                            .cached_achievements
                            .insert(game.app_id, progress.clone());
                        game.achievements = progress;
                    }
                    for pick in picks.highlights {
                        showcase.consider(pick);
                    }
                }
            }
            let mut perfect_ids = HashSet::new();
            for g in &dashboard.last_3_games {
                if let AchievementProgress::Available { unlocked, total } = g.achievements
                    && total > 0
                    && unlocked >= total
                {
                    perfect_ids.insert(g.app_id);
                }
            }
            for (&app_id, prog) in &sync_state.cached_achievements {
                if let AchievementProgress::Available { unlocked, total } = prog
                    && *total > 0
                    && *unlocked >= *total
                {
                    perfect_ids.insert(app_id);
                }
            }
            showcase.perfect_games_count = perfect_ids.len() as u32;
            sync_state.cached_achievement_showcase = (Some(Instant::now()), showcase);
        }
    }
    dashboard.achievement_showcase = sync_state.cached_achievement_showcase.1.clone();
}

fn apply_local_running_fallback(
    dashboard: &mut DashboardData,
    local: &LocalSteamState,
    owned_games: &[OwnedGame],
) {
    if dashboard.profile.current_game_id.is_some() {
        return;
    }
    let Some(running_id) = local.running_app_id else {
        return;
    };
    let name = local
        .installed_games
        .get(&running_id)
        .map(|g| g.name.clone())
        .or_else(|| {
            owned_games
                .iter()
                .find(|g| g.app_id == running_id)
                .map(|g| g.name.clone())
        })
        .unwrap_or_else(|| format!("App {running_id}"));
    dashboard.profile.current_game_id = Some(running_id);
    dashboard.profile.current_game_name = Some(name);
}

fn sync_now_playing(
    dashboard: &mut DashboardData,
    session: Option<&LiveSession>,
    cached_concurrent: &HashMap<u32, Option<u32>>,
) {
    let Some(sess) = session else {
        dashboard.now_playing = None;
        return;
    };
    let concurrent_players = dashboard
        .last_3_games
        .iter()
        .find(|g| g.app_id == sess.app_id)
        .and_then(|g| g.concurrent_players)
        .or_else(|| cached_concurrent.get(&sess.app_id).copied().flatten());
    dashboard.now_playing = Some(NowPlayingSession {
        app_id: sess.app_id,
        game_name: sess.game_name.clone(),
        started_at_utc: sess.started_at_utc,
        concurrent_players,
    });
}

/// Emits Windows Toast notifications on friend presence transitions and newly spotted
/// Wishlist discounts strictly AFTER the initial baseline sync (never emits break reminders).
fn emit_desktop_notifications(
    cfg: &AppConfig,
    dashboard: &DashboardData,
    sync_state: &mut WorkerSyncState,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
) {
    let text = UiText::for_lang(cfg.language);
    for deal in &dashboard.wishlist_deals {
        let is_new = sync_state.notified_deal_app_ids.insert(deal.app_id);
        if sync_state.baseline_notifications_ready
            && cfg.notify_enabled
            && cfg.notify_wishlist_sale
            && is_new
        {
            emit(
                event_tx,
                repaint_cb,
                WorkerToUiEvent::Notification(DesktopNotification {
                    title: format!(
                        "{} (-{}%)",
                        text.notif_wishlist_deal_title, deal.discount_percent
                    ),
                    body: format!("{} — {}", deal.name, deal.final_formatted),
                }),
            );
        }
    }

    sync_state.baseline_notifications_ready = true;
}

fn resolve_quick_launch_slots(
    cfg: &AppConfig,
    owned_games: &[OwnedGame],
    recent_games: &[RecentGame],
) -> Vec<Option<QuickLaunchItem>> {
    resolve_quick_launch_slots_filtered(cfg, owned_games, recent_games, None)
}

fn resolve_quick_launch_slots_filtered(
    cfg: &AppConfig,
    owned_games: &[OwnedGame],
    recent_games: &[RecentGame],
    installed_filter: Option<&HashMap<u32, crate::steam_local::InstalledGame>>,
) -> Vec<Option<QuickLaunchItem>> {
    let count = cfg.quick_launch_count.clamp(3, QUICK_LAUNCH_SLOT_COUNT);
    let all_empty = cfg
        .quick_launch_app_ids
        .iter()
        .take(count)
        .all(|slot| slot.is_none_or(|id| id == 0));

    let mut slots = Vec::with_capacity(count);
    if all_empty {
        let candidates = owned_games
            .iter()
            .filter(|g| installed_filter.is_none_or(|m| m.contains_key(&g.app_id)));
        for game in top_owned(candidates, count) {
            slots.push(Some(QuickLaunchItem::from(game)));
        }
        while slots.len() < count {
            slots.push(None);
        }
        return slots;
    }

    for slot in cfg.quick_launch_app_ids.iter().take(count) {
        match *slot {
            Some(app_id) if app_id > 0 => {
                if let Some(owned) = owned_games.iter().find(|g| g.app_id == app_id) {
                    slots.push(Some(QuickLaunchItem::from(owned)));
                } else if let Some(recent) = recent_games.iter().find(|g| g.app_id == app_id) {
                    slots.push(Some(QuickLaunchItem {
                        app_id: recent.app_id,
                        name: recent.name.clone(),
                        icon_hash: recent.icon_hash.clone(),
                        capsule_filename: recent.capsule_filename.clone(),
                    }));
                } else {
                    slots.push(Some(QuickLaunchItem {
                        app_id,
                        name: format!("App {app_id}"),
                        icon_hash: String::new(),
                        capsule_filename: None,
                    }));
                }
            }
            _ => slots.push(None),
        }
    }
    while slots.len() < count {
        slots.push(None);
    }
    slots
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use image::{ImageFormat, Rgba};

    use super::*;

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let mut img = RgbaImage::new(w, h);
        for (_, _, px) in img.enumerate_pixels_mut() {
            *px = Rgba([220, 120, 80, 255]);
        }
        let mut cursor = std::io::Cursor::new(Vec::new());
        img.write_to(&mut cursor, ImageFormat::Png).unwrap();
        cursor.into_inner()
    }

    #[test]
    fn enrich_daily_history_populates_day1_bars_from_steam_2w_totals() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let mut history = DailyHistorySummary::empty_ending(today);
        history.tracked_days_count = 1;

        let recent = vec![
            RecentGame {
                app_id: 1,
                name: "Liftoff".to_owned(),
                playtime_2weeks_mins: 312, // 5.2h
                playtime_forever_mins: 1_000,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::NoneForGame,
                concurrent_players: None,
            },
            RecentGame {
                app_id: 2,
                name: "Cossacks 3".to_owned(),
                playtime_2weeks_mins: 126, // 2.1h
                playtime_forever_mins: 500,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::NoneForGame,
                concurrent_players: None,
            },
            RecentGame {
                app_id: 3,
                name: "Forza Horizon 6".to_owned(),
                playtime_2weeks_mins: 48, // 0.8h
                playtime_forever_mins: 200,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::NoneForGame,
                concurrent_players: None,
            },
        ];

        enrich_daily_history_from_steam(&mut history, &recent, &[], 0);

        let sum: u32 = history.days.iter().map(|d| d.minutes).sum();
        assert_eq!(sum, 486);
        assert!(history.days.iter().any(|d| d.is_estimated && d.minutes > 0));
    }

    #[test]
    fn enrich_daily_history_respects_existing_exact_local_tracking() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let mut history = DailyHistorySummary::empty_ending(today);
        history.tracked_days_count = 2;
        history.days[13].minutes = 120;
        history.days[13].top_games = vec![("Liftoff".to_owned(), 120)];
        history.days[13].is_estimated = false;

        let recent = vec![RecentGame {
            app_id: 1,
            name: "Liftoff".to_owned(),
            playtime_2weeks_mins: 120,
            playtime_forever_mins: 1_000,
            icon_hash: String::new(),
            capsule_filename: None,
            achievements: AchievementProgress::NoneForGame,
            concurrent_players: None,
        }];

        enrich_daily_history_from_steam(&mut history, &recent, &[], 0);
        let sum: u32 = history.days.iter().map(|d| d.minutes).sum();
        assert_eq!(sum, 120);
        assert!(!history.days[13].is_estimated);
    }

    #[test]
    fn rounded_banner_and_cover_produce_transparent_aa_corners() {
        let png = sample_png(616, 353);
        let (bw, bh, banner) = decode_rounded_banner(&png, 168, 96, 18.0).unwrap();
        assert_eq!((bw, bh), (168, 96));
        assert_eq!(banner[3], 0); // top-left corner transparent
        assert_eq!(banner[((bh / 2) * bw + bw / 2) * 4 + 3], 255); // center opaque

        let (cw, ch, cover) = decode_rounded_square_cover(&png, 96, 20.0).unwrap();
        assert_eq!((cw, ch), (96, 96));
        assert_eq!(cover[3], 0);
        assert_eq!(cover[((ch / 2) * cw + cw / 2) * 4 + 3], 255);
    }

    #[test]
    fn visible_slots_match_full_library_sort() {
        let games: Vec<_> = (1..=10_000)
            .rev()
            .map(|app_id| OwnedGame {
                app_id,
                name: String::new(),
                icon_hash: String::new(),
                playtime_forever_mins: app_id % 47,
                rtime_last_played: u64::from(app_id % 11),
                playtime_2weeks_mins: 0,
                capsule_filename: None,
                playtime_disconnected_mins: 0,
            })
            .collect();
        let mut sorted: Vec<_> = games.iter().collect();
        sorted.sort_by(|a, b| {
            b.playtime_forever_mins
                .cmp(&a.playtime_forever_mins)
                .then_with(|| b.rtime_last_played.cmp(&a.rtime_last_played))
                .then_with(|| a.app_id.cmp(&b.app_id))
        });
        for limit in [0, 1, 3, 9] {
            assert_eq!(top_owned(games.iter(), limit), sorted[..limit]);
        }
    }

    #[test]
    fn select_displayed_games_and_owned_summaries_respect_config() {
        let owned = vec![
            OwnedGame {
                app_id: 10,
                name: "Beta".to_owned(),
                playtime_forever_mins: 500,
                playtime_2weeks_mins: 60,
                rtime_last_played: 100,
                icon_hash: String::new(),
                capsule_filename: None,
                playtime_disconnected_mins: 0,
            },
            OwnedGame {
                app_id: 20,
                name: "Alpha".to_owned(),
                playtime_forever_mins: 1_200,
                playtime_2weeks_mins: 0,
                rtime_last_played: 50,
                icon_hash: String::new(),
                capsule_filename: None,
                playtime_disconnected_mins: 0,
            },
            OwnedGame {
                app_id: 30,
                name: "Gamma".to_owned(),
                playtime_forever_mins: 1_200,
                playtime_2weeks_mins: 120,
                rtime_last_played: 200,
                icon_hash: String::new(),
                capsule_filename: None,
                playtime_disconnected_mins: 0,
            },
            OwnedGame {
                app_id: 40,
                name: "Delta".to_owned(),
                playtime_forever_mins: 300,
                playtime_2weeks_mins: 30,
                rtime_last_played: 300,
                icon_hash: String::new(),
                capsule_filename: None,
                playtime_disconnected_mins: 0,
            },
        ];

        let (count, total_mins, summaries) = build_owned_game_summaries(&owned);
        assert_eq!(count, 4);
        assert_eq!(total_mins, 3_200);
        // Sorted by playtime desc, then name asc ("Alpha" before "Gamma" at 1200 mins).
        let summary_ids: Vec<u32> = summaries.iter().map(|s| s.app_id).collect();
        assert_eq!(summary_ids, vec![20, 30, 10, 40]);

        let recent: Vec<RecentGame> = owned.iter().map(owned_game_to_recent).collect();

        let most_played_cfg = AppConfig {
            games_display_source: GamesDisplaySource::MostPlayed,
            games_count: 4,
            ..AppConfig::default()
        };
        let most_played = select_displayed_games(&most_played_cfg, &recent, &owned);
        let mp_ids: Vec<u32> = most_played.iter().map(|g| g.app_id).collect();
        // Gamma has higher rtime_last_played than Alpha at 1200 mins.
        assert_eq!(mp_ids, vec![30, 20, 10, 40]);

        let pinned_cfg = AppConfig {
            games_display_source: GamesDisplaySource::Pinned,
            games_count: 3,
            pinned_game_app_ids: vec![Some(40), None, Some(20), Some(999), Some(10)],
            ..AppConfig::default()
        };
        let pinned = select_displayed_games(&pinned_cfg, &recent, &owned);
        let pinned_ids: Vec<u32> = pinned.iter().map(|g| g.app_id).collect();
        assert_eq!(pinned_ids, vec![40, 20, 999]);
        assert_eq!(pinned[2].name, "App 999");
    }
}
