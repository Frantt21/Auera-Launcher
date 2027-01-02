use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use crate::model::{Emulator, Game, Source};
use crate::prefix::{self, Proton};

/// Ajustes globales de lanzamiento (solo se usan en Linux para Wine, MangoHud
/// y GameMode; en otros sistemas quedan en sus valores por defecto).
pub struct LaunchOptions {
    pub wine_debug: String,
    pub wine_dll_overrides: String,
    pub mangohud: bool,
    pub mangohud_config: String,
    pub gamemode: bool,
    pub vulkan_overlay: bool,
    pub overlay_vulkan: bool,
    pub overlay_layer_dir: Option<PathBuf>,
    pub overlay_socket: Option<PathBuf>,
    pub overlay_stats: Option<PathBuf>,
    pub overlay_gl_library: Option<PathBuf>,
    pub dolphin_path: Option<PathBuf>,
    pub pcsx2_path: Option<PathBuf>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            wine_debug: "-all".into(),
            wine_dll_overrides: String::new(),
            mangohud: false,
            mangohud_config: String::new(),
            gamemode: false,
            vulkan_overlay: false,
            overlay_vulkan: true,
            overlay_layer_dir: None,
            overlay_socket: None,
            overlay_stats: None,
            overlay_gl_library: None,
            dolphin_path: None,
            pcsx2_path: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    Direct,
    EpicUri,
    SteamUri,
}

pub struct Plan {
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    gamemode: bool,
    mangohud: bool,
    kind: PlanKind,
}

impl Plan {
    pub fn kind(&self) -> PlanKind {
        self.kind
    }

    pub fn gamemode_active(&self) -> bool {
        gamemode_applies(self.gamemode, self.kind) && which("gamemoderun").is_some()
    }

    pub fn spawn(&self) -> Result<Child, String> {
        let (program, args) = self.command();
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.cwd);
        scrub_appimage_env(&mut command);
        if is_external(self.kind) {
            scrub_external_env(&mut command);
        }
        for (key, value) in &self.env {
            command.env(key, value);
        }
        crate::process::hide_console(&mut command);
        // Grupo propio para poder cerrar el juego (y sus hijos de Proton) de una vez.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command.spawn().map_err(|e| e.to_string())
    }

    /// MangoHud y GameMode se aplican envolviendo el comando si sus binarios
    /// están instalados; si no, se lanza el juego igualmente. Steam y Epic
    /// lanzan el juego desde su propio cliente, así que nunca se envuelven.
    fn command(&self) -> (PathBuf, Vec<String>) {
        let mut program = self.program.clone();
        let mut args = self.args.clone();
        if !is_external(self.kind) {
            let _ = wrap_command(&mut program, &mut args, self.gamemode, self.mangohud);
        }
        (program, args)
    }
}

fn is_external(kind: PlanKind) -> bool {
    matches!(kind, PlanKind::SteamUri | PlanKind::EpicUri)
}

const APPIMAGE_ENV_VARS: [&str; 4] = ["APPIMAGE", "APPDIR", "OWD", "ARGV0"];
const APPIMAGE_PATH_VARS: [&str; 9] = [
    "LD_LIBRARY_PATH",
    "PATH",
    "XDG_DATA_DIRS",
    "GTK_PATH",
    "QT_PLUGIN_PATH",
    "GI_TYPELIB_PATH",
    "GST_PLUGIN_SYSTEM_PATH",
    "GST_PLUGIN_SYSTEM_PATH_1_0",
    "PYTHONPATH",
];
const APPIMAGE_FILE_VARS: [&str; 4] = [
    "GTK_DATA_PREFIX",
    "GTK_EXE_PREFIX",
    "GTK_IM_MODULE_FILE",
    "VSSCRIPT_PATH",
];

fn appimage_list_clean(value: &OsStr, appdir: &Path) -> Option<OsString> {
    let kept: Vec<PathBuf> = std::env::split_paths(value)
        .filter(|entry| !entry.starts_with(appdir))
        .collect();
    if kept.is_empty() {
        return None;
    }
    std::env::join_paths(kept).ok()
}

fn appimage_file_clean(value: &OsStr, appdir: &Path) -> Option<OsString> {
    (!Path::new(value).starts_with(appdir)).then(|| value.to_os_string())
}

