use tauri::{AppHandle, Manager, State};
use crate::accent::Rgb;
use crate::config::Config;
use crate::db::GameQuery;
use crate::folders::Folder;
use crate::minecraft::{
    self, content::ContentItem, CatalogEntry, InstallRequest, LogEntry, MinecraftSettings,
    MinecraftStatus,
};
use crate::model::Game;
use crate::prefix::Proton;
use crate::prefs::Prefs;
use crate::service::{self, Service};
use crate::supabase::{AuthCallbackOutcome, CloudStatus, SignUpOutcome};

#[derive(serde::Serialize)]
pub struct Bootstrap {
    pub cfg: Config,
    pub prefs: Prefs,
    pub games: Vec<Game>,
    pub folders: Vec<Folder>,
    pub protons: Vec<Proton>,
    pub data_dir: String,
    pub media_base: String,
    pub busy: service::Busy,
    pub running: Option<service::RunningGame>,
    pub log: Vec<String>,
    pub accents: std::collections::HashMap<String, Rgb>,
    pub os: String,
    pub hyprland: bool,
    pub minecraft: MinecraftStatus,
    pub cloud: CloudStatus,
}

#[derive(serde::Serialize)]
pub struct OverlayMenuState {
    pub cfg: Config,
    pub running: Option<service::RunningGame>,
    pub game: Option<Game>,
    pub media_base: String,
}

#[derive(serde::Serialize)]
pub struct SystemBattery {
    pub percent: Option<u8>,
    pub state: String,
}

#[tauri::command]
pub fn system_battery() -> Option<SystemBattery> {
    system_battery_info()
}

