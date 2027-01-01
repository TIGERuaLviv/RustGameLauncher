//! Separate Apple-style tabbed Settings OS window with Account, Games & Steam Library
//! Picker, Metrics & Blocks toggles, and Window & Style controls (with live side-by-side preview).

use egui::{
    Color32, CornerRadius, Frame, Key, Margin, RichText, Role, ScrollArea, Sense, Stroke, Vec2,
    WidgetInfo,
};

use crate::config::{
    AccentTheme, AppConfig, DashboardSection, FriendClickAction, GamesDisplaySource, Language,
    LayoutMode, MAX_ANCHOR_MARGIN_PX, MAX_DOCK_WIDTH, MAX_GAMES_COUNT, MAX_PINNED_GAMES,
    MAX_WINDOW_HEIGHT, MIN_DOCK_WIDTH, MIN_GAMES_COUNT, MIN_MONITOR_HEIGHT_PERCENT,
    MIN_WINDOW_HEIGHT, MonitorAnchor, QUICK_LAUNCH_SLOT_COUNT, QuickPeekHotkey,
    StoreCurrencyRegion, WidgetHeightMode, WidgetStyle, WindowPinMode,
    compute_window_size_for_monitor, resolve_target_monitor, validate_app_id, validate_steam_id64,
};
use crate::i18n::UiText;
use crate::models::{MonitorInfo, OwnedGameSummary, PlayerProfile};

use super::theme::{Palette, accent_palette};
use super::{UiIntent, icons};

/// Default logical width of the separate Settings OS window.
pub const SETTINGS_WINDOW_WIDTH: f32 = 480.0;

/// Default logical height of the separate Settings OS window.
pub const SETTINGS_WINDOW_HEIGHT: f32 = 640.0;

/// Stable [`egui::ViewportId`] for the separate Settings OS window.
#[must_use]
pub fn settings_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("steam_pulse_settings_viewport")
}

/// Localized OS window title for the separate Settings window.
#[must_use]
pub fn settings_window_title(lang: Language) -> String {
    format!(
        "RustGameLauncher — {}",
        UiText::for_lang(lang).settings_title
    )
}

/// Active tab inside the Apple-style Settings modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Account,
    Games,
    Metrics,
    Window,
}

/// Async connection test result shown inside the Settings modal.
#[derive(Debug, Clone, Default)]
pub enum ConnectionTestState {
    #[default]
    Idle,
    Testing,
    Success(PlayerProfile),
    Failed(String),
}

/// Editable draft state for the Settings overlay.
#[derive(Debug, Clone)]
pub struct SettingsDraft {
    pub epic: super::epic::Library,
    pub config: AppConfig,
    pub active_tab: SettingsTab,
    pub quick_launch_inputs: [String; QUICK_LAUNCH_SLOT_COUNT],
    pub pinned_game_inputs: [String; MAX_PINNED_GAMES],
    pub refresh_interval_input: String,
    pub live_refresh_input: String,
    pub diagnostics: String,
    pub show_api_key: bool,
    pub test_state: ConnectionTestState,
}

impl SettingsDraft {
    /// Builds a fresh draft copied from the active [`AppConfig`].
    #[must_use]
    pub fn from_config(cfg: &AppConfig) -> Self {
        let mut normalized = cfg.normalized();
        let mut ql_inputs = std::array::from_fn(|_| String::new());
        for (idx, slot) in normalized
            .quick_launch_app_ids
            .iter()
            .enumerate()
            .take(QUICK_LAUNCH_SLOT_COUNT)
        {
            if let Some(id) = slot {
                ql_inputs[idx] = id.to_string();
            }
        }
        let mut pinned_inputs = std::array::from_fn(|_| String::new());
        for (idx, slot) in normalized
            .pinned_game_app_ids
            .iter()
            .enumerate()
            .take(MAX_PINNED_GAMES)
        {
            if let Some(id) = slot {
                pinned_inputs[idx] = id.to_string();
            }
        }
        normalized.normalize();
        Self {
            refresh_interval_input: normalized.refresh_interval_mins.to_string(),
            live_refresh_input: normalized.live_refresh_secs.to_string(),
            config: normalized,
            active_tab: SettingsTab::Account,
            quick_launch_inputs: ql_inputs,
            epic: Default::default(),
            pinned_game_inputs: pinned_inputs,
            diagnostics: String::new(),
            show_api_key: false,
            test_state: ConnectionTestState::Idle,
        }
    }

    /// Releases transient Settings UI buffers when the Settings window closes.
    pub fn clear_transient_state(&mut self) {
        self.diagnostics.clear();
        self.diagnostics.shrink_to_fit();
        self.test_state = ConnectionTestState::Idle;
        self.show_api_key = false;
        for s in &mut self.quick_launch_inputs {
            s.clear();
            s.shrink_to_fit();
        }
        for s in &mut self.pinned_game_inputs {
            s.clear();
            s.shrink_to_fit();
        }
    }

    /// Returns `true` if `config.steam_id64` is empty or passes strict SteamID64 validation.
    #[must_use]
    pub fn is_steam_id_empty_or_valid(&self) -> bool {
        let trimmed = self.config.steam_id64.trim();
        trimmed.is_empty() || validate_steam_id64(trimmed).is_ok()
    }

    /// Assembles a normalized [`AppConfig`] from the current form fields.
    #[must_use]
    pub fn to_config(&self) -> AppConfig {
        let mut out = self.config.clone();
        out.steam_api_key = out.steam_api_key.trim().to_owned();
        out.steam_id64 = out.steam_id64.trim().to_owned();
        out.quick_launch_app_ids = parse_slot_inputs(&self.quick_launch_inputs);
        out.pinned_game_app_ids = parse_slot_inputs(&self.pinned_game_inputs);

        if let Ok(mins) = self.refresh_interval_input.trim().parse::<u32>() {
            out.refresh_interval_mins = mins;
        }
        if let Ok(secs) = self.live_refresh_input.trim().parse::<u32>() {
            out.live_refresh_secs = secs;
        }
        out.normalize();
        out
    }
}

fn parse_slot_inputs(inputs: &[String]) -> Vec<Option<u32>> {
    inputs
        .iter()
        .map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else if let Ok(id) = trimmed.parse::<u32>()
                && validate_app_id(id).is_ok()
            {
                Some(id)
            } else {
                None
            }
        })
        .collect()
}

