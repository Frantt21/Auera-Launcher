use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::accent::{self, Rgb};
use crate::api;
use crate::backdrop;
use crate::config::{Config, LaunchBehavior};
use crate::db::Database;
use crate::gamepad::{effective_bindings, Gamepad, GamepadEvent, GamepadInfo, Nav};
use crate::folders::{Folder, Folders};
use crate::library::Library;
use crate::model::{unix_millis, unix_now, Emulator, Game, Platform, Source, Tier};
use crate::prefix::{self, Proton};
use crate::prefs::Prefs;
use crate::scan;
use crate::supabase::{
    merge_snapshots, AuthCallbackOutcome, Cloud, CloudPlaying, CloudSnapshot, CloudStatus,
};

pub const DEFAULT_ACCENT: Rgb = Rgb { r: 230, g: 230, b: 236 };
const CLOUD_PRESENCE_PULSE: Duration = Duration::from_secs(120);
const CLOUD_BACKGROUND_TICK: Duration = Duration::from_secs(60);
const OVERLAY_MENU_SHORTCUT: &str = "Alt+A";

#[derive(Clone, serde::Serialize)]
pub struct Busy {
    pub scanning: bool,
    pub art: bool,
    pub tiers: bool,
    pub prefix: bool,
}

#[derive(Clone, serde::Serialize)]
pub struct Candidates {
    pub id: String,
    pub results: Vec<(u32, String)>,
}

/// Juego que está abierto ahora mismo. La interfaz lo usa para mostrar el
/// estado «en juego» y bloquear el lanzamiento de otro juego.
#[derive(Clone, serde::Serialize)]
pub struct RunningGame {
    pub id: String,
    pub title: String,
    pub launching: bool,
    #[serde(default)]
    pub creating_prefix: bool,
    pub started_at: i64,
    #[serde(skip)]
    pub pid: Option<u32>,
    #[serde(skip)]
    pub external: bool,
    #[serde(skip)]
    pub overlay_socket: Option<String>,
    #[serde(skip)]
    pub overlay_hud: Option<Arc<crate::overlay::OverlaySession>>,
}

#[derive(Default)]
struct HyprBinds {
    overlay_checked: bool,
    overlay_owned: bool,
    screenshot_checked: bool,
    screenshot_owned: bool,
}

pub struct Service {
    pub app: AppHandle,
    pub cfg: Mutex<Config>,
    pub db: Database,
    pub library: Mutex<Library>,
    pub folders: Mutex<Folders>,
    pub prefs: Mutex<Prefs>,
    pub protons: Vec<Proton>,
    pub protondb_cache: Mutex<HashMap<u32, Tier>>,
    pub accents: Mutex<HashMap<PathBuf, Option<Rgb>>>,
    pub log: Mutex<Vec<String>>,
    pub scanning: AtomicBool,
    pub prefix_scanning: AtomicBool,
    pub size_scanning: AtomicBool,
    pub art_fetching: AtomicBool,
    pub art_pending: AtomicBool,
    pub tier_fetching: AtomicBool,
    pub asset_queue: Mutex<Vec<String>>,
    pub asset_worker: AtomicBool,
    pub running: Mutex<Option<RunningGame>>,
    hypr_binds: Mutex<HyprBinds>,
    pub cloud: Cloud,
    pub cloud_sync_pending: AtomicBool,
    pub cloud_sync_worker: AtomicBool,
    pub cloud_presence_pending: AtomicBool,
    pub presence_exit_started: AtomicBool,
    exiting: AtomicBool,
    game_exit_started: AtomicBool,
}

impl Service {
    pub fn new(app: AppHandle) -> Self {
        crate::hyprland::release_all();
        let cfg = Config::load();
        let db = match Database::open() {
            Ok(db) => db,
            Err(error) => {
                eprintln!("No se pudo abrir auera.db: {error}");
                Database::open_memory().expect("no se pudo abrir la base de datos en memoria")
            }
        };
        let prefs = Prefs::load(&db);
        let folders = Folders::load(db.clone());
        let mut library = Library::load(db.clone());
        let protons = prefix::detect_protons();
        let cache = crate::api::protondb::load_cache();
        let mut tiers_changed = false;
        for game in &mut library.games {
            if game.is_native_linux() {
                if game.tier != Tier::Unknown {
                    game.tier = Tier::Unknown;
                    tiers_changed = true;
                }
            } else if let Some(tier) = game.app_id.and_then(|id| cache.get(&id)) {
                if game.tier != *tier {
                    game.tier = *tier;
                    tiers_changed = true;
                }
            }
            if let Some(label) = game.proton.as_ref() {
                if let Some(p) = prefix::best_proton(&protons, label) {
                    game.proton = Some(p);
                }
            }
        }
        if tiers_changed {
            library.save();
        }
        if cfg.minecraft_enabled {
            crate::minecraft::game_entry(&mut library);
        }
        Self {
            app,
            cfg: Mutex::new(cfg),
            db,
            library: Mutex::new(library),
            folders: Mutex::new(folders),
            prefs: Mutex::new(prefs),
            protons,
            protondb_cache: Mutex::new(cache),
            accents: Mutex::new(accent::load_cache()),
            log: Mutex::new(Vec::new()),
            scanning: AtomicBool::new(false),
            prefix_scanning: AtomicBool::new(false),
            size_scanning: AtomicBool::new(false),
            art_fetching: AtomicBool::new(false),
            art_pending: AtomicBool::new(false),
            tier_fetching: AtomicBool::new(false),
            asset_queue: Mutex::new(Vec::new()),
            asset_worker: AtomicBool::new(false),
            running: Mutex::new(None),
            hypr_binds: Mutex::new(HyprBinds::default()),
            cloud: Cloud::new(),
            cloud_sync_pending: AtomicBool::new(false),
            cloud_sync_worker: AtomicBool::new(false),
            cloud_presence_pending: AtomicBool::new(false),
            presence_exit_started: AtomicBool::new(false),
            exiting: AtomicBool::new(false),
            game_exit_started: AtomicBool::new(false),
        }
    }

    pub fn cloud_status(&self) -> CloudStatus {
        self.cloud.status()
    }

    pub fn emit_cloud_status(&self) -> CloudStatus {
        let status = self.cloud.status();
        let _ = self.app.emit("cloud-status", &status);
        status
    }

    /// Sincroniza biblioteca, horas, favoritos, carpetas y preferencias con
    /// Supabase. La fusión es no destructiva en ambos sentidos.
    pub fn sync_cloud(&self) -> Result<CloudStatus, String> {
        if !self.cloud.configured() {
            return Err("Faltan SUPABASE_URL o PUBLISHABLE_KEY en .env".to_string());
        }
        if self.cloud.user().is_none() {
            return Err("Inicia sesión para sincronizar".to_string());
        }
        if !self.cloud.begin_sync() {
            return Ok(self.cloud.status());
        }
        let result = self.sync_cloud_inner();
        self.cloud.finish_sync(result.clone());
        let status = self.emit_cloud_status();
        match result {
            Ok(()) => Ok(status),
            Err(error) => Err(error),
        }
    }

    pub fn complete_cloud_auth(&self, url: &str) -> AuthCallbackOutcome {
        match self.cloud.complete_auth_callback(url) {
            Ok(()) => {
                if let Err(error) = self.sync_cloud() {
                    self.log(format!("Sincronización tras verificar correo: {error}"));
                }
                start_asset_warmup(self.app.clone(), None);
                self.queue_cloud_presence();
                AuthCallbackOutcome {
                    status: self.emit_cloud_status(),
                    confirmed: true,
                    error: None,
                }
            }
            Err(error) => {
                self.cloud.set_error(error.clone());
                AuthCallbackOutcome {
                    status: self.emit_cloud_status(),
                    confirmed: false,
                    error: Some(error),
                }
            }
        }
    }

    fn sync_cloud_inner(&self) -> Result<(), String> {
        let token = self.cloud.access_token()?;
        let user_id = self
            .cloud
            .user()
            .map(|user| user.id)
            .ok_or_else(|| "Inicia sesión para sincronizar".to_string())?;
        let local = self.cloud_local_snapshot();
        let remote = self.cloud.pull(&token, &user_id)?;
        let merged = merge_snapshots(&local, &remote.unwrap_or_default());
        let apply_result = self.apply_cloud_snapshot(merged);
        self.cloud.push(&token, &user_id, &apply_result)?;
        if self.cloud_presence_pending.swap(false, Ordering::SeqCst) {
            if let Err(error) = self.sync_cloud_presence() {
                self.cloud_presence_pending.store(true, Ordering::SeqCst);
                return Err(error);
            }
        }
        Ok(())
    }

    fn sync_cloud_presence(&self) -> Result<(), String> {
        let playing = self.running().map(|running| {
            let title = self
                .library
                .lock()
                .unwrap()
                .get(&running.id)
                .map(|game| game.title.clone())
                .unwrap_or(running.title);
            CloudPlaying {
                id: running.id,
                title,
                since: running.started_at,
                updated_at: unix_millis(),
            }
        });
        self.cloud.set_presence(playing)
    }

    fn cloud_local_snapshot(&self) -> CloudSnapshot {
        let cfg = self.cfg();
        let library = self.library.lock().unwrap();
        CloudSnapshot {
            version: 2,
            games: library.games.clone(),
            folders: self.folders(),
            prefs: self.prefs(),
            deleted_games: library.deleted.clone(),
            minecraft_enabled: Some(cfg.minecraft_enabled),
            minecraft_updated_at: cfg.minecraft_sync_updated_at,
        }
    }

    fn apply_cloud_snapshot(&self, merged: CloudSnapshot) -> CloudSnapshot {
        let live = self.cloud_local_snapshot();
        let mut snapshot = merge_snapshots(&live, &merged);
        let warm_art = snapshot.games.iter().any(|game| match live
            .games
            .iter()
            .find(|local| local.id == game.id)
        {
            Some(local) => local.art != game.art,
            None => true,
        });
        for game in &mut snapshot.games {
            game.art.prune_missing();
        }
        {
            let mut library = self.library.lock().unwrap();
            library.games = snapshot.games.clone();
            library.deleted = snapshot.deleted_games.clone();
            library.save();
            library.save_deleted();
        }
        {
            let mut folders = self.folders.lock().unwrap();
            folders.folders = snapshot.folders.clone();
            folders.save();
        }
        {
            let mut prefs = self.prefs.lock().unwrap();
            if snapshot.prefs.sync_updated_at >= prefs.sync_updated_at {
                *prefs = snapshot.prefs.clone();
                prefs.save(&self.db);
            }
        }
        let mut cfg_changed = false;
        let mut minecraft_enabled = false;
        if let Some(enabled) = snapshot.minecraft_enabled {
            let mut cfg = self.cfg.lock().unwrap();
            if cfg.minecraft_enabled != enabled
                || snapshot.minecraft_updated_at > cfg.minecraft_sync_updated_at
            {
                cfg.minecraft_enabled = enabled;
                cfg.minecraft_sync_updated_at =
                    cfg.minecraft_sync_updated_at.max(snapshot.minecraft_updated_at);
                cfg.save();
                cfg_changed = true;
                minecraft_enabled = enabled;
            }
        }
        if cfg_changed && minecraft_enabled {
            let mut library = self.library.lock().unwrap();
            library.deleted.remove(crate::minecraft::GAME_ID);
            library.save_deleted();
            crate::minecraft::game_entry(&mut library);
            library.save();
        }
        self.emit_library();
        self.emit_folders();
        let _ = self.app.emit("prefs", self.prefs());
        if cfg_changed {
            let _ = self.app.emit("config", self.cfg());
        }
        if warm_art {
            start_asset_warmup(self.app.clone(), None);
        }
        snapshot
    }

    pub fn queue_cloud_presence(&self) {
        if self.cloud.user().is_none() {
            return;
        }
        self.cloud_presence_pending.store(true, Ordering::SeqCst);
        self.queue_cloud_sync();
    }

    /// Si se cierra Auera mientras hay un juego lanzado directamente por él,
    /// se mata su árbol de procesos. Los juegos abiertos por Steam/Epic u otro
    /// lanzador externo no se tocan.
    pub fn shutdown_game_on_exit(&self) {
        self.exiting.store(true, Ordering::SeqCst);
        if self.game_exit_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let should_stop = self
            .running
            .lock()
            .unwrap()
            .as_ref()
            .map(exit_should_stop_game)
            .unwrap_or(false);
        if should_stop {
            if let Err(error) = self.stop_game() {
                self.log(format!("No se pudo cerrar el juego al salir: {error}"));
            }
        }
    }

