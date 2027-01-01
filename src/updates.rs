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
fn prune_stale_artifacts(dir: &Path, exe_stem: &str) {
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
        if !name_str.starts_with(&prefix) {
            continue;
        }
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if name_str.ends_with(".pending") {
            let _ = fs::remove_file(&path);
        } else if name_str.ends_with(".bak") {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            backups.push((modified, name_str.to_owned(), path));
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
        prune_stale_artifacts(dir, stem);
    }
}

#[cfg(windows)]
async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, Error> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > limit - bytes.len() {
            return Err("Oversized update".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(windows)]
pub fn check() -> Result<Option<(std::path::PathBuf, fs::File)>, Error> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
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
            let current = std::env::current_exe()?;
            let pending = current.with_extension(format!("{}.pending", std::process::id()));
            let previous = current.with_extension(format!("{}.bak", env!("CARGO_PKG_VERSION")));
            let mut file = fs::File::create_new(&pending)?;
            let result = (|| -> Result<_, Error> {
                file.write_all(&exe)?;
                file.sync_all()?;
                drop(file);
                // Hold the verified image against writes while moving it into place.
                let _staged = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1 | 4)
                    .open(&pending)?;
                if fs::read(&pending)? != exe {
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
                    if fs::read(&current)? != exe {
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
        let pending = root.join("steam-pulse.1234.pending");
        let bak_old = root.join("steam-pulse.0.2.3.bak");
        let bak_new = root.join("steam-pulse.0.2.9.bak");

        fs::write(&exe, b"current").unwrap();
        fs::write(&other, b"keep").unwrap();
        fs::write(&pending, b"stale").unwrap();
        fs::write(&bak_old, b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&bak_new, b"new").unwrap();

        prune_stale_artifacts(root, "steam-pulse");

        assert!(exe.exists());
        assert!(other.exists());
        assert!(!pending.exists());
        assert!(!bak_old.exists());
        assert!(bak_new.exists());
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
