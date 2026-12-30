use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config;
use crate::model::{Game, Source};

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

pub fn game_dir(game_id: &str) -> PathBuf {
    dir().join(safe_name(game_id))
}

pub fn folder_for(game_id: &str) -> PathBuf {
    if game_id == crate::minecraft::GAME_ID {
        return crate::minecraft::screenshots_dir();
    }
    game_dir(game_id)
}

pub fn is_minecraft_screenshot(path: &Path) -> bool {
    let Ok(root) = std::fs::canonicalize(crate::minecraft::screenshots_dir()) else {
        return false;
    };
    path.starts_with(root)
}

pub fn allow_asset_dirs(app: &tauri::AppHandle) {
    use tauri::Manager;
    let scope = app.asset_protocol_scope();
    for directory in [dir(), crate::minecraft::screenshots_dir()] {
        let directory = std::fs::canonicalize(&directory).unwrap_or(directory);
        let _ = scope.allow_directory(directory, true);
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

/// Guarda una captura de la ventana activa y, si no se puede aislar, del
/// monitor principal. Se llama solo desde el atajo global que existe mientras
/// hay un juego lanzado por Auera.
pub fn capture(game: &Game) -> Result<ScreenshotEntry, String> {
    let target_dir = game_dir(&game.id);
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
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::process::hide_console(&mut command);
    command
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Ventana en primer plano. En Linux puede ser una ventana X11/XWayland; si
/// el escritorio usa Wayland nativo y no hay una ventana X activa, `Other`
/// indica que el foco no pertenece a la ventana del juego.
pub(crate) enum ActiveWindow {
    Pid(u32),
    Other,
    Unknown,
}

#[cfg(target_os = "linux")]
fn active_window_id() -> Option<String> {
    if let Ok(output) = Command::new("xprop")
        .args(["-root", "_NET_ACTIVE_WINDOW"])
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(id) = text
                .split('#')
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
            {
                return Some(id.to_string());
            }
        }
    }
    let output = Command::new("xdotool")
        .arg("getactivewindow")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!id.is_empty()).then_some(id)
}

#[cfg(target_os = "linux")]
fn window_pid(id: &str) -> Option<u32> {
    if let Ok(output) = Command::new("xdotool")
        .args(["getwindowpid", id])
        .output()
    {
        if output.status.success() {
            if let Some(pid) = String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .next()
                .and_then(|value| value.parse().ok())
            {
                return Some(pid);
            }
        }
    }
    let output = Command::new("xprop")
        .args(["-id", id, "_NET_WM_PID"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split('=')
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(target_os = "linux")]
pub(crate) fn active_window() -> ActiveWindow {
    let Some(id) = active_window_id() else {
        return ActiveWindow::Unknown;
    };
    let id = id.trim();
    if id.is_empty() || id == "0x0" {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return ActiveWindow::Unknown;
        }
        return ActiveWindow::Other;
    }
    if let Some(pid) = window_pid(id) {
        return ActiveWindow::Pid(pid);
    }
    // En Wayland (KDE) _NET_ACTIVE_WINDOW puede ser un id interno sin PID
    // aunque el juego en pantalla completa tenga el foco real.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return ActiveWindow::Unknown;
    }
    ActiveWindow::Other
}

#[cfg(target_os = "windows")]
pub(crate) fn active_window() -> ActiveWindow {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return ActiveWindow::Other;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
    }
    if pid == 0 {
        ActiveWindow::Unknown
    } else {
        ActiveWindow::Pid(pid)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) fn active_window() -> ActiveWindow {
    ActiveWindow::Unknown
}

#[cfg(target_os = "linux")]
fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

