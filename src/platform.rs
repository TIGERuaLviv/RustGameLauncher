//! Native Windows 11 window effects (always-on Acrylic Liquid Glass, DWM rounded corners,
//! borderless style guard, true `WS_EX_TOOLWINDOW` taskbar hiding, Pin-to-Desktop guard)
//! and `HKCU\...\Run` autostart management with safe cross-platform fallbacks & mocks.

use std::path::Path;
use std::sync::{Arc, Mutex};

use egui::{ViewportCommand, WindowLevel};
use raw_window_handle::HasWindowHandle;

use crate::config::{MonitorAnchor, QuickPeekHotkey, WindowPinMode};
use crate::models::MonitorInfo;

/// Platform abstraction for window backdrop vibrancy, z-order pinning, taskbar visibility,
/// Windows 11 accent color, global Quick Peek hotkey, native toast notifications, and monitors.
pub trait WindowPlatform {
    /// Applies or clears native OS window blur/vibrancy.
    /// Returns `Ok(true)` when native DWM/SWCA blur is active,
    /// or `Ok(false)` when per-pixel alpha glass fallback should be rendered.
    fn apply_vibrancy(
        &mut self,
        window: &dyn HasWindowHandle,
        enabled: bool,
    ) -> Result<bool, String>;

    fn apply_pin_mode(
        &mut self,
        window: &dyn HasWindowHandle,
        ctx: &egui::Context,
        mode: WindowPinMode,
    ) -> Result<(), String>;

    /// Shows or hides the widget from BOTH the Windows 11 taskbar and Alt+Tab running apps list.
    fn apply_taskbar_visibility(
        &mut self,
        window: &dyn HasWindowHandle,
        show_in_taskbar: bool,
    ) -> Result<(), String>;

    /// Keeps a desktop-pinned window anchored directly above the OS desktop shell (`Progman`/`WorkerW`).
    fn maintain_desktop_pin(&mut self, window: &dyn HasWindowHandle);

    /// Applies dark native titlebar styling to a secondary OS window located by `title`.
    /// Returns `true` when the window was found and styled.
    fn style_secondary_window(&mut self, title: &str) -> bool;

    /// Reads the OS accent color (`[r, g, b]`) if available (Windows 11 DWM AccentColor).
    fn read_system_accent_color(&self) -> Option<[u8; 3]> {
        None
    }

    /// Registers or unregisters the global OS Quick Peek hotkey.
    fn configure_quick_peek_hotkey(
        &mut self,
        _window: &dyn HasWindowHandle,
        _hotkey: QuickPeekHotkey,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Returns `true` once per global Quick Peek hotkey press since the previous poll.
    fn poll_quick_peek_triggered(&mut self) -> bool {
        false
    }

    /// Activates or deactivates temporary Quick Peek overlay above all windows.
    fn set_quick_peek_active(
        &mut self,
        _window: &dyn HasWindowHandle,
        _ctx: &egui::Context,
        _active: bool,
        _base_pin_mode: WindowPinMode,
    ) {
    }

    /// Sends a native OS toast notification (`Shell_NotifyIconW` `NIF_INFO` on Windows 11).
    fn send_desktop_notification(
        &mut self,
        _window: &dyn HasWindowHandle,
        _title: &str,
        _body: &str,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Lists connected monitors and their usable work areas (`rcWork`).
    fn list_monitors(&self) -> Vec<MonitorInfo> {
        vec![MonitorInfo {
            index: 0,
            name: "Primary".to_owned(),
            is_primary: true,
            work_left: 0,
            work_top: 0,
            work_right: 1920,
            work_bottom: 1040,
        }]
    }
}

/// Computes the top-left window position `[x, y]` anchored within `monitor`'s work area
/// with `margin` pixels of breathing room (supports negative multi-monitor coordinates).
#[must_use]
pub fn compute_anchored_position(
    monitor: &MonitorInfo,
    anchor: MonitorAnchor,
    margin: i32,
    win_w: i32,
    win_h: i32,
) -> Option<[i32; 2]> {
    if anchor == MonitorAnchor::Free {
        return None;
    }
    let m = margin.max(0);
    let left = monitor.work_left.saturating_add(m);
    let top = monitor.work_top.saturating_add(m);
    let right = monitor
        .work_right
        .saturating_sub(m)
        .saturating_sub(win_w)
        .max(left);
    let bottom = monitor
        .work_bottom
        .saturating_sub(m)
        .saturating_sub(win_h)
        .max(top);
    let center_x = monitor
        .work_left
        .saturating_add((monitor.work_right.saturating_sub(monitor.work_left) - win_w) / 2);

    let (x, y) = match anchor {
        MonitorAnchor::Free => return None,
        MonitorAnchor::TopLeft => (left, top),
        MonitorAnchor::TopRight => (right, top),
        MonitorAnchor::BottomLeft => (left, bottom),
        MonitorAnchor::BottomRight => (right, bottom),
        MonitorAnchor::TopCenter => (center_x, top),
        MonitorAnchor::BottomCenter => (center_x, bottom),
    };
    Some([x, y])
}

/// Copies an image file to the native OS clipboard (32-bit `CF_DIB` on Windows).
pub fn copy_image_to_clipboard(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        win::copy_image_file_cf_dib(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err("Image clipboard copy is available on Windows".to_owned())
    }
}

/// Platform abstraction for launch-on-login autostart registration.
pub trait AutostartManager: Send + Sync {
    fn is_enabled(&self) -> Result<bool, String>;
    fn set_enabled(&self, enabled: bool) -> Result<(), String>;
}

/// Test/headless mock for [`AutostartManager`].
#[derive(Debug, Default)]
pub struct MockAutostartManager {
    enabled: Arc<Mutex<bool>>,
}

impl MockAutostartManager {
    #[must_use]
    pub fn new(initial: bool) -> Self {
        Self {
            enabled: Arc::new(Mutex::new(initial)),
        }
    }
}

impl AutostartManager for MockAutostartManager {
    fn is_enabled(&self) -> Result<bool, String> {
        self.enabled
            .lock()
            .map(|g| *g)
            .map_err(|err| err.to_string())
    }

    fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let mut guard = self.enabled.lock().map_err(|err| err.to_string())?;
        *guard = enabled;
        Ok(())
    }
}

/// Test/headless mock for [`WindowPlatform`].
#[derive(Debug, Default)]
pub struct MockWindowPlatform {
    pub vibrancy_calls: Vec<bool>,
    pub pin_calls: Vec<WindowPinMode>,
    pub taskbar_calls: Vec<bool>,
    pub hotkey_calls: Vec<QuickPeekHotkey>,
    pub notifications: Vec<(String, String)>,
}

impl WindowPlatform for MockWindowPlatform {
    fn apply_vibrancy(
        &mut self,
        _window: &dyn HasWindowHandle,
        enabled: bool,
    ) -> Result<bool, String> {
        self.vibrancy_calls.push(enabled);
        Ok(enabled)
    }

