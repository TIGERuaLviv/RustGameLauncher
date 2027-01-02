#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod updates;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tracing::warn;
use tracing_subscriber::EnvFilter;

use steam_pulse::api::{
    DEFAULT_STEAM_API_BASE_URL, DEFAULT_STEAM_CDN_BASE_URL, DEFAULT_STEAM_STORE_BASE_URL,
    HttpSteamApi,
};
use steam_pulse::app::{AppDependencies, SteamPulseApp};
use steam_pulse::config::{
    CONFIG_FILE_NAME, LayoutMode, MIN_DOCK_WIDTH, MIN_WINDOW_HEIGHT, compute_window_size,
    default_data_dir, load_config, redact_secret,
};
use steam_pulse::db::PulseDb;
use steam_pulse::platform::{default_autostart_manager, default_window_platform};
use steam_pulse::steam_links::OsLinkOpener;
use steam_pulse::sw2d::RendererBackend;
use steam_pulse::tray::{MockTrayController, SystemTrayController, TrayController};
use steam_pulse::worker::perform_sync_once;
use steam_pulse::{APP_NAME, APP_VERSION};

const DB_FILE_NAME: &str = "steam_pulse.db";

#[derive(Debug, Default)]
struct CliArgs {
    demo: bool,
    mock_api_url: Option<String>,
    mock_store_url: Option<String>,
    mock_cdn_url: Option<String>,
    config_dir: Option<PathBuf>,
    renderer: Option<String>,
    no_tray: bool,
    minimized: bool,
    sync_once: bool,
    version: bool,
    help: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut out = CliArgs::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--demo" => out.demo = true,
            "--no-tray" => out.no_tray = true,
            "--minimized" => out.minimized = true,
            "--sync-once" => out.sync_once = true,
            "--version" | "-V" => out.version = true,
            "--help" | "-h" => out.help = true,
            "--mock-api-url" => {
                out.mock_api_url = Some(it.next().ok_or("--mock-api-url requires a URL")?);
            }
            "--mock-store-url" => {
                out.mock_store_url = Some(it.next().ok_or("--mock-store-url requires a URL")?);
            }
            "--mock-cdn-url" => {
                out.mock_cdn_url = Some(it.next().ok_or("--mock-cdn-url requires a URL")?);
            }
            "--config-dir" => {
                let p = it.next().ok_or("--config-dir requires a path")?;
                out.config_dir = Some(PathBuf::from(p));
            }
            "--renderer" => {
                out.renderer = Some(it.next().ok_or("--renderer requires 'glow' or 'sw2d'")?);
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    Ok(out)
}

fn print_help() {
    println!(
        "{APP_NAME} {APP_VERSION}
Usage: steam-pulse [OPTIONS]

Options:
  --demo                    Start in offline Demo Mode (no Steam API calls)
  --config-dir <PATH>       Override config/database directory
  --mock-api-url <URL>      Override Steam Web API base URL
  --mock-store-url <URL>    Override Steam Store API base URL
  --mock-cdn-url <URL>      Override Steam CDN base URL
  --renderer <glow|sw2d>    Select rendering backend (default: glow; env: STEAM_PULSE_RENDERER)
  --no-tray                 Disable system tray icon
  --minimized               Start hidden to system tray
  --sync-once               Run a single headless sync, print JSON, and exit
  -V, --version             Print version and exit
  -h, --help                Show this help text"
    );
}

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    {
        if let Some(pid) = std::env::var("STEAM_PULSE_RESTART_PARENT")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        {
            use windows_sys::Win32::{
                Foundation::CloseHandle,
                System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
            };
            // SAFETY: the handle is used only for a bounded wait and closed once.
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
                if !h.is_null() {
                    WaitForSingleObject(h, 5000);
                    CloseHandle(h);
                }
            }
        }
        updates::cleanup_old_backups();
    }
    let args = match parse_args() {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };

    if args.version {
        println!("{APP_NAME} {APP_VERSION}");
        return Ok(());
    }
    if args.help {
        print_help();
        return Ok(());
    }

    let env_renderer = std::env::var("STEAM_PULSE_RENDERER").ok();
    let renderer_backend =
        match RendererBackend::resolve(args.renderer.as_deref(), env_renderer.as_deref()) {
            Ok(backend) => backend,
            Err(err) => {
                eprintln!("error: {err}");
                std::process::exit(2);
            }
        };

    if cfg!(debug_assertions) || args.sync_once || std::env::var_os("RUST_LOG").is_some() {
        let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_env_filter(filter)
            .try_init();
    }

    let data_dir = args.config_dir.unwrap_or_else(default_data_dir);
    let config_path = data_dir.join(CONFIG_FILE_NAME);
    let db_path = data_dir.join(DB_FILE_NAME);

    #[cfg(windows)]
    let production = !args.demo
        && !args.sync_once
        && args.mock_api_url.is_none()
        && args.mock_store_url.is_none()
        && args.mock_cdn_url.is_none();
    let api_base = args
        .mock_api_url
        .unwrap_or_else(|| DEFAULT_STEAM_API_BASE_URL.to_owned());
    let store_base = args
        .mock_store_url
        .unwrap_or_else(|| DEFAULT_STEAM_STORE_BASE_URL.to_owned());
    let cdn_base = args
        .mock_cdn_url
        .unwrap_or_else(|| DEFAULT_STEAM_CDN_BASE_URL.to_owned());

    let api = match HttpSteamApi::with_base_urls(api_base, store_base, cdn_base) {
        Ok(client) => Arc::new(client),
        Err(err) => {
            eprintln!("error: failed to initialize HTTP client: {err}");
            std::process::exit(1);
        }
    };

    if args.sync_once {
        let cfg = match load_config(&config_path) {
            Ok(c) => c,
            Err(err) => {
                eprintln!("error: failed to load config: {err}");
                std::process::exit(1);
            }
        };
        let secret = cfg.steam_api_key.clone();
        let db = match PulseDb::open(&db_path) {
            Ok(d) => Some(Arc::new(Mutex::new(d))),
            Err(err) => {
                eprintln!("error: failed to open database: {err}");
                std::process::exit(1);
            }
        };
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(err) => {
                eprintln!("error: failed to create async runtime: {err}");
                std::process::exit(1);
            }
        };
        match rt.block_on(perform_sync_once(&cfg, api.as_ref(), db.as_ref())) {
            Ok((dashboard, _warnings)) => match serde_json::to_string_pretty(&dashboard) {
                Ok(json) => {
                    println!("{json}");
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("error: failed to serialize dashboard JSON: {err}");
                    std::process::exit(1);
                }
            },
            Err(err) => {
                eprintln!("error: {}", redact_secret(&err.to_string(), &secret));
                std::process::exit(1);
            }
        }
    }

    let startup_cfg = load_config(&config_path).unwrap_or_default().normalized();
    let scale = f32::from(startup_cfg.widget_scale_percent) / 100.0;
    let (initial_w, initial_h) = compute_window_size(&startup_cfg);
    let min_size = if startup_cfg.layout_mode == LayoutMode::HorizontalDock {
        [MIN_DOCK_WIDTH * scale, initial_h * scale]
    } else {
        [initial_w * scale, MIN_WINDOW_HEIGHT * scale]
    };

    let build_params = AppBuildParams {
        config_path,
        db_path,
        api,
        startup_cfg: startup_cfg.clone(),
        renderer_arg: args.renderer,
        no_tray: args.no_tray,
        start_in_demo: args.demo,
        start_minimized: args.minimized,
        #[cfg(windows)]
        production,
    };

    if renderer_backend == RendererBackend::Sw2d {
        #[cfg(windows)]
        {
            let launch = steam_pulse::sw2d::win_host::Sw2dLaunchConfig {
                title: APP_NAME.to_owned(),
                initial_inner_size: [initial_w * scale, initial_h * scale],
                initial_pos: startup_cfg.window_pos,
                show_in_taskbar: startup_cfg.show_in_taskbar,
                start_minimized: args.minimized,
            };
            let sw_params = build_params.clone();
            match steam_pulse::sw2d::win_host::run(launch, move |egui_ctx| {
                build_app(egui_ctx, sw_params)
            }) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    warn!("sw2d renderer failed to initialize, falling back to Glow: {err}");
                }
            }
        }
        #[cfg(not(windows))]
        {
            warn!("sw2d window host is only available on Windows; falling back to Glow renderer");
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size([initial_w * scale, initial_h * scale])
        .with_min_inner_size(min_size)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(startup_cfg.show_in_taskbar)
        .with_visible(!args.minimized);
    if let Some([x, y]) = startup_cfg.window_pos {
        viewport = viewport.with_position([x as f32, y as f32]);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        system_font_fallback: false,
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        native_options,
        Box::new(move |cc| Ok(Box::new(build_app(&cc.egui_ctx, build_params)))),
    )
}