#[cfg(target_os = "linux")]
fn system_battery_info() -> Option<SystemBattery> {
    let entries = std::fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !name.starts_with("bat") {
            continue;
        }
        let dir = entry.path();
        let percent = std::fs::read_to_string(dir.join("capacity"))
            .ok()
            .and_then(|value| value.trim().parse::<u8>().ok());
        let state = std::fs::read_to_string(dir.join("status"))
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let state = match state.as_str() {
            "charging" => "charging",
            "full" => "charged",
            "discharging" => "discharging",
            _ => "unknown",
        };
        return Some(SystemBattery {
            percent,
            state: state.to_string(),
        });
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn system_battery_info() -> Option<SystemBattery> {
    None
}

#[tauri::command]
pub fn bootstrap(state: State<Service>) -> Bootstrap {
    Bootstrap {
        cfg: state.cfg(),
        prefs: state.prefs(),
        games: state.games(),
        folders: state.folders(),
        protons: state.protons.clone(),
        data_dir: crate::config::data_dir().to_string_lossy().to_string(),
        media_base: crate::media::base().to_string(),
        busy: state.busy(),
        running: state.running(),
        log: state.log.lock().unwrap().clone(),
        accents: state.accent_map(),
        os: std::env::consts::OS.to_string(),
        hyprland: crate::hyprland::available(),
        minecraft: state.minecraft_status(),
        cloud: state.cloud_status(),
    }
}

#[tauri::command]
pub fn overlay_menu_state(state: State<Service>) -> OverlayMenuState {
    let running = state.running();
    let game = running
        .as_ref()
        .and_then(|current| state.library.lock().unwrap().get(&current.id).cloned());
    OverlayMenuState {
        cfg: state.cfg(),
        running,
        game,
        media_base: crate::media::base().to_string(),
    }
}

/// Borra la base de datos local y los JSON de configuración, caché y sesión.
#[tauri::command]
pub async fn delete_all_data(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Service>().delete_all_data()
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn game_achievements(
    state: State<Service>,
    id: String,
) -> Result<Option<crate::achievements::Achievements>, String> {
    let game = state
        .library
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| "Juego no encontrado".to_string())?;
    let lang = state.cfg.lock().unwrap().lang;
    let cached = crate::achievements::app_id_for(&game)
        .and_then(|app_id| state.db.load_achievements(app_id).ok().flatten());
    match crate::achievements::for_game(&game, lang) {
        Some(achievements) => {
            let _ = state.db.save_achievements(&achievements);
            Ok(Some(achievements))
        }
        None => Ok(cached),
    }
}

#[tauri::command]
pub fn library_query(state: State<Service>, mut query: GameQuery) -> Result<Vec<Game>, String> {
    {
        let cfg = state.cfg.lock().unwrap();
        query.include_minecraft = cfg.minecraft_enabled;
        query.include_dolphin = cfg.dolphin_enabled;
        query.include_pcsx2 = cfg.pcsx2_enabled;
    }
    state.library.lock().unwrap().query(&query)
}

#[tauri::command]
pub async fn scan(app: AppHandle) -> Result<crate::scan::ScanOutcome, String> {
    match tauri::async_runtime::spawn_blocking(move || service::scan_blocking(app)).await {
        Ok(result) => result,
        Err(err) => Err(err.to_string()),
    }
}

#[tauri::command]
pub async fn scan_emulation(app: AppHandle) -> Result<crate::scan::ScanOutcome, String> {
    match tauri::async_runtime::spawn_blocking(move || {
        service::scan_emulation_blocking(app)
    })
    .await
    {
        Ok(result) => result,
        Err(err) => Err(err.to_string()),
    }
}

#[tauri::command]
pub fn fetch_art(app: AppHandle, only: Option<String>) {
    service::start_art(app, only);
}

#[tauri::command]
pub fn fetch_tiers(app: AppHandle) {
    service::start_tiers(app);
}

#[tauri::command]
pub fn game_screenshots(app: AppHandle, id: String) {
    service::game_screenshots(app, id);
}

#[tauri::command]
pub async fn list_screenshots(
    app: AppHandle,
    state: State<'_, Service>,
    game_id: Option<String>,
) -> Result<Vec<crate::screenshots::ScreenshotEntry>, String> {
    let game_id = game_id.filter(|id| !id.trim().is_empty());
    crate::screenshots::allow_asset_dirs(&app);
    let games = state.games();
    tauri::async_runtime::spawn_blocking(move || {
        crate::screenshots::list(&games, game_id.as_deref())
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn delete_screenshot(path: String) -> Result<(), String> {
    crate::screenshots::delete(&path)
}

#[tauri::command]
pub fn open_screenshot_folder(id: Option<String>) -> Result<(), String> {
    let path = match id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => crate::screenshots::folder_for(id),
        None => crate::screenshots::dir(),
    };
    std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    service::open_path(path.to_string_lossy().to_string());
    Ok(())
}

#[tauri::command]
pub fn art_games(app: AppHandle, id: String, query: String) {
    service::art_games(app, id, query);
}

#[tauri::command]
pub fn art_assets(app: AppHandle, id: String, sgdb_id: u32) {
    service::art_assets(app, id, sgdb_id);
}

#[tauri::command]
pub fn art_backgrounds(app: AppHandle, id: String) {
    service::art_backgrounds(app, id);
}

#[tauri::command]
pub fn art_apply(app: AppHandle, id: String, slot: String, url: String) {
    service::art_apply(app, id, slot, url);
}

#[tauri::command]
pub fn art_file(app: AppHandle, id: String, slot: String, path: String) {
    service::art_file(app, id, slot, path);
}

#[tauri::command]
pub fn open_path(path: String) {
    service::open_path(path);
}

#[tauri::command]
pub fn create_shortcut(app: AppHandle, id: String) {
    service::create_shortcut(app, id);
}

#[tauri::command]
pub fn set_proton(app: AppHandle, id: String, label: String) {
    service::set_proton(app, id, label);
}

#[tauri::command]
pub fn set_platform(app: AppHandle, id: String, platform: Option<String>) {
    service::set_platform(app, id, platform);
}

#[tauri::command]
pub fn compute_size(app: AppHandle, id: String) {
    service::compute_size(app, id);
}

#[tauri::command]
pub fn pick_prefix(app: AppHandle, id: String, path: String) {
    service::pick_prefix(app, id, path);
}

#[tauri::command]
pub fn pick_executable(app: AppHandle, id: String, path: String) {
    service::pick_executable(app, id, path);
}

#[tauri::command]
pub fn detect_executable(app: AppHandle, id: String) {
    service::detect_executable(app, id);
}

#[tauri::command]
pub fn clear_game_field(app: AppHandle, id: String, field: String) {
    service::clear_game_field(app, id, field);
}

#[tauri::command]
pub fn add_manual_game(
    app: AppHandle,
    title: String,
    executable: String,
    install_dir: Option<String>,
    platform: Option<String>,
) -> Result<Game, String> {
    service::add_manual_game(app, title, executable, install_dir, platform)
}

#[tauri::command]
pub fn create_prefix(app: AppHandle, id: String, proton_label: String) {
    service::create_prefix(app, id, proton_label);
}

#[tauri::command]
pub fn detect_prefix(app: AppHandle, id: String) {
    service::detect_prefix(app, id);
}

#[tauri::command]
pub async fn play(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        service.play(&id)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn stop_game(state: State<Service>) -> Result<(), String> {
    state.stop_game()
}

// Analizar carátulas y generar backdrops decodifica imágenes: si se ejecutara en
// el hilo principal la ventana se quedaría en "no responde".
#[tauri::command]
pub async fn accent(app: AppHandle, id: String, prefer_logo: bool) -> Rgb {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Service>().accent_for(&id, prefer_logo)
    })
    .await
    .unwrap_or(service::DEFAULT_ACCENT)
}

#[tauri::command]
pub async fn backdrop(app: AppHandle, id: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Service>().backdrop_for(&id))
        .await
        .ok()
        .flatten()
}

#[tauri::command]
pub async fn warm_media(path: String, width: u32) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        crate::media::allowed(&path).is_some_and(|p| crate::media::warm(&p, width))
    })
    .await
    .unwrap_or(false)
}