    fn apply_pin_mode(
        &mut self,
        _window: &dyn HasWindowHandle,
        ctx: &egui::Context,
        mode: WindowPinMode,
    ) -> Result<(), String> {
        self.pin_calls.push(mode);
        send_viewport_level(ctx, mode);
        Ok(())
    }

    fn apply_taskbar_visibility(
        &mut self,
        _window: &dyn HasWindowHandle,
        show_in_taskbar: bool,
    ) -> Result<(), String> {
        self.taskbar_calls.push(show_in_taskbar);
        Ok(())
    }

    fn maintain_desktop_pin(&mut self, _window: &dyn HasWindowHandle) {}

    fn style_secondary_window(&mut self, _title: &str) -> bool {
        true
    }

    fn configure_quick_peek_hotkey(
        &mut self,
        _window: &dyn HasWindowHandle,
        hotkey: QuickPeekHotkey,
    ) -> Result<(), String> {
        self.hotkey_calls.push(hotkey);
        Ok(())
    }

    fn send_desktop_notification(
        &mut self,
        _window: &dyn HasWindowHandle,
        title: &str,
        body: &str,
    ) -> Result<(), String> {
        self.notifications.push((title.to_owned(), body.to_owned()));
        Ok(())
    }
}

/// Helper sending the matching `egui::ViewportCommand::WindowLevel` across all platforms.
pub fn send_viewport_level(ctx: &egui::Context, mode: WindowPinMode) {
    let level = match mode {
        WindowPinMode::Normal => WindowLevel::Normal,
        WindowPinMode::AlwaysOnTop => WindowLevel::AlwaysOnTop,
        WindowPinMode::PinToDesktop => WindowLevel::AlwaysOnBottom,
    };
    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
}

#[cfg(target_os = "windows")]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{
        FARPROC, GlobalFree, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::{
        DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, InvalidateRect, MONITORINFOEXW,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows_sys::Win32::UI::Controls::MARGINS;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_OEM_3,
        VK_S,
    };
    use windows_sys::Win32::UI::Shell::{
        NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
        EVENT_SYSTEM_MINIMIZESTART, FindWindowExW, FindWindowW, GW_HWNDPREV, GWL_EXSTYLE,
        GWL_STYLE, GetWindow, GetWindowLongPtrW, HWND_BOTTOM, HWND_TOP, HWND_TOPMOST, IsIconic,
        IsWindowVisible, KillTimer, MA_NOACTIVATE, MONITORINFOF_PRIMARY, STYLESTRUCT, SW_HIDE,
        SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, WINDOWPOS, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_ERASEBKGND,
        WM_HOTKEY, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCPAINT, WM_STYLECHANGING,
        WM_TIMER, WM_WINDOWPOSCHANGING, WS_BORDER, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
        WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_POPUP,
        WS_SYSMENU, WS_THICKFRAME,
    };
    use windows_sys::core::BOOL;
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    use super::{
        AutostartManager, MonitorInfo, QuickPeekHotkey, WindowPinMode, WindowPlatform,
        send_viewport_level,
    };

    const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VALUE_NAME: &str = "SteamPulse";
    const MAX_RUN_COMMAND_LEN: usize = 260;
    const SUBCLASS_ID: usize = 0x5354_504C; // "STPL"
    const DESKTOP_ZORDER_TIMER_ID: usize = 0x5354_5001;
    const QUICK_PEEK_HOTKEY_ID: i32 = 0x5350;
    const NOTIFY_ICON_UID: u32 = 0x5354_5002;
    const MAX_WORKERW_SCAN: usize = 256;

    const STRIP_WINDOW_STYLES: u32 =
        WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME | WS_BORDER;
    const FORCE_WINDOW_STYLES: u32 = WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;

    static PIN_TO_DESKTOP_ACTIVE: AtomicBool = AtomicBool::new(false);
    static QUICK_PEEK_ACTIVE: AtomicBool = AtomicBool::new(false);
    static QUICK_PEEK_TRIGGERED: AtomicBool = AtomicBool::new(false);
    static NOTIFY_ICON_ADDED: AtomicBool = AtomicBool::new(false);
    static SHOW_IN_TASKBAR: AtomicBool = AtomicBool::new(false);
    static IN_DESKTOP_REORDER: AtomicBool = AtomicBool::new(false);
    static WIDGET_HWND: AtomicIsize = AtomicIsize::new(0);
    static FOREGROUND_HOOK: AtomicIsize = AtomicIsize::new(0);
    static MINIMIZE_DESKTOP_HOOK: AtomicIsize = AtomicIsize::new(0);
    static ZORDER_SETTLE_TICKS: AtomicU8 = AtomicU8::new(0);
    static REPAINT_CTX: std::sync::Mutex<Option<egui::Context>> = std::sync::Mutex::new(None);

    /// RAII guard preventing recursive `WM_WINDOWPOSCHANGING` rewrites during our own reorder.
    struct ReorderGuard;

    impl ReorderGuard {
        fn try_enter() -> Option<Self> {
            if IN_DESKTOP_REORDER.swap(true, Ordering::SeqCst) {
                None
            } else {
                Some(Self)
            }
        }
    }

    impl Drop for ReorderGuard {
        fn drop(&mut self) {
            IN_DESKTOP_REORDER.store(false, Ordering::SeqCst);
        }
    }

    /// Native Windows 11 platform integration (grain-free `SetWindowCompositionAttribute` smooth
    /// frosted blur for `FrostedPanel`, true per-pixel alpha compositing with `DWMWCP_DONOTROUND`
    /// for `AppleFloating`, borderless & toolwindow style guard, and instant above-desktop Z-order
    /// anchoring).
    #[derive(Debug, Default)]
    pub struct WindowsPlatform {
        subclass_installed: bool,
    }

    impl WindowsPlatform {
        #[must_use]
        pub const fn new() -> Self {
            Self {
                subclass_installed: false,
            }
        }

        fn ensure_subclass(&mut self, hwnd: HWND) {
            WIDGET_HWND.store(hwnd as isize, Ordering::SeqCst);
            if !self.subclass_installed {
                install_window_guard_subclass(hwnd);
                self.subclass_installed = true;
            }
            ensure_desktop_win_event_hooks();
        }
    }

