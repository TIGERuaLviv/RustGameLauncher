use super::*;
impl AssetRequest {
    fn key(&self) -> AssetKey {
        match self {
            Self::Avatar { steam_id64, .. } => AssetKey::Avatar(*steam_id64),
            Self::ProfileAvatar { steam_id64, .. } => AssetKey::ProfileAvatar(*steam_id64),
            Self::GameBanner { app_id, .. } => AssetKey::GameBanner(*app_id),
            Self::GameCover { app_id, .. } => AssetKey::GameCover(*app_id),
            Self::AchievementIcon {
                app_id, api_name, ..
            } => AssetKey::AchievementIcon(*app_id, api_name.clone()),
        }
    }
}

pub(super) enum AssetRequest {
    ProfileAvatar {
        steam_id64: u64,
        url: String,
    },
    Avatar {
        steam_id64: u64,
        url: String,
    },
    GameBanner {
        app_id: u32,
        capsule_filename: Option<String>,
        icon_hash: String,
    },
    GameCover {
        app_id: u32,
        capsule_filename: Option<String>,
        icon_hash: String,
    },
    AchievementIcon {
        app_id: u32,
        api_name: String,
        url: String,
    },
}

pub(super) fn collect_asset_requests(
    dashboard: &DashboardData,
    mode: crate::config::AchievementMode,
    loaded: &mut HashMap<AssetKey, String>,
) -> Vec<AssetRequest> {
    let mut old = std::mem::take(loaded);
    // Keep screenshots independent of the dashboard refresh cadence.
    old.retain(|key, sig| {
        if matches!(key, AssetKey::Screenshot(_)) {
            loaded.insert(key.clone(), std::mem::take(sig));
            false
        } else {
            true
        }
    });
    let mut seen_banners = HashSet::new();
    let mut seen_covers = HashSet::new();
    let mut requests = Vec::new();

    if !dashboard.profile.avatar_url.trim().is_empty() {
        let key = AssetKey::ProfileAvatar(dashboard.profile.steam_id64);
        if loaded.get(&key).map(String::as_str) != Some(dashboard.profile.avatar_url.as_str()) {
            loaded.insert(key, dashboard.profile.avatar_url.clone());
            requests.push(AssetRequest::ProfileAvatar {
                steam_id64: dashboard.profile.steam_id64,
                url: dashboard.profile.avatar_url.clone(),
            });
        }
    }

    for game in &dashboard.last_3_games {
        if seen_banners.insert(game.app_id) {
            let key = AssetKey::GameBanner(game.app_id);
            let sig = format!("{}:{}", game.app_id, game.icon_hash);
            if loaded.get(&key).map(String::as_str) != Some(sig.as_str()) {
                loaded.insert(key, sig);
                requests.push(AssetRequest::GameBanner {
                    app_id: game.app_id,
                    capsule_filename: game.capsule_filename.clone(),
                    icon_hash: game.icon_hash.clone(),
                });
            }
        }
    }

    if let Some(np) = &dashboard.now_playing
        && seen_banners.insert(np.app_id)
    {
        let key = AssetKey::GameBanner(np.app_id);
        let sig = format!("{}:np", np.app_id);
        if let std::collections::hash_map::Entry::Vacant(e) = loaded.entry(key) {
            e.insert(sig);
            requests.push(AssetRequest::GameBanner {
                app_id: np.app_id,
                capsule_filename: None,
                icon_hash: String::new(),
            });
        }
    }

    for item in dashboard.quick_launch.iter().flatten() {
        if seen_covers.insert(item.app_id) {
            let key = AssetKey::GameCover(item.app_id);
            let sig = format!("{}:{}", item.app_id, item.icon_hash);
            if loaded.get(&key).map(String::as_str) != Some(sig.as_str()) {
                loaded.insert(key, sig);
                requests.push(AssetRequest::GameCover {
                    app_id: item.app_id,
                    capsule_filename: item.capsule_filename.clone(),
                    icon_hash: item.icon_hash.clone(),
                });
            }
        }
    }

    for hl in dashboard
        .achievement_showcase
        .tiles(mode)
        .into_iter()
        .flatten()
    {
        if let Some(url) = &hl.icon_url
            && !url.trim().is_empty()
        {
            let key = AssetKey::AchievementIcon(hl.app_id, hl.api_name.clone());
            if loaded.get(&key).map(String::as_str) != Some(url.as_str()) {
                loaded.insert(key, url.clone());
                requests.push(AssetRequest::AchievementIcon {
                    app_id: hl.app_id,
                    api_name: hl.api_name.clone(),
                    url: url.clone(),
                });
            }
        }
    }

    requests.retain(|r| old.get(&r.key()) != loaded.get(&r.key()));
    requests
}

