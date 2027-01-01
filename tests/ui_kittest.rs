//! Headless `egui_kittest` UI interaction tests verifying Ukrainian default & English modes,
//! all Bento blocks, AccessKit labels, strict non-overlapping dual click zones, Friends actions,
//! Quick Launch slots, Settings modal (including live interval & language), and error banners.

use std::path::PathBuf;

use egui::Vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use steam_pulse::config::{
    AccentTheme, AppConfig, DOCK_WINDOW_HEIGHT, DOCK_WINDOW_WIDTH, DashboardSection,
    FriendClickAction, GamesDisplaySource, Language, LayoutMode, SETTINGS_MIN_WINDOW_HEIGHT,
    WidgetHeightMode, WidgetStyle, WindowPinMode, compute_window_height,
};
use steam_pulse::models::{BannerAction, ConnectionStatus, FriendsListState, UiBanner};
use steam_pulse::steam_links::SteamLink;
use steam_pulse::steam_local::{ActiveSteamDownload, SteamScreenshot};
use steam_pulse::ui::onboarding::DEMO_STEAM_ID64;
use steam_pulse::ui::settings::SettingsTab;
use steam_pulse::ui::theme::WINDOW_WIDTH;
use steam_pulse::ui::{UiIntent, UiState, demo_dashboard_data, render_root_ui};

struct TestHarnessState {
    ui: UiState,
    intents: Vec<UiIntent>,
}

fn en_config() -> AppConfig {
    AppConfig {
        language: Language::English,
        ..Default::default()
    }
}

fn make_harness(ui: UiState) -> Harness<'static, TestHarnessState> {
    let mut height = compute_window_height(ui.effective_config());
    if ui.settings_open {
        height = height.max(SETTINGS_MIN_WINDOW_HEIGHT);
    }
    make_harness_with_height(ui, height)
}

fn make_harness_with_height(ui: UiState, height: f32) -> Harness<'static, TestHarnessState> {
    Harness::builder()
        .with_size(Vec2::new(WINDOW_WIDTH, height))
        .build_ui_state(
            |ui, state| {
                let emitted = render_root_ui(ui, &mut state.ui);
                state.intents.extend(emitted);
            },
            TestHarnessState {
                ui,
                intents: Vec::new(),
            },
        )
}

#[test]
fn ukrainian_default_onboarding_renders_cyrillic_and_emits_language_and_demo() {
    let mut harness = make_harness(UiState::new(AppConfig::default()));
    harness.run();

    harness.get_by_label("Налаштувати акаунт Steam");
    harness.get_by_label("EN").click();
    harness.run();
    assert!(
        harness
            .state()
            .intents
            .contains(&UiIntent::SetLanguage(Language::English))
    );

    harness.get_by_label("Переглянути демо-дані").click();
    harness.run();
    assert!(harness.state().intents.contains(&UiIntent::EnterDemoMode));
}

#[test]
fn ukrainian_demo_dashboard_renders_all_blocks_without_missing_glyphs() {
    let mut state = UiState::new(AppConfig::default());
    state.enter_demo_mode();
    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Відкрити власний профіль Steam");
    harness.get_by_label("Змінити режим закріплення вікна");
    harness.get_by_label("Згорнути в системний трей");

    harness.get_by_label("Запустити Hades II");
    harness.get_by_label("Досягнення Hades II");
    harness.get_by_label("Друг Alex");
    harness.get_by_label("Швидкий запуск Counter-Strike 2");
    harness.get_by_label("Налаштування");
    harness.get_by_label("Оновити дані Steam");
    harness.get_by_label("Ігровий час 2026-12-27");
}

#[test]
fn ukrainian_settings_modal_and_error_banner_render_cleanly() {
    let mut state = UiState::new(AppConfig::default());
    let mut demo = demo_dashboard_data();
    demo.friends = FriendsListState::Private;
    state.dashboard = Some(demo);
    state.banners.push(UiBanner::error(
        "Невірний ключ Steam Web API",
        Some("Перевірте ключ у Налаштуваннях.".to_owned()),
        Some(BannerAction::OpenSettings),
    ));

    let mut harness = make_harness(state);
    harness.run();
    harness.get_by_label("Невірний ключ Steam Web API");
    harness.get_by_label("Список друзів приховано");
    harness.get_by_label("Виправити").click();
    harness.run();
    assert!(harness.state().intents.contains(&UiIntent::OpenSettings {
        focus_quick_launch: false
    }));

    // Verify Ukrainian settings modal (language switcher + live interval + save button)
    let mut settings_state = UiState::new(AppConfig::default());
    settings_state.enter_demo_mode();
    settings_state.open_settings(false);
    let mut settings_harness = make_harness(settings_state);
    settings_harness.run();
    settings_harness.get_by_label("Українська");
    settings_harness.get_by_label("English");
    settings_harness.get_by_label("Зберегти й закрити").click();
    settings_harness.run();
    assert!(
        settings_harness
            .state()
            .intents
            .iter()
            .any(|i| matches!(i, UiIntent::SaveSettings(_)))
    );
}

#[test]
fn onboarding_renders_and_preview_button_emits_enter_demo_mode() {
    let mut harness = make_harness(UiState::new(en_config()));
    harness.run();

    harness.get_by_label("Configure Steam Account");
    harness.get_by_label("Preview with Demo Data").click();
    harness.run();

    assert!(harness.state().intents.contains(&UiIntent::EnterDemoMode));
}

#[test]
fn demo_dashboard_renders_all_blocks_and_accesskit_labels() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    let mut harness = make_harness(state);
    harness.run();

    // Header
    harness.get_by_label("Open Own Steam Profile");
    harness.get_by_label("Cycle Window Pin Mode");
    harness.get_by_label("Minimize to System Tray");

    // Last 3 Games dual zones
    harness.get_by_label("Launch Hades II");
    harness.get_by_label("Achievements for Hades II");
    harness.get_by_label("Launch Elden Ring");
    harness.get_by_label("Achievements for Elden Ring");
    harness.get_by_label("Launch Cyberpunk 2077");
    harness.get_by_label("Achievements for Cyberpunk 2077");

    // Friends Online
    harness.get_by_label("Friend Alex");
    harness.get_by_label("Friend Yuki");
    harness.get_by_label("Friend Dmitry");
    harness.get_by_label("Friend Sofia");
    harness.get_by_label("Friend Marc");

    // Quick Launch 3x3
    harness.get_by_label("Quick Launch Counter-Strike 2");
    harness.get_by_label("Quick Launch Rust");

    // Footer
    harness.get_by_label("Open Settings");
    harness.get_by_label("Refresh Steam Data");

    // Playtime 14-day bars
    harness.get_by_label("Playtime Day 2026-12-14");
    harness.get_by_label("Playtime Day 2026-12-27");
}

