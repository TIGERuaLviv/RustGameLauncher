//! Validated `steam://` deep-link builders and OS launcher abstraction.

use std::sync::Mutex;

use crate::config::{is_valid_app_id, is_valid_steam_id64_u64};

/// Mandatory URI prefix for all Steam client deep links.
pub const STEAM_URI_SCHEME: &str = "steam://";
/// Maximum permitted byte length of a generated or validated `steam://` URI.
pub const MAX_STEAM_URI_LEN: usize = 256;

/// Errors returned when constructing, validating, or launching `steam://` deep links.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("invalid Steam AppID {0}: AppID must be greater than 0")]
    InvalidAppId(u32),

    #[error("invalid SteamID64 {0}: must be a valid 17-digit individual Steam account ID")]
    InvalidSteamId64(u64),

    #[error("invalid Steam URI: {0}")]
    InvalidUri(String),

    #[error("failed to launch Steam link: {0}")]
    LaunchFailed(String),
}

/// Maximum permitted byte length of a validated `https://` external URL.
pub const MAX_HTTPS_URL_LEN: usize = 512;

/// Strictly typed Steam deep-link targets matching `ORIGINAL_REQUEST.md` §3 and `PROJECT.md` §2.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SteamLink {
    RunGame(u32),
    StorePage(u32),
    ValidateGameFiles(u32),
    GameProperties(u32),
    GameAchievements { steam_id64: u64, app_id: u32 },
    FriendChat(u64),
    UserProfile(u64),
}

impl SteamLink {
    /// Validates identifiers, formats the exact authoritative `steam://` URI, and verifies it
    /// against [`validate_steam_uri`] before returning.
    pub fn to_url(&self) -> Result<String, LinkError> {
        let uri = match *self {
            Self::RunGame(app_id) => {
                check_app_id(app_id)?;
                format!("steam://run/{app_id}")
            }
            Self::StorePage(app_id) => {
                check_app_id(app_id)?;
                format!("steam://store/{app_id}")
            }
            Self::ValidateGameFiles(app_id) => {
                check_app_id(app_id)?;
                format!("steam://validate/{app_id}")
            }
            Self::GameProperties(app_id) => {
                check_app_id(app_id)?;
                format!("steam://gameproperties/{app_id}")
            }
            Self::GameAchievements { steam_id64, app_id } => {
                check_steam_id64(steam_id64)?;
                check_app_id(app_id)?;
                format!(
                    "steam://openurl/https://steamcommunity.com/profiles/{steam_id64}/stats/{app_id}/achievements/"
                )
            }
            Self::FriendChat(friend_steam_id64) => {
                check_steam_id64(friend_steam_id64)?;
                format!("steam://friends/message/{friend_steam_id64}")
            }
            Self::UserProfile(steam_id64) => {
                check_steam_id64(steam_id64)?;
                format!("steam://url/SteamIDPage/{steam_id64}")
            }
        };

        validate_steam_uri(&uri)?;
        Ok(uri)
    }
}

fn check_app_id(app_id: u32) -> Result<(), LinkError> {
    if !is_valid_app_id(app_id) {
        return Err(LinkError::InvalidAppId(app_id));
    }
    Ok(())
}

fn check_steam_id64(steam_id64: u64) -> Result<(), LinkError> {
    if !is_valid_steam_id64_u64(steam_id64) {
        return Err(LinkError::InvalidSteamId64(steam_id64));
    }
    Ok(())
}

#[inline]
const fn is_allowed_steam_uri_byte(b: u8) -> bool {
    matches!(
        b,
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b':' | b'/' | b'.' | b'_' | b'-'
    )
}

/// Validates that a URI:
/// 1. Starts with lowercase `"steam://"` and has a non-empty target after the scheme,
/// 2. Has byte length `<= 256`, and
/// 3. Contains exclusively ASCII bytes in `[A-Za-z0-9:/._-]`.
pub fn validate_steam_uri(uri: &str) -> Result<(), LinkError> {
    if !uri.starts_with(STEAM_URI_SCHEME) {
        return Err(LinkError::InvalidUri(
            "URI must start with 'steam://'".to_owned(),
        ));
    }
    if uri.len() <= STEAM_URI_SCHEME.len() {
        return Err(LinkError::InvalidUri(
            "URI must contain a target after 'steam://'".to_owned(),
        ));
    }
    if uri.len() > MAX_STEAM_URI_LEN {
        return Err(LinkError::InvalidUri(format!(
            "URI length {} exceeds maximum of {MAX_STEAM_URI_LEN} bytes",
            uri.len()
        )));
    }
    if !uri.bytes().all(is_allowed_steam_uri_byte) {
        return Err(LinkError::InvalidUri(
            "URI contains disallowed characters outside [A-Za-z0-9:/._-]".to_owned(),
        ));
    }
    Ok(())
}