    /// Último intento síncrono (con espera corta) de limpiar la presencia
    /// antes de que el proceso termine.
    pub fn clear_presence_before_exit(&self) {
        if self.cloud.user().is_none()
            || self.presence_exit_started.swap(true, Ordering::SeqCst)
        {
            return;
        }
        let cloud = self.cloud.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(cloud.close_presence());
        });
        let _ = receiver.recv_timeout(Duration::from_secs(4));
    }

    pub fn queue_cloud_sync(&self) {
        if self.cloud.user().is_none() {
            return;
        }
        self.cloud_sync_pending.store(true, Ordering::SeqCst);
        if self.cloud_sync_worker.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(350));
            let service = app.state::<Service>();
            if !service.cloud_sync_pending.swap(false, Ordering::SeqCst) {
                service.cloud_sync_worker.store(false, Ordering::SeqCst);
                if service.cloud_sync_pending.load(Ordering::SeqCst)
                    && !service.cloud_sync_worker.swap(true, Ordering::SeqCst)
                {
                    continue;
                }
                break;
            }
            if let Err(error) = service.sync_cloud() {
                service.log(format!("Sincronización: {error}"));
            }
            let service = app.state::<Service>();
            service.cloud_sync_worker.store(false, Ordering::SeqCst);
            if !service.cloud_sync_pending.load(Ordering::SeqCst) {
                break;
            }
            if service.cloud_sync_worker.swap(true, Ordering::SeqCst) {
                break;
            }
        });
    }

    pub fn running(&self) -> Option<RunningGame> {
        self.running.lock().unwrap().clone()
    }

    pub fn emit_running(&self) {
        let _ = self.app.emit("running", self.running());
    }

    fn set_creating_prefix(&self, value: bool) {
        let changed = {
            let mut running = self.running.lock().unwrap();
            match running.as_mut() {
                Some(current) => {
                    let changed = current.creating_prefix != value;
                    current.creating_prefix = value;
                    changed
                }
                None => false,
            }
        };
        if changed {
            self.emit_running();
        }
    }

    fn clear_running(&self) {
        let _ = self.running.lock().unwrap().take();
        self.sync_screenshot_shortcut();
        hide_overlay_menu(&self.app);
        self.emit_running();
        self.queue_cloud_presence();
    }

    /// F10 solo existe mientras hay un juego abierto por Auera. Así no se
    /// queda secuestrado en el resto del escritorio.
    pub fn sync_screenshot_shortcut(&self) {
        self.sync_overlay_menu_shortcut();
        let running = self.running.lock().unwrap().is_some();
        let enabled = self.cfg.lock().unwrap().screenshots_enabled;
        if crate::hyprland::available() {
            self.sync_hyprland_screenshot_shortcut(running && enabled);
            return;
        }
        let shortcuts = self.app.global_shortcut();
        let registered = shortcuts.is_registered("F10");
        if running && enabled {
            if registered {
                return;
            }
            let result = shortcuts.on_shortcut("F10", |app, _shortcut, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                Self::capture_screenshot_shortcut(app);
            });
            if let Err(error) = result {
                self.log(format!("No se pudo registrar F10: {error}"));
            }
        } else if registered {
            let _ = shortcuts.unregister("F10");
        }
    }

    fn sync_overlay_menu_shortcut(&self) {
        let running = self.running.lock().unwrap().is_some();
        if crate::hyprland::available() {
            self.sync_hyprland_overlay_shortcut(running);
            return;
        }
        let shortcuts = self.app.global_shortcut();
        let registered = shortcuts.is_registered(OVERLAY_MENU_SHORTCUT);
        if running {
            if !registered {
                let result = shortcuts.on_shortcut(OVERLAY_MENU_SHORTCUT, |app, _, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let app = app.clone();
                    std::thread::spawn(move || toggle_overlay_menu(&app));
                });
                if let Err(error) = result {
                    self.log(format!(
                        "No se pudo registrar {OVERLAY_MENU_SHORTCUT}: {error}"
                    ));
                }
            }
        } else if registered {
            let _ = shortcuts.unregister(OVERLAY_MENU_SHORTCUT);
            hide_overlay_menu(&self.app);
        }
    }

    fn bind_hypr_shortcut(
        &self,
        label: &str,
        handle: &str,
        keys: &str,
        modmask: u64,
        key: &str,
        flag: &str,
    ) -> Option<bool> {
        let command = match crate::hyprland::launch_command(flag) {
            Ok(command) => command,
            Err(error) => {
                self.log(format!("No se pudo registrar {label} en Hyprland: {error}"));
                return None;
            }
        };
        match crate::hyprland::bind(handle, keys, modmask, key, &command) {
            Ok(crate::hyprland::BindOutcome::Added) => Some(true),
            Ok(crate::hyprland::BindOutcome::Existing) => {
                self.log(format!(
                    "No se registró {label}: Hyprland ya lo tiene asignado"
                ));
                Some(false)
            }
            Err(error) => {
                self.log(format!("No se pudo registrar {label} en Hyprland: {error}"));
                None
            }
        }
    }

    fn sync_hyprland_overlay_shortcut(&self, running: bool) {
        let mut binds = self.hypr_binds.lock().unwrap();
        if running {
            if binds.overlay_checked {
                return;
            }
            if let Some(owned) = self.bind_hypr_shortcut(
                OVERLAY_MENU_SHORTCUT,
                crate::hyprland::OVERLAY_HANDLE,
                "ALT + A",
                8,
                "A",
                crate::OVERLAY_MENU_ARG,
            ) {
                binds.overlay_checked = true;
                binds.overlay_owned = owned;
            }
        } else {
            if binds.overlay_owned {
                if let Err(error) = crate::hyprland::unbind(crate::hyprland::OVERLAY_HANDLE) {
                    self.log(format!(
                        "No se pudo retirar {OVERLAY_MENU_SHORTCUT} de Hyprland: {error}"
                    ));
                }
            }
            binds.overlay_owned = false;
            binds.overlay_checked = false;
            hide_overlay_menu(&self.app);
        }
    }

    fn sync_hyprland_screenshot_shortcut(&self, active: bool) {
        let mut binds = self.hypr_binds.lock().unwrap();
        if active {
            if binds.screenshot_checked {
                return;
            }
            if let Some(owned) = self.bind_hypr_shortcut(
                "F10",
                crate::hyprland::SCREENSHOT_HANDLE,
                "F10",
                0,
                "F10",
                crate::SCREENSHOT_ARG,
            ) {
                binds.screenshot_checked = true;
                binds.screenshot_owned = owned;
            }
        } else {
            if binds.screenshot_owned {
                if let Err(error) = crate::hyprland::unbind(crate::hyprland::SCREENSHOT_HANDLE) {
                    self.log(format!("No se pudo retirar F10 de Hyprland: {error}"));
                }
            }
            binds.screenshot_owned = false;
            binds.screenshot_checked = false;
        }
    }

    pub fn capture_screenshot_shortcut(app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || {
            let service = app.state::<Service>();
            match service.capture_screenshot() {
                Ok(Some(_)) | Ok(None) => {}
                Err(error) => {
                    service.log(format!("Captura: {error}"));
                    service.notify_overlay("Captura no realizada", &error, None);
                }
            }
        });
    }

    pub fn apply_overlay_settings(&self) {
        let session = self
            .running
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|running| running.overlay_hud.clone());
        let Some(session) = session else {
            return;
        };
        let cfg = self.cfg.lock().unwrap().clone();
        if let Err(error) = session.update_settings(&cfg) {
            self.overlay_log(&format!("no se aplicaron los ajustes: {error}"));
        }
    }

    /// Captura solo si el juego está en primer plano. `Ok(None)` significa
    /// que el foco está en otra ventana: no se captura ni se muestra overlay.
    pub fn capture_screenshot(
        &self,
    ) -> Result<Option<crate::screenshots::ScreenshotEntry>, String> {
        if !self.cfg.lock().unwrap().screenshots_enabled {
            return Err("Las capturas con F10 están desactivadas".into());
        }
        let running = self
            .running
            .lock()
            .unwrap()
            .clone()
            .ok_or("No hay ningún juego en ejecución")?;
        if running.launching {
            return Err("El juego todavía se está iniciando".into());
        }
        let game = self
            .library
            .lock()
            .unwrap()
            .get(&running.id)
            .cloned()
            .ok_or("Juego no encontrado")?;
        let foreground = self.game_is_foreground(&game, &running);
        self.overlay_log(&format!("inicio: pid={:?} foco={foreground:?}", running.pid));
        if self
            .app
            .get_webview_window("main")
            .and_then(|window| window.is_focused().ok())
            .unwrap_or(false)
            || foreground == Some(false)
        {
            self.overlay_log("omitida: sin foco en el juego");
            return Ok(None);
        }
        // Evita que una notificación anterior salga en la captura de respaldo.
        if let Some(window) = self.app.get_webview_window("notifications") {
            let _ = window.hide();
        }
        let entry = match crate::screenshots::capture(&game) {
            Ok(entry) => entry,
            Err(error) => {
                self.overlay_log(&format!("error: {error}"));
                return Err(error);
            }
        };
        let _ = self.app.emit("screenshot-saved", &entry);
        self.overlay_log(&format!("guardada: {}", entry.path));
        self.log(format!("Captura guardada: {}", entry.path));
        let thumb = entry.path.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(path) = crate::media::allowed(&thumb) {
                let _ = crate::media::warm(&path, 360);
            }
        });
        self.notify_overlay("Captura guardada", &entry.title, Some(&entry.path));
        Ok(Some(entry))
    }

    fn game_is_foreground(&self, game: &Game, running: &RunningGame) -> Option<bool> {
        match crate::screenshots::active_window() {
            crate::screenshots::ActiveWindow::Pid(pid) => {
                Some(foreground_matches_game(running.pid, &game_processes(game), pid))
            }
            crate::screenshots::ActiveWindow::Other => Some(false),
            crate::screenshots::ActiveWindow::Unknown => None,
        }
    }

    /// Cierra el juego en curso matando su grupo de procesos. El hilo que
    /// espera al proceso se encarga de limpiar el estado y sumar el tiempo.
    pub fn stop_game(&self) -> Result<(), String> {
        let (pid, id, external) = {
            let running = self.running.lock().unwrap();
            let running = running.as_ref().ok_or("No hay ningún juego en ejecución")?;
            (running.pid, running.id.clone(), running.external)
        };
        let game = self.library.lock().unwrap().get(&id).cloned();

        #[cfg(unix)]
        {
            fn descendants(root: u32) -> Vec<u32> {
                let mut out = Vec::new();
                let mut stack = vec![root];
                while let Some(pid) = stack.pop() {
                    let Ok(entries) = std::fs::read_dir("/proc") else { continue };
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        let Some(child) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
                        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
                        // pid (comm) state ppid ...
                        let Some(close) = stat.rfind(')') else { continue };
                        let rest = &stat[close + 2..];
                        let mut parts = rest.split_whitespace();
                        let _state = parts.next();
                        let Some(ppid) = parts.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
                        if ppid == pid && !out.contains(&child) {
                            out.push(child);
                            stack.push(child);
                        }
                    }
                }
                out
            }

            fn signal_pids(pids: &[u32], signal: &str) {
                for pid in pids {
                    let _ = std::process::Command::new("kill").args([signal, &pid.to_string()]).status();
                }
            }

            if external {
                let mut pids = game
                    .as_ref()
                    .map(game_processes)
                    .unwrap_or_default();
                if let Some(pid) = pid {
                    pids.push(pid);
                }
                pids.sort_unstable();
                pids.dedup();
                if pids.is_empty() {
                    self.clear_running();
                    show_main_window(&self.app);
                    return Ok(());
                }
                signal_pids(&pids, "-TERM");
                std::thread::sleep(std::time::Duration::from_millis(400));
                signal_pids(&pids, "-KILL");
                return Ok(());
            }

            let pid = pid.ok_or("El juego todavía se está iniciando")?;
            let pg = format!("-{pid}");
            let pid_s = pid.to_string();
            let mut pids = descendants(pid);
            pids.push(pid);
            // Algunos wrappers salen antes que el juego real; se mata el grupo,
            // el árbol de procesos y también el PID por si no quedó como líder.
            let _ = std::process::Command::new("kill").args(["-TERM", "--", &pg]).status();
            let _ = std::process::Command::new("kill").args(["-TERM", &pid_s]).status();
            signal_pids(&pids, "-TERM");
            // Para Proton/Wine cerramos también el servidor del prefijo.
            let mut wine_prefix = None;
            let mut wine_server = std::path::PathBuf::from("wineserver");
            if let Some(game) = game.as_ref() {
                if game.needs_wine() {
                    if let Some(prefix) = game.prefix.as_ref() {
                        let prefix = prefix::expand(&prefix.to_string_lossy());
                        let compat = prefix::compat_dir(&prefix);
                        wine_server = game.proton.as_deref().and_then(|name| {
                            self.protons.iter().find(|p| p.name == name).map(|p| {
                                let bin = p.dir.join("files").join("bin").join("wineserver");
                                if bin.is_file() { bin } else { std::path::PathBuf::from("wineserver") }
                            })
                        }).unwrap_or_else(|| std::path::PathBuf::from("wineserver"));
                        let _ = std::process::Command::new(&wine_server)
                            .arg("-k")
                            .env("WINEPREFIX", &prefix)
                            .env("STEAM_COMPAT_DATA_PATH", &compat)
                            .status();
                        wine_prefix = Some((prefix, compat));
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(400));
            let mut pids = descendants(pid);
            pids.push(pid);
            let _ = std::process::Command::new("kill").args(["-KILL", "--", &pg]).status();
            let _ = std::process::Command::new("kill").args(["-KILL", &pid_s]).status();
            signal_pids(&pids, "-KILL");
            if let Some((prefix, compat)) = wine_prefix {
                let _ = std::process::Command::new(&wine_server)
                    .arg("-k")
                    .env("WINEPREFIX", &prefix)
                    .env("STEAM_COMPAT_DATA_PATH", &compat)
                    .status();
            }
            return Ok(());
        }

        #[cfg(windows)]
        {
            let pid = pid.ok_or("El juego todavía se está iniciando")?;
            let mut command = std::process::Command::new("taskkill");
            command.args(["/PID", &pid.to_string(), "/T", "/F"]);
            crate::process::hide_console(&mut command);
            let status = command
                .status()
                .map_err(|e| format!("No se pudo cerrar el juego: {e}"))?;
            if !status.success() {
                return Err("No se pudo cerrar el juego".into());
            }
            return Ok(());
        }

        #[cfg(not(any(unix, windows)))]
        {
            let _ = pid;
            Err("Cerrar juegos no está soportado en este sistema".into())
        }
    }

    pub fn cfg(&self) -> Config {
        self.cfg.lock().unwrap().clone()
    }

    pub fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }

    pub fn minecraft_status(&self) -> crate::minecraft::MinecraftStatus {
        let cached = self.db.load_minecraft_versions().ok();
        let status = crate::minecraft::status_with_cache(cached);
        if status.root_exists {
            let _ = self.db.save_minecraft_versions(&status.versions);
        }
        status
    }

    pub fn games(&self) -> Vec<Game> {
        let (minecraft_enabled, dolphin_enabled, pcsx2_enabled) = {
            let cfg = self.cfg.lock().unwrap();
            (
                cfg.minecraft_enabled,
                cfg.dolphin_enabled,
                cfg.pcsx2_enabled,
            )
        };
        self.library
            .lock()
            .unwrap()
            .games
            .iter()
            .filter(|game| !game.is_emulator_application())
            .filter(|game| match game.source {
                Source::Minecraft => minecraft_enabled,
                Source::Emulation => match game.emulator {
                    Some(Emulator::Dolphin) => dolphin_enabled,
                    Some(Emulator::Pcsx2) => pcsx2_enabled,
                    None => false,
                },
                _ => true,
            })
            .cloned()
            .collect()
    }

    pub fn busy(&self) -> Busy {
        Busy {
            scanning: self.scanning.load(Ordering::SeqCst),
            art: self.art_fetching.load(Ordering::SeqCst),
            tiers: self.tier_fetching.load(Ordering::SeqCst),
            prefix: self.prefix_scanning.load(Ordering::SeqCst),
        }
    }

    pub fn emit_busy(&self) {
        let _ = self.app.emit("busy", self.busy());
    }

    pub fn emit_library(&self) {
        let games = self.games();
        let _ = self.app.emit("library", games);
    }

    pub fn folders(&self) -> Vec<Folder> {
        self.folders.lock().unwrap().folders.clone()
    }

    pub fn emit_folders(&self) {
        let folders = self.folders();
        let _ = self.app.emit("folders", folders);
    }

    /// Elimina la base de datos local, los JSON de configuración, caché y
    /// sesión, y las carpetas de caché/arte regenerables. No toca la copia
    /// en la nube de Supabase, las capturas, los prefijos de Wine ni los
    /// juegos instalados.
    pub fn delete_all_data(&self) -> Result<(), String> {
        let _ = self.cloud.sign_out();
        self.db.reset()?;
        {
            let mut library = self.library.lock().unwrap();
            library.games.clear();
            library.deleted.clear();
            library.save();
            library.save_deleted();
        }
        {
            let mut folders = self.folders.lock().unwrap();
            folders.folders.clear();
            folders.save();
        }
        {
            let mut prefs = self.prefs.lock().unwrap();
            *prefs = Prefs::default();
            prefs.save(&self.db);
        }
        *self.cfg.lock().unwrap() = Config::default();
        self.accents.lock().unwrap().clear();
        self.protondb_cache.lock().unwrap().clear();

        // Las cachés son regenerables: si alguna no se puede borrar, se
        // registra y el borrado sigue adelante.
        for folder in ["art", "backdrops", "backgrounds", "shots", "ui-cache"] {
            let path = crate::config::data_dir().join(folder);
            if let Err(error) = std::fs::remove_dir_all(&path) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    self.log(format!("No se pudo eliminar {}: {error}", path.display()));
                }
            }
        }
        let mut first_error = None;
        if let Ok(entries) = std::fs::read_dir(crate::config::data_dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if !(name.ends_with(".json") || name.ends_with(".json.bak")) {
                    continue;
                }
                if let Err(error) = std::fs::remove_file(&path) {
                    if error.kind() != std::io::ErrorKind::NotFound && first_error.is_none() {
                        first_error = Some(format!(
                            "No se pudo eliminar {}: {error}",
                            path.display()
                        ));
                    }
                }
            }
        }

        self.emit_library();
        self.emit_folders();
        let _ = self.app.emit("prefs", self.prefs());
        let status = self.cloud.status();
        let _ = self.app.emit("cloud-status", &status);
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn log(&self, msg: String) {
        let mut log = self.log.lock().unwrap();
        log.push(msg);
        if log.len() > 400 {
            let drop = log.len() - 400;
            log.drain(0..drop);
        }
        let snapshot = log.clone();
        drop(log);
        let _ = self.app.emit("log", snapshot);
    }

    pub fn toast(&self, msg: String) {
        let _ = self.app.emit("toast", msg);
    }

    fn overlay_log(&self, msg: &str) {
        use std::io::Write;
        let dir = crate::config::data_dir().join("overlay");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("auera-overlay.log"))
        {
            let _ = writeln!(file, "[capture pid={}] {msg}", std::process::id());
        }
    }

    fn start_overlay_hud(&self, game: &Game, socket: &Path, stats: &Path, pid: Option<u32>) {
        let cfg = self.cfg.lock().unwrap().clone();
        let scale = self
            .app
            .primary_monitor()
            .ok()
            .flatten()
            .map(|monitor| monitor.scale_factor())
            .unwrap_or(1.0) as f32;
        let session = crate::overlay::OverlaySession::start(
            socket.to_path_buf(),
            scale,
            stats.to_path_buf(),
            &cfg,
            game.clone(),
            pid,
        );
        if let Some(running) = self.running.lock().unwrap().as_mut() {
            if running.id == game.id {
                running.overlay_hud = Some(session);
            }
        }
    }

    fn notify_gamemode_overlay(&self, game: &Game) {
        #[cfg(unix)]
        {
            let Some(socket) = self
                .running
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|running| running.overlay_socket.clone())
            else {
                return;
            };
            let app = self.app.clone();
            let id = game.id.clone();
            let icon = game
                .art
                .icon
                .as_ref()
                .filter(|path| path.is_file())
                .or_else(|| game.art.cover.as_ref().filter(|path| path.is_file()))
                .and_then(|path| path.to_str().map(str::to_owned));
            std::thread::spawn(move || {
                let socket = PathBuf::from(socket);
                let deadline = Instant::now() + Duration::from_secs(120);
                while Instant::now() < deadline {
                    if !running_is(&app, &id) {
                        return;
                    }
                    if socket.exists() {
                        let service = app.state::<Service>();
                        if service
                            .try_notify_overlay(
                                "GameMode",
                                "Juego lanzado con GameMode",
                                icon.as_deref(),
                            )
                            .is_ok()
                        {
                            return;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
        }
        #[cfg(not(unix))]
        {
            let _ = game;
        }
    }

    fn try_notify_overlay(
        &self,
        title: &str,
        message: &str,
        image: Option<&str>,
    ) -> Result<(), String> {
        let (toast_position, toast_style, toast_duration) = {
            let cfg = self.cfg.lock().unwrap();
            (
                cfg.overlay_toast_position.clone(),
                cfg.overlay_toast_style.clone(),
                crate::config::overlay_toast_duration_ms(&cfg),
            )
        };
        let (hud, socket) = {
            let running = self.running.lock().unwrap();
            let hud = running
                .as_ref()
                .and_then(|running| running.overlay_hud.clone());
            let socket = running
                .as_ref()
                .and_then(|running| running.overlay_socket.clone());
            (hud, socket)
        };
        if let Some(session) = hud {
            session.notify(title, message, image.map(Path::new))?;
            self.overlay_log("toast enviado al juego (HUD)");
            return Ok(());
        }
        if let Some(socket) = socket {
            let scale = self
                .app
                .primary_monitor()
                .ok()
                .flatten()
                .map(|monitor| monitor.scale_factor())
                .unwrap_or(1.0);
            crate::overlay::send_toast(
                Path::new(&socket),
                title,
                message,
                image.map(Path::new),
                &toast_position,
                &toast_style,
                scale as f32,
                toast_duration,
            )?;
            self.overlay_log("toast enviado al juego");
            return Ok(());
        }
        Err("El overlay del juego no está disponible".into())
    }

    /// Muestra una notificación en la ventana overlay, que sí puede quedar
    /// encima del juego cuando la ventana principal está oculta.
    pub fn notify_overlay(&self, title: &str, message: &str, image: Option<&str>) {
        if let Err(error) = self.try_notify_overlay(title, message, image) {
            self.overlay_log(&format!("toast falló: {error}"));
            self.log(format!("Overlay: {error}"));
            #[cfg(target_os = "windows")]
            if error.contains("no pudo dibujar") {
                if let Some(running) = self.running.lock().unwrap().as_mut() {
                    running.overlay_socket = None;
                    running.overlay_hud = None;
                }
            }
        } else {
            return;
        }
        if (image.is_none()
            || self.capture_covers_monitor(image)
            || self.active_window_fullscreen())
            && self.native_notification(title, message, image)
        {
            self.log("Notificación nativa enviada".into());
            return;
        }
        let (toast_style, toast_duration) = {
            let cfg = self.cfg.lock().unwrap();
            (
                cfg.overlay_toast_style.clone(),
                crate::config::overlay_toast_duration_ms(&cfg),
            )
        };
        let payload = serde_json::json!({
            "title": title,
            "message": message,
            "image": image.map(|path| {
                crate::media::url(std::path::Path::new(path), 240)
            }),
            "style": toast_style,
            "duration": toast_duration,
        });
        if let Some(window) = self.app.get_webview_window("notifications") {
            if let Ok(Some(monitor)) = self.app.primary_monitor() {
                let scale = monitor.scale_factor();
                let x = monitor.position().x + (16.0 * scale) as i32;
                let y = monitor.position().y + (16.0 * scale) as i32;
                let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
            }
            let _ = window.emit("overlay-notify", payload);
            // No debe activarse al mostrarse: si roba el foco, algunos juegos
            // en pantalla completa se minimizan.
            let _ = window.set_focusable(false);
            let _ = window.set_always_on_top(true);
            // En Linux, set_ignore_cursor_events usa la GdkWindow interna:
            // solo existe después de mostrar/realizar la ventana.
            let _ = window.show();
            let _ = window.set_ignore_cursor_events(true);
            self.log("Overlay Tauri mostrado".into());
            return;
        }
        self.toast(message.to_string());
    }

    fn capture_covers_monitor(&self, path: Option<&str>) -> bool {
        let Some(path) = path else {
            return false;
        };
        let Ok((width, height)) = image::image_dimensions(path) else {
            return false;
        };
        let captured = width as f64 * height as f64;
        self.app
            .available_monitors()
            .unwrap_or_default()
            .into_iter()
            .any(|monitor| {
                let size = monitor.size();
                let area = size.width as f64 * size.height as f64;
                area > 0.0 && captured / area >= 0.75
            })
    }

    #[cfg(target_os = "linux")]
    fn active_window_fullscreen(&self) -> bool {
        let Ok(output) = std::process::Command::new("xprop")
            .args(["-root", "_NET_ACTIVE_WINDOW"])
            .output()
        else {
            return false;
        };
        if !output.status.success() {
            return false;
        }
        let root = String::from_utf8_lossy(&output.stdout);
        let Some(id) = root
            .split('#')
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
        else {
            return false;
        };
        if id == "0x0" {
            return false;
        }
        let Ok(output) = std::process::Command::new("xprop")
            .args(["-id", id, "_NET_WM_STATE"])
            .output()
        else {
            return false;
        };
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("_NET_WM_STATE_FULLSCREEN")
    }

    #[cfg(not(target_os = "linux"))]
    fn active_window_fullscreen(&self) -> bool {
        false
    }

    #[cfg(target_os = "linux")]
    fn native_notification(&self, title: &str, message: &str, icon: Option<&str>) -> bool {
        let duration = {
            let cfg = self.cfg.lock().unwrap();
            crate::config::overlay_toast_duration_ms(&cfg)
        };
        let mut command = std::process::Command::new("notify-send");
        command
            .arg("--app-name")
            .arg("Auera")
            .arg("--expire-time")
            .arg(duration.to_string());
        if let Some(icon) = icon {
            command.arg("--icon").arg(icon);
        }
        command
            .arg(title)
            .arg(message)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    #[cfg(not(target_os = "linux"))]
    fn native_notification(&self, _title: &str, _message: &str, _icon: Option<&str>) -> bool {
        false
    }

    /// Guarda en el juego el acento recién calculado para no repetir el
    /// análisis y para que se sincronice con la nube.
    fn store_game_accent(&self, id: &str, color: Rgb) {
        let hex = color.to_hex();
        let changed = {
            let mut lib = self.library.lock().unwrap();
            match lib.get_mut(id) {
                Some(game) if game.accent.as_deref() != Some(hex.as_str()) => {
                    game.accent = Some(hex);
                    lib.save();
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.queue_cloud_sync();
        }
    }

    pub fn accent_for(&self, id: &str, prefer_logo: bool) -> Rgb {
        let Some(game) = self.library.lock().unwrap().get(id).cloned() else {
            return DEFAULT_ACCENT;
        };
        if !prefer_logo {
            if let Some(color) = game.accent.as_deref().and_then(Rgb::from_hex) {
                return color;
            }
        }
        let mut paths: Vec<PathBuf> = Vec::new();
        if prefer_logo {
            paths.extend(game.art.logo.clone());
            paths.extend(game.art.cover.clone());
        } else {
            paths.extend(game.art.cover.clone());
            paths.extend(game.art.logo.clone());
        }
        for path in paths {
            let cached = self.accents.lock().unwrap().get(&path).copied();
            if let Some(cached) = cached {
                if let Some(color) = cached {
                    if !prefer_logo {
                        self.store_game_accent(id, color);
                    }
                    return color;
                }
                continue;
            }
            let color = accent::analyze(&path);
            let snapshot = {
                let mut cache = self.accents.lock().unwrap();
                cache.insert(path, color);
                cache.clone()
            };
            accent::save_cache(&snapshot);
            if let Some(color) = color {
                if !prefer_logo {
                    self.store_game_accent(id, color);
                }
                return color;
            }
        }
        DEFAULT_ACCENT
    }

    /// Tonos ya resueltos para el arranque de la interfaz: evita una petición por juego
    /// y que las tarjetas aparezcan sin acento mientras llegan.
    pub fn accent_map(&self) -> HashMap<String, Rgb> {
        let arts: Vec<(String, Option<Rgb>, Vec<PathBuf>)> = {
            let lib = self.library.lock().unwrap();
            lib.games
                .iter()
                .map(|g| {
                    let stored = g.accent.as_deref().and_then(Rgb::from_hex);
                    let paths = g.art.cover.iter().chain(g.art.logo.iter()).cloned().collect();
                    (g.id.clone(), stored, paths)
                })
                .collect()
        };
        let accents = self.accents.lock().unwrap();
        arts.into_iter()
            .filter_map(|(id, stored, paths)| {
                let color = stored.or_else(|| {
                    paths
                        .into_iter()
                        .find_map(|path| accents.get(&path).copied().flatten())
                })?;
                Some((id, color))
            })
            .collect()
    }

    pub fn backdrop_for(&self, id: &str) -> Option<String> {
        let game = self.library.lock().unwrap().get(id).cloned()?;
        if game.banner_background {
            if let Some(source) = game.art.hero.clone().filter(|p| p.is_file()) {
                let path = backdrop::generate(&game.id, &source)?;
                return Some(crate::media::url(&path, 0));
            }
        }
        if let Some(source) = game.art.background.clone().filter(|p| p.is_file()) {
            let path = backdrop::generate(&game.id, &source)?;
            return Some(crate::media::url(&path, 0));
        }
        if game.art.background.as_ref().map(|p| !p.is_file()).unwrap_or(true) {
            if let Some(url) = game.art.urls.background.clone() {
                let target = api::steamgrid::cache_dir(&game.id).join(
                    api::steamgrid::asset_file(api::steamgrid::Slot::Background, &url),
                );
                if api::rawg::download_background_to(&url, &target) {
                    let mut lib = self.library.lock().unwrap();
                    if let Some(stored) = lib.get_mut(id) {
                        stored.art.background = Some(target.clone());
                    }
                    lib.save();
                    if let Some(path) = backdrop::generate(&game.id, &target) {
                        return Some(crate::media::url(&path, 0));
                    }
                }
            }
        }
        if let Some(rawg) = api::rawg::background(&game.id, &game.title, game.rawg_id) {
            let mut changed = false;
            {
                let mut lib = self.library.lock().unwrap();
                if let Some(stored) = lib.get_mut(id) {
                    if let Some(rawg_id) = rawg.rawg_id.filter(|rawg_id| stored.rawg_id != Some(*rawg_id)) {
                        stored.rawg_id = Some(rawg_id);
                        changed = true;
                    }
                    if let Some(url) = rawg
                        .url
                        .as_deref()
                        .filter(|url| stored.art.urls.background.as_deref() != Some(*url))
                    {
                        stored.art.urls.background = Some(url.to_string());
                        changed = true;
                    }
                }
                if changed {
                    lib.save();
                }
            }
            if changed {
                self.queue_cloud_sync();
            }
            if let Some(path) = backdrop::generate(&game.id, &rawg.path) {
                return Some(crate::media::url(&path, 0));
            }
        }
        let source = game
            .art
            .hero
            .clone()
            .filter(|path| path.is_file())
            .or_else(|| game.art.cover.clone().filter(|path| path.is_file()))?;
        let path = backdrop::generate(&game.id, &source)?;
        Some(crate::media::url(&path, 0))
    }

    pub fn play(&self, id: &str) -> Result<(), String> {
        if self.exiting.load(Ordering::SeqCst) {
            return Err("El lanzador se está cerrando".into());
        }
        let mut game = self.library.lock().unwrap().get(id).cloned().ok_or("Juego no encontrado")?;
        if game.source == Source::Minecraft && !self.cfg.lock().unwrap().minecraft_enabled {
            return Err("La integración de Minecraft está desactivada".into());
        }
        if game.source == Source::Emulation {
            let emulator = game
                .emulator
                .ok_or_else(|| format!("{} no tiene un emulador asociado", game.title))?;
            let cfg = self.cfg.lock().unwrap();
            if !scan::emulation::emulator_enabled(emulator, &cfg) {
                return Err(format!(
                    "La integración de {} está desactivada",
                    emulator.label()
                ));
            }
        }
        if !game.compatible() {
            return Err(format!("{} no se puede lanzar en este sistema", game.title));
        }
        if game.manual_exe
            && game
                .executable
                .as_ref()
                .map(|path| !path.is_file())
                .unwrap_or(false)
        {
            let missing = game
                .executable
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            return Err(format!(
                "{}: No existe el ejecutable configurado: {}",
                game.title, missing
            ));
        }
        if game.sanitize_stale_paths() {
            let mut lib = self.library.lock().unwrap();
            if let Some(stored) = lib.get_mut(&game.id) {
                stored.executable = game.executable.clone();
                stored.prefix = game.prefix.clone();
                stored.platform = game.platform;
            }
            lib.save();
        }
        {
            let mut running = self.running.lock().unwrap();
            if let Some(current) = running.as_ref() {
                return Err(format!("Ya hay un juego en ejecución: {}", current.title));
            }
            *running = Some(RunningGame {
                id: id.to_string(),
                title: game.title.clone(),
                launching: true,
                creating_prefix: false,
                started_at: unix_now(),
                pid: None,
                external: false,
                overlay_socket: None,
                overlay_hud: None,
            });
        }
        self.emit_running();
        self.sync_screenshot_shortcut();
        self.queue_cloud_presence();

        if game.source == Source::Minecraft {
            return self.play_minecraft(&game);
        }

        if cfg!(unix) && game.needs_wine() && game.proton.is_none() {
            if let Some(prefix) = game.prefix.clone() {
                let compat = prefix::compat_dir(&prefix::expand(&prefix.to_string_lossy()));
                if let Some(name) = prefix::proton_label(&compat)
                    .and_then(|label| prefix::best_proton(&self.protons, &label))
                {
                    game.proton = Some(name.clone());
                    {
                        let mut lib = self.library.lock().unwrap();
                        if let Some(stored) = lib.get_mut(&game.id) {
                            stored.proton = Some(name);
                        }
                        lib.save();
                    }
                }
            }
        }

        let prefix_root = self.cfg.lock().unwrap().prefix_root.clone();
        if cfg!(unix)
            && game.needs_wine()
            && game
                .prefix
                .as_ref()
                .map(|prefix| !prefix.exists())
                .unwrap_or(true)
        {
            if let Some((prefix, proton)) = prefix::detect_for_with_root(&game, prefix_root.as_deref())
            {
                game.prefix = Some(prefix);
                if let Some(label) = proton {
                    game.proton = Some(prefix::best_proton(&self.protons, &label).unwrap_or(label));
                }
                {
                    let mut lib = self.library.lock().unwrap();
                    if let Some(stored) = lib.get_mut(&game.id) {
                        stored.prefix = game.prefix.clone();
                        stored.proton = game.proton.clone();
                    }
                    lib.save();
                }
            }
        }

        if cfg!(unix) && game.needs_wine() && game.proton.is_none() {
            let default_proton = self.cfg.lock().unwrap().default_proton.clone();
            if !default_proton.trim().is_empty() {
                if let Some(name) = prefix::best_proton(&self.protons, &default_proton) {
                    game.proton = Some(name);
                }
            }
            if game.proton.is_none() {
                if let Some(first) = self.protons.first() {
                    game.proton = Some(first.name.clone());
                }
            }
        }

        if cfg!(unix) && game.needs_wine() && game.proton.is_some() {
            if game.prefix.is_none() || game.prefix.as_ref().map(|p| !p.exists()).unwrap_or(true) {
                self.set_creating_prefix(true);
                let result = prefix::ensure(&mut game, &self.protons, prefix_root.as_deref());
                self.set_creating_prefix(false);
                match result {
                    Ok(p) => {
                        game.prefix = Some(p);
                        {
                            let mut lib = self.library.lock().unwrap();
                            if let Some(stored) = lib.get_mut(&game.id) {
                                stored.prefix = game.prefix.clone();
                                stored.proton = game.proton.clone();
                            }
                            lib.save();
                        }
                    }
                    Err(e) => {
                        self.clear_running();
                        return Err(format!("{}: {e}", game.title));
                    }
                }
            }
        }

        let overlay = if cfg!(any(target_os = "linux", target_os = "windows"))
            && game.source != Source::Minecraft
            && self.cfg.lock().unwrap().vulkan_overlay
        {
            match crate::overlay::prepare(&self.app, &game.id) {
                Ok(layer) => Some(layer),
                Err(error) => {
                    self.log(format!("Overlay desactivado: {error}"));
                    None
                }
            }
        } else {
            None
        };
        if let Some(layer) = overlay.as_ref() {
            self.log(format!(
                "Overlay preparado: {}",
                layer.socket.display()
            ));
            #[cfg(target_os = "linux")]
            if let Some(running) = self.running.lock().unwrap().as_mut() {
                running.overlay_socket = Some(layer.socket.to_string_lossy().to_string());
            }
        }
        let options = {
            let cfg = self.cfg.lock().unwrap();
            crate::launch::LaunchOptions {
                wine_debug: cfg.wine_debug.clone(),
                wine_dll_overrides: cfg.wine_dll_overrides.clone(),
                mangohud: cfg.mangohud,
                mangohud_config: cfg.mangohud_config.clone(),
                gamemode: cfg.gamemode,
                vulkan_overlay: overlay.is_some(),
                overlay_vulkan: true,
                overlay_layer_dir: overlay.as_ref().map(|layer| layer.dir.clone()),
                overlay_socket: overlay.as_ref().map(|layer| layer.socket.clone()),
                overlay_stats: overlay.as_ref().map(|layer| layer.stats.clone()),
                overlay_gl_library: overlay.as_ref().map(|layer| layer.gl_library.clone()),
                dolphin_path: (game.source == Source::Emulation)
                    .then(|| scan::emulation::resolve_executable(Emulator::Dolphin, &cfg))
                    .flatten(),
                pcsx2_path: (game.source == Source::Emulation)
                    .then(|| scan::emulation::resolve_executable(Emulator::Pcsx2, &cfg))
                    .flatten(),
            }
        };
        let plan = match crate::launch::plan(&game, &self.protons, &options) {
            Ok(p) => p,
            Err(e) => {
                self.clear_running();
                return Err(format!("{}: {e}", game.title));
            }
        };
        let external = matches!(
            plan.kind(),
            crate::launch::PlanKind::EpicUri | crate::launch::PlanKind::SteamUri
        );
        let mut child = match plan.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.clear_running();
                return Err(format!("{}: {e}", game.title));
            }
        };
        let pid = child.id();
        if let Some(running) = self.running.lock().unwrap().as_mut() {
            running.launching = false;
            running.external = external;
            if !external {
                running.pid = Some(pid);
            }
        }
        if self.exiting.load(Ordering::SeqCst) && !external {
            let _ = self.stop_game();
            self.clear_running();
            return Ok(());
        }
        self.emit_running();
        self.start_achievement_watch(&game);
        if !matches!(plan.kind(), crate::launch::PlanKind::SteamUri) {
            if let Some(layer) = overlay.as_ref() {
                self.start_overlay_hud(
                    &game,
                    &layer.socket,
                    &layer.stats,
                    if external { None } else { Some(pid) },
                );
            }
        }
        if plan.gamemode_active() && overlay.is_some() {
            self.notify_gamemode_overlay(&game);
        }
        self.apply_launch_behavior();

        #[cfg(target_os = "windows")]
        if let Some(layer) = overlay.as_ref() {
            let app = self.app.clone();
            let game_for_overlay = game.clone();
            let id_for_overlay = id.to_string();
            let direct_pid = if external { None } else { Some(pid) };
            let library = layer.library.clone();
            let socket = layer.socket.to_string_lossy().to_string();
            std::thread::spawn(move || {
                let target = match direct_pid {
                    Some(pid) => Some(pid),
                    None => {
                        let deadline = Instant::now() + Duration::from_secs(120);
                        loop {
                            if !running_is(&app, &id_for_overlay) || Instant::now() >= deadline {
                                break None;
                            }
                            let pids = game_processes(&game_for_overlay);
                            if let Some(pid) = pids.first().copied() {
                                break Some(pid);
                            }
                            std::thread::sleep(Duration::from_millis(500));
                        }
                    }
                };
                let Some(pid) = target else {
                    return;
                };
                match crate::overlay::inject(pid, &library) {
                    Ok(()) => {
                        let service = app.state::<Service>();
                        {
                            let mut running = service.running.lock().unwrap();
                            if let Some(current) = running.as_mut() {
                                if current.id == id_for_overlay {
                                    current.overlay_socket = Some(socket);
                                }
                            }
                        }
                        service.log(format!("Overlay DirectX inyectado en PID {pid}"));
                    }
                    Err(error) => {
                        let service = app.state::<Service>();
                        service.log(format!("Overlay DirectX desactivado: {error}"));
                    }
                }
            });
        }

        if external {
            let app = self.app.clone();
            let id_owned = id.to_string();
            let started = Instant::now();
            let game_for_thread = game.clone();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(180);
                let mut found = false;
                while Instant::now() < deadline {
                    if !running_is(&app, &id_owned) {
                        return;
                    }
                    let pids = game_processes(&game_for_thread);
                    if !pids.is_empty() {
                        found = true;
                        let service = app.state::<Service>();
                        let mut running = service.running.lock().unwrap();
                        if let Some(current) = running.as_mut() {
                            if current.id == id_owned {
                                current.pid = pids.first().copied();
                            }
                        }
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                if !found {
                    let service = app.state::<Service>();
                    if running_is(&app, &id_owned) {
                        service.clear_running();
                        service.log(format!("No se detectó el proceso de {}", game_for_thread.title));
                        show_main_window(&app);
                    }
                    return;
                }

                let mut absent = 0;
                loop {
                    if !running_is(&app, &id_owned) {
                        return;
                    }
                    if game_processes(&game_for_thread).is_empty() {
                        absent += 1;
                        if absent >= 2 {
                            break;
                        }
                    } else {
                        absent = 0;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                finish_session(&app, &id_owned, started);
            });
            self.log(format!("Lanzando {}", game.title));
            return Ok(());
        }

        let wine_prefix = if cfg!(unix) && game.needs_wine() {
            game.prefix.clone().map(|p| prefix::expand(&p.to_string_lossy()))
        } else {
            None
        };
        let wine_server = if cfg!(unix) && game.needs_wine() {
            game.proton.as_deref().and_then(|name| {
                self.protons.iter().find(|p| p.name == name).map(|p| {
                    let bin = p.dir.join("files").join("bin").join("wineserver");
                    if bin.is_file() { bin } else { std::path::PathBuf::from("wineserver") }
                })
            })
        } else {
            None
        };

        self.log(format!("Lanzando {}", game.title));
        let app = self.app.clone();
        let id_owned = id.to_string();
        let started = Instant::now();
        std::thread::spawn(move || {
            let _ = child.wait();
            // Algunos wrappers (Proton) salen antes que el juego real. Si el
            // prefijo sigue teniendo un wineserver vivo, esperamos a que cierre.
            if let Some(prefix) = wine_prefix.as_ref() {
                let server = wine_server.clone().unwrap_or_else(|| std::path::PathBuf::from("wineserver"));
                let compat = prefix::compat_dir(prefix);
                loop {
                    if !running_is(&app, &id_owned) {
                        break;
                    }
                    let status = std::process::Command::new(&server)
                        .arg("-w")
                        .env("WINEPREFIX", prefix)
                        .env("STEAM_COMPAT_DATA_PATH", &compat)
                        .status();
                    match status {
                        Ok(s) if s.success() => break,
                        Ok(_) => {
                            // Sin servidor activo o wineserver no disponible: no colgar.
                            let has_server = std::process::Command::new("pgrep")
                                .args(["-af", &format!("wineserver.*{}", prefix.display())])
                                .output()
                                .map(|o| o.status.success())
                                .unwrap_or(false);
                            if !has_server { break; }
                        }
                        Err(_) => break,
                    }
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
            finish_session(&app, &id_owned, started);
        });
        Ok(())
    }

    fn start_achievement_watch(&self, game: &Game) {
        if matches!(game.source, Source::Emulation | Source::Minecraft) {
            return;
        }
        let app = self.app.clone();
        let id = game.id.clone();
        let game = game.clone();
        std::thread::spawn(move || {
            let mut known: Option<std::collections::BTreeSet<String>> = None;
            loop {
                if !running_is(&app, &id) {
                    break;
                }
                let service = app.state::<Service>();
                let lang = service.cfg.lock().unwrap().lang;
                if let Some(snapshot) = crate::achievements::for_game(&game, lang) {
                    let unlocked: std::collections::BTreeSet<String> = snapshot
                        .items
                        .iter()
                        .filter(|item| item.unlocked)
                        .map(|item| item.id.clone())
                        .collect();
                    let changed = known
                        .as_ref()
                        .map(|previous| *previous != unlocked)
                        .unwrap_or(true);
                    if changed {
                        if let Some(previous) = known.as_ref() {
                            let fresh: Vec<_> = snapshot
                                .items
                                .iter()
                                .filter(|item| {
                                    item.unlocked && !previous.contains(&item.id)
                                })
                                .collect();
                            if !fresh.is_empty() {
                                let spanish = lang == crate::config::Lang::Es;
                                let header = if fresh.len() == 1 {
                                    if spanish {
                                        "Logro desbloqueado"
                                    } else {
                                        "Achievement unlocked"
                                    }
                                } else if spanish {
                                    "Logros desbloqueados"
                                } else {
                                    "Achievements unlocked"
                                };
                                let message = fresh
                                    .iter()
                                    .map(|item| item.title.as_str())
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                let image = fresh
                                    .iter()
                                    .find_map(|item| item.icon_path.as_deref())
                                    .and_then(|path| path.to_str());
                                if let Err(error) =
                                    service.try_notify_overlay(header, &message, image)
                                {
                                    service.log(format!("Logro: {error}"));
                                }
                            }
                        }
                        let _ = service.db.save_achievements(&snapshot);
                        known = Some(unlocked);
                        let _ = app.emit("achievements-updated", &id);
                    }
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
    }

    fn apply_launch_behavior(&self) {
        let behavior = self.cfg.lock().unwrap().launch_behavior;
        match behavior {
            LaunchBehavior::Tray => hide_main_window(&self.app),
            LaunchBehavior::Minimize => minimize_main_window(&self.app),
            LaunchBehavior::Nothing => {}
        }
    }

    fn play_minecraft(&self, game: &Game) -> Result<(), String> {
        let mut settings = crate::minecraft::MinecraftSettings::load();
        let status = self.minecraft_status();
        let version = status
            .selected
            .clone()
            .ok_or("No hay versiones de Minecraft instaladas")?;
        settings.version = Some(version.clone());
        settings.save();
        if let Err(error) = crate::minecraft::ensure_java(&self.app, &settings, &version) {
            self.clear_running();
            return Err(format!("Minecraft: {error}"));
        }
        let mut launch = match crate::minecraft::prepare(&settings, &version) {
            Ok(launch) => launch,
            Err(error) => {
                self.clear_running();
                return Err(format!("Minecraft: {error}"));
            }
        };
        #[cfg(target_os = "linux")]
        let overlay = if self.cfg.lock().unwrap().vulkan_overlay {
            match crate::overlay::prepare(&self.app, &game.id) {
                Ok(layer) => Some(layer),
                Err(error) => {
                    self.log(format!("Overlay desactivado: {error}"));
                    None
                }
            }
        } else {
            None
        };
        #[cfg(not(target_os = "linux"))]
        let overlay: Option<crate::overlay::LayerConfig> = None;
        if let Some(layer) = overlay.as_ref() {
            self.log(format!(
                "Overlay preparado: {}",
                layer.socket.display()
            ));
            #[cfg(target_os = "linux")]
            if let Some(running) = self.running.lock().unwrap().as_mut() {
                running.overlay_socket = Some(layer.socket.to_string_lossy().to_string());
            }
        }
        let options = {
            let cfg = self.cfg.lock().unwrap();
            crate::launch::LaunchOptions {
                mangohud: cfg.mangohud,
                mangohud_config: cfg.mangohud_config.clone(),
                gamemode: cfg.gamemode,
                vulkan_overlay: overlay.is_some(),
                overlay_vulkan: false,
                overlay_layer_dir: overlay.as_ref().map(|layer| layer.dir.clone()),
                overlay_socket: overlay.as_ref().map(|layer| layer.socket.clone()),
                overlay_stats: overlay.as_ref().map(|layer| layer.stats.clone()),
                overlay_gl_library: overlay.as_ref().map(|layer| layer.gl_library.clone()),
                ..Default::default()
            }
        };
        let gamemode = crate::launch::apply_to_command(
            &mut launch.program,
            &mut launch.args,
            &mut launch.env,
            &options,
        );
        let log_path = launch.log_path.clone();
        let mut child = match crate::minecraft::spawn(&launch) {
            Ok(child) => child,
            Err(error) => {
                self.clear_running();
                return Err(format!("Minecraft: {error}"));
            }
        };
        let pid = child.id();
        if let Some(running) = self.running.lock().unwrap().as_mut() {
            running.launching = false;
            running.pid = Some(pid);
        }
        if self.exiting.load(Ordering::SeqCst) {
            let _ = self.stop_game();
            self.clear_running();
            return Ok(());
        }
        self.emit_running();
        if let Some(layer) = overlay.as_ref() {
            self.start_overlay_hud(&game, &layer.socket, &layer.stats, Some(pid));
            if gamemode {
                self.notify_gamemode_overlay(&game);
            }
        }
        self.sync_screenshot_shortcut();
        self.log(format!(
            "Lanzando Minecraft {version} (offline) · {}",
            log_path.display()
        ));
        self.apply_launch_behavior();
        let app = self.app.clone();
        let id_owned = game.id.clone();
        let started = Instant::now();
        std::thread::spawn(move || {
            let status = child.wait();
            if let Ok(status) = &status {
                if !status.success() {
                    let service = app.state::<Service>();
                    service.log(format!(
                        "Minecraft terminó con error ({status}). Revisa {}",
                        log_path.display()
                    ));
                }
            }
            finish_session(&app, &id_owned, started);
        });
        Ok(())
    }
}

fn running_is(app: &AppHandle, id: &str) -> bool {
    let service = app.state::<Service>();
    let running = service.running.lock().unwrap();
    running.as_ref().map(|r| r.id.as_str()) == Some(id)
}

fn finish_session(app: &AppHandle, id: &str, started: Instant) {
    let minutes = (started.elapsed().as_secs() / 60).max(1) as u64;
    let service = app.state::<Service>();
    if !running_is(app, id) {
        return;
    }
    let exiting = service.exiting.load(Ordering::SeqCst);
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(g) = lib.get_mut(id) {
            g.playtime_min += minutes;
            g.last_played = Some(unix_now());
            g.last_session_min = minutes;
        }
        lib.save();
    }
    service.clear_running();
    if !exiting {
        show_main_window(app);
    }
    service.log(format!("Sesión finalizada (+{minutes} min)"));
    service.emit_library();
    service.queue_cloud_sync();
}

fn exit_should_stop_game(running: &RunningGame) -> bool {
    !running.external && running.pid.is_some()
}

fn foreground_matches_game(running_pid: Option<u32>, game_pids: &[u32], foreground: u32) -> bool {
    running_pid == Some(foreground) || game_pids.contains(&foreground)
}

#[cfg(unix)]
pub(crate) fn game_processes(game: &Game) -> Vec<u32> {
    let install = std::fs::canonicalize(&game.install_dir)
        .unwrap_or_else(|_| game.install_dir.clone());
    let install_text = install.to_string_lossy().to_string();
    let install_win = format!("Z:{}", install_text.replace('/', "\\"));
    let prefix = game
        .prefix
        .as_ref()
        .map(|path| prefix::expand(&path.to_string_lossy()))
        .map(|path| std::fs::canonicalize(&path).unwrap_or(path));
    let prefix_text = prefix.as_ref().map(|path| path.to_string_lossy().to_string());
    let compat_text = prefix
        .as_ref()
        .map(|path| prefix::compat_dir(path).to_string_lossy().to_string());
    let exe_name = game
        .executable
        .as_ref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().to_ascii_lowercase());
    let me = std::process::id();

    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == me {
            continue;
        }
        let proc = entry.path();
        let raw = std::fs::read(proc.join("cmdline")).unwrap_or_default();
        let cmdline = String::from_utf8_lossy(&raw).replace('\0', " ");
        let comm = std::fs::read_to_string(proc.join("comm")).unwrap_or_default();
        let comm = comm.trim_end().to_string();
        let exe = std::fs::read_link(proc.join("exe")).ok();
        let exe_match = exe
            .as_ref()
            .map(|path| path.starts_with(&install))
            .unwrap_or(false);
        let cmd_match = !install_text.is_empty() && cmdline.contains(&install_text);
        let win_match = !install_win.is_empty()
            && cmdline
                .to_ascii_lowercase()
                .contains(&install_win.to_ascii_lowercase());
        let comm_lower = comm.to_ascii_lowercase();
        let name_match = prefix.is_none()
            && exe_name
                .as_ref()
                .map(|name| {
                    cmdline.to_ascii_lowercase().contains(name)
                        || (!comm_lower.is_empty()
                            && (comm_lower.starts_with(name) || name.starts_with(&comm_lower)))
                })
                .unwrap_or(false);
        let mut env_match = false;
        if !(exe_match || cmd_match || win_match || name_match) {
            if let (Some(prefix_text), Some(compat_text)) =
                (prefix_text.as_ref(), compat_text.as_ref())
            {
                let maybe_wine = cmdline.contains(".exe")
                    || cmdline.contains(".ex")
                    || cmdline.to_ascii_lowercase().contains("wine")
                    || comm.to_ascii_lowercase().contains("wine");
                if maybe_wine {
                    let raw = std::fs::read(proc.join("environ")).unwrap_or_default();
                    let env = String::from_utf8_lossy(&raw);
                    env_match = env.split('\0').any(|kv| {
                        kv == format!("WINEPREFIX={prefix_text}")
                            || kv == format!("STEAM_COMPAT_DATA_PATH={compat_text}")
                    });
                }
            }
        }
        if exe_match || cmd_match || win_match || env_match || name_match {
            out.push(pid);
        }
    }
    out
}

#[cfg(windows)]
pub(crate) fn game_processes(game: &Game) -> Vec<u32> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn normalized(path: &str) -> String {
        path.replace('/', "\\").to_ascii_lowercase()
    }

    let exe_name = game
        .executable
        .as_ref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().to_ascii_lowercase());
    let exe_path = game
        .executable
        .as_ref()
        .map(|path| normalized(&path.to_string_lossy()));
    let install = normalized(&game.install_dir.to_string_lossy());
    let install_prefix = format!("{}\\", install.trim_end_matches('\\'));
    let me = std::process::id();

    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Vec::new();
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            more = Process32NextW(snapshot, &mut entry).is_ok();
            if pid == 0 || pid == me {
                continue;
            }
            let end = entry
                .szExeFile
                .iter()
                .position(|&value| value == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
            if let Some(expected) = exe_name.as_deref() {
                if name != expected {
                    continue;
                }
            }
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                continue;
            };
            let mut buffer = [0u16; 1024];
            let mut size = buffer.len() as u32;
            let path = if QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut size,
            )
            .is_ok()
            {
                normalized(&String::from_utf16_lossy(&buffer[..size as usize]))
            } else {
                String::new()
            };
            let _ = CloseHandle(process);
            let exact = exe_path.as_deref() == Some(path.as_str());
            let inside_install = !install_prefix.is_empty() && path.starts_with(&install_prefix);
            if exact || inside_install {
                out.push(pid);
            }
        }
        let _ = CloseHandle(snapshot);
        out
    }
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn game_processes(_game: &Game) -> Vec<u32> {
    Vec::new()
}

// --- ventana principal ---

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn hide_overlay_menu(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("overlay-menu") {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            crate::overlay_menu_blur::reset(&handle);
            let _ = window.hide();
        });
    }
}

pub fn toggle_overlay_menu(app: &AppHandle) {
    let Some(window) = app.get_webview_window("overlay-menu") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        hide_overlay_menu(app);
        return;
    }
    {
        let service = app.state::<Service>();
        let running = service.running.lock().unwrap();
        match running.as_ref() {
            Some(game) if !game.launching => {}
            _ => return,
        }
    }
    let layer_shell = crate::overlay_menu_layer::active();
    let active_output = if layer_shell {
        crate::overlay_menu_layer::active_output()
    } else {
        None
    };
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if !layer_shell {
            if let Ok(Some(monitor)) = handle.primary_monitor() {
                let position = monitor.position();
                let size = monitor.size();
                let _ = window.set_position(tauri::PhysicalPosition::new(position.x, position.y));
                let _ = window.set_size(tauri::PhysicalSize::new(size.width, size.height));
            }
        } else {
            let _ = crate::overlay_menu_layer::select_output(&window, active_output.as_deref());
        }
        let _ = window.set_focusable(true);
        if !layer_shell {
            let _ = window.set_always_on_top(true);
        }
        let _ = window.show();
        let _ = window.set_ignore_cursor_events(false);
        let _ = window.set_focus();
        let _ = window.emit("overlay-menu-opened", ());
    });
}

