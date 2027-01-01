//! Complete Ukrainian (`uk`, default) and English (`en`) localization for RustGameLauncher.
//!
//! Uses only standard Ukrainian Cyrillic, Latin/ASCII, `•`, `—`, `…`, and `×` so all bundled
//! and system fonts render cleanly with zero missing-glyph panics.

use chrono::{Datelike, Month, NaiveDate, Weekday};

use crate::config::{Language, WindowPinMode};
use crate::models::{ConnectionStatus, PersonaState};

/// Returns the compact display badge for the language toggle.
#[must_use]
pub const fn lang_code(lang: Language) -> &'static str {
    match lang {
        Language::Ukrainian => "UA",
        Language::English => "EN",
    }
}

/// Returns the localized weekday single-letter initial (`П В С Ч П С Н` / `M T W T F S S`).
#[must_use]
pub const fn weekday_initial(lang: Language, w: Weekday) -> &'static str {
    match lang {
        Language::Ukrainian => match w {
            Weekday::Mon => "П",
            Weekday::Tue => "В",
            Weekday::Wed => "С",
            Weekday::Thu => "Ч",
            Weekday::Fri => "П",
            Weekday::Sat => "С",
            Weekday::Sun => "Н",
        },
        Language::English => match w {
            Weekday::Mon => "M",
            Weekday::Tue => "T",
            Weekday::Wed => "W",
            Weekday::Thu => "T",
            Weekday::Fri => "F",
            Weekday::Sat => "S",
            Weekday::Sun => "S",
        },
    }
}

/// Formats a short localized date such as `"Нд, 27 груд."` or `"Sun, Dec 27"`.
#[must_use]
pub fn format_short_date(lang: Language, date: NaiveDate) -> String {
    match lang {
        Language::Ukrainian => {
            let wd = match date.weekday() {
                Weekday::Mon => "Пн",
                Weekday::Tue => "Вт",
                Weekday::Wed => "Ср",
                Weekday::Thu => "Чт",
                Weekday::Fri => "Пт",
                Weekday::Sat => "Сб",
                Weekday::Sun => "Нд",
            };
            let month = match Month::try_from(date.month() as u8) {
                Ok(Month::January) => "січ.",
                Ok(Month::February) => "лют.",
                Ok(Month::March) => "бер.",
                Ok(Month::April) => "квіт.",
                Ok(Month::May) => "трав.",
                Ok(Month::June) => "черв.",
                Ok(Month::July) => "лип.",
                Ok(Month::August) => "серп.",
                Ok(Month::September) => "вер.",
                Ok(Month::October) => "жовт.",
                Ok(Month::November) => "лист.",
                Ok(Month::December) => "груд.",
                Err(_) => "",
            };
            format!("{wd}, {} {month}", date.day())
        }
        Language::English => date.format("%a, %b %d").to_string(),
    }
}

/// Formats active friends count badge with proper Ukrainian pluralization.
#[must_use]
pub fn format_active_friends_badge(lang: Language, count: usize) -> String {
    match lang {
        Language::Ukrainian => {
            let mod100 = count % 100;
            let mod10 = count % 10;
            let word = if (11..=14).contains(&mod100) {
                "активних"
            } else if mod10 == 1 {
                "активний"
            } else if (2..=4).contains(&mod10) {
                "активні"
            } else {
                "активних"
            };
            format!("{count} {word}")
        }
        Language::English => format!("{count} Active"),
    }
}

/// Formats the Recent Games section header matching the configured game count (`3..=8`).
#[must_use]
pub fn format_recent_games_title(lang: Language, count: usize) -> String {
    if count == 3 {
        return UiText::for_lang(lang).games_section_title.to_owned();
    }
    match lang {
        Language::Ukrainian => {
            let mod100 = count % 100;
            let mod10 = count % 10;
            let noun = if (11..=14).contains(&mod100) {
                "ІГОР"
            } else if mod10 == 1 {
                "ГРА"
            } else if (2..=4).contains(&mod10) {
                "ГРИ"
            } else {
                "ІГОР"
            };
            format!("ОСТАННІ {count} {noun} — ПРОГРЕС ДОСЯГНЕНЬ")
        }
        Language::English => format!("LAST {count} GAMES — ACHIEVEMENT PROGRESS"),
    }
}

/// Formats compact hours unit (`12.4г` / `12.4h`).
#[must_use]
pub fn format_hours_short(lang: Language, minutes: u32) -> String {
    let hrs = f64::from(minutes) / 60.0;
    format_hours_f64_short(lang, hrs)
}

/// Formats compact hours unit from `f64`.
#[must_use]
pub fn format_hours_f64_short(lang: Language, hours: f64) -> String {
    match lang {
        Language::Ukrainian => format!("{hours:.1}г"),
        Language::English => format!("{hours:.1}h"),
    }
}

/// Formats total 2-week playtime pill.
#[must_use]
pub fn format_total_hours_pill(lang: Language, hours: f64) -> String {
    match lang {
        Language::Ukrainian => format!("{hours:.1} год всього"),
        Language::English => format!("{hours:.1} hrs total"),
    }
}

/// Formats average daily playtime pill.
#[must_use]
pub fn format_avg_hours_pill(lang: Language, hours: f64) -> String {
    match lang {
        Language::Ukrainian => format!("Сер. {hours:.1}г / день"),
        Language::English => format!("Avg {hours:.1}h / day"),
    }
}

/// Formats relative elapsed time since `fetched_at_utc`.
#[must_use]
pub fn format_relative_updated(lang: Language, now_utc: i64, fetched_at_utc: i64) -> String {
    if fetched_at_utc <= 0 {
        return match lang {
            Language::Ukrainian => "Ще не оновлювалось".to_owned(),
            Language::English => "Never updated".to_owned(),
        };
    }
    let delta = now_utc.saturating_sub(fetched_at_utc);
    match lang {
        Language::Ukrainian => {
            if delta < 10 {
                "Live • Щойно".to_owned()
            } else if delta < 60 {
                format!("Live • {delta}с тому")
            } else if delta < 3_600 {
                format!("Оновлено {} хв тому", delta / 60)
            } else if delta < 86_400 {
                format!("Оновлено {} год тому", delta / 3_600)
            } else {
                format!("Оновлено {} дн тому", delta / 86_400)
            }
        }
        Language::English => {
            if delta < 10 {
                "Live • Just now".to_owned()
            } else if delta < 60 {
                format!("Live • {delta}s ago")
            } else if delta < 3_600 {
                format!("Updated {}m ago", delta / 60)
            } else if delta < 86_400 {
                format!("Updated {}h ago", delta / 3_600)
            } else {
                format!("Updated {}d ago", delta / 86_400)
            }
        }
    }
}

/// Localized Steam persona state label.
#[must_use]
pub const fn persona_state_label(lang: Language, state: PersonaState) -> &'static str {
    match lang {
        Language::Ukrainian => match state {
            PersonaState::Offline => "Не в мережі",
            PersonaState::Online => "В мережі",
            PersonaState::Busy => "Зайнятий",
            PersonaState::Away => "Відійшов",
            PersonaState::Snooze => "Дрімає",
            PersonaState::LookingToTrade => "Шукає обмін",
            PersonaState::LookingToPlay => "Шукає гру",
        },
        Language::English => state.display_label(),
    }
}

