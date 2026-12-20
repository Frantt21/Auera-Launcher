use std::path::PathBuf;

use crate::model::Game;

/// Atajo que abre el lanzador ya puesto en ese juego.
#[cfg(target_os = "linux")]
pub fn create(game: &Game) -> Result<PathBuf, String> {
    let exe = launcher_path()?;
    let folder = dirs::desktop_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/share/applications")))
        .ok_or("No hay carpeta de escritorio")?;
    std::fs::create_dir_all(&folder).map_err(|_| "No se pudo crear el atajo".to_string())?;

    let path = folder.join(format!("auera-{}.desktop", slug(&game.id)));
    std::fs::write(&path, entry(game, &exe)).map_err(|_| "No se pudo escribir el atajo".to_string())?;
    // El lanzador de escritorio exige permiso de ejecución.
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    Ok(path)
}

#[cfg(target_os = "linux")]
fn launcher_path() -> Result<PathBuf, String> {
    let raw = std::env::var_os("APPIMAGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .ok_or_else(|| "No se encontró el ejecutable".to_string())?;
    let path = raw.canonicalize().unwrap_or(raw);
    if !path.is_absolute() {
        return Err("La ruta de Auera no es absoluta".into());
    }
    Ok(path)
}

#[cfg(target_os = "windows")]
pub fn create(game: &Game) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| "No se encontró el ejecutable".to_string())?;
    let folder = dirs::desktop_dir().ok_or("No hay carpeta de escritorio")?;
    std::fs::create_dir_all(&folder).map_err(|_| "No se pudo crear el atajo".to_string())?;

    let path = folder.join(format!("{}.lnk", shortcut_name(&game.title, &game.id)));
    let icon = shortcut_icon(game, &exe);
    let script = powershell_script(&path, &exe, &game.id, &icon);
    let mut command = std::process::Command::new("powershell");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
        ])
        .arg(&script);
    crate::process::hide_console(&mut command);
    let output = command
        .output()
        .map_err(|_| "No se pudo ejecutar PowerShell para crear el atajo".to_string())?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if error.is_empty() {
            "No se pudo crear el atajo".into()
        } else {
            format!("No se pudo crear el atajo: {error}")
        });
    }
    if !path.is_file() {
        return Err("No se pudo crear el atajo".into());
    }
    Ok(path)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn create(_game: &Game) -> Result<PathBuf, String> {
    Err("Los atajos están disponibles solo en Linux y Windows".into())
}

#[cfg(target_os = "windows")]
fn shortcut_icon(game: &Game, exe: &std::path::Path) -> PathBuf {
    fn is_icon(path: &std::path::Path) -> bool {
        path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ico" | "exe" | "dll"))
                .unwrap_or(false)
    }
    game.art
        .icon
        .clone()
        .filter(is_icon)
        .or_else(|| game.art.cover.clone().filter(is_icon))
        .unwrap_or_else(|| exe.to_path_buf())
}

#[cfg(any(target_os = "windows", test))]
fn powershell_script(
    path: &std::path::Path,
    exe: &std::path::Path,
    game_id: &str,
    icon: &std::path::Path,
) -> String {
    let working = exe.parent().unwrap_or_else(|| std::path::Path::new(""));
    let arguments = format!("--play \"{}\"", game_id.replace('"', "\\\""));
    let icon_location = format!("{},0", icon.to_string_lossy());
    format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath={}; $s.Arguments={}; $s.WorkingDirectory={}; $s.IconLocation={}; $s.Description='Jugar con Auera'; $s.Save()",
        ps_quote(&path.to_string_lossy()),
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&arguments),
        ps_quote(&working.to_string_lossy()),
        ps_quote(&icon_location),
    )
}

#[cfg(any(target_os = "windows", test))]
fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(any(target_os = "windows", test))]
fn shortcut_name(title: &str, id: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_matches(|ch: char| ch == '.' || ch == ' ').to_string();
    if name.is_empty() {
        name = "Auera".into();
    }
    if name.chars().count() > 120 {
        name = name.chars().take(120).collect();
    }
    let upper = name.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or(&upper);
    let reserved = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|reserved| stem == *reserved)
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .map(|rest| rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or(false)
        });
    if reserved {
        return format!("Juego {}", slug(id));
    }
    name
}

#[cfg(target_os = "linux")]
fn entry(game: &Game, exe: &std::path::Path) -> String {
    let icon = game
        .art
        .icon
        .clone()
        .filter(|path| path.is_file())
        .or_else(|| game.art.cover.clone().filter(|path| path.is_file()))
        .unwrap_or(exe.to_path_buf());
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Jugar con Auera\nExec=\"{}\" --play \"{}\"\nIcon={}\nTerminal=false\nCategories=Game;\n",
        game.title.replace('\n', " "),
        escape(&exe.to_string_lossy()),
        escape(&game.id),
        escape(&icon.to_string_lossy()),
    )
}

#[cfg(target_os = "linux")]
fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "linux")]
fn slug(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn el_atajo_lanza_el_juego() {
        let icon = std::env::temp_dir().join(format!(
            "auera-shortcut-icon-{}.png",
            std::process::id()
        ));
        std::fs::write(&icon, b"png").unwrap();
        let mut game = Game::new("steam:1".into(), "Juego \"uno\"".into(), crate::model::Source::Steam, "/tmp".into());
        game.art.icon = Some(icon.clone());
        let text = entry(&game, std::path::Path::new("/bin/auera"));
        assert!(text.contains("Exec=\"/bin/auera\" --play \"steam:1\""));
        assert!(text.contains(&format!("Icon={}", icon.to_string_lossy())));
        assert!(text.contains("Name=Juego \"uno\""));
        assert!(text.contains("Terminal=false"));
        let _ = std::fs::remove_file(icon);
    }

    #[test]
    fn nombre_atajo_windows_es_seguro() {
        assert_eq!(shortcut_name("Juego: \"uno\"?", "steam:1"), "Juego uno");
        assert_eq!(shortcut_name("CON", "steam:1"), "Juego steam-1");
        assert_eq!(shortcut_name("COM1.txt", "steam:1"), "Juego steam-1");
        assert_eq!(shortcut_name("...", "steam:1"), "Auera");
        assert_eq!(ps_quote("C:\\Users\\O'Brien"), "'C:\\Users\\O''Brien'");
    }

    #[test]
    fn guion_powershell_crea_lnk_con_argumentos() {
        let script = powershell_script(
            std::path::Path::new("/tmp/O'Brien/Juego.lnk"),
            std::path::Path::new("/opt/Auera/auera.exe"),
            "steam:1",
            std::path::Path::new("/opt/Auera/auera.exe"),
        );
        assert!(script.contains("CreateShortcut('/tmp/O''Brien/Juego.lnk')"));
        assert!(script.contains("TargetPath='/opt/Auera/auera.exe'"));
        assert!(script.contains("Arguments='--play \"steam:1\"'"));
        assert!(script.contains("WorkingDirectory='/opt/Auera'"));
        assert!(script.contains("IconLocation='/opt/Auera/auera.exe,0'"));
        assert!(script.contains("$s.Save()"));
    }
}
