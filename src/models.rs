//! Shared domain DTOs and view-model data structures for RustGameLauncher.

use std::cmp::Ordering;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};

/// Steam persona online presence state (`GetPlayerSummaries.personastate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PersonaState {
    #[default]
    Offline,
    Online,
    Busy,
    Away,
    Snooze,
    LookingToTrade,
    LookingToPlay,
}

impl PersonaState {
    /// Maps a Steam Web API `personastate` integer (`0..=6`) to [`PersonaState`].
    /// Any unknown or out-of-range code maps safely to [`PersonaState::Offline`].
    #[must_use]
    pub const fn from_steam_code(code: u8) -> Self {
        match code {
            1 => Self::Online,
            2 => Self::Busy,
            3 => Self::Away,
            4 => Self::Snooze,
            5 => Self::LookingToTrade,
            6 => Self::LookingToPlay,
            _ => Self::Offline,
        }
    }

    /// Returns the Steam Web API integer representation (`0..=6`).
    #[must_use]
    pub const fn to_steam_code(self) -> u8 {
        match self {
            Self::Offline => 0,
            Self::Online => 1,
            Self::Busy => 2,
            Self::Away => 3,
            Self::Snooze => 4,
            Self::LookingToTrade => 5,
            Self::LookingToPlay => 6,
        }
    }

    /// Returns `true` for any non-offline presence state.
    #[must_use]
    pub const fn is_online(self) -> bool {
        !matches!(self, Self::Offline)
    }

    /// Human-readable status label for UI display.
    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Online => "Online",
            Self::Busy => "Busy",
            Self::Away => "Away",
            Self::Snooze => "Snooze",
            Self::LookingToTrade => "Looking to Trade",
            Self::LookingToPlay => "Looking to Play",
        }
    }

    /// Sorting bucket for non-in-game friends:
    /// Online/Looking* (`1`) ahead of Busy/Away/Snooze (`2`) ahead of Offline (`3`).
    #[must_use]
    pub const fn sort_priority(self) -> u8 {
        match self {
            Self::Online | Self::LookingToTrade | Self::LookingToPlay => 1,
            Self::Busy | Self::Away | Self::Snooze => 2,
            Self::Offline => 3,
        }
    }
}

/// Achievement completion status for a Steam application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AchievementProgress {
    Available { unlocked: u32, total: u32 },
    NoneForGame,
    UnavailablePrivate,
}

impl AchievementProgress {
    /// Returns rounded integer completion percentage (`0..=100`), or `None` when
    /// `total == 0`, the game has no achievements, or stats are private.
    /// Clamps `unlocked` to `total` to guard against corrupt API responses.
    #[must_use]
    pub fn percentage(&self) -> Option<u8> {
        match *self {
            Self::Available { unlocked, total } if total > 0 => {
                let clamped = unlocked.min(total);
                let pct = (u64::from(clamped) * 100 / u64::from(total)) as u8;
                Some(pct.min(100))
            }
            Self::Available { .. } | Self::NoneForGame | Self::UnavailablePrivate => None,
        }
    }

    /// Returns completion ratio in `0.0..=1.0`, or `None` when unavailable or `total == 0`.
    #[must_use]
    pub fn ratio(&self) -> Option<f32> {
        match *self {
            Self::Available { unlocked, total } if total > 0 => {
                let clamped = unlocked.min(total);
                Some((clamped as f32 / total as f32).clamp(0.0, 1.0))
            }
            Self::Available { .. } | Self::NoneForGame | Self::UnavailablePrivate => None,
        }
    }

    /// Returns `true` when achievement counts are present and `total > 0`.
    #[must_use]
    pub const fn has_achievements(&self) -> bool {
        matches!(self, Self::Available { total, .. } if *total > 0)
    }
}

/// Steam level XP progress returned by `IPlayerService/GetBadges/v1`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SteamLevelXp {
    pub player_xp: u32,
    pub xp_needed_current_level: u32,
    pub xp_needed_to_level_up: u32,
}

