//! Persistent TOML configuration, Steam identifier validation, and secret redaction.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Application directory name under `%APPDATA%` (Windows) or XDG data dir (Linux).
pub const APP_DIR_NAME: &str = "steam-pulse";
/// Configuration file name inside [`default_data_dir`].
pub const CONFIG_FILE_NAME: &str = "config.toml";
/// Quick Launch storage capacity, including temporarily hidden slots.
pub const QUICK_LAUNCH_SLOT_COUNT: usize = 12;
/// Maximum number of user-pinned games for the Pinned games display source.
pub const MAX_PINNED_GAMES: usize = 8;
/// Minimum number of game cards displayed in the Games block.
pub const MIN_GAMES_COUNT: u8 = 3;
/// Maximum number of game cards displayed in the Games block.
pub const MAX_GAMES_COUNT: u8 = 8;
/// Minimum number of visible rows in the Friends Online block.
pub const MIN_FRIENDS_VISIBLE: u8 = 3;
/// Maximum number of visible rows in the Friends Online block.
pub const MAX_FRIENDS_VISIBLE: u8 = 12;
/// Minimum logical window height in points.
pub const MIN_WINDOW_HEIGHT: f32 = 420.0;
/// Maximum logical window height in points (supports portrait/4K full-height widgets).
pub const MAX_WINDOW_HEIGHT: f32 = 3200.0;
/// Minimum logical width of the horizontal Dock / Strip layout mode.
pub const MIN_DOCK_WIDTH: f32 = 680.0;
/// Maximum logical width of the horizontal Dock / Strip layout mode.
pub const MAX_DOCK_WIDTH: f32 = 3840.0;
/// Minimum allowed monitor fill percentage when `WidgetHeightMode::FitMonitor` is active.
pub const MIN_MONITOR_HEIGHT_PERCENT: u8 = 50;
/// Default monitor fill percentage when `WidgetHeightMode::FitMonitor` is active.
pub const DEFAULT_MONITOR_HEIGHT_PERCENT: u8 = 100;
/// Minimum logical window height while the Settings modal is open.
pub const SETTINGS_MIN_WINDOW_HEIGHT: f32 = 680.0;
/// Default background full-sync interval in minutes.
pub const DEFAULT_REFRESH_INTERVAL_MINS: u32 = 15;
/// Minimum allowed background full-sync interval in minutes.
pub const MIN_REFRESH_INTERVAL_MINS: u32 = 5;
/// Maximum allowed background full-sync interval in minutes.
pub const MAX_REFRESH_INTERVAL_MINS: u32 = 120;
/// Default real-time live status/friends/recent-games polling interval in seconds.
pub const DEFAULT_LIVE_REFRESH_SECS: u32 = 20;
/// Minimum allowed real-time live polling interval in seconds.
pub const MIN_LIVE_REFRESH_SECS: u32 = 10;
/// Maximum allowed real-time live polling interval in seconds.
pub const MAX_LIVE_REFRESH_SECS: u32 = 300;
/// Current persisted config schema version (`2` upgrades legacy `90%` default scale to `100%`).
pub const CURRENT_CONFIG_VERSION: u8 = 2;
/// Exact digit count of a valid 64-bit SteamID string.
pub const STEAM_ID64_LEN: usize = 17;
/// Lowest valid Individual Desktop SteamID64: `(1 << 56) | (1 << 52) | (1 << 32) | 0`.
pub const STEAM_ID64_MIN: u64 = 76_561_197_960_265_728;
/// Highest valid Individual Desktop SteamID64: `(1 << 56) | (1 << 52) | (1 << 32) | u32::MAX`.
pub const STEAM_ID64_MAX: u64 = 76_561_202_255_233_023;
/// Placeholder inserted when redacting secrets from logs and error messages.
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

/// UI display language (`Ukrainian` by default).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    #[default]
    Ukrainian,
    English,
}

/// Action triggered on left-clicking a friend in the Friends Online card.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FriendClickAction {
    #[default]
    Chat,
    Profile,
}

/// Z-order pinning mode for the frameless desktop widget window.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowPinMode {
    #[default]
    Normal,
    AlwaysOnTop,
    PinToDesktop,
}

impl WindowPinMode {
    /// Cycles through `Normal -> AlwaysOnTop -> PinToDesktop -> Normal`.
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Normal => Self::AlwaysOnTop,
            Self::AlwaysOnTop => Self::PinToDesktop,
            Self::PinToDesktop => Self::Normal,
        }
    }
}

/// Visual presentation style for the desktop widget window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetStyle {
    #[default]
    AppleFloating,
    FrostedPanel,
}

/// Window height preset controlling how much vertical space the dashboard uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetHeightMode {
    Compact,
    #[default]
    Standard,
    Tall,
    FitMonitor,
    Custom,
}

/// Which unlocked achievements appear in the two showcase slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementMode {
    #[default]
    Mixed,
    Latest,
    Rarest,
    Popular,
}

/// Source used to populate the primary Games section on the dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamesDisplaySource {
    #[default]
    Recent,
    MostPlayed,
    Pinned,
}

/// Logical width of the horizontal Dock / Strip layout mode.
pub const DOCK_WINDOW_WIDTH: f32 = 960.0;
/// Logical height of the horizontal Dock / Strip layout mode.
pub const DOCK_WINDOW_HEIGHT: f32 = 112.0;
/// Default edge margin in pixels when snapping to a monitor corner or edge.
pub const DEFAULT_ANCHOR_MARGIN_PX: u16 = 20;
/// Maximum allowed edge margin in pixels for monitor anchor snapping.
pub const MAX_ANCHOR_MARGIN_PX: u16 = 96;

/// Accent color theme palette for rings, bars, active pills, and logo glow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentTheme {
    #[default]
    Coral,
    OceanBlue,
    Emerald,
    Amethyst,
    Monochrome,
    WindowsAuto,
}

/// Overall widget layout geometry (`VerticalBento` card stack vs `HorizontalDock` strip).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    #[default]
    VerticalBento,
    HorizontalDock,
}

/// Reorderable vertical dashboard section identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DashboardSection {
    NowPlaying,
    StatsStrip,
    Downloads,
    Games,
    FriendsAndQuickLaunch,
    Playtime,
    WishlistDeals,
    GameNews,
    RareAchievements,
    Screenshots,
}

impl DashboardSection {
    /// Returns the canonical default display order of all dashboard sections.
    #[must_use]
    pub fn default_order() -> Vec<Self> {
        vec![
            Self::NowPlaying,
            Self::StatsStrip,
            Self::Downloads,
            Self::Games,
            Self::FriendsAndQuickLaunch,
            Self::Playtime,
            Self::WishlistDeals,
            Self::GameNews,
            Self::RareAchievements,
            Self::Screenshots,
        ]
    }
}

/// Monitor work-area anchor position for snapping the desktop widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorAnchor {
    #[default]
    Free,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    TopCenter,
    BottomCenter,
}

/// Global OS hotkey used to toggle Quick Peek over other windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickPeekHotkey {
    #[default]
    AltShiftS,
    CtrlShiftS,
    AltBacktick,
    Disabled,
}

/// Steam Store pricing region/currency code for Wishlist deals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreCurrencyRegion {
    #[default]
    Ua,
    Us,
    Eu,
}

impl StoreCurrencyRegion {
    /// Returns the two-letter Steam Store `cc` country code parameter.
    #[must_use]
    pub const fn cc(self) -> &'static str {
        match self {
            Self::Ua => "ua",
            Self::Us => "us",
            Self::Eu => "de",
        }
    }
}

/// Errors returned by configuration validation and TOML persistence operations.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("invalid SteamID64 '{input}': {reason}")]
    InvalidSteamId64 { input: String, reason: &'static str },

    #[error("invalid Steam AppID {0}: AppID must be a positive integer (> 0)")]
    InvalidAppId(u32),

    #[error("config I/O error for '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("failed to parse config TOML at '{path}': {message}")]
    Parse { path: PathBuf, message: String },

    #[error("failed to serialize config TOML: {message}")]
    Serialize { message: String },
}

/// Default desktop widget scale percentage (`100%` for crisp 1:1 native DPI rendering).
pub const DEFAULT_WIDGET_SCALE_PERCENT: u16 = 100;
/// Minimum allowed desktop widget scale percentage.
pub const MIN_WIDGET_SCALE_PERCENT: u16 = 75;
/// Maximum allowed desktop widget scale percentage.
pub const MAX_WIDGET_SCALE_PERCENT: u16 = 125;
/// Default Liquid Glass transparency percentage (`0` = opaque dark glass, `100` = crystal clear).
pub const DEFAULT_GLASS_TRANSPARENCY_PERCENT: u8 = 65;

const fn default_true() -> bool {
    true
}

const fn default_anchor_margin_px() -> u16 {
    DEFAULT_ANCHOR_MARGIN_PX
}

const fn default_games_count() -> u8 {
    MIN_GAMES_COUNT
}

const fn default_friends_max_visible() -> u8 {
    5
}

const fn default_monitor_height_percent() -> u8 {
    DEFAULT_MONITOR_HEIGHT_PERCENT
}

fn default_pinned_game_app_ids() -> Vec<Option<u32>> {
    vec![None; MAX_PINNED_GAMES]
}

