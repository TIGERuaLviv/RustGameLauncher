//! Serde deserialization DTOs for Steam Web API and Steam Store API responses.

use std::collections::HashMap;

use serde::Deserialize;

/// Response envelope for `ISteamUser/GetPlayerSummaries/v2`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PlayerSummariesEnvelope {
    #[serde(default)]
    pub response: PlayerSummariesResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PlayerSummariesResponse {
    #[serde(default)]
    pub players: Vec<RawPlayerSummary>,
}

/// Raw player entry from `ISteamUser/GetPlayerSummaries/v2`.
/// All optional/private fields default cleanly when omitted by Steam.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawPlayerSummary {
    #[serde(default)]
    pub steamid: String,
    #[serde(default)]
    pub communityvisibilitystate: u8,
    #[serde(default)]
    pub profilestate: Option<u8>,
    #[serde(default)]
    pub personaname: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default)]
    pub avatarmedium: String,
    #[serde(default)]
    pub avatarfull: String,
    #[serde(default)]
    pub personastate: Option<u8>,
    #[serde(default)]
    pub gameid: Option<String>,
    #[serde(default)]
    pub gameextrainfo: Option<String>,
}

/// Response envelope for `IPlayerService/GetSteamLevel/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SteamLevelEnvelope {
    #[serde(default)]
    pub response: SteamLevelResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SteamLevelResponse {
    #[serde(default)]
    pub player_level: Option<u32>,
}