impl SteamLevelXp {
    /// Returns fraction of current level completed in `0.0..=1.0`.
    #[must_use]
    pub fn progress_ratio(&self) -> f32 {
        let earned = self.player_xp.saturating_sub(self.xp_needed_current_level);
        let span = earned.saturating_add(self.xp_needed_to_level_up);
        if span == 0 {
            return 0.0;
        }
        (earned as f32 / span as f32).clamp(0.0, 1.0)
    }
}

/// Authenticated user's Steam profile summary and level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerProfile {
    pub steam_id64: u64,
    pub persona_name: String,
    pub avatar_url: String,
    pub persona_state: PersonaState,
    pub community_visibility_state: u8,
    pub current_game_id: Option<u32>,
    pub current_game_name: Option<String>,
    pub steam_level: Option<u32>,
    #[serde(default)]
    pub level_xp: Option<SteamLevelXp>,
}

impl PlayerProfile {
    /// Returns `true` when Steam `communityvisibilitystate == 3` (public profile).
    #[must_use]
    pub const fn is_public(&self) -> bool {
        self.community_visibility_state == 3
    }

    /// Detects active in-game status via either game name or numeric AppID.
    #[must_use]
    pub const fn is_in_game(&self) -> bool {
        self.current_game_name.is_some() || self.current_game_id.is_some()
    }

    /// Returns `true` if persona state is non-offline or currently in a game.
    #[must_use]
    pub const fn is_online(&self) -> bool {
        self.persona_state.is_online() || self.is_in_game()
    }

    /// Concise header capsule status string.
    #[must_use]
    pub const fn status_label(&self) -> &'static str {
        if self.is_in_game() {
            if self.persona_state.is_online() {
                "Online • In-Game"
            } else {
                "In-Game"
            }
        } else {
            self.persona_state.display_label()
        }
    }
}

/// Recently played game card DTO with 2-week playtime and achievement summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentGame {
    pub app_id: u32,
    pub name: String,
    pub playtime_2weeks_mins: u32,
    pub playtime_forever_mins: u32,
    pub icon_hash: String,
    pub capsule_filename: Option<String>,
    pub achievements: AchievementProgress,
    #[serde(default)]
    pub concurrent_players: Option<u32>,
}

impl RecentGame {
    #[must_use]
    pub fn playtime_2weeks_hours(&self) -> f64 {
        f64::from(self.playtime_2weeks_mins) / 60.0
    }

    #[must_use]
    pub fn playtime_forever_hours(&self) -> f64 {
        f64::from(self.playtime_forever_mins) / 60.0
    }
}

/// Summary of an online/active Steam friend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendSummary {
    pub steam_id64: u64,
    pub persona_name: String,
    pub avatar_url: String,
    pub persona_state: PersonaState,
    pub current_game_id: Option<u32>,
    pub current_game_name: Option<String>,
}

impl FriendSummary {
    /// Detects in-game status via either `current_game_name` (including non-Steam shortcuts)
    /// or numeric `current_game_id`.
    #[must_use]
    pub const fn is_in_game(&self) -> bool {
        self.current_game_name.is_some() || self.current_game_id.is_some()
    }

    /// Friend is active/online if `persona_state != Offline` OR currently in a game.
    #[must_use]
    pub const fn is_online(&self) -> bool {
        self.persona_state.is_online() || self.is_in_game()
    }

    /// Deterministic display ordering:
    /// 1. In-game friends first (`priority = 0`)
    /// 2. Online / LookingToTrade / LookingToPlay (`priority = 1`)
    /// 3. Busy / Away / Snooze (`priority = 2`)
    /// 4. Offline (`priority = 3`)
    ///
    /// Tie-breakers: case-insensitive `persona_name`, then `steam_id64`.
    #[must_use]
    pub fn cmp_display_order(&self, other: &Self) -> Ordering {
        let p_self = if self.is_in_game() {
            0
        } else {
            self.persona_state.sort_priority()
        };
        let p_other = if other.is_in_game() {
            0
        } else {
            other.persona_state.sort_priority()
        };

        p_self
            .cmp(&p_other)
            .then_with(|| {
                self.persona_name
                    .to_lowercase()
                    .cmp(&other.persona_name.to_lowercase())
            })
            .then_with(|| self.steam_id64.cmp(&other.steam_id64))
    }