fn hide_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
}

fn minimize_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.minimize();
    }
}

// --- funciones libres que lanzan trabajo en segundo plano ---

pub fn start_background(app: AppHandle) {
    start_asset_warmup(app.clone(), None);
    start_prefix_scan(app.clone());
    start_size_scan(app.clone());
    start_missing_tiers(app.clone());
    start_gamepad(app.clone());
    {
        let service = app.state::<Service>();
        // Limpieza de arranque: si el proceso anterior murió sin cerrar
        // sesión, se borra cualquier juego que hubiera quedado como activo.
        service.queue_cloud_presence();
    }
    std::thread::spawn(move || {
        let mut last_pulse = Instant::now();
        loop {
            std::thread::sleep(CLOUD_BACKGROUND_TICK);
            let service = app.state::<Service>();
            if last_pulse.elapsed() >= CLOUD_PRESENCE_PULSE {
                last_pulse = Instant::now();
                service.queue_cloud_presence();
            } else {
                service.queue_cloud_sync();
            }
        }
    });
}

/// Prepara arte, capturas y fondos de los juegos en segundo plano. Se usa al
/// arrancar, tras un escaneo y al añadir un juego, para que la ficha no tenga
/// que ser la primera en pedir los assets.
pub fn start_asset_warmup(app: AppHandle, only: Option<String>) {
    start_art(app.clone(), only.clone());
    queue_rawg_assets(app, only);
}

