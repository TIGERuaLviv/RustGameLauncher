//! Steam Web API client trait, HTTP implementation, and auth/privacy disambiguation.

pub mod types;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[derive(Debug)]
struct Roster {
    owner: u64,
    fetched: Instant,
    batches: Arc<[String]>,
}

use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use reqwest::{Client, StatusCode};
use tokio::task::JoinSet;

use crate::config::{Language, redact_secret, redact_url_key_param};
use crate::models::{
    AchievementHighlight, AchievementProgress, AchievementShowcase, FriendSummary,
    FriendsListState, GameNewsItem, OwnedGame, PersonaState, PlayerProfile, RecentGame,
    SteamLevelXp, WishlistDeal,
};

use types::{
    AppNewsEnvelope, BadgesEnvelope, CurrentPlayersEnvelope, FriendListEnvelope,
    GameSchemaEnvelope, GlobalAchPercentagesEnvelope, OwnedGamesEnvelope,
    PlayerAchievementsEnvelope, PlayerSummariesEnvelope, RawPlayerSummary, RecentlyPlayedEnvelope,
    ResolveVanityEnvelope, SteamLevelEnvelope, StoreAppDetailsMap, WishlistEnvelope,
};

/// Default Steam Web API base URL.
pub const DEFAULT_STEAM_API_BASE_URL: &str = "https://api.steampowered.com";
/// Default Steam Store API base URL.
pub const DEFAULT_STEAM_STORE_BASE_URL: &str = "https://store.steampowered.com";
/// Default Steam CDN base URL.
pub const DEFAULT_STEAM_CDN_BASE_URL: &str = "https://shared.fastly.steamstatic.com";

const MAX_FRIEND_SUMMARY_BATCH: usize = 100;
const MAX_FRIEND_BATCH_CONCURRENCY: usize = 4;

const MAX_WISHLIST_SCAN: usize = 24;
const MAX_IMAGE_DOWNLOAD_BYTES: usize = 10 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Typed error returned by [`SteamApi`] operations.
#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum SteamApiError {
    #[error("Invalid Steam Web API key")]
    InvalidApiKey,
    #[error("Steam profile is private")]
    PrivateProfile,
    #[error("Steam Game Details are private")]
    PrivateGameDetails,
    #[error("Steam Friends List is private")]
    PrivateFriendsList,
    #[error("Steam Web API rate limit exceeded (retry after {retry_after_secs:?}s)")]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("Network offline or request timed out: {0}")]
    Network(String),
    #[error("Unexpected Steam API response: {0}")]
    InvalidResponse(String),
}