pub(super) async fn avatars(
    mut rx: watch::Receiver<Option<FriendsListState>>,
    mut visible_rx: watch::Receiver<bool>,
    api: Arc<dyn SteamApi>,
    db: Option<Arc<Mutex<PulseDb>>>,
    tx: mpsc::Sender<WorkerToUiEvent>,
    cb: RepaintCallback,
) {
    let mut loaded = HashMap::new();
    loop {
        if !*visible_rx.borrow_and_update() {
            tokio::select! {
                res = visible_rx.changed() => if res.is_err() { break },
                res = rx.changed() => if res.is_err() { break },
            }
            continue;
        }
        let friends = presence::latest(&rx);
        let mut requests = vec![];
        loaded.retain(|k,_|matches!(&friends,FriendsListState::Loaded{top_friends,..} if top_friends.iter().any(|f|k==&AssetKey::Avatar(f.steam_id64))));
        if let FriendsListState::Loaded { top_friends, .. } = &friends {
            for friend in top_friends {
                if !friend.avatar_url.trim().is_empty() {
                    let key = AssetKey::Avatar(friend.steam_id64);
                    if loaded.get(&key).map(String::as_str) != Some(friend.avatar_url.as_str()) {
                        loaded.insert(key, friend.avatar_url.clone());
                        requests.push(AssetRequest::Avatar {
                            steam_id64: friend.steam_id64,
                            url: friend.avatar_url.clone(),
                        });
                    }
                }
            }
        }

        if !requests.is_empty() {
            fetch_and_decode_assets(
                requests,
                api.clone(),
                db.clone(),
                tx.clone(),
                cb.clone(),
                &mut loaded,
            )
            .await;
        }
        tokio::select! {
            res = rx.changed() => if res.is_err() { break },
            res = visible_rx.changed() => if res.is_err() { break },
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
        }
    }
}

