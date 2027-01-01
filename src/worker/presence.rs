use super::*;

pub(super) fn latest(rx: &watch::Receiver<Option<FriendsListState>>) -> FriendsListState {
    rx.borrow()
        .clone()
        .unwrap_or_else(|| FriendsListState::Unavailable(String::new()))
}

pub(super) async fn poll(
    mut configs: watch::Receiver<AppConfig>,
    latest: watch::Sender<Option<FriendsListState>>,
    api: Arc<dyn SteamApi>,
    tx: mpsc::Sender<WorkerToUiEvent>,
    cb: RepaintCallback,
) {
    let mut state = WorkerSyncState::default();
    let mut backoff = 3;
    loop {
        let cfg = configs.borrow_and_update().clone();
        if !cfg.is_configured() {
            if configs.changed().await.is_err() {
                break;
            }
            continue;
        }
        let sid = cfg.parsed_steam_id64().unwrap();
        let result = tokio::select! {
            r=api.fetch_friends(&cfg.steam_api_key,sid)=>r,
            changed=configs.changed()=>{if changed.is_err(){break}continue}
        };
        let delay = match result {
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
                if private { 60 } else { 3 }
            }
            Err(SteamApiError::RateLimited { retry_after_secs }) => {
                retry_after_secs.unwrap_or(60).max(1)
            }
            Err(SteamApiError::InvalidApiKey) => 300,
            Err(_) => {
                backoff = (backoff * 2).min(120);
                backoff
            }
        };
        tokio::select! {
            _=tokio::time::sleep(Duration::from_secs(delay))=>{},
            changed=configs.changed()=>if changed.is_err(){break}
        }
    }
}
fn notify(
    cfg: &AppConfig,
    friends: &FriendsListState,
    sync_state: &mut WorkerSyncState,
    event_tx: &mpsc::Sender<WorkerToUiEvent>,
    repaint_cb: &RepaintCallback,
) {
    let text = UiText::for_lang(cfg.language);
    let mut current_friends: HashMap<u64, (bool, Option<u32>)> = HashMap::new();

    if let FriendsListState::Loaded { top_friends, .. } = friends {
        for f in top_friends {
            let online = f.is_online();
            let game_id = f.current_game_id;
            current_friends.insert(f.steam_id64, (online, game_id));

            if !sync_state.baseline_notifications_ready || !cfg.notify_enabled {
                continue;
            }
            if cfg.notify_favorites_only && !cfg.favorite_friend_ids.contains(&f.steam_id64) {
                continue;
            }

            let prev = sync_state
                .prev_friend_presence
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

    sync_state.prev_friend_presence = current_friends;
    sync_state.baseline_notifications_ready = matches!(friends, FriendsListState::Loaded { .. });
}