/// Async abstraction over Steam Web API, Store API, and CDN image fetches.
#[async_trait::async_trait]
pub trait SteamApi: Send + Sync {
    async fn fetch_profile(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<PlayerProfile, SteamApiError>;

    async fn fetch_recent_games(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<Vec<RecentGame>, SteamApiError>;

    async fn fetch_achievements(
        &self,
        api_key: &str,
        steam_id64: u64,
        app_id: u32,
    ) -> Result<AchievementProgress, SteamApiError>;

    async fn fetch_friends(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<FriendsListState, SteamApiError>;

    async fn fetch_owned_games(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<Vec<OwnedGame>, SteamApiError>;

    async fn resolve_store_header_image(
        &self,
        app_id: u32,
    ) -> Result<Option<String>, SteamApiError>;

    async fn download_bytes(&self, url: &str) -> Result<(Vec<u8>, String), SteamApiError>;

    fn cdn_base_url(&self) -> &str;

    /// Returns a cloned handle to the underlying shared HTTP client, if available.
    fn http_client(&self) -> Option<reqwest::Client> {
        None
    }

    /// Optional enrichment: fetches Steam level XP progress (`GetBadges/v1`).
    async fn fetch_level_xp(
        &self,
        _api_key: &str,
        _steam_id64: u64,
    ) -> Result<Option<SteamLevelXp>, SteamApiError> {
        Ok(None)
    }

    /// Optional enrichment: fetches global concurrent players (`GetNumberOfCurrentPlayers/v1`).
    async fn fetch_concurrent_players(&self, _app_id: u32) -> Result<Option<u32>, SteamApiError> {
        Ok(None)
    }

    /// Optional enrichment: fetches discounted items from the user's Steam Wishlist.
    async fn fetch_wishlist_deals(
        &self,
        _steam_id64: u64,
        _cc: &str,
        _max_deals: usize,
    ) -> Result<Vec<WishlistDeal>, SteamApiError> {
        Ok(Vec::new())
    }

    /// Optional enrichment: fetches recent official news / patch notes for `app_id`.
    async fn fetch_game_news(
        &self,
        _app_id: u32,
        _game_name: &str,
        _count: u32,
    ) -> Result<Vec<GameNewsItem>, SteamApiError> {
        Ok(Vec::new())
    }

    /// Optional enrichment: fetches achievement counts plus rarest and latest unlocked highlights.
    async fn fetch_achievement_details(
        &self,
        api_key: &str,
        steam_id64: u64,
        app_id: u32,
        game_name: &str,
        lang: Language,
    ) -> Result<
        (
            AchievementProgress,
            Option<AchievementHighlight>,
            Option<AchievementHighlight>,
        ),
        SteamApiError,
    > {
        let (progress, picks) = self
            .fetch_achievement_picks(api_key, steam_id64, app_id, game_name, lang)
            .await?;
        use crate::config::AchievementMode::*;
        Ok((
            progress,
            picks.tiles(Rarest)[0].cloned(),
            picks.tiles(Latest)[0].cloned(),
        ))
    }

    async fn fetch_achievement_picks(
        &self,
        api_key: &str,
        steam_id64: u64,
        app_id: u32,
        _game_name: &str,
        _lang: Language,
    ) -> Result<(AchievementProgress, AchievementShowcase), SteamApiError> {
        let progress = self.fetch_achievements(api_key, steam_id64, app_id).await?;
        Ok((progress, AchievementShowcase::default()))
    }
}

type RetryGate = Arc<Mutex<Option<([u8; 32], Instant)>>>;

/// Production HTTP implementation backed by `reqwest` (`rustls-tls` + `gzip`).
#[derive(Debug, Clone)]
pub struct HttpSteamApi {
    roster: Arc<Mutex<Option<Roster>>>,
    retry_at: RetryGate,
    client: Client,
    api_base_url: String,
    store_base_url: String,
    cdn_base_url: String,
}

fn key_fingerprint(secret: &str) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, secret.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

impl HttpSteamApi {
    /// Creates an [`HttpSteamApi`] pointing at Steam's live production endpoints.
    pub fn new() -> Result<Self, SteamApiError> {
        Self::with_base_urls(
            DEFAULT_STEAM_API_BASE_URL,
            DEFAULT_STEAM_STORE_BASE_URL,
            DEFAULT_STEAM_CDN_BASE_URL,
        )
    }

    /// Creates an [`HttpSteamApi`] with custom base URLs (for local mock testing / CLI flags).
    pub fn with_base_urls(
        api_base_url: impl Into<String>,
        store_base_url: impl Into<String>,
        cdn_base_url: impl Into<String>,
    ) -> Result<Self, SteamApiError> {
        let api_base_url = trim_trailing_slash(api_base_url.into());
        let store_base_url = trim_trailing_slash(store_base_url.into());
        let cdn_base_url = trim_trailing_slash(cdn_base_url.into());
        let https_only = api_base_url.starts_with("https://")
            && store_base_url.starts_with("https://")
            && cdn_base_url.starts_with("https://");
        let client = Client::builder()
            .https_only(https_only)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .pool_max_idle_per_host(2)
            .pool_idle_timeout(Duration::from_secs(30))
            .user_agent(concat!("steam-pulse/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|err| SteamApiError::Network(err.to_string()))?;

        Ok(Self {
            roster: Default::default(),
            retry_at: Default::default(),
            client,
            api_base_url,
            store_base_url,
            cdn_base_url,
        })
    }

    /// Optional helper: resolves a Steam vanity URL handle to a 64-bit SteamID64.
    pub async fn resolve_vanity_url(
        &self,
        api_key: &str,
        vanity_url: &str,
    ) -> Result<Option<u64>, SteamApiError> {
        let endpoint = format!("{}/ISteamUser/ResolveVanityURL/v1/", self.api_base_url);
        let resp = self
            .send_get(
                &endpoint,
                &[
                    ("key", api_key),
                    ("vanityurl", vanity_url),
                    ("url_type", "1"),
                ],
                api_key,
            )
            .await?;

        let (status, content_type, body) = read_response_parts(resp, api_key).await?;
        check_common_key_and_rate_limit(status, &content_type, &body, false, None)?;
        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "ResolveVanityURL returned HTTP {status}"
            )));
        }

        let env: ResolveVanityEnvelope = serde_json::from_str(&body).map_err(|err| {
            SteamApiError::InvalidResponse(format!("ResolveVanityURL JSON: {err}"))
        })?;
        if env.response.success == 1 {
            Ok(env.response.steamid.and_then(|s| s.parse::<u64>().ok()))
        } else {
            Ok(None)
        }
    }

    async fn send_get(
        &self,
        url: &str,
        query: &[(&str, &str)],
        secret_to_redact: &str,
    ) -> Result<reqwest::Response, SteamApiError> {
        let fingerprint = key_fingerprint(secret_to_redact);
        if let Some(wait) = self
            .retry_at
            .lock()
            .unwrap()
            .filter(|(stored_fp, _)| *stored_fp == fingerprint)
            .and_then(|(_, t)| t.checked_duration_since(Instant::now()))
        {
            return Err(SteamApiError::RateLimited {
                retry_after_secs: Some(wait.as_secs() + 1),
            });
        }
        let response = self
            .client
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(|err| {
                SteamApiError::Network(sanitize_error(&err.to_string(), secret_to_redact))
            })?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            let delay = Duration::from_secs(parse_retry_after(&response).unwrap_or(60).max(1));
            if let Some(t) = Instant::now().checked_add(delay) {
                let mut gate = self.retry_at.lock().unwrap();
                *gate = match *gate {
                    Some((stored_fp, existing)) if stored_fp == fingerprint => {
                        Some((fingerprint, existing.max(t)))
                    }
                    _ => Some((fingerprint, t)),
                };
            }
        }
        Ok(response)
    }

    async fn fetch_player_summaries_batch(
        &self,
        api_key: &str,
        joined: &str,
    ) -> Result<Vec<RawPlayerSummary>, SteamApiError> {
        let endpoint = format!("{}/ISteamUser/GetPlayerSummaries/v2/", self.api_base_url);
        let resp = self
            .send_get(
                &endpoint,
                &[("key", api_key), ("steamids", joined)],
                api_key,
            )
            .await?;

        let retry_after = parse_retry_after(&resp);
        let (status, content_type, body) = read_response_parts(resp, api_key).await?;
        check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)?;

        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "GetPlayerSummaries returned HTTP {status}"
            )));
        }

        let env: PlayerSummariesEnvelope = serde_json::from_str(&body).map_err(|err| {
            SteamApiError::InvalidResponse(format!("GetPlayerSummaries JSON: {err}"))
        })?;
        Ok(env.response.players)
    }

    async fn fetch_steam_level(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<Option<u32>, SteamApiError> {
        let sid = steam_id64.to_string();
        let endpoint = format!("{}/IPlayerService/GetSteamLevel/v1/", self.api_base_url);
        let resp = self
            .send_get(&endpoint, &[("key", api_key), ("steamid", &sid)], api_key)
            .await?;

        let retry_after = parse_retry_after(&resp);
        let (status, content_type, body) = read_response_parts(resp, api_key).await?;
        check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)?;

        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "GetSteamLevel returned HTTP {status}"
            )));
        }

        let env: SteamLevelEnvelope = serde_json::from_str(&body)
            .map_err(|err| SteamApiError::InvalidResponse(format!("GetSteamLevel JSON: {err}")))?;
        Ok(env.response.player_level)
    }
}