/// Persistent user settings stored at `%APPDATA%\steam-pulse\config.toml`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub auto_update: bool,
    pub steam_api_key: String,
    pub steam_id64: String,
    #[serde(with = "quick_launch_serde")]
    pub quick_launch_app_ids: Vec<Option<u32>>,
    pub quick_launch_count: usize,
    pub epic_pinned: Vec<String>,
    pub refresh_interval_mins: u32,
    /// Real-time live polling interval in seconds (`10..=300`, default `20`).
    pub live_refresh_secs: u32,
    /// UI language (`Ukrainian` default, switchable to `English`).
    pub language: Language,
    pub friend_click_action: FriendClickAction,
    pub window_pin_mode: WindowPinMode,
    /// Visual presentation style (`AppleFloating` frameless Bento tiles vs unified `FrostedPanel`).
    #[serde(default)]
    pub widget_style: WidgetStyle,
    /// Window height preset (`Compact`, `Standard`, `Tall`, `FitMonitor`, or `Custom`).
    #[serde(default)]
    pub widget_height_mode: WidgetHeightMode,
    /// Source for the Games block (`Recent`, `MostPlayed`, or `Pinned`).
    #[serde(default)]
    pub games_display_source: GamesDisplaySource,
    /// Number of game cards displayed (`3..=8`, default `3`).
    #[serde(default = "default_games_count")]
    pub games_count: u8,
    /// Up to 8 user-pinned game AppIDs when `games_display_source == Pinned`.
    #[serde(default = "default_pinned_game_app_ids", with = "quick_launch_serde")]
    pub pinned_game_app_ids: Vec<Option<u32>>,
    /// Whether the Steam Summary Stats Strip is visible.
    #[serde(default = "default_true")]
    pub show_stats_strip: bool,
    /// Whether the Games block is visible.
    #[serde(default = "default_true")]
    pub show_games_block: bool,
    /// Whether the Friends Online block is visible.
    #[serde(default = "default_true")]
    pub show_friends_block: bool,
    /// Whether the Quick Launch block is visible.
    #[serde(default = "default_true")]
    pub show_quick_launch_block: bool,
    /// Whether the Playtime 2 Weeks chart is visible.
    #[serde(default = "default_true")]
    pub show_playtime_chart: bool,
    /// Whether per-game playtime is shown on game cards.
    #[serde(default = "default_true")]
    pub show_game_playtime: bool,
    /// Whether achievement rings/counts are shown on game cards.
    #[serde(default = "default_true")]
    pub show_achievements: bool,
    /// Whether Steam Level is shown in the header.
    #[serde(default = "default_true")]
    pub show_steam_level: bool,
    /// Maximum visible online friends (`3..=12`, default `5`).
    #[serde(default = "default_friends_max_visible")]
    pub friends_max_visible: u8,
    /// When `true`, filters the Friends Online list to friends currently in a game.
    #[serde(default)]
    pub friends_in_game_only: bool,
    pub enable_vibrancy: bool,
    /// Liquid Glass transparency percentage (`0..=100`, default `65`).
    pub glass_transparency_percent: u8,
    pub start_with_windows: bool,
    pub minimize_to_tray_on_close: bool,
    /// Last dragged desktop position `[x, y]` in screen coordinates.
    pub window_pos: Option<[i32; 2]>,
    /// Desktop widget scale percentage (`75..=125`, default `100`).
    pub widget_scale_percent: u16,
    /// Whether the widget shows a button on the Windows taskbar (default `false`).
    pub show_in_taskbar: bool,
    /// Config schema version (`0` when absent in v1 configs so migrations run once).
    #[serde(default)]
    pub config_version: u8,
    /// Accent color theme palette.
    #[serde(default)]
    pub accent_theme: AccentTheme,
    /// Overall widget layout geometry (`VerticalBento` vs `HorizontalDock`).
    #[serde(default)]
    pub layout_mode: LayoutMode,
    /// Ordered list of vertical dashboard sections.
    #[serde(default = "DashboardSection::default_order")]
    pub section_order: Vec<DashboardSection>,
    /// Target monitor index for anchor snapping (`None` = primary monitor).
    #[serde(default)]
    pub monitor_index: Option<usize>,
    /// Edge/corner anchor on the selected monitor (`Free` disables snapping).
    #[serde(default)]
    pub monitor_anchor: MonitorAnchor,
    /// Pixel margin from monitor work-area edges when anchored (`0..=96`, default `20`).
    #[serde(default = "default_anchor_margin_px")]
    pub anchor_margin_px: u16,
    /// Global hotkey toggling Quick Peek over other windows.
    #[serde(default)]
    pub quick_peek_hotkey: QuickPeekHotkey,
    /// Steam Store pricing region/currency code for Wishlist deals.
    #[serde(default)]
    pub store_region: StoreCurrencyRegion,
    /// Optional manual override for the local Steam installation path.
    #[serde(default)]
    pub steam_install_path_override: String,
    /// Filter auto-populated Quick Launch slots to locally installed games only.
    #[serde(default)]
    pub quick_launch_installed_only: bool,
    /// Optional local Epic Games library. Empty entries leave the Steam slot unchanged.
    pub epic_enabled: bool,
    /// Opt in separately to the Friends panel exposed by the local Epic launcher.
    pub epic_friends: bool,
    pub epic_auto_connect: bool,
    pub epic_slots: Vec<String>,
    /// Show dynamic Now Playing Live Activity capsule when a game is running.
    #[serde(default = "default_true")]
    pub show_now_playing_banner: bool,
    /// Show active Steam downloads/updates card when downloads are running.
    #[serde(default = "default_true")]
    pub show_downloads_card: bool,
    /// Show live global concurrent player counts on game cards & Now Playing banner.
    #[serde(default = "default_true")]
    pub show_concurrent_players: bool,
    /// Show Steam Level XP progress ring around profile avatar.
    #[serde(default = "default_true")]
    pub show_xp_ring: bool,
    /// Show gaming streak badge, week delta, and 28-day heatmap toggle in Playtime card.
    #[serde(default = "default_true")]
    pub show_streak_and_heatmap: bool,
    /// Show Wishlist Deals Bento card.
    #[serde(default)]
    pub show_wishlist_deals: bool,
    /// Show Game News & Patches Bento card.
    #[serde(default)]
    pub show_game_news: bool,
    /// Show Rare & Latest Achievements Showcase Bento card.
    #[serde(default)]
    pub show_rare_achievements: bool,
    #[serde(default)]
    pub achievement_mode: AchievementMode,
    /// Show Recent Steam Screenshots strip Bento card.
    #[serde(default)]
    pub show_screenshots_strip: bool,
    /// Master switch for Windows 11 native Toast notifications.
    #[serde(default = "default_true")]
    pub notify_enabled: bool,
    /// Notify when a friend comes online.
    #[serde(default = "default_true")]
    pub notify_friend_online: bool,
    /// Notify when a friend starts playing a game.
    #[serde(default = "default_true")]
    pub notify_friend_in_game: bool,
    /// Notify when a Wishlist game goes on sale.
    #[serde(default = "default_true")]
    pub notify_wishlist_sale: bool,
    /// Restrict friend notifications to favorited friends only.
    #[serde(default)]
    pub notify_favorites_only: bool,
    /// SteamID64 list of favorited friends (starred + prioritized for notifications).
    #[serde(default)]
    pub favorite_friend_ids: Vec<u64>,
    /// User-chosen vertical height in logical pixels when `widget_height_mode == Custom`.
    #[serde(default)]
    pub custom_window_height: Option<u16>,
    /// User-chosen horizontal dock width in logical pixels when `widget_height_mode == Custom`.
    #[serde(default)]
    pub custom_dock_width: Option<u16>,
    /// Fraction of monitor usable height/width filled in `FitMonitor` mode (`50..=100`).
    #[serde(default = "default_monitor_height_percent")]
    pub monitor_height_percent: u8,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auto_update: true,
            steam_api_key: String::new(),
            steam_id64: String::new(),
            quick_launch_app_ids: vec![None; QUICK_LAUNCH_SLOT_COUNT],
            quick_launch_count: 9,
            epic_pinned: vec![String::new(); MAX_PINNED_GAMES],
            refresh_interval_mins: DEFAULT_REFRESH_INTERVAL_MINS,
            live_refresh_secs: DEFAULT_LIVE_REFRESH_SECS,
            language: Language::Ukrainian,
            friend_click_action: FriendClickAction::Chat,
            window_pin_mode: WindowPinMode::Normal,
            widget_style: WidgetStyle::AppleFloating,
            widget_height_mode: WidgetHeightMode::Standard,
            games_display_source: GamesDisplaySource::Recent,
            games_count: default_games_count(),
            pinned_game_app_ids: default_pinned_game_app_ids(),
            show_stats_strip: true,
            show_games_block: true,
            show_friends_block: true,
            show_quick_launch_block: true,
            show_playtime_chart: true,
            show_game_playtime: true,
            show_achievements: true,
            show_steam_level: true,
            friends_max_visible: default_friends_max_visible(),
            friends_in_game_only: false,
            enable_vibrancy: true,
            glass_transparency_percent: DEFAULT_GLASS_TRANSPARENCY_PERCENT,
            start_with_windows: false,
            minimize_to_tray_on_close: true,
            window_pos: None,
            widget_scale_percent: DEFAULT_WIDGET_SCALE_PERCENT,
            show_in_taskbar: false,
            config_version: CURRENT_CONFIG_VERSION,
            accent_theme: AccentTheme::Coral,
            layout_mode: LayoutMode::VerticalBento,
            section_order: DashboardSection::default_order(),
            monitor_index: None,
            monitor_anchor: MonitorAnchor::Free,
            anchor_margin_px: DEFAULT_ANCHOR_MARGIN_PX,
            quick_peek_hotkey: QuickPeekHotkey::AltShiftS,
            store_region: StoreCurrencyRegion::Ua,
            steam_install_path_override: String::new(),
            quick_launch_installed_only: false,
            epic_enabled: false,
            epic_friends: false,
            epic_auto_connect: false,
            epic_slots: vec![String::new(); QUICK_LAUNCH_SLOT_COUNT],
            show_now_playing_banner: true,
            show_downloads_card: true,
            show_concurrent_players: true,
            show_xp_ring: true,
            show_streak_and_heatmap: true,
            show_wishlist_deals: false,
            show_game_news: false,
            show_rare_achievements: false,
            achievement_mode: AchievementMode::default(),
            show_screenshots_strip: false,
            notify_enabled: true,
            notify_friend_online: true,
            notify_friend_in_game: true,
            notify_wishlist_sale: true,
            notify_favorites_only: false,
            favorite_friend_ids: Vec::new(),
            custom_window_height: None,
            custom_dock_width: None,
            monitor_height_percent: DEFAULT_MONITOR_HEIGHT_PERCENT,
        }
    }
}