/// Response envelope for `IPlayerService/GetRecentlyPlayedGames/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RecentlyPlayedEnvelope {
    #[serde(default)]
    pub response: RecentlyPlayedResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RecentlyPlayedResponse {
    /// `None` when Game Details are private (`{"response":{}}`);
    /// `Some(0)` when public with zero recently played games.
    #[serde(default)]
    pub total_count: Option<u32>,
    #[serde(default)]
    pub games: Vec<RawRecentGame>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawRecentGame {
    #[serde(default)]
    pub appid: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub playtime_2weeks: u32,
    #[serde(default)]
    pub playtime_forever: u32,
    #[serde(default)]
    pub img_icon_url: String,
}

/// Response envelope for `IPlayerService/GetOwnedGames/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OwnedGamesEnvelope {
    #[serde(default)]
    pub response: OwnedGamesResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OwnedGamesResponse {
    /// `None` when Game Details are private (`{"response":{}}`);
    /// `Some(0)` when public with zero owned games.
    #[serde(default)]
    pub game_count: Option<u32>,
    #[serde(default)]
    pub games: Vec<RawOwnedGame>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawOwnedGame {
    #[serde(default)]
    pub appid: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub playtime_forever: u32,
    #[serde(default)]
    pub playtime_2weeks: u32,
    #[serde(default)]
    pub rtime_last_played: u64,
    #[serde(default)]
    pub img_icon_url: String,
    #[serde(default)]
    pub capsule_filename: Option<String>,
    #[serde(default)]
    pub playtime_disconnected: u32,
}

/// Response envelope for `ISteamUserStats/GetPlayerAchievements/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PlayerAchievementsEnvelope {
    #[serde(default)]
    pub playerstats: Option<RawPlayerStats>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawPlayerStats {
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, rename = "gameName")]
    pub game_name: Option<String>,
    #[serde(default)]
    pub achievements: Option<Vec<RawAchievement>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawAchievement {
    #[serde(default)]
    pub apiname: String,
    #[serde(default)]
    pub achieved: u8,
    #[serde(default)]
    pub unlocktime: u64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// Response envelope for `ISteamUser/GetFriendList/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FriendListEnvelope {
    #[serde(default)]
    pub friendslist: Option<RawFriendsList>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawFriendsList {
    #[serde(default)]
    pub friends: Vec<RawFriend>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawFriend {
    #[serde(default)]
    pub steamid: String,
    #[serde(default)]
    pub relationship: String,
}

/// Response envelope for `ISteamUser/ResolveVanityURL/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ResolveVanityEnvelope {
    #[serde(default)]
    pub response: ResolveVanityResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ResolveVanityResponse {
    #[serde(default)]
    pub success: u8,
    #[serde(default)]
    pub steamid: Option<String>,
}

/// Response map for `store.steampowered.com/api/appdetails`.
pub type StoreAppDetailsMap = HashMap<String, StoreAppDetailsEntry>;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StoreAppDetailsEntry {
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub data: Option<StoreAppDetailsData>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StoreAppDetailsData {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub header_image: Option<String>,
    #[serde(default)]
    pub price_overview: Option<StorePriceOverview>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StorePriceOverview {
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub discount_percent: u8,
    #[serde(default)]
    pub initial_formatted: String,
    #[serde(default)]
    pub final_formatted: String,
}

/// Response envelope for `IPlayerService/GetBadges/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BadgesEnvelope {
    #[serde(default)]
    pub response: BadgesResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BadgesResponse {
    #[serde(default)]
    pub player_xp: Option<u32>,
    #[serde(default)]
    pub player_level: Option<u32>,
    #[serde(default)]
    pub player_xp_needed_to_level_up: Option<u32>,
    #[serde(default)]
    pub player_xp_needed_current_level: Option<u32>,
}

/// Response envelope for `ISteamUserStats/GetNumberOfCurrentPlayers/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CurrentPlayersEnvelope {
    #[serde(default)]
    pub response: CurrentPlayersResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CurrentPlayersResponse {
    #[serde(default)]
    pub player_count: Option<u32>,
    #[serde(default)]
    pub result: Option<u8>,
}

/// Response envelope for `IWishlistService/GetWishlist/v1`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WishlistEnvelope {
    #[serde(default)]
    pub response: WishlistResponse,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WishlistResponse {
    #[serde(default)]
    pub items: Vec<WishlistRawItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WishlistRawItem {
    #[serde(default)]
    pub appid: u32,
}

/// Response envelope for `ISteamNews/GetNewsForApp/v2`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AppNewsEnvelope {
    #[serde(default)]
    pub appnews: Option<RawAppNews>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawAppNews {
    #[serde(default)]
    pub newsitems: Vec<RawNewsItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawNewsItem {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub date: i64,
    #[serde(default)]
    pub feedlabel: String,
}

/// Response envelope for `ISteamUserStats/GetSchemaForGame/v2`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GameSchemaEnvelope {
    #[serde(default)]
    pub game: Option<RawGameSchema>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawGameSchema {
    #[serde(default, rename = "availableGameStats")]
    pub available_game_stats: Option<RawAvailableGameStats>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawAvailableGameStats {
    #[serde(default)]
    pub achievements: Vec<RawSchemaAchievement>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawSchemaAchievement {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "displayName")]
    pub display_name: String,
    #[serde(default)]
    pub icon: String,
}

/// Response envelope for `ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GlobalAchPercentagesEnvelope {
    #[serde(default)]
    pub achievementpercentages: Option<RawGlobalAchList>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawGlobalAchList {
    #[serde(default)]
    pub achievements: Vec<RawGlobalAchPct>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawGlobalAchPct {
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_opt_f64_or_string")]
    pub percent: Option<f64>,
}

/// Steam's `GetGlobalAchievementPercentagesForApp/v2` returns `percent` as a JSON string
/// (e.g. `"12.345"`) in live production responses, while older/mock payloads use JSON numbers.
fn deserialize_opt_f64_or_string<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OptF64OrStringVisitor;

    impl serde::de::Visitor<'_> for OptF64OrStringVisitor {
        type Value = Option<f64>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a float, integer, numeric string, or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
            Ok(value.is_finite().then_some(value))
        }

        fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
            Ok(Some(value as f64))
        }

        fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
            Ok(Some(value as f64))
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
            Ok(value.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
        }
    }

    deserializer.deserialize_any(OptF64OrStringVisitor)
}
