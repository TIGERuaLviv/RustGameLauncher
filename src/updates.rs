//! Optional, pinned-key updates. Signal the UI only after installing a verified replacement.
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use semver::Version;
use std::{fs, io::Write, time::Duration};
const ROOT: &str = "https://github.com/TIGERuaLviv/RustGameLauncher/releases/download";
type Error = Box<dyn std::error::Error>;
fn verify(version: &str, bytes: &[u8], signature: &[u8]) -> Result<(), Error> {
    let mut message = format!("steam-pulse/{version}\n").into_bytes();
    message.extend_from_slice(bytes);
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, include_bytes!("release.pub"))
        .verify(&message, signature)
        .map_err(|_| "Invalid update signature".into())
}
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
pub fn check() -> Result<Option<(std::path::PathBuf, fs::File)>, Error> {
    use std::os::windows::fs::OpenOptionsExt;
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
            let tag = data["tag_name"]
                .as_str()
                .and_then(|s| s.strip_prefix('v'))
                .ok_or("Missing release tag")?;
            let version = Version::parse(tag)?;
            if !version.pre.is_empty()
                || !version.build.is_empty()
                || version <= Version::parse(env!("CARGO_PKG_VERSION"))?
            {
                return Ok(None);
            }
            let url = format!("{ROOT}/v{version}/steam-pulse.exe");
            let sig = download(&client, &format!("{url}.sig"), 64).await?;
            let exe = download(&client, &url, 64 * 1024 * 1024).await?;
            verify(tag, &exe, &sig)?;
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
                    fs::rename(&previous, &current)?;
                    return Err(e.into());
                }
                let guard = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&current)?;
                if fs::read(&current)? != exe {
                    return Err("Installed update changed".into());
                }
                Ok(Some((current, guard)))
            })();
            if result.is_err() {
                let _ = fs::remove_file(pending);
            }
            result
        })
}
#[test]
fn reject_unsigned() {
    assert!(verify("1.0.0", b"MZ", &[0; 64]).is_err());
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