fn capture_to(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let raw = path.to_string_lossy().to_string();
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let hyprland = crate::hyprland::available();
        let mut attempts: Vec<(&str, Vec<String>)> = Vec::new();
        if wayland {
            if hyprland {
                if let Some(output) = crate::hyprland::active_output() {
                    attempts.push((
                        "grim",
                        args(&["-o", output.as_str(), raw.as_str()]),
                    ));
                }
                attempts.push(("grim", args(&[raw.as_str()])));
            }
            // En KDE Wayland, capturar la ventana activa con Spectacle puede
            // sacar del fullscreen o minimizar el juego; el monitor actual no.
            attempts.push(("spectacle", args(&["-b", "-n", "-m", "-o", &raw])));
            attempts.push(("spectacle", args(&["-b", "-n", "-f", "-o", &raw])));
            if !hyprland {
                attempts.push(("grim", args(&[&raw])));
            }
        } else {
            attempts.push(("spectacle", args(&["-b", "-n", "-a", "-o", &raw])));
            attempts.push(("gnome-screenshot", args(&["-w", "-f", &raw])));
            attempts.push(("xfce4-screenshooter", args(&["-w", "-s", &raw])));
            attempts.push(("scrot", args(&["-u", "-o", &raw])));
            if let Some(id) = active_window_id() {
                attempts.push(("maim", vec!["-i".to_string(), id.clone(), raw.clone()]));
                attempts.push(("import", vec!["-window".to_string(), id, raw.clone()]));
            }
            attempts.push(("spectacle", args(&["-b", "-n", "-m", "-o", &raw])));
            attempts.push(("spectacle", args(&["-b", "-n", "-f", "-o", &raw])));
            attempts.push(("gnome-screenshot", args(&["-f", &raw])));
            attempts.push(("xfce4-screenshooter", args(&["-f", "-s", &raw])));
            attempts.push(("maim", args(&[&raw])));
            attempts.push(("scrot", args(&["-o", &raw])));
            attempts.push(("import", args(&["-window", "root", &raw])));
        }

        for (program, args) in attempts {
            let _ = std::fs::remove_file(path);
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            if run(program, &refs) && path.is_file() {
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
            "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing;              Add-Type @'\nusing System; using System.Runtime.InteropServices; public struct RECT {{ public int Left; public int Top; public int Right; public int Bottom; }} public class AueraWin32 {{ [DllImport(\"user32.dll\")] public static extern IntPtr GetForegroundWindow(); [DllImport(\"user32.dll\")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect); }}\n'@;              $h=[AueraWin32]::GetForegroundWindow(); $r=New-Object RECT; [void][AueraWin32]::GetWindowRect($h,[ref]$r);              $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds;              if (($r.Right -gt $r.Left) -and ($r.Bottom -gt $r.Top)) {{ $x=$r.Left; $y=$r.Top; $w=$r.Right-$r.Left; $hgt=$r.Bottom-$r.Top }} else {{ $x=$b.Left; $y=$b.Top; $w=$b.Width; $hgt=$b.Height }};              $bmp=New-Object System.Drawing.Bitmap $w,$hgt;              $g=[System.Drawing.Graphics]::FromImage($bmp);              $g.CopyFromScreen($x,$y,0,0,$bmp.Size);              $bmp.Save('{escaped}',[System.Drawing.Imaging.ImageFormat]::Png);              $g.Dispose(); $bmp.Dispose()"
        );
        if run(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        ) {
            return Ok(());
        }
        return Err("No se pudo capturar la ventana activa con PowerShell".into());
    }

    #[cfg(target_os = "macos")]
    {
        let raw = path.to_string_lossy().to_string();
        if run("screencapture", &["-x", "-m", &raw]) {
            return Ok(());
        }
        return Err("No se pudo capturar el monitor principal con screencapture".into());
    }

    #[allow(unreachable_code)]
    Err("Las capturas no están disponibles en este sistema".into())
}

/// Capturas locales ordenadas de más reciente a más antigua. Si se indica
/// `only`, solo se recorre la carpeta de ese juego.
pub fn list(games: &[Game], only: Option<&str>) -> Vec<ScreenshotEntry> {
    list_from(
        games,
        only,
        &dir(),
        &crate::minecraft::screenshots_dir(),
    )
}

