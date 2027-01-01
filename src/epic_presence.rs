//! Read Epic Friends via Windows accessibility. Only explicit connection requests may start Epic.
//! No session tokens, network requests, history or disk cache.
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub name: String,
    pub status: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Snapshot {
    #[default]
    Looking,
    Unavailable,
    Visible {
        online: Vec<Contact>,
        offline: usize,
    },
}

impl Contact {
    pub fn playing(&self) -> bool {
        let status = self.status.trim().to_lowercase();
        !matches!(
            status.as_str(),
            "online"
                | "у мережі"
                | "в мережі"
                | "away"
                | "відійшов"
                | "відійшла"
                | "available"
                | "in launcher"
                | "in epic games launcher"
                | "epic games launcher"
                | "do not disturb"
                | "dnd"
                | "busy"
                | "invisible"
                | "appear offline"
                | "idle"
                | "snooze"
                | "доступний"
                | "доступна"
                | "не турбувати"
                | "зайнятий"
                | "зайнята"
                | "невидимий"
                | "невидима"
                | "у лаунчері"
                | "в лаунчері"
                | "dostępny"
                | "zaraz wracam"
                | "nie przeszkadzać"
                | "abwesend"
                | "beschäftigt"
                | "nicht stören"
                | "absent"
                | "ne pas déranger"
                | "ausente"
                | "no molestar"
                | "ocupado"
        )
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn classify(name: &str, label: &str) -> Option<Contact> {
    let name = name.trim();
    let status = label.strip_prefix(name)?.strip_prefix(' ')?.trim();
    if name.is_empty()
        || name.chars().count() > 80
        || status.is_empty()
        || status.chars().count() > 180
        || label.chars().any(char::is_control)
    {
        return None;
    }
    Some(Contact {
        name: name.into(),
        status: status.into(),
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn summarize(rows: Vec<Contact>) -> Snapshot {
    let mut online = Vec::new();
    let mut offline = 0;
    for friend in rows {
        let status = friend.status.trim().to_lowercase();
        if [
            "offline",
            "disconnected",
            "не в мережі",
            "поза мережею",
            "офлайн",
            "last online",
            "last seen",
            "був у мережі",
            "була в мережі",
            "niedostępny",
            "hors ligne",
            "desconectado",
            "sin conexión",
            "не в сети",
        ]
        .iter()
        .any(|s| status.starts_with(s))
        {
            offline += 1;
        } else {
            online.push(friend);
        }
    }
    online.sort_by_key(|f| !f.playing());
    Snapshot::Visible { online, offline }
}

#[cfg(windows)]
mod native {
    use super::*;
    use windows::Win32::{Foundation::HWND, System::Com::*, UI::Accessibility::*};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND as RawWindow},
        System::Threading::*,
        UI::WindowsAndMessaging::*,
    };

    unsafe extern "system" fn collect(hwnd: RawWindow, target: isize) -> i32 {
        // SAFETY: EnumWindows calls synchronously with the pointer to our live vector.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return 1;
            }
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
            CloseHandle(process);
            if ok != 0
                && String::from_utf16_lossy(&path[..len as usize])
                    .rsplit('\\')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case("EpicGamesLauncher.exe"))
            {
                (*(target as *mut Vec<HWND>)).push(HWND(hwnd));
            }
        }
        1
    }

    const FRIENDS_HEADERS: [&str; 9] = [
        "Друзі",
        "Znajomi",
        "Freunde",
        "Amis",
        "Amigos",
        "Amici",
        "フレンド",
        "친구",
        "好友",
    ];

    unsafe fn or_name_condition(
        ui: &IUIAutomation,
        first: &str,
        rest: &[&str],
    ) -> windows::core::Result<IUIAutomationCondition> {
        // SAFETY: caller keeps COM/UIA initialized on this MTA thread.
        let mut cond = unsafe { ui.CreatePropertyCondition(UIA_NamePropertyId, &first.into())? };
        for name in rest {
            let next = unsafe { ui.CreatePropertyCondition(UIA_NamePropertyId, &(*name).into())? };
            cond = unsafe { ui.CreateOrCondition(&cond, &next)? };
        }
        Ok(cond)
    }