/// Validates an external HTTPS URL (`https://`, `<= 512` bytes, no whitespace or control characters).
pub fn validate_https_url(url: &str) -> Result<(), LinkError> {
    const HTTPS_PREFIX: &str = "https://";
    if !url.starts_with(HTTPS_PREFIX) {
        return Err(LinkError::InvalidUri(
            "URL must start with 'https://'".to_owned(),
        ));
    }
    if url.len() <= HTTPS_PREFIX.len() {
        return Err(LinkError::InvalidUri(
            "URL must contain a host after 'https://'".to_owned(),
        ));
    }
    if url.len() > MAX_HTTPS_URL_LEN {
        return Err(LinkError::InvalidUri(format!(
            "URL length {} exceeds maximum of {MAX_HTTPS_URL_LEN} bytes",
            url.len()
        )));
    }
    if url
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F || matches!(b, b'"' | b'\'' | b'<' | b'>' | b'`' | b'\\'))
    {
        return Err(LinkError::InvalidUri(
            "URL contains whitespace, control, or disallowed characters".to_owned(),
        ));
    }
    let host_part = &url[HTTPS_PREFIX.len()..];
    let host_end = host_part.find(['/', '?', '#']).unwrap_or(host_part.len());
    let host = &host_part[..host_end];
    if host.is_empty() || !host.contains('.') || host.contains('@') {
        return Err(LinkError::InvalidUri(
            "URL must include a valid domain host without userinfo".to_owned(),
        ));
    }
    Ok(())
}

/// Abstraction over launching `steam://` deep links, external HTTPS URLs, and local paths.
pub trait LinkOpener: Send + Sync {
    /// Validates and opens `link`, returning the exact `steam://` URI string launched.
    fn open_steam_link(&self, link: &SteamLink) -> Result<String, LinkError>;

    /// Validates and opens an external `https://` URL in the default browser.
    fn open_https_url(&self, url: &str) -> Result<String, LinkError> {
        validate_https_url(url)?;
        Ok(url.to_owned())
    }

    /// Opens a local file or directory path with the OS shell.
    fn open_local_path(&self, path: &std::path::Path) -> Result<(), LinkError> {
        if path.as_os_str().is_empty() {
            return Err(LinkError::LaunchFailed("Local path is empty".to_owned()));
        }
        Ok(())
    }
}

/// Production OS deep-link launcher.
/// Uses `open::that_detached` (with `shellexecute-on-windows` -> direct Win32 `ShellExecuteExW`,
/// never spawning `cmd /C start`).
#[derive(Debug, Default, Clone, Copy)]
pub struct OsLinkOpener;

impl OsLinkOpener {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl LinkOpener for OsLinkOpener {
    fn open_steam_link(&self, link: &SteamLink) -> Result<String, LinkError> {
        let url = link.to_url()?;
        open::that_detached(&url).map_err(|err| {
            LinkError::LaunchFailed(format!(
                "Steam client not found or steam:// protocol not registered ({err})"
            ))
        })?;
        Ok(url)
    }

    fn open_https_url(&self, url: &str) -> Result<String, LinkError> {
        validate_https_url(url)?;
        open::that_detached(url).map_err(|err| {
            LinkError::LaunchFailed(format!("Failed to open browser URL ({err})"))
        })?;
        Ok(url.to_owned())
    }

    fn open_local_path(&self, path: &std::path::Path) -> Result<(), LinkError> {
        if !path.exists() {
            return Err(LinkError::LaunchFailed(format!(
                "Path does not exist: {}",
                path.display()
            )));
        }
        open::that_detached(path)
            .map_err(|err| LinkError::LaunchFailed(format!("Failed to open path ({err})")))?;
        Ok(())
    }
}

/// Thread-safe test double that validates links, records opened `(SteamLink, url)` pairs,
/// external HTTPS URLs, local paths, and supports optional launch-failure injection.
#[derive(Debug, Default)]
pub struct MockLinkOpener {
    opened: Mutex<Vec<(SteamLink, String)>>,
    opened_https: Mutex<Vec<String>>,
    opened_paths: Mutex<Vec<std::path::PathBuf>>,
    fail_with: Mutex<Option<String>>,
}

impl MockLinkOpener {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn failing(message: impl Into<String>) -> Self {
        Self {
            opened: Mutex::new(Vec::new()),
            opened_https: Mutex::new(Vec::new()),
            opened_paths: Mutex::new(Vec::new()),
            fail_with: Mutex::new(Some(message.into())),
        }
    }