/// Localized header profile status line.
#[must_use]
pub const fn profile_status_label(
    lang: Language,
    persona_state: PersonaState,
    in_game: bool,
) -> &'static str {
    match lang {
        Language::Ukrainian => {
            if in_game {
                if persona_state.is_online() {
                    "В мережі • У грі"
                } else {
                    "У грі"
                }
            } else {
                persona_state_label(lang, persona_state)
            }
        }
        Language::English => {
            if in_game {
                if persona_state.is_online() {
                    "Online • In-Game"
                } else {
                    "In-Game"
                }
            } else {
                persona_state.display_label()
            }
        }
    }
}

/// Localized playing label for friend status pills.
#[must_use]
pub fn friend_playing_label(
    lang: Language,
    game_name: Option<&str>,
    game_id: Option<u32>,
) -> Option<String> {
    match game_name {
        Some(name) if !name.trim().is_empty() => match lang {
            Language::Ukrainian => Some(format!("Грає в {}", name.trim())),
            Language::English => Some(format!("Playing {}", name.trim())),
        },
        _ if game_id.is_some() => Some(match lang {
            Language::Ukrainian => "У грі".to_owned(),
            Language::English => "In-Game".to_owned(),
        }),
        _ => None,
    }
}

/// Localized footer connection status text.
#[must_use]
pub const fn connection_status_label(lang: Language, status: &ConnectionStatus) -> &'static str {
    match lang {
        Language::Ukrainian => match status {
            ConnectionStatus::Unconfigured => "Не налаштовано",
            ConnectionStatus::DemoMode => "ДЕМО-РЕЖИМ",
            ConnectionStatus::Connecting => "Підключення...",
            ConnectionStatus::Connected => "Steam Web API",
            ConnectionStatus::Refreshing => "Оновлення...",
            ConnectionStatus::RateLimited { .. } => "Ліміт запитів",
            ConnectionStatus::Offline => "Офлайн",
            ConnectionStatus::Error(_) => "Помилка API",
        },
        Language::English => status.label(),
    }
}

/// Localized header pin tooltip `(title, detail)`.
#[must_use]
pub const fn pin_mode_tooltip(lang: Language, mode: WindowPinMode) -> (&'static str, &'static str) {
    match lang {
        Language::Ukrainian => match mode {
            WindowPinMode::Normal => (
                "Вікно: звичайний режим",
                "Натисніть для закріплення поверх вікон",
            ),
            WindowPinMode::AlwaysOnTop => (
                "Вікно: поверх усіх вікон",
                "Натисніть щоб закріпити на робочому столі",
            ),
            WindowPinMode::PinToDesktop => (
                "Вікно: на робочому столі",
                "Натисніть щоб повернути звичайний режим",
            ),
        },
        Language::English => match mode {
            WindowPinMode::Normal => ("Window: Normal", "Click to pin Always on Top"),
            WindowPinMode::AlwaysOnTop => ("Window: Always on Top", "Click to Pin to Desktop"),
            WindowPinMode::PinToDesktop => {
                ("Window: Pinned to Desktop", "Click to restore Normal mode")
            }
        },
    }
}

/// Formats elapsed session duration concisely (`1г 18хв` / `1h 18m` or `42с` / `42s`).
#[must_use]
pub fn format_duration_compact(lang: Language, elapsed_secs: i64) -> String {
    let secs = elapsed_secs.max(0);
    let hrs = secs / 3_600;
    let mins = (secs % 3_600) / 60;
    match lang {
        Language::Ukrainian => {
            if hrs > 0 {
                format!("{hrs}г {mins}хв")
            } else if mins > 0 {
                format!("{mins}хв")
            } else {
                format!("{secs}с")
            }
        }
        Language::English => {
            if hrs > 0 {
                format!("{hrs}h {mins}m")
            } else if mins > 0 {
                format!("{mins}m")
            } else {
                format!("{secs}s")
            }
        }
    }
}

/// Formats global concurrent player counts compactly (`184k зараз` / `184k online`).
#[must_use]
pub fn format_concurrent_players(lang: Language, count: u32) -> String {
    let num = if count >= 1_000_000 {
        format!("{:.1}M", f64::from(count) / 1_000_000.0)
    } else if count >= 10_000 {
        format!("{}k", count / 1_000)
    } else if count >= 1_000 {
        format!("{:.1}k", f64::from(count) / 1_000.0)
    } else {
        count.to_string()
    };
    match lang {
        Language::Ukrainian => format!("{num} зараз"),
        Language::English => format!("{num} online"),
    }
}

/// Formats a byte count in gibibytes (`14.2 ГБ` / `14.2 GB`).
#[must_use]
pub fn format_bytes_gb(lang: Language, bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    match lang {
        Language::Ukrainian => {
            if gb >= 100.0 {
                format!("{gb:.0} ГБ")
            } else {
                format!("{gb:.1} ГБ")
            }
        }
        Language::English => {
            if gb >= 100.0 {
                format!("{gb:.0} GB")
            } else {
                format!("{gb:.1} GB")
            }
        }
    }
}

/// Formats the consecutive active gaming days badge (`6 дн. підряд` / `6d streak`).
#[must_use]
pub fn format_streak_badge(lang: Language, days: u32) -> String {
    match lang {
        Language::Ukrainian => format!("{days} дн. підряд"),
        Language::English => format!("{days}d streak"),
    }
}

/// Formats week-over-week playtime change (`+24%` / `-12%` / `=`).
#[must_use]
pub fn format_week_delta(lang: Language, this_mins: u32, prev_mins: u32) -> Option<String> {
    if prev_mins == 0 && this_mins == 0 {
        return None;
    }
    if prev_mins == 0 {
        return Some(match lang {
            Language::Ukrainian => "новий тиж.".to_owned(),
            Language::English => "new wk".to_owned(),
        });
    }
    let diff = ((f64::from(this_mins) - f64::from(prev_mins)) / f64::from(prev_mins) * 100.0)
        .round() as i32;
    let sign = if diff > 0 { "+" } else { "" };
    Some(format!("{sign}{diff}%"))
}