fn queue_rawg_assets(app: AppHandle, only: Option<String>) {
    if crate::config::rawg_key().is_empty() {
        return;
    }
    let service = app.state::<Service>();
    let ids: Vec<String> = match only {
        Some(id) => vec![id],
        None => service.games().into_iter().map(|game| game.id).collect(),
    };
    {
        let mut queue = service.asset_queue.lock().unwrap();
        for id in ids {
            if !id.is_empty() && !queue.contains(&id) {
                queue.push(id);
            }
        }
    }
    spawn_asset_worker(app);
}

fn spawn_asset_worker(app: AppHandle) {
    let service = app.state::<Service>();
    if service.asset_worker.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || loop {
        let next = app
            .state::<Service>()
            .asset_queue
            .lock()
            .unwrap()
            .pop();
        if let Some(id) = next {
            warm_assets_for_game(&app, &id);
            continue;
        }
        // Marcar libre y volver a mirar la cola evita perder un alta que llegue
        // justo mientras el trabajador se está deteniendo.
        let service = app.state::<Service>();
        service.asset_worker.store(false, Ordering::SeqCst);
        if service.asset_queue.lock().unwrap().is_empty() {
            break;
        }
        if service.asset_worker.swap(true, Ordering::SeqCst) {
            break;
        }
    });
}