/// Renders the Settings UI as a separate OS window via [`egui::Context::show_viewport_immediate`]
/// (falling back to an embedded `egui::Window` in single-viewport headless tests).
#[expect(clippy::too_many_arguments)]
pub fn render_settings_viewport(
    ctx: &egui::Context,
    draft: &mut SettingsDraft,
    owned_games: &[OwnedGameSummary],
    analytics: Option<&crate::models::PlaytimeAnalytics>,
    available_monitors: &[MonitorInfo],
    system_accent_rgb: Option<[u8; 3]>,
    native_pixels_per_point: f32,
    focus_quick_launch: &mut bool,
    initial_pos: Option<egui::Pos2>,
    intents: &mut Vec<UiIntent>,
) {
    let mut builder = egui::ViewportBuilder::default()
        .with_title(settings_window_title(draft.config.language))
        .with_inner_size([SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT])
        .with_min_inner_size([460.0, 560.0])
        .with_resizable(false)
        .with_decorations(true)
        .with_transparent(false)
        .with_minimize_button(false)
        .with_maximize_button(false)
        .with_close_button(true)
        .with_taskbar(true)
        .with_window_level(egui::WindowLevel::Normal);
    if let Some(pos) = initial_pos {
        builder = builder.with_position(pos);
    }

    let prev_config = draft.config.clone();
    let prev_intents_len = intents.len();

    ctx.show_viewport_immediate(settings_viewport_id(), builder, |ui, class| {
        if class == egui::ViewportClass::Immediate {
            if ui.input(|i| i.viewport().close_requested())
                || ui.input(|i| i.key_pressed(Key::Escape))
            {
                intents.push(UiIntent::CloseSettings);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                return;
            }
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgb(16, 22, 32))
                        .inner_margin(Margin::symmetric(16, 14)),
                )
                .show(ui, |ui| {
                    render_settings_body(
                        ui,
                        draft,
                        owned_games,
                        analytics,
                        available_monitors,
                        system_accent_rgb,
                        native_pixels_per_point,
                        focus_quick_launch,
                        false,
                        intents,
                    );
                });
        } else {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                intents.push(UiIntent::CloseSettings);
                return;
            }
            ui.set_min_size(Vec2::new(456.0, 560.0));
            ui.set_max_width(456.0);
            Frame::new()
                .fill(Color32::from_rgb(16, 22, 32))
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    render_settings_body(
                        ui,
                        draft,
                        owned_games,
                        analytics,
                        available_monitors,
                        system_accent_rgb,
                        native_pixels_per_point,
                        focus_quick_launch,
                        true,
                        intents,
                    );
                });
        }
    });

    if draft.config != prev_config || intents.len() != prev_intents_len {
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

#[expect(clippy::too_many_arguments)]
fn render_settings_body(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    owned_games: &[OwnedGameSummary],
    analytics: Option<&crate::models::PlaytimeAnalytics>,
    available_monitors: &[MonitorInfo],
    system_accent_rgb: Option<[u8; 3]>,
    native_pixels_per_point: f32,
    focus_quick_launch: &mut bool,
    show_inline_header: bool,
    intents: &mut Vec<UiIntent>,
) {
    let text = UiText::for_lang(draft.config.language);
    let accent = accent_palette(draft.config.accent_theme, system_accent_rgb);

    if *focus_quick_launch {
        draft.active_tab = SettingsTab::Games;
        *focus_quick_launch = false;
    }

    ui.set_min_size(ui.available_size());

    if show_inline_header {
        // Inline header (used only in single-viewport embedded fallback / headless tests).
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(text.settings_title)
                    .size(16.0)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (x_rect, x_resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                x_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.close_settings));
                if x_resp.hovered() {
                    ui.painter().rect_filled(
                        x_rect,
                        CornerRadius::same(6),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                    );
                }
                icons::close_x(ui.painter(), x_rect.shrink(5.0), Palette::TEXT_SECONDARY);
                if x_resp.clicked() {
                    intents.push(UiIntent::CloseSettings);
                }
            });
        });
        ui.add_space(8.0);
    } else {
        ui.add_space(2.0);
    }

    render_segmented_tabs(ui, &mut draft.active_tab, accent.primary, text);
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);

    // Scrollable Body reserving sticky footer space
    let body_h = (ui.available_height() - 48.0).max(160.0);
    ScrollArea::vertical()
        .id_salt(("settings_tab_scroll", draft.active_tab as u8))
        .max_height(body_h)
        .auto_shrink([false, false])
        .show(ui, |ui| match draft.active_tab {
            SettingsTab::Account => render_account_tab(ui, draft, text, intents),
            SettingsTab::Games => render_games_tab(ui, draft, owned_games, text),
            SettingsTab::Metrics => render_metrics_tab(ui, draft, analytics, text),
            SettingsTab::Window => {
                render_window_tab(
                    ui,
                    draft,
                    available_monitors,
                    system_accent_rgb,
                    native_pixels_per_point,
                    text,
                );
            }
        });

    ui.separator();
    ui.add_space(6.0);

    // Sticky Footer
    ui.horizontal(|ui| {
        if ui
            .add(
                egui::Button::new(RichText::new(text.cancel_btn).size(12.0))
                    .min_size(Vec2::new(92.0, 30.0)),
            )
            .clicked()
        {
            intents.push(UiIntent::CloseSettings);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let save_enabled = draft.is_steam_id_empty_or_valid();
            let save_fg = if draft.config.accent_theme == AccentTheme::Monochrome {
                Color32::from_rgb(16, 20, 28)
            } else {
                Color32::WHITE
            };
            let save_btn = ui.add_enabled(
                save_enabled,
                egui::Button::new(
                    RichText::new(text.save_changes_btn)
                        .size(12.0)
                        .strong()
                        .color(save_fg),
                )
                .fill(accent.primary)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(124.0, 30.0)),
            );
            if save_btn.clicked() {
                intents.push(UiIntent::SaveSettings(Box::new(draft.to_config())));
            }
            let apply = if draft.config.language == Language::Ukrainian {
                "Застосувати"
            } else {
                "Apply"
            };
            if ui
                .add_enabled(
                    save_enabled,
                    egui::Button::new(apply).min_size(Vec2::new(96., 30.)),
                )
                .clicked()
            {
                intents.push(UiIntent::ApplySettings(Box::new(draft.to_config())));
            }
        });
    });
}

fn render_segmented_tabs(
    ui: &mut egui::Ui,
    active_tab: &mut SettingsTab,
    accent: Color32,
    text: &'static UiText,
) {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 10))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 20),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            let gap = 4.0;
            let total_w = ui.available_width();
            let btn_w = ((total_w - gap * 3.0) / 4.0).max(72.0);
            let tabs = [
                (SettingsTab::Account, text.tab_account),
                (SettingsTab::Games, text.tab_games),
                (SettingsTab::Metrics, text.tab_metrics),
                (SettingsTab::Window, text.tab_window),
            ];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (tab, label) in tabs {
                    let selected = *active_tab == tab;
                    let fill = if selected {
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 58)
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if selected {
                        Stroke::new(1.0, accent)
                    } else {
                        Stroke::NONE
                    };
                    let fg = if selected {
                        Color32::WHITE
                    } else {
                        Palette::TEXT_SECONDARY
                    };
                    let mut rich = RichText::new(label).size(11.2).color(fg);
                    if selected {
                        rich = rich.strong();
                    }
                    let btn = egui::Button::new(rich)
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(btn_w, 26.0));
                    if ui.add(btn).clicked() {
                        *active_tab = tab;
                    }
                }
            });
        });
}