#[test]
fn dual_click_zones_are_strictly_mutually_exclusive() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Launch Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents,
        vec![UiIntent::OpenSteamLink(SteamLink::RunGame(1_145_350))]
    );

    harness.state_mut().intents.clear();

    harness.get_by_label("Achievements for Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents,
        vec![UiIntent::OpenSteamLink(SteamLink::GameAchievements {
            steam_id64: DEMO_STEAM_ID64,
            app_id: 1_145_350,
        })]
    );
}

#[test]
fn profile_capsule_and_quick_launch_slots_emit_expected_intents() {
    let mut state = UiState::new(en_config());
    let mut demo = demo_dashboard_data();
    demo.quick_launch[8] = None;
    state.dashboard = Some(demo);
    state.demo_mode = true;
    state.connection_status = ConnectionStatus::DemoMode;

    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Open Own Steam Profile").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::UserProfile(
            DEMO_STEAM_ID64
        )))
    );

    harness
        .get_by_label("Quick Launch Counter-Strike 2")
        .click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::RunGame(730)))
    );

    harness.get_by_label("Quick Launch Empty Slot 9").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSettings {
            focus_quick_launch: true
        })
    );
}

#[test]
fn friend_left_click_respects_chat_and_profile_config() {
    let cfg = AppConfig {
        language: Language::English,
        friend_click_action: FriendClickAction::Chat,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();

    let mut harness = make_harness(state);
    harness.run();
    harness.get_by_label("Friend Alex").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::FriendChat(
            76_561_198_000_000_001
        )))
    );

    harness.state_mut().ui.config.friend_click_action = FriendClickAction::Profile;
    harness.run();
    harness.get_by_label("Friend Alex").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::UserProfile(
            76_561_198_000_000_001
        )))
    );
}

#[test]
fn settings_modal_saves_and_cancels_cleanly() {
    let cfg = AppConfig {
        language: Language::English,
        window_pin_mode: WindowPinMode::Normal,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();
    state.open_settings(false);

    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Settings");
    harness.get_by_label("Games").click();
    harness.run();
    harness.get_by_label("Reset to most played");
    harness.get_by_label("Apply").click();
    harness.run();
    assert!(
        harness
            .state()
            .intents
            .iter()
            .any(|i| matches!(i, UiIntent::ApplySettings(_)))
    );
    harness.get_by_label("Save and Close").click();
    harness.run();

    assert!(
        harness
            .state()
            .intents
            .iter()
            .any(|i| matches!(i, UiIntent::SaveSettings(_)))
    );

    harness.state_mut().intents.clear();
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(harness.state().intents.contains(&UiIntent::CloseSettings));
}

#[test]
fn error_banners_and_private_friends_render_cleanly() {
    let mut state = UiState::new(en_config());
    let mut demo = demo_dashboard_data();
    demo.friends = FriendsListState::Private;
    state.dashboard = Some(demo);
    state.connection_status = ConnectionStatus::Error("Invalid key".to_owned());
    state.banners.push(UiBanner::error(
        "Invalid Steam Web API Key",
        Some("Check your key in Settings.".to_owned()),
        Some(BannerAction::OpenSettings),
    ));

    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Invalid Steam Web API Key");
    harness.get_by_label("Friends list is private");
    harness.get_by_label("Fix in Settings").click();
    harness.run();
    assert!(harness.state().intents.contains(&UiIntent::OpenSettings {
        focus_quick_launch: false
    }));
}

#[test]
fn pinned_desktop_mode_locks_chrome_and_keeps_steam_actions_active() {
    let cfg = AppConfig {
        language: Language::English,
        window_pin_mode: WindowPinMode::PinToDesktop,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    let mut demo = demo_dashboard_data();
    demo.quick_launch[8] = None;
    state.dashboard = Some(demo);
    state.demo_mode = true;
    state.connection_status = ConnectionStatus::DemoMode;

    let mut harness = make_harness(state);
    harness.run();

    // Window chrome & settings controls must be hidden in locked desktop mode
    assert!(harness.query_by_label("Open Settings").is_none());
    assert!(harness.query_by_label("Refresh Steam Data").is_none());
    assert!(harness.query_by_label("Cycle Window Pin Mode").is_none());
    assert!(harness.query_by_label("Minimize to System Tray").is_none());
    assert!(
        harness
            .query_by_label("Quick Launch Empty Slot 9")
            .is_none()
    );

    // All Steam interactive actions must remain active
    harness.get_by_label("Launch Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::RunGame(1_145_350)))
    );

    harness.get_by_label("Achievements for Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::GameAchievements {
            steam_id64: DEMO_STEAM_ID64,
            app_id: 1_145_350,
        }))
    );

    harness.get_by_label("Friend Alex").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::FriendChat(
            76_561_198_000_000_001
        )))
    );

    harness
        .get_by_label("Quick Launch Counter-Strike 2")
        .click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::RunGame(730)))
    );

    harness.get_by_label("Open Own Steam Profile").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::UserProfile(
            DEMO_STEAM_ID64
        )))
    );
}

