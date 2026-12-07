use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{detect_platform, find_executable, normalize};
use crate::model::{Game, Source};

/// Cada carpeta vigilada es un contenedor: solo sus subcarpetas se proponen
/// como juegos. Se expande `~` y se ignoran rutas repetidas o inexistentes.
pub fn scan(folders: &[PathBuf], out: &mut Vec<Game>) {
    let mut visited = HashSet::new();
    for folder in folders {
        let folder = crate::prefix::expand(&folder.to_string_lossy());
        if !folder.is_dir() || !visited.insert(folder.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let title = dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if title.starts_with('.') || !visited.insert(dir.clone()) {
                continue;
            }
            let Some(executable) = find_executable(&dir, &[title.clone()]) else {
                continue;
            };
            out.push(build(&dir, &title, executable));
        }
    }
}

fn build(dir: &Path, title: &str, executable: PathBuf) -> Game {
    let mut game = Game::new(
        format!("folder:{}", normalize(&dir.to_string_lossy())),
        title.to_string(),
        Source::Manual,
        dir.to_path_buf(),
    );
    game.platform = detect_platform(Some(&executable));
    game.executable = Some(executable);
    game
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_game_subfolders_only() {
        let root = std::env::temp_dir().join(format!("auera_folders_test_{}", std::process::id()));
        let watched = root.join("Juegos");
        let game_dir = watched.join("Mi Juego");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("MiJuego.exe"), b"exe").unwrap();
        std::fs::write(watched.join("suelto.exe"), b"exe").unwrap();

        let mut games = Vec::new();
        scan(&[watched.clone(), watched.clone()], &mut games);

        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Mi Juego");
        assert_eq!(games[0].install_dir, game_dir);

        let _ = std::fs::remove_dir_all(&root);
    }
}