#[async_trait::async_trait]
impl SteamApi for HttpSteamApi {
    async fn fetch_profile(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<PlayerProfile, SteamApiError> {
        let ids = steam_id64.to_string();
        let (summaries_res, level_res) = tokio::join!(
            self.fetch_player_summaries_batch(api_key, &ids),
            self.fetch_steam_level(api_key, steam_id64)
        );

        let players = summaries_res?;
        let Some(mut raw) = players.into_iter().next() else {
            return Err(SteamApiError::InvalidResponse(
                "Steam profile not found for provided SteamID64".to_owned(),
            ));
        };

        // Level is non-fatal on private/unconfigured profiles, but still propagate InvalidApiKey.
        let steam_level = match level_res {
            Ok(level) => level,
            Err(SteamApiError::InvalidApiKey) => return Err(SteamApiError::InvalidApiKey),
            Err(_) => None,
        };

        let parsed_sid = raw.steamid.parse::<u64>().unwrap_or(steam_id64);
        let avatar_url = take_best_avatar(&mut raw);
        let persona_state = PersonaState::from_steam_code(raw.personastate.unwrap_or(0));
        let current_game_id = raw.gameid.as_deref().and_then(|s| s.parse::<u32>().ok());
        let current_game_name = non_empty_trimmed(raw.gameextrainfo);

        Ok(PlayerProfile {
            steam_id64: parsed_sid,
            persona_name: if raw.personaname.trim().is_empty() {
                "Steam User".to_owned()
            } else {
                raw.personaname
            },
            avatar_url,
            persona_state,
            community_visibility_state: raw.communityvisibilitystate,
            current_game_id,
            current_game_name,
            steam_level,
            level_xp: None,
        })
    }

    async fn fetch_recent_games(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<Vec<RecentGame>, SteamApiError> {
        let sid = steam_id64.to_string();
        let endpoint = format!(
            "{}/IPlayerService/GetRecentlyPlayedGames/v1/",
            self.api_base_url
        );
        // Pass count=0 so Steam returns ALL recently played games for accurate 2-week sum.
        let resp = self
            .send_get(
                &endpoint,
                &[("key", api_key), ("steamid", &sid), ("count", "0")],
                api_key,
            )
            .await?;

        let retry_after = parse_retry_after(&resp);
        let (status, content_type, body) = read_response_parts(resp, api_key).await?;
        check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)?;

        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "GetRecentlyPlayedGames returned HTTP {status}"
            )));
        }

        let env: RecentlyPlayedEnvelope = serde_json::from_str(&body).map_err(|err| {
            SteamApiError::InvalidResponse(format!("GetRecentlyPlayedGames JSON: {err}"))
        })?;

        // {"response":{}} has total_count == None (private game details),
        // distinct from public account with zero games ({"response":{"total_count":0}}).
        if env.response.total_count.is_none() && env.response.games.is_empty() {
            return Err(SteamApiError::PrivateGameDetails);
        }

        Ok(env
            .response
            .games
            .into_iter()
            .filter(|g| g.appid > 0)
            .map(|g| RecentGame {
                app_id: g.appid,
                name: if g.name.trim().is_empty() {
                    format!("App {}", g.appid)
                } else {
                    g.name
                },
                playtime_2weeks_mins: g.playtime_2weeks,
                playtime_forever_mins: g.playtime_forever,
                icon_hash: g.img_icon_url,
                capsule_filename: None,
                achievements: AchievementProgress::NoneForGame,
                concurrent_players: None,
            })
            .collect())
    }

    async fn fetch_achievements(
        &self,
        api_key: &str,
        steam_id64: u64,
        app_id: u32,
    ) -> Result<AchievementProgress, SteamApiError> {
        let sid = steam_id64.to_string();
        let aid = app_id.to_string();
        let endpoint = format!(
            "{}/ISteamUserStats/GetPlayerAchievements/v1/",
            self.api_base_url
        );
        let resp = self
            .send_get(
                &endpoint,
                &[("key", api_key), ("steamid", &sid), ("appid", &aid)],
                api_key,
            )
            .await?;

        let retry_after = parse_retry_after(&resp);
        let (status, content_type, body) = read_response_parts(resp, api_key).await?;

        // Must check HTML key error BEFORE treating 403 JSON as private achievements.
        check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)?;

        if let Some(err_progress) = classify_achievements_error_response(status, &body) {
            return Ok(err_progress);
        }
        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "GetPlayerAchievements returned HTTP {status}"
            )));
        }

        let env: PlayerAchievementsEnvelope = serde_json::from_str(&body).map_err(|err| {
            SteamApiError::InvalidResponse(format!("GetPlayerAchievements JSON: {err}"))
        })?;

        let Some(stats) = env.playerstats else {
            return Ok(AchievementProgress::NoneForGame);
        };

        if !stats.success {
            let err_lower = stats.error.unwrap_or_default().to_ascii_lowercase();
            if err_lower.contains("not public") || err_lower.contains("private") {
                return Ok(AchievementProgress::UnavailablePrivate);
            }
            return Ok(AchievementProgress::NoneForGame);
        }

        let Some(list) = stats.achievements else {
            return Ok(AchievementProgress::NoneForGame);
        };
        if list.is_empty() {
            return Ok(AchievementProgress::NoneForGame);
        }

        let total = list.len() as u32;
        let unlocked = list.iter().filter(|a| a.achieved != 0).count() as u32;
        Ok(AchievementProgress::Available { unlocked, total })
    }

    async fn fetch_friends(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<FriendsListState, SteamApiError> {
        let cached = self
            .roster
            .lock()
            .unwrap()
            .as_ref()
            .filter(|r| r.owner == steam_id64 && r.fetched.elapsed() < Duration::from_secs(60))
            .map(|r| Arc::clone(&r.batches));
        let batches = if let Some(batches) = cached {
            batches
        } else {
            let sid = steam_id64.to_string();
            let endpoint = format!("{}/ISteamUser/GetFriendList/v1/", self.api_base_url);
            let resp = self
                .send_get(
                    &endpoint,
                    &[
                        ("key", api_key),
                        ("steamid", &sid),
                        ("relationship", "friend"),
                    ],
                    api_key,
                )
                .await?;

            let retry_after = parse_retry_after(&resp);
            let (status, content_type, body) = read_response_parts(resp, api_key).await?;
            check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)?;

            // GetFriendList returns HTTP 401 (non-HTML, empty or {}) when friends list is private.
            if status == StatusCode::UNAUTHORIZED {
                return Ok(FriendsListState::Private);
            }
            if !status.is_success() {
                return Err(SteamApiError::InvalidResponse(format!(
                    "GetFriendList returned HTTP {status}"
                )));
            }

            let env: FriendListEnvelope = serde_json::from_str(&body).map_err(|err| {
                SteamApiError::InvalidResponse(format!("GetFriendList JSON: {err}"))
            })?;

            let Some(friendslist) = env.friendslist else {
                return Ok(FriendsListState::Loaded {
                    total_online: 0,
                    top_friends: Vec::new(),
                });
            };

            let mut friend_ids: Vec<u64> = friendslist
                .friends
                .into_iter()
                .filter_map(|f| f.steamid.parse::<u64>().ok())
                .collect();
            friend_ids.sort_unstable();
            friend_ids.dedup();
            // Only the ID list is stable. Every poll still fetches fresh presence.
            let batches: Arc<[String]> = friend_ids
                .chunks(MAX_FRIEND_SUMMARY_BATCH)
                .map(|chunk| {
                    chunk
                        .iter()
                        .map(u64::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect();
            *self.roster.lock().unwrap() = Some(Roster {
                owner: steam_id64,
                fetched: Instant::now(),
                batches: Arc::clone(&batches),
            });
            batches
        };

        let mut online_friends = Vec::new();
        for start in (0..batches.len()).step_by(MAX_FRIEND_BATCH_CONCURRENCY) {
            let end = (start + MAX_FRIEND_BATCH_CONCURRENCY).min(batches.len());
            if end - start == 1 {
                let batch = self
                    .fetch_player_summaries_batch(api_key, &batches[start])
                    .await?;
                append_online_friends(&mut online_friends, batch);
                continue;
            }
            let mut set = JoinSet::new();
            for idx in start..end {
                let api = self.clone();
                let key = api_key.to_owned();
                let ids = Arc::clone(&batches);
                set.spawn(async move { api.fetch_player_summaries_batch(&key, &ids[idx]).await });
            }

            while let Some(joined) = set.join_next().await {
                let batch = joined.map_err(|err| {
                    SteamApiError::Network(format!("friend summary task failed: {err}"))
                })??;
                append_online_friends(&mut online_friends, batch);
            }
        }

        online_friends.sort_by(FriendSummary::cmp_display_order);
        let total_online = online_friends.len();

        Ok(FriendsListState::Loaded {
            total_online,
            top_friends: online_friends,
        })
    }

    async fn fetch_owned_games(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<Vec<OwnedGame>, SteamApiError> {
        let sid = steam_id64.to_string();
        let endpoint = format!("{}/IPlayerService/GetOwnedGames/v1/", self.api_base_url);
        let resp = self
            .send_get(
                &endpoint,
                &[
                    ("key", api_key),
                    ("steamid", &sid),
                    ("include_appinfo", "1"),
                    ("include_played_free_games", "1"),
                    ("include_extended_appinfo", "1"),
                ],
                api_key,
            )
            .await?;

        let retry_after = parse_retry_after(&resp);
        let (status, content_type, body) = read_response_parts(resp, api_key).await?;
        // Live Steam API returns HTTP 401 HTML (not 403) for invalid key on GetOwnedGames!
        check_common_key_and_rate_limit(status, &content_type, &body, true, retry_after)?;

        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "GetOwnedGames returned HTTP {status}"
            )));
        }

        let env: OwnedGamesEnvelope = serde_json::from_str(&body)
            .map_err(|err| SteamApiError::InvalidResponse(format!("GetOwnedGames JSON: {err}")))?;

        if env.response.game_count.is_none() && env.response.games.is_empty() {
            return Err(SteamApiError::PrivateGameDetails);
        }

        Ok(env
            .response
            .games
            .into_iter()
            .filter(|g| g.appid > 0)
            .map(|g| OwnedGame {
                app_id: g.appid,
                name: if g.name.trim().is_empty() {
                    format!("App {}", g.appid)
                } else {
                    g.name
                },
                playtime_forever_mins: g.playtime_forever,
                playtime_2weeks_mins: g.playtime_2weeks,
                rtime_last_played: g.rtime_last_played,
                icon_hash: g.img_icon_url,
                capsule_filename: non_empty_trimmed(g.capsule_filename),
                playtime_disconnected_mins: g.playtime_disconnected,
            })
            .collect())
    }

    async fn resolve_store_header_image(
        &self,
        app_id: u32,
    ) -> Result<Option<String>, SteamApiError> {
        let aid = app_id.to_string();
        let endpoint = format!("{}/api/appdetails", self.store_base_url);
        let resp = self
            .client
            .get(&endpoint)
            .query(&[("appids", aid.as_str()), ("filters", "basic")])
            .send()
            .await
            .map_err(|err| SteamApiError::Network(redact_url_key_param(&err.to_string())))?;

        let status = resp.status();
        let retry_after = parse_retry_after(&resp);
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(SteamApiError::RateLimited {
                retry_after_secs: retry_after,
            });
        }
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "Store appdetails returned HTTP {status}"
            )));
        }

        let body = resp
            .text()
            .await
            .map_err(|err| SteamApiError::Network(redact_url_key_param(&err.to_string())))?;
        let parsed: StoreAppDetailsMap = serde_json::from_str(&body).map_err(|err| {
            SteamApiError::InvalidResponse(format!("Store appdetails JSON: {err}"))
        })?;

        Ok(parsed
            .get(&aid)
            .filter(|entry| entry.success)
            .and_then(|entry| entry.data.as_ref())
            .and_then(|data| non_empty_trimmed(data.header_image.clone())))
    }

    async fn download_bytes(&self, url: &str) -> Result<(Vec<u8>, String), SteamApiError> {
        let upgraded;
        let target_url =
            if self.cdn_base_url.starts_with("https://") && let Some(rest) = url.strip_prefix("http://") {
                upgraded = format!("https://{rest}");
                upgraded.as_str()
            } else {
                url
            };
        let resp = self
            .client
            .get(target_url)
            .send()
            .await
            .map_err(|err| SteamApiError::Network(redact_url_key_param(&err.to_string())))?;

        let status = resp.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(SteamApiError::RateLimited {
                retry_after_secs: parse_retry_after(&resp),
            });
        }
        if !status.is_success() {
            return Err(SteamApiError::InvalidResponse(format!(
                "Asset download returned HTTP {status}"
            )));
        }

        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_owned();

        if let Some(len) = resp.content_length()
            && len as usize > MAX_IMAGE_DOWNLOAD_BYTES
        {
            return Err(SteamApiError::InvalidResponse(format!(
                "Asset payload too large ({len} bytes)"
            )));
        }

        let initial = resp
            .content_length()
            .and_then(|n| usize::try_from(n).ok())
            .map_or(0, |n| n.min(MAX_IMAGE_DOWNLOAD_BYTES));
        let mut resp = resp;
        let mut bytes = Vec::with_capacity(initial);
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|err| SteamApiError::Network(redact_url_key_param(&err.to_string())))?
        {
            if chunk.len() > MAX_IMAGE_DOWNLOAD_BYTES - bytes.len() {
                return Err(SteamApiError::InvalidResponse(format!(
                    "Asset payload exceeded {MAX_IMAGE_DOWNLOAD_BYTES} bytes"
                )));
            }

            bytes.extend_from_slice(&chunk);
        }
        Ok((bytes, content_type))
    }

    fn cdn_base_url(&self) -> &str {
        &self.cdn_base_url
    }

    fn http_client(&self) -> Option<reqwest::Client> {
        Some(self.client.clone())
    }

    async fn fetch_level_xp(
        &self,
        api_key: &str,
        steam_id64: u64,
    ) -> Result<Option<SteamLevelXp>, SteamApiError> {
        let sid = steam_id64.to_string();
        let endpoint = format!("{}/IPlayerService/GetBadges/v1/", self.api_base_url);
        let Ok(resp) = self
            .send_get(&endpoint, &[("key", api_key), ("steamid", &sid)], api_key)
            .await
        else {
            return Ok(None);
        };
        let retry_after = parse_retry_after(&resp);
        let Ok((status, content_type, body)) = read_response_parts(resp, api_key).await else {
            return Ok(None);
        };
        if let Err(err) =
            check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)
        {
            return if matches!(err, SteamApiError::InvalidApiKey) {
                Err(err)
            } else {
                Ok(None)
            };
        }
        if !status.is_success() {
            return Ok(None);
        }
        let Ok(env) = serde_json::from_str::<BadgesEnvelope>(&body) else {
            return Ok(None);
        };
        let r = env.response;
        let (Some(player_xp), Some(xp_needed_current_level), Some(xp_needed_to_level_up)) = (
            r.player_xp,
            r.player_xp_needed_current_level,
            r.player_xp_needed_to_level_up,
        ) else {
            return Ok(None);
        };
        Ok(Some(SteamLevelXp {
            player_xp,
            xp_needed_current_level,
            xp_needed_to_level_up,
        }))
    }

    async fn fetch_concurrent_players(&self, app_id: u32) -> Result<Option<u32>, SteamApiError> {
        if app_id == 0 {
            return Ok(None);
        }
        let aid = app_id.to_string();
        let endpoint = format!(
            "{}/ISteamUserStats/GetNumberOfCurrentPlayers/v1/",
            self.api_base_url
        );
        let Ok(resp) = self
            .client
            .get(&endpoint)
            .query(&[("appid", aid.as_str())])
            .send()
            .await
        else {
            return Ok(None);
        };
        if !resp.status().is_success() {
            return Ok(None);
        }
        let Ok(body) = resp.text().await else {
            return Ok(None);
        };
        let Ok(env) = serde_json::from_str::<CurrentPlayersEnvelope>(&body) else {
            return Ok(None);
        };
        if env.response.result.unwrap_or(1) != 1 {
            return Ok(None);
        }
        Ok(env.response.player_count)
    }

    async fn fetch_wishlist_deals(
        &self,
        steam_id64: u64,
        cc: &str,
        max_deals: usize,
    ) -> Result<Vec<WishlistDeal>, SteamApiError> {
        if max_deals == 0 {
            return Ok(Vec::new());
        }
        let sid = steam_id64.to_string();
        let endpoint = format!("{}/IWishlistService/GetWishlist/v1/", self.api_base_url);
        let Ok(resp) = self
            .client
            .get(&endpoint)
            .query(&[("steamid", sid.as_str())])
            .send()
            .await
        else {
            return Ok(Vec::new());
        };
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let Ok(body) = resp.text().await else {
            return Ok(Vec::new());
        };
        let Ok(env) = serde_json::from_str::<WishlistEnvelope>(&body) else {
            return Ok(Vec::new());
        };

        let app_ids: Vec<u32> = env
            .response
            .items
            .into_iter()
            .map(|i| i.appid)
            .filter(|&id| id > 0)
            .take(MAX_WISHLIST_SCAN)
            .collect();
        if app_ids.is_empty() {
            return Ok(Vec::new());
        }

        let joined = app_ids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let store_endpoint = format!("{}/api/appdetails", self.store_base_url);
        let Ok(price_resp) = self
            .client
            .get(&store_endpoint)
            .query(&[
                ("appids", joined.as_str()),
                ("cc", cc),
                ("filters", "price_overview"),
            ])
            .send()
            .await
        else {
            return Ok(Vec::new());
        };
        if !price_resp.status().is_success() {
            return Ok(Vec::new());
        }
        let Ok(price_body) = price_resp.text().await else {
            return Ok(Vec::new());
        };
        let Ok(price_map) = serde_json::from_str::<StoreAppDetailsMap>(&price_body) else {
            return Ok(Vec::new());
        };

        let mut discounted = Vec::new();
        for app_id in app_ids {
            let key = app_id.to_string();
            let Some(data) = price_map
                .get(&key)
                .filter(|e| e.success)
                .and_then(|e| e.data.as_ref())
            else {
                continue;
            };
            let Some(po) = data.price_overview.as_ref() else {
                continue;
            };
            if po.discount_percent == 0 {
                continue;
            }
            discounted.push(WishlistDeal {
                app_id,
                name: non_empty_trimmed(data.name.clone())
                    .unwrap_or_else(|| format!("App {app_id}")),
                currency: po.currency.clone(),
                discount_percent: po.discount_percent,
                initial_formatted: po.initial_formatted.clone(),
                final_formatted: po.final_formatted.clone(),
            });
        }

        discounted.sort_by(|a, b| {
            b.discount_percent
                .cmp(&a.discount_percent)
                .then_with(|| a.app_id.cmp(&b.app_id))
        });
        discounted.truncate(max_deals);

        // Fetch human-readable names for discounted items whose price_overview omitted `name`.
        for deal in &mut discounted {
            if deal.name != format!("App {}", deal.app_id) {
                continue;
            }
            let aid = deal.app_id.to_string();
            if let Ok(resp) = self
                .client
                .get(&store_endpoint)
                .query(&[("appids", aid.as_str()), ("filters", "basic")])
                .send()
                .await
                && resp.status().is_success()
                && let Ok(text) = resp.text().await
                && let Ok(map) = serde_json::from_str::<StoreAppDetailsMap>(&text)
                && let Some(name) = map
                    .get(&aid)
                    .filter(|e| e.success)
                    .and_then(|e| e.data.as_ref())
                    .and_then(|d| non_empty_trimmed(d.name.clone()))
            {
                deal.name = name;
            }
        }

        Ok(discounted)
    }

    async fn fetch_game_news(
        &self,
        app_id: u32,
        game_name: &str,
        count: u32,
    ) -> Result<Vec<GameNewsItem>, SteamApiError> {
        if app_id == 0 || count == 0 {
            return Ok(Vec::new());
        }
        let aid = app_id.to_string();
        let cnt = count.to_string();
        let endpoint = format!("{}/ISteamNews/GetNewsForApp/v2/", self.api_base_url);
        let Ok(resp) = self
            .client
            .get(&endpoint)
            .query(&[
                ("appid", aid.as_str()),
                ("count", cnt.as_str()),
                ("maxlength", "120"),
                ("feeds", "steam_community_announcements"),
            ])
            .send()
            .await
        else {
            return Ok(Vec::new());
        };
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let Ok(body) = resp.text().await else {
            return Ok(Vec::new());
        };
        let Ok(env) = serde_json::from_str::<AppNewsEnvelope>(&body) else {
            return Ok(Vec::new());
        };
        let Some(appnews) = env.appnews else {
            return Ok(Vec::new());
        };
        Ok(appnews
            .newsitems
            .into_iter()
            .filter(|item| !item.title.trim().is_empty() && item.url.starts_with("https://"))
            .map(|item| GameNewsItem {
                app_id,
                game_name: game_name.to_owned(),
                title: item.title.trim().to_owned(),
                url: item.url.trim().to_owned(),
                published_at_utc: item.date,
            })
            .collect())
    }

    async fn fetch_achievement_picks(
        &self,
        api_key: &str,
        steam_id64: u64,
        app_id: u32,
        game_name: &str,
        lang: Language,
    ) -> Result<(AchievementProgress, AchievementShowcase), SteamApiError> {
        let sid = steam_id64.to_string();
        let aid = app_id.to_string();
        let lang_param = match lang {
            Language::Ukrainian => "ukrainian",
            Language::English => "english",
        };
        let ach_endpoint = format!(
            "{}/ISteamUserStats/GetPlayerAchievements/v1/",
            self.api_base_url
        );
        let resp = self
            .send_get(
                &ach_endpoint,
                &[
                    ("key", api_key),
                    ("steamid", &sid),
                    ("appid", &aid),
                    ("l", lang_param),
                ],
                api_key,
            )
            .await?;

        let retry_after = parse_retry_after(&resp);
        let (status, content_type, body) = read_response_parts(resp, api_key).await?;
        check_common_key_and_rate_limit(status, &content_type, &body, false, retry_after)?;

        if let Some(err_progress) = classify_achievements_error_response(status, &body) {
            return Ok((err_progress, AchievementShowcase::default()));
        }
        if !status.is_success() {
            return Ok((
                AchievementProgress::NoneForGame,
                AchievementShowcase::default(),
            ));
        }

        let Ok(env) = serde_json::from_str::<PlayerAchievementsEnvelope>(&body) else {
            return Ok((
                AchievementProgress::NoneForGame,
                AchievementShowcase::default(),
            ));
        };
        drop(body);
        let Some(stats) = env.playerstats else {
            return Ok((
                AchievementProgress::NoneForGame,
                AchievementShowcase::default(),
            ));
        };
        if !stats.success {
            let err_lower = stats.error.unwrap_or_default().to_ascii_lowercase();
            if err_lower.contains("not public") || err_lower.contains("private") {
                return Ok((
                    AchievementProgress::UnavailablePrivate,
                    AchievementShowcase::default(),
                ));
            }
            return Ok((
                AchievementProgress::NoneForGame,
                AchievementShowcase::default(),
            ));
        }
        let Some(list) = stats.achievements else {
            return Ok((
                AchievementProgress::NoneForGame,
                AchievementShowcase::default(),
            ));
        };
        if list.is_empty() {
            return Ok((
                AchievementProgress::NoneForGame,
                AchievementShowcase::default(),
            ));
        }

        let total = list.len() as u32;
        let unlocked_items: Vec<_> = list.into_iter().filter(|a| a.achieved != 0).collect();
        let unlocked = unlocked_items.len() as u32;
        let progress = AchievementProgress::Available { unlocked, total };
        if unlocked_items.is_empty() {
            return Ok((progress, AchievementShowcase::default()));
        }

        let schema_endpoint = format!("{}/ISteamUserStats/GetSchemaForGame/v2/", self.api_base_url);
        let pct_endpoint = format!(
            "{}/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
            self.api_base_url
        );

        let (schema_res, pct_res) = tokio::join!(
            self.client
                .get(&schema_endpoint)
                .query(&[("key", api_key), ("appid", aid.as_str()), ("l", lang_param)])
                .send(),
            self.client
                .get(&pct_endpoint)
                .query(&[("gameid", aid.as_str())])
                .send(),
        );

        let mut schema_map: std::collections::HashMap<String, (String, Option<String>)> =
            std::collections::HashMap::new();
        if let Ok(sresp) = schema_res
            && sresp.status().is_success()
            && let Ok(stext) = sresp.text().await
            && let Ok(senv) = serde_json::from_str::<GameSchemaEnvelope>(&stext)
            && let Some(items) = senv
                .game
                .and_then(|g| g.available_game_stats)
                .map(|s| s.achievements)
        {
            for item in items {
                let icon_url = (!item.icon.trim().is_empty()).then(|| item.icon.trim().to_owned());
                schema_map.insert(
                    item.name.to_ascii_lowercase(),
                    (item.display_name, icon_url),
                );
            }
        }

        let mut pct_map: std::collections::HashMap<String, u16> = std::collections::HashMap::new();
        if let Ok(presp) = pct_res
            && presp.status().is_success()
            && let Ok(ptext) = presp.text().await
            && let Ok(penv) = serde_json::from_str::<GlobalAchPercentagesEnvelope>(&ptext)
            && let Some(items) = penv.achievementpercentages.map(|p| p.achievements)
        {
            for item in items {
                if let Some(pct) = item.percent
                    && pct.is_finite()
                {
                    let x10 = (pct.clamp(0.0, 100.0) * 10.0).round() as u16;
                    pct_map.insert(item.name.to_ascii_lowercase(), x10);
                }
            }
        }

        let build_highlight = |ach: &crate::api::types::RawAchievement| {
            let key = ach.apiname.to_ascii_lowercase();
            let (schema_name, icon_url) = schema_map
                .get(&key)
                .cloned()
                .unwrap_or_else(|| (String::new(), None));
            let display_name = if !schema_name.trim().is_empty() {
                schema_name.trim().to_owned()
            } else if let Some(loc_name) = ach.name.as_deref().filter(|s| !s.trim().is_empty()) {
                loc_name.trim().to_owned()
            } else {
                ach.apiname.clone()
            };
            let global_percent_x10 = pct_map.get(&key).copied();
            AchievementHighlight {
                app_id,
                game_name: game_name.to_owned(),
                api_name: ach.apiname.clone(),
                display_name,
                icon_url,
                unlock_time_utc: ach.unlocktime as i64,
                global_percent_x10,
            }
        };

        let mut picks = AchievementShowcase::default();
        for item in &unlocked_items {
            picks.consider(build_highlight(item));
        }
        Ok((progress, picks))
    }
}