#[test]
fn widget_styles_render_cleanly_in_demo_and_settings_without_a11y_regressions() {
    // 1. Default config must use AppleFloating and render Demo mode cleanly
    let default_cfg = en_config();
    assert_eq!(default_cfg.widget_style, WidgetStyle::AppleFloating);

    let mut apple_state = UiState::new(default_cfg);
    apple_state.enter_demo_mode();
    assert_eq!(
        apple_state.effective_widget_style(),
        WidgetStyle::AppleFloating
    );
    let mut apple_harness = make_harness(apple_state);
    apple_harness.run();

    apple_harness.get_by_label("Open Own Steam Profile");
    apple_harness.get_by_label("Launch Hades II");
    apple_harness.get_by_label("Achievements for Hades II");
    apple_harness.get_by_label("Friend Alex");
    apple_harness.get_by_label("Quick Launch Counter-Strike 2");
    apple_harness.get_by_label("Playtime Day 2026-12-27");
    apple_harness.get_by_label("Open Settings");

    // 2. Settings modal exposes Widget Style toggle on the Window tab with live preview & persists choice
    apple_harness.state_mut().ui.open_settings(false);
    apple_harness.run();
    apple_harness.get_by_label("Window").click();
    apple_harness.run();
    apple_harness.get_by_label("Apple (Frameless)");
    apple_harness.get_by_label("Frosted Panel");

    let mut settings_state = UiState::new(en_config());
    settings_state.enter_demo_mode();
    settings_state.open_settings(false);
    let mut settings_harness = make_harness_with_height(settings_state, 1200.0);
    settings_harness.run();
    settings_harness.get_by_label("Window").click();
    settings_harness.run();
    settings_harness.get_by_label("Frosted Panel").click();
    settings_harness.run();
    assert_eq!(
        settings_harness.state().ui.effective_widget_style(),
        WidgetStyle::FrostedPanel
    );
    settings_harness.get_by_label("Save and Close").click();
    settings_harness.run();
    assert!(settings_harness.state().intents.iter().any(|intent| {
        matches!(
            intent,
            UiIntent::SaveSettings(cfg) if cfg.widget_style == WidgetStyle::FrostedPanel
        )
    }));

    // 3. FrostedPanel renders Demo mode cleanly with all core AccessKit labels intact
    let frosted_cfg = AppConfig {
        language: Language::English,
        widget_style: WidgetStyle::FrostedPanel,
        ..Default::default()
    };
    let mut frosted_state = UiState::new(frosted_cfg);
    frosted_state.enter_demo_mode();
    assert_eq!(
        frosted_state.effective_widget_style(),
        WidgetStyle::FrostedPanel
    );
    let mut frosted_harness = make_harness(frosted_state);
    frosted_harness.run();

    frosted_harness.get_by_label("Open Own Steam Profile");
    frosted_harness.get_by_label("Launch Hades II");
    frosted_harness.get_by_label("Achievements for Hades II");
    frosted_harness.get_by_label("Friend Alex");
    frosted_harness.get_by_label("Quick Launch Counter-Strike 2");
    frosted_harness.get_by_label("Playtime Day 2026-12-27");
    frosted_harness.get_by_label("Open Settings");

    // 4. Ukrainian Settings also exposes localized Widget Style labels on the Вікно tab
    let mut uk_state = UiState::new(AppConfig::default());
    uk_state.enter_demo_mode();
    uk_state.open_settings(false);
    let mut uk_harness = make_harness(uk_state);
    uk_harness.run();
    uk_harness.get_by_label("Вікно").click();
    uk_harness.run();
    uk_harness.get_by_label("Apple (без рамки)");
    uk_harness.get_by_label("Суцільне скло");
}

#[test]
fn tabbed_settings_navigation_library_picker_metrics_and_height_presets() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    state.open_settings(false);

    let mut harness = make_harness_with_height(state, 1040.0);
    harness.run();

    // Default tab is Account
    assert_eq!(
        harness.state().ui.settings_draft.active_tab,
        SettingsTab::Account
    );
    harness.get_by_label("Account");
    harness.get_by_label("Games");
    harness.get_by_label("Metrics");
    harness.get_by_label("Window");
    harness.get_by_label("Українська");
    harness.get_by_label("English");

    // Switch to Games tab: source toggles, count toggles, Pinned Games picker, Quick Launch picker
    harness.get_by_label("Games").click();
    harness.run();
    assert_eq!(
        harness.state().ui.settings_draft.active_tab,
        SettingsTab::Games
    );
    harness.get_by_label("Recent");
    harness.get_by_label("Most Played");
    harness.get_by_label("Pinned").click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .ui
            .settings_draft
            .config
            .games_display_source,
        GamesDisplaySource::Pinned
    );
    harness.get_by_label("PINNED GAMES");
    harness.get_by_label("12").click();
    harness.run();
    assert_eq!(
        harness.state().ui.settings_draft.config.quick_launch_count,
        12
    );
    harness.get_by_label("#12");
    harness.get_all_by_label("5").next().unwrap().click();
    harness.run();
    assert_eq!(harness.state().ui.settings_draft.config.games_count, 5);
    harness.get_by_label("Reset to most played");

    // Switch to Metrics tab: toggle blocks & card/profile metrics with immediate live preview
    harness.get_by_label("Metrics").click();
    harness.run();
    assert_eq!(
        harness.state().ui.settings_draft.active_tab,
        SettingsTab::Metrics
    );
    harness.get_by_label("Steam Summary Stats Strip").click();
    harness.run();
    assert!(!harness.state().ui.effective_config().show_stats_strip);

    harness.get_by_label("Playtime Chart (2 Weeks)").click();
    harness.run();
    assert!(!harness.state().ui.effective_config().show_playtime_chart);

    harness.get_by_label("Playtime on Game Cards").click();
    harness.run();
    assert!(!harness.state().ui.effective_config().show_game_playtime);

    harness.get_by_label("Achievement Progress").click();
    harness.run();
    assert!(!harness.state().ui.effective_config().show_achievements);

    harness.get_by_label("Steam Level in Header").click();
    harness.run();
    assert!(!harness.state().ui.effective_config().show_steam_level);

    harness.get_by_label("In-game friends only").click();
    harness.run();
    assert!(harness.state().ui.effective_config().friends_in_game_only);

    // Switch to Window tab: exercise Compact / Standard / Tall presets
    harness.get_by_label("Window").click();
    harness.run();
    assert_eq!(
        harness.state().ui.settings_draft.active_tab,
        SettingsTab::Window
    );

    harness.get_by_label("Compact").click();
    harness.run();
    {
        let cfg = harness.state().ui.effective_config();
        assert_eq!(cfg.widget_height_mode, WidgetHeightMode::Compact);
        assert_eq!(cfg.games_count, 3);
        assert_eq!(cfg.friends_max_visible, 3);
        assert!(!cfg.show_stats_strip);
    }

    harness.get_by_label("Standard").click();
    harness.run();
    {
        let cfg = harness.state().ui.effective_config();
        assert_eq!(cfg.widget_height_mode, WidgetHeightMode::Standard);
        assert_eq!(cfg.games_count, 3);
        assert_eq!(cfg.friends_max_visible, 5);
        assert!(cfg.show_stats_strip);
    }

    harness.get_by_label("Tall").click();
    harness.run();
    {
        let cfg = harness.state().ui.effective_config();
        assert_eq!(cfg.widget_height_mode, WidgetHeightMode::Tall);
        assert_eq!(cfg.games_count, 5);
        assert_eq!(cfg.friends_max_visible, 7);
        assert!(cfg.show_stats_strip);
    }

    // Save emits updated Tall config
    harness.get_by_label("Save and Close").click();
    harness.run();
    assert!(harness.state().intents.iter().any(|intent| {
        matches!(
            intent,
            UiIntent::SaveSettings(cfg)
                if cfg.widget_height_mode == WidgetHeightMode::Tall
                    && cfg.games_count == 5
                    && cfg.friends_max_visible == 7
                    && !cfg.show_playtime_chart
                    && cfg.friends_in_game_only
        )
    }));

    // Opening Settings with focus_quick_launch auto-selects Games tab
    let mut focus_state = UiState::new(en_config());
    focus_state.enter_demo_mode();
    focus_state.open_settings(true);
    let mut focus_harness = make_harness(focus_state);
    focus_harness.run();
    assert_eq!(
        focus_harness.state().ui.settings_draft.active_tab,
        SettingsTab::Games
    );
}