fn render_account_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    text: &'static UiText,
    intents: &mut Vec<UiIntent>,
) {
    section_heading(ui, text.settings_lang_section);
    ui.horizontal(|ui| {
        if ui
            .selectable_label(draft.config.language == Language::Ukrainian, "Українська")
            .clicked()
        {
            draft.config.language = Language::Ukrainian;
        }
        if ui
            .selectable_label(draft.config.language == Language::English, "English")
            .clicked()
        {
            draft.config.language = Language::English;
        }
    });

    ui.add_space(12.0);
    section_heading(ui, text.settings_steam_section);

    ui.label(
        RichText::new(text.settings_api_key_label)
            .size(11.0)
            .color(Palette::TEXT_SECONDARY),
    );
    ui.horizontal(|ui| {
        let key_w = (ui.available_width() - 34.0).max(120.0);
        ui.add_sized(
            [key_w, 26.0],
            egui::TextEdit::singleline(&mut draft.config.steam_api_key)
                .password(!draft.show_api_key)
                .hint_text(text.settings_api_key_hint),
        );
        let (eye_rect, eye_resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
        eye_resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text.toggle_api_key_a11y));
        ui.painter()
            .rect_filled(eye_rect, CornerRadius::same(6), Palette::SUBTLE_TILE_BG);
        icons::eye(
            ui.painter(),
            eye_rect.shrink(5.0),
            draft.show_api_key,
            Palette::TEXT_SECONDARY,
        );
        if eye_resp.clicked() {
            draft.show_api_key = !draft.show_api_key;
        }
    });
    if ui
        .link(
            RichText::new(text.settings_get_key_link)
                .size(9.8)
                .color(Palette::ACCENT_BLUE),
        )
        .clicked()
    {
        ui.ctx().open_url(egui::OpenUrl::new_tab(
            "https://steamcommunity.com/dev/apikey",
        ));
    }

    ui.add_space(10.0);
    ui.label(
        RichText::new(text.settings_steamid_label)
            .size(11.0)
            .color(Palette::TEXT_SECONDARY),
    );
    let sid_resp = ui.add_sized(
        [ui.available_width(), 26.0],
        egui::TextEdit::singleline(&mut draft.config.steam_id64)
            .hint_text(text.settings_steamid_hint),
    );
    if sid_resp.changed() {
        let extracted = crate::config::normalize_steam_id_input(&draft.config.steam_id64);
        if extracted != draft.config.steam_id64 {
            draft.config.steam_id64 = extracted;
        }
    }
    ui.label(
        RichText::new(text.settings_steamid_sub)
            .size(9.0)
            .color(Palette::TEXT_MUTED),
    );

    let trimmed_sid = draft.config.steam_id64.trim();
    if !trimmed_sid.is_empty() {
        match validate_steam_id64(trimmed_sid) {
            Ok(_) => {
                ui.label(
                    RichText::new(text.settings_steamid_valid)
                        .size(9.5)
                        .color(Palette::STATUS_ONLINE_TEXT),
                );
            }
            Err(_) => {
                ui.label(
                    RichText::new(text.settings_steamid_invalid)
                        .size(9.5)
                        .color(Palette::ERROR_TEXT),
                );
            }
        }
    }

    ui.add_space(8.0);
    let can_test = !draft.config.steam_api_key.trim().is_empty()
        && validate_steam_id64(trimmed_sid).is_ok()
        && !matches!(draft.test_state, ConnectionTestState::Testing);
    ui.horizontal(|ui| {
        let test_btn = ui.add_enabled(
            can_test,
            egui::Button::new(RichText::new(text.test_connection_btn).size(11.0)),
        );
        if test_btn.clicked() {
            draft.test_state = ConnectionTestState::Testing;
            intents.push(UiIntent::TestConnection {
                api_key: draft.config.steam_api_key.trim().to_owned(),
                steam_id64: trimmed_sid.to_owned(),
            });
        }

        match &draft.test_state {
            ConnectionTestState::Idle => {}
            ConnectionTestState::Testing => {
                ui.label(
                    RichText::new(text.test_checking)
                        .size(10.0)
                        .color(Palette::WARN_TEXT),
                );
            }
            ConnectionTestState::Success(profile) => {
                let lvl = profile
                    .steam_level
                    .map(|l| format!(" ({} {l})", text.level_prefix))
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "{} {}{lvl}",
                        text.test_connected_prefix, profile.persona_name
                    ))
                    .size(10.0)
                    .color(Palette::STATUS_ONLINE_TEXT),
                );
            }
            ConnectionTestState::Failed(msg) => {
                ui.label(RichText::new(msg).size(9.5).color(Palette::ERROR_TEXT));
            }
        }
    });

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.store_region_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for (region, label) in [
            (StoreCurrencyRegion::Ua, "UAH (₴)"),
            (StoreCurrencyRegion::Us, "USD ($)"),
            (StoreCurrencyRegion::Eu, "EUR (€)"),
        ] {
            if ui
                .selectable_label(draft.config.store_region == region, label)
                .clicked()
            {
                draft.config.store_region = region;
            }
        }
    });

    ui.add_space(8.0);
    let path_lbl = ui.label(
        RichText::new(text.steam_path_label)
            .size(11.0)
            .color(Palette::TEXT_SECONDARY),
    );
    ui.add_sized(
        [ui.available_width(), 24.0],
        egui::TextEdit::singleline(&mut draft.config.steam_install_path_override)
            .hint_text(text.steam_path_hint),
    )
    .labelled_by(path_lbl.id);
    let uk = draft.config.language == Language::Ukrainian;
    section_heading(
        ui,
        if uk {
            "Діагностика"
        } else {
            "Diagnostics"
        },
    );
    ui.add(
        egui::Label::new(
            RichText::new(&draft.diagnostics)
                .small()
                .color(Palette::TEXT_SECONDARY),
        )
        .wrap(),
    );
    ui.checkbox(
        &mut draft.config.auto_update,
        if uk {
            "Підписані оновлення з GitHub під час запуску"
        } else {
            "Signed GitHub updates on startup"
        },
    );
    ui.small(if uk {
        "Друзі • кожні 3 с після відповіді Steam"
    } else {
        "Friends • 3 s after each Steam response"
    });
    ui.add_space(8.0);
}

