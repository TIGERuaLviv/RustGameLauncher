//! System tray integration (`tray-icon` + `muda` context menu) with live localization
//! and smooth SDF anti-aliased procedural tray icon.

use std::sync::{Arc, Mutex, mpsc};

use crate::config::{Language, LayoutMode, WindowPinMode};
use crate::i18n::UiText;

/// Actions emitted from system tray clicks and context menu selections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ToggleVisible,
    ToggleQuickPeek,
    ToggleLayoutMode,
    ShowAndOpenSettings,
    RefreshNow,
    SetPinMode(WindowPinMode),
    Quit,
}

/// Abstraction over the OS system tray icon so headless/CI runs without a D-Bus tray daemon.
pub trait TrayController {
    fn poll_actions(&mut self) -> Vec<TrayAction>;
    fn sync_state(
        &mut self,
        visible: bool,
        pin_mode: WindowPinMode,
        layout_mode: LayoutMode,
        language: Language,
    );
}

/// Headless / test double implementation of [`TrayController`].
#[derive(Debug, Default)]
pub struct MockTrayController {
    queued: Arc<Mutex<Vec<TrayAction>>>,
    pub last_visible: bool,
    pub last_pin_mode: WindowPinMode,
    pub last_layout_mode: LayoutMode,
    pub last_language: Language,
}

impl MockTrayController {
    #[must_use]
    pub fn new() -> Self {
        Self {
            queued: Arc::new(Mutex::new(Vec::new())),
            last_visible: true,
            last_pin_mode: WindowPinMode::Normal,
            last_layout_mode: LayoutMode::VerticalBento,
            last_language: Language::Ukrainian,
        }
    }

    pub fn push_action(&self, action: TrayAction) {
        if let Ok(mut guard) = self.queued.lock() {
            guard.push(action);
        }
    }
}

impl TrayController for MockTrayController {
    fn poll_actions(&mut self) -> Vec<TrayAction> {
        self.queued
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    fn sync_state(
        &mut self,
        visible: bool,
        pin_mode: WindowPinMode,
        layout_mode: LayoutMode,
        language: Language,
    ) {
        self.last_visible = visible;
        self.last_pin_mode = pin_mode;
        self.last_layout_mode = layout_mode;
        self.last_language = language;
    }
}

/// Native system tray controller backed by `tray-icon 0.29` (`ksni` on Linux, Win32 on Windows).
pub struct SystemTrayController {
    _tray_icon: tray_icon::TrayIcon,
    show_hide_item: tray_icon::menu::MenuItem,
    quick_peek_item: tray_icon::menu::MenuItem,
    layout_mode_item: tray_icon::menu::MenuItem,
    refresh_item: tray_icon::menu::MenuItem,
    always_on_top_item: tray_icon::menu::CheckMenuItem,
    pin_desktop_item: tray_icon::menu::CheckMenuItem,
    settings_item: tray_icon::menu::MenuItem,
    quit_item: tray_icon::menu::MenuItem,
    action_rx: mpsc::Receiver<TrayAction>,
    current_pin_mode: Arc<Mutex<WindowPinMode>>,
}

impl SystemTrayController {
    /// Creates and registers the OS tray icon and localized context menu.
    /// Returns `Err` cleanly if the desktop environment lacks a tray daemon (e.g., headless CI).
    pub fn new(
        initial_visible: bool,
        initial_pin_mode: WindowPinMode,
        initial_layout_mode: LayoutMode,
        initial_language: Language,
        repaint_cb: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let text = UiText::for_lang(initial_language);
        let menu = Menu::new();
        let show_hide_item = MenuItem::new(
            if initial_visible {
                text.tray_hide
            } else {
                text.tray_show
            },
            true,
            None,
        );
        let quick_peek_item = MenuItem::new(text.tray_quick_peek, true, None);
        let layout_mode_item = MenuItem::new(
            if initial_layout_mode == LayoutMode::HorizontalDock {
                text.tray_layout_vertical
            } else {
                text.tray_layout_dock
            },
            true,
            None,
        );
        let refresh_item = MenuItem::new(text.tray_refresh, true, None);
        let always_on_top_item = CheckMenuItem::new(
            text.tray_always_on_top,
            true,
            initial_pin_mode == WindowPinMode::AlwaysOnTop,
            None,
        );
        let pin_desktop_item = CheckMenuItem::new(
            text.tray_pin_desktop,
            true,
            initial_pin_mode == WindowPinMode::PinToDesktop,
            None,
        );
        let settings_item = MenuItem::new(text.tray_settings, true, None);
        let quit_item = MenuItem::new(text.tray_quit, true, None);

        menu.append(&show_hide_item)
            .map_err(|err| err.to_string())?;
        menu.append(&quick_peek_item)
            .map_err(|err| err.to_string())?;
        menu.append(&layout_mode_item)
            .map_err(|err| err.to_string())?;
        menu.append(&refresh_item).map_err(|err| err.to_string())?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|err| err.to_string())?;
        menu.append(&always_on_top_item)
            .map_err(|err| err.to_string())?;
        menu.append(&pin_desktop_item)
            .map_err(|err| err.to_string())?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|err| err.to_string())?;
        menu.append(&settings_item).map_err(|err| err.to_string())?;
        menu.append(&quit_item).map_err(|err| err.to_string())?;

