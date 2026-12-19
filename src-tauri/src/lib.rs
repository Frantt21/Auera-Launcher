// El núcleo (escaneo, APIs, modelo, prefijos, lanzamiento) vive junto al
// backend de Tauri; la interfaz principal es Tauri.
pub mod accent;
pub mod achievements;
pub mod api;
pub mod backdrop;
pub mod config;
pub mod db;
pub mod folders;
pub mod gamepad;
pub mod i18n;
pub mod launch;
pub mod library;
pub mod minecraft;
pub mod model;
pub mod overlay;
pub mod prefix;
pub mod prefs;
pub mod scan;
pub mod screenshots;
pub mod shortcut;
pub mod steam_config;
pub mod vdf;

mod commands;
mod media;
mod service;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;

/// `auera --play <id>` abre el juego directamente: es lo que ejecutan los
/// atajos creados desde las opciones del juego.
pub fn run() {
    let mut args = std::env::args().skip(1);
    let mut play_id = None;
    while let Some(arg) = args.next() {
        if arg == "--play" {
            play_id = args.next();
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .register_uri_scheme_protocol("auera", |_ctx, request| media::respond(&request))
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            let service = service::Service::new(app.handle().clone());
            app.manage(service);
            screenshots::allow_asset_dirs(app.handle());
            service::start_background(app.handle().clone());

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
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(900));
                    let service = handle.state::<service::Service>();
                    if let Err(error) = service.play(&id) {
                        service.toast(error);
                    }
                });
            }

            if let Some(window) = app.get_webview_window("main") {
                let cfg = config::Config::load();
                let size = tauri::LogicalSize::new(
                    cfg.window_size[0].max(1280.0) as f64,
                    cfg.window_size[1].max(800.0) as f64,
                );
                let _ = window.set_size(size);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::library_query,
            commands::game_achievements,
            commands::nav_log,
            commands::system_battery,
            commands::scan,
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
            commands::system_power,
            commands::set_backdrop_view,
            commands::set_banner_background,
            commands::update_game,
            commands::remove_game,
            commands::toggle_favorite,
            commands::create_folder,
            commands::remove_folder,
            commands::folder_add_game,
            commands::folder_remove_game,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