fn render_games_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    owned_games: &[OwnedGameSummary],
    text: &'static UiText,
) {
    // Games Block Source & Count
    section_heading(ui, text.games_source_label);
    ui.horizontal(|ui| {
        if ui
            .selectable_label(
                draft.config.games_display_source == GamesDisplaySource::Recent,
                text.games_source_recent,
            )
            .clicked()
        {
            draft.config.games_display_source = GamesDisplaySource::Recent;
        }
        if ui
            .selectable_label(
                draft.config.games_display_source == GamesDisplaySource::MostPlayed,
                text.games_source_most_played,
            )
            .clicked()
        {
            draft.config.games_display_source = GamesDisplaySource::MostPlayed;
        }
        if ui
            .selectable_label(
                draft.config.games_display_source == GamesDisplaySource::Pinned,
                text.games_source_pinned,
            )
            .clicked()
        {
            draft.config.games_display_source = GamesDisplaySource::Pinned;
        }
    });

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(text.games_count_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for count in MIN_GAMES_COUNT..=MAX_GAMES_COUNT {
            if ui
                .selectable_label(draft.config.games_count == count, count.to_string())
                .clicked()
            {
                draft.config.games_count = count;
            }
        }
    });

    let lang = draft.config.language;

    // Pinned Games Picker (visible when GamesDisplaySource::Pinned)
    if draft.config.games_display_source == GamesDisplaySource::Pinned {
        ui.add_space(10.0);
        section_heading(ui, text.pinned_games_section);
        let visible_pinned = usize::from(
            draft
                .config
                .games_count
                .clamp(MIN_GAMES_COUNT, MAX_GAMES_COUNT),
        );
        let mut changed_pinned = false;
        for (idx, slot_input) in draft
            .pinned_game_inputs
            .iter_mut()
            .enumerate()
            .take(visible_pinned)
        {
            if render_library_slot_picker(
                ui,
                "pinned_game_picker",
                idx,
                slot_input,
                owned_games,
                lang,
                text,
                draft
                    .config
                    .epic_enabled
                    .then(|| (draft.epic.games(), &mut draft.config.epic_pinned[idx])),
            ) {
                changed_pinned = true;
            }
        }
        if changed_pinned {
            draft.config.pinned_game_app_ids = parse_slot_inputs(&draft.pinned_game_inputs);
        }
    }

    ui.add_space(10.);
    section_heading(ui, "Epic Games");
    let uk = lang == Language::Ukrainian;
    if ui
        .checkbox(
            &mut draft.config.epic_enabled,
            if uk {
                "Показувати встановлені ігри Epic"
            } else {
                "Show installed Epic games"
            },
        )
        .changed()
    {
        ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
    }
    ui.checkbox(
        &mut draft.config.epic_friends,
        if uk {
            "Друзі Epic онлайн"
        } else {
            "Epic friends online"
        },
    );
    if draft.config.epic_friends {
        ui.checkbox(
            &mut draft.config.epic_auto_connect,
            if uk {
                "Підключати друзів автоматично під час запуску віджета"
            } else {
                "Connect friends automatically when the widget starts"
            },
        );
        ui.small(if uk{"За потреби віджет запустить Epic, відкриє друзів і згорне нове вікно. Увійди в Epic один раз і залиш лаунчер запущеним. Для повторного підключення натисни значок друзів із жовтою крапкою."}else{"The widget can start Epic, open Friends and minimize the new window. Sign in once and leave Epic running. Click the friends icon with the yellow dot to reconnect."});
    }
    if draft.config.epic_enabled {
        ui.horizontal_wrapped(|ui| {
            let count = draft.epic.games().len();
            ui.label(
                if draft.epic.ready.as_ref().is_none_or(|r| r.get().is_none()) {
                    if uk {
                        "Пошук ігор…"
                    } else {
                        "Scanning…"
                    }
                    .to_owned()
                } else if uk {
                    format!("Знайдено ігор • {count}")
                } else {
                    format!("Games found • {count}")
                },
            );
            if ui
                .small_button(if uk {
                    "Сканувати знову"
                } else {
                    "Rescan"
                })
                .clicked()
            {
                draft.epic = Default::default();
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
        });
        ui.small(if uk {
            "Вибери гру з позначкою Epic у слоті нижче. Для запуску потрібен Epic Games Launcher."
        } else {
            "Select an Epic game in a slot below. Launching requires Epic Games Launcher."
        });
    }
    // Quick Launch
    ui.add_space(12.0);
    section_heading(ui, text.settings_ql_section);
    ui.horizontal(|ui| {
        ui.label(if uk {
            "Кількість ігор"
        } else {
            "Game count"
        });
        for n in [3, 5, 7, 9, 10, 12] {
            ui.selectable_value(&mut draft.config.quick_launch_count, n, n.to_string());
        }
    });
    ui.checkbox(
        &mut draft.config.quick_launch_installed_only,
        text.opt_ql_installed_only,
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new(text.settings_ql_hint)
            .size(9.5)
            .color(Palette::TEXT_MUTED),
    );
    ui.add_space(4.0);

    let mut changed_ql = false;
    for (idx, slot_input) in draft
        .quick_launch_inputs
        .iter_mut()
        .enumerate()
        .take(draft.config.quick_launch_count)
    {
        if render_library_slot_picker(
            ui,
            "ql_game_picker",
            idx,
            slot_input,
            owned_games,
            lang,
            text,
            draft
                .config
                .epic_enabled
                .then(|| (draft.epic.games(), &mut draft.config.epic_slots[idx])),
        ) {
            changed_ql = true;
        }
    }
    if changed_ql {
        draft.config.quick_launch_app_ids = parse_slot_inputs(&draft.quick_launch_inputs);
    }

    ui.add_space(8.0);
    if ui
        .add(egui::Button::new(
            RichText::new(text.reset_top9_btn).size(10.5),
        ))
        .clicked()
    {
        for slot in &mut draft.quick_launch_inputs {
            slot.clear();
        }
        draft.config.epic_slots.fill(String::new());
        draft.config.quick_launch_app_ids = vec![None; QUICK_LAUNCH_SLOT_COUNT];
    }
    ui.add_space(8.0);
}

#[allow(clippy::too_many_arguments)]
fn render_library_slot_picker(
    ui: &mut egui::Ui,
    salt_prefix: &str,
    idx: usize,
    slot_input: &mut String,
    owned_games: &[OwnedGameSummary],
    lang: Language,
    text: &'static UiText,
    mut epic: Option<(&[crate::epic::Game], &mut String)>,
) -> bool {
    let mut changed = false;
    let current_id = slot_input
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&id| validate_app_id(id).is_ok());

    let active = epic.as_ref().is_some_and(|(_, id)| !id.is_empty());
    let selected_label = if let Some((games, id)) = epic.as_ref().filter(|_| active) {
        let name = games
            .iter()
            .find(|g| g.id == **id)
            .map(|g| g.title.as_str())
            .unwrap_or(if lang == Language::Ukrainian {
                "Недоступна"
            } else {
                "Unavailable"
            });
        format!("Epic · {}", short_label(name, 18))
    } else {
        match current_id {
            Some(id) => owned_games
                .iter()
                .find(|g| g.app_id == id)
                .map(|g| short_label(&g.name, 22))
                .unwrap_or_else(|| text.pick_from_library.to_owned()),
            None => text.slot_auto_label.to_owned(),
        }
    };

    let hrs_unit = match lang {
        Language::Ukrainian => "г",
        Language::English => "h",
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let lbl_resp = ui.add_sized(
            [22.0, 22.0],
            egui::Label::new(
                RichText::new(format!("#{}", idx + 1))
                    .size(10.0)
                    .color(Palette::TEXT_MUTED),
            ),
        );

        let combo_w = (ui.available_width() - 68.0).clamp(150.0, 380.0);
        let key = ui.make_persistent_id((salt_prefix, idx, "search"));
        let combo_resp = egui::ComboBox::from_id_salt((salt_prefix, idx))
            .width(combo_w)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .height(290.0)
            .selected_text(RichText::new(selected_label).size(10.5))
            .show_ui(ui, |ui| {
                let previous = ui.data(|d| d.get_temp::<String>(key));
                let mut search = previous.clone().unwrap_or_default();
                let response = ui.add(
                    egui::TextEdit::singleline(&mut search)
                        .desired_width(combo_w - 24.)
                        .hint_text(text.library_search_hint),
                );
                if previous.is_none() {
                    response.request_focus();
                }
                let query = search.trim().to_lowercase();
                ui.data_mut(|d| d.insert_temp(key, search));
                let search_query_lower = query.as_str();
                if ui
                    .selectable_label(!active && current_id.is_none(), text.slot_auto_label)
                    .clicked()
                {
                    slot_input.clear();
                    changed = true;
                    ui.close();
                }

                let mut found = false;
                if let Some((games, id)) = epic.as_mut() {
                    for game in games.iter().filter(|g| {
                        search_query_lower.is_empty()
                            || g.title.to_lowercase().contains(search_query_lower)
                            || "epic".contains(search_query_lower)
                    }) {
                        found = true;
                        if ui
                            .selectable_label(
                                **id == game.id,
                                format!("Epic · {}", short_label(&game.title, 40)),
                            )
                            .clicked()
                        {
                            id.clone_from(&game.id);
                            ui.close();
                            return;
                        }
                    }
                }
                if owned_games.is_empty() && query.is_empty() {
                    ui.label(
                        RichText::new(text.pick_from_library)
                            .size(9.5)
                            .color(Palette::TEXT_MUTED),
                    );
                } else {
                    let filtered_steam: Vec<usize> = owned_games
                        .iter()
                        .enumerate()
                        .filter(|(_, g)| {
                            search_query_lower.is_empty()
                                || g.name.to_lowercase().contains(search_query_lower)
                                || "steam".contains(search_query_lower)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    if !filtered_steam.is_empty() {
                        found = true;
                        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
                        let mut picked_id = None;
                        egui::ScrollArea::vertical()
                            .id_salt((salt_prefix, idx, "steam_rows"))
                            .max_height(220.0)
                            .auto_shrink([false, true])
                            .show_rows(ui, row_h, filtered_steam.len(), |ui, range| {
                                for &gi in &filtered_steam[range] {
                                    let game = &owned_games[gi];
                                    let hrs = game.playtime_forever_mins / 60;
                                    let item_label = format!(
                                        "Steam · {} ({hrs}{hrs_unit})",
                                        short_label(&game.name, 36)
                                    );
                                    if ui
                                        .selectable_label(
                                            !active && current_id == Some(game.app_id),
                                            item_label,
                                        )
                                        .clicked()
                                    {
                                        picked_id = Some(game.app_id);
                                    }
                                }
                            });
                        if let Some(id) = picked_id {
                            *slot_input = id.to_string();
                            ui.close();
                            changed = true;
                        }
                    }
                }
                if !found && !query.is_empty() {
                    ui.small(if lang == Language::Ukrainian {
                        "Ігор не знайдено"
                    } else {
                        "No matching games"
                    });
                }
            });
        if combo_resp.inner.is_none() {
            ui.data_mut(|d| d.remove::<String>(key));
        }
        combo_resp.response.labelled_by(lbl_resp.id);

        if active && ui.small_button("× Epic").clicked() {
            changed = true;
        }
        if changed && let Some((_, id)) = epic.as_mut() {
            id.clear();
        }

        if !active && !slot_input.is_empty() && ui.small_button("×").clicked() {
            slot_input.clear();
            changed = true;
        }
    });
    ui.add_space(2.0);
    changed
}