fn warm_assets_for_game(app: &AppHandle, id: &str) {
    let service = app.state::<Service>();
    let Some(game) = service.games().into_iter().find(|game| game.id == id) else {
        return;
    };
    let mut saved = game.rawg_id;
    api::rawg::screenshots(&game.id, &game.title, game.rawg_id, |batch| {
        if let Some(rawg_id) = batch.rawg_id.filter(|rawg_id| saved != Some(*rawg_id)) {
            store_rawg_id(app, &game.id, rawg_id);
            saved = Some(rawg_id);
        }
        let _ = app.emit(
            "game-shots",
            Shots {
                id: game.id.clone(),
                shots: batch.shots,
                done: batch.done,
            },
        );
    });
    // El fondo usa el `rawg_id` recién resuelto y deja el JPEG listo para el hover.
    let _ = service.backdrop_for(id);
}

fn store_rawg_id(app: &AppHandle, game_id: &str, rawg_id: u32) {
    let service = app.state::<Service>();
    let mut lib = service.library.lock().unwrap();
    if let Some(stored) = lib.get_mut(game_id) {
        if stored.rawg_id != Some(rawg_id) {
            stored.rawg_id = Some(rawg_id);
            lib.save();
        }
    }
}

pub fn scan_blocking(app: AppHandle) -> Result<scan::ScanOutcome, String> {
    scan_with_scope(app, false)
}