/// Custom `Debug` ensures logging or test assertion output NEVER prints `steam_api_key`.
impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_key = if self.steam_api_key.is_empty() {
            ""
        } else {
            REDACTED_PLACEHOLDER
        };
        f.debug_struct("AppConfig")
            .field("steam_api_key", &masked_key)
            .field("steam_id64", &self.steam_id64)
            .field("quick_launch_app_ids", &self.quick_launch_app_ids)
            .field("refresh_interval_mins", &self.refresh_interval_mins)
            .field("live_refresh_secs", &self.live_refresh_secs)
            .field("language", &self.language)
            .field("friend_click_action", &self.friend_click_action)
            .field("window_pin_mode", &self.window_pin_mode)
            .field("widget_style", &self.widget_style)
            .field("widget_height_mode", &self.widget_height_mode)
            .field("games_display_source", &self.games_display_source)
            .field("games_count", &self.games_count)
            .field("pinned_game_app_ids", &self.pinned_game_app_ids)
            .field("show_stats_strip", &self.show_stats_strip)
            .field("show_games_block", &self.show_games_block)
            .field("show_friends_block", &self.show_friends_block)
            .field("show_quick_launch_block", &self.show_quick_launch_block)
            .field("show_playtime_chart", &self.show_playtime_chart)
            .field("show_game_playtime", &self.show_game_playtime)
            .field("show_achievements", &self.show_achievements)
            .field("show_steam_level", &self.show_steam_level)
            .field("friends_max_visible", &self.friends_max_visible)
            .field("friends_in_game_only", &self.friends_in_game_only)
            .field("enable_vibrancy", &self.enable_vibrancy)
            .field(
                "glass_transparency_percent",
                &self.glass_transparency_percent,
            )
            .field("start_with_windows", &self.start_with_windows)
            .field("minimize_to_tray_on_close", &self.minimize_to_tray_on_close)
            .field("window_pos", &self.window_pos)
            .field("widget_scale_percent", &self.widget_scale_percent)
            .field("show_in_taskbar", &self.show_in_taskbar)
            .field("config_version", &self.config_version)
            .field("accent_theme", &self.accent_theme)
            .field("layout_mode", &self.layout_mode)
            .field("section_order", &self.section_order)
            .field("monitor_index", &self.monitor_index)
            .field("monitor_anchor", &self.monitor_anchor)
            .field("anchor_margin_px", &self.anchor_margin_px)
            .field("quick_peek_hotkey", &self.quick_peek_hotkey)
            .field("store_region", &self.store_region)
            .field(
                "steam_install_path_override",
                &self.steam_install_path_override,
            )
            .field(
                "quick_launch_installed_only",
                &self.quick_launch_installed_only,
            )
            .field("epic_friends", &self.epic_friends)
            .field("epic_enabled", &self.epic_enabled)
            .field("epic_slots", &self.epic_slots)
            .field("show_now_playing_banner", &self.show_now_playing_banner)
            .field("show_downloads_card", &self.show_downloads_card)
            .field("show_concurrent_players", &self.show_concurrent_players)
            .field("show_xp_ring", &self.show_xp_ring)
            .field("show_streak_and_heatmap", &self.show_streak_and_heatmap)
            .field("show_wishlist_deals", &self.show_wishlist_deals)
            .field("show_game_news", &self.show_game_news)
            .field("achievement_mode", &self.achievement_mode)
            .field("show_rare_achievements", &self.show_rare_achievements)
            .field("show_screenshots_strip", &self.show_screenshots_strip)
            .field("notify_enabled", &self.notify_enabled)
            .field("notify_friend_online", &self.notify_friend_online)
            .field("notify_friend_in_game", &self.notify_friend_in_game)
            .field("notify_wishlist_sale", &self.notify_wishlist_sale)
            .field("notify_favorites_only", &self.notify_favorites_only)
            .field("favorite_friend_ids", &self.favorite_friend_ids)
            .field("custom_window_height", &self.custom_window_height)
            .field("custom_dock_width", &self.custom_dock_width)
            .field("monitor_height_percent", &self.monitor_height_percent)
            .finish()
    }
}

impl AppConfig {
    pub fn paired_feeds(&self) -> bool {
        use DashboardSection::{GameNews, WishlistDeals};
        self.show_game_news
            && self.show_wishlist_deals
            && self
                .section_order
                .windows(2)
                .any(|pair| matches!(pair, [GameNews, WishlistDeals] | [WishlistDeals, GameNews]))
    }

    pub fn friends_visible(&self) -> bool {
        self.show_friends_block || self.epic_friends
    }

    /// Enforces structural invariants in place:
    /// - Converts any `Some(0)` Quick Launch or pinned game slot into `None` (`0` is never a valid AppID).
    /// - Truncates or pads `quick_launch_app_ids` with `None` to the slot capacity.
    /// - Truncates or pads `pinned_game_app_ids` with `None` to exact length `8`.
    /// - Clamps `games_count` into `3..=8` and `friends_max_visible` into `3..=12`.
    /// - Clamps `refresh_interval_mins` into `5..=120`.
    /// - Clamps `live_refresh_secs` into `10..=300`.
    /// - Clamps `widget_scale_percent` into `75..=125`.
    /// - Clamps `glass_transparency_percent` into `0..=100`.
    /// - Clamps `anchor_margin_px` into `0..=96`.
    /// - Clamps `custom_window_height` into `420..=3200`, `custom_dock_width` into `680..=3840`,
    ///   and `monitor_height_percent` into `50..=100`.
    /// - Deduplicates `section_order` and appends any missing sections in default order.
    /// - Deduplicates and filters invalid IDs out of `favorite_friend_ids`.
    pub fn normalize(&mut self) {
        self.quick_launch_count = self.quick_launch_count.clamp(3, QUICK_LAUNCH_SLOT_COUNT);
        self.epic_pinned.resize(MAX_PINNED_GAMES, String::new());
        self.epic_slots
            .resize(QUICK_LAUNCH_SLOT_COUNT, String::new());
        for slot in &mut self.quick_launch_app_ids {
            if *slot == Some(0) {
                *slot = None;
            }
        }
        self.quick_launch_app_ids.truncate(QUICK_LAUNCH_SLOT_COUNT);
        if self.quick_launch_app_ids.len() < QUICK_LAUNCH_SLOT_COUNT {
            self.quick_launch_app_ids
                .resize(QUICK_LAUNCH_SLOT_COUNT, None);
        }

        for slot in &mut self.pinned_game_app_ids {
            if *slot == Some(0) {
                *slot = None;
            }
        }
        self.pinned_game_app_ids.truncate(MAX_PINNED_GAMES);
        if self.pinned_game_app_ids.len() < MAX_PINNED_GAMES {
            self.pinned_game_app_ids.resize(MAX_PINNED_GAMES, None);
        }

        self.games_count = self.games_count.clamp(MIN_GAMES_COUNT, MAX_GAMES_COUNT);
        self.friends_max_visible = self
            .friends_max_visible
            .clamp(MIN_FRIENDS_VISIBLE, MAX_FRIENDS_VISIBLE);
        self.refresh_interval_mins = self
            .refresh_interval_mins
            .clamp(MIN_REFRESH_INTERVAL_MINS, MAX_REFRESH_INTERVAL_MINS);
        self.live_refresh_secs = self
            .live_refresh_secs
            .clamp(MIN_LIVE_REFRESH_SECS, MAX_LIVE_REFRESH_SECS);
        self.widget_scale_percent = self
            .widget_scale_percent
            .clamp(MIN_WIDGET_SCALE_PERCENT, MAX_WIDGET_SCALE_PERCENT);
        self.glass_transparency_percent = self.glass_transparency_percent.min(100);
        self.anchor_margin_px = self.anchor_margin_px.min(MAX_ANCHOR_MARGIN_PX);
        self.custom_window_height = self
            .custom_window_height
            .map(|h| h.clamp(MIN_WINDOW_HEIGHT as u16, MAX_WINDOW_HEIGHT as u16));
        self.custom_dock_width = self
            .custom_dock_width
            .map(|w| w.clamp(MIN_DOCK_WIDTH as u16, MAX_DOCK_WIDTH as u16));
        self.monitor_height_percent = self
            .monitor_height_percent
            .clamp(MIN_MONITOR_HEIGHT_PERCENT, 100);
        self.steam_install_path_override = self.steam_install_path_override.trim().to_owned();

        let mut deduped_sections = Vec::with_capacity(DashboardSection::default_order().len());
        for sec in &self.section_order {
            if !deduped_sections.contains(sec) {
                deduped_sections.push(*sec);
            }
        }
        for sec in DashboardSection::default_order() {
            if !deduped_sections.contains(&sec) {
                deduped_sections.push(sec);
            }
        }
        self.section_order = deduped_sections;

        let mut favs = Vec::with_capacity(self.favorite_friend_ids.len());
        for &sid in &self.favorite_friend_ids {
            if is_valid_steam_id64_u64(sid) && !favs.contains(&sid) {
                favs.push(sid);
            }
        }
        self.favorite_friend_ids = favs;
    }

    /// Returns a normalized clone without mutating `self`.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut copy = self.clone();
        copy.normalize();
        copy
    }

    /// Returns the clamped number of game cards to display (`3..=8`).
    #[must_use]
    pub fn effective_games_count(&self) -> usize {
        usize::from(self.games_count.clamp(MIN_GAMES_COUNT, MAX_GAMES_COUNT))
    }

    /// Returns the clamped number of visible friend rows (`3..=12`).
    #[must_use]
    pub fn effective_friends_visible(&self) -> usize {
        usize::from(
            self.friends_max_visible
                .clamp(MIN_FRIENDS_VISIBLE, MAX_FRIENDS_VISIBLE),
        )
    }

    /// Returns `true` when both a non-blank API key and a valid SteamID64 are present.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.steam_api_key.trim().is_empty() && validate_steam_id64(&self.steam_id64).is_ok()
    }

    /// Parses and validates `self.steam_id64`.
    pub fn parsed_steam_id64(&self) -> Result<u64, ConfigError> {
        validate_steam_id64(&self.steam_id64)
    }
}

/// Computes the unclamped logical vertical height of all enabled dashboard sections.
/// Used to decide whether to wrap the vertical Bento stack in a `ScrollArea`.
#[must_use]
pub fn compute_unclamped_vertical_height(
    cfg: &AppConfig,
    has_now_playing: bool,
    has_downloads: bool,
) -> f32 {
    let mut height = 104.0_f32;

    if has_now_playing && cfg.show_now_playing_banner {
        height += 50.0 + 10.0;
    }

    if cfg.show_stats_strip {
        height += 58.0;
    }

    if has_downloads && cfg.show_downloads_card {
        height += 64.0 + 10.0;
    }

    if cfg.show_games_block {
        let eff_games = cfg.games_count.clamp(MIN_GAMES_COUNT, MAX_GAMES_COUNT);
        height += 18.0
            + f32::from(eff_games) * 60.0
            + f32::from(eff_games.saturating_sub(1)) * 5.0
            + 12.0;
    }

    if cfg.friends_visible() || cfg.show_quick_launch_block {
        let friends_h = 46.0
            + f32::from(
                cfg.friends_max_visible
                    .clamp(MIN_FRIENDS_VISIBLE, MAX_FRIENDS_VISIBLE),
            ) * 26.5;
        let ql_h = 204.0_f32;
        let row_h = if cfg.friends_visible() && cfg.show_quick_launch_block {
            friends_h.max(ql_h)
        } else if cfg.friends_visible() {
            friends_h
        } else {
            ql_h
        };
        height += row_h + 14.0;
    }

    if cfg.show_playtime_chart {
        height += 172.0 + 14.0;
    }

    if cfg.show_wishlist_deals && !cfg.paired_feeds() {
        height += 120.0 + 12.0;
    }

    if cfg.show_game_news {
        height += 120.0 + 12.0;
    }

    if cfg.show_rare_achievements {
        height += 108.0 + 12.0;
    }

    if cfg.show_screenshots_strip {
        height += 104.0 + 12.0;
    }

    height
}