fn render_metrics_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    analytics: Option<&crate::models::PlaytimeAnalytics>,
    text: &'static UiText,
) {
    let uk = draft.config.language == Language::Ukrainian;
    if ui
        .button(if uk {
            "Компактний режим • гра і друзі"
        } else {
            "Compact preset • game and friends"
        })
        .clicked()
    {
        let c = &mut draft.config;
        c.layout_mode = LayoutMode::VerticalBento;
        c.widget_height_mode = WidgetHeightMode::Compact;
        c.show_now_playing_banner = true;
        c.show_friends_block = true;
        c.show_games_block = false;
        c.show_stats_strip = false;
        c.show_downloads_card = false;
        c.show_quick_launch_block = false;
        c.show_playtime_chart = false;
        c.show_wishlist_deals = false;
        c.show_game_news = false;
        c.show_rare_achievements = false;
        c.show_screenshots_strip = false;
    }
    section_heading(ui, text.metrics_blocks_section);
    let mut move_swap: Option<(usize, usize)> = None;
    let total_sections = draft.config.section_order.len();
    for idx in 0..total_sections {
        let section = draft.config.section_order[idx];
        let row = ui
            .horizontal(|ui| {
                let grip = ui
                    .add(egui::Label::new("≡").sense(Sense::drag()))
                    .on_hover_cursor(egui::CursorIcon::Grab);
                grip.dnd_set_drag_payload(section);
                ui.spacing_mut().item_spacing.x = 3.0;
                let up_btn = ui.add_enabled(
                    idx > 0,
                    egui::Button::new(RichText::new("↑").size(10.0))
                        .min_size(Vec2::new(18.0, 18.0)),
                );
                up_btn.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, idx > 0, text.section_move_up_a11y)
                });
                if up_btn.clicked() {
                    move_swap = Some((idx, idx - 1));
                }
                let dn_btn = ui.add_enabled(
                    idx + 1 < total_sections,
                    egui::Button::new(RichText::new("↓").size(10.0))
                        .min_size(Vec2::new(18.0, 18.0)),
                );
                dn_btn.widget_info(|| {
                    WidgetInfo::labeled(
                        Role::Button,
                        idx + 1 < total_sections,
                        text.section_move_down_a11y,
                    )
                });
                if dn_btn.clicked() {
                    move_swap = Some((idx, idx + 1));
                }
                ui.add_space(3.0);
                match section {
                    DashboardSection::NowPlaying => {
                        ui.checkbox(
                            &mut draft.config.show_now_playing_banner,
                            text.opt_show_now_playing,
                        );
                    }
                    DashboardSection::StatsStrip => {
                        ui.checkbox(
                            &mut draft.config.show_stats_strip,
                            text.opt_show_stats_strip,
                        );
                    }
                    DashboardSection::Downloads => {
                        ui.checkbox(
                            &mut draft.config.show_downloads_card,
                            text.opt_show_downloads,
                        );
                    }
                    DashboardSection::Games => {
                        ui.checkbox(&mut draft.config.show_games_block, text.opt_show_games);
                    }
                    DashboardSection::FriendsAndQuickLaunch => {
                        ui.checkbox(&mut draft.config.show_friends_block, text.opt_show_friends);
                        ui.checkbox(
                            &mut draft.config.show_quick_launch_block,
                            text.opt_show_quick_launch,
                        );
                    }
                    DashboardSection::Playtime => {
                        ui.checkbox(
                            &mut draft.config.show_playtime_chart,
                            text.opt_show_playtime_chart,
                        );
                    }
                    DashboardSection::WishlistDeals => {
                        ui.checkbox(
                            &mut draft.config.show_wishlist_deals,
                            text.opt_show_wishlist,
                        );
                    }
                    DashboardSection::GameNews => {
                        ui.checkbox(&mut draft.config.show_game_news, text.opt_show_news);
                    }
                    DashboardSection::RareAchievements => {
                        ui.checkbox(
                            &mut draft.config.show_rare_achievements,
                            text.opt_show_rare_ach,
                        );
                    }
                    DashboardSection::Screenshots => {
                        ui.checkbox(
                            &mut draft.config.show_screenshots_strip,
                            text.opt_show_screenshots,
                        );
                    }
                }
            })
            .response;
        if section == DashboardSection::RareAchievements && draft.config.show_rare_achievements {
            use crate::config::AchievementMode::*;
            let labels = if uk {
                [
                    "Рідкісне й останнє",
                    "Останні",
                    "Найрідкісніші",
                    "Найпопулярніші",
                ]
            } else {
                ["Rarest and latest", "Latest", "Rarest", "Most popular"]
            };
            let choices = [Mixed, Latest, Rarest, Popular];
            let selected = choices
                .iter()
                .position(|m| *m == draft.config.achievement_mode)
                .unwrap_or_default();
            ui.indent("achievement_options", |ui| {
                egui::ComboBox::from_label(if uk { "Порядок" } else { "Order" })
                    .width(175.0)
                    .selected_text(labels[selected])
                    .show_ui(ui, |ui| {
                        for (mode,label) in choices.into_iter().zip(labels) {
                            ui.selectable_value(&mut draft.config.achievement_mode, mode, label);
                        }
                    });
                ui.small(if uk {"З показаних ігор. Відсоток показує, скільки гравців Steam отримали досягнення."} else {"From displayed games. Percentages show how many Steam players earned each achievement."});
            });
        }
        if row.dnd_hover_payload::<DashboardSection>().is_some() {
            ui.painter().hline(
                row.rect.x_range(),
                row.rect.bottom(),
                Stroke::new(2., Palette::ACCENT_BLUE),
            );
        }
        if let Some(source) = row.dnd_release_payload::<DashboardSection>()
            && let Some(from) = draft
                .config
                .section_order
                .iter()
                .position(|x| *x == *source)
        {
            move_swap = Some((from, idx));
        }
    }
    if let Some((a, b)) = move_swap {
        let moved = draft.config.section_order.remove(a);
        draft.config.section_order.insert(b, moved);
    }
    if let Some(history) = analytics {
        ui.collapsing(
            if uk {
                "Час гри за місяць і рік"
            } else {
                "Monthly and annual playtime"
            },
            |ui| {
                use chrono::Datelike;
                ui.small(if uk {
                    "За локальними записами віджета"
                } else {
                    "Based on local tracking"
                });
                let anchor = history
                    .heatmap_28_days
                    .last()
                    .map(|d| d.date)
                    .unwrap_or_else(|| chrono::Local::now().date_naive());
                let daily_30 = &history.daily[1..];
                for (is_monthly, title, values) in [
                    (
                        false,
                        if uk {
                            "Останні 30 днів"
                        } else {
                            "Last 30 days"
                        },
                        daily_30,
                    ),
                    (
                        true,
                        if uk {
                            "Останні 12 місяців"
                        } else {
                            "Last 12 months"
                        },
                        history.monthly.as_slice(),
                    ),
                ] {
                    let total = values.iter().sum::<u32>();
                    ui.label(format!(
                        "{title}  ·  {} h {:02} min",
                        total / 60,
                        total % 60
                    ));
                    let max = values.iter().max().copied().unwrap_or(0).max(1) as f32;
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 48.), Sense::hover());
                    let w = rect.width() / values.len() as f32;
                    for (i, &v) in values.iter().enumerate() {
                        let x = rect.left() + w * i as f32;
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(x, rect.bottom() - (v as f32 / max * 46.).max(1.)),
                            egui::pos2(x + w - 2., rect.bottom()),
                        );
                        ui.painter().rect_filled(bar, 2., Palette::ACCENT_BLUE);
                        if response
                            .hover_pos()
                            .is_some_and(|p| p.x >= x && p.x < x + w)
                        {
                            let label = if is_monthly {
                                let total_months =
                                    anchor.year() * 12 + anchor.month0() as i32 - (11 - i as i32);
                                format!(
                                    "{:04}-{:02}",
                                    total_months.div_euclid(12),
                                    total_months.rem_euclid(12) + 1
                                )
                            } else {
                                let offset = (values.len() - 1 - i) as i64;
                                (anchor - chrono::Duration::days(offset))
                                    .format("%Y-%m-%d")
                                    .to_string()
                            };
                            response.clone().on_hover_text(format!(
                                "{label} · {} h {:02} min",
                                v / 60,
                                v % 60
                            ));
                        }
                    }
                }
            },
        );
    }

    ui.add_space(10.0);
    section_heading(ui, text.metrics_details_section);
    ui.checkbox(
        &mut draft.config.show_achievements,
        text.opt_show_achievements,
    );
    ui.checkbox(
        &mut draft.config.show_game_playtime,
        text.opt_show_game_playtime,
    );
    ui.checkbox(
        &mut draft.config.show_steam_level,
        text.opt_show_steam_level,
    );
    ui.checkbox(
        &mut draft.config.show_concurrent_players,
        text.opt_show_concurrent,
    );
    ui.checkbox(&mut draft.config.show_xp_ring, text.opt_show_xp_ring);
    ui.checkbox(
        &mut draft.config.show_streak_and_heatmap,
        text.opt_show_streak_heatmap,
    );

    ui.add_space(10.0);
    section_heading(ui, text.friends_section_title);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(text.friends_max_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for count in [3_u8, 5, 7, 10, 12] {
            if ui
                .selectable_label(draft.config.friends_max_visible == count, count.to_string())
                .clicked()
            {
                draft.config.friends_max_visible = count;
            }
        }
    });
    ui.add_space(4.0);
    ui.checkbox(
        &mut draft.config.friends_in_game_only,
        text.opt_friends_in_game_only,
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.friend_click_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        if ui
            .selectable_label(
                draft.config.friend_click_action == FriendClickAction::Chat,
                text.friend_click_chat,
            )
            .clicked()
        {
            draft.config.friend_click_action = FriendClickAction::Chat;
        }
        if ui
            .selectable_label(
                draft.config.friend_click_action == FriendClickAction::Profile,
                text.friend_click_profile,
            )
            .clicked()
        {
            draft.config.friend_click_action = FriendClickAction::Profile;
        }
    });

    ui.add_space(12.0);
    section_heading(ui, text.notifications_section);
    ui.checkbox(&mut draft.config.notify_enabled, text.opt_notify_enabled);
    ui.add_enabled_ui(draft.config.notify_enabled, |ui| {
        ui.checkbox(
            &mut draft.config.notify_friend_online,
            text.opt_notify_friend_online,
        );
        ui.checkbox(
            &mut draft.config.notify_friend_in_game,
            text.opt_notify_friend_in_game,
        );
        ui.checkbox(
            &mut draft.config.notify_wishlist_sale,
            text.opt_notify_wishlist_sale,
        );
        ui.checkbox(
            &mut draft.config.notify_favorites_only,
            text.opt_notify_favorites_only,
        );
    });
    ui.add_space(8.0);
}