pub fn scan_emulation_blocking(app: AppHandle) -> Result<scan::ScanOutcome, String> {
    scan_with_scope(app, true)
}

fn scan_with_scope(app: AppHandle, emulation_only: bool) -> Result<scan::ScanOutcome, String> {
    let service = app.state::<Service>();
    if service.scanning.swap(true, Ordering::SeqCst) {
        return Ok(scan::ScanOutcome {
            games: service.games(),
            ignored: Vec::new(),
        });
    }
    service.emit_busy();
    let cfg = service.cfg();
    let outcome = if emulation_only {
        scan::ScanOutcome {
            games: scan::emulation::scan(&cfg),
            ignored: Vec::new(),
        }
    } else {
        scan::scan_all(&cfg)
    };
    let scan::ScanOutcome {
        games: found,
        ignored: mut candidates,
    } = outcome;
    let count = found.len();
    {
        let mut lib = service.library.lock().unwrap();
        lib.games.retain(|game| {
            if game.is_emulator_application() {
                return false;
            }
            if game.source != Source::Emulation {
                return true;
            }
            let active = match game.emulator {
                Some(Emulator::Dolphin) => cfg.dolphin_enabled,
                Some(Emulator::Pcsx2) => cfg.pcsx2_enabled,
                None => false,
            };
            !active
                || game
                    .executable
                    .as_ref()
                    .map(|path| path.is_file())
                    .unwrap_or(false)
        });
        lib.merge(found);
        let known: std::collections::HashSet<String> = lib
            .games
            .iter()
            .filter_map(|game| game.executable.as_ref())
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        candidates.retain(|item| {
            !known.contains(&item.executable) && std::path::Path::new(&item.executable).is_file()
        });
    }
    if emulation_only {
        service.log(format!(
            "Escaneo de emuladores completado: {count} juegos detectados"
        ));
    } else {
        service.log(format!("Escaneo completado: {count} juegos detectados"));
    }
    service.scanning.store(false, Ordering::SeqCst);
    service.emit_library();
    service.emit_busy();
    service.queue_cloud_sync();
    start_asset_warmup(app.clone(), None);
    if !emulation_only {
        start_tiers(app.clone());
        start_prefix_scan(app.clone());
    }
    start_size_scan(app.clone());
    Ok(scan::ScanOutcome {
        games: service.games(),
        ignored: candidates,
    })
}

pub fn start_art(app: AppHandle, only: Option<String>) {
    let service = app.state::<Service>();
    if service.art_fetching.swap(true, Ordering::SeqCst) {
        // Un alta o un escaneo puede llegar mientras la tanda anterior sigue
        // viva; al terminar se vuelve a mirar la biblioteca en vez de perderlo.
        service.art_pending.store(true, Ordering::SeqCst);
        return;
    }
    service.emit_busy();
    let cfg = service.cfg();
    let app2 = app.clone();
    std::thread::spawn(move || {
        let http = api::client();
        let client = if cfg.steamgrid_enabled && !cfg.steamgrid_key.trim().is_empty() {
            api::steamgrid::Client::new(cfg.steamgrid_key.trim())
        } else {
            None
        };
        let service = app2.state::<Service>();
        let force = only.is_some();
        let all: Vec<Game> = service.games();
        let games: Vec<Game> = if let Some(id) = &only {
            all.into_iter().filter(|g| g.id == *id).collect()
        } else {
            all.into_iter().filter(|g| g.art.needs_fetch()).collect()
        };
        if games.is_empty() {
            finish_art(&app2);
            return;
        }
        let Some(client) = client else {
            // Sin SteamGridDB solo se pueden recuperar las URLs ya guardadas.
            let mut restored = false;
            if let Some(http) = http.as_ref() {
                for game in &games {
                    let mut art = game.art.clone();
                    if api::steamgrid::restore_from_urls(http, &game.id, &mut art) {
                        apply_art(&app2, &game.id, &art, None);
                        restored = true;
                    }
                }
            }
            let service = app2.state::<Service>();
            if !cfg.steamgrid_enabled {
                service.log("SteamGridDB desactivado".into());
            } else if restored {
                service.log("Arte restaurado desde las URLs guardadas".into());
            } else {
                service.log("SteamGridDB no configurado".into());
            }
            finish_art(&app2);
            return;
        };
        for game in games {
            if game.id.is_empty() { continue; }
            let (assets, sgdb_id) = api::steamgrid::fetch_assets(&client, &game.id, &game, force);
            apply_art(&app2, &game.id, &assets, sgdb_id);
        }
        let service = app2.state::<Service>();
        service.log("Arte sincronizado".into());
        finish_art(&app2);
    });
}

/// Guarda el arte resuelto de un juego, invalida el acento si cambió y encola
/// la sincronización para que las URLs de origen suban a la nube.
fn apply_art(app: &AppHandle, id: &str, art: &crate::model::Art, sgdb_id: Option<u32>) -> bool {
    let service = app.state::<Service>();
    let mut old_paths = Vec::new();
    let mut changed = false;
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(id) {
            let mut next_art = art.clone();
            if stored.source == Source::Emulation
                && stored
                    .art
                    .cover
                    .as_ref()
                    .map(|path| path.is_file())
                    .unwrap_or(false)
            {
                next_art.cover = stored.art.cover.clone();
            }
            if stored.art != next_art {
                old_paths = stored.art.paths().into_iter().cloned().collect();
                stored.art = next_art;
                stored.art_rev = stored.art_rev.wrapping_add(1);
                // El acento guardado dependía del arte anterior.
                stored.accent = None;
                changed = true;
            }
            if let Some(sgdb_id) = sgdb_id {
                if stored.sgdb_id != Some(sgdb_id) {
                    stored.sgdb_id = Some(sgdb_id);
                    changed = true;
                }
            }
            if changed {
                backdrop::invalidate(&stored.id);
            }
        }
        if changed {
            lib.save();
        }
    }
    if !changed {
        return false;
    }
    if !old_paths.is_empty() {
        let mut cache = service.accents.lock().unwrap();
        for path in old_paths {
            cache.remove(&path);
        }
        accent::save_cache(&cache);
    }
    service.emit_library();
    let _ = app.emit("art-updated", id);
    service.queue_cloud_sync();
    true
}

fn finish_art(app: &AppHandle) {
    let service = app.state::<Service>();
    service.art_fetching.store(false, Ordering::SeqCst);
    service.emit_busy();
    if service.art_pending.swap(false, Ordering::SeqCst) {
        start_art(app.clone(), None);
    }
}

pub fn start_tiers(app: AppHandle) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let service = app.state::<Service>();
    let cfg = service.cfg();
    if !cfg.protondb_enabled {
        service.log("ProtonDB desactivado".into());
        return;
    }
    let games: Vec<Game> = service
        .games()
        .into_iter()
        .filter(|g| g.needs_wine())
        .collect();
    run_tier_sync(app, games, true);
}

fn start_missing_tiers(app: AppHandle) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let service = app.state::<Service>();
    if !service.cfg().protondb_enabled {
        return;
    }
    let pending: Vec<Game> = service
        .games()
        .into_iter()
        .filter(|g| g.needs_wine() && g.app_id.is_some() && g.tier == Tier::Unknown)
        .collect();
    if pending.is_empty() {
        return;
    }
    run_tier_sync(app, pending, false);
}

fn run_tier_sync(app: AppHandle, games: Vec<Game>, log_done: bool) {
    let service = app.state::<Service>();
    if service.tier_fetching.swap(true, Ordering::SeqCst) {
        return;
    }
    service.emit_busy();
    let app2 = app.clone();
    std::thread::spawn(move || {
        let service = app2.state::<Service>();
        let mut cache = service.protondb_cache.lock().unwrap().clone();
        for game in &games {
            sync_game_tier(&app2, game, &mut cache);
        }
        let service = app2.state::<Service>();
        *service.protondb_cache.lock().unwrap() = cache;
        crate::api::protondb::save_cache(&service.protondb_cache.lock().unwrap());
        service.tier_fetching.store(false, Ordering::SeqCst);
        service.emit_busy();
        if log_done {
            service.log("Tiers sincronizados".into());
        }
    });
}

fn sync_game_tier(app: &AppHandle, game: &Game, cache: &mut HashMap<u32, Tier>) {
    if !game.needs_wine() {
        return;
    }
    let app_id = game.app_id.or_else(|| {
        (game.source != Source::Desktop)
            .then(|| api::steamart::exact_app_id_by_title(&game.title))
            .flatten()
    });
    let Some(app_id) = app_id else { return };
    let tier = api::protondb::fetch(app_id);
    let service = app.state::<Service>();
    let mut changed = false;
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&game.id) {
            if stored.app_id.is_none() {
                stored.app_id = Some(app_id);
                changed = true;
            }
            if let Some(tier) = tier {
                stored.tier = tier;
                cache.insert(app_id, tier);
                changed = true;
            }
        }
        if changed {
            lib.save();
        }
    }
    if changed {
        service.emit_library();
    }
}

pub fn start_prefix_scan(app: AppHandle) {
    let service = app.state::<Service>();
    let pending: Vec<Game> = service
        .games()
        .into_iter()
        .filter(|g| g.may_use_prefix() && g.prefix.is_none())
        .collect();
    if pending.is_empty() {
        return;
    }
    if service.prefix_scanning.swap(true, Ordering::SeqCst) {
        return;
    }
    service.emit_busy();
    let prefix_root = service.cfg.lock().unwrap().prefix_root.clone();
    let app2 = app.clone();
    std::thread::spawn(move || {
        for game in pending {
            if let Some((prefix, proton)) =
                prefix::detect_for_with_root(&game, prefix_root.as_deref())
            {
                let service = app2.state::<Service>();
                let mut lib = service.library.lock().unwrap();
                if let Some(stored) = lib.get_mut(&game.id) {
                    if stored.prefix.is_none() {
                        stored.prefix = Some(prefix);
                        if let Some(label) = proton {
                            if let Some(p) = prefix::best_proton(&service.protons, &label) {
                                stored.proton = Some(p);
                            } else {
                                stored.proton = Some(label);
                            }
                        }
                        lib.save();
                    }
                }
            }
        }
        let service = app2.state::<Service>();
        service.prefix_scanning.store(false, Ordering::SeqCst);
        service.emit_library();
        service.emit_busy();
        service.log("Prefijos detectados".into());
    });
}

