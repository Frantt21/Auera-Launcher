use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Claves inyectadas desde `.env` al compilar (ver `build.rs`).
pub fn steamgrid_key() -> &'static str {
    option_env!("STEAMGRIDDB_API_KEY").unwrap_or("")
}

pub fn rawg_key() -> &'static str {
    option_env!("RAWG_API_KEY").unwrap_or("")
}

pub fn supabase_url() -> &'static str {
    option_env!("SUPABASE_URL").unwrap_or("")
}

/// Clave pública (publishable/anon) para Auth y PostgREST. La clave secreta
/// nunca se usa en el cliente distribuido.
pub fn supabase_publishable_key() -> &'static str {
    option_env!("PUBLISHABLE_KEY")
        .or(option_env!("SUPABASE_PUBLISHABLE_KEY"))
        .or(option_env!("SUPABASE_ANON_KEY"))
        .unwrap_or("")
}

pub fn data_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("auera")
}

pub fn art_dir() -> PathBuf {
    data_dir().join("art")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Es,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamepadLayout {
    Auto,
    Playstation,
    Xbox,
    Nintendo,
    Generic,
}

impl Default for GamepadLayout {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchBehavior {
    Tray,
    Minimize,
    Nothing,
}

impl Default for LaunchBehavior {
    fn default() -> Self {
        Self::Tray
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowCorners {
    App,
    Square,
    Wm,
}

impl Default for WindowCorners {
    fn default() -> Self {
        Self::App
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupMode {
    Window,
    Tray,
}

impl Default for StartupMode {
    fn default() -> Self {
        Self::Window
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundOnGame {
    Pause,
    Nothing,
}

impl Default for BackgroundOnGame {
    fn default() -> Self {
        Self::Pause
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadBindings {
    pub confirm: String,
    pub back: String,
    pub menu: String,
    pub context: String,
    pub previous_section: String,
    pub next_section: String,
}

impl Default for GamepadBindings {
    fn default() -> Self {
        Self {
            confirm: String::new(),
            back: String::new(),
            menu: String::new(),
            context: String::new(),
            previous_section: String::new(),
            next_section: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub lang: Lang,
    pub steamgrid_key: String,
    pub steamgrid_enabled: bool,
    pub protondb_enabled: bool,
    pub gamepad_enabled: bool,
    pub gamepad_priority: bool,
    pub gamepad_layout: GamepadLayout,
    pub gamepad_bindings: GamepadBindings,
    pub nav_sounds: bool,
    pub scan_steam: bool,
    pub scan_epic: bool,
    pub scan_heroic: bool,
    pub scan_hydra: bool,
    pub scan_desktop: bool,
    pub minecraft_enabled: bool,
    #[serde(default)]
    pub minecraft_sync_updated_at: i64,
    pub dolphin_enabled: bool,
    pub dolphin_path: Option<PathBuf>,
    pub dolphin_games_path: Option<PathBuf>,
    pub pcsx2_enabled: bool,
    pub pcsx2_path: Option<PathBuf>,
    pub pcsx2_games_path: Option<PathBuf>,
    pub watched_folders: Vec<PathBuf>,
    pub window_size: [f32; 2],
    pub window_corners: WindowCorners,
    pub console_mode: bool,
    pub startup_mode: StartupMode,
    pub launch_behavior: LaunchBehavior,
    pub prefix_root: Option<PathBuf>,
    pub default_proton: String,
    pub wine_debug: String,
    pub wine_dll_overrides: String,
    pub mangohud: bool,
    pub mangohud_config: String,
    pub gamemode: bool,
    pub light_rays: bool,
    pub background_effect: String,
    pub background_on_game: BackgroundOnGame,
    pub background_colors: String,
    pub bg_clear_on_leave: bool,
    pub background_fps: u32,
    pub screenshots_enabled: bool,
    pub vulkan_overlay: bool,
    pub overlay_fps: bool,
    pub overlay_resources: bool,
    pub overlay_style: String,
    pub overlay_toast_style: String,
    pub overlay_toast_duration_ms: u32,
    pub overlay_layout: String,
    pub overlay_toast_position: String,
    pub overlay_hud_position: String,
}

pub const OVERLAY_TOAST_MIN_MS: u32 = 1_000;
pub const OVERLAY_TOAST_MAX_MS: u32 = 10_000;
pub const OVERLAY_TOAST_DEFAULT_MS: u32 = 3_500;

pub fn overlay_toast_duration_ms(cfg: &Config) -> u32 {
    cfg.overlay_toast_duration_ms
        .clamp(OVERLAY_TOAST_MIN_MS, OVERLAY_TOAST_MAX_MS)
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: Lang::Es,
            steamgrid_key: steamgrid_key().to_string(),
            steamgrid_enabled: true,
            protondb_enabled: true,
            gamepad_enabled: true,
            gamepad_priority: false,
            gamepad_layout: GamepadLayout::Auto,
            gamepad_bindings: GamepadBindings::default(),
            nav_sounds: true,
            scan_steam: true,
            scan_epic: true,
            scan_heroic: true,
            scan_hydra: true,
            scan_desktop: true,
            minecraft_enabled: false,
            minecraft_sync_updated_at: 0,
            dolphin_enabled: false,
            dolphin_path: None,
            dolphin_games_path: None,
            pcsx2_enabled: false,
            pcsx2_path: None,
            pcsx2_games_path: None,
            watched_folders: Vec::new(),
            window_size: [1280.0, 800.0],
            window_corners: WindowCorners::App,
            console_mode: false,
            startup_mode: StartupMode::Window,
            launch_behavior: LaunchBehavior::Tray,
            prefix_root: None,
            default_proton: String::new(),
            wine_debug: "-all".to_string(),
            wine_dll_overrides: String::new(),
            mangohud: false,
            mangohud_config: String::new(),
            gamemode: false,
            light_rays: true,
            background_effect: "light_rays".to_string(),
            background_on_game: BackgroundOnGame::Pause,
            background_colors: "neutral".to_string(),
            bg_clear_on_leave: false,
            background_fps: 30,
            screenshots_enabled: true,
            vulkan_overlay: false,
            overlay_fps: false,
            overlay_resources: false,
            overlay_style: "glass".to_string(),
            overlay_toast_style: "glass".to_string(),
            overlay_toast_duration_ms: OVERLAY_TOAST_DEFAULT_MS,
            overlay_layout: "default".to_string(),
            overlay_toast_position: "top_left".to_string(),
            overlay_hud_position: "top_left".to_string(),
        }
    }
}

impl Config {
    fn path() -> PathBuf {
        data_dir().join("config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), raw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minecraft_desactivado_por_defecto() {
        let cfg: Config = serde_json::from_str("{}").unwrap();
        assert!(!cfg.minecraft_enabled);
        assert_eq!(cfg.minecraft_sync_updated_at, 0);
        assert!(!cfg.dolphin_enabled);
        assert!(!cfg.pcsx2_enabled);
        assert!(cfg.dolphin_path.is_none());
        assert!(cfg.pcsx2_path.is_none());
        assert_eq!(cfg.launch_behavior, LaunchBehavior::Tray);
        assert_eq!(cfg.startup_mode, StartupMode::Window);
        assert_eq!(cfg.window_corners, WindowCorners::App);
        assert_eq!(cfg.background_on_game, BackgroundOnGame::Pause);
        assert_eq!(cfg.overlay_style, "glass");
        assert_eq!(cfg.overlay_toast_style, "glass");
        assert_eq!(cfg.overlay_toast_duration_ms, OVERLAY_TOAST_DEFAULT_MS);
        assert_eq!(cfg.overlay_layout, "default");
        assert_eq!(cfg.overlay_toast_position, "top_left");
        assert_eq!(cfg.overlay_hud_position, "top_left");
    }

    #[test]
    fn duracion_de_notificaciones_se_limita() {
        let mut cfg = Config::default();
        cfg.overlay_toast_duration_ms = 50;
        assert_eq!(overlay_toast_duration_ms(&cfg), OVERLAY_TOAST_MIN_MS);
        cfg.overlay_toast_duration_ms = 60_000;
        assert_eq!(overlay_toast_duration_ms(&cfg), OVERLAY_TOAST_MAX_MS);
        cfg.overlay_toast_duration_ms = 4_250;
        assert_eq!(overlay_toast_duration_ms(&cfg), 4_250);
    }

    #[test]
    fn comportamiento_de_lanzamiento_se_deserializa() {
        let cfg: Config = serde_json::from_str(r#"{"launch_behavior":"minimize"}"#).unwrap();
        assert_eq!(cfg.launch_behavior, LaunchBehavior::Minimize);
    }

    #[test]
    fn opciones_de_inicio_y_fondo_se_deserializan() {
        let cfg: Config = serde_json::from_str(
            r#"{"startup_mode":"tray","background_on_game":"nothing"}"#,
        )
        .unwrap();
        assert_eq!(cfg.startup_mode, StartupMode::Tray);
        assert_eq!(cfg.background_on_game, BackgroundOnGame::Nothing);
    }

    #[test]
    fn modos_de_bordes_de_ventana_se_deserializan() {
        for (raw, expected) in [
            ("app", WindowCorners::App),
            ("square", WindowCorners::Square),
            ("wm", WindowCorners::Wm),
        ] {
            let cfg: Config =
                serde_json::from_str(&format!(r#"{{"window_corners":"{raw}"}}"#)).unwrap();
            assert_eq!(cfg.window_corners, expected);
        }
    }
}
