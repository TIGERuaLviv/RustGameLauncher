//! Integration tests for Steam Web API client, auth/privacy disambiguation,
//! >100 friend chunking, tiered CDN fallback, API key redaction, and SQLite sync worker.

use std::sync::{Arc, Mutex};

use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use steam_pulse::api::{HttpSteamApi, SteamApi, SteamApiError};
use steam_pulse::config::AppConfig;
use steam_pulse::db::PulseDb;
use steam_pulse::models::{AchievementProgress, FriendsListState};
use steam_pulse::worker::{
    decode_circular_avatar, decode_square_cover, perform_sync_once, resolve_game_cover_bytes,
};

const TEST_KEY: &str = "SECRET_TEST_KEY_0123456789ABCDEF";
const TEST_SID: u64 = 76_561_197_960_435_530;

fn sample_png_bytes(w: u32, h: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = Rgba([((x * 7) % 255) as u8, ((y * 11) % 255) as u8, 180, 255]);
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::Png).unwrap();
    cursor.into_inner()
}

fn test_config(sid: u64) -> AppConfig {
    AppConfig {
        steam_api_key: TEST_KEY.to_owned(),
        steam_id64: sid.to_string(),
        ..Default::default()
    }
}

#[tokio::test]
async fn full_sync_once_populates_dashboard_and_records_deltas() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", TEST_SID.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "players": [{
                    "steamid": TEST_SID.to_string(),
                    "communityvisibilitystate": 3,
                    "personaname": "Ferris_Tester",
                    "avatarfull": format!("{}/avatar.png", server.uri()),
                    "personastate": 1,
                    "gameid": "1145350",
                    "gameextrainfo": "Hades II"
                }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetSteamLevel/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "player_level": 42 }
        })))
        .mount(&server)
        .await;

    // 4 recent games -> total 2w sum MUST include all 4, cards take top 3.
    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetRecentlyPlayedGames/v1/"))
        .and(query_param("count", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "total_count": 4,
                "games": [
                    { "appid": 1145350, "name": "Hades II", "playtime_2weeks": 600, "playtime_forever": 2000, "img_icon_url": "abc" },
                    { "appid": 1245620, "name": "Elden Ring", "playtime_2weeks": 300, "playtime_forever": 4000, "img_icon_url": "def" },
                    { "appid": 1091500, "name": "Cyberpunk 2077", "playtime_2weeks": 180, "playtime_forever": 1500, "img_icon_url": "ghi" },
                    { "appid": 730, "name": "Counter-Strike 2", "playtime_2weeks": 60, "playtime_forever": 8000, "img_icon_url": "jkl" }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetOwnedGames/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "game_count": 2,
                "games": [
                    { "appid": 730, "name": "Counter-Strike 2", "playtime_forever": 8000, "rtime_last_played": 1700000000, "img_icon_url": "jkl", "capsule_filename": "cs2_cap.png" },
                    { "appid": 1145350, "name": "Hades II", "playtime_forever": 2000, "rtime_last_played": 1700000100, "img_icon_url": "abc" }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .and(query_param("appid", "1145350"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "playerstats": {
                "success": true,
                "achievements": [
                    { "apiname": "A1", "achieved": 1 },
                    { "apiname": "A2", "achieved": 0 }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .and(query_param("appid", "1245620"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "playerstats": { "error": "Profile is not public", "success": false }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .and(query_param("appid", "1091500"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "playerstats": { "error": "Requested app has no stats", "success": false }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "friendslist": {
                "friends": [
                    { "steamid": "76561198000000001", "relationship": "friend" },
                    { "steamid": "76561198000000002", "relationship": "friend" }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", "76561198000000001,76561198000000002"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "players": [
                    { "steamid": "76561198000000001", "personaname": "OfflinePal", "personastate": 0 },
                    { "steamid": "76561198000000002", "personaname": "Alex", "personastate": 1, "gameid": "730", "gameextrainfo": "Counter-Strike 2" }
                ]
            }
        })))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    let dir = TempDir::new().unwrap();
    let db = Arc::new(Mutex::new(
        PulseDb::open(&dir.path().join("test.db")).unwrap(),
    ));
    let cfg = test_config(TEST_SID);

    let (dash, warnings) = perform_sync_once(&cfg, &api, Some(&db)).await.unwrap();
    assert!(warnings.is_empty());
    assert_eq!(dash.profile.persona_name, "Ferris_Tester");
    assert_eq!(dash.profile.steam_level, Some(42));
    assert_eq!(dash.last_3_games.len(), 3);
    assert_eq!(dash.total_playtime_2weeks_mins, 1140); // 600 + 300 + 180 + 60
    assert_eq!(dash.playtime_legend.len(), 3);
    assert_eq!(
        dash.last_3_games[0].achievements,
        AchievementProgress::Available {
            unlocked: 1,
            total: 2
        }
    );
    assert_eq!(
        dash.last_3_games[1].achievements,
        AchievementProgress::UnavailablePrivate
    );
    assert_eq!(
        dash.last_3_games[2].achievements,
        AchievementProgress::NoneForGame
    );
    assert_eq!(
        dash.friends,
        FriendsListState::Loaded {
            total_online: 1,
            top_friends: vec![steam_pulse::models::FriendSummary {
                steam_id64: 76_561_198_000_000_002,
                persona_name: "Alex".to_owned(),
                avatar_url: String::new(),
                persona_state: steam_pulse::models::PersonaState::Online,
                current_game_id: Some(730),
                current_game_name: Some("Counter-Strike 2".to_owned()),
            }]
        }
    );
    // Quick launch auto-populated top 2 owned games sorted by playtime_forever DESC
    assert_eq!(dash.quick_launch.len(), 9);
    assert_eq!(dash.quick_launch[0].as_ref().unwrap().app_id, 730);
    assert_eq!(dash.quick_launch[1].as_ref().unwrap().app_id, 1_145_350);
    assert!(dash.quick_launch[2].is_none());

    // Offline cache persisted in SQLite
    let cached = db.lock().unwrap().get_cached_dashboard(TEST_SID).unwrap();
    assert_eq!(cached, Some(dash));
}

#[tokio::test]
async fn owned_games_401_html_and_other_403_html_are_invalid_api_key() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetOwnedGames/v1/"))
        .respond_with(ResponseTemplate::new(401).set_body_raw(
            "<html><h1>Unauthorized</h1>Access is denied. Please verify your <pre>key=</pre> parameter.</html>",
            "text/html; charset=UTF-8",
        ))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(403).set_body_raw(
            "<html><h1>Forbidden</h1>Access is denied. Please verify your <pre>key=</pre> parameter.</html>",
            "text/html; charset=UTF-8",
        ))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    assert_eq!(
        api.fetch_owned_games(TEST_KEY, TEST_SID).await,
        Err(SteamApiError::InvalidApiKey)
    );
    assert_eq!(
        api.fetch_friends(TEST_KEY, TEST_SID).await,
        Err(SteamApiError::InvalidApiKey)
    );
}

#[tokio::test]
async fn private_friends_401_json_and_private_game_details_200_empty_obj() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(
            ResponseTemplate::new(401)
                .insert_header("content-type", "application/json")
                .set_body_string("{}"),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetRecentlyPlayedGames/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"response":{}}"#))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetOwnedGames/v1/"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"response":{"game_count":0}}"#),
        )
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    assert_eq!(
        api.fetch_friends(TEST_KEY, TEST_SID).await.unwrap(),
        FriendsListState::Private
    );
    assert_eq!(
        api.fetch_recent_games(TEST_KEY, TEST_SID).await,
        Err(SteamApiError::PrivateGameDetails)
    );
    // Public account with 0 games must return Ok(vec![]), NOT PrivateGameDetails.
    assert_eq!(
        api.fetch_owned_games(TEST_KEY, TEST_SID).await.unwrap(),
        Vec::new()
    );
}

#[tokio::test]
async fn rate_limited_429_parses_retry_after_and_friends_chunk_over_100() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetSteamLevel/v1/"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "37")
                .set_body_string("Too Many Requests"),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", TEST_SID.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "players": [{ "steamid": TEST_SID.to_string(), "personaname": "Me", "personastate": 1 }] }
        })))
        .mount(&server)
        .await;

    // 105 friends -> must split into 2 batches (100 + 5)
    let friends: Vec<_> = (0..105_u64)
        .map(|i| {
            serde_json::json!({
                "steamid": (76_561_198_000_000_000_u64 + i).to_string(),
                "relationship": "friend"
            })
        })
        .collect();
    let batch1_ids: Vec<String> = (0..100_u64)
        .map(|i| (76_561_198_000_000_000_u64 + i).to_string())
        .collect();
    let batch2_ids: Vec<String> = (100..105_u64)
        .map(|i| (76_561_198_000_000_000_u64 + i).to_string())
        .collect();

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "friendslist": { "friends": friends }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", batch1_ids.join(",")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "players": [{ "steamid": "76561198000000001", "personaname": "One", "personastate": 1 }] }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", batch2_ids.join(",")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "players": [{ "steamid": "76561198000000104", "personaname": "Gamer104", "personastate": 1, "gameextrainfo": "Rust" }] }
        })))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();

    // Check rate limited store appdetails as well
    Mock::given(method("GET"))
        .and(path("/api/appdetails"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "12"))
        .mount(&server)
        .await;

    assert_eq!(
        api.resolve_store_header_image(999).await,
        Err(SteamApiError::RateLimited {
            retry_after_secs: Some(12)
        })
    );

    // Friend batching: Gamer104 (in-game) must be sorted ahead of One (online)
    match api.fetch_friends(TEST_KEY, TEST_SID).await.unwrap() {
        FriendsListState::Loaded {
            total_online,
            top_friends,
        } => {
            assert_eq!(total_online, 2);
            assert_eq!(top_friends[0].persona_name, "Gamer104");
            assert_eq!(top_friends[1].persona_name, "One");
        }
        other => panic!("expected Loaded friends, got {other:?}"),
    }
}

