//! Native Win32 zero-GPU layered window host for `SteamPulseApp`.
//!
//! Creates a transparent `WS_EX_LAYERED` root window backed by a top-down 32-bit `CreateDIBSection`
//! presented with `UpdateLayeredWindow(..., ULW_ALPHA)`, and spawns decorated secondary Settings
//! windows on demand backed by `BitBlt` and the SAME shared [`SwTextureStore`].

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::{
    CursorIcon, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, OutputCommand,
    PlatformOutput, PointerButton, Pos2, RawInput, Rect, TouchPhase, Vec2, ViewportBuilder,
    ViewportCommand, ViewportEvent, ViewportId, ViewportInfo, WindowLevel,
};
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle};
use tracing::warn;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BeginPaint,
    BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint,
    GdiFlush, GetDC, GetDeviceCaps, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, LOGPIXELSX,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F12, VK_HOME, VK_LEFT, VK_MENU,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect, GWL_EXSTYLE, GWL_STYLE,
    HTCAPTION, HTCLIENT, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_IBEAM,
    IDC_NO, IDC_SIZEALL, IDC_SIZENS, IDC_SIZEWE, IsIconic, IsWindowVisible, IsZoomed, KillTimer,
    LoadCursorW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SW_HIDE, SW_MINIMIZE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WHEEL_DELTA, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_NCLBUTTONDOWN, WM_PAINT, WM_QUIT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU,
};

use crate::app::SteamPulseApp;
use crate::sw2d::raster::{SwTextureStore, ViewportRasterCache};

const WM_APP_REPAINT: u32 = WM_APP + 1;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const CF_UNICODETEXT_FMT: u32 = 13;
/// Distinct timer ID so we never collide with `platform.rs`'s `DESKTOP_ZORDER_TIMER_ID` (`0x5354_5001`).
const SW2D_REPAINT_TIMER_ID: usize = 0x5354_5010;

const ROOT_CLASS_NAME: &str = "SteamPulseSw2dRoot";
const CHILD_CLASS_NAME: &str = "SteamPulseSw2dSecondary";

static ROOT_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static NEXT_REPAINT_DELAY_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static IN_FRAME: AtomicBool = AtomicBool::new(false);

/// Startup configuration passed from `main.rs` to the opt-in Win32 `sw2d` host.
pub struct Sw2dLaunchConfig {
    pub title: String,
    pub initial_inner_size: [f32; 2],
    pub initial_pos: Option<[i32; 2]>,
    pub show_in_taskbar: bool,
    pub start_minimized: bool,
}

/// Thin `HasWindowHandle` wrapper around a live Win32 `HWND`.
struct Win32Handle(HWND);

impl HasWindowHandle for Win32Handle {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        let nz = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(nz);
        // SAFETY: `self.0` is a live top-level Win32 window owned by this event loop.
        Ok(unsafe {
            raw_window_handle::WindowHandle::borrow_raw(RawWindowHandle::Win32(handle))
        })
    }
}

struct DibSurface {
    screen_dc: HDC,
    mem_dc: HDC,
    dib: HBITMAP,
    prev_obj: HGDIOBJ,
    bits_ptr: *mut u8,
    width: usize,
    height: usize,
}

impl DibSurface {
    fn new(width: usize, height: usize) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);
        // SAFETY: Creates a top-down 32-bit BGRA DIB section matched to the screen DC.
        unsafe {
            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return Err("GetDC(NULL) failed".to_owned());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(null_mut(), screen_dc);
                return Err("CreateCompatibleDC failed".to_owned());
            }
            let mut bits: *mut c_void = null_mut();
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dib = CreateDIBSection(mem_dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return Err("CreateDIBSection failed".to_owned());
            }
            let prev_obj = SelectObject(mem_dc, dib);
            Ok(Self {
                screen_dc,
                mem_dc,
                dib,
                prev_obj,
                bits_ptr: bits.cast::<u8>(),
                width: w,
                height: h,
            })
        }
    }

    fn ensure_size(&mut self, width: usize, height: usize) -> Result<bool, String> {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return Ok(false);
        }
        *self = Self::new(w, h)?;
        Ok(true)
    }

    fn as_bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `bits_ptr` points to `width * height * 4` writable bytes owned by `dib`.
        unsafe { std::slice::from_raw_parts_mut(self.bits_ptr, self.width * self.height * 4) }
    }

    fn present_layered(&self, hwnd: HWND) {
        let src = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: self.width as i32,
            cy: self.height as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: `pptDst` is NULL so dragging / monitor-anchor position is never overwritten.
        unsafe {
            let _ = UpdateLayeredWindow(
                hwnd,
                self.screen_dc,
                null(),
                &size,
                self.mem_dc,
                &src,
                0 as COLORREF,
                &blend,
                ULW_ALPHA,
            );
            let _ = GdiFlush();
        }
    }

    fn present_bitblt(&self, hwnd: HWND) {
        // SAFETY: `hwnd` is a live decorated secondary window; DC is always released.
        unsafe {
            let win_dc = GetDC(hwnd);
            if !win_dc.is_null() {
                let _ = BitBlt(
                    win_dc,
                    0,
                    0,
                    self.width as i32,
                    self.height as i32,
                    self.mem_dc,
                    0,
                    0,
                    SRCCOPY,
                );
                let _ = ReleaseDC(hwnd, win_dc);
            }
        }
    }

    fn paint_wm_paint(&self, hwnd: HWND) {
        // SAFETY: standard BeginPaint/BitBlt/EndPaint cycle matching `WM_PAINT`.
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                let _ = BitBlt(
                    hdc,
                    0,
                    0,
                    self.width as i32,
                    self.height as i32,
                    self.mem_dc,
                    0,
                    0,
                    SRCCOPY,
                );
            }
            let _ = EndPaint(hwnd, &ps);
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        // SAFETY: Frees GDI objects exclusively owned by this surface.
        unsafe {
            if !self.mem_dc.is_null() {
                if !self.prev_obj.is_null() {
                    let _ = SelectObject(self.mem_dc, self.prev_obj);
                }
                if !self.dib.is_null() {
                    let _ = DeleteObject(self.dib);
                }
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.is_null() {
                let _ = ReleaseDC(null_mut(), self.screen_dc);
            }
        }
    }
}