#[test]
fn tall_mode_renders_five_games_seven_friends_and_stats_strip_cleanly() {
    let cfg = AppConfig {
        language: Language::English,
        widget_height_mode: WidgetHeightMode::Tall,
        games_count: 5,
        friends_max_visible: 7,
        show_stats_strip: true,
        show_game_playtime: true,
        show_achievements: true,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();

    let mut harness = make_harness(state);
    harness.run();

    // Steam Summary Stats Strip (4 floating Bento tiles)
    harness.get_by_label("GAMES: 148");
    harness.get_by_label("TOTAL: 2,840h");
    harness.get_by_label("2 WEEKS: 24.7h");
    harness.get_by_label("LEVEL: Lv. 42");

    // All 5 games with non-overlapping dual click zones
    for game in [
        "Hades II",
        "Elden Ring",
        "Cyberpunk 2077",
        "Baldur's Gate 3",
        "Counter-Strike 2",
    ] {
        harness.get_by_label(&format!("Launch {game}"));
        harness.get_by_label(&format!("Achievements for {game}"));
    }

    // All 7 demo friends
    for friend in ["Alex", "Yuki", "Dmitry", "Sofia", "Marc", "Elena", "Viktor"] {
        harness.get_by_label(&format!("Friend {friend}"));
    }

    // Quick Launch, Playtime Chart, and Footer remain accessible
    harness.get_by_label("Quick Launch Counter-Strike 2");
    harness.get_by_label("Playtime Day 2026-12-27");
    harness.get_by_label("Open Settings");

    // In-game-only filter hides Viktor (online, not in-game) while keeping in-game friends
    harness.state_mut().ui.config.friends_in_game_only = true;
    harness.run();
    assert!(harness.query_by_label("Friend Viktor").is_none());
    harness.get_by_label("Friend Elena");
}

#[test]
fn hiding_individual_blocks_and_card_metrics_renders_cleanly() {
    // 1. Hide Playtime Chart & Stats Strip + Achievements
    let cfg = AppConfig {
        language: Language::English,
        show_stats_strip: false,
        show_playtime_chart: false,
        show_achievements: false,
        show_steam_level: false,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();
    let mut harness = make_harness(state);
    harness.run();

    assert!(harness.query_by_label("GAMES: 148").is_none());
    assert!(harness.query_by_label("Playtime Day 2026-12-27").is_none());
    assert!(
        harness
            .query_by_label("Achievements for Hades II")
            .is_none()
    );

    // Entire game card still launches the game when achievements are hidden
    harness.get_by_label("Launch Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::RunGame(1_145_350)))
    );

    // 2. Friends-only middle row (Quick Launch hidden -> Friends full width)
    let friends_only_cfg = AppConfig {
        language: Language::English,
        show_quick_launch_block: false,
        show_friends_block: true,
        ..Default::default()
    };
    let mut friends_state = UiState::new(friends_only_cfg);
    friends_state.enter_demo_mode();
    let mut friends_harness = make_harness(friends_state);
    friends_harness.run();
    assert!(
        friends_harness
            .query_by_label("Quick Launch Counter-Strike 2")
            .is_none()
    );
    friends_harness.get_by_label("Friend Alex");

    // 3. Quick-Launch-only middle row (Friends hidden -> Quick Launch full width)
    let ql_only_cfg = AppConfig {
        language: Language::English,
        show_friends_block: false,
        show_quick_launch_block: true,
        show_games_block: false,
        ..Default::default()
    };
    let mut ql_state = UiState::new(ql_only_cfg);
    ql_state.enter_demo_mode();
    let mut ql_harness = make_harness(ql_state);
    ql_harness.run();
    assert!(ql_harness.query_by_label("Friend Alex").is_none());
    assert!(ql_harness.query_by_label("Launch Hades II").is_none());
    ql_harness.get_by_label("Quick Launch Counter-Strike 2");
    ql_harness.get_by_label("Open Settings");
}

#[test]
fn settings_window_keeps_main_dashboard_live_and_unobstructed() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();

    let mut harness = make_harness_with_height(state, 1100.0);
    harness.run();

    harness.get_by_label("Open Settings").click();
    harness.run();
    assert!(harness.state().intents.contains(&UiIntent::OpenSettings {
        focus_quick_launch: false
    }));

    harness.state_mut().intents.clear();
    harness.state_mut().ui.open_settings(false);
    harness.run();

    // In headless single-viewport mode, Settings falls back to an embedded egui::Window
    // drawn over the same canvas, so verify the main dashboard stays enabled (not disabled)
    // and live-updates immediately as Settings toggles change.
    assert!(
        !harness
            .get_by_label("Launch Hades II")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        !harness
            .get_by_label("Friend Alex")
            .accesskit_node()
            .is_disabled()
    );

    // Toggling Stats Strip inside Settings immediately updates the live main dashboard.
    harness.get_by_label("GAMES: 148");
    harness.get_by_label("Metrics").click();
    harness.run();
    harness.get_by_label("Steam Summary Stats Strip").click();
    harness.run();
    assert!(!harness.state().ui.effective_config().show_stats_strip);
    assert!(harness.query_by_label("GAMES: 148").is_none());

    // Switching to Window -> Tall preset immediately expands effective_config to 5 games & 7 friends + stats strip.
    harness.get_by_label("Window").click();
    harness.run();
    harness.get_by_label("Tall").click();
    harness.run();
    assert_eq!(
        harness.state().ui.effective_config().widget_height_mode,
        WidgetHeightMode::Tall
    );
    assert!(harness.state().ui.effective_config().show_stats_strip);
    harness.get_by_label("GAMES: 148");
    harness.get_by_label("Friend Elena");
    harness.get_by_label("Friend Viktor");
}

#[test]
fn now_playing_capsule_renders_and_emits_store_and_launch_intents() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Playing now: Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::RunGame(1_145_350)))
    );

    harness.state_mut().intents.clear();
    harness.get_by_label("Store").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::StorePage(1_145_350)))
    );
}