    fn friends(ui: &IUIAutomation, window: HWND) -> windows::core::Result<Option<Snapshot>> {
        // SAFETY: all UIA calls and COM references stay on the calling MTA thread.
        unsafe {
            let root = ui.ElementFromHandle(window)?;
            let kind = ui.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &UIA_ListItemControlTypeId.0.into(),
            )?;
            let title = or_name_condition(ui, "Friends", &FRIENDS_HEADERS)?;
            let header = root.FindFirst(
                TreeScope_Descendants,
                &ui.CreateAndCondition(&kind, &title)?,
            )?;
            let walker = ui.ControlViewWalker()?;
            let group = ui.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &UIA_GroupControlTypeId.0.into(),
            )?;
            let mut row = header;
            let mut rows = Vec::new();
            for _ in 0..256 {
                let Ok(next) = walker.GetNextSiblingElement(&row) else {
                    break;
                };
                row = next;
                if row.CurrentControlType()? != UIA_ListItemControlTypeId {
                    break;
                }
                let Ok(button) = walker.GetFirstChildElement(&row) else {
                    continue;
                };
                if button.CurrentControlType()? != UIA_ButtonControlTypeId {
                    break;
                }
                let label = button.CurrentName()?.to_string();
                let fields = button.FindAll(TreeScope_Descendants, &group)?;
                for i in 0..fields.Length()? {
                    let value = fields.GetElement(i)?.CurrentName()?.to_string();
                    if let Some(friend) = classify(&value, &label) {
                        rows.push(friend);
                        break;
                    }
                }
            }
            if rows.is_empty() {
                return Ok(None);
            }
            Ok(Some(summarize(rows)))
        }
    }

    pub struct Session {
        ui: std::mem::ManuallyDrop<IUIAutomation>,
        cached_window: Option<HWND>,
    }

    impl Session {
        pub fn new() -> Option<Self> {
            // SAFETY: COM is initialized on the owning thread and uninitialized only in Drop
            // after ManuallyDrop<IUIAutomation> has been released.
            unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return None;
                }
                let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(
                    &CUIAutomation,
                    None,
                    CLSCTX_INPROC_SERVER,
                ) else {
                    CoUninitialize();
                    return None;
                };
                Some(Self {
                    ui: std::mem::ManuallyDrop::new(ui),
                    cached_window: None,
                })
            }
        }

        pub fn read(&mut self) -> Snapshot {
            // SAFETY: UIA and COM remain alive for the duration of self.
            unsafe {
                if let Some(w) = self.cached_window {
                    if IsWindow(w.0) != 0 && IsWindowVisible(w.0) != 0 {
                        if let Ok(Some(snap)) = friends(&self.ui, w) {
                            return snap;
                        }
                    } else {
                        self.cached_window = None;
                    }
                }
                for w in windows() {
                    if let Ok(Some(snap)) = friends(&self.ui, w) {
                        self.cached_window = Some(w);
                        return snap;
                    }
                }
                self.cached_window = None;
                Snapshot::Unavailable
            }
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: drop all COM interface pointers strictly before CoUninitialize.
            unsafe {
                std::mem::ManuallyDrop::drop(&mut self.ui);
                CoUninitialize();
            }
        }
    }

    fn launcher_path() -> Option<std::path::PathBuf> {
        [
            ("LOCALAPPDATA", r"Epic Games\Launcher\EpicGamesLauncher.exe"),
            (
                "ProgramFiles(x86)",
                r"Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
            ),
            (
                "ProgramFiles",
                r"Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
            ),
        ]
        .into_iter()
        .filter_map(|(key, path)| {
            std::env::var_os(key).map(|dir| std::path::PathBuf::from(dir).join(path))
        })
        .find(|p| p.is_absolute() && p.is_file())
    }

    fn windows() -> Vec<HWND> {
        let mut found = Vec::<HWND>::new();
        // SAFETY: synchronous enumeration, collect filters by executable.
        unsafe {
            EnumWindows(Some(collect), (&mut found as *mut Vec<HWND>) as isize);
        }
        found
    }

    fn main_window(ui: &IUIAutomation) -> Option<HWND> {
        windows().into_iter().find(|&w| {
            // SAFETY: UIA is initialized on this thread. Ignore windows that disappear.
            unsafe {
                ui.ElementFromHandle(w)
                    .and_then(|r| r.CurrentName())
                    .is_ok_and(|n| n == "Epic Games Launcher")
            }
        })
    }

    fn connect_inner(ui: &IUIAutomation, manual: bool, alive: &impl Fn() -> bool) {
        // SAFETY: all UIA calls run on the monitor MTA. Never simulate keystrokes
        // or click screen positions. Only target Epic's Social button and Friends tab.
        unsafe {
            let before = main_window(ui);
            let restore_minimized = before.is_none_or(|w| IsIconic(w.0) != 0);
            if !alive() {
                return;
            }
            if restore_minimized {
                let Some(path) = launcher_path() else { return };
                if std::process::Command::new(path).spawn().is_err() {
                    return;
                }
            }
            let mut invoked = false;
            let mut selected = false;
            let mut owned = None;
            for attempt in 0..48 {
                if !alive() {
                    break;
                }
                let Some(w) = main_window(ui) else {
                    std::thread::sleep(Duration::from_millis(350));
                    continue;
                };
                if restore_minimized && attempt < 4 && IsIconic(w.0) != 0 {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                let Ok(root) = ui.ElementFromHandle(w) else {
                    break;
                };
                if friends(ui, w).ok().flatten().is_some() {
                    if restore_minimized {
                        owned = Some(w);
                    }
                    break;
                }
                let Ok(tab_id) =
                    ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &"nav-friends".into())
                else {
                    break;
                };
                if let Ok(tab) = root.FindFirst(TreeScope_Descendants, &tab_id) {
                    if restore_minimized {
                        owned = Some(w);
                    }
                    if !selected
                        && (manual || restore_minimized)
                        && let Ok(pattern) = tab
                            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                                UIA_SelectionItemPatternId,
                            )
                        && pattern.CurrentIsSelected().is_ok_and(|v| !v.as_bool())
                    {
                        selected = true;
                        let _ = pattern.Select();
                    } else {
                        // A selected tab may still be loading. Let the normal monitor poll it.
                        break;
                    }
                } else if !invoked
                    && let Ok(buttons) = ui.CreatePropertyCondition(
                        UIA_ControlTypePropertyId,
                        &UIA_ButtonControlTypeId.0.into(),
                    )
                    && let Ok(list) = root.FindAll(TreeScope_Descendants, &buttons)
                {
                    for i in 0..list.Length().unwrap_or(0) {
                        let Ok(button) = list.GetElement(i) else {
                            continue;
                        };
                        if button.CurrentName().is_ok_and(|n| {
                            matches!(
                                n.to_string().as_str(),
                                "Соціальна панель"
                                    | "Social Panel"
                                    | "Social panel"
                                    | "Social"
                                    | "Open Social Panel"
                                    | "Panel społecznościowy"
                                    | "Soziales Panel"
                                    | "Panneau social"
                                    | "Panel social"
                            )
                        }) && let Ok(pattern) = button
                            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                        {
                            if restore_minimized {
                                owned = Some(w);
                            }
                            invoked = true;
                            let _ = pattern.Invoke();
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(350));
            }
            if let Some(w) = owned
                && main_window(ui) == Some(w)
                && IsIconic(w.0) == 0
            {
                ShowWindowAsync(w.0, SW_SHOWMINNOACTIVE);
            }
        }
    }

    impl Session {
        pub fn connect(&self, manual: bool, alive: impl Fn() -> bool) {
            connect_inner(&self.ui, manual, &alive);
        }
    }

    pub fn read() -> Snapshot {
        Session::new()
            .map(|mut session| session.read())
            .unwrap_or(Snapshot::Unavailable)
    }
}