#[tauri::command]
pub async fn refresh_backdrop(app: AppHandle, id: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::api::rawg::invalidate_background(&id);
        crate::backdrop::invalidate(&id);
        app.state::<Service>().backdrop_for(&id)
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub fn minecraft_status(state: State<Service>) -> MinecraftStatus {
    state.minecraft_status()
}

#[tauri::command]
pub fn minecraft_set_settings(
    state: State<Service>,
    settings: MinecraftSettings,
) -> Result<MinecraftStatus, String> {
    settings.save();
    {
        let mut library = state.library.lock().unwrap();
        minecraft::game_entry(&mut library);
    }
    state.emit_library();
    Ok(state.minecraft_status())
}

#[tauri::command]
pub fn minecraft_set_version(
    state: State<Service>,
    version: Option<String>,
) -> Result<MinecraftStatus, String> {
    let mut settings = MinecraftSettings::load();
    settings.version = version.filter(|id| !id.trim().is_empty());
    settings.save();
    let status = state.minecraft_status();
    if let Some(selected) = status.selected.clone() {
        let mut settings = MinecraftSettings::load();
        if settings.version.is_none() {
            settings.version = Some(selected);
            settings.save();
        }
    }
    state.emit_library();
    Ok(status)
}

#[tauri::command]
pub fn minecraft_refresh(state: State<Service>) -> MinecraftStatus {
    {
        let mut library = state.library.lock().unwrap();
        minecraft::game_entry(&mut library);
    }
    state.emit_library();
    state.minecraft_status()
}

#[tauri::command]
pub fn minecraft_catalog_cached(
    state: State<Service>,
    kind: String,
    game_version: Option<String>,
) -> Option<Vec<CatalogEntry>> {
    state
        .db
        .load_minecraft_catalog(&kind, game_version.as_deref().unwrap_or_default())
        .ok()
        .flatten()
}

#[tauri::command]
pub async fn minecraft_catalog(
    state: State<'_, Service>,
    kind: String,
    game_version: Option<String>,
) -> Result<Vec<CatalogEntry>, String> {
    let game_version = game_version.unwrap_or_default();
    let kind_key = kind.clone();
    let version_key = game_version.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        minecraft::catalog(&kind, &game_version)
    })
    .await
    .map_err(|error| error.to_string())?;
    match result {
        Ok(entries) => {
            let _ = state
                .db
                .save_minecraft_catalog(&kind_key, &version_key, &entries);
            Ok(entries)
        }
        Err(error) => match state.db.load_minecraft_catalog(&kind_key, &version_key) {
            Ok(Some(cached)) => Ok(cached),
            _ => Err(error),
        },
    }
}