    /// Returns a formatted playing status pill label when the friend is in a game.
    #[must_use]
    pub fn playing_label(&self) -> Option<String> {
        match &self.current_game_name {
            Some(name) if !name.trim().is_empty() => Some(format!("Playing {}", name.trim())),
            _ if self.current_game_id.is_some() => Some("In-Game".to_owned()),
            _ => None,
        }
    }
}

/// Owned library game returned by `IPlayerService/GetOwnedGames`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedGame {
    pub app_id: u32,
    pub name: String,
    pub playtime_forever_mins: u32,
    pub playtime_2weeks_mins: u32,
    pub rtime_last_played: u64,
    pub icon_hash: String,
    pub capsule_filename: Option<String>,
    pub playtime_disconnected_mins: u32,
}

/// Resolved game item displayed in one slot of the Quick Launch grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickLaunchItem {
    pub app_id: u32,
    pub name: String,
    pub icon_hash: String,
    pub capsule_filename: Option<String>,
}

impl From<&OwnedGame> for QuickLaunchItem {
    fn from(game: &OwnedGame) -> Self {
        Self {
            app_id: game.app_id,
            name: game.name.clone(),
            icon_hash: game.icon_hash.clone(),
            capsule_filename: game.capsule_filename.clone(),
        }
    }
}

/// Single local calendar day bar inside the 14-day playtime history chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyPlaytimePoint {
    pub date: NaiveDate,
    pub minutes: u32,
    pub top_games: Vec<(String, u32)>,
    /// `true` when this bar was estimated from Steam's 2-week totals before local SQLite history accumulated.
    #[serde(default)]
    pub is_estimated: bool,
}

impl DailyPlaytimePoint {
    #[must_use]
    pub fn hours(&self) -> f64 {
        f64::from(self.minutes) / 60.0
    }
}

/// Rolling 14-day local playtime history (`[today - 13 ..= today]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyHistorySummary {
    /// Always 14 entries ordered oldest..=today (`[today - 13 ..= today]`).
    pub days: Vec<DailyPlaytimePoint>,
    /// Number of locally tracked days (`0..=14`) for the `"Day N/14"` indicator.
    pub tracked_days_count: u8,
}

impl DailyHistorySummary {
    /// Constructs a zero-filled 14-day window ending on `today`.
    #[must_use]
    pub fn empty_ending(today: NaiveDate) -> Self {
        let days = (0..14)
            .rev()
            .map(|offset| DailyPlaytimePoint {
                date: today - Duration::days(offset),
                minutes: 0,
                top_games: Vec::new(),
                is_estimated: false,
            })
            .collect();
        Self {
            days,
            tracked_days_count: 0,
        }
    }
}

/// Resolved state of the Friends Online card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FriendsListState {
    Loaded {
        total_online: usize,
        top_friends: Vec<FriendSummary>,
    },
    Private,
    Unavailable(String),
}

/// Single game entry inside the bottom 2-week playtime legend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaytimeLegendEntry {
    pub app_id: u32,
    pub name: String,
    pub minutes_2weeks: u32,
}

impl PlaytimeLegendEntry {
    #[must_use]
    pub fn hours_2weeks(&self) -> f64 {
        f64::from(self.minutes_2weeks) / 60.0
    }
}

/// Lightweight owned library game summary used by the Settings Steam Library Picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedGameSummary {
    pub app_id: u32,
    pub name: String,
    pub playtime_forever_mins: u32,
    pub playtime_2weeks_mins: u32,
}

/// Active Live Activity session banner payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NowPlayingSession {
    pub app_id: u32,
    pub game_name: String,
    pub started_at_utc: i64,
    #[serde(default)]
    pub concurrent_players: Option<u32>,
}