pub(super) async fn fetch_and_decode_assets(
    requests: Vec<AssetRequest>,
    api: Arc<dyn SteamApi>,
    db: Option<Arc<Mutex<PulseDb>>>,
    event_tx: mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: RepaintCallback,
    loaded: &mut HashMap<AssetKey, String>,
) {
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_ASSETS));
    let mut handles = Vec::with_capacity(requests.len());

    for req in requests {
        let sem = Arc::clone(&semaphore);
        let api_c = Arc::clone(&api);
        let db_c = db.clone();
        let tx = event_tx.clone();
        let cb = Arc::clone(&repaint_cb);

        let cache_key = match &req {
            AssetRequest::Avatar { steam_id64, url }
            | AssetRequest::ProfileAvatar { steam_id64, url } => {
                format!("avatar_hd:{steam_id64}:{url}")
            }
            AssetRequest::GameBanner { app_id, .. } => format!("banner_hd_v2:{app_id}"),
            AssetRequest::GameCover { app_id, .. } => format!("cover_hd_v2:{app_id}"),
            AssetRequest::AchievementIcon {
                app_id, api_name, ..
            } => format!("ach_icon:{app_id}:{api_name}"),
        };
        handles.push((
            req.key(),
            cache_key,
            tokio::spawn(async move {
                let Ok(_permit) = sem.acquire().await else {
                    return false;
                };
                match req {
                    AssetRequest::ProfileAvatar { steam_id64, url } => {
                        let cache_key = format!("avatar_hd:{steam_id64}:{url}");
                        let Some(bytes) = fetch_cached_or_download(
                            &cache_key,
                            &url,
                            api_c.as_ref(),
                            db_c.as_ref(),
                        )
                        .await
                        else {
                            return false;
                        };
                        if let Ok(Some((w, h, rgba))) = tokio::task::spawn_blocking(move || {
                            decode_circular_avatar(&bytes, PROFILE_AVATAR_TEXTURE_SIZE)
                        })
                        .await
                        {
                            emit(
                                &tx,
                                &cb,
                                WorkerToUiEvent::AssetLoaded {
                                    key: AssetKey::ProfileAvatar(steam_id64),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            return true;
                        }
                    }
                    AssetRequest::Avatar { steam_id64, url } => {
                        let cache_key = format!("avatar_hd:{steam_id64}:{url}");
                        let Some(bytes) = fetch_cached_or_download(
                            &cache_key,
                            &url,
                            api_c.as_ref(),
                            db_c.as_ref(),
                        )
                        .await
                        else {
                            return false;
                        };
                        if let Ok(Some((w, h, rgba))) = tokio::task::spawn_blocking(move || {
                            decode_circular_avatar(&bytes, FRIEND_AVATAR_TEXTURE_SIZE)
                        })
                        .await
                        {
                            emit(
                                &tx,
                                &cb,
                                WorkerToUiEvent::AssetLoaded {
                                    key: AssetKey::Avatar(steam_id64),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            return true;
                        }
                    }
                    AssetRequest::GameBanner {
                        app_id,
                        capsule_filename,
                        icon_hash,
                    } => {
                        let Some(bytes) = resolve_game_banner_bytes(
                            app_id,
                            capsule_filename.as_deref(),
                            &icon_hash,
                            api_c.as_ref(),
                            db_c.as_ref(),
                        )
                        .await
                        else {
                            return false;
                        };
                        if let Ok(Some((w, h, rgba))) = tokio::task::spawn_blocking(move || {
                            decode_rounded_banner(
                                &bytes,
                                BANNER_TEXTURE_WIDTH,
                                BANNER_TEXTURE_HEIGHT,
                                BANNER_CORNER_RADIUS_PX,
                            )
                        })
                        .await
                        {
                            emit(
                                &tx,
                                &cb,
                                WorkerToUiEvent::AssetLoaded {
                                    key: AssetKey::GameBanner(app_id),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            return true;
                        }
                    }
                    AssetRequest::GameCover {
                        app_id,
                        capsule_filename,
                        icon_hash,
                    } => {
                        let Some(bytes) = resolve_game_cover_bytes(
                            app_id,
                            capsule_filename.as_deref(),
                            &icon_hash,
                            api_c.as_ref(),
                            db_c.as_ref(),
                        )
                        .await
                        else {
                            return false;
                        };
                        if let Ok(Some((w, h, rgba))) = tokio::task::spawn_blocking(move || {
                            decode_rounded_square_cover(
                                &bytes,
                                COVER_TEXTURE_SIZE,
                                COVER_CORNER_RADIUS_PX,
                            )
                        })
                        .await
                        {
                            emit(
                                &tx,
                                &cb,
                                WorkerToUiEvent::AssetLoaded {
                                    key: AssetKey::GameCover(app_id),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            return true;
                        }
                    }
                    AssetRequest::AchievementIcon {
                        app_id,
                        api_name,
                        url,
                    } => {
                        let cache_key = format!("ach_icon:{app_id}:{api_name}");
                        let Some(bytes) = fetch_cached_or_download(
                            &cache_key,
                            &url,
                            api_c.as_ref(),
                            db_c.as_ref(),
                        )
                        .await
                        else {
                            return false;
                        };
                        if let Ok(Some((w, h, rgba))) = tokio::task::spawn_blocking(move || {
                            decode_rounded_square_cover(
                                &bytes,
                                ACH_ICON_TEXTURE_SIZE,
                                ACH_ICON_CORNER_RADIUS_PX,
                            )
                        })
                        .await
                        {
                            emit(
                                &tx,
                                &cb,
                                WorkerToUiEvent::AssetLoaded {
                                    key: AssetKey::AchievementIcon(app_id, api_name),
                                    width: w,
                                    height: h,
                                    rgba,
                                },
                            );
                            return true;
                        }
                    }
                }
                false
            }),
        ));
    }

    for (key, cache_key, handle) in handles {
        if !matches!(handle.await, Ok(true)) {
            loaded.remove(&key);
            if let Some(db) = db.clone() {
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(guard) = db.lock() {
                        let _ = guard.forget_image(&cache_key);
                    }
                })
                .await;
            }
        }
    }
    if let Some(db) = db {
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(guard) = db.lock() {
                let _ = guard.shrink_memory();
            }
        })
        .await;
    }
}

async fn get_cached_image_async(db: Option<&Arc<Mutex<PulseDb>>>, key: String) -> Option<Vec<u8>> {
    let shared = db?.clone();
    let now = Utc::now().timestamp();
    tokio::task::spawn_blocking(move || {
        let guard = shared.lock().ok()?;
        guard
            .get_cached_image(&key, now, DEFAULT_IMAGE_CACHE_TTL_SECS)
            .ok()
            .flatten()
    })
    .await
    .ok()
    .flatten()
}

// Return ownership of the compressed bytes after SQLite has finished borrowing them.
async fn cache_download(
    db: Option<&Arc<Mutex<PulseDb>>>,
    key: String,
    bytes: Vec<u8>,
    content_type: String,
) -> Option<Vec<u8>> {
    let Some(shared) = db.cloned() else {
        return Some(bytes);
    };
    tokio::task::spawn_blocking(move || {
        if let Ok(mut guard) = shared.lock() {
            let _ = guard.put_cached_image(&key, &bytes, &content_type, Utc::now().timestamp());
        }
        bytes
    })
    .await
    .ok()
}

async fn fetch_cached_or_download(
    cache_key: &str,
    url: &str,
    api: &dyn SteamApi,
    db: Option<&Arc<Mutex<PulseDb>>>,
) -> Option<Vec<u8>> {
    if let Some(hit) = get_cached_image_async(db, cache_key.to_owned()).await {
        return Some(hit);
    }
    let (bytes, ct) = api.download_bytes(url).await.ok()?;
    cache_download(db, cache_key.to_owned(), bytes, ct).await
}

async fn resolve_store_fallback_bytes(
    app_id: u32,
    api: &dyn SteamApi,
    db: Option<&Arc<Mutex<PulseDb>>>,
) -> Option<(Vec<u8>, String)> {
    let cached_url = if let Some(shared) = db.cloned() {
        tokio::task::spawn_blocking(move || {
            shared
                .lock()
                .ok()?
                .get_resolved_asset_url(app_id)
                .ok()
                .flatten()
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    let store_url = match cached_url {
        Some(url) => Some(url),
        None => match api.resolve_store_header_image(app_id).await {
            Ok(Some(url)) => {
                if let Some(shared) = db.cloned() {
                    let url_c = url.clone();
                    let now = Utc::now().timestamp();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(mut guard) = shared.lock() {
                            let _ = guard.put_resolved_asset_url(app_id, &url_c, now);
                        }
                    })
                    .await;
                }
                Some(url)
            }
            _ => None,
        },
    };

    if let Some(url) = store_url
        && let Ok(res) = api.download_bytes(&url).await
    {
        return Some(res);
    }
    None
}

/// Resolves HD wide banner artwork (`capsule_616x353` -> `header.jpg` -> Store `appdetails` ->
/// `library_600x900` -> `capsule_filename` -> community `icon_hash`).
pub async fn resolve_game_banner_bytes(
    app_id: u32,
    capsule_filename: Option<&str>,
    icon_hash: &str,
    api: &dyn SteamApi,
    db: Option<&Arc<Mutex<PulseDb>>>,
) -> Option<Vec<u8>> {
    let cache_key = format!("banner_hd_v2:{app_id}");
    if let Some(hit) = get_cached_image_async(db, cache_key.clone()).await {
        return Some(hit);
    }

    let cdn = api.cdn_base_url().trim_end_matches('/');
    let primary = [
        format!("{cdn}/store_item_assets/steam/apps/{app_id}/capsule_616x353.jpg"),
        format!("{cdn}/store_item_assets/steam/apps/{app_id}/header.jpg"),
    ];
    for url in primary {
        if let Ok((bytes, ct)) = api.download_bytes(&url).await {
            return cache_download(db, cache_key, bytes, ct).await;
        }
    }

    if let Some((bytes, ct)) = resolve_store_fallback_bytes(app_id, api, db).await {
        return cache_download(db, cache_key, bytes, ct).await;
    }

    let mut secondary = vec![format!(
        "{cdn}/store_item_assets/steam/apps/{app_id}/library_600x900.jpg"
    )];
    if let Some(capsule) = capsule_filename
        && !capsule.trim().is_empty()
    {
        secondary.push(format!(
            "{cdn}/store_item_assets/steam/apps/{app_id}/{}",
            capsule.trim()
        ));
    }
    let icon_trimmed = icon_hash.trim();
    if !icon_trimmed.is_empty() {
        secondary.push(format!(
            "{cdn}/community_assets/images/apps/{app_id}/{icon_trimmed}.jpg"
        ));
    }

    for url in secondary {
        if let Ok((bytes, ct)) = api.download_bytes(&url).await {
            return cache_download(db, cache_key, bytes, ct).await;
        }
    }

    None
}

/// Resolves HD square Quick Launch artwork preferring high-resolution `library_600x900.jpg`
/// over tiny `capsule_231x87.jpg` thumbnails.
pub async fn resolve_game_cover_bytes(
    app_id: u32,
    capsule_filename: Option<&str>,
    icon_hash: &str,
    api: &dyn SteamApi,
    db: Option<&Arc<Mutex<PulseDb>>>,
) -> Option<Vec<u8>> {
    let cache_key = format!("cover_hd_v2:{app_id}");
    if let Some(hit) = get_cached_image_async(db, cache_key.clone()).await {
        return Some(hit);
    }

    let cdn = api.cdn_base_url().trim_end_matches('/');
    let primary = [
        format!("{cdn}/store_item_assets/steam/apps/{app_id}/library_600x900.jpg"),
        format!("{cdn}/store_item_assets/steam/apps/{app_id}/capsule_616x353.jpg"),
        format!("{cdn}/store_item_assets/steam/apps/{app_id}/header.jpg"),
    ];
    for url in primary {
        if let Ok((bytes, ct)) = api.download_bytes(&url).await {
            return cache_download(db, cache_key, bytes, ct).await;
        }
    }

    if let Some((bytes, ct)) = resolve_store_fallback_bytes(app_id, api, db).await {
        return cache_download(db, cache_key, bytes, ct).await;
    }

    let mut secondary = Vec::new();
    if let Some(capsule) = capsule_filename
        && !capsule.trim().is_empty()
    {
        secondary.push(format!(
            "{cdn}/store_item_assets/steam/apps/{app_id}/{}",
            capsule.trim()
        ));
    }
    let icon_trimmed = icon_hash.trim();
    if !icon_trimmed.is_empty() {
        secondary.push(format!(
            "{cdn}/community_assets/images/apps/{app_id}/{icon_trimmed}.jpg"
        ));
    }

    for url in secondary {
        if let Ok((bytes, ct)) = api.download_bytes(&url).await {
            return cache_download(db, cache_key, bytes, ct).await;
        }
    }

    None
}

/// Decodes image bytes, center-crops to a 1:1 square, and resizes to `size x size` RGBA.
pub fn decode_square_cover(bytes: &[u8], size: u32) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let cropped = smart_crop_square(img);
    let resized = cropped.resize_exact(size, size, FilterType::Lanczos3);
    let rgba = resized.into_rgba8();
    Some((
        rgba.width() as usize,
        rgba.height() as usize,
        rgba.into_raw(),
    ))
}

/// Decodes image bytes, smart-crops to 1:1 square, resizes to `size x size`, and applies a
/// smooth anti-aliased rounded-rectangle alpha mask.
pub fn decode_rounded_square_cover(
    bytes: &[u8],
    size: u32,
    corner_radius_px: f32,
) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let cropped = smart_crop_square(img);
    let mut rgba = cropped
        .resize_exact(size, size, FilterType::Lanczos3)
        .into_rgba8();
    apply_rounded_rect_mask(&mut rgba, corner_radius_px);
    Some((
        rgba.width() as usize,
        rgba.height() as usize,
        rgba.into_raw(),
    ))
}

/// Decodes image bytes, aspect-fill crops to `width x height`, resizes with Lanczos3,
/// and applies a smooth anti-aliased rounded-rectangle alpha mask.
pub fn decode_rounded_banner(
    bytes: &[u8],
    width: u32,
    height: u32,
    corner_radius_px: f32,
) -> Option<(usize, usize, Vec<u8>)> {
    if width == 0 || height == 0 {
        return None;
    }
    let img = image::load_from_memory(bytes).ok()?;
    let cropped = aspect_fill_crop(img, width, height);
    let mut rgba = cropped
        .resize_exact(width, height, FilterType::Lanczos3)
        .into_rgba8();
    apply_rounded_rect_mask(&mut rgba, corner_radius_px);
    Some((
        rgba.width() as usize,
        rgba.height() as usize,
        rgba.into_raw(),
    ))
}

/// Decodes avatar bytes, resizes to `size x size`, and applies a smooth anti-aliased circular mask.
pub fn decode_circular_avatar(bytes: &[u8], size: u32) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let cropped = center_crop_square(img);
    let mut rgba: RgbaImage = cropped
        .resize_exact(size, size, FilterType::Lanczos3)
        .into_rgba8();

    let center = (size as f32) * 0.5;
    let radius = center - 0.5;
    let feather = 1.0_f32;

    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let dx = x as f32 + 0.5 - center;
        let dy = y as f32 + 0.5 - center;
        let dist = (dx * dx + dy * dy).sqrt();
        let coverage = (radius + feather * 0.5 - dist) / feather;
        pixel[3] = (f32::from(pixel[3]) * coverage.clamp(0.0, 1.0)).round() as u8;
    }

    Some((
        rgba.width() as usize,
        rgba.height() as usize,
        rgba.into_raw(),
    ))
}

