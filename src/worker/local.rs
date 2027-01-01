//! Coalesce Steam filesystem notifications at the local refresh interval.
use super::*;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::*,
    System::Threading::WaitForSingleObject,
};

#[derive(Default)]
pub(super) struct Changes {
    #[cfg(windows)]
    handles: Vec<isize>,
}
impl Changes {
    #[cfg(not(windows))]
    pub(super) fn watch(&mut self, _: &LocalSteamState, _: Option<u64>) {}
    #[cfg(not(windows))]
    pub(super) fn changed(&self) -> bool {
        false
    }

    #[cfg(windows)]
    pub(super) fn watch(&mut self, local: &LocalSteamState, sid: Option<u64>) {
        use std::os::windows::ffi::OsStrExt;
        let mut paths: Vec<_> = local
            .library_roots
            .iter()
            .map(|root| (root.join("steamapps"), false))
            .collect();
        if let (Some(root), Some(account)) = (
            &local.steam_root,
            sid.and_then(|id| id.checked_sub(crate::steam_local::STEAM_ID64_ACCOUNT_BASE)),
        ) {
            paths.push((
                root.join("userdata").join(account.to_string()).join("760"),
                true,
            ));
        }
        let mut next = Self::default();
        for (path, recursive) in paths {
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            // Owned notification handles are closed exactly once in Drop.
            let h = unsafe {
                FindFirstChangeNotificationW(
                    wide.as_ptr(),
                    recursive.into(),
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                )
            };
            if h != INVALID_HANDLE_VALUE {
                next.handles.push(h as isize)
            }
        }
        *self = next;
    }
    #[cfg(windows)]
    pub(super) fn changed(&self) -> bool {
        self.handles
            .iter()
            .any(|&h| unsafe { WaitForSingleObject(h as _, 0) == WAIT_OBJECT_0 })
    }
}
#[cfg(windows)]
impl Drop for Changes {
    fn drop(&mut self) {
        for h in self.handles.drain(..) {
            unsafe {
                FindCloseChangeNotification(h as _);
            }
        }
    }
}