/// Computes the deterministic logical window height (in points) for `cfg` based on visible
/// blocks and configured counts. Shared as the single source of truth by `main.rs`, `app.rs`,
/// and `ui/`.
#[must_use]
pub fn compute_window_height(cfg: &AppConfig) -> f32 {
    match cfg.widget_height_mode {
        WidgetHeightMode::Custom => cfg
            .custom_window_height
            .map_or_else(
                || compute_unclamped_vertical_height(cfg, false, false),
                f32::from,
            )
            .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
        WidgetHeightMode::FitMonitor => 1000.0,
        WidgetHeightMode::Compact | WidgetHeightMode::Standard | WidgetHeightMode::Tall => {
            compute_unclamped_vertical_height(cfg, false, false)
                .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
        }
    }
}

/// Computes the logical `(width, height)` viewport dimensions for the active [`LayoutMode`].
#[must_use]
pub fn compute_window_size(cfg: &AppConfig) -> (f32, f32) {
    match cfg.layout_mode {
        LayoutMode::VerticalBento => (500.0, compute_window_height(cfg)),
        LayoutMode::HorizontalDock => {
            let w = match cfg.widget_height_mode {
                WidgetHeightMode::Custom => cfg
                    .custom_dock_width
                    .map_or(DOCK_WINDOW_WIDTH, f32::from)
                    .clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH),
                _ => DOCK_WINDOW_WIDTH,
            };
            (w, DOCK_WINDOW_HEIGHT)
        }
    }
}

/// Resolves the target monitor matching `cfg.monitor_index`, falling back to the primary
/// monitor or the first available display.
#[must_use]
pub fn resolve_target_monitor<'a>(
    cfg: &AppConfig,
    monitors: &'a [crate::models::MonitorInfo],
) -> Option<&'a crate::models::MonitorInfo> {
    cfg.monitor_index
        .and_then(|idx| monitors.iter().find(|m| m.index == idx))
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first())
}

/// Computes logical `(width, height)` viewport dimensions aware of the target monitor's usable
/// work area and DPI (`native_pixels_per_point`).
#[must_use]
pub fn compute_window_size_for_monitor(
    cfg: &AppConfig,
    monitor: Option<&crate::models::MonitorInfo>,
    native_pixels_per_point: f32,
) -> (f32, f32) {
    let ppp = if native_pixels_per_point.is_finite() && native_pixels_per_point > 0.25 {
        native_pixels_per_point
    } else {
        1.0
    };
    let scale = (f32::from(
        cfg.widget_scale_percent
            .clamp(MIN_WIDGET_SCALE_PERCENT, MAX_WIDGET_SCALE_PERCENT),
    ) / 100.0)
        .max(0.5);
    let margin_dip = if cfg.monitor_anchor == MonitorAnchor::Free {
        f32::from(DEFAULT_ANCHOR_MARGIN_PX)
    } else {
        f32::from(cfg.anchor_margin_px.min(MAX_ANCHOR_MARGIN_PX))
    };
    let fill = f32::from(
        cfg.monitor_height_percent
            .clamp(MIN_MONITOR_HEIGHT_PERCENT, 100),
    ) / 100.0;

    match cfg.layout_mode {
        LayoutMode::VerticalBento => {
            let h = match cfg.widget_height_mode {
                WidgetHeightMode::Custom => cfg
                    .custom_window_height
                    .map_or_else(
                        || compute_unclamped_vertical_height(cfg, false, false),
                        f32::from,
                    )
                    .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
                WidgetHeightMode::FitMonitor => {
                    if let Some(mon) = monitor {
                        let mon_logical_h =
                            (mon.work_bottom.saturating_sub(mon.work_top).max(1) as f32) / ppp;
                        let avail_dip_h = (mon_logical_h - 2.0 * margin_dip).max(MIN_WINDOW_HEIGHT);
                        ((avail_dip_h * fill) / scale).clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
                    } else {
                        1000.0
                    }
                }
                WidgetHeightMode::Compact | WidgetHeightMode::Standard | WidgetHeightMode::Tall => {
                    compute_unclamped_vertical_height(cfg, false, false)
                        .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
                }
            };
            (500.0, h)
        }
        LayoutMode::HorizontalDock => {
            let w = match cfg.widget_height_mode {
                WidgetHeightMode::Custom => cfg
                    .custom_dock_width
                    .map_or(DOCK_WINDOW_WIDTH, f32::from)
                    .clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH),
                WidgetHeightMode::FitMonitor => {
                    if let Some(mon) = monitor {
                        let mon_logical_w =
                            (mon.work_right.saturating_sub(mon.work_left).max(1) as f32) / ppp;
                        let avail_dip_w = (mon_logical_w - 2.0 * margin_dip).max(MIN_DOCK_WIDTH);
                        ((avail_dip_w * fill) / scale).clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH)
                    } else {
                        DOCK_WINDOW_WIDTH
                    }
                }
                WidgetHeightMode::Compact | WidgetHeightMode::Standard | WidgetHeightMode::Tall => {
                    DOCK_WINDOW_WIDTH
                }
            };
            (w, DOCK_WINDOW_HEIGHT)
        }
    }
}

mod quick_launch_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    /// Encodes `None` (and invalid `Some(0)`) as `0u32` because TOML arrays do not support
    /// `null` (`toml::ser::Error::UnsupportedNone`) and `0` is never a valid Steam AppID.
    /// Preserves exact slot positions across TOML and JSON round-trips.
    pub fn serialize<S>(slots: &[Option<u32>], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_seq(slots.iter().map(|slot| match *slot {
            Some(id) if id > 0 => id,
            _ => 0u32,
        }))
    }

    /// Deserializes TOML integer arrays (`[730, 0, 1145350]`) and JSON arrays containing
    /// `null` (`[730, null, 1145350]`), mapping `None` and `Some(0)` to `None`.
    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<Option<u32>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = Vec::<Option<u32>>::deserialize(deserializer)?;
        Ok(raw
            .into_iter()
            .map(|slot| match slot {
                Some(id) if id > 0 => Some(id),
                _ => None,
            })
            .collect())
    }
}

/// Returns `%APPDATA%\steam-pulse` on Windows, `$XDG_DATA_HOME/steam-pulse` or
/// `$HOME/.local/share/steam-pulse` on Linux, and `./steam-pulse` as a safe fallback.
#[must_use]
pub fn default_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR_NAME)
}

/// Returns `default_data_dir().join("config.toml")`.
#[must_use]
pub fn default_config_path() -> PathBuf {
    default_data_dir().join(CONFIG_FILE_NAME)
}

/// Pure `const` predicate checking whether `id` is within the valid Individual SteamID64 range.
#[must_use]
pub const fn is_valid_steam_id64_u64(id: u64) -> bool {
    id >= STEAM_ID64_MIN && id <= STEAM_ID64_MAX
}

/// Pure `const` predicate checking whether `id` is a valid positive Steam AppID (`> 0`).
#[must_use]
pub const fn is_valid_app_id(id: u32) -> bool {
    id > 0
}

/// Validates a 17-digit individual SteamID64 string (trimming surrounding whitespace).
/// Rejects empty strings, leading `+`/`-`, non-ASCII digits, vanity URLs/handles,
/// wrong lengths, overflow, and IDs outside `76561197960265728..=76561202255233023`.
pub fn validate_steam_id64(raw: &str) -> Result<u64, ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::InvalidSteamId64 {
            input: raw.to_owned(),
            reason: "SteamID64 cannot be empty",
        });
    }
    if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ConfigError::InvalidSteamId64 {
            input: raw.to_owned(),
            reason: "SteamID64 must contain only ASCII digits (vanity URLs and signs are not allowed)",
        });
    }
    if trimmed.len() != STEAM_ID64_LEN {
        return Err(ConfigError::InvalidSteamId64 {
            input: raw.to_owned(),
            reason: "SteamID64 must be exactly 17 digits",
        });
    }
    let parsed = trimmed
        .parse::<u64>()
        .map_err(|_| ConfigError::InvalidSteamId64 {
            input: raw.to_owned(),
            reason: "SteamID64 overflows 64-bit unsigned integer range",
        })?;
    if !is_valid_steam_id64_u64(parsed) {
        return Err(ConfigError::InvalidSteamId64 {
            input: raw.to_owned(),
            reason: "SteamID64 is outside the valid individual Steam account range (76561197960265728..=76561202255233023)",
        });
    }
    Ok(parsed)
}

/// Extracts the numeric SteamID64 if the user pasted a `steamcommunity.com/profiles/<digits>` URL;
/// otherwise returns the trimmed input unchanged.
#[must_use]
pub fn normalize_steam_id_input(raw: &str) -> String {
    let trimmed = raw.trim();
    const MARKER: &str = "steamcommunity.com/profiles/";
    let lower = trimmed.to_ascii_lowercase();
    if let Some(pos) = lower.find(MARKER) {
        let rest = &trimmed[pos + MARKER.len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return digits;
        }
    }
    trimmed.to_owned()
}

/// Validates a Steam AppID (`u32 > 0`).
pub fn validate_app_id(id: u32) -> Result<u32, ConfigError> {
    if !is_valid_app_id(id) {
        return Err(ConfigError::InvalidAppId(id));
    }
    Ok(id)
}

/// Replaces all literal occurrences of a non-blank `secret` in `text` with `[REDACTED]`.
/// Returns `text` unchanged if `secret` is empty or whitespace-only, and never interprets
/// regex metacharacters.
#[must_use]
pub fn redact_secret(text: &str, secret: &str) -> String {
    let needle = secret.trim();
    if needle.is_empty() {
        return text.to_owned();
    }
    text.replace(needle, REDACTED_PLACEHOLDER)
}

