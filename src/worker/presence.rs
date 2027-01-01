use super::*;

pub(super) fn latest(rx: &watch::Receiver<Option<FriendsListState>>) -> FriendsListState {
    rx.borrow()
        .clone()
        .unwrap_or_else(|| FriendsListState::Unavailable(String::new()))
}

pub(super) fn poll_delay(
    cfg: &AppConfig,
    visible: bool,
    gaming: bool,
    private: bool,
) -> Option<Duration> {
    let wants_notifications =
        cfg.notify_enabled && (cfg.notify_friend_online || cfg.notify_friend_in_game);
    if !cfg.show_friends_block && !wants_notifications {
        return None;
    }
    if visible {
        return Some(Duration::from_secs(if private { 60 } else { 3 }));
    }
    if !wants_notifications {
        return None;
    }
    if private {
        return Some(Duration::from_secs(60));
    }
    Some(Duration::from_secs(if gaming { 30 } else { 20 }))
}

#[derive(Default)]
struct PresenceNotifyState {
    baseline_ready: bool,
    prev: HashMap<u64, (bool, Option<u32>)>,
    next: HashMap<u64, (bool, Option<u32>)>,
}

impl PresenceNotifyState {
    fn reset(&mut self) {
        self.baseline_ready = false;
        self.prev.clear();
        self.prev.shrink_to_fit();
        self.next.clear();
        self.next.shrink_to_fit();
    }
}

