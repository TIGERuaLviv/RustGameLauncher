use super::{UiIntent, UiState};
use crate::epic::Game;
use egui::{Color32, Rect, Role, Sense, WidgetInfo};
use std::sync::{Arc, OnceLock};

#[derive(Default, Clone)]
pub struct Library {
    pub ready: Option<Arc<OnceLock<Vec<Game>>>>,
    icons: Arc<std::sync::Mutex<std::collections::HashMap<String, Option<egui::TextureHandle>>>>,
    runtime: Option<tokio::runtime::Handle>,
    active_icon_jobs: Arc<std::sync::atomic::AtomicUsize>,
}

const MAX_CONCURRENT_EPIC_ICONS: usize = 2;

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Epic")
            .field("count", &self.games().len())
            .finish()
    }
}

impl Library {
    pub fn set_runtime_handle(&mut self, handle: Option<tokio::runtime::Handle>) {
        self.runtime = handle;
    }

    pub fn scan(&mut self, ctx: &egui::Context) {
        if self.ready.is_some() {
            return;
        }
        let result = Arc::new(OnceLock::new());
        self.ready = Some(result.clone());
        let ctx = ctx.clone();
        if let Some(handle) = &self.runtime {
            handle.spawn_blocking(move || {
                let _ = result.set(crate::epic::installed());
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                ctx.request_repaint_of(super::settings::settings_viewport_id());
            });
        } else {
            std::thread::spawn(move || {
                let _ = result.set(crate::epic::installed());
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                ctx.request_repaint_of(super::settings::settings_viewport_id());
            });
        }
    }
    pub fn games(&self) -> &[Game] {
        self.ready
            .as_ref()
            .and_then(|r| r.get())
            .map_or(&[], Vec::as_slice)
    }
    fn texture(&self, ctx: &egui::Context, game: &Game) -> Option<egui::TextureHandle> {
        let mut icons = self.icons.lock().ok()?;
        if let Some(tex) = icons.get(&game.id) {
            return tex.clone();
        }
        if icons.len() >= crate::config::QUICK_LAUNCH_SLOT_COUNT + crate::config::MAX_PINNED_GAMES {
            icons.clear();
        }
        let prev = self
            .active_icon_jobs
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if prev >= MAX_CONCURRENT_EPIC_ICONS {
            self.active_icon_jobs
                .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            return None;
        }
        icons.insert(game.id.clone(), None);
        drop(icons);
        let cache = self.icons.clone();
        let active = self.active_icon_jobs.clone();
        let ctx = ctx.clone();
        let game = game.clone();
        let job = move || {
            struct ActiveGuard(Arc<std::sync::atomic::AtomicUsize>);
            impl Drop for ActiveGuard {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                }
            }
            let _guard = ActiveGuard(active);
            let loaded = crate::epic::icon(&game.executable).map(|image| {
                ctx.load_texture(
                    format!("epic-{}", game.id),
                    image,
                    egui::TextureOptions {
                        mipmap_mode: Some(egui::TextureFilter::Linear),
                        ..egui::TextureOptions::LINEAR
                    },
                )
            });
            if let Ok(mut map) = cache.lock()
                && let Some(tex) = loaded
                && let Some(slot) = map.get_mut(&game.id)
            {
                *slot = Some(tex);
            }
            ctx.request_repaint();
        };
        if let Some(handle) = &self.runtime {
            handle.spawn_blocking(job);
        } else {
            std::thread::spawn(job);
        }
        None
    }
}

pub fn tile(
    ui: &mut egui::Ui,
    state: &UiState,
    idx: usize,
    rect: Rect,
    intents: &mut Vec<UiIntent>,
) -> bool {
    let cfg = state.effective_config();
    if !cfg.epic_enabled || state.demo_mode {
        return false;
    }
    let Some(id) = cfg.epic_slots.get(idx).filter(|id| !id.is_empty()) else {
        return false;
    };
    render_entry(ui, state, id, idx, rect, false, intents);
    true
}
pub fn pinned(
    ui: &mut egui::Ui,
    state: &UiState,
    idx: usize,
    width: f32,
    height: f32,
    intents: &mut Vec<UiIntent>,
) -> bool {
    let cfg = state.effective_config();
    if !cfg.epic_enabled
        || state.demo_mode
        || cfg.games_display_source != crate::config::GamesDisplaySource::Pinned
    {
        return false;
    }
    let Some(id) = cfg.epic_pinned.get(idx).filter(|v| !v.is_empty()) else {
        return false;
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    super::theme::draw_liquid_glass_card(
        ui.painter(),
        rect,
        16,
        0.,
        cfg.widget_style,
        state.native_dwm_blur_active,
        cfg.glass_transparency_percent,
    );
    render_entry(ui, state, id, idx, rect, true, intents);
    true
}

fn render_entry(
    ui: &mut egui::Ui,
    state: &UiState,
    id: &str,
    idx: usize,
    rect: Rect,
    pinned: bool,
    intents: &mut Vec<UiIntent>,
) {
    let cfg = state.effective_config();
    let lib = &state.settings_draft.epic;
    let game = lib.games().iter().find(|g| g.id == id);
    let uk = cfg.language == crate::config::Language::Ukrainian;
    let name = game.map_or(
        if uk {
            "Гра недоступна · Перевір налаштування"
        } else {
            "Game unavailable · Check settings"
        },
        |g| g.title.as_str(),
    );
    let resp = ui.interact(
        rect,
        ui.scope_id().with(("epic", pinned, idx)),
        Sense::click(),
    );
    let label = format!("Epic Games · {name}");
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, game.is_some(), label.clone()));
    let scale = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered() && game.is_some(), 0.13);
    let rect = if pinned {
        let p = ui.painter();
        let x = rect.left() + 68.;
        let g = p.layout_job(super::theme::singleline_layout_job(
            name,
            egui::FontId::proportional(14.),
            Color32::WHITE,
            rect.width() - 82.,
        ));
        p.galley(egui::pos2(x, rect.center().y - 18.), g, Color32::WHITE);
        p.text(
            egui::pos2(x, rect.center().y + 10.),
            egui::Align2::LEFT_CENTER,
            "Epic Games",
            egui::FontId::proportional(11.),
            super::theme::Palette::INFO_TEXT,
        );
        Rect::from_center_size(
            egui::pos2(rect.left() + 33., rect.center().y),
            egui::Vec2::splat(46.),
        )
    } else {
        rect
    }
    .expand(1.5 * scale);
    if let Some(tex) = game.and_then(|g| lib.texture(ui.ctx(), g)) {
        ui.painter()
            .rect_filled(rect, 10, Color32::from_rgb(28, 33, 46));
        egui::Image::new(&tex).corner_radius(10).paint_at(ui, rect);
    } else {
        super::theme::draw_monogram_tile(
            ui.painter(),
            rect,
            10,
            game.map_or("Epic", |g| &g.title),
            idx as u32,
        );
    }
    let pill = Rect::from_min_size(
        rect.left_bottom() + egui::vec2(1., -13.),
        egui::vec2(27., 13.),
    );
    ui.painter()
        .rect_filled(pill, 5, Color32::from_black_alpha(232));
    ui.painter().text(
        pill.center(),
        egui::Align2::CENTER_CENTER,
        "EPIC",
        egui::FontId::proportional(8.),
        Color32::WHITE,
    );
    if resp.clicked() && game.is_some() {
        intents.push(UiIntent::LaunchEpic(id.to_owned()));
    }
    resp.on_hover_text(label);
}
