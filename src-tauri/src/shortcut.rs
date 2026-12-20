use std::path::PathBuf;

use crate::model::Game;

/// Atajo que abre el lanzador ya puesto en ese juego.
#[cfg(target_os = "linux")]
pub fn create(game: &Game) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| "No se encontró el ejecutable".to_string())?;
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

#[cfg(not(target_os = "linux"))]
pub fn create(_game: &Game) -> Result<PathBuf, String> {
    Err("Los atajos están disponibles solo en Linux".into())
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
}