#[tokio::test]
async fn tiered_cdn_fallback_uses_store_appdetails_and_caches_url() {
    let server = MockServer::start().await;
    let png = sample_png_bytes(64, 32);

    // Unhashed CDN URLs return 404 (newer 2025/2026 app behavior)
    Mock::given(method("GET"))
        .and(path("/store_item_assets/steam/apps/4030830/header.jpg"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/store_item_assets/steam/apps/4030830/library_600x900.jpg",
        ))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    // Store appdetails returns hashed URL
    let hashed_url = format!("{}/hashed/header_alt_0.png", server.uri());
    Mock::given(method("GET"))
        .and(path("/api/appdetails"))
        .and(query_param("appids", "4030830"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "4030830": {
                "success": true,
                "data": { "header_image": hashed_url }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/hashed/header_alt_0.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(png.clone()),
        )
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    let db = Arc::new(Mutex::new(PulseDb::open_in_memory().unwrap()));

    let bytes = resolve_game_cover_bytes(4_030_830, None, "", &api, Some(&db))
        .await
        .expect("should resolve via Store appdetails fallback");
    assert_eq!(bytes, png);

    // Resolved URL persisted permanently in SQLite
    let stored_url = db
        .lock()
        .unwrap()
        .get_resolved_asset_url(4_030_830)
        .unwrap();
    assert_eq!(stored_url, Some(hashed_url));

    // Image decoding helpers produce exact dimensions and circular transparent corners
    let (cw, ch, cover_rgba) = decode_square_cover(&bytes, 64).unwrap();
    assert_eq!((cw, ch, cover_rgba.len()), (64, 64, 64 * 64 * 4));

    let (aw, ah, avatar_rgba) = decode_circular_avatar(&bytes, 48).unwrap();
    assert_eq!((aw, ah), (48, 48));
    // Corner pixel (0,0) must be fully transparent due to circular mask
    assert_eq!(avatar_rgba[3], 0);
}

#[tokio::test]
async fn network_error_never_leaks_api_key() {
    // Closed local port guarantees connection error
    let api = HttpSteamApi::with_base_urls(
        "http://127.0.0.1:1",
        "http://127.0.0.1:1",
        "http://127.0.0.1:1",
    )
    .unwrap();
    let err = api.fetch_owned_games(TEST_KEY, TEST_SID).await.unwrap_err();
    let display = err.to_string();
    let debug = format!("{err:?}");
    assert!(
        !display.contains(TEST_KEY),
        "API key leaked in Display: {display}"
    );
    assert!(
        !debug.contains(TEST_KEY),
        "API key leaked in Debug: {debug}"
    );
}

#[tokio::test]
async fn fetch_level_xp_and_concurrent_players_parse_correctly() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetBadges/v1/"))
        .and(query_param("steamid", TEST_SID.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "player_xp": 12850,
                "player_xp_needed_current_level": 12500,
                "player_xp_needed_to_level_up": 150
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetNumberOfCurrentPlayers/v1/"))
        .and(query_param("appid", "730"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "player_count": 912450, "result": 1 }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetNumberOfCurrentPlayers/v1/"))
        .and(query_param("appid", "999999"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "result": 42 }
        })))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();

    let xp = api
        .fetch_level_xp(TEST_KEY, TEST_SID)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(xp.player_xp, 12_850);
    assert_eq!(xp.xp_needed_current_level, 12_500);
    assert_eq!(xp.xp_needed_to_level_up, 150);
    assert!((xp.progress_ratio() - 0.7).abs() < 0.01);

    assert_eq!(
        api.fetch_concurrent_players(730).await.unwrap(),
        Some(912_450)
    );
    assert_eq!(api.fetch_concurrent_players(999_999).await.unwrap(), None);
}

#[tokio::test]
async fn fetch_wishlist_deals_in_uah_and_game_news_filter_and_sort() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/IWishlistService/GetWishlist/v1/"))
        .and(query_param("steamid", TEST_SID.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "items": [
                    { "appid": 100 },
                    { "appid": 200 },
                    { "appid": 300 }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/appdetails"))
        .and(query_param("appids", "100,200,300"))
        .and(query_param("cc", "ua"))
        .and(query_param("filters", "price_overview"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "100": {
                "success": true,
                "data": {
                    "price_overview": {
                        "currency": "UAH",
                        "discount_percent": 30,
                        "initial_formatted": "999₴",
                        "final_formatted": "699₴"
                    }
                }
            },
            "200": {
                "success": true,
                "data": {
                    "price_overview": {
                        "currency": "UAH",
                        "discount_percent": 0,
                        "initial_formatted": "",
                        "final_formatted": "500₴"
                    }
                }
            },
            "300": {
                "success": true,
                "data": {
                    "name": "Silksong",
                    "price_overview": {
                        "currency": "UAH",
                        "discount_percent": 50,
                        "initial_formatted": "600₴",
                        "final_formatted": "300₴"
                    }
                }
            }
        })))
        .mount(&server)
        .await;

    // Fallback basic lookup for app 100 whose price_overview omitted `name`.
    Mock::given(method("GET"))
        .and(path("/api/appdetails"))
        .and(query_param("appids", "100"))
        .and(query_param("filters", "basic"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "100": { "success": true, "data": { "name": "Hades II" } }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamNews/GetNewsForApp/v2/"))
        .and(query_param("appid", "1145350"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "appnews": {
                "newsitems": [
                    {
                        "title": "Warsong Update",
                        "url": "https://store.steampowered.com/news/app/1145350/view/1",
                        "date": 1798000000
                    },
                    {
                        "title": "Insecure link ignored",
                        "url": "http://example.com/bad",
                        "date": 1798000001
                    }
                ]
            }
        })))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();

    let deals = api.fetch_wishlist_deals(TEST_SID, "ua", 3).await.unwrap();
    assert_eq!(deals.len(), 2);
    assert_eq!(deals[0].app_id, 300);
    assert_eq!(deals[0].name, "Silksong");
    assert_eq!(deals[0].discount_percent, 50);
    assert_eq!(deals[0].currency, "UAH");
    assert_eq!(deals[1].app_id, 100);
    assert_eq!(deals[1].name, "Hades II");
    assert_eq!(deals[1].final_formatted, "699₴");

    let news = api.fetch_game_news(1_145_350, "Hades II", 3).await.unwrap();
    assert_eq!(news.len(), 1);
    assert_eq!(news[0].title, "Warsong Update");
    assert_eq!(news[0].game_name, "Hades II");
    assert_eq!(news[0].published_at_utc, 1_798_000_000);
}

#[tokio::test]
async fn fetch_achievement_details_combines_progress_schema_and_global_rarity() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .and(query_param("appid", "1145350"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "playerstats": {
                "success": true,
                "achievements": [
                    { "apiname": "ACH_COMMON", "achieved": 1, "unlocktime": 1700000100 },
                    { "apiname": "ACH_RARE", "achieved": 1, "unlocktime": 1700000200 },
                    { "apiname": "ACH_LATEST", "achieved": 1, "unlocktime": 1700000900 },
                    { "apiname": "ACH_LOCKED", "achieved": 0, "unlocktime": 0 }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetSchemaForGame/v2/"))
        .and(query_param("appid", "1145350"))
        .and(query_param("l", "english"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "game": {
                "availableGameStats": {
                    "achievements": [
                        { "name": "ACH_RARE", "displayName": "Unrivaled", "icon": "https://cdn.example/rare.jpg" },
                        { "name": "ACH_LATEST", "displayName": "Night Champion", "icon": "https://cdn.example/latest.jpg" }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
        ))
        .and(query_param("gameid", "1145350"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "achievementpercentages": {
                "achievements": [
                    { "name": "ACH_COMMON", "percent": 65.2 },
                    { "name": "ACH_RARE", "percent": 0.94 },
                    { "name": "ACH_LATEST", "percent": 14.3 }
                ]
            }
        })))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    let (progress, rarest, latest) = api
        .fetch_achievement_details(
            TEST_KEY,
            TEST_SID,
            1_145_350,
            "Hades II",
            steam_pulse::config::Language::English,
        )
        .await
        .unwrap();

    assert_eq!(
        progress,
        AchievementProgress::Available {
            unlocked: 3,
            total: 4
        }
    );
    let r = rarest.expect("rarest highlight");
    assert_eq!(r.api_name, "ACH_RARE");
    assert_eq!(r.display_name, "Unrivaled");
    assert_eq!(r.global_percent_x10, Some(9));
    assert_eq!(r.icon_url.as_deref(), Some("https://cdn.example/rare.jpg"));

    let l = latest.expect("latest highlight");
    assert_eq!(l.api_name, "ACH_LATEST");
    assert_eq!(l.display_name, "Night Champion");
    assert_eq!(l.unlock_time_utc, 1_700_000_900);
}

#[tokio::test]
async fn fetch_achievement_details_handles_string_percent_case_mismatch_and_400_private() {
    let server = MockServer::start().await;

    // Live Steam returns string percentages, mixed casing across endpoints, nonzero achieved flag,
    // and optional `name` field when schema omits an entry.
    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .and(query_param("appid", "570"))
        .and(query_param("l", "ukrainian"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "playerstats": {
                "success": true,
                "achievements": [
                    { "apiname": "ACH_FIRST", "achieved": 2, "unlocktime": 0, "name": "Перша перемога" },
                    { "apiname": "ACH_RARE", "achieved": 1, "unlocktime": 0, "name": "Рідкісний трофей" },
                    { "apiname": "ACH_LOCKED", "achieved": 0, "unlocktime": 0 }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetSchemaForGame/v2/"))
        .and(query_param("appid", "570"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "game": {
                "availableGameStats": {
                    "achievements": [
                        { "name": "ach_first", "displayName": "First Win", "icon": "https://cdn.example/first.jpg" }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
        ))
        .and(query_param("gameid", "570"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "achievementpercentages": {
                "achievements": [
                    { "name": "ach_first", "percent": "42.5" },
                    { "name": "ach_rare", "percent": "0.94000005" }
                ]
            }
        })))
        .mount(&server)
        .await;

    // HTTP 400 "Profile is not public" must classify as UnavailablePrivate.
    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .and(query_param("appid", "730"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "playerstats": { "error": "Profile is not public", "success": false }
        })))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    let (progress, rarest, latest) = api
        .fetch_achievement_details(
            TEST_KEY,
            TEST_SID,
            570,
            "Dota 2",
            steam_pulse::config::Language::Ukrainian,
        )
        .await
        .unwrap();

    assert_eq!(
        progress,
        AchievementProgress::Available {
            unlocked: 2,
            total: 3
        }
    );
    let r = rarest.expect("rarest parsed from string percent");
    assert_eq!(r.api_name, "ACH_RARE");
    assert_eq!(r.display_name, "Рідкісний трофей");
    assert_eq!(r.global_percent_x10, Some(9));

    let l = latest.expect("latest falls back to last unlocked when unlocktime is 0");
    assert_eq!(l.api_name, "ACH_RARE");

    let priv_res = api
        .fetch_achievements(TEST_KEY, TEST_SID, 730)
        .await
        .unwrap();
    assert_eq!(priv_res, AchievementProgress::UnavailablePrivate);
}

#[tokio::test]
async fn friends_refresh_summaries_without_reloading_roster() {
    let server = MockServer::start().await;
    Mock::given(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            serde_json::json!({"friendslist":{"friends":[{"steamid":"76561198000000000"}]}}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"response":{"players":[]}})),
        )
        .expect(2)
        .mount(&server)
        .await;
    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    for _ in 0..2 {
        api.fetch_friends(TEST_KEY, TEST_SID).await.unwrap();
    }
}

#[tokio::test]
async fn friends_respect_server_pause() {
    let server = MockServer::start().await;
    Mock::given(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "37"))
        .expect(1)
        .mount(&server)
        .await;
    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            api.fetch_friends(TEST_KEY, TEST_SID).await,
            Err(SteamApiError::RateLimited {
                retry_after_secs: Some(36..=37)
            })
        ));
    }
}

#[tokio::test]
async fn presence_changes_while_profile_is_still_loading() {
    use std::time::{Duration, Instant};
    use steam_pulse::worker::{WorkerHandle, WorkerToUiEvent};
    let tmp = TempDir::new().unwrap();
    let server = MockServer::start().await;
    let fid = "76561198000000000";
    Mock::given(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"friendslist":{"friends":[{"steamid":fid}]}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", TEST_SID.to_string()))
        .respond_with(ResponseTemplate::new(503).set_delay(Duration::from_secs(12)))
        .mount(&server)
        .await;
    let calls = std::sync::atomic::AtomicUsize::new(0);
    Mock::given(path("/ISteamUser/GetPlayerSummaries/v2/")).and(query_param("steamids",fid))
        .respond_with(move |_:&wiremock::Request|{
            let status=usize::from(calls.fetch_add(1,std::sync::atomic::Ordering::Relaxed)>0);
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"response":{"players":[{"steamid":fid,"personaname":"Friend","personastate":status}]}}))
        }).mount(&server).await;
    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    let mut cfg = test_config(TEST_SID);
    cfg.steam_install_path_override = tmp.path().to_string_lossy().into_owned();
    let worker = WorkerHandle::spawn(
        cfg,
        tmp.path().join("test.db"),
        Arc::new(api),
        Arc::new(|| {}),
    )
    .unwrap();
    let start = Instant::now();
    let mut changes = vec![];
    while changes.len() < 2 && start.elapsed() < Duration::from_secs(8) {
        for event in worker.drain_events() {
            if let WorkerToUiEvent::FriendsUpdated(FriendsListState::Loaded {
                total_online, ..
            }) = event
            {
                changes.push(total_online);
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    worker.cancel();
    assert_eq!(changes, [0, 1]);
    assert!(start.elapsed() >= Duration::from_secs(3));
}

#[tokio::test]
async fn rate_limit_is_scoped_to_api_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .and(query_param("key", TEST_KEY))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "60"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .and(query_param("key", "DIFFERENT_KEY_1234567890"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"friendslist":{"friends":[]}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"response":{"players":[]}})),
        )
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    assert!(matches!(
        api.fetch_friends(TEST_KEY, TEST_SID).await,
        Err(SteamApiError::RateLimited {
            retry_after_secs: Some(60)
        })
    ));
    // Old key stays paused without hitting the server again.
    assert!(matches!(
        api.fetch_friends(TEST_KEY, TEST_SID).await,
        Err(SteamApiError::RateLimited { .. })
    ));
    // Switching to a new key proceeds immediately.
    let res = api
        .fetch_friends("DIFFERENT_KEY_1234567890", TEST_SID)
        .await
        .unwrap();
    assert!(matches!(res, FriendsListState::Loaded { total_online: 0, .. }));
}

