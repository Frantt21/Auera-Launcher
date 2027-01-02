// El núcleo (escaneo, APIs, modelo, prefijos, lanzamiento) vive junto al
// backend de Tauri; la interfaz principal es Tauri.
pub mod accent;
pub mod autostart;
pub mod achievements;
pub mod api;
pub mod backdrop;
pub mod config;
pub mod db;
pub mod folders;
pub mod gamepad;
pub mod hyprland;
pub mod i18n;
pub mod launch;
pub mod library;
pub mod minecraft;
pub mod model;
pub mod overlay;
mod overlay_menu_blur;
mod overlay_menu_layer;
pub mod overlay_metrics;
pub mod prefix;
pub mod prefs;
pub mod process;
pub mod scan;
pub mod screenshots;
pub mod shortcut;
pub mod steam_config;
pub mod supabase;
pub mod vdf;

mod commands;
mod media;
mod service;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

pub(crate) const OVERLAY_MENU_ARG: &str = "--overlay-menu";
pub(crate) const SCREENSHOT_ARG: &str = "--capture-screenshot";

fn play_id_from_args<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--play" {
            return args.next();
        }
    }
    None
}

fn launch_game_later(app: &AppHandle, id: String) {
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(900));
        let service = handle.state::<service::Service>();
        if let Err(error) = service.play(&id) {
            service.toast(error);
        }
    });
}

/// `auera --play <id>` abre el juego directamente: es lo que ejecutan los
/// atajos creados desde las opciones del juego.
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let play_id = play_id_from_args(args.iter().cloned());
    let from_autostart = args
        .iter()
        .any(|arg| arg == crate::autostart::AUTOSTART_ARG);
    let action_only = args
        .iter()
        .any(|arg| arg == OVERLAY_MENU_ARG || arg == SCREENSHOT_ARG);

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(id) = play_id_from_args(argv.iter().cloned()) {
                launch_game_later(app, id);
            } else if argv.iter().any(|arg| arg == OVERLAY_MENU_ARG) {
                let handle = app.clone();
                std::thread::spawn(move || service::toggle_overlay_menu(&handle));
            } else if argv.iter().any(|arg| arg == SCREENSHOT_ARG) {
                service::Service::capture_screenshot_shortcut(app);
            } else if !argv
                .iter()
                .any(|arg| arg == crate::autostart::AUTOSTART_ARG)
                || config::Config::load().startup_mode == config::StartupMode::Window
            {
                service::show_main_window(app);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(crate::autostart::AUTOSTART_ARG)
                .build(),
        )
        .register_uri_scheme_protocol("auera", |_ctx, request| media::respond(&request))
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.label() == "overlay-menu" {
                    crate::overlay_menu_blur::reset(window.app_handle());
                }
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            if action_only && play_id.is_none() {
                crate::hyprland::release_all();
                app.handle().exit(0);
                return Ok(());
            }
            let service = service::Service::new(app.handle().clone());
            app.manage(service);
            crate::autostart::refresh(app.handle());
            screenshots::allow_asset_dirs(app.handle());
            if let Some(window) = app.get_webview_window("overlay-menu") {
                crate::overlay_menu_layer::prepare(&window);
            }
            service::start_background(app.handle().clone());

            #[cfg(any(target_os = "linux", target_os = "windows"))]
            if let Err(error) = app.deep_link().register_all() {
                app.state::<service::Service>()
                    .log(format!("No se pudo registrar el enlace auera://: {error}"));
            }

            if config::Config::load().gamepad_priority && !steam_config::steam_running() {
                if let Err(error) = steam_config::set_guide_focus(false) {
                    app.state::<service::Service>()
                        .log(format!("No se pudo aplicar la prioridad del mando: {error}"));
                }
            }

            // El launcher se oculta al lanzar un juego y se recupera desde la
            // bandeja del sistema mientras el juego está en primer plano.
            let show = MenuItem::with_id(app, "auera-show", "Mostrar", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "auera-quit", "Salir", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("auera-tray")
                .tooltip("Auera")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if event.id() == "auera-show" {
                        service::show_main_window(app);
                    } else if event.id() == "auera-quit" {
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        service::show_main_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray = tray.icon(icon);
            }
            app.manage(tray.build(app)?);

            if let Some(id) = play_id {
                launch_game_later(app.handle(), id);
            }

            let cfg = config::Config::load();
            crate::hyprland::apply_window_corners(cfg.window_corners);
            if let Some(window) = app.get_webview_window("main") {
                let size = tauri::LogicalSize::new(
                    cfg.window_size[0].max(1280.0) as f64,
                    cfg.window_size[1].max(800.0) as f64,
                );
                let _ = window.set_size(size);
            }
            let show_window =
                !from_autostart || cfg.startup_mode == config::StartupMode::Window;
            if show_window {
                service::show_main_window(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::delete_all_data,
            commands::library_query,
            commands::game_achievements,
            commands::nav_log,
            commands::system_battery,
            commands::scan,
            commands::scan_emulation,
            commands::fetch_art,
            commands::fetch_tiers,
            commands::game_screenshots,
            commands::list_screenshots,
            commands::delete_screenshot,
            commands::open_screenshot_folder,
            commands::art_games,
            commands::art_assets,
            commands::art_backgrounds,
            commands::art_apply,
            commands::art_file,
            commands::compute_size,
            commands::open_path,
            commands::create_shortcut,
            commands::set_proton,
            commands::set_platform,
            commands::create_prefix,
            commands::detect_prefix,
            commands::pick_prefix,
            commands::pick_executable,
            commands::detect_executable,
            commands::clear_game_field,
            commands::add_manual_game,
            commands::play,
            commands::stop_game,
            commands::minecraft_status,
            commands::minecraft_set_settings,
            commands::minecraft_set_version,
            commands::minecraft_refresh,
            commands::minecraft_catalog_cached,
            commands::minecraft_catalog,
            commands::minecraft_install,
            commands::minecraft_repair,
            commands::minecraft_remove_version,
            commands::minecraft_logs,
            commands::minecraft_read_log,
            commands::minecraft_import_skin,
            commands::minecraft_set_skin,
            commands::minecraft_remove_skin,
            commands::minecraft_export_skin,
            commands::minecraft_content,
            commands::accent,
            commands::backdrop,
            commands::refresh_backdrop,
            commands::warm_media,
            commands::set_config,
            commands::set_prefs,
            commands::autostart_enabled,
            commands::set_autostart,
            commands::set_gamepad_priority,
            commands::show_launcher,
            commands::quit_launcher,
            commands::overlay_menu_state,
            commands::hide_overlay_menu,
            commands::overlay_menu_capture,
            commands::overlay_menu_blur,
            commands::system_power,
            commands::set_backdrop_view,
            commands::set_banner_background,
            commands::update_game,
            commands::rename_game,
            commands::remove_game,
            commands::toggle_favorite,
            commands::create_folder,
            commands::remove_folder,
            commands::folder_add_game,
            commands::folder_remove_game,
            commands::cloud_status,
            commands::cloud_sign_in,
            commands::cloud_sign_up,
            commands::cloud_sign_out,
            commands::cloud_sync,
            commands::cloud_complete_auth,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(
                event,
                tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
            ) {
                if let Some(service) = app.try_state::<service::Service>() {
                    service.shutdown_game_on_exit();
                    service.clear_presence_before_exit();
                }
                crate::hyprland::release_all();
            }
        });
}
