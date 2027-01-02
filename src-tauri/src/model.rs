use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::i18n::{tr, Lang, Txt};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Windows => tr(lang, Txt::Windows),
            Self::Linux => tr(lang, Txt::Linux),
        }
    }

    pub fn from_executable(path: &PathBuf) -> Self {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("exe") {
                return Self::Windows;
            }
        }
        let mut magic = [0u8; 4];
        if let Ok(mut file) = std::fs::File::open(path) {
            use std::io::Read;
            if let Ok(read) = file.read(&mut magic) {
                if read >= 2 && &magic[..2] == b"MZ" {
                    return Self::Windows;
                }
                if (read >= 4 && &magic == b"\x7fELF")
                    || (read >= 2 && &magic[..2] == b"#!")
                {
                    return Self::Linux;
                }
            }
        }
        Self::Linux
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Steam,
    Epic,
    Heroic,
    Hydra,
    Desktop,
    Manual,
    Minecraft,
    Emulation,
    /// Origen virtual de la interfaz: agrupa Manual y Desktop.
    Folders,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::Heroic => "Heroic",
            Self::Hydra => "Hydra",
            Self::Desktop => "Desktop",
            Self::Manual => "Manual",
            Self::Minecraft => "Minecraft",
            Self::Emulation => "Emulación",
            Self::Folders => "Carpetas",
        }
    }

    pub const ALL: [Source; 9] = [
        Source::Steam,
        Source::Epic,
        Source::Heroic,
        Source::Hydra,
        Source::Desktop,
        Source::Manual,
        Source::Minecraft,
        Source::Emulation,
        Source::Folders,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emulator {
    Dolphin,
    Pcsx2,
}

impl Emulator {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dolphin => "Dolphin",
            Self::Pcsx2 => "PCSX2",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Dolphin => "dolphin",
            Self::Pcsx2 => "pcsx2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    #[default]
    Unknown,
    Borked,
    Bronze,
    Silver,
    Gold,
    Platinum,
}

impl Tier {
    pub fn parse(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "borked" => Self::Borked,
            "bronze" => Self::Bronze,
            "silver" => Self::Silver,
            "gold" => Self::Gold,
            "platinum" => Self::Platinum,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "—",
            Self::Borked => "Borked",
            Self::Bronze => "Bronze",
            Self::Silver => "Silver",
            Self::Gold => "Gold",
            Self::Platinum => "Platinum",
        }
    }
}

/// URL de origen de cada pieza de arte. Se guarda para reconstruir el arte
/// en otro equipo sin volver a buscar en las APIs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtUrls {
    #[serde(default)]
    pub hero: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
}

