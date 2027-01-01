use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub executable: PathBuf,
}

fn valid_id(id: &str) -> bool {
    id.split(':').count() == 3
        && id.split(':').all(|s| {
            !s.is_empty()
                && s.len() <= 170
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && s != "."
                && s != ".."
        })
}

impl Game {
    pub fn launch_uri(&self) -> Option<String> {
        valid_id(&self.id).then(|| {
            format!(
                "com.epicgames.launcher://apps/{}?action=launch&silent=true",
                self.id.replace(':', "%3A")
            )
        })
    }

    pub fn launch(&self) -> bool {
        self.executable.is_file()
            && self
                .launch_uri()
                .is_some_and(|uri| open::that_detached(uri).is_ok())
    }
}

fn parse(v: &Value, modern: bool) -> Option<Game> {
    if modern
        && (v["complete"] != true
            || v["platform"]
                .as_str()
                .is_some_and(|p| !p.eq_ignore_ascii_case("windows")))
    {
        return None;
    }
    if !modern && (v["bIsIncompleteInstall"] == true || v["bIsExecutable"] == false) {
        return None;
    }
    let field = |new: &str, old: &str| v[if modern { new } else { old }].as_str();
    let id = format!(
        "{}:{}:{}",
        field("namespace", "CatalogNamespace")?,
        field("itemId", "CatalogItemId")?,
        field("artifactId", "AppName")?
    );
    if !valid_id(&id) {
        return None;
    }
    let dir = Path::new(field("dir", "InstallLocation")?);
    let rel = Path::new(field("launchExecutable", "LaunchExecutable")?);
    if !dir.is_absolute()
        || dir.to_string_lossy().starts_with(r"\\")
        || rel
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        || !rel.extension()?.eq_ignore_ascii_case("exe")
    {
        return None;
    }
    let executable = dir.join(rel);
    if !executable.is_file() {
        return None;
    }
    let title = field("displayName", "DisplayName")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(dir.file_name()?.to_str()?)
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    Some(Game {
        id,
        title,
        executable,
    })
}

fn read_library(v2: &Path, legacy: &Path) -> Vec<Game> {
    let mut games = std::collections::BTreeMap::new();
    if let Ok(file) = fs::File::open(v2) {
        for line in BufReader::new(file.take(32 * 1024 * 1024))
            .lines()
            .map_while(Result::ok)
        {
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && let Some(g) = parse(&v, true)
            {
                games.insert(g.id.clone(), g);
            }
        }
    }
    if let Ok(entries) = fs::read_dir(legacy) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("item"))
                && let Ok(file) = fs::File::open(path)
                && let Ok(v) =
                    serde_json::from_reader::<_, Value>(BufReader::new(file.take(4 * 1024 * 1024)))
                && let Some(g) = parse(&v, false)
            {
                games
                    .entry(g.id.clone())
                    .and_modify(|old| old.title.clone_from(&g.title))
                    .or_insert(g);
            }
        }
    }
    let mut list: Vec<_> = games.into_values().collect();
    list.sort_by_cached_key(|g| g.title.to_lowercase());
    list
}

pub fn installed() -> Vec<Game> {
    let Some(local) = dirs::data_local_dir() else {
        return vec![];
    };
    let Some(program) = std::env::var_os("ProgramData") else {
        return vec![];
    };
    read_library(
        &local.join("com.epicgames.eglv2/installations.jsonl"),
        &PathBuf::from(program).join("Epic/EpicGamesLauncher/Data/Manifests"),
    )
}

