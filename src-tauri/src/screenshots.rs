use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config;
use crate::model::Game;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotEntry {
    pub path: String,
    pub game_id: String,
    pub title: String,
    pub created_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct GameMeta {
    id: String,
    title: String,
}

pub fn dir() -> PathBuf {
    config::data_dir().join("screenshots")
}

fn safe_name(value: &str) -> String {
    let name: String = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if name.trim_matches('_').is_empty() {
        "game".to_string()
    } else {
        name
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

/// Guarda una captura del escritorio completo. Se llama solo desde el atajo
/// global que existe mientras hay un juego lanzado por Auera.
pub fn capture(game: &Game) -> Result<ScreenshotEntry, String> {
    let root = dir();
    let target_dir = root.join(safe_name(&game.id));
    std::fs::create_dir_all(&target_dir).map_err(|error| error.to_string())?;

    let mut path = target_dir.join(format!("shot-{}.png", now_millis()));
    let mut attempt = 1;
    while path.exists() {
        path = target_dir.join(format!("shot-{}-{attempt}.png", now_millis()));
        attempt += 1;
    }

    capture_to(&path)?;
    let size = std::fs::metadata(&path)
        .map(|meta| meta.len())
        .unwrap_or_default();
    if size == 0 {
        let _ = std::fs::remove_file(&path);
        return Err("La herramienta de captura no generó ninguna imagen".into());
    }

    let meta = GameMeta {
        id: game.id.clone(),
        title: game.title.clone(),
    };
    if let Ok(raw) = serde_json::to_string_pretty(&meta) {
        let _ = std::fs::write(target_dir.join("game.json"), raw);
    }

    Ok(entry_for(&path, &game.id, &game.title))
}

fn entry_for(path: &Path, game_id: &str, title: &str) -> ScreenshotEntry {
    let created_at = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or_else(|| now_millis() as u64 / 1000);
    ScreenshotEntry {
        path: path.to_string_lossy().to_string(),
        game_id: game_id.to_string(),
        title: title.to_string(),
        created_at,
    }
}

fn run(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn capture_to(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let raw = path.to_string_lossy().to_string();
        let mut attempts: Vec<(&str, Vec<&str>)> = Vec::new();
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            attempts.push(("grim", vec![raw.as_str()]));
            attempts.push(("spectacle", vec!["-b", "-n", "-o", raw.as_str()]));
        }
        attempts.push(("gnome-screenshot", vec!["-f", raw.as_str()]));
        attempts.push(("spectacle", vec!["-b", "-n", "-o", raw.as_str()]));
        attempts.push(("xfce4-screenshooter", vec!["-f", "-s", raw.as_str()]));
        attempts.push(("maim", vec![raw.as_str()]));
        attempts.push(("scrot", vec!["-o", raw.as_str()]));
        attempts.push(("import", vec!["-window", "root", raw.as_str()]));

        for (program, args) in attempts {
            let _ = std::fs::remove_file(path);
            if run(program, &args) && path.is_file() {
                return Ok(());
            }
        }
        return Err(
            "No se encontró una herramienta de captura (grim, spectacle, gnome-screenshot, scrot o ImageMagick)"
                .into(),
        );
    }

    #[cfg(target_os = "windows")]
    {
        let escaped = path.to_string_lossy().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; \
             $b=[System.Windows.Forms.SystemInformation]::VirtualScreen; \
             $bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height; \
             $g=[System.Drawing.Graphics]::FromImage($bmp); \
             $g.CopyFromScreen($b.Left,$b.Top,0,0,$b.Size); \
             $bmp.Save('{escaped}',[System.Drawing.Imaging.ImageFormat]::Png); \
             $g.Dispose(); $bmp.Dispose()"
        );
        if run(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        ) {
            return Ok(());
        }
        return Err("No se pudo capturar la pantalla con PowerShell".into());
    }

    #[cfg(target_os = "macos")]
    {
        let raw = path.to_string_lossy().to_string();
        if run("screencapture", &["-x", &raw]) {
            return Ok(());
        }
        return Err("No se pudo capturar la pantalla con screencapture".into());
    }

    #[allow(unreachable_code)]
    Err("Las capturas no están disponibles en este sistema".into())
}

/// Capturas locales ordenadas de más reciente a más antigua.
pub fn list(games: &[Game]) -> Vec<ScreenshotEntry> {
    let root = dir();
    let _ = std::fs::create_dir_all(&root);
    let titles: HashMap<&str, &str> = games
        .iter()
        .map(|game| (game.id.as_str(), game.title.as_str()))
        .collect();
    let mut entries = Vec::new();
    let Ok(dirs) = std::fs::read_dir(&root) else {
        return entries;
    };

    for dir_entry in dirs.flatten() {
        let game_dir = dir_entry.path();
        if !game_dir.is_dir() {
            continue;
        }
        let meta = std::fs::read_to_string(game_dir.join("game.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<GameMeta>(&raw).ok());
        let game_id = meta
            .as_ref()
            .map(|meta| meta.id.clone())
            .unwrap_or_else(|| dir_entry.file_name().to_string_lossy().to_string());
        let title = titles
            .get(game_id.as_str())
            .map(|title| title.to_string())
            .or_else(|| meta.as_ref().map(|meta| meta.title.clone()))
            .unwrap_or_else(|| game_id.clone());

        let Ok(files) = std::fs::read_dir(&game_dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if !path.is_file() {
                continue;
            }
            let is_image = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "webp"
                    )
                })
                .unwrap_or(false);
            if !is_image {
                continue;
            }
            entries.push(entry_for(&path, &game_id, &title));
        }
    }

    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    entries
}

pub fn delete(path: &str) -> Result<(), String> {
    let root = std::fs::canonicalize(dir()).map_err(|error| error.to_string())?;
    let target = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
    if !target.starts_with(&root) || !target.is_file() {
        return Err("La captura no pertenece a Auera".into());
    }
    std::fs::remove_file(&target).map_err(|error| error.to_string())?;
    if let Some(parent) = target.parent() {
        if parent != root
            && std::fs::read_dir(parent)
                .map(|mut dir| dir.next().is_none())
                .unwrap_or(false)
        {
            let _ = std::fs::remove_dir(parent);
        }
    }
    Ok(())
}