    impl WindowPlatform for WindowsPlatform {
        fn apply_vibrancy(
            &mut self,
            window: &dyn HasWindowHandle,
            enabled: bool,
        ) -> Result<bool, String> {
            let hwnd = extract_hwnd(window)?;
            self.ensure_subclass(hwnd);

            // Opt-in sw2d layered windows use UpdateLayeredWindow(ULW_ALPHA) directly;
            // applying SWCA blur or DwmEnableBlurBehindWindow interferes with per-pixel alpha.
            // SAFETY: hwnd is a valid live Win32 window handle.
            let is_layered = unsafe { (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED) != 0 };
            if is_layered {
                apply_dwm_frame_attributes(hwnd, false);
                reset_dwm_margins(hwnd);
                return Ok(false);
            }

            if enabled {
                apply_dwm_frame_attributes(hwnd, true);
                reset_dwm_margins(hwnd);
                // Use pure smooth Gaussian BlurBehind (AccentState = 3, zero procedural noise/grain)
                // instead of Acrylic (AccentState = 4, which injects visible static noise grain).
                // The glass tint and user-adjustable transparency are rendered smoothly in egui.
                if set_accent_policy(hwnd, AccentState::EnableBlurBehind, (0, 0, 0, 0)) {
                    return Ok(true);
                }
                if window_vibrancy::apply_blur(window, None).is_ok() {
                    return Ok(true);
                }
                Ok(false)
            } else {
                // AppleFloating / non-vibrancy mode: disable full-window SWCA blur and DWM
                // corner rounding/drop shadow so empty gaps between floating Bento cards are
                // 100% transparent with zero outer window box or rectangular shadow.
                let _ = set_accent_policy(hwnd, AccentState::Disabled, (0, 0, 0, 0));
                let _ = window_vibrancy::clear_acrylic(window);
                let _ = window_vibrancy::clear_mica(window);
                apply_dwm_frame_attributes(hwnd, false);
                reset_dwm_margins(hwnd);
                // Re-assert winit's empty-region DwmEnableBlurBehindWindow so OpenGL per-pixel
                // alpha compositing remains crisp even after toggling off FrostedPanel blur.
                restore_per_pixel_alpha_compositing(hwnd);
                Ok(false)
            }
        }

        fn apply_pin_mode(
            &mut self,
            window: &dyn HasWindowHandle,
            ctx: &egui::Context,
            mode: WindowPinMode,
        ) -> Result<(), String> {
            let is_desktop = mode == WindowPinMode::PinToDesktop;
            PIN_TO_DESKTOP_ACTIVE.store(is_desktop, Ordering::SeqCst);
            if let Ok(mut slot) = REPAINT_CTX.lock() {
                *slot = Some(ctx.clone());
            }
            let hwnd_opt = extract_hwnd(window).ok();
            if let Some(hwnd) = hwnd_opt {
                self.ensure_subclass(hwnd);
            }
            send_viewport_level(ctx, mode);
            if let Some(hwnd) = hwnd_opt {
                if is_desktop {
                    sync_desktop_z_order(hwnd);
                    arm_settle_timer(hwnd, 1);
                } else {
                    ZORDER_SETTLE_TICKS.store(0, Ordering::Relaxed);
                    // SAFETY: hwnd is a valid live Win32 window handle owned by the eframe viewport.
                    unsafe {
                        let _ = KillTimer(hwnd, DESKTOP_ZORDER_TIMER_ID);
                    }
                }
            }
            Ok(())
        }

        fn apply_taskbar_visibility(
            &mut self,
            window: &dyn HasWindowHandle,
            show_in_taskbar: bool,
        ) -> Result<(), String> {
            let hwnd = extract_hwnd(window)?;
            self.ensure_subclass(hwnd);
            SHOW_IN_TASKBAR.store(show_in_taskbar, Ordering::SeqCst);

            // SAFETY: hwnd is a valid live Win32 window handle owned by the eframe viewport.
            unsafe {
                let was_visible = IsWindowVisible(hwnd) != 0;
                // Explorer only refreshes the taskbar button reliably across a hide/style/show cycle.
                if was_visible {
                    ShowWindow(hwnd, SW_HIDE);
                }

                let cur_style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
                let new_style = (cur_style & !STRIP_WINDOW_STYLES) | FORCE_WINDOW_STYLES;
                SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);

                let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                let new_ex = if show_in_taskbar {
                    (cur_ex & !WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW
                } else {
                    (cur_ex & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW
                };
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);

                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );

                if was_visible {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
            }
            Ok(())
        }

        fn maintain_desktop_pin(&mut self, window: &dyn HasWindowHandle) {
            if !PIN_TO_DESKTOP_ACTIVE.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(hwnd) = extract_hwnd(window) {
                self.ensure_subclass(hwnd);
                sync_desktop_z_order(hwnd);
            }
        }