fn classify_achievements_error_response(
    status: StatusCode,
    body: &str,
) -> Option<AchievementProgress> {
    if status != StatusCode::FORBIDDEN && status != StatusCode::BAD_REQUEST {
        return None;
    }
    if let Ok(env) = serde_json::from_str::<PlayerAchievementsEnvelope>(body)
        && let Some(stats) = env.playerstats
    {
        let err_lower = stats.error.unwrap_or_default().to_ascii_lowercase();
        if err_lower.contains("not public") || err_lower.contains("private") {
            return Some(AchievementProgress::UnavailablePrivate);
        }
    }
    if status == StatusCode::FORBIDDEN {
        Some(AchievementProgress::UnavailablePrivate)
    } else {
        Some(AchievementProgress::NoneForGame)
    }
}

fn trim_trailing_slash(mut s: String) -> String {
    while s.ends_with('/') {
        s.pop();
    }
    s
}

fn non_empty_trimmed(opt: Option<String>) -> Option<String> {
    opt.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    })
}

fn append_online_friends(online_friends: &mut Vec<FriendSummary>, batch: Vec<RawPlayerSummary>) {
    for mut raw in batch {
        let Some(fid) = raw.steamid.parse::<u64>().ok() else {
            continue;
        };
        let avatar_url = take_best_avatar(&mut raw);
        let persona_name = if raw.personaname.trim().is_empty() {
            "Friend".to_owned()
        } else {
            raw.personaname
        };
        let friend = FriendSummary {
            steam_id64: fid,
            persona_name,
            avatar_url,
            persona_state: PersonaState::from_steam_code(raw.personastate.unwrap_or(0)),
            current_game_id: raw.gameid.as_deref().and_then(|s| s.parse::<u32>().ok()),
            current_game_name: non_empty_trimmed(raw.gameextrainfo),
        };
        if friend.is_online() {
            online_friends.push(friend);
        }
    }
}

