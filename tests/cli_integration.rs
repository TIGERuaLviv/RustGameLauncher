//! CLI entrypoint tests for `--version` and `--sync-once` against a local wiremock server.

use std::process::Command;

use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use steam_pulse::config::{AppConfig, CONFIG_FILE_NAME, save_config_atomic};

const TEST_KEY: &str = "CLI_TEST_SECRET_KEY_123456";
const TEST_SID: &str = "76561197960435530";

#[test]
fn cli_version_prints_expected_string() {
    let bin = env!("CARGO_BIN_EXE_steam-pulse");
    let output = Command::new(bin).arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.trim(),
        concat!("RustGameLauncher ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn cli_help_mentions_renderer_flag_and_env() {
    let bin = env!("CARGO_BIN_EXE_steam-pulse");
    let output = Command::new(bin).arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--renderer <glow|sw2d>"), "stdout: {stdout}");
    assert!(stdout.contains("STEAM_PULSE_RENDERER"), "stdout: {stdout}");
}

#[test]
fn cli_invalid_renderer_exits_with_code_2() {
    let bin = env!("CARGO_BIN_EXE_steam-pulse");
    let output = Command::new(bin)
        .args(["--renderer", "invalid_backend"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid renderer backend"), "stderr: {stderr}");
}

#[test]
fn cli_missing_renderer_value_exits_with_code_2() {
    let bin = env!("CARGO_BIN_EXE_steam-pulse");
    let output = Command::new(bin).arg("--renderer").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
}

#[tokio::test]
async fn cli_sync_once_prints_valid_dashboard_json_and_persists_db() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetPlayerSummaries/v2/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "players": [{
                    "steamid": TEST_SID,
                    "communityvisibilitystate": 3,
                    "personaname": "CliTester",
                    "personastate": 1
                }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetSteamLevel/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "player_level": 7 }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetRecentlyPlayedGames/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "total_count": 1,
                "games": [
                    { "appid": 1145350, "name": "Hades II", "playtime_2weeks": 120, "playtime_forever": 600 }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/IPlayerService/GetOwnedGames/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "game_count": 1,
                "games": [
                    { "appid": 1145350, "name": "Hades II", "playtime_forever": 600, "rtime_last_played": 1700000000 }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUserStats/GetPlayerAchievements/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "playerstats": {
                "success": true,
                "achievements": [{ "apiname": "A", "achieved": 1 }, { "apiname": "B", "achieved": 0 }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(401).set_body_string("{}"))
        .mount(&server)
        .await;

    let dir = TempDir::new().unwrap();
    let cfg = AppConfig {
        steam_api_key: TEST_KEY.to_owned(),
        steam_id64: TEST_SID.to_owned(),
        ..Default::default()
    };
    save_config_atomic(&dir.path().join(CONFIG_FILE_NAME), &cfg).unwrap();

    let bin = env!("CARGO_BIN_EXE_steam-pulse");
    let output = Command::new(bin)
        .args([
            "--sync-once",
            "--config-dir",
            dir.path().to_str().unwrap(),
            "--mock-api-url",
            &server.uri(),
            "--mock-store-url",
            &server.uri(),
            "--mock-cdn-url",
            &server.uri(),
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["profile"]["persona_name"], "CliTester");
    assert_eq!(json["profile"]["steam_level"], 7);
    assert_eq!(json["total_playtime_2weeks_mins"], 120);
    assert_eq!(json["friends"], "Private");
    assert!(dir.path().join("steam_pulse.db").exists());
}