#[test]
fn optional_bento_cards_wishlist_news_rare_achievements_downloads_screenshots() {
    let cfg = AppConfig {
        language: Language::English,
        show_wishlist_deals: true,
        show_game_news: true,
        show_rare_achievements: true,
        show_screenshots_strip: true,
        show_games_block: false,
        show_friends_block: false,
        show_quick_launch_block: false,
        show_playtime_chart: false,
        show_stats_strip: false,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();
    state
        .local_steam
        .active_downloads
        .push(ActiveSteamDownload {
            app_id: 1_145_350,
            name: "Hades II".to_owned(),
            bytes_downloaded: 500_000_000,
            bytes_to_download: 1_000_000_000,
            bytes_staged: 0,
            bytes_to_stage: 0,
            state_flags: 1024,
            paused: false,
        });
    let shot_path = PathBuf::from("/tmp/shot1.jpg");
    state.local_steam.recent_screenshots.push(SteamScreenshot {
        app_id: 1_145_350,
        path: shot_path.clone(),
        modified_utc: 1_798_372_000,
    });

    let mut harness = make_harness_with_height(state, 900.0);
    harness.run();

    harness.get_by_label("STEAM DOWNLOADS Hades II");

    harness
        .state_mut()
        .ui
        .giveaways
        .push(steam_pulse::giveaways::Giveaway {
            title: "Free Game".into(),
            url: "https://store.epicgames.com/p/free-game".into(),
            end: 2_000_000_000,
        });
    harness.run();
    harness.get_by_label("Epic · Free Game · Claim").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenExternalUrl(
            "https://store.epicgames.com/p/free-game".into()
        ))
    );
    harness.get_by_label("DEALS & GIVEAWAYS: Hades").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::StorePage(1_145_360)))
    );

    harness
        .get_by_label("The Warsong Update v1.4 — New Boons & Ares")
        .click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenExternalUrl(
            "https://store.steampowered.com/news/app/1145350".to_owned()
        ))
    );

    harness.get_by_label("Rarest: Unrivaled (Hades II)").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::OpenSteamLink(SteamLink::GameAchievements {
            steam_id64: DEMO_STEAM_ID64,
            app_id: 1_145_350,
        }))
    );

    harness.get_by_label("RECENT SCREENSHOTS Hades II").click();
    harness.run();
    assert_eq!(
        harness.state().intents.last(),
        Some(&UiIntent::CopyImageToClipboard(shot_path))
    );
}

#[test]
fn playtime_chart_toggles_between_14d_bars_and_28d_heatmap() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    let mut harness = make_harness(state);
    harness.run();

    harness.get_by_label("Playtime Day 2026-12-27");
    harness.get_by_label("Map").click();
    harness.run();
    assert!(
        harness
            .state()
            .intents
            .contains(&UiIntent::TogglePlaytimeView)
    );

    harness.state_mut().intents.clear();
    harness.state_mut().ui.playtime_heatmap_mode = true;
    harness.run();

    harness.get_by_label("Heatmap 2026-12-27");
    assert!(harness.query_by_label("Playtime Day 2026-12-27").is_none());

    harness.get_by_label("14d").click();
    harness.run();
    assert!(
        harness
            .state()
            .intents
            .contains(&UiIntent::TogglePlaytimeView)
    );
}