/// Al lanzar otro AppImage o un juego nativo desde Auera, no se debe heredar
/// el entorno que el runtime de AppImage añadió para el propio Auera: en
/// especial `LD_LIBRARY_PATH`, que apunta a las librerías montadas de Auera y
/// hace que Dolphin/PCSX2 carguen versiones incompatibles y terminen en SIGSEGV.
fn scrub_appimage_env(command: &mut Command) {
    let appdir = std::env::var_os("APPDIR").map(PathBuf::from);
    scrub_appimage_env_with(command, appdir.as_deref());
}

fn scrub_appimage_env_with(command: &mut Command, appdir: Option<&Path>) {
    let Some(appdir) = appdir else {
        return;
    };
    for key in APPIMAGE_ENV_VARS {
        command.env_remove(key);
    }
    for key in APPIMAGE_PATH_VARS {
        if let Some(value) = std::env::var_os(key) {
            match appimage_list_clean(&value, appdir) {
                Some(clean) => {
                    command.env(key, clean);
                }
                None => {
                    command.env_remove(key);
                }
            }
        }
    }
    for key in APPIMAGE_FILE_VARS {
        if let Some(value) = std::env::var_os(key) {
            if appimage_file_clean(&value, appdir).is_none() {
                command.env_remove(key);
            }
        }
    }
}

fn scrub_external_env(command: &mut Command) {
    for key in [
        "LD_PRELOAD",
        "VK_ADD_IMPLICIT_LAYER_PATH",
        "AUERA_OVERLAY",
        "AUERA_OVERLAY_SOCKET",
        "AUERA_OVERLAY_STATS",
        "AUERA_OVERLAY_LOG",
        "STEAM_COMPAT_DATA_PATH",
        "STEAM_COMPAT_CLIENT_INSTALL_PATH",
        "WINEPREFIX",
        "SteamAppId",
        "SteamGameId",
        "PROTON_USE_XALIA",
        "MANGOHUD",
        "MANGOHUD_CONFIG",
        "WINEDEBUG",
        "WINEDLLOVERRIDES",
    ] {
        command.env_remove(key);
    }
}

fn wrap_command(
    program: &mut PathBuf,
    args: &mut Vec<String>,
    gamemode: bool,
    mangohud: bool,
) -> bool {
    let mut gamemode_active = false;
    if gamemode && cfg!(unix) {
        if let Some(gamemoderun) = which("gamemoderun") {
            let mut wrapped = Vec::with_capacity(args.len() + 1);
            wrapped.push(program.to_string_lossy().to_string());
            wrapped.extend(args.iter().cloned());
            *program = gamemoderun;
            *args = wrapped;
            gamemode_active = true;
        }
    }
    if mangohud && cfg!(unix) {
        if let Some(mangohud) = which("mangohud") {
            let mut wrapped = Vec::with_capacity(args.len() + 1);
            wrapped.push(program.to_string_lossy().to_string());
            wrapped.extend(args.iter().cloned());
            *program = mangohud;
            *args = wrapped;
        }
    }
    gamemode_active
}

fn gamemode_applies(gamemode: bool, kind: PlanKind) -> bool {
    gamemode && cfg!(unix) && !is_external(kind)
}

/// Aplica MangoHud y GameMode a un comando lanzado fuera de `Plan` (Minecraft).
pub fn apply_to_command(
    program: &mut PathBuf,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
    options: &LaunchOptions,
) -> bool {
    mangohud_env(env, options);
    overlay_env(env, options);
    wrap_command(
        program,
        args,
        options.gamemode && cfg!(unix),
        options.mangohud && cfg!(unix),
    )
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = candidate.metadata() {
                    if meta.permissions().mode() & 0o111 == 0 {
                        continue;
                    }
                }
            }
            return Some(candidate);
        }
    }
    None
}