/// Localized strings for UI labels across all sections.
#[derive(Debug, Clone, Copy)]
pub struct UiText {
    pub lang: Language,
    // Header
    pub not_connected: &'static str,
    pub level_prefix: &'static str,
    pub level_unknown: &'static str,
    pub demo_online_in_game: &'static str,
    pub pin_btn_a11y: &'static str,
    pub minimize_btn_a11y: &'static str,
    pub minimize_tooltip: &'static str,
    pub profile_btn_a11y: &'static str,
    pub view_profile: &'static str,
    pub playing_now_prefix: &'static str,
    // Games
    pub games_section_title: &'static str,
    pub game_details_private_title: &'static str,
    pub game_details_private_hint: &'static str,
    pub achievements_label: &'static str,
    pub no_achievements: &'static str,
    pub achievements_unavailable: &'static str,
    pub launch_tooltip_title: &'static str,
    pub launch_a11y_prefix: &'static str,
    pub ach_a11y_prefix: &'static str,
    pub ach_summary_a11y_prefix: &'static str,
    pub empty_game_slot: &'static str,
    // Friends
    pub friends_section_title: &'static str,
    pub no_friends_online: &'static str,
    pub friends_private_title: &'static str,
    pub friends_private_hint: &'static str,
    pub friends_unavailable: &'static str,
    pub friend_a11y_prefix: &'static str,
    pub friend_hint_chat: &'static str,
    pub friend_hint_profile: &'static str,
    pub friend_tooltip_title: &'static str,
    pub menu_open_chat: &'static str,
    pub menu_view_profile: &'static str,
    pub menu_copy_steamid: &'static str,
    // Quick Launch
    pub quick_launch_title: &'static str,
    pub ql_a11y_prefix: &'static str,
    pub ql_empty_a11y_prefix: &'static str,
    pub ql_launch_tooltip_prefix: &'static str,
    pub ql_empty_title: &'static str,
    pub ql_empty_hint: &'static str,
    // Playtime
    pub playtime_section_title: &'static str,
    pub week_1: &'static str,
    pub week_2: &'static str,
    pub day_chip_prefix: &'static str,
    pub playtime_estimated_note: &'static str,
    pub playtime_exact_note: &'static str,
    pub playtime_empty_pill: &'static str,
    pub min_unit: &'static str,
    pub hour_unit_short: &'static str,
    pub hours_unit_long: &'static str,
    pub playtime_day_a11y_prefix: &'static str,
    // Footer
    pub deep_links_badge: &'static str,
    pub open_settings: &'static str,
    pub refresh_a11y: &'static str,
    pub refresh_syncing: &'static str,
    pub refresh_demo_hint: &'static str,
    pub refresh_now: &'static str,
    pub demo_mode_badge: &'static str,
    // Banners / Toasts
    pub dismiss_banner: &'static str,
    pub fix_in_settings: &'static str,
    pub retry: &'static str,
    pub copied_prefix: &'static str,
    pub settings_saved: &'static str,
    pub save_config_failed: &'static str,
    pub autostart_failed: &'static str,
    pub demo_test_unavailable: &'static str,
    // Onboarding
    pub welcome_title: &'static str,
    pub welcome_subtitle: &'static str,
    pub step1_title: &'static str,
    pub step1_hint: &'static str,
    pub step2_title: &'static str,
    pub step2_hint: &'static str,
    pub configure_steam_btn: &'static str,
    pub preview_demo_btn: &'static str,
    pub get_api_key_link: &'static str,
    // Settings
    pub settings_title: &'static str,
    pub close_settings: &'static str,
    pub settings_lang_section: &'static str,
    pub settings_steam_section: &'static str,
    pub settings_api_key_label: &'static str,
    pub settings_api_key_hint: &'static str,
    pub toggle_api_key_a11y: &'static str,
    pub settings_get_key_link: &'static str,
    pub settings_steamid_label: &'static str,
    pub settings_steamid_hint: &'static str,
    pub settings_steamid_sub: &'static str,
    pub settings_steamid_valid: &'static str,
    pub settings_steamid_invalid: &'static str,
    pub test_connection_btn: &'static str,
    pub test_checking: &'static str,
    pub test_connected_prefix: &'static str,
    pub settings_ql_section: &'static str,
    pub settings_ql_hint: &'static str,
    pub reset_top9_btn: &'static str,
    pub settings_sync_section: &'static str,
    pub live_refresh_label: &'static str,
    pub live_refresh_range: &'static str,
    pub full_refresh_label: &'static str,
    pub full_refresh_range: &'static str,
    pub min_short: &'static str,
    pub sec_short: &'static str,
    pub friend_click_label: &'static str,
    pub friend_click_chat: &'static str,
    pub friend_click_profile: &'static str,
    pub settings_window_section: &'static str,
    pub pin_mode_label: &'static str,
    pub pin_normal: &'static str,
    pub pin_top: &'static str,
    pub pin_desktop: &'static str,
    pub widget_size_label: &'static str,
    pub scale_crisp_hint: &'static str,
    pub widget_style_label: &'static str,
    pub widget_style_apple_floating: &'static str,
    pub widget_style_frosted_panel: &'static str,
    pub widget_style_hint: &'static str,
    pub glass_transparency_label: &'static str,
    pub glass_transparency_hint: &'static str,
    pub opt_vibrancy: &'static str,
    pub opt_taskbar: &'static str,
    pub opt_autostart: &'static str,
    pub opt_minimize_tray: &'static str,
    pub cancel_btn: &'static str,
    pub save_changes_btn: &'static str,
    // Settings tabs
    pub tab_account: &'static str,
    pub tab_games: &'static str,
    pub tab_metrics: &'static str,
    pub tab_window: &'static str,
    // Height mode & live resize
    pub height_mode_label: &'static str,
    pub height_compact: &'static str,
    pub height_standard: &'static str,
    pub height_tall: &'static str,
    pub height_fit_monitor: &'static str,
    pub height_custom: &'static str,
    pub height_mode_hint: &'static str,
    pub monitor_fill_label: &'static str,
    pub custom_height_label: &'static str,
    pub custom_dock_width_label: &'static str,
    pub btn_fit_now: &'static str,
    pub btn_auto_content: &'static str,
    pub resize_grip_a11y: &'static str,
    pub resize_grip_tooltip: &'static str,
    pub dock_resize_grip_a11y: &'static str,
    pub dock_resize_grip_tooltip: &'static str,
    pub toast_fit_monitor: &'static str,
    pub toast_auto_height: &'static str,
    // Games customization
    pub games_source_label: &'static str,
    pub games_source_recent: &'static str,
    pub games_source_most_played: &'static str,
    pub games_source_pinned: &'static str,
    pub games_count_label: &'static str,
    pub pinned_games_section: &'static str,
    pub games_section_most_played: &'static str,
    pub games_section_pinned: &'static str,
    pub library_search_hint: &'static str,
    pub pick_from_library: &'static str,
    pub slot_auto_label: &'static str,
    // Metrics & blocks
    pub metrics_blocks_section: &'static str,
    pub metrics_details_section: &'static str,
    pub opt_show_stats_strip: &'static str,
    pub opt_show_games: &'static str,
    pub opt_show_friends: &'static str,
    pub opt_show_quick_launch: &'static str,
    pub opt_show_playtime_chart: &'static str,
    pub opt_show_achievements: &'static str,
    pub opt_show_game_playtime: &'static str,
    pub opt_show_steam_level: &'static str,
    pub friends_max_label: &'static str,
    pub opt_friends_in_game_only: &'static str,
    // Stats strip
    pub stat_library_games: &'static str,
    pub stat_total_hours: &'static str,
    pub stat_recent_2w: &'static str,
    pub stat_steam_level: &'static str,
    pub playtime_2w_short: &'static str,
    pub playtime_total_short: &'static str,
    // Pinned desktop lock
    pub pinned_locked_toast: &'static str,
    pub pinned_tray_badge: &'static str,
    // Tray
    pub tray_hide: &'static str,
    pub tray_show: &'static str,
    pub tray_refresh: &'static str,
    pub tray_always_on_top: &'static str,
    pub tray_pin_desktop: &'static str,
    pub tray_settings: &'static str,
    pub tray_quit: &'static str,
    pub tray_quick_peek: &'static str,
    pub tray_layout_dock: &'static str,
    pub tray_layout_vertical: &'static str,
    // Notifications (strictly NO break reminder)
    pub notif_friend_playing_title: &'static str,
    pub notif_friend_online_title: &'static str,
    pub notif_wishlist_deal_title: &'static str,
    pub notifications_section: &'static str,
    pub opt_notify_enabled: &'static str,
    pub opt_notify_friend_online: &'static str,
    pub opt_notify_friend_in_game: &'static str,
    pub opt_notify_wishlist_sale: &'static str,
    pub opt_notify_favorites_only: &'static str,
    // Now Playing & Quick Peek
    pub now_playing_badge: &'static str,
    pub now_playing_store_btn: &'static str,
    pub now_playing_shots_btn: &'static str,
    pub quick_peek_esc_pill: &'static str,
    // Downloads
    pub downloads_title: &'static str,
    pub download_paused: &'static str,
    pub download_staging: &'static str,
    pub download_left_suffix: &'static str,
    // Steam deals and Epic giveaways
    pub wishlist_title: &'static str,
    pub wishlist_empty: &'static str,
    // Game News
    pub news_title: &'static str,
    pub news_empty: &'static str,
    // Rare Achievements Showcase
    pub rare_ach_title: &'static str,
    pub rare_ach_perfect_suffix: &'static str,
    pub rare_ach_rarest_lbl: &'static str,
    pub ach_popular: &'static str,
    pub ach_no_stats: &'static str,
    pub rare_ach_latest_lbl: &'static str,
    pub rare_ach_empty: &'static str,
    // Screenshots Strip
    pub screenshots_title: &'static str,
    pub screenshots_empty: &'static str,
    pub screenshots_click_hint: &'static str,
    pub screenshot_copied: &'static str,
    pub menu_open_file: &'static str,
    pub menu_open_folder: &'static str,
    // Playtime Heatmap & Streak
    pub playtime_mode_14d: &'static str,
    pub playtime_mode_map: &'static str,
    pub heatmap_less: &'static str,
    pub heatmap_more: &'static str,
    // Quick Launch Feeling Lucky & Disk
    pub lucky_btn_a11y: &'static str,
    pub lucky_tooltip_title: &'static str,
    pub lucky_tooltip_hint: &'static str,
    pub lucky_no_games: &'static str,
    pub disk_free_suffix: &'static str,
    pub installed_badge: &'static str,
    // Extended Game & Friend Context Menu
    pub menu_launch_game: &'static str,
    pub menu_store_page: &'static str,
    pub menu_achievements: &'static str,
    pub menu_steamdb: &'static str,
    pub menu_verify_files: &'static str,
    pub menu_game_properties: &'static str,
    pub menu_open_install_dir: &'static str,
    pub menu_fav_add: &'static str,
    pub menu_fav_remove: &'static str,
    // Header XP tooltip
    pub xp_progress_prefix: &'static str,
    pub xp_remaining_suffix: &'static str,
    // Settings additions
    pub store_region_label: &'static str,
    pub steam_path_label: &'static str,
    pub steam_path_hint: &'static str,
    pub opt_ql_installed_only: &'static str,
    pub opt_show_now_playing: &'static str,
    pub opt_show_downloads: &'static str,
    pub opt_show_wishlist: &'static str,
    pub opt_show_news: &'static str,
    pub opt_show_rare_ach: &'static str,
    pub opt_show_screenshots: &'static str,
    pub opt_show_concurrent: &'static str,
    pub opt_show_xp_ring: &'static str,
    pub opt_show_streak_heatmap: &'static str,
    pub section_move_up_a11y: &'static str,
    pub section_move_down_a11y: &'static str,
    pub layout_mode_label: &'static str,
    pub layout_vertical: &'static str,
    pub layout_dock: &'static str,
    pub accent_theme_label: &'static str,
    pub accent_coral: &'static str,
    pub accent_ocean: &'static str,
    pub accent_emerald: &'static str,
    pub accent_amethyst: &'static str,
    pub accent_mono: &'static str,
    pub accent_win_auto: &'static str,
    pub hotkey_label: &'static str,
    pub hotkey_disabled: &'static str,
    pub monitor_section: &'static str,
    pub monitor_label: &'static str,
    pub anchor_label: &'static str,
    pub anchor_free: &'static str,
    pub anchor_tl: &'static str,
    pub anchor_tr: &'static str,
    pub anchor_bl: &'static str,
    pub anchor_br: &'static str,
    pub anchor_tc: &'static str,
    pub anchor_bc: &'static str,
    pub anchor_margin_label: &'static str,
}