pub fn start_size_scan(app: AppHandle) {
    let service = app.state::<Service>();
    let pending: Vec<(String, PathBuf)> = {
        let lib = service.library.lock().unwrap();
        lib.games
            .iter()
            .filter(|game| {
                game.source != Source::Emulation
                    && game.size_bytes.is_none()
                    && game.install_dir.is_dir()
            })
            .map(|game| (game.id.clone(), game.install_dir.clone()))
            .collect()
    };
    if pending.is_empty() || service.size_scanning.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        for (id, path) in pending {
            if !path.is_dir() {
                continue;
            }
            let size = scan::dir_size(&path);
            let service = app.state::<Service>();
            let mut changed = false;
            {
                let mut lib = service.library.lock().unwrap();
                if let Some(game) = lib.get_mut(&id) {
                    if game.size_bytes.is_none() {
                        game.size_bytes = Some(size);
                        changed = true;
                    }
                }
                if changed {
                    lib.save();
                }
            }
            if changed {
                service.emit_library();
            }
        }
        let service = app.state::<Service>();
        service.size_scanning.store(false, Ordering::SeqCst);
        start_size_scan(app.clone());
    });
}

#[derive(Clone, serde::Serialize)]
pub struct ArtAssets {
    pub id: String,
    pub sgdb_id: u32,
    pub assets: Vec<api::steamgrid::Asset>,
}

#[derive(Clone, serde::Serialize)]
pub struct BackgroundAssets {
    pub id: String,
    pub assets: Vec<api::steamgrid::Asset>,
}

fn steamgrid_key(service: &Service) -> Option<String> {
    let key = service.cfg().steamgrid_key.trim().to_string();
    if key.is_empty() {
        service.toast("Configura SteamGridDB".into());
        return None;
    }
    Some(key)
}

/// Capturas de RAWG del juego abierto en la ficha, ya guardadas en disco.
/// Se emiten por tandas: `done` marca que ya no llegan más.
#[derive(Clone, serde::Serialize)]
pub struct Shots {
    pub id: String,
    pub shots: Vec<std::path::PathBuf>,
    pub done: bool,
}

pub fn game_screenshots(app: AppHandle, id: String) {
    let service = app.state::<Service>();
    let Some(game) = service.games().into_iter().find(|game| game.id == id) else {
        return;
    };
    let known = game.rawg_id;
    std::thread::spawn(move || {
        let mut saved = known;
        api::rawg::screenshots(&game.id, &game.title, known, |batch| {
            // El id resuelto se guarda para no repetir la búsqueda por título.
            if let Some(rawg_id) = batch.rawg_id.filter(|id| saved != Some(*id)) {
                store_rawg_id(&app, &game.id, rawg_id);
                saved = Some(rawg_id);
            }
            let _ = app.emit(
                "game-shots",
                Shots {
                    id: game.id.clone(),
                    shots: batch.shots,
                    done: batch.done,
                },
            );
        });
    });
}

/// Juegos de SteamGridDB que coinciden con el término (para desambiguar).
pub fn art_games(app: AppHandle, id: String, query: String) {
    let service = app.state::<Service>();
    let Some(key) = steamgrid_key(&service) else { return };
    let app2 = app.clone();
    std::thread::spawn(move || {
        let Some(client) = api::steamgrid::Client::new(&key) else { return };
        let mut results = client.search_games(&query);
        if results.is_empty() {
            let app_id = app2
                .state::<Service>()
                .games()
                .into_iter()
                .find(|game| game.id == id)
                .and_then(|game| game.app_id);
            if let Some(found) = app_id.and_then(|app_id| client.game_by_steam(app_id)) {
                results.push((found, query));
            }
        }
        let _ = app2.emit("art-games", Candidates { id, results });
    });
}

/// Todas las imágenes de un juego, ya separadas por tipo.
pub fn art_assets(app: AppHandle, id: String, sgdb_id: u32) {
    let service = app.state::<Service>();
    let Some(key) = steamgrid_key(&service) else { return };
    std::thread::spawn(move || {
        let Some(client) = api::steamgrid::Client::new(&key) else { return };
        let mut assets = Vec::new();
        // Banners de Steam primero: 3840x1240 y capturas 1080p sin clave de API.
        let game = app.state::<Service>().games().into_iter().find(|g| g.id == id);
        let app_id = game.as_ref().and_then(|game| game.app_id).or_else(|| {
            game.as_ref()
                .and_then(|game| api::steamart::app_id_by_title(&game.title))
        });
        if let Some(app_id) = app_id {
            assets.extend(api::steamart::banners(app_id));
        }
        for slot in api::steamgrid::Slot::ALL {
            assets.extend(client.list(slot, sgdb_id));
            // Límite público de la API: 2 peticiones por segundo.
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
        // Se recuerda el id para las descargas automáticas de la biblioteca.
        {
            let service = app.state::<Service>();
            let mut lib = service.library.lock().unwrap();
            if let Some(stored) = lib.get_mut(&id) {
                stored.sgdb_id = Some(sgdb_id);
            }
            lib.save();
        }
        let _ = app.emit("art-assets", ArtAssets { id, sgdb_id, assets });
    });
}

/// Fondos de RAWG para el selector de arte. Se piden aparte de SteamGridDB
/// porque no dependen de su clave y así el resto de huecos carga igual.
pub fn art_backgrounds(app: AppHandle, id: String) {
    let service = app.state::<Service>();
    let Some(game) = service.games().into_iter().find(|game| game.id == id) else { return };
    std::thread::spawn(move || {
        let assets = api::rawg::background_assets(&game.title, game.rawg_id)
            .into_iter()
            .map(|url| api::steamgrid::Asset {
                slot: api::steamgrid::Slot::Background,
                source: "RAWG",
                thumb: url.clone(),
                url,
                width: 0,
                height: 0,
            })
            .collect();
        let _ = app.emit("art-backgrounds", BackgroundAssets { id, assets });
    });
}

/// Imagen elegida del disco: se copia al arte del juego para que no dependa de
/// la ruta original y se comprueba que de verdad sea una imagen.
pub fn art_file(app: AppHandle, id: String, slot: String, chosen: String) {
    let Some(slot) = api::steamgrid::Slot::from_key(&slot) else { return };
    let service = app.state::<Service>();
    let source = prefix::expand(&chosen);
    if !source.is_file() {
        service.toast("Ese archivo no existe".into());
        return;
    }
    let target = api::steamgrid::cache_dir(&id).join(api::steamgrid::manual_file(slot, &source));
    let folder = target.parent().map(|folder| folder.to_path_buf());
    let copied = folder
        .map(|folder| std::fs::create_dir_all(folder).is_ok())
        .unwrap_or(false)
        && std::fs::copy(&source, &target).is_ok();
    // Una imagen corrupta no debe dejar un archivo basura en el arte del juego.
    if !copied || image::image_dimensions(&target).is_err() {
        let _ = std::fs::remove_file(&target);
        service.toast("Esa imagen no se puede leer".into());
        return;
    }
    set_art(&service, &id, slot, &target, None);
    service.toast("Arte actualizado".into());
}

/// Descarga la imagen elegida y la coloca en su hueco del juego.
pub fn art_apply(app: AppHandle, id: String, slot: String, url: String) {
    let Some(slot) = api::steamgrid::Slot::from_key(&slot) else { return };
    let service = app.state::<Service>();
    let target = api::steamgrid::cache_dir(&id).join(api::steamgrid::asset_file(slot, &url));
    if slot == api::steamgrid::Slot::Background {
        std::thread::spawn(move || {
            if !api::rawg::download_background_to(&url, &target) {
                app.state::<Service>().toast("No se pudo descargar el fondo".into());
                return;
            }
            let service = app.state::<Service>();
            set_art(&service, &id, slot, &target, Some(&url));
            service.toast("Fondo actualizado".into());
        });
        return;
    }
    let Some(key) = steamgrid_key(&service) else { return };
    std::thread::spawn(move || {
        let Some(client) = api::steamgrid::Client::new(&key) else { return };
        if client.download(&url, &target).is_none() {
            app.state::<Service>().toast("No se pudo descargar la imagen".into());
            return;
        }
        let service = app.state::<Service>();
        set_art(&service, &id, slot, &target, Some(&url));
        service.toast("Arte actualizado".into());
    });
}

/// Guarda la imagen en su hueco y limpia lo que dependía del arte anterior.
/// `url` es el origen de la imagen (None si se eligió a mano del disco).
fn set_art(
    service: &Service,
    id: &str,
    slot: api::steamgrid::Slot,
    target: &std::path::Path,
    url: Option<&str>,
) {
    let mut previous = None;
    let mut old_paths = Vec::new();
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(id) {
            old_paths = stored.art.paths().into_iter().cloned().collect();
            previous = api::steamgrid::slot_mut(&mut stored.art, slot).replace(target.to_path_buf());
            *api::steamgrid::url_slot_mut(&mut stored.art.urls, slot) = url.map(str::to_string);
            stored.art_rev = stored.art_rev.wrapping_add(1);
            // El acento guardado dependía del arte anterior.
            stored.accent = None;
        }
        lib.save();
    }
    if let Some(previous) = previous.filter(|path| path.as_path() != target) {
        if previous.parent() == target.parent() {
            let _ = std::fs::remove_file(previous);
        }
    }
    {
        let mut cache = service.accents.lock().unwrap();
        let mut removed = false;
        for path in old_paths {
            removed = cache.remove(&path).is_some() || removed;
        }
        if removed {
            accent::save_cache(&cache);
        }
    }
    backdrop::invalidate(id);
    service.emit_library();
    service.queue_cloud_sync();
}

/// Prefijo elegido a mano en el diálogo del juego: se valida y se saca el
/// Proton del propio prefijo cuando lo tiene.
pub fn pick_prefix(app: AppHandle, id: String, chosen: String) {
    let service = app.state::<Service>();
    let Some(prefix) = prefix::normalize(&prefix::expand(&chosen)) else {
        service.toast("Esa carpeta no es un prefijo Wine".into());
        return;
    };
    let proton = prefix::proton_label(&prefix::compat_dir(&prefix))
        .and_then(|label| prefix::best_proton(&service.protons, &label));
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&id) {
            stored.prefix = Some(prefix);
            if proton.is_some() {
                stored.proton = proton;
            }
        }
        lib.save();
    }
    service.emit_library();
    service.toast("Prefijo asignado".into());
}

pub fn pick_executable(app: AppHandle, id: String, chosen: String) {
    let service = app.state::<Service>();
    let path = prefix::expand(&chosen);
    if !path.is_file() {
        service.toast("Ese archivo no existe".into());
        return;
    }
    let platform = scan::detect_platform(Some(&path));
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&id) {
            stored.install_dir = path.parent().unwrap_or(&path).to_path_buf();
            stored.executable = Some(path);
            stored.manual_exe = true;
            stored.platform = platform;
            stored.platform_locked = true;
            if stored.is_native_linux() {
                stored.tier = Tier::Unknown;
            }
        }
        lib.save();
    }
    service.emit_library();
    service.queue_cloud_sync();
    start_missing_tiers(app.clone());
    service.toast("Ejecutable asignado".into());
}

fn find_game_executable(game: &Game) -> Result<std::path::PathBuf, &'static str> {
    let dir = prefix::expand(&game.install_dir.to_string_lossy());
    if !dir.is_dir() {
        return Err("La carpeta de instalación no existe");
    }
    let mut hints = vec![game.title.clone()];
    if let Some(name) = dir.file_name().and_then(|name| name.to_str()) {
        if !name.trim().is_empty() && name != game.title {
            hints.push(name.to_string());
        }
    }
    scan::find_executable(&dir, &hints).ok_or("No se encontró un ejecutable en la carpeta de instalación")
}

/// Busca el ejecutable principal dentro de la carpeta de instalación actual y
/// lo guarda como elección manual para que los escaneos no lo sobrescriban.
pub fn detect_executable(app: AppHandle, id: String) {
    let service = app.state::<Service>();
    let game = service.games().into_iter().find(|game| game.id == id);
    let Some(game) = game else { return; };
    let path = match find_game_executable(&game) {
        Ok(path) => path,
        Err(message) => {
            service.toast(message.into());
            return;
        }
    };
    let platform = scan::detect_platform(Some(&path));
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&id) {
            stored.executable = Some(path);
            stored.manual_exe = true;
            stored.platform = platform;
            stored.platform_locked = true;
            if stored.is_native_linux() {
                stored.tier = Tier::Unknown;
            }
        }
        lib.save();
    }
    service.emit_library();
    service.queue_cloud_sync();
    start_missing_tiers(app.clone());
    service.toast("Ejecutable detectado".into());
}

/// Borra una ruta concreta del juego: ejecutable, carpeta o prefijo.
pub fn clear_game_field(app: AppHandle, id: String, field: String) {
    let service = app.state::<Service>();
    let message = match field.as_str() {
        "executable" => "Ejecutable limpiado",
        "install_dir" => "Carpeta de instalación limpiada",
        "prefix" => "Prefijo limpiado",
        _ => return,
    };
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&id) {
            match field.as_str() {
                "executable" => {
                    stored.clear_executable();
                    if stored.is_native_linux() {
                        stored.tier = Tier::Unknown;
                    }
                }
                "install_dir" => stored.clear_install_dir(),
                "prefix" => stored.clear_prefix(),
                _ => {}
            }
        }
        lib.save();
    }
    service.emit_library();
    service.queue_cloud_sync();
    service.toast(message.into());
}