#[tauri::command]
pub async fn minecraft_install(
    app: AppHandle,
    request: InstallRequest,
) -> Result<MinecraftStatus, String> {
    let app2 = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || minecraft::install(&app2, &request))
        .await
        .map_err(|error| error.to_string())?;
    if let Err(error) = result {
        return Err(error);
    }
    let service = app.state::<Service>();
    {
        let mut library = service.library.lock().unwrap();
        library.deleted.remove(minecraft::GAME_ID);
        library.save_deleted();
        minecraft::game_entry(&mut library);
    }
    service.emit_library();
    let status = service.minecraft_status();
    if status.settings.version.is_none() {
        if let Some(selected) = status.selected.clone() {
            let mut settings = MinecraftSettings::load();
            settings.version = Some(selected);
            settings.save();
        }
    }
    Ok(service.minecraft_status())
}

#[tauri::command]
pub async fn minecraft_repair(app: AppHandle) -> Result<MinecraftStatus, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || minecraft::repair(&app2))
        .await
        .map_err(|error| error.to_string())??;
    Ok(app.state::<Service>().minecraft_status())
}

#[tauri::command]
pub fn minecraft_remove_version(
    state: State<Service>,
    version: String,
) -> Result<MinecraftStatus, String> {
    let settings = MinecraftSettings::load();
    minecraft::remove_version(&settings.root(), &version)?;
    let mut settings = MinecraftSettings::load();
    if settings.version.as_deref() == Some(version.as_str()) {
        settings.version = None;
        settings.save();
    }
    {
        let mut library = state.library.lock().unwrap();
        minecraft::game_entry(&mut library);
    }
    state.emit_library();
    Ok(state.minecraft_status())
}

#[tauri::command]
pub fn minecraft_import_skin(state: State<Service>, source: String) -> Result<MinecraftStatus, String> {
    minecraft::content::import_skin(&source)?;
    Ok(state.minecraft_status())
}

#[tauri::command]
pub fn minecraft_set_skin(
    state: State<Service>,
    file: Option<String>,
) -> Result<MinecraftStatus, String> {
    minecraft::content::set_skin(file)?;
    Ok(state.minecraft_status())
}

#[tauri::command]
pub fn minecraft_remove_skin(state: State<Service>, file: String) -> Result<MinecraftStatus, String> {
    minecraft::content::remove_skin(&file)?;
    Ok(state.minecraft_status())
}

#[tauri::command]
pub fn minecraft_export_skin(file: String, destination: String) -> Result<String, String> {
    minecraft::content::export_skin(&file, &destination)
}

#[tauri::command]
pub async fn minecraft_content(
    kind: String,
    refresh: Option<bool>,
) -> Result<Vec<ContentItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let settings = MinecraftSettings::load();
        minecraft::content::content_items(&settings.root(), &kind, refresh.unwrap_or(false))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn minecraft_logs() -> Vec<LogEntry> {
    minecraft::logs(&minecraft::MinecraftSettings::load().root())
}

#[tauri::command]
pub fn minecraft_read_log(path: String) -> Result<String, String> {
    minecraft::read_log(&minecraft::MinecraftSettings::load().root(), &path)
}