        let icon = build_procedural_tray_icon()?;
        let tray_icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("RustGameLauncher")
            .with_icon(icon)
            .build()
            .map_err(|err| err.to_string())?;

        let (tx, rx) = mpsc::channel();
        let current_pin_mode = Arc::new(Mutex::new(initial_pin_mode));

        let click_tx = tx.clone();
        let click_cb = Arc::clone(&repaint_cb);
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && click_tx.send(TrayAction::ToggleVisible).is_ok()
            {
                click_cb();
            }
        }));

        let id_show = show_hide_item.id().clone();
        let id_quick_peek = quick_peek_item.id().clone();
        let id_layout = layout_mode_item.id().clone();
        let id_refresh = refresh_item.id().clone();
        let id_top = always_on_top_item.id().clone();
        let id_pin = pin_desktop_item.id().clone();
        let id_settings = settings_item.id().clone();
        let id_quit = quit_item.id().clone();
        let pin_ref = Arc::clone(&current_pin_mode);

        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let action = if event.id == id_show {
                Some(TrayAction::ToggleVisible)
            } else if event.id == id_quick_peek {
                Some(TrayAction::ToggleQuickPeek)
            } else if event.id == id_layout {
                Some(TrayAction::ToggleLayoutMode)
            } else if event.id == id_refresh {
                Some(TrayAction::RefreshNow)
            } else if event.id == id_top {
                let current = pin_ref.lock().map(|g| *g).unwrap_or(WindowPinMode::Normal);
                let next = if current == WindowPinMode::AlwaysOnTop {
                    WindowPinMode::Normal
                } else {
                    WindowPinMode::AlwaysOnTop
                };
                Some(TrayAction::SetPinMode(next))
            } else if event.id == id_pin {
                let current = pin_ref.lock().map(|g| *g).unwrap_or(WindowPinMode::Normal);
                let next = if current == WindowPinMode::PinToDesktop {
                    WindowPinMode::Normal
                } else {
                    WindowPinMode::PinToDesktop
                };
                Some(TrayAction::SetPinMode(next))
            } else if event.id == id_settings {
                Some(TrayAction::ShowAndOpenSettings)
            } else if event.id == id_quit {
                Some(TrayAction::Quit)
            } else {
                None
            };

            if let Some(act) = action
                && tx.send(act).is_ok()
            {
                repaint_cb();
            }
        })));

        Ok(Self {
            _tray_icon: tray_icon,
            show_hide_item,
            quick_peek_item,
            layout_mode_item,
            refresh_item,
            always_on_top_item,
            pin_desktop_item,
            settings_item,
            quit_item,
            action_rx: rx,
            current_pin_mode,
        })
    }
}

impl TrayController for SystemTrayController {
    fn poll_actions(&mut self) -> Vec<TrayAction> {
        let mut actions = Vec::new();
        while let Ok(act) = self.action_rx.try_recv() {
            actions.push(act);
        }
        actions
    }

