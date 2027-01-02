use std::collections::HashMap;

use crate::db::{Database, GameQuery};
use crate::model::{same_game_identity, unix_millis, Game, Source};

/// Refresca solo las rutas que aporta un escaneo. El prefijo existente se
/// conserva tal cual; únicamente se rellena cuando el juego no tiene uno.
fn refresh_scanned_paths(existing: &mut Game, fresh: &Game) {
    if !existing.manual_exe {
        let fallback = existing.executable.clone().filter(|path| path.is_file());
        existing.executable = fresh.executable.clone().or(fallback);
    }
    existing.install_dir = fresh.install_dir.clone();
    if existing.prefix.is_none() {
        existing.prefix = fresh.prefix.clone();
        if fresh.proton.is_some() || existing.proton.is_none() {
            existing.proton = fresh.proton.clone().or_else(|| existing.proton.clone());
        }
    } else if existing.proton.is_none() {
        existing.proton = fresh.proton.clone();
    }
}

pub struct Library {
    pub games: Vec<Game>,
    /// Juegos borrados localmente: `id -> marca de tiempo del borrado`.
    pub deleted: HashMap<String, i64>,
    db: Database,
}

impl Library {
    pub fn load(db: Database) -> Self {
        let mut games = db.load_games().unwrap_or_else(|error| {
            eprintln!("No se pudo cargar la biblioteca: {error}");
            Vec::new()
        });
        let deleted = db.load_deleted_games().unwrap_or_else(|error| {
            eprintln!("No se pudieron cargar los borrados locales: {error}");
            HashMap::new()
        });
        let mut changed = false;
        let before = games.len();
        games.retain(|game| !game.is_emulator_application());
        changed |= games.len() != before;
        for game in &mut games {
            changed = game.sanitize_stale_paths() || changed;
        }
        let library = Self {
            games,
            deleted,
            db,
        };
        if changed {
            library.save();
        }
        library
    }

    pub fn save(&self) {
        if let Err(error) = self.db.sync_games(&self.games) {
            eprintln!("No se pudo guardar la biblioteca: {error}");
        }
    }

    pub fn save_deleted(&self) {
        if let Err(error) = self.db.save_deleted_games(&self.deleted) {
            eprintln!("No se pudieron guardar los borrados locales: {error}");
        }
    }

    pub fn query(&self, query: &GameQuery) -> Result<Vec<Game>, String> {
        let mut games = self.db.query_games(query)?;
        for game in &mut games {
            game.sanitize_stale_paths();
        }
        Ok(games)
    }