/// Discounted game from the user's Steam Wishlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WishlistDeal {
    pub app_id: u32,
    pub name: String,
    pub currency: String,
    pub discount_percent: u8,
    pub initial_formatted: String,
    pub final_formatted: String,
}

/// Official Steam news / patch announcement entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameNewsItem {
    pub app_id: u32,
    pub game_name: String,
    pub title: String,
    pub url: String,
    pub published_at_utc: i64,
}

/// Highlighted unlocked achievement (rarest or most recent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementHighlight {
    pub app_id: u32,
    pub game_name: String,
    pub api_name: String,
    pub display_name: String,
    pub icon_url: Option<String>,
    pub unlock_time_utc: i64,
    /// Global unlock percentage scaled by 10 (e.g., `9` => `0.9%`).
    pub global_percent_x10: Option<u16>,
}

/// Aggregated achievement highlights & perfect games counter.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AchievementShowcase {
    pub perfect_games_count: u32,
    #[serde(default)]
    pub highlights: Vec<AchievementHighlight>,
}

impl AchievementShowcase {
    /// Keep two candidates per ranking so changing mode needs no extra stats requests.
    pub fn consider(&mut self, candidate: AchievementHighlight) {
        use crate::config::AchievementMode::*;
        if self
            .highlights
            .iter()
            .any(|h| h.app_id == candidate.app_id && h.api_name == candidate.api_name)
        {
            return;
        }
        self.highlights.push(candidate);
        if self.highlights.len() > 6 {
            let mut keep = [usize::MAX; 6];
            let mut pos = 0;
            for mode in [Rarest, Latest, Popular] {
                for i in self.indices(mode).into_iter().flatten() {
                    keep[pos] = i;
                    pos += 1;
                }
            }
            let mut i = 0;
            self.highlights.retain(|_| {
                i += 1;
                keep.contains(&(i - 1))
            });
        }
    }

    fn indices(&self, mode: crate::config::AchievementMode) -> [Option<usize>; 2] {
        use crate::config::AchievementMode::*;
        if mode == Mixed {
            let [rare, next_rare] = self.indices(Rarest);
            let [latest, next_latest] = self.indices(Latest);
            if rare == latest {
                if next_rare.is_some() {
                    return [next_rare, latest];
                }
                return [rare, next_latest];
            }
            return [rare, latest];
        }
        let mut out = [None; 2];
        let rank = |i: usize| {
            let h = &self.highlights[i];
            let p = h.global_percent_x10.unwrap_or_default();
            let score = match mode {
                Popular => u16::MAX - p,
                Rarest => p,
                _ => 0,
            };
            (
                score,
                std::cmp::Reverse(h.unlock_time_utc),
                // Steam sometimes omits dates. Preserve the last unlocked entry as fallback.
                std::cmp::Reverse(i),
            )
        };
        for (i, h) in self.highlights.iter().enumerate() {
            if mode != Latest && h.global_percent_x10.is_none() {
                continue;
            }
            if out[0].is_none_or(|j| rank(i) < rank(j)) {
                out[1] = out[0];
                out[0] = Some(i);
            } else if out[1].is_none_or(|j| rank(i) < rank(j)) {
                out[1] = Some(i);
            }
        }
        out
    }

    pub fn tiles(
        &self,
        mode: crate::config::AchievementMode,
    ) -> [Option<&AchievementHighlight>; 2] {
        self.indices(mode)
            .map(|idx| idx.map(|i| &self.highlights[i]))
    }
}

/// 28-day heatmap, streak counters, and week-over-week delta analytics.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlaytimeAnalytics {
    #[serde(default)]
    pub monthly: [u32; 12],
    #[serde(default)]
    pub daily: [u32; 31],
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub this_week_mins: u32,
    pub prev_week_mins: u32,
    /// 28 daily entries ordered oldest..=today.
    pub heatmap_28_days: Vec<DailyPlaytimePoint>,
}

/// Desktop toast notification payload emitted by the background worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopNotification {
    pub title: String,
    pub body: String,
}