    pub fn set_failure(&self, message: Option<String>) {
        let mut guard = self
            .fail_with
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = message;
    }

    #[must_use]
    pub fn opened_entries(&self) -> Vec<(SteamLink, String)> {
        self.opened
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    #[must_use]
    pub fn opened_links(&self) -> Vec<SteamLink> {
        self.opened
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .map(|(link, _)| link.clone())
            .collect()
    }

    #[must_use]
    pub fn opened_urls(&self) -> Vec<String> {
        self.opened
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .map(|(_, url)| url.clone())
            .collect()
    }

    #[must_use]
    pub fn opened_https_urls(&self) -> Vec<String> {
        self.opened_https
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    #[must_use]
    pub fn opened_local_paths(&self) -> Vec<std::path::PathBuf> {
        self.opened_paths
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn clear(&self) {
        self.opened
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.opened_https
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.opened_paths
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }
}

impl LinkOpener for MockLinkOpener {
    fn open_steam_link(&self, link: &SteamLink) -> Result<String, LinkError> {
        // Validate identically to OsLinkOpener before checking failure injection or recording.
        let url = link.to_url()?;
        if let Some(msg) = self
            .fail_with
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            return Err(LinkError::LaunchFailed(msg));
        }
        self.opened
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((link.clone(), url.clone()));
        Ok(url)
    }

    fn open_https_url(&self, url: &str) -> Result<String, LinkError> {
        validate_https_url(url)?;
        if let Some(msg) = self
            .fail_with
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            return Err(LinkError::LaunchFailed(msg));
        }
        self.opened_https
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(url.to_owned());
        Ok(url.to_owned())
    }

    fn open_local_path(&self, path: &std::path::Path) -> Result<(), LinkError> {
        if path.as_os_str().is_empty() {
            return Err(LinkError::LaunchFailed("Local path is empty".to_owned()));
        }
        if let Some(msg) = self
            .fail_with
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            return Err(LinkError::LaunchFailed(msg));
        }
        self.opened_paths
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(path.to_path_buf());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use crate::config::{STEAM_ID64_MAX, STEAM_ID64_MIN};

    use super::*;

    const VALID_STEAM_ID: u64 = 76_561_197_960_435_530;

    #[test]
    fn run_game_to_url_valid() {
        assert_eq!(
            SteamLink::RunGame(1_145_350).to_url().unwrap(),
            "steam://run/1145350"
        );
        assert_eq!(SteamLink::RunGame(1).to_url().unwrap(), "steam://run/1");
        assert_eq!(
            SteamLink::RunGame(u32::MAX).to_url().unwrap(),
            format!("steam://run/{}", u32::MAX)
        );
    }

    #[test]
    fn run_game_rejects_zero_app_id() {
        assert_eq!(
            SteamLink::RunGame(0).to_url(),
            Err(LinkError::InvalidAppId(0))
        );
    }

    #[test]
    fn game_achievements_to_url_authoritative_format() {
        let link = SteamLink::GameAchievements {
            steam_id64: VALID_STEAM_ID,
            app_id: 1_145_350,
        };
        let url = link.to_url().unwrap();
        assert_eq!(
            url,
            "steam://openurl/https://steamcommunity.com/profiles/76561197960435530/stats/1145350/achievements/"
        );
        assert!(!url.contains("GameAchievements"));
    }

    #[test]
    fn game_achievements_rejects_invalid_ids() {
        for bad_sid in [0_u64, STEAM_ID64_MIN - 1, STEAM_ID64_MAX + 1] {
            let link = SteamLink::GameAchievements {
                steam_id64: bad_sid,
                app_id: 730,
            };
            assert_eq!(link.to_url(), Err(LinkError::InvalidSteamId64(bad_sid)));
        }

        let bad_app = SteamLink::GameAchievements {
            steam_id64: VALID_STEAM_ID,
            app_id: 0,
        };
        assert_eq!(bad_app.to_url(), Err(LinkError::InvalidAppId(0)));
    }

    #[test]
    fn friend_chat_valid_and_invalid() {
        assert_eq!(
            SteamLink::FriendChat(STEAM_ID64_MIN).to_url().unwrap(),
            format!("steam://friends/message/{STEAM_ID64_MIN}")
        );
        assert_eq!(
            SteamLink::FriendChat(STEAM_ID64_MAX).to_url().unwrap(),
            format!("steam://friends/message/{STEAM_ID64_MAX}")
        );
        assert_eq!(
            SteamLink::FriendChat(VALID_STEAM_ID).to_url().unwrap(),
            format!("steam://friends/message/{VALID_STEAM_ID}")
        );

        for bad_sid in [0_u64, STEAM_ID64_MIN - 1, STEAM_ID64_MAX + 1] {
            assert_eq!(
                SteamLink::FriendChat(bad_sid).to_url(),
                Err(LinkError::InvalidSteamId64(bad_sid))
            );
        }
    }

    #[test]
    fn user_profile_valid_and_invalid() {
        assert_eq!(
            SteamLink::UserProfile(STEAM_ID64_MIN).to_url().unwrap(),
            format!("steam://url/SteamIDPage/{STEAM_ID64_MIN}")
        );
        assert_eq!(
            SteamLink::UserProfile(STEAM_ID64_MAX).to_url().unwrap(),
            format!("steam://url/SteamIDPage/{STEAM_ID64_MAX}")
        );
        assert_eq!(
            SteamLink::UserProfile(VALID_STEAM_ID).to_url().unwrap(),
            format!("steam://url/SteamIDPage/{VALID_STEAM_ID}")
        );

        for bad_sid in [0_u64, STEAM_ID64_MIN - 1, STEAM_ID64_MAX + 1] {
            assert_eq!(
                SteamLink::UserProfile(bad_sid).to_url(),
                Err(LinkError::InvalidSteamId64(bad_sid))
            );
        }
    }

    #[test]
    fn validate_steam_uri_accepts_valid_and_256_byte_boundary() {
        let generated = [
            SteamLink::RunGame(730).to_url().unwrap(),
            SteamLink::GameAchievements {
                steam_id64: VALID_STEAM_ID,
                app_id: 730,
            }
            .to_url()
            .unwrap(),
            SteamLink::FriendChat(VALID_STEAM_ID).to_url().unwrap(),
            SteamLink::UserProfile(VALID_STEAM_ID).to_url().unwrap(),
        ];
        for uri in generated {
            assert_eq!(validate_steam_uri(&uri), Ok(()));
        }

        let boundary_256 = format!("steam://{}", "a".repeat(MAX_STEAM_URI_LEN - 8));
        assert_eq!(boundary_256.len(), MAX_STEAM_URI_LEN);
        assert_eq!(validate_steam_uri(&boundary_256), Ok(()));
    }

    #[test]
    fn validate_steam_uri_rejects_wrong_scheme_and_empty_body() {
        let bad = [
            "",
            "steam://",
            "STEAM://run/730",
            "http://example.com",
            "https://steamcommunity.com",
            "file:///C:/calc.exe",
            "javascript:alert(1)",
            " steam://run/730",
        ];
        for uri in bad {
            assert!(
                matches!(validate_steam_uri(uri), Err(LinkError::InvalidUri(_))),
                "expected InvalidUri for {uri:?}"
            );
        }
    }

    #[test]
    fn validate_steam_uri_rejects_257_byte_uri() {
        let too_long = format!("steam://{}", "a".repeat(MAX_STEAM_URI_LEN - 7));
        assert_eq!(too_long.len(), MAX_STEAM_URI_LEN + 1);
        assert!(matches!(
            validate_steam_uri(&too_long),
            Err(LinkError::InvalidUri(_))
        ));
    }

    #[test]
    fn validate_steam_uri_rejects_shell_and_control_chars() {
        let disallowed = [
            " ", "\t", "\n", "\r", "\0", "&", "|", ";", "<", ">", "^", "%", "\"", "'", "`", "$",
            "\\", "?", "#", "=", "\u{202E}", "é",
        ];
        for token in disallowed {
            let candidate = format!("steam://run/730{token}calc");
            assert!(
                matches!(
                    validate_steam_uri(&candidate),
                    Err(LinkError::InvalidUri(_))
                ),
                "expected InvalidUri for disallowed char {token:?}"
            );
        }
    }

    #[test]
    fn mock_link_opener_records_all_variants_and_clears() {
        let opener = MockLinkOpener::new();
        let links = [
            SteamLink::RunGame(1_145_350),
            SteamLink::GameAchievements {
                steam_id64: VALID_STEAM_ID,
                app_id: 1_145_350,
            },
            SteamLink::FriendChat(VALID_STEAM_ID),
            SteamLink::UserProfile(VALID_STEAM_ID),
        ];

        for link in &links {
            let url = opener.open_steam_link(link).unwrap();
            assert_eq!(url, link.to_url().unwrap());
        }

        assert_eq!(opener.opened_links(), links);
        assert_eq!(opener.opened_urls().len(), 4);
        assert_eq!(opener.opened_entries().len(), 4);

        opener.clear();
        assert!(opener.opened_links().is_empty());
        assert!(opener.opened_urls().is_empty());
        assert!(opener.opened_entries().is_empty());
    }

    #[test]
    fn mock_link_opener_validates_before_recording_or_failing() {
        let normal = MockLinkOpener::new();
        assert_eq!(
            normal.open_steam_link(&SteamLink::RunGame(0)),
            Err(LinkError::InvalidAppId(0))
        );
        assert!(normal.opened_entries().is_empty());

        let failing = MockLinkOpener::failing("steam missing");
        assert_eq!(
            failing.open_steam_link(&SteamLink::UserProfile(42)),
            Err(LinkError::InvalidSteamId64(42))
        );
        assert!(failing.opened_entries().is_empty());
    }

    #[test]
    fn mock_link_opener_failure_injection_and_recovery() {
        let opener = MockLinkOpener::failing("no steam");
        let link = SteamLink::RunGame(730);

        assert_eq!(
            opener.open_steam_link(&link),
            Err(LinkError::LaunchFailed("no steam".to_owned()))
        );
        assert!(opener.opened_entries().is_empty());

        opener.set_failure(None);
        assert_eq!(opener.open_steam_link(&link).unwrap(), "steam://run/730");
        assert_eq!(opener.opened_links(), vec![link]);
    }

    #[test]
    fn link_openers_are_send_sync_and_concurrent_safe() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<OsLinkOpener>();
        assert_send_sync::<MockLinkOpener>();
        assert_send_sync::<Box<dyn LinkOpener>>();

        let opener = Arc::new(MockLinkOpener::new());
        let mut handles = Vec::new();
        for i in 1..=8_u32 {
            let opener = Arc::clone(&opener);
            handles.push(thread::spawn(move || {
                opener.open_steam_link(&SteamLink::RunGame(i * 10)).unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(opener.opened_entries().len(), 8);
    }

    #[test]
    fn os_link_opener_short_circuits_invalid_links_before_os() {
        let opener = OsLinkOpener::new();
        assert_eq!(
            opener.open_steam_link(&SteamLink::RunGame(0)),
            Err(LinkError::InvalidAppId(0))
        );
        assert_eq!(
            opener.open_steam_link(&SteamLink::UserProfile(42)),
            Err(LinkError::InvalidSteamId64(42))
        );
    }

    #[test]
    fn store_validate_and_properties_urls_and_zero_app_id() {
        assert_eq!(
            SteamLink::StorePage(1_145_350).to_url().unwrap(),
            "steam://store/1145350"
        );
        assert_eq!(
            SteamLink::ValidateGameFiles(730).to_url().unwrap(),
            "steam://validate/730"
        );
        assert_eq!(
            SteamLink::GameProperties(1_245_620).to_url().unwrap(),
            "steam://gameproperties/1245620"
        );

        assert_eq!(
            SteamLink::StorePage(0).to_url(),
            Err(LinkError::InvalidAppId(0))
        );
        assert_eq!(
            SteamLink::ValidateGameFiles(0).to_url(),
            Err(LinkError::InvalidAppId(0))
        );
        assert_eq!(
            SteamLink::GameProperties(0).to_url(),
            Err(LinkError::InvalidAppId(0))
        );
    }

    #[test]
    fn validate_https_url_accepts_valid_and_rejects_unsafe_inputs() {
        assert_eq!(
            validate_https_url("https://store.steampowered.com/news/app/1145350/view/123"),
            Ok(())
        );
        assert_eq!(validate_https_url("https://steamdb.info/app/730/"), Ok(()));

        let too_long = format!("https://example.com/{}", "a".repeat(MAX_HTTPS_URL_LEN));
        let invalid = [
            "",
            "https://",
            "https://localhost",
            "http://store.steampowered.com/app/730",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/cmd.exe",
            "https://user:pass@evil.example.com/path",
            "https://evil.example.com\nX-Injected: 1",
            "https://evil.example.com/\0null",
            "https://evil.example.com/has space",
            "https://evil.example.com/\"quote\"",
            too_long.as_str(),
        ];
        for bad in invalid {
            assert!(
                matches!(validate_https_url(bad), Err(LinkError::InvalidUri(_))),
                "expected InvalidUri for {bad:?}"
            );
        }

        let opener = MockLinkOpener::new();
        assert!(
            opener
                .open_https_url("https://steamdb.info/app/730/")
                .is_ok()
        );
        assert_eq!(
            opener.opened_https_urls(),
            vec!["https://steamdb.info/app/730/".to_owned()]
        );
        assert!(
            opener
                .open_https_url("http://insecure.example.com")
                .is_err()
        );
    }
}