pub fn read() -> Snapshot {
    #[cfg(windows)]
    {
        native::read()
    }
    #[cfg(not(windows))]
    {
        Snapshot::Unavailable
    }
}

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const FRESHNESS_WINDOW: Duration = Duration::from_secs(12);

#[derive(Default)]
pub struct Monitor {
    auto_attempted: bool,
    manual: bool,
    data: Option<Arc<Mutex<(Instant, Snapshot)>>>,
    connect_lock: Arc<Mutex<()>>,
    stop_signal: Option<Arc<(Mutex<bool>, std::sync::Condvar)>>,
}

impl Monitor {
    fn stop_active(&mut self) {
        self.data = None;
        if let Some(signal) = self.stop_signal.take() {
            if let Ok(mut stopped) = signal.0.lock() {
                *stopped = true;
            }
            signal.1.notify_all();
        }
    }

    pub fn stop(&mut self) {
        self.stop_active();
        self.manual = false;
    }

    pub fn reconnect(&mut self) {
        self.manual = true;
        self.stop_active();
    }

    pub fn update(&mut self, ctx: &egui::Context, enabled: bool, automatic: bool) -> Snapshot {
        if !automatic {
            self.auto_attempted = false;
        }
        if !enabled {
            self.stop_active();
            self.manual = false;
            return Snapshot::Looking;
        }
        let manual = std::mem::take(&mut self.manual);
        let connect = manual || (automatic && !self.auto_attempted);
        if connect {
            self.auto_attempted = automatic;
            self.stop_active();
        }
        let connect_lock = Arc::clone(&self.connect_lock);
        let data = self.data.get_or_insert_with(|| {
            let shared = Arc::new(Mutex::new((Instant::now(), Snapshot::Looking)));
            let weak = Arc::downgrade(&shared);
            let stop = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
            let stop_thread = Arc::clone(&stop);
            self.stop_signal = Some(stop);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                #[cfg(windows)]
                let mut session = native::Session::new();
                #[cfg(windows)]
                if connect {
                    let _guard = connect_lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let stopped = stop_thread.0.lock().is_ok_and(|s| *s);
                    let already_visible = session
                        .as_mut()
                        .is_some_and(|s| matches!(s.read(), Snapshot::Visible { .. }));
                    if !stopped && weak.strong_count() > 0 && !already_visible
                        && let Some(s) = session.as_ref()
                    {
                        s.connect(manual, || {
                            weak.strong_count() > 0 && !stop_thread.0.lock().is_ok_and(|s| *s)
                        });
                    }
                }
                #[cfg(not(windows))]
                let _ = (&connect_lock, connect, manual);
                while weak.strong_count() > 0 {
                    if stop_thread.0.lock().is_ok_and(|s| *s) {
                        break;
                    }
                    #[cfg(windows)]
                    let next = session
                        .as_mut()
                        .map_or(Snapshot::Unavailable, native::Session::read);
                    #[cfg(not(windows))]
                    let next = Snapshot::Unavailable;
                    let changed = {
                        let Some(shared) = weak.upgrade() else { break };
                        let Ok(mut slot) = shared.lock() else { break };
                        let changed = slot.1 != next || slot.0.elapsed() > FRESHNESS_WINDOW;
                        *slot = (Instant::now(), next);
                        changed
                    };
                    if changed {
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                    let Ok(stopped) = stop_thread.0.lock() else {
                        break;
                    };
                    if *stopped {
                        break;
                    }
                    let _ = stop_thread.1.wait_timeout(stopped, POLL_INTERVAL);
                }
            });
            shared
        });
        match data.lock() {
            Ok(slot) if slot.0.elapsed() < FRESHNESS_WINDOW => slot.1.clone(),
            _ => Snapshot::Unavailable,
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop_active();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    #[ignore = "requires the signed-in Epic desktop launcher"]
    fn live_epic_connection() {
        if let Some(session) = native::Session::new() {
            session.connect(true, || true);
        }
        std::thread::sleep(Duration::from_secs(2));
        assert!(
            matches!(read(), Snapshot::Visible { .. }),
            "Friends not accessible"
        );
    }
    #[test]
    fn names_with_spaces_and_game_details_are_preserved() {
        assert!(classify("", "Online").is_none());
        assert!(classify("A", "Alice Online").is_none());
        assert!(classify("Friend", "Friend").is_none());
        let roster = summarize(vec![
            classify("A", "A Online").unwrap(),
            classify("B", "B Offline").unwrap(),
            classify("C", "C Не в мережі").unwrap(),
            classify("Green Sky", "Green Sky Playing Rocket League").unwrap(),
            classify("D", "D Away").unwrap(),
        ]);
        let Snapshot::Visible { online, offline } = roster else {
            panic!()
        };
        assert_eq!(offline, 2);
        assert_eq!(online.len(), 3);
        assert_eq!(online[0].name, "Green Sky");
        assert_eq!(online[0].status, "Playing Rocket League");
    }
    #[test]
    fn non_game_and_localized_statuses_are_not_marked_as_playing() {
        for status in [
            "Do Not Disturb",
            "DND",
            "Busy",
            "Invisible",
            "Не турбувати",
            "Зайнятий",
            "In Epic Games Launcher",
            "Nie przeszkadzać",
            "Nicht stören",
            "Ne pas déranger",
            "No molestar",
        ] {
            let contact = Contact {
                name: "Alex".into(),
                status: status.into(),
            };
            assert!(
                !contact.playing(),
                "status '{status}' should not be treated as playing"
            );
        }
        let roster = summarize(vec![
            Contact {
                name: "A".into(),
                status: "Niedostępny".into(),
            },
            Contact {
                name: "B".into(),
                status: "Hors ligne".into(),
            },
            Contact {
                name: "C".into(),
                status: "Playing Fortnite".into(),
            },
        ]);
        let Snapshot::Visible { online, offline } = roster else {
            panic!()
        };
        assert_eq!(offline, 2);
        assert_eq!(online.len(), 1);
        assert!(online[0].playing());
    }
    #[test]
    fn tray_visibility_does_not_restart_epic_after_a_user_closes_it() {
        let mut monitor = Monitor::default();
        monitor.auto_attempted = true;
        let ctx = egui::Context::default();
        monitor.update(&ctx, false, true);
        assert!(monitor.auto_attempted);
        monitor.reconnect();
        assert!(monitor.manual);
        monitor.update(&ctx, false, false);
        assert!(!monitor.auto_attempted && !monitor.manual);
    }
    #[test]
    fn stale_data_is_cleared_and_disabled_reader_releases_contacts() {
        let mut monitor = Monitor::default();
        monitor.data = Some(Arc::new(Mutex::new((
            Instant::now() - Duration::from_secs(20),
            summarize(vec![classify("A", "A Online").unwrap()]),
        ))));
        let ctx = egui::Context::default();
        assert_eq!(monitor.update(&ctx, true, false), Snapshot::Unavailable);
        monitor.update(&ctx, false, false);
        assert!(monitor.data.is_none());
    }
    #[test]
    fn hiding_widget_stops_polling_thread_promptly() {
        let mut monitor = Monitor::default();
        let ctx = egui::Context::default();
        monitor.update(&ctx, true, false);
        let stop = Arc::clone(monitor.stop_signal.as_ref().expect("polling started"));
        assert!(monitor.data.is_some());
        assert!(!*stop.0.lock().unwrap());

        let snap = monitor.update(&ctx, false, true);
        assert_eq!(snap, Snapshot::Looking);
        assert!(monitor.data.is_none());
        assert!(monitor.stop_signal.is_none());
        assert!(*stop.0.lock().unwrap());

        let deadline = Instant::now() + Duration::from_millis(1500);
        while Arc::strong_count(&stop) > 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(Arc::strong_count(&stop), 1);
    }
}