fn build_manual_game(
    existing: &[Game],
    title: &str,
    executable: &str,
    install_dir: Option<&str>,
    platform: Option<&str>,
) -> Result<Game, String> {
    let exe = prefix::expand(executable.trim());
    if !exe.is_file() {
        return Err("Ese archivo no existe".into());
    }
    let dir = match install_dir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let expanded = prefix::expand(raw);
            if !expanded.is_dir() {
                return Err("La carpeta de instalación no existe".into());
            }
            expanded
        }
        None => exe.parent().unwrap_or(&exe).to_path_buf(),
    };
    if existing.iter().any(|g| g.executable.as_ref() == Some(&exe)) {
        return Err("Ese ejecutable ya está en la biblioteca".into());
    }
    let clean_title = title.trim();
    let final_title = if clean_title.is_empty() {
        exe.file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Juego")
            .to_string()
    } else {
        clean_title.to_string()
    };
    let slug = scan::normalize(&exe.to_string_lossy());
    let base = if slug.is_empty() {
        format!("manual:{}", unix_now())
    } else {
        format!("manual:{slug}")
    };
    let mut id = base.clone();
    let mut suffix = 2usize;
    while existing.iter().any(|g| g.id == id) {
        id = format!("{base}-{suffix}");
        suffix += 1;
    }

    let mut game = Game::new(id, final_title, Source::Manual, dir);
    game.custom_title = !clean_title.is_empty();
    game.executable = Some(exe.clone());
    game.manual_exe = true;
    match platform {
        Some("windows") => {
            game.platform = Platform::Windows;
            game.platform_locked = true;
        }
        Some("linux") => {
            game.platform = Platform::Linux;
            game.platform_locked = true;
        }
        _ => {
            game.platform = scan::detect_platform(Some(&exe));
            game.platform_locked = false;
        }
    }
    Ok(game)
}

pub fn add_manual_game(
    app: AppHandle,
    title: String,
    executable: String,
    install_dir: Option<String>,
    platform: Option<String>,
) -> Result<Game, String> {
    let service = app.state::<Service>();
    let game = {
        let mut lib = service.library.lock().unwrap();
        let game = build_manual_game(
            &lib.games,
            &title,
            &executable,
            install_dir.as_deref(),
            platform.as_deref(),
        )?;
        lib.games.push(game.clone());
        lib.games.sort_by_key(|g| g.title.to_lowercase());
        lib.save();
        game
    };
    service.emit_library();
    service.queue_cloud_sync();
    service.log(format!("Juego añadido manualmente: {}", game.title));
    compute_size(app.clone(), game.id.clone());
    start_asset_warmup(app.clone(), Some(game.id.clone()));
    if cfg!(target_os = "linux") && service.cfg().protondb_enabled && game.needs_wine() {
        let app2 = app.clone();
        let game_for_tier = game.clone();
        std::thread::spawn(move || {
            let service = app2.state::<Service>();
            let mut cache = service.protondb_cache.lock().unwrap().clone();
            sync_game_tier(&app2, &game_for_tier, &mut cache);
            let service = app2.state::<Service>();
            *service.protondb_cache.lock().unwrap() = cache;
            api::protondb::save_cache(&service.protondb_cache.lock().unwrap());
        });
    }
    Ok(game)
}

/// Abre una carpeta en el gestor de archivos del sistema.
pub fn open_path(path: String) {
    let target = prefix::expand(&path);
    #[cfg(target_os = "linux")]
    let command = "xdg-open";
    #[cfg(target_os = "windows")]
    let command = "explorer";
    #[cfg(target_os = "macos")]
    let command = "open";
    let _ = std::process::Command::new(command).arg(target).spawn();
}

pub fn create_shortcut(app: AppHandle, id: String) {
    let service = app.state::<Service>();
    let Some(game) = service.games().into_iter().find(|game| game.id == id) else {
        return;
    };
    match crate::shortcut::create(&game) {
        Ok(path) => service.toast(format!("Atajo creado en {}", path.display())),
        Err(error) => service.toast(error),
    }
}

/// Capa de compatibilidad elegida a mano; vacío vuelve a la automática.
pub fn set_proton(app: AppHandle, id: String, label: String) {
    let service = app.state::<Service>();
    let proton = if label.trim().is_empty() {
        None
    } else {
        Some(label)
    };
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&id) {
            stored.proton = proton;
        }
        lib.save();
    }
    service.emit_library();
    service.queue_cloud_sync();
    service.toast("Capa de compatibilidad actualizada".into());
}

/// Plataforma elegida a mano; vacío vuelve a la detectada por el ejecutable.
pub fn set_platform(app: AppHandle, id: String, platform: Option<String>) {
    let service = app.state::<Service>();
    {
        let mut lib = service.library.lock().unwrap();
        if let Some(stored) = lib.get_mut(&id) {
            match platform.as_deref() {
                Some("windows") => {
                    stored.platform = Platform::Windows;
                    stored.platform_locked = true;
                }
                Some("linux") => {
                    stored.platform = Platform::Linux;
                    stored.platform_locked = true;
                }
                _ => {
                    stored.platform_locked = false;
                    stored.platform = scan::detect_platform(stored.executable.as_ref());
                }
            }
            if stored.is_native_linux() {
                stored.tier = Tier::Unknown;
            }
        }
        lib.save();
    }
    service.emit_library();
    service.queue_cloud_sync();
    start_missing_tiers(app.clone());
}

pub fn compute_size(app: AppHandle, id: String) {
    let app2 = app.clone();
    std::thread::spawn(move || {
        let service = app2.state::<Service>();
        let target = service
            .games()
            .into_iter()
            .find(|g| g.id == id)
            .map(|g| (g.install_dir.clone(), g.executable.clone(), g.source));
        let Some((path, executable, source)) = target else { return; };
        let size = if source == Source::Emulation {
            executable
                .as_ref()
                .and_then(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len())
                .unwrap_or(0)
        } else {
            scan::dir_size(&path)
        };
        let service = app2.state::<Service>();
        {
            let mut lib = service.library.lock().unwrap();
            if let Some(g) = lib.get_mut(&id) {
                g.size_bytes = Some(size);
            }
            lib.save();
        }
        service.emit_library();
    });
}

pub fn create_prefix(app: AppHandle, id: String, proton_label: String) {
    let app2 = app.clone();
    std::thread::spawn(move || {
        let service = app2.state::<Service>();
        let game = service.games().into_iter().find(|g| g.id == id);
        let Some(mut game) = game else { return; };
        let (label, prefix_root) = {
            let cfg = service.cfg.lock().unwrap();
            let label = if proton_label.trim().is_empty() {
                cfg.default_proton.clone()
            } else {
                proton_label.clone()
            };
            (label, cfg.prefix_root.clone())
        };
        if !label.trim().is_empty() {
            if let Some(p) = prefix::best_proton(&service.protons, &label) {
                game.proton = Some(p);
            } else {
                game.proton = Some(label);
            }
        }
        if let Some((prefix, proton)) =
            prefix::detect_for_with_root(&game, prefix_root.as_deref())
        {
            let service = app2.state::<Service>();
            {
                let mut lib = service.library.lock().unwrap();
                if let Some(stored) = lib.get_mut(&id) {
                    stored.prefix = Some(prefix);
                    if let Some(label) = proton {
                        stored.proton = Some(
                            prefix::best_proton(&service.protons, &label).unwrap_or(label),
                        );
                    }
                }
                lib.save();
            }
            service.emit_library();
            service.toast("Ya existe un prefijo para este juego".into());
            return;
        }
        match prefix::ensure(&mut game, &service.protons, prefix_root.as_deref()) {
            Ok(p) => {
                let service = app2.state::<Service>();
                {
                    let mut lib = service.library.lock().unwrap();
                    if let Some(stored) = lib.get_mut(&id) {
                        stored.prefix = Some(p);
                        stored.proton = game.proton.clone();
                    }
                    lib.save();
                }
                service.emit_library();
                service.log(format!("Prefijo creado para {}", game.title));
                service.toast("Prefijo creado".into());
            }
            Err(e) => {
                app2.state::<Service>().toast(format!("Error: {e}"));
            }
        }
    });
}

pub fn detect_prefix(app: AppHandle, id: String) {
    let app2 = app.clone();
    std::thread::spawn(move || {
        let service = app2.state::<Service>();
        let prefix_root = service.cfg.lock().unwrap().prefix_root.clone();
        let game = service.games().into_iter().find(|g| g.id == id);
        let Some(game) = game else { return; };
        if let Some((prefix, proton)) =
            prefix::detect_for_with_root(&game, prefix_root.as_deref())
        {
            let service = app2.state::<Service>();
            {
                let mut lib = service.library.lock().unwrap();
                if let Some(stored) = lib.get_mut(&id) {
                    stored.prefix = Some(prefix);
                    if let Some(label) = proton {
                        if let Some(p) = prefix::best_proton(&service.protons, &label) {
                            stored.proton = Some(p);
                        } else {
                            stored.proton = Some(label);
                        }
                    }
                }
                lib.save();
            }
            service.emit_library();
            service.log("Prefijo detectado".into());
        } else if game.may_use_prefix() {
            app2.state::<Service>().toast("No se encontró prefijo".into());
        } else {
            app2.state::<Service>().toast("Juego nativo: no necesita prefijo".into());
        }
    });
}

fn notify_gamepad_event(app: &AppHandle, event: GamepadEvent) {
    let service = app.state::<Service>();
    let (enabled, lang) = {
        let cfg = service.cfg.lock().unwrap();
        (cfg.gamepad_enabled, cfg.lang)
    };
    if !enabled || service.running.lock().unwrap().is_none() {
        return;
    }
    let spanish = lang == crate::config::Lang::Es;
    let (title, message) = match event {
        GamepadEvent::Connected { name } => (
            if spanish { "Mando conectado" } else { "Controller connected" }.to_string(),
            name,
        ),
        GamepadEvent::Disconnected { name } => (
            if spanish { "Mando desconectado" } else { "Controller disconnected" }.to_string(),
            name,
        ),
        GamepadEvent::LowBattery {
            name,
            percent,
            threshold,
        } => {
            let title = if threshold <= 5 {
                if spanish { "Batería crítica" } else { "Battery critical" }
            } else if spanish {
                "Batería baja"
            } else {
                "Low battery"
            };
            (title.to_string(), format!("{name} · {percent}%"))
        }
    };
    service.notify_overlay(&title, &message, None);
}

pub fn start_gamepad(app: AppHandle) {
    std::thread::spawn(move || {
        let Some(mut pad) = Gamepad::new() else { return; };
        let mut last_info: Option<GamepadInfo> = None;
        let mut last_info_at = Instant::now();
        loop {
            let (enabled, layout, custom) = {
                let service = app.state::<Service>();
                let cfg = service.cfg.lock().unwrap();
                (
                    cfg.gamepad_enabled,
                    cfg.gamepad_layout,
                    cfg.gamepad_bindings.clone(),
                )
            };
            let family = pad.family(layout);
            let bindings = effective_bindings(&custom, family);
            pad.set_bindings(&bindings);
            let (navs, events) = pad.poll();
            let (info, battery_event) = pad.info(family, bindings);
            for event in events.into_iter().chain(battery_event) {
                notify_gamepad_event(&app, event);
            }
            if last_info.as_ref() != Some(&info) || last_info_at.elapsed() >= Duration::from_secs(1) {
                last_info = Some(info.clone());
                last_info_at = Instant::now();
                let _ = app.emit("gamepad-info", info);
            }
            if enabled {
                for nav in navs {
                    if nav == Nav::Home {
                        let focused = app
                            .get_webview_window("main")
                            .and_then(|window| window.is_focused().ok())
                            .unwrap_or(false);
                        if !focused {
                            show_main_window(&app);
                        }
                    }
                    let _ = app.emit("gamepad", nav);
                }
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        build_manual_game, exit_should_stop_game, find_game_executable,
        foreground_matches_game, RunningGame,
    };
    use crate::model::{Game, Platform, Source};

    #[test]
    fn foco_y_cierre_distinguen_juegos_directos_y_externos() {
        assert!(foreground_matches_game(Some(10), &[20, 30], 10));
        assert!(foreground_matches_game(None, &[20, 30], 30));
        assert!(!foreground_matches_game(Some(10), &[20, 30], 40));
        let direct = RunningGame {
            id: "steam:1".into(),
            title: "Juego".into(),
            launching: false,
            creating_prefix: false,
            started_at: 0,
            pid: Some(10),
            external: false,
            overlay_socket: None,
            overlay_hud: None,
        };
        assert!(exit_should_stop_game(&direct));
        let mut external = direct;
        external.external = true;
        assert!(!exit_should_stop_game(&external));
        external.external = false;
        external.pid = None;
        assert!(!exit_should_stop_game(&external));
    }

    #[test]
    fn manual_game_uses_defaults_and_blocks_duplicates() {
        let dir = std::env::temp_dir().join(format!("auera_manual_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("MiJuego.exe");
        std::fs::write(&exe, b"exe").unwrap();

        let game = build_manual_game(&[], "", &exe.to_string_lossy(), None, None).unwrap();
        assert_eq!(game.title, "MiJuego");
        assert_eq!(game.source, Source::Manual);
        assert_eq!(game.install_dir, dir);
        assert_eq!(game.executable.as_ref(), Some(&exe));
        assert!(game.manual_exe);
        assert_eq!(game.platform, Platform::Windows);
        assert!(!game.platform_locked);
        assert!(game.id.starts_with("manual:"));

        let dup = build_manual_game(&[game], "Otro", &exe.to_string_lossy(), None, None);
        assert!(dup.is_err());

        let locked = build_manual_game(&[], "Custom", &exe.to_string_lossy(), None, Some("linux")).unwrap();
        assert_eq!(locked.title, "Custom");
        assert_eq!(locked.platform, Platform::Linux);
        assert!(locked.platform_locked);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn detecta_ejecutable_en_la_carpeta_de_instalacion() {
        let dir = std::env::temp_dir().join(format!(
            "auera_detect_exe_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Mi Juego");
        std::fs::write(&exe, b"\x7fELF\x02\x01\x01\x00").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let game = Game::new(
            "manual:prueba".into(),
            "Mi Juego".into(),
            Source::Manual,
            dir.clone(),
        );

        assert_eq!(find_game_executable(&game), Ok(exe));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_game_rejects_missing_executable() {
        let res = build_manual_game(&[], "Test", "/tmp/no_existe_auera_12345.exe", None, None);
        assert!(res.is_err());
    }
}
