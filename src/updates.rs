//! Optional, pinned-key updates. Signal the UI only after installing a verified replacement.
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use semver::Version;
use std::{fs, path::Path, time::SystemTime};

#[cfg(windows)]
const ROOT: &str = "https://github.com/TIGERuaLviv/RustGameLauncher/releases/download";
type Error = Box<dyn std::error::Error>;

#[cfg_attr(not(windows), allow(dead_code))]
fn verify(version: &str, bytes: &[u8], signature: &[u8]) -> Result<(), Error> {
    let mut message = format!("steam-pulse/{version}\n").into_bytes();
    message.extend_from_slice(bytes);
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, include_bytes!("release.pub"))
        .verify(&message, signature)
        .map_err(|_| "Invalid update signature".into())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_update_version(current: &str, tag: &str) -> Result<Option<Version>, Error> {
    let raw = tag.strip_prefix('v').ok_or("Missing release tag")?;
    let version = Version::parse(raw)?;
    if !version.pre.is_empty() || !version.build.is_empty() || version <= Version::parse(current)? {
        return Ok(None);
    }
    Ok(Some(version))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_pending_pid(mid: &str) -> Option<u32> {
    if mid.is_empty()
        || !mid.bytes().all(|b| b.is_ascii_digit())
        || (mid.len() > 1 && mid.starts_with('0'))
    {
        return None;
    }
    mid.parse::<u32>().ok().filter(|&pid| pid != 0)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_backup_version(mid: &str) -> Option<Version> {
    let version = Version::parse(mid).ok()?;
    (version.pre.is_empty() && version.build.is_empty()).then_some(version)
}

#[cfg(windows)]
fn is_process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, GetLastError, STILL_ACTIVE,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return false;
    }
    // SAFETY: OpenProcess returns either null or an owned handle that we close before returning,
    // and exit_code is a valid stack u32 for GetExitCodeProcess.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            // Conservatively treat access-denied as alive so an elevated/protected update
            // never loses its staged .pending file.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok == 0 || exit_code == STILL_ACTIVE as u32
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn prune_stale_artifacts(dir: &Path, exe_stem: &str, is_pid_active: impl Fn(u32) -> bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("{exe_stem}.");
    let mut backups = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Some(rest) = name_str.strip_prefix(&prefix) else {
            continue;
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some(mid) = rest.strip_suffix(".pending") {
            let Some(pid) = parse_pending_pid(mid) else {
                continue;
            };
            if pid == std::process::id() || is_pid_active(pid) {
                continue;
            }
            let _ = fs::remove_file(&path);
        } else if let Some(mid) = rest.strip_suffix(".bak") {
            let Some(version) = parse_backup_version(mid) else {
                continue;
            };
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            backups.push((modified, version, path));
        }
    }
    // Keep only the single newest backup file for manual recovery.
    backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, _, path) in backups.into_iter().skip(1) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(windows)]
pub fn cleanup_old_backups() {
    if let Ok(current) = std::env::current_exe()
        && let (Some(dir), Some(stem)) = (current.parent(), current.file_stem().and_then(|s| s.to_str()))
    {
        prune_stale_artifacts(dir, stem, is_process_alive);
    }
}

#[cfg(windows)]
fn sha256_file(path: &Path) -> Result<[u8; 32], Error> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(ctx.finish().as_ref());
    Ok(out)
}

#[cfg(windows)]
async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, Error> {
    if !url.starts_with("https://") {
        return Err("Refusing non-HTTPS update URL".into());
    }
    let mut response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, "Steam-Pulse")
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await?
        .error_for_status()?;
    if response.url().scheme() != "https" {
        return Err("Update redirected to non-HTTPS URL".into());
    }
    if let Some(len) = response.content_length()
        && len as usize > limit
    {
        return Err("Oversized update".into());
    }
    let initial = response
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map_or(0, |n| n.min(limit));
    let mut bytes = Vec::with_capacity(initial);
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > limit - bytes.len() {
            return Err("Oversized update".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(windows)]
pub async fn check_async(
    client: reqwest::Client,
) -> Result<Option<(std::path::PathBuf, fs::File)>, Box<dyn std::error::Error + Send + Sync>> {
    check_with_client(client)
        .await
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.to_string().into() })
}