/// Connected display work-area metadata (logical/physical Win32 coords).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub is_primary: bool,
    pub work_left: i32,
    pub work_top: i32,
    pub work_right: i32,
    pub work_bottom: i32,
}

/// Complete dashboard view-model produced by background sync or Demo Mode and cached in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardData {
    pub profile: PlayerProfile,
    pub last_3_games: Vec<RecentGame>,
    pub friends: FriendsListState,
    /// Resolved visible Quick Launch slots, in configured order.
    pub quick_launch: Vec<Option<QuickLaunchItem>>,
    pub total_playtime_2weeks_mins: u32,
    /// Top 3 recent games by `playtime_2weeks`.
    pub playtime_legend: Vec<PlaytimeLegendEntry>,
    pub daily_history: DailyHistorySummary,
    pub game_details_private: bool,
    pub fetched_at_utc: i64,
    pub is_cached_stale: bool,
    /// Total number of owned games in the user's Steam library.
    #[serde(default)]
    pub total_owned_games: u32,
    /// Cumulative lifetime playtime across the user's Steam library in minutes.
    #[serde(default)]
    pub total_lifetime_playtime_mins: u32,
    /// Owned Steam library games sorted by lifetime playtime descending for Settings pickers.
    #[serde(default)]
    pub owned_games: std::sync::Arc<Vec<OwnedGameSummary>>,
    #[serde(default)]
    pub now_playing: Option<NowPlayingSession>,
    #[serde(default)]
    pub wishlist_deals: Vec<WishlistDeal>,
    #[serde(default)]
    pub game_news: Vec<GameNewsItem>,
    #[serde(default)]
    pub achievement_showcase: AchievementShowcase,
    #[serde(default)]
    pub analytics: PlaytimeAnalytics,
}

impl DashboardData {
    #[must_use]
    pub fn total_playtime_2weeks_hours(&self) -> f64 {
        f64::from(self.total_playtime_2weeks_mins) / 60.0
    }

    #[must_use]
    pub fn avg_daily_hours(&self) -> f64 {
        self.total_playtime_2weeks_hours() / 14.0
    }
}

/// Minimal per-game playtime payload passed into [`crate::db::PulseDb::record_playtime_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInput {
    pub app_id: u32,
    pub name: String,
    pub playtime_forever_mins: u32,
}

/// Visual severity for inline dismissible UI status banners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BannerSeverity {
    Info,
    Warning,
    Error,
}

/// Optional quick action button attached to a [`UiBanner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BannerAction {
    OpenSettings,
    RetrySync,
}

/// Actionable inline error, warning, or informational banner displayed in the dashboard UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiBanner {
    pub severity: BannerSeverity,
    pub title: String,
    pub detail: Option<String>,
    pub action: Option<BannerAction>,
    pub dismissible: bool,
}

impl UiBanner {
    #[must_use]
    pub fn error(
        title: impl Into<String>,
        detail: Option<String>,
        action: Option<BannerAction>,
    ) -> Self {
        Self {
            severity: BannerSeverity::Error,
            title: title.into(),
            detail,
            action,
            dismissible: true,
        }
    }

    #[must_use]
    pub fn warning(
        title: impl Into<String>,
        detail: Option<String>,
        action: Option<BannerAction>,
    ) -> Self {
        Self {
            severity: BannerSeverity::Warning,
            title: title.into(),
            detail,
            action,
            dismissible: true,
        }
    }

    #[must_use]
    pub fn info(title: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            severity: BannerSeverity::Info,
            title: title.into(),
            detail,
            action: None,
            dismissible: true,
        }
    }
}

/// Live connectivity state displayed in the widget footer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConnectionStatus {
    #[default]
    Unconfigured,
    DemoMode,
    Connecting,
    Connected,
    Refreshing,
    RateLimited {
        retry_after_secs: Option<u64>,
    },
    Offline,
    Error(String),
}