struct WindowState {
    id: ViewportId,
    hwnd: HWND,
    is_layered: bool,
    dib: DibSurface,
    raster: ViewportRasterCache,
    native_ppp: f32,
    zoom_factor: f32,
    cursor_icon: CursorIcon,
    tracking_mouse: bool,
    high_surrogate: Option<u16>,
    events: Vec<Event>,
    viewport_events: Vec<ViewportEvent>,
    focused: bool,
    visible: bool,
    needs_present: bool,
    title: String,
}

impl WindowState {
    fn effective_ppp(&self) -> f32 {
        (self.native_ppp * self.zoom_factor).max(0.25)
    }

    fn client_size_px(&self) -> (usize, usize) {
        let mut rc = RECT::default();
        // SAFETY: `self.hwnd` is a live window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as usize;
        let h = (rc.bottom - rc.top).max(1) as usize;
        (w, h)
    }

    fn viewport_info(&self) -> ViewportInfo {
        let mut outer = RECT::default();
        let mut client = RECT::default();
        // SAFETY: `self.hwnd` is a live window handle.
        let (minimized, maximized, monitor_size) = unsafe {
            let _ = GetWindowRect(self.hwnd, &mut outer);
            let _ = GetClientRect(self.hwnd, &mut client);
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mon_sz = if !mon.is_null() && GetMonitorInfoW(mon, &mut mi) != 0 {
                let w = (mi.rcMonitor.right - mi.rcMonitor.left) as f32 / self.native_ppp;
                let h = (mi.rcMonitor.bottom - mi.rcMonitor.top) as f32 / self.native_ppp;
                Some(Vec2::new(w, h))
            } else {
                None
            };
            (IsIconic(self.hwnd) != 0, IsZoomed(self.hwnd) != 0, mon_sz)
        };
        let eff = self.effective_ppp();
        let inner_w = (client.right - client.left).max(0) as f32 / eff;
        let inner_h = (client.bottom - client.top).max(0) as f32 / eff;
        let outer_rect = Rect::from_min_max(
            Pos2::new(outer.left as f32 / self.native_ppp, outer.top as f32 / self.native_ppp),
            Pos2::new(outer.right as f32 / self.native_ppp, outer.bottom as f32 / self.native_ppp),
        );
        let inner_rect = Rect::from_min_size(outer_rect.min, Vec2::new(inner_w, inner_h));
        ViewportInfo {
            parent: (self.id != ViewportId::ROOT).then_some(ViewportId::ROOT),
            title: Some(self.title.clone()),
            events: Vec::new(),
            native_pixels_per_point: Some(self.native_ppp),
            monitor_size,
            inner_rect: Some(inner_rect),
            outer_rect: Some(outer_rect),
            minimized: Some(minimized),
            maximized: Some(maximized),
            fullscreen: Some(false),
            focused: Some(self.focused),
            ..Default::default()
        }
    }

    fn take_raw_input(
        &mut self,
        time_s: f64,
        all_info: egui::ViewportIdMap<ViewportInfo>,
    ) -> RawInput {
        let (fb_w, fb_h) = self.client_size_px();
        let eff = self.effective_ppp();
        let mut viewports = all_info;
        if let Some(me) = viewports.get_mut(&self.id) {
            me.events = std::mem::take(&mut self.viewport_events);
        }
        RawInput {
            viewport_id: self.id,
            viewports,
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(fb_w as f32 / eff, fb_h as f32 / eff),
            )),
            max_texture_side: Some(2048),
            time: Some(time_s),
            focused: self.focused,
            events: std::mem::take(&mut self.events),
            ..Default::default()
        }
    }

    fn render_and_present(
        &mut self,
        store: &SwTextureStore,
        primitives: &[egui::ClippedPrimitive],
    ) {
        if !self.visible {
            self.needs_present = true;
            return;
        }
        let (fb_w, fb_h) = self.client_size_px();
        match self.dib.ensure_size(fb_w, fb_h) {
            Ok(true) => {
                self.raster.reset();
                self.needs_present = true;
            }
            Ok(false) => {}
            Err(err) => {
                warn!("sw2d DIB resize failed: {err}");
                return;
            }
        }
        let eff = self.effective_ppp();
        let stats = self
            .raster
            .paint_dirty(store, self.dib.as_bytes_mut(), fb_w, fb_h, eff, primitives);
        if stats.dirty_rects > 0 || self.needs_present {
            if self.is_layered {
                self.dib.present_layered(self.hwnd);
            } else {
                self.dib.present_bitblt(self.hwnd);
            }
            self.needs_present = false;
        }
    }
}

struct HostState {
    started_at: Instant,
    store: SwTextureStore,
    pending_frees: Vec<egui::TextureId>,
    root: WindowState,
    secondaries: HashMap<ViewportId, WindowState>,
    hwnd_to_id: HashMap<isize, ViewportId>,
    touched_secondaries: HashSet<ViewportId>,
    repaint_due: bool,
    should_quit: bool,
    next_repaint_delay: Duration,
}

impl HostState {
    fn window_mut_by_hwnd(&mut self, hwnd: HWND) -> Option<&mut WindowState> {
        let id = *self.hwnd_to_id.get(&(hwnd as isize))?;
        if id == ViewportId::ROOT {
            Some(&mut self.root)
        } else {
            self.secondaries.get_mut(&id)
        }
    }