#[tokio::test]
async fn presence_pauses_when_hidden_without_notifications_and_wakes_on_show() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use steam_pulse::worker::{WorkerHandle, WorkerToUiEvent};

    let tmp = TempDir::new().unwrap();
    let server = MockServer::start().await;
    let fid = "76561198000000000";
    Mock::given(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"friendslist":{"friends":[{"steamid":fid}]}})),
        )
        .mount(&server)
        .await;
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = Arc::clone(&calls);
    Mock::given(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", fid))
        .respond_with(move |_: &wiremock::Request| {
            let status = usize::from(calls_c.fetch_add(1, Ordering::Relaxed) > 0);
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "response": { "players": [{ "steamid": fid, "personaname": "Friend", "personastate": status }] }
            }))
        })
        .mount(&server)
        .await;
    Mock::given(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", TEST_SID.to_string()))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let api = HttpSteamApi::with_base_urls(server.uri(), server.uri(), server.uri()).unwrap();
    let mut cfg = test_config(TEST_SID);
    cfg.notify_enabled = false;
    cfg.steam_install_path_override = tmp.path().to_string_lossy().into_owned();
    let worker = WorkerHandle::spawn(
        cfg,
        tmp.path().join("test.db"),
        Arc::new(api),
        Arc::new(|| {}),
    )
    .unwrap();

    // Wait for initial visible poll.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while calls.load(Ordering::Relaxed) < 1 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    // Hide to tray with notifications disabled -> polling pauses past the normal 3s interval.
    worker.set_visible(false);
    tokio::time::sleep(Duration::from_millis(3600)).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    // Returning to foreground immediately wakes presence polling and fetches updated state.
    worker.set_visible(true);
    let mut saw_online = false;
    let wake_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !saw_online && tokio::time::Instant::now() < wake_deadline {
        for event in worker.drain_events() {
            if let WorkerToUiEvent::FriendsUpdated(FriendsListState::Loaded {
                total_online: 1, ..
            }) = event
            {
                saw_online = true;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    worker.cancel();
    assert!(saw_online, "expected immediate foreground presence refresh");
}