/// Defense-in-depth helper that redacts any `key=<value>` URL query parameter even when
/// the raw secret string is not in scope.
#[must_use]
pub fn redact_url_key_param(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("key=") {
        let is_param_boundary = pos == 0
            || matches!(
                rest.as_bytes()[pos - 1],
                b'?' | b'&' | b' ' | b'"' | b'\'' | b'('
            );
        if !is_param_boundary {
            let advance = pos + 4;
            out.push_str(&rest[..advance]);
            rest = &rest[advance..];
            continue;
        }
        out.push_str(&rest[..pos + 4]);
        let after_key = &rest[pos + 4..];
        let val_end = after_key
            .find(['&', ' ', '\t', '\r', '\n', '"', '\'', ')', '#'])
            .unwrap_or(after_key.len());
        if val_end > 0 {
            out.push_str(REDACTED_PLACEHOLDER);
        }
        rest = &after_key[val_end..];
    }
    out.push_str(rest);
    out
}

/// Sanitizes `toml::de::Error` snippet lines and any extracted `steam_api_key` literal from
/// `raw_toml` so syntax errors near `steam_api_key` can never leak the API key.
fn redact_toml_parse_error(message: &str, raw_toml: &str) -> String {
    let mut sanitized = message
        .lines()
        .map(|line| {
            if let Some(key_pos) = line.find("steam_api_key")
                && let Some(eq_rel) = line[key_pos..].find('=')
            {
                let prefix_end = key_pos + eq_rel + 1;
                return format!("{} \"{REDACTED_PLACEHOLDER}\"", &line[..prefix_end]);
            }
            line.to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n");

    for line in raw_toml.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("steam_api_key") {
            let after_ws = rest.trim_start();
            if let Some(rhs) = after_ws.strip_prefix('=') {
                let rhs = rhs.trim();
                let candidate = rhs
                    .strip_prefix('"')
                    .and_then(|s| s.split('"').next())
                    .or_else(|| rhs.strip_prefix('\'').and_then(|s| s.split('\'').next()))
                    .unwrap_or(rhs);
                if !candidate.trim().is_empty() {
                    sanitized = redact_secret(&sanitized, candidate);
                }
            }
        }
    }

    sanitized
}

/// Loads [`AppConfig`] from `path`, returning `Ok(AppConfig::default())` if the file does not
/// exist (clean first-run onboarding without creating files on disk).
/// Partial/upgraded TOML files populate omitted fields with defaults and normalize bounds.
/// Malformed TOML or invalid UTF-8 returns `Err(ConfigError::Parse { .. })` with API keys redacted.
pub fn load_config(path: &Path) -> Result<AppConfig, ConfigError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Ok(AppConfig::default());
        }
        Err(source) => {
            return Err(ConfigError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    let raw = String::from_utf8(bytes).map_err(|err| ConfigError::Parse {
        path: path.to_path_buf(),
        message: format!("config file is not valid UTF-8: {err}"),
    })?;

    let mut cfg: AppConfig = toml::from_str(&raw).map_err(|err| ConfigError::Parse {
        path: path.to_path_buf(),
        message: redact_toml_parse_error(&err.to_string(), &raw),
    })?;
    if cfg.config_version < CURRENT_CONFIG_VERSION {
        if cfg.widget_scale_percent == 90 {
            cfg.widget_scale_percent = DEFAULT_WIDGET_SCALE_PERCENT;
        }
        cfg.config_version = CURRENT_CONFIG_VERSION;
    }
    #[cfg(windows)]
    if let Some(value) = cfg.steam_api_key.strip_prefix("dpapi:") {
        cfg.steam_api_key = secrets::open(value).map_err(|source| ConfigError::Io {
            path: path.to_owned(),
            source,
        })?;
    }
    cfg.normalize();
    Ok(cfg)
}

static ATOMIC_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// RAII guard that removes the sibling temporary file on any early error or unwind.
struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Normalizes `cfg`, serializes to pretty TOML, creates parent directories if needed, writes
/// and `sync_all()`s a unique sibling temporary file (`create_new(true)`), closes the handle,
/// and atomically renames it over `path`. Zero `.tmp` files are left behind on error.
pub fn save_config_atomic(path: &Path, cfg: &AppConfig) -> Result<(), ConfigError> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ConfigError::Io {
            path: path.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "config path must include a valid file name",
            ),
        })?;

    // Guard against `Path::new("config.toml").parent() == Some(Path::new(""))` (ENOENT on create_dir_all).
    let parent_dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };

    let normalized = cfg.normalized();
    #[cfg(windows)]
    let normalized = {
        let mut stored = normalized;
        if !stored.steam_api_key.is_empty() {
            stored.steam_api_key =
                secrets::seal(&stored.steam_api_key).map_err(|source| ConfigError::Io {
                    path: path.to_owned(),
                    source,
                })?;
        }
        stored
    };
    let toml_text = toml::to_string_pretty(&normalized).map_err(|err| ConfigError::Serialize {
        message: redact_secret(&err.to_string(), &normalized.steam_api_key),
    })?;

    fs::create_dir_all(parent_dir).map_err(|source| ConfigError::Io {
        path: parent_dir.to_path_buf(),
        source,
    })?;

    // Allocate a unique sibling temp file in the same directory so rename stays on the same mount.
    let pid = std::process::id();
    let (mut tmp_file, tmp_path) = {
        let mut created = None;
        for _ in 0..64 {
            let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent_dir.join(format!(".{file_name}.{pid}.{seq}.tmp"));
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(file) => {
                    created = Some((file, candidate));
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(ConfigError::Io {
                        path: candidate,
                        source,
                    });
                }
            }
        }
        created.ok_or_else(|| ConfigError::Io {
            path: parent_dir.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::AlreadyExists,
                "failed to allocate unique temporary config file after 64 attempts",
            ),
        })?
    };

    let mut guard = TempFileGuard::new(tmp_path.clone());

    tmp_file
        .write_all(toml_text.as_bytes())
        .and_then(|()| tmp_file.sync_all())
        .map_err(|source| ConfigError::Io {
            path: tmp_path.clone(),
            source,
        })?;

    // Explicitly close handle before rename (required on Windows).
    drop(tmp_file);

    // On Windows concurrent replacements may fail with ERROR_SHARING_VIOLATION.
    // Keep the original file intact until the atomic rename succeeds.
    #[cfg(windows)]
    static COMMIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(windows)]
    let _commit = COMMIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(not(windows))]
    let result = fs::rename(&tmp_path, path);
    #[cfg(windows)]
    let mut result = fs::rename(&tmp_path, path);
    #[cfg(windows)]
    for ms in [5, 10, 20, 40] {
        if !matches!(&result, Err(err) if matches!(err.raw_os_error(),Some(5|32)) && !path.is_dir())
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(ms));
        result = fs::rename(&tmp_path, path);
    }
    result.map_err(|source| ConfigError::Io {
        path: path.to_owned(),
        source,
    })?;

    guard.disarm();
    Ok(())
}

#[cfg(windows)]
mod secrets {
    use std::{
        io,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};

    fn transform(mut bytes: Vec<u8>, protect: bool) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().map_err(io::Error::other)?,
            pbData: bytes.as_mut_ptr(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // DPAPI owns the returned buffer. Copy it before releasing it with LocalFree.
        unsafe {
            let ok = if protect {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if output.pbData.is_null() {
                return Err(io::Error::other("Empty DPAPI result"));
            }
            let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Ok(result)
        }
    }
    pub(super) fn seal(key: &str) -> io::Result<String> {
        use std::fmt::Write;
        let mut result = String::from("dpapi:");
        for b in transform(key.as_bytes().to_vec(), true)? {
            write!(result, "{b:02x}").unwrap();
        }
        Ok(result)
    }
    pub(super) fn open(value: &str) -> io::Result<String> {
        if !value.is_ascii() || !value.len().is_multiple_of(2) || value.is_empty() {
            return Err(io::Error::other("Invalid DPAPI entry"));
        }
        let bytes = (0..value.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&value[i..i + 2], 16))
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?;
        String::from_utf8(transform(bytes, false)?).map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::sync::Arc;
    use std::thread;

    use tempfile::TempDir;

    use super::*;

    fn count_tmp_files(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("tmp"))
            .count()
    }

    #[test]
    fn default_config_matches_spec() {
        let cfg = AppConfig::default();
        assert!(cfg.steam_api_key.is_empty());
        assert!(cfg.steam_id64.is_empty());
        assert_eq!(
            cfg.quick_launch_app_ids,
            vec![None; QUICK_LAUNCH_SLOT_COUNT]
        );
        assert_eq!(cfg.refresh_interval_mins, 15);
        assert_eq!(cfg.live_refresh_secs, DEFAULT_LIVE_REFRESH_SECS);
        assert_eq!(cfg.language, Language::Ukrainian);
        assert_eq!(cfg.widget_scale_percent, 100);
        assert_eq!(cfg.config_version, CURRENT_CONFIG_VERSION);
        assert_eq!(cfg.friend_click_action, FriendClickAction::Chat);
        assert_eq!(cfg.window_pin_mode, WindowPinMode::Normal);
        assert_eq!(cfg.widget_style, WidgetStyle::AppleFloating);
        assert!(cfg.enable_vibrancy);
        assert!(!cfg.start_with_windows);
        assert!(cfg.minimize_to_tray_on_close);
        assert!(!cfg.show_in_taskbar);
        assert!(!cfg.is_configured());
    }

    #[test]
    fn default_data_dir_ends_with_steam_pulse() {
        assert_eq!(
            default_data_dir().file_name(),
            Some(OsStr::new("steam-pulse"))
        );
        assert_eq!(
            default_config_path().file_name(),
            Some(OsStr::new("config.toml"))
        );
    }