#[test]
fn horizontal_dock_layout_renders_profile_quick_launch_lucky_dice_and_friends() {
    let cfg = AppConfig {
        language: Language::English,
        layout_mode: LayoutMode::HorizontalDock,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();

    let mut harness = Harness::builder()
        .with_size(Vec2::new(DOCK_WINDOW_WIDTH, DOCK_WINDOW_HEIGHT))
        .build_ui_state(
            |ui, state| {
                let emitted = render_root_ui(ui, &mut state.ui);
                state.intents.extend(emitted);
            },
            TestHarnessState {
                ui: state,
                intents: Vec::new(),
            },
        );
    harness.run();

    harness.get_by_label("Open Own Steam Profile");
    harness.get_by_label("Quick Launch Counter-Strike 2");
    harness.get_by_label("Friend Alex");
    harness.get_by_label("What to play?").click();
    harness.run();
    assert!(harness.state().intents.contains(&UiIntent::RollRandomGame));
    harness.state_mut().ui.config.show_quick_launch_block = false;
    harness.state_mut().ui.config.show_friends_block = false;
    harness.run();
    assert!(harness.query_by_label("Friend Alex").is_none());
    assert!(
        harness
            .query_by_label("Quick Launch Counter-Strike 2")
            .is_none()
    );
    assert!(harness.query_by_label("What to play?").is_none());
}

#[test]
fn settings_accent_reorder_and_notifications_exclude_break_reminder() {
    // 1. English Settings: Accent theme, section reordering, notifications, no break reminder.
    let mut en_state = UiState::new(en_config());
    en_state.enter_demo_mode();
    en_state.open_settings(false);
    let mut en_harness = make_harness_with_height(en_state, 1200.0);
    en_harness.run();

    en_harness.get_by_label("Window").click();
    en_harness.run();
    en_harness.get_by_label("● Emerald").click();
    en_harness.run();
    assert_eq!(
        en_harness.state().ui.effective_config().accent_theme,
        AccentTheme::Emerald
    );

    en_harness.get_by_label("Metrics").click();
    en_harness.run();
    let initial_first = en_harness.state().ui.effective_config().section_order[0];
    let initial_second = en_harness.state().ui.effective_config().section_order[1];
    assert_eq!(initial_first, DashboardSection::NowPlaying);
    assert_eq!(initial_second, DashboardSection::StatsStrip);

    // Click the first "Move down" button to swap index 0 and index 1.
    en_harness
        .get_all_by_label("Move down")
        .next()
        .unwrap()
        .click();
    en_harness.run();
    assert_eq!(
        en_harness.state().ui.effective_config().section_order[0],
        initial_second
    );
    assert_eq!(
        en_harness.state().ui.effective_config().section_order[1],
        initial_first
    );

    en_harness.get_by_label("Enable Windows 11 Notifications");
    en_harness.get_by_label("Friend came online");
    en_harness.get_by_label("Friend started a game");
    en_harness.get_by_label("Wishlist game on sale");
    en_harness.get_by_label("Favorite friends only (starred)");

    assert!(en_harness.query_by_label("Break reminder").is_none());
    assert!(en_harness.query_by_label("Break Reminder").is_none());
    for node in en_harness.query_all_by_role(egui::accesskit::Role::CheckBox) {
        let lbl = node
            .accesskit_node()
            .label()
            .unwrap_or_default()
            .to_lowercase();
        assert!(
            !lbl.contains("break") && !lbl.contains("перерв"),
            "unexpected break reminder checkbox found in EN: {lbl:?}"
        );
    }

    // 2. Ukrainian Settings: Notifications toggles present and strictly zero break reminder.
    let mut uk_state = UiState::new(AppConfig::default());
    uk_state.enter_demo_mode();
    uk_state.open_settings(false);
    let mut uk_harness = make_harness_with_height(uk_state, 1200.0);
    uk_harness.run();

    uk_harness.get_by_label("Метрики").click();
    uk_harness.run();
    uk_harness.get_by_label("Увімкнути сповіщення Windows 11");
    uk_harness.get_by_label("Друг зайшов у мережу");
    uk_harness.get_by_label("Друг запустив гру");
    uk_harness.get_by_label("Знижка на гру зі списку бажаного");
    uk_harness.get_by_label("Тільки для обраних друзів (зірочка)");

    for node in uk_harness.query_all_by_role(egui::accesskit::Role::CheckBox) {
        let lbl = node
            .accesskit_node()
            .label()
            .unwrap_or_default()
            .to_lowercase();
        assert!(
            !lbl.contains("break") && !lbl.contains("перерв"),
            "unexpected break reminder checkbox found in UK: {lbl:?}"
        );
    }
}

#[test]
fn window_height_fit_monitor_custom_slider_and_resize_grip_work() {
    // 1. Unlocked dashboard shows bottom resize grip and Window tab exposes Fit Monitor & Custom controls.
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    state.open_settings(false);
    let mut harness = make_harness_with_height(state, 1200.0);
    harness.run();

    harness.get_by_label("Resize Widget Height");

    harness.get_by_label("Window").click();
    harness.run();

    harness.get_by_label("Fit Monitor").click();
    harness.run();
    assert_eq!(
        harness.state().ui.effective_config().widget_height_mode,
        WidgetHeightMode::FitMonitor
    );
    harness.get_by_label("Monitor Fill:");

    harness.get_by_label("Custom").click();
    harness.run();
    assert_eq!(
        harness.state().ui.effective_config().widget_height_mode,
        WidgetHeightMode::Custom
    );
    harness.get_by_label("Height (px):");
    harness.get_by_label("Fit to Monitor").click();
    harness.run();
    assert_eq!(
        harness.state().ui.effective_config().widget_height_mode,
        WidgetHeightMode::FitMonitor
    );

    harness.get_by_label("Custom").click();
    harness.run();
    harness.get_by_label("Auto Fit Content").click();
    harness.run();
    assert_eq!(
        harness.state().ui.effective_config().widget_height_mode,
        WidgetHeightMode::Standard
    );
    assert_eq!(
        harness.state().ui.effective_config().custom_window_height,
        None
    );

    // 2. Pin-to-Desktop hides the resize grip so locked widgets cannot be dragged or resized.
    let pinned_cfg = AppConfig {
        language: Language::English,
        window_pin_mode: WindowPinMode::PinToDesktop,
        ..Default::default()
    };
    let mut pinned_state = UiState::new(pinned_cfg);
    pinned_state.enter_demo_mode();
    let mut pinned_harness = make_harness_with_height(pinned_state, 900.0);
    pinned_harness.run();
    assert!(
        pinned_harness
            .query_by_label("Resize Widget Height")
            .is_none()
    );
}

#[test]
fn achievements_showcase_single_highlight_and_100pct_ring_render_cleanly() {
    let cfg = AppConfig {
        language: Language::English,
        show_games_block: true,
        games_count: 4,
        show_rare_achievements: true,
        show_friends_block: false,
        show_quick_launch_block: false,
        show_playtime_chart: false,
        show_stats_strip: false,
        ..Default::default()
    };
    let mut state = UiState::new(cfg);
    state.enter_demo_mode();
    if let Some(d) = state.dashboard.as_mut() {
        d.achievement_showcase.highlights.truncate(1);
        if let Some(g0) = d.last_3_games.get_mut(0) {
            g0.achievements = steam_pulse::models::AchievementProgress::Available {
                unlocked: 50,
                total: 50,
            };
        }
        if let Some(g1) = d.last_3_games.get_mut(1) {
            g1.achievements = steam_pulse::models::AchievementProgress::Available {
                unlocked: 199,
                total: 200,
            };
        }
        if let Some(g2) = d.last_3_games.get_mut(2) {
            g2.achievements = steam_pulse::models::AchievementProgress::Available {
                unlocked: 0,
                total: 0,
            };
        }
    }

    let mut harness = make_harness_with_height(state, 900.0);
    harness.run();

    // Dynamic section title reflects configured 4 games.
    harness.get_by_label("LAST 4 GAMES — ACHIEVEMENT PROGRESS");
    // Single rarest highlight still renders and stays clickable with no latest highlight.
    harness.get_by_label("Rarest: Unrivaled (Hades II)");
    // 0/0 game disables achievement button action cleanly.
    let zero_ach_node = harness.get_by_label("Achievements for Cyberpunk 2077");
    assert!(zero_ach_node.accesskit_node().is_disabled());
}

#[test]
fn showcase_modes_render_two_distinct_tiles() {
    use steam_pulse::config::AchievementMode::*;
    for (mode, label) in [(Popular, "Popular"), (Latest, "Latest"), (Rarest, "Rarest")] {
        let mut state = UiState::new(AppConfig {
            language: Language::English,
            show_rare_achievements: true,
            achievement_mode: mode,
            show_games_block: false,
            show_friends_block: false,
            show_quick_launch_block: false,
            ..Default::default()
        });
        state.enter_demo_mode();
        let mut harness = make_harness_with_height(state, 1000.);
        harness.run();
        for name in ["Unrivaled", "Night's Champion"] {
            harness.get_by_label(&format!("{label}: {name} (Hades II)"));
        }
    }
}

#[test]
fn settings_select_popular_achievements() {
    let mut state = UiState::new(en_config());
    state.enter_demo_mode();
    state.open_settings(false);
    let mut harness = make_harness_with_height(state, 1200.);
    harness.run();
    harness.get_by_label("Metrics").click();
    harness.run();
    harness.get_by_label("Achievements Showcase").click();
    harness.run();
    harness.get_by_label("Order").click();
    harness.run();
    harness.get_by_label("Most popular").click();
    harness.run();
    assert_eq!(
        harness.state().ui.effective_config().achievement_mode,
        steam_pulse::config::AchievementMode::Popular
    );
}

#[test]
fn epic_slot_preserves_steam_and_launches_through_epic() {
    use steam_pulse::epic::Game;
    for dock in [false, true] {
        let mut cfg = en_config();
        cfg.epic_enabled = true;
        cfg.epic_slots[0] = "ns:item:app".into();
        if dock {
            cfg.layout_mode = steam_pulse::config::LayoutMode::HorizontalDock;
        }
        let saved = toml::to_string(&cfg).unwrap();
        let restored: AppConfig = toml::from_str(&saved).unwrap();
        assert_eq!(cfg.epic_slots, restored.epic_slots);
        let mut state = UiState::new(restored);
        state.dashboard = Some(demo_dashboard_data());
        state.connection_status = ConnectionStatus::Connected;
        state.settings_draft.epic.ready =
            Some(std::sync::Arc::new(std::sync::OnceLock::from(vec![Game {
                id: "ns:item:app".into(),
                title: "Example Game".into(),
                executable: Default::default(),
            }])));
        let mut harness = if dock {
            Harness::builder()
                .with_size(Vec2::new(DOCK_WINDOW_WIDTH, DOCK_WINDOW_HEIGHT))
                .build_ui_state(
                    |ui, state| {
                        let emitted = render_root_ui(ui, &mut state.ui);
                        state.intents.extend(emitted);
                    },
                    TestHarnessState {
                        ui: state,
                        intents: Vec::new(),
                    },
                )
        } else {
            make_harness(state)
        };
        harness.run();
        harness.get_by_label("Epic Games · Example Game").click();
        harness.run();
        assert_eq!(
            harness.state().intents.last(),
            Some(&UiIntent::LaunchEpic("ns:item:app".into()))
        );
        harness.state_mut().ui.config.epic_enabled = false;
        harness.run();
        harness.get_by_label("Quick Launch Counter-Strike 2");
    }
}

#[test]
fn epic_picker_changes_only_the_selected_slot() {
    let mut cfg = en_config();
    cfg.quick_launch_app_ids[0] = Some(730);
    let mut state = UiState::new(cfg);
    state.dashboard = Some(demo_dashboard_data());
    state.connection_status = ConnectionStatus::Connected;
    state.open_settings(true);
    state.settings_draft.epic.ready = Some(std::sync::Arc::new(std::sync::OnceLock::from(vec![
        steam_pulse::epic::Game {
            id: "ns:item:app".into(),
            title: "Example Game".into(),
            executable: Default::default(),
        },
    ])));
    let mut harness = make_harness_with_height(state, 1200.);
    harness.run();
    harness.get_by_label("Show installed Epic games").click();
    harness.run();
    harness.get_by_label("Games found • 1");
    harness.get_by_label("#1").click();
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("ExAmP".into()));
    harness.run();
    harness.get_by_label("Epic · Example Game").click();
    harness.run();
    let saved = harness.state().ui.settings_draft.to_config();
    assert_eq!(saved.epic_slots[0], "ns:item:app");
    assert_eq!(saved.quick_launch_app_ids[0], Some(730));
    harness.get_by_label("× Epic").click();
    harness.run();
    let restored = harness.state().ui.settings_draft.to_config();
    assert!(restored.epic_slots[0].is_empty());
    assert_eq!(restored.quick_launch_app_ids[0], Some(730));
}