fn apply_rounded_rect_mask(rgba: &mut RgbaImage, corner_radius_px: f32) {
    let w = rgba.width() as f32;
    let h = rgba.height() as f32;
    let half_w = w * 0.5;
    let half_h = h * 0.5;
    let r = corner_radius_px.min(half_w).min(half_h);
    let feather = 1.1_f32;

    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let px = (x as f32 + 0.5 - half_w).abs();
        let py = (y as f32 + 0.5 - half_h).abs();
        let qx = px - (half_w - r);
        let qy = py - (half_h - r);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        let inside = qx.max(qy).min(0.0);
        let sdf = outside + inside - r;
        let coverage = (0.5 * feather - sdf) / feather;
        pixel[3] = (f32::from(pixel[3]) * coverage.clamp(0.0, 1.0)).round() as u8;
    }
}

fn center_crop_square(img: DynamicImage) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w == h {
        return img;
    }
    let side = w.min(h);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    img.crop_imm(x, y, side, side)
}

/// Top-weighted square crop for tall vertical `600x900` game box art so game logos remain framed.
fn smart_crop_square(img: DynamicImage) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w == h {
        return img;
    }
    let side = w.min(h);
    let x = (w - side) / 2;
    let y = if h > w {
        (h - side) / 4
    } else {
        (h - side) / 2
    };
    img.crop_imm(x, y, side, side)
}