    #[test]
    fn load_config_missing_file_returns_default_without_creating() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded, AppConfig::default());
        assert!(!path.exists());
    }

    #[test]
    fn save_and_load_roundtrip_default_config() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let default_cfg = AppConfig::default();
        save_config_atomic(&path, &default_cfg).unwrap();
        let loaded = load_config(&path).unwrap();

        assert_eq!(loaded, default_cfg);
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn save_and_load_roundtrip_sparse_populated_config() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let cfg = AppConfig {
            auto_update: true,
            steam_api_key: "TEST_API_KEY_ABCDEF".to_owned(),
            steam_id64: "76561197960435530".to_owned(),
            quick_launch_count: 7,
            epic_pinned: vec![String::new(); MAX_PINNED_GAMES],
            quick_launch_app_ids: vec![
                Some(1_145_350),
                None,
                Some(730),
                None,
                None,
                Some(1_245_620),
                None,
                None,
                Some(1_091_500),
                None,
                None,
                None,
            ],
            refresh_interval_mins: 45,
            live_refresh_secs: 30,
            language: Language::English,
            friend_click_action: FriendClickAction::Profile,
            window_pin_mode: WindowPinMode::PinToDesktop,
            widget_style: WidgetStyle::FrostedPanel,
            widget_height_mode: WidgetHeightMode::Tall,
            games_display_source: GamesDisplaySource::Pinned,
            games_count: 8,
            pinned_game_app_ids: vec![
                Some(1_145_350),
                None,
                Some(730),
                Some(1_245_620),
                None,
                Some(1_091_500),
                None,
                Some(570),
            ],
            show_stats_strip: false,
            show_games_block: true,
            show_friends_block: true,
            show_quick_launch_block: false,
            show_playtime_chart: true,
            show_game_playtime: false,
            show_achievements: true,
            show_steam_level: false,
            friends_max_visible: 12,
            friends_in_game_only: true,
            enable_vibrancy: false,
            glass_transparency_percent: 42,
            start_with_windows: true,
            minimize_to_tray_on_close: false,
            window_pos: Some([120, 48]),
            widget_scale_percent: 90,
            show_in_taskbar: true,
            config_version: CURRENT_CONFIG_VERSION,
            accent_theme: AccentTheme::Emerald,
            layout_mode: LayoutMode::HorizontalDock,
            section_order: vec![
                DashboardSection::Games,
                DashboardSection::NowPlaying,
                DashboardSection::StatsStrip,
                DashboardSection::Downloads,
                DashboardSection::FriendsAndQuickLaunch,
                DashboardSection::Playtime,
                DashboardSection::WishlistDeals,
                DashboardSection::GameNews,
                DashboardSection::RareAchievements,
                DashboardSection::Screenshots,
            ],
            monitor_index: Some(1),
            monitor_anchor: MonitorAnchor::TopRight,
            anchor_margin_px: 32,
            quick_peek_hotkey: QuickPeekHotkey::CtrlShiftS,
            store_region: StoreCurrencyRegion::Eu,
            steam_install_path_override: r"D:\Games\Steam".to_owned(),
            quick_launch_installed_only: true,
            epic_enabled: true,
            epic_friends: true,
            epic_auto_connect: true,
            epic_slots: vec![String::new(); QUICK_LAUNCH_SLOT_COUNT],
            show_now_playing_banner: false,
            show_downloads_card: false,
            show_concurrent_players: false,
            show_xp_ring: false,
            show_streak_and_heatmap: false,
            show_wishlist_deals: true,
            show_game_news: true,
            show_rare_achievements: true,
            achievement_mode: AchievementMode::Popular,
            show_screenshots_strip: true,
            notify_enabled: false,
            notify_friend_online: false,
            notify_friend_in_game: true,
            notify_wishlist_sale: false,
            notify_favorites_only: true,
            favorite_friend_ids: vec![76_561_198_000_000_001, 76_561_198_000_000_002],
            custom_window_height: Some(1650),
            custom_dock_width: Some(1440),
            monitor_height_percent: 85,
        };

        save_config_atomic(&path, &cfg).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        #[cfg(windows)]
        assert!(raw.contains("dpapi:") && !raw.contains("TEST_API_KEY_ABCDEF"));
        assert!(raw.contains("widget_style = \"frosted_panel\""));
        assert!(raw.contains("accent_theme = \"emerald\""));
        assert!(raw.contains("layout_mode = \"horizontal_dock\""));
        assert!(raw.contains("store_region = \"eu\""));
        let loaded = load_config(&path).unwrap();

        assert_eq!(loaded, cfg);
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn save_config_atomic_creates_nested_parent_dirs() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("a").join("b").join("c").join("config.toml");

        let cfg = AppConfig {
            steam_id64: "76561197960435530".to_owned(),
            refresh_interval_mins: 30,
            ..AppConfig::default()
        };

        save_config_atomic(&path, &cfg).unwrap();
        assert!(path.exists());
        assert_eq!(load_config(&path).unwrap(), cfg);
    }

    #[test]
    fn save_config_atomic_overwrites_existing_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let cfg_a = AppConfig {
            steam_id64: "76561197960265728".to_owned(),
            refresh_interval_mins: 10,
            ..AppConfig::default()
        };
        let cfg_b = AppConfig {
            steam_id64: "76561202255233023".to_owned(),
            refresh_interval_mins: 60,
            window_pin_mode: WindowPinMode::AlwaysOnTop,
            ..AppConfig::default()
        };

        save_config_atomic(&path, &cfg_a).unwrap();
        save_config_atomic(&path, &cfg_b).unwrap();

        assert_eq!(load_config(&path).unwrap(), cfg_b);
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn save_config_atomic_normalizes_short_slots_zero_and_low_interval() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let mut cfg = AppConfig {
            quick_launch_app_ids: vec![Some(730), Some(0)],
            refresh_interval_mins: 0,
            ..AppConfig::default()
        };
        save_config_atomic(&path, &cfg).unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(
            loaded.quick_launch_app_ids,
            vec![
                Some(730),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
        assert_eq!(loaded.refresh_interval_mins, MIN_REFRESH_INTERVAL_MINS);

        cfg.refresh_interval_mins = 4;
        save_config_atomic(&path, &cfg).unwrap();
        assert_eq!(
            load_config(&path).unwrap().refresh_interval_mins,
            MIN_REFRESH_INTERVAL_MINS
        );
    }

    #[test]
    fn hidden_slots_survive_reduced_count() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let mut cfg = AppConfig {
            quick_launch_count: 3,
            ..Default::default()
        };
        cfg.quick_launch_app_ids[11] = Some(730);
        cfg.epic_slots[10] = "epic-game".into();
        cfg.epic_pinned[0] = "other-game".into();
        save_config_atomic(&path, &cfg).unwrap();
        let restored = load_config(&path).unwrap();
        assert_eq!(restored, cfg);
    }

    #[test]
    fn save_config_atomic_truncates_extra_slots_and_clamps_high_interval() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        let mut cfg = AppConfig {
            quick_launch_app_ids: (1..=15).map(Some).collect(),
            refresh_interval_mins: 999,
            ..AppConfig::default()
        };
        save_config_atomic(&path, &cfg).unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(
            loaded.quick_launch_app_ids,
            (1..=12).map(Some).collect::<Vec<_>>()
        );
        assert_eq!(loaded.refresh_interval_mins, MAX_REFRESH_INTERVAL_MINS);

        cfg.refresh_interval_mins = u32::MAX;
        save_config_atomic(&path, &cfg).unwrap();
        assert_eq!(
            load_config(&path).unwrap().refresh_interval_mins,
            MAX_REFRESH_INTERVAL_MINS
        );
    }

    #[test]
    fn save_config_atomic_concurrent_writers_no_corruption() {
        let dir = TempDir::new().unwrap();
        let path = Arc::new(dir.path().join("config.toml"));

        let mut handles = Vec::new();
        for idx in 0..8_u32 {
            let path = Arc::clone(&path);
            handles.push(thread::spawn(move || {
                for iter in 0..5_u32 {
                    let cfg = AppConfig {
                        steam_api_key: format!("KEY_{idx}_{iter}"),
                        steam_id64: format!("{}", STEAM_ID64_MIN + u64::from(idx)),
                        refresh_interval_mins: 10 + idx * 5,
                        quick_launch_app_ids: vec![Some(730 + idx)],
                        ..AppConfig::default()
                    };
                    save_config_atomic(&path, &cfg).unwrap();
                }
            }));
        }

        for h in handles {
            h.join().unwrap();
        }

        let final_cfg = load_config(&path).unwrap();
        assert_eq!(
            final_cfg.quick_launch_app_ids.len(),
            QUICK_LAUNCH_SLOT_COUNT
        );
        assert!(final_cfg.is_configured());
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn save_config_atomic_rejects_invalid_and_directory_paths() {
        let dir = TempDir::new().unwrap();
        let cfg = AppConfig::default();

        assert!(matches!(
            save_config_atomic(Path::new(""), &cfg),
            Err(ConfigError::Io { .. })
        ));
        assert!(matches!(
            save_config_atomic(dir.path(), &cfg),
            Err(ConfigError::Io { .. })
        ));
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn load_config_partial_toml_uses_defaults_and_normalizes() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "steam_id64 = \"76561197960435530\"\nquick_launch_app_ids = [730, 0, 570]\n",
        )
        .unwrap();

        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.steam_id64, "76561197960435530");
        assert_eq!(loaded.refresh_interval_mins, DEFAULT_REFRESH_INTERVAL_MINS);
        assert_eq!(loaded.friend_click_action, FriendClickAction::Chat);
        assert_eq!(
            loaded.quick_launch_app_ids,
            vec![
                Some(730),
                None,
                Some(570),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn load_config_empty_toml_returns_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "").unwrap();

        assert_eq!(load_config(&path).unwrap(), AppConfig::default());
    }

    #[test]
    fn load_config_ignores_unknown_future_fields() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "refresh_interval_mins = 25\nunknown_future_flag = true\n",
        )
        .unwrap();

        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.refresh_interval_mins, 25);
    }

    #[test]
    fn load_config_malformed_toml_returns_parse_error_and_redacts_key() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "steam_api_key = \"SUPER_SECRET_KEY_999\"\nrefresh_interval_mins = \"bad\"\n",
        )
        .unwrap();

        let err = load_config(&path).unwrap_err();
        assert!(matches!(err, ConfigError::Parse { .. }));
        let msg = err.to_string();
        assert!(
            !msg.contains("SUPER_SECRET_KEY_999"),
            "parse error leaked API key: {msg}"
        );
    }

    #[test]
    fn load_config_invalid_utf8_returns_parse_error() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, [0xFF_u8, 0xFE, 0x00, 0x80]).unwrap();

        assert!(matches!(load_config(&path), Err(ConfigError::Parse { .. })));
    }

    #[test]
    fn load_config_negative_app_id_rejected() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "quick_launch_app_ids = [-5]\n").unwrap();

        assert!(matches!(load_config(&path), Err(ConfigError::Parse { .. })));
    }

    #[test]
    fn json_deserialize_accepts_null_and_zero_slots() {
        let mut cfg: AppConfig =
            serde_json::from_str(r#"{"quick_launch_app_ids": [730, null, 0, 570]}"#).unwrap();
        assert_eq!(
            cfg.quick_launch_app_ids,
            vec![Some(730), None, None, Some(570)]
        );
        cfg.normalize();
        assert_eq!(
            cfg.quick_launch_app_ids,
            vec![
                Some(730),
                None,
                None,
                Some(570),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn validate_steam_id64_valid_boundaries_and_trimming() {
        assert_eq!(
            validate_steam_id64("76561197960265728").unwrap(),
            STEAM_ID64_MIN
        );
        assert_eq!(
            validate_steam_id64("76561202255233023").unwrap(),
            STEAM_ID64_MAX
        );
        assert_eq!(
            validate_steam_id64("  76561197960435530 \r\n\t ").unwrap(),
            76_561_197_960_435_530
        );
    }

    #[test]
    fn validate_steam_id64_rejects_range_and_bit_violations() {
        let invalid = [
            "76561197960265727",  // MIN - 1
            "76561202255233024",  // MAX + 1
            "76561193665298432",  // wrong instance bits
            "81064797587636225",  // wrong account type
            "103582791429521409", // clan ID
            "00000000000000000",  // zero
        ];
        for raw in invalid {
            assert!(
                matches!(
                    validate_steam_id64(raw),
                    Err(ConfigError::InvalidSteamId64 { .. })
                ),
                "expected invalid SteamID64 for {raw}"
            );
        }
    }

    #[test]
    fn validate_steam_id64_rejects_signs_vanity_unicode_overflow() {
        let invalid = [
            "",
            "   ",
            "+76561197960265728",
            "+7656119796026572",
            "-76561197960265728",
            "7656119796026572",          // 16 digits
            "765611979602657280",        // 18 digits
            "9999999999999999999999999", // 25-digit overflow
            "https://steamcommunity.com/id/gaben",
            "gaben",
            "76561197 960265728",
            "٧٦٥٦١١٩٧٩٦٠٢٦٥٧٢٨",                  // Arabic-Indic digits
            "７６５６１１９７９６０２６５７２８", // Fullwidth digits
        ];
        for raw in invalid {
            assert!(
                matches!(
                    validate_steam_id64(raw),
                    Err(ConfigError::InvalidSteamId64 { .. })
                ),
                "expected rejection for {raw:?}"
            );
        }
    }

    #[test]
    fn validate_app_id_zero_vs_positive() {
        assert!(matches!(
            validate_app_id(0),
            Err(ConfigError::InvalidAppId(0))
        ));
        assert_eq!(validate_app_id(1).unwrap(), 1);
        assert_eq!(validate_app_id(730).unwrap(), 730);
        assert_eq!(validate_app_id(1_145_350).unwrap(), 1_145_350);
        assert_eq!(validate_app_id(u32::MAX).unwrap(), u32::MAX);
    }

    #[test]
    fn redact_secret_all_edge_cases() {
        assert_eq!(redact_secret("hello world", ""), "hello world");
        assert_eq!(redact_secret("hello world", "   "), "hello world");
        assert_eq!(
            redact_secret("https://api.steampowered.com/?key=ABC&x=1", "ABC"),
            "https://api.steampowered.com/?key=[REDACTED]&x=1"
        );
        assert_eq!(
            redact_secret("k=ABC and k=ABC", "ABC"),
            "k=[REDACTED] and k=[REDACTED]"
        );
        let metachars = r"a+b*c?(d)[e]{1}^$.\|";
        assert_eq!(
            redact_secret(&format!("token={metachars}!"), metachars),
            "token=[REDACTED]!"
        );
        assert_eq!(redact_secret("key=SEC", " SEC "), "key=[REDACTED]");
        assert_eq!(redact_secret("nothing here", "SECRET"), "nothing here");
        assert_eq!(redact_secret("EXACT", "EXACT"), REDACTED_PLACEHOLDER);
    }

    #[test]
    fn app_config_debug_never_leaks_api_key() {
        let cfg = AppConfig {
            steam_api_key: "MY_API_KEY_12345".to_owned(),
            ..AppConfig::default()
        };
        let dbg = format!("{cfg:?}");
        assert!(dbg.contains(REDACTED_PLACEHOLDER));
        assert!(!dbg.contains("MY_API_KEY_12345"));

        let empty_dbg = format!("{:?}", AppConfig::default());
        assert!(empty_dbg.contains("steam_api_key: \"\""));
    }

    #[test]
    fn app_config_is_configured_and_window_pin_cycle() {
        let mut cfg = AppConfig::default();
        assert!(!cfg.is_configured());

        cfg.steam_api_key = "SECRET".to_owned();
        assert!(!cfg.is_configured());

        cfg.steam_id64 = "invalid".to_owned();
        assert!(!cfg.is_configured());

        cfg.steam_id64 = "76561197960435530".to_owned();
        assert!(cfg.is_configured());
        assert_eq!(cfg.parsed_steam_id64().unwrap(), 76_561_197_960_435_530);

        cfg.steam_api_key = "   ".to_owned();
        assert!(!cfg.is_configured());

        assert_eq!(WindowPinMode::Normal.cycle(), WindowPinMode::AlwaysOnTop);
        assert_eq!(
            WindowPinMode::AlwaysOnTop.cycle(),
            WindowPinMode::PinToDesktop
        );
        assert_eq!(WindowPinMode::PinToDesktop.cycle(), WindowPinMode::Normal);
    }

    #[test]
    fn normalize_steam_id_input_extracts_profile_url() {
        assert_eq!(
            normalize_steam_id_input("https://steamcommunity.com/profiles/76561197960435530/"),
            "76561197960435530"
        );
        assert_eq!(
            normalize_steam_id_input(
                "http://steamcommunity.com/profiles/76561197960435530?tab=all"
            ),
            "76561197960435530"
        );
        assert_eq!(
            normalize_steam_id_input("  76561197960435530  "),
            "76561197960435530"
        );
        assert_eq!(
            normalize_steam_id_input("https://steamcommunity.com/id/gabelogannewell"),
            "https://steamcommunity.com/id/gabelogannewell"
        );
        let cfg = AppConfig {
            widget_scale_percent: 20,
            ..AppConfig::default()
        }
        .normalized();
        assert_eq!(cfg.widget_scale_percent, MIN_WIDGET_SCALE_PERCENT);
        assert!(!cfg.show_in_taskbar);
        assert_eq!(cfg.window_pos, None);
    }

    #[test]
    fn redact_url_key_param_handles_query_boundaries() {
        assert_eq!(
            redact_url_key_param("https://api.steampowered.com/foo?key=SECRET123&steamid=1"),
            "https://api.steampowered.com/foo?key=[REDACTED]&steamid=1"
        );
        assert_eq!(
            redact_url_key_param("https://example.test/?steamid=1&key=TOPSECRET"),
            "https://example.test/?steamid=1&key=[REDACTED]"
        );
        assert_eq!(
            redact_url_key_param("https://example.test/?monkey=banana&donkey=carrot"),
            "https://example.test/?monkey=banana&donkey=carrot"
        );
    }

    #[test]
    fn v1_config_migrates_legacy_90_scale_to_100_once() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "steam_id64 = \"76561197960435530\"\nwidget_scale_percent = 90\n",
        )
        .unwrap();

        let migrated = load_config(&path).unwrap();
        assert_eq!(migrated.config_version, CURRENT_CONFIG_VERSION);
        assert_eq!(migrated.widget_scale_percent, 100);
        assert_eq!(migrated.language, Language::Ukrainian);
        assert_eq!(migrated.live_refresh_secs, DEFAULT_LIVE_REFRESH_SECS);

        // Saving v2 with explicit 90% preserves the user's explicit choice.
        let mut explicit = migrated;
        explicit.widget_scale_percent = 90;
        save_config_atomic(&path, &explicit).unwrap();
        let reloaded = load_config(&path).unwrap();
        assert_eq!(reloaded.widget_scale_percent, 90);
        assert_eq!(reloaded.config_version, CURRENT_CONFIG_VERSION);
    }

    #[test]
    fn live_refresh_secs_clamps_to_safe_range() {
        let low = AppConfig {
            live_refresh_secs: 1,
            ..AppConfig::default()
        }
        .normalized();
        assert_eq!(low.live_refresh_secs, MIN_LIVE_REFRESH_SECS);

        let high = AppConfig {
            live_refresh_secs: 9_999,
            ..AppConfig::default()
        }
        .normalized();
        assert_eq!(high.live_refresh_secs, MAX_LIVE_REFRESH_SECS);
    }

    #[test]
    fn widget_style_serde_roundtrip_and_default() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        // Legacy/partial config without widget_style defaults to AppleFloating.
        fs::write(&path, "enable_vibrancy = true\n").unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.widget_style, WidgetStyle::AppleFloating);

        // Saving AppleFloating writes snake_case "apple_floating".
        save_config_atomic(&path, &loaded).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("widget_style = \"apple_floating\""));

        // Explicit FrostedPanel roundtrips cleanly as "frosted_panel".
        let frosted = AppConfig {
            widget_style: WidgetStyle::FrostedPanel,
            ..AppConfig::default()
        };
        save_config_atomic(&path, &frosted).unwrap();
        let raw_frosted = fs::read_to_string(&path).unwrap();
        assert!(raw_frosted.contains("widget_style = \"frosted_panel\""));
        assert_eq!(
            load_config(&path).unwrap().widget_style,
            WidgetStyle::FrostedPanel
        );
    }

    #[test]
    fn customization_defaults_normalize_and_roundtrip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        // Legacy partial config without new fields gets all expected defaults.
        fs::write(&path, "steam_id64 = \"76561197960435530\"\n").unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.widget_height_mode, WidgetHeightMode::Standard);
        assert_eq!(loaded.games_display_source, GamesDisplaySource::Recent);
        assert_eq!(loaded.games_count, MIN_GAMES_COUNT);
        assert_eq!(loaded.pinned_game_app_ids, vec![None; MAX_PINNED_GAMES]);
        assert!(loaded.show_stats_strip);
        assert!(loaded.show_games_block);
        assert!(loaded.show_friends_block);
        assert!(loaded.show_quick_launch_block);
        assert!(loaded.show_playtime_chart);
        assert!(loaded.show_game_playtime);
        assert!(loaded.show_achievements);
        assert!(loaded.show_steam_level);
        assert_eq!(loaded.friends_max_visible, 5);
        assert!(!loaded.friends_in_game_only);

        // Out-of-bounds values normalize cleanly.
        let mut raw_cfg = AppConfig {
            widget_height_mode: WidgetHeightMode::Tall,
            games_display_source: GamesDisplaySource::MostPlayed,
            games_count: 99,
            pinned_game_app_ids: vec![Some(730), Some(0), Some(570)],
            friends_max_visible: 1,
            ..AppConfig::default()
        };
        raw_cfg.normalize();
        assert_eq!(raw_cfg.games_count, MAX_GAMES_COUNT);
        assert_eq!(
            raw_cfg.effective_games_count(),
            usize::from(MAX_GAMES_COUNT)
        );
        assert_eq!(raw_cfg.friends_max_visible, MIN_FRIENDS_VISIBLE);
        assert_eq!(
            raw_cfg.effective_friends_visible(),
            usize::from(MIN_FRIENDS_VISIBLE)
        );
        assert_eq!(
            raw_cfg.pinned_game_app_ids,
            vec![Some(730), None, Some(570), None, None, None, None, None]
        );

        save_config_atomic(&path, &raw_cfg).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("widget_height_mode = \"tall\""));
        assert!(text.contains("games_display_source = \"most_played\""));
        assert_eq!(load_config(&path).unwrap(), raw_cfg);
    }

    #[test]
    fn compute_window_height_scales_with_visible_blocks_and_clamps() {
        let standard = AppConfig::default();
        let std_h = compute_window_height(&standard);
        assert!((MIN_WINDOW_HEIGHT..=MAX_WINDOW_HEIGHT).contains(&std_h));

        let tall = AppConfig {
            widget_height_mode: WidgetHeightMode::Tall,
            games_count: 5,
            friends_max_visible: 7,
            show_stats_strip: true,
            ..AppConfig::default()
        };
        let tall_h = compute_window_height(&tall);
        assert!(tall_h > std_h);
        assert!(tall_h <= MAX_WINDOW_HEIGHT);

        let custom_over = AppConfig {
            widget_height_mode: WidgetHeightMode::Custom,
            custom_window_height: Some(5000),
            ..AppConfig::default()
        };
        assert_eq!(compute_window_height(&custom_over), MAX_WINDOW_HEIGHT);

        let compact = AppConfig {
            widget_height_mode: WidgetHeightMode::Compact,
            games_count: 3,
            friends_max_visible: 3,
            show_stats_strip: false,
            ..AppConfig::default()
        };
        let compact_h = compute_window_height(&compact);
        assert!(compact_h < std_h);

        let minimal = AppConfig {
            show_stats_strip: false,
            show_games_block: false,
            show_friends_block: false,
            show_quick_launch_block: false,
            show_playtime_chart: false,
            ..AppConfig::default()
        };
        assert_eq!(compute_window_height(&minimal), MIN_WINDOW_HEIGHT);
    }

    #[test]
    fn compute_window_size_for_monitor_supports_fit_monitor_custom_and_dpi() {
        use crate::models::MonitorInfo;

        let mon_1080p = MonitorInfo {
            index: 0,
            name: "1080p".to_owned(),
            is_primary: true,
            work_left: 0,
            work_top: 0,
            work_right: 1920,
            work_bottom: 1040,
        };
        let mon_1440p = MonitorInfo {
            index: 1,
            name: "1440p".to_owned(),
            is_primary: false,
            work_left: 1920,
            work_top: 0,
            work_right: 4480,
            work_bottom: 1400,
        };
        let mon_4k = MonitorInfo {
            index: 2,
            name: "4K".to_owned(),
            is_primary: false,
            work_left: 0,
            work_top: 0,
            work_right: 3840,
            work_bottom: 2100,
        };
        let mon_portrait = MonitorInfo {
            index: 3,
            name: "Portrait".to_owned(),
            is_primary: false,
            work_left: 0,
            work_top: 0,
            work_right: 1440,
            work_bottom: 2520,
        };

        let fit_cfg = AppConfig {
            widget_height_mode: WidgetHeightMode::FitMonitor,
            monitor_height_percent: 100,
            ..AppConfig::default()
        };
        assert_eq!(
            compute_window_size_for_monitor(&fit_cfg, Some(&mon_1080p), 1.0),
            (500.0, 1000.0)
        );
        assert_eq!(
            compute_window_size_for_monitor(&fit_cfg, Some(&mon_1440p), 1.0),
            (500.0, 1360.0)
        );
        assert_eq!(
            compute_window_size_for_monitor(&fit_cfg, Some(&mon_4k), 1.5),
            (500.0, 1360.0)
        );
        assert_eq!(
            compute_window_size_for_monitor(&fit_cfg, Some(&mon_portrait), 1.0),
            (500.0, 2480.0)
        );

        let fit_85 = AppConfig {
            monitor_height_percent: 85,
            ..fit_cfg.clone()
        };
        assert_eq!(
            compute_window_size_for_monitor(&fit_85, Some(&mon_1080p), 1.0),
            (500.0, 850.0)
        );

        let custom_cfg = AppConfig {
            widget_height_mode: WidgetHeightMode::Custom,
            custom_window_height: Some(1650),
            ..AppConfig::default()
        };
        assert_eq!(
            compute_window_size_for_monitor(&custom_cfg, Some(&mon_1080p), 1.0),
            (500.0, 1650.0)
        );

        let dock_fit = AppConfig {
            layout_mode: LayoutMode::HorizontalDock,
            widget_height_mode: WidgetHeightMode::FitMonitor,
            monitor_height_percent: 100,
            ..AppConfig::default()
        };
        assert_eq!(
            compute_window_size_for_monitor(&dock_fit, Some(&mon_1080p), 1.0),
            (1880.0, DOCK_WINDOW_HEIGHT)
        );

        let dock_custom = AppConfig {
            layout_mode: LayoutMode::HorizontalDock,
            widget_height_mode: WidgetHeightMode::Custom,
            custom_dock_width: Some(1320),
            ..AppConfig::default()
        };
        assert_eq!(
            compute_window_size_for_monitor(&dock_custom, Some(&mon_1080p), 1.0),
            (1320.0, DOCK_WINDOW_HEIGHT)
        );

        let monitors = [mon_1080p.clone(), mon_1440p.clone()];
        let pick_idx1 = AppConfig {
            monitor_index: Some(1),
            ..AppConfig::default()
        };
        assert_eq!(
            resolve_target_monitor(&pick_idx1, &monitors),
            Some(&mon_1440p)
        );
        assert_eq!(
            resolve_target_monitor(&AppConfig::default(), &monitors),
            Some(&mon_1080p)
        );
    }

    #[test]
    fn section_order_normalization_dedups_and_completes() {
        let mut cfg = AppConfig {
            section_order: vec![
                DashboardSection::WishlistDeals,
                DashboardSection::Games,
                DashboardSection::WishlistDeals,
                DashboardSection::Screenshots,
            ],
            favorite_friend_ids: vec![
                76_561_198_000_000_001,
                42, // invalid SteamID64
                76_561_198_000_000_001,
                76_561_198_000_000_002,
            ],
            anchor_margin_px: 250,
            ..AppConfig::default()
        };
        cfg.normalize();

        let defaults = DashboardSection::default_order();
        assert_eq!(cfg.section_order.len(), defaults.len());
        assert_eq!(cfg.section_order[0], DashboardSection::WishlistDeals);
        assert_eq!(cfg.section_order[1], DashboardSection::Games);
        assert_eq!(cfg.section_order[2], DashboardSection::Screenshots);
        for sec in defaults {
            assert_eq!(
                cfg.section_order.iter().filter(|&&s| s == sec).count(),
                1,
                "expected section {sec:?} exactly once"
            );
        }
        assert_eq!(
            cfg.favorite_friend_ids,
            vec![76_561_198_000_000_001, 76_561_198_000_000_002]
        );
        assert_eq!(cfg.anchor_margin_px, MAX_ANCHOR_MARGIN_PX);
    }

    #[test]
    fn compute_window_size_handles_dock_and_vertical() {
        let vertical = AppConfig::default();
        let (vw, vh) = compute_window_size(&vertical);
        assert_eq!(vw, 500.0);
        assert_eq!(vh, compute_window_height(&vertical));

        let dock = AppConfig {
            layout_mode: LayoutMode::HorizontalDock,
            ..AppConfig::default()
        };
        assert_eq!(
            compute_window_size(&dock),
            (DOCK_WINDOW_WIDTH, DOCK_WINDOW_HEIGHT)
        );
    }

    #[test]
    fn new_fields_default_on_legacy_toml() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "steam_id64 = \"76561197960435530\"\nrefresh_interval_mins = 20\n",
        )
        .unwrap();

        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.accent_theme, AccentTheme::Coral);
        assert_eq!(loaded.layout_mode, LayoutMode::VerticalBento);
        assert_eq!(loaded.section_order, DashboardSection::default_order());
        assert_eq!(loaded.monitor_index, None);
        assert_eq!(loaded.monitor_anchor, MonitorAnchor::Free);
        assert_eq!(loaded.anchor_margin_px, DEFAULT_ANCHOR_MARGIN_PX);
        assert_eq!(loaded.quick_peek_hotkey, QuickPeekHotkey::AltShiftS);
        assert_eq!(loaded.store_region, StoreCurrencyRegion::Ua);
        assert!(loaded.steam_install_path_override.is_empty());
        assert!(!loaded.quick_launch_installed_only);
        assert!(loaded.show_now_playing_banner);
        assert!(loaded.show_downloads_card);
        assert!(loaded.show_concurrent_players);
        assert!(loaded.show_xp_ring);
        assert!(loaded.show_streak_and_heatmap);
        assert!(!loaded.show_wishlist_deals);
        assert!(!loaded.show_game_news);
        assert!(!loaded.show_rare_achievements);
        assert!(!loaded.show_screenshots_strip);
        assert!(loaded.notify_enabled);
        assert!(loaded.notify_friend_online);
        assert!(loaded.notify_friend_in_game);
        assert!(loaded.notify_wishlist_sale);
        assert!(!loaded.notify_favorites_only);
        assert!(loaded.favorite_friend_ids.is_empty());
        assert_eq!(loaded.custom_window_height, None);
        assert_eq!(loaded.custom_dock_width, None);
        assert_eq!(
            loaded.monitor_height_percent,
            DEFAULT_MONITOR_HEIGHT_PERCENT
        );
    }
}