    fn sync_state(
        &mut self,
        visible: bool,
        pin_mode: WindowPinMode,
        layout_mode: LayoutMode,
        language: Language,
    ) {
        let text = UiText::for_lang(language);
        self.show_hide_item.set_text(if visible {
            text.tray_hide
        } else {
            text.tray_show
        });
        self.quick_peek_item.set_text(text.tray_quick_peek);
        self.layout_mode_item
            .set_text(if layout_mode == LayoutMode::HorizontalDock {
                text.tray_layout_vertical
            } else {
                text.tray_layout_dock
            });
        self.refresh_item.set_text(text.tray_refresh);
        self.always_on_top_item.set_text(text.tray_always_on_top);
        self.always_on_top_item
            .set_checked(pin_mode == WindowPinMode::AlwaysOnTop);
        self.pin_desktop_item.set_text(text.tray_pin_desktop);
        self.pin_desktop_item
            .set_checked(pin_mode == WindowPinMode::PinToDesktop);
        self.settings_item.set_text(text.tray_settings);
        self.quit_item.set_text(text.tray_quit);
        if let Ok(mut guard) = self.current_pin_mode.lock() {
            *guard = pin_mode;
        }
    }
}

/// Generates a crisp 64x64 4x4 supersampled SDF-anti-aliased RustGameLauncher tray icon.
fn build_procedural_tray_icon() -> Result<tray_icon::Icon, String> {
    const SIZE: u32 = 64;
    const SS: u32 = 4;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let inv_scale = 32.0 / (SIZE as f32);
    let inv_samples = 1.0 / ((SS * SS) as f32);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut acc_r = 0.0_f32;
            let mut acc_g = 0.0_f32;
            let mut acc_b = 0.0_f32;
            let mut acc_a = 0.0_f32;

            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = (x as f32 + (sx as f32 + 0.5) / (SS as f32)) * inv_scale;
                    let fy = (y as f32 + (sy as f32 + 0.5) / (SS as f32)) * inv_scale;
                    let dx = (fx - 16.0).abs();
                    let dy = (fy - 16.0).abs();

                    let box_sdf = rounded_box_sdf(dx, dy, 14.5, 7.5);
                    if box_sdf > 0.0 {
                        continue;
                    }

                    let mut r = 22.0_f32;
                    let mut g = 30.0_f32;
                    let mut b = 46.0_f32;

                    // Delicate luminous glass rim
                    if box_sdf > -1.0 {
                        r = lerp_f(r, 240.0, 0.28);
                        g = lerp_f(g, 246.0, 0.28);
                        b = lerp_f(b, 255.0, 0.28);
                    }

                    // Outer crisp white ring
                    let dist_c = ((fx - 16.0).powi(2) + (fy - 16.0).powi(2)).sqrt();
                    if (dist_c - 9.4).abs() <= 1.15 {
                        r = 246.0;
                        g = 248.0;
                        b = 252.0;
                    }

                    // Warm coral/orange pulse dot
                    let dot_d = ((fx - 12.2).powi(2) + (fy - 19.2).powi(2)).sqrt();
                    if dot_d <= 3.6 {
                        r = 249.0;
                        g = 115.0;
                        b = 22.0;
                    }

                    // Upper white hub dot
                    let hub_d = ((fx - 19.2).powi(2) + (fy - 13.0).powi(2)).sqrt();
                    if hub_d <= 3.2 {
                        r = 255.0;
                        g = 255.0;
                        b = 255.0;
                    }

                    acc_r += r;
                    acc_g += g;
                    acc_b += b;
                    acc_a += 1.0;
                }
            }

            let idx = ((y * SIZE + x) * 4) as usize;
            if acc_a > 0.0 {
                rgba[idx] = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (acc_a * inv_samples * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    tray_icon::Icon::from_rgba(rgba, SIZE, SIZE).map_err(|err| err.to_string())
}

fn lerp_f(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

fn rounded_box_sdf(abs_x: f32, abs_y: f32, half_extent: f32, radius: f32) -> f32 {
    let qx = abs_x - (half_extent - radius);
    let qy = abs_y - (half_extent - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}