pub(super) async fn poll(
    mut configs: watch::Receiver<AppConfig>,
    latest: watch::Sender<Option<FriendsListState>>,
    api: Arc<dyn SteamApi>,
    signals: WorkerSignals,
    tx: mpsc::Sender<WorkerToUiEvent>,
    cb: RepaintCallback,
) {
    let mut state = PresenceNotifyState::default();
    let mut active_creds: Option<(String, String)> = None;
    let mut cfg = configs.borrow_and_update().clone();
    let mut backoff = 3;
    loop {
        if configs.has_changed().unwrap_or(false) {
            cfg = configs.borrow_and_update().clone();
        }
        if !cfg.is_configured() {
            state.reset();
            active_creds = None;
            latest.send_replace(None);
            backoff = 3;
            tokio::select! {
                changed = configs.changed() => if changed.is_err() { break },
                _ = signals.wake.notified() => {},
            }
            continue;
        }
        let creds = (cfg.steam_id64.clone(), cfg.steam_api_key.clone());
        if active_creds.as_ref() != Some(&creds) {
            state.reset();
            latest.send_replace(None);
            active_creds = Some(creds);
            backoff = 3;
        }
        if poll_delay(
            &cfg,
            signals.visible.load(std::sync::atomic::Ordering::Relaxed),
            signals.gaming.load(std::sync::atomic::Ordering::Relaxed),
            false,
        )
        .is_none()
        {
            tokio::select! {
                changed = configs.changed() => if changed.is_err() { break },
                _ = signals.wake.notified() => {},
            }
            continue;
        }
        let Ok(sid) = cfg.parsed_steam_id64() else {
            tokio::select! {
                changed = configs.changed() => if changed.is_err() { break },
                _ = signals.wake.notified() => {},
            }
            continue;
        };
        let result = tokio::select! {
            r = api.fetch_friends(&cfg.steam_api_key, sid) => r,
            changed = configs.changed() => { if changed.is_err() { break } continue }
        };
        let next_delay = match result {
            Ok(friends) => {
                backoff = 3;
                let private = matches!(friends, FriendsListState::Private);
                // Detect transitions before limiting the visible list. Reordering the first
                // rows must never turn an already-online contact into a new login.
                notify(&cfg, &friends, &mut state, &tx, &cb);
                let friends = normalize_friends_state(friends);
                if latest.borrow().as_ref() != Some(&friends) {
                    latest.send_replace(Some(friends.clone()));
                    emit(&tx, &cb, WorkerToUiEvent::FriendsUpdated(friends));
                }
                poll_delay(
                    &cfg,
                    signals.visible.load(std::sync::atomic::Ordering::Relaxed),
                    signals.gaming.load(std::sync::atomic::Ordering::Relaxed),
                    private,
                )
            }
            Err(SteamApiError::RateLimited { retry_after_secs }) => {
                Some(Duration::from_secs(retry_after_secs.unwrap_or(60).max(1)))
            }
            Err(SteamApiError::InvalidApiKey) => Some(Duration::from_secs(300)),
            Err(_) => {
                backoff = (backoff * 2).min(120);
                Some(Duration::from_secs(backoff))
            }
        };
        match next_delay {
            Some(delay) => {
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {},
                    changed = configs.changed() => if changed.is_err() { break },
                    _ = signals.wake.notified() => {},
                }
            }
            None => {
                tokio::select! {
                    changed = configs.changed() => if changed.is_err() { break },
                    _ = signals.wake.notified() => {},
                }
            }
        }
    }
}
fn notify(
    cfg: &AppConfig,
    friends: &FriendsListState,
    sync_state: &mut PresenceNotifyState,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
) {
    let text = UiText::for_lang(cfg.language);
    sync_state.next.clear();

    if let FriendsListState::Loaded { top_friends, .. } = friends {
        for f in top_friends {
            let online = f.is_online();
            let game_id = f.current_game_id;
            sync_state.next.insert(f.steam_id64, (online, game_id));

            if !sync_state.baseline_ready || !cfg.notify_enabled {
                continue;
            }
            if cfg.notify_favorites_only && !cfg.favorite_friend_ids.contains(&f.steam_id64) {
                continue;
            }

            let prev = sync_state
                .prev
                .get(&f.steam_id64)
                .copied()
                .unwrap_or((false, None));

            if cfg.notify_friend_in_game
                && let Some(gid) = game_id
                && prev.1 != Some(gid)
            {
                let game_label = f
                    .current_game_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Steam");
                emit(
                    event_tx,
                    repaint_cb,
                    WorkerToUiEvent::Notification(DesktopNotification {
                        title: text.notif_friend_playing_title.to_owned(),
                        body: format!("{} — {game_label}", f.persona_name),
                    }),
                );
            } else if cfg.notify_friend_online && online && !prev.0 {
                emit(
                    event_tx,
                    repaint_cb,
                    WorkerToUiEvent::Notification(DesktopNotification {
                        title: text.notif_friend_online_title.to_owned(),
                        body: f.persona_name.clone(),
                    }),
                );
            }
        }
    }

    std::mem::swap(&mut sync_state.prev, &mut sync_state.next);
    sync_state.baseline_ready = matches!(friends, FriendsListState::Loaded { .. });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_cfg() -> AppConfig {
        AppConfig {
            show_friends_block: true,
            notify_enabled: true,
            notify_friend_online: true,
            notify_friend_in_game: true,
            ..Default::default()
        }
    }

    #[test]
    fn poll_delay_adapts_to_visibility_gaming_privacy_and_settings() {
        let mut cfg = base_cfg();
        assert_eq!(poll_delay(&cfg, true, false, false), Some(Duration::from_secs(3)));
        assert_eq!(poll_delay(&cfg, true, true, false), Some(Duration::from_secs(3)));
        assert_eq!(poll_delay(&cfg, true, true, true), Some(Duration::from_secs(60)));
        assert_eq!(poll_delay(&cfg, false, true, false), Some(Duration::from_secs(30)));
        assert_eq!(poll_delay(&cfg, false, false, false), Some(Duration::from_secs(20)));
        assert_eq!(poll_delay(&cfg, true, false, true), Some(Duration::from_secs(60)));

        cfg.notify_enabled = false;
        assert_eq!(poll_delay(&cfg, false, false, false), None);
        assert_eq!(poll_delay(&cfg, false, true, false), None);
        assert_eq!(poll_delay(&cfg, true, false, false), Some(Duration::from_secs(3)));
        assert_eq!(poll_delay(&cfg, true, true, false), Some(Duration::from_secs(3)));

        cfg.show_friends_block = false;
        assert_eq!(poll_delay(&cfg, true, false, false), None);
        assert_eq!(poll_delay(&cfg, false, true, true), None);

        cfg.notify_enabled = true;
        cfg.notify_friend_online = false;
        cfg.notify_friend_in_game = false;
        assert_eq!(poll_delay(&cfg, true, false, false), None);

        cfg.notify_friend_in_game = true;
        assert_eq!(poll_delay(&cfg, false, false, false), Some(Duration::from_secs(20)));
    }
}