fn take_best_avatar(raw: &mut RawPlayerSummary) -> String {
    if !raw.avatarfull.trim().is_empty() {
        std::mem::take(&mut raw.avatarfull)
    } else if !raw.avatarmedium.trim().is_empty() {
        std::mem::take(&mut raw.avatarmedium)
    } else {
        std::mem::take(&mut raw.avatar)
    }
}

fn sanitize_error(msg: &str, secret: &str) -> String {
    redact_url_key_param(&redact_secret(msg, secret))
}

fn parse_retry_after(resp: &reqwest::Response) -> Option<u64> {
    resp.headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

const MAX_API_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

async fn read_response_parts(
    mut resp: reqwest::Response,
    api_key: &str,
) -> Result<(StatusCode, String, String), SteamApiError> {
    let status = resp.status();
    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if let Some(len) = resp.content_length()
        && len as usize > MAX_API_RESPONSE_BYTES
    {
        return Err(SteamApiError::InvalidResponse(format!(
            "API response too large ({len} bytes)"
        )));
    }
    let initial = resp
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map_or(0, |n| n.min(MAX_API_RESPONSE_BYTES));
    let mut bytes = Vec::with_capacity(initial);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|err| SteamApiError::Network(sanitize_error(&err.to_string(), api_key)))?
    {
        if chunk.len() > MAX_API_RESPONSE_BYTES - bytes.len() {
            return Err(SteamApiError::InvalidResponse(format!(
                "API response exceeded {MAX_API_RESPONSE_BYTES} bytes"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    };
    Ok((status, content_type, body))
}

fn is_html_key_error(content_type: &str, body: &str) -> bool {
    let body_lower = body.to_ascii_lowercase();
    content_type.contains("text/html")
        || ((body_lower.contains("access is denied") || body_lower.contains("please verify your"))
            && body_lower.contains("key="))
        || body_lower.contains("required parameter 'key' is missing")
}

fn check_common_key_and_rate_limit(
    status: StatusCode,
    content_type: &str,
    body: &str,
    owned_games_401_is_key: bool,
    retry_after_secs: Option<u64>,
) -> Result<(), SteamApiError> {
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(SteamApiError::RateLimited { retry_after_secs });
    }
    if (status == StatusCode::FORBIDDEN || status == StatusCode::BAD_REQUEST)
        && is_html_key_error(content_type, body)
    {
        return Err(SteamApiError::InvalidApiKey);
    }
    if owned_games_401_is_key
        && status == StatusCode::UNAUTHORIZED
        && is_html_key_error(content_type, body)
    {
        return Err(SteamApiError::InvalidApiKey);
    }
    Ok(())
}