    fn window_mut_by_id(&mut self, id: ViewportId) -> Option<&mut WindowState> {
        if id == ViewportId::ROOT {
            Some(&mut self.root)
        } else {
            self.secondaries.get_mut(&id)
        }
    }

    fn collect_viewport_infos(&self) -> egui::ViewportIdMap<ViewportInfo> {
        let mut map = egui::ViewportIdMap::default();
        map.insert(ViewportId::ROOT, self.root.viewport_info());
        for (&id, win) in &self.secondaries {
            map.insert(id, win.viewport_info());
        }
        map
    }

    fn prune_untouched_secondaries(&mut self) {
        let stale: Vec<ViewportId> = self
            .secondaries
            .keys()
            .copied()
            .filter(|id| !self.touched_secondaries.contains(id))
            .collect();
        for id in stale {
            if let Some(win) = self.secondaries.remove(&id) {
                self.hwnd_to_id.remove(&(win.hwnd as isize));
                // SAFETY: `win.hwnd` is exclusively owned by the host and no longer needed.
                unsafe {
                    let _ = DestroyWindow(win.hwnd);
                }
            }
        }
    }
}

thread_local! {
    static HOST: RefCell<Option<HostState>> = const { RefCell::new(None) };
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ensure_per_monitor_dpi_aware() {
    type SetProcessDpiAwarenessContextFn = unsafe extern "system" fn(*mut c_void) -> i32;
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
    // SAFETY: user32.dll is loaded in every GUI process; call is a safe best-effort no-op
    // when the MSVC manifest already enabled PerMonitorV2.
    unsafe {
        let user32 = GetModuleHandleA(c"user32.dll".as_ptr().cast::<u8>());
        if !user32.is_null()
            && let Some(proc) =
                GetProcAddress(user32, c"SetProcessDpiAwarenessContext".as_ptr().cast::<u8>())
        {
            let func: SetProcessDpiAwarenessContextFn = std::mem::transmute(proc);
            let _ = func(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 as *mut c_void);
        }
    }
}

fn window_dpi(hwnd: HWND) -> u32 {
    type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
    // SAFETY: user32.dll is loaded in every GUI process.
    unsafe {
        let user32 = GetModuleHandleA(c"user32.dll".as_ptr().cast::<u8>());
        if !user32.is_null()
            && let Some(proc) = GetProcAddress(user32, c"GetDpiForWindow".as_ptr().cast::<u8>())
        {
            let func: GetDpiForWindowFn = std::mem::transmute(proc);
            let dpi = func(hwnd);
            if dpi > 0 {
                return dpi;
            }
        }
        let dc = GetDC(hwnd);
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(hwnd, dc);
        if dpi > 0 { dpi as u32 } else { 96 }
    }
}

fn current_modifiers() -> Modifiers {
    // SAFETY: GetKeyState reads synchronous keyboard state on the UI thread.
    unsafe {
        let ctrl = (GetKeyState(i32::from(VK_CONTROL)) as u16 & 0x8000) != 0;
        let shift = (GetKeyState(i32::from(VK_SHIFT)) as u16 & 0x8000) != 0;
        let alt = (GetKeyState(i32::from(VK_MENU)) as u16 & 0x8000) != 0;
        Modifiers {
            alt,
            ctrl,
            shift,
            mac_cmd: false,
            command: ctrl,
        }
    }
}

fn map_vk_to_key(vk: u16) -> Option<Key> {
    match vk {
        VK_BACK => Some(Key::Backspace),
        VK_DELETE => Some(Key::Delete),
        VK_RETURN => Some(Key::Enter),
        VK_TAB => Some(Key::Tab),
        VK_ESCAPE => Some(Key::Escape),
        VK_HOME => Some(Key::Home),
        VK_END => Some(Key::End),
        VK_PRIOR => Some(Key::PageUp),
        VK_NEXT => Some(Key::PageDown),
        VK_LEFT => Some(Key::ArrowLeft),
        VK_RIGHT => Some(Key::ArrowRight),
        VK_UP => Some(Key::ArrowUp),
        VK_DOWN => Some(Key::ArrowDown),
        VK_SPACE => Some(Key::Space),
        0x30..=0x39 => Key::from_name(&((vk as u8) as char).to_string()),
        0x41..=0x5A => Key::from_name(&((vk as u8) as char).to_string()),
        vk if (VK_F1..=VK_F12).contains(&vk) => Key::from_name(&format!("F{}", vk - VK_F1 + 1)),
        _ => None,
    }
}

fn lparam_pos(lparam: LPARAM, eff_ppp: f32) -> Pos2 {
    let x = (lparam & 0xFFFF) as i16 as f32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
    Pos2::new(x / eff_ppp, y / eff_ppp)
}

fn cursor_resource(icon: CursorIcon) -> *const u16 {
    match icon {
        CursorIcon::PointingHand | CursorIcon::Grab | CursorIcon::Grabbing => IDC_HAND,
        CursorIcon::Text => IDC_IBEAM,
        CursorIcon::ResizeVertical => IDC_SIZENS,
        CursorIcon::ResizeHorizontal => IDC_SIZEWE,
        CursorIcon::Move | CursorIcon::AllScroll => IDC_SIZEALL,
        CursorIcon::NotAllowed | CursorIcon::NoDrop => IDC_NO,
        _ => IDC_ARROW,
    }
}

fn read_clipboard_text() -> Option<String> {
    // SAFETY: Balanced OpenClipboard/GlobalLock/GlobalUnlock/CloseClipboard on UI thread.
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT_FMT);
        let mut out = None;
        if !handle.is_null() {
            let ptr = GlobalLock(handle).cast::<u16>();
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                    if len > 1_048_576 {
                        break;
                    }
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(handle);
            }
        }
        let _ = CloseClipboard();
        out
    }
}