fn list_from(
    games: &[Game],
    only: Option<&str>,
    root: &Path,
    minecraft: &Path,
) -> Vec<ScreenshotEntry> {
    let _ = std::fs::create_dir_all(root);
    let titles: HashMap<&str, &str> = games
        .iter()
        .map(|game| (game.id.as_str(), game.title.as_str()))
        .collect();
    let mut entries = Vec::new();

    if let Some(id) = only {
        collect_dir(&root.join(safe_name(id)), id, &titles, &mut entries);
        if id == crate::minecraft::GAME_ID {
            collect_dir(minecraft, id, &titles, &mut entries);
        }
    } else {
        if let Ok(dirs) = std::fs::read_dir(root) {
            for dir_entry in dirs.flatten() {
                let path = dir_entry.path();
                if !path.is_dir() {
                    continue;
                }
                let fallback = dir_entry.file_name().to_string_lossy().to_string();
                collect_dir(&path, &fallback, &titles, &mut entries);
            }
        }
        if games.iter().any(|game| game.source == Source::Minecraft) {
            collect_dir(minecraft, crate::minecraft::GAME_ID, &titles, &mut entries);
        }
    }

    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    entries
}

fn collect_dir(
    dir: &Path,
    fallback_id: &str,
    titles: &HashMap<&str, &str>,
    entries: &mut Vec<ScreenshotEntry>,
) {
    let meta = std::fs::read_to_string(dir.join("game.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<GameMeta>(&raw).ok());
    let game_id = meta
        .as_ref()
        .map(|meta| meta.id.as_str())
        .unwrap_or(fallback_id);
    let title = titles
        .get(game_id)
        .map(|title| title.to_string())
        .or_else(|| meta.as_ref().map(|meta| meta.title.clone()))
        .unwrap_or_else(|| game_id.to_string());

    let Ok(files) = std::fs::read_dir(dir) else {
        return;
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
        if is_image {
            entries.push(entry_for(&path, game_id, &title));
        }
    }
}

pub fn delete(path: &str) -> Result<(), String> {
    let root = std::fs::canonicalize(dir()).map_err(|error| error.to_string())?;
    let target = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
    let in_app = target.starts_with(&root);
    if (!in_app && !is_minecraft_screenshot(&target)) || !target.is_file() {
        return Err("La captura no pertenece a Auera".into());
    }
    std::fs::remove_file(&target).map_err(|error| error.to_string())?;
    if in_app {
        if let Some(parent) = target.parent() {
            if parent != root
                && std::fs::read_dir(parent)
                    .map(|mut dir| dir.next().is_none())
                    .unwrap_or(false)
            {
                let _ = std::fs::remove_dir(parent);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incluye_capturas_de_minecraft() {
        let base = std::env::temp_dir().join(format!("auera-shots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let app = base.join("app");
        let mc = base.join("minecraft/screenshots");
        std::fs::create_dir_all(app.join("minecraft")).unwrap();
        std::fs::create_dir_all(&mc).unwrap();
        std::fs::write(app.join("minecraft/shot-1.png"), b"").unwrap();
        std::fs::write(mc.join("2026-01-01_00.00.00.png"), b"").unwrap();
        std::fs::write(mc.join("2026-01-01_00.00.00.png~"), b"").unwrap();
        let game = Game::new(
            crate::minecraft::GAME_ID.into(),
            "Minecraft".into(),
            Source::Minecraft,
            base.join("minecraft"),
        );

        let entries = list_from(&[game.clone()], Some(crate::minecraft::GAME_ID), &app, &mc);
        assert_eq!(entries.len(), 2);
        assert!(entries
            .iter()
            .all(|entry| entry.game_id == crate::minecraft::GAME_ID && entry.title == "Minecraft"));
        assert!(entries.iter().any(|entry| entry.path.ends_with("shot-1.png")));
        assert!(entries
            .iter()
            .any(|entry| entry.path.ends_with("2026-01-01_00.00.00.png")));

        let all = list_from(&[game], None, &app, &mc);
        assert_eq!(all.len(), 2);
        let _ = std::fs::remove_dir_all(&base);
    }
}