    pub fn get(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Game> {
        self.games.iter_mut().find(|g| g.id == id)
    }

    pub fn remove(&mut self, id: &str) {
        self.games.retain(|g| g.id != id);
        self.deleted.insert(id.to_string(), unix_millis());
        self.save();
        self.save_deleted();
    }

    /// Fusiona un escaneo con la biblioteca existente conservando los ajustes manuales.
    pub fn merge(&mut self, scanned: Vec<Game>) -> usize {
        self.games.retain(|game| !game.is_emulator_application());
        self.games.retain(|existing| {
            if !existing.id.starts_with("folder:") {
                return true;
            }
            if scanned
                .iter()
                .any(|fresh| fresh.install_dir == existing.install_dir && same_game_identity(existing, fresh))
            {
                return true;
            }
            !scanned.iter().any(|fresh| {
                fresh.install_dir == existing.install_dir
                    || fresh.install_dir.starts_with(&existing.install_dir)
            })
        });

        let mut added = 0;
        let mut deleted_changed = false;
        for fresh in scanned {
            let existing_index = self
                .games
                .iter()
                .position(|g| g.id == fresh.id)
                .or_else(|| self.games.iter().position(|g| same_game_identity(g, &fresh)));
            match existing_index {
                Some(index) => {
                    let existing = &mut self.games[index];
                    if existing.id == fresh.id {
                        if !existing.custom_title {
                            existing.title = fresh.title.clone();
                        }
                        if !existing.platform_locked {
                            existing.platform = fresh.platform;
                        }
                        refresh_scanned_paths(existing, &fresh);
                        if fresh.size_bytes.is_some() {
                            existing.size_bytes = fresh.size_bytes;
                        }
                        if fresh.playtime_min > existing.playtime_min {
                            existing.playtime_min = fresh.playtime_min;
                        }
                        if fresh.last_played > existing.last_played {
                            existing.last_played = fresh.last_played;
                        }
                        if existing.app_id.is_none() {
                            existing.app_id = fresh.app_id;
                        }
                        if fresh.source == Source::Emulation {
                            existing.emulator = fresh.emulator;
                            if fresh.console.is_some() {
                                existing.console = fresh.console.clone();
                            }
                            let has_cover = existing
                                .art
                                .cover
                                .as_ref()
                                .map(|path| path.is_file())
                                .unwrap_or(false);
                            if !has_cover {
                                existing.art.cover = fresh.art.cover.clone();
                            }
                        }
                    } else {
                        refresh_scanned_paths(existing, &fresh);
                    }
                }
                None => {
                    if self
                        .deleted
                        .get(&fresh.id)
                        .map(|deleted_at| fresh.sync_updated_at >= *deleted_at)
                        .unwrap_or(false)
                    {
                        self.deleted.remove(&fresh.id);
                        deleted_changed = true;
                    }
                    self.games.push(fresh);
                    added += 1;
                }
            }
        }
        self.games.sort_by_key(|game| game.title.to_lowercase());
        self.save();
        if deleted_changed {
            self.save_deleted();
        }
        added
    }

    pub fn count_by_source(&self, source: Source) -> usize {
        self.games.iter().filter(|g| g.source == source).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use serde_json::json;
    use std::path::PathBuf;

    fn game(value: serde_json::Value) -> Game {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn merge_elimina_el_contenedor_folder_que_agrupa_el_juego() {
        let container = game(json!({
            "id": "folder:runmediafrandiscolocalssdgamesepicgames",
            "title": "Epic Games",
            "source": "manual",
            "executable": null,
            "install_dir": "/run/media/fran/Disco Local SSD/Games/Epic Games",
            "platform": "windows"
        }));
        let fresh = game(json!({
            "id": "epic:530145df28a24424923f5828cc9031a1",
            "title": "Rocket League",
            "source": "epic",
            "executable": "/run/media/fran/Disco Local SSD/Games/Epic Games/rocketleague/Binaries/Win64/Launcher.exe",
            "install_dir": "/run/media/fran/Disco Local SSD/Games/Epic Games/rocketleague",
            "platform": "windows"
        }));
        let db = Database::open_memory().unwrap();
        let mut library = Library {
            games: vec![container],
            deleted: HashMap::new(),
            db,
        };

        assert_eq!(library.merge(vec![fresh]), 1);
        assert_eq!(library.games.len(), 1);
        assert_eq!(library.games[0].title, "Rocket League");
        assert_eq!(library.games[0].source, Source::Epic);
    }

    #[test]
    fn merge_descarta_emuladores_como_juegos() {
        let emulator = game(json!({
            "id": "desktop:pcsx2",
            "title": "PCSX2",
            "source": "desktop",
            "executable": "/home/fran/Applications/pcsx2-v2.8.2.AppImage",
            "install_dir": "/home/fran/Applications",
            "platform": "linux"
        }));
        let emulated = game(json!({
            "id": "emulation:pcsx2:abc",
            "title": "Gran Turismo 4",
            "source": "emulation",
            "emulator": "pcsx2",
            "console": "PS2",
            "executable": "/games/gt4.iso",
            "install_dir": "/games",
            "platform": "linux"
        }));
        let db = Database::open_memory().unwrap();
        let mut library = Library {
            games: vec![emulator],
            deleted: HashMap::new(),
            db,
        };

        library.merge(vec![emulated]);
        assert_eq!(library.games.len(), 1);
        assert_eq!(library.games[0].title, "Gran Turismo 4");
        assert_eq!(library.games[0].source, Source::Emulation);
    }

    #[test]
    fn merge_descarta_ejecutable_obsoleto_y_conserva_prefijo_existente() {
        let stale = game(json!({
            "id": "steam:413150",
            "title": "Stardew Valley",
            "source": "steam",
            "app_id": 413150,
            "executable": "/tmp/auera-no-existe/Stardew Valley.exe",
            "install_dir": "/tmp/auera-no-existe",
            "platform": "windows",
            "prefix": "/tmp/auera-no-existe/pfx",
            "proton": "UMU-Proton-10.0-4"
        }));
        let fresh = game(json!({
            "id": "steam:413150",
            "title": "Stardew Valley",
            "source": "steam",
            "app_id": 413150,
            "executable": null,
            "install_dir": "/tmp/auera-no-existe",
            "platform": "linux"
        }));
        let db = Database::open_memory().unwrap();
        let mut library = Library {
            games: vec![stale],
            deleted: HashMap::new(),
            db,
        };

        assert_eq!(library.merge(vec![fresh]), 0);
        let game = &library.games[0];
        assert_eq!(game.executable, None);
        assert_eq!(game.platform, crate::model::Platform::Linux);
        assert_eq!(game.prefix, Some(PathBuf::from("/tmp/auera-no-existe/pfx")));
    }

    #[test]
    fn merge_reemplaza_ejecutable_obsoleto_con_elf_nativo() {
        let stale = game(json!({
            "id": "steam:413150",
            "title": "Stardew Valley",
            "source": "steam",
            "executable": "/tmp/auera-no-existe/Stardew Valley.exe",
            "install_dir": "/tmp/auera-no-existe",
            "platform": "windows"
        }));
        let native = std::env::temp_dir().join(format!(
            "auera_native_{}",
            std::process::id()
        ));
        std::fs::write(&native, b"\x7fELF\x02\x01\x01\x00").unwrap();
        let fresh = game(json!({
            "id": "steam:413150",
            "title": "Stardew Valley",
            "source": "steam",
            "executable": native.to_string_lossy(),
            "install_dir": "/tmp/auera-no-existe",
            "platform": "linux"
        }));
        let db = Database::open_memory().unwrap();
        let mut library = Library {
            games: vec![stale],
            deleted: HashMap::new(),
            db,
        };

        assert_eq!(library.merge(vec![fresh]), 0);
        assert_eq!(library.games[0].executable, Some(native.clone()));
        assert_eq!(library.games[0].platform, crate::model::Platform::Linux);
        let _ = std::fs::remove_file(native);
    }
    #[test]
    fn borrar_guarda_un_tombstone_persistente() {
        let db = Database::open_memory().unwrap();
        let mut library = Library::load(db.clone());
        let game = Game::new(
            "steam:99".into(),
            "Borrable".into(),
            Source::Steam,
            "/tmp/auera-borrable".into(),
        );
        library.games.push(game);
        library.save();
        library.remove("steam:99");
        assert!(library.games.is_empty());

        let reloaded = Library::load(db);
        assert!(reloaded.games.is_empty());
        assert!(reloaded.deleted.get("steam:99").copied().unwrap_or(0) > 0);
    }

    #[test]
    fn el_nombre_personalizado_sobrevive_al_escaneo() {
        let db = Database::open_memory().unwrap();
        let mut library = Library::load(db);
        let mut existing = Game::new(
            "steam:7".into(),
            "Mi nombre".into(),
            Source::Steam,
            "/tmp/auera-nombre".into(),
        );
        existing.custom_title = true;
        library.games.push(existing);
        let fresh = Game::new(
            "steam:7".into(),
            "Nombre de la tienda".into(),
            Source::Steam,
            "/tmp/auera-nombre".into(),
        );
        assert_eq!(library.merge(vec![fresh]), 0);
        assert_eq!(library.games[0].title, "Mi nombre");
        assert!(library.games[0].custom_title);
    }

    #[test]
    fn merge_por_titulo_refresca_rutas_sin_duplicar_y_conserva_prefijo() {
        let db = Database::open_memory().unwrap();
        let mut library = Library::load(db);
        let mut existing = Game::new(
            "manual:juego-viejo".into(),
            "Mi Juego: Duplicado".into(),
            Source::Manual,
            "/tmp/auera-viejo".into(),
        );
        existing.custom_title = true;
        existing.favorite = true;
        existing.playtime_min = 300;
        existing.executable = Some(PathBuf::from("/tmp/auera-viejo/viejo.exe"));
        existing.prefix = Some(PathBuf::from("/prefijos/existente"));
        existing.proton = Some("GE-Proton-1".into());
        library.games.push(existing);

        let fresh = game(json!({
            "id": "steam:12345",
            "title": "mi juego duplicado",
            "source": "steam",
            "app_id": 12345,
            "executable": "/tmp/auera-nuevo/nuevo.exe",
            "install_dir": "/tmp/auera-nuevo",
            "platform": "windows",
            "prefix": "/prefijos/nuevo",
            "proton": "GE-Proton-2",
            "playtime_min": 999
        }));

        assert_eq!(library.merge(vec![fresh]), 0);
        assert_eq!(library.games.len(), 1);
        let game = &library.games[0];
        assert_eq!(game.id, "manual:juego-viejo");
        assert_eq!(game.title, "Mi Juego: Duplicado");
        assert!(game.custom_title);
        assert!(game.favorite);
        assert_eq!(game.playtime_min, 300);
        assert_eq!(game.source, Source::Manual);
        assert_eq!(game.app_id, None);
        assert_eq!(game.platform, crate::model::Platform::Linux);
        assert_eq!(game.executable, Some(PathBuf::from("/tmp/auera-nuevo/nuevo.exe")));
        assert_eq!(game.install_dir, PathBuf::from("/tmp/auera-nuevo"));
        assert_eq!(game.prefix, Some(PathBuf::from("/prefijos/existente")));
        assert_eq!(game.proton.as_deref(), Some("GE-Proton-1"));
    }

    #[test]
    fn merge_por_titulo_coloca_prefijo_si_falta() {
        let db = Database::open_memory().unwrap();
        let mut library = Library::load(db);
        let mut existing = Game::new(
            "folder:viejoid".into(),
            "Juego Compartido".into(),
            Source::Manual,
            "/tmp/auera-viejo".into(),
        );
        existing.executable = Some(PathBuf::from("/tmp/auera-viejo/viejo.exe"));
        library.games.push(existing);

        let fresh = game(json!({
            "id": "steam:777",
            "title": "Juego Compartido",
            "source": "steam",
            "executable": "/tmp/auera-nuevo/nuevo.exe",
            "install_dir": "/tmp/auera-nuevo",
            "platform": "windows",
            "prefix": "/prefijos/nuevo",
            "proton": "GE-Proton-2"
        }));

        assert_eq!(library.merge(vec![fresh]), 0);
        assert_eq!(library.games.len(), 1);
        let game = &library.games[0];
        assert_eq!(game.id, "folder:viejoid");
        assert_eq!(game.executable, Some(PathBuf::from("/tmp/auera-nuevo/nuevo.exe")));
        assert_eq!(game.install_dir, PathBuf::from("/tmp/auera-nuevo"));
        assert_eq!(game.prefix, Some(PathBuf::from("/prefijos/nuevo")));
        assert_eq!(game.proton.as_deref(), Some("GE-Proton-2"));
    }

    #[test]
    fn merge_por_titulo_respeta_ejecutable_manual() {
        let db = Database::open_memory().unwrap();
        let mut library = Library::load(db);
        let mut existing = Game::new(
            "manual:juego-manual".into(),
            "Juego Manual".into(),
            Source::Manual,
            "/tmp/auera-viejo".into(),
        );
        existing.manual_exe = true;
        existing.executable = Some(PathBuf::from("/tmp/auera-viejo/manual.exe"));
        library.games.push(existing);

        let fresh = game(json!({
            "id": "steam:888",
            "title": "Juego Manual",
            "source": "steam",
            "executable": "/tmp/auera-nuevo/nuevo.exe",
            "install_dir": "/tmp/auera-nuevo",
            "platform": "windows"
        }));

        assert_eq!(library.merge(vec![fresh]), 0);
        let game = &library.games[0];
        assert_eq!(game.executable, Some(PathBuf::from("/tmp/auera-viejo/manual.exe")));
        assert_eq!(game.install_dir, PathBuf::from("/tmp/auera-nuevo"));
    }

    #[test]
    fn merge_conserva_juego_folder_si_coincide_titulo_y_carpeta() {
        let db = Database::open_memory().unwrap();
        let mut library = Library::load(db);
        let mut existing = Game::new(
            "folder:juego".into(),
            "Mismo Juego".into(),
            Source::Manual,
            "/tmp/auera-mismo".into(),
        );
        existing.executable = Some(PathBuf::from("/tmp/auera-mismo/viejo.exe"));
        library.games.push(existing);

        let fresh = game(json!({
            "id": "steam:999",
            "title": "Mismo Juego",
            "source": "steam",
            "executable": "/tmp/auera-mismo/nuevo.exe",
            "install_dir": "/tmp/auera-mismo",
            "platform": "windows"
        }));

        assert_eq!(library.merge(vec![fresh]), 0);
        assert_eq!(library.games.len(), 1);
        assert_eq!(library.games[0].id, "folder:juego");
        assert_eq!(
            library.games[0].executable,
            Some(PathBuf::from("/tmp/auera-mismo/nuevo.exe"))
        );
    }
}