#[test]
fn epic_friends_can_show_game_and_go_unavailable_independently_of_steam() {
    use steam_pulse::epic_presence::{Contact, Snapshot};
    let mut state = UiState::new(AppConfig {
        epic_friends: true,
        show_games_block: false,
        show_quick_launch_block: false,
        show_playtime_chart: false,
        ..en_config()
    });
    state.dashboard = Some(demo_dashboard_data());
    state.connection_status = ConnectionStatus::Connected;
    state.epic_presence = Snapshot::Visible {
        online: vec![
            Contact {
                name: "Sky".into(),
                status: "Playing Rocket League".into(),
            },
            Contact {
                name: "Leaf".into(),
                status: "Online".into(),
            },
        ],
        offline: 2,
    };
    let mut h = make_harness_with_height(state, 900.);
    h.run();
    h.get_by_label("Friend Alex");
    assert!(h.query_by_label("EPIC FRIENDS").is_none());
    h.get_by_label("Sky · Playing Rocket League");
    h.get_by_label("Leaf · Online");
    h.state_mut().ui.config.friends_in_game_only = true;
    h.run();
    h.get_by_label("Sky · Playing Rocket League");
    assert!(h.query_by_label("Leaf · Online").is_none());
    h.state_mut().ui.config.friends_in_game_only = false;
    h.state_mut().ui.epic_presence = Snapshot::Unavailable;
    h.run();
    assert!(h.query_by_label("Leaf · Online").is_none());
    h.get_by_label("Connect Epic friends. This may start the launcher.")
        .click();
    h.run();
    assert!(h.state().intents.contains(&UiIntent::ConnectEpicFriends));
    h.state_mut().ui.config.epic_friends = false;
    h.run();
    assert!(h.query_by_label("EPIC FRIENDS").is_none());
}