fn render_window_tab(
    ui: &mut egui::Ui,
    draft: &mut SettingsDraft,
    available_monitors: &[MonitorInfo],
    system_accent_rgb: Option<[u8; 3]>,
    native_pixels_per_point: f32,
    text: &'static UiText,
) {
    section_heading(ui, text.settings_window_section);

    let target_mon = resolve_target_monitor(&draft.config, available_monitors);
    let (resolved_w, resolved_h) =
        compute_window_size_for_monitor(&draft.config, target_mon, native_pixels_per_point);

    // Window Height Preset (Compact / Standard / Tall / Fit Monitor / Custom)
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
        ui.label(
            RichText::new(text.height_mode_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        if ui
            .selectable_label(
                draft.config.widget_height_mode == WidgetHeightMode::Compact,
                text.height_compact,
            )
            .clicked()
        {
            draft.config.widget_height_mode = WidgetHeightMode::Compact;
            draft.config.games_count = 3;
            draft.config.friends_max_visible = 3;
            draft.config.show_stats_strip = false;
        }
        if ui
            .selectable_label(
                draft.config.widget_height_mode == WidgetHeightMode::Standard,
                text.height_standard,
            )
            .clicked()
        {
            draft.config.widget_height_mode = WidgetHeightMode::Standard;
            draft.config.games_count = 3;
            draft.config.friends_max_visible = 5;
            draft.config.show_stats_strip = true;
        }
        if ui
            .selectable_label(
                draft.config.widget_height_mode == WidgetHeightMode::Tall,
                text.height_tall,
            )
            .clicked()
        {
            draft.config.widget_height_mode = WidgetHeightMode::Tall;
            draft.config.games_count = 5;
            draft.config.friends_max_visible = 7;
            draft.config.show_stats_strip = true;
        }
        if ui
            .selectable_label(
                draft.config.widget_height_mode == WidgetHeightMode::FitMonitor,
                text.height_fit_monitor,
            )
            .clicked()
        {
            draft.config.widget_height_mode = WidgetHeightMode::FitMonitor;
        }
        if ui
            .selectable_label(
                draft.config.widget_height_mode == WidgetHeightMode::Custom,
                text.height_custom,
            )
            .clicked()
        {
            draft.config.widget_height_mode = WidgetHeightMode::Custom;
            match draft.config.layout_mode {
                LayoutMode::VerticalBento => {
                    if draft.config.custom_window_height.is_none() {
                        draft.config.custom_window_height = Some(
                            resolved_h
                                .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
                                .round() as u16,
                        );
                    }
                }
                LayoutMode::HorizontalDock => {
                    if draft.config.custom_dock_width.is_none() {
                        draft.config.custom_dock_width =
                            Some(resolved_w.clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH).round() as u16);
                    }
                }
            }
        }
    });
    match draft.config.widget_height_mode {
        WidgetHeightMode::FitMonitor => {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let lbl = ui.label(
                    RichText::new(text.monitor_fill_label)
                        .size(11.0)
                        .color(Palette::TEXT_SECONDARY),
                );
                ui.add(
                    egui::Slider::new(
                        &mut draft.config.monitor_height_percent,
                        MIN_MONITOR_HEIGHT_PERCENT..=100,
                    )
                    .show_value(false),
                )
                .labelled_by(lbl.id);
                let live_px = match draft.config.layout_mode {
                    LayoutMode::VerticalBento => resolved_h.round() as u32,
                    LayoutMode::HorizontalDock => resolved_w.round() as u32,
                };
                ui.label(
                    RichText::new(format!(
                        "{}% ({live_px} px)",
                        draft.config.monitor_height_percent
                    ))
                    .size(10.5)
                    .strong()
                    .color(Palette::TEXT_PRIMARY),
                );
            });
        }
        WidgetHeightMode::Custom => {
            ui.add_space(4.0);
            match draft.config.layout_mode {
                LayoutMode::VerticalBento => {
                    let mut h_val = draft.config.custom_window_height.unwrap_or_else(|| {
                        resolved_h
                            .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
                            .round() as u16
                    });
                    ui.horizontal(|ui| {
                        let lbl = ui.label(
                            RichText::new(text.custom_height_label)
                                .size(11.0)
                                .color(Palette::TEXT_SECONDARY),
                        );
                        let resp = ui
                            .add(
                                egui::Slider::new(
                                    &mut h_val,
                                    MIN_WINDOW_HEIGHT as u16..=MAX_WINDOW_HEIGHT as u16,
                                )
                                .show_value(false),
                            )
                            .labelled_by(lbl.id);
                        if resp.changed() {
                            draft.config.custom_window_height = Some(h_val);
                        }
                        ui.label(
                            RichText::new(format!("{h_val} px"))
                                .size(10.5)
                                .strong()
                                .color(Palette::TEXT_PRIMARY),
                        );
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(
                                RichText::new(text.btn_fit_now).size(10.0),
                            ))
                            .clicked()
                        {
                            draft.config.widget_height_mode = WidgetHeightMode::FitMonitor;
                        }
                        if ui
                            .add(egui::Button::new(
                                RichText::new(text.btn_auto_content).size(10.0),
                            ))
                            .clicked()
                        {
                            draft.config.widget_height_mode = WidgetHeightMode::Standard;
                            draft.config.custom_window_height = None;
                        }
                    });
                }
                LayoutMode::HorizontalDock => {
                    let mut w_val = draft.config.custom_dock_width.unwrap_or_else(|| {
                        resolved_w.clamp(MIN_DOCK_WIDTH, MAX_DOCK_WIDTH).round() as u16
                    });
                    ui.horizontal(|ui| {
                        let lbl = ui.label(
                            RichText::new(text.custom_dock_width_label)
                                .size(11.0)
                                .color(Palette::TEXT_SECONDARY),
                        );
                        let resp = ui
                            .add(
                                egui::Slider::new(
                                    &mut w_val,
                                    MIN_DOCK_WIDTH as u16..=MAX_DOCK_WIDTH as u16,
                                )
                                .show_value(false),
                            )
                            .labelled_by(lbl.id);
                        if resp.changed() {
                            draft.config.custom_dock_width = Some(w_val);
                        }
                        ui.label(
                            RichText::new(format!("{w_val} px"))
                                .size(10.5)
                                .strong()
                                .color(Palette::TEXT_PRIMARY),
                        );
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(
                                RichText::new(text.btn_fit_now).size(10.0),
                            ))
                            .clicked()
                        {
                            draft.config.widget_height_mode = WidgetHeightMode::FitMonitor;
                        }
                    });
                }
            }
        }
        WidgetHeightMode::Compact | WidgetHeightMode::Standard | WidgetHeightMode::Tall => {}
    }
    ui.label(
        RichText::new(text.height_mode_hint)
            .size(9.0)
            .color(Palette::TEXT_MUTED),
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.pin_mode_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        if ui
            .selectable_label(
                draft.config.window_pin_mode == WindowPinMode::Normal,
                text.pin_normal,
            )
            .clicked()
        {
            draft.config.window_pin_mode = WindowPinMode::Normal;
        }
        if ui
            .selectable_label(
                draft.config.window_pin_mode == WindowPinMode::AlwaysOnTop,
                text.pin_top,
            )
            .clicked()
        {
            draft.config.window_pin_mode = WindowPinMode::AlwaysOnTop;
        }
        if ui
            .selectable_label(
                draft.config.window_pin_mode == WindowPinMode::PinToDesktop,
                text.pin_desktop,
            )
            .clicked()
        {
            draft.config.window_pin_mode = WindowPinMode::PinToDesktop;
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.widget_size_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for pct in [90_u16, 100, 110, 125] {
            let selected = draft.config.widget_scale_percent == pct;
            if ui.selectable_label(selected, format!("{pct}%")).clicked() {
                draft.config.widget_scale_percent = pct;
            }
        }
    });
    ui.label(
        RichText::new(text.scale_crisp_hint)
            .size(9.0)
            .color(Palette::TEXT_MUTED),
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.widget_style_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        if ui
            .selectable_label(
                draft.config.widget_style == WidgetStyle::AppleFloating,
                text.widget_style_apple_floating,
            )
            .clicked()
        {
            draft.config.widget_style = WidgetStyle::AppleFloating;
        }
        if ui
            .selectable_label(
                draft.config.widget_style == WidgetStyle::FrostedPanel,
                text.widget_style_frosted_panel,
            )
            .clicked()
        {
            draft.config.widget_style = WidgetStyle::FrostedPanel;
        }
    });
    ui.label(
        RichText::new(text.widget_style_hint)
            .size(9.0)
            .color(Palette::TEXT_MUTED),
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let lbl_resp = ui.label(
            RichText::new(text.glass_transparency_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        ui.add(
            egui::Slider::new(&mut draft.config.glass_transparency_percent, 0..=100)
                .show_value(false),
        )
        .labelled_by(lbl_resp.id);
        ui.label(
            RichText::new(format!("{}%", draft.config.glass_transparency_percent))
                .size(11.0)
                .strong()
                .color(Palette::TEXT_PRIMARY),
        );
    });
    ui.label(
        RichText::new(text.glass_transparency_hint)
            .size(9.0)
            .color(Palette::TEXT_MUTED),
    );

    // Layout Mode (Vertical Bento / Horizontal Dock)
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.layout_mode_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        if ui
            .selectable_label(
                draft.config.layout_mode == LayoutMode::VerticalBento,
                text.layout_vertical,
            )
            .clicked()
        {
            draft.config.layout_mode = LayoutMode::VerticalBento;
        }
        if ui
            .selectable_label(
                draft.config.layout_mode == LayoutMode::HorizontalDock,
                text.layout_dock,
            )
            .clicked()
        {
            draft.config.layout_mode = LayoutMode::HorizontalDock;
        }
    });

    // Accent Theme swatches
    ui.add_space(6.0);
    ui.label(
        RichText::new(text.accent_theme_label)
            .size(11.0)
            .color(Palette::TEXT_SECONDARY),
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
        for (theme, label) in [
            (AccentTheme::Coral, text.accent_coral),
            (AccentTheme::OceanBlue, text.accent_ocean),
            (AccentTheme::Emerald, text.accent_emerald),
            (AccentTheme::Amethyst, text.accent_amethyst),
            (AccentTheme::Monochrome, text.accent_mono),
            (AccentTheme::WindowsAuto, text.accent_win_auto),
        ] {
            let sw = accent_palette(theme, system_accent_rgb).primary;
            let selected = draft.config.accent_theme == theme;
            let resp = ui.add(
                egui::Button::new(RichText::new(format!("● {label}")).size(10.0).color(
                    if selected {
                        Color32::WHITE
                    } else {
                        Palette::TEXT_SECONDARY
                    },
                ))
                .fill(if selected {
                    Color32::from_rgba_unmultiplied(sw.r(), sw.g(), sw.b(), 58)
                } else {
                    Palette::SUBTLE_TILE_BG
                })
                .stroke(Stroke::new(
                    1.0,
                    if selected {
                        sw
                    } else {
                        Palette::SUBTLE_TILE_BORDER
                    },
                ))
                .corner_radius(CornerRadius::same(7)),
            );
            if resp.clicked() {
                draft.config.accent_theme = theme;
            }
        }
    });

    // Global Quick Peek Hotkey
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(text.hotkey_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for (hk, label) in [
            (QuickPeekHotkey::AltShiftS, "Alt+Shift+S"),
            (QuickPeekHotkey::CtrlShiftS, "Ctrl+Shift+S"),
            (QuickPeekHotkey::AltBacktick, "Alt+`"),
            (QuickPeekHotkey::Disabled, text.hotkey_disabled),
        ] {
            if ui
                .selectable_label(draft.config.quick_peek_hotkey == hk, label)
                .clicked()
            {
                draft.config.quick_peek_hotkey = hk;
            }
        }
    });

    // Monitor & Snap Anchor
    ui.add_space(10.0);
    section_heading(ui, text.monitor_section);
    if !available_monitors.is_empty() {
        ui.horizontal(|ui| {
            let mon_lbl = ui.label(
                RichText::new(text.monitor_label)
                    .size(11.0)
                    .color(Palette::TEXT_SECONDARY),
            );
            let cur_lbl = match draft.config.monitor_index {
                None => available_monitors
                    .iter()
                    .find(|m| m.is_primary)
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| "Primary".to_owned()),
                Some(idx) => available_monitors
                    .iter()
                    .find(|m| m.index == idx)
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| format!("Display {}", idx + 1)),
            };
            let combo_resp = egui::ComboBox::from_id_salt("monitor_picker_combo")
                .selected_text(RichText::new(cur_lbl).size(10.2))
                .show_ui(ui, |ui| {
                    for mon in available_monitors {
                        let label = if mon.is_primary {
                            format!("{} (*)", mon.name)
                        } else {
                            mon.name.clone()
                        };
                        if ui
                            .selectable_label(draft.config.monitor_index == Some(mon.index), label)
                            .clicked()
                        {
                            draft.config.monitor_index = Some(mon.index);
                        }
                    }
                });
            combo_resp.response.labelled_by(mon_lbl.id);
        });
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        ui.label(
            RichText::new(text.anchor_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for (anchor, label) in [
            (MonitorAnchor::Free, text.anchor_free),
            (MonitorAnchor::TopLeft, text.anchor_tl),
            (MonitorAnchor::TopRight, text.anchor_tr),
            (MonitorAnchor::BottomLeft, text.anchor_bl),
            (MonitorAnchor::BottomRight, text.anchor_br),
            (MonitorAnchor::TopCenter, text.anchor_tc),
            (MonitorAnchor::BottomCenter, text.anchor_bc),
        ] {
            if ui
                .selectable_label(draft.config.monitor_anchor == anchor, label)
                .clicked()
            {
                draft.config.monitor_anchor = anchor;
            }
        }
    });
    if draft.config.monitor_anchor != MonitorAnchor::Free {
        ui.horizontal(|ui| {
            let lbl = ui.label(
                RichText::new(text.anchor_margin_label)
                    .size(11.0)
                    .color(Palette::TEXT_SECONDARY),
            );
            ui.add(egui::Slider::new(
                &mut draft.config.anchor_margin_px,
                0..=MAX_ANCHOR_MARGIN_PX,
            ))
            .labelled_by(lbl.id);
        });
    }

    ui.add_space(8.0);
    ui.checkbox(&mut draft.config.enable_vibrancy, text.opt_vibrancy);
    ui.checkbox(&mut draft.config.show_in_taskbar, text.opt_taskbar);
    ui.checkbox(&mut draft.config.start_with_windows, text.opt_autostart);
    ui.checkbox(
        &mut draft.config.minimize_to_tray_on_close,
        text.opt_minimize_tray,
    );

    ui.add_space(12.0);
    section_heading(ui, text.settings_sync_section);

    // Real-time live poll cadence
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.live_refresh_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for preset in [15_u32, 20, 30, 60] {
            let selected = draft.live_refresh_input.trim().parse::<u32>().ok() == Some(preset);
            if ui
                .selectable_label(selected, format!("{preset}{}", text.sec_short))
                .clicked()
            {
                draft.config.live_refresh_secs = preset;
                draft.live_refresh_input = preset.to_string();
            }
        }
        ui.add_sized(
            [46.0, 22.0],
            egui::TextEdit::singleline(&mut draft.live_refresh_input).hint_text(text.sec_short),
        );
    });
    ui.label(
        RichText::new(text.live_refresh_range)
            .size(9.2)
            .color(Palette::TEXT_MUTED),
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(text.full_refresh_label)
                .size(11.0)
                .color(Palette::TEXT_SECONDARY),
        );
        for preset in [5_u32, 15, 30] {
            let selected = draft.refresh_interval_input.trim().parse::<u32>().ok() == Some(preset);
            if ui
                .selectable_label(selected, format!("{preset}{}", text.min_short))
                .clicked()
            {
                draft.config.refresh_interval_mins = preset;
                draft.refresh_interval_input = preset.to_string();
            }
        }
        ui.add_sized(
            [46.0, 22.0],
            egui::TextEdit::singleline(&mut draft.refresh_interval_input).hint_text(text.min_short),
        );
    });
    ui.label(
        RichText::new(text.full_refresh_range)
            .size(9.2)
            .color(Palette::TEXT_MUTED),
    );
    ui.add_space(8.0);
}

fn section_heading(ui: &mut egui::Ui, title: &str) -> egui::Response {
    let resp = ui.label(
        RichText::new(title)
            .size(10.0)
            .strong()
            .color(Palette::ACCENT_CORAL),
    );
    ui.add_space(4.0);
    resp
}

fn short_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