#[cfg(windows)]
pub fn icon(path: &Path) -> Option<egui::ColorImage> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    const N: i32 = 128;
    let mut icon = null_mut();
    let mut pixels = null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: N,
            biHeight: -N,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: extract resources only. The top-down BGRA DIB has N*N*4 bytes.
    // Copy the pixels before releasing GDI resources and restore the old bitmap.
    unsafe {
        if PrivateExtractIconsW(wide.as_ptr(), 0, N, N, &mut icon, null_mut(), 1, 0) != 1
            || icon.is_null()
        {
            return None;
        }
        let dc = CreateCompatibleDC(null_mut());
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        let mut result = None;
        if !dc.is_null() && !bmp.is_null() && !pixels.is_null() {
            let old = SelectObject(dc, bmp);
            if !old.is_null() {
                std::ptr::write_bytes(pixels.cast::<u8>(), 0, (N * N * 4) as usize);
                if DrawIconEx(dc, 0, 0, icon, N, N, 0, null_mut(), DI_NORMAL) != 0 {
                    GdiFlush();
                    let bytes =
                        std::slice::from_raw_parts_mut(pixels.cast::<u8>(), (N * N * 4) as usize);
                    for p in bytes.as_chunks_mut::<4>().0 {
                        p.swap(0, 2);
                    }
                    if bytes.as_chunks::<4>().0.iter().any(|p| p[3] > 0) {
                        result = Some(egui::ColorImage::from_rgba_premultiplied(
                            [N as usize; 2],
                            bytes,
                        ));
                    } else {
                        let mut color = bytes.to_vec();
                        std::ptr::write_bytes(pixels.cast::<u8>(), 0xFF, (N * N * 4) as usize);
                        if DrawIconEx(dc, 0, 0, icon, N, N, 0, null_mut(), DI_MASK) != 0 {
                            GdiFlush();
                            let mask = std::slice::from_raw_parts(
                                pixels.cast::<u8>(),
                                (N * N * 4) as usize,
                            );
                            let mut has_opaque = false;
                            for (dst, m) in color
                                .as_chunks_mut::<4>()
                                .0
                                .iter_mut()
                                .zip(mask.as_chunks::<4>().0.iter())
                            {
                                if m[0] == 0 {
                                    dst[3] = 255;
                                    has_opaque = true;
                                } else {
                                    dst[3] = 0;
                                }
                            }
                            if has_opaque {
                                result = Some(egui::ColorImage::from_rgba_unmultiplied(
                                    [N as usize; 2],
                                    &color,
                                ));
                            }
                        }
                    }
                }
                SelectObject(dc, old);
            }
        }
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        DestroyIcon(icon);
        result
    }
}

#[cfg(not(windows))]
pub fn icon(_: &Path) -> Option<egui::ColorImage> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_library_filters_invalid_entries_and_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("game.exe"), []).unwrap();
        let new = serde_json::json!({"namespace":"ns","itemId":"item","artifactId":"artifact","launchExecutable":"game.exe","complete":true,"dir":root});
        let old = serde_json::json!({"CatalogNamespace":"ns","CatalogItemId":"item","AppName":"artifact","LaunchExecutable":"game.exe","InstallLocation":root,"DisplayName":"Demo Game"});
        let path = root.join("installations.jsonl");
        fs::write(&path, format!("bad\n{{}}\n{new}\n{new}")).unwrap();
        assert_eq!(read_library(&path, root).len(), 1);
        fs::write(root.join("a.item"), old.to_string()).unwrap();
        let games = read_library(&path, root);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Demo Game");
        assert_eq!(
            games[0].launch_uri().unwrap(),
            "com.epicgames.launcher://apps/ns%3Aitem%3Aartifact?action=launch&silent=true"
        );
        for (key, val) in [
            ("complete", serde_json::json!(false)),
            ("artifactId", serde_json::json!("fake?x=y")),
            ("launchExecutable", serde_json::json!("../game.exe")),
            ("launchExecutable", serde_json::json!("missing.exe")),
        ] {
            let mut v = new.clone();
            v[key] = val;
            assert!(parse(&v, true).is_none());
        }
        fs::remove_file(root.join("game.exe")).unwrap();
        assert!(read_library(&path, root).is_empty());
    }
}