#[test]
fn slot_search_selects_steam_game_by_name() {
    let mut state = UiState::new(en_config());
    let mut dash = demo_dashboard_data();
    dash.owned_games = std::sync::Arc::new(vec![
        steam_pulse::models::OwnedGameSummary {
            app_id: 100,
            name: "Some Game".into(),
            playtime_forever_mins: 60,
            playtime_2weeks_mins: 0,
        },
        steam_pulse::models::OwnedGameSummary {
            app_id: 101,
            name: "Another Game".into(),
            playtime_forever_mins: 120,
            playtime_2weeks_mins: 0,
        },
    ]);
    state.dashboard = Some(dash);
    state.connection_status = ConnectionStatus::Connected;
    state.open_settings(true);
    let mut h = make_harness_with_height(state, 1200.);
    h.run();
    h.get_by_label("#1").click();
    h.run();
    h.get_by_label("Steam · Some Game (1h)");
    h.input_mut()
        .events
        .push(egui::Event::Text("anOTher".into()));
    h.run();
    assert!(h.query_by_label("Steam · Some Game (1h)").is_none());
    h.get_by_label("Steam · Another Game (2h)").click();
    h.run();
    assert_eq!(
        h.state().ui.settings_draft.to_config().quick_launch_app_ids[0],
        Some(101)
    );
}

#[test]
fn quick_launch_count_is_independent_and_pinned_epic_launches() {
    let mut config = en_config();
    config.epic_enabled = true;
    config.quick_launch_count = 12;
    config.games_display_source = GamesDisplaySource::Pinned;
    config.epic_pinned[0] = "ns:item:app".into();
    let mut state = UiState::new(config);
    state.dashboard = Some(demo_dashboard_data());
    state.connection_status = ConnectionStatus::Connected;
    state.settings_draft.epic.ready = Some(std::sync::Arc::new(std::sync::OnceLock::from(vec![
        steam_pulse::epic::Game {
            id: "ns:item:app".into(),
            title: "Example Game".into(),
            executable: Default::default(),
        },
    ])));
    let mut h = make_harness_with_height(state, 1200.);
    h.run();
    h.get_by_label("Quick Launch Empty Slot 12");
    h.get_by_label("Epic Games · Example Game").click();
    h.run();
    assert!(
        h.state()
            .intents
            .contains(&UiIntent::LaunchEpic("ns:item:app".into()))
    );
    h.state_mut().ui.config.quick_launch_count = 3;
    h.run();
    h.get_by_label("Friend Marc");
    assert!(h.query_by_label("Quick Launch Empty Slot 12").is_none());
}

#[test]
fn diagnostics_ram_label_fits_at_100_125_and_150_scaling() {
    use steam_pulse::app::{ProcessRamCounters, format_diagnostics, format_process_ram};
    use steam_pulse::ui::settings::SETTINGS_WINDOW_WIDTH;

    let mib = 1_048_576_usize;
    let ex2_ram = format_process_ram(Some(ProcessRamCounters {
        private_ws_bytes: Some(124 * mib + 819 * 1024),
        total_ws_bytes: 218 * mib + 409 * 1024,
        commit_bytes: 235 * mib + 614 * 1024,
    }));
    let ex_ram = format_process_ram(Some(ProcessRamCounters {
        private_ws_bytes: None,
        total_ws_bytes: 218 * mib + 409 * 1024,
        commit_bytes: 235 * mib + 614 * 1024,
    }));

    for &scale in &[1.0_f32, 1.25, 1.5] {
        for lang in [Language::English, Language::Ukrainian] {
            for ram in [&ex2_ram, &ex_ram] {
                let diag = format_diagnostics(lang, ram, 12 * 1_048_576, "23:59:59");
                let checkbox_label = if lang == Language::Ukrainian {
                    "Підписані оновлення з GitHub під час запуску"
                } else {
                    "Signed GitHub updates on startup"
                };

                // Check 1: OS DPI scaling (`pixels_per_point`).
                let mut state = UiState::new(AppConfig {
                    language: lang,
                    ..Default::default()
                });
                state.enter_demo_mode();
                state.open_settings(false);
                state.settings_draft.diagnostics = diag.clone();
                let mut h = Harness::builder()
                    .with_size(Vec2::new(SETTINGS_WINDOW_WIDTH, 900.0))
                    .with_pixels_per_point(scale)
                    .build_ui_state(
                        |ui, state| {
                            let emitted = render_root_ui(ui, &mut state.ui);
                            state.intents.extend(emitted);
                        },
                        TestHarnessState {
                            ui: state,
                            intents: Vec::new(),
                        },
                    );
                h.run();
                let diag_rect = h.get_by_label(diag.as_str()).rect();
                let checkbox_rect = h.get_by_label(checkbox_label).rect();
                assert!(
                    diag_rect.width() > 0.0 && diag_rect.height() > 0.0,
                    "empty diagnostics rect at scale={scale} lang={lang:?}"
                );
                assert!(
                    diag_rect.max.x <= SETTINGS_WINDOW_WIDTH + 0.5,
                    "diagnostics overflowed horizontally at scale={scale} lang={lang:?}: {diag_rect:?}"
                );
                assert!(
                    diag_rect.max.y <= checkbox_rect.min.y + 1.0,
                    "diagnostics overlapped checkbox at scale={scale} lang={lang:?}: diag={diag_rect:?} cb={checkbox_rect:?}"
                );

                // Check 2: in-app zoom scaling (`ctx.set_zoom_factor`).
                let mut zoom_state = UiState::new(AppConfig {
                    language: lang,
                    ..Default::default()
                });
                zoom_state.enter_demo_mode();
                zoom_state.open_settings(false);
                zoom_state.settings_draft.diagnostics = diag.clone();
                let mut zh = Harness::builder()
                    .with_size(Vec2::new(SETTINGS_WINDOW_WIDTH * scale, 900.0 * scale))
                    .with_pixels_per_point(1.0)
                    .build_ui_state(
                        move |ui, state| {
                            ui.ctx().set_zoom_factor(scale);
                            let emitted = render_root_ui(ui, &mut state.ui);
                            state.intents.extend(emitted);
                        },
                        TestHarnessState {
                            ui: zoom_state,
                            intents: Vec::new(),
                        },
                    );
                zh.run();
                let z_diag_rect = zh.get_by_label(diag.as_str()).rect();
                let z_checkbox_rect = zh.get_by_label(checkbox_label).rect();
                assert!(
                    z_diag_rect.max.x <= SETTINGS_WINDOW_WIDTH + 0.5,
                    "zoom diagnostics overflowed at scale={scale} lang={lang:?}: {z_diag_rect:?}"
                );
                assert!(
                    z_diag_rect.max.y <= z_checkbox_rect.min.y + 1.0,
                    "zoom diagnostics overlapped checkbox at scale={scale} lang={lang:?}: diag={z_diag_rect:?} cb={z_checkbox_rect:?}"
                );
            }
        }
    }
}
