use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{detect_platform, find_executable, normalize};
use crate::model::{Game, Source};

const CONTAINER_NAMES: [&str; 12] = [
    "epicgames",
    "epic",
    "steam",
    "steamlibrary",
    "gog",
    "goggames",
    "heroic",
    "hydra",
    "lutris",
    "bottles",
    "games",
    "juegos",
];

/// Cada carpeta vigilada es un contenedor: sus subcarpetas se proponen como
/// juegos, pero las carpetas que solo agrupan juegos se recorren.
pub fn scan(folders: &[PathBuf], out: &mut Vec<Game>) {
    let mut visited = HashSet::new();
    for folder in folders {
        let folder = crate::prefix::expand(&folder.to_string_lossy());
        if !folder.is_dir() || !visited.insert(folder.clone()) {
            continue;
        }
        scan_children(&folder, out, &mut visited, 0);
    }
}

fn scan_children(
    container: &Path,
    out: &mut Vec<Game>,
    visited: &mut HashSet<PathBuf>,
    depth: usize,
) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(container) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter(|path| {
            !path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .starts_with('.')
        })
        .collect();
    children.sort();

    for dir in children {
        if is_game_root(&dir) {
            if visited.insert(dir.clone()) {
                if let Some(game) = build_game(&dir) {
                    out.push(game);
                }
            }
            continue;
        }
        if has_direct_game_child(&dir) || is_container_name(&dir) {
            scan_children(&dir, out, visited, depth + 1);
            continue;
        }
        if visited.insert(dir.clone()) {
            if let Some(game) = build_game(&dir) {
                out.push(game);
            }
        }
    }
}

fn is_game_root(dir: &Path) -> bool {
    dir.join(".egstore").is_dir()
        || dir.join("steam_appid.txt").is_file()
        || std::fs::read_dir(dir)
            .ok()
            .map(|entries| {
                entries.flatten().any(|entry| {
                    let path = entry.path();
                    path.is_file()
                        && path
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .map(|ext| matches!(ext, "exe" | "sh" | "appimage" | "AppImage"))
                            .unwrap_or(false)
                        && !is_skipped_exe(&path)
                        && super::is_runnable(
                            &path,
                            path.extension().and_then(|ext| ext.to_str()).unwrap_or_default(),
                        )
                })
            })
            .unwrap_or(false)
}

fn has_direct_game_child(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.is_dir() && is_game_root(&path)
    })
}

fn is_container_name(dir: &Path) -> bool {
    let name = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    CONTAINER_NAMES.contains(&normalize(&name).as_str())
}

fn is_skipped_exe(path: &Path) -> bool {
    let stem = normalize(&path.file_stem().unwrap_or_default().to_string_lossy());
    let name = normalize(&path.file_name().unwrap_or_default().to_string_lossy());
    super::SKIP_EXES
        .iter()
        .any(|skip| stem.starts_with(skip) || name.contains(skip))
}

fn build_game(dir: &Path) -> Option<Game> {
    let title = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let executable = find_executable(dir, &[title.clone()])?;
    Some(build(dir, &title, executable))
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

    #[test]
    fn entra_en_carpetas_que_agrupan_juegos() {
        let root = std::env::temp_dir().join(format!("auera_folders_group_{}", std::process::id()));
        let watched = root.join("Juegos");
        let game_dir = watched.join("Epic Games").join("rocketleague");
        let binaries = game_dir.join("Binaries/Win64");
        std::fs::create_dir_all(&binaries).unwrap();
        std::fs::write(binaries.join("RocketLeague.exe"), b"exe").unwrap();

        let mut games = Vec::new();
        scan(&[watched.clone()], &mut games);

        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "rocketleague");
        assert_eq!(games[0].install_dir, game_dir);

        let _ = std::fs::remove_dir_all(&root);
    }
}