impl UiText {
    /// Returns the static string table for `lang`.
    #[must_use]
    pub const fn for_lang(lang: Language) -> &'static Self {
        match lang {
            Language::Ukrainian => &UK,
            Language::English => &EN,
        }
    }
}

pub const UK: UiText = UiText {
    lang: Language::Ukrainian,
    not_connected: "Не підключено",
    level_prefix: "Рівень",
    level_unknown: "Рівень —",
    demo_online_in_game: "В мережі • У грі",
    pin_btn_a11y: "Змінити режим закріплення вікна",
    minimize_btn_a11y: "Згорнути в системний трей",
    minimize_tooltip: "Згорнути в системний трей",
    profile_btn_a11y: "Відкрити власний профіль Steam",
    view_profile: "Відкрити профіль",
    playing_now_prefix: "Зараз грає:",

    games_section_title: "ОСТАННІ 3 ГРИ — ПРОГРЕС ДОСЯГНЕНЬ",
    game_details_private_title: "Інформація про ігри прихована в Steam",
    game_details_private_hint: "Увімкніть «Деталі ігор: Публічно» в налаштуваннях приватності Steam",
    achievements_label: "Досягнення",
    no_achievements: "Без досягнень",
    achievements_unavailable: "Досягнення недоступні",
    launch_tooltip_title: "Натисніть, щоб запустити в Steam",
    launch_a11y_prefix: "Запустити",
    ach_a11y_prefix: "Досягнення",
    ach_summary_a11y_prefix: "Підсумок досягнень",
    empty_game_slot: "Запустіть гру в Steam, щоб відстежувати прогрес",

    friends_section_title: "ДРУЗІ В МЕРЕЖІ",
    no_friends_online: "Немає друзів у мережі",
    friends_private_title: "Список друзів приховано",
    friends_private_hint: "Відкрийте «Список друзів» у приватності Steam",
    friends_unavailable: "Друзі недоступні",
    friend_a11y_prefix: "Друг",
    friend_hint_chat: "ЛКМ: чат • ПКМ: меню",
    friend_hint_profile: "ЛКМ: профіль • ПКМ: меню",
    friend_tooltip_title: "Чат або профіль у Steam",
    menu_open_chat: "Відкрити чат Steam",
    menu_view_profile: "Відкрити профіль Steam",
    menu_copy_steamid: "Скопіювати SteamID64",

    quick_launch_title: "ШВИДКИЙ ЗАПУСК",
    ql_a11y_prefix: "Швидкий запуск",
    ql_empty_a11y_prefix: "Порожній слот швидкого запуску",
    ql_launch_tooltip_prefix: "Запустити",
    ql_empty_title: "Порожній слот",
    ql_empty_hint: "Натисніть, щоб закріпити гру",

    playtime_section_title: "ІГРОВИЙ ЧАС • 2 ТИЖНІ",
    week_1: "Тиждень 1",
    week_2: "Тиждень 2",
    day_chip_prefix: "День",
    playtime_estimated_note: "Орієнтовний розподіл з даних Steam за 2 тижні",
    playtime_exact_note: "Точний локальний трекінг SQLite",
    playtime_empty_pill: "Немає годин за останні 2 тижні",
    min_unit: "хв",
    hour_unit_short: "г",
    hours_unit_long: "год",
    playtime_day_a11y_prefix: "Ігровий час",

    deep_links_badge: "Steam (steam://)",
    open_settings: "Налаштування",
    refresh_a11y: "Оновити дані Steam",
    refresh_syncing: "Синхронізація зі Steam Web API...",
    refresh_demo_hint: "Підключіть акаунт Steam для живих даних",
    refresh_now: "Оновити дані Steam зараз",
    demo_mode_badge: "ДЕМО-РЕЖИМ",

    dismiss_banner: "Закрити сповіщення",
    fix_in_settings: "Виправити",
    retry: "Повторити",
    copied_prefix: "Скопійовано",
    settings_saved: "Налаштування збережено",
    save_config_failed: "Помилка збереження конфігурації",
    autostart_failed: "Помилка автозапуску",
    demo_test_unavailable: "Недоступно в демо-режимі (перезапустіть без --demo)",

    welcome_title: "Вітаємо у RustGameLauncher",
    welcome_subtitle: "Підключіть акаунт Steam для живих досягнень, друзів, ігрового часу та швидкого запуску.",
    step1_title: "Отримайте безкоштовний Steam Web API Key",
    step1_hint: "Увійдіть на steamcommunity.com/dev/apikey",
    step2_title: "Вставте SteamID64 і відкрийте профіль",
    step2_hint: "Підходить 17-значний ID або URL профілю",
    configure_steam_btn: "Налаштувати акаунт Steam",
    preview_demo_btn: "Переглянути демо-дані",
    get_api_key_link: "Отримати API-ключ у браузері",

    settings_title: "Налаштування",
    close_settings: "Закрити налаштування",
    settings_lang_section: "МОВА ІНТЕРФЕЙСУ",
    settings_steam_section: "АКАУНТ STEAM",
    settings_api_key_label: "Steam Web API Key",
    settings_api_key_hint: "32-символьний ключ Steam Web API",
    toggle_api_key_a11y: "Показати або приховати API-ключ",
    settings_get_key_link: "Отримати ключ на steamcommunity.com/dev/apikey",
    settings_steamid_label: "SteamID64",
    settings_steamid_hint: "76561198000000000 або URL профілю",
    settings_steamid_sub: "17 цифр або посилання steamcommunity.com/profiles/...",
    settings_steamid_valid: "Коректний 17-значний SteamID64",
    settings_steamid_invalid: "Має бути 17 цифр, що починаються з 7656119",
    test_connection_btn: "Перевірити підключення",
    test_checking: "Перевірка...",
    test_connected_prefix: "Підключено:",
    settings_ql_section: "ШВИДКИЙ ЗАПУСК",
    settings_ql_hint: "Натисни на слот і знайди гру за назвою. Для автовибору залиш усі слоти порожніми.",
    reset_top9_btn: "Скинути до найпопулярніших",
    settings_sync_section: "ОНОВЛЕННЯ ТА ДІЇ",
    live_refresh_label: "Live-оновлення:",
    live_refresh_range: "Діапазон: 10..=300 сек (профіль і гра). Друзі — кожні 3 с",
    full_refresh_label: "Повна синхронізація:",
    full_refresh_range: "Діапазон: 5..=120 хв (бібліотека, досягнення)",
    min_short: "хв",
    sec_short: "с",
    friend_click_label: "ЛКМ по другу:",
    friend_click_chat: "Чат",
    friend_click_profile: "Профіль",
    settings_window_section: "ВІКНО ТА WINDOWS 11",
    pin_mode_label: "Режим:",
    pin_normal: "Звичайний",
    pin_top: "Поверх усіх",
    pin_desktop: "На столі",
    widget_size_label: "Масштаб:",
    scale_crisp_hint: "100% забезпечує найчіткіше зображення без розмиття",
    widget_style_label: "Стиль віджета:",
    widget_style_apple_floating: "Apple (без рамки)",
    widget_style_frosted_panel: "Суцільне скло",
    widget_style_hint: "Apple — картки парять прямо на шпалерах без зовнішнього вікна",
    glass_transparency_label: "Прозорість скла:",
    glass_transparency_hint: "0% — темне скло, 100% — максимальна прозорість",
    opt_vibrancy: "Живе розмиття Liquid Glass (без зернистості)",
    opt_taskbar: "Показувати на панелі завдань Windows",
    opt_autostart: "Запускати автоматично разом із Windows",
    opt_minimize_tray: "Згортати в системний трей при закритті",
    cancel_btn: "Скасувати",
    save_changes_btn: "Зберегти й закрити",

    tab_account: "Акаунт",
    tab_games: "Ігри",
    tab_metrics: "Метрики",
    tab_window: "Вікно",

    height_mode_label: "Висота віджета:",
    height_compact: "Компакт",
    height_standard: "Стандарт",
    height_tall: "Високий",
    height_fit_monitor: "На монітор",
    height_custom: "Власна",
    height_mode_hint: "Виберіть «На монітор» або «Власна», або потягніть за нижній край віджета",
    monitor_fill_label: "Заповнення монітора:",
    custom_height_label: "Висота (пкс):",
    custom_dock_width_label: "Ширина панелі (пкс):",
    btn_fit_now: "Під монітор",
    btn_auto_content: "Під вміст",
    resize_grip_a11y: "Змінити висоту віджета",
    resize_grip_tooltip: "Потягніть для зміни висоти • Подвійний клік: під монітор",
    dock_resize_grip_a11y: "Змінити ширину панелі",
    dock_resize_grip_tooltip: "Потягніть для зміни ширини • Подвійний клік: під монітор",
    toast_fit_monitor: "Підігнано під розмір монітора",
    toast_auto_height: "Автовисота за вмістом",

    games_source_label: "Джерело ігор:",
    games_source_recent: "Останні",
    games_source_most_played: "Топ за часом",
    games_source_pinned: "Закріплені",
    games_count_label: "Кількість ігор:",
    pinned_games_section: "ЗАКРІПЛЕНІ ІГРИ",
    games_section_most_played: "НАЙПОПУЛЯРНІШІ ІГРИ — ДОСЯГНЕННЯ",
    games_section_pinned: "ЗАКРІПЛЕНІ ІГРИ — ДОСЯГНЕННЯ",
    library_search_hint: "Знайти гру за назвою…",
    pick_from_library: "Обрати з бібліотеки",
    slot_auto_label: "Авто (Топ)",

    metrics_blocks_section: "ВИДИМІ БЛОКИ",
    metrics_details_section: "МЕТРИКИ КАРТОК І ПРОФІЛЮ",
    opt_show_stats_strip: "Панель статистики Steam",
    opt_show_games: "Блок ігор",
    opt_show_friends: "Друзі в мережі",
    opt_show_quick_launch: "Швидкий запуск",
    opt_show_playtime_chart: "Графік ігрового часу (2 тижні)",
    opt_show_achievements: "Прогрес досягнень",
    opt_show_game_playtime: "Ігровий час на картках",
    opt_show_steam_level: "Рівень Steam у заголовку",
    friends_max_label: "Максимум друзів:",
    opt_friends_in_game_only: "Тільки друзі у грі",

    stat_library_games: "ІГОР",
    stat_total_hours: "ВСЬОГО",
    stat_recent_2w: "2 ТИЖНІ",
    stat_steam_level: "РІВЕНЬ",
    playtime_2w_short: "2т",
    playtime_total_short: "всього",

    pinned_locked_toast: "Закріплено на столі • Керування через іконку в треї",
    pinned_tray_badge: "Закріплено • Налаштування в треї",

    tray_hide: "Сховати віджет",
    tray_show: "Показати віджет",
    tray_refresh: "Оновити зараз",
    tray_always_on_top: "Поверх усіх вікон",
    tray_pin_desktop: "Закріпити на столі",
    tray_settings: "Налаштування",
    tray_quit: "Вихід",
    tray_quick_peek: "Швидкий перегляд (поверх)",
    tray_layout_dock: "Режим: Горизонтальна панель",
    tray_layout_vertical: "Режим: Вертикальний Bento",

    notif_friend_playing_title: "Друг у грі",
    notif_friend_online_title: "Друг у мережі",
    notif_wishlist_deal_title: "Знижка зі списку бажаного",
    notifications_section: "СПОВІЩЕННЯ WINDOWS 11",
    opt_notify_enabled: "Увімкнути сповіщення Windows 11",
    opt_notify_friend_online: "Друг зайшов у мережу",
    opt_notify_friend_in_game: "Друг запустив гру",
    opt_notify_wishlist_sale: "Знижка на гру зі списку бажаного",
    opt_notify_favorites_only: "Тільки для обраних друзів (зірочка)",

    now_playing_badge: "У ГРІ",
    now_playing_store_btn: "Магазин",
    now_playing_shots_btn: "Скріни",
    quick_peek_esc_pill: "Швидкий перегляд • Esc",

    downloads_title: "ЗАВАНТАЖЕННЯ STEAM",
    download_paused: "Пауза",
    download_staging: "Розпакування",
    download_left_suffix: "залишилось",

    wishlist_title: "ЗНИЖКИ Й РОЗДАЧІ",
    wishlist_empty: "Наразі пропозицій немає",

    news_title: "НОВИНИ ТА ПАТЧІ",
    news_empty: "Немає свіжих новин для ваших ігор",

    rare_ach_title: "ВІТРИНА ДОСЯГНЕНЬ",
    rare_ach_perfect_suffix: "ідеальних",
    rare_ach_rarest_lbl: "Найрідкісніше",
    rare_ach_latest_lbl: "Останнє",
    ach_popular: "Популярне",
    ach_no_stats: "Steam не надав відсотків для відкритих досягнень",
    rare_ach_empty: "Відкрийте досягнення в іграх для вітрини",

    screenshots_title: "ОСТАННІ СКРІНШОТИ",
    screenshots_empty: "Скріншоти Steam ще не знайдено",
    screenshots_click_hint: "ЛКМ: копіювати зображення • ПКМ: відкрити",
    screenshot_copied: "Скріншот скопійовано в буфер обміну",
    menu_open_file: "Відкрити файл",
    menu_open_folder: "Відкрити теку",

    playtime_mode_14d: "14д",
    playtime_mode_map: "Карта",
    heatmap_less: "Менше",
    heatmap_more: "Більше",

    lucky_btn_a11y: "У що пограти?",
    lucky_tooltip_title: "У що пограти?",
    lucky_tooltip_hint: "Випадкова встановлена гра з бібліотеки",
    lucky_no_games: "Немає доступних ігор для вибору",
    disk_free_suffix: "вільно",
    installed_badge: "Встановлено",

    menu_launch_game: "Запустити гру",
    menu_store_page: "Сторінка в магазині",
    menu_achievements: "Досягнення",
    menu_steamdb: "Відкрити SteamDB",
    menu_verify_files: "Перевірити файли",
    menu_game_properties: "Властивості гри",
    menu_open_install_dir: "Відкрити теку гри",
    menu_fav_add: "Додати в обрані",
    menu_fav_remove: "Прибрати з обраних",

    xp_progress_prefix: "Досвід рівня",
    xp_remaining_suffix: "до наступного рівня",

    store_region_label: "Валюта магазину:",
    steam_path_label: "Шлях до Steam (опційно):",
    steam_path_hint: "Автовизначення з реєстру Windows",
    opt_ql_installed_only: "Тільки локально встановлені ігри",
    opt_show_now_playing: "Банер «Зараз грає»",
    opt_show_downloads: "Завантаження Steam",
    opt_show_wishlist: "Знижки Steam і роздачі Epic",
    opt_show_news: "Новини та патчі ігор",
    opt_show_rare_ach: "Вітрина досягнень",
    opt_show_screenshots: "Стрічка останніх скріншотів",
    opt_show_concurrent: "Гравці онлайн на картках",
    opt_show_xp_ring: "Кільце XP рівня навколо аватара",
    opt_show_streak_heatmap: "Серія днів та теплова карта",
    section_move_up_a11y: "Перемістити вище",
    section_move_down_a11y: "Перемістити нижче",
    layout_mode_label: "Макет:",
    layout_vertical: "Вертикальний Bento",
    layout_dock: "Горизонтальна панель",
    accent_theme_label: "Колір акценту:",
    accent_coral: "Корал",
    accent_ocean: "Океан",
    accent_emerald: "Смарагд",
    accent_amethyst: "Аметист",
    accent_mono: "Моно",
    accent_win_auto: "Win11 Авто",
    hotkey_label: "Швидкий перегляд:",
    hotkey_disabled: "Вимкнено",
    monitor_section: "МОНІТОР ТА ПОЗИЦІЯ",
    monitor_label: "Монітор:",
    anchor_label: "Прив'язка:",
    anchor_free: "Вільна",
    anchor_tl: "Верх-ліво",
    anchor_tr: "Верх-право",
    anchor_bl: "Низ-ліво",
    anchor_br: "Низ-право",
    anchor_tc: "Верх-центр",
    anchor_bc: "Низ-центр",
    anchor_margin_label: "Відступ від краю:",
};

