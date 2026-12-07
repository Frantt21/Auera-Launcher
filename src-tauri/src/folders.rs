use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config;

/// Carpeta del usuario: agrupa ids de juegos de la biblioteca.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub games: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Folders {
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(skip)]
    path: PathBuf,
}

impl Folders {
    pub fn load() -> Self {
        let path = config::data_dir().join("folders.json");
        let folders = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .map(|saved| saved.folders)
            .unwrap_or_default();
        let mut list = Self { folders, path };
        list.sort();
        list
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config::data_dir());
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&self.path, raw);
        }
    }

    pub fn create(&mut self, name: &str) -> Option<Folder> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let folder = Folder {
            id: format!("folder-{}", millis()),
            name: name.to_string(),
            games: Vec::new(),
        };
        self.folders.push(folder.clone());
        self.sort();
        self.save();
        Some(folder)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.folders.len();
        self.folders.retain(|folder| folder.id != id);
        let removed = self.folders.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    /// Añade el juego si no estaba ya; devuelve si hubo cambios.
    pub fn add_game(&mut self, id: &str, game_id: &str) -> bool {
        let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) else {
            return false;
        };
        if folder.games.iter().any(|entry| entry == game_id) {
            return false;
        }
        folder.games.push(game_id.to_string());
        self.save();
        true
    }

    pub fn remove_game(&mut self, id: &str, game_id: &str) -> bool {
        let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) else {
            return false;
        };
        let before = folder.games.len();
        folder.games.retain(|entry| entry != game_id);
        let removed = folder.games.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    /// Quita el juego de todas las carpetas: se usa al borrarlo de la biblioteca.
    pub fn forget_game(&mut self, game_id: &str) {
        for folder in &mut self.folders {
            folder.games.retain(|entry| entry != game_id);
        }
        self.save();
    }

    fn sort(&mut self) {
        self.folders
            .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }
}

fn millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}
