use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::Database;
use crate::model::unix_millis;

/// Carpeta del usuario: agrupa ids de juegos de la biblioteca.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub games: Vec<String>,
    /// Marca de la última modificación local de la carpeta.
    #[serde(default)]
    pub sync_updated_at: i64,
}

pub struct Folders {
    pub folders: Vec<Folder>,
    db: Database,
}

impl Folders {
    pub fn load(db: Database) -> Self {
        let folders = db.load_folders().unwrap_or_else(|error| {
            eprintln!("No se pudieron cargar las carpetas: {error}");
            Vec::new()
        });
        let mut list = Self { folders, db };
        list.sort();
        list
    }

    pub fn save(&self) {
        if let Err(error) = self.db.sync_folders(&self.folders) {
            eprintln!("No se pudieron guardar las carpetas: {error}");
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
            sync_updated_at: unix_millis(),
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
        folder.sync_updated_at = unix_millis();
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
            let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) else {
                return true;
            };
            folder.sync_updated_at = unix_millis();
            self.save();
        }
        removed
    }

    /// Quita el juego de todas las carpetas: se usa al borrarlo de la biblioteca.
    pub fn forget_game(&mut self, game_id: &str) {
        let mut changed = false;
        for folder in &mut self.folders {
            let before = folder.games.len();
            folder.games.retain(|entry| entry != game_id);
            if folder.games.len() != before {
                folder.sync_updated_at = unix_millis();
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    fn sort(&mut self) {
        self.folders
            .sort_by_key(|folder| folder.name.to_lowercase());
    }
}

fn millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}