fn write_clipboard_text(text: &str) {
    let utf16 = wide_null(text);
    let byte_len = utf16.len() * std::mem::size_of::<u16>();
    // SAFETY: Allocates moveable clipboard memory per Win32 ownership contract.
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return;
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            let _ = CloseClipboard();
            return;
        }
        let ptr = GlobalLock(hmem).cast::<u16>();
        if ptr.is_null() {
            let _ = CloseClipboard();
            return;
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(hmem);
        let _ = EmptyClipboard();
        let _ = SetClipboardData(CF_UNICODETEXT_FMT, hmem);
        let _ = CloseClipboard();
    }
}

fn handle_output_commands(output: &PlatformOutput) {
    for cmd in &output.commands {
        match cmd {
            OutputCommand::CopyText(s) => write_clipboard_text(s),
            OutputCommand::OpenUrl(open) => {
                let _ = open::that_detached(&open.url);
            }
            _ => {}
        }
    }
}

fn apply_viewport_commands(
    host: &mut HostState,
    id: ViewportId,
    commands: Vec<ViewportCommand>,
) {
    for cmd in commands {
        match cmd {
            ViewportCommand::Close => {
                if id == ViewportId::ROOT {
                    host.should_quit = true;
                } else if let Some(win) = host.secondaries.get_mut(&id) {
                    win.viewport_events.push(ViewportEvent::Close);
                }
            }
            ViewportCommand::CancelClose => {
                if id == ViewportId::ROOT {
                    host.should_quit = false;
                }
            }
            ViewportCommand::Visible(visible) => {
                if let Some(win) = host.window_mut_by_id(id) {
                    win.visible = visible;
                    // SAFETY: `win.hwnd` is a live window owned by this thread.
                    unsafe {
                        ShowWindow(
                            win.hwnd,
                            if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
                        );
                    }
                    if visible {
                        win.raster.reset();
                        win.needs_present = true;
                        host.repaint_due = true;
                        host.next_repaint_delay = Duration::ZERO;
                    }
                }
            }
            ViewportCommand::InnerSize(sz) => {
                if let Some(win) = host.window_mut_by_id(id) {
                    let phys_w = (sz.x * win.native_ppp).round().max(1.0) as i32;
                    let phys_h = (sz.y * win.native_ppp).round().max(1.0) as i32;
                    let (win_w, win_h) = if win.is_layered {
                        (phys_w, phys_h)
                    } else {
                        adjusted_window_size(win.hwnd, phys_w, phys_h)
                    };
                    // SAFETY: `win.hwnd` is live.
                    unsafe {
                        let _ = SetWindowPos(
                            win.hwnd,
                            null_mut(),
                            0,
                            0,
                            win_w,
                            win_h,
                            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    win.raster.reset();
                    win.needs_present = true;
                    host.repaint_due = true;
                    host.next_repaint_delay = Duration::ZERO;
                }
            }
            ViewportCommand::OuterPosition(pos) => {
                if let Some(win) = host.window_mut_by_id(id) {
                    let px = (pos.x * win.native_ppp).round() as i32;
                    let py = (pos.y * win.native_ppp).round() as i32;
                    // SAFETY: `win.hwnd` is live.
                    unsafe {
                        let _ = SetWindowPos(
                            win.hwnd,
                            null_mut(),
                            px,
                            py,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
            }
            ViewportCommand::StartDrag => {
                if let Some(win) = host.window_mut_by_id(id) {
                    // SAFETY: Releases capture and initiates standard Win32 caption drag.
                    unsafe {
                        let _ = ReleaseCapture();
                        let _ = SendMessageW(win.hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                    }
                }
            }
            ViewportCommand::Focus => {
                if let Some(win) = host.window_mut_by_id(id) {
                    // SAFETY: `win.hwnd` is live.
                    unsafe {
                        let _ = SetForegroundWindow(win.hwnd);
                    }
                }
            }
            ViewportCommand::Minimized(true) => {
                if let Some(win) = host.window_mut_by_id(id) {
                    // SAFETY: `win.hwnd` is live.
                    unsafe {
                        let _ = ShowWindow(win.hwnd, SW_MINIMIZE);
                    }
                }
            }
            ViewportCommand::WindowLevel(level) => {
                if let Some(win) = host.window_mut_by_id(id) {
                    let insert_after = match level {
                        WindowLevel::AlwaysOnTop => HWND_TOPMOST,
                        WindowLevel::Normal => HWND_NOTOPMOST,
                        WindowLevel::AlwaysOnBottom => HWND_BOTTOM,
                    };
                    // SAFETY: `win.hwnd` is live.
                    unsafe {
                        let _ = SetWindowPos(
                            win.hwnd,
                            insert_after,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
            ViewportCommand::Title(t) => {
                if let Some(win) = host.window_mut_by_id(id) {
                    win.title = t.clone();
                    let wide = wide_null(&t);
                    // SAFETY: `wide` is NUL-terminated UTF-16 and `win.hwnd` is live.
                    unsafe {
                        let _ = SetWindowTextW(win.hwnd, wide.as_ptr());
                    }
                }
            }
            _ => {}
        }
    }
}

fn adjusted_window_size(hwnd: HWND, client_w: i32, client_h: i32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    // SAFETY: computes outer window bounds matching current window styles.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let _ = AdjustWindowRectEx(&mut rc, style, 0, ex_style);
    }
    ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
}

fn create_secondary_window(
    id: ViewportId,
    builder: &ViewportBuilder,
    root_ppp: f32,
) -> Result<WindowState, String> {
    let title = builder.title.clone().unwrap_or_else(|| "Settings".to_owned());
    let inner = builder.inner_size.unwrap_or(Vec2::new(500.0, 620.0));
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
    let ex_style = if builder.taskbar.unwrap_or(true) {
        WS_EX_APPWINDOW
    } else {
        WS_EX_TOOLWINDOW
    };
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: (inner.x * root_ppp).round().max(1.0) as i32,
        bottom: (inner.y * root_ppp).round().max(1.0) as i32,
    };
    // SAFETY: creates a decorated Win32 window on the UI thread.
    let (hwnd, fb_w, fb_h, ppp) = unsafe {
        let _ = AdjustWindowRectEx(&mut rc, style, 0, ex_style);
        let win_w = (rc.right - rc.left).max(1);
        let win_h = (rc.bottom - rc.top).max(1);
        let (x, y) = if let Some(pos) = builder.position {
            ((pos.x * root_ppp).round() as i32, (pos.y * root_ppp).round() as i32)
        } else {
            (120, 120)
        };
        let cls = wide_null(CHILD_CLASS_NAME);
        let ttl = wide_null(&title);
        let hinst = GetModuleHandleW(null());
        let hwnd = CreateWindowExW(
            ex_style,
            cls.as_ptr(),
            ttl.as_ptr(),
            style,
            x,
            y,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed for secondary sw2d window".to_owned());
        }
        let ppp = window_dpi(hwnd) as f32 / 96.0;
        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        ShowWindow(hwnd, SW_SHOW);
        (
            hwnd,
            (cr.right - cr.left).max(1) as usize,
            (cr.bottom - cr.top).max(1) as usize,
            ppp,
        )
    };
    let dib = match DibSurface::new(fb_w, fb_h) {
        Ok(d) => d,
        Err(err) => {
            // SAFETY: `hwnd` was created above and must be destroyed on error to avoid leaking.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(err);
        }
    };
    Ok(WindowState {
        id,
        hwnd,
        is_layered: false,
        dib,
        raster: ViewportRasterCache::default(),
        native_ppp: ppp,
        zoom_factor: 1.0,
        cursor_icon: CursorIcon::Default,
        tracking_mouse: false,
        high_surrogate: None,
        events: Vec::new(),
        viewport_events: Vec::new(),
        focused: true,
        visible: true,
        needs_present: true,
        title,
    })
}

unsafe extern "system" fn sw2d_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_REPAINT => {
            // Only wakes `GetMessageW`; `NEXT_REPAINT_DELAY_MS` in the main loop decides
            // whether to repaint immediately or arm `SetTimer`.
            return 0;
        }
        WM_TIMER if wparam == SW2D_REPAINT_TIMER_ID => {
            // SAFETY: `hwnd` is live while handling `WM_TIMER`.
            unsafe {
                let _ = KillTimer(hwnd, SW2D_REPAINT_TIMER_ID);
            }
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                {
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let handled = HOST.with(|cell| {
                if let Ok(guard) = cell.try_borrow()
                    && let Some(host) = guard.as_ref()
                    && let Some(&id) = host.hwnd_to_id.get(&(hwnd as isize))
                {
                    let win = if id == ViewportId::ROOT {
                        &host.root
                    } else if let Some(sec) = host.secondaries.get(&id) {
                        sec
                    } else {
                        return false;
                    };
                    if win.is_layered {
                        // SAFETY: Validate without overwriting layered DIB contents.
                        unsafe {
                            let mut ps: PAINTSTRUCT = std::mem::zeroed();
                            let _ = BeginPaint(hwnd, &mut ps);
                            let _ = EndPaint(hwnd, &ps);
                        }
                    } else {
                        win.dib.paint_wm_paint(hwnd);
                    }
                    return true;
                }
                false
            });
            if handled {
                return 0;
            }
        }
        WM_CLOSE => {
            let handled = HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    win.viewport_events.push(ViewportEvent::Close);
                    host.repaint_due = true;
                    return true;
                }
                false
            });
            if handled {
                return 0;
            }
        }
        WM_DESTROY => {
            if hwnd as isize == ROOT_HWND_ATOMIC.load(Ordering::SeqCst) {
                unsafe { PostQuitMessage(0) };
            }
            return 0;
        }
        WM_SETCURSOR if (lparam & 0xFFFF) as u16 as u32 == HTCLIENT => {
            let cursor = HOST.with(|cell| {
                cell.try_borrow().ok().and_then(|g| {
                    let host = g.as_ref()?;
                    let id = *host.hwnd_to_id.get(&(hwnd as isize))?;
                    let win = if id == ViewportId::ROOT {
                        &host.root
                    } else {
                        host.secondaries.get(&id)?
                    };
                    Some(win.cursor_icon)
                })
            });
            if let Some(icon) = cursor {
                // SAFETY: loads standard system cursor handle.
                unsafe {
                    let hcur = LoadCursorW(null_mut(), cursor_resource(icon));
                    if !hcur.is_null() {
                        let _ = SetCursor(hcur);
                    }
                }
                return 1;
            }
        }
        WM_DPICHANGED => {
            let dpi = (wparam & 0xFFFF) as u32;
            let new_ppp = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            if lparam != 0 {
                // SAFETY: Win32 provides a valid suggested RECT pointer in `lparam`.
                unsafe {
                    let r = *(lparam as *const RECT);
                    let _ = SetWindowPos(
                        hwnd,
                        null_mut(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    win.native_ppp = new_ppp;
                    win.raster.reset();
                    win.needs_present = true;
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        WM_SIZE | WM_MOVE => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                {
                    host.repaint_due = true;
                }
            });
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let focused = msg == WM_SETFOCUS;
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    win.focused = focused;
                    if focused {
                        win.events.push(Event::ModifiersChanged(current_modifiers()));
                    }
                    win.events.push(Event::WindowFocused(focused));
                    host.repaint_due = true;
                }
            });
        }
        WM_MOUSEMOVE => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    if !win.tracking_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        // SAFETY: `tme` is initialized with exact size and live `hwnd`.
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        win.tracking_mouse = true;
                    }
                    let pos = lparam_pos(lparam, win.effective_ppp());
                    win.events.push(Event::PointerMoved(pos));
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        WM_MOUSELEAVE_MSG => {
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    win.tracking_mouse = false;
                    win.events.push(Event::PointerGone);
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
        | WM_MBUTTONUP => {
            let (button, pressed) = match msg {
                WM_LBUTTONDOWN => (PointerButton::Primary, true),
                WM_LBUTTONUP => (PointerButton::Primary, false),
                WM_RBUTTONDOWN => (PointerButton::Secondary, true),
                WM_RBUTTONUP => (PointerButton::Secondary, false),
                WM_MBUTTONDOWN => (PointerButton::Middle, true),
                _ => (PointerButton::Middle, false),
            };
            // SAFETY: pairs mouse capture on button press/release within this window.
            unsafe {
                if pressed {
                    let _ = SetCapture(hwnd);
                } else {
                    let _ = ReleaseCapture();
                }
            }
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    let pos = lparam_pos(lparam, win.effective_ppp());
                    win.events.push(Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: current_modifiers(),
                    });
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta_raw = ((wparam >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
            let delta = if msg == WM_MOUSEWHEEL {
                Vec2::new(0.0, delta_raw)
            } else {
                Vec2::new(-delta_raw, 0.0)
            };
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    win.events.push(Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta,
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Wheel,
                        modifiers: current_modifiers(),
                    });
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
            let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let repeat = pressed && (lparam & (1 << 30)) != 0;
            let vk = (wparam & 0xFFFF) as u16;
            let mods = current_modifiers();
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    win.events.push(Event::ModifiersChanged(mods));
                    if pressed && mods.ctrl && !mods.alt {
                        match vk {
                            0x43 => win.events.push(Event::Copy),
                            0x58 => win.events.push(Event::Cut),
                            0x56 => {
                                if let Some(text) = read_clipboard_text() {
                                    win.events.push(Event::Paste(text));
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(key) = map_vk_to_key(vk) {
                        win.events.push(Event::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat,
                            modifiers: mods,
                        });
                    }
                    host.repaint_due = true;
                }
            });
            if msg == WM_KEYDOWN || msg == WM_KEYUP {
                return 0;
            }
        }
        WM_CHAR => {
            let unit = (wparam & 0xFFFF) as u16;
            HOST.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut()
                    && let Some(host) = guard.as_mut()
                    && let Some(win) = host.window_mut_by_hwnd(hwnd)
                {
                    if (0xD800..=0xDBFF).contains(&unit) {
                        win.high_surrogate = Some(unit);
                    } else if (0xDC00..=0xDFFF).contains(&unit) {
                        if let Some(high) = win.high_surrogate.take()
                            && let Some(ch) =
                                char::decode_utf16([high, unit]).next().and_then(Result::ok)
                        {
                            win.events.push(Event::Text(ch.to_string()));
                        }
                    } else {
                        win.high_surrogate = None;
                        if unit >= 0x20
                            && unit != 0x7F
                            && let Some(ch) = char::from_u32(u32::from(unit))
                        {
                            win.events.push(Event::Text(ch.to_string()));
                        }
                    }
                    host.repaint_due = true;
                }
            });
            return 0;
        }
        _ => {}
    }
    // SAFETY: forward unhandled messages to the default Win32 window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn register_window_classes() {
    // SAFETY: Registers window classes once per process on the UI thread.
    unsafe {
        let hinst = GetModuleHandleW(null());
        let root_cls = wide_null(ROOT_CLASS_NAME);
        let root_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(sw2d_wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: root_cls.as_ptr(),
            ..Default::default()
        };
        RegisterClassExW(&root_wc);

        let child_cls = wide_null(CHILD_CLASS_NAME);
        let child_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(sw2d_wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: child_cls.as_ptr(),
            ..Default::default()
        };
        RegisterClassExW(&child_wc);
    }
}

fn create_root_window(launch: &Sw2dLaunchConfig) -> Result<WindowState, String> {
    let cls = wide_null(ROOT_CLASS_NAME);
    let ttl = wide_null(&launch.title);
    let ex_style = WS_EX_LAYERED
        | if launch.show_in_taskbar {
            WS_EX_APPWINDOW
        } else {
            WS_EX_TOOLWINDOW
        };
    let style = WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
    let (approx_x, approx_y) = launch.initial_pos.map_or((80, 80), |[px, py]| (px, py));
    // SAFETY: creates the frameless layered Win32 root window.
    let (hwnd, fb_w, fb_h, ppp) = unsafe {
        let hinst = GetModuleHandleW(null());
        let hwnd = CreateWindowExW(
            ex_style,
            cls.as_ptr(),
            ttl.as_ptr(),
            style,
            approx_x,
            approx_y,
            launch.initial_inner_size[0].round().max(1.0) as i32,
            launch.initial_inner_size[1].round().max(1.0) as i32,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed for sw2d root window".to_owned());
        }
        let ppp = window_dpi(hwnd) as f32 / 96.0;
        let (phys_x, phys_y) = launch.initial_pos.map_or((80, 80), |[px, py]| {
            (
                (px as f32 * ppp).round() as i32,
                (py as f32 * ppp).round() as i32,
            )
        });
        let fb_w = (launch.initial_inner_size[0] * ppp).round().max(1.0) as usize;
        let fb_h = (launch.initial_inner_size[1] * ppp).round().max(1.0) as usize;
        let _ = SetWindowPos(
            hwnd,
            null_mut(),
            phys_x,
            phys_y,
            fb_w as i32,
            fb_h as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if !launch.start_minimized {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let visible = IsWindowVisible(hwnd) != 0;
        let _ = visible;
        (hwnd, fb_w, fb_h, ppp)
    };
    let dib = match DibSurface::new(fb_w, fb_h) {
        Ok(d) => d,
        Err(err) => {
            // SAFETY: `hwnd` was created above and must be destroyed on error to avoid leaking.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(err);
        }
    };
    Ok(WindowState {
        id: ViewportId::ROOT,
        hwnd,
        is_layered: true,
        dib,
        raster: ViewportRasterCache::default(),
        native_ppp: ppp,
        zoom_factor: 1.0,
        cursor_icon: CursorIcon::Default,
        tracking_mouse: false,
        high_surrogate: None,
        events: Vec::new(),
        viewport_events: Vec::new(),
        focused: false,
        visible: !launch.start_minimized,
        needs_present: true,
        title: launch.title.clone(),
    })
}

fn drain_pending_messages(msg: &mut MSG) -> bool {
    // SAFETY: drains queued Win32 messages on the UI thread without blocking.
    unsafe {
        while PeekMessageW(msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_QUIT {
                HOST.with(|cell| {
                    if let Some(host) = cell.borrow_mut().as_mut() {
                        host.should_quit = true;
                    }
                });
                return true;
            }
            TranslateMessage(msg);
            DispatchMessageW(msg);
        }
    }
    false
}

/// Initializes the layered Win32 root window and DIB FIRST, then constructs and runs
/// `SteamPulseApp` on a zero-busy-wait `GetMessageW` event loop.
///
/// Returns `Err` before invoking `make_app` if window/DIB initialization fails so callers
/// can fall back cleanly to Glow without spawning duplicate workers or tray icons.
pub fn run<F>(launch: Sw2dLaunchConfig, make_app: F) -> Result<(), String>
where
    F: FnOnce(&egui::Context) -> SteamPulseApp,
{
    ensure_per_monitor_dpi_aware();
    register_window_classes();
    let root = create_root_window(&launch)?;
    let root_hwnd = root.hwnd;
    ROOT_HWND_ATOMIC.store(root_hwnd as isize, Ordering::SeqCst);

    let mut hwnd_to_id = HashMap::new();
    hwnd_to_id.insert(root_hwnd as isize, ViewportId::ROOT);
    HOST.with(|cell| {
        *cell.borrow_mut() = Some(HostState {
            started_at: Instant::now(),
            store: SwTextureStore::default(),
            pending_frees: Vec::new(),
            root,
            secondaries: HashMap::new(),
            hwnd_to_id,
            touched_secondaries: HashSet::new(),
            repaint_due: true,
            should_quit: false,
            next_repaint_delay: Duration::MAX,
        });
    });

    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    ctx.set_request_repaint_callback(|info| {
        let delay_ms = info.delay.as_millis().min(u128::from(u32::MAX)) as u64;
        NEXT_REPAINT_DELAY_MS.fetch_min(delay_ms, Ordering::SeqCst);
        if IN_FRAME.load(Ordering::SeqCst) {
            return;
        }
        let hwnd = ROOT_HWND_ATOMIC.load(Ordering::SeqCst) as HWND;
        if !hwnd.is_null() {
            // SAFETY: Thread-safe Win32 message post to wake `GetMessageW`.
            unsafe {
                let _ = PostMessageW(hwnd, WM_APP_REPAINT, 0, 0);
            }
        }
    });

    egui::Context::set_immediate_viewport_renderer(|egui_ctx, imm| {
        let id = imm.ids.this;
        let (raw_input, effective_ppp) = HOST.with(|cell| {
            let mut guard = cell.borrow_mut();
            let host = guard.as_mut().expect("sw2d HOST initialized");
            host.touched_secondaries.insert(id);
            if !host.secondaries.contains_key(&id) {
                match create_secondary_window(id, &imm.builder, host.root.native_ppp) {
                    Ok(win) => {
                        host.hwnd_to_id.insert(win.hwnd as isize, id);
                        host.secondaries.insert(id, win);
                    }
                    Err(err) => {
                        warn!("Failed to create secondary sw2d window: {err}");
                        return (None, 1.0);
                    }
                }
            }
            let infos = host.collect_viewport_infos();
            let time_s = host.started_at.elapsed().as_secs_f64();
            let win = host.secondaries.get_mut(&id).expect("secondary inserted");
            let eff = win.effective_ppp();
            let raw = win.take_raw_input(time_s, infos);
            (Some(raw), eff)
        });
        let Some(raw) = raw_input else {
            return;
        };
        let mut cb = imm.viewport_ui_cb;
        let mut out = egui_ctx.run_ui(raw, |ui| {
            cb(ui);
        });
        handle_output_commands(&out.platform_output);
        let clipped = egui_ctx.tessellate(out.shapes, out.pixels_per_point);

        HOST.with(|cell| {
            let mut guard = cell.borrow_mut();
            let host = guard.as_mut().expect("sw2d HOST initialized");
            host.store.apply_set(&out.textures_delta);
            if let Some(win) = host.secondaries.get_mut(&id) {
                win.cursor_icon = out.platform_output.cursor_icon;
                win.zoom_factor = egui_ctx.zoom_factor();
                let _ = effective_ppp;
                win.render_and_present(&host.store, &clipped);
            }
            // Defer secondary frees until after the root viewport finishes rasterizing this frame.
            host.pending_frees
                .extend(out.textures_delta.free.iter().copied());
            out.textures_delta.clear();
            for (vp_id, vp_out) in out.viewport_output {
                host.next_repaint_delay = host.next_repaint_delay.min(vp_out.repaint_delay);
                apply_viewport_commands(host, vp_id, vp_out.commands);
            }
        });
    });

    // Build `SteamPulseApp` only AFTER native layered window + DIB succeeded.
    let mut app = make_app(&ctx);
    let root_handle = Win32Handle(root_hwnd);

    let mut msg = MSG::default();
    let mut consecutive_immediate: u8 = 0;
    loop {
        let should_run_frame = HOST.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|h| h.repaint_due && !h.should_quit)
        });
        if should_run_frame {
            let (raw, zoom) = HOST.with(|cell| {
                let mut guard = cell.borrow_mut();
                let host = guard.as_mut().expect("sw2d HOST initialized");
                host.repaint_due = false;
                host.touched_secondaries.clear();
                host.next_repaint_delay = Duration::MAX;
                host.root.zoom_factor = ctx.zoom_factor();
                let infos = host.collect_viewport_infos();
                let time_s = host.started_at.elapsed().as_secs_f64();
                (host.root.take_raw_input(time_s, infos), host.root.zoom_factor)
            });
            let _ = zoom;
            let close_requested = raw.viewport().close_requested();

            IN_FRAME.store(true, Ordering::SeqCst);
            let mut out = ctx.run_ui(raw, |ui| {
                let ui_ctx = ui.ctx().clone();
                app.step_logic(&ui_ctx, &root_handle);
                app.step_ui(ui, &root_handle);
            });
            handle_output_commands(&out.platform_output);
            let clipped = ctx.tessellate(out.shapes, out.pixels_per_point);

            let (should_quit, delay, repaint_now) = HOST.with(|cell| {
                let mut guard = cell.borrow_mut();
                let host = guard.as_mut().expect("sw2d HOST initialized");
                host.store.apply_set(&out.textures_delta);
                host.root.cursor_icon = out.platform_output.cursor_icon;
                host.root.zoom_factor = ctx.zoom_factor();
                host.root.render_and_present(&host.store, &clipped);
                host.store.apply_free(&out.textures_delta);
                for id in host.pending_frees.drain(..) {
                    host.store.free_id(id);
                }
                out.textures_delta.clear();
                let mut root_cancel_close = false;
                for (vp_id, vp_out) in out.viewport_output {
                    if vp_id == ViewportId::ROOT
                        && vp_out.commands.contains(&ViewportCommand::CancelClose)
                    {
                        root_cancel_close = true;
                    }
                    host.next_repaint_delay = host.next_repaint_delay.min(vp_out.repaint_delay);
                    apply_viewport_commands(host, vp_id, vp_out.commands);
                }
                if close_requested && !root_cancel_close {
                    host.should_quit = true;
                }
                host.prune_untouched_secondaries();
                if app.wants_quit() {
                    host.should_quit = true;
                }
                (host.should_quit, host.next_repaint_delay, host.repaint_due)
            });
            IN_FRAME.store(false, Ordering::SeqCst);

            if should_quit {
                break;
            }
            let callback_ms = NEXT_REPAINT_DELAY_MS.swap(u64::MAX, Ordering::SeqCst);
            let effective_delay = if callback_ms != u64::MAX {
                delay.min(Duration::from_millis(callback_ms))
            } else {
                delay
            };
            if effective_delay.is_zero() || repaint_now {
                if drain_pending_messages(&mut msg) {
                    break;
                }
                if consecutive_immediate < 1 {
                    consecutive_immediate += 1;
                    HOST.with(|cell| {
                        if let Some(host) = cell.borrow_mut().as_mut() {
                            host.repaint_due = true;
                        }
                    });
                    continue;
                }
                HOST.with(|cell| {
                    if let Some(host) = cell.borrow_mut().as_mut() {
                        host.repaint_due = false;
                    }
                });
                // SAFETY: pace sustained animation at ~60 Hz so CPU stays bounded.
                unsafe {
                    let _ = SetTimer(root_hwnd, SW2D_REPAINT_TIMER_ID, 16, None);
                }
            } else if effective_delay == Duration::MAX {
                // SAFETY: no repaint scheduled; disarm timer and wait purely in `GetMessageW`.
                unsafe {
                    let _ = KillTimer(root_hwnd, SW2D_REPAINT_TIMER_ID);
                }
            } else {
                let ms = effective_delay.as_millis().clamp(1, 60_000) as u32;
                // SAFETY: arms a single wakeup timer for the next requested repaint.
                unsafe {
                    let _ = SetTimer(root_hwnd, SW2D_REPAINT_TIMER_ID, ms, None);
                }
            }
        }

        // SAFETY: zero-busy-wait Win32 message wait.
        let got = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if got <= 0 {
            break;
        }
        consecutive_immediate = 0;
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if drain_pending_messages(&mut msg) {
            break;
        }
        let callback_ms = NEXT_REPAINT_DELAY_MS.swap(u64::MAX, Ordering::SeqCst);
        if callback_ms != u64::MAX {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    if callback_ms == 0 {
                        host.repaint_due = true;
                    } else {
                        let ms = callback_ms.clamp(1, 60_000) as u32;
                        unsafe {
                            let _ = SetTimer(root_hwnd, SW2D_REPAINT_TIMER_ID, ms, None);
                        }
                    }
                }
            });
        }
        let quit_now = HOST.with(|cell| cell.borrow().as_ref().is_none_or(|h| h.should_quit));
        if quit_now {
            break;
        }
    }

    ROOT_HWND_ATOMIC.store(0, Ordering::SeqCst);
    IN_FRAME.store(false, Ordering::SeqCst);
    // Destroy all secondary windows and root window cleanly before dropping thread-local state.
    let hwnds: Vec<HWND> = HOST.with(|cell| {
        if let Some(host) = cell.borrow_mut().take() {
            let mut list: Vec<HWND> = host.secondaries.values().map(|w| w.hwnd).collect();
            list.push(host.root.hwnd);
            list
        } else {
            Vec::new()
        }
    });
    for h in hwnds {
        // SAFETY: window handles owned solely by this host.
        unsafe {
            let _ = KillTimer(h, SW2D_REPAINT_TIMER_ID);
            let _ = DestroyWindow(h);
        }
    }
    Ok(())
}