impl ArtUrls {
    pub fn is_empty(&self) -> bool {
        self.hero.is_none()
            && self.cover.is_none()
            && self.logo.is_none()
            && self.icon.is_none()
            && self.background.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Art {
    pub hero: Option<PathBuf>,
    pub cover: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    pub icon: Option<PathBuf>,
    #[serde(default)]
    pub background: Option<PathBuf>,
    /// URLs de origen del arte descargado; las imágenes elegidas a mano no
    /// tienen URL.
    #[serde(default)]
    pub urls: ArtUrls,
}

impl Art {
    pub fn is_empty(&self) -> bool {
        self.hero.is_none()
            && self.cover.is_none()
            && self.logo.is_none()
            && self.icon.is_none()
            && self.background.is_none()
    }

    /// Descarta rutas cuyo archivo ya no existe en disco. Las URLs de origen
    /// se conservan para poder restaurar la imagen después.
    pub fn prune_missing(&mut self) -> bool {
        let mut changed = false;
        for slot in [
            &mut self.hero,
            &mut self.cover,
            &mut self.logo,
            &mut self.icon,
            &mut self.background,
        ] {
            if slot.as_ref().map(|path| !path.is_file()).unwrap_or(false) {
                *slot = None;
                changed = true;
            }
        }
        changed
    }

    /// Arte pendiente cuando falta alguna pieza o su archivo ya no existe.
    pub fn needs_download(&self) -> bool {
        let missing = |path: &Option<PathBuf>| path.as_ref().map(|p| !p.is_file()).unwrap_or(true);
        missing(&self.cover) || missing(&self.hero) || missing(&self.logo) || missing(&self.icon)
    }

    /// Arte que puede recuperarse desde las URLs guardadas, incluido un fondo
    /// ausente. No incluye fondos sin URL: esos se buscan aparte en RAWG.
    pub fn needs_fetch(&self) -> bool {
        let background_missing = self
            .background
            .as_ref()
            .map(|path| !path.is_file())
            .unwrap_or(true);
        self.needs_download() || (background_missing && self.urls.background.is_some())
    }

    pub fn paths(&self) -> Vec<&PathBuf> {
        [&self.hero, &self.cover, &self.logo, &self.icon, &self.background]
            .into_iter()
            .flatten()
            .collect()
    }
}

/// Clave de comparación de títulos: ignora mayúsculas, espacios, signos y
/// tildes, de modo que "Juego1" y "Juego 1" se consideren el mismo juego.
pub fn title_key(title: &str) -> String {
    title
        .chars()
        .flat_map(|c| c.to_lowercase())
        .filter_map(|c| {
            let folded = match c {
                'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
                'é' | 'è' | 'ë' | 'ê' => 'e',
                'í' | 'ì' | 'ï' | 'î' => 'i',
                'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
                'ú' | 'ù' | 'ü' | 'û' => 'u',
                'ñ' => 'n',
                'ç' => 'c',
                _ => c,
            };
            folded.is_alphanumeric().then_some(folded)
        })
        .collect()
}

pub fn titles_match(a: &str, b: &str) -> bool {
    let key = title_key(a);
    !key.is_empty() && key == title_key(b)
}

/// Misma identidad de juego aunque cambie la fuente o el id del escaneo.
pub fn same_game_identity(a: &Game, b: &Game) -> bool {
    if titles_match(&a.title, &b.title) {
        return true;
    }
    a.source == Source::Steam
        && b.source == Source::Steam
        && a.app_id.is_some()
        && a.app_id == b.app_id
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub title: String,
    /// Nombre elegido a mano: los escaneos no lo sobrescriben.
    #[serde(default)]
    pub custom_title: bool,
    pub source: Source,
    /// Emulador que abre este juego (solo para `Source::Emulation`).
    #[serde(default)]
    pub emulator: Option<Emulator>,
    /// Consola detectada (GameCube, Wii, PS2).
    #[serde(default)]
    pub console: Option<String>,
    #[serde(default)]
    pub app_id: Option<u32>,
    pub executable: Option<PathBuf>,
    /// Elegido a mano: los escaneos no lo sobrescriben.
    #[serde(default)]
    pub manual_exe: bool,
    pub install_dir: PathBuf,
    pub platform: Platform,
    #[serde(default)]
    pub platform_locked: bool,
    /// Bloqueo manual: el juego no se muestra como lanzable en este sistema.
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub prefix: Option<PathBuf>,
    #[serde(default)]
    pub proton: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub playtime_min: u64,
    #[serde(default)]
    pub last_played: Option<i64>,
    #[serde(default)]
    pub last_session_min: u64,
    #[serde(default)]
    pub favorite: bool,
    /// Marca local de la última vez que cambió el favorito; se usa al sincronizar.
    #[serde(default)]
    pub favorite_updated_at: i64,
    #[serde(default)]
    pub art: Art,
    #[serde(default)]
    pub sgdb_id: Option<u32>,
    #[serde(default)]
    pub rawg_id: Option<u32>,
    #[serde(default)]
    pub art_rev: u64,
    #[serde(default)]
    pub banner_background: bool,
    #[serde(default)]
    pub tier: Tier,
    /// Color de acento del arte, en formato `#rrggbb`. Se guarda para no
    /// recalcularlo en cada inicio y para sincronizarlo con la nube.
    #[serde(default)]
    pub accent: Option<String>,
    /// Encuadre del fondo: desplazamiento normalizado (-1..1) y zoom (>= 1).
    #[serde(default)]
    pub bg_x: f32,
    #[serde(default)]
    pub bg_y: f32,
    #[serde(default = "default_bg_zoom")]
    pub bg_zoom: f32,
    /// Marca local de creación o cambio relevante para resolver borrados
    /// sincronizados con la nube.
    #[serde(default)]
    pub sync_updated_at: i64,
}

fn default_bg_zoom() -> f32 {
    1.0
}

impl Game {
    pub fn new(id: String, title: String, source: Source, install_dir: PathBuf) -> Self {
        Self {
            id,
            title,
            custom_title: false,
            source,
            emulator: None,
            console: None,
            app_id: None,
            executable: None,
            manual_exe: false,
            install_dir,
            platform: Platform::current(),
            platform_locked: false,
            blocked: false,
            prefix: None,
            proton: None,
            size_bytes: None,
            playtime_min: 0,
            last_played: None,
            last_session_min: 0,
            favorite: false,
            favorite_updated_at: 0,
            art: Art::default(),
            sgdb_id: None,
            rawg_id: None,
            art_rev: 0,
            banner_background: false,
            tier: Tier::Unknown,
            accent: None,
            bg_x: 0.0,
            bg_y: 0.0,
            bg_zoom: 1.0,
            sync_updated_at: unix_millis(),
        }
    }

    /// Un juego es nativo cuando su plataforma es Linux y no necesita Wine.
    /// El prefijo no importa: un juego nativo puede conservar uno antiguo.
    pub fn is_native_linux(&self) -> bool {
        self.platform == Platform::Linux && !self.needs_wine()
    }

    /// Aplicación emuladora detectada por error como juego (accesos `.desktop`
    /// o carpetas vigiladas). Los juegos de emulación sí son válidos.
    pub fn is_emulator_application(&self) -> bool {
        if self.source == Source::Emulation {
            return false;
        }
        crate::scan::is_emulator_app(
            &self.title,
            self.executable
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new("")),
        )
    }

    /// Un `.exe` necesita Wine/Proton aunque la plataforma se elija a mano.
    pub fn needs_wine(&self) -> bool {
        if self.source == Source::Emulation {
            return false;
        }
        match self.executable.as_ref().and_then(|path| path.extension()) {
            Some(ext) => ext.eq_ignore_ascii_case("exe"),
            None => self.platform == Platform::Windows,
        }
    }

    /// Un juego marcado como Linux puede seguir usando un prefijo (Steam,
    /// Heroic, Hydra, ejecutable añadido a mano...). No se limita a `needs_wine`.
    pub fn may_use_prefix(&self) -> bool {
        self.source != Source::Emulation
            && (self.needs_wine()
                || self.app_id.is_some()
                || matches!(
                    self.source,
                    Source::Steam | Source::Epic | Source::Heroic | Source::Hydra
                ))
    }

    /// Un juego de Windows es lanzable en Linux mediante Proton.
    pub fn compatible(&self) -> bool {
        if self.blocked {
            return false;
        }
        if cfg!(windows) {
            self.platform == Platform::Windows
        } else {
            true
        }
    }

    pub fn clear_executable(&mut self) {
        self.executable = None;
        self.manual_exe = false;
        self.platform = Platform::current();
        self.platform_locked = false;
    }

    pub fn clear_install_dir(&mut self) {
        self.install_dir = PathBuf::new();
    }

    pub fn clear_prefix(&mut self) {
        self.prefix = None;
    }

    /// Descarta ejecutable y prefijo de un juego automático cuando sus rutas
    /// ya no existen. Si el ejecutable obsoleto determinaba la plataforma, la
    /// recalcula para no forzar un prefijo de Wine innecesario.
    pub fn sanitize_stale_paths(&mut self) -> bool {
        let mut changed = self.art.prune_missing();
        if self.manual_exe {
            return changed;
        }
        if self
            .executable
            .as_ref()
            .map(|path| !path.is_file())
            .unwrap_or(false)
        {
            self.executable = None;
            if !self.platform_locked {
                self.platform = crate::scan::detect_platform(None);
            }
            changed = true;
        }
        if self
            .prefix
            .as_ref()
            .map(|path| !crate::prefix::expand(&path.to_string_lossy()).is_dir())
            .unwrap_or(false)
        {
            self.prefix = None;
            changed = true;
        }
        changed
    }

    pub fn playtime_label(&self) -> String {
        match self.playtime_min {
            0 => "—".into(),
            m if m < 60 => format!("{m} min"),
            m => format!("{} h {} min", m / 60, m % 60),
        }
    }

    pub fn size_label(&self) -> String {
        match self.size_bytes {
            None => "—".into(),
            Some(bytes) => format_gb(bytes),
        }
    }
}

pub fn format_gb(bytes: u64) -> String {
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 0.1 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

pub fn unix_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_exe_necesita_wine_aunque_se_marque_linux() {
        let mut game = Game::new("x".into(), "X".into(), Source::Manual, PathBuf::from("/tmp"));
        game.platform = Platform::Linux;
        game.executable = Some(PathBuf::from("/tmp/juego.exe"));
        assert!(game.needs_wine());

        game.executable = Some(PathBuf::from("/tmp/juego.sh"));
        assert!(!game.needs_wine());
    }

    #[test]
    fn un_juego_nativo_ignora_un_prefijo_antiguo() {
        let mut game = Game::new("x".into(), "X".into(), Source::Steam, PathBuf::from("/tmp"));
        game.platform = Platform::Linux;
        game.executable = Some(PathBuf::from("/tmp/juego/bin/linux_x64/juego"));
        game.prefix = Some(PathBuf::from("/tmp/prefijo"));
        assert!(!game.needs_wine());
        assert!(game.is_native_linux());

        game.executable = Some(PathBuf::from("/tmp/juego/juego.exe"));
        assert!(game.needs_wine());
        assert!(!game.is_native_linux());

        game.executable = Some(PathBuf::from("/tmp/juego/juego"));
        game.platform = Platform::Windows;
        assert!(game.needs_wine());
        assert!(!game.is_native_linux());

        game.platform = Platform::Linux;
        assert_eq!(
            Platform::from_executable(&PathBuf::from("/tmp/juego/JUEGO.EXE")),
            Platform::Windows
        );
    }

    #[test]
    fn detecta_plataforma_por_firma_sin_extension() {
        let dir = std::env::temp_dir().join(format!("auera-platform-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let windows = dir.join("juego");
        let linux = dir.join("script");
        std::fs::write(&windows, b"MZ\x90\x00\x03").unwrap();
        std::fs::write(&linux, b"#!/bin/sh\nexit 0\n").unwrap();

        assert_eq!(Platform::from_executable(&windows), Platform::Windows);
        assert_eq!(Platform::from_executable(&linux), Platform::Linux);
        assert_eq!(
            Platform::from_executable(&PathBuf::from("/tmp/auera-no-existe/JUEGO.EXE")),
            Platform::Windows
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn limpiar_cada_ruta_solo_borra_la_suya() {
        let mut game = Game::new("x".into(), "X".into(), Source::Steam, PathBuf::from("/tmp/juego"));
        game.executable = Some(PathBuf::from("/tmp/juego/juego.exe"));
        game.prefix = Some(PathBuf::from("/tmp/prefijo"));
        game.manual_exe = true;
        game.platform = Platform::Windows;
        game.platform_locked = true;

        game.clear_executable();
        assert_eq!(game.executable, None);
        assert_eq!(game.install_dir, PathBuf::from("/tmp/juego"));
        assert_eq!(game.prefix, Some(PathBuf::from("/tmp/prefijo")));
        assert!(!game.manual_exe);
        assert_eq!(game.platform, Platform::current());
        assert!(!game.platform_locked);

        game.clear_prefix();
        assert_eq!(game.prefix, None);
        assert_eq!(game.install_dir, PathBuf::from("/tmp/juego"));

        game.clear_install_dir();
        assert_eq!(game.install_dir, PathBuf::new());
    }

    #[test]
    fn descarta_arte_inexistente_y_conserva_su_url() {
        let existing = std::env::temp_dir().join(format!(
            "auera-art-{}",
            std::process::id()
        ));
        std::fs::write(&existing, b"png").unwrap();
        let mut game = Game::new("x".into(), "X".into(), Source::Manual, PathBuf::from("/tmp"));
        game.manual_exe = true;
        game.art.cover = Some(existing.clone());
        game.art.logo = Some(PathBuf::from("/tmp/auera-no-existe/logo.png"));
        game.art.icon = Some(PathBuf::from("/tmp/auera-no-existe/icon.png"));
        game.art.urls.logo = Some("https://cdn.example/logo.png".into());

        assert!(game.sanitize_stale_paths());
        assert_eq!(game.art.cover, Some(existing.clone()));
        assert_eq!(game.art.logo, None);
        assert_eq!(game.art.icon, None);
        assert_eq!(
            game.art.urls.logo.as_deref(),
            Some("https://cdn.example/logo.png")
        );
        let _ = std::fs::remove_file(existing);
    }

    #[test]
    fn pide_buscar_el_fondo_si_falta_pero_tiene_url() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let slot = |name: &str| {
            let path = std::env::temp_dir().join(format!(
                "auera-fetch-{}-{stamp}-{name}.png",
                std::process::id()
            ));
            std::fs::write(&path, b"png").unwrap();
            path
        };
        let mut art = Art {
            cover: Some(slot("cover")),
            hero: Some(slot("hero")),
            logo: Some(slot("logo")),
            icon: Some(slot("icon")),
            ..Art::default()
        };
        assert!(!art.needs_download());
        assert!(!art.needs_fetch());
        art.background = Some(PathBuf::from("/tmp/auera-no-existe/fondo.png"));
        art.urls.background = Some("https://cdn.example/fondo.png".into());
        assert!(art.needs_fetch());
        art.urls.background = None;
        assert!(!art.needs_fetch());
        for path in art.paths() {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn un_juego_sin_encuadre_usa_el_centro() {
        let raw = r#"{
            "id": "x",
            "title": "X",
            "source": "manual",
            "install_dir": "/tmp",
            "platform": "linux"
        }"#;
        let game: Game = serde_json::from_str(raw).unwrap();
        assert_eq!(game.bg_x, 0.0);
        assert_eq!(game.bg_y, 0.0);
        assert_eq!(game.bg_zoom, 1.0);
        assert!(!game.banner_background);
    }
    #[test]
    fn normaliza_titulos_para_compararlos() {
        assert_eq!(title_key("Juego1"), title_key("Juego 1"));
        assert_eq!(title_key("Juego  1"), title_key("¡JUEGO-1!"));
        assert_eq!(title_key("Pokémon: Edición"), title_key("pokemon edicion"));
        assert!(titles_match("Juego1", "Juego 1"));
        assert!(!titles_match("Juego 1", "Juego 2"));
    }

}