#[tauri::command]
pub fn set_config(state: State<Service>, mut cfg: Config) {
    let (
        prefix_root_changed,
        minecraft_changed,
        minecraft_enabled,
        emulation_changed,
    ) = {
        let current = state.cfg.lock().unwrap();
        (
            current.prefix_root != cfg.prefix_root,
            current.minecraft_enabled != cfg.minecraft_enabled,
            cfg.minecraft_enabled,
            current.dolphin_enabled != cfg.dolphin_enabled
                || current.dolphin_path != cfg.dolphin_path
                || current.dolphin_games_path != cfg.dolphin_games_path
                || current.pcsx2_enabled != cfg.pcsx2_enabled
                || current.pcsx2_path != cfg.pcsx2_path
                || current.pcsx2_games_path != cfg.pcsx2_games_path,
        )
    };
    if minecraft_changed {
        cfg.minecraft_sync_updated_at = crate::model::unix_millis();
    }
    cfg.save();
    crate::hyprland::apply_window_corners(cfg.window_corners);
    *state.cfg.lock().unwrap() = cfg;
    if minecraft_changed && minecraft_enabled {
        let mut library = state.library.lock().unwrap();
        library.deleted.remove(minecraft::GAME_ID);
        library.save_deleted();
        minecraft::game_entry(&mut library);
    }
    if prefix_root_changed {
        service::start_prefix_scan(state.app.clone());
    }
    if minecraft_changed {
        state.emit_library();
        state.queue_cloud_sync();
    }
    if emulation_changed {
        state.emit_library();
    }
    state.apply_overlay_settings();
    state.sync_screenshot_shortcut();
}

#[tauri::command]
pub fn set_prefs(state: State<Service>, mut prefs: Prefs) {
    prefs.sync_updated_at = crate::model::unix_millis();
    prefs.save(&state.db);
    *state.prefs.lock().unwrap() = prefs;
    state.queue_cloud_sync();
}

#[tauri::command]
pub fn autostart_enabled(app: AppHandle) -> Result<bool, String> {
    crate::autostart::is_enabled(&app)
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        crate::autostart::enable(&app)
    } else {
        crate::autostart::disable(&app)
    }
}

#[tauri::command]
pub fn set_gamepad_priority(enabled: bool) -> Result<usize, String> {
    crate::steam_config::set_guide_focus(!enabled)
}

#[tauri::command]
pub fn show_launcher(app: AppHandle) {
    service::show_main_window(&app);
}

#[tauri::command]
pub fn quit_launcher(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn hide_overlay_menu(app: AppHandle) {
    service::hide_overlay_menu(&app);
}

#[tauri::command]
pub fn overlay_menu_blur(app: AppHandle, region: Option<crate::overlay_menu_blur::BlurRegion>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        crate::overlay_menu_blur::apply(&handle, region);
    });
}

#[tauri::command]
pub fn overlay_menu_capture(app: AppHandle) {
    service::hide_overlay_menu(&app);
    std::thread::spawn(move || {
        for attempt in 0..5 {
            let delay = if attempt == 0 { 220 } else { 150 };
            std::thread::sleep(std::time::Duration::from_millis(delay));
            let service = app.state::<Service>();
            match service.capture_screenshot() {
                Ok(Some(_)) => return,
                Ok(None) if attempt == 4 => return,
                Ok(None) => continue,
                Err(error) => {
                    service.log(format!("Captura desde menú: {error}"));
                    service.notify_overlay("Captura no realizada", &error, None);
                    return;
                }
            }
        }
    });
}

#[tauri::command]
pub fn system_power(action: String) -> Result<(), String> {
    power_action(&action)
}

fn spawn_detached(program: &str, args: &[&str]) -> std::io::Result<()> {
    let mut command = std::process::Command::new(program);
    command.args(args);
    crate::process::hide_console(&mut command);
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(target_os = "linux")]
fn power_action(action: &str) -> Result<(), String> {
    let native = match action {
        "shutdown" => "poweroff",
        "reboot" => "reboot",
        "suspend" => "suspend",
        _ => return Err("Acción de energía no válida".into()),
    };
    for program in ["systemctl", "loginctl"] {
        match spawn_detached(program, &[native]) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("No se pudo ejecutar {program}: {error}")),
        }
    }
    Err("No se encontró systemctl ni loginctl".into())
}