impl ConnectionStatus {
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Unconfigured => "Not Configured",
            Self::DemoMode => "Demo Mode",
            Self::Connecting => "Connecting...",
            Self::Connected => "Steam Web API",
            Self::Refreshing => "Refreshing...",
            Self::RateLimited { .. } => "Rate Limited",
            Self::Offline => "Offline",
            Self::Error(_) => "API Error",
        }
    }

    #[must_use]
    pub const fn is_healthy(&self) -> bool {
        matches!(self, Self::Connected | Self::Refreshing)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn showcase_keeps_distinct_rankings_across_games() {
        use crate::config::AchievementMode::*;
        let mut picks = AchievementShowcase::default();
        for id in 1..=100 {
            let item = AchievementHighlight {
                app_id: id,
                game_name: String::new(),
                api_name: "WIN".into(),
                display_name: String::new(),
                icon_url: None,
                unlock_time_utc: id.into(),
                global_percent_x10: (id != 100).then_some(id as u16),
            };
            picks.consider(item.clone());
            picks.consider(item);
            assert!(picks.highlights.len() <= 6);
        }
        let ids = |mode| picks.tiles(mode).map(|h| h.unwrap().app_id);
        assert_eq!(ids(Mixed), [1, 100]);
        assert_eq!(ids(Latest), [100, 99]);
        assert_eq!(ids(Rarest), [1, 2]);
        assert_eq!(ids(Popular), [99, 98]);
        for h in &mut picks.highlights {
            h.global_percent_x10 = None;
        }
        assert_eq!(picks.tiles(Popular), [None, None]);
        assert_eq!(picks.tiles(Rarest), [None, None]);
        assert_eq!(picks.tiles(Latest)[0].unwrap().app_id, 100);
    }

    use chrono::NaiveDate;

    use super::*;

    fn sample_friend(
        steam_id64: u64,
        name: &str,
        state: PersonaState,
        game_id: Option<u32>,
        game_name: Option<&str>,
    ) -> FriendSummary {
        FriendSummary {
            steam_id64,
            persona_name: name.to_owned(),
            avatar_url: String::new(),
            persona_state: state,
            current_game_id: game_id,
            current_game_name: game_name.map(str::to_owned),
        }
    }

    #[test]
    fn persona_state_roundtrips_all_valid_steam_codes() {
        let expected = [
            (0, PersonaState::Offline, false, 3),
            (1, PersonaState::Online, true, 1),
            (2, PersonaState::Busy, true, 2),
            (3, PersonaState::Away, true, 2),
            (4, PersonaState::Snooze, true, 2),
            (5, PersonaState::LookingToTrade, true, 1),
            (6, PersonaState::LookingToPlay, true, 1),
        ];
        for (code, state, online, priority) in expected {
            assert_eq!(PersonaState::from_steam_code(code), state);
            assert_eq!(state.to_steam_code(), code);
            assert_eq!(state.is_online(), online);
            assert_eq!(state.sort_priority(), priority);
        }
    }

    #[test]
    fn persona_state_unknown_codes_map_safely_to_offline() {
        assert_eq!(PersonaState::from_steam_code(7), PersonaState::Offline);
        assert_eq!(PersonaState::from_steam_code(255), PersonaState::Offline);
    }

    #[test]
    fn achievement_progress_percentage_and_ratio_boundaries() {
        let normal = AchievementProgress::Available {
            unlocked: 42,
            total: 50,
        };
        assert_eq!(normal.percentage(), Some(84));
        assert!((normal.ratio().unwrap() - 0.84).abs() < 1e-6);
        assert!(normal.has_achievements());

        let complete = AchievementProgress::Available {
            unlocked: 50,
            total: 50,
        };
        assert_eq!(complete.percentage(), Some(100));
        assert_eq!(complete.ratio(), Some(1.0));

        let almost_complete = AchievementProgress::Available {
            unlocked: 199,
            total: 200,
        };
        assert_eq!(almost_complete.percentage(), Some(99));

        let barely_started = AchievementProgress::Available {
            unlocked: 1,
            total: 200,
        };
        assert_eq!(barely_started.percentage(), Some(0));

        let two_hundred_complete = AchievementProgress::Available {
            unlocked: 200,
            total: 200,
        };
        assert_eq!(two_hundred_complete.percentage(), Some(100));

        let zero_unlocked = AchievementProgress::Available {
            unlocked: 0,
            total: 50,
        };
        assert_eq!(zero_unlocked.percentage(), Some(0));
        assert_eq!(zero_unlocked.ratio(), Some(0.0));

        let zero_total = AchievementProgress::Available {
            unlocked: 0,
            total: 0,
        };
        assert_eq!(zero_total.percentage(), None);
        assert_eq!(zero_total.ratio(), None);
        assert!(!zero_total.has_achievements());

        // Corrupt API response where unlocked > total must clamp safely to 100 / 1.0.
        let overflow = AchievementProgress::Available {
            unlocked: 99,
            total: 50,
        };
        assert_eq!(overflow.percentage(), Some(100));
        assert_eq!(overflow.ratio(), Some(1.0));

        assert_eq!(AchievementProgress::NoneForGame.percentage(), None);
        assert_eq!(AchievementProgress::UnavailablePrivate.percentage(), None);
    }

    #[test]
    fn friend_summary_detects_in_game_and_online_steam_quirks() {
        let non_steam_shortcut = sample_friend(
            76561198000000001,
            "Alex",
            PersonaState::Offline,
            None,
            Some("Custom Engine"),
        );
        assert!(non_steam_shortcut.is_in_game());
        assert!(non_steam_shortcut.is_online());
        assert_eq!(
            non_steam_shortcut.playing_label().as_deref(),
            Some("Playing Custom Engine")
        );

        let id_only_whitespace_name = sample_friend(
            76561198000000002,
            "Blake",
            PersonaState::Online,
            Some(730),
            Some("   "),
        );
        assert!(id_only_whitespace_name.is_in_game());
        assert_eq!(
            id_only_whitespace_name.playing_label().as_deref(),
            Some("In-Game")
        );
    }

    #[test]
    fn friend_summary_cmp_display_order_is_deterministic() {
        let mut friends = [
            sample_friend(76561198000000005, "Zara", PersonaState::Offline, None, None),
            sample_friend(76561198000000004, "bob", PersonaState::Away, None, None),
            sample_friend(76561198000000003, "Alice", PersonaState::Online, None, None),
            sample_friend(
                76561198000000002,
                "charlie",
                PersonaState::Online,
                Some(730),
                Some("Counter-Strike 2"),
            ),
            sample_friend(
                76561198000000001,
                "Charlie",
                PersonaState::Online,
                Some(1145350),
                Some("Hades II"),
            ),
        ];

        friends.sort_by(FriendSummary::cmp_display_order);

        let ids: Vec<u64> = friends.iter().map(|f| f.steam_id64).collect();
        assert_eq!(
            ids,
            vec![
                76561198000000001, // In-game, "Charlie", lower steam_id64
                76561198000000002, // In-game, "charlie", higher steam_id64
                76561198000000003, // Online
                76561198000000004, // Away
                76561198000000005, // Offline
            ]
        );
    }

    #[test]
    fn daily_history_empty_ending_produces_14_consecutive_dates() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let summary = DailyHistorySummary::empty_ending(today);

        assert_eq!(summary.tracked_days_count, 0);
        assert_eq!(summary.days.len(), 14);
        assert_eq!(
            summary.days.first().unwrap().date,
            NaiveDate::from_ymd_opt(2026, 12, 14).unwrap()
        );
        assert_eq!(summary.days.last().unwrap().date, today);
        for window in summary.days.windows(2) {
            assert_eq!((window[1].date - window[0].date).num_days(), 1);
        }
        assert!(
            summary
                .days
                .iter()
                .all(|d| d.minutes == 0 && d.top_games.is_empty())
        );
    }

    #[test]
    fn dashboard_data_json_roundtrip_preserves_exact_equality() {
        let data = crate::ui::demo_dashboard_data();
        let json = serde_json::to_string(&data).unwrap();
        let restored: DashboardData = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, data);
    }
}