fn aspect_fill_crop(img: DynamicImage, target_w: u32, target_h: u32) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return img;
    }
    let src_aspect = f64::from(w) / f64::from(h);
    let dst_aspect = f64::from(target_w) / f64::from(target_h);
    if (src_aspect - dst_aspect).abs() < 0.01 {
        return img;
    }
    if src_aspect > dst_aspect {
        let crop_w = ((f64::from(h) * dst_aspect).round() as u32).clamp(1, w);
        let x = (w - crop_w) / 2;
        img.crop_imm(x, 0, crop_w, h)
    } else {
        let crop_h = ((f64::from(w) / dst_aspect).round() as u32).clamp(1, h);
        let y = (h - crop_h) / 3;
        img.crop_imm(0, y, w, crop_h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn already_framed_images_reuse_their_pixels() {
        let square = DynamicImage::new_rgba8(184, 184);
        let original = square.as_bytes().as_ptr();
        let avatar = center_crop_square(square);
        assert_eq!(avatar.as_bytes().as_ptr(), original);
        let cover = smart_crop_square(avatar);
        assert_eq!(cover.as_bytes().as_ptr(), original);

        let banner = DynamicImage::new_rgb8(616, 353);
        let original = banner.as_bytes().as_ptr();
        let banner = aspect_fill_crop(banner, 336, 192);
        assert_eq!(banner.as_bytes().as_ptr(), original);
    }

    #[tokio::test]
    async fn cache_returns_the_same_download_buffer() {
        let db = Arc::new(Mutex::new(PulseDb::open_in_memory().unwrap()));
        let bytes = vec![91; 65536];
        let original = bytes.as_ptr();
        let saved = cache_download(Some(&db), "test".into(), bytes, "image/png".into())
            .await
            .unwrap();
        assert_eq!(original, saved.as_ptr());
        assert_eq!(
            get_cached_image_async(Some(&db), "test".into())
                .await
                .unwrap(),
            saved
        );
    }
}