#[cfg(target_os = "windows")]
fn power_action(action: &str) -> Result<(), String> {
    let result = match action {
        "shutdown" => spawn_detached("shutdown", &["/s", "/t", "0"]),
        "reboot" => spawn_detached("shutdown", &["/r", "/t", "0"]),
        "suspend" => spawn_detached(
            "rundll32.exe",
            &["powrprof.dll,SetSuspendState", "0,1,0"],
        ),
        _ => return Err("Acción de energía no válida".into()),
    };
    result.map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
fn power_action(action: &str) -> Result<(), String> {
    let script = match action {
        "shutdown" => "tell application \"System Events\" to shut down",
        "reboot" => "tell application \"System Events\" to restart",
        "suspend" => "tell application \"System Events\" to sleep",
        _ => return Err("Acción de energía no válida".into()),
    };
    spawn_detached("osascript", &["-e", script]).map_err(|error| error.to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn power_action(_action: &str) -> Result<(), String> {
    Err("Acciones de energía no compatibles en este sistema".into())
}

/// Guarda el encuadre del fondo (desplazamiento normalizado y zoom).
#[tauri::command]
pub fn set_backdrop_view(state: State<Service>, id: String, x: f32, y: f32, zoom: f32) {
    let mut lib = state.library.lock().unwrap();
    if let Some(game) = lib.get_mut(&id) {
        game.bg_x = x.clamp(-1.0, 1.0);
        game.bg_y = y.clamp(-1.0, 1.0);
        game.bg_zoom = zoom.clamp(1.0, 4.0);
    }
    lib.save();
    drop(lib);
    state.emit_library();
    state.queue_cloud_sync();
}

#[tauri::command]
pub fn set_banner_background(state: State<Service>, id: String, enabled: bool) {
    let mut changed = false;
    {
        let mut lib = state.library.lock().unwrap();
        if let Some(game) = lib.get_mut(&id) {
            if game.banner_background != enabled {
                game.banner_background = enabled;
                game.art_rev = game.art_rev.wrapping_add(1);
                changed = true;
            }
        }
        if changed {
            lib.save();
        }
    }
    if changed {
        state.emit_library();
        state.queue_cloud_sync();
    }
}

#[tauri::command]
pub fn update_game(state: State<Service>, game: Game) {
    let mut lib = state.library.lock().unwrap();
    if let Some(stored) = lib.get_mut(&game.id) {
        if stored.title != game.title {
            stored.title = game.title;
            stored.custom_title = true;
            stored.sync_updated_at = crate::model::unix_millis();
        }
        stored.executable = game.executable;
        stored.install_dir = game.install_dir;
        stored.platform = game.platform;
        stored.platform_locked = game.platform_locked;
        stored.blocked = game.blocked;
        stored.proton = game.proton;
        stored.prefix = game.prefix;
        if stored.favorite != game.favorite {
            stored.favorite = game.favorite;
            stored.favorite_updated_at = crate::model::unix_millis();
        }
        stored.tier = game.tier;
    }
    lib.save();
    drop(lib);
    state.emit_library();
    state.queue_cloud_sync();
}

#[tauri::command]
pub fn rename_game(state: State<Service>, id: String, title: String) -> Result<String, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("El nombre no puede estar vacío".into());
    }
    let mut lib = state.library.lock().unwrap();
    let stored = lib
        .get_mut(&id)
        .ok_or_else(|| "Juego no encontrado".to_string())?;
    if stored.title == title {
        return Ok(title.to_string());
    }
    stored.title = title.to_string();
    stored.custom_title = true;
    stored.sync_updated_at = crate::model::unix_millis();
    lib.save();
    drop(lib);
    state.emit_library();
    state.queue_cloud_sync();
    Ok(title.to_string())
}

#[tauri::command]
pub fn remove_game(state: State<Service>, id: String) {
    let mut lib = state.library.lock().unwrap();
    lib.remove(&id);
    drop(lib);
    state.folders.lock().unwrap().forget_game(&id);
    state.emit_library();
    state.emit_folders();
    state.queue_cloud_sync();
}

#[tauri::command]
pub fn create_folder(state: State<Service>, name: String) -> Result<Folder, String> {
    let folder = state
        .folders
        .lock()
        .unwrap()
        .create(&name)
        .ok_or_else(|| "Nombre de carpeta vacío".to_string())?;
    state.emit_folders();
    state.queue_cloud_sync();
    Ok(folder)
}

#[tauri::command]
pub fn remove_folder(state: State<Service>, id: String) -> Vec<Folder> {
    state.folders.lock().unwrap().remove(&id);
    state.emit_folders();
    state.queue_cloud_sync();
    state.folders()
}

#[tauri::command]
pub fn folder_add_game(state: State<Service>, id: String, game_id: String) -> Vec<Folder> {
    state.folders.lock().unwrap().add_game(&id, &game_id);
    state.emit_folders();
    state.queue_cloud_sync();
    state.folders()
}

#[tauri::command]
pub fn folder_remove_game(state: State<Service>, id: String, game_id: String) -> Vec<Folder> {
    state.folders.lock().unwrap().remove_game(&id, &game_id);
    state.emit_folders();
    state.queue_cloud_sync();
    state.folders()
}

#[tauri::command]
pub fn toggle_favorite(state: State<Service>, id: String) {
    let mut lib = state.library.lock().unwrap();
    if let Some(g) = lib.get_mut(&id) {
        g.favorite = !g.favorite;
        g.favorite_updated_at = crate::model::unix_millis();
    }
    lib.save();
    drop(lib);
    state.emit_library();
    state.queue_cloud_sync();
}

#[tauri::command]
pub fn cloud_status(state: State<Service>) -> CloudStatus {
    state.cloud_status()
}

#[tauri::command]
pub async fn cloud_sign_in(
    app: AppHandle,
    email: String,
    password: String,
) -> Result<CloudStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        service.cloud.sign_in(&email, &password)?;
        let _ = service.sync_cloud();
        service::start_asset_warmup(app.clone(), None);
        service.queue_cloud_presence();
        Ok(service.cloud_status())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn cloud_sign_up(
    app: AppHandle,
    email: String,
    password: String,
    password_confirm: String,
    username: String,
    nickname: String,
) -> Result<SignUpOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        let result = service
            .cloud
            .sign_up(&email, &password, &password_confirm, &username, &nickname)?;
        if result.signed_in {
            let _ = service.sync_cloud();
            service::start_asset_warmup(app.clone(), None);
            service.queue_cloud_presence();
        }
        Ok(SignUpOutcome {
            signed_in: result.signed_in,
            needs_confirmation: result.needs_confirmation,
            status: service.cloud_status(),
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn cloud_sign_out(app: AppHandle) -> Result<CloudStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        service.cloud.sign_out()?;
        Ok(service.emit_cloud_status())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn cloud_complete_auth(
    app: AppHandle,
    url: String,
) -> Result<AuthCallbackOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        Ok(service.complete_cloud_auth(&url))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn cloud_sync(app: AppHandle) -> Result<CloudStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<Service>();
        let status = service.sync_cloud()?;
        service::start_asset_warmup(app.clone(), None);
        Ok(status)
    })
    .await
    .map_err(|error| error.to_string())?
}

static NAV_LOG_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// Log temporal de navegación para diagnosticar bloqueos del hilo de interfaz.
#[tauri::command]
pub fn nav_log(lines: String) {
    use std::io::Write;
    let path = std::env::temp_dir().join("auera-nav.log");
    let first = !NAV_LOG_STARTED.swap(true, std::sync::atomic::Ordering::Relaxed);
    let file = if first {
        std::fs::File::create(&path)
    } else {
        std::fs::OpenOptions::new().append(true).create(true).open(&path)
    };
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{lines}");
    }
}