        fn style_secondary_window(&mut self, title: &str) -> bool {
            let wide_title = wide_null(title);
            // SAFETY: wide_title is a valid null-terminated UTF-16 string.
            let hwnd = unsafe { FindWindowW(std::ptr::null(), wide_title.as_ptr()) };
            if hwnd.is_null() {
                return false;
            }
            // SAFETY: hwnd is a valid live Win32 top-level window handle belonging to our process.
            unsafe {
                let dark: i32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    (&dark as *const i32).cast::<c_void>(),
                    std::mem::size_of::<i32>() as u32,
                );
                // COLORREF is 0x00BBGGRR: rgb(16, 22, 32) -> 0x0020_1610.
                let caption_color: u32 = 0x0020_1610;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CAPTION_COLOR as u32,
                    (&caption_color as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
                let text_color: u32 = 0x00FF_FFFF;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TEXT_COLOR as u32,
                    (&text_color as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
                // Subtle dark glass rim: rgb(36, 45, 58) -> 0x003A_2D24.
                let border_color: u32 = 0x003A_2D24;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR as u32,
                    (&border_color as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
            true
        }

        fn read_system_accent_color(&self) -> Option<[u8; 3]> {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let key = hkcu.open_subkey(r"Software\Microsoft\Windows\DWM").ok()?;
            let abgr: u32 = key.get_value("AccentColor").ok()?;
            let mut r = (abgr & 0xFF) as u8;
            let mut g = ((abgr >> 8) & 0xFF) as u8;
            let mut b = ((abgr >> 16) & 0xFF) as u8;
            // Lift very dark system accents so glass UI rings/bars remain luminous.
            let max_c = r.max(g).max(b);
            if max_c < 140 {
                let lift = 140 - max_c;
                r = r.saturating_add(lift);
                g = g.saturating_add(lift);
                b = b.saturating_add(lift);
            }
            Some([r, g, b])
        }

        fn configure_quick_peek_hotkey(
            &mut self,
            window: &dyn HasWindowHandle,
            hotkey: QuickPeekHotkey,
        ) -> Result<(), String> {
            let hwnd = extract_hwnd(window)?;
            self.ensure_subclass(hwnd);
            // SAFETY: hwnd is a live Win32 handle owned by our process.
            unsafe {
                let _ = UnregisterHotKey(hwnd, QUICK_PEEK_HOTKEY_ID);
            }
            let (mods, vk) = match hotkey {
                QuickPeekHotkey::AltShiftS => (MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, u32::from(VK_S)),
                QuickPeekHotkey::CtrlShiftS => {
                    (MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, u32::from(VK_S))
                }
                QuickPeekHotkey::AltBacktick => (MOD_ALT | MOD_NOREPEAT, u32::from(VK_OEM_3)),
                QuickPeekHotkey::Disabled => return Ok(()),
            };
            // SAFETY: RegisterHotKey binds a global shortcut to our subclassed window message loop.
            let ok = unsafe { RegisterHotKey(hwnd, QUICK_PEEK_HOTKEY_ID, mods, vk) };
            if ok == 0 {
                return Err("Quick Peek hotkey is already in use by another application".to_owned());
            }
            Ok(())
        }

        fn poll_quick_peek_triggered(&mut self) -> bool {
            QUICK_PEEK_TRIGGERED.swap(false, Ordering::SeqCst)
        }

        fn set_quick_peek_active(
            &mut self,
            window: &dyn HasWindowHandle,
            ctx: &egui::Context,
            active: bool,
            base_pin_mode: WindowPinMode,
        ) {
            QUICK_PEEK_ACTIVE.store(active, Ordering::SeqCst);
            let Ok(hwnd) = extract_hwnd(window) else {
                return;
            };
            self.ensure_subclass(hwnd);
            if active {
                // SAFETY: Temporarily raise window above active apps and focus without changing pin config.
                unsafe {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
                    );
                    let _ = SetForegroundWindow(hwnd);
                }
            } else {
                let _ = self.apply_pin_mode(window, ctx, base_pin_mode);
            }
        }

        fn send_desktop_notification(
            &mut self,
            window: &dyn HasWindowHandle,
            title: &str,
            body: &str,
        ) -> Result<(), String> {
            let hwnd = extract_hwnd(window)?;
            // SAFETY: NOTIFYICONDATAW is zero-initialized and populated strictly per Win32 docs.
            let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = NOTIFY_ICON_UID;
            nid.uFlags = NIF_INFO | NIF_TIP;
            nid.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
            write_utf16_fixed(&mut nid.szTip, "RustGameLauncher");
            write_utf16_fixed(&mut nid.szInfoTitle, title);
            write_utf16_fixed(&mut nid.szInfo, body);

            let msg = if NOTIFY_ICON_ADDED.swap(true, Ordering::SeqCst) {
                NIM_MODIFY
            } else {
                NIM_ADD
            };
            // SAFETY: nid remains valid throughout synchronous Shell_NotifyIconW call.
            let ok = unsafe { Shell_NotifyIconW(msg, &nid) };
            if ok == 0 {
                // Retry once with NIM_ADD if shell restarted and dropped the tray balloon slot.
                let retry_ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
                if retry_ok == 0 {
                    NOTIFY_ICON_ADDED.store(false, Ordering::SeqCst);
                    return Err("Windows Shell_NotifyIconW failed".to_owned());
                }
            }
            Ok(())
        }

        fn list_monitors(&self) -> Vec<MonitorInfo> {
            let mut out: Vec<MonitorInfo> = Vec::new();
            let ptr = (&mut out as *mut Vec<MonitorInfo>) as LPARAM;
            // SAFETY: Callback receives our stack-pinned Vec pointer synchronously during EnumDisplayMonitors.
            unsafe {
                let _ = EnumDisplayMonitors(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    Some(enum_monitor_proc),
                    ptr,
                );
            }
            if out.is_empty() {
                out.push(MonitorInfo {
                    index: 0,
                    name: "Primary".to_owned(),
                    is_primary: true,
                    work_left: 0,
                    work_top: 0,
                    work_right: 1920,
                    work_bottom: 1040,
                });
            }
            out
        }
    }

    fn write_utf16_fixed(dst: &mut [u16], text: &str) {
        dst.fill(0);
        if dst.is_empty() {
            return;
        }
        let max_units = dst.len() - 1;
        for (idx, unit) in text.encode_utf16().take(max_units).enumerate() {
            dst[idx] = unit;
        }
    }

    unsafe extern "system" fn enum_monitor_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        if data == 0 {
            return 0;
        }
        // SAFETY: data points to the live Vec<MonitorInfo> inside list_monitors.
        let out = unsafe { &mut *(data as *mut Vec<MonitorInfo>) };
        // SAFETY: MONITORINFOEXW is zero-initialized with exact cbSize before GetMonitorInfoW.
        let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo) } != 0 {
            let index = out.len();
            let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
            let raw_name: Vec<u16> = info
                .szDevice
                .iter()
                .copied()
                .take_while(|&c| c != 0)
                .collect();
            let name = String::from_utf16_lossy(&raw_name);
            let display = if name.trim().is_empty() {
                format!("Display {}", index + 1)
            } else {
                name
            };
            out.push(MonitorInfo {
                index,
                name: display,
                is_primary,
                work_left: info.monitorInfo.rcWork.left,
                work_top: info.monitorInfo.rcWork.top,
                work_right: info.monitorInfo.rcWork.right,
                work_bottom: info.monitorInfo.rcWork.bottom,
            });
        }
        1
    }

    /// Decodes an image file and writes a 32-bit bottom-up `CF_DIB` bitmap to the Windows clipboard.
    pub fn copy_image_file_cf_dib(path: &std::path::Path) -> Result<(), String> {
        use windows_sys::Win32::Graphics::Gdi::BI_RGB;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
        };

        const CF_DIB: u32 = 8;

        #[repr(C)]
        struct BitmapInfoHeader {
            bi_size: u32,
            bi_width: i32,
            bi_height: i32,
            bi_planes: u16,
            bi_bit_count: u16,
            bi_compression: u32,
            bi_size_image: u32,
            bi_x_pels_per_meter: i32,
            bi_y_pels_per_meter: i32,
            bi_clr_used: u32,
            bi_clr_important: u32,
        }

        let img = image::open(path)
            .map_err(|err| format!("Failed to decode screenshot image: {err}"))?
            .to_rgba8();
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Err("Screenshot image has zero dimensions".to_owned());
        }

        let row_bytes = (w as usize)
            .checked_mul(4)
            .ok_or_else(|| "Image row overflow".to_owned())?;
        let pixel_bytes = row_bytes
            .checked_mul(h as usize)
            .ok_or_else(|| "Image buffer overflow".to_owned())?;
        let header_size = std::mem::size_of::<BitmapInfoHeader>();
        let total_size = header_size
            .checked_add(pixel_bytes)
            .ok_or_else(|| "DIB size overflow".to_owned())?;

        let header = BitmapInfoHeader {
            bi_size: header_size as u32,
            bi_width: w as i32,
            bi_height: h as i32,
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: BI_RGB,
            bi_size_image: pixel_bytes as u32,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };

        // SAFETY: Allocates moveable global memory per Win32 SetClipboardData ownership contract.
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, total_size);
            if hmem.is_null() {
                return Err("GlobalAlloc failed for clipboard image".to_owned());
            }
            let ptr = GlobalLock(hmem).cast::<u8>();
            if ptr.is_null() {
                let _ = GlobalFree(hmem);
                return Err("GlobalLock failed for clipboard image".to_owned());
            }
            std::ptr::copy_nonoverlapping(
                (&header as *const BitmapInfoHeader).cast::<u8>(),
                ptr,
                header_size,
            );
            let dst_pixels = ptr.add(header_size);
            // Bottom-up BGRA scanlines for standard Windows CF_DIB.
            for y in 0..h {
                let src_y = h - 1 - y;
                for x in 0..w {
                    let px = img.get_pixel(x, src_y);
                    let off = (y as usize) * row_bytes + (x as usize) * 4;
                    *dst_pixels.add(off) = px[2]; // B
                    *dst_pixels.add(off + 1) = px[1]; // G
                    *dst_pixels.add(off + 2) = px[0]; // R
                    *dst_pixels.add(off + 3) = px[3]; // A
                }
            }
            let _ = GlobalUnlock(hmem);

            if OpenClipboard(std::ptr::null_mut()) == 0 {
                let _ = GlobalFree(hmem);
                return Err("Failed to open Windows clipboard".to_owned());
            }
            let _ = EmptyClipboard();
            let res = SetClipboardData(CF_DIB, hmem);
            let _ = CloseClipboard();
            if res.is_null() {
                let _ = GlobalFree(hmem);
                return Err("SetClipboardData(CF_DIB) failed".to_owned());
            }
        }
        Ok(())
    }

    /// Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` autostart manager.
    #[derive(Debug, Default)]
    pub struct WindowsAutostart;

    impl WindowsAutostart {
        #[must_use]
        pub const fn new() -> Self {
            Self
        }
    }

    impl AutostartManager for WindowsAutostart {
        fn is_enabled(&self) -> Result<bool, String> {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let Ok(key) = hkcu.open_subkey(RUN_KEY_PATH) else {
                return Ok(false);
            };
            let val: Result<String, _> = key.get_value(RUN_VALUE_NAME);
            Ok(val.is_ok())
        }

        fn set_enabled(&self, enabled: bool) -> Result<(), String> {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let (key, _) = hkcu
                .create_subkey(RUN_KEY_PATH)
                .map_err(|err| err.to_string())?;
            if enabled {
                let exe = std::env::current_exe().map_err(|err| err.to_string())?;
                let cmd = format!("\"{}\" --minimized", exe.display());
                if cmd.chars().count() > MAX_RUN_COMMAND_LEN {
                    return Err(format!(
                        "Autostart command exceeds Windows {MAX_RUN_COMMAND_LEN}-character limit"
                    ));
                }
                key.set_value(RUN_VALUE_NAME, &cmd)
                    .map_err(|err| err.to_string())?;
            } else if let Err(err) = key.delete_value(RUN_VALUE_NAME)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                return Err(err.to_string());
            }
            Ok(())
        }
    }

    fn extract_hwnd(window: &dyn HasWindowHandle) -> Result<HWND, String> {
        let handle = window.window_handle().map_err(|err| err.to_string())?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Ok(win32.hwnd.get() as *mut c_void),
            other => Err(format!("Expected Win32 window handle, got {other:?}")),
        }
    }

    fn apply_dwm_frame_attributes(hwnd: HWND, round_corners: bool) {
        // SAFETY: hwnd is a valid live Win32 window handle owned by the eframe viewport.
        unsafe {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark as *const i32).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );

            // In FrostedPanel mode, round the unified outer window corners cleanly.
            // In AppleFloating mode, disable DWM corner rounding (DWMWCP_DONOTROUND) so
            // Windows 11 does NOT draw a rectangular drop shadow or 8px clipping box around
            // the transparent gaps between floating Bento glass cards.
            let corner_pref: i32 = if round_corners {
                DWMWCP_ROUND
            } else {
                DWMWCP_DONOTROUND
            };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&corner_pref as *const i32).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );

            let border_none: u32 = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                (&border_none as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );

            // Disable DWMSBT backdrop so DWM does not turn the unfocused widget solid gray
            // or paint ghost caption chrome over our frameless glass shell.
            let backdrop_none: i32 = DWMSBT_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&backdrop_none as *const i32).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );

            // Trigger an immediate WM_NCCALCSIZE pass through our subclass so winit's
            // initial 1px top non-client inset is flushed right away.
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    fn reset_dwm_margins(hwnd: HWND) {
        // SAFETY: hwnd is a valid live Win32 window handle owned by the eframe viewport.
        unsafe {
            let zero = MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 0,
                cyBottomHeight: 0,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &zero);
        }
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct DwmBlurBehind {
        dwFlags: u32,
        fEnable: i32,
        hRgnBlur: *mut c_void,
        fTransitionOnMaximized: i32,
    }

    /// Mirrors `winit 0.30.13`'s `with_transparent(true)` setup on Windows: enables
    /// `DwmEnableBlurBehindWindow` with an empty `CreateRectRgn(0, 0, -1, -1)` region so
    /// DWM composites the OpenGL framebuffer's per-pixel alpha channel with zero blur box
    /// and zero black background, even after switching away from SWCA `EnableBlurBehind`.
    fn restore_per_pixel_alpha_compositing(hwnd: HWND) {
        type CreateRectRgnFn = unsafe extern "system" fn(i32, i32, i32, i32) -> *mut c_void;
        type DeleteObjectFn = unsafe extern "system" fn(*mut c_void) -> i32;
        type DwmEnableBlurBehindWindowFn =
            unsafe extern "system" fn(HWND, *const DwmBlurBehind) -> i32;

        const DWM_BB_ENABLE: u32 = 0x0000_0001;
        const DWM_BB_BLURREGION: u32 = 0x0000_0002;

        // SAFETY: gdi32.dll and dwmapi.dll are standard system DLLs loaded in GUI processes;
        // function signatures match the Win32 ABI exactly, and the created HRGN is always freed.
        unsafe {
            let gdi = cached_system_module(c"gdi32.dll");
            let dwm = cached_system_module(c"dwmapi.dll");
            if gdi.is_null() || dwm.is_null() {
                return;
            }
            let Some(create_rect_rgn_proc) =
                GetProcAddress(gdi, c"CreateRectRgn".as_ptr().cast::<u8>())
            else {
                return;
            };
            let Some(delete_object_proc) =
                GetProcAddress(gdi, c"DeleteObject".as_ptr().cast::<u8>())
            else {
                return;
            };
            let Some(dwm_blur_proc) =
                GetProcAddress(dwm, c"DwmEnableBlurBehindWindow".as_ptr().cast::<u8>())
            else {
                return;
            };

            let create_rect_rgn = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                CreateRectRgnFn,
            >(create_rect_rgn_proc);
            let delete_object = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                DeleteObjectFn,
            >(delete_object_proc);
            let dwm_enable_blur_behind = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                DwmEnableBlurBehindWindowFn,
            >(dwm_blur_proc);

            let region = create_rect_rgn(0, 0, -1, -1);
            if region.is_null() {
                return;
            }
            let bb = DwmBlurBehind {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: 1,
                hRgnBlur: region,
                fTransitionOnMaximized: 0,
            };
            let _ = dwm_enable_blur_behind(hwnd, &bb);
            let _ = delete_object(region);
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    #[repr(u32)]
    enum AccentState {
        Disabled = 0,
        EnableBlurBehind = 3,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct AccentPolicy {
        AccentState: u32,
        AccentFlags: u32,
        GradientColor: u32,
        AnimationId: u32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct WindowCompositionAttribData {
        Attrib: u32,
        pvData: *mut c_void,
        cbData: usize,
    }

    fn cached_system_module(name: &'static std::ffi::CStr) -> *mut c_void {
        use std::sync::OnceLock;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
        static GDI32: OnceLock<usize> = OnceLock::new();
        static DWMAPI: OnceLock<usize> = OnceLock::new();
        static USER32: OnceLock<usize> = OnceLock::new();
        let slot = match name.to_bytes() {
            b"gdi32.dll" => &GDI32,
            b"dwmapi.dll" => &DWMAPI,
            b"user32.dll" => &USER32,
            _ => {
                // SAFETY: caller passes a static NUL-terminated system DLL name.
                return unsafe { LoadLibraryA(name.as_ptr().cast::<u8>()) };
            }
        };
        *slot.get_or_init(|| {
            // SAFETY: system DLL handle lookup without leaking refcounts on repeated toggles.
            unsafe {
                let existing = GetModuleHandleA(name.as_ptr().cast::<u8>());
                if !existing.is_null() {
                    existing as usize
                } else {
                    LoadLibraryA(name.as_ptr().cast::<u8>()) as usize
                }
            }
        }) as *mut c_void
    }

    fn set_accent_policy(hwnd: HWND, state: AccentState, tint_rgba: (u8, u8, u8, u8)) -> bool {
        type SetWindowCompositionAttributeFn =
            unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;

        // SAFETY: user32.dll is already loaded in every GUI process; resolves
        // SetWindowCompositionAttribute without incrementing the module refcount repeatedly.
        let func: Option<SetWindowCompositionAttributeFn> = unsafe {
            let module = cached_system_module(c"user32.dll");
            if module.is_null() {
                None
            } else {
                let proc: FARPROC = GetProcAddress(
                    module,
                    c"SetWindowCompositionAttribute".as_ptr().cast::<u8>(),
                );
                proc.map(|f| {
                    std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        SetWindowCompositionAttributeFn,
                    >(f)
                })
            }
        };

        let Some(swca) = func else {
            return false;
        };

        let gradient_color = u32::from(tint_rgba.0)
            | (u32::from(tint_rgba.1) << 8)
            | (u32::from(tint_rgba.2) << 16)
            | (u32::from(tint_rgba.3) << 24);

        let mut policy = AccentPolicy {
            AccentState: state as u32,
            AccentFlags: 0,
            GradientColor: gradient_color,
            AnimationId: 0,
        };
        let mut data = WindowCompositionAttribData {
            Attrib: 0x13, // WCA_ACCENT_POLICY
            pvData: (&mut policy as *mut AccentPolicy).cast::<c_void>(),
            cbData: std::mem::size_of::<AccentPolicy>(),
        };

        // SAFETY: policy and data remain valid for the synchronous SWCA call.
        unsafe { swca(hwnd, &mut data) != 0 }
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn find_desktop_shell_window() -> Option<HWND> {
        let progman_cls = wide_null("Progman");
        let workerw_cls = wide_null("WorkerW");
        let defview_cls = wide_null("SHELLDLL_DefView");

        // SAFETY: All class name pointers reference valid null-terminated UTF-16 buffers.
        unsafe {
            let progman = FindWindowW(progman_cls.as_ptr(), std::ptr::null());
            if !progman.is_null()
                && !FindWindowExW(
                    progman,
                    std::ptr::null_mut(),
                    defview_cls.as_ptr(),
                    std::ptr::null(),
                )
                .is_null()
            {
                return Some(progman);
            }

            let mut cur: HWND = std::ptr::null_mut();
            for _ in 0..MAX_WORKERW_SCAN {
                cur = FindWindowExW(
                    std::ptr::null_mut(),
                    cur,
                    workerw_cls.as_ptr(),
                    std::ptr::null(),
                );
                if cur.is_null() {
                    break;
                }
                if !FindWindowExW(
                    cur,
                    std::ptr::null_mut(),
                    defview_cls.as_ptr(),
                    std::ptr::null(),
                )
                .is_null()
                {
                    return Some(cur);
                }
            }

            if !progman.is_null() {
                Some(progman)
            } else {
                None
            }
        }
    }

    /// Computes the `hwndInsertAfter` anchor that slots `widget_hwnd` immediately above the
    /// desktop shell (`Progman`/`WorkerW`), never promoting it into the `WS_EX_TOPMOST` band.
    fn compute_desktop_insert_after(widget_hwnd: HWND) -> HWND {
        let Some(desktop_hwnd) = find_desktop_shell_window() else {
            return HWND_BOTTOM;
        };
        // SAFETY: desktop_hwnd and widget_hwnd are live Win32 HWNDs from the OS window list.
        unsafe {
            let mut prev = GetWindow(desktop_hwnd, GW_HWNDPREV);
            if prev == widget_hwnd {
                prev = GetWindow(widget_hwnd, GW_HWNDPREV);
            }
            if prev.is_null() {
                return HWND_TOP;
            }
            let ex = GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOPMOST) != 0 {
                HWND_TOP
            } else {
                prev
            }
        }
    }

    fn sync_desktop_z_order(widget_hwnd: HWND) {
        if !PIN_TO_DESKTOP_ACTIVE.load(Ordering::Relaxed)
            || QUICK_PEEK_ACTIVE.load(Ordering::Relaxed)
            || widget_hwnd.is_null()
        {
            return;
        }
        let Some(_guard) = ReorderGuard::try_enter() else {
            return;
        };

        // SAFETY: widget_hwnd is a live top-level window handle owned by our eframe viewport.
        unsafe {
            let iconic = IsIconic(widget_hwnd) != 0;
            if !iconic && IsWindowVisible(widget_hwnd) == 0 {
                return;
            }
            if iconic {
                ShowWindow(widget_hwnd, SW_SHOWNOACTIVATE);
            }
            if let Some(desktop_hwnd) = find_desktop_shell_window()
                && GetWindow(desktop_hwnd, GW_HWNDPREV) == widget_hwnd
            {
                return;
            }
            let insert_after = compute_desktop_insert_after(widget_hwnd);
            SetWindowPos(
                widget_hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
            InvalidateRect(widget_hwnd, std::ptr::null(), 0);
        }
    }

    fn arm_settle_timer(hwnd: HWND, ticks: u8) {
        ZORDER_SETTLE_TICKS.store(ticks, Ordering::Relaxed);
        // SAFETY: hwnd is a valid live Win32 window handle owned by the eframe viewport.
        unsafe {
            let _ = SetTimer(hwnd, DESKTOP_ZORDER_TIMER_ID, 180, None);
        }
    }

    unsafe extern "system" fn desktop_win_event_proc(
        _hook: HWINEVENTHOOK,
        event: u32,
        _hwnd: HWND,
        _id_object: i32,
        _id_child: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        if !PIN_TO_DESKTOP_ACTIVE.load(Ordering::Relaxed)
            || QUICK_PEEK_ACTIVE.load(Ordering::Relaxed)
        {
            return;
        }
        let widget_hwnd = WIDGET_HWND.load(Ordering::Relaxed) as HWND;
        if widget_hwnd.is_null() {
            return;
        }
        sync_desktop_z_order(widget_hwnd);
        if event == EVENT_SYSTEM_DESKTOPSWITCH || event == EVENT_SYSTEM_MINIMIZEEND {
            // SAFETY: widget_hwnd is cleared on WM_NCDESTROY before window destruction finishes.
            unsafe {
                InvalidateRect(widget_hwnd, std::ptr::null(), 0);
            }
        }
        arm_settle_timer(widget_hwnd, 2);
    }

    fn ensure_desktop_win_event_hooks() {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        // SAFETY: Out-of-context WinEvent hooks run safely on the installing UI thread message loop.
        unsafe {
            if FOREGROUND_HOOK.load(Ordering::Relaxed) == 0 {
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    std::ptr::null_mut(),
                    Some(desktop_win_event_proc),
                    0,
                    0,
                    flags,
                );
                if !hook.is_null() {
                    FOREGROUND_HOOK.store(hook as isize, Ordering::SeqCst);
                }
            }
            if MINIMIZE_DESKTOP_HOOK.load(Ordering::Relaxed) == 0 {
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_DESKTOPSWITCH,
                    std::ptr::null_mut(),
                    Some(desktop_win_event_proc),
                    0,
                    0,
                    flags,
                );
                if !hook.is_null() {
                    MINIMIZE_DESKTOP_HOOK.store(hook as isize, Ordering::SeqCst);
                }
            }
        }
    }

    fn unhook_desktop_win_event_hooks() {
        let fg = FOREGROUND_HOOK.swap(0, Ordering::SeqCst) as HWINEVENTHOOK;
        let md = MINIMIZE_DESKTOP_HOOK.swap(0, Ordering::SeqCst) as HWINEVENTHOOK;
        // SAFETY: Only non-null hooks previously returned by SetWinEventHook are unhooked.
        unsafe {
            if !fg.is_null() {
                let _ = UnhookWinEvent(fg);
            }
            if !md.is_null() {
                let _ = UnhookWinEvent(md);
            }
        }
    }

    unsafe extern "system" fn window_guard_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _uid_subclass: usize,
        _ref_data: usize,
    ) -> LRESULT {
        use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};

        match msg {
            WM_NCCALCSIZE => {
                // Override winit's MARKER_UNDECORATED_SHADOW hack (`params.rgrc[0].top += 1`),
                // which leaves a 1px unpainted non-client strip across y=0 that Windows 11 DWM
                // paints as a bright white horizontal line at the top edge of the widget.
                return 0;
            }
            WM_NCPAINT => {
                return 0;
            }
            WM_ERASEBKGND => {
                // Prevent GDI from flashing a blank background over the transparent OpenGL surface.
                return 1;
            }
            WM_HOTKEY if wparam as i32 == QUICK_PEEK_HOTKEY_ID => {
                QUICK_PEEK_TRIGGERED.store(true, Ordering::SeqCst);
                if let Ok(guard) = REPAINT_CTX.lock()
                    && let Some(ctx) = guard.as_ref()
                {
                    ctx.request_repaint();
                }
                // SAFETY: hwnd is live while handling WM_HOTKEY; invalidate to wake eframe loop.
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                return 0;
            }
            WM_MOUSEACTIVATE
                if PIN_TO_DESKTOP_ACTIVE.load(Ordering::Relaxed)
                    && !QUICK_PEEK_ACTIVE.load(Ordering::Relaxed) =>
            {
                // Keep interactive Steam links clickable without stealing focus or churning Z-order.
                return MA_NOACTIVATE as isize;
            }
            WM_STYLECHANGING if lparam != 0 => {
                let index = wparam as i32;
                // SAFETY: Windows guarantees lparam points to a valid STYLESTRUCT for WM_STYLECHANGING.
                unsafe {
                    let ss = lparam as *mut STYLESTRUCT;
                    if index == GWL_STYLE {
                        (*ss).styleNew =
                            ((*ss).styleNew & !STRIP_WINDOW_STYLES) | FORCE_WINDOW_STYLES;
                    } else if index == GWL_EXSTYLE {
                        if SHOW_IN_TASKBAR.load(Ordering::Relaxed) {
                            (*ss).styleNew = ((*ss).styleNew & !WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW;
                        } else {
                            (*ss).styleNew = ((*ss).styleNew & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW;
                        }
                    }
                }
            }
            WM_WINDOWPOSCHANGING
                if PIN_TO_DESKTOP_ACTIVE.load(Ordering::Relaxed)
                    && !QUICK_PEEK_ACTIVE.load(Ordering::Relaxed)
                    && !IN_DESKTOP_REORDER.load(Ordering::Relaxed)
                    && lparam != 0 =>
            {
                // SAFETY: Windows guarantees lparam points to a valid WINDOWPOS for WM_WINDOWPOSCHANGING.
                unsafe {
                    let pos = lparam as *mut WINDOWPOS;
                    if ((*pos).flags & SWP_NOZORDER) == 0 {
                        (*pos).hwndInsertAfter = compute_desktop_insert_after(hwnd);
                    }
                }
            }
            WM_TIMER if wparam == DESKTOP_ZORDER_TIMER_ID => {
                if PIN_TO_DESKTOP_ACTIVE.load(Ordering::Relaxed)
                    && !QUICK_PEEK_ACTIVE.load(Ordering::Relaxed)
                {
                    sync_desktop_z_order(hwnd);
                    let remaining = ZORDER_SETTLE_TICKS.load(Ordering::Relaxed);
                    if remaining <= 1 {
                        ZORDER_SETTLE_TICKS.store(0, Ordering::Relaxed);
                        // SAFETY: hwnd is valid while receiving WM_TIMER.
                        unsafe {
                            let _ = KillTimer(hwnd, DESKTOP_ZORDER_TIMER_ID);
                        }
                    } else {
                        ZORDER_SETTLE_TICKS.store(remaining - 1, Ordering::Relaxed);
                    }
                } else {
                    ZORDER_SETTLE_TICKS.store(0, Ordering::Relaxed);
                    // SAFETY: hwnd is valid while receiving WM_TIMER.
                    unsafe {
                        let _ = KillTimer(hwnd, DESKTOP_ZORDER_TIMER_ID);
                    }
                }
                return 0;
            }
            WM_NCDESTROY => {
                WIDGET_HWND.store(0, Ordering::SeqCst);
                ZORDER_SETTLE_TICKS.store(0, Ordering::Relaxed);
                if let Ok(mut slot) = REPAINT_CTX.lock() {
                    *slot = None;
                }
                // SAFETY: Clean up timer, hotkey, notify icon, hooks, and subclass before destruction.
                unsafe {
                    let _ = KillTimer(hwnd, DESKTOP_ZORDER_TIMER_ID);
                    let _ = UnregisterHotKey(hwnd, QUICK_PEEK_HOTKEY_ID);
                    if NOTIFY_ICON_ADDED.swap(false, Ordering::SeqCst) {
                        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                        nid.hWnd = hwnd;
                        nid.uID = NOTIFY_ICON_UID;
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    }
                }
                unhook_desktop_win_event_hooks();
                unsafe {
                    let _ = RemoveWindowSubclass(hwnd, Some(window_guard_proc), SUBCLASS_ID);
                }
            }
            _ => {}
        }

        // SAFETY: Forward all messages through the standard Win32 subclass chain.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    fn install_window_guard_subclass(hwnd: HWND) {
        use windows_sys::Win32::UI::Shell::SetWindowSubclass;
        // SAFETY: hwnd is valid and window_guard_proc has the exact SUBCLASSPROC ABI.
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(window_guard_proc), SUBCLASS_ID, 0);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod non_win {
    use raw_window_handle::HasWindowHandle;

    use super::{AutostartManager, WindowPinMode, WindowPlatform, send_viewport_level};

    /// Safe non-Windows window platform implementation (still drives `WindowLevel`).
    #[derive(Debug, Default)]
    pub struct NoopWindowPlatform;

    impl WindowPlatform for NoopWindowPlatform {
        fn apply_vibrancy(
            &mut self,
            _window: &dyn HasWindowHandle,
            _enabled: bool,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn apply_pin_mode(
            &mut self,
            _window: &dyn HasWindowHandle,
            ctx: &egui::Context,
            mode: WindowPinMode,
        ) -> Result<(), String> {
            send_viewport_level(ctx, mode);
            Ok(())
        }

        fn apply_taskbar_visibility(
            &mut self,
            _window: &dyn HasWindowHandle,
            _show_in_taskbar: bool,
        ) -> Result<(), String> {
            Ok(())
        }

        fn maintain_desktop_pin(&mut self, _window: &dyn HasWindowHandle) {}

        fn style_secondary_window(&mut self, _title: &str) -> bool {
            false
        }
    }

    /// Safe non-Windows autostart stub.
    #[derive(Debug, Default)]
    pub struct NoopAutostartManager;

    impl AutostartManager for NoopAutostartManager {
        fn is_enabled(&self) -> Result<bool, String> {
            Ok(false)
        }

        fn set_enabled(&self, _enabled: bool) -> Result<(), String> {
            Ok(())
        }
    }
}

/// Returns the native [`WindowPlatform`] for the current operating system.
#[must_use]
pub fn default_window_platform() -> Box<dyn WindowPlatform> {
    #[cfg(target_os = "windows")]
    {
        Box::new(win::WindowsPlatform::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Box::new(non_win::NoopWindowPlatform)
    }
}

/// Returns the native [`AutostartManager`] for the current operating system.
#[must_use]
pub fn default_autostart_manager() -> Box<dyn AutostartManager> {
    #[cfg(target_os = "windows")]
    {
        Box::new(win::WindowsAutostart::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Box::new(non_win::NoopAutostartManager)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_anchored_position_handles_all_anchors_and_negative_monitors() {
        let primary = MonitorInfo {
            index: 0,
            name: "Primary".to_owned(),
            is_primary: true,
            work_left: 0,
            work_top: 0,
            work_right: 1920,
            work_bottom: 1040,
        };
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::Free, 20, 500, 700),
            None
        );
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::TopLeft, 20, 500, 700),
            Some([20, 20])
        );
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::TopRight, 20, 500, 700),
            Some([1400, 20])
        );
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::BottomLeft, 20, 500, 700),
            Some([20, 320])
        );
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::BottomRight, 20, 500, 700),
            Some([1400, 320])
        );
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::TopCenter, 16, 960, 112),
            Some([480, 16])
        );
        assert_eq!(
            compute_anchored_position(&primary, MonitorAnchor::BottomCenter, 16, 960, 112),
            Some([480, 912])
        );

        let left_monitor = MonitorInfo {
            index: 1,
            name: "Left".to_owned(),
            is_primary: false,
            work_left: -1920,
            work_top: 0,
            work_right: 0,
            work_bottom: 1080,
        };
        assert_eq!(
            compute_anchored_position(&left_monitor, MonitorAnchor::TopRight, 20, 500, 700),
            Some([-520, 20])
        );
    }
}
