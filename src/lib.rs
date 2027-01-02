//! RustGameLauncher core library.
//!
//! Provides domain models, TOML configuration persistence, validated `steam://` deep links,
//! bundled SQLite caching and playtime delta tracking, and decoupled module interfaces for
//! the Steam Web API client, background worker, Bento UI, tray, and Windows platform layer.

pub mod api;
pub mod app;
pub mod config;
pub mod db;
pub mod epic;
pub mod epic_presence;
pub mod giveaways;
pub mod i18n;
pub mod models;
pub mod platform;
pub mod steam_links;
pub mod steam_local;
pub mod sw2d;
pub mod tray;
pub mod ui;
pub mod worker;

/// Application display name.
pub const APP_NAME: &str = "RustGameLauncher";

/// Semantic crate version from `Cargo.toml`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use config::{
    AccentTheme, AppConfig, ConfigError, DashboardSection, FriendClickAction, Language, LayoutMode,
    MAX_DOCK_WIDTH, MIN_DOCK_WIDTH, MIN_MONITOR_HEIGHT_PERCENT, MonitorAnchor, QuickPeekHotkey,
    StoreCurrencyRegion, WindowPinMode, compute_window_height, compute_window_size,
    compute_window_size_for_monitor, default_data_dir, load_config, redact_secret,
    resolve_target_monitor, save_config_atomic, validate_app_id, validate_steam_id64,
};
pub use db::{DbError, PulseDb};
pub use models::{
    AchievementHighlight, AchievementProgress, AchievementShowcase, BannerAction, BannerSeverity,
    ConnectionStatus, DailyHistorySummary, DailyPlaytimePoint, DashboardData, DesktopNotification,
    FriendSummary, FriendsListState, GameNewsItem, MonitorInfo, NowPlayingSession, OwnedGame,
    PersonaState, PlayerProfile, PlaytimeAnalytics, PlaytimeLegendEntry, QuickLaunchItem,
    RecentGame, SnapshotInput, SteamLevelXp, UiBanner, WishlistDeal,
};
pub use steam_links::{
    LinkError, LinkOpener, MockLinkOpener, OsLinkOpener, SteamLink, validate_https_url,
    validate_steam_uri,
};