#[cfg(windows)]
async fn check_with_client(
    client: reqwest::Client,
) -> Result<Option<(std::path::PathBuf, fs::File)>, Error> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    let metadata = download(
        &client,
        "https://api.github.com/repos/TIGERuaLviv/RustGameLauncher/releases/latest",
        1024 * 1024,
    )
    .await?;
    let data: serde_json::Value = serde_json::from_slice(&metadata)?;
    let tag = data["tag_name"].as_str().ok_or("Missing release tag")?;
    let Some(version) = parse_update_version(env!("CARGO_PKG_VERSION"), tag)? else {
        return Ok(None);
    };
    let version_str = version.to_string();
    let url = format!("{ROOT}/v{version_str}/steam-pulse.exe");
    let sig = download(&client, &format!("{url}.sig"), 64).await?;
    let exe = download(&client, &url, 64 * 1024 * 1024).await?;
    verify(&version_str, &exe, &sig)?;
    let expected_digest = ring::digest::digest(&ring::digest::SHA256, &exe);
    let mut expected_hash = [0u8; 32];
    expected_hash.copy_from_slice(expected_digest.as_ref());
    let current = std::env::current_exe()?;
    let pending = current.with_extension(format!("{}.pending", std::process::id()));
    let previous = current.with_extension(format!("{}.bak", env!("CARGO_PKG_VERSION")));
    let mut file = fs::File::create_new(&pending)?;
    let result = (|| -> Result<_, Error> {
        file.write_all(&exe)?;
        file.sync_all()?;
        drop(file);
        drop(exe);
        // Hold the verified image against writes while moving it into place.
        let _staged = fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .open(&pending)?;
        if sha256_file(&pending)? != expected_hash {
            return Err("Staged update changed".into());
        }
        fs::rename(&current, &previous)?;
        if let Err(e) = fs::rename(&pending, &current) {
            let _ = fs::rename(&previous, &current);
            return Err(e.into());
        }
        let verify_installed = (|| -> Result<fs::File, Error> {
            let guard = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&current)?;
            if sha256_file(&current)? != expected_hash {
                return Err("Installed update changed".into());
            }
            Ok(guard)
        })();
        match verify_installed {
            Ok(guard) => Ok(Some((current, guard))),
            Err(err) => {
                let _ = fs::rename(&previous, &current);
                Err(err)
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

#[cfg(windows)]
pub fn check() -> Result<Option<(std::path::PathBuf, fs::File)>, Error> {
    use std::time::Duration;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let client = reqwest::Client::builder()
                .https_only(true)
                .user_agent("Steam-Pulse")
                .timeout(Duration::from_secs(60))
                .build()?;
            check_with_client(client).await
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_unsigned() {
        assert!(verify("1.0.0", b"MZ", &[0; 64]).is_err());
    }

    #[test]
    fn parse_update_version_filters_downgrades_and_prereleases() {
        assert!(parse_update_version("0.2.10", "v0.2.10").unwrap().is_none());
        assert!(parse_update_version("0.2.10", "v0.2.9").unwrap().is_none());
        assert!(
            parse_update_version("0.2.10", "v0.2.11-beta.1")
                .unwrap()
                .is_none()
        );
        assert!(
            parse_update_version("0.2.10", "v0.2.11+build.1")
                .unwrap()
                .is_none()
        );
        assert!(parse_update_version("0.2.10", "0.2.11").is_err());
        assert!(parse_update_version("0.2.10", "vbad").is_err());
        assert_eq!(
            parse_update_version("0.2.10", "v0.2.11").unwrap(),
            Some(Version::new(0, 2, 11))
        );
    }

    #[test]
    fn prune_stale_artifacts_keeps_only_newest_backup_and_clears_pending() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exe = root.join("steam-pulse.exe");
        let other = root.join("notes.bak");
        let user_pending = root.join("steam-pulse.notes.pending");
        let user_bak = root.join("steam-pulse.personal.bak");
        let prerelease_bak = root.join("steam-pulse.0.2.10-rc.1.bak");
        let zero_pending = root.join("steam-pulse.0.pending");
        let leading_zero_pending = root.join("steam-pulse.0123.pending");
        let self_pending = root.join(format!("steam-pulse.{}.pending", std::process::id()));
        let active_pending = root.join("steam-pulse.999991.pending");
        let dead_pending = root.join("steam-pulse.1234.pending");
        let bak_old = root.join("steam-pulse.0.2.3.bak");
        let bak_new = root.join("steam-pulse.0.2.9.bak");

        for file in [
            &exe,
            &other,
            &user_pending,
            &user_bak,
            &prerelease_bak,
            &zero_pending,
            &leading_zero_pending,
            &self_pending,
            &active_pending,
            &dead_pending,
        ] {
            fs::write(file, b"data").unwrap();
        }
        fs::write(&bak_old, b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&bak_new, b"new").unwrap();

        prune_stale_artifacts(root, "steam-pulse", |pid| pid == 999991);

        assert!(exe.exists());
        assert!(other.exists());
        assert!(user_pending.exists());
        assert!(user_bak.exists());
        assert!(prerelease_bak.exists());
        assert!(zero_pending.exists());
        assert!(leading_zero_pending.exists());
        assert!(self_pending.exists());
        assert!(active_pending.exists());
        assert!(!dead_pending.exists());
        assert!(!bak_old.exists());
        assert!(bak_new.exists());
    }

    #[cfg(windows)]
    #[test]
    fn is_process_alive_reports_self_and_rejects_zero() {
        assert!(is_process_alive(std::process::id()));
        assert!(!is_process_alive(0));
    }

    #[test]
    #[ignore = "requires a locally signed release"]
    fn signed_artifact() {
        let version = env!("CARGO_PKG_VERSION");
        let mut exe = fs::read(format!("release/{version}/steam-pulse.exe")).unwrap();
        let sig = fs::read(format!("release/{version}/steam-pulse.exe.sig")).unwrap();
        verify(version, &exe, &sig).unwrap();
        assert!(verify("1.2.3-invalid", &exe, &sig).is_err());
        exe[0] ^= 1;
        assert!(verify(version, &exe, &sig).is_err());
    }
}