#[derive(Clone)]
struct AppBuildParams {
    config_path: PathBuf,
    db_path: PathBuf,
    api: Arc<HttpSteamApi>,
    startup_cfg: steam_pulse::config::AppConfig,
    renderer_arg: Option<String>,
    no_tray: bool,
    start_in_demo: bool,
    start_minimized: bool,
    #[cfg(windows)]
    production: bool,
}

fn build_app(egui_ctx: &egui::Context, params: AppBuildParams) -> SteamPulseApp {
    let initial_cfg = params.startup_cfg;
    let tray: Box<dyn TrayController> = if params.no_tray {
        Box::new(MockTrayController::new())
    } else {
        let repaint_ctx = egui_ctx.clone();
        let repaint_cb = Arc::new(move || repaint_ctx.request_repaint());
        match SystemTrayController::new(
            !params.start_minimized,
            initial_cfg.window_pin_mode,
            initial_cfg.layout_mode,
            initial_cfg.language,
            repaint_cb,
        ) {
            Ok(ctrl) => Box::new(ctrl),
            Err(err) => {
                warn!("System tray unavailable, continuing without tray: {err}");
                Box::new(MockTrayController::new())
            }
        }
    };

    #[cfg(windows)]
    let update_client = steam_pulse::api::SteamApi::http_client(params.api.as_ref());
    let deps = AppDependencies {
        config_path: params.config_path,
        db_path: params.db_path,
        api: params.api,
        link_opener: Arc::new(OsLinkOpener::new()),
        autostart: default_autostart_manager(),
        platform: default_window_platform(),
        tray,
        start_in_demo: params.start_in_demo,
        start_minimized: params.start_minimized,
        no_tray: params.no_tray,
    };

    let app = SteamPulseApp::new(egui_ctx, deps).with_renderer_arg(params.renderer_arg);
    #[cfg(windows)]
    if params.production && initial_cfg.auto_update {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = egui_ctx.clone();
        if let (Some(rt), Some(client)) = (app.worker_runtime_handle(), update_client) {
            rt.spawn(async move {
                match updates::check_async(client).await {
                    Ok(Some(update)) => {
                        if tx.send(update).is_ok() {
                            ctx.request_repaint();
                        }
                    }
                    Ok(None) => {}
                    Err(err) => warn!("Update check failed: {err}"),
                }
            });
        } else {
            std::thread::spawn(move || match updates::check() {
                Ok(Some(update)) => {
                    if tx.send(update).is_ok() {
                        ctx.request_repaint();
                    }
                }
                Ok(None) => {}
                Err(err) => warn!("Update check failed: {err}"),
            });
        }
        return app.with_updates(rx);
    }
    app
}
