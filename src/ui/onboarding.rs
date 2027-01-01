//! First-run onboarding card and authentic offline Demo Mode fixture.

use chrono::NaiveDate;
use egui::{CornerRadius, Margin, RichText, Stroke, Vec2};

use crate::config::Language;
use crate::i18n::UiText;
use crate::models::{
    AchievementHighlight, AchievementProgress, AchievementShowcase, DailyHistorySummary,
    DailyPlaytimePoint, DashboardData, FriendSummary, FriendsListState, GameNewsItem,
    NowPlayingSession, OwnedGameSummary, PersonaState, PlayerProfile, PlaytimeAnalytics,
    PlaytimeLegendEntry, QuickLaunchItem, RecentGame, SteamLevelXp, WishlistDeal,
};

use super::UiIntent;
use super::icons;
use super::theme::{Palette, draw_frosted_modal_surface};

/// Canonical demo SteamID64 used in Demo Mode (valid 17-digit individual SteamID64).
pub const DEMO_STEAM_ID64: u64 = 76_561_197_960_435_530;

/// Returns a deterministic offline [`DashboardData`] fixture aligned with the approved mockup
/// and using authentic Steam AppIDs (`1145350` Hades II, `1245620` Elden Ring, `1091500` Cyberpunk 2077).
#[must_use]
pub fn demo_dashboard_data() -> DashboardData {
    let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap_or(NaiveDate::MIN);
    let minutes_pattern: [u32; 14] = [
        48, 90, 168, 252, 90, 138, 30, // Week 1: 0.8, 1.5, 2.8, 4.2, 1.5, 2.3, 0.5
        48, 90, 90, 186, 90, 30, 30, // Week 2: 0.8, 1.5, 1.5, 3.1, 1.5, 0.5, 0.5
    ];

    let days: Vec<DailyPlaytimePoint> = minutes_pattern
        .iter()
        .enumerate()
        .map(|(idx, &mins)| {
            let offset = (13 - idx) as i64;
            let date = today - chrono::Duration::days(offset);
            let top_games = if mins >= 150 {
                vec![
                    ("Hades II".to_owned(), mins * 55 / 100),
                    ("Elden Ring".to_owned(), mins * 45 / 100),
                ]
            } else if mins > 0 {
                vec![("Hades II".to_owned(), mins)]
            } else {
                Vec::new()
            };
            DailyPlaytimePoint {
                date,
                minutes: mins,
                top_games,
                is_estimated: false,
            }
        })
        .collect();

    DashboardData {
        profile: PlayerProfile {
            steam_id64: DEMO_STEAM_ID64,
            persona_name: "Ferris_Gamer".to_owned(),
            avatar_url: String::new(),
            persona_state: PersonaState::Online,
            community_visibility_state: 3,
            current_game_id: Some(1_145_350),
            current_game_name: Some("Hades II".to_owned()),
            steam_level: Some(42),
            level_xp: Some(SteamLevelXp {
                player_xp: 12_850,
                xp_needed_to_level_up: 150,
                xp_needed_current_level: 12_500,
            }),
        },
        last_3_games: vec![
            RecentGame {
                app_id: 1_145_350,
                name: "Hades II".to_owned(),
                playtime_2weeks_mins: 744, // 12.4h
                playtime_forever_mins: 3_120,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::Available {
                    unlocked: 42,
                    total: 50,
                },
                concurrent_players: Some(48_320),
            },
            RecentGame {
                app_id: 1_245_620,
                name: "Elden Ring".to_owned(),
                playtime_2weeks_mins: 486, // 8.1h
                playtime_forever_mins: 9_640,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::Available {
                    unlocked: 33,
                    total: 42,
                },
                concurrent_players: Some(61_400),
            },
            RecentGame {
                app_id: 1_091_500,
                name: "Cyberpunk 2077".to_owned(),
                playtime_2weeks_mins: 252, // 4.2h
                playtime_forever_mins: 5_280,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::Available {
                    unlocked: 41,
                    total: 45,
                },
                concurrent_players: Some(34_900),
            },
            RecentGame {
                app_id: 1_086_940,
                name: "Baldur's Gate 3".to_owned(),
                playtime_2weeks_mins: 180, // 3.0h
                playtime_forever_mins: 11_400,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::Available {
                    unlocked: 38,
                    total: 54,
                },
                concurrent_players: Some(78_210),
            },
            RecentGame {
                app_id: 730,
                name: "Counter-Strike 2".to_owned(),
                playtime_2weeks_mins: 120, // 2.0h
                playtime_forever_mins: 38_400,
                icon_hash: String::new(),
                capsule_filename: None,
                achievements: AchievementProgress::Available {
                    unlocked: 1,
                    total: 1,
                },
                concurrent_players: Some(912_450),
            },
        ],
        friends: FriendsListState::Loaded {
            total_online: 7,
            top_friends: vec![
                FriendSummary {
                    steam_id64: 76_561_198_000_000_001,
                    persona_name: "Alex".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: Some(730),
                    current_game_name: Some("Counter-Strike 2".to_owned()),
                },
                FriendSummary {
                    steam_id64: 76_561_198_000_000_002,
                    persona_name: "Yuki".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: Some(1_145_350),
                    current_game_name: Some("Hades II".to_owned()),
                },
                FriendSummary {
                    steam_id64: 76_561_198_000_000_003,
                    persona_name: "Dmitry".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: Some(570),
                    current_game_name: Some("Dota 2".to_owned()),
                },
                FriendSummary {
                    steam_id64: 76_561_198_000_000_004,
                    persona_name: "Sofia".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: Some(1_086_940),
                    current_game_name: Some("Baldur's Gate 3".to_owned()),
                },
                FriendSummary {
                    steam_id64: 76_561_198_000_000_005,
                    persona_name: "Marc".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: Some(252_490),
                    current_game_name: Some("Rust".to_owned()),
                },
                FriendSummary {
                    steam_id64: 76_561_198_000_000_006,
                    persona_name: "Elena".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: Some(1_245_620),
                    current_game_name: Some("Elden Ring".to_owned()),
                },
                FriendSummary {
                    steam_id64: 76_561_198_000_000_007,
                    persona_name: "Viktor".to_owned(),
                    avatar_url: String::new(),
                    persona_state: PersonaState::Online,
                    current_game_id: None,
                    current_game_name: None,
                },
            ],
        },
        quick_launch: vec![
            Some(QuickLaunchItem {
                app_id: 730,
                name: "Counter-Strike 2".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 1_145_350,
                name: "Hades II".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 1_245_620,
                name: "Elden Ring".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 1_091_500,
                name: "Cyberpunk 2077".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 620,
                name: "Portal 2".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 1_086_940,
                name: "Baldur's Gate 3".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 570,
                name: "Dota 2".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 292_030,
                name: "The Witcher 3".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
            Some(QuickLaunchItem {
                app_id: 252_490,
                name: "Rust".to_owned(),
                icon_hash: String::new(),
                capsule_filename: None,
            }),
        ],
        total_playtime_2weeks_mins: 1_482, // 24.7 hrs
        total_owned_games: 148,
        total_lifetime_playtime_mins: 170_400, // 2,840 hrs
        owned_games: vec![
            OwnedGameSummary {
                app_id: 730,
                name: "Counter-Strike 2".to_owned(),
                playtime_forever_mins: 38_400,
                playtime_2weeks_mins: 120,
            },
            OwnedGameSummary {
                app_id: 570,
                name: "Dota 2".to_owned(),
                playtime_forever_mins: 28_920,
                playtime_2weeks_mins: 0,
            },
            OwnedGameSummary {
                app_id: 1_086_940,
                name: "Baldur's Gate 3".to_owned(),
                playtime_forever_mins: 11_400,
                playtime_2weeks_mins: 180,
            },
            OwnedGameSummary {
                app_id: 292_030,
                name: "The Witcher 3: Wild Hunt".to_owned(),
                playtime_forever_mins: 10_200,
                playtime_2weeks_mins: 0,
            },
            OwnedGameSummary {
                app_id: 1_245_620,
                name: "Elden Ring".to_owned(),
                playtime_forever_mins: 9_640,
                playtime_2weeks_mins: 486,
            },
            OwnedGameSummary {
                app_id: 252_490,
                name: "Rust".to_owned(),
                playtime_forever_mins: 8_100,
                playtime_2weeks_mins: 0,
            },
            OwnedGameSummary {
                app_id: 1_091_500,
                name: "Cyberpunk 2077".to_owned(),
                playtime_forever_mins: 5_280,
                playtime_2weeks_mins: 252,
            },
            OwnedGameSummary {
                app_id: 1_174_180,
                name: "Red Dead Redemption 2".to_owned(),
                playtime_forever_mins: 4_680,
                playtime_2weeks_mins: 0,
            },
            OwnedGameSummary {
                app_id: 367_520,
                name: "Hollow Knight".to_owned(),
                playtime_forever_mins: 3_840,
                playtime_2weeks_mins: 0,
            },
            OwnedGameSummary {
                app_id: 1_145_350,
                name: "Hades II".to_owned(),
                playtime_forever_mins: 3_120,
                playtime_2weeks_mins: 744,
            },
            OwnedGameSummary {
                app_id: 620,
                name: "Portal 2".to_owned(),
                playtime_forever_mins: 2_520,
                playtime_2weeks_mins: 0,
            },
            OwnedGameSummary {
                app_id: 413_150,
                name: "Stardew Valley".to_owned(),
                playtime_forever_mins: 2_160,
                playtime_2weeks_mins: 0,
            },
        ]
        .into(),
        playtime_legend: vec![
            PlaytimeLegendEntry {
                app_id: 1_145_350,
                name: "Hades II".to_owned(),
                minutes_2weeks: 744,
            },
            PlaytimeLegendEntry {
                app_id: 1_245_620,
                name: "Elden Ring".to_owned(),
                minutes_2weeks: 486,
            },
            PlaytimeLegendEntry {
                app_id: 1_091_500,
                name: "Cyberpunk 2077".to_owned(),
                minutes_2weeks: 252,
            },
        ],
        daily_history: DailyHistorySummary {
            days: days.clone(),
            tracked_days_count: 14,
        },
        game_details_private: false,
        fetched_at_utc: 1_798_372_800,
        is_cached_stale: false,
        now_playing: Some(NowPlayingSession {
            app_id: 1_145_350,
            game_name: "Hades II".to_owned(),
            started_at_utc: 1_798_372_800 - 4_680,
            concurrent_players: Some(48_320),
        }),
        wishlist_deals: vec![
            WishlistDeal {
                app_id: 1_145_360,
                name: "Hades".to_owned(),
                currency: "UAH".to_owned(),
                discount_percent: 60,
                initial_formatted: "600₴".to_owned(),
                final_formatted: "240₴".to_owned(),
            },
            WishlistDeal {
                app_id: 1_030_300,
                name: "Hollow Knight: Silksong".to_owned(),
                currency: "UAH".to_owned(),
                discount_percent: 25,
                initial_formatted: "515₴".to_owned(),
                final_formatted: "386₴".to_owned(),
            },
            WishlistDeal {
                app_id: 1_643_320,
                name: "STALKER 2: Heart of Chornobyl".to_owned(),
                currency: "UAH".to_owned(),
                discount_percent: 30,
                initial_formatted: "1 399₴".to_owned(),
                final_formatted: "979₴".to_owned(),
            },
        ],
        game_news: vec![
            GameNewsItem {
                app_id: 1_145_350,
                game_name: "Hades II".to_owned(),
                title: "The Warsong Update v1.4 — New Boons & Ares".to_owned(),
                url: "https://store.steampowered.com/news/app/1145350".to_owned(),
                published_at_utc: 1_798_372_800 - 7_200,
            },
            GameNewsItem {
                app_id: 730,
                game_name: "Counter-Strike 2".to_owned(),
                title: "Premier Season Update & Map Balance".to_owned(),
                url: "https://store.steampowered.com/news/app/730".to_owned(),
                published_at_utc: 1_798_372_800 - 43_200,
            },
            GameNewsItem {
                app_id: 1_091_500,
                game_name: "Cyberpunk 2077".to_owned(),
                title: "Patch 2.21 Notes — Photo Mode & Fixes".to_owned(),
                url: "https://store.steampowered.com/news/app/1091500".to_owned(),
                published_at_utc: 1_798_372_800 - 172_800,
            },
        ],
        achievement_showcase: AchievementShowcase {
            perfect_games_count: 4,
            highlights: vec![
                AchievementHighlight {
                    app_id: 1_145_350,
                    game_name: "Hades II".to_owned(),
                    api_name: "ACH_UNRIVALED".to_owned(),
                    display_name: "Unrivaled".to_owned(),
                    icon_url: None,
                    unlock_time_utc: 1_798_300_000,
                    global_percent_x10: Some(9),
                },
                AchievementHighlight {
                    app_id: 1_145_350,
                    game_name: "Hades II".to_owned(),
                    api_name: "ACH_NIGHT_CHAMPION".to_owned(),
                    display_name: "Night's Champion".to_owned(),
                    icon_url: None,
                    unlock_time_utc: 1_798_369_200,
                    global_percent_x10: Some(64),
                },
            ],
        },
        analytics: {
            let earlier_mins: [u32; 14] =
                [0, 60, 120, 45, 0, 180, 95, 30, 0, 75, 150, 210, 60, 110];
            let mut heatmap_28_days = Vec::with_capacity(28);
            for (idx, &mins) in earlier_mins.iter().enumerate() {
                let offset = (27 - idx) as i64;
                let date = today - chrono::Duration::days(offset);
                let top_games = if mins > 0 {
                    vec![("Elden Ring".to_owned(), mins)]
                } else {
                    Vec::new()
                };
                heatmap_28_days.push(DailyPlaytimePoint {
                    date,
                    minutes: mins,
                    top_games,
                    is_estimated: false,
                });
            }
            heatmap_28_days.extend(days);
            let mut daily = [0_u32; 31];
            for (idx, pt) in heatmap_28_days.iter().enumerate() {
                daily[3 + idx] = pt.minutes;
            }
            let recent_sum: u32 = heatmap_28_days.iter().map(|d| d.minutes).sum();
            let monthly = [
                1800, 1440, 2100, 1650, 1920, 2400, 1500, 1740, 2280, 1980, 2160, recent_sum,
            ];
            PlaytimeAnalytics {
                monthly,
                daily,
                current_streak_days: 6,
                longest_streak_days: 14,
                this_week_mins: 564,
                prev_week_mins: 918,
                heatmap_28_days,
            }
        },
    }
}

/// Renders the first-run onboarding card as a sleek centered Liquid Glass overlay.
pub fn render_onboarding(ui: &mut egui::Ui, lang: Language, intents: &mut Vec<UiIntent>) {
    let text = UiText::for_lang(lang);
    let container_rect = ui.max_rect();
    let card_w = (container_rect.width() - 40.0).min(396.0);
    let card_h = 362.0_f32;
    let overlay_rect =
        egui::Rect::from_center_size(container_rect.center(), Vec2::new(card_w, card_h));

    draw_frosted_modal_surface(ui.painter(), overlay_rect, 20);

    ui.scope_builder(egui::UiBuilder::new().max_rect(overlay_rect), |ui| {
        egui::Frame::new()
            .inner_margin(Margin::symmetric(22, 18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // Top-right quick language toggle (UA / EN)
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let en_selected = lang == Language::English;
                        if ui
                            .selectable_label(en_selected, RichText::new("EN").size(10.0))
                            .clicked()
                        {
                            intents.push(UiIntent::SetLanguage(Language::English));
                        }
                        let ua_selected = lang == Language::Ukrainian;
                        if ui
                            .selectable_label(ua_selected, RichText::new("UA").size(10.0))
                            .clicked()
                        {
                            intents.push(UiIntent::SetLanguage(Language::Ukrainian));
                        }
                    });
                });

                ui.vertical_centered(|ui| {
                    let (logo_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(46.0), egui::Sense::hover());
                    icons::steam_pulse_logo(ui.painter(), logo_rect);

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(text.welcome_title)
                            .size(18.0)
                            .strong()
                            .color(Palette::TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(text.welcome_subtitle)
                            .size(10.8)
                            .color(Palette::TEXT_SECONDARY),
                    );

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        step_row(ui, "1", text.step1_title, text.step1_hint);
                        ui.add_space(8.0);
                        step_row(ui, "2", text.step2_title, text.step2_hint);
                    });

                    ui.add_space(16.0);

                    let primary_btn = egui::Button::new(
                        RichText::new(text.configure_steam_btn)
                            .size(12.2)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(Palette::ACCENT_ORANGE)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(10))
                    .min_size(Vec2::new(268.0, 34.0));

                    if ui.add(primary_btn).clicked() {
                        intents.push(UiIntent::OpenSettings {
                            focus_quick_launch: false,
                        });
                    }

                    ui.add_space(8.0);

                    let demo_btn = egui::Button::new(
                        RichText::new(text.preview_demo_btn)
                            .size(11.8)
                            .color(Palette::TEXT_PRIMARY),
                    )
                    .fill(Palette::SUBTLE_TILE_BG)
                    .stroke(Stroke::new(1.0, Palette::SUBTLE_TILE_BORDER))
                    .corner_radius(CornerRadius::same(10))
                    .min_size(Vec2::new(268.0, 32.0));

                    if ui.add(demo_btn).clicked() {
                        intents.push(UiIntent::EnterDemoMode);
                    }

                    ui.add_space(8.0);
                    if ui
                        .link(
                            RichText::new(text.get_api_key_link)
                                .size(10.2)
                                .color(Palette::ACCENT_BLUE),
                        )
                        .clicked()
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(
                            "https://steamcommunity.com/dev/apikey",
                        ));
                    }
                });
            });
    });
}

fn step_row(ui: &mut egui::Ui, num: &str, title: &str, hint: &str) {
    ui.horizontal(|ui| {
        let (badge_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(badge_rect.center(), 11.0, Palette::TOTAL_PILL_BG);
        ui.painter().circle_stroke(
            badge_rect.center(),
            11.0,
            Stroke::new(1.0, Palette::TOTAL_PILL_BORDER),
        );
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            num,
            egui::FontId::proportional(11.5),
            Palette::TOTAL_PILL_TEXT,
        );
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(
                RichText::new(title)
                    .size(12.0)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
            );
            ui.label(RichText::new(hint).size(10.2).color(Palette::TEXT_MUTED));
        });
    });
}