fn steam_launcher() -> Option<(PathBuf, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        if let Some(path) = which("steam") {
            return Some((path, Vec::new()));
        }
        for root in crate::scan::steam_roots() {
            for name in ["steam.sh", "steam"] {
                let path = root.join(name);
                if path.is_file() {
                    return Some((path, Vec::new()));
                }
            }
            if root.to_string_lossy().contains(".var/app/com.valvesoftware.Steam")
                && which("flatpak").is_some()
            {
                return Some((
                    PathBuf::from("flatpak"),
                    vec!["run".into(), "com.valvesoftware.Steam".into()],
                ));
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(path) = which("steam.exe") {
            return Some((path, Vec::new()));
        }
        for root in crate::scan::steam_roots() {
            let path = root.join("steam.exe");
            if path.is_file() {
                return Some((path, Vec::new()));
            }
        }
        None
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

fn mangohud_env(env: &mut Vec<(String, String)>, options: &LaunchOptions) {
    if options.mangohud {
        env.push(("MANGOHUD".into(), "1".into()));
        if !options.mangohud_config.trim().is_empty() {
            env.push(("MANGOHUD_CONFIG".into(), options.mangohud_config.clone()));
        }
    }
}

fn source_args(game: &Game) -> Vec<String> {
    match game.source {
        Source::Epic => vec!["-EpicPortal".into()],
        _ => Vec::new(),
    }
}

fn source_env(game: &Game) -> Vec<(String, String)> {
    match (game.source, game.app_id) {
        (Source::Steam, Some(app_id)) => {
            let id = app_id.to_string();
            vec![
                ("SteamAppId".into(), id.clone()),
                ("SteamGameId".into(), id),
            ]
        }
        _ => Vec::new(),
    }
}

fn epic_uri(app_name: &str) -> String {
    format!("com.epicgames.launcher://apps/{app_name}?action=launch&silent=true")
}

fn overlay_env(env: &mut Vec<(String, String)>, options: &LaunchOptions) {
    if !cfg!(target_os = "linux") || !options.vulkan_overlay {
        return;
    }
    let (Some(dir), Some(socket)) = (&options.overlay_layer_dir, &options.overlay_socket) else {
        return;
    };
    env.push(("AUERA_OVERLAY".into(), "1".into()));
    env.push((
        "AUERA_OVERLAY_SOCKET".into(),
        socket.to_string_lossy().to_string(),
    ));
    env.push((
        "AUERA_OVERLAY_LOG".into(),
        dir.join("auera-overlay.log").to_string_lossy().to_string(),
    ));
    if let Some(stats) = &options.overlay_stats {
        env.push((
            "AUERA_OVERLAY_STATS".into(),
            stats.to_string_lossy().to_string(),
        ));
    }
    if let Some(library) = &options.overlay_gl_library {
        if !library.to_string_lossy().contains(' ') {
            let mut libraries = vec![library.to_string_lossy().to_string()];
            if let Some(existing) = std::env::var_os("LD_PRELOAD") {
                for entry in existing.to_string_lossy().split_whitespace() {
                    if !libraries.iter().any(|value| value == entry) {
                        libraries.push(entry.to_string());
                    }
                }
            }
            env.push(("LD_PRELOAD".into(), libraries.join(" ")));
        }
    }
    if options.overlay_vulkan {
        let mut paths = vec![dir.clone()];
        if let Some(existing) = std::env::var_os("VK_ADD_IMPLICIT_LAYER_PATH") {
            for path in std::env::split_paths(&existing) {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            env.push((
                "VK_ADD_IMPLICIT_LAYER_PATH".into(),
                joined.to_string_lossy().to_string(),
            ));
        }
    }
}

fn steam_plan(game: &Game, _options: &LaunchOptions) -> Option<Plan> {
    if game.manual_exe || game.source != Source::Steam {
        return None;
    }
    let app_id = game.app_id.or_else(|| {
        game.id
            .strip_prefix("steam:")
            .and_then(|id| id.parse::<u32>().ok())
    })?;
    let (program, mut args) = steam_launcher()?;
    if !crate::steam_config::steam_running() {
        args.push("-silent".into());
    }
    args.push("-applaunch".into());
    args.push(app_id.to_string());
    let cwd = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    Some(Plan {
        program,
        args,
        cwd,
        env: Vec::new(),
        gamemode: false,
        mangohud: false,
        kind: PlanKind::SteamUri,
    })
}

fn epic_uri_plan(game: &Game, options: &LaunchOptions) -> Option<Plan> {
    if game.manual_exe || !cfg!(unix) || game.source != Source::Epic {
        return None;
    }
    let app_name = crate::scan::epic::egl_app_name(game)?;
    let launcher = crate::scan::epic::launcher()?;
    let mut env = vec![("PROTON_USE_XALIA".into(), "0".into())];
    // Epic pasa sus argumentos al juego sin interpretar `%command%`; envolver
    // el lanzador con MangoHud/GameMode no llega al juego. MangoHud sí puede
    // heredarse por entorno si Auera inicia EGL (no si ya estaba abierto).
    mangohud_env(&mut env, options);
    overlay_env(&mut env, options);
    Some(Plan {
        program: launcher,
        args: vec![epic_uri(&app_name)],
        cwd: game.install_dir.clone(),
        env,
        gamemode: false,
        mangohud: false,
        kind: PlanKind::EpicUri,
    })
}

/// Steam lanza el juego desde su propio cliente, así que envolver el lanzador
/// con MangoHud/GameMode no llega al juego. Si hay ejecutable (y, en juegos de
/// Windows, prefijo y Proton) se prefiere el lanzamiento directo. Epic siempre
/// conserva la URI de EGL para no perder autenticación y servicios del juego.
fn prefer_direct(game: &Game, protons: &[Proton], options: &LaunchOptions) -> bool {
    if !cfg!(unix)
        || !(options.mangohud || options.gamemode)
        || game.source != Source::Steam
        || game.manual_exe
    {
        return false;
    }
    if !game
        .executable
        .as_ref()
        .map(|path| path.is_file())
        .unwrap_or(false)
    {
        return false;
    }
    if !game.needs_wine() {
        return true;
    }
    let Some(prefix) = game.prefix.as_ref() else {
        return false;
    };
    if !prefix::expand(&prefix.to_string_lossy()).is_dir() {
        return false;
    }
    match game.proton.as_ref() {
        Some(name) => protons.iter().any(|proton| &proton.name == name),
        None => !protons.is_empty(),
    }
}

/// Construye el comando de arranque, usando Proton para juegos de Windows en Linux.
pub fn plan(game: &Game, protons: &[Proton], options: &LaunchOptions) -> Result<Plan, String> {
    if game.source == Source::Emulation {
        return emulation_plan(game, options);
    }
    let prefer_direct = prefer_direct(game, protons, options);

    if !prefer_direct {
        if let Some(plan) = steam_plan(game, options) {
            return Ok(plan);
        }
        if let Some(plan) = epic_uri_plan(game, options) {
            return Ok(plan);
        }
    }

    let executable = game
        .executable
        .clone()
        .ok_or("El juego no tiene ejecutable")?;
    let cwd = executable
        .parent()
        .unwrap_or(&game.install_dir)
        .to_path_buf();

    if cfg!(windows) || !game.needs_wine() {
        return native(game, executable, cwd, options);
    }

    let proton = match game.proton.as_ref() {
        Some(name) => protons
            .iter()
            .find(|p| &p.name == name)
            .ok_or_else(|| format!("El Proton configurado no está instalado: {name}"))?,
        None => protons.first().ok_or("No se encontró Proton instalado")?,
    };

    // Se usa el prefijo configurado tal cual: nunca se sustituye por otro en silencio.
    let prefix = match game.prefix.as_deref() {
        Some(path) => {
            let path = prefix::expand(&path.to_string_lossy());
            if !path.is_dir() {
                return Err(format!("El prefijo no existe: {}", path.display()));
            }
            path
        }
        None => return Err("El juego no tiene prefijo; créalo en la ficha".into()),
    };
    let compat = prefix::compat_dir(&prefix);
    let steam_root = proton.steam_root().unwrap_or_default();

    let mut env = vec![
        (
            "STEAM_COMPAT_CLIENT_INSTALL_PATH".into(),
            steam_root.to_string_lossy().to_string(),
        ),
        (
            "STEAM_COMPAT_DATA_PATH".into(),
            compat.to_string_lossy().to_string(),
        ),
        ("WINEPREFIX".into(), prefix.to_string_lossy().to_string()),
        ("PROTON_USE_XALIA".into(), "0".into()),
    ];
    if !options.wine_debug.trim().is_empty() {
        env.push(("WINEDEBUG".into(), options.wine_debug.clone()));
    }
    let mut overrides = options.wine_dll_overrides.trim().to_string();
    if rdr2_needs_builtin_vulkan(&executable) && !has_dll_override(&overrides, "vulkan-1") {
        if !overrides.is_empty() {
            overrides.push(';');
        }
        overrides.push_str("vulkan-1=n,b");
    }
    if !overrides.is_empty() {
        env.push(("WINEDLLOVERRIDES".into(), overrides));
    }
    env.extend(source_env(game));
    mangohud_env(&mut env, options);
    overlay_env(&mut env, options);
    let mut args = vec!["run".into(), executable.to_string_lossy().to_string()];
    args.extend(source_args(game));

    Ok(Plan {
        program: proton.script(),
        args,
        cwd,
        env,
        gamemode: options.gamemode && cfg!(unix),
        mangohud: options.mangohud && cfg!(unix),
        kind: PlanKind::Direct,
    })
}

fn emulation_plan(game: &Game, options: &LaunchOptions) -> Result<Plan, String> {
    let emulator = game
        .emulator
        .ok_or("El juego no tiene un emulador asociado")?;
    let executable = match emulator {
        Emulator::Dolphin => options.dolphin_path.clone(),
        Emulator::Pcsx2 => options.pcsx2_path.clone(),
    }
    .ok_or_else(|| format!("No se encontró {} instalado", emulator.label()))?;
    if !executable.is_file() {
        return Err(format!(
            "No se encontró {} en {}",
            emulator.label(),
            executable.display()
        ));
    }
    let rom = game
        .executable
        .as_ref()
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned());
    let args = match (emulator, rom) {
        (Emulator::Dolphin, Some(rom)) => vec!["-e".into(), rom],
        (Emulator::Pcsx2, Some(rom)) => vec![rom],
        _ => Vec::new(),
    };
    let cwd = executable
        .parent()
        .filter(|path| path.is_dir())
        .map(Path::to_path_buf)
        .or_else(|| {
            game.install_dir
                .is_dir()
                .then(|| game.install_dir.clone())
        })
        .unwrap_or_else(|| PathBuf::from("."));
    let mut env = Vec::new();
    mangohud_env(&mut env, options);
    overlay_env(&mut env, options);
    Ok(Plan {
        program: executable,
        args,
        cwd,
        env,
        gamemode: options.gamemode && cfg!(unix),
        mangohud: options.mangohud && cfg!(unix),
        kind: PlanKind::Direct,
    })
}

fn has_dll_override(overrides: &str, dll: &str) -> bool {
    overrides.split(';').any(|entry| {
        entry
            .split('=')
            .next()
            .map(|name| name.trim().eq_ignore_ascii_case(dll))
            .unwrap_or(false)
    })
}

fn rdr2_needs_builtin_vulkan(executable: &Path) -> bool {
    let Some(name) = executable.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !name.eq_ignore_ascii_case("rdr2.exe") && !name.eq_ignore_ascii_case("launcher.exe") {
        return false;
    }
    executable
        .parent()
        .map(|dir| dir.join("RDR2.exe").is_file())
        .unwrap_or(false)
}

fn native(
    game: &Game,
    executable: PathBuf,
    cwd: PathBuf,
    options: &LaunchOptions,
) -> Result<Plan, String> {
    if !executable.exists() {
        return Err(format!("No existe {}", executable.display()));
    }
    let mut args = source_args(game);
    let program = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if executable.extension().and_then(|e| e.to_str()) == Some("sh") {
                let meta = std::fs::metadata(&executable).map_err(|e| e.to_string())?;
                if meta.permissions().mode() & 0o111 == 0 {
                    args.insert(0, executable.to_string_lossy().to_string());
                    PathBuf::from("/bin/sh")
                } else {
                    executable
                }
            } else {
                executable
            }
        }
        #[cfg(not(unix))]
        {
            executable
        }
    };
    let mut env = source_env(game);
    mangohud_env(&mut env, options);
    overlay_env(&mut env, options);
    Ok(Plan {
        program,
        args,
        cwd,
        env,
        gamemode: options.gamemode && cfg!(unix),
        mangohud: options.mangohud && cfg!(unix),
        kind: PlanKind::Direct,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Platform, Source};

    fn juego(prefix: Option<&str>) -> Game {
        let mut game = Game::new(
            "test".into(),
            "Test".into(),
            Source::Manual,
            PathBuf::from("/tmp"),
        );
        game.platform = Platform::Windows;
        game.executable = Some(PathBuf::from("/tmp/juego.exe"));
        game.prefix = prefix.map(PathBuf::from);
        game
    }

    #[test]
    fn el_prefijo_configurado_no_se_sustituye() {
        let protons = vec![Proton {
            name: "Proton".into(),
            dir: PathBuf::from("/tmp"),
        }];
        let options = LaunchOptions::default();
        let err = plan(&juego(Some("/tmp/prefijo-que-no-existe")), &protons, &options)
            .err()
            .unwrap_or_default();
        assert!(err.contains("no existe"), "{err}");

        let err = plan(&juego(None), &protons, &options).err().unwrap_or_default();
        assert!(err.contains("no tiene prefijo"), "{err}");

        let home = dirs::home_dir().expect("home").join("no-existe-aqui");
        let err = plan(&juego(Some("~/no-existe-aqui")), &protons, &options)
            .err()
            .unwrap_or_default();
        assert!(err.contains(&home.display().to_string()), "{err}");
    }

    #[test]
    fn steam_expone_el_app_id_al_juego() {
        let mut game = Game::new(
            "steam:252950".into(),
            "Test".into(),
            Source::Steam,
            PathBuf::from("/tmp"),
        );
        game.app_id = Some(252950);
        game.platform = Platform::Linux;
        game.executable = Some(PathBuf::from("/bin/true"));

        let env = source_env(&game);
        assert!(env.contains(&("SteamAppId".into(), "252950".into())));
        assert!(env.contains(&("SteamGameId".into(), "252950".into())));
    }

    #[test]
    fn epic_usa_epic_portal_como_respaldo() {
        let game = Game::new(
            "epic:Sugar".into(),
            "Test".into(),
            Source::Epic,
            PathBuf::from("/tmp"),
        );
        assert_eq!(source_args(&game), vec!["-EpicPortal"]);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn overlay_exporta_ruta_y_socket() {
        let mut env = Vec::new();
        let options = LaunchOptions {
            vulkan_overlay: true,
            overlay_layer_dir: Some(PathBuf::from("/tmp/auera-layer")),
            overlay_socket: Some(PathBuf::from("/tmp/auera.sock")),
            overlay_stats: Some(PathBuf::from("/tmp/auera-stats")),
            overlay_gl_library: Some(PathBuf::from("/tmp/auera-layer/libauera_overlay_gl.so")),
            ..Default::default()
        };
        overlay_env(&mut env, &options);
        assert!(env.contains(&("AUERA_OVERLAY".into(), "1".into())));
        assert!(env.contains(&(
            "AUERA_OVERLAY_SOCKET".into(),
            "/tmp/auera.sock".into()
        )));
        assert!(env.contains(&(
            "AUERA_OVERLAY_STATS".into(),
            "/tmp/auera-stats".into()
        )));
        let path = env
            .iter()
            .find(|(key, _)| key == "VK_ADD_IMPLICIT_LAYER_PATH")
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        assert!(path.split(':').any(|part| part == "/tmp/auera-layer"));
        let preload = env
            .iter()
            .find(|(key, _)| key == "LD_PRELOAD")
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        assert!(preload.contains("/tmp/auera-layer/libauera_overlay_gl.so"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn overlay_solo_gl_no_carga_la_capa_vulkan() {
        let mut env = Vec::new();
        let options = LaunchOptions {
            vulkan_overlay: true,
            overlay_vulkan: false,
            overlay_layer_dir: Some(PathBuf::from("/tmp/auera-layer")),
            overlay_socket: Some(PathBuf::from("/tmp/auera.sock")),
            overlay_gl_library: Some(PathBuf::from("/tmp/auera-layer/libauera_overlay_gl.so")),
            ..Default::default()
        };
        overlay_env(&mut env, &options);
        assert!(!env.iter().any(|(key, _)| key == "VK_ADD_IMPLICIT_LAYER_PATH"));
        let preload = env
            .iter()
            .find(|(key, _)| key == "LD_PRELOAD")
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        assert!(preload.contains("/tmp/auera-layer/libauera_overlay_gl.so"));
    }

    #[test]
    fn epic_uri_usa_action_launch() {
        assert_eq!(
            epic_uri("Sugar"),
            "com.epicgames.launcher://apps/Sugar?action=launch&silent=true"
        );
    }

    #[test]
    #[cfg(unix)]
    fn steam_prefiere_directo_y_epic_conserva_la_uri_de_servicios() {
        let mut steam = Game::new(
            "steam:252950".into(),
            "Rocket League".into(),
            Source::Steam,
            PathBuf::from("/tmp"),
        );
        steam.app_id = Some(252950);
        steam.platform = Platform::Linux;
        steam.executable = Some(PathBuf::from("/bin/true"));
        let options = LaunchOptions {
            mangohud: true,
            gamemode: true,
            ..Default::default()
        };
        let steam_plan = plan(&steam, &[], &options).expect("plan de Steam");
        assert_eq!(steam_plan.kind(), PlanKind::Direct);
        assert!(steam_plan
            .env
            .contains(&("SteamAppId".into(), "252950".into())));

        let mut epic = Game::new(
            "epic:Sugar".into(),
            "Sugar".into(),
            Source::Epic,
            PathBuf::from("/tmp"),
        );
        epic.platform = Platform::Linux;
        epic.executable = Some(PathBuf::from("/bin/true"));
        assert!(!prefer_direct(&epic, &[], &options));
        if let Some(epic_plan) = epic_uri_plan(&epic, &options) {
            assert_eq!(epic_plan.kind(), PlanKind::EpicUri);
            assert!(epic_plan
                .env
                .contains(&("MANGOHUD".into(), "1".into())));
            assert!(!epic_plan.gamemode);
        }
    }

    #[test]
    #[cfg(unix)]
    fn steam_de_windows_usa_proton_directo_con_overlays() {
        let mut steam = Game::new(
            "steam:1091500".into(),
            "Cyberpunk 2077".into(),
            Source::Steam,
            PathBuf::from("/tmp"),
        );
        steam.app_id = Some(1091500);
        steam.platform = Platform::Windows;
        steam.executable = Some(PathBuf::from("/bin/true"));
        steam.prefix = Some(PathBuf::from("/tmp"));
        steam.proton = Some("Proton".into());
        let protons = vec![Proton {
            name: "Proton".into(),
            dir: PathBuf::from("/tmp"),
        }];
        let options = LaunchOptions {
            gamemode: true,
            mangohud: true,
            ..Default::default()
        };
        let plan = plan(&steam, &protons, &options).expect("plan directo con Proton");
        assert_eq!(plan.kind(), PlanKind::Direct);
        assert_eq!(plan.program, PathBuf::from("/tmp/proton"));
        assert_eq!(plan.args.first().map(String::as_str), Some("run"));
        assert!(plan.gamemode && plan.mangohud);
        assert!(plan
            .env
            .contains(&("STEAM_COMPAT_DATA_PATH".into(), "/tmp".into())));
    }

    #[test]
    #[cfg(unix)]
    fn rdr2_fuerza_vulkan_nativo_con_respaldo_builtin() {
        let dir = std::env::temp_dir().join(format!("auera-rdr2-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("RDR2.exe"), b"").unwrap();
        let prefix = dir.to_string_lossy().to_string();
        let mut game = juego(Some(&prefix));
        game.executable = Some(dir.join("Launcher.exe"));
        game.proton = Some("Proton".into());
        let protons = vec![Proton {
            name: "Proton".into(),
            dir: PathBuf::from("/tmp"),
        }];
        fn override_of(
            game: &Game,
            protons: &[Proton],
            options: &LaunchOptions,
        ) -> Option<String> {
            plan(game, protons, options)
                .expect("plan")
                .env
                .into_iter()
                .find(|(key, _)| key == "WINEDLLOVERRIDES")
                .map(|(_, value)| value)
        }

        assert_eq!(
            override_of(&game, &protons, &LaunchOptions::default()).as_deref(),
            Some("vulkan-1=n,b")
        );

        let custom = LaunchOptions {
            wine_dll_overrides: "d3d11=n,b;vulkan-1=b".into(),
            ..Default::default()
        };
        assert_eq!(
            override_of(&game, &protons, &custom).as_deref(),
            Some("d3d11=n,b;vulkan-1=b")
        );

        let other = LaunchOptions {
            wine_dll_overrides: "d3d11=n,b".into(),
            ..Default::default()
        };
        assert_eq!(
            override_of(&game, &protons, &other).as_deref(),
            Some("d3d11=n,b;vulkan-1=n,b")
        );

        game.executable = Some(dir.join("other.exe"));
        assert_eq!(
            override_of(&game, &protons, &LaunchOptions::default()),
            None
        );

        game.executable = Some(dir.join("RDR2.exe"));
        assert_eq!(
            override_of(&game, &protons, &LaunchOptions::default()).as_deref(),
            Some("vulkan-1=n,b")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn emulacion_usa_configuracion_del_emulador_y_la_rom() {
        let emulator = std::env::current_exe().expect("ejecutable de pruebas");
        let rom = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let options = LaunchOptions {
            dolphin_path: Some(emulator.clone()),
            pcsx2_path: Some(emulator.clone()),
            mangohud: true,
            mangohud_config: "fps_limit=60".into(),
            gamemode: true,
            ..Default::default()
        };

        let mut dolphin = Game::new(
            "emulation:dolphin:1".into(),
            "GameCube".into(),
            Source::Emulation,
            rom.parent().unwrap().to_path_buf(),
        );
        dolphin.emulator = Some(Emulator::Dolphin);
        dolphin.executable = Some(rom.clone());
        let dolphin_plan = plan(&dolphin, &[], &options).expect("plan de Dolphin");
        assert_eq!(dolphin_plan.program, emulator);
        assert_eq!(
            dolphin_plan.args,
            vec!["-e".to_string(), rom.to_string_lossy().to_string()]
        );
        assert!(dolphin_plan
            .env
            .contains(&("MANGOHUD_CONFIG".into(), "fps_limit=60".into())));
        assert_eq!(dolphin_plan.gamemode, cfg!(unix));

        let mut pcsx2 = Game::new(
            "emulation:pcsx2:1".into(),
            "PS2".into(),
            Source::Emulation,
            rom.parent().unwrap().to_path_buf(),
        );
        pcsx2.emulator = Some(Emulator::Pcsx2);
        pcsx2.executable = Some(rom.clone());
        let plan = plan(&pcsx2, &[], &options).expect("plan de PCSX2");
        assert_eq!(plan.args, vec![rom.to_string_lossy().to_string()]);
    }

    #[test]
    fn gamemode_no_aplica_a_lanzadores_externos() {
        assert_eq!(gamemode_applies(true, PlanKind::Direct), cfg!(unix));
        assert!(!gamemode_applies(true, PlanKind::SteamUri));
        assert!(!gamemode_applies(true, PlanKind::EpicUri));
        assert!(!gamemode_applies(false, PlanKind::Direct));
    }

    #[test]
    fn lanzadores_externos_no_envuelven_mangohud_ni_gamemode() {
        for kind in [PlanKind::SteamUri, PlanKind::EpicUri] {
            let plan = Plan {
                program: PathBuf::from("/bin/true"),
                args: Vec::new(),
                cwd: PathBuf::from("/tmp"),
                env: Vec::new(),
                gamemode: true,
                mangohud: true,
                kind,
            };
            let (program, args) = plan.command();
            assert_eq!(program, PathBuf::from("/bin/true"));
            assert!(args.is_empty());
        }
    }

    #[test]
    fn entorno_appimage_limpia_rutas_del_montaje() {
        let appdir = Path::new("/tmp/.mount_AueraTest");
        let mixed = OsStr::new(
            "/tmp/.mount_AueraTest/usr/lib:/usr/lib:/tmp/.mount_AueraTest/lib:/usr/local/lib",
        );
        assert_eq!(
            appimage_list_clean(mixed, appdir),
            Some(OsString::from("/usr/lib:/usr/local/lib"))
        );
        let only_mount = OsStr::new("/tmp/.mount_AueraTest/usr/lib:/tmp/.mount_AueraTest/lib");
        assert_eq!(appimage_list_clean(only_mount, appdir), None);
        assert_eq!(
            appimage_file_clean(OsStr::new("/tmp/.mount_AueraTest//usr/share"), appdir),
            None
        );
        assert_eq!(
            appimage_file_clean(OsStr::new("/usr/share"), appdir),
            Some(OsString::from("/usr/share"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn lanzamiento_no_hereda_variables_del_runtime_appimage() {
        let mut command = Command::new("/bin/true");
        scrub_appimage_env_with(&mut command, Some(Path::new("/tmp/.mount_AueraTest")));
        let envs: Vec<_> = command.get_envs().collect();
        for key in APPIMAGE_ENV_VARS {
            assert!(
                envs.iter().any(|(name, value)| *name == key && value.is_none()),
                "no se limpió {key}"
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn lanzadores_externos_no_heredan_entorno_de_mangohud() {
        let mut command = Command::new("/bin/true");
        for (key, value) in [
            ("MANGOHUD", "1"),
            ("MANGOHUD_CONFIG", "fps"),
            ("LD_PRELOAD", "/tmp/overlay.so"),
            ("SteamAppId", "252950"),
        ] {
            command.env(key, value);
        }
        scrub_external_env(&mut command);
        let envs: Vec<_> = command.get_envs().collect();
        for key in ["MANGOHUD", "MANGOHUD_CONFIG", "LD_PRELOAD", "SteamAppId"] {
            assert!(
                envs.iter().any(|(name, value)| *name == key && value.is_none()),
                "no se limpió {key}"
            );
        }

        let mut direct = Command::new("/bin/true");
        direct.env("MANGOHUD", "1");
        direct.env("SteamAppId", "252950");
        let envs: Vec<_> = direct.get_envs().collect();
        assert!(envs.iter().any(|(name, value)| *name == "MANGOHUD" && *value == Some("1".as_ref())));
    }
}