pub const EN: UiText = UiText {
    lang: Language::English,
    not_connected: "Not connected",
    level_prefix: "Level",
    level_unknown: "Level —",
    demo_online_in_game: "Online • In-Game",
    pin_btn_a11y: "Cycle Window Pin Mode",
    minimize_btn_a11y: "Minimize to System Tray",
    minimize_tooltip: "Minimize to System Tray",
    profile_btn_a11y: "Open Own Steam Profile",
    view_profile: "View Profile",
    playing_now_prefix: "Playing now:",

    games_section_title: "LAST 3 GAMES — ACHIEVEMENT PROGRESS",
    game_details_private_title: "Game details are private on Steam",
    game_details_private_hint: "Set \"Game details\" to Public in Steam Privacy Settings",
    achievements_label: "Achievements",
    no_achievements: "No achievements",
    achievements_unavailable: "Achievements unavailable",
    launch_tooltip_title: "Click to Launch via Steam",
    launch_a11y_prefix: "Launch",
    ach_a11y_prefix: "Achievements for",
    ach_summary_a11y_prefix: "Achievements summary for",
    empty_game_slot: "Play a Steam game to track progress",

    friends_section_title: "FRIENDS ONLINE",
    no_friends_online: "No friends currently online",
    friends_private_title: "Friends list is private",
    friends_private_hint: "Set Friends List to Public in Steam",
    friends_unavailable: "Friends unavailable",
    friend_a11y_prefix: "Friend",
    friend_hint_chat: "Left-click: Open Chat • Right-click: Menu",
    friend_hint_profile: "Left-click: View Profile • Right-click: Menu",
    friend_tooltip_title: "Chat / Open Profile on Steam",
    menu_open_chat: "Open Steam Chat",
    menu_view_profile: "View Steam Profile",
    menu_copy_steamid: "Copy SteamID64",

    quick_launch_title: "QUICK LAUNCH",
    ql_a11y_prefix: "Quick Launch",
    ql_empty_a11y_prefix: "Quick Launch Empty Slot",
    ql_launch_tooltip_prefix: "Click to Launch",
    ql_empty_title: "Empty Quick Launch slot",
    ql_empty_hint: "Click to pin a game in Settings",

    playtime_section_title: "PLAYTIME • LAST 2 WEEKS",
    week_1: "Week 1",
    week_2: "Week 2",
    day_chip_prefix: "Day",
    playtime_estimated_note: "Estimated distribution from 2-week Steam data",
    playtime_exact_note: "Exact local SQLite tracking",
    playtime_empty_pill: "No playtime recorded in the last 2 weeks",
    min_unit: "min",
    hour_unit_short: "h",
    hours_unit_long: "hrs",
    playtime_day_a11y_prefix: "Playtime Day",

    deep_links_badge: "Steam Deep Links",
    open_settings: "Open Settings",
    refresh_a11y: "Refresh Steam Data",
    refresh_syncing: "Syncing with Steam Web API...",
    refresh_demo_hint: "Configure Steam account to refresh live data",
    refresh_now: "Refresh Steam data now",
    demo_mode_badge: "DEMO MODE",

    dismiss_banner: "Dismiss Banner",
    fix_in_settings: "Fix in Settings",
    retry: "Retry",
    copied_prefix: "Copied",
    settings_saved: "Settings saved",
    save_config_failed: "Failed to save config",
    autostart_failed: "Autostart update failed",
    demo_test_unavailable: "Unavailable in Demo Mode (restart without --demo)",

    welcome_title: "Welcome to RustGameLauncher",
    welcome_subtitle: "Connect your Steam account for live achievements, friends, playtime & quick launch.",
    step1_title: "Get a free Steam Web API Key",
    step1_hint: "Sign in at steamcommunity.com/dev/apikey",
    step2_title: "Paste your SteamID64 & set profile Public",
    step2_hint: "Accepts 17-digit ID or profile URL",
    configure_steam_btn: "Configure Steam Account",
    preview_demo_btn: "Preview with Demo Data",
    get_api_key_link: "Get Steam Web API Key (browser)",

    settings_title: "Settings",
    close_settings: "Close Settings",
    settings_lang_section: "LANGUAGE",
    settings_steam_section: "STEAM ACCOUNT",
    settings_api_key_label: "Steam Web API Key",
    settings_api_key_hint: "32-character Steam Web API key",
    toggle_api_key_a11y: "Toggle API Key Visibility",
    settings_get_key_link: "Get API Key at steamcommunity.com/dev/apikey",
    settings_steamid_label: "SteamID64",
    settings_steamid_hint: "76561198000000000 or profile URL",
    settings_steamid_sub: "17-digit ID or paste your steamcommunity.com/profiles/... URL",
    settings_steamid_valid: "Valid 17-digit SteamID64",
    settings_steamid_invalid: "Must be 17 digits starting with 7656119",
    test_connection_btn: "Test Connection",
    test_checking: "Checking...",
    test_connected_prefix: "Connected as",
    settings_ql_section: "QUICK LAUNCH",
    settings_ql_hint: "Click a slot and search by name. Leave all slots empty to show your most played games.",
    reset_top9_btn: "Reset to most played",
    settings_sync_section: "SYNC & INTERACTIONS",
    live_refresh_label: "Live Poll:",
    live_refresh_range: "Allowed range: 10..=300s (profile and game). Friends every 3 s",
    full_refresh_label: "Full Sync:",
    full_refresh_range: "Allowed range: 5..=120 min (library, achievements)",
    min_short: "m",
    sec_short: "s",
    friend_click_label: "Friend Left-Click:",
    friend_click_chat: "Open Chat",
    friend_click_profile: "Open Profile",
    settings_window_section: "WINDOW & WINDOWS 11",
    pin_mode_label: "Pin Mode:",
    pin_normal: "Normal",
    pin_top: "Always on Top",
    pin_desktop: "Pin to Desktop",
    widget_size_label: "Widget Size:",
    scale_crisp_hint: "100% renders sharpest at native DPI without blur",
    widget_style_label: "Widget style:",
    widget_style_apple_floating: "Apple (Frameless)",
    widget_style_frosted_panel: "Frosted Panel",
    widget_style_hint: "Apple — glass cards float directly on your wallpaper with no outer window box",
    glass_transparency_label: "Glass Transparency:",
    glass_transparency_hint: "0% — deep dark glass, 100% — ultra-clear glass",
    opt_vibrancy: "Live Liquid Glass Blur (Smooth, Grain-Free)",
    opt_taskbar: "Show in Windows Taskbar",
    opt_autostart: "Start automatically with Windows",
    opt_minimize_tray: "Hide to System Tray on close",
    cancel_btn: "Cancel",
    save_changes_btn: "Save and Close",

    tab_account: "Account",
    tab_games: "Games",
    tab_metrics: "Metrics",
    tab_window: "Window",

    height_mode_label: "Widget Height:",
    height_compact: "Compact",
    height_standard: "Standard",
    height_tall: "Tall",
    height_fit_monitor: "Fit Monitor",
    height_custom: "Custom",
    height_mode_hint: "Pick Fit Monitor or Custom, or drag the bottom edge grip to resize live",
    monitor_fill_label: "Monitor Fill:",
    custom_height_label: "Height (px):",
    custom_dock_width_label: "Dock Width (px):",
    btn_fit_now: "Fit to Monitor",
    btn_auto_content: "Auto Fit Content",
    resize_grip_a11y: "Resize Widget Height",
    resize_grip_tooltip: "Drag to resize height • Double-click: fit monitor",
    dock_resize_grip_a11y: "Resize Dock Width",
    dock_resize_grip_tooltip: "Drag to resize width • Double-click: fit monitor",
    toast_fit_monitor: "Fitted to monitor work area",
    toast_auto_height: "Auto-fitted height to content",

    games_source_label: "Games Source:",
    games_source_recent: "Recent",
    games_source_most_played: "Most Played",
    games_source_pinned: "Pinned",
    games_count_label: "Games Count:",
    pinned_games_section: "PINNED GAMES",
    games_section_most_played: "MOST PLAYED GAMES — ACHIEVEMENTS",
    games_section_pinned: "PINNED GAMES — ACHIEVEMENTS",
    library_search_hint: "Search by game name…",
    pick_from_library: "Pick from library",
    slot_auto_label: "Auto (Top)",

    metrics_blocks_section: "VISIBLE BLOCKS",
    metrics_details_section: "CARD & PROFILE METRICS",
    opt_show_stats_strip: "Steam Summary Stats Strip",
    opt_show_games: "Games Block",
    opt_show_friends: "Friends Online",
    opt_show_quick_launch: "Quick Launch",
    opt_show_playtime_chart: "Playtime Chart (2 Weeks)",
    opt_show_achievements: "Achievement Progress",
    opt_show_game_playtime: "Playtime on Game Cards",
    opt_show_steam_level: "Steam Level in Header",
    friends_max_label: "Max Friends:",
    opt_friends_in_game_only: "In-game friends only",

    stat_library_games: "GAMES",
    stat_total_hours: "TOTAL",
    stat_recent_2w: "2 WEEKS",
    stat_steam_level: "LEVEL",
    playtime_2w_short: "2w",
    playtime_total_short: "total",

    pinned_locked_toast: "Pinned to Desktop • Manage via system tray icon",
    pinned_tray_badge: "Pinned • Settings in tray",

    tray_hide: "Hide Widget",
    tray_show: "Show Widget",
    tray_refresh: "Refresh Now",
    tray_always_on_top: "Always on Top",
    tray_pin_desktop: "Pin to Desktop",
    tray_settings: "Settings",
    tray_quit: "Quit",
    tray_quick_peek: "Quick Peek (Bring to Front)",
    tray_layout_dock: "Switch to Horizontal Dock",
    tray_layout_vertical: "Switch to Vertical Bento",

    notif_friend_playing_title: "Friend started playing",
    notif_friend_online_title: "Friend came online",
    notif_wishlist_deal_title: "Wishlist Deal",
    notifications_section: "WINDOWS 11 NOTIFICATIONS",
    opt_notify_enabled: "Enable Windows 11 Notifications",
    opt_notify_friend_online: "Friend came online",
    opt_notify_friend_in_game: "Friend started a game",
    opt_notify_wishlist_sale: "Wishlist game on sale",
    opt_notify_favorites_only: "Favorite friends only (starred)",

    now_playing_badge: "PLAYING",
    now_playing_store_btn: "Store",
    now_playing_shots_btn: "Shots",
    quick_peek_esc_pill: "Quick Peek • Esc",

    downloads_title: "STEAM DOWNLOADS",
    download_paused: "Paused",
    download_staging: "Staging",
    download_left_suffix: "left",

    wishlist_title: "DEALS & GIVEAWAYS",
    wishlist_empty: "No offers available",

    news_title: "GAME NEWS & PATCHES",
    news_empty: "No recent news for your games",

    rare_ach_title: "ACHIEVEMENTS SHOWCASE",
    rare_ach_perfect_suffix: "perfect",
    rare_ach_rarest_lbl: "Rarest",
    rare_ach_latest_lbl: "Latest",
    ach_popular: "Popular",
    ach_no_stats: "No Steam percentages for unlocked achievements",
    rare_ach_empty: "Unlock achievements to populate showcase",

    screenshots_title: "RECENT SCREENSHOTS",
    screenshots_empty: "No local Steam screenshots found",
    screenshots_click_hint: "Left-click: copy image • Right-click: open",
    screenshot_copied: "Screenshot copied to clipboard",
    menu_open_file: "Open file",
    menu_open_folder: "Open folder",

    playtime_mode_14d: "14d",
    playtime_mode_map: "Map",
    heatmap_less: "Less",
    heatmap_more: "More",

    lucky_btn_a11y: "What to play?",
    lucky_tooltip_title: "Feeling Lucky?",
    lucky_tooltip_hint: "Pick a random installed game",
    lucky_no_games: "No games available to pick",
    disk_free_suffix: "free",
    installed_badge: "Installed",

    menu_launch_game: "Launch Game",
    menu_store_page: "Store Page",
    menu_achievements: "Achievements",
    menu_steamdb: "Open on SteamDB",
    menu_verify_files: "Verify Integrity",
    menu_game_properties: "Properties",
    menu_open_install_dir: "Open Install Folder",
    menu_fav_add: "Add to Favorites",
    menu_fav_remove: "Remove from Favorites",

    xp_progress_prefix: "Level XP",
    xp_remaining_suffix: "to next level",

    store_region_label: "Store Currency:",
    steam_path_label: "Steam Path Override (optional):",
    steam_path_hint: "Auto-detect from Windows Registry",
    opt_ql_installed_only: "Only locally installed games",
    opt_show_now_playing: "Now Playing Banner",
    opt_show_downloads: "Steam Downloads",
    opt_show_wishlist: "Steam deals and Epic giveaways",
    opt_show_news: "Game News & Patches",
    opt_show_rare_ach: "Achievements Showcase",
    opt_show_screenshots: "Recent Screenshots Strip",
    opt_show_concurrent: "Live Player Counts",
    opt_show_xp_ring: "Steam Level XP Ring",
    opt_show_streak_heatmap: "Gaming Streak & Heatmap",
    section_move_up_a11y: "Move up",
    section_move_down_a11y: "Move down",
    layout_mode_label: "Layout:",
    layout_vertical: "Vertical Bento",
    layout_dock: "Horizontal Dock",
    accent_theme_label: "Accent Theme:",
    accent_coral: "Coral",
    accent_ocean: "Ocean",
    accent_emerald: "Emerald",
    accent_amethyst: "Amethyst",
    accent_mono: "Mono",
    accent_win_auto: "Win11 Auto",
    hotkey_label: "Quick Peek Hotkey:",
    hotkey_disabled: "Disabled",
    monitor_section: "MONITOR & SNAP",
    monitor_label: "Monitor:",
    anchor_label: "Snap Anchor:",
    anchor_free: "Free",
    anchor_tl: "Top-Left",
    anchor_tr: "Top-Right",
    anchor_bl: "Bottom-Left",
    anchor_br: "Bottom-Right",
    anchor_tc: "Top-Center",
    anchor_bc: "Bottom-Center",
    anchor_margin_label: "Edge Margin:",
};
